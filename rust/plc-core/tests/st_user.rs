use softplc_core::{memory::*,st::{self,UserInstance}};
#[test]
fn case_ranges_include_boundaries_and_reject_overlap(){
 let mut m=Memory::default();let x=m.declare("X",Area::Marker,None,Value::DInt(0)).unwrap();let y=m.declare("Y",Area::Marker,None,Value::DInt(0)).unwrap();
 let mut v=st::compile("CASE X OF -5..-1, 9: Y := 1; 0..5: Y := 2; 6: Y := 3; ELSE Y := 4; END_CASE;",&m,100).unwrap();
 for (a,b) in [(-6,4),(-5,1),(-1,1),(0,2),(5,2),(6,3),(9,1),(10,4)]{m.write(x,Value::DInt(a)).unwrap();v.scan(&mut m).unwrap();assert_eq!(m.read(y).unwrap(),&Value::DInt(b));}
 for s in ["CASE X OF 5..1: Y := 1; END_CASE;","CASE X OF 1..5: Y := 1; 5..10: Y := 2; END_CASE;","CASE X OF 2, 1..3: Y := 1; END_CASE;"]{assert!(st::compile(s,&m,100).is_err(),"{s}");}
}
const FB:&str="FUNCTION_BLOCK Acc VAR_INPUT Increment : DINT; END_VAR VAR_OUTPUT Total : DINT; END_VAR VAR Saved : DINT := 10; END_VAR VAR_TEMP Scratch : DINT; END_VAR Scratch := Scratch + 1; Saved := Saved + Increment; Total := Saved + Scratch; END_FUNCTION_BLOCK";
#[test]
fn user_fb_persistent_db_and_temp_reset(){
 let mut m=Memory::default();let q=m.declare("Q",Area::Output,None,Value::DInt(0)).unwrap();let r=m.declare("R",Area::Output,None,Value::DInt(0)).unwrap();
 let users=[UserInstance{name:"A",source:FB,db:Some(10)},UserInstance{name:"B",source:FB,db:Some(11)}];
 let mut v=st::compile_project("A(Increment := 2, Total => Q); B(Increment := 3, Total => R);",&mut m,200,&[],&users).unwrap();
 for _ in 0..2{v.scan(&mut m).unwrap();}
 assert_eq!(m.read(q).unwrap(),&Value::DInt(15));assert_eq!(m.read(r).unwrap(),&Value::DInt(17));
 assert_eq!(m.read_db(10,8,None).unwrap(),Value::DInt(14));
 m.write_db_bytes(10,8,&100i32.to_be_bytes()).unwrap();v.scan(&mut m).unwrap();
 assert_eq!(m.read(q).unwrap(),&Value::DInt(103));assert_eq!(m.read_db(10,8,None).unwrap(),Value::DInt(102));
 m.reset();v.scan(&mut m).unwrap();assert_eq!(m.read(q).unwrap(),&Value::DInt(13));
}
#[test]
fn fc_fresh_storage_nested_calls_and_retained_fb_input(){
 let mut m=Memory::default();let q=m.declare("Q",Area::Output,None,Value::DInt(0)).unwrap();let r=m.declare("R",Area::Output,None,Value::DInt(0)).unwrap();
 let fc="FUNCTION Add : DINT VAR_INPUT X : DINT; END_VAR VAR_TEMP T : DINT; END_VAR T := T + 1; Add := X + T; END_FUNCTION";
 let outer="FUNCTION_BLOCK Outer VAR_INPUT X : DINT; END_VAR VAR_OUTPUT Y : DINT; END_VAR F(X := X, Add => Y); END_FUNCTION_BLOCK";
 let users=[UserInstance{name:"A",source:outer,db:Some(20)},UserInstance{name:"F",source:fc,db:None}];
 let mut v=st::compile_project("A(X := 7, Y => Q); A(Y => R); F(X := 4, Add => Q);",&mut m,300,&[],&users).unwrap();
 for _ in 0..2{v.scan(&mut m).unwrap();assert_eq!(m.read(q).unwrap(),&Value::DInt(5));assert_eq!(m.read(r).unwrap(),&Value::DInt(8));}
}
#[test]
fn bad_block_is_atomic_and_recursion_rejected(){
 let mut m=Memory::default();m.declare("Q",Area::Output,None,Value::DInt(0)).unwrap();
 let bad="FUNCTION_BLOCK Bad VAR_INPUT X : DINT; END_VAR X := 2; END_FUNCTION_BLOCK";
 assert!(st::compile_project("",&mut m,100,&[],&[UserInstance{name:"Bad",source:bad,db:Some(3)}]).is_err());
 assert!(!m.has_db(3));assert!(m.find("Bad.X").is_none());
 let recursive="FUNCTION_BLOCK R R(); END_FUNCTION_BLOCK";
 assert!(st::compile_project("R();",&mut m,100,&[],&[UserInstance{name:"R",source:recursive,db:Some(3)}]).is_err());
 assert!(st::compile_project("F();",&mut m,100,&[],&[UserInstance{name:"F",source:"FUNCTION F : VOID VAR_INPUT X : DINT; END_VAR END_FUNCTION",db:None}]).is_err());
 assert!(st::compile_project("A(Increment := TRUE);",&mut m,100,&[],&[UserInstance{name:"A",source:FB,db:Some(3)}]).is_err());
 assert!(!m.has_db(3));
}
