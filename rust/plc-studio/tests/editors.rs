use softplc_studio::{editor as e,project::{Project,Lang,Network},worker::{Worker,Command}};
use softplc_core::{memory::Value,runtime::State};
use serde_json::json;
use std::time::{Duration,Instant};
fn project(l:Lang,v:serde_json::Value)->Project{let mut p=Project::default();let mut n=Network{name:"Graph".into(),language:l,source:String::new()};e::save(&mut n,&v).unwrap();assert_eq!(e::parse(&n).unwrap(),v);p.obs[0].networks=vec![n];p}
fn get(c:&softplc_studio::project::Cpu,n:&str)->Value{c.memory().read(c.memory().find(n).unwrap()).unwrap().clone()}
#[test]fn lad_edit_roundtrip_and_execution(){
 let mut v=e::sample(Lang::LAD);v[0]["branches"][0].as_array_mut().unwrap().clear();
 v[0]["branches"][0].as_array_mut().unwrap().push(e::ladder_element("NO","Start"));
 v[0]["branches"][0].as_array_mut().unwrap().push(e::ladder_element("NC","Stop"));
 let mut c=project(Lang::LAD,v).compile().unwrap();c.set_virtual_input("Start",Value::Bool(true)).unwrap();c.start().unwrap();c.tick().unwrap();assert_eq!(get(&c,"Motor"),Value::Bool(true));c.set_virtual_input("Stop",Value::Bool(true)).unwrap();c.tick().unwrap();assert_eq!(get(&c,"Motor"),Value::Bool(false));
}
#[test]fn lad_edge_contacts_use_tag_history_not_rung_power(){
 for k in ["P","N"]{
 let v=json!([{"branches":[[e::ladder_element("NO","Stop"),e::ladder_element(k,"Start")]],"coils":[{"tag":"Motor"}]}]);
 let mut c=project(Lang::LAD,v).compile().unwrap();c.set_virtual_input("Start",Value::Bool(k=="N")).unwrap();c.start().unwrap();c.tick().unwrap();
 c.set_virtual_input("Start",Value::Bool(k=="P")).unwrap();c.tick().unwrap();assert_eq!(get(&c,"Motor"),Value::Bool(false));
 c.set_virtual_input("Stop",Value::Bool(true)).unwrap();c.tick().unwrap();assert_eq!(get(&c,"Motor"),Value::Bool(false));
 c.set_virtual_input("Start",Value::Bool(k=="N")).unwrap();c.tick().unwrap();
 c.set_virtual_input("Start",Value::Bool(k=="P")).unwrap();c.tick().unwrap();assert_eq!(get(&c,"Motor"),Value::Bool(true));c.tick().unwrap();assert_eq!(get(&c,"Motor"),Value::Bool(false));
 }
}
#[test]fn fbd_edit_wire_roundtrip_and_execution(){
 let mut v=json!([{"nodes":[e::fbd_node("READ","a","Start"),e::fbd_node("NOT","b",""),e::fbd_node("WRITE","c","Motor")],"wires":[]}]);
 e::wire(&mut v[0],("a","OUT"),("b","IN")).unwrap();e::wire(&mut v[0],("b","OUT"),("c","IN")).unwrap();
 assert!(e::wire(&mut v[0],("b","IN"),("c","IN")).is_err());
 let mut c=project(Lang::FBD,v.clone()).compile().unwrap();c.start().unwrap();c.tick().unwrap();assert_eq!(get(&c,"Motor"),Value::Bool(true));c.set_virtual_input("Start",Value::Bool(true)).unwrap();c.tick().unwrap();assert_eq!(get(&c,"Motor"),Value::Bool(false));
 e::delete_node(&mut v[0],"b");assert_eq!(v[0]["wires"].as_array().unwrap().len(),0);assert!(project(Lang::FBD,v).compile().is_err());
}
#[test]fn sfc_edit_roundtrip_and_execution(){
 let mut v=e::sample(Lang::SFC);v["transitions"][0]["from"]=json!([]);v["transitions"][0]["to"]=json!([]);
 e::arc(&mut v,0,0,true).unwrap();e::arc(&mut v,1,0,false).unwrap();
 e::arc(&mut v,1,0,false).unwrap();assert_eq!(v["transitions"][0]["to"],json!([1]));
 for q in e::QUALIFIERS{let mut a=v.clone();a["steps"][1]["actions"][0]["qualifier"]=json!(q);if e::timed(q){a["steps"][1]["actions"][0]["duration_ms"]=json!(100);}assert!(project(Lang::SFC,a).compile().is_ok(),"{q}");}
 let mut c=project(Lang::SFC,v.clone()).compile().unwrap();c.start().unwrap();c.tick().unwrap();assert_eq!(get(&c,"Motor"),Value::Bool(false));c.set_virtual_input("Start",Value::Bool(true)).unwrap();c.tick().unwrap();c.tick().unwrap();assert_eq!(get(&c,"Motor"),Value::Bool(true));c.set_virtual_input("Start",Value::Bool(false)).unwrap();c.set_virtual_input("Stop",Value::Bool(true)).unwrap();c.tick().unwrap();c.tick().unwrap();assert_eq!(get(&c,"Motor"),Value::Bool(false));
 e::delete_action(&mut v,0);assert_eq!(v["steps"][1]["actions"],json!([]));e::delete_step(&mut v,1);assert_eq!(v["transitions"],json!([]));
}
fn wait(w:&Worker,f:impl Fn(&softplc_studio::worker::Snapshot)->bool){let t=Instant::now();while !f(&w.snapshot()){assert!(t.elapsed()<Duration::from_secs(5),"{:?}",w.snapshot());std::thread::sleep(Duration::from_millis(10));}}
#[test]fn live_overlay_uses_actual_worker_snapshots_and_hides_stale_values(){
 let w=Worker::new();w.send(Command::Build(project(Lang::LAD,e::sample(Lang::LAD)))).unwrap();wait(&w,|s|s.loaded);
 w.send(Command::Run).unwrap();wait(&w,|s|s.state==State::Run&&e::Overlay::new(s,true).value("Motor")==Some(&Value::Bool(false)));
 w.send(Command::Input("Start".into(),"TRUE".into())).unwrap();wait(&w,|s|e::Overlay::new(s,true).value("Motor")==Some(&Value::Bool(true)));
 let s=w.snapshot();assert!(e::Overlay::new(&s,false).value("Motor").is_none());assert!(e::Overlay::new(&s,true).value("unknown").is_none());
 w.send(Command::Stop).unwrap();wait(&w,|s|s.state==State::Stop);assert!(e::Overlay::new(&w.snapshot(),true).value("Motor").is_none());
}
