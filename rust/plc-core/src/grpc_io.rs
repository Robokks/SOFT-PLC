//! Native gRPC unary exchange; network work stays outside the scan.
use crate::{json_io::{self,Server,Transport,Worker,MAX_FRAME},memory::Result};
use serde_json::Value as J;
use std::{net::{SocketAddr,TcpListener},sync::{Arc,Mutex,atomic::Ordering},time::{Duration,Instant}};
use tonic::{Request,Response,Status};
use tonic::transport::{Channel,Endpoint};
use tokio_stream::wrappers::TcpListenerStream;
mod wire{tonic::include_proto!("softplc.io.v1");}
use wire::{BytesValue,io_client::IoClient,io_server::{Io,IoServer}};
pub struct GrpcClient{rt:tokio::runtime::Runtime,address:SocketAddr,client:Option<IoClient<Channel>>}
impl GrpcClient{
 pub fn new(address:SocketAddr)->Result<Self>{let rt=tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e|e.to_string())?;Ok(Self{rt,address,client:None})}
}
impl Transport for GrpcClient{
 fn exchange(&mut self,v:&J,d:Instant)->Result<J>{
  let payload=json_io::bytes(v,MAX_FRAME)?;
  let address=self.address;let client=&mut self.client;
  let r=self.rt.block_on(async{
   let left=json_io::remaining(d)?;
   tokio::time::timeout(left,async{
    if client.is_none(){
     let ep=Endpoint::from_shared(format!("http://{address}")).map_err(|e|e.to_string())?.connect_timeout(left);
     let ch=ep.connect().await.map_err(|e|e.to_string())?;
     *client=Some(IoClient::new(ch).max_decoding_message_size(MAX_FRAME+32).max_encoding_message_size(MAX_FRAME+32));
    }
    let mut req=Request::new(BytesValue{value:payload});req.set_timeout(json_io::remaining(d)?);
    let reply=client.as_mut().ok_or("missing gRPC channel")?.exchange(req).await.map_err(|e|e.to_string())?.into_inner();
    json_io::parse(&reply.value)
   }).await.map_err(|_|"gRPC deadline exceeded".to_owned())?
  });
  if r.is_err(){self.client=None;}r
 }
}
struct Service{server:Arc<Mutex<Server>>,slots:Arc<tokio::sync::Semaphore>}
#[tonic::async_trait]
impl Io for Service{
 async fn exchange(&self,req:Request<BytesValue>)->std::result::Result<Response<BytesValue>,Status>{
  let _permit=self.slots.try_acquire().map_err(|_|Status::resource_exhausted("RPC limit reached"))?;
  let request=json_io::parse(&req.into_inner().value).map_err(Status::invalid_argument)?;
  let reply=self.server.lock().map_err(|_|Status::internal("server lock poisoned"))?.exchange(request,MAX_FRAME).map_err(Status::failed_precondition)?;
  Ok(Response::new(BytesValue{value:json_io::bytes(&reply,MAX_FRAME).map_err(Status::internal)?}))
 }
}
pub struct GrpcServer{pub address:SocketAddr,_worker:Worker}
impl GrpcServer{
 pub fn bind(address:SocketAddr,server:Server,max:usize)->Result<Self>{
  if !(1..=32).contains(&max){return Err("invalid gRPC concurrency limit".into());}
  let listener=TcpListener::bind(address).map_err(|e|e.to_string())?;
  let address=listener.local_addr().map_err(|e|e.to_string())?;
  listener.set_nonblocking(true).map_err(|e|e.to_string())?;
  let rt=tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e|e.to_string())?;
  let shared=Arc::new(Mutex::new(server));
  let worker=Worker::start(move|stop|{rt.block_on(async move{
   let Ok(listener)=tokio::net::TcpListener::from_std(listener)else{return;};
   let service=Service{server:shared.clone(),slots:Arc::new(tokio::sync::Semaphore::new(max))};
   let shutdown=async move{while !stop.load(Ordering::Acquire){if let Ok(mut s)=shared.lock(){s.maintain();}tokio::time::sleep(Duration::from_millis(10)).await;}};
   let server=tonic::transport::Server::builder().concurrency_limit_per_connection(max).timeout(Duration::from_secs(5))
    .add_service(IoServer::new(service).max_decoding_message_size(MAX_FRAME+32).max_encoding_message_size(MAX_FRAME+32));
   let _=server.serve_with_incoming_shutdown(TcpListenerStream::new(listener),shutdown).await;
  });});
  Ok(Self{address,_worker:worker})
 }
}
