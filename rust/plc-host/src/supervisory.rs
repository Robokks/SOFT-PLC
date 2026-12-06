//! Loopback-only supervisory services. All writes pass through the scan owner.
use crate::{Cpu,value_json};
use softplc_core::{memory::{Memory,Value,Result,TagId},runtime::State};
use open62541::{ua,DataSource,DataSourceReadContext,DataSourceWriteContext,DataSourceResult,DataSourceError,ServerBuilder,ObjectNode,VariableNode};
use std::{collections::VecDeque,io::{Read,Write},net::{TcpListener,TcpStream,SocketAddr},sync::{Arc,Mutex,atomic::{AtomicBool,Ordering},mpsc::{self,SyncSender}},thread::{self,JoinHandle},time::{Duration,Instant}};
pub const NAMESPACE:&str="urn:robokks:softplc:tags";
const MAX_TAGS:usize=100000;
const MAX_WRITES:usize=128;
const MAX_AGE:Duration=Duration::from_secs(2);
const PAGE:&str=include_str!("hmi.html");
#[derive(Clone,Copy,Default)]
pub struct Config{pub opcua:Option<u16>,pub http:Option<u16>,pub write_inputs:bool}
#[derive(Clone)]
struct Tag{ id:TagId,name:String,writable:bool,kind:Value }
struct WriteRequest{index:usize,value:Value,deadline:Instant,reply:SyncSender<bool>}
struct Image{values:Vec<Value>,state:State,cycles:u64,at:Instant,pending:VecDeque<WriteRequest>}
struct Shared{tags:Vec<Tag>,image:Mutex<Image>,alive:AtomicBool}
pub struct Services{shared:Arc<Shared>,stop:Arc<AtomicBool>,threads:Vec<JoinHandle<()>>,pub http_address:Option<SocketAddr>,pub namespace:Option<u16>}
fn error(s:ua::StatusCode)->DataSourceError{DataSourceError::from_status_code(s)}
fn datatype(v:&Value)->u32{match v{Value::Bool(_)=>1,Value::SInt(_)=>2,Value::Byte(_)=>3,Value::Int(_)=>4,Value::DInt(_)=>6,Value::LInt(_)|Value::Time(_)=>8,Value::ULInt(_)=>9,Value::Real(_)=>10,Value::LReal(_)=>11,Value::String(_)=>12}}
fn variant(v:&Value)->open62541::Result<ua::Variant>{
 Ok(match v{
  Value::Bool(x)=>ua::Variant::scalar(ua::Boolean::new(*x)),
  Value::SInt(x)=>ua::Variant::scalar(ua::SByte::new(*x)),
  Value::Byte(x)=>ua::Variant::scalar(ua::Byte::new(*x)),
  Value::Int(x)=>ua::Variant::scalar(ua::Int16::new(*x)),
  Value::DInt(x)=>ua::Variant::scalar(ua::Int32::new(*x)),
  Value::LInt(x)|Value::Time(x)=>ua::Variant::scalar(ua::Int64::new(*x)),
  Value::ULInt(x)=>ua::Variant::scalar(ua::UInt64::new(*x)),
  Value::Real(x)=>ua::Variant::scalar(ua::Float::new(*x)),
  Value::LReal(x)=>ua::Variant::scalar(ua::Double::new(*x)),
  Value::String(x)=>ua::Variant::scalar(ua::String::new(x)?),
 })
}
fn decode(kind:&Value,v:&ua::Variant)->Option<Value>{
 Some(match kind{
  Value::Bool(_)=>Value::Bool(v.as_scalar::<ua::Boolean>()?.value()),
  Value::SInt(_)=>Value::SInt(v.as_scalar::<ua::SByte>()?.value()),
  Value::Byte(_)=>Value::Byte(v.as_scalar::<ua::Byte>()?.value()),
  Value::Int(_)=>Value::Int(v.as_scalar::<ua::Int16>()?.value()),
  Value::DInt(_)=>Value::DInt(v.as_scalar::<ua::Int32>()?.value()),
  Value::LInt(_)=>Value::LInt(v.as_scalar::<ua::Int64>()?.value()),
  Value::Time(_)=>Value::Time(v.as_scalar::<ua::Int64>()?.value()),
  Value::ULInt(_)=>Value::ULInt(v.as_scalar::<ua::UInt64>()?.value()),
  Value::Real(_)=>{let x=v.as_scalar::<ua::Float>()?.value();if !x.is_finite(){return None;}Value::Real(x)},
  Value::LReal(_)=>{let x=v.as_scalar::<ua::Double>()?.value();if !x.is_finite(){return None;}Value::LReal(x)},
  Value::String(_)=>{let s=v.as_scalar::<ua::String>()?.as_str()?;if s.len()>254||s.contains('\0'){return None;}Value::String(s.into())},
 })
}
struct Source{shared:Arc<Shared>,index:usize}
impl DataSource for Source{
 fn read(&mut self,ctx:&mut DataSourceReadContext)->DataSourceResult{
  let image=self.shared.image.lock().map_err(|_|error(ua::StatusCode::BADINTERNALERROR))?;
  if !self.shared.alive.load(Ordering::Acquire)||image.at.elapsed()>MAX_AGE{return Err(error(ua::StatusCode::BADNOCOMMUNICATION));}
  ctx.set_variant(variant(&image.values[self.index])?);Ok(())
 }
 fn write(&mut self,ctx:&mut DataSourceWriteContext)->DataSourceResult{
  let t=&self.shared.tags[self.index];
  if !t.writable{return Err(error(ua::StatusCode::BADNOTWRITABLE));}
  let v=ctx.value().value().and_then(|v|decode(&t.kind,v)).ok_or_else(||error(ua::StatusCode::BADTYPEMISMATCH))?;
  let(tx,rx)=mpsc::sync_channel(1);
  let deadline=Instant::now()+Duration::from_secs(1);
  {
   let mut image=self.shared.image.lock().map_err(|_|error(ua::StatusCode::BADINTERNALERROR))?;
   if !self.shared.alive.load(Ordering::Acquire)||image.state!=State::Run||image.at.elapsed()>MAX_AGE{return Err(error(ua::StatusCode::BADNOTWRITABLE));}
   if image.pending.len()>=MAX_WRITES{return Err(error(ua::StatusCode::BADRESOURCEUNAVAILABLE));}
   image.pending.push_back(WriteRequest{index:self.index,value:v,deadline,reply:tx});
  }
  match rx.recv_timeout(Duration::from_secs(1)){Ok(true)=>Ok(()),_=>Err(error(ua::StatusCode::BADTIMEOUT))}
 }
}
impl Services{
 pub fn start(config:Config,m:&Memory,connected:bool)->Result<Self>{
  if config.write_inputs&&(connected||config.opcua.is_none()){return Err("OPC UA writes require explicitly enabled offline inputs".into());}
  if config.opcua==Some(0){return Err("OPC UA port must be nonzero".into());}
  let values=m.snapshot();if values.len()>MAX_TAGS{return Err("supervisory tag limit".into());}
  let mut tags=Vec::with_capacity(values.len());let mut initial=Vec::with_capacity(values.len());
  for (name,value) in values{
   if name.contains('\0')||name.len()>1024{return Err("invalid supervisory tag name".into());}
   let id=m.find(&name).ok_or("tag disappeared")?;
   tags.push(Tag{id,name,writable:config.write_inputs&&m.is_input(id)?,kind:value.zero()});initial.push(value);
  }
  let shared=Arc::new(Shared{tags,image:Mutex::new(Image{values:initial,state:State::Stop,cycles:0,at:Instant::now(),pending:VecDeque::with_capacity(MAX_WRITES)}),alive:AtomicBool::new(true)});
  let stop=Arc::new(AtomicBool::new(false));
  let mut s=Self{shared,stop,threads:vec![],http_address:None,namespace:None};
  if let Some(port)=config.http{
   let listener=TcpListener::bind(("127.0.0.1",port)).map_err(|e|format!("HMI bind: {e}"))?;
   listener.set_nonblocking(true).map_err(|e|e.to_string())?;s.http_address=Some(listener.local_addr().map_err(|e|e.to_string())?);
   let shared=s.shared.clone();let stop=s.stop.clone();
   s.threads.push(thread::Builder::new().name("softplc-http".into()).spawn(move||{
    while !stop.load(Ordering::Acquire){
     match listener.accept(){
      Ok((mut stream,peer))=>{
       if peer.ip().is_loopback(){
        if let Err(e)=http(&mut stream,&shared){
         eprintln!("HMI HTTP connection {peer}: {e} (kind={:?}, os={:?})",e.kind(),e.raw_os_error());
        }
       }
      },
      Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=>thread::sleep(Duration::from_millis(10)),
      Err(e) if matches!(e.kind(),std::io::ErrorKind::Interrupted|std::io::ErrorKind::ConnectionReset|std::io::ErrorKind::ConnectionAborted)=>continue,
      Err(e)=>{eprintln!("HMI HTTP listener: {e}");break;},
     }
    }
   }).map_err(|e|e.to_string())?);
  }
  if let Some(port)=config.opcua{
   let url=format!("opc.tcp://127.0.0.1:{port}");
   drop(TcpListener::bind(("127.0.0.1",port)).map_err(|e|format!("OPC UA bind: {e}"))?);
   let(server,runner)=ServerBuilder::minimal(port,None).server_urls(&[&url]).build();
   let ns=server.add_namespace(NAMESPACE);s.namespace=Some(ns);
   let folder=server.add_object_node(ObjectNode{requested_new_node_id:Some(ua::NodeId::string(ns,"PLC")),parent_node_id:ua::NodeId::ns0(85),reference_type_id:ua::NodeId::ns0(35),browse_name:ua::QualifiedName::new(ns,"PLC"),type_definition:ua::NodeId::ns0(61),attributes:ua::ObjectAttributes::default()}).map_err(|e|e.to_string())?;
   for(i,t)in s.shared.tags.iter().enumerate(){
    let initial=s.shared.image.lock().map_err(|_|"supervisory lock poisoned")?.values[i].clone();
    let attr=ua::VariableAttributes::default().with_data_type(&ua::NodeId::ns0(datatype(&t.kind))).with_access_level(&ua::AccessLevelType::NONE.with_current_read(true).with_current_write(t.writable));
    // Ensure initial callback data is type-correct.
    let _=variant(&initial).map_err(|e|e.to_string())?;
    server.add_data_source_variable_node(VariableNode{requested_new_node_id:Some(ua::NodeId::string(ns,&format!("tag:{}",t.name))),parent_node_id:folder.clone(),reference_type_id:ua::NodeId::ns0(35),browse_name:ua::QualifiedName::new(ns,&t.name),type_definition:ua::NodeId::ns0(63),attributes:attr},Source{shared:s.shared.clone(),index:i}).map_err(|e|format!("OPC UA node {}: {e}",t.name))?;
   }
   let stop=s.stop.clone();let shared=s.shared.clone();
   s.threads.push(thread::Builder::new().name("softplc-opcua".into()).spawn(move||{
    if let Err(e)=runner.run_until_cancelled(||stop.load(Ordering::Acquire)){eprintln!("OPC UA server: {e}");}
    shared.alive.store(false,Ordering::Release);
   }).map_err(|e|e.to_string())?);
  }
  Ok(s)
 }
 pub fn check(&self)->Result<()>{if self.threads.iter().any(JoinHandle::is_finished){return Err("supervisory worker stopped".into());}Ok(())}
 pub fn apply(&self,cpu:&mut Cpu)->Result<()>{
  let Ok(mut image)=self.shared.image.try_lock()else{return Ok(());};
  for _ in 0..MAX_WRITES{let Some(r)=image.pending.pop_front()else{break;};
   let ok=cpu.state()==State::Run&&Instant::now()<r.deadline&&cpu.set_virtual_inputs(&[(self.shared.tags[r.index].id,r.value)]).is_ok();let _=r.reply.try_send(ok);
  }Ok(())
 }
 pub fn publish(&self,m:&Memory,state:State,cycles:u64)->Result<()>{
  let Ok(mut image)=self.shared.image.try_lock()else{return Ok(());};
  for (value,t) in image.values.iter_mut().zip(&self.shared.tags){*value=m.read(t.id)?.clone();}
  image.state=state;image.cycles=cycles;image.at=Instant::now();Ok(())
 }
}
impl Drop for Services{fn drop(&mut self){
 self.shared.alive.store(false,Ordering::Release);self.stop.store(true,Ordering::Release);
 if let Ok(mut i)=self.shared.image.lock(){i.pending.clear();}
 for t in self.threads.drain(..){let _=t.join();}
}}
fn response(s:&mut TcpStream,status:&str,ty:&str,body:&[u8])->std::io::Result<()>{
 let header=format!("HTTP/1.1 {status}\r\nContent-Type: {ty}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nContent-Security-Policy: default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'\r\n\r\n",body.len());s.write_all(header.as_bytes())?;s.write_all(body)?;s.shutdown(std::net::Shutdown::Write)
}
fn http(s:&mut TcpStream,shared:&Shared)->std::io::Result<()>{
 // The listener is nonblocking for shutdown responsiveness. Winsock
 // accept can inherit that mode; a read timeout does not change it.
 // Use bounded blocking I/O on each accepted connection on every OS.
 s.set_nonblocking(false)?;
 s.set_nodelay(true)?;
 s.set_read_timeout(Some(Duration::from_millis(250)))?;s.set_write_timeout(Some(Duration::from_millis(500)))?;
 let mut b=Vec::with_capacity(1024);let mut chunk=[0u8;512];let deadline=Instant::now()+Duration::from_secs(1);
 while !b.windows(4).any(|x|x==b"\r\n\r\n"){
  if b.len()>=8192{return response(s,"400 Bad Request","text/plain",b"Invalid request");}
  let left=deadline.saturating_duration_since(Instant::now());
  if left.is_zero(){return response(s,"408 Request Timeout","text/plain",b"Incomplete request header");}
  s.set_read_timeout(Some(left.min(Duration::from_millis(250))))?;
  let take=(8192-b.len()).min(chunk.len());
  match s.read(&mut chunk[..take]){
   Ok(0) if b.is_empty()=>return Ok(()),
   Ok(0)=>return response(s,"400 Bad Request","text/plain",b"Incomplete request header"),
   Ok(n)=>b.extend_from_slice(&chunk[..n]),
   Err(e) if matches!(e.kind(),std::io::ErrorKind::WouldBlock|std::io::ErrorKind::TimedOut|std::io::ErrorKind::Interrupted)=>continue,
   Err(e)=>return Err(e),
  }
 }
 // Interpret only the HTTP header, not a coalesced request body.
 let end=b.windows(4).position(|x|x==b"\r\n\r\n").ok_or_else(||std::io::Error::other("missing HTTP header terminator"))?;
 if end+4>8192{return response(s,"400 Bad Request","text/plain",b"Invalid request");}
 let Ok(req)=std::str::from_utf8(&b[..end])else{return response(s,"400 Bad Request","text/plain",b"Invalid request");};
 let mut lines=req.split("\r\n");let first=lines.next().unwrap_or("");let mut host=None;let mut content_length=None;
 for l in lines.take_while(|l|!l.is_empty()){
  let Some((k,v))=l.split_once(':')else{return response(s,"400 Bad Request","text/plain",b"Invalid header");};
  if k.eq_ignore_ascii_case("host"){
   if host.is_some(){return response(s,"400 Bad Request","text/plain",b"Duplicate host");}host=Some(v.trim());
  }else if k.eq_ignore_ascii_case("content-length"){
   let v=v.trim();
   if content_length.is_some()||v.is_empty()||!v.bytes().all(|c|c.is_ascii_digit()){return response(s,"400 Bad Request","text/plain",b"Invalid Content-Length");}
   let Ok(n)=v.parse::<usize>()else{return response(s,"400 Bad Request","text/plain",b"Invalid Content-Length");};
   if n>8192{return response(s,"413 Payload Too Large","text/plain",b"Request body limit");}content_length=Some(n);
  }else if k.eq_ignore_ascii_case("transfer-encoding"){
   return response(s,"400 Bad Request","text/plain",b"Transfer-Encoding not supported");
  }else if k.eq_ignore_ascii_case("expect"){
   return response(s,"417 Expectation Failed","text/plain",b"Expect not supported");
  }
 }
 // A body may arrive in a separate TCP segment. Consume only the bounded,
 // declared bytes, without interpreting them or writing any PLC tag. Closing
 // with unread request data can reset TCP and discard the 403 on Windows.
 let mut remaining=content_length.unwrap_or(0).saturating_sub(b.len()-(end+4));
 let body_deadline=Instant::now()+Duration::from_secs(1);
 while remaining>0{
  let left=body_deadline.saturating_duration_since(Instant::now());
  if left.is_zero(){return response(s,"408 Request Timeout","text/plain",b"Incomplete request body");}
  s.set_read_timeout(Some(left.min(Duration::from_millis(250))))?;
  let take=remaining.min(chunk.len());
  match s.read(&mut chunk[..take]){
   Ok(0)=>return response(s,"400 Bad Request","text/plain",b"Incomplete request body"),
   Ok(n)=>remaining-=n,
   Err(e) if matches!(e.kind(),std::io::ErrorKind::WouldBlock|std::io::ErrorKind::TimedOut|std::io::ErrorKind::Interrupted)=>continue,
   Err(e)=>return Err(e),
  }
 }

 let port=s.local_addr()?.port();let expected=format!("127.0.0.1:{port}");let localhost=format!("localhost:{port}");
 if host!=Some(expected.as_str())&&host!=Some(localhost.as_str()){return response(s,"403 Forbidden","text/plain",b"Loopback host required");}
 // The HMI is intentionally read-only. Reject every non-GET method,
 // including writes to either inputs or outputs, before any route logic.
 let mut parts=first.split_ascii_whitespace();
 let (Some(method),Some(_path),Some(version),None)=(parts.next(),parts.next(),parts.next(),parts.next())else{return response(s,"400 Bad Request","text/plain",b"Invalid request line");};
 if !matches!(version,"HTTP/1.0"|"HTTP/1.1"){return response(s,"400 Bad Request","text/plain",b"Invalid HTTP version");}
 if method!="GET"{return response(s,"403 Forbidden","text/plain",b"HMI is read-only; writes are forbidden");}
 match first{
  "GET / HTTP/1.1"|"GET / HTTP/1.0"=>response(s,"200 OK","text/html; charset=utf-8",PAGE.as_bytes()),
  "GET /api/tags HTTP/1.1"|"GET /api/tags HTTP/1.0"=>{
   let snapshot=shared.image.lock().map(|i|(i.values.clone(),i.state,i.cycles,i.at.elapsed())).ok();
   let Some((values,state,cycles,age))=snapshot else{return response(s,"503 Service Unavailable","text/plain",b"Unavailable");};
   if age>MAX_AGE||!shared.alive.load(Ordering::Acquire){return response(s,"503 Service Unavailable","text/plain",b"Stale PLC snapshot");}
   let tags:Vec<_>=shared.tags.iter().zip(&values).map(|(t,v)|serde_json::json!({"name":t.name,"type_id":datatype(v),"value":value_json(v),"display":match v{Value::String(s)=>s.clone(),_=>value_json(v).to_string()},"opcua_writable":t.writable})).collect();
   let body=serde_json::to_vec(&serde_json::json!({"state":format!("{state:?}"),"cycles":cycles,"age_ms":age.as_millis(),"tags":tags})).map_err(std::io::Error::other)?;
   response(s,"200 OK","application/json",&body)
  },
  _=>response(s,"404 Not Found","text/plain",b"Not found")
 }
}
