use softplc_core::{memory::{Memory,Area as MemArea,Value},runtime::Io,exchange::{link,Failure},modbus::*};
use std::{net::TcpListener,io::{Read,Write},thread,time::{Duration,Instant}};
#[test]
fn groups_split_limits_and_never_fill_gaps(){
 let p=[Point{area:Area::Holding,address:0,words:100},Point{area:Area::Holding,address:100,words:23},Point{area:Area::Holding,address:123,words:2},Point{area:Area::Holding,address:130,words:1}];
 let w=groups(&p,true).unwrap();assert_eq!(w.iter().map(|g|g.count).collect::<Vec<_>>(),vec![123,2,1]);
 assert_eq!(groups(&p,false).unwrap().iter().map(|g|g.count).collect::<Vec<_>>(),vec![125,1]);
 assert!(groups(&[p[0],p[0]],false).is_err());
}
#[test]
fn latest_image_stale_generation_and_db_output_mask(){
 let mut m=Memory::default();let i=m.declare("I",MemArea::Input,None,Value::Int(0)).unwrap();let q=m.declare("Q",MemArea::Db(1),None,Value::Int(7)).unwrap();
 let (mut s,w)=link(&m,vec![i],vec![q],Failure::Hold,Duration::from_secs(1)).unwrap();
 s.write_outputs(&m).unwrap();let epoch=w.epoch();assert_eq!(w.output().unwrap().values,vec![Value::Int(7)]);
 for n in 0..100{w.publish(epoch,&[Value::Int(n)]).unwrap();}
 s.read_inputs(&mut m).unwrap();assert_eq!(m.read(i).unwrap(),&Value::Int(99));
 s.safe_outputs(&m).unwrap();assert!(!w.publish(epoch,&[Value::Int(20)]).unwrap());let img=w.output().unwrap();assert!(!img.enabled);assert_eq!(img.values,vec![Value::Int(0)]);
}
#[test]
fn real_tcp_grouped_register_exchange(){
 let listener=TcpListener::bind("127.0.0.1:0").unwrap();let addr=listener.local_addr().unwrap();
 let server=thread::spawn(move||{let(mut s,_)=listener.accept().unwrap();s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();for _ in 0..2{
  let mut h=[0;7];s.read_exact(&mut h).unwrap();let len=u16::from_be_bytes([h[4],h[5]])as usize;let mut p=vec![0;len-1];s.read_exact(&mut p).unwrap();
  let reply=if p[0]==16{assert_eq!(p,vec![16,0,10,0,2,4,0,0,0,0]);p[..5].to_vec()}else{assert_eq!(p,vec![3,0,20,0,2]);vec![3,4,0,12,0,34]};
  h[4..6].copy_from_slice(&((reply.len()+1)as u16).to_be_bytes());s.write_all(&h).unwrap();s.write_all(&reply).unwrap();
 }});
 let mut m=Memory::default();let a=m.declare("A",MemArea::Input,None,Value::Int(0)).unwrap();let b=m.declare("B",MemArea::Input,None,Value::Int(0)).unwrap();let q=m.declare("Q",MemArea::Output,None,Value::Int(7)).unwrap();let r=m.declare("R",MemArea::Output,None,Value::Int(8)).unwrap();
 let (mut scan,w)=link(&m,vec![a,b],vec![q,r],Failure::Fault,Duration::from_secs(2)).unwrap();
 let map=|address|Mapping{area:Area::Holding,address,format:Format::I16,low_word_first:false};
 let mut d=Device::new(1,vec![map(20),map(21)],vec![map(10),map(11)],w,Duration::from_millis(10),Duration::from_secs(2)).unwrap();
 scan.write_outputs(&m).unwrap();d.poll(&mut Tcp::new(addr)).unwrap();scan.read_inputs(&mut m).unwrap();
 assert_eq!(m.read(a).unwrap(),&Value::Int(12));assert_eq!(m.read(b).unwrap(),&Value::Int(34));server.join().unwrap();
}
struct Wire{units:std::sync::Arc<std::sync::Mutex<Vec<u8>>>}
impl RtuWire for Wire{fn exchange(&mut self,r:&[u8],_:Instant)->Result<Vec<u8>,String>{let n=r.len();assert_eq!(crc16(&r[..n-2]),u16::from_le_bytes([r[n-2],r[n-1]]));self.units.lock().unwrap().push(r[0]);let mut p=vec![r[0],3,2,0,r[0]];p.extend(crc16(&p).to_le_bytes());Ok(p)}}
#[test]
fn rtu_round_robin_distinct_units_on_one_transport(){
 let units=std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));let mut m=Memory::default();
 let a=m.declare("A",MemArea::Input,None,Value::Int(0)).unwrap();let b=m.declare("B",MemArea::Input,None,Value::Int(0)).unwrap();
 let (mut sa,wa)=link(&m,vec![a],vec![],Failure::Hold,Duration::from_secs(1)).unwrap();let (mut sb,wb)=link(&m,vec![b],vec![],Failure::Hold,Duration::from_secs(1)).unwrap();
 let map=Mapping{area:Area::Holding,address:0,format:Format::I16,low_word_first:false};
 let devices=vec![Device::new(1,vec![map],vec![],wa,Duration::from_millis(10),Duration::from_secs(1)).unwrap(),Device::new(2,vec![map],vec![],wb,Duration::from_millis(10),Duration::from_secs(1)).unwrap()];
 let mut bus=Bus::new(Rtu::new(Wire{units:units.clone()},19200,11).unwrap(),devices).unwrap();bus.poll_due().unwrap().unwrap();bus.poll_due().unwrap().unwrap();sa.read_inputs(&mut m).unwrap();sb.read_inputs(&mut m).unwrap();assert_eq!(*units.lock().unwrap(),vec![1,2]);assert_eq!(m.read(a).unwrap(),&Value::Int(1));assert_eq!(m.read(b).unwrap(),&Value::Int(2));
}

#[test]
fn stale_scan_output_is_masked_and_fault_is_latched(){
 let mut m=Memory::default();
 let i=m.declare("I",MemArea::Input,None,Value::Int(0)).unwrap();
 let q=m.declare("Q",MemArea::Db(1),None,Value::Int(7)).unwrap();
 let (mut scan,w)=link(&m,vec![i],vec![q],Failure::Fault,Duration::from_millis(20)).unwrap();
 scan.write_outputs(&m).unwrap();
 let epoch=w.epoch();assert_eq!(w.output().unwrap().values,vec![Value::Int(7)]);
 std::thread::sleep(Duration::from_millis(35));
 let stale=w.output().unwrap();assert!(!stale.enabled);assert_eq!(stale.values,vec![Value::Int(0)]);
 scan.write_outputs(&m).unwrap();w.failed(epoch).unwrap();w.publish(epoch,&[Value::Int(5)]).unwrap();
 assert!(scan.read_inputs(&mut m).is_err());
 scan.safe_outputs(&m).unwrap();let stopped=w.epoch();scan.safe_outputs(&m).unwrap();
 assert_ne!(stopped,w.epoch());assert!(!w.publish(stopped,&[Value::Int(2)]).unwrap());
}
