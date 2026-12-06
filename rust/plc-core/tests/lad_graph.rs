use softplc_core::{lad,memory::{Memory,Area,Value},runtime::{Runtime,VirtualIo,Program},scheduler::{Config,Kind,Scheduler,Task}};
use std::time::Duration;
fn ms(n:u64)->Duration{Duration::from_millis(n)}
#[test]
fn graphical_parser_nested_contacts_and_all_coils(){
 let mut m=Memory::default();
 for n in ["A","B","C","D","Q","N","S","R"]{m.declare(n,Area::Marker,None,Value::Bool(false)).unwrap();}
 let src=r#"[{"language":"LAD","branches":[[{"tag":"A"},{"parallel":[[{"tag":"B"}],[{"tag":"C","nc":true},{"tag":"D"}]]}]],"coils":[{"tag":"Q"},{"tag":"N","mode":"negated"},{"tag":"S","mode":"set"},{"tag":"R","mode":"reset"}]}]"#;
 let mut vm=lad::compile_json(src,&m,200).unwrap();
 for x in 0..16{for (i,n) in ["A","B","C","D"].iter().enumerate(){m.write(m.find(n).unwrap(),Value::Bool(x&(1<<i)!=0)).unwrap();}
  m.write(m.find("S").unwrap(),Value::Bool(false)).unwrap();m.write(m.find("R").unwrap(),Value::Bool(true)).unwrap();vm.scan(&mut m).unwrap();
  let expected=x&1!=0&&(x&2!=0||(x&4==0&&x&8!=0));
  for (n,b) in [("Q",expected),("N",!expected),("S",expected),("R",!expected)]{assert_eq!(m.read(m.find(n).unwrap()).unwrap(),&Value::Bool(b));}
 }
}
#[test]
fn graphical_math_comparison_gates_division_and_keeps_previous_value(){
 let mut m=Memory::default();
 let en=m.declare("EN",Area::Input,None,Value::Bool(false)).unwrap();
 let a=m.declare("A",Area::Marker,None,Value::DInt(20)).unwrap();
 let b=m.declare("B",Area::Marker,None,Value::DInt(0)).unwrap();
 let q=m.declare("Q",Area::Output,None,Value::Bool(false)).unwrap();
 let out=m.declare("Result",Area::Marker,None,Value::DInt(7)).unwrap();
 let src=r#"[{"branches":[[{"tag":"EN"},{"kind":"GT","a":"B","b":0},{"kind":"DIV","a":"A","b":"B","out":"Result"}]],"coils":[{"tag":"Q"}]}]"#;
 let mut vm=lad::compile_json(src,&m,100).unwrap();
 vm.scan(&mut m).unwrap();assert_eq!(m.read(out).unwrap(),&Value::DInt(7));
 m.write(en,Value::Bool(true)).unwrap();vm.scan(&mut m).unwrap();assert_eq!(m.read(q).unwrap(),&Value::Bool(false));
 m.write(b,Value::DInt(4)).unwrap();vm.scan(&mut m).unwrap();assert_eq!(m.read(out).unwrap(),&Value::DInt(5));assert_eq!(m.read(q).unwrap(),&Value::Bool(true));
 m.write(a,Value::DInt(24)).unwrap();vm.scan(&mut m).unwrap();assert_eq!(m.read(out).unwrap(),&Value::DInt(6));
}
#[test]
fn graphical_stateful_nodes_execute_through_ob_and_reset(){
 let mut m=Memory::default();
 let en=m.declare("EN",Area::Marker,None,Value::Bool(false)).unwrap();
 for n in ["TQ","CQ","Edge","Latch","Motor"]{m.declare(n,Area::Marker,None,Value::Bool(false)).unwrap();}
 let et=m.declare("ET",Area::Marker,None,Value::Time(0)).unwrap();
 let cv=m.declare("CV",Area::Marker,None,Value::DInt(0)).unwrap();
 let src=r#"[
 {"branches":[[{"tag":"EN"},{"kind":"TON","pt":{"type":"TIME","value":20},"q":"TQ","et":"ET"}]],"coils":[{"tag":"Motor"}]},
 {"branches":[[{"tag":"EN"},{"kind":"CTU","control":false,"pv":2,"q":"CQ","cv":"CV"}]]},
 {"branches":[[{"tag":"EN"},{"kind":"R_TRIG","q":"Edge"},{"kind":"RS","reset":false,"q":"Latch"}]]}
 ]"#;
 let vm=lad::compile_json(src,&m,200).unwrap();
 let mut scheduler=Scheduler::new(vec![Task::compiled(Config{ob:1,kind:Kind::Main,period:ms(10),priority:1,watchdog:ms(1000)},vm)]).unwrap();
 scheduler.startup(&mut m).unwrap();m.write(en,Value::Bool(true)).unwrap();
 scheduler.execute(&mut m,ms(10)).unwrap();scheduler.execute(&mut m,ms(10)).unwrap();
 assert_eq!(m.read(et).unwrap(),&Value::Time(20));assert_eq!(m.read(cv).unwrap(),&Value::DInt(1));
 m.write(en,Value::Bool(false)).unwrap();scheduler.execute(&mut m,ms(10)).unwrap();assert_eq!(m.read(et).unwrap(),&Value::Time(0));
 m.write(en,Value::Bool(true)).unwrap();scheduler.execute(&mut m,ms(10)).unwrap();assert_eq!(m.read(cv).unwrap(),&Value::DInt(2));
 scheduler.reset().unwrap();scheduler.startup(&mut m).unwrap();scheduler.execute(&mut m,ms(10)).unwrap();assert_eq!(m.read(cv).unwrap(),&Value::DInt(1));
 let mut rt=Runtime::new(m,scheduler,VirtualIo,ms(10),ms(1000)).unwrap();rt.start().unwrap();rt.run_once().unwrap();
}
#[test]
fn rejects_unsupported_malformed_and_wrong_types(){
 let mut m=Memory::default();m.declare("Q",Area::Output,None,Value::Bool(false)).unwrap();m.declare("D",Area::Marker,None,Value::DInt(0)).unwrap();
 for src in [r#"[{"branches":[[{"tag":"D"}]],"coils":[{"tag":"Q"}]}]"#,r#"[{"branches":[[{"kind":"UNKNOWN"}]],"coils":[{"tag":"Q"}]}]"#,r#"[{"branches":[[{"tag":"Q","nc":1}]],"coils":[{"tag":"Q"}]}]"#,r#"[{"branches":[[{"parallel":[]}]],"coils":[{"tag":"Q"}]}]"#,r#"[{"branches":[[]],"calls":[{}],"coils":[{"tag":"Q"}]}]"#,r#"[{"branches":[[{"kind":"ADD","a":1,"b":2,"out":"Q"}]]}]"#]{assert!(lad::compile_json(src,&m,100).is_err(),"{src}");}
}
