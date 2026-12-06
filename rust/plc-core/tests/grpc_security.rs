use softplc_core::{memory::{Memory,Area,Value},exchange::{link,Failure},runtime::Io,json_io::{Server,Transport},grpc_io::{GrpcClient,GrpcServer,ClientSecurity,ServerSecurity}};
use rcgen::{CertificateParams,KeyPair,IsCa,BasicConstraints,ExtendedKeyUsagePurpose};
use std::time::{Duration,Instant};
const TOKEN:&str="test-only-secret-123456789";
struct Certs{ca:Vec<u8>,server:(Vec<u8>,Vec<u8>),client:(Vec<u8>,Vec<u8>)}
fn certs()->Certs{
 let mut ca=CertificateParams::new(vec![]).unwrap();ca.is_ca=IsCa::Ca(BasicConstraints::Unconstrained);let key=KeyPair::generate().unwrap();let ca=ca.self_signed(&key).unwrap();
 let issue=|client:bool|{let mut p=CertificateParams::new(vec!["localhost".into()]).unwrap();p.extended_key_usages=vec![if client{ExtendedKeyUsagePurpose::ClientAuth}else{ExtendedKeyUsagePurpose::ServerAuth}];let k=KeyPair::generate().unwrap();let c=p.signed_by(&k,&ca,&key).unwrap();(c.pem().into_bytes(),k.serialize_pem().into_bytes())};
 Certs{ca:ca.pem().into_bytes(),server:issue(false),client:issue(true)}
}
fn setup()->(Memory,softplc_core::exchange::ScanLink,Server){
 let mut m=Memory::default();let i=m.declare("I",Area::Input,None,Value::Int(0)).unwrap();let q=m.declare("Q",Area::Output,None,Value::Int(42)).unwrap();
 let (mut scan,w)=link(&m,vec![i],vec![q],Failure::Hold,Duration::from_secs(15)).unwrap();scan.write_outputs(&m).unwrap();
 let s=Server::new(w,vec!["cmd".into()],vec!["read".into()],Duration::from_secs(15),4).unwrap();(m,scan,s)
}
fn request()->serde_json::Value{serde_json::json!({"version":1,"session":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","seq":1,"outputs_enabled":false,"lease_ms":1000,"outputs":{"cmd":5}})}
fn exchange(c:&mut GrpcClient)->Result<serde_json::Value,String>{c.exchange(&request(),Instant::now()+Duration::from_secs(2))}
#[test]fn tls_and_bearer_auth(){
 let cert=certs();let(_,_,s)=setup();
 let server=GrpcServer::secure("127.0.0.1:0".parse().unwrap(),s,4,ServerSecurity{cert_pem:cert.server.0,key_pem:cert.server.1,client_ca_pem:None,token:Some(TOKEN.into())}).unwrap();
 let make=|domain:&str,token:Option<String>,ca:Vec<u8>|GrpcClient::secure(server.address,ClientSecurity{ca_pem:ca,domain:domain.into(),identity:None,token}).unwrap();
 assert!(exchange(&mut make("localhost",None,cert.ca.clone())).is_err());
 assert!(exchange(&mut make("localhost",Some("wrong-secret-123456".into()),cert.ca.clone())).is_err());
 assert!(exchange(&mut make("wrong.example",Some(TOKEN.into()),cert.ca.clone())).is_err());
 assert!(exchange(&mut make("localhost",Some(TOKEN.into()),certs().ca)).is_err());
 assert_eq!(exchange(&mut make("localhost",Some(TOKEN.into()),cert.ca)).unwrap()["inputs"]["read"],42);
}
#[test]fn mutual_tls_requires_trusted_client_certificate(){
 let cert=certs();let(_,_,s)=setup();
 let server=GrpcServer::secure("127.0.0.1:0".parse().unwrap(),s,4,ServerSecurity{cert_pem:cert.server.0,key_pem:cert.server.1,client_ca_pem:Some(cert.ca.clone()),token:Some(TOKEN.into())}).unwrap();
 let make=|identity|GrpcClient::secure(server.address,ClientSecurity{ca_pem:cert.ca.clone(),domain:"localhost".into(),identity,token:Some(TOKEN.into())}).unwrap();
 assert!(exchange(&mut make(None)).is_err());assert!(exchange(&mut make(Some(certs().client))).is_err());assert_eq!(exchange(&mut make(Some(cert.client))).unwrap()["ack"],1);
}
