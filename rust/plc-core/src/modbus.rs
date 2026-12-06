//! Native grouped Modbus register transactions. No gaps are written or read.
use crate::{memory::Result,exchange::WorkerLink,memory::Value};
use std::{io::{Read,Write},net::{SocketAddr,TcpStream},time::{Duration,Instant},sync::{Arc,atomic::{AtomicBool,Ordering}},thread::{self,JoinHandle}};
#[derive(Clone,Copy,Debug,PartialEq,Eq,PartialOrd,Ord)]
pub enum Area{Holding,Input,Coil,Discrete}
impl Area{pub fn bits(self)->bool{matches!(self,Self::Coil|Self::Discrete)} pub fn read_function(self)->u8{match self{Self::Coil=>1,Self::Discrete=>2,Self::Holding=>3,Self::Input=>4}}}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Point{pub area:Area,pub address:u16,pub words:u16}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Group{pub area:Area,pub address:u16,pub count:u16,pub points:Vec<usize>}
pub fn groups(points:&[Point],write:bool)->Result<Vec<Group>>{
 if points.len()>128{return Err("too many Modbus points".into());}
 let mut order:Vec<_>=(0..points.len()).collect();
 order.sort_by_key(|&i|(points[i].area,points[i].address));
 let mut out:Vec<Group>=Vec::new();let mut previous:Option<(Area,u32)>=None;
 for i in order{let p=points[i];let max=if p.area.bits(){if write{1968}else{2000}}else if write{123}else{125};let end=u32::from(p.address)+u32::from(p.words);
  if p.words==0||p.words>max||end>65536||write&&!matches!(p.area,Area::Holding|Area::Coil){return Err("invalid Modbus point".into());}
  if previous.is_some_and(|(a,e)|a==p.area&&u32::from(p.address)<e){return Err("overlapping Modbus points".into());}
  previous=Some((p.area,end));
  if let Some(g)=out.last_mut(){if g.area==p.area&&u32::from(g.address)+u32::from(g.count)==u32::from(p.address)&&g.count+p.words<=max{g.count+=p.words;g.points.push(i);continue;}}
  out.push(Group{area:p.area,address:p.address,count:p.words,points:vec![i]});
 }Ok(out)
}
pub trait Transport{fn request(&mut self,unit:u8,pdu:&[u8],deadline:Instant)->Result<Vec<u8>>;}
fn left(deadline:Instant)->Result<Duration>{let d=deadline.saturating_duration_since(Instant::now());if d.is_zero(){Err("Modbus deadline exceeded".into())}else{Ok(d)}}
pub struct Tcp{address:SocketAddr,stream:Option<TcpStream>,tx:u16}
impl Tcp{pub fn new(address:SocketAddr)->Self{Self{address,stream:None,tx:0}}}
fn exact(s:&mut TcpStream,mut data:&mut [u8],deadline:Instant)->Result<()>{while !data.is_empty(){s.set_read_timeout(Some(left(deadline)?)).map_err(|e|e.to_string())?;let n=s.read(data).map_err(|e|e.to_string())?;if n==0{return Err("Modbus TCP EOF".into());}data=&mut data[n..];}Ok(())}
impl Transport for Tcp{
 fn request(&mut self,unit:u8,pdu:&[u8],deadline:Instant)->Result<Vec<u8>>{
  if !(1..=247).contains(&unit)||pdu.is_empty()||pdu.len()>253{return Err("invalid Modbus request".into());}
  let result:Result<Vec<u8>>=(||{if self.stream.is_none(){self.stream=Some(TcpStream::connect_timeout(&self.address,left(deadline)?).map_err(|e|e.to_string())?);}
   let s=self.stream.as_mut().ok_or("no Modbus socket")?;self.tx=self.tx.wrapping_add(1);
   let mut frame=Vec::with_capacity(pdu.len()+7);frame.extend(self.tx.to_be_bytes());frame.extend([0,0]);frame.extend(((pdu.len()+1)as u16).to_be_bytes());frame.push(unit);frame.extend(pdu);
   let mut sent=0;while sent<frame.len(){s.set_write_timeout(Some(left(deadline)?)).map_err(|e|e.to_string())?;let n=s.write(&frame[sent..]).map_err(|e|e.to_string())?;if n==0{return Err("Modbus TCP write EOF".into());}sent+=n;}
   let mut h=[0;7];exact(s,&mut h,deadline)?;let len=u16::from_be_bytes([h[4],h[5]])as usize;
   if h[..2]!=self.tx.to_be_bytes()||h[2..4]!=[0,0]||h[6]!=unit||!(2..=254).contains(&len){return Err("invalid Modbus TCP header".into());}
   let mut reply=vec![0;len-1];exact(s,&mut reply,deadline)?;Ok(reply)
  })();if result.is_err(){self.stream=None;}let reply=result?;if let Err(e)=check_reply(pdu,&reply){if !(reply.len()==2&&reply[0]==(pdu[0]|128)){self.stream=None;}return Err(e);}Ok(reply)
 }
}
pub(crate) fn check_reply(pdu:&[u8],reply:&[u8])->Result<()>{
 let f=*pdu.first().ok_or("empty Modbus request")?;
 if pdu.len()>253||reply.is_empty()||reply.len()>253{return Err("invalid Modbus PDU length".into());}
 if reply[0]==(f|128)&&reply.len()==2{return Err(format!("Modbus exception {}",reply[1]));}
 if reply[0]!=f{return Err("Modbus function mismatch".into());}
 match f{
  1..=4=>{
   if pdu.len()!=5{return Err("invalid read request".into());}
   let n=usize::from(u16::from_be_bytes([pdu[3],pdu[4]]));
   if n==0||n>if f<=2{2000}else{125}{return Err("invalid read quantity".into());}
   let bytes=if f<=2{n.div_ceil(8)}else{n*2};
   if reply.len()!=bytes+2||usize::from(reply[1])!=bytes{return Err("invalid read response byte count".into());}
  },
  5|6|15|16=>{if pdu.len()<5||reply!=&pdu[..5]{return Err("invalid write acknowledgement".into());}},
  _=>{}
 }Ok(())
}
pub fn crc16(data:&[u8])->u16{let mut crc=0xffff;for b in data{crc^=u16::from(*b);for _ in 0..8{crc=if crc&1!=0{(crc>>1)^0xa001}else{crc>>1};}}crc}
/// Serial adapter must implement bounded write/read of one complete RTU response.
/// A single Rtu owns one adapter and serializes all unit transactions.
pub trait RtuWire{fn exchange(&mut self,request:&[u8],deadline:Instant)->Result<Vec<u8>>;}
pub struct Rtu<W>{wire:W,gap:Duration,last:Option<Instant>}
impl<W:RtuWire> Rtu<W>{pub fn new(wire:W,baud:u32,bits:u8)->Result<Self>{if !(1200..=1_000_000).contains(&baud)||!(10..=12).contains(&bits){return Err("invalid RTU line timing".into());}Ok(Self{wire,gap:if baud>19200{Duration::from_micros(1750)}else{Duration::from_secs_f64(3.5*f64::from(bits)/f64::from(baud))},last:None})}}
impl<W:RtuWire> Transport for Rtu<W>{fn request(&mut self,unit:u8,pdu:&[u8],deadline:Instant)->Result<Vec<u8>>{
 if !(1..=247).contains(&unit)||pdu.is_empty()||pdu.len()>253{return Err("invalid RTU request".into());}
 if let Some(t)=self.last{let wait=self.gap.saturating_sub(t.elapsed());if wait>=left(deadline)?{return Err("RTU gap exceeds deadline".into());}thread::sleep(wait);}
 let mut req=vec![unit];req.extend(pdu);req.extend(crc16(&req).to_le_bytes());
 let reply=self.wire.exchange(&req,deadline);self.last=Some(Instant::now());let reply=reply?;
 if !(4..=256).contains(&reply.len())||reply[0]!=unit{return Err("invalid RTU frame/unit".into());}
 let n=reply.len();if crc16(&reply[..n-2])!=u16::from_le_bytes([reply[n-2],reply[n-1]]){return Err("RTU CRC mismatch".into());}
 let body=reply[1..n-2].to_vec();check_reply(pdu,&body)?;Ok(body)
}}
#[derive(Clone,Copy,Debug)]
pub enum Format{U16,I16,I32,F32,Bool,I8,U8,I64,U64,F64,Bcd16,Bcd32,String(u16)}
impl Format{fn words(self)->u16{match self{Self::U16|Self::I16|Self::Bool|Self::I8|Self::U8|Self::Bcd16=>1,Self::I32|Self::F32|Self::Bcd32=>2,Self::I64|Self::U64|Self::F64=>4,Self::String(n)=>n}}}
#[derive(Clone,Copy,Debug)]
pub struct Mapping{pub area:Area,pub address:u16,pub format:Format,pub low_word_first:bool}
impl Mapping{pub(crate) fn point(self)->Point{Point{area:self.area,address:self.address,words:self.format.words()}}}
fn reverse_words(b:&mut [u8]){let n=b.len()/2;for i in 0..n/2{let j=n-1-i;b.swap(i*2,j*2);b.swap(i*2+1,j*2+1);}}
fn bcd_encode(mut n:u32,digits:u32)->Result<u32>{let mut b=0;for i in 0..digits{b|=(n%10)<<(i*4);n/=10;}if n!=0{return Err("BCD range".into());}Ok(b)}
fn bcd_decode(mut n:u32,digits:u32)->Result<i32>{let mut v=0;for i in 0..digits{let digit=n&15;if digit>9{return Err("invalid BCD digit".into());}v+=digit*10u32.pow(i);n>>=4;}Ok(v as i32)}
pub(crate) fn encode(m:Mapping,v:&Value)->Result<Vec<u8>>{
 let mut b=match (m.format,v){
  (Format::Bool,Value::Bool(b))=>vec![0,u8::from(*b)],
  (Format::I8,Value::SInt(n))=>i16::from(*n).to_be_bytes().to_vec(),
  (Format::U8,Value::Byte(n))=>vec![0,*n],
  (Format::U16,Value::DInt(n))=>u16::try_from(*n).map_err(|_|"U16 range")?.to_be_bytes().to_vec(),
  (Format::I16,Value::Int(n))=>n.to_be_bytes().to_vec(),
  (Format::I32,Value::DInt(n))=>n.to_be_bytes().to_vec(),
  (Format::I64,Value::LInt(n))=>n.to_be_bytes().to_vec(),
  (Format::U64,Value::ULInt(n))=>n.to_be_bytes().to_vec(),
  (Format::F32,Value::Real(n)) if n.is_finite()=>n.to_be_bytes().to_vec(),
  (Format::F64,Value::LReal(n)) if n.is_finite()=>n.to_be_bytes().to_vec(),
  (Format::Bcd16,Value::DInt(n))=> (bcd_encode(u32::try_from(*n).map_err(|_|"BCD range")?,4)? as u16).to_be_bytes().to_vec(),
  (Format::Bcd32,Value::DInt(n))=>bcd_encode(u32::try_from(*n).map_err(|_|"BCD range")?,8)?.to_be_bytes().to_vec(),
  (Format::String(n),Value::String(s)) if n>0&&n<=123&&s.len()<=usize::from(n)*2&&!s.contains('\0')&&!m.low_word_first=>{let mut b=vec![0;usize::from(n)*2];b[..s.len()].copy_from_slice(s.as_bytes());b},
  _=>return Err("Modbus output type or range mismatch".into())};
 if m.low_word_first{reverse_words(&mut b);}Ok(b)
}
pub(crate) fn decode(m:Mapping,b:&[u8])->Result<Value>{
 if b.len()!=usize::from(m.format.words())*2||b.is_empty()||b.len()>246{return Err("invalid Modbus value width".into());}
 let mut a=b.to_vec();if m.low_word_first{reverse_words(&mut a);}
 Ok(match m.format{
 Format::Bool=>match u16::from_be_bytes([a[0],a[1]]){0=>Value::Bool(false),1=>Value::Bool(true),_=>return Err("invalid BOOL register".into())},
 Format::I8=>Value::SInt(i8::try_from(i16::from_be_bytes([a[0],a[1]])).map_err(|_|"I8 range")?),
 Format::U8=>Value::Byte(u8::try_from(u16::from_be_bytes([a[0],a[1]])).map_err(|_|"U8 range")?),
 Format::U16=>Value::DInt(i32::from(u16::from_be_bytes([a[0],a[1]]))),
 Format::I16=>Value::Int(i16::from_be_bytes([a[0],a[1]])),
 Format::I32=>Value::DInt(i32::from_be_bytes(a.try_into().map_err(|_|"I32 width")?)),
 Format::I64=>Value::LInt(i64::from_be_bytes(a.try_into().map_err(|_|"I64 width")?)),
 Format::U64=>Value::ULInt(u64::from_be_bytes(a.try_into().map_err(|_|"U64 width")?)),
 Format::F32=>{let n=f32::from_be_bytes(a.try_into().map_err(|_|"F32 width")?);if !n.is_finite(){return Err("nonfinite Modbus REAL".into());}Value::Real(n)},
 Format::F64=>{let n=f64::from_be_bytes(a.try_into().map_err(|_|"F64 width")?);if !n.is_finite(){return Err("nonfinite Modbus LREAL".into());}Value::LReal(n)},
 Format::Bcd16=>Value::DInt(bcd_decode(u32::from(u16::from_be_bytes([a[0],a[1]])),4)?),
 Format::Bcd32=>Value::DInt(bcd_decode(u32::from_be_bytes(a.try_into().map_err(|_|"BCD32 width")?),8)?),
 Format::String(n)=>{if n>123||m.low_word_first{return Err("unsupported STRING layout".into());}let end=a.iter().position(|x|*x==0).unwrap_or(a.len());if a[end..].iter().any(|x|*x!=0){return Err("invalid STRING padding".into());}Value::String(std::str::from_utf8(&a[..end]).map_err(|_|"invalid UTF-8")?.into())}
 })
}
#[cfg(test)]
mod codec_tests{
 use super::*;
 fn map(format:Format,low_word_first:bool)->Mapping{Mapping{area:Area::Holding,address:0,format,low_word_first}}
 #[test]fn extended_types_roundtrip(){
  for (f,v) in [(Format::I8,Value::SInt(-128)),(Format::U8,Value::Byte(255)),(Format::I64,Value::LInt(i64::MIN)),(Format::U64,Value::ULInt(u64::MAX)),(Format::F64,Value::LReal(123.456)),(Format::Bcd16,Value::DInt(9876)),(Format::Bcd32,Value::DInt(12345678)),(Format::String(8),Value::String("PLC UTF-8 é".into()))]{
   for low in [false,true]{if low&&matches!(f,Format::String(_)){continue;}let m=map(f,low);assert_eq!(decode(m,&encode(m,&v).unwrap()).unwrap(),v);}
  }
  assert_eq!(encode(map(Format::U64,true),&Value::ULInt(0x1122334455667788)).unwrap(),vec![0x77,0x88,0x55,0x66,0x33,0x44,0x11,0x22]);
  assert_eq!(encode(map(Format::Bcd32,false),&Value::DInt(12345678)).unwrap(),vec![0x12,0x34,0x56,0x78]);
 }
 #[test]fn rejects_invalid_wire_values(){
  for (f,b) in [(Format::I8,vec![0,128]),(Format::U8,vec![1,0]),(Format::Bcd16,vec![0xfa,0]),(Format::F64,f64::NAN.to_be_bytes().to_vec()),(Format::String(2),vec![65,0,66,0])]{assert!(decode(map(f,false),&b).is_err());}
  assert!(encode(map(Format::String(1),false),&Value::String("abc".into())).is_err());
 }
}
#[derive(Clone,Copy,Debug)]
pub struct Handshake{pub request:u16,pub ack:u16,pub ready:Option<u16>}
impl Handshake{pub(crate) fn validate(self,maps:impl Iterator<Item=Mapping>)->Result<()>{let mut regs=vec![self.request,self.ack];if let Some(r)=self.ready{regs.push(r);}let unique:std::collections::HashSet<_>=regs.iter().copied().collect();if unique.len()!=regs.len()||maps.filter(|m|m.area==Area::Holding).any(|m|regs.iter().any(|r|u32::from(*r)>=u32::from(m.address)&&u32::from(*r)<u32::from(m.address)+u32::from(m.point().words))){return Err("overlapping handshake registers".into());}Ok(())}}
fn read_word(t:&mut impl Transport,unit:u8,address:u16,d:Instant)->Result<u16>{let mut p=vec![3];p.extend(address.to_be_bytes());p.extend([0,1]);let r=t.request(unit,&p,d)?;if r.len()!=4||r[..2]!=[3,2]{return Err("invalid handshake register reply".into());}Ok(u16::from_be_bytes([r[2],r[3]]))}
pub struct Device{unit:u8,reads:Vec<Mapping>,writes:Vec<Mapping>,rg:Vec<Group>,wg:Vec<Group>,link:WorkerLink,period:Duration,timeout:Duration,next:Instant,armed:Option<u64>,handshake:Option<Handshake>,max_retry:u8}
impl Device{
 pub fn new(unit:u8,reads:Vec<Mapping>,writes:Vec<Mapping>,link:WorkerLink,period:Duration,timeout:Duration)->Result<Self>{
  if !(1..=247).contains(&unit)||period<Duration::from_millis(5)||period>Duration::from_secs(60)||timeout<Duration::from_millis(10)||timeout>Duration::from_secs(5){return Err("invalid Modbus device configuration".into());}
  if reads.iter().chain(&writes).any(|m|m.area.bits()&&!matches!(m.format,Format::Bool)){return Err("bit mapping requires BOOL".into());}
  let (it,ot)=link.types()?;if it.len()!=reads.len()||ot.len()!=writes.len(){return Err("Modbus mapping length mismatch".into());}for (m,v) in reads.iter().zip(&it).chain(writes.iter().zip(&ot)){encode(*m,&v.zero())?;}
  let rg=groups(&reads.iter().map(|m|m.point()).collect::<Vec<_>>(),false)?;let wg=groups(&writes.iter().map(|m|m.point()).collect::<Vec<_>>(),true)?;
  Ok(Self{unit,reads,writes,rg,wg,link,period,timeout,next:Instant::now(),armed:None,handshake:None,max_retry:0})
 }
 pub fn with_handshake(mut self,h:Handshake,max_retry:u8)->Result<Self>{h.validate(self.reads.iter().chain(&self.writes).copied())?;if max_retry>5{return Err("retry limit exceeds five".into());}self.handshake=Some(h);self.max_retry=max_retry;Ok(self)}
 pub fn poll(&mut self,t:&mut impl Transport)->Result<()>{
  let image=self.link.output()?;let epoch=image.epoch;let enabled=image.enabled&&self.armed==Some(epoch);
  let result=(||{
   if image.values.len()!=self.writes.len(){return Err("output map length mismatch".into());}
   let deadline=Instant::now()+self.timeout;
   let seq=if let Some(h)=self.handshake{let ack=read_word(t,self.unit,h.ack,deadline)?;Some(if ack==65535{1}else{ack+1})}else{None};
   // Validate every output before writing any register.
   let encoded=self.writes.iter().zip(&image.values).map(|(&m,v)|encode(m,&if enabled{v.clone()}else{v.zero()})).collect::<Result<Vec<_>>>()?;
   for g in &self.wg{
    if self.link.epoch()!=epoch{return Err("I/O generation changed".into());}
    let mut p=vec![if g.area.bits(){if g.count==1{5}else{15}}else{16}];p.extend(g.address.to_be_bytes());
    if p[0]==5{p.extend(if encoded[g.points[0]][1]!=0{[255,0]}else{[0,0]});}
    else if p[0]==15{
      p.extend(g.count.to_be_bytes());let n=usize::from(g.count).div_ceil(8);p.push(n as u8);p.resize(6+n,0);
      for (bit,&i) in g.points.iter().enumerate(){if encoded[i][1]!=0{p[6+bit/8]|=1<<(bit%8);}}
    }else{p.extend(g.count.to_be_bytes());p.push((g.count*2)as u8);for &i in &g.points{p.extend(&encoded[i]);}}
    let reply=t.request(self.unit,&p,deadline)?;if reply!=p[..5]{return Err("Modbus write acknowledgement mismatch".into());}
   }
   if let (Some(h),Some(seq))=(self.handshake,seq){
    let mut p=vec![6];p.extend(h.request.to_be_bytes());p.extend(seq.to_be_bytes());
    let mut last="handshake timeout".to_owned();let mut acked=false;
    for attempt in 0..=self.max_retry{
     let d=if attempt==0{deadline}else{Instant::now()+self.timeout};
     if self.link.epoch()!=epoch{return Err("I/O generation changed".into());}
     match t.request(self.unit,&p,d){
      Ok(r) if r==p=>{},Ok(_)=>{last="invalid request acknowledgement".into();continue;},
      Err(e)=>{last=e;if last.starts_with("Modbus exception "){return Err(last);}continue;}
     }
     loop{
      let check=(||->Result<bool>{let ack=read_word(t,self.unit,h.ack,d)?;let ready=if let Some(reg)=h.ready{read_word(t,self.unit,reg,d)?==1}else{true};Ok(ack==seq&&ready)})();
      match check{Ok(true)=>{acked=true;break;},Ok(false)=>{},Err(e)=>{last=e;break;}}
      let Ok(wait)=left(d)else{break;};thread::sleep(wait.min(Duration::from_millis(5)));
     }
     if acked{break;}
    }
    if !acked{return Err(last);}
   }
   let mut values=vec![Value::Int(0);self.reads.len()];
   for g in &self.rg{
    let mut p=vec![g.area.read_function()];p.extend(g.address.to_be_bytes());p.extend(g.count.to_be_bytes());
    let size=if g.area.bits(){usize::from(g.count).div_ceil(8)}else{usize::from(g.count)*2};
    let reply=t.request(self.unit,&p,deadline)?;if reply.len()!=2+size||reply[0]!=p[0]||usize::from(reply[1])!=size{return Err("Modbus read byte count mismatch".into());}
    for &i in &g.points{let m=self.reads[i];let offset=usize::from(m.address-g.address);
      values[i]=if g.area.bits(){Value::Bool(reply[2+offset/8]&(1<<(offset%8))!=0)}else{let start=2+offset*2;decode(m,&reply[start..start+usize::from(m.format.words())*2])?};}
   }
   if !self.link.publish(epoch,&values)?{return Err("stale Modbus reply".into());}Ok(())
  })();
  if result.is_ok(){self.armed=Some(epoch);}else{self.armed=None;let _=self.link.failed(epoch);}result
 }
}
/// Round-robin bounded device list sharing one physical transport. No scan-thread I/O.
pub struct Bus<T>{transport:T,devices:Vec<Device>,cursor:usize}
impl<T:Transport> Bus<T>{
 pub fn new(transport:T,devices:Vec<Device>)->Result<Self>{if devices.is_empty()||devices.len()>32{return Err("invalid Modbus bus size".into());}let mut ids=std::collections::HashSet::new();if devices.iter().any(|d|!ids.insert(d.unit)){return Err("duplicate Modbus unit".into());}Ok(Self{transport,devices,cursor:0})}
 pub fn poll_due(&mut self)->Option<Result<()>>{
  let now=Instant::now();for _ in 0..self.devices.len(){let i=self.cursor;self.cursor=(i+1)%self.devices.len();let d=&mut self.devices[i];if now<d.next{continue;}d.next=now+d.period;return Some(d.poll(&mut self.transport));}None
 }
 pub fn spawn(mut self)->Worker where T:Send+'static{let stop=Arc::new(AtomicBool::new(false));let flag=stop.clone();let handle=thread::spawn(move||{while !flag.load(Ordering::Acquire){if self.poll_due().is_none(){thread::sleep(Duration::from_millis(1));}}});Worker{stop,handle:Some(handle)}}
}
pub struct Worker{stop:Arc<AtomicBool>,handle:Option<JoinHandle<()>>}
impl Worker{pub fn stop(mut self){self.stop.store(true,Ordering::Release);if let Some(h)=self.handle.take(){let _=h.join();}}}
impl Drop for Worker{fn drop(&mut self){self.stop.store(true,Ordering::Release);if let Some(h)=self.handle.take(){let _=h.join();}}}

#[cfg(test)]
mod parser_security{
 use super::*;
 #[test]fn strict_reply_shapes(){
  for (req,reply) in [
   (&[3,0,0,0,2][..],&[3,2,0,1][..]),(&[3,0,0,0,1],&[3,2,0,1,0]),(&[5,0,0,255,0],&[5,0,1,255,0]),(&[16,0,0,0,1,2,0,1],&[16,0,0,0,2]),(&[],&[])]{assert!(check_reply(req,reply).is_err());}
  assert!(check_reply(&[3,0,0,0,1],&[3,2,0,42]).is_ok());
  assert!(check_reply(&[5,0,0,255,0],&[5,0,0,255,0]).is_ok());
 }
 #[test]fn fuzz_response_parser(){
  let mut state=0xcafe5731u64;
  let mut next=||{state^=state<<13;state^=state>>7;state^=state<<17;state};
  for i in 0..20_000{let mut b=vec![0;(next()%300)as usize];for x in &mut b{*x=next()as u8;}let req=[(i%16+1)as u8,0,0,0,1];let _=check_reply(&req,&b);}
 }
}
