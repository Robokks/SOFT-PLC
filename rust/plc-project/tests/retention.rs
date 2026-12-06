use softplc_project::{Project,Tag,Region,BlockDefinition,BlockField,BlockKind,FieldSection,Lang};
use softplc_core::memory::Value;
use serde_json::json;
fn read(c:&softplc_project::Cpu,n:&str)->Value{c.memory().read(c.memory().find(n).unwrap()).unwrap().clone()}
#[test]fn retained_marker_global_db_and_fb_instance_restart(){
 let path=std::env::temp_dir().join(format!("softplc-retain-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));std::fs::create_dir(&path).unwrap();
 let mut p=Project::default();p.retain_path=Some(path.join("state").to_string_lossy().into());
 let mut marker=Tag::new("SavedMarker",Region::Marker);marker.retain=true;marker.offset=Some(0);marker.bit=Some(0);
 let mut db=Tag::new("GlobalSaved",Region::DB);db.db=5;db.retain=true;
 p.tags.extend([marker,db,Tag::new("Scratch",Region::Marker)]);
 let field=|name:&str,section,retain|BlockField{name:name.into(),section,datatype:"BOOL".into(),initial:"FALSE".into(),retain};
 p.blocks.push(BlockDefinition{name:"Latch".into(),kind:BlockKind::FB,language:Lang::ST,fields:vec![field("In",FieldSection::Input,false),field("Out",FieldSection::Output,false),field("Saved",FieldSection::Static,true),field("Volatile",FieldSection::Static,false),field("TempFlag",FieldSection::Temp,false)],source:"Saved := Saved OR In; Volatile := TRUE; TempFlag := TRUE; Out := Saved;".into()});
 p.obs[0].networks[0].source="SavedMarker := SavedMarker OR Start; GlobalSaved := GlobalSaved OR Start; Scratch := TRUE;".into();
 p.obs[0].networks.push(softplc_project::Network{name:"Call".into(),language:Lang::LAD,source:json!([{"call":{"block":"Latch","instance_db":42,"inputs":{"In":"Start"},"outputs":{"Out":"Motor"}}}]).to_string()});
 let mut c=p.compile().unwrap();c.set_virtual_input("Start",Value::Bool(true)).unwrap();c.start().unwrap();c.run_once().unwrap();assert_eq!(c.retain_status().unwrap().retained_tags,3);drop(c);
 let mut c=p.compile().unwrap();for n in ["SavedMarker","GlobalSaved","DB42.Saved"]{assert_eq!(read(&c,n),Value::Bool(true),"{n}");}for n in ["Start","Scratch","Motor","DB42.Out","DB42.Volatile"]{assert_eq!(read(&c,n),Value::Bool(false),"{n}");}
 c.start().unwrap();c.run_once().unwrap();assert_eq!(read(&c,"Motor"),Value::Bool(true));drop(c);
 let mut changed=p.clone();changed.obs[0].networks[0].source.push_str(" Scratch := FALSE;");assert!(changed.compile().err().unwrap().contains("mismatch"));
 std::fs::remove_dir_all(path).unwrap();
}
#[test]fn invalid_retain_qualifiers_reject_at_build(){
 let mut p=Project::default();p.tags[0].retain=true;assert!(p.compile().is_err());
 let mut p=Project::default();p.retain_tags=vec!["Motor".into()];assert!(p.compile().is_err());
}
