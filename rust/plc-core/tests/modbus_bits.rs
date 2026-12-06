use softplc_core::{memory::{Memory,Area as MemArea,Value},runtime::Io,exchange::{link,Failure},modbus::*};
use std::{time::{Duration,Instant},net::TcpListener,io::{Read,Write},thread};
#[test]
fn coil_discrete_real_tcp_roundtrip(){
 let listener=TcpListener::bind("127.0.0.1:0").unwrap();let addr=listener.local_addr().unwrap();
 let server=thread::spawn(move||{let(mut s,_)=listener.accept().unwrap();s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
 for round in 0..2{for n in 0..4{
  let mut h=[0;7];s.read_exact(&mut h).unwrap();let len=u16::from_be_bytes([h[4],h[5]])as usize;let mut p=vec![0;len-1];s.read_exact(&mut p).unwrap();
  let reply=match n{
   0=>{assert_eq!(p,vec![15,0,10,0,2,1,if round==0{0}else{3}]);p[..5].to_vec()},
   1=>{assert_eq!(p,vec![5,0,20,if round==0{0}else{255},0]);p},
   2=>{assert_eq!(p,vec![1,0,30,0,2]);vec![1,1,1]},
   _=>{assert_eq!(p,vec![2,0,40,0,1]);vec![2,1,1]},
  };h[4..6].copy_from_slice(&((reply.len()+1)as u16).to_be_bytes());s.write_all(&h).unwrap();s.write_all(&reply).unwrap();
 }}});
 let mut m=Memory::default();let mut ins=Vec::new();let mut outs=Vec::new();
 for n in 0..3{ins.push(m.declare(&format!("I{n}"),MemArea::Input,None,Value::Bool(false)).unwrap());outs.push(m.declare(&format!("Q{n}"),MemArea::Output,None,Value::Bool(true)).unwrap());}
 let (mut scan,w)=link(&m,ins.clone(),outs,Failure::Fault,Duration::from_secs(2)).unwrap();
 let map=|area,address|Mapping{area,address,format:Format::Bool,low_word_first:false};
 let mut d=Device::new(1,vec![map(Area::Coil,30),map(Area::Coil,31),map(Area::Discrete,40)],vec![map(Area::Coil,10),map(Area::Coil,11),map(Area::Coil,20)],w,Duration::from_millis(10),Duration::from_secs(2)).unwrap();
 scan.write_outputs(&m).unwrap();let mut t=Tcp::new(addr);d.poll(&mut t).unwrap();d.poll(&mut t).unwrap();scan.read_inputs(&mut m).unwrap();
 for (i,b) in ins.into_iter().zip([true,false,true]){assert_eq!(m.read(i).unwrap(),&Value::Bool(b));}server.join().unwrap();
}
#[test]
fn bit_group_limits_and_read_only_areas(){
 let p=[Point{area:Area::Coil,address:0,words:1968},Point{area:Area::Coil,address:1968,words:32}];
 assert_eq!(groups(&p,true).unwrap().len(),2);assert_eq!(groups(&p,false).unwrap()[0].count,2000);
 assert!(groups(&[Point{area:Area::Discrete,address:0,words:1}],true).is_err());
}
