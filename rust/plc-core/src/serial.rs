//! Native Windows/Unix serial port adapter for the shared RTU bus.
//! Automatic RS-485 transmit direction is required; no software RTS toggling.
use crate::{memory::Result,modbus::RtuWire};
use serialport::{ClearBuffer,DataBits,FlowControl,Parity,SerialPort,StopBits};
use std::{io::{Read,Write},time::{Duration,Instant}};
pub struct SerialConfig<'a>{pub port:&'a str,pub baud:u32,pub parity:Parity,pub stop_bits:StopBits}
pub struct SerialWire{port:Box<dyn SerialPort>}
fn left(deadline:Instant)->Result<Duration>{let d=deadline.saturating_duration_since(Instant::now());if d.is_zero(){Err("RTU deadline exceeded".into())}else{Ok(d)}}
impl SerialWire{
 pub fn open(c:SerialConfig<'_>)->Result<Self>{
  if c.port.is_empty()||c.port.len()>256||c.port.contains("://")||!(1200..=1_000_000).contains(&c.baud){return Err("invalid serial configuration".into());}
  let port=serialport::new(c.port,c.baud).data_bits(DataBits::Eight).parity(c.parity).stop_bits(c.stop_bits).flow_control(FlowControl::None).timeout(Duration::from_millis(50)).open().map_err(|e|e.to_string())?;
  Ok(Self{port})
 }
 /// Transfer ownership of a configured OS serial port. The bus is its sole reader/writer.
 pub fn from_port(port:Box<dyn SerialPort>)->Self{Self{port}}
 fn read_exact_until(&mut self,mut b:&mut [u8],deadline:Instant)->Result<()>{
  while !b.is_empty(){
   self.port.set_timeout(left(deadline)?).map_err(|e|e.to_string())?;
   match self.port.read(b){
    Ok(0)=>return Err("serial read EOF".into()),
    Ok(n)=>b=&mut b[n..],
    Err(e) if e.kind()==std::io::ErrorKind::Interrupted=>continue,
    Err(e)=>return Err(e.to_string())
   }
  }Ok(())
 }
}
impl RtuWire for SerialWire{
 fn exchange(&mut self,request:&[u8],deadline:Instant)->Result<Vec<u8>>{
  if !(4..=256).contains(&request.len())||!matches!(request[1],1|2|3|4|5|6|15|16){return Err("unsupported serial RTU request".into());}
  left(deadline)?;
  self.port.clear(ClearBuffer::Input).map_err(|e|e.to_string())?;
  let mut sent=0;
  while sent<request.len(){
   self.port.set_timeout(left(deadline)?).map_err(|e|e.to_string())?;
   match self.port.write(&request[sent..]){
    Ok(0)=>return Err("serial write EOF".into()),
    Ok(n)=>sent+=n,
    Err(e) if e.kind()==std::io::ErrorKind::Interrupted=>continue,
    Err(e)=>return Err(e.to_string())
   }
  }
  let mut header=[0;3];self.read_exact_until(&mut header,deadline)?;
  if header[0]!=request[0]||header[1]!=request[1]&&header[1]!=(request[1]|128){return Err("RTU response unit/function mismatch".into());}
  let tail=if header[1]&128!=0{2}else if matches!(request[1],1|2|3|4){usize::from(header[2])+2}else{5};
  if tail>253{return Err("RTU response too long".into());}
  let mut result=vec![0;3+tail];result[..3].copy_from_slice(&header);
  self.read_exact_until(&mut result[3..],deadline)?;Ok(result)
 }
}

/// Native serial slave loop: supported function frames are length delimited; malformed
/// and foreign-unit packets are discarded. Owns the serial port on a worker thread.
pub struct RtuServer{stop:std::sync::Arc<std::sync::atomic::AtomicBool>,handle:Option<std::thread::JoinHandle<()>>}
impl RtuServer{
 pub fn spawn(mut wire:SerialWire,mut slave:crate::modbus_server::Slave,baud:u32,bits:u8)->Result<Self>{
  use std::sync::{Arc,atomic::{AtomicBool,Ordering}};
  if !(1200..=1_000_000).contains(&baud)||!(10..=12).contains(&bits){return Err("invalid RTU timing".into());}
  let gap=if baud>19200{Duration::from_micros(1750)}else{Duration::from_secs_f64(3.5*f64::from(bits)/f64::from(baud))};
  let stop=Arc::new(AtomicBool::new(false));let flag=stop.clone();
  let handle=std::thread::spawn(move||{
   let mut frame=Vec::with_capacity(256);let mut last=Instant::now();
   while !flag.load(Ordering::Acquire){
    let _=slave.maintain();
    if wire.port.set_timeout(Duration::from_millis(10)).is_err(){break;}
    let mut chunk=[0;256];
    match wire.port.read(&mut chunk){
     Ok(n) if n>0=>{last=Instant::now();if frame.len()+n>256{frame.clear();continue;}frame.extend_from_slice(&chunk[..n]);},
     Ok(_)=>{},
     Err(e) if matches!(e.kind(),std::io::ErrorKind::TimedOut|std::io::ErrorKind::Interrupted|std::io::ErrorKind::WouldBlock)=>{},
     Err(_)=>break,
    }
    if frame.len()<2{if last.elapsed()>Duration::from_millis(100){frame.clear();}continue;}
    let expected=match frame[1]{1..=6=>Some(8),15|16 if frame.len()>=7=>Some(9+usize::from(frame[6])),15|16=>None,_ if last.elapsed()>=gap=>Some(frame.len()),_=>None};
    if expected.is_some_and(|n|n>256){frame.clear();continue;}
    if let Some(n)=expected.filter(|n|frame.len()>=*n){
     let packet:Vec<_>=frame.drain(..n).collect();
     if let Some(reply)=slave.rtu(&packet){
      std::thread::sleep(gap.saturating_sub(last.elapsed()));
      if wire.port.set_timeout(Duration::from_millis(200)).is_err()||wire.port.write_all(&reply).is_err(){break;}
     }
    }else if last.elapsed()>Duration::from_millis(100){frame.clear();}
   }
  });Ok(Self{stop,handle:Some(handle)})
 }
}
impl Drop for RtuServer{fn drop(&mut self){self.stop.store(true,std::sync::atomic::Ordering::Release);if let Some(h)=self.handle.take(){let _=h.join();}}}
