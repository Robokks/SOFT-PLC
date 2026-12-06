use softplc_studio::{project::{Project,Tag,Region,Network,Lang,Import,ImportKind},worker::{Worker,Command}};
use softplc_core::{memory::Value,runtime::State};
use std::{time::{Duration,Instant},path::PathBuf};
fn temp()->PathBuf{std::env::temp_dir().join(format!("softplc-studio-{}-{}.json",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()))}
fn val(c:&softplc_studio::project::Cpu,n:&str)->Value{c.memory().read(c.memory().find(n).unwrap()).unwrap().clone()}
#[test]fn native_project_roundtrip_and_real_scan(){
 let p=Project::default();let file=temp();p.save(&file).unwrap();assert!(p.save(&file).is_err());let p=Project::load(&file).unwrap();std::fs::remove_file(file).unwrap();
 let mut c=p.compile().unwrap();c.set_virtual_input("Start",Value::Bool(true)).unwrap();assert!(c.set_virtual_input("Motor",Value::Bool(true)).is_err());c.start().unwrap();c.run_once().unwrap();assert_eq!(val(&c,"Motor"),Value::Bool(true));c.stop().unwrap();assert_eq!(val(&c,"Motor"),Value::Bool(false));c.reset().unwrap();assert_eq!(val(&c,"Start"),Value::Bool(false));
}
#[test]fn all_language_project_builds(){
 let mut p=Project::default();for n in ["X0","Y0","M0"]{p.tags.push(Tag::new(n,if n=="X0"{Region::Input}else if n=="Y0"{Region::Output}else{Region::Marker}));}
 p.obs[0].networks=vec![
 Network{name:"ST".into(),language:Lang::ST,source:"Motor := Start;".into()},
 Network{name:"LAD".into(),language:Lang::LAD,source:r#"[{"branches":[[{"tag":"Start"}]],"coils":[{"tag":"Motor"}]}]"#.into()},
 Network{name:"STL".into(),language:Lang::STL,source:"A Motor; = M0".into()},
 Network{name:"IL".into(),language:Lang::IL,source:"LD M0\nOUT Y0\nEND".into()},
 Network{name:"FBD".into(),language:Lang::FBD,source:r#"[{"nodes":[{"id":"a","kind":"READ","tag":"Y0"},{"id":"b","kind":"WRITE","tag":"Motor"}],"wires":[{"from":{"node":"a","pin":"OUT"},"to":{"node":"b","pin":"IN"}}]}]"#.into()},
 Network{name:"SFC".into(),language:Lang::SFC,source:r#"{"steps":[{"name":"Idle","initial":true,"actions":[]}],"transitions":[],"actions":[]}"#.into()}];
 let mut c=p.compile().unwrap();c.set_virtual_input("Start",Value::Bool(true)).unwrap();c.start().unwrap();c.run_once().unwrap();assert_eq!(val(&c,"Y0"),Value::Bool(true));assert_eq!(val(&c,"Motor"),Value::Bool(true));
}
#[test]fn invalid_project_fails_build(){
 let mut p=Project::default();p.obs[0].networks[0].source="Motor := Unknown;".into();assert!(p.compile().is_err());p.obs[0].networks[0].source="Motor := Start;".into();p.tags.push(p.tags[0].clone());assert!(p.compile().is_err());
}
fn wait(w:&Worker,f:impl Fn(&softplc_studio::worker::Snapshot)->bool){let start=Instant::now();while !f(&w.snapshot()){assert!(start.elapsed()<Duration::from_secs(5),"snapshot: {:?}",w.snapshot());std::thread::sleep(Duration::from_millis(10));}}
#[test]fn worker_build_run_stop_reset_and_failed_build_invalidation(){
 let w=Worker::new();w.send(Command::Build(Project::default())).unwrap();wait(&w,|s|s.loaded);w.send(Command::Input("Start".into(),"TRUE".into())).unwrap();w.send(Command::Run).unwrap();
 wait(&w,|s|s.state==State::Run&&s.tags.iter().any(|t|t.name=="Motor"&&t.value==Value::Bool(true)));
 w.send(Command::Stop).unwrap();wait(&w,|s|s.state==State::Stop);w.send(Command::Reset).unwrap();wait(&w,|s|s.cycles==0&&s.message=="CPU reset");
 w.send(Command::Step).unwrap();wait(&w,|s|s.cycles==1&&s.state==State::Stop);
 let mut p=Project::default();p.obs[0].networks[0].source="bad code".into();w.send(Command::Build(p)).unwrap();wait(&w,|s|!s.loaded&&s.message.starts_with("Error:"));
}
#[test]fn import_inspect_and_build_gx_csv(){
 let path=temp();let csv="Demo\nPLC Information:\tFX3U\nStep No.\tLine Statement\tInstruction\tI/O (Device)\tP/I Statement\tNote\n0\t\tLD\tX0\t\t\n1\t\tOUT\tY0\t\t\n2\t\tEND\t\t\t\n";
 std::fs::write(&path,csv).unwrap();let import=Import{kind:ImportKind::GxCsv,path:path.to_string_lossy().into(),selected:"MAIN".into(),instance_db:String::new(),hex_xy:false,timer_base_ms:100,tia_schedule:vec![],gx_series:Default::default(),gx_ranges:None};assert_eq!(import.inspect().unwrap().executable,vec!["MAIN"]);
 let p=Project{import:Some(import),..Default::default()};let mut c=p.compile().unwrap();std::fs::remove_file(path).unwrap();c.set_virtual_input("X0",Value::Bool(true)).unwrap();c.start().unwrap();c.run_once().unwrap();assert_eq!(val(&c,"Y0"),Value::Bool(true));
}

#[test]fn scheduling_and_paced_metrics_in_worker(){
 let w=Worker::new();
 wait(&w,|s|!s.available_cores.is_empty());
 let core=w.snapshot().available_cores[0];
 w.send(Command::Configure(softplc_platform::Config{core:Some(core),realtime:false,fifo_priority:1})).unwrap();
 wait(&w,|s|s.scheduling.core==Some(core));
 w.send(Command::Build(Project::default())).unwrap();wait(&w,|s|s.loaded);
 w.send(Command::Run).unwrap();wait(&w,|s|s.scheduling_active&&s.wake_samples>=2);
 let s=w.snapshot();assert!(s.min_us.unwrap()<=s.mean_us&&s.mean_us<=s.max_us);
 w.send(Command::Stop).unwrap();wait(&w,|s|s.state==State::Stop&&!s.scheduling_active);
}

#[test]fn connected_studio_worker_actual_tcp_lifecycle(){
 use softplc_host::connected::{Config,Connected};
 use serde_json::json;
 let w=Worker::new();let path=temp();
 let server=json!({"version":1,"links":[{"name":"studio","protocol":"tcp","role":"server","endpoint":"127.0.0.1:0","period_ms":10,"timeout_ms":100,"lease_ms":1000,"failure":"zero","inputs":[{"tag":"Start","channel":"command"}],"outputs":[{"tag":"Motor","channel":"feedback"}]}]});
 std::fs::write(&path,serde_json::to_vec(&server).unwrap()).unwrap();
 w.send(Command::BuildConnected{project:Project::default(),path:path.clone(),allow_external:false}).unwrap();
 wait(&w,|s|s.loaded&&s.connected&&s.connections.len()==1);
 let endpoint=w.snapshot().connections[0].endpoint.address.unwrap();
 assert_eq!(w.snapshot().state,State::Stop);
 w.send(Command::Step).unwrap();wait(&w,|s|s.message.contains("STEP unavailable"));
 w.send(Command::Input("Start".into(),"TRUE".into())).unwrap();wait(&w,|s|s.message.contains("host writes disabled"));
 let mut p=Project::default();p.obs[0].networks[0].source="Motor := TRUE;".into();
 let config:Config=serde_json::from_value(json!({"version":1,"links":[{"name":"client","protocol":"tcp","role":"client","endpoint":endpoint.to_string(),"period_ms":10,"timeout_ms":100,"lease_ms":1000,"failure":"zero","inputs":[{"tag":"Start","channel":"feedback"}],"outputs":[{"tag":"Motor","channel":"command"}]}]})).unwrap();
 let mut c=Connected::build(&p,&config,false).unwrap();
 w.send(Command::Run).unwrap();wait(&w,|s|s.state==State::Run);c.cpu.start().unwrap();
 let deadline=Instant::now()+Duration::from_secs(5);
 loop{c.cpu.run_due().unwrap();let s=w.snapshot();if s.tags.iter().any(|t|t.name=="Motor"&&t.value==Value::Bool(true))&&softplc_host::get(&c.cpu,"Start").unwrap()==&Value::Bool(true){break;}assert!(Instant::now()<deadline,"{:?}",s);std::thread::sleep(Duration::from_millis(3));}
 w.send(Command::Disconnect).unwrap();wait(&w,|s|s.message.contains("STOP before disconnect"));
 w.send(Command::Stop).unwrap();wait(&w,|s|s.state==State::Stop&&s.tags.iter().any(|t|t.name=="Motor"&&t.value==Value::Bool(false)));
 w.send(Command::Reset).unwrap();wait(&w,|s|s.message=="CPU reset");
 w.send(Command::Disconnect).unwrap();wait(&w,|s|!s.loaded&&!s.connected);
 c.shutdown().unwrap();
 // Rebuild offline and prove virtual input behavior is unchanged.
 w.send(Command::Build(Project::default())).unwrap();wait(&w,|s|s.loaded&&!s.connected);
 w.send(Command::Input("Start".into(),"TRUE".into())).unwrap();wait(&w,|s|s.message=="Input Start updated");
 std::fs::remove_file(path).unwrap();
}
#[test]fn connected_build_rejects_external_without_opt_in_and_invalidates_old_cpu(){
 let w=Worker::new();w.send(Command::Build(Project::default())).unwrap();wait(&w,|s|s.loaded);
 let path=temp();std::fs::write(&path,r#"{"version":1,"links":[{"name":"bad","protocol":"tcp","role":"server","endpoint":"0.0.0.0:0","period_ms":10,"timeout_ms":100,"lease_ms":1000,"failure":"zero","inputs":[],"outputs":[{"tag":"Motor","channel":"motor"}]}]}"#).unwrap();
 w.send(Command::BuildConnected{project:Project::default(),path:path.clone(),allow_external:false}).unwrap();wait(&w,|s|!s.loaded&&s.message.contains("external endpoint"));
 w.send(Command::Run).unwrap();wait(&w,|s|s.message.contains("build first"));std::fs::remove_file(path).unwrap();
}
