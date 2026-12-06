//! Native version-1 JSON process-image protocol over TCP and UDP.
use crate::{exchange::{WorkerLink,Failure},memory::{Value,Result}};
use serde_json::{Value as J,Map,json};
use std::{collections::{BTreeMap,VecDeque,HashSet},io::{Read,Write},net::{SocketAddr,TcpListener,TcpStream,UdpSocket},sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}},thread::{self,JoinHandle},time::{Duration,Instant}};
pub const MAX_FRAME:usize=65536;
pub const MAX_UDP:usize=1200;
pub(crate) fn remaining(d:Instant)->Result<Duration>{let t=d.saturating_duration_since(Instant::now());if t.is_zero(){Err("I/O deadline".into())}else{Ok(t)}}
pub(crate) fn parse(b:&[u8])->Result<J>{
 if b.is_empty()||b.len()>MAX_FRAME{return Err("invalid JSON frame length".into());}
 // serde_json enforces recursion/number bounds; the visitor rejects
 // duplicate keys at every object level before any command is interpreted.
 let mut de=serde_json::Deserializer::from_slice(b);
 let Strict(v)=serde::Deserialize::deserialize(&mut de).map_err(|e|e.to_string())?;
 de.end().map_err(|e|e.to_string())?;
 if !v.is_object(){return Err("expected JSON object".into());}Ok(v)
}
struct Strict(J);
impl<'de> serde::Deserialize<'de> for Strict{
 fn deserialize<D:serde::Deserializer<'de>>(d:D)->std::result::Result<Self,D::Error>{
  use serde::de::{Visitor,MapAccess,SeqAccess,Error};
  struct V;
  impl<'de> Visitor<'de> for V{
   type Value=Strict;
   fn expecting(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{f.write_str("JSON with unique object keys")}
   fn visit_bool<E:Error>(self,v:bool)->std::result::Result<Strict,E>{Ok(Strict(J::Bool(v)))}
   fn visit_i64<E:Error>(self,v:i64)->std::result::Result<Strict,E>{Ok(Strict(J::from(v)))}
   fn visit_u64<E:Error>(self,v:u64)->std::result::Result<Strict,E>{Ok(Strict(J::from(v)))}
   fn visit_f64<E:Error>(self,v:f64)->std::result::Result<Strict,E>{serde_json::Number::from_f64(v).map(|n|Strict(J::Number(n))).ok_or_else(||E::custom("nonfinite number"))}
   fn visit_str<E:Error>(self,v:&str)->std::result::Result<Strict,E>{Ok(Strict(J::String(v.into())))}
   fn visit_string<E:Error>(self,v:String)->std::result::Result<Strict,E>{Ok(Strict(J::String(v)))}
   fn visit_unit<E:Error>(self)->std::result::Result<Strict,E>{Ok(Strict(J::Null))}
   fn visit_none<E:Error>(self)->std::result::Result<Strict,E>{Ok(Strict(J::Null))}
   fn visit_seq<A:SeqAccess<'de>>(self,mut a:A)->std::result::Result<Strict,A::Error>{let mut v=Vec::new();while let Some(Strict(x))=a.next_element()?{v.push(x);}Ok(Strict(J::Array(v)))}
   fn visit_map<A:MapAccess<'de>>(self,mut a:A)->std::result::Result<Strict,A::Error>{
    let mut m=Map::new();while let Some((k,Strict(v)))=a.next_entry::<String,Strict>()?{if m.insert(k,v).is_some(){return Err(A::Error::custom("duplicate JSON key"));}}Ok(Strict(J::Object(m)))
   }
  }d.deserialize_any(V)
 }
}
pub(crate) fn bytes(v:&J,limit:usize)->Result<Vec<u8>>{let b=serde_json::to_vec(v).map_err(|e|e.to_string())?;if b.len()>limit{return Err("I/O frame too large".into());}Ok(b)}
fn encode(v:&Value)->Result<J>{Ok(match v{Value::Bool(x)=>json!(x),Value::Byte(x)=>json!(x),Value::SInt(x)=>json!(x),Value::LInt(x)=>json!(x),Value::ULInt(x)=>json!(x),Value::String(x) if x.len()<=254&&!x.contains('\0')=>json!(x),Value::Int(x)=>json!(x),Value::DInt(x)=>json!(x),Value::Time(x)=>json!(x),Value::Real(x) if x.is_finite()=>json!(x),Value::LReal(x) if x.is_finite()=>json!(x),_=>return Err("unsupported I/O scalar".into())})}
fn decode(j:&J,ty:&Value)->Result<Value>{
 let n=||j.as_i64().ok_or("expected integer".to_string());let f=||j.as_f64().filter(|n|n.is_finite()).ok_or("expected finite number".to_string());
 Ok(match ty{Value::Bool(_)=>Value::Bool(j.as_bool().ok_or("expected BOOL")?),Value::Byte(_)=>Value::Byte(u8::try_from(n()?).map_err(|_|"BYTE range")?),Value::SInt(_)=>Value::SInt(i8::try_from(n()?).map_err(|_|"SINT range")?),Value::LInt(_)=>Value::LInt(n()?),Value::ULInt(_)=>Value::ULInt(j.as_u64().ok_or("ULINT range")?),Value::String(_)=>Value::String(j.as_str().filter(|s|s.len()<=254&&!s.contains('\0')).ok_or("STRING range")?.into()),Value::Int(_)=>Value::Int(i16::try_from(n()?).map_err(|_|"INT range")?),Value::DInt(_)=>Value::DInt(i32::try_from(n()?).map_err(|_|"DINT range")?),Value::Time(_)=>Value::Time(n()?),Value::Real(_)=>{let x=f()? as f32;if !x.is_finite(){return Err("REAL range".into());}Value::Real(x)},Value::LReal(_)=>Value::LReal(f()?)})
}
fn names(n:&[String],len:usize)->Result<()>{
 let mut set=HashSet::new();if n.len()!=len||n.len()>128||n.iter().any(|s|s.is_empty()||s.len()>64||!set.insert(s)){return Err("invalid channel mapping".into());}Ok(())
}
fn pack(n:&[String],v:&[Value])->Result<J>{if n.len()!=v.len(){return Err("channel count mismatch".into());}let mut map=Map::new();for (n,v) in n.iter().zip(v){map.insert(n.clone(),encode(v)?);}Ok(J::Object(map))}
fn read(s:&mut TcpStream,mut b:&mut[u8],d:Instant)->Result<()>{while !b.is_empty(){s.set_read_timeout(Some(remaining(d)?)).map_err(|e|e.to_string())?;let n=s.read(b).map_err(|e|e.to_string())?;if n==0{return Err("TCP EOF".into());}b=&mut b[n..];}Ok(())}
fn write(s:&mut TcpStream,mut b:&[u8],d:Instant)->Result<()>{while !b.is_empty(){s.set_write_timeout(Some(remaining(d)?)).map_err(|e|e.to_string())?;let n=s.write(b).map_err(|e|e.to_string())?;if n==0{return Err("TCP write EOF".into());}b=&b[n..];}Ok(())}
fn read_frame(s:&mut TcpStream,d:Instant)->Result<J>{let mut h=[0;4];read(s,&mut h,d)?;let n=u32::from_be_bytes(h)as usize;if n==0||n>MAX_FRAME{return Err("invalid TCP frame length".into());}let mut b=vec![0;n];read(s,&mut b,d)?;parse(&b)}
fn write_frame(s:&mut TcpStream,v:&J,d:Instant)->Result<()>{let b=bytes(v,MAX_FRAME)?;write(s,&(b.len()as u32).to_be_bytes(),d)?;write(s,&b,d)}
pub trait Transport:Send{fn exchange(&mut self,request:&J,deadline:Instant)->Result<J>;}
pub struct TcpClient{address:SocketAddr,socket:Option<TcpStream>}
impl TcpClient{pub fn new(address:SocketAddr)->Self{Self{address,socket:None}}}
impl Transport for TcpClient{fn exchange(&mut self,v:&J,d:Instant)->Result<J>{
 let r=(||{if self.socket.is_none(){let s=TcpStream::connect_timeout(&self.address,remaining(d)?).map_err(|e|e.to_string())?;s.set_nodelay(true).map_err(|e|e.to_string())?;self.socket=Some(s);}let s=self.socket.as_mut().ok_or("no TCP socket")?;write_frame(s,v,d)?;read_frame(s,d)})();if r.is_err(){self.socket=None;}r
}}
pub struct UdpClient{socket:UdpSocket}
impl UdpClient{pub fn new(address:SocketAddr)->Result<Self>{let s=UdpSocket::bind(if address.is_ipv4(){"0.0.0.0:0"}else{"[::]:0"}).map_err(|e|e.to_string())?;s.connect(address).map_err(|e|e.to_string())?;Ok(Self{socket:s})}}
impl Transport for UdpClient{fn exchange(&mut self,v:&J,d:Instant)->Result<J>{
 let b=bytes(v,MAX_UDP)?;let mut buf=[0;MAX_UDP+1];
 for retry in 0..3{
  let span=remaining(d)?/(3-retry);let end=Instant::now()+span;
  self.socket.set_write_timeout(Some(remaining(end)?)).map_err(|e|e.to_string())?;
  self.socket.send(&b).map_err(|e|e.to_string())?;
  while let Ok(left)=remaining(end){
   self.socket.set_read_timeout(Some(left)).map_err(|e|e.to_string())?;
   match self.socket.recv(&mut buf){Ok(n)=>{if n>MAX_UDP{return Err("oversized UDP reply".into());}let r=parse(&buf[..n])?;if r["session"]==v["session"]&&r["ack"]==v["seq"]{return Ok(r);}},
    Err(e) if matches!(e.kind(),std::io::ErrorKind::TimedOut|std::io::ErrorKind::WouldBlock)=>break,Err(e)=>return Err(e.to_string())}
  }
 }Err("UDP acknowledgement timeout".into())
}}
fn session()->Result<String>{let mut b=[0u8;16];getrandom::getrandom(&mut b).map_err(|e|e.to_string())?;Ok(b.iter().map(|n|format!("{n:02x}")).collect())}
pub struct Client<T>{transport:T,link:WorkerLink,inputs:Vec<String>,outputs:Vec<String>,types:Vec<Value>,session:String,seq:u64,armed:Option<u64>,period:Duration,timeout:Duration}
impl<T:Transport> Client<T>{
 pub fn new(transport:T,link:WorkerLink,inputs:Vec<String>,outputs:Vec<String>,period:Duration,timeout:Duration)->Result<Self>{
  let (it,ot)=link.types()?;names(&inputs,it.len())?;names(&outputs,ot.len())?;
  if period<Duration::from_millis(5)||period>Duration::from_secs(60)||timeout<Duration::from_millis(20)||timeout>Duration::from_secs(5){return Err("invalid I/O timing".into());}
  Ok(Self{transport,link,inputs,outputs,types:it,session:session()?,seq:0,armed:None,period,timeout})
 }
 pub fn poll(&mut self)->Result<()>{
  let image=self.link.output()?;let epoch=image.epoch;
  let enabled=image.enabled&&self.armed==Some(epoch);
  let r=(||{
   self.seq=self.seq.checked_add(1).ok_or("sequence exhausted")?;
   let vals:Vec<_>=image.values.iter().map(|v|if enabled{v.clone()}else{v.zero()}).collect();
   let request=json!({"version":1,"session":self.session,"seq":self.seq,"outputs_enabled":enabled,"lease_ms":(self.period.as_millis()*3).max(self.timeout.as_millis()*2),"outputs":pack(&self.outputs,&vals)?});
   let reply=self.transport.exchange(&request,Instant::now()+self.timeout)?;
   if reply["version"].as_u64()!=Some(1)||reply["session"]!=request["session"]||reply["ack"].as_u64()!=Some(self.seq)||reply["ready"].as_bool()!=Some(true){return Err("invalid I/O acknowledgement".into());}
   let vals=self.inputs.iter().zip(&self.types).map(|(n,t)|decode(reply["inputs"].get(n).ok_or("missing input channel")?,t)).collect::<Result<Vec<_>>>()?;
   if !self.link.publish(epoch,&vals)?{return Err("stale I/O generation".into());}Ok(())
  })();
  if r.is_ok(){self.armed=Some(epoch);}else{self.armed=None;self.seq=0;self.session=session()?;let _=self.link.failed(epoch);}r
 }
 pub fn spawn(mut self)->Worker where T:'static{Worker::start(move|stop|{while !stop.load(Ordering::Acquire){let start=Instant::now();let ok=self.poll().is_ok();let delay=if ok{self.period}else{self.period.max(Duration::from_millis(200))};while !stop.load(Ordering::Acquire)&&start.elapsed()<delay{thread::sleep(Duration::from_millis(2));}}})}
}
struct Peer{seq:u64,request:J,reply:J,epoch:u64,expires:Instant}
pub struct Server{link:WorkerLink,inputs:Vec<String>,outputs:Vec<String>,values:Vec<Value>,peers:BTreeMap<String,Peer>,retired:VecDeque<String>,owners:Vec<Option<(String,Instant)>>,epoch:u64,lease:Duration,max:usize}
impl Server{
 pub fn new(link:WorkerLink,inputs:Vec<String>,outputs:Vec<String>,lease:Duration,max:usize)->Result<Self>{
  let (it,ot)=link.types()?;names(&inputs,it.len())?;names(&outputs,ot.len())?;
  if !(1..=32).contains(&max)||lease<Duration::from_millis(10)||lease>Duration::from_secs(180){return Err("invalid server lease/client limit".into());}
  let epoch=link.epoch();Ok(Self{link,inputs,outputs,owners:vec![None;it.len()],values:it,peers:BTreeMap::new(),retired:VecDeque::new(),epoch,lease,max})
 }
 pub fn maintain(&mut self){
  let epoch=self.link.epoch();if epoch!=self.epoch{self.epoch=epoch;self.owners.fill(None);for v in &mut self.values{*v=v.zero();}}
  let now=Instant::now();let expired:Vec<_>=self.peers.iter().filter(|(_,p)|p.expires<=now).map(|(k,_)|k.clone()).collect();
  for k in expired{self.peers.remove(&k);self.retired.push_back(k.clone());if self.retired.len()>128{self.retired.pop_front();}
  }
  let mut changed=false;let policy=self.link.failure_policy();for (i,owner) in self.owners.iter_mut().enumerate(){if owner.as_ref().is_some_and(|(_,until)|*until<=now){*owner=None;if policy==Failure::Zero{self.values[i]=self.values[i].zero();}changed=true;}}if changed{match policy{Failure::Fault=>{let _=self.link.failed(self.epoch);},Failure::Zero|Failure::Hold=>{let _=self.link.publish(self.epoch,&self.values);}}}
 }
 pub fn exchange(&mut self,v:J,limit:usize)->Result<J>{
  let object=v.as_object().ok_or("expected request object")?;
  const FIELDS:[&str;6]=["version","session","seq","outputs_enabled","lease_ms","outputs"];
  if object.len()!=FIELDS.len()||object.keys().any(|k|!FIELDS.contains(&k.as_str())){return Err("invalid request fields".into());}
  self.maintain();let id=v["session"].as_str().ok_or("missing session")?.to_owned();
  let seq=v["seq"].as_u64().filter(|x|*x>0).ok_or("invalid sequence")?;
  let enable=v["outputs_enabled"].as_bool().ok_or("missing enable")?;
  let lease=v["lease_ms"].as_u64().filter(|x|(1..=180000).contains(x)).ok_or("invalid lease")?;
  if v["version"].as_u64()!=Some(1)||id.len()!=32||!id.bytes().all(|b|b.is_ascii_hexdigit())||self.retired.contains(&id){return Err("invalid or retired session".into());}
  if let Some(p)=self.peers.get(&id){
   if seq==p.seq{if p.request==v&&p.epoch==self.epoch{return Ok(p.reply.clone());}return Err("changed or stale duplicate".into());}
   if p.seq.checked_add(1)!=Some(seq){return Err("out-of-order sequence".into());}
  }else if seq!=1||enable||self.peers.len()>=self.max{return Err("new session requires disabled sequence 1 or capacity exceeded".into());}
  let map=v["outputs"].as_object().ok_or("missing output map")?;if map.len()>128{return Err("too many channels".into());}
  if !self.link.ready()&&!map.is_empty(){return Err("CPU fault: writes disabled".into());}
  let mut staged=self.values.clone();let mut touched=Vec::new();
  if !map.is_empty(){
   for (n,j) in map{let i=self.inputs.iter().position(|x|x==n).ok_or("unknown writable channel")?;if self.owners[i].as_ref().is_some_and(|(x,_)|x!=&id){return Err("input tag owned by another session".into());}let x=decode(j,&self.values[i])?;staged[i]=if enable{x}else{x.zero()};touched.push(i);}
  }
  let image=self.link.output()?;if image.epoch!=self.epoch{return Err("CPU generation changed".into());}
  let reply=json!({"version":1,"session":id,"ack":seq,"ready":self.link.ready(),"outputs_enabled":image.enabled,"inputs":pack(&self.outputs,&image.values)?});
  bytes(&reply,limit)?; // validate response before committing inputs
  if !map.is_empty(){if !self.link.publish(self.epoch,&staged)?{return Err("stale I/O generation".into());}self.values=staged;let until=Instant::now()+self.lease.min(Duration::from_millis(lease));for i in touched{self.owners[i]=Some((id.clone(),until));}}
  self.peers.insert(id,Peer{seq,request:v,reply:reply.clone(),epoch:self.epoch,expires:Instant::now()+self.lease.min(Duration::from_millis(lease))});Ok(reply)
 }
}
pub struct Worker{stop:Arc<AtomicBool>,handle:Option<JoinHandle<()>>}
impl Worker{pub(crate) fn start(f:impl FnOnce(Arc<AtomicBool>)+Send+'static)->Self{let stop=Arc::new(AtomicBool::new(false));let flag=stop.clone();Self{stop,handle:Some(thread::spawn(move||f(flag)))}}}
impl Drop for Worker{fn drop(&mut self){self.stop.store(true,Ordering::Release);if let Some(h)=self.handle.take(){let _=h.join();}}}
pub struct Listener{pub address:SocketAddr,_worker:Worker}
impl Listener{
 pub fn tcp(address:SocketAddr,server:Server,max:usize,timeout:Duration)->Result<Self>{
  if !(1..=32).contains(&max)||timeout<Duration::from_millis(20)||timeout>Duration::from_secs(5){return Err("invalid listener limits".into());}
  let l=TcpListener::bind(address).map_err(|e|e.to_string())?;let address=l.local_addr().map_err(|e|e.to_string())?;l.set_nonblocking(true).map_err(|e|e.to_string())?;
  let server=Arc::new(Mutex::new(server));
  let worker=Worker::start(move|stop|{let mut threads:Vec<JoinHandle<()>>=Vec::new();while !stop.load(Ordering::Acquire){
   let mut i=0;while i<threads.len(){if threads[i].is_finished(){let _=threads.swap_remove(i).join();}else{i+=1;}}
   if let Ok(mut s)=server.lock(){s.maintain();}
   match l.accept(){Ok((mut stream,_))=>{if threads.len()>=max{continue;}let server=server.clone();let flag=stop.clone();threads.push(thread::spawn(move||{
    if stream.set_nonblocking(false).is_err()||stream.set_nodelay(true).is_err(){return;}
    while !flag.load(Ordering::Acquire){let d=Instant::now()+timeout;let Ok(v)=read_frame(&mut stream,d)else{break;};
     let reply=server.lock().map_err(|_|"lock poisoned".to_owned()).and_then(|mut s|s.exchange(v,MAX_FRAME));let Ok(reply)=reply else{break;};if write_frame(&mut stream,&reply,d).is_err(){break;}
    }
   }));},Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=>thread::sleep(Duration::from_millis(2)),Err(_)=>break}
  }stop.store(true,Ordering::Release);for t in threads{let _=t.join();}});
  Ok(Self{address,_worker:worker})
 }
 pub fn udp(address:SocketAddr,mut server:Server)->Result<Self>{
  let s=UdpSocket::bind(address).map_err(|e|e.to_string())?;let address=s.local_addr().map_err(|e|e.to_string())?;
  s.set_read_timeout(Some(Duration::from_millis(20))).map_err(|e|e.to_string())?;s.set_write_timeout(Some(Duration::from_millis(20))).map_err(|e|e.to_string())?;
  let worker=Worker::start(move|stop|{let mut b=[0;MAX_UDP+1];while !stop.load(Ordering::Acquire){server.maintain();
   match s.recv_from(&mut b){Ok((n,peer)) if n<=MAX_UDP=>{if let Ok(r)=parse(&b[..n]).and_then(|v|server.exchange(v,MAX_UDP)).and_then(|v|bytes(&v,MAX_UDP)){let _=s.send_to(&r,peer);}},Ok(_)=>{},Err(e) if matches!(e.kind(),std::io::ErrorKind::TimedOut|std::io::ErrorKind::WouldBlock)=>{},Err(_)=>break}
  }});
  Ok(Self{address,_worker:worker})
 }
}

#[cfg(test)]
mod strict_tests{
 use super::*;
 #[test]fn duplicate_and_oversize_rejection(){
  for b in [br#"{"seq":1,"seq":2}"#.as_slice(),br#"{"outputs":{"x":1,"x":2}}"#.as_slice(),br#"{"x":1,"\u0078":2}"#.as_slice(),br#"{} {}"#.as_slice(),b"[]",b"\xff"]{assert!(parse(b).is_err());}
  let mut b=b"{}".to_vec();b.resize(MAX_FRAME,b' ');assert!(parse(&b).is_ok());b.push(b' ');assert!(parse(&b).is_err());
  let depth=format!("{{\"x\":{}0{}}}","[".repeat(256),"]".repeat(256));assert!(parse(depth.as_bytes()).is_err());
  assert_eq!(parse(br#"{"x":[true,null,-1,18446744073709551615,1.5]}"#).unwrap()["x"][3].as_u64(),Some(u64::MAX));
 }
}

#[cfg(test)]
mod scalar_codec_tests {
    use super::*;
    #[test]
    fn all_scalar_variants_roundtrip() {
        for v in [
            Value::Bool(true), Value::Byte(u8::MAX), Value::SInt(i8::MIN),
            Value::Int(i16::MIN), Value::DInt(i32::MAX), Value::LInt(i64::MIN),
            Value::ULInt(u64::MAX), Value::Real(1.25), Value::LReal(-2.5),
            Value::Time(1234), Value::String("motor \u{03a9}".into()),
        ] {
            let encoded = encode(&v).unwrap();
            assert_eq!(decode(&encoded, &v.zero()).unwrap(), v);
        }
    }
    #[test]
    fn scalar_codec_preserves_validation() {
        assert!(decode(&json!(256), &Value::Byte(0)).is_err());
        assert!(decode(&json!(128), &Value::SInt(0)).is_err());
        assert!(decode(&json!(-1), &Value::ULInt(0)).is_err());
        assert!(decode(&json!(1e100), &Value::Real(0.0)).is_err());
        assert!(decode(&json!("x".repeat(255)), &Value::String(String::new())).is_err());
        assert!(decode(&json!("a\0b"), &Value::String(String::new())).is_err());
        assert!(decode(&json!(1), &Value::Bool(false)).is_err());
        assert!(encode(&Value::Real(f32::INFINITY)).is_err());
        assert!(encode(&Value::LReal(f64::NAN)).is_err());
        assert!(encode(&Value::String("a\0b".into())).is_err());
    }
}
