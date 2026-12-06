use softplc_core::{memory::{Memory,Area,Value},stl,st::FbKind,runtime::{Program,Runtime,VirtualIo,State},scheduler::{Config,Kind,Scheduler,Task}};
use std::time::Duration;
#[test]
fn accumulators_and_arithmetic(){
 let mut m=Memory::default();let q=m.declare("Q",Area::Marker,None,Value::DInt(0)).unwrap();let r=m.declare("R",Area::Marker,None,Value::Real(0.0)).unwrap();
 let mut v=stl::compile("L 20; L 3; -; L 2; *D; L 5; /; L 4; MOD; T Q; L REAL#-3.0; ABS; SQR; SQRT; T R",&m,100).unwrap();v.scan(&mut m).unwrap();assert_eq!(m.read(q).unwrap(),&Value::DInt(2));assert_eq!(m.read(r).unwrap(),&Value::Real(3.0));
 let mut v=stl::compile("L 5; L 2; TAK; -D; T Q",&m,100).unwrap();v.scan(&mut m).unwrap();assert_eq!(m.read(q).unwrap(),&Value::DInt(-3));
}
#[test]
fn logic_groups_coils_and_status_word(){
 let mut m=Memory::default();for n in ["A","B","C","D","Q","N","S","E","P"]{m.declare(n,Area::Marker,None,Value::Bool(false)).unwrap();}let w=m.declare("W",Area::Marker,None,Value::DInt(0)).unwrap();
 let mut v=stl::compile("A A; A(\n O B; ON C\n); X D; = Q; NOT; = N; A A; S S; A D; R S; A A; FP E; = P; A A; SAVE; L STW; T W",&m,200).unwrap();
 for bits in 0..16{for (i,n) in ["A","B","C","D"].iter().enumerate(){m.write(m.find(n).unwrap(),Value::Bool(bits&(1<<i)!=0)).unwrap();}v.scan(&mut m).unwrap();
  let a=bits&1!=0;let expected=(a&&(bits&2!=0||bits&4==0))^(bits&8!=0);
  assert_eq!(m.read(m.find("Q").unwrap()).unwrap(),&Value::Bool(expected));assert_eq!(m.read(m.find("N").unwrap()).unwrap(),&Value::Bool(!expected));assert_eq!(m.read(w).unwrap(),&Value::DInt(if a{263}else{1}));
 }
 let mut v=stl::compile("A A; A B; O; A C; A D; = Q",&m,100).unwrap();
 for bits in 0..16{for (i,n) in ["A","B","C","D"].iter().enumerate(){m.write(m.find(n).unwrap(),Value::Bool(bits&(1<<i)!=0)).unwrap();}v.scan(&mut m).unwrap();assert_eq!(m.read(m.find("Q").unwrap()).unwrap(),&Value::Bool(bits&3==3||bits&12==12));}
}
#[test]
fn actual_backward_and_forward_jumps(){
 let mut m=Memory::default();let x=m.declare("X",Area::Marker,None,Value::DInt(0)).unwrap();let q=m.declare("Q",Area::Output,None,Value::Bool(false)).unwrap();
 let src="L 0; T X\nagain: L X; L 1; +D; T X; L 5; <D; JC again; SET; JCN bad; JU done\nbad: CLR; = Q; BE\ndone: SET; = Q";
 let mut v=stl::compile(src,&m,200).unwrap();v.scan(&mut m).unwrap();assert_eq!(m.read(x).unwrap(),&Value::DInt(5));assert_eq!(m.read(q).unwrap(),&Value::Bool(true));
}
#[test]
fn timer_counter_calls_and_ob_reset(){
 let mut m=Memory::default();let i=m.declare("I",Area::Input,None,Value::Bool(true)).unwrap();let q=m.declare("Q",Area::Output,None,Value::Bool(false)).unwrap();let cv=m.declare("CV",Area::Marker,None,Value::DInt(0)).unwrap();
 let src="A I; CALL T1(IN := RLO, PT := T#20ms, Q => Q); CALL C1(CU := I, R := FALSE, PV := 2, CV => CV)";
 let v=stl::compile_with_instances(src,&m,200,&[("T1",FbKind::Ton),("C1",FbKind::Ctu)]).unwrap();
 let dt=Duration::from_millis(10);let mut s=Scheduler::new(vec![Task::compiled(Config{ob:1,kind:Kind::Main,period:dt,priority:1,watchdog:Duration::from_secs(1)},v)]).unwrap();
 s.startup(&mut m).unwrap();s.execute(&mut m,dt).unwrap();s.execute(&mut m,dt).unwrap();assert_eq!(m.read(q).unwrap(),&Value::Bool(true));
 m.write(i,Value::Bool(false)).unwrap();s.execute(&mut m,dt).unwrap();m.write(i,Value::Bool(true)).unwrap();s.execute(&mut m,dt).unwrap();assert_eq!(m.read(cv).unwrap(),&Value::DInt(2));
 s.reset().unwrap();s.startup(&mut m).unwrap();s.execute(&mut m,dt).unwrap();assert_eq!(m.read(cv).unwrap(),&Value::DInt(1));
}
#[test]
fn rejects_unknown_and_faults_on_budget_or_invalid_arithmetic(){
 let mut m=Memory::default();m.declare("I",Area::Input,None,Value::Bool(false)).unwrap();m.declare("Q",Area::Output,None,Value::Bool(false)).unwrap();
 for src in ["JU nowhere","a: NOP 0\na: NOP 0","A(","A I; = I","L Q","OPN DB1","A I; = missing","CALL X()","NOP 8"]{assert!(stl::compile(src,&m,100).is_err(),"{src}");}
 for src in ["SET; = Q; L 1; L 0; /D","SET; = Q; loop: JU loop","SET; = Q; +D"]{
  let v=stl::compile(src,&m,100).unwrap();let mut rt=Runtime::new(m.clone(),v,VirtualIo,Duration::from_millis(10),Duration::from_secs(1)).unwrap();rt.start().unwrap();assert!(rt.run_once().is_err());assert_eq!(rt.state(),State::Fault);assert_eq!(rt.memory().read(rt.memory().find("Q").unwrap()).unwrap(),&Value::Bool(false));
 }
}

#[test]
fn absolute_addresses_and_typed_arithmetic(){
 use softplc_core::memory::Address;
 let mut m=Memory::default();
 let input=m.declare("Enable",Area::Input,Some(Address{area:Area::Input,offset:0,bit:Some(3)}),Value::Bool(true)).unwrap();
 let output=m.declare("Motor",Area::Output,Some(Address{area:Area::Output,offset:2,bit:Some(1)}),Value::Bool(false)).unwrap();
 let word=m.declare("Word",Area::Marker,Some(Address{area:Area::Marker,offset:10,bit:None}),Value::Int(7)).unwrap();
 let result=m.declare("Result",Area::Db(2),Some(Address{area:Area::Db(2),offset:0,bit:None}),Value::DInt(0)).unwrap();
 let real=m.declare("Real",Area::Db(2),Some(Address{area:Area::Db(2),offset:4,bit:None}),Value::Real(0.0)).unwrap();
 let mut v=stl::compile("A I 0.3; = Q 2.1; L MW10; L INT#2; +I; ITD; T DB2.DBD0; DTR; SQR; T DB2.DBD4",&m,100).unwrap();
 v.scan(&mut m).unwrap();assert_eq!(m.read(output).unwrap(),&Value::Bool(true));assert_eq!(m.read(word).unwrap(),&Value::Int(7));assert_eq!(m.read(result).unwrap(),&Value::DInt(9));assert_eq!(m.read(real).unwrap(),&Value::Real(81.0));
 m.write(input,Value::Bool(false)).unwrap();v.scan(&mut m).unwrap();assert_eq!(m.read(output).unwrap(),&Value::Bool(false));
 for src in ["A I0.8","L MD10","L DB2.DBW0","A I0.3; = I0.3","A \"I0.3\"; = Q2.1"]{assert!(stl::compile(src,&m,100).is_err(),"{src}");}
}
#[test]
fn edge_memory_latches_and_condition_jumps(){
 let mut m=Memory::default();for n in ["SetInput","ResetInput","PulseInput","EdgeMem","Pulse","FallMem","Fall","Latch","Q"]{m.declare(n,Area::Marker,None,Value::Bool(false)).unwrap();}
 let mut v=stl::compile("A SetInput; S Latch; A ResetInput; R Latch; A PulseInput; FP EdgeMem; = Pulse; A PulseInput; FN FallMem; = Fall; L 8; L 8; -D; JZ zero; CLR; = Q; BE\nzero: SET; SAVE; JBI br; CLR; = Q; BE\nbr: SET; = Q",&m,200).unwrap();
 for (s,r,p,l,rise,fall) in [(true,false,true,true,true,false),(false,false,true,true,false,false),(false,false,false,true,false,true),(false,true,true,false,true,false)]{
  for (n,b) in [("SetInput",s),("ResetInput",r),("PulseInput",p)]{m.write(m.find(n).unwrap(),Value::Bool(b)).unwrap();}
  v.scan(&mut m).unwrap();for (n,b) in [("Latch",l),("Pulse",rise),("Fall",fall),("Q",true)]{assert_eq!(m.read(m.find(n).unwrap()).unwrap(),&Value::Bool(b));}
 }
}
