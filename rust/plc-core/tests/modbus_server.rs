use softplc_core::{memory::{Memory,Area as MemArea,Value},runtime::Io,exchange::{link,Failure},modbus::{self,Area,Format,Mapping,Transport},modbus_server::{Slave,TcpServer}};
use std::time::{Duration,Instant};
fn map(area:Area,address:u16,format:Format)->Mapping{Mapping{area,address,format,low_word_first:false}}
fn setup()->(Memory,softplc_core::exchange::ScanLink,Slave){
 let mut m=Memory::default();
 let a=m.declare("A",MemArea::Input,None,Value::Bool(false)).unwrap();
 let b=m.declare("B",MemArea::Input,None,Value::Bool(false)).unwrap();
 let n=m.declare("N",MemArea::Marker,None,Value::DInt(0)).unwrap();
 let q=m.declare("Q",MemArea::Output,None,Value::Bool(true)).unwrap();
 let r=m.declare("R",MemArea::Marker,None,Value::Int(77)).unwrap();
 let (mut scan,w)=link(&m,vec![a,b,n],vec![q,r],Failure::Zero,Duration::from_secs(2)).unwrap();
 scan.write_outputs(&m).unwrap();
 let s=Slave::new(1,w,vec![map(Area::Coil,0,Format::Bool),map(Area::Coil,1,Format::Bool),map(Area::Holding,10,Format::I32)],vec![map(Area::Discrete,0,Format::Bool),map(Area::Input,20,Format::I16)],Duration::from_secs(2)).unwrap();
 (m,scan,s)
}
#[test]
fn native_tcp_slave_all_functions_and_atomic_rejection(){
 let (mut m,mut scan,s)=setup();let server=TcpServer::bind("127.0.0.1:0".parse().unwrap(),s,2,Duration::from_millis(500)).unwrap();
 let mut c=modbus::Tcp::new(server.address());let deadline=||Instant::now()+Duration::from_secs(1);
 for p in [&[5,0,0,255,0][..],&[15,0,0,0,2,1,3],&[16,0,10,0,2,4,0,0,0,42]]{assert_eq!(c.request(1,p,deadline()).unwrap(),p[..5]);}
 assert_eq!(c.request(1,&[1,0,0,0,2],deadline()).unwrap(),vec![1,1,3]);
 assert_eq!(c.request(1,&[2,0,0,0,1],deadline()).unwrap(),vec![2,1,1]);
 assert_eq!(c.request(1,&[3,0,10,0,2],deadline()).unwrap(),vec![3,4,0,0,0,42]);
 assert_eq!(c.request(1,&[4,0,20,0,1],deadline()).unwrap(),vec![4,2,0,77]);
 scan.read_inputs(&mut m).unwrap();assert_eq!(m.read(m.find("N").unwrap()).unwrap(),&Value::DInt(42));
 let mut other=modbus::Tcp::new(server.address());assert!(other.request(1,&[5,0,0,0,0],deadline()).unwrap_err().contains("6"));
 // FC06 cannot tear a mapped DINT.
 assert!(c.request(1,&[6,0,10,0,1],deadline()).unwrap_err().contains("3"));
 scan.safe_outputs(&m).unwrap();
 assert_eq!(other.request(1,&[2,0,0,0,1],deadline()).unwrap(),vec![2,1,0]);
}
#[test]
fn rtu_crc_and_wrong_unit_rejection(){
 let (_,_,mut s)=setup();let mut frame=vec![1,5,0,0,255,0];frame.extend(modbus::crc16(&frame).to_le_bytes());
 assert_eq!(s.rtu(&frame).unwrap(),frame);
 frame[0]=2;assert!(s.rtu(&frame).is_none());frame[0]=1;frame[7]^=1;assert!(s.rtu(&frame).is_none());
}
#[cfg(unix)]
#[test]
fn native_rtu_slave_on_os_pty(){
 use softplc_core::serial::{SerialWire,RtuServer};use serialport::TTYPort;
 let (mut m,mut scan,s)=setup();let(master,slave)=TTYPort::pair().unwrap();
 let _server=RtuServer::spawn(SerialWire::from_port(Box::new(slave)),s,19200,11).unwrap();
 let mut client=modbus::Rtu::new(SerialWire::from_port(Box::new(master)),19200,11).unwrap();
 assert_eq!(client.request(1,&[5,0,0,255,0],Instant::now()+Duration::from_secs(2)).unwrap(),vec![5,0,0,255,0]);
 scan.read_inputs(&mut m).unwrap();assert_eq!(m.read(m.find("A").unwrap()).unwrap(),&Value::Bool(true));
}

#[test]fn malformed_pdus_and_seeded_fuzz_remain_bounded(){
 let (mut m,mut scan,mut s)=setup();
 for p in [&[][..],&[16,0,10,0,2,4,0,0,0],&[15,0,0,0,0,0],&[3,255,255,0,2],&[5,0,0,1,0],&[6,0,10,0,1]]{
  let r=s.pdu(1,p);assert_eq!(r.len(),2);assert_ne!(r[0]&128,0);
 }
 assert_eq!(s.pdu(1,&vec![1;254]),vec![129,3]);
 scan.read_inputs(&mut m).unwrap();assert_eq!(m.read(m.find("N").unwrap()).unwrap(),&Value::DInt(0));
 let seeds=[vec![1,0,0,0,2],vec![5,0,0,255,0],vec![15,0,0,0,2,1,3],vec![16,0,10,0,2,4,0,0,0,42]];
 let mut rng=0xabcde987_u64;let mut next=||{rng^=rng<<13;rng^=rng>>7;rng^=rng<<17;rng};
 for i in 0..20_000{
  let mut p=if i%2==0{seeds[i%seeds.len()].clone()}else{vec![0;(next()%300)as usize]};
  if !p.is_empty(){for _ in 0..1+next()%5{let j=next()as usize%p.len();p[j]=next()as u8;}}
  if i%5==0{p.truncate(next()as usize%(p.len()+1));}
  let r=s.pdu(1,&p);assert!((2..=253).contains(&r.len()));
  let mut frame=vec![1];frame.extend(&p);frame.extend(modbus::crc16(&frame).to_le_bytes());if let Some(r)=s.rtu(&frame){assert!((4..=256).contains(&r.len()));}
 }
 assert_eq!(s.pdu(1,&[3,0,10,0,2]).len(),6);
}
#[test]fn oversized_mbap_closed_and_next_client_works(){
 use std::{net::TcpStream,io::{Read,Write}};
 let(_,_,s)=setup();let server=TcpServer::bind("127.0.0.1:0".parse().unwrap(),s,2,Duration::from_millis(300)).unwrap();
 let mut stream=TcpStream::connect(server.address()).unwrap();stream.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
 stream.write_all(&[0,1,0,0,255,255,1]).unwrap();let mut b=[0;1];assert!(!matches!(stream.read(&mut b),Ok(n) if n>0));drop(stream);
 let mut client=modbus::Tcp::new(server.address());assert_eq!(client.request(1,&[4,0,20,0,1],Instant::now()+Duration::from_secs(2)).unwrap(),vec![4,2,0,77]);
}
