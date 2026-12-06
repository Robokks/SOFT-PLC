use serde::{Serialize,Deserialize};
use softplc_core::{memory::{Memory,Area,Address,Value,Result},mixed::{Body,Call,Language,MixedProgram},runtime::{Runtime,VirtualIo,State},scheduler::{Scheduler,Task,Config,Kind},tia::{TiaProject,TiaType},gx::{self,GxProject},sfc};
use std::{fs,io::Read,path::Path,time::Duration,collections::HashSet};
pub mod blocks;
pub use blocks::{BlockDefinition,BlockKind,BlockField,FieldSection,NamedCall};
pub const MAX_FILE:usize=16*1024*1024;
pub type Cpu=Runtime<Scheduler,VirtualIo>;
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub enum Lang{ST,LAD,STL,IL,FBD,SFC}
impl Lang{pub const ALL:[Self;6]=[Self::ST,Self::LAD,Self::STL,Self::IL,Self::FBD,Self::SFC];}
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub enum Region{Input,Output,Marker,DB,Local}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tag{pub name:String,pub region:Region,pub db:u32,pub offset:Option<u32>,pub bit:Option<u8>,pub datatype:String,pub initial:String,#[serde(default)]pub retain:bool}
impl Tag{
 pub fn new(name:&str,region:Region)->Self{Self{name:name.into(),region,db:1,offset:None,bit:None,datatype:"BOOL".into(),initial:"FALSE".into(),retain:false}}
 fn declare(&self,m:&mut Memory)->Result<()>{
  let area=match self.region{Region::Input=>Area::Input,Region::Output=>Area::Output,Region::Marker=>Area::Marker,Region::DB if self.db>0=>Area::Db(self.db),Region::Local=>Area::Local,_=>return Err("invalid DB number".into())};
  if self.offset.is_none()&&self.bit.is_some(){return Err("bit requires byte offset".into());}
  let address=self.offset.map(|offset|Address{area,offset,bit:self.bit});
  let v=TiaType::parse(&self.datatype).initial(Some(&self.initial))?;
  let id=m.declare(&self.name,area,address,v)?;m.set_retain(id,self.retain)?;Ok(())
 }
}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Network{pub name:String,pub language:Lang,pub source:String}
impl Network{pub fn new()->Self{Self{name:"Network".into(),language:Lang::ST,source:"Motor := Start AND NOT Stop;".into()}}}
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub enum ObKind{Main,Startup,Cyclic}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ob{pub number:u32,pub kind:ObKind,pub period_ms:u64,pub priority:u8,pub watchdog_ms:u64,pub networks:Vec<Network>}
impl Ob{pub fn main()->Self{Self{number:1,kind:ObKind::Main,period_ms:10,priority:1,watchdog_ms:100,networks:vec![Network::new()]}}}
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub enum ImportKind{TiaXml,TiaZip,GxXml,GxCsv,GxZip}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Import{pub kind:ImportKind,pub path:String,pub selected:String,pub instance_db:String,pub hex_xy:bool,pub timer_base_ms:u32,
 #[serde(default)]pub tia_schedule:Vec<ImportedOb>,
 #[serde(default)]pub gx_series:gx::Series,
 #[serde(default)]pub gx_ranges:Option<gx::DeviceRanges>,
}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportedOb{pub number:u32,pub kind:ObKind,pub period_ms:u64,pub priority:u8,pub watchdog_ms:u64}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project{pub version:u32,pub name:String,pub tags:Vec<Tag>,pub obs:Vec<Ob>,pub import:Option<Import>,#[serde(default)]pub blocks:Vec<BlockDefinition>,#[serde(default)]pub retain_path:Option<String>,#[serde(default)]pub retain_tags:Vec<String>}
impl Default for Project{fn default()->Self{Self{version:1,name:"Motor interlock".into(),tags:vec![Tag::new("Start",Region::Input),Tag::new("Stop",Region::Input),Tag::new("Motor",Region::Output)],obs:vec![Ob::main()],import:None,blocks:vec![],retain_path:None,retain_tags:vec![]}}}
pub fn read_limited(path:&Path)->Result<Vec<u8>>{let f=fs::File::open(path).map_err(|e|e.to_string())?;let mut b=Vec::new();f.take(MAX_FILE as u64+1).read_to_end(&mut b).map_err(|e|e.to_string())?;if b.len()>MAX_FILE{return Err("file size limit".into());}Ok(b)}
impl Project{
 pub fn load(path:&Path)->Result<Self>{let p:Self=serde_json::from_slice(&read_limited(path)?).map_err(|e|e.to_string())?;p.validate()?;Ok(p)}
 pub fn save(&self,path:&Path)->Result<()>{self.validate()?;let data=serde_json::to_vec_pretty(self).map_err(|e|e.to_string())?;if data.len()>MAX_FILE{return Err("project too large".into());}
  // Create-new avoids accidental overwrite; explicit overwrite is a separate UI operation.
  use std::io::Write;let mut f=fs::OpenOptions::new().write(true).create_new(true).open(path).map_err(|e|format!("save requires a new filename: {e}"))?;
  f.write_all(&data).and_then(|_|f.sync_all()).map_err(|e|e.to_string())
 }
 fn validate(&self)->Result<()>{
  if self.version!=1||self.name.trim().is_empty()||self.name.len()>128||self.tags.len()>10000||self.obs.len()>64{return Err("invalid project version or limits".into());}
  let mut total=0usize;for o in &self.obs{if o.networks.len()>128{return Err("network limit".into());}for n in &o.networks{total=total.checked_add(n.source.len()).ok_or("source limit")?;if n.name.is_empty()||n.name.len()>128||n.source.len()>1_000_000||total>4_000_000{return Err("network source limit".into());}}}
  blocks::validate(&self.blocks)?;
  if self.retain_path.as_ref().is_some_and(|p|p.trim().is_empty()||p.len()>4096)||self.retain_tags.len()>10000{return Err("invalid retention configuration".into());}
  if self.import.is_some()&&!self.blocks.is_empty(){return Err("native blocks cannot be mixed with vendor import".into());}
  Ok(())
 }
 pub fn compile(&self)->Result<Cpu>{
  let (m,s,period,watchdog)=self.compile_parts()?;self.attach_retention(Runtime::new(m,s,VirtualIo,period,watchdog)?)
 }
 /// Shared by offline and connected runtime targets. Path is explicit and
 /// relative to process working directory; use an absolute path in service deployments.
 pub fn attach_retention<P:softplc_core::runtime::Program,I:softplc_core::runtime::Io>(&self,cpu:Runtime<P,I>)->Result<Runtime<P,I>>{
  let Some(path)=&self.retain_path else{return Ok(cpu);};
  let mut identity=self.clone();identity.retain_path=None;
  let mut data=serde_json::to_vec(&identity).map_err(|e|e.to_string())?;
  if let Some(i)=&self.import{data.extend_from_slice(&softplc_core::retain::digest_file(Path::new(&i.path))?);}
  cpu.with_retention(Path::new(path),softplc_core::retain::digest(&data))
 }
 fn mark_named_retention(&self,m:&mut Memory)->Result<()>{
  let mut seen=HashSet::new();for name in &self.retain_tags{let id=m.resolve_tag(name).ok_or_else(||format!("unknown retained tag {name}"))?;if !seen.insert(id){return Err("duplicate retained tag selection".into());}m.set_retain(id,true)?;}Ok(())
 }
 /// Compile once, independently of the selected I/O adapter.
 pub fn compile_parts(&self)->Result<(Memory,Scheduler,Duration,Duration)>{
  self.validate()?;
  if let Some(i)=&self.import{let(mut m,s,t,w)=i.compile_parts()?;self.mark_named_retention(&mut m)?;return Ok((m,s,t,w));}
  let mut m=Memory::default();for t in &self.tags{t.declare(&mut m).map_err(|e|format!("{}: {e}",t.name))?;}
  let scope=m.clone();let mut linker=blocks::Linker::new(&self.blocks,&mut m)?;
  let mut tasks=Vec::new();let mut tick=60_000;let mut watchdog=1;
  for ob in &self.obs{
   let mut calls=Vec::new();for (index,n) in ob.networks.iter().enumerate(){calls.push(linker.network(n,&scope,&format!("OB{}.N{}",ob.number,index),0).map_err(|e|format!("OB{} / {}: {e}",ob.number,n.name))?);}
   let kind=match ob.kind{ObKind::Main=>Kind::Main,ObKind::Startup=>Kind::Startup,ObKind::Cyclic=>Kind::Cyclic};
   if kind!=Kind::Startup{tick=tick.min(ob.period_ms);}watchdog=watchdog.max(ob.watchdog_ms);
   tasks.push(Task::mixed(Config{ob:ob.number,kind,period:ms(ob.period_ms),priority:ob.priority,watchdog:ms(ob.watchdog_ms)},MixedProgram::new(calls)?));
  }
  drop(linker);self.mark_named_retention(&mut m)?;Ok((m,Scheduler::new(tasks)?,ms(tick),ms(watchdog)))
 }
}
fn ms(n:u64)->Duration{Duration::from_millis(n)}
pub fn compile_body(lang:Lang,source:&str,m:&Memory)->Result<Body>{
 let l=match lang{Lang::ST=>Language::St,Lang::LAD=>Language::Lad,Lang::STL=>Language::Stl,Lang::IL=>Language::Il,Lang::FBD=>Language::Fbd,Lang::SFC=>return Ok(Body::Sequential(chart(source,m,0)?))};
 Body::compile(l,source,m,100000)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChartFile{steps:Vec<StepFile>,transitions:Vec<TransitionFile>,actions:Vec<ActionFile>}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StepFile{name:String,initial:bool,actions:Vec<BindingFile>}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BindingFile{action:usize,qualifier:String,#[serde(default)]duration_ms:Option<u64>}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TransitionFile{from:Vec<usize>,to:Vec<usize>,guard:GuardFile}
#[derive(Deserialize)]
#[serde(tag="kind",deny_unknown_fields)]
enum GuardFile{Always,Bool{tag:String,negated:bool},Ton{preset_ms:u64,enable:Option<String>}}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ActionFile{name:String,status:Option<String>,body:Option<Network>}
fn tag(m:&Memory,n:&str)->Result<usize>{m.resolve_tag(n).ok_or_else(||format!("unknown tag {n}"))}
fn chart(source:&str,m:&Memory,depth:usize)->Result<sfc::Chart>{
 if depth>=8||source.len()>1_000_000{return Err("SFC nesting/source limit".into());}
 let x:ChartFile=serde_json::from_str(source).map_err(|e|e.to_string())?;
 let steps=x.steps.into_iter().map(|s|{let actions=s.actions.into_iter().map(|a|{use sfc::Qualifier as Q;
 let d=||a.duration_ms.map(ms).ok_or("qualifier requires duration".to_string());
 let qualifier=match a.qualifier.as_str(){"N"=>Q::N,"S"=>Q::S,"R"=>Q::R,"P"=>Q::P,"L"=>Q::L(d()?),"D"=>Q::D(d()?),"SD"=>Q::SD(d()?),"DS"=>Q::DS(d()?),"SL"=>Q::SL(d()?),_=>return Err("unknown qualifier".into())};
 Ok(sfc::Binding{action:a.action,qualifier})}).collect::<Result<Vec<_>>>()?;Ok(sfc::Step{name:s.name,initial:s.initial,actions})}).collect::<Result<Vec<_>>>()?;
 let transitions=x.transitions.into_iter().map(|t|{let guard=match t.guard{GuardFile::Always=>sfc::Guard::Always,GuardFile::Bool{tag:n,negated}=>sfc::Guard::Bool{tag:tag(m,&n)?,negated},GuardFile::Ton{preset_ms,enable}=>sfc::Guard::Ton{preset:ms(preset_ms),enable:enable.as_deref().map(|n|tag(m,n)).transpose()?}};Ok(sfc::Transition{from:t.from,to:t.to,guard})}).collect::<Result<Vec<_>>>()?;
 let actions=x.actions.into_iter().map(|a|{let body=match a.body{None=>sfc::Body::None,Some(n) if n.language==Lang::SFC=>sfc::Body::Nested(Box::new(chart(&n.source,m,depth+1)?)),Some(n)=>match compile_body(n.language,&n.source,m)?{Body::Compiled{vm,..}=>sfc::Body::Compiled(vm),_=>return Err("invalid SFC body".into())}};Ok(sfc::Action{name:a.name,status:a.status.as_deref().map(|n|tag(m,n)).transpose()?,body})}).collect::<Result<Vec<_>>>()?;
 sfc::Chart::new(steps,transitions,actions,m)
}
pub struct Imported{pub blocks:Vec<String>,pub executable:Vec<String>,pub tags:usize}
impl Import{
 fn tia(&self)->Result<TiaProject>{match self.kind{ImportKind::TiaZip=>{let f=fs::File::open(&self.path).map_err(|e|e.to_string())?;TiaProject::from_zip(f)},_=>TiaProject::from_files(&[Path::new(&self.path)])}}
 fn gx(&self)->Result<GxProject>{let mut c=gx::Config::new(if self.hex_xy{gx::XyRadix::Hexadecimal}else{gx::XyRadix::Octal});c=c.with_series(self.gx_series);if let Some(r)=self.gx_ranges{c=c.with_ranges(r);}c.timers.timer_base_ms=self.timer_base_ms;
 if self.kind==ImportKind::GxZip{return GxProject::from_export_zip(fs::File::open(&self.path).map_err(|e|e.to_string())?,c);}
 let b=read_limited(Path::new(&self.path))?;match self.kind{ImportKind::GxXml=>GxProject::from_xml_bytes(&b,c),_=>GxProject::from_csv("MAIN",&b,c)}}
 pub fn inspect(&self)->Result<Imported>{
  match self.kind{ImportKind::TiaXml|ImportKind::TiaZip=>{let p=self.tia()?;let full=|b:&softplc_core::tia::Block|if b.namespace.is_empty(){b.name.clone()}else{format!("{}.{}",b.namespace,b.name)};
   Ok(Imported{blocks:p.blocks.iter().map(|b|format!("{:?} {} ({})",b.kind,full(b),b.number)).chain(p.udts.iter().map(|u|format!("UDT {}{}",if u.namespace.is_empty(){String::new()}else{format!("{}.",u.namespace)},u.name))).collect(),executable:p.blocks.iter().filter(|b|matches!(b.kind,softplc_core::tia::BlockKind::Ob|softplc_core::tia::BlockKind::Fc|softplc_core::tia::BlockKind::Fb)).map(full).collect(),tags:p.tags.len()})},
   _=>{let p=self.gx()?;Ok(Imported{blocks:p.programs.iter().map(|b|format!("{:?} {}",b.kind,b.name)).collect(),executable:p.programs.iter().map(|b|b.name.clone()).collect(),tags:p.devices.len()})}
  }
 }
 fn compile_parts(&self)->Result<(Memory,Scheduler,Duration,Duration)>{
  if !self.tia_schedule.is_empty(){
   if !matches!(self.kind,ImportKind::TiaXml|ImportKind::TiaZip)||!self.instance_db.is_empty(){return Err("OB schedule requires TIA project without selected instance DB".into());}
   let configs:Vec<_>=self.tia_schedule.iter().map(|o|Config{ob:o.number,kind:match o.kind{ObKind::Main=>Kind::Main,ObKind::Startup=>Kind::Startup,ObKind::Cyclic=>Kind::Cyclic},period:ms(o.period_ms),priority:o.priority,watchdog:ms(o.watchdog_ms)}).collect();
   let tick=configs.iter().filter(|c|c.kind!=Kind::Startup).map(|c|c.period).min().ok_or("no scan OB")?;
   let watchdog=configs.iter().map(|c|c.watchdog).max().ok_or("empty schedule")?;
   let (m,s)=self.tia()?.compile_schedule(&configs,100000)?;return Ok((m,s,tick,watchdog));
  }
  let (m,program)=match self.kind{ImportKind::TiaXml|ImportKind::TiaZip=>{let p=self.tia()?;let mut m=p.load_memory()?;let program=p.compile_block(&self.selected,if self.instance_db.is_empty(){None}else{Some(self.instance_db.as_str())},&mut m,100000)?;(m,program)},
   _=>{let p=self.gx()?;let m=p.load_memory()?;let program=p.compile_program(&self.selected,&m,100000)?;(m,program)}};
  let s=Scheduler::new(vec![Task::mixed(Config{ob:1,kind:Kind::Main,period:ms(10),priority:1,watchdog:ms(100)},program)])?;
  Ok((m,s,ms(10),ms(100)))
 }
}
pub fn parse_input(v:&Value,text:&str)->Result<Value>{
 let ty=match v{Value::Bool(_)=>TiaType::Bool,Value::Byte(_)=>TiaType::Byte,Value::SInt(_)=>TiaType::SInt,Value::Int(_)=>TiaType::Int,Value::DInt(_)=>TiaType::DInt,Value::LInt(_)=>TiaType::LInt,Value::ULInt(_)=>TiaType::ULInt,Value::Real(_)=>TiaType::Real,Value::LReal(_)=>TiaType::LReal,Value::Time(_)=>TiaType::Time,Value::String(_)=>TiaType::String(254)};
 ty.initial(Some(text))
}
pub fn tick_period(c:&Cpu)->Duration{c.program().tasks().iter().filter(|t|t.config().kind!=Kind::Startup).map(|t|t.config().period).min().unwrap_or(ms(10))}
