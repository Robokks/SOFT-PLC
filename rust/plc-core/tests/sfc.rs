use softplc_core::{sfc::{Action,Binding,Body,Chart,Guard,Qualifier as Q,Step,Transition},memory::{Memory,Area,Value},runtime::{Program,Runtime,VirtualIo,State},scheduler::{Scheduler,Task,Config,Kind},fbd};
use std::time::Duration;
fn ms(n:u64)->Duration{Duration::from_millis(n)}
fn tag(m:&mut Memory,n:&str,area:Area)->usize{m.declare(n,area,None,Value::Bool(false)).unwrap()}
fn put(m:&mut Memory,id:usize,v:bool){m.write(id,Value::Bool(v)).unwrap();}
fn read(m:&Memory,id:usize)->bool{m.read(id).unwrap()==&Value::Bool(true)}
fn step(n:&str,initial:bool,actions:Vec<Binding>)->Step{Step{name:n.into(),initial,actions}}
fn bind(action:usize,qualifier:Q)->Binding{Binding{action,qualifier}}
fn action(n:&str,status:usize)->Action{Action{name:n.into(),status:Some(status),body:Body::None}}
fn tr(from:usize,to:usize,guard:Guard)->Transition{Transition{from:vec![from],to:vec![to],guard}}
fn guard(tag:usize)->Guard{Guard::Bool{tag,negated:false}}
fn fixture(q:Q)->(Memory,Chart,usize,usize,usize){
 let mut m=Memory::default();let a=tag(&mut m,"Action",Area::Output);let leave=tag(&mut m,"Leave",Area::Input);let reset=tag(&mut m,"Reset",Area::Input);
 let chart=Chart::new(vec![step("A",true,vec![bind(0,q)]),step("B",false,vec![]),step("Reset",false,vec![bind(0,Q::R)])],vec![tr(0,1,guard(leave)),tr(1,2,guard(reset))],vec![action("A",a)],&m).unwrap();
 (m,chart,a,leave,reset)
}
fn scan(c:&mut Chart,m:&mut Memory,a:usize,expected:bool){c.scan(m,ms(10)).unwrap();assert_eq!(read(m,a),expected);}
#[test]fn qualifier_n(){let(mut m,mut c,a,l,_)=fixture(Q::N);scan(&mut c,&mut m,a,true);put(&mut m,l,true);scan(&mut c,&mut m,a,true);scan(&mut c,&mut m,a,false);}
#[test]fn qualifier_s(){let(mut m,mut c,a,l,_)=fixture(Q::S);put(&mut m,l,true);scan(&mut c,&mut m,a,true);scan(&mut c,&mut m,a,true);c.reset().unwrap();scan(&mut c,&mut m,a,true);}
#[test]fn qualifier_r(){let(mut m,mut c,a,l,r)=fixture(Q::S);put(&mut m,l,true);scan(&mut c,&mut m,a,true);put(&mut m,r,true);scan(&mut c,&mut m,a,true);scan(&mut c,&mut m,a,false);scan(&mut c,&mut m,a,false);}
#[test]fn qualifier_p(){let(mut m,mut c,a,_,_)=fixture(Q::P);scan(&mut c,&mut m,a,true);scan(&mut c,&mut m,a,false);c.reset().unwrap();scan(&mut c,&mut m,a,true);}
#[test]fn qualifier_l(){let(mut m,mut c,a,l,_)=fixture(Q::L(ms(20)));scan(&mut c,&mut m,a,true);scan(&mut c,&mut m,a,true);scan(&mut c,&mut m,a,false);c.reset().unwrap();put(&mut m,l,true);scan(&mut c,&mut m,a,true);scan(&mut c,&mut m,a,false);}
#[test]fn qualifier_d(){let(mut m,mut c,a,l,_)=fixture(Q::D(ms(20)));scan(&mut c,&mut m,a,false);scan(&mut c,&mut m,a,false);put(&mut m,l,true);scan(&mut c,&mut m,a,true);scan(&mut c,&mut m,a,false);}
#[test]fn qualifier_sd(){let(mut m,mut c,a,l,r)=fixture(Q::SD(ms(20)));put(&mut m,l,true);scan(&mut c,&mut m,a,false);scan(&mut c,&mut m,a,false);scan(&mut c,&mut m,a,true);put(&mut m,r,true);scan(&mut c,&mut m,a,true);scan(&mut c,&mut m,a,false);}
#[test]fn qualifier_ds(){let(mut m,mut c,a,l,_)=fixture(Q::DS(ms(20)));put(&mut m,l,true);for _ in 0..4{scan(&mut c,&mut m,a,false);}c.reset().unwrap();put(&mut m,l,false);scan(&mut c,&mut m,a,false);scan(&mut c,&mut m,a,false);put(&mut m,l,true);scan(&mut c,&mut m,a,true);scan(&mut c,&mut m,a,true);}
#[test]fn qualifier_sl(){let(mut m,mut c,a,l,_)=fixture(Q::SL(ms(30)));put(&mut m,l,true);scan(&mut c,&mut m,a,true);scan(&mut c,&mut m,a,true);scan(&mut c,&mut m,a,true);scan(&mut c,&mut m,a,false);}
#[test]fn traffic_light_actual_ton_guards_and_history(){
 let mut m=Memory::default();let red=tag(&mut m,"Red",Area::Output);let green=tag(&mut m,"Green",Area::Output);let yellow=tag(&mut m,"Yellow",Area::Output);
 let ton=|n|Guard::Ton{preset:ms(n),enable:None};
 let mut c=Chart::new(vec![step("Red",true,vec![bind(0,Q::N)]),step("Green",false,vec![bind(1,Q::N)]),step("Yellow",false,vec![bind(2,Q::N)])],
 vec![tr(0,1,ton(30)),tr(1,2,ton(20)),tr(2,0,ton(10))],vec![action("Red",red),action("Green",green),action("Yellow",yellow)],&m).unwrap();
 for expected in [red,red,red,green,green,yellow,red,red,red]{c.scan(&mut m,ms(10)).unwrap();for id in [red,green,yellow]{assert_eq!(read(&m,id),id==expected);}}
 let r=c.step(0).unwrap();assert_eq!(r.last_duration,ms(30));assert_eq!(r.total_active,ms(60));assert_eq!(r.activations,2);
 c.reset().unwrap();assert!(c.step(0).unwrap().active);assert_eq!(c.step(0).unwrap().elapsed,Duration::ZERO);assert_eq!(c.step(0).unwrap().activations,1);
}
#[test]fn fbd_action_through_real_scheduler(){
 let mut m=Memory::default();let en=tag(&mut m,"Enable",Area::Input);let stop=tag(&mut m,"Stop",Area::Input);let active=tag(&mut m,"ActionActive",Area::Marker);let motor=tag(&mut m,"Motor",Area::Output);
 let f=r#"[{"nodes":[{"id":"a","kind":"READ","tag":"Enable"},{"id":"b","kind":"READ","tag":"ActionActive"},{"id":"and","kind":"AND"},{"id":"w","kind":"WRITE","tag":"Motor"}],"wires":[{"from":{"node":"a","pin":"OUT"},"to":{"node":"and","pin":"IN1"}},{"from":{"node":"b","pin":"OUT"},"to":{"node":"and","pin":"IN2"}},{"from":{"node":"and","pin":"OUT"},"to":{"node":"w","pin":"IN"}}]}]"#;
 // Explicit exit action clears a tag written by the FBD body; disabling
 // a body alone does not undo arbitrary writes.
 let clear=softplc_core::st::compile("Motor := FALSE;",&m,100).unwrap();
 let chart=Chart::new(vec![step("Run",true,vec![bind(0,Q::N)]),step("Idle",false,vec![bind(1,Q::N)])],vec![tr(0,1,guard(stop))],vec![
 Action{name:"FBD".into(),status:Some(active),body:Body::Compiled(fbd::compile_json(f,&m,100).unwrap())},
 Action{name:"Clear".into(),status:None,body:Body::Compiled(clear)}],&m).unwrap();
 let mut s=Scheduler::new(vec![Task::sequential(Config{ob:1,kind:Kind::Main,period:ms(10),priority:1,watchdog:ms(1000)},chart)]).unwrap();
 s.startup(&mut m).unwrap();put(&mut m,en,true);s.execute(&mut m,ms(10)).unwrap();assert!(read(&m,motor));
 put(&mut m,stop,true);s.execute(&mut m,ms(10)).unwrap();s.execute(&mut m,ms(10)).unwrap();assert!(!read(&m,motor));assert!(!read(&m,active));
 s.reset().unwrap();s.startup(&mut m).unwrap();put(&mut m,stop,false);s.execute(&mut m,ms(10)).unwrap();assert!(read(&m,motor));
}
#[test]fn nested_sfc_and_parent_reset(){
 let mut m=Memory::default();let a=tag(&mut m,"InnerA",Area::Marker);let b=tag(&mut m,"InnerB",Area::Marker);let leave=tag(&mut m,"Leave",Area::Input);
 let inner=Chart::new(vec![step("A",true,vec![bind(0,Q::N)]),step("B",false,vec![bind(1,Q::N)])],vec![tr(0,1,Guard::Ton{preset:ms(20),enable:None})],vec![action("A",a),action("B",b)],&m).unwrap();
 let mut outer=Chart::new(vec![step("Call",true,vec![bind(0,Q::N)]),step("Pause",false,vec![])],vec![tr(0,1,guard(leave))],vec![Action{name:"Inner".into(),status:None,body:Body::Nested(Box::new(inner))}],&m).unwrap();
 outer.scan(&mut m,ms(10)).unwrap();assert!(read(&m,a));outer.scan(&mut m,ms(10)).unwrap();assert!(outer.nested(0).unwrap().step(1).unwrap().active);
 put(&mut m,leave,true);outer.scan(&mut m,ms(10)).unwrap();assert!(read(&m,b));outer.scan(&mut m,ms(100)).unwrap();assert_eq!(outer.nested(0).unwrap().step(1).unwrap().elapsed,ms(10));
 outer.reset().unwrap();assert!(outer.nested(0).unwrap().step(0).unwrap().active);assert_eq!(outer.nested(0).unwrap().step(0).unwrap().elapsed,Duration::ZERO);
}
#[test]fn parallel_divergence_convergence_and_alternative_priority(){
 let m=Memory::default();let mut m=m;
 let mut c=Chart::new((0..7).map(|i|step(&format!("S{i}"),i==0,vec![])).collect(),
 vec![Transition{from:vec![0],to:vec![1,2],guard:Guard::Always},tr(0,6,Guard::Always),tr(1,3,Guard::Always),tr(2,4,Guard::Always),Transition{from:vec![3,4],to:vec![5],guard:Guard::Always}],vec![],&m).unwrap();
 c.scan(&mut m,ms(10)).unwrap();assert!(c.step(1).unwrap().active&&c.step(2).unwrap().active);assert!(!c.step(6).unwrap().active);
 c.scan(&mut m,ms(10)).unwrap();assert!(c.step(3).unwrap().active&&c.step(4).unwrap().active);assert!(!c.step(5).unwrap().active);
 c.scan(&mut m,ms(10)).unwrap();assert!(c.step(5).unwrap().active);assert!(!c.step(3).unwrap().active&&!c.step(4).unwrap().active);
}
#[test]fn reset_cancels_pending_sd_and_sl_and_dominates(){
 let mut m=Memory::default();let a=tag(&mut m,"A",Area::Output);
 let mut c=Chart::new(vec![step("Start",true,vec![bind(0,Q::SD(ms(20))),bind(0,Q::SL(ms(100))),bind(0,Q::S)]),step("Reset",false,vec![bind(0,Q::R)])],vec![tr(0,1,Guard::Always)],vec![action("A",a)],&m).unwrap();
 scan(&mut c,&mut m,a,true);scan(&mut c,&mut m,a,false);for _ in 0..12{scan(&mut c,&mut m,a,false);}
}
#[test]fn invalid_chart_and_nested_fault_mask_outputs(){
 let mut m=Memory::default();let out=tag(&mut m,"Q",Area::Output);let i=tag(&mut m,"I",Area::Input);m.declare("D",Area::Marker,None,Value::DInt(0)).unwrap();
 assert!(Chart::new(vec![step("A",false,vec![])],vec![],vec![],&m).is_err());
 assert!(Chart::new(vec![step("A",true,vec![])],vec![tr(0,1,Guard::Always)],vec![],&m).is_err());
 assert!(Chart::new(vec![step("A",true,vec![bind(0,Q::L(Duration::ZERO))])],vec![],vec![action("Q",out)],&m).is_err());
 assert!(Chart::new(vec![step("A",true,vec![bind(0,Q::N)])],vec![],vec![action("I",i)],&m).is_err());
 let vm=softplc_core::st::compile("Q := TRUE; D := 1 / D;",&m,100).unwrap();
 let inner=Chart::new(vec![step("A",true,vec![bind(0,Q::N)])],vec![],vec![Action{name:"fault".into(),status:None,body:Body::Compiled(vm)}],&m).unwrap();
 let outer=Chart::new(vec![step("A",true,vec![bind(0,Q::N)])],vec![],vec![Action{name:"nested".into(),status:None,body:Body::Nested(Box::new(inner))}],&m).unwrap();
 let s=Scheduler::new(vec![Task::sequential(Config{ob:1,kind:Kind::Main,period:ms(10),priority:1,watchdog:ms(1000)},outer)]).unwrap();
 let mut r=Runtime::new(m,s,VirtualIo,ms(10),ms(1000)).unwrap();r.start().unwrap();assert!(r.run_once().is_err());assert_eq!(r.state(),State::Fault);assert!(!read(r.memory(),out));r.reset().unwrap();assert_eq!(r.state(),State::Stop);
}
