use softplc_core::{memory::{Memory,Area as M,Value},exchange::{link,Failure},runtime::Io,modbus::{Area,Format,Mapping,Transport,Tcp},modbus_server::{Slave,TcpServer}};
use std::time::{Duration,Instant};
#[test]fn exact_64bit_and_string_over_real_tcp(){
 let mut m=Memory::default();let a=m.declare("U",M::Input,None,Value::ULInt(0)).unwrap();let b=m.declare("S",M::Input,None,Value::String(String::new())).unwrap();
 let q=m.declare("D",M::Output,None,Value::LReal(123.5)).unwrap();
 let (mut scan,w)=link(&m,vec![a,b],vec![q],Failure::Hold,Duration::from_secs(2)).unwrap();scan.write_outputs(&m).unwrap();
 let mapping=|area,address,format,low_word_first|Mapping{area,address,format,low_word_first};
 let s=Slave::new(1,w,vec![mapping(Area::Holding,10,Format::U64,true),mapping(Area::Holding,20,Format::String(2),false)],vec![mapping(Area::Input,0,Format::F64,false)],Duration::from_secs(2)).unwrap();
 let server=TcpServer::bind("127.0.0.1:0".parse().unwrap(),s,2,Duration::from_secs(1)).unwrap();let mut c=Tcp::new(server.address());let d=||Instant::now()+Duration::from_secs(1);
 c.request(1,&[16,0,10,0,4,8,255,255,255,255,255,255,255,255],d()).unwrap();
 c.request(1,&[16,0,20,0,2,4,80,76,67,0],d()).unwrap();scan.read_inputs(&mut m).unwrap();assert_eq!(m.read(a).unwrap(),&Value::ULInt(u64::MAX));assert_eq!(m.read(b).unwrap(),&Value::String("PLC".into()));
 let r=c.request(1,&[4,0,0,0,4],d()).unwrap();assert_eq!(&r[2..],&123.5f64.to_be_bytes());
}
