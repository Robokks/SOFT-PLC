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
    for source in ["X := TRUE;","X := Unknown;","I := 1;","X := 1","WHILE TRUE DO X := 1; END_WHILE;","IF X THEN X := 1; END_IF;","X := INT#40000;","X := 1.0;","(* open","ELSE X := 1;","IF TRUE THEN X := 1;","X := 1; @","X := 1; (* nested (* comment *) *)"]{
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
