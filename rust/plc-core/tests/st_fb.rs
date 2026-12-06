use softplc_core::{memory::*,st::{self,FbKind},runtime::Program};
use std::time::Duration;
#[test]
fn compiled_ton_independent_instances_and_reset(){
 let mut m=Memory::default();
 let i=m.declare("Start",Area::Input,None,Value::Bool(true)).unwrap();
 let q=m.declare("Q",Area::Output,None,Value::Bool(false)).unwrap();
 let q2=m.declare("Q2",Area::Output,None,Value::Bool(false)).unwrap();
 let et=m.declare("ET",Area::Marker,None,Value::Time(0)).unwrap();
 let mut v=st::compile_with_instances("T1(IN := Start, PT := T#20ms, Q => Q, ET => ET); T2(PT := TIME#1s, IN := Start, Q => Q2);",&m,100,&[("T1",FbKind::Ton),("T2",FbKind::Ton)]).unwrap();
 for _ in 0..2{v.execute(&mut m,Duration::from_millis(10)).unwrap();}
 assert_eq!(m.read(q).unwrap(),&Value::Bool(true));assert_eq!(m.read(q2).unwrap(),&Value::Bool(false));assert_eq!(m.read(et).unwrap(),&Value::Time(20));
 v.reset().unwrap();v.execute(&mut m,Duration::from_millis(10)).unwrap();assert_eq!(m.read(et).unwrap(),&Value::Time(10));
 m.write(i,Value::Bool(false)).unwrap();v.execute(&mut m,Duration::from_millis(10)).unwrap();assert_eq!(m.read(et).unwrap(),&Value::Time(0));
}
#[test]
fn compiled_counter_and_edge_latch(){
 let mut m=Memory::default();
 let i=m.declare("Pulse",Area::Input,None,Value::Bool(false)).unwrap();
 let cv=m.declare("Count",Area::Marker,None,Value::DInt(0)).unwrap();
 let edge=m.declare("Edge",Area::Marker,None,Value::Bool(false)).unwrap();
 let q=m.declare("Q",Area::Output,None,Value::Bool(false)).unwrap();
 let mut v=st::compile_with_instances("C(CU := Pulse, R := FALSE, PV := 2, CV => Count); E(CLK := Pulse, Q => Edge); L(S := Edge, R := FALSE, Q => Q);",&m,100,&[("C",FbKind::Ctu),("E",FbKind::RTrig),("L",FbKind::Sr)]).unwrap();
 for b in [true,true,false,true]{m.write(i,Value::Bool(b)).unwrap();v.scan(&mut m).unwrap();}
 assert_eq!(m.read(cv).unwrap(),&Value::DInt(2));assert_eq!(m.read(q).unwrap(),&Value::Bool(true));
}
#[test]
fn all_remaining_standard_calls_compile_and_execute(){
 let mut m=Memory::default();
 let mut v=st::compile_with_instances("F(IN := TRUE, PT := T#1s); P(IN := TRUE, PT := T#1s); R(IN := TRUE, R := FALSE, PT := T#1s); D(CD := FALSE, LD := TRUE, PV := 5); U(CU := TRUE, CD := FALSE, R := FALSE, LD := FALSE, PV := 5); E(CLK := FALSE); L(S := TRUE, R := FALSE);",&m,100,&[("F",FbKind::Tof),("P",FbKind::Tp),("R",FbKind::Tonr),("D",FbKind::Ctd),("U",FbKind::Ctud),("E",FbKind::FTrig),("L",FbKind::Rs)]).unwrap();
 v.execute(&mut m,Duration::from_millis(10)).unwrap();
}
#[test]
fn rejects_bad_pins_types_and_duplicate_execution(){
 let mut m=Memory::default();m.declare("Q",Area::Output,None,Value::Bool(false)).unwrap();m.declare("I",Area::Input,None,Value::Bool(false)).unwrap();
 let defs=[("T1",FbKind::Ton)];
 for src in ["T1(IN := TRUE);","T1(IN := TRUE, PT := 1);","T1(IN := TRUE, IN := FALSE, PT := T#1s);","T1(IN := TRUE, PT := T#1s, Q => I);","T1(IN := TRUE, PT := T#1s, ET => Q);","T1(IN := TRUE, PT := T#1zz);","T1(IN := TRUE, PT := T#9223372036854775807s);","T2(IN := TRUE, PT := T#1s);"]{
  assert!(st::compile_with_instances(src,&m,100,&defs).is_err(),"{src}");
 }
 assert!(st::compile_with_instances("",&m,100,&[("T1",FbKind::Ton),("T1",FbKind::Ctu)]).is_err());
 let mut v=st::compile_with_instances("T1(IN := TRUE, PT := T#1s); T1(IN := TRUE, PT := T#1s);",&m,100,&defs).unwrap();
 assert!(v.execute(&mut m,Duration::from_millis(10)).is_err());
}
