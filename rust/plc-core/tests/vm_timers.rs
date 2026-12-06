use softplc_core::{memory::*,vm::*,runtime::Program};
use std::time::Duration;
#[test]
fn timer_persists_and_resets(){
    let mut m=Memory::default();
    let q=m.declare("q",Area::Output,None,Value::Bool(false)).unwrap();
    let et=m.declare("et",Area::Marker,None,Value::Time(0)).unwrap();
    let mut vm=Vm::with_timers(vec![Op::Timer{instance:0,input:0,preset:1,q:2,et:3},Op::Store{tag:q,src:2},Op::Store{tag:et,src:3},Op::Halt],vec![Value::Bool(true),Value::Time(20),Value::Bool(false),Value::Time(0)],&m,10,vec![TimerKind::Ton]).unwrap();
    vm.execute(&mut m,Duration::from_millis(10)).unwrap();
    assert_eq!(m.read(et).unwrap(),&Value::Time(10));
    assert_eq!(m.read(q).unwrap(),&Value::Bool(false));
    vm.execute(&mut m,Duration::from_millis(10)).unwrap();
    assert_eq!(m.read(q).unwrap(),&Value::Bool(true));
    vm.reset().unwrap();
    vm.execute(&mut m,Duration::from_millis(5)).unwrap();
    assert_eq!(m.read(et).unwrap(),&Value::Time(5));
}
#[test]
fn duplicate_timer_call_faults(){
    let mut m=Memory::default();
    let op=Op::Timer{instance:0,input:0,preset:1,q:2,et:3};
    let mut vm=Vm::with_timers(vec![op,op,Op::Halt],vec![Value::Bool(true),Value::Time(20),Value::Bool(false),Value::Time(0)],&m,10,vec![TimerKind::Ton]).unwrap();
    assert!(vm.execute(&mut m,Duration::from_millis(10)).is_err());
}
#[test]
fn rejects_read_only_stores_and_invalid_timer(){
    let mut m=Memory::default();
    let i=m.declare("i",Area::Input,None,Value::Bool(false)).unwrap();
    let t=m.declare("System.CycleTime",Area::Marker,None,Value::Time(0)).unwrap();
    assert!(Vm::new(vec![Op::Store{tag:i,src:0},Op::Halt],vec![Value::Bool(true)],&m,10).is_err());
    assert!(Vm::new(vec![Op::Store{tag:t,src:0},Op::Halt],vec![Value::Time(1)],&m,10).is_err());
    assert!(Vm::new(vec![Op::Timer{instance:0,input:0,preset:1,q:2,et:3},Op::Halt],vec![Value::Bool(true),Value::Time(1),Value::Bool(false),Value::Time(0)],&m,10).is_err());
}
