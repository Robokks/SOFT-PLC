//! Native gRPC unary exchange; network work stays outside the scan.
use crate::{json_io::{self,Server,Transport,Worker,MAX_FRAME},memory::Result};
use serde_json::Value as J;
use std::{net::{SocketAddr,TcpListener},sync::{Arc,Mutex,atomic::Ordering},time::{Duration,Instant}};
use tonic::{Request,Response,Status};
use tonic::transport::{Channel,Endpoint,ClientTlsConfig,ServerTlsConfig,Identity,Certificate};
use tonic::metadata::{Ascii,MetadataValue};
use subtle::ConstantTimeEq;
use tokio_stream::wrappers::TcpListenerStream;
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
   let shutdown=async move{while !stop.load(Ordering::Acquire){if let Ok(mut s)=shared.lock(){s.maintain();}tokio::time::sleep(Duration::from_millis(10)).await;}};
   let server=builder.concurrency_limit_per_connection(max).timeout(Duration::from_secs(5))
    .add_service(IoServer::new(service).max_decoding_message_size(MAX_FRAME+32).max_encoding_message_size(MAX_FRAME+32));
   let _=server.serve_with_incoming_shutdown(TcpListenerStream::new(listener),shutdown).await;
  });});
  Ok(Self{address,_worker:worker})
 }
}
