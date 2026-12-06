use softplc_core::{memory::*,st};
#[test]
fn repeat_executes_at_least_once_and_until_reloads(){
    let mut m=Memory::default();
    let x=m.declare("X",Area::Marker,None,Value::DInt(0)).unwrap();
    let mut vm=st::compile("REPEAT X := X + 1; UNTIL X >= 3 END_REPEAT;",&m,100).unwrap();
    vm.scan(&mut m).unwrap();assert_eq!(m.read(x).unwrap(),&Value::DInt(3));
    vm.scan(&mut m).unwrap();assert_eq!(m.read(x).unwrap(),&Value::DInt(4));
}
#[test]
fn nested_exit_targets_innermost_loop(){
    let mut m=Memory::default();
    let x=m.declare("X",Area::Marker,None,Value::DInt(0)).unwrap();
    let y=m.declare("Y",Area::Marker,None,Value::DInt(0)).unwrap();
    let mut vm=st::compile("WHILE X < 3 DO X := X + 1; REPEAT Y := Y + 1; EXIT; UNTIL FALSE END_REPEAT; END_WHILE;",&m,100).unwrap();
    vm.scan(&mut m).unwrap();assert_eq!(m.read(x).unwrap(),&Value::DInt(3));assert_eq!(m.read(y).unwrap(),&Value::DInt(3));
    let mut vm=st::compile("WHILE TRUE DO IF X = 3 THEN EXIT; END_IF; END_WHILE; Y := 9;",&m,100).unwrap();
    vm.scan(&mut m).unwrap();assert_eq!(m.read(y).unwrap(),&Value::DInt(9));
}
#[test]
fn rejects_bad_loop_and_bounds_runaway(){
    let mut m=Memory::default();
    for s in ["EXIT;","REPEAT UNTIL 1 END_REPEAT;","REPEAT END_REPEAT;","REPEAT UNTIL TRUE;","UNTIL TRUE END_REPEAT;"]{assert!(st::compile(s,&m,100).is_err(),"{s}");}
    let mut vm=st::compile("REPEAT UNTIL FALSE END_REPEAT;",&m,20).unwrap();
    assert!(vm.scan(&mut m).is_err());
}
