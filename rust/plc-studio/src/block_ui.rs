use eframe::egui;
use softplc_studio::{project::{BlockDefinition,BlockKind,BlockField,FieldSection,NamedCall,Lang,Tag,Region},editor::Overlay};
use serde_json::{Value as J,json};
pub fn default_definition(name:String,kind:BlockKind)->BlockDefinition{
 BlockDefinition{name,kind,language:Lang::LAD,fields:vec![
 BlockField{name:"In".into(),section:FieldSection::Input,datatype:"BOOL".into(),initial:"FALSE".into(),retain:false},
 BlockField{name:"Out".into(),section:FieldSection::Output,datatype:"BOOL".into(),initial:"FALSE".into(),retain:false}],source:sample(Lang::LAD,"In","Out")}
}
pub fn sample(l:Lang,a:&str,b:&str)->String{match l{
 Lang::ST=>format!("{b} := {a};"),
 Lang::STL=>format!("A {a}\n= {b}"),
 Lang::IL=>format!("LD {a}\nOUT {b}\nEND"),
 Lang::LAD=>json!([{"branches":[[{"tag":a}]],"coils":[{"tag":b}]}]).to_string(),
 Lang::FBD=>json!([{"nodes":[{"id":"a","kind":"READ","tag":a},{"id":"b","kind":"WRITE","tag":b}],"wires":[{"from":{"node":"a","pin":"OUT"},"to":{"node":"b","pin":"IN"}}]}]).to_string(),
 Lang::SFC=>json!({"steps":[{"name":"Run","initial":true,"actions":[{"action":0,"qualifier":"N"}]}],"transitions":[],"actions":[{"name":"Copy","body":{"name":"CopyBody","language":"ST","source":format!("{b} := {a};")}}]}).to_string(),
}}
pub fn fields_as_tags(b:&BlockDefinition)->Vec<Tag>{b.fields.iter().map(|f|Tag{name:f.name.clone(),region:if f.section==FieldSection::Input{Region::Input}else if f.section==FieldSection::Output{Region::Output}else{Region::Local},db:1,offset:None,bit:None,datatype:f.datatype.clone(),initial:f.initial.clone(),retain:false}).collect()}
pub fn new_call(b:&BlockDefinition)->NamedCall{
 NamedCall{block:b.name.clone(),instance_db:None,inputs:b.fields.iter().filter(|f|f.section==FieldSection::Input).map(|f|(f.name.clone(),String::new())).collect(),outputs:Default::default()}
}
pub fn call(ui:&mut egui::Ui,entry:&mut J,blocks:&[BlockDefinition],tags:&[Tag],o:&Overlay<'_>,editable:bool){
 let Ok(mut c)=serde_json::from_value::<NamedCall>(entry["call"].clone())else{ui.label("Invalid call definition; repair in Program source.");return;};
 let old=c.clone();
 ui.group(|ui|{
  ui.heading(format!("CALL {}",c.block));
  ui.label("Unconditional call at this rung/network boundary; explicit typed tag bindings.");
  ui.add_enabled_ui(editable,|ui|{
   let mut name=c.block.clone();egui::ComboBox::from_id_salt("callee").selected_text(&name).show_ui(ui,|ui|{for b in blocks{ui.selectable_value(&mut name,b.name.clone(),format!("{:?} {} ({:?})",b.kind,b.name,b.language));}});
   if name!=c.block{if let Some(b)=blocks.iter().find(|b|b.name==name){c=new_call(b);}}
  });
  let Some(b)=blocks.iter().find(|b|b.name.eq_ignore_ascii_case(&c.block))else{ui.colored_label(egui::Color32::LIGHT_RED,"Unknown block");return;};
  ui.label(format!("{:?} · {:?} · {} fields",b.kind,b.language,b.fields.len()));
  if b.kind==BlockKind::FB{
   ui.add_enabled_ui(editable,|ui|{let mut explicit=c.instance_db.is_some();if ui.checkbox(&mut explicit,"Explicit instance DB").changed(){c.instance_db=explicit.then_some(10000);}if let Some(db)=&mut c.instance_db{ui.add(egui::DragValue::new(db).range(1..=65535));}else{ui.label("Automatic unique instance DB at Build");}});
  }
  for f in &b.fields{
   let output=f.section==FieldSection::Output;if !output&&f.section!=FieldSection::Input{continue;}
   let map=if output{&mut c.outputs}else{&mut c.inputs};let mut value=map.get(&f.name).cloned().unwrap_or_default();
   let previous=value.clone();
   ui.push_id(&f.name,|ui|{ui.horizontal_wrapped(|ui|{
    ui.strong(format!("{} {} : {}",if output{"OUT →"}else{"IN ←"},f.name,f.datatype));
    ui.add_enabled_ui(editable,|ui|{
     egui::ComboBox::from_id_salt("binding").selected_text(if value.is_empty(){"Unbound"}else{&value}).show_ui(ui,|ui|{
      ui.selectable_value(&mut value,String::new(),"Unbound");
      for t in tags.iter().filter(|t|!output||t.region!=Region::Input){ui.selectable_value(&mut value,t.name.clone(),format!("{} : {}",t.name,t.datatype));}
     });
    });
    if !value.is_empty(){ui.label(o.text(&value));}
   });});
   if value!=previous{if value.is_empty(){map.remove(&f.name);}else{map.insert(f.name.clone(),value);}}
  }
  if editable&&ui.button("Remove obsolete pin bindings").clicked(){
   c.inputs.retain(|n,_|b.fields.iter().any(|f|f.name==*n&&f.section==FieldSection::Input));
   c.outputs.retain(|n,_|b.fields.iter().any(|f|f.name==*n&&f.section==FieldSection::Output));
  }
 });
 if editable&&c!=old{*entry=json!({"call":c});}
}
