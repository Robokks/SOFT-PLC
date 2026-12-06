use softplc_project::{Project,BlockDefinition,BlockKind,BlockField,FieldSection,NamedCall,Lang,Network,Tag,Region};
use softplc_core::memory::Value;
use serde_json::{json,Value as J};
fn field(n:&str,s:FieldSection)->BlockField{BlockField{name:n.into(),section:s,datatype:"BOOL".into(),initial:"FALSE".into(),retain:false}}
fn body(l:Lang,a:&str,b:&str)->String{match l{
 Lang::LAD=>json!([{"branches":[[{"tag":a}]],"coils":[{"tag":b}]}]).to_string(),
 Lang::FBD=>json!([{"nodes":[{"id":"a","kind":"READ","tag":a},{"id":"b","kind":"WRITE","tag":b}],"wires":[{"from":{"node":"a","pin":"OUT"},"to":{"node":"b","pin":"IN"}}]}]).to_string(),
 Lang::STL=>format!("A {a}\n= {b}"),
 Lang::IL=>format!("LD {a}\nOUT {b}\nEND"),
 Lang::SFC=>json!({"steps":[{"name":"Active","initial":true,"actions":[{"action":0,"qualifier":"N"}]}],"transitions":[],"actions":[{"name":"Copy","body":{"name":"Copy","language":"ST","source":format!("{b} := {a};")}}]}).to_string(),
 Lang::ST=>format!("{b} := {a};")
}}
fn definition(name:&str,l:Lang,k:BlockKind)->BlockDefinition{
 let(a,b)=if l==Lang::IL{("M0","M1")}else{("In","Out")};
 BlockDefinition{name:name.into(),kind:k,language:l,fields:vec![field(a,FieldSection::Input),field(b,FieldSection::Output)],source:body(l,a,b)}
}
fn call(b:&BlockDefinition,input:&str,output:&str,db:Option<u32>)->J{
 json!({"call":NamedCall{block:b.name.clone(),instance_db:db,inputs:[(b.fields[0].name.clone(),input.into())].into_iter().collect(),outputs:[(b.fields[1].name.clone(),output.into())].into_iter().collect()}})
}
fn network(l:Lang,items:Vec<J>)->Network{Network{name:"Calls".into(),language:l,source:json!(items).to_string()}}
fn value(c:&softplc_project::Cpu,name:&str)->Value{c.memory().read(c.memory().find(name).unwrap()).unwrap().clone()}
#[test]fn all_languages_fc_fb_from_both_graphical_callers(){
 for caller in [Lang::LAD,Lang::FBD]{for l in Lang::ALL{for k in [BlockKind::FC,BlockKind::FB]{
  let mut p=Project::default();let b=definition("Copy",l,k);
  let db=if k==BlockKind::FB{Some(42)}else{None};
  let mut entry=call(&b,"Start","Motor",db);entry["call"]["block"]=json!("copy");
  p.obs[0].networks=vec![network(caller,vec![entry])];p.blocks.push(b);
  let mut c=p.compile().unwrap_or_else(|e|panic!("{caller:?} {l:?} {k:?}: {e}"));
  c.set_virtual_input("Start",Value::Bool(true)).unwrap();c.start().unwrap();c.tick().unwrap();
  assert_eq!(value(&c,"Motor"),Value::Bool(true),"{caller:?}/{l:?}/{k:?}");
  c.set_virtual_input("Start",Value::Bool(false)).unwrap();c.tick().unwrap();
  assert_eq!(value(&c,"Motor"),Value::Bool(false),"{caller:?}/{l:?}/{k:?}");
  c.stop().unwrap();c.reset().unwrap();
  assert_eq!(value(&c,"Motor"),Value::Bool(false));
 }}}}
#[test]fn fc_locals_reset_and_fb_static_persists_with_independent_instances(){
 let mut p=Project::default();p.tags.push(Tag::new("Other",Region::Output));
 let mut a=definition("Latch",Lang::ST,BlockKind::FB);
 a.fields.push(field("Saved",FieldSection::Static));a.fields.push(field("Scratch",FieldSection::Temp));
 a.source="Saved := Saved OR In; Out := Saved AND NOT Scratch; Scratch := TRUE;".into();
 let mut b=definition("Fresh",Lang::ST,BlockKind::FC);
 b.fields.push(field("Scratch",FieldSection::Temp));b.source="Out := In OR Scratch; Scratch := TRUE;".into();
 p.tags.push(Tag::new("FreshOut",Region::Output));
 p.obs[0].networks=vec![network(Lang::LAD,vec![call(&a,"Start","Motor",Some(42)),call(&a,"Stop","Other",Some(43)),call(&b,"Start","FreshOut",None)])];
 p.blocks=vec![a,b];let mut c=p.compile().unwrap();
 c.set_virtual_input("Start",Value::Bool(true)).unwrap();c.start().unwrap();c.tick().unwrap();
 assert_eq!(value(&c,"Motor"),Value::Bool(true));assert_eq!(value(&c,"Other"),Value::Bool(false));assert_eq!(value(&c,"FreshOut"),Value::Bool(true));
 c.set_virtual_input("Start",Value::Bool(false)).unwrap();c.tick().unwrap();
 assert_eq!(value(&c,"Motor"),Value::Bool(true));assert_eq!(value(&c,"Other"),Value::Bool(false));assert_eq!(value(&c,"FreshOut"),Value::Bool(false));
 assert_eq!(value(&c,"DB42.Saved"),Value::Bool(true));assert_eq!(value(&c,"DB43.Saved"),Value::Bool(false));
 c.stop().unwrap();c.reset().unwrap();assert_eq!(value(&c,"DB42.Saved"),Value::Bool(false));
}
#[test]fn nested_linking_and_ordered_graph_segments(){
 let mut p=Project::default();p.tags.push(Tag::new("Intermediate",Region::Marker));
 let a=definition("Inner",Lang::STL,BlockKind::FC);
 let mut b=definition("Outer",Lang::FBD,BlockKind::FB);
 b.source=json!([call(&a,"In","Out",None)]).to_string();
 p.obs[0].networks=vec![network(Lang::LAD,vec![
  json!({"branches":[[{"tag":"Start"}]],"coils":[{"tag":"Intermediate"}]}),
  call(&b,"Intermediate","Motor",None)
 ])];p.blocks=vec![a,b];
 let mut c=p.compile().unwrap();c.set_virtual_input("Start",Value::Bool(true)).unwrap();c.start().unwrap();c.tick().unwrap();
 assert_eq!(value(&c,"Motor"),Value::Bool(true));assert!(c.memory().has_db(10000));
}
#[test]fn reject_wrong_types_readonly_recursive_duplicate_db_and_missing_pins(){
 let b=definition("Copy",Lang::LAD,BlockKind::FB);
 let base=||{let mut p=Project::default();p.blocks.push(b.clone());p.obs[0].networks=vec![network(Lang::FBD,vec![call(&b,"Start","Motor",Some(42))])];p};
 let mut p=base();p.obs[0].networks[0].source=json!([call(&b,"Start","Stop",Some(42))]).to_string();assert!(p.compile().is_err());
 let mut p=base();p.obs[0].networks[0].source=json!([call(&b,"Start","Motor",Some(42)),call(&b,"Stop","Motor",Some(42))]).to_string();assert!(p.compile().is_err());
 let mut p=base();p.blocks[0].fields[0].datatype="DINT".into();p.blocks[0].fields[0].initial="0".into();assert!(p.compile().is_err());
 let mut p=base();p.obs[0].networks[0].source=json!([{"call":{"block":"Missing"}}]).to_string();assert!(p.compile().is_err());
 let mut p=base();p.obs[0].networks[0].source=json!([{"call":{"block":"Copy"}}]).to_string();assert!(p.compile().is_err());
 let mut p=base();p.blocks[0].source=json!([call(&b,"In","Out",None)]).to_string();assert!(p.compile().err().unwrap().contains("recursive"));
 let mut p=base();p.blocks[0].language=Lang::ST;p.blocks[0].source="In := TRUE;".into();assert!(p.compile().is_err());
 let mut p=base();p.blocks[0].language=Lang::ST;p.blocks[0].source="Out := Start;".into();assert!(p.compile().is_err());
 let mut p=base();p.blocks[0].kind=BlockKind::FC;assert!(p.compile().is_err());
 let mut p=base();p.blocks.push(b.clone());assert!(p.compile().is_err());
}
#[test]fn project_roundtrip_and_legacy_schema(){
 let mut p=Project::default();let b=definition("Copy",Lang::IL,BlockKind::FB);
 p.obs[0].networks=vec![network(Lang::FBD,vec![call(&b,"Start","Motor",None)])];p.blocks.push(b);
 let f=std::env::temp_dir().join(format!("softplc-native-blocks-{}-{}.json",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
 p.save(&f).unwrap();let loaded=Project::load(&f).unwrap();std::fs::remove_file(f).unwrap();assert_eq!(loaded.blocks,p.blocks);assert!(loaded.compile().is_ok());
 let mut legacy=serde_json::to_value(Project::default()).unwrap();legacy.as_object_mut().unwrap().remove("blocks");
 let old:Project=serde_json::from_value(legacy).unwrap();assert!(old.blocks.is_empty());assert!(old.compile().is_ok());
}
