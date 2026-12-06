use softplc_host::{connected::{Config,Connected,Protocol,Role},Project,get};
use softplc_core::{memory::Value,runtime::State};
use serde_json::{json,Value as J};
use std::time::{Duration,Instant};
fn config(v:J)->Config{serde_json::from_value(v).unwrap()}
fn link(protocol:&str,role:&str,addr:&str,inputs:J,outputs:J)->J{
 let mut v=json!({"name":"test","protocol":protocol,"role":role,"endpoint":addr,"period_ms":10,"timeout_ms":100,"lease_ms":1000,"failure":"hold","inputs":inputs,"outputs":outputs});
 if protocol=="modbus_tcp"{v["unit"]=json!(1);}
 v
}
fn mapping(protocol:&str,tag:&str,channel:&str,addr:u16)->J{
 if protocol=="modbus_tcp"{json!({"tag":tag,"area":"coil","address":addr,"format":"bool"})}
 else{json!({"tag":tag,"channel":channel})}
}
fn pair(protocol:&str){
 let mut server_project=Project::default();
 server_project.obs[0].networks[0].source="Motor := Start;".into();
 let server=link(protocol,"server","127.0.0.1:0",json!([mapping(protocol,"Start","command",0)]),json!([mapping(protocol,"Motor","feedback",1)]));
 let mut s=Connected::build(&server_project,&config(json!({"version":1,"links":[server]})),false).unwrap();
 assert_eq!(s.cpu.state(),State::Stop);
 let endpoint=s.endpoints[0].address.unwrap().to_string();
 let mut client_project=Project::default();client_project.obs[0].networks[0].source="Motor := TRUE;".into();
 let client=link(protocol,"client",&endpoint,json!([mapping(protocol,"Start","feedback",1)]),json!([mapping(protocol,"Motor","command",0)]));
 let mut c=Connected::build(&client_project,&config(json!({"version":1,"links":[client]})),false).unwrap();
 s.cpu.start().unwrap();c.cpu.start().unwrap();
 let deadline=Instant::now()+Duration::from_secs(5);
 loop{
  s.cpu.run_due().unwrap();c.cpu.run_due().unwrap();
  if get(&c.cpu,"Start").unwrap()==&Value::Bool(true)&&get(&s.cpu,"Motor").unwrap()==&Value::Bool(true){break;}
  assert!(Instant::now()<deadline,"{} did not exchange: server {:?}, client {:?}",protocol,s.cpu.memory().snapshot(),c.cpu.memory().snapshot());
  std::thread::sleep(Duration::from_millis(3));
 }
 c.shutdown().unwrap();assert_eq!(c.cpu.state(),State::Stop);assert_eq!(get(&c.cpu,"Motor").unwrap(),&Value::Bool(false));
 let deadline=Instant::now()+Duration::from_secs(2);
 loop{ s.cpu.run_due().unwrap();if get(&s.cpu,"Motor").unwrap()==&Value::Bool(false){break;}assert!(Instant::now()<deadline,"disabled exchange not received: {protocol}");std::thread::sleep(Duration::from_millis(3));}
 s.shutdown().unwrap();
}
#[test]fn actual_tcp_connected_cpu(){pair("tcp");}
#[test]fn actual_udp_connected_cpu(){pair("udp");}
#[test]fn actual_grpc_connected_cpu(){pair("grpc");}
#[test]fn actual_modbus_tcp_connected_cpu(){pair("modbus_tcp");}
#[test]fn rejects_unsafe_or_invalid_configs_before_open(){
 let p=Project::default();
 let l=link("tcp","server","127.0.0.1:0",json!([{"tag":"Start","channel":"start"}]),json!([{"tag":"Motor","channel":"motor"}]));
 let reject=|l:J|assert!(Connected::build(&p,&config(json!({"version":1,"links":[l]})),false).is_err());
 let mut bad=l.clone();bad["endpoint"]=json!("0.0.0.0:0");reject(bad);
 let mut bad=l.clone();bad["inputs"][0]["tag"]=json!("Motor");reject(bad);
 let mut bad=l.clone();bad["inputs"][0]["tag"]=json!("missing");reject(bad);
 let mut bad=l.clone();bad["lease_ms"]=json!(1);reject(bad);
 let mut bad=l.clone();bad["inputs"][0]["address"]=json!(0);reject(bad);
 let mut bad=l.clone();bad["protocol"]=json!("modbus_rtu");reject(bad);
 let mut another=l.clone();another["name"]=json!("other");
 assert!(Connected::build(&p,&config(json!({"version":1,"links":[l,another]})),false).is_err());
 assert!(serde_json::from_value::<Config>(json!({"version":1,"links":[],"unexpected":true})).is_err());
}
#[test]fn two_servers_share_one_scan_with_distinct_owners(){
 let p=Project::default();
 let a=link("tcp","server","127.0.0.1:0",json!([{"tag":"Start","channel":"start"}]),json!([{"tag":"Motor","channel":"motor"}]));
 let mut b=link("udp","server","127.0.0.1:0",json!([{"tag":"Stop","channel":"stop"}]),json!([{"tag":"Motor","channel":"motor"}]));b["name"]=json!("udp");
 let mut cpu=Connected::build(&p,&config(json!({"version":1,"links":[a,b]})),false).unwrap();assert_eq!(cpu.endpoints.len(),2);
 assert_eq!(cpu.endpoints[0].protocol,Protocol::Tcp);assert_eq!(cpu.endpoints[1].role,Role::Server);
 cpu.cpu.start().unwrap();cpu.cpu.tick().unwrap();assert_eq!(cpu.cpu.diagnostics().cycles,1);cpu.shutdown().unwrap();
}
