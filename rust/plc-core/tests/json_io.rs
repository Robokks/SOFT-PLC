use softplc_core::{memory::{Memory,Area,Value},runtime::Io,exchange::{link,Failure},json_io::*};
use std::time::Duration;
fn roundtrip<T:Transport>(transport:T,mut server_mem:Memory,mut server_scan:softplc_core::exchange::ScanLink){
 let mut m=Memory::default();let i=m.declare("I",Area::Input,None,Value::Int(0)).unwrap();let q=m.declare("Q",Area::Output,None,Value::Bool(true)).unwrap();
 let (mut scan,w)=link(&m,vec![i],vec![q],Failure::Fault,Duration::from_secs(2)).unwrap();
 let mut c=Client::new(transport,w,vec!["value".into()],vec!["command".into()],Duration::from_millis(10),Duration::from_secs(1)).unwrap();
 scan.write_outputs(&m).unwrap();c.poll().unwrap();server_scan.read_inputs(&mut server_mem).unwrap();
 assert_eq!(server_mem.read(server_mem.find("Command").unwrap()).unwrap(),&Value::Bool(false));
 c.poll().unwrap();server_scan.read_inputs(&mut server_mem).unwrap();scan.read_inputs(&mut m).unwrap();
 assert_eq!(server_mem.read(server_mem.find("Command").unwrap()).unwrap(),&Value::Bool(true));assert_eq!(m.read(i).unwrap(),&Value::Int(42));
 scan.safe_outputs(&m).unwrap();c.poll().unwrap();server_scan.read_inputs(&mut server_mem).unwrap();assert_eq!(server_mem.read(server_mem.find("Command").unwrap()).unwrap(),&Value::Bool(false));
}
fn setup()->(Memory,softplc_core::exchange::ScanLink,Server){
 let mut m=Memory::default();let i=m.declare("Command",Area::Input,None,Value::Bool(false)).unwrap();let q=m.declare("Value",Area::Output,None,Value::Int(42)).unwrap();
 let (mut scan,w)=link(&m,vec![i],vec![q],Failure::Hold,Duration::from_secs(2)).unwrap();scan.write_outputs(&m).unwrap();
 let s=Server::new(w,vec!["command".into()],vec!["value".into()],Duration::from_secs(2),4).unwrap();(m,scan,s)
}
#[test]fn actual_tcp_worker(){let(m,s,server)=setup();let l=Listener::tcp("127.0.0.1:0".parse().unwrap(),server,4,Duration::from_secs(1)).unwrap();roundtrip(TcpClient::new(l.address),m,s);}
#[test]fn actual_udp_worker(){let(m,s,server)=setup();let l=Listener::udp("127.0.0.1:0".parse().unwrap(),server).unwrap();roundtrip(UdpClient::new(l.address).unwrap(),m,s);}
#[test]fn duplicate_sequence_and_writer_conflict(){
 let(_,_,mut s)=setup();let mut v=serde_json::json!({"version":1,"session":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","seq":1,"outputs_enabled":false,"lease_ms":1000,"outputs":{"command":true}});
 let first=s.exchange(v.clone(),MAX_FRAME).unwrap();assert_eq!(s.exchange(v.clone(),MAX_FRAME).unwrap(),first);
 v["outputs_enabled"]=true.into();assert!(s.exchange(v.clone(),MAX_FRAME).is_err());
 v["session"]="bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into();v["outputs_enabled"]=false.into();assert!(s.exchange(v,MAX_FRAME).is_err());
}

#[test]fn actual_grpc_worker(){use softplc_core::grpc_io::{GrpcClient,GrpcServer};let(m,s,server)=setup();let l=GrpcServer::bind("127.0.0.1:0".parse().unwrap(),server,4).unwrap();roundtrip(GrpcClient::new(l.address).unwrap(),m,s);}
