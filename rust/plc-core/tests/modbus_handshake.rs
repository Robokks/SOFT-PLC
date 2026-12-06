use softplc_core::{memory::{Memory,Area as M,Value},runtime::Io,exchange::{link,Failure},modbus::{self,Area,Format,Mapping,Handshake,Transport},modbus_server::{Slave,TcpServer}};
use std::time::{Duration,Instant};
const H:Handshake=Handshake{request:100,ack:101,ready:Some(102)};
fn setup()->(Memory,softplc_core::exchange::ScanLink,Slave){
 let mut m=Memory::default();let a=m.declare("A",M::Input,None,Value::Bool(false)).unwrap();let b=m.declare("B",M::Input,None,Value::Bool(false)).unwrap();let q=m.declare("Q",M::Output,None,Value::Int(42)).unwrap();
 let (mut scan,w)=link(&m,vec![a,b],vec![q],Failure::Hold,Duration::from_secs(2)).unwrap();scan.write_outputs(&m).unwrap();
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
