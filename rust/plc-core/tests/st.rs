use softplc_core::{memory::*,st};
#[test]
fn motor_logic_tracks_inputs(){
    let mut m=Memory::default();
    let start=m.declare("Start",Area::Input,None,Value::Bool(true)).unwrap();
    m.declare("Interlock",Area::Input,None,Value::Bool(true)).unwrap();
    let fault=m.declare("Fault",Area::Input,None,Value::Bool(false)).unwrap();
    let motor=m.declare("Motor",Area::Output,None,Value::Bool(false)).unwrap();
    let mut vm=st::compile("Motor := Start AND Interlock AND NOT Fault;",&m,100).unwrap();
    for (s,f,expected) in [(true,false,true),(true,true,false),(false,false,false)]{
        m.write(start,Value::Bool(s)).unwrap();m.write(fault,Value::Bool(f)).unwrap();
        vm.scan(&mut m).unwrap();assert_eq!(m.read(motor).unwrap(),&Value::Bool(expected));
    }
}
#[test]
fn arithmetic_precedence_and_typed_literals(){
    let mut m=Memory::default();
    let x=m.declare("X",Area::Marker,None,Value::DInt(0)).unwrap();
    let y=m.declare("Y",Area::Marker,None,Value::Int(0)).unwrap();
    let z=m.declare("Z",Area::Marker,None,Value::Real(0.0)).unwrap();
    let mut vm=st::compile("X := 2 + 3 * 4; Y := INT#-7 + INT#2; Z := REAL#2.5 * REAL#2;",&m,100).unwrap();
    vm.scan(&mut m).unwrap();
    assert_eq!(m.read(x).unwrap(),&Value::DInt(14));
    assert_eq!(m.read(y).unwrap(),&Value::Int(-5));
    assert_eq!(m.read(z).unwrap(),&Value::Real(5.0));
}
#[test]
fn nested_if_and_elsif(){
    let mut m=Memory::default();
    let x=m.declare("X",Area::Marker,None,Value::DInt(0)).unwrap();
    let y=m.declare("Y",Area::Marker,None,Value::DInt(0)).unwrap();
    let mut vm=st::compile("(* comment *) if X > 10 then IF X > 20 THEN Y := 3; ELSE Y := 2; END_IF; elsif X = 10 then Y := 1; else Y := 0; end_if; // end",&m,100).unwrap();
    for (v,expected) in [(21,3),(11,2),(10,1),(9,0)]{
        m.write(x,Value::DInt(v)).unwrap();vm.scan(&mut m).unwrap();
        assert_eq!(m.read(y).unwrap(),&Value::DInt(expected));
    }
}
#[test]
fn rejects_invalid_and_unsupported_source(){
    let mut m=Memory::default();
    m.declare("X",Area::Marker,None,Value::DInt(0)).unwrap();
    m.declare("I",Area::Input,None,Value::DInt(0)).unwrap();
    for source in ["X := TRUE;","X := Unknown;","I := 1;","X := 1","WHILE TRUE DO X := 1;","IF X THEN X := 1; END_IF;","X := INT#40000;","X := 1.0;","(* open","ELSE X := 1;","IF TRUE THEN X := 1;","X := 1; @","X := 1; (* nested (* comment *) *)"]{
        assert!(st::compile(source,&m,100).is_err(),"{source}");
    }
    let deep=format!("X := {}1{};","(".repeat(100),")".repeat(100));
    assert!(st::compile(&deep,&m,100).is_err());
}
#[test]
fn runtime_errors_and_budget(){
    let mut m=Memory::default();m.declare("X",Area::Marker,None,Value::DInt(0)).unwrap();
    let mut vm=st::compile("X := 1 / 0;",&m,100).unwrap();assert!(vm.scan(&mut m).is_err());
    let mut vm=st::compile("X := 1 + 2;",&m,1).unwrap();assert!(vm.scan(&mut m).is_err());
}

#[test]
fn legacy_while_reloads_condition_and_nested_body(){
    let mut m=Memory::default();
    let x=m.declare("X",Area::Marker,None,Value::DInt(0)).unwrap();
    let y=m.declare("Y",Area::Marker,None,Value::DInt(0)).unwrap();
    let mut vm=st::compile("X := 0; Y := 0; WHILE X < 5 DO X := X + 1; IF X MOD 2 = 0 THEN Y := Y + X; END_IF END_WHILE",&m,300).unwrap();
    for _ in 0..2{
        vm.scan(&mut m).unwrap();
        assert_eq!(m.read(x).unwrap(),&Value::DInt(5));
        assert_eq!(m.read(y).unwrap(),&Value::DInt(6));
    }
    assert!(st::compile("WHILE X DO X := 1; END_WHILE;",&m,100).is_err());
}
#[test]
fn legacy_rung_coil_order_and_latching(){
    let mut m=Memory::default();
    let a=m.declare("A",Area::Input,None,Value::Bool(true)).unwrap();
    let q=m.declare("Q",Area::Output,None,Value::Bool(false)).unwrap();
    let s=m.declare("S",Area::Marker,None,Value::Bool(false)).unwrap();
    let r=m.declare("R",Area::Marker,None,Value::Bool(true)).unwrap();
    let mut vm=st::compile("RUNG A => Q, SET S, RESET R;",&m,100).unwrap();
    vm.scan(&mut m).unwrap();
    assert_eq!(m.read(q).unwrap(),&Value::Bool(true));
    assert_eq!(m.read(s).unwrap(),&Value::Bool(true));
    assert_eq!(m.read(r).unwrap(),&Value::Bool(false));
    m.write(a,Value::Bool(false)).unwrap();vm.scan(&mut m).unwrap();
    assert_eq!(m.read(q).unwrap(),&Value::Bool(false));
    assert_eq!(m.read(s).unwrap(),&Value::Bool(true));
    m.write(a,Value::Bool(true)).unwrap();
    let mut vm=st::compile("RUNG A => SET S, RESET S;",&m,100).unwrap();
    vm.scan(&mut m).unwrap();assert_eq!(m.read(s).unwrap(),&Value::Bool(false));
    assert!(st::compile("RUNG TRUE => A;",&m,100).is_err());
    assert!(st::compile("RUNG 1 => Q;",&m,100).is_err());
}
#[test]
fn compiled_logic_faults_actual_runtime_and_masks_output(){
    use softplc_core::runtime::{Runtime,State,VirtualIo};
    use std::time::Duration;
    let mut m=Memory::default();
    let q=m.declare("Q",Area::Output,None,Value::Bool(false)).unwrap();
    let vm=st::compile("Q := TRUE; WHILE TRUE DO END_WHILE;",&m,50).unwrap();
    let mut rt=Runtime::new(m,vm,VirtualIo,Duration::from_millis(10),Duration::from_secs(1)).unwrap();
    rt.start().unwrap();assert!(rt.run_once().is_err());
    assert_eq!(rt.state(),State::Fault);
    assert_eq!(rt.memory().read(q).unwrap(),&Value::Bool(false));
    assert!(rt.fault().unwrap().contains("budget"));
    rt.reset().unwrap();assert_eq!(rt.state(),State::Stop);
}
