//! Editor operations use the existing compiler JSON interchange, not a second VM.
use crate::{project::{Lang,Network},worker::Snapshot};
use softplc_core::{memory::Value,runtime::State};
use serde_json::{Value as J,json};
use std::collections::HashMap;
pub const LIMIT:usize=256;
pub const LAD_KINDS:&[&str]=&["NO","NC","P","N","TON","TOF","TP","CTU","CTD","SR","RS","R_TRIG","F_TRIG","ADD","SUB","MUL","DIV","MOD","EQ","NE","LT","LE","GT","GE","Parallel","Series"];
pub const FBD_KINDS:&[&str]=&["READ","WRITE","CONTACT","COIL","CONSTANT","AND","OR","XOR","NOT","ADD","SUB","MUL","DIV","MOD","EQ","NE","LT","LE","GT","GE","CONVERT","TON","TOF","CTU","CTD","SR","RS"];
pub const QUALIFIERS:&[&str]=&["N","S","R","P","L","D","SD","DS","SL"];
pub fn timed(q:&str)->bool{matches!(q,"L"|"D"|"SD"|"DS"|"SL")}
pub fn sample(l:Lang)->J{match l{
 Lang::LAD=>json!([{"branches":[[{"tag":"Start"},{"tag":"Stop","nc":true}]],"coils":[{"tag":"Motor"}]}]),
 Lang::FBD=>json!([{"nodes":[{"id":"read","kind":"READ","tag":"Start"},{"id":"write","kind":"WRITE","tag":"Motor"}],"wires":[{"from":{"node":"read","pin":"OUT"},"to":{"node":"write","pin":"IN"}}]}]),
 Lang::SFC=>json!({"steps":[{"name":"Idle","initial":true,"actions":[]},{"name":"Run","initial":false,"actions":[{"action":0,"qualifier":"N"}]}],"transitions":[{"from":[0],"to":[1],"guard":{"kind":"Bool","tag":"Start","negated":false}},{"from":[1],"to":[0],"guard":{"kind":"Bool","tag":"Stop","negated":false}}],"actions":[{"name":"Motor","status":"Motor"}]}),
 _=>J::Null}}
pub fn parse(n:&Network)->Result<J,String>{
 if n.source.len()>1_000_000{return Err("Editor source limit".into());}
 let v:J=serde_json::from_str(&n.source).map_err(|e|e.to_string())?;
 fn objects(a:&J)->bool{a.as_array().is_some_and(|v|v.iter().all(J::is_object))}
 fn series(a:&J,depth:usize)->bool{depth<=32&&a.as_array().is_some_and(|a|a.iter().all(|v|v.is_object()&&v.get("series").is_none_or(|x|series(x,depth+1))&&v.get("parallel").is_none_or(|x|x.as_array().is_some_and(|r|r.iter().all(|b|series(b,depth+1))))))}
 let valid=match n.language{
 Lang::LAD=>v.as_array().is_some_and(|a|a.iter().all(|n|n.is_object()&&(n.get("call").is_some_and(|c|c.is_object())||n["branches"].as_array().is_some_and(|b|b.iter().all(|r|series(r,0)))&&n.get("coils").is_none_or(objects)))),
 Lang::FBD=>v.as_array().is_some_and(|a|a.iter().all(|n|n.is_object()&&(n.get("call").is_some_and(|c|c.is_object())||objects(&n["nodes"])&&objects(&n["wires"])))),
 Lang::SFC=>v.is_object()&&objects(&v["steps"])&&objects(&v["transitions"])&&objects(&v["actions"])&&v["steps"].as_array().unwrap().iter().all(|s|objects(&s["actions"]))&&v["transitions"].as_array().unwrap().iter().all(|t|t["guard"].is_object()&&t["from"].is_array()&&t["to"].is_array())&&v["actions"].as_array().unwrap().iter().all(|a|a["body"].is_null()||a["body"].is_object()),
 _=>false};
 if valid{Ok(v)}else{Err("Invalid graphical source shape; repair in Program source editor".into())}
}
pub fn save(n:&mut Network,v:&J)->Result<(),String>{let s=serde_json::to_string_pretty(v).map_err(|e|e.to_string())?;if s.len()>1_000_000{return Err("Editor source limit".into());}n.source=s;Ok(())}
pub fn ladder_element(k:&str,tag:&str)->J{match k{
 "NO"=>json!({"tag":tag}),"NC"=>json!({"tag":tag,"nc":true}),"P"|"N"=>json!({"kind":k,"tag":tag}),
 "Parallel"=>json!({"parallel":[[{"tag":tag}],[{"tag":tag}]]}),"Series"=>json!({"series":[{"tag":tag}]}),
 "TON"|"TOF"|"TP"=>json!({"kind":k,"pt":{"type":"TIME","value":100},"q":null,"et":null}),
 "CTU"|"CTD"=>json!({"kind":k,"control":false,"pv":1,"q":null,"cv":null}),
 "SR"|"RS"=>json!({"kind":k,"reset":false,"q":null}),
 "R_TRIG"|"F_TRIG"=>json!({"kind":k,"q":null}),
 "ADD"|"SUB"|"MUL"|"DIV"|"MOD"=>json!({"kind":k,"a":1,"b":1,"out":tag}),
 _=>json!({"kind":k,"a":1,"b":1})}}
pub fn fbd_node(k:&str,id:&str,tag:&str)->J{match k{
 "READ"|"WRITE"|"CONTACT"=>json!({"id":id,"kind":k,"tag":tag}),
 "COIL"=>json!({"id":id,"kind":k,"tag":tag,"mode":"normal"}),
 "CONSTANT"=>json!({"id":id,"kind":k,"type":"BOOL","value":false}),
 "CONVERT"=>json!({"id":id,"kind":k,"to":"DINT","rounding":"truncate"}),
 _=>json!({"id":id,"kind":k})}}
pub fn pins(k:&str)->(&'static[&'static str],&'static[&'static str]){match k{
 "READ"|"CONTACT"|"CONSTANT"=>(&[],&["OUT"]),
 "WRITE"|"COIL"=>(&["IN"],&[]),
 "NOT"|"CONVERT"=>(&["IN"],&["OUT"]),
 "TON"|"TOF"=>(&["IN","PT"],&["Q","ET"]),
 "CTU"=>(&["CU","R","PV"],&["Q","CV"]),"CTD"=>(&["CD","LD","PV"],&["Q","CV"]),
 "SR"|"RS"=>(&["S","R"],&["Q"]),
 "AND"|"OR"|"XOR"|"ADD"|"SUB"|"MUL"|"DIV"|"MOD"|"EQ"|"NE"|"LT"|"LE"|"GT"|"GE"=>(&["IN1","IN2"],&["OUT"]),
 _=>(&[],&[])
}}
pub fn wire(net:&mut J,from:(&str,&str),to:(&str,&str))->Result<(),String>{
 let nodes=net["nodes"].as_array().ok_or("nodes missing")?;
 let kind=|id:&str|nodes.iter().find(|n|n["id"].as_str()==Some(id)).and_then(|n|n["kind"].as_str()).ok_or("node missing");
 if from.0==to.0||!pins(kind(from.0)?).1.contains(&from.1)||!pins(kind(to.0)?).0.contains(&to.1){return Err("Invalid pin connection".into());}
 let wires=net["wires"].as_array_mut().ok_or("wires missing")?;
 if wires.len()>=LIMIT*4{return Err("Editor wire limit".into());}
 // Reconnecting an input replaces its previous driver, explicitly.
 wires.retain(|w|w["to"]["node"].as_str()!=Some(to.0)||w["to"]["pin"].as_str()!=Some(to.1));
 wires.push(json!({"from":{"node":from.0,"pin":from.1},"to":{"node":to.0,"pin":to.1}}));Ok(())
}
pub fn delete_node(net:&mut J,id:&str){if let Some(n)=net["nodes"].as_array_mut(){n.retain(|n|n["id"].as_str()!=Some(id));}if let Some(w)=net["wires"].as_array_mut(){w.retain(|w|w["from"]["node"].as_str()!=Some(id)&&w["to"]["node"].as_str()!=Some(id));}}
pub fn delete_step(chart:&mut J,index:usize){
 if let Some(s)=chart["steps"].as_array_mut(){if index>=s.len(){return;}s.remove(index);}else{return;}
 if let Some(t)=chart["transitions"].as_array_mut(){t.retain_mut(|t|{
  for key in ["from","to"]{if let Some(a)=t[key].as_array_mut(){a.retain(|v|v.as_u64()!=Some(index as u64));for v in a.iter_mut(){if let Some(i)=v.as_u64(){if i>index as u64{*v=json!(i-1);}}}if a.is_empty(){return false;}}else{return false;}}
  true
 });}
}
pub fn delete_action(chart:&mut J,index:usize){
 if let Some(a)=chart["actions"].as_array_mut(){if index>=a.len(){return;}a.remove(index);}else{return;}
 if let Some(s)=chart["steps"].as_array_mut(){for step in s{if let Some(a)=step["actions"].as_array_mut(){a.retain(|v|v["action"].as_u64()!=Some(index as u64));for v in a{if let Some(i)=v["action"].as_u64(){if i>index as u64{v["action"]=json!(i-1);}}}}}}
}
pub fn arc(chart:&mut J,step:usize,transition:usize,incoming:bool)->Result<(),String>{
 if step>=chart["steps"].as_array().ok_or("steps missing")?.len(){return Err("invalid step".into());}
 let t=chart["transitions"].as_array_mut().and_then(|a|a.get_mut(transition)).ok_or("transition missing")?;
 let a=t[if incoming{"from"}else{"to"}].as_array_mut().ok_or("arc array missing")?;
 if !a.iter().any(|v|v.as_u64()==Some(step as u64)){a.push(json!(step));}Ok(())
}
pub struct Overlay<'a>{values:HashMap<&'a str,&'a Value>}
impl<'a> Overlay<'a>{
 pub fn new(s:&'a Snapshot,matching:bool)->Self{Self{values:if matching&&s.loaded&&s.state==State::Run{s.tags.iter().map(|t|(t.name.as_str(),&t.value)).collect()}else{HashMap::new()}}}
 pub fn value(&self,tag:&str)->Option<&Value>{self.values.get(tag).copied()}
 pub fn text(&self,tag:&str)->String{self.value(tag).map(|v|format!("{v:?}")).unwrap_or_else(||"—".into())}
}
