use softplc_core::{memory::{Memory,Area as M,Value},runtime::Io,exchange::{link,Failure},modbus::{self,Area,Format,Mapping,Handshake,Transport},modbus_server::{Slave,TcpServer}};
use std::time::{Duration,Instant};
const H:Handshake=Handshake{request:100,ack:101,ready:Some(102)};
fn setup()->(Memory,softplc_core::exchange::ScanLink,Slave){
 let mut m=Memory::default();let a=m.declare("A",M::Input,None,Value::Bool(false)).unwrap();let b=m.declare("B",M::Input,None,Value::Bool(false)).unwrap();let q=m.declare("Q",M::Output,None,Value::Int(42)).unwrap();
 let (mut scan,w)=link(&m,vec![a,b],vec![q],Failure::Zero,Duration::from_secs(2)).unwrap();scan.write_outputs(&m).unwrap();
 let map=|address|Mapping{area:Area::Coil,address,format:Format::Bool,low_word_first:false};
 let s=Slave::new(1,w,vec![map(0),map(1)],vec![Mapping{area:Area::Input,address:0,format:Format::I16,low_word_first:false}],Duration::from_secs(1)).unwrap().with_handshake(H).unwrap();(m,scan,s)
}
fn exercise(t:&mut impl Transport,m:&mut Memory,scan:&mut softplc_core::exchange::ScanLink){
 let d=||Instant::now()+Duration::from_secs(1);
 t.request(1,&[5,0,0,255,0],d()).unwrap();scan.read_inputs(m).unwrap();assert_eq!(m.read(m.find("A").unwrap()).unwrap(),&Value::Bool(false));
 t.request(1,&[6,0,100,0,1],d()).unwrap();assert_eq!(t.request(1,&[3,0,101,0,2],d()).unwrap(),vec![3,4,0,1,0,1]);
 scan.read_inputs(m).unwrap();assert_eq!(m.read(m.find("A").unwrap()).unwrap(),&Value::Bool(true));
 t.request(1,&[5,0,0,0,0],d()).unwrap();t.request(1,&[6,0,100,0,1],d()).unwrap();scan.read_inputs(m).unwrap();assert_eq!(m.read(m.find("A").unwrap()).unwrap(),&Value::Bool(true));
 assert!(t.request(1,&[6,0,100,0,3],d()).is_err());
 t.request(1,&[6,0,100,0,2],d()).unwrap();scan.read_inputs(m).unwrap();assert_eq!(m.read(m.find("A").unwrap()).unwrap(),&Value::Bool(false));
}
#[test]fn actual_tcp_handshake(){let(mut m,mut scan,s)=setup();let server=TcpServer::bind("127.0.0.1:0".parse().unwrap(),s,4,Duration::from_secs(1)).unwrap();exercise(&mut modbus::Tcp::new(server.address()),&mut m,&mut scan);}
#[cfg(unix)]
#[test]fn actual_rtu_handshake(){use softplc_core::serial::{SerialWire,RtuServer};let(mut m,mut scan,s)=setup();let(a,b)=serialport::TTYPort::pair().unwrap();let _server=RtuServer::spawn(SerialWire::from_port(Box::new(b)),s,19200,11).unwrap();exercise(&mut modbus::Rtu::new(SerialWire::from_port(Box::new(a)),19200,11).unwrap(),&mut m,&mut scan);}
#[test]fn independent_owners_and_generation_reset(){let(mut m,mut scan,mut s)=setup();
 assert_eq!(s.pdu(1,&[5,0,0,255,0]),vec![5,0,0,255,0]);assert_eq!(s.pdu(1,&[6,0,100,0,1]),vec![6,0,100,0,1]);
 assert_eq!(s.pdu(2,&[5,0,1,255,0]),vec![5,0,1,255,0]);assert_eq!(s.pdu(2,&[6,0,100,0,1]),vec![6,0,100,0,1]);assert_eq!(s.pdu(2,&[5,0,0,0,0]),vec![133,6]);
 scan.read_inputs(&mut m).unwrap();assert_eq!(m.read(m.find("A").unwrap()).unwrap(),&Value::Bool(true));assert_eq!(m.read(m.find("B").unwrap()).unwrap(),&Value::Bool(true));
 scan.safe_outputs(&m).unwrap();assert_eq!(s.pdu(1,&[3,0,101,0,1]),vec![3,2,0,0]);assert_eq!(s.pdu(1,&[6,0,100,0,1]),vec![134,3]);
}

struct LostAck<T>{inner:T,lose:bool,requests:usize}
impl<T:Transport> Transport for LostAck<T>{
 fn request(&mut self,unit:u8,p:&[u8],d:Instant)->Result<Vec<u8>,String>{
  let r=self.inner.request(unit,p,d)?;
  if p[0]==6&&p[1..3]==[0,100]{self.requests+=1;if self.lose{self.lose=false;return Err("injected lost ACK after real wire transaction".into());}}
  Ok(r)
 }
}
fn device_retry<T:Transport>(inner:T,mut m:Memory,mut scan:softplc_core::exchange::ScanLink){
 let mut client=Memory::default();let i=client.declare("I",M::Input,None,Value::Int(0)).unwrap();let q=client.declare("Q",M::Output,None,Value::Bool(true)).unwrap();
 let (mut ci,w)=link(&client,vec![i],vec![q],Failure::Fault,Duration::from_secs(2)).unwrap();
 let reads=vec![Mapping{area:Area::Input,address:0,format:Format::I16,low_word_first:false}];let writes=vec![Mapping{area:Area::Coil,address:0,format:Format::Bool,low_word_first:false}];
 let mut d=modbus::Device::new(1,reads,writes,w,Duration::from_millis(10),Duration::from_secs(1)).unwrap().with_handshake(H,2).unwrap();
 let mut t=LostAck{inner,lose:true,requests:0};ci.write_outputs(&client).unwrap();
 d.poll(&mut t).unwrap();assert_eq!(t.requests,2);scan.read_inputs(&mut m).unwrap();assert_eq!(m.read(m.find("A").unwrap()).unwrap(),&Value::Bool(false));
 d.poll(&mut t).unwrap();assert_eq!(t.requests,3);scan.read_inputs(&mut m).unwrap();ci.read_inputs(&mut client).unwrap();
 assert_eq!(m.read(m.find("A").unwrap()).unwrap(),&Value::Bool(true));assert_eq!(client.read(i).unwrap(),&Value::Int(42));
}
#[test]fn actual_tcp_device_retries_same_sequence(){let(m,scan,s)=setup();let server=TcpServer::bind("127.0.0.1:0".parse().unwrap(),s,4,Duration::from_secs(1)).unwrap();device_retry(modbus::Tcp::new(server.address()),m,scan);}
#[cfg(unix)]
#[test]fn actual_rtu_device_retries_same_sequence(){use softplc_core::serial::{SerialWire,RtuServer};let(m,scan,s)=setup();let(a,b)=serialport::TTYPort::pair().unwrap();let _server=RtuServer::spawn(SerialWire::from_port(Box::new(b)),s,19200,11).unwrap();device_retry(modbus::Rtu::new(SerialWire::from_port(Box::new(a)),19200,11).unwrap(),m,scan);}
#[test]fn expiry_releases_only_stale_tag_and_session(){
 let(mut m,mut scan,mut s)=setup();
 // Lease 1 second; peer 2 renews later than peer 1.
 for (peer,addr) in [(1,0),(2,1)]{assert_eq!(s.pdu(peer,&[5,0,addr,255,0])[0],5);assert_eq!(s.pdu(peer,&[6,0,100,0,1])[0],6);}
 std::thread::sleep(Duration::from_millis(650));assert_eq!(s.pdu(2,&[5,0,1,255,0])[0],5);assert_eq!(s.pdu(2,&[6,0,100,0,2])[0],6);
 std::thread::sleep(Duration::from_millis(450));s.maintain().unwrap();scan.read_inputs(&mut m).unwrap();
 assert_eq!(m.read(m.find("A").unwrap()).unwrap(),&Value::Bool(false));assert_eq!(m.read(m.find("B").unwrap()).unwrap(),&Value::Bool(true));assert_eq!(s.pdu(1,&[3,0,101,0,1]),vec![3,2,0,0]);
 assert_eq!(s.pdu(3,&[5,0,0,255,0])[0],5);assert_eq!(s.pdu(3,&[6,0,100,0,1])[0],6);scan.read_inputs(&mut m).unwrap();
 assert_eq!(m.read(m.find("A").unwrap()).unwrap(),&Value::Bool(true));
}

#[test]fn ready_register_tracks_actual_cpu_fault(){
 use softplc_core::{runtime::{Runtime,Program,State},memory::Result};
 struct Failing;
 impl Program for Failing{fn execute(&mut self,_:&mut Memory,_:Duration)->Result<()>{Err("test CPU fault".into())}}
 let (m,scan,mut s)=setup();
 let mut r=Runtime::new(m,Failing,scan,Duration::from_millis(10),Duration::from_secs(1)).unwrap();
 assert_eq!(s.pdu(1,&[3,0,102,0,1]),vec![3,2,0,1]);
 r.start().unwrap();assert!(r.run_once().is_err());assert_eq!(r.state(),State::Fault);
 assert_eq!(s.pdu(1,&[3,0,102,0,1]),vec![3,2,0,0]);assert_eq!(s.pdu(1,&[5,0,0,255,0]),vec![133,4]);
 r.stop().unwrap();assert_eq!(s.pdu(1,&[3,0,102,0,1]),vec![3,2,0,0]);
 r.reset().unwrap();assert_eq!(s.pdu(1,&[3,0,102,0,1]),vec![3,2,0,1]);
}
#[test]fn expired_lease_policy_hold_and_fault(){
 for policy in [Failure::Hold,Failure::Fault]{
  let mut m=Memory::default();let a=m.declare("A",M::Input,None,Value::Bool(false)).unwrap();
  let (mut scan,w)=link(&m,vec![a],vec![],policy,Duration::from_secs(2)).unwrap();scan.write_outputs(&m).unwrap();
  let mut s=Slave::new(1,w,vec![Mapping{area:Area::Coil,address:0,format:Format::Bool,low_word_first:false}],vec![],Duration::from_millis(30)).unwrap();
  assert_eq!(s.pdu(1,&[5,0,0,255,0])[0],5);scan.read_inputs(&mut m).unwrap();
  std::thread::sleep(Duration::from_millis(60));s.maintain().unwrap();
  if policy==Failure::Fault{assert!(scan.read_inputs(&mut m).is_err());}
  else{scan.read_inputs(&mut m).unwrap();assert_eq!(m.read(a).unwrap(),&Value::Bool(true));}
  assert_eq!(s.pdu(2,&[5,0,0,0,0])[0],5);
 }
}
