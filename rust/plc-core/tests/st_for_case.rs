use softplc_core::{memory::*,st};
#[test]
fn for_ascending_descending_and_empty(){
 let mut m=Memory::default();
 let i=m.declare("I",Area::Marker,None,Value::DInt(0)).unwrap();
 let sum=m.declare("Sum",Area::Marker,None,Value::DInt(0)).unwrap();
 let mut v=st::compile("Sum := 0; FOR I := 1 TO 5 BY 2 DO Sum := Sum + I; END_FOR; FOR I := 3 TO 1 BY -1 DO Sum := Sum + I; END_FOR; FOR I := 1 TO 0 DO Sum := 999; END_FOR;",&m,500).unwrap();
 v.scan(&mut m).unwrap();assert_eq!(m.read(sum).unwrap(),&Value::DInt(15));assert_eq!(m.read(i).unwrap(),&Value::DInt(1));
}
#[test]
fn for_bound_snapshot_and_nested_exit(){
 let mut m=Memory::default();
 let i=m.declare("I",Area::Marker,None,Value::DInt(0)).unwrap();
 m.declare("J",Area::Marker,None,Value::DInt(0)).unwrap();
 m.declare("Bound",Area::Marker,None,Value::DInt(3)).unwrap();
 let sum=m.declare("Sum",Area::Marker,None,Value::DInt(0)).unwrap();
 let mut v=st::compile("FOR I := 1 TO Bound DO Bound := 0; FOR J := 1 TO 3 DO Sum := Sum + 1; EXIT; END_FOR; END_FOR;",&m,500).unwrap();
 v.scan(&mut m).unwrap();assert_eq!(m.read(sum).unwrap(),&Value::DInt(3));assert_eq!(m.read(i).unwrap(),&Value::DInt(4));
}
#[test]
fn case_dispatch_nested_and_no_fallthrough(){
 let mut m=Memory::default();
 let x=m.declare("X",Area::Marker,None,Value::DInt(0)).unwrap();
 let y=m.declare("Y",Area::Marker,None,Value::DInt(0)).unwrap();
 let mut v=st::compile("CASE X OF -1, 0: Y := 10; X := 2; 2: CASE X OF 2: Y := 20; ELSE Y := 30; END_CASE; ELSE Y := 40; END_CASE;",&m,300).unwrap();
 for (a,b) in [(-1,10),(0,10),(2,20),(3,40)]{m.write(x,Value::DInt(a)).unwrap();v.scan(&mut m).unwrap();assert_eq!(m.read(y).unwrap(),&Value::DInt(b));}
}
#[test]
fn reject_bad_control_flow_and_fault_on_overflow(){
 let mut m=Memory::default();
 m.declare("I",Area::Marker,None,Value::DInt(0)).unwrap();
 m.declare("B",Area::Marker,None,Value::Bool(false)).unwrap();
 for src in ["FOR I := 0 TO 3 BY 0 DO END_FOR;","FOR I := 0 TO 3 DO I := 1; END_FOR;","FOR B := 0 TO 3 DO END_FOR;","FOR I := 0 TO TRUE DO END_FOR;","CASE I OF 1: I := 2; 1: I := 3; END_CASE;","CASE B OF 1: I := 2; END_CASE;","CASE I OF 1: I := 2;","CASE I OF ELSE I := 2; END_CASE;"]{assert!(st::compile(src,&m,200).is_err(),"{src}");}
 let mut v=st::compile("FOR I := 2147483647 TO 2147483647 DO END_FOR;",&m,200).unwrap();
 assert!(v.scan(&mut m).is_err());
 let mut v=st::compile("FOR I := 0 TO 100 DO END_FOR;",&m,10).unwrap();assert!(v.scan(&mut m).is_err());
}
