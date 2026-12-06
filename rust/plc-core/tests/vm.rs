use softplc_core::{memory::*,operations::*,vm::*,runtime::*};
use std::time::Duration;
#[test]
fn conditional_arithmetic_and_scan_reset(){
    let mut m=Memory::default();
    let en=m.declare("en",Area::Marker,None,Value::Bool(true)).unwrap();
    let out=m.declare("out",Area::Output,None,Value::DInt(0)).unwrap();
    let code=vec![Op::Load{dst:0,tag:en},Op::JumpFalse{cond:0,target:4},Op::Arithmetic{dst:1,a:1,b:2,op:Arithmetic::Add},Op::Store{tag:out,src:1},Op::Halt];
    let mut vm=Vm::new(code,vec![Value::Bool(false),Value::DInt(2),Value::DInt(3)],&m,10).unwrap();
    vm.scan(&mut m).unwrap();assert_eq!(m.read(out).unwrap(),&Value::DInt(5));
    vm.scan(&mut m).unwrap();assert_eq!(m.read(out).unwrap(),&Value::DInt(5));
    m.write(en,Value::Bool(false)).unwrap();m.write(out,Value::DInt(0)).unwrap();
    vm.scan(&mut m).unwrap();assert_eq!(m.read(out).unwrap(),&Value::DInt(0));
}
#[test]
fn rejects_invalid_ir_before_execution(){
    let m=Memory::default();
    for op in [Op::Jump{target:2},Op::Load{dst:0,tag:99},Op::Not{dst:0,src:1},Op::JumpFalse{cond:0,target:0}]{
        assert!(Vm::new(vec![op],vec![Value::DInt(0)],&m,10).is_err());
    }
    assert!(Vm::new(vec![Op::Halt],vec![Value::String("x".into())],&m,10).is_err());
}
#[test]
fn budget_fault_masks_outputs_in_runtime(){
    let mut m=Memory::default();let out=m.declare("out",Area::Output,None,Value::Bool(false)).unwrap();
    let vm=Vm::new(vec![Op::Store{tag:out,src:0},Op::Jump{target:1}],vec![Value::Bool(true)],&m,20).unwrap();
    let mut rt=Runtime::new(m,vm,VirtualIo,Duration::from_millis(10),Duration::from_secs(1)).unwrap();
    rt.start().unwrap();assert!(rt.run_once().is_err());assert_eq!(rt.state(),State::Fault);
    assert_eq!(rt.memory().read(out).unwrap(),&Value::Bool(false));
}
#[test]
fn division_by_zero_and_missing_halt_fault(){
    let mut m=Memory::default();
    let mut vm=Vm::new(vec![Op::Arithmetic{dst:0,a:0,b:1,op:Arithmetic::Div},Op::Halt],vec![Value::DInt(1),Value::DInt(0)],&m,10).unwrap();
    assert!(vm.scan(&mut m).is_err());
    let mut vm=Vm::new(vec![Op::Copy{dst:0,src:0}],vec![Value::Bool(true)],&m,10).unwrap();
    assert!(vm.scan(&mut m).is_err());
}
