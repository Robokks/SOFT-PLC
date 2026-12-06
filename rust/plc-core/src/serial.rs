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
