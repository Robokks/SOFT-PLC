#![cfg_attr(all(windows,not(debug_assertions)),windows_subsystem="windows")]
mod graph_ui;
mod block_ui;
use eframe::egui::{self,Color32,RichText};
use softplc_studio::{project::{Project,Tag,Region,Ob,ObKind,Network,Lang,Import,ImportKind,Imported,ImportedOb,BlockKind,BlockField,FieldSection},worker::{Worker,Command,Snapshot}};
use softplc_core::runtime::State;
use std::{path::Path,time::Duration};
struct Studio{project:Project,worker:Worker,path:String,ob:usize,net:usize,tab:Tab,dirty:bool,notice:String,filter:String,input_name:String,input_value:String,imported:Option<Imported>,smoke:bool,frames:u32,core:Option<usize>,realtime:bool,fifo_priority:i32,io_enabled:bool,io_path:String,allow_external:bool,graph:graph_ui::Editor,block_index:usize,block_graph:graph_ui::Editor,block_visual:bool}
#[derive(Clone,Copy,PartialEq,Eq)]enum Tab{Program,Tags,Import,Watch,Diagnostics,Communication,Lad,Fbd,Sfc,Blocks}
impl Studio{
 fn new(smoke:bool)->Self{Self{project:Project::default(),worker:Worker::new(),path:"project.softplc.json".into(),ob:0,net:0,tab:Tab::Program,dirty:true,notice:String::new(),filter:String::new(),input_name:String::new(),input_value:"TRUE".into(),imported:None,smoke,frames:0,core:None,realtime:false,fifo_priority:1,io_enabled:false,io_path:String::new(),allow_external:false,graph:graph_ui::Editor::default(),block_index:0,block_graph:graph_ui::Editor::default(),block_visual:true}}
 fn command(&mut self,c:Command){if let Err(e)=self.worker.send(c){self.notice=e;}}
 fn changed(&mut self){self.dirty=true;self.imported=None;self.allow_external=false;}
 fn file_result(&mut self,r:Result<(),String>,success:&str){self.notice=r.err().unwrap_or_else(||success.into());}
 fn toolbar(&mut self,ui:&mut egui::Ui,s:&Snapshot){
  ui.horizontal_wrapped(|ui|{
   ui.heading("SOFT PLC");ui.label(RichText::new("ENGINEERING STUDIO").small().strong());ui.separator();
   ui.colored_label(Color32::from_rgb(238,176,75),if s.connected{"CONNECTED I/O"}else{"OFFLINE SIMULATION"});
   let color=match s.state{State::Run=>Color32::GREEN,State::Stop=>Color32::LIGHT_GRAY,State::Fault=>Color32::LIGHT_RED};
   ui.colored_label(color,format!("{:?}",s.state).to_uppercase());if self.dirty{ui.label("Unbuilt changes");}
   if ui.add_enabled(s.state!=State::Run,egui::Button::new("Build")).clicked(){match self.worker.send(if self.io_enabled{Command::BuildConnected{project:self.project.clone(),path:self.io_path.clone().into(),allow_external:self.allow_external}}else{Command::Build(self.project.clone())}){Ok(())=>{self.dirty=false;self.notice="Build submitted".into();},Err(e)=>self.notice=e}}
   if ui.add_enabled(s.loaded&&!self.dirty&&s.state==State::Stop,egui::Button::new("RUN")).clicked(){self.command(Command::Run);}
   if ui.add_enabled(s.loaded,egui::Button::new("STOP")).clicked(){self.command(Command::Stop);}
   if ui.add_enabled(s.loaded&&s.state!=State::Run,egui::Button::new("RESET")).clicked(){self.command(Command::Reset);}
   if ui.add_enabled(s.loaded&&!s.connected&&!self.dirty&&s.state==State::Stop,egui::Button::new("Single scan")).clicked(){self.command(Command::Step);}
  });
  ui.horizontal(|ui|{
   ui.label("Project file");ui.add(egui::TextEdit::singleline(&mut self.path).desired_width(310.0));
   if ui.add_enabled(s.state!=State::Run,egui::Button::new("Open")).clicked(){match Project::load(Path::new(&self.path)){Ok(p)=>{self.project=p;self.ob=0;self.net=0;self.io_enabled=false;self.io_path.clear();self.changed();self.notice="Project loaded; build required".into();},Err(e)=>self.notice=e}}
   if ui.button("Save as new file").clicked(){let r=self.project.save(Path::new(&self.path));self.file_result(r,"Saved project");}
   if ui.add_enabled(s.state!=State::Run,egui::Button::new("New")).clicked(){self.project=Project::default();self.ob=0;self.net=0;self.io_enabled=false;self.io_path.clear();self.changed();}
  });
 }
 fn explorer(&mut self,ui:&mut egui::Ui,running:bool){
  ui.heading("Project explorer");
  ui.add_enabled_ui(!running,|ui|{if ui.text_edit_singleline(&mut self.project.name).changed(){self.dirty=true;}});
  ui.separator();
  if self.project.import.is_some(){
   ui.label("Imported project");
   if let Some(x)=&self.imported{egui::ScrollArea::vertical().max_height(360.0).show(ui,|ui|{for name in &x.blocks{ui.label(name);}});}
   ui.selectable_value(&mut self.tab,Tab::Import,"Import / block selection");
  }else{
   let mut choice=None;
   for (i,o) in self.project.obs.iter().enumerate(){
    egui::CollapsingHeader::new(format!("OB{} · {:?}",o.number,o.kind)).id_salt(("ob",i)).default_open(i==self.ob).show(ui,|ui|{
     for (j,n) in o.networks.iter().enumerate(){if ui.selectable_label(self.ob==i&&self.net==j&&self.tab==Tab::Program,format!("{} · {:?}",n.name,n.language)).clicked(){choice=Some((i,j));}}
    });
   }
   if let Some((i,j))=choice{self.ob=i;self.net=j;self.tab=match self.project.obs[i].networks[j].language{Lang::LAD=>Tab::Lad,Lang::FBD=>Tab::Fbd,Lang::SFC=>Tab::Sfc,_=>Tab::Program};}
   if ui.add_enabled(!running,egui::Button::new("+ OB")).clicked(){let mut o=Ob::main();o.kind=ObKind::Cyclic;o.number=(2..=65535).find(|n|!self.project.obs.iter().any(|o|o.number==*n)).unwrap_or(65535);self.project.obs.push(o);self.ob=self.project.obs.len()-1;self.net=0;self.dirty=true;}
   ui.separator();ui.selectable_value(&mut self.tab,Tab::Blocks,"FC / FB block table");
   for(i,b)in self.project.blocks.iter().enumerate(){if ui.selectable_label(self.tab==Tab::Blocks&&self.block_index==i,format!("{:?} {} · {:?}",b.kind,b.name,b.language)).clicked(){self.tab=Tab::Blocks;self.block_index=i;}}
   ui.separator();ui.label("Data blocks / variables");
   let mut dbs:Vec<_>=self.project.tags.iter().filter(|t|t.region==Region::DB).map(|t|t.db).collect();dbs.sort_unstable();dbs.dedup();
   for db in dbs{ui.label(format!("DB{db}"));}
   ui.selectable_value(&mut self.tab,Tab::Tags,format!("PLC tags ({})",self.project.tags.len()));
  }
  ui.separator();ui.selectable_value(&mut self.tab,Tab::Watch,"Watch table");ui.selectable_value(&mut self.tab,Tab::Diagnostics,"CPU diagnostics");ui.selectable_value(&mut self.tab,Tab::Communication,"Communication");ui.selectable_value(&mut self.tab,Tab::Import,"Vendor import");
 }
 fn program(&mut self,ui:&mut egui::Ui){
  if self.project.import.is_some(){ui.label("Imported blocks are read-only in this version. Select a block in Import.");return;}
  let Some(ob)=self.project.obs.get_mut(self.ob)else{ui.label("Select an OB");return;};
  ui.heading(format!("OB{} · program editor",ob.number));
  ui.horizontal_wrapped(|ui|{
   ui.label("Number");self.dirty|=ui.add(egui::DragValue::new(&mut ob.number).range(1..=65535)).changed();
   egui::ComboBox::from_id_salt("ob_kind").selected_text(format!("{:?}",ob.kind)).show_ui(ui,|ui|{for k in [ObKind::Main,ObKind::Startup,ObKind::Cyclic]{self.dirty|=ui.selectable_value(&mut ob.kind,k,format!("{k:?}")).changed();}});
   ui.label("Period ms");self.dirty|=ui.add(egui::DragValue::new(&mut ob.period_ms).range(1..=60000)).changed();ui.label("Priority");self.dirty|=ui.add(egui::DragValue::new(&mut ob.priority).range(0..=99)).changed();
   ui.label("Watchdog ms");self.dirty|=ui.add(egui::DragValue::new(&mut ob.watchdog_ms).range(1..=60000)).changed();
  });
  let mut remove_ob=false;
  ui.horizontal(|ui|{
   if ui.button("+ Network").clicked(){let mut n=Network::new();n.name=format!("Network_{}",ob.networks.len()+1);ob.networks.push(n);self.net=ob.networks.len()-1;self.dirty=true;}
   if ui.add_enabled(ob.networks.len()>1,egui::Button::new("Remove selected network")).clicked(){if self.net<ob.networks.len(){ob.networks.remove(self.net);self.net=self.net.min(ob.networks.len()-1);self.dirty=true;}}
   if ui.button("Remove OB").clicked(){remove_ob=true;}
  });
  if remove_ob{self.project.obs.remove(self.ob);self.ob=0;self.net=0;self.dirty=true;return;}
  let Some(n)=ob.networks.get_mut(self.net)else{return;};
  ui.horizontal(|ui|{
   self.dirty|=ui.text_edit_singleline(&mut n.name).changed();
   egui::ComboBox::from_id_salt("language").selected_text(format!("{:?}",n.language)).show_ui(ui,|ui|{for l in Lang::ALL{self.dirty|=ui.selectable_value(&mut n.language,l,format!("{l:?}")).changed();}});
   if n.source.is_empty()&&ui.button("Insert example").clicked(){n.source=example(n.language).into();self.dirty=true;}
  });
  if matches!(n.language,Lang::LAD|Lang::FBD|Lang::SFC){ui.label("Graph source (JSON). Preview reflects valid source; edits compile on Build.");preview(ui,n);}
  egui::ScrollArea::both().auto_shrink([false,false]).show(ui,|ui|{self.dirty|=ui.add(egui::TextEdit::multiline(&mut n.source).code_editor().desired_width(f32::INFINITY).desired_rows(18)).changed();});
 }
 fn graphical(&mut self,ui:&mut egui::Ui,s:&Snapshot,lang:Lang){
  if self.project.import.is_some(){ui.label("Vendor imports are read-only. Create a native project for graphical editing.");return;}
  let editable=s.state!=State::Run;let mut options=Vec::new();
  for(i,ob)in self.project.obs.iter().enumerate(){for(j,n)in ob.networks.iter().enumerate(){if n.language==lang{options.push((i,j,format!("OB{} / {}",ob.number,n.name)));}}}
  let mut sel=options.iter().position(|(i,j,_)|*i==self.ob&&*j==self.net).unwrap_or(0);
  ui.horizontal_wrapped(|ui|{
   if !options.is_empty(){egui::ComboBox::from_id_salt("graph_network").selected_text(&options[sel].2).show_ui(ui,|ui|{for(i,(_,_,n))in options.iter().enumerate(){ui.selectable_value(&mut sel,i,n);}});}
   if ui.add_enabled(editable&&!self.project.obs.is_empty(),egui::Button::new("New graphical network")).clicked(){
    self.ob=self.ob.min(self.project.obs.len()-1);
    let ob=&mut self.project.obs[self.ob];let name=(1..=10000).map(|i|format!("{lang:?}_{i}")).find(|n|!ob.networks.iter().any(|x|&x.name==n)).unwrap_or_else(||"Graph".into());
    let n=Network{name,language:lang,source:softplc_studio::editor::sample(lang).to_string()};ob.networks.push(n);self.net=ob.networks.len()-1;
    options.push((self.ob,self.net,format!("OB{} / {}",ob.number,ob.networks[self.net].name)));sel=options.len()-1;self.dirty=true;self.graph=graph_ui::Editor::default();
   }
  });
  let Some((i,j,_))=options.get(sel)else{ui.label("No networks of this language. Add one in STOP.");return;};self.ob=*i;self.net=*j;
  let scope=format!("{}:{}:{:?}",self.ob,self.net,lang);
  let n=&mut self.project.obs[self.ob].networks[self.net];let before=n.source.clone();
  self.graph.show(ui,n,&self.project.tags,&self.project.blocks,s,!self.dirty,editable,scope);
  self.dirty|=n.source!=before;
 }
 fn blocks(&mut self,ui:&mut egui::Ui,s:&Snapshot){
  if self.project.import.is_some(){ui.label("Imported blocks are read-only.");return;}
  let editable=s.state!=State::Run;
  ui.heading("Native FC / FB engineering");
  ui.label("Named blocks compile in their own typed scope. Add named call networks in LAD or FBD to bind inputs/outputs.");
  ui.horizontal(|ui|{
   for kind in [BlockKind::FC,BlockKind::FB]{if ui.add_enabled(editable&&self.project.blocks.len()<256,egui::Button::new(format!("+ {kind:?}"))).clicked(){
    let name=(1..=10000).map(|i|format!("{kind:?}_{i}")).find(|n|!self.project.blocks.iter().any(|b|b.name.eq_ignore_ascii_case(n))).unwrap_or_else(||"Block".into());
    self.project.blocks.push(block_ui::default_definition(name,kind));self.block_index=self.project.blocks.len()-1;self.dirty=true;self.block_graph=graph_ui::Editor::default();
   }}
  });
  if self.project.blocks.is_empty(){return;}self.block_index=self.block_index.min(self.project.blocks.len()-1);
  let mut delete=false;
  ui.horizontal(|ui|{
   egui::ComboBox::from_id_salt("block_select").selected_text(&self.project.blocks[self.block_index].name).show_ui(ui,|ui|{for(i,b)in self.project.blocks.iter().enumerate(){ui.selectable_value(&mut self.block_index,i,format!("{:?} {}",b.kind,b.name));}});
   if ui.add_enabled(editable,egui::Button::new("Delete selected definition")).clicked(){delete=true;}
  });
  if delete{self.project.blocks.remove(self.block_index);self.block_index=0;self.dirty=true;return;}
  let defs=self.project.blocks.clone();let b=&mut self.project.blocks[self.block_index];
  let old=b.clone();
  egui::ScrollArea::both().show(ui,|ui|{
   ui.add_enabled_ui(editable,|ui|{
    ui.horizontal_wrapped(|ui|{ui.label("Name");ui.text_edit_singleline(&mut b.name);
     egui::ComboBox::from_id_salt("kind").selected_text(format!("{:?}",b.kind)).show_ui(ui,|ui|{for k in [BlockKind::FC,BlockKind::FB]{ui.selectable_value(&mut b.kind,k,format!("{k:?}"));}});
     egui::ComboBox::from_id_salt("language").selected_text(format!("{:?}",b.language)).show_ui(ui,|ui|{for l in Lang::ALL{ui.selectable_value(&mut b.language,l,format!("{l:?}"));}});
    });
    ui.label("Renaming/deleting a block or pin may invalidate call bindings; Build reports errors. IL fields use MELSEC device names (e.g. M0, M1).");
    if ui.button("+ Field").clicked()&&b.fields.len()<128{let n=(1..=10000).map(|i|format!("Pin{i}")).find(|n|!b.fields.iter().any(|f|f.name==*n)).unwrap_or_default();b.fields.push(BlockField{name:n,section:FieldSection::Input,datatype:"BOOL".into(),initial:"FALSE".into(),retain:false});}
    let mut remove=None;
    egui::Grid::new("block_fields").striped(true).show(ui,|ui|{
     for h in ["Field","Section","Type","Initial","Retain",""]{ui.strong(h);}ui.end_row();
     for(i,f)in b.fields.iter_mut().enumerate(){ui.push_id(i,|ui|{
      ui.text_edit_singleline(&mut f.name);
      egui::ComboBox::from_id_salt("section").selected_text(format!("{:?}",f.section)).show_ui(ui,|ui|{for k in [FieldSection::Input,FieldSection::Output,FieldSection::Static,FieldSection::Temp]{if k!=FieldSection::Static||b.kind==BlockKind::FB{ui.selectable_value(&mut f.section,k,format!("{k:?}"));}}});
      ui.text_edit_singleline(&mut f.datatype);ui.text_edit_singleline(&mut f.initial);ui.add_enabled(b.kind==BlockKind::FB&&f.section!=FieldSection::Temp,egui::Checkbox::new(&mut f.retain,""));if b.kind==BlockKind::FC||f.section==FieldSection::Temp{f.retain=false;}
      if ui.small_button("Delete").clicked(){remove=Some(i);}ui.end_row();
     });}
    });if let Some(i)=remove{b.fields.remove(i);}
    if ui.button("Replace body with input/output example").clicked(){
     if let(Some(a),Some(z))=(b.fields.iter().find(|f|f.section==FieldSection::Input),b.fields.iter().find(|f|f.section==FieldSection::Output)){b.source=block_ui::sample(b.language,&a.name,&z.name);}
    }
   });
   ui.checkbox(&mut self.block_visual,"Graphical body editor");
   if self.block_visual&&matches!(b.language,Lang::LAD|Lang::FBD|Lang::SFC){
    let tags=block_ui::fields_as_tags(b);
    let mut n=Network{name:b.name.clone(),language:b.language,source:b.source.clone()};
    self.block_graph.show(ui,&mut n,&tags,&defs,s,false,editable,format!("block:{}:{:?}",self.block_index,b.language));if editable{b.source=n.source;}
   }else{ui.add_enabled_ui(editable,|ui|{ui.add(egui::TextEdit::multiline(&mut b.source).code_editor().desired_rows(15).desired_width(f32::INFINITY));});}
  });self.dirty|=*b!=old;
 }
 fn tags(&mut self,ui:&mut egui::Ui){
  ui.group(|ui|{ui.heading("Restart persistence");let mut on=self.project.retain_path.is_some();if ui.checkbox(&mut on,"Save retained values at every completed scan").changed(){self.project.retain_path=on.then(||"plc-retain".into());self.dirty=true;}if let Some(path)=&mut self.project.retain_path{ui.label("Checkpoint base path (existing parent directory; absolute path recommended)");self.dirty|=ui.text_edit_singleline(path).changed();ui.label("Synchronous disk writes count toward scan time and watchdog.");}ui.label("Additional retained symbolic tags or addresses (one per line, including imported DB members)");let mut names=self.project.retain_tags.join("\n");if ui.text_edit_multiline(&mut names).changed(){self.project.retain_tags=names.lines().map(str::trim).filter(|s|!s.is_empty()).map(str::to_owned).collect();self.dirty=true;}});
  ui.heading("PLC tag definitions");ui.label("Blank offset = symbolic storage. DB number and explicit offsets are validated at Build.");
  if ui.button("+ Tag").clicked(){let name=format!("Tag_{}",self.project.tags.len()+1);self.project.tags.push(Tag::new(&name,Region::Marker));self.dirty=true;}
  let mut delete=None;
  egui::ScrollArea::both().show(ui,|ui|{egui::Grid::new("tag_defs").striped(true).show(ui,|ui|{
   for x in ["Name","Area","DB","Offset","Bit","Type","Initial","Retain",""]{ui.strong(x);}ui.end_row();
   for (i,t) in self.project.tags.iter_mut().enumerate(){ui.push_id(i,|ui|{
    self.dirty|=ui.add(egui::TextEdit::singleline(&mut t.name).desired_width(120.0)).changed();
    egui::ComboBox::from_id_salt("region").selected_text(format!("{:?}",t.region)).show_ui(ui,|ui|{for r in [Region::Input,Region::Output,Region::Marker,Region::DB,Region::Local]{self.dirty|=ui.selectable_value(&mut t.region,r,format!("{r:?}")).changed();}});
    self.dirty|=ui.add(egui::DragValue::new(&mut t.db).range(1..=65535)).changed();
    let mut explicit=t.offset.is_some();if ui.checkbox(&mut explicit,"").changed(){t.offset=explicit.then_some(0);if !explicit{t.bit=None;}self.dirty=true;}
    if let Some(o)=&mut t.offset{self.dirty|=ui.add(egui::DragValue::new(o)).changed();}
    let mut bit=t.bit.is_some();if ui.checkbox(&mut bit,"").changed(){t.bit=bit.then_some(0);self.dirty=true;}
    if let Some(b)=&mut t.bit{self.dirty|=ui.add(egui::DragValue::new(b).range(0..=7)).changed();}
    self.dirty|=ui.add(egui::TextEdit::singleline(&mut t.datatype).desired_width(75.0)).changed();
    self.dirty|=ui.add(egui::TextEdit::singleline(&mut t.initial).desired_width(80.0)).changed();
    self.dirty|=ui.add_enabled(matches!(t.region,Region::Marker|Region::DB),egui::Checkbox::new(&mut t.retain,"")).changed();if !matches!(t.region,Region::Marker|Region::DB){t.retain=false;}
    if ui.small_button("Remove").clicked(){delete=Some(i);}ui.end_row();
   });}
  });});
  if let Some(i)=delete{self.project.tags.remove(i);self.dirty=true;}
 }
 fn import(&mut self,ui:&mut egui::Ui){
  ui.heading("Vendor project import");ui.label("Exported XML / ZIP / instruction CSV only. Imported logic is read-only; compile a selected supported block.");
  let mut active=self.project.import.is_some();
  if ui.checkbox(&mut active,"Use imported project").changed(){self.project.import=if active{Some(Import{kind:ImportKind::TiaXml,path:String::new(),selected:String::new(),instance_db:String::new(),hex_xy:false,timer_base_ms:100,tia_schedule:vec![],gx_series:Default::default(),gx_ranges:None})}else{None};self.changed();}
  let Some(i)=&mut self.project.import else{return;};
  let mut change=false;
  egui::ComboBox::from_id_salt("import_kind").selected_text(format!("{:?}",i.kind)).show_ui(ui,|ui|{for k in [ImportKind::TiaXml,ImportKind::TiaZip,ImportKind::GxXml,ImportKind::GxCsv,ImportKind::GxZip]{change|=ui.selectable_value(&mut i.kind,k,format!("{k:?}")).changed();}});
  ui.horizontal(|ui|{ui.label("Export path");change|=ui.add(egui::TextEdit::singleline(&mut i.path).desired_width(400.0)).changed();});
  change|=ui.checkbox(&mut i.hex_xy,"GX hexadecimal X/Y").changed();ui.horizontal(|ui|{ui.label("GX timer base ms");change|=ui.add(egui::DragValue::new(&mut i.timer_base_ms).range(1..=60000)).changed();});
  if matches!(i.kind,ImportKind::GxXml|ImportKind::GxCsv|ImportKind::GxZip){
   use softplc_core::gx::{Series,DeviceRanges};
   egui::ComboBox::from_id_salt("gx_series").selected_text(format!("{:?}",i.gx_series)).show_ui(ui,|ui|{for k in [Series::Legacy,Series::Q,Series::IqR]{change|=ui.selectable_value(&mut i.gx_series,k,format!("{k:?}")).changed();}});
   ui.label("Q/iQ-R use hexadecimal X/Y; confirm configured device limits against the target CPU.");
   if i.gx_series!=Series::Legacy{
    let mut custom=i.gx_ranges.is_some();if ui.checkbox(&mut custom,"Custom device limits").changed(){i.gx_ranges=if custom{Some(softplc_core::gx::Config::new(softplc_core::gx::XyRadix::Hexadecimal).with_series(i.gx_series).limits())}else{None};change=true;}
    if let Some(DeviceRanges{x_max,y_max,m_max,d_max})=&mut i.gx_ranges{ui.horizontal_wrapped(|ui|{for(n,v)in [("X max (decimal)",x_max),("Y max (decimal)",y_max),("M max",m_max),("D max",d_max)]{ui.label(n);change|=ui.add(egui::DragValue::new(v)).changed();}});}
   }else{i.gx_ranges=None;}
  }
  if change{self.dirty=true;self.imported=None;}
  if ui.button("Inspect export").clicked(){match i.inspect(){Ok(x)=>{if !x.executable.contains(&i.selected){i.selected=x.executable.first().cloned().unwrap_or_default();}self.notice=format!("Imported {} blocks / {} tags or devices",x.blocks.len(),x.tags);self.imported=Some(x);self.dirty=true;},Err(e)=>{self.imported=None;self.notice=e;}}}
  if let Some(x)=&self.imported{egui::ComboBox::from_id_salt("import_block").selected_text(&i.selected).show_ui(ui,|ui|{for b in &x.executable{self.dirty|=ui.selectable_value(&mut i.selected,b.clone(),b).changed();}});}
  ui.horizontal(|ui|{ui.label("Selected block");self.dirty|=ui.text_edit_singleline(&mut i.selected).changed();});
  ui.horizontal(|ui|{ui.label("Instance DB (TIA FB only)");self.dirty|=ui.text_edit_singleline(&mut i.instance_db).changed();});
  if matches!(i.kind,ImportKind::TiaXml|ImportKind::TiaZip){
   ui.separator();ui.heading("Imported OB schedule");ui.label("Empty schedule uses selected block. Otherwise assign explicit startup/main/cyclic timing; no inferred hardware events.");
   if ui.button("+ Scheduled OB").clicked()&&i.tia_schedule.len()<64{i.tia_schedule.push(ImportedOb{number:1,kind:ObKind::Main,period_ms:10,priority:1,watchdog_ms:100});self.dirty=true;}
   let mut del=None;
   for(j,o)in i.tia_schedule.iter_mut().enumerate(){ui.push_id(("schedule",j),|ui|{ui.horizontal_wrapped(|ui|{
    ui.label("OB");self.dirty|=ui.add(egui::DragValue::new(&mut o.number).range(1..=65535)).changed();
    egui::ComboBox::from_id_salt("kind").selected_text(format!("{:?}",o.kind)).show_ui(ui,|ui|{for k in [ObKind::Startup,ObKind::Main,ObKind::Cyclic]{self.dirty|=ui.selectable_value(&mut o.kind,k,format!("{k:?}")).changed();}});
    ui.label("Period ms");self.dirty|=ui.add(egui::DragValue::new(&mut o.period_ms).range(1..=60000)).changed();
    ui.label("Priority");self.dirty|=ui.add(egui::DragValue::new(&mut o.priority).range(0..=99)).changed();
    ui.label("Watchdog ms");self.dirty|=ui.add(egui::DragValue::new(&mut o.watchdog_ms).range(1..=60000)).changed();if ui.small_button("Remove").clicked(){del=Some(j);}
   });});}if let Some(j)=del{i.tia_schedule.remove(j);self.dirty=true;}
  }
 }
 fn communication(&mut self,ui:&mut egui::Ui,s:&Snapshot){
  ui.heading("Native communication");
  ui.label("Use the same version-1 I/O JSON as the headless runtime and DLL. Build opens workers in STOP; RUN is a separate command.");
  ui.add_enabled_ui(s.state!=State::Run,|ui|{
   if ui.checkbox(&mut self.io_enabled,"Use connected I/O for next Build").changed(){self.dirty=true;self.allow_external=false;}
   ui.add_enabled_ui(self.io_enabled,|ui|{
    ui.horizontal_wrapped(|ui|{ui.label("I/O configuration path");if ui.add(egui::TextEdit::singleline(&mut self.io_path).desired_width(380.0)).changed(){self.dirty=true;self.allow_external=false;}});
    if ui.checkbox(&mut self.allow_external,"Explicitly permit non-loopback endpoints / physical serial ports").changed(){self.dirty=true;}
    ui.colored_label(Color32::LIGHT_RED,"External I/O can command equipment on RUN. Use independent safety interlocks and a remote watchdog. No safety PLC certification.");
   });
   if ui.add_enabled(s.connected,egui::Button::new("Disconnect workers")).clicked(){self.command(Command::Disconnect);self.dirty=true;self.allow_external=false;self.io_enabled=false;}
  });
  ui.separator();
  ui.label("TCP / UDP / gRPC / Modbus TCP / Modbus RTU — client and server. TLS options and register/tag mappings are in the configuration file.");
  ui.label("External permission is session-only, not stored in project JSON. Editing the path or opening a project clears it.");
  ui.separator();ui.heading("Loaded connections");
  if s.connections.is_empty(){ui.label("No connected workers loaded.");}
  egui::ScrollArea::vertical().show(ui,|ui|{
   for c in &s.connections{ui.group(|ui|{
    ui.strong(&c.endpoint.name);
    ui.label(format!("{:?} / {:?} — {}",c.endpoint.protocol,c.endpoint.role,c.endpoint.address.map(|a|a.to_string()).unwrap_or_else(||"Serial".into())));
    ui.label(format!("Input mailbox: {:?} | age: {} ms | epoch: {} | local CPU not faulted: {}",c.health.state,c.health.age_ms.map(|n|n.to_string()).unwrap_or_else(||"—".into()),c.health.epoch,c.health.local_cpu_ready));
   });}
  });
  ui.label("Mailbox freshness is not proof of peer connectivity, device readiness or safe output state.");
 }
 fn watch(&mut self,ui:&mut egui::Ui,s:&Snapshot){
  ui.heading("Watch table");ui.horizontal(|ui|{ui.label("Filter");ui.text_edit_singleline(&mut self.filter);ui.label(format!("{} tags",s.tags.len()));});
  if s.connected{ui.label("Connected input tags are read-only. Values are supplied by configured I/O workers.");}
  ui.add_enabled_ui(!s.connected,|ui|{ui.horizontal(|ui|{ui.label("Simulated input");egui::ComboBox::from_id_salt("input_tag").selected_text(&self.input_name).show_ui(ui,|ui|{for t in s.tags.iter().filter(|t|t.input){ui.selectable_value(&mut self.input_name,t.name.clone(),&t.name);}});
   ui.text_edit_singleline(&mut self.input_value);if ui.add_enabled(s.loaded&&!self.dirty&&!self.input_name.is_empty(),egui::Button::new("Apply")).clicked(){self.command(Command::Input(self.input_name.clone(),self.input_value.clone()));}
  });});
  let filter=self.filter.to_lowercase();let rows:Vec<_>=s.tags.iter().filter(|t|t.name.to_lowercase().contains(&filter)).collect();
  egui::ScrollArea::vertical().show_rows(ui,24.0,rows.len(),|ui,range|{for r in range{let t=rows[r];ui.horizontal(|ui|{ui.add_sized([220.0,22.0],egui::Label::new(&t.name));ui.label(format!("{:?}",t.value));if t.input{ui.label(if s.connected{"INPUT"}else{"SIM INPUT"});}});}});
 }
}
impl eframe::App for Studio{
 fn update(&mut self,ctx:&egui::Context,_:&mut eframe::Frame){
  let s=self.worker.snapshot();ctx.request_repaint_after(Duration::from_millis(100));
  egui::TopBottomPanel::top("toolbar").show(ctx,|ui|self.toolbar(ui,&s));
  egui::SidePanel::left("explorer").resizable(true).default_width(235.0).show(ctx,|ui|self.explorer(ui,s.state==State::Run));
  egui::TopBottomPanel::bottom("status").show(ctx,|ui|{ui.horizontal_wrapped(|ui|{ui.label(&s.message);if !self.notice.is_empty(){ui.separator();ui.label(&self.notice);}ui.separator();ui.label(format!("Scans {} | last {} us",s.cycles,s.scan_us));});});
  egui::CentralPanel::default().show(ctx,|ui|{
   ui.horizontal_wrapped(|ui|{for(t,n)in [(Tab::Program,"Program"),(Tab::Tags,"Tags"),(Tab::Import,"Import"),(Tab::Watch,"Watch"),(Tab::Diagnostics,"Diagnostics"),(Tab::Communication,"Communication"),(Tab::Lad,"LAD"),(Tab::Fbd,"FBD"),(Tab::Sfc,"SFC"),(Tab::Blocks,"FC / FB")]{ui.selectable_value(&mut self.tab,t,n);}});ui.separator();
   match self.tab{Tab::Program=>{ui.add_enabled_ui(s.state!=State::Run,|ui|self.program(ui));},Tab::Tags=>{ui.add_enabled_ui(s.state!=State::Run,|ui|self.tags(ui));},Tab::Import=>{ui.add_enabled_ui(s.state!=State::Run,|ui|self.import(ui));},Tab::Watch=>self.watch(ui,&s),Tab::Communication=>self.communication(ui,&s),Tab::Lad=>self.graphical(ui,&s,Lang::LAD),Tab::Fbd=>self.graphical(ui,&s,Lang::FBD),Tab::Sfc=>self.graphical(ui,&s,Lang::SFC),Tab::Blocks=>self.blocks(ui,&s),Tab::Diagnostics=>{ui.heading("CPU diagnostics");ui.label(format!("State: {:?} | cycles: {}",s.state,s.cycles));ui.label(format!("Scan us — last {} | min {} | mean {} | max {}",s.scan_us,s.min_us.map(|x|x.to_string()).unwrap_or_else(||"—".into()),s.mean_us,s.max_us));
    ui.label(format!("Wake lateness us — last {} | min {} | mean {} | max {}",s.jitter_us,s.min_jitter_us.map(|x|x.to_string()).unwrap_or_else(||"—".into()),s.mean_jitter_us,s.max_jitter_us));
    ui.label(format!("Wake samples {} | execution overruns {} | missed releases {} | coalescing events {}",s.wake_samples,s.overruns,s.missed_releases,s.resyncs));
    ui.separator();ui.heading("Scan thread scheduling");
    ui.label(format!("Configured: {:?} | applied: {}",s.scheduling,s.scheduling_active));
    ui.add_enabled_ui(s.state!=State::Run,|ui|{
     egui::ComboBox::from_id_salt("affinity_core").selected_text(self.core.map(|n|format!("CPU {n}")).unwrap_or_else(||"OS managed".into())).show_ui(ui,|ui|{
      ui.selectable_value(&mut self.core,None,"OS managed");for &n in &s.available_cores{ui.selectable_value(&mut self.core,Some(n),format!("CPU {n}"));}
     });
     ui.checkbox(&mut self.realtime,"Opt in to OS real-time priority");
     #[cfg(target_os="linux")]ui.horizontal(|ui|{ui.label("FIFO priority");ui.add(egui::DragValue::new(&mut self.fifo_priority).range(1..=99));});
     #[cfg(windows)]ui.colored_label(Color32::LIGHT_RED,"Windows REALTIME_PRIORITY_CLASS affects the whole Studio process. Can starve other applications.");
     #[cfg(target_os="linux")]ui.colored_label(Color32::LIGHT_RED,"SCHED_FIFO can starve ordinary tasks. Use a dedicated non-system CPU and low priority.");
     ui.label("Requires OS permission. Failed requests prevent RUN; default scheduling is unchanged.");
     if ui.button("Apply for next RUN").clicked(){self.command(Command::Configure(softplc_platform::Config{core:self.core,realtime:self.realtime,fifo_priority:self.fifo_priority}));}
    });if let Some(f)=&s.fault{ui.colored_label(Color32::LIGHT_RED,f);}ui.separator();ui.label(if s.connected{"Communication: configured native workers; see Communication tab for mailbox status."}else{"Communication: disconnected — offline simulation."});}}
  });
  if self.smoke{self.frames+=1;match self.frames{1|2|3=>{let l=[Lang::LAD,Lang::FBD,Lang::SFC][(self.frames-1)as usize];self.project.obs[0].networks[0].language=l;self.project.obs[0].networks[0].source=softplc_studio::editor::sample(l).to_string();self.tab=[Tab::Lad,Tab::Fbd,Tab::Sfc][(self.frames-1)as usize];},4=>{self.project.blocks.push(block_ui::default_definition("ExampleFB".into(),BlockKind::FB));self.tab=Tab::Blocks;},5=>ctx.send_viewport_cmd(egui::ViewportCommand::Close),_=>{}}ctx.request_repaint();}
 }
}
fn example(l:Lang)->&'static str{match l{
 Lang::ST=>"Motor := Start AND NOT Stop;",
 Lang::STL=>"A Start\nAN Stop\n= Motor",
 Lang::IL=>"LD X0\nANI X1\nOUT Y0\nEND",
 Lang::LAD=>r#"[{"branches":[[{"tag":"Start"},{"tag":"Stop","nc":true}]],"coils":[{"tag":"Motor"}]}]"#,
 Lang::FBD=>r#"[{"nodes":[{"id":"a","kind":"READ","tag":"Start"},{"id":"b","kind":"WRITE","tag":"Motor"}],"wires":[{"from":{"node":"a","pin":"OUT"},"to":{"node":"b","pin":"IN"}}]}]"#,
 Lang::SFC=>r#"{"steps":[{"name":"Idle","initial":true,"actions":[]},{"name":"Run","initial":false,"actions":[{"action":0,"qualifier":"N"}]}],"transitions":[{"from":[0],"to":[1],"guard":{"kind":"Bool","tag":"Start","negated":false}},{"from":[1],"to":[0],"guard":{"kind":"Bool","tag":"Stop","negated":false}}],"actions":[{"name":"Motor","status":"Motor"}]}"#
}}
fn preview(ui:&mut egui::Ui,n:&Network){
 let Ok(v)=serde_json::from_str::<serde_json::Value>(&n.source)else{return;};
 ui.collapsing("Network preview",|ui|{
  match n.language{
   Lang::LAD=>{if let Some(nets)=v.as_array(){for net in nets.iter().take(32){if let Some(branches)=net["branches"].as_array(){for b in branches.iter().take(32){ui.horizontal_wrapped(|ui|{ui.monospace("|");if let Some(parts)=b.as_array(){for p in parts.iter().take(32){ui.monospace(format!("—[{}{}]—",if p["nc"].as_bool()==Some(true){"/"}else{""},p["tag"].as_str().or_else(||p["kind"].as_str()).unwrap_or("group")));}}if let Some(coils)=net["coils"].as_array(){for c in coils.iter().take(16){ui.monospace(format!("({})",c["tag"].as_str().unwrap_or("?")));}}ui.monospace("|");});}}}}},
   Lang::FBD=>{if let Some(nets)=v.as_array(){for net in nets.iter().take(16){ui.horizontal_wrapped(|ui|{if let Some(nodes)=net["nodes"].as_array(){for p in nodes.iter().take(40){ui.group(|ui|{ui.strong(p["kind"].as_str().unwrap_or("?"));ui.monospace(p["id"].as_str().unwrap_or("?"));});}}});if let Some(wires)=net["wires"].as_array(){for w in wires.iter().take(64){ui.monospace(format!("{}.{} → {}.{}",w["from"]["node"].as_str().unwrap_or("?"),w["from"]["pin"].as_str().unwrap_or("?"),w["to"]["node"].as_str().unwrap_or("?"),w["to"]["pin"].as_str().unwrap_or("?")));}}}}},
   Lang::SFC=>{if let Some(steps)=v["steps"].as_array(){ui.horizontal_wrapped(|ui|{for s in steps.iter().take(32){ui.group(|ui|{ui.label(s["name"].as_str().unwrap_or("?"));if s["initial"].as_bool()==Some(true){ui.strong("Initial");}});}});}if let Some(t)=v["transitions"].as_array(){for x in t.iter().take(64){ui.monospace(format!("{} → {}  {}",x["from"],x["to"],x["guard"]["kind"]));}}},
   _=>{}
  }
 });
}
fn main()->eframe::Result<()>{
 let smoke=std::env::args().any(|a|a=="--smoke");
 let options=eframe::NativeOptions{viewport:egui::ViewportBuilder::default().with_inner_size([1250.0,800.0]).with_min_inner_size([850.0,550.0]),renderer:eframe::Renderer::Glow,..Default::default()};
 eframe::run_native("SOFT PLC Engineering Studio",options,Box::new(move|cc|{cc.egui_ctx.set_visuals(egui::Visuals::dark());Ok(Box::new(Studio::new(smoke)))}))
}
