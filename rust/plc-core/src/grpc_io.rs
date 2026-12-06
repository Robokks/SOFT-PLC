//! Native gRPC unary exchange; network work stays outside the scan.
use crate::{json_io::{self,Server,Transport,Worker,MAX_FRAME},memory::Result};
use serde_json::Value as J;
use std::{net::{SocketAddr,TcpListener},sync::{Arc,Mutex,atomic::Ordering},time::{Duration,Instant}};
use tonic::{Request,Response,Status};
use tonic::transport::{Channel,Endpoint,ClientTlsConfig,ServerTlsConfig,Identity,Certificate};
use tonic::metadata::{Ascii,MetadataValue};
use subtle::ConstantTimeEq;
use tokio::{io::{AsyncRead,AsyncWrite,ReadBuf},sync::{Semaphore,OwnedSemaphorePermit}};
use std::{pin::Pin,task::{Context,Poll},io};
/// Retain the connection permit for the lifetime of the actual HTTP/2 socket,
/// including TLS handshake and idle connections.
struct BoundedSocket{socket:tokio::net::TcpStream,_permit:OwnedSemaphorePermit}
impl AsyncRead for BoundedSocket{
 fn poll_read(mut self:Pin<&mut Self>,cx:&mut Context<'_>,b:&mut ReadBuf<'_>)->Poll<io::Result<()>>{Pin::new(&mut self.socket).poll_read(cx,b)}
}
impl AsyncWrite for BoundedSocket{
 fn poll_write(mut self:Pin<&mut Self>,cx:&mut Context<'_>,b:&[u8])->Poll<io::Result<usize>>{Pin::new(&mut self.socket).poll_write(cx,b)}
 fn poll_flush(mut self:Pin<&mut Self>,cx:&mut Context<'_>)->Poll<io::Result<()>>{Pin::new(&mut self.socket).poll_flush(cx)}
 fn poll_shutdown(mut self:Pin<&mut Self>,cx:&mut Context<'_>)->Poll<io::Result<()>>{Pin::new(&mut self.socket).poll_shutdown(cx)}
}
impl tonic::transport::server::Connected for BoundedSocket{
 type ConnectInfo=();
 fn connect_info(&self){}
}
async fn bounded_accept(listener:Arc<tokio::net::TcpListener>,slots:Arc<Semaphore>,tx:tokio::sync::mpsc::Sender<io::Result<BoundedSocket>>){
 loop{
  let Ok(permit)=slots.clone().acquire_owned().await else{return;};
  match listener.accept().await{
   Ok((socket,_))=>{if tx.send(Ok(BoundedSocket{socket,_permit:permit})).await.is_err(){return;}},
   Err(e)=>{let _=tx.send(Err(e)).await;return;}
  }
 }
}

mod wire{tonic::include_proto!("softplc.io.v1");}
use wire::{BytesValue,io_client::IoClient,io_server::{Io,IoServer}};
pub struct ClientSecurity{pub ca_pem:Vec<u8>,pub domain:String,pub identity:Option<(Vec<u8>,Vec<u8>)>,pub token:Option<String>}
pub struct ServerSecurity{pub cert_pem:Vec<u8>,pub key_pem:Vec<u8>,pub client_ca_pem:Option<Vec<u8>>,pub token:Option<String>}
fn bearer(token:&str)->Result<MetadataValue<Ascii>>{if token.len()<16||token.len()>512||!token.bytes().all(|b|b.is_ascii_graphic()){return Err("invalid bearer token".into());}let mut v:MetadataValue<Ascii>=format!("Bearer {token}").parse().map_err(|_|"invalid token metadata")?;v.set_sensitive(true);Ok(v)}
pub struct GrpcClient{tls:Option<ClientTlsConfig>,token:Option<MetadataValue<Ascii>>,rt:tokio::runtime::Runtime,address:SocketAddr,client:Option<IoClient<Channel>>}
impl GrpcClient{
 pub fn new(address:SocketAddr)->Result<Self>{let rt=tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e|e.to_string())?;Ok(Self{tls:None,token:None,rt,address,client:None})}
}
impl GrpcClient{
 pub fn secure(address:SocketAddr,config:ClientSecurity)->Result<Self>{
  if config.ca_pem.is_empty()||config.domain.is_empty(){return Err("TLS CA and server name required".into());}
  let mut tls=ClientTlsConfig::new().ca_certificate(Certificate::from_pem(config.ca_pem)).domain_name(config.domain);
  if let Some((cert,key))=config.identity{tls=tls.identity(Identity::from_pem(cert,key));}
  let mut client=Self::new(address)?;client.tls=Some(tls);client.token=config.token.as_deref().map(bearer).transpose()?;Ok(client)
 }
}
impl Transport for GrpcClient{
 fn exchange(&mut self,v:&J,d:Instant)->Result<J>{
  let payload=json_io::bytes(v,MAX_FRAME)?;
  let address=self.address;let client=&mut self.client;let tls=self.tls.clone();let token=self.token.clone();
  let r=self.rt.block_on(async{
   let left=json_io::remaining(d)?;
   tokio::time::timeout(left,async{
    if client.is_none(){
     let scheme=if tls.is_some(){"https"}else{"http"};
     let mut ep=Endpoint::from_shared(format!("{scheme}://{address}")).map_err(|e|e.to_string())?.connect_timeout(left);
     if let Some(tls)=tls{ep=ep.tls_config(tls).map_err(|e|e.to_string())?;}
     let ch=ep.connect().await.map_err(|e|e.to_string())?;
     *client=Some(IoClient::new(ch).max_decoding_message_size(MAX_FRAME+32).max_encoding_message_size(MAX_FRAME+32));
    }
    let mut req=Request::new(BytesValue{value:payload});req.set_timeout(json_io::remaining(d)?);if let Some(token)=token{req.metadata_mut().insert("authorization",token);}
    let reply=client.as_mut().ok_or("missing gRPC channel")?.exchange(req).await.map_err(|e|e.to_string())?.into_inner();
    json_io::parse(&reply.value)
   }).await.map_err(|_|"gRPC deadline exceeded".to_owned())?
  });
  if r.is_err(){self.client=None;}r
 }
}
struct Service{server:Arc<Mutex<Server>>,slots:Arc<tokio::sync::Semaphore>,token:Option<MetadataValue<Ascii>>}
#[tonic::async_trait]
impl Io for Service{
 async fn exchange(&self,req:Request<BytesValue>)->std::result::Result<Response<BytesValue>,Status>{
  if let Some(expected)=&self.token{
   let supplied=req.metadata().get("authorization").map(|v|v.as_encoded_bytes()).unwrap_or(&[]);
   if !bool::from(supplied.ct_eq(expected.as_encoded_bytes())){return Err(Status::unauthenticated("invalid credentials"));}
  }
  let _permit=self.slots.try_acquire().map_err(|_|Status::resource_exhausted("RPC limit reached"))?;
  let request=json_io::parse(&req.into_inner().value).map_err(Status::invalid_argument)?;
  let reply=self.server.lock().map_err(|_|Status::internal("server lock poisoned"))?.exchange(request,MAX_FRAME).map_err(Status::failed_precondition)?;
  Ok(Response::new(BytesValue{value:json_io::bytes(&reply,MAX_FRAME).map_err(Status::internal)?}))
 }
}
pub struct GrpcServer{pub address:SocketAddr,_worker:Worker}
impl GrpcServer{
 pub fn bind(address:SocketAddr,server:Server,max:usize)->Result<Self>{
  Self::bind_impl(address,server,max,None)
 }
 pub fn secure(address:SocketAddr,server:Server,max:usize,security:ServerSecurity)->Result<Self>{Self::bind_impl(address,server,max,Some(security))}
 fn bind_impl(address:SocketAddr,server:Server,max:usize,security:Option<ServerSecurity>)->Result<Self>{
  if !(1..=32).contains(&max){return Err("invalid gRPC concurrency limit".into());}
  let listener=TcpListener::bind(address).map_err(|e|e.to_string())?;
  let address=listener.local_addr().map_err(|e|e.to_string())?;
  listener.set_nonblocking(true).map_err(|e|e.to_string())?;
  let rt=tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e|e.to_string())?;
  let (tls,token)=if let Some(s)=security{
   if s.cert_pem.is_empty()||s.key_pem.is_empty(){return Err("server certificate and key required".into());}
   let mut tls=ServerTlsConfig::new().identity(Identity::from_pem(s.cert_pem,s.key_pem));
   if let Some(ca)=s.client_ca_pem{if ca.is_empty(){return Err("client CA required".into());}tls=tls.client_ca_root(Certificate::from_pem(ca));}
   (Some(tls),s.token.as_deref().map(bearer).transpose()?)
  }else{(None,None)};
  let mut builder=tonic::transport::Server::builder();
  if let Some(tls)=tls{builder=builder.tls_config(tls).map_err(|e|e.to_string())?;}
  let shared=Arc::new(Mutex::new(server));
  let worker=Worker::start(move|stop|{rt.block_on(async move{
   let Ok(listener)=tokio::net::TcpListener::from_std(listener)else{return;};
   let service=Service{server:shared.clone(),slots:Arc::new(tokio::sync::Semaphore::new(max)),token};
   let (tx,rx)=tokio::sync::mpsc::channel(max);
   let accept=tokio::spawn(bounded_accept(Arc::new(listener),Arc::new(Semaphore::new(max)),tx));
   let shutdown=async move{while !stop.load(Ordering::Acquire){if let Ok(mut s)=shared.lock(){s.maintain();}tokio::time::sleep(Duration::from_millis(10)).await;}};
   let (end_tx,end_rx)=tokio::sync::oneshot::channel();
   let end=async move{shutdown.await;let _=end_tx.send(());};
   let server=builder.concurrency_limit_per_connection(max).timeout(Duration::from_secs(5))
    .add_service(IoServer::new(service).max_decoding_message_size(MAX_FRAME+32).max_encoding_message_size(MAX_FRAME+32));
   let serve=server.serve_with_incoming_shutdown(tokio_stream::wrappers::ReceiverStream::new(rx),end);
   tokio::pin!(serve);
   // Bound shutdown even for idle or stalled HTTP/2 peers.
   tokio::select!{_= &mut serve=>{},_=end_rx=>{let _=tokio::time::timeout(Duration::from_secs(2),&mut serve).await;}}
   accept.abort();
  });});
  Ok(Self{address,_worker:worker})
 }
}

#[cfg(test)]
mod parser_security{
 use super::*;
 use prost::Message;
 #[test]fn protobuf_and_json_seeded_mutations(){
  let seed=BytesValue{value:br#"{"version":1,"session":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","seq":1,"outputs_enabled":false,"lease_ms":1000,"outputs":{}}"#.to_vec()}.encode_to_vec();
  let mut rng=0x5a179cbd_u64;
  let mut next=||{rng^=rng<<13;rng^=rng>>7;rng^=rng<<17;rng};
  for i in 0..20_000{
   let mut b=if i%2==0{seed.clone()}else{vec![0;(next()%512)as usize]};
   if !b.is_empty(){for _ in 0..1+next()%8{let j=next()as usize%b.len();b[j]=next()as u8;}}
   if i%7==0{b.truncate(next()as usize%(b.len()+1));}
   if let Ok(msg)=BytesValue::decode(b.as_slice()){let _=json_io::parse(&msg.value);}
   let _=json_io::parse(&b);
  }
  assert!(BytesValue::decode(&[0x0a,0xff,0xff,0xff,0xff,0x0f][..]).is_err());
  for n in [0,1,MAX_FRAME,MAX_FRAME+1]{let msg=BytesValue{value:vec![b' ';n]};let b=msg.encode_to_vec();let decoded=BytesValue::decode(b.as_slice()).unwrap();assert!(json_io::parse(&decoded.value).is_err());}
 }
 #[test]fn actual_rpc_payload_limits_and_recovery(){
  use crate::{memory::Memory,exchange::{link,Failure}};
  let m=Memory::default();let (_scan,w)=link(&m,vec![],vec![],Failure::Hold,Duration::from_secs(2)).unwrap();
  let s=Server::new(w,vec![],vec![],Duration::from_secs(2),2).unwrap();
  let server=GrpcServer::bind("127.0.0.1:0".parse().unwrap(),s,2).unwrap();
  let rt=tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
  rt.block_on(async{
   let mut c=IoClient::connect(format!("http://{}",server.address)).await.unwrap();
   for b in [vec![b' ';MAX_FRAME+1],vec![b' ';MAX_FRAME+128],b"{".to_vec(),br#"{"seq":1,"seq":2}"#.to_vec()]{
    let mut req=Request::new(BytesValue{value:b});req.set_timeout(Duration::from_secs(2));
    assert!(c.exchange(req).await.is_err());
   }
   let mut req=Request::new(BytesValue{value:br#"{"version":1,"session":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","seq":1,"outputs_enabled":false,"lease_ms":1000,"outputs":{}}"#.to_vec()});req.set_timeout(Duration::from_secs(2));
   assert!(c.exchange(req).await.is_ok());
  });
 }
}
