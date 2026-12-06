//! Explicit, opt-in headless communication configuration. Scan-side I/O
//! uses the existing nonblocking exchange mailboxes; all sockets/serial I/O
//! are owned by bounded workers. No endpoints are opened by the offline API.
use serde::Deserialize;
use softplc_core::{memory::{Memory,Result,TagId,Value},runtime::Runtime,scheduler::Scheduler,
 exchange::{self,Failure,ScanLink,WorkerLink,Links},json_io,grpc_io,modbus,modbus_server,serial};
use std::{collections::HashSet,net::SocketAddr,path::{Path,PathBuf},time::Duration,io::Read};
use crate::Project;
pub type NetworkCpu=Runtime<Scheduler,Links>;
#[derive(Clone,Copy,Debug,Deserialize,PartialEq,Eq)]
#[serde(rename_all="snake_case")]
pub enum Policy{Fault,Zero,Hold}
impl From<Policy> for Failure{fn from(p:Policy)->Self{match p{Policy::Fault=>Self::Fault,Policy::Zero=>Self::Zero,Policy::Hold=>Self::Hold}}}
#[derive(Clone,Copy,Debug,Deserialize,PartialEq,Eq)]
#[serde(rename_all="snake_case")]
pub enum Role{Client,Server}
#[derive(Clone,Copy,Debug,Deserialize,PartialEq,Eq)]
#[serde(rename_all="snake_case")]
pub enum Protocol{Tcp,Udp,Grpc,ModbusTcp,ModbusRtu}
#[derive(Clone,Copy,Debug,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Register{Holding,Input,Coil,Discrete}
#[derive(Clone,Copy,Debug,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Encoding{U16,I16,I32,F32,Bool,I8,U8,I64,U64,F64,Bcd16,Bcd32,String}
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point{pub tag:String,pub channel:Option<String>,pub area:Option<Register>,pub address:Option<u16>,pub format:Option<Encoding>,pub string_words:Option<u16>,#[serde(default)]pub low_word_first:bool}
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Handshake{pub request:u16,pub ack:u16,pub ready:Option<u16>,#[serde(default)]pub retries:u8}
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Serial{pub port:String,pub baud:u32,pub parity:String,pub stop_bits:u8}
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tls{pub ca_file:Option<PathBuf>,pub domain:Option<String>,pub cert_file:Option<PathBuf>,pub key_file:Option<PathBuf>,pub client_ca_file:Option<PathBuf>,pub token_env:Option<String>}
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Link{
 pub name:String,pub protocol:Protocol,pub role:Role,pub endpoint:Option<SocketAddr>,pub serial:Option<Serial>,
 pub period_ms:u64,pub timeout_ms:u64,pub lease_ms:u64,pub failure:Policy,
 pub max_clients:Option<usize>,pub unit:Option<u8>,pub handshake:Option<Handshake>,pub tls:Option<Tls>,
 pub inputs:Vec<Point>,pub outputs:Vec<Point>,
}
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config{pub version:u32,pub links:Vec<Link>}
fn ms(n:u64)->Duration{Duration::from_millis(n)}
fn bounded(path:&Path,max:usize)->Result<Vec<u8>>{let f=std::fs::File::open(path).map_err(|e|e.to_string())?;let mut v=Vec::new();f.take(max as u64+1).read_to_end(&mut v).map_err(|e|e.to_string())?;if v.len()>max{return Err("configuration/credential size limit".into());}Ok(v)}
impl Config{
 pub fn load(path:&Path)->Result<Self>{let bytes=bounded(path,1024*1024)?;let mut c:Self=serde_json::from_slice(&bytes).map_err(|e|e.to_string())?;
  let base=path.parent().unwrap_or(Path::new("."));for l in &mut c.links{if let Some(t)=&mut l.tls{for p in [&mut t.ca_file,&mut t.cert_file,&mut t.key_file,&mut t.client_ca_file].into_iter().flatten(){if p.is_relative(){*p=base.join(&*p);}}}}Ok(c)
 }
}
fn tags(m:&Memory,v:&[Point],input:bool)->Result<Vec<TagId>>{
 let mut ids=HashSet::new();v.iter().map(|p|{
  if p.tag.is_empty()||p.tag.len()>256{return Err("invalid mapping tag name".into());}
  let id=m.resolve_tag(&p.tag).ok_or_else(||format!("unknown tag {}",p.tag))?;
  // Strict external input ownership: never overwrite a program-written M/DB.
  if input&&!m.is_input(id)?{return Err(format!("external input {} must be in Input area",p.tag));}
  if !ids.insert(id){return Err("duplicate mapping tag".into());}
  if matches!(m.read(id)?,Value::String(_))&&input{return Err("external STRING input not enabled in this version".into());}
  Ok(id)
 }).collect()
}
fn channels(points:&[Point])->Result<Vec<String>>{
 points.iter().map(|p|{
  if p.area.is_some()||p.address.is_some()||p.format.is_some()||p.string_words.is_some()||p.low_word_first{return Err("register fields on JSON channel".into());}
  let n=p.channel.as_ref().ok_or("missing channel name")?;
  if n.is_empty()||n.len()>128{return Err("invalid channel name".into());}Ok(n.clone())
 }).collect()
}
fn registers(points:&[Point])->Result<Vec<modbus::Mapping>>{
 points.iter().map(|p|{
  if p.channel.is_some(){return Err("channel field on Modbus mapping".into());}
  let area=match p.area.ok_or("missing register area")?{Register::Holding=>modbus::Area::Holding,Register::Input=>modbus::Area::Input,Register::Coil=>modbus::Area::Coil,Register::Discrete=>modbus::Area::Discrete};
  use modbus::Format as F;
  let format=match p.format.ok_or("missing register format")?{Encoding::U16=>F::U16,Encoding::I16=>F::I16,Encoding::I32=>F::I32,Encoding::F32=>F::F32,Encoding::Bool=>F::Bool,Encoding::I8=>F::I8,Encoding::U8=>F::U8,Encoding::I64=>F::I64,Encoding::U64=>F::U64,Encoding::F64=>F::F64,Encoding::Bcd16=>F::Bcd16,Encoding::Bcd32=>F::Bcd32,Encoding::String=>F::String(p.string_words.ok_or("missing string_words")?)};
  if !matches!(format,F::String(_))&&p.string_words.is_some(){return Err("unexpected string_words".into());}
  Ok(modbus::Mapping{area,address:p.address.ok_or("missing register address")?,format,low_word_first:p.low_word_first})
 }).collect()
}
fn token(t:&Tls)->Result<Option<String>>{t.token_env.as_ref().map(|n|std::env::var(n).map_err(|_|"configured token environment variable missing".into())).transpose()}
fn pem(p:&Option<PathBuf>)->Result<Vec<u8>>{bounded(p.as_deref().ok_or("missing PEM file")?,1024*1024)}
fn grpc_client(address:SocketAddr,t:&Option<Tls>)->Result<grpc_io::GrpcClient>{
 if let Some(t)=t{if t.client_ca_file.is_some(){return Err("server TLS field on client".into());}
  let identity=match (&t.cert_file,&t.key_file){(None,None)=>None,(Some(_),Some(_))=>Some((pem(&t.cert_file)?,pem(&t.key_file)?)),_=>return Err("client identity needs cert and key".into())};
  grpc_io::GrpcClient::secure(address,grpc_io::ClientSecurity{ca_pem:pem(&t.ca_file)?,domain:t.domain.clone().ok_or("TLS server domain required")?,identity,token:token(t)?})
 }else{grpc_io::GrpcClient::new(address)}
}
fn grpc_server(address:SocketAddr,s:json_io::Server,max:usize,t:&Option<Tls>)->Result<grpc_io::GrpcServer>{
 if let Some(t)=t{if t.ca_file.is_some()||t.domain.is_some(){return Err("client TLS field on server".into());}
  grpc_io::GrpcServer::secure(address,s,max,grpc_io::ServerSecurity{cert_pem:pem(&t.cert_file)?,key_pem:pem(&t.key_file)?,client_ca_pem:t.client_ca_file.as_ref().map(|p|bounded(p,1024*1024)).transpose()?,token:token(t)?})
 }else{grpc_io::GrpcServer::bind(address,s,max)}
}
fn serial_wire(s:&Serial)->Result<(serial::SerialWire,u8)>{
 let parity=match s.parity.as_str(){"none"=>serialport::Parity::None,"even"=>serialport::Parity::Even,"odd"=>serialport::Parity::Odd,_=>return Err("invalid serial parity".into())};
 let stop_bits=match s.stop_bits{1=>serialport::StopBits::One,2=>serialport::StopBits::Two,_=>return Err("invalid serial stop bits".into())};
 let bits=9+s.stop_bits+u8::from(parity!=serialport::Parity::None);
 let wire=serial::SerialWire::open(serial::SerialConfig{port:&s.port,baud:s.baud,parity,stop_bits})?;Ok((wire,bits))
}
// Keep every worker alive for the CPU lifetime. Fields are intentionally
// held for their Drop behavior rather than read by the scan thread.
#[allow(dead_code)]
enum Worker{Json(json_io::Worker),Listener(json_io::Listener),Grpc(grpc_io::GrpcServer),Modbus(modbus::Worker),ModbusListener(modbus_server::TcpServer),SerialListener(serial::RtuServer)}
#[derive(Clone,Debug)]
pub struct Endpoint{pub name:String,pub protocol:Protocol,pub role:Role,pub address:Option<SocketAddr>}
pub struct Connected{pub cpu:NetworkCpu,pub endpoints:Vec<Endpoint>,workers:Vec<Worker>,monitors:Vec<WorkerLink>,grace:Duration}
impl Connected{
 pub fn build(project:&Project,config:&Config,allow_external:bool)->Result<Self>{
  let (m,s,period,watchdog)=project.compile_parts()?;
  if config.version!=1||config.links.is_empty()||config.links.len()>8{return Err("invalid I/O config version or link count".into());}
  let mut names=HashSet::new();let mut owners=HashSet::new();let mut ports=HashSet::new();let mut scans=Vec::new();let mut links=Vec::new();
  let mut grace=Duration::ZERO;
  // Validate global ownership and common limits before starting any workers.
  for l in &config.links{
   if l.name.is_empty()||l.name.len()>128||!names.insert(&l.name){return Err("invalid or duplicate connection name".into());}
   if !(5..=60000).contains(&l.period_ms)||!(20..=5000).contains(&l.timeout_ms)||!(10..=180000).contains(&l.lease_ms)||l.lease_ms<l.period_ms.max(l.timeout_ms){return Err("invalid connection timing/lease".into());}
   if l.inputs.is_empty()&&l.outputs.is_empty(){return Err("empty connection mapping".into());}
   if l.inputs.len()>128||l.outputs.len()>128||!l.max_clients.is_none_or(|n|(1..=32).contains(&n)){return Err("connection limit".into());}
   if l.role==Role::Client&&l.max_clients.is_some(){return Err("max_clients is server-only".into());}
   let mb=matches!(l.protocol,Protocol::ModbusTcp|Protocol::ModbusRtu);
   if mb!=l.unit.is_some()||(!mb&&l.handshake.is_some())||l.tls.is_some()&&l.protocol!=Protocol::Grpc{return Err("protocol-specific configuration mismatch".into());}
   if l.protocol==Protocol::ModbusRtu{
    if !allow_external||l.endpoint.is_some()||l.serial.is_none(){return Err("RTU requires explicit external I/O opt-in and serial settings".into());}
    let serial=l.serial.as_ref().unwrap();
    if !ports.insert(serial.port.to_ascii_uppercase()){return Err("duplicate serial port".into());}
   }else{
    let a=l.endpoint.ok_or("network endpoint required")?;
    if l.serial.is_some()||(!allow_external&&!a.ip().is_loopback())||(l.role==Role::Client&&a.port()==0){return Err("external endpoint requires explicit opt-in; invalid client port/serial fields".into());}
    if l.protocol==Protocol::Grpc&&!a.ip().is_loopback()&&l.tls.is_none(){return Err("non-loopback gRPC requires TLS".into());}
   }
   if l.role==Role::Server&&l.handshake.as_ref().is_some_and(|h|h.retries!=0){return Err("handshake retries are client-only".into());}
   let it=tags(&m,&l.inputs,true)?;let ot=tags(&m,&l.outputs,false)?;
   if it.iter().any(|id|!owners.insert(*id)){return Err("duplicate external input ownership".into());}
   let (scan,worker)=exchange::link(&m,it,ot,l.failure.into(),ms(l.lease_ms))?;
   scans.push(scan);links.push(worker);
   // Best-effort disabled exchange during orderly CLI shutdown.
   grace=grace.max(ms(l.period_ms.saturating_add(l.timeout_ms)).min(Duration::from_secs(2)));
  }
  let cpu=project.attach_retention(Runtime::new(m,s,Links::new(scans)?,period,watchdog)?)?;
  let mut result=Self{cpu,endpoints:vec![],workers:vec![],monitors:vec![],grace};
  for (l,w) in config.links.iter().zip(links){
   result.monitors.push(w.clone());
   let (worker,address)=start(l,w).map_err(|e|format!("connection {}: {e}",l.name))?;
   result.workers.push(worker);result.endpoints.push(Endpoint{name:l.name.clone(),protocol:l.protocol,role:l.role,address});
  }Ok(result)
 }
 pub fn health(&self)->Vec<exchange::LinkHealth>{self.monitors.iter().map(WorkerLink::health).collect()}
 /// Stop masks mapped output image immediately; the network cannot retract a
 /// frame in flight. Keep workers alive briefly for best-effort disable.
 pub fn shutdown(&mut self)->Result<()>{let r=self.cpu.stop();if !self.workers.is_empty(){std::thread::sleep(self.grace);self.workers.clear();self.monitors.clear();}r}
}
impl Drop for Connected{fn drop(&mut self){let _=self.cpu.stop();}}
fn start(l:&Link,w:WorkerLink)->Result<(Worker,Option<SocketAddr>)>{
 let period=ms(l.period_ms);let timeout=ms(l.timeout_ms);let lease=ms(l.lease_ms);let max=l.max_clients.unwrap_or(8);
 if matches!(l.protocol,Protocol::ModbusTcp|Protocol::ModbusRtu){
  let inputs=registers(&l.inputs)?;let outputs=registers(&l.outputs)?;let unit=l.unit.ok_or("missing unit")?;
  let handshake=l.handshake.as_ref().map(|h|modbus::Handshake{request:h.request,ack:h.ack,ready:h.ready});
  if l.role==Role::Client{
   let mut d=modbus::Device::new(unit,inputs,outputs,w,period,timeout)?;
   if let Some(h)=handshake{d=d.with_handshake(h,l.handshake.as_ref().unwrap().retries)?;}
   if l.protocol==Protocol::ModbusTcp{let a=l.endpoint.ok_or("missing endpoint")?;return Ok((Worker::Modbus(modbus::Bus::new(modbus::Tcp::new(a),vec![d])?.spawn()),Some(a)));}
   let serial=l.serial.as_ref().ok_or("missing serial settings")?;let(wire,bits)=serial_wire(serial)?;
   return Ok((Worker::Modbus(modbus::Bus::new(modbus::Rtu::new(wire,serial.baud,bits)?,vec![d])?.spawn()),None));
  }
  let mut s=modbus_server::Slave::new(unit,w,inputs,outputs,lease)?;
  if let Some(h)=handshake{s=s.with_handshake(h)?;}
  if l.protocol==Protocol::ModbusTcp{let server=modbus_server::TcpServer::bind(l.endpoint.ok_or("missing endpoint")?,s,max,timeout)?;let a=server.address();return Ok((Worker::ModbusListener(server),Some(a)));}
  let serial=l.serial.as_ref().ok_or("missing serial settings")?;let(wire,bits)=serial_wire(serial)?;
  return Ok((Worker::SerialListener(serial::RtuServer::spawn(wire,s,serial.baud,bits)?),None));
 }
 let a=l.endpoint.ok_or("missing endpoint")?;let inputs=channels(&l.inputs)?;let outputs=channels(&l.outputs)?;
 if l.role==Role::Client{
  let worker=match l.protocol{
   Protocol::Tcp=>json_io::Client::new(json_io::TcpClient::new(a),w,inputs,outputs,period,timeout)?.spawn(),
   Protocol::Udp=>json_io::Client::new(json_io::UdpClient::new(a)?,w,inputs,outputs,period,timeout)?.spawn(),
   Protocol::Grpc=>json_io::Client::new(grpc_client(a,&l.tls)?,w,inputs,outputs,period,timeout)?.spawn(),
   _=>return Err("invalid JSON protocol".into())};
  return Ok((Worker::Json(worker),Some(a)));
 }
 let s=json_io::Server::new(w,inputs,outputs,lease,max)?;
 match l.protocol{
  Protocol::Tcp=>{let s=json_io::Listener::tcp(a,s,max,timeout)?;let a=s.address;Ok((Worker::Listener(s),Some(a)))},
  Protocol::Udp=>{let s=json_io::Listener::udp(a,s)?;let a=s.address;Ok((Worker::Listener(s),Some(a)))},
  Protocol::Grpc=>{let s=grpc_server(a,s,max,&l.tls)?;let a=s.address;Ok((Worker::Grpc(s),Some(a)))},
  _=>Err("invalid JSON protocol".into())
 }
}
