use softplc_core::{memory::*,vm::*,runtime::Program};
use std::time::Duration;
#[test]
fn counter_edges_and_reset(){
 let mut m=Memory::default();
 let i=m.declare("i",Area::Input,None,Value::Bool(true)).unwrap();
 let cv=m.declare("cv",Area::Marker,None,Value::DInt(0)).unwrap();
 let mut v=Vm::with_stateful(vec![Op::Load{dst:0,tag:i},Op::Counter{instance:0,input:0,control:1,preset:2,q:3,cv:4},Op::Store{tag:cv,src:4},Op::Halt],vec![Value::Bool(false),Value::Bool(false),Value::DInt(2),Value::Bool(false),Value::DInt(0)],&m,10,vec![],vec![StatefulKind::Ctu]).unwrap();
 v.scan(&mut m).unwrap();v.scan(&mut m).unwrap();assert_eq!(m.read(cv).unwrap(),&Value::DInt(1));
 m.write(i,Value::Bool(false)).unwrap();v.scan(&mut m).unwrap();m.write(i,Value::Bool(true)).unwrap();v.scan(&mut m).unwrap();assert_eq!(m.read(cv).unwrap(),&Value::DInt(2));
 v.reset().unwrap();v.scan(&mut m).unwrap();assert_eq!(m.read(cv).unwrap(),&Value::DInt(1));
}
#[test]
fn retentive_elapsed_and_reset(){
 let mut m=Memory::default();let et=m.declare("et",Area::Marker,None,Value::Time(0)).unwrap();
 let mut v=Vm::with_stateful(vec![Op::Retentive{instance:0,input:0,reset:1,preset:2,q:3,et:4},Op::Store{tag:et,src:4},Op::Halt],vec![Value::Bool(true),Value::Bool(false),Value::Time(30),Value::Bool(false),Value::Time(0)],&m,10,vec![],vec![StatefulKind::Tonr]).unwrap();
 for _ in 0..2{v.execute(&mut m,Duration::from_millis(10)).unwrap();}
 assert_eq!(m.read(et).unwrap(),&Value::Time(20));v.reset().unwrap();v.execute(&mut m,Duration::from_millis(5)).unwrap();assert_eq!(m.read(et).unwrap(),&Value::Time(5));
}
#[test]
fn validates_kind_and_duplicate_calls(){
 let mut m=Memory::default();let op=Op::Edge{instance:0,input:0,q:1};let regs=vec![Value::Bool(true),Value::Bool(false)];
 assert!(Vm::with_stateful(vec![op,Op::Halt],regs.clone(),&m,10,vec![],vec![StatefulKind::Sr]).is_err());
 let mut v=Vm::with_stateful(vec![op,op,Op::Halt],regs,&m,10,vec![],vec![StatefulKind::Rising]).unwrap();assert!(v.scan(&mut m).is_err());
}
#[test]
fn updown_and_latch_outputs(){
 let mut m=Memory::default();let cv=m.declare("cv",Area::Marker,None,Value::DInt(0)).unwrap();let q=m.declare("q",Area::Output,None,Value::Bool(false)).unwrap();
 let mut v=Vm::with_stateful(vec![Op::UpDown{instance:0,up:0,down:1,reset:1,load:1,preset:2,qu:3,qd:4,cv:5},Op::Latch{instance:1,set:0,reset:0,q:6},Op::Store{tag:cv,src:5},Op::Store{tag:q,src:6},Op::Halt],vec![Value::Bool(true),Value::Bool(false),Value::DInt(1),Value::Bool(false),Value::Bool(false),Value::DInt(0),Value::Bool(false)],&m,10,vec![],vec![StatefulKind::Ctud,StatefulKind::Sr]).unwrap();
 v.scan(&mut m).unwrap();assert_eq!(m.read(cv).unwrap(),&Value::DInt(1));assert_eq!(m.read(q).unwrap(),&Value::Bool(true));
}
