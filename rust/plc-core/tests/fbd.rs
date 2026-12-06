use softplc_core::{fbd,memory::{Memory,Area,Address,Value},runtime::{Program,Runtime,State,VirtualIo},scheduler::{Config,Kind,Scheduler,Task}};
use serde_json::{json,Value as J};
use std::time::Duration;
fn node(id:&str,kind:&str)->J{json!({"id":id,"kind":kind})}
fn read(id:&str,tag:&str)->J{json!({"id":id,"kind":"READ","tag":tag})}
fn write(id:&str,tag:&str)->J{json!({"id":id,"kind":"WRITE","tag":tag})}
fn k(id:&str,ty:&str,v:J)->J{json!({"id":id,"kind":"CONSTANT","type":ty,"value":v})}
fn wire(a:&str,p:&str,b:&str,q:&str)->J{json!({"from":{"node":a,"pin":p},"to":{"node":b,"pin":q}})}
fn net(nodes:Vec<J>,wires:Vec<J>)->J{json!({"language":"FBD","nodes":nodes,"wires":wires})}
fn compile(n:Vec<J>,m:&Memory)->softplc_core::vm::Vm{fbd::compile_json(&json!(n).to_string(),m,10000).unwrap()}
fn declare(m:&mut Memory,n:&str,v:Value){m.declare(n,Area::Marker,None,v).unwrap();}
fn set(m:&mut Memory,n:&str,v:Value){m.write(m.find(n).unwrap(),v).unwrap();}
fn get(m:&Memory,n:&str)->Value{m.read(m.find(n).unwrap()).unwrap().clone()}
fn ms(n:u64)->Duration{Duration::from_millis(n)}
#[test]
fn deterministic_order_and_boolean_truth_table(){
 let mut m=Memory::default();
 for n in ["A","B","And","Or","Xor","Not"]{declare(&mut m,n,Value::Bool(false));}
 // Nodes deliberately declared in reverse dependency order; A fans out.
 let n=net(vec![write("wa","And"),write("wo","Or"),write("wx","Xor"),write("wn","Not"),
 node("and","AND"),node("or","OR"),node("xor","XOR"),node("not","NOT"),read("a","A"),read("b","B")],
 vec![wire("a","OUT","and","IN1"),wire("b","OUT","and","IN2"),wire("and","OUT","wa","IN"),
 wire("a","OUT","or","IN1"),wire("b","OUT","or","IN2"),wire("or","OUT","wo","IN"),
 wire("a","OUT","xor","IN1"),wire("b","OUT","xor","IN2"),wire("xor","OUT","wx","IN"),
 wire("a","OUT","not","IN"),wire("not","OUT","wn","IN")]);
 let parsed=fbd::parse_json(&json!([n]).to_string(),&m).unwrap();let order=fbd::execution_order(&parsed[0]).unwrap();
 for w in &parsed[0].wires{assert!(order.iter().position(|v|v==&w.from.node).unwrap()<order.iter().position(|v|v==&w.to.node).unwrap());}
 assert_eq!(order,fbd::execution_order(&parsed[0]).unwrap());
 let mut vm=fbd::compile(&parsed,&m,1000).unwrap();
 for a in [false,true]{for b in [false,true]{set(&mut m,"A",Value::Bool(a));set(&mut m,"B",Value::Bool(b));vm.scan(&mut m).unwrap();
 for (n,x) in [("And",a&&b),("Or",a||b),("Xor",a^b),("Not",!a)]{assert_eq!(get(&m,n),Value::Bool(x));}}}
}
#[test]
fn arithmetic_and_all_comparisons(){
 let mut m=Memory::default();declare(&mut m,"A",Value::DInt(12));declare(&mut m,"B",Value::DInt(3));
 let mut nodes=vec![read("a","A"),read("b","B")];let mut wires=vec![];
 for op in ["ADD","SUB","MUL","DIV","MOD","EQ","NE","LT","GT","LE","GE"]{
  declare(&mut m,op,if ["ADD","SUB","MUL","DIV","MOD"].contains(&op){Value::DInt(0)}else{Value::Bool(false)});
  let w=format!("w{op}");nodes.push(node(op,op));nodes.push(write(&w,op));
  wires.extend([wire("a","OUT",op,"IN1"),wire("b","OUT",op,"IN2"),wire(op,"OUT",&w,"IN")]);
 }
 let mut vm=compile(vec![net(nodes,wires)],&m);vm.scan(&mut m).unwrap();
 for (n,v) in [("ADD",15),("SUB",9),("MUL",36),("DIV",4),("MOD",0)]{assert_eq!(get(&m,n),Value::DInt(v));}
 for (a,b) in [(12,3),(3,12),(3,3)]{set(&mut m,"A",Value::DInt(a));set(&mut m,"B",Value::DInt(b));vm.scan(&mut m).unwrap();
 for (n,v) in [("EQ",a==b),("NE",a!=b),("LT",a<b),("GT",a>b),("LE",a<=b),("GE",a>=b)]{assert_eq!(get(&m,n),Value::Bool(v));}}
}
#[test]
fn explicit_conversion_and_mixed_io_addresses(){
 let mut m=Memory::default();
 for (n,area,offset,bit,v) in [("Input",Area::Input,0,Some(3),Value::Bool(true)),("Out",Area::Output,2,Some(1),Value::Bool(false)),("Marker",Area::Marker,10,None,Value::Int(7)),("Result",Area::Db(2),0,None,Value::Real(0.0))]{
 m.declare(n,area,Some(Address{area,offset,bit}),v).unwrap();}
 declare(&mut m,"Rounded",Value::DInt(0));
 let n=net(vec![read("i","%I 0.3"),write("q","Q2.1"),read("w","MW10"),json!({"id":"c","kind":"CONVERT","to":"REAL"}),k("two","REAL",json!(2.5)),node("mul","MUL"),write("db","DB2.DBD0"),json!({"id":"round","kind":"CONVERT","to":"DINT","rounding":"nearest_even"}),write("r","Rounded")],
 vec![wire("i","OUT","q","IN"),wire("w","OUT","c","IN"),wire("c","OUT","mul","IN1"),wire("two","OUT","mul","IN2"),wire("mul","OUT","db","IN"),wire("mul","OUT","round","IN"),wire("round","OUT","r","IN")]);
 let mut vm=compile(vec![n],&m);vm.scan(&mut m).unwrap();
 assert_eq!(get(&m,"Out"),Value::Bool(true));assert_eq!(get(&m,"Result"),Value::Real(17.5));assert_eq!(get(&m,"Rounded"),Value::DInt(18));
 set(&mut m,"Marker",Value::Int(5));vm.scan(&mut m).unwrap();assert_eq!(get(&m,"Rounded"),Value::DInt(12));
}
#[test]
fn latches_and_motor_start_stop(){
 let mut m=Memory::default();for n in ["Start","Stop","SR","RS","Motor"]{declare(&mut m,n,Value::Bool(false));}
 let n=net(vec![read("s","Start"),read("r","Stop"),node("sr","SR"),node("rs","RS"),write("ws","SR"),write("wr","RS"),json!({"id":"coil","kind":"COIL","tag":"Motor"})],
 vec![wire("s","OUT","sr","S"),wire("r","OUT","sr","R"),wire("s","OUT","rs","S"),wire("r","OUT","rs","R"),wire("sr","Q","ws","IN"),wire("rs","Q","wr","IN"),wire("rs","Q","coil","IN")]);
 let mut vm=compile(vec![n],&m);
 for (s,r,sr,rs) in [(true,false,true,true),(false,false,true,true),(true,true,true,false),(false,true,false,false),(false,false,false,false)]{
 set(&mut m,"Start",Value::Bool(s));set(&mut m,"Stop",Value::Bool(r));vm.scan(&mut m).unwrap();
 assert_eq!(get(&m,"SR"),Value::Bool(sr));assert_eq!(get(&m,"RS"),Value::Bool(rs));assert_eq!(get(&m,"Motor"),Value::Bool(rs));}
}
#[test]
fn timer_counter_chain_through_scheduler_and_reset(){
 let mut m=Memory::default();for n in ["Start","Reset","Load","Done","DownDone","TQ","OffQ"]{declare(&mut m,n,Value::Bool(false));}
 for n in ["Count","DownCount"]{declare(&mut m,n,Value::DInt(0));}declare(&mut m,"Elapsed",Value::Time(0));
 let n=net(vec![read("start","Start"),read("reset","Reset"),read("load","Load"),k("pt","TIME",json!(20)),k("pv","DINT",json!(2)),node("ton","TON"),node("tof","TOF"),node("ctu","CTU"),node("ctd","CTD"),
 write("tq","TQ"),write("et","Elapsed"),write("off","OffQ"),write("done","Done"),write("cv","Count"),write("dd","DownDone"),write("dc","DownCount")],
 vec![wire("start","OUT","ton","IN"),wire("pt","OUT","ton","PT"),wire("ton","Q","tq","IN"),wire("ton","ET","et","IN"),
 wire("ton","Q","tof","IN"),wire("pt","OUT","tof","PT"),wire("tof","Q","off","IN"),
 wire("ton","Q","ctu","CU"),wire("reset","OUT","ctu","R"),wire("pv","OUT","ctu","PV"),wire("ctu","Q","done","IN"),wire("ctu","CV","cv","IN"),
 wire("ton","Q","ctd","CD"),wire("load","OUT","ctd","LD"),wire("pv","OUT","ctd","PV"),wire("ctd","Q","dd","IN"),wire("ctd","CV","dc","IN")]);
 let vm=compile(vec![n],&m);let mut s=Scheduler::new(vec![Task::compiled(Config{ob:1,kind:Kind::Main,period:ms(10),priority:1,watchdog:ms(1000)},vm)]).unwrap();s.startup(&mut m).unwrap();
 set(&mut m,"Load",Value::Bool(true));s.execute(&mut m,ms(10)).unwrap();set(&mut m,"Load",Value::Bool(false));assert_eq!(get(&m,"DownCount"),Value::DInt(2));
 for cycle in 0..2{
 set(&mut m,"Start",Value::Bool(true));s.execute(&mut m,ms(10)).unwrap();assert_eq!(get(&m,"TQ"),Value::Bool(false));s.execute(&mut m,ms(10)).unwrap();
 assert_eq!(get(&m,"Elapsed"),Value::Time(20));assert_eq!(get(&m,"TQ"),Value::Bool(true));assert_eq!(get(&m,"Count"),Value::DInt(cycle+1));assert_eq!(get(&m,"DownCount"),Value::DInt(1-cycle));
 set(&mut m,"Start",Value::Bool(false));s.execute(&mut m,ms(10)).unwrap();assert_eq!(get(&m,"OffQ"),Value::Bool(true));s.execute(&mut m,ms(10)).unwrap();assert_eq!(get(&m,"OffQ"),Value::Bool(false));}
 assert_eq!(get(&m,"Done"),Value::Bool(true));assert_eq!(get(&m,"DownDone"),Value::Bool(true));
 set(&mut m,"Reset",Value::Bool(true));s.execute(&mut m,ms(10)).unwrap();assert_eq!(get(&m,"Count"),Value::DInt(0));
 s.reset().unwrap();s.startup(&mut m).unwrap();set(&mut m,"Reset",Value::Bool(false));set(&mut m,"Start",Value::Bool(true));s.execute(&mut m,ms(10)).unwrap();assert_eq!(get(&m,"TQ"),Value::Bool(false));
}
#[test]
fn coils_feedback_and_network_order(){
 let mut m=Memory::default();for n in ["Start","Stop","Hold","Next","Set","Reset","Neg"]{declare(&mut m,n,Value::Bool(false));}set(&mut m,"Reset",Value::Bool(true));
 let n=net(vec![read("hold","Hold"),read("start","Start"),json!({"id":"stop","kind":"CONTACT","tag":"Stop","nc":true}),node("or","OR"),node("and","AND"),json!({"id":"coil","kind":"COIL","tag":"Hold"}),read("old","Hold"),write("next","Next"),json!({"id":"set","kind":"COIL","tag":"Set","mode":"set"}),json!({"id":"rst","kind":"COIL","tag":"Reset","mode":"reset"}),json!({"id":"neg","kind":"COIL","tag":"Neg","mode":"negated"})],
 vec![wire("hold","OUT","or","IN1"),wire("start","OUT","or","IN2"),wire("or","OUT","and","IN1"),wire("stop","OUT","and","IN2"),wire("and","OUT","coil","IN"),wire("old","OUT","next","IN"),wire("and","OUT","set","IN"),wire("and","OUT","rst","IN"),wire("and","OUT","neg","IN")]);
 let n2=net(vec![read("r","Hold"),write("w","Next")],vec![wire("r","OUT","w","IN")]);
 let mut vm=compile(vec![n.clone()],&m);set(&mut m,"Start",Value::Bool(true));vm.scan(&mut m).unwrap();assert_eq!(get(&m,"Hold"),Value::Bool(true));assert_eq!(get(&m,"Next"),Value::Bool(false));
 let mut vm=compile(vec![n,n2],&m);set(&mut m,"Start",Value::Bool(false));vm.scan(&mut m).unwrap();assert_eq!(get(&m,"Next"),Value::Bool(true));
 set(&mut m,"Stop",Value::Bool(true));vm.scan(&mut m).unwrap();assert_eq!(get(&m,"Hold"),Value::Bool(false));assert_eq!(get(&m,"Next"),Value::Bool(false));assert_eq!(get(&m,"Set"),Value::Bool(true));assert_eq!(get(&m,"Reset"),Value::Bool(false));assert_eq!(get(&m,"Neg"),Value::Bool(true));
}
#[test]
fn rejects_invalid_graphs_and_types(){
 let mut m=Memory::default();declare(&mut m,"Q",Value::Bool(false));declare(&mut m,"D",Value::DInt(0));m.declare("I",Area::Input,None,Value::Bool(false)).unwrap();
 let cases=[
 net(vec![node("a","NOT"),node("b","NOT")],vec![wire("a","OUT","b","IN"),wire("b","OUT","a","IN")]),
 net(vec![read("a","Q"),node("a","NOT")],vec![]),
 net(vec![read("a","Q"),node("b","NOT")],vec![wire("a","OUT","b","BAD")]),
 net(vec![read("a","Q"),node("b","NOT")],vec![wire("a","BAD","b","IN")]),
 net(vec![read("a","Q"),node("b","NOT")],vec![wire("absent","OUT","b","IN")]),
 net(vec![node("a","NOT")],vec![]),
 net(vec![read("a","Q"),read("b","I"),node("n","NOT")],vec![wire("a","OUT","n","IN"),wire("b","OUT","n","IN")]),
 net(vec![read("a","D"),node("b","NOT")],vec![wire("a","OUT","b","IN")]),
 net(vec![read("a","Q"),write("w","I")],vec![wire("a","OUT","w","IN")]),
 net(vec![read("a","Q"),write("w","Q"),write("w2","Q")],vec![wire("a","OUT","w","IN"),wire("a","OUT","w2","IN")]),
 net(vec![read("a","Q"),write("w","D")],vec![wire("a","OUT","w","IN")]),
 net(vec![node("a","UNKNOWN")],vec![]),
 ];
 for n in cases{assert!(fbd::compile_json(&json!([n]).to_string(),&m,1000).is_err());}
}
#[test]
fn runtime_checked_division_and_conversion_fault(){
 let mut m=Memory::default();m.declare("Q",Area::Output,None,Value::Bool(true)).unwrap();declare(&mut m,"D",Value::DInt(0));declare(&mut m,"B",Value::Byte(0));
 let div=net(vec![k("one","DINT",json!(1)),read("d","D"),node("div","DIV"),write("out","D")],vec![wire("one","OUT","div","IN1"),wire("d","OUT","div","IN2"),wire("div","OUT","out","IN")]);
 let conv=net(vec![k("large","DINT",json!(256)),json!({"id":"c","kind":"CONVERT","to":"BYTE"}),write("w","B")],vec![wire("large","OUT","c","IN"),wire("c","OUT","w","IN")]);
 for n in [div,conv]{let vm=compile(vec![n],&m);let mut r=Runtime::new(m.clone(),vm,VirtualIo,ms(10),ms(1000)).unwrap();r.start().unwrap();assert!(r.run_once().is_err());assert_eq!(r.state(),State::Fault);assert_eq!(get(r.memory(),"Q"),Value::Bool(false));}
}
