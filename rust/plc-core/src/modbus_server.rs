//! Mapped Modbus slave PDU handler and bounded TCP listener. No scan-thread sockets.
use crate::{memory::{Result,Value},exchange::{WorkerLink,Failure},modbus::{Area,Mapping,Format,Handshake,groups,encode,decode,crc16}};
use std::{collections::BTreeMap,io::{Read,Write},net::{TcpListener,TcpStream,SocketAddr},sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}},thread::{self,JoinHandle},time::{Duration,Instant}};
type Mb<T>=std::result::Result<T,u8>;
fn word(p:&[u8],i:usize)->u16{u16::from_be_bytes([p[i],p[i+1]])}
#[derive(Clone,Copy)]struct Region{input:bool,index:usize,offset:usize}
struct Session{ack:u16,stage:BTreeMap<usize,Value>,latch:Option<Vec<Value>>,at:Instant}
pub struct Slave{
 unit:u8,link:WorkerLink,inputs:Vec<Mapping>,outputs:Vec<Mapping>,regions:BTreeMap<(Area,u16),Region>,
 values:Vec<Value>,epoch:u64,owners:Vec<Option<(u64,Instant)>>,lease:Duration,handshake:Option<Handshake>,sessions:BTreeMap<u64,Session>,
}
impl Slave{
 pub fn new(unit:u8,link:WorkerLink,inputs:Vec<Mapping>,outputs:Vec<Mapping>,lease:Duration)->Result<Self>{
  if !(1..=247).contains(&unit)||lease<Duration::from_millis(10)||lease>Duration::from_secs(180){return Err("invalid Modbus slave configuration".into());}
  groups(&inputs.iter().map(|m|m.point()).collect::<Vec<_>>(),true)?;
  groups(&outputs.iter().map(|m|m.point()).collect::<Vec<_>>(),false)?;
  let (itypes,otypes)=link.types()?;if itypes.len()!=inputs.len()||otypes.len()!=outputs.len(){return Err("slave mapping length mismatch".into());}
  let mut regions=BTreeMap::new();
  for (is_input,maps,types) in [(true,&inputs,&itypes),(false,&outputs,&otypes)]{
   for (i,(&m,v)) in maps.iter().zip(types).enumerate(){
    if m.area.bits()&&!matches!(m.format,Format::Bool){return Err("bit mapping requires BOOL".into());}
    encode(m,&v.zero())?;
    for n in 0..m.point().words{if regions.insert((m.area,m.address+n),Region{input:is_input,index:i,offset:usize::from(n)}).is_some(){return Err("overlapping slave mapping".into());}}
   }
  }
  let epoch=link.epoch();Ok(Self{unit,link,inputs,outputs,regions,owners:vec![None;itypes.len()],values:itypes,epoch,lease,handshake:None,sessions:BTreeMap::new()})
 }
 pub fn with_handshake(mut self,h:Handshake)->Result<Self>{h.validate(self.inputs.iter().chain(&self.outputs).copied())?;self.handshake=Some(h);Ok(self)}
 pub fn unit(&self)->u8{self.unit}
 pub fn maintain(&mut self)->Result<()>{
  let now=self.link.epoch();
  if now!=self.epoch{self.epoch=now;for v in &mut self.values{*v=v.zero();}self.owners.fill(None);self.sessions.clear();}
  self.sessions.retain(|_,s|s.at.elapsed()<self.lease);
  let mut expired=false;let policy=self.link.failure_policy();
  for (i,owner) in self.owners.iter_mut().enumerate(){if owner.is_some_and(|(_,t)|t.elapsed()>=self.lease){*owner=None;if policy==Failure::Zero{self.values[i]=self.values[i].zero();}expired=true;}}
  if expired{match policy{Failure::Fault=>self.link.failed(self.epoch)?,Failure::Zero|Failure::Hold=>{self.link.publish(self.epoch,&self.values)?;}}}
  Ok(())
 }
 fn commit(&mut self,peer:u64,changes:&BTreeMap<usize,Value>)->Mb<()>{
  let mut staged=self.values.clone();
  for (&i,v) in changes{if self.owners[i].is_some_and(|(id,_)|id!=peer){return Err(6);}staged[i]=v.clone();}
  if !changes.is_empty(){
   if !self.link.publish(self.epoch,&staged).map_err(|_|4u8)?{return Err(6);}
   self.values=staged;let now=Instant::now();for &i in changes.keys(){self.owners[i]=Some((peer,now));}
  }Ok(())
 }
 fn session(&mut self,peer:u64)->Mb<&mut Session>{
  if !self.sessions.contains_key(&peer)&&self.sessions.len()>=32{return Err(6);}
  Ok(self.sessions.entry(peer).or_insert_with(||Session{ack:0,stage:BTreeMap::new(),latch:None,at:Instant::now()}))
 }
 fn execute(&mut self,peer:u64,p:&[u8])->Mb<Vec<u8>>{
  if p.is_empty()||p.len()>253{return Err(3);}
  self.maintain().map_err(|_|4u8)?;
  let f=*p.first().ok_or(3u8)?;
  if matches!(f,1..=4){
   if p.len()!=5{return Err(3);}
   let area=match f{1=>Area::Coil,2=>Area::Discrete,3=>Area::Holding,_=>Area::Input};
   let addr=word(p,1);let count=word(p,3);
   if count==0||count>if area.bits(){2000}else{125}||u32::from(addr)+u32::from(count)>65536{return Err(3);}
   let image=self.link.output().map_err(|_|4u8)?;
   let size=if area.bits(){usize::from(count).div_ceil(8)}else{usize::from(count)*2};
   let mut reply=vec![f,size as u8];reply.resize(size+2,0);
   for j in 0..count{
    if area==Area::Holding{if let Some(h)=self.handshake{
     let location=addr+j;
     if location==h.request||location==h.ack||h.ready==Some(location){
      let val=if h.ready==Some(location){u16::from(self.link.ready())}else{self.sessions.get(&peer).map_or(0,|s|s.ack)};
      let i=2+usize::from(j)*2;reply[i..i+2].copy_from_slice(&val.to_be_bytes());continue;
     }
    }}
    let r=self.regions.get(&(area,addr+j)).ok_or(2u8)?;
    let latched=self.sessions.get(&peer).and_then(|s|s.latch.as_ref());
    let (m,v)=if r.input{(self.inputs[r.index],&self.values[r.index])}else{(self.outputs[r.index],if image.enabled{latched.unwrap_or(&image.values).get(r.index).ok_or(4u8)?}else{image.values.get(r.index).ok_or(4u8)?})};
    let bytes=encode(m,v).map_err(|_|4u8)?;
    if area.bits(){if bytes[1]!=0{reply[2+usize::from(j)/8]|=1<<(j%8);}}
    else{let i=2+usize::from(j)*2;reply[i..i+2].copy_from_slice(&bytes[r.offset*2..r.offset*2+2]);}
   }
   return Ok(reply);
  }
  if !matches!(f,5|6|15|16){return Err(1);}
  if !self.link.ready(){return Err(4);}
  if p.len()<5{return Err(3);}
  let area=if f==5||f==15{Area::Coil}else{Area::Holding};let addr=word(p,1);
  let count=if matches!(f,5|6){if p.len()!=5{return Err(3);}1}else{
   let n=word(p,3);if n==0||n>if f==15{1968}else{123}{return Err(3);}
   let size=if f==15{usize::from(n).div_ceil(8)}else{usize::from(n)*2};
   if p.len()!=6+size||usize::from(p[5])!=size{return Err(3);}n
  };
  if u32::from(addr)+u32::from(count)>65536{return Err(2);}
  if f==5&&!matches!(word(p,3),0|0xff00){return Err(3);}
  if let Some(h)=self.handshake{if area==Area::Holding&&addr==h.request&&count==1{
   let seq=if f==6{word(p,3)}else{word(p,6)};if seq==0{return Err(3);}
   let (ack,changes)={let session=self.session(peer)?;(session.ack,session.stage.clone())};
   if seq==ack{return Ok(p[..5].to_vec());}
   let expected=if ack==65535{1}else{ack+1};
   if seq!=expected||changes.is_empty()&&!self.inputs.is_empty(){return Err(3);}
   let image=self.link.output().map_err(|_|4u8)?;
   self.commit(peer,&changes)?;
   let session=self.session(peer)?;session.ack=seq;session.stage.clear();session.latch=Some(image.values);session.at=Instant::now();
   return Ok(p[..5].to_vec());
  }}
  let mut changes=BTreeMap::new();let mut j=0;
  while j<count{
   let r=self.regions.get(&(area,addr+j)).ok_or(2u8)?;
   if !r.input{return Err(2);}
   let m=self.inputs[r.index];let width=m.point().words;
   if r.offset!=0||j+width>count{return Err(3);}
   let v=if f==5{Value::Bool(word(p,3)!=0)}
    else if f==15{Value::Bool(p[6+usize::from(j)/8]&(1<<(j%8))!=0)}
    else{let start=if f==6{3}else{6+usize::from(j)*2};decode(m,&p[start..start+usize::from(width)*2]).map_err(|_|3u8)?};
   if self.owners[r.index].is_some_and(|(id,_)|id!=peer){return Err(6);}
   changes.insert(r.index,v);j+=width;
  }
  if self.handshake.is_some(){let session=self.session(peer)?;session.stage.extend(changes);session.at=Instant::now();}else{self.commit(peer,&changes)?;}Ok(p[..5].to_vec())
 }
 pub fn pdu(&mut self,peer:u64,p:&[u8])->Vec<u8>{
  match self.execute(peer,p){Ok(v)=>v,Err(e)=>vec![p.first().copied().unwrap_or(0)|128,e]}
 }
 /// RTU frames with wrong unit, CRC, broadcast or invalid length are silently dropped.
 pub fn rtu(&mut self,frame:&[u8])->Option<Vec<u8>>{
  if !(4..=256).contains(&frame.len())||frame[0]!=self.unit{return None;}
  let n=frame.len();if crc16(&frame[..n-2])!=u16::from_le_bytes([frame[n-2],frame[n-1]]){return None;}
  let mut reply=vec![self.unit];reply.extend(self.pdu(0,&frame[1..n-2]));reply.extend(crc16(&reply).to_le_bytes());Some(reply)
 }
}
pub struct TcpServer{address:SocketAddr,stop:Arc<AtomicBool>,handle:Option<JoinHandle<()>>}
impl TcpServer{
 pub fn bind(address:SocketAddr,slave:Slave,max_clients:usize,timeout:Duration)->Result<Self>{
  if !(1..=32).contains(&max_clients)||timeout<Duration::from_millis(20)||timeout>Duration::from_secs(5){return Err("invalid slave listener configuration".into());}
  let listener=TcpListener::bind(address).map_err(|e|e.to_string())?;let address=listener.local_addr().map_err(|e|e.to_string())?;
  listener.set_nonblocking(true).map_err(|e|e.to_string())?;
  let stop=Arc::new(AtomicBool::new(false));let flag=stop.clone();let shared=Arc::new(Mutex::new(slave));
  let handle=thread::spawn(move||{
   let mut workers:Vec<JoinHandle<()>>=Vec::new();let mut peer=0u64;
   while !flag.load(Ordering::Acquire){
    let mut i=0;while i<workers.len(){if workers[i].is_finished(){let _=workers.swap_remove(i).join();}else{i+=1;}}
    if let Ok(mut s)=shared.lock(){let _=s.maintain();}
    match listener.accept(){Ok((stream,_))=>{if workers.len()>=max_clients{drop(stream);continue;}
      peer=peer.wrapping_add(1);let id=peer;let s=shared.clone();let f=flag.clone();
      workers.push(thread::spawn(move||{let _=serve(stream,s,id,f,timeout);}));
     },Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=>thread::sleep(Duration::from_millis(2)),Err(_)=>break}
   }
   flag.store(true,Ordering::Release);for w in workers{let _=w.join();}
  });
  Ok(Self{address,stop,handle:Some(handle)})
 }
 pub fn address(&self)->SocketAddr{self.address}
}
impl Drop for TcpServer{fn drop(&mut self){self.stop.store(true,Ordering::Release);if let Some(h)=self.handle.take(){let _=h.join();}}}
fn read(s:&mut TcpStream,mut b:&mut[u8],deadline:Instant)->Result<()>{
 while !b.is_empty(){let left=deadline.saturating_duration_since(Instant::now());if left.is_zero(){return Err("server deadline".into());}s.set_read_timeout(Some(left)).map_err(|e|e.to_string())?;let n=s.read(b).map_err(|e|e.to_string())?;if n==0{return Err("EOF".into());}b=&mut b[n..];}Ok(())
}
fn serve(mut stream:TcpStream,slave:Arc<Mutex<Slave>>,id:u64,stop:Arc<AtomicBool>,timeout:Duration)->Result<()>{
 stream.set_nonblocking(false).map_err(|e|e.to_string())?;
 stream.set_nodelay(true).map_err(|e|e.to_string())?;
 while !stop.load(Ordering::Acquire){
  let deadline=Instant::now()+timeout;let mut h=[0;7];read(&mut stream,&mut h,deadline)?;
  let len=word(&h,4)as usize;if h[2..4]!=[0,0]||!(2..=254).contains(&len){return Err("invalid MBAP".into());}
  let mut p=vec![0;len-1];read(&mut stream,&mut p,deadline)?;
  let response={let mut s=slave.lock().map_err(|_|"slave lock poisoned")?;if h[6]!=s.unit(){vec![p[0]|128,11]}else{s.pdu(id,&p)}};
  h[4..6].copy_from_slice(&((response.len()+1)as u16).to_be_bytes());
  let mut frame=h.to_vec();frame.extend(response);
  let mut n=0;while n<frame.len(){let left=deadline.saturating_duration_since(Instant::now());if left.is_zero(){return Err("server write deadline".into());}stream.set_write_timeout(Some(left)).map_err(|e|e.to_string())?;let k=stream.write(&frame[n..]).map_err(|e|e.to_string())?;if k==0{return Err("EOF".into());}n+=k;}
 }Ok(())
}
