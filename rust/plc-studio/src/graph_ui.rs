//! Native graphical editors; the editable document is the compiler source.
use eframe::egui::{self,Color32,Pos2,Rect,Vec2,Stroke,FontId,Align2,Sense};
use serde_json::{Value as J,json};
use softplc_studio::{editor as e,project::{Network,Lang,Tag,BlockDefinition},worker::Snapshot};
use std::collections::HashMap;
fn strv<'a>(v:&'a J,k:&str)->&'a str{v[k].as_str().unwrap_or("")}
fn kind(v:&J)->String{if v.get("parallel").is_some(){"Parallel".into()}else if v.get("series").is_some(){"Series".into()}else{v["kind"].as_str().unwrap_or(if v["nc"].as_bool()==Some(true){"NC"}else{"NO"}).to_ascii_uppercase()}}
fn choose(ui:&mut egui::Ui,id:impl std::hash::Hash,value:&mut String,options:&[&str])->bool{
 let mut changed=false;egui::ComboBox::from_id_salt(id).selected_text(value.as_str()).show_ui(ui,|ui|{for &k in options{changed|=ui.selectable_value(value,k.into(),k).changed();}});changed
}
fn tag(ui:&mut egui::Ui,id:impl std::hash::Hash,v:&mut J,tags:&[Tag],optional:bool){
 let mut n=v.as_str().unwrap_or("").to_owned();let old=n.clone();
 egui::ComboBox::from_id_salt(id).selected_text(if n.is_empty(){"Select tag"}else{&n}).show_ui(ui,|ui|{if optional{ui.selectable_value(&mut n,String::new(),"None");}for t in tags.iter().take(10000){ui.selectable_value(&mut n,t.name.clone(),&t.name);}});
 if n!=old{*v=if optional&&n.is_empty(){J::Null}else{json!(n)};}
}
fn field(ui:&mut egui::Ui,key:&str,v:&mut J,tags:&[Tag]){
 ui.push_id(key,|ui|{ui.horizontal(|ui|{
 ui.label(key);
 if ["tag","out","q","et","cv","status","enable"].contains(&key){tag(ui,"tag",v,tags,["q","et","cv","status","enable"].contains(&key));}
 else if let Some(b)=v.as_bool(){let mut b=b;if ui.checkbox(&mut b,"").changed(){*v=json!(b);}}
 else if let Some(n)=v.as_i64(){let mut n=n;if ui.add(egui::DragValue::new(&mut n)).changed(){*v=json!(n);}}
 else if let Some(n)=v.as_f64(){let mut n=n;if ui.add(egui::DragValue::new(&mut n)).changed(){*v=json!(n);}}
 else if let Some(s)=v.as_str(){let mut s=s.to_owned();if ui.text_edit_singleline(&mut s).changed(){*v=json!(s);}}
 else{let mut s=v.to_string();let r=ui.text_edit_singleline(&mut s);if r.changed(){if let Ok(x)=serde_json::from_str::<J>(&s){*v=x;}}}
 });});
}
fn operand(ui:&mut egui::Ui,key:&str,v:&mut J,tags:&[Tag]){
 ui.push_id(key,|ui|{
 let mut mode=if v.is_string(){"Tag"}else if v.is_boolean(){"BOOL"}else if v.is_number(){"DINT"}else{v["type"].as_str().unwrap_or("TIME")}.to_owned();
 ui.horizontal(|ui|{ui.label(key);if choose(ui,"operand",&mut mode,&["Tag","BOOL","INT","DINT","REAL","LREAL","TIME"]){
 *v=match mode.as_str(){"Tag"=>json!(tags.first().map(|t|t.name.as_str()).unwrap_or("")),"BOOL"=>json!(false),"DINT"=>json!(0),"REAL"|"LREAL"=>json!({"type":mode,"value":0.0}),_=>json!({"type":mode,"value":0})};
 }});
 if mode=="Tag"{tag(ui,"operand_tag",v,tags,false);}
 else if mode=="BOOL"||v.is_number(){field(ui,"value",v,tags);}
 else if v.is_object(){field(ui,"value",&mut v["value"],tags);}
 });
}
fn live(ui:&mut egui::Ui,v:&J,o:&e::Overlay<'_>){
 for key in ["tag","out","q","et","cv","status","enable","a","b","pt","pv","control","reset"]{
 if let Some(t)=v[key].as_str(){if let Some(x)=o.value(t){ui.colored_label(if x==&softplc_core::memory::Value::Bool(true){Color32::LIGHT_GREEN}else{ui.visuals().text_color()},format!("{t}: {x:?}"));}}
 }
}
fn button(ui:&mut egui::Ui,enabled:bool,label:&str)->bool{ui.add_enabled(enabled,egui::Button::new(label)).clicked()}
fn default_tag(tags:&[Tag],output:bool)->&str{tags.iter().find(|t|if output{matches!(t.region,softplc_studio::project::Region::Output|softplc_studio::project::Region::Marker|softplc_studio::project::Region::DB)}else{true}).map(|t|t.name.as_str()).unwrap_or("")}
#[derive(Default)]
pub struct Editor{scope:String,index:usize,lad_add:String,fbd_add:String,selection:Option<String>,pending:Option<(String,String)>,positions:HashMap<String,Vec2>,sfc_pending:Option<(bool,usize)>,notice:String,undo:Vec<String>}
impl Editor{
 pub fn show(&mut self,ui:&mut egui::Ui,n:&mut Network,tags:&[Tag],blocks:&[BlockDefinition],snapshot:&Snapshot,matching:bool,editable:bool,scope:String){
  if self.scope!=scope{*self=Self{scope,..Default::default()};}
  let o=e::Overlay::new(snapshot,matching);
  ui.horizontal_wrapped(|ui|{ui.heading(format!("{:?} · {}",n.language,n.name));ui.label(if editable{"Edit in STOP"}else{"Read-only live view"});if !matching{ui.label("Build required for live values");}
   if button(ui,editable&&!self.undo.is_empty(),"Undo"){if let Some(s)=self.undo.pop(){n.source=s;self.pending=None;self.sfc_pending=None;}}
  });
  if !self.notice.is_empty(){ui.label(&self.notice);}
  let mut v=match e::parse(n){Ok(v)=>v,Err(err)=>{ui.colored_label(Color32::LIGHT_RED,err);if button(ui,editable,"Initialize example"){self.undo.push(n.source.clone());let _=e::save(n,&e::sample(n.language));}return;}};
  let old=v.clone();
  egui::ScrollArea::both().auto_shrink([false,false]).show(ui,|ui|{
   match n.language{Lang::LAD=>self.ladder(ui,&mut v,tags,blocks,&o,editable),Lang::FBD=>self.fbd(ui,&mut v,tags,blocks,&o,editable),Lang::SFC=>self.sfc(ui,&mut v,tags,&o,editable),_=>{}}
  });
  if editable&&v!=old{let before=n.source.clone();match e::save(n,&v){Ok(())=>{self.undo.push(before);while self.undo.len()>16||self.undo.iter().map(String::len).sum::<usize>()>4_000_000{self.undo.remove(0);}},Err(err)=>self.notice=err}}
 }
 fn network<'a>(&mut self,ui:&mut egui::Ui,v:&'a mut J,blocks:&[BlockDefinition],editable:bool,lad:bool)->Option<&'a mut J>{
  let a=v.as_array_mut()?;ui.horizontal(|ui|{
   if button(ui,editable&&a.len()<e::LIMIT,"+ Network"){a.push(if lad{json!({"branches":[[]],"coils":[]})}else{json!({"nodes":[],"wires":[]})});self.index=a.len()-1;self.positions.clear();self.pending=None;}
   if button(ui,editable&&!blocks.is_empty()&&a.len()<e::LIMIT,"+ Named FC/FB call"){a.push(json!({"call":crate::block_ui::new_call(&blocks[0])}));self.index=a.len()-1;self.pending=None;self.selection=None;self.positions.clear();}
   if a.is_empty(){return;}self.index=self.index.min(a.len()-1);
   let old=self.index;egui::ComboBox::from_id_salt("network").selected_text(format!("Network {}",self.index+1)).show_ui(ui,|ui|{for i in 0..a.len(){ui.selectable_value(&mut self.index,i,if let Some(c)=a[i]["call"]["block"].as_str(){format!("{} · CALL {c}",i+1)}else{format!("Network {}",i+1)});}});
   if old!=self.index{self.positions.clear();self.pending=None;self.selection=None;}
   if button(ui,editable&&a.len()>1,"Delete network"){a.remove(self.index);self.index=self.index.min(a.len()-1);self.positions.clear();self.pending=None;self.selection=None;}
  });a.get_mut(self.index)
 }
 fn ladder(&mut self,ui:&mut egui::Ui,v:&mut J,tags:&[Tag],blocks:&[BlockDefinition],o:&e::Overlay<'_>,editable:bool){
  let Some(net)=self.network(ui,v,blocks,editable,true)else{return;};
  if net.get("call").is_some(){crate::block_ui::call(ui,net,blocks,tags,o,editable);return;}
  ui.label("Left rail → series elements → joined branches → parallel coils. Click an element to edit its properties.");
  let Some(branches)=net["branches"].as_array_mut()else{ui.label("Invalid branches");return;};
  if button(ui,editable&&branches.len()<32,"+ Parallel branch"){branches.push(json!([]));}
  let mut remove=None;
  for (i,b) in branches.iter_mut().enumerate().take(e::LIMIT){ui.push_id(i,|ui|{
   ui.horizontal(|ui|{ui.strong(format!("Branch {}",i+1));if button(ui,editable,"Delete branch"){remove=Some(i);}});
   if let Some(items)=b.as_array_mut(){self.series(ui,items,tags,o,editable,0);}
  });}
  if let Some(i)=remove{branches.remove(i);}
  ui.separator();ui.label("Output coils (all share joined rung power)");
  let Some(coils)=net["coils"].as_array_mut()else{if editable&&net["coils"].is_null(){net["coils"]=json!([]);}return;};
  if button(ui,editable&&coils.len()<e::LIMIT,"+ Coil"){coils.push(json!({"tag":default_tag(tags,true),"mode":"normal"}));}
  let mut remove=None;
  for(i,c)in coils.iter_mut().enumerate().take(e::LIMIT){ui.push_id(("coil",i),|ui|{
   ui.horizontal(|ui|{
    ui.monospace("────( )────│");live(ui,c,o);
    ui.add_enabled_ui(editable,|ui|{
     tag(ui,"coil_tag",&mut c["tag"],tags,false);let mut m=c["mode"].as_str().unwrap_or("normal").to_owned();
     if choose(ui,"mode",&mut m,&["normal","set","reset","negated","Retentive (set until reset)"]){c["mode"]=json!(if m.starts_with("Retentive"){"set"}else{&m});}
     if ui.small_button("Delete").clicked(){remove=Some(i);}
    });
   });
  });}if let Some(i)=remove{coils.remove(i);}
  ui.label("Retentive coil is SET/latching between scans; power-cycle retention is not enabled.");
 }
 fn series(&mut self,ui:&mut egui::Ui,items:&mut Vec<J>,tags:&[Tag],o:&e::Overlay<'_>,editable:bool,depth:usize){
  if depth>16{ui.label("Nested editor depth limit; source preserved");return;}
  if self.lad_add.is_empty(){self.lad_add="NO".into();}
  ui.horizontal_wrapped(|ui|{ui.monospace("│");for(i,n)in items.iter().enumerate().take(e::LIMIT){let k=kind(n);let name=strv(n,"tag");let label=format!("──[{} {}]──",k,name);ui.push_id(i,|ui|{ui.vertical(|ui|{ui.monospace(label);live(ui,n,o);});});}ui.monospace("│");});
  let mut remove=None;let mut reorder=None;
  for(i,n)in items.iter_mut().enumerate().take(e::LIMIT){ui.push_id(("element",i),|ui|{
   let k=kind(n);ui.collapsing(format!("{} · {} {}",i+1,k,strv(n,"tag")),|ui|{
    live(ui,n,o);
    ui.add_enabled_ui(editable,|ui|{ui.horizontal(|ui|{if ui.small_button("Delete").clicked(){remove=Some(i);}if i>0&&ui.small_button("← Earlier").clicked(){reorder=Some((i,i-1));}if ui.small_button("Later →").clicked(){reorder=Some((i,i+1));}});
     if ["NO","NC","CONTACT","P","N"].contains(&k.as_str()){
      let mut mode=if k=="CONTACT"{if n["nc"].as_bool()==Some(true){"NC"}else{"NO"}}else{k.as_str()}.to_owned();
      if choose(ui,"contact_kind",&mut mode,&["NO","NC","P","N"]){*n=e::ladder_element(&mode,strv(n,"tag"));}
      tag(ui,"contact_tag",&mut n["tag"],tags,false);
     }else if let Some(m)=n.as_object_mut(){for(key,v)in m{if ["kind","series","parallel"].contains(&key.as_str()){continue;}if ["a","b","pt","pv","control","reset"].contains(&key.as_str()){operand(ui,key,v,tags);}else{field(ui,key,v,tags);}}}
    });
    if let Some(a)=n.get_mut("series").and_then(J::as_array_mut){self.series(ui,a,tags,o,editable,depth+1);}
    if let Some(rows)=n.get_mut("parallel").and_then(J::as_array_mut){
     if button(ui,editable&&rows.len()<32,"+ Nested branch"){rows.push(json!([]));}
     let mut del=None;for(j,r)in rows.iter_mut().enumerate(){ui.push_id(("nested",j),|ui|{if button(ui,editable&&j>0,"Delete nested branch"){del=Some(j);}if let Some(a)=r.as_array_mut(){self.series(ui,a,tags,o,editable,depth+1);}});}if let Some(j)=del{rows.remove(j);}
    }
   });
  });}
  if let Some(i)=remove{items.remove(i);}else if let Some((a,b))=reorder{if b<items.len(){items.swap(a,b);}}
  ui.add_enabled_ui(editable,|ui|{ui.horizontal(|ui|{choose(ui,"lad_palette",&mut self.lad_add,e::LAD_KINDS);if button(ui,items.len()<e::LIMIT,"+ Element"){items.push(e::ladder_element(&self.lad_add,default_tag(tags,false)));}});});
 }
 fn fbd(&mut self,ui:&mut egui::Ui,v:&mut J,tags:&[Tag],blocks:&[BlockDefinition],o:&e::Overlay<'_>,editable:bool){
  let Some(net)=self.network(ui,v,blocks,editable,false)else{return;};
  if net.get("call").is_some(){crate::block_ui::call(ui,net,blocks,tags,o,editable);return;}
  if self.fbd_add.is_empty(){self.fbd_add="AND".into();}
  ui.add_enabled_ui(editable,|ui|{ui.horizontal(|ui|{
   choose(ui,"fbd_palette",&mut self.fbd_add,e::FBD_KINDS);
   if button(ui,net["nodes"].as_array().is_some_and(|a|a.len()<e::LIMIT),"+ Block"){
    if let Some(a)=net["nodes"].as_array_mut(){let id=(0..100000).map(|i|format!("B{i}")).find(|id|!a.iter().any(|v|strv(v,"id")==id)).unwrap_or_default();
     a.push(e::fbd_node(&self.fbd_add,&id,default_tag(tags,matches!(self.fbd_add.as_str(),"WRITE"|"COIL"))));self.selection=Some(id);}
   }
   if let Some(id)=self.selection.clone(){if ui.button("Delete selected").clicked(){e::delete_node(net,&id);self.positions.remove(&id);self.selection=None;self.pending=None;}}
   if ui.button("Cancel wire").clicked(){self.pending=None;}
   if ui.button("Auto layout").clicked(){self.positions.clear();}
  });});
  ui.label("Drag blocks to arrange. Click output pin then input pin to connect or replace its driver.");
  if let Some((id,pin))=&self.pending{ui.label(format!("Connecting {id}.{pin} → ..."));}
  let nodes=net["nodes"].as_array().cloned().unwrap_or_default();
  let wires=net["wires"].as_array().cloned().unwrap_or_default();
  // Use the real parser/topological sorter with the project's declared memory.
  let mut mem=softplc_core::memory::Memory::default();
  let mut order=Vec::new();
  for t in tags{if let Ok(initial)=softplc_core::tia::TiaType::parse(&t.datatype).initial(Some(&t.initial)){let area=match t.region{softplc_studio::project::Region::Input=>softplc_core::memory::Area::Input,softplc_studio::project::Region::Output=>softplc_core::memory::Area::Output,softplc_studio::project::Region::Marker=>softplc_core::memory::Area::Marker,softplc_studio::project::Region::DB=>softplc_core::memory::Area::Db(t.db),softplc_studio::project::Region::Local=>softplc_core::memory::Area::Local};let _=mem.declare(&t.name,area,None,initial);}}
  match softplc_core::fbd::parse_json(&json!([net.clone()]).to_string(),&mem).and_then(|a|softplc_core::fbd::execution_order(&a[0])){
   Ok(x)=>{order=x;ui.label(format!("Execution order: {}",order.join(" → ")));},Err(err)=>{ui.colored_label(Color32::LIGHT_RED,format!("Graph: {err}"));}}
  let size=Vec2::new((ui.available_width().max(720.0)).min(1600.0),((nodes.len().min(e::LIMIT).div_ceil(4))as f32*120.0+24.0).max(520.0));
  let(rect,_)=ui.allocate_exact_size(size,Sense::hover());let p=ui.painter_at(rect);p.rect_filled(rect,4.0,ui.visuals().extreme_bg_color);
  let mut pinpos:HashMap<(String,String,bool),Pos2>=HashMap::new();let mut selected=None;let mut connect=None;
  for(i,n)in nodes.iter().take(e::LIMIT).enumerate(){
   let id=strv(n,"id").to_owned();let k=strv(n,"kind").to_ascii_uppercase();let (ins,outs)=e::pins(&k);
   let j=order.iter().position(|x|x==&id).unwrap_or(i);
   let pos=self.positions.entry(id.clone()).or_insert(Vec2::new(12.0+(j%4)as f32*168.0,12.0+(j/4)as f32*120.0));
   pos.x=pos.x.clamp(0.0,(rect.width()-154.0).max(0.0));pos.y=pos.y.clamp(0.0,(rect.height()-108.0).max(0.0));
   let body=Rect::from_min_size(rect.min+*pos,Vec2::new(150.0,100.0));
   let r=ui.interact(Rect::from_min_size(body.min,Vec2::new(150.0,29.0)),ui.id().with(("fbd",id.as_str())),if editable{Sense::click_and_drag()}else{Sense::click()});
   if r.clicked(){selected=Some(id.clone());}if editable&&r.dragged(){*pos+=r.drag_delta();selected=Some(id.clone());}
   p.rect_filled(body,4.0,if self.selection.as_ref()==Some(&id){Color32::from_rgb(48,83,110)}else{Color32::from_rgb(49,58,70)});
   p.text(body.center_top()+Vec2::new(0.0,8.0),Align2::CENTER_TOP,format!("{} · {}",j+1,k),FontId::proportional(13.0),Color32::WHITE);
   let label=if let Some(tag)=n["tag"].as_str(){format!("{tag}: {}",o.text(tag))}else{id.clone()};
   p.text(body.center_bottom()-Vec2::new(0.0,4.0),Align2::CENTER_BOTTOM,label,FontId::monospace(11.0),Color32::LIGHT_GRAY);
   for(out,list)in [(false,ins),(true,outs)]{for (i,&pin) in list.iter().enumerate(){
    let at=Pos2::new(if out{body.right()}else{body.left()},body.top()+37.0+i as f32*16.0);
    pinpos.insert((id.clone(),pin.into(),out),at);
    p.circle_filled(at,5.0,if out{Color32::LIGHT_BLUE}else{Color32::LIGHT_GREEN});
    p.text(at+Vec2::new(if out{-8.0}else{8.0},0.0),if out{Align2::RIGHT_CENTER}else{Align2::LEFT_CENTER},pin,FontId::monospace(10.0),Color32::WHITE);
    if editable&&ui.interact(Rect::from_center_size(at,Vec2::splat(15.0)),ui.id().with(("pin",&id,pin,out)),Sense::click()).clicked(){
     if out{self.pending=Some((id.clone(),pin.into()));}else if let Some((a,b))=self.pending.take(){connect=Some((a,b,id.clone(),pin.to_owned()));}
    }
   }}
  }
  for w in &wires{let a=(strv(&w["from"],"node").to_owned(),strv(&w["from"],"pin").to_owned(),true);let b=(strv(&w["to"],"node").to_owned(),strv(&w["to"],"pin").to_owned(),false);
   if let(Some(a),Some(b))=(pinpos.get(&a),pinpos.get(&b)){let mid=(a.x+b.x)*0.5;let line=Stroke::new(1.5,Color32::LIGHT_BLUE);p.line_segment([*a,Pos2::new(mid,a.y)],line);p.line_segment([Pos2::new(mid,a.y),Pos2::new(mid,b.y)],line);p.line_segment([Pos2::new(mid,b.y),*b],line);}
  }
  if let Some(id)=selected{self.selection=Some(id);}if let Some((a,b,c,d))=connect{self.notice=e::wire(net,(&a,&b),(&c,&d)).err().unwrap_or_default();}
  if let Some(id)=&self.selection{if let Some(n)=net["nodes"].as_array_mut().and_then(|a|a.iter_mut().find(|n|strv(n,"id")==id)){
   ui.heading(format!("Block {id}"));live(ui,n,o);
   ui.add_enabled_ui(editable,|ui|{
    let k=strv(n,"kind").to_owned();
    if n.get("tag").is_some(){tag(ui,"block_tag",&mut n["tag"],tags,false);}
    if k=="CONTACT"{let mut nc=n["nc"].as_bool().unwrap_or(false);if ui.checkbox(&mut nc,"Normally closed").changed(){n["nc"]=json!(nc);}}
    if k=="COIL"{let mut m=n["mode"].as_str().unwrap_or("normal").to_owned();if choose(ui,"coil_mode",&mut m,&["normal","negated","set","reset"]){n["mode"]=json!(m);}}
    if k=="CONSTANT"{let mut t=strv(n,"type").to_owned();if choose(ui,"constant_type",&mut t,&["BOOL","BYTE","INT","DINT","REAL","LREAL","TIME"]){n["type"]=json!(t);n["value"]=if t=="BOOL"{json!(false)}else{json!(0)};}field(ui,"value",&mut n["value"],tags);}
    if k=="CONVERT"{let mut t=strv(n,"to").to_owned();if choose(ui,"convert_type",&mut t,&["BOOL","BYTE","INT","DINT","REAL","LREAL","TIME"]){n["to"]=json!(t);}let mut r=n["rounding"].as_str().unwrap_or("truncate").to_owned();if choose(ui,"rounding",&mut r,&["truncate","nearest_even"]){n["rounding"]=json!(r);}}
   });
  }}
  ui.collapsing("Connections",|ui|{let mut del=None;for(i,w)in wires.iter().enumerate(){ui.horizontal(|ui|{ui.label(format!("{}.{} → {}.{}",w["from"]["node"],w["from"]["pin"],w["to"]["node"],w["to"]["pin"]));if button(ui,editable,"Remove"){del=Some(i);}});}if let Some(i)=del{if let Some(w)=net["wires"].as_array_mut(){w.remove(i);}}});
 }
 fn sfc(&mut self,ui:&mut egui::Ui,v:&mut J,tags:&[Tag],o:&e::Overlay<'_>,editable:bool){
  ui.horizontal(|ui|{
   if button(ui,editable&&v["steps"].as_array().is_some_and(|a|a.len()<e::LIMIT),"+ Step"){let a=v["steps"].as_array_mut().unwrap();let i=a.len();a.push(json!({"name":format!("Step_{i}"),"initial":a.is_empty(),"actions":[]}));}
   if button(ui,editable&&v["transitions"].as_array().is_some_and(|a|a.len()<e::LIMIT),"+ Transition"){v["transitions"].as_array_mut().unwrap().push(json!({"from":[],"to":[],"guard":{"kind":"Always"}}));}
   if button(ui,editable&&v["actions"].as_array().is_some_and(|a|a.len()<e::LIMIT),"+ Action"){let a=v["actions"].as_array_mut().unwrap();let i=a.len();a.push(json!({"name":format!("Action_{i}"),"status":null,"body":null}));}
   if button(ui,editable,"Cancel arc"){self.sfc_pending=None;}
  });
  ui.label("Click a step then transition to add an incoming arc; transition then step for outgoing arc. Configure guards and action bindings below.");
  let steps=v["steps"].as_array().cloned().unwrap_or_default();let transitions=v["transitions"].as_array().cloned().unwrap_or_default();
  let height=(steps.len().max(transitions.len()).min(e::LIMIT)as f32*66.0+24.0).max(200.0);
  let(rect,_)=ui.allocate_exact_size(Vec2::new(ui.available_width().max(650.0),height),Sense::hover());let p=ui.painter_at(rect);p.rect_filled(rect,4.0,ui.visuals().extreme_bg_color);
  let sr=|i:usize|Rect::from_min_size(rect.min+Vec2::new(20.0,12.0+i as f32*66.0),Vec2::new(180.0,48.0));
  let tr=|i:usize|Rect::from_min_size(rect.min+Vec2::new(360.0,12.0+i as f32*66.0),Vec2::new(225.0,42.0));
  for(i,t)in transitions.iter().take(e::LIMIT).enumerate(){for key in ["from","to"]{if let Some(a)=t[key].as_array(){for x in a{if let Some(j)=x.as_u64().map(|n|n as usize).filter(|n|*n<steps.len().min(e::LIMIT)){let (from,to)=if key=="from"{(sr(j).right_center(),tr(i).left_center())}else{(tr(i).left_center(),sr(j).right_center())};p.arrow(from,to-from,Stroke::new(1.2,if key=="from"{Color32::LIGHT_BLUE}else{Color32::LIGHT_GREEN}));}}}}}
  let mut clicked=None;
  for(i,s)in steps.iter().take(e::LIMIT).enumerate(){let r=sr(i);p.rect_filled(r,3.0,Color32::from_rgb(45,72,96));p.text(r.center(),Align2::CENTER_CENTER,format!("{} {}",if s["initial"].as_bool()==Some(true){"Initial"}else{"Step"},strv(s,"name")),FontId::proportional(13.0),Color32::WHITE);
   if ui.interact(r,ui.id().with(("sfc_step",i)),Sense::click()).clicked()&&editable{clicked=Some((true,i));}
  }
  for(i,t)in transitions.iter().take(e::LIMIT).enumerate(){let r=tr(i);p.rect_filled(r,2.0,Color32::from_rgb(62,65,71));let g=&t["guard"];let tname=strv(g,"tag");let text=format!("T{} {} {} {}",i+1,strv(g,"kind"),tname,if tname.is_empty(){String::new()}else{o.text(tname)});p.text(r.center(),Align2::CENTER_CENTER,text,FontId::proportional(13.0),Color32::WHITE);
   if ui.interact(r,ui.id().with(("sfc_trans",i)),Sense::click()).clicked()&&editable{clicked=Some((false,i));}
  }
  if let Some((step,i))=clicked{if let Some((prev,j))=self.sfc_pending.take(){if prev!=step{let r=if prev{e::arc(v,j,i,true)}else{e::arc(v,i,j,false)};self.notice=r.err().unwrap_or_default();}else{self.sfc_pending=Some((step,i));}}else{self.sfc_pending=Some((step,i));}}
  if let Some((step,i))=self.sfc_pending{ui.label(format!("Arc from {} {}",if step{"step"}else{"transition"},i+1));}
  let action_names:Vec<String>=v["actions"].as_array().unwrap().iter().map(|a|strv(a,"name").into()).collect();
  let mut delete=None;
  for(i,s)in v["steps"].as_array_mut().unwrap().iter_mut().enumerate().take(e::LIMIT){ui.push_id(("step",i),|ui|{ui.collapsing(format!("Step {}: {}",i+1,strv(s,"name")),|ui|{
   ui.add_enabled_ui(editable,|ui|{field(ui,"name",&mut s["name"],tags);field(ui,"initial",&mut s["initial"],tags);if ui.button("Delete step").clicked(){delete=Some(i);}
    if let Some(a)=s["actions"].as_array_mut(){if button(ui,!action_names.is_empty()&&a.len()<e::LIMIT,"+ Action binding"){a.push(json!({"action":0,"qualifier":"N"}));}
     let mut del=None;for(j,b)in a.iter_mut().enumerate(){ui.push_id(j,|ui|{
      let mut index=b["action"].as_u64().unwrap_or(0)as usize;let old=index;
      egui::ComboBox::from_id_salt("action").selected_text(action_names.get(index).map(String::as_str).unwrap_or("Missing action")).show_ui(ui,|ui|{for(i,n)in action_names.iter().enumerate(){ui.selectable_value(&mut index,i,n);}});if old!=index{b["action"]=json!(index);}
      let mut q=strv(b,"qualifier").to_owned();if choose(ui,"qualifier",&mut q,e::QUALIFIERS){b["qualifier"]=json!(q);if e::timed(&q){b["duration_ms"]=json!(100);}else if let Some(m)=b.as_object_mut(){m.remove("duration_ms");}}
      if e::timed(&q){field(ui,"duration_ms",&mut b["duration_ms"],tags);}if ui.small_button("Remove binding").clicked(){del=Some(j);}
     });}if let Some(j)=del{a.remove(j);}
    }
   });
  });});}if let Some(i)=delete{e::delete_step(v,i);self.sfc_pending=None;}
  let mut del=None;
  for(i,t)in v["transitions"].as_array_mut().unwrap().iter_mut().enumerate().take(e::LIMIT){ui.push_id(("transition",i),|ui|{ui.collapsing(format!("Transition {}",i+1),|ui|{
   live(ui,&t["guard"],o);ui.add_enabled_ui(editable,|ui|{
    let mut k=strv(&t["guard"],"kind").to_owned();if choose(ui,"guard",&mut k,&["Always","Bool","Ton"]){t["guard"]=match k.as_str(){"Bool"=>json!({"kind":"Bool","tag":default_tag(tags,false),"negated":false}),"Ton"=>json!({"kind":"Ton","preset_ms":100,"enable":null}),_=>json!({"kind":"Always"})};}
    if let Some(m)=t["guard"].as_object_mut(){for(k,v)in m{if k!="kind"{field(ui,k,v,tags);}}}
    for key in ["from","to"]{ui.label(key);if let Some(a)=t[key].as_array_mut(){let mut remove=None;for(j,x)in a.iter().enumerate(){ui.horizontal(|ui|{ui.label(format!("Step {}",x.as_u64().unwrap_or(0)+1));if ui.small_button("Remove arc").clicked(){remove=Some(j);}});}if let Some(j)=remove{a.remove(j);}}}
    if ui.button("Delete transition").clicked(){del=Some(i);}
   });
  });});}if let Some(i)=del{v["transitions"].as_array_mut().unwrap().remove(i);self.sfc_pending=None;}
  let mut del=None;
  for(i,a)in v["actions"].as_array_mut().unwrap().iter_mut().enumerate().take(e::LIMIT){ui.push_id(("action",i),|ui|{ui.collapsing(format!("Action {}: {}",i+1,strv(a,"name")),|ui|{
   live(ui,a,o);ui.add_enabled_ui(editable,|ui|{
    field(ui,"name",&mut a["name"],tags);tag(ui,"status",&mut a["status"],tags,true);
    let mut has=!a["body"].is_null();if ui.checkbox(&mut has,"Compiled action body").changed(){a["body"]=if has{json!({"name":"ActionBody","language":"ST","source":""})}else{J::Null};}
    if has{let mut l=strv(&a["body"],"language").to_owned();if choose(ui,"language",&mut l,&["ST","STL","IL","LAD","FBD","SFC"]){a["body"]["language"]=json!(l);}field(ui,"source",&mut a["body"]["source"],tags);}
    if ui.button("Delete action").clicked(){del=Some(i);}
   });
  });});}if let Some(i)=del{e::delete_action(v,i);}
 }
}
