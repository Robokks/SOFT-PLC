use softplc_core::{mixed::{Body,Call,Language as L,MixedProgram,Ports,Transfer},memory::{Memory,Area,Address,Value},runtime::{Runtime,Program,VirtualIo,Io,State},scheduler::{Scheduler,Task,Config,Kind},sfc::{self,Action,Binding,Step,Guard,Transition,Qualifier},mitsubishi_il};
use std::time::Duration;
fn ms(n:u64)->Duration{Duration::from_millis(n)}
fn tag(m:&mut Memory,n:&str,area:Area,v:Value)->usize{m.declare(n,area,None,v).unwrap()}
fn bit(m:&mut Memory,n:&str,area:Area,v:bool)->usize{tag(m,n,area,Value::Bool(v))}
fn get(m:&Memory,n:&str)->Value{m.read(m.find(n).unwrap()).unwrap().clone()}
fn set(m:&mut Memory,n:&str,v:Value){m.write(m.find(n).unwrap(),v).unwrap();}
fn call(m:&Memory,name:&str,l:L,s:&str)->Call{Call::network(name,Body::compile(l,s,m,1000).unwrap(),m).unwrap()}
fn scheduler(calls:Vec<Call>)->Scheduler{
 Scheduler::new(vec![Task::mixed(Config{ob:1,kind:Kind::Main,period:ms(10),priority:1,watchdog:ms(1000)},MixedProgram::new(calls).unwrap())]).unwrap()
}
fn chart(m:&Memory,guard:usize,status:usize)->sfc::Chart{
 sfc::Chart::new(vec![Step{name:"Idle".into(),initial:true,actions:vec![]},Step{name:"Active".into(),initial:false,actions:vec![Binding{action:0,qualifier:Qualifier::N}]}],
 vec![Transition{from:vec![0],to:vec![1],guard:Guard::Bool{tag:guard,negated:false}}],
 vec![Action{name:"Active".into(),status:Some(status),body:sfc::Body::None}],m).unwrap()
}
const FBD_ADD:&str=r#"[{"nodes":[{"id":"r","kind":"READ","tag":"A"},{"id":"k","kind":"CONSTANT","type":"DINT","value":5},{"id":"add","kind":"ADD"},{"id":"w","kind":"WRITE","tag":"B"}],"wires":[{"from":{"node":"r","pin":"OUT"},"to":{"node":"add","pin":"IN1"}},{"from":{"node":"k","pin":"OUT"},"to":{"node":"add","pin":"IN2"}},{"from":{"node":"add","pin":"OUT"},"to":{"node":"w","pin":"IN"}}]}]"#;
const FBD_COPY:&str=r#"[{"nodes":[{"id":"r","kind":"READ","tag":"A"},{"id":"w","kind":"WRITE","tag":"M0"}],"wires":[{"from":{"node":"r","pin":"OUT"},"to":{"node":"w","pin":"IN"}}]}]"#;
#[test]fn stl_to_fbd_same_scan(){
 let mut m=Memory::default();tag(&mut m,"A",Area::Marker,Value::DInt(0));tag(&mut m,"B",Area::Db(1),Value::DInt(0));
 let mut s=scheduler(vec![call(&m,"STL",L::Stl,"L 17; T A"),call(&m,"FBD",L::Fbd,FBD_ADD)]);
 s.startup(&mut m).unwrap();s.execute(&mut m,ms(10)).unwrap();assert_eq!(get(&m,"B"),Value::DInt(22));assert_eq!(s.tasks()[0].diagnostics().cycles,1);
}
#[test]fn il_to_sfc_advances_marking_same_scan(){
 let mut m=Memory::default();mitsubishi_il::declare_device(&mut m,"X0").unwrap();let flag=mitsubishi_il::declare_device(&mut m,"M0").unwrap();let done=bit(&mut m,"Done",Area::Output,false);
 let c=Call::network("SFC",Body::Sequential(chart(&m,flag,done)),&m).unwrap();
 let mut s=scheduler(vec![call(&m,"IL",L::Il,"LD X0\nOUT M0\nEND"),c]);s.startup(&mut m).unwrap();set(&mut m,"X0",Value::Bool(true));s.execute(&mut m,ms(10)).unwrap();
 let p=s.tasks()[0].mixed_program().unwrap();assert!(p.calls()[1].chart().unwrap().step(1).unwrap().active);assert_eq!(get(&m,"Done"),Value::Bool(false));
 s.execute(&mut m,ms(10)).unwrap();assert_eq!(get(&m,"Done"),Value::Bool(true));
}
#[test]fn lad_coil_read_by_stl(){
 let mut m=Memory::default();bit(&mut m,"Enable",Area::Input,true);bit(&mut m,"Coil",Area::Marker,false);bit(&mut m,"Q",Area::Output,false);
 let lad=r#"[{"branches":[[{"tag":"Enable"}]],"coils":[{"tag":"Coil"}]}]"#;
 let mut s=scheduler(vec![call(&m,"LAD",L::Lad,lad),call(&m,"STL",L::Stl,"A Coil; = Q")]);s.startup(&mut m).unwrap();s.execute(&mut m,ms(10)).unwrap();assert_eq!(get(&m,"Q"),Value::Bool(true));
}
#[test]fn fbd_to_il_pipeline(){
 let mut m=Memory::default();bit(&mut m,"A",Area::Input,true);mitsubishi_il::declare_device(&mut m,"M0").unwrap();mitsubishi_il::declare_device(&mut m,"Y0").unwrap();
 let mut s=scheduler(vec![call(&m,"FBD",L::Fbd,FBD_COPY),call(&m,"IL",L::Il,"LD M0\nOUT Y0\nEND")]);s.startup(&mut m).unwrap();s.execute(&mut m,ms(10)).unwrap();assert_eq!(get(&m,"Y0"),Value::Bool(true));
}
#[test]fn nested_stl_fc_calls_il_fb_with_instance_db_and_ports(){
 let mut m=Memory::default();let start=bit(&mut m,"Start",Area::Input,true);let result=bit(&mut m,"Result",Area::Output,false);
 let input=bit(&mut m,"FC.Input",Area::Local,false);let cmd=bit(&mut m,"FC.Cmd",Area::Local,false);let ret=bit(&mut m,"FC.Return",Area::Local,false);let temp=bit(&mut m,"FC.Temp",Area::Local,false);
 let dbin=m.declare("M0",Area::Db(7),Some(Address{area:Area::Db(7),offset:0,bit:Some(0)}),Value::Bool(false)).unwrap();
 let dbout=m.declare("M1",Area::Db(7),Some(Address{area:Area::Db(7),offset:0,bit:Some(1)}),Value::Bool(false)).unwrap();
 let fb=Call::fb("IL_FB",7,Body::compile(L::Il,"LD M0\nSET M1\nEND",&m,100).unwrap(),Ports{inputs:vec![Transfer{from:cmd,to:dbin}],outputs:vec![Transfer{from:dbout,to:ret}]},&m).unwrap();
 let fc=Call::fc("STL_FC",Body::Calls(vec![
  call(&m,"before",L::Stl,"A FC.Input; = FC.Cmd"),fb,
  call(&m,"after",L::Stl,"A FC.Return; AN FC.Temp; = FC.Return; SET; = FC.Temp")]),
  vec![(input,Value::Bool(false)),(cmd,Value::Bool(false)),(ret,Value::Bool(false)),(temp,Value::Bool(false))],
  Ports{inputs:vec![Transfer{from:start,to:input}],outputs:vec![Transfer{from:ret,to:result}]},&m).unwrap();
 let mut s=scheduler(vec![fc]);s.startup(&mut m).unwrap();s.execute(&mut m,ms(10)).unwrap();assert_eq!(get(&m,"Result"),Value::Bool(true));assert_eq!(m.read_db(7,0,Some(1)).unwrap(),Value::Bool(true));
 set(&mut m,"Start",Value::Bool(false));s.execute(&mut m,ms(10)).unwrap();assert_eq!(get(&m,"Result"),Value::Bool(true));
 let p=s.tasks()[0].mixed_program().unwrap();assert_eq!(p.calls()[0].children().unwrap()[1].completed_calls(),2);
}
#[test]fn cpu_reset_clears_all_language_states(){
 let mut m=Memory::default();bit(&mut m,"En",Area::Input,true);
 for n in ["LadQ","StlQ","FbdQ","SfcQ","STQ"]{bit(&mut m,n,Area::Marker,false);}
 for n in ["X0","M0","M1"]{mitsubishi_il::declare_device(&mut m,n).unwrap();}set(&mut m,"X0",Value::Bool(true));
 let flag=m.find("M0").unwrap();let status=m.find("SfcQ").unwrap();
 let lad=r#"[{"branches":[[{"tag":"En"},{"kind":"R_TRIG","q":"LadQ"}]]}]"#;
 let fbd=r#"[{"nodes":[{"id":"r","kind":"READ","tag":"En"},{"id":"k","kind":"CONSTANT","type":"BOOL","value":false},{"id":"s","kind":"SR"},{"id":"w","kind":"WRITE","tag":"FbdQ"}],"wires":[{"from":{"node":"r","pin":"OUT"},"to":{"node":"s","pin":"S"}},{"from":{"node":"k","pin":"OUT"},"to":{"node":"s","pin":"R"}},{"from":{"node":"s","pin":"Q"},"to":{"node":"w","pin":"IN"}}]}]"#;
 let stl=softplc_core::stl::compile_with_instances("CALL C(CU := En, R := FALSE, PV := 1, Q => StlQ)",&m,100,&[("C",softplc_core::st::FbKind::Ctu)]).unwrap();
 let st=softplc_core::st::compile_with_instances("E(CLK := En, Q => STQ);",&m,100,&[("E",softplc_core::st::FbKind::RTrig)]).unwrap();
 let calls=vec![call(&m,"LAD",L::Lad,lad),Call::network("STL",Body::Compiled{language:L::Stl,vm:stl},&m).unwrap(),call(&m,"IL",L::Il,"LDP X0\nOUT M0\nLD X0\nSET M1\nEND"),call(&m,"FBD",L::Fbd,fbd),Call::network("SFC",Body::Sequential(chart(&m,flag,status)),&m).unwrap(),Call::network("ST",Body::Compiled{language:L::St,vm:st},&m).unwrap()];
 // X0 reset restores its declared false value; an I/O adapter supplies it each scan.
 struct Input;impl Io for Input{fn read_inputs(&mut self,m:&mut Memory)->Result<(),String>{set(m,"X0",Value::Bool(true));Ok(())}fn write_outputs(&mut self,_:&Memory)->Result<(),String>{Ok(())}}
 let mut r=Runtime::new(m,scheduler(calls),Input,ms(10),ms(1000)).unwrap();r.start().unwrap();r.run_once().unwrap();assert_eq!(get(r.memory(),"LadQ"),Value::Bool(true));assert_eq!(get(r.memory(),"STQ"),Value::Bool(true));std::thread::sleep(ms(12));r.run_once().unwrap();
 for n in ["LadQ","STQ","M0"]{assert_eq!(get(r.memory(),n),Value::Bool(false));}for n in ["StlQ","FbdQ","SfcQ","M1"]{assert_eq!(get(r.memory(),n),Value::Bool(true));}
 r.stop().unwrap();r.reset().unwrap();let p=r.program().tasks()[0].mixed_program().unwrap();assert_eq!(p.completed_scans(),0);assert!(p.calls()[4].chart().unwrap().step(0).unwrap().active);
 for n in ["LadQ","STQ","M0","M1","StlQ","FbdQ","SfcQ"]{assert_eq!(get(r.memory(),n),Value::Bool(false));}
 r.start().unwrap();r.run_once().unwrap();for n in ["LadQ","STQ","M0","M1","StlQ","FbdQ"]{assert_eq!(get(r.memory(),n),Value::Bool(true));}assert_eq!(get(r.memory(),"SfcQ"),Value::Bool(false));
}
#[test]fn deterministic_full_scan_one_io_exchange(){
 let mut m=Memory::default();tag(&mut m,"A",Area::Marker,Value::DInt(0));tag(&mut m,"B",Area::Marker,Value::DInt(0));bit(&mut m,"Q",Area::Output,false);
 let calls=vec![call(&m,"inc",L::Stl,"L A; L 1; +D; T A"),call(&m,"fbd",L::Fbd,FBD_ADD),call(&m,"output",L::St,"Q := B = A + 5;")];
 use std::sync::{Arc,atomic::{AtomicUsize,Ordering}};
 struct Count{reads:Arc<AtomicUsize>,writes:Arc<AtomicUsize>}
 impl Io for Count{fn read_inputs(&mut self,_:&mut Memory)->Result<(),String>{self.reads.fetch_add(1,Ordering::Relaxed);Ok(())}fn write_outputs(&mut self,_:&Memory)->Result<(),String>{self.writes.fetch_add(1,Ordering::Relaxed);Ok(())}}
 let reads=Arc::new(AtomicUsize::new(0));let writes=Arc::new(AtomicUsize::new(0));
 let mut r=Runtime::new(m,scheduler(calls),Count{reads:reads.clone(),writes:writes.clone()},ms(10),ms(1000)).unwrap();r.start().unwrap();let baseline=writes.load(Ordering::Relaxed);
 for i in 1..=5{if i>1{std::thread::sleep(ms(12));}r.run_once().unwrap();assert_eq!(get(r.memory(),"A"),Value::DInt(i));assert_eq!(get(r.memory(),"B"),Value::DInt(i+5));assert_eq!(get(r.memory(),"Q"),Value::Bool(true));assert_eq!(r.program().tasks()[0].mixed_program().unwrap().completed_scans(),i as u64);}
 assert_eq!(reads.load(Ordering::Relaxed),5);assert_eq!(writes.load(Ordering::Relaxed)-baseline,5);
 assert_eq!(r.program().tasks()[0].diagnostics().cycles,5);assert!(r.program().tasks()[0].mixed_program().unwrap().calls().iter().all(|c|c.completed_calls()==5));
}
#[test]fn fault_propagates_with_call_path_and_skips_remaining_calls(){
 let mut m=Memory::default();bit(&mut m,"Q",Area::Output,false);tag(&mut m,"D",Area::Marker,Value::DInt(0));bit(&mut m,"After",Area::Marker,false);
 let bad=Call::fc("FC_bad",Body::Calls(vec![call(&m,"division",L::Stl,"L 1; L D; /D; T D")]),vec![],Ports::default(),&m).unwrap();
 let calls=vec![call(&m,"before",L::St,"Q := TRUE;"),bad,call(&m,"after",L::St,"After := TRUE;")];
 let mut r=Runtime::new(m,scheduler(calls),VirtualIo,ms(10),ms(1000)).unwrap();r.start().unwrap();let e=r.run_once().unwrap_err();assert!(e.contains("OB1")&&e.contains("FC_bad")&&e.contains("division"));assert_eq!(r.state(),State::Fault);assert_eq!(get(r.memory(),"Q"),Value::Bool(false));assert_eq!(get(r.memory(),"After"),Value::Bool(false));assert_eq!(r.program().tasks()[0].mixed_program().unwrap().completed_scans(),0);
 r.reset().unwrap();assert_eq!(r.state(),State::Stop);
}
#[test]fn rejects_invalid_ports_and_duplicate_instance_ownership(){
 let mut m=Memory::default();let i=bit(&mut m,"I",Area::Input,false);let d=tag(&mut m,"D",Area::Db(1),Value::DInt(0));let local=bit(&mut m,"Local",Area::Local,false);
 let empty=||Body::compile(L::St,"",&m,100).unwrap();
 assert!(Call::fb("bad",2,empty(),Ports::default(),&m).is_err());
 assert!(Call::fb("bad",1,empty(),Ports{inputs:vec![Transfer{from:i,to:d}],outputs:vec![]},&m).is_err());
 assert!(Call::fc("bad",empty(),vec![(local,Value::Bool(false))],Ports{inputs:vec![],outputs:vec![Transfer{from:local,to:i}]},&m).is_err());
 let a=Call::fb("a",1,empty(),Ports::default(),&m).unwrap();let b=Call::fb("b",1,empty(),Ports::default(),&m).unwrap();assert!(MixedProgram::new(vec![a,b]).is_err());
}
