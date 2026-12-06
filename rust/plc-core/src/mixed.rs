//! Ordered, statically linked mixed-language calls within a single OB.
//! The languages use the same typed VM; SFC retains its chart state. Call
//! boundaries copy explicit scalar parameters and preserve instance DB state.
use crate::{memory::{Memory,Area,Result,TagId,Value},runtime::Program,vm::Vm,sfc::Chart};
use std::{collections::HashSet,time::Duration};
const MAX_CALLS:usize=4096;
const MAX_DEPTH:usize=16;
const MAX_PORTS:usize=4096;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Language{St,Lad,Stl,Il,Fbd}
pub enum Body{Compiled{language:Language,vm:Vm},Sequential(Chart),Calls(Vec<Call>)}
impl Body{
 pub fn compile(language:Language,source:&str,m:&Memory,budget:usize)->Result<Self>{
  let vm=match language{
   Language::St=>crate::st::compile(source,m,budget)?,
   Language::Lad=>crate::lad::compile_json(source,m,budget)?,
   Language::Stl=>crate::stl::compile(source,m,budget)?,
   Language::Il=>crate::mitsubishi_il::compile(source,m,budget)?,
   Language::Fbd=>crate::fbd::compile_json(source,m,budget)?,
  };Ok(Self::Compiled{language,vm})
 }
 fn execute(&mut self,m:&mut Memory,elapsed:Duration,check:&mut dyn FnMut(&mut Memory)->Result<()>)->Result<()>{
  match self{
   Self::Compiled{vm,..}=>vm.scan_checkpoint(m,elapsed,&mut *check),
   Self::Sequential(chart)=>chart.scan_checkpoint(m,elapsed,check),
   Self::Calls(calls)=>{for c in calls{c.execute(m,elapsed,check)?;}Ok(())}
  }
 }
 fn reset(&mut self)->Result<()>{match self{
  Self::Compiled{vm,..}=>vm.reset(),Self::Sequential(c)=>c.reset(),
  Self::Calls(calls)=>{for c in calls{c.reset()?;}Ok(())}
 }}
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Kind{Network,Fc,Fb{db:u32}}
#[derive(Clone,Copy,Debug)]
pub struct Transfer{pub from:TagId,pub to:TagId}
#[derive(Default)]
pub struct Ports{pub inputs:Vec<Transfer>,pub outputs:Vec<Transfer>}
struct Copies{pairs:Vec<Transfer>,buffer:Vec<(TagId,Value)>}
impl Copies{
 fn new(pairs:Vec<Transfer>,m:&Memory)->Result<Self>{
  if pairs.len()>MAX_PORTS{return Err("mixed port limit".into());}
  let mut dest=HashSet::new();let mut buffer=Vec::with_capacity(pairs.len());
  for p in &pairs{
   let from=m.read(p.from)?;let to=m.read(p.to)?;
   if p.from==p.to||!dest.insert(p.to)||!m.program_writable(p.to)?||matches!(from,Value::String(_))||std::mem::discriminant(from)!=std::mem::discriminant(to){
    return Err("invalid, duplicate, read-only or mismatched mixed port".into());
   }
   buffer.push((p.to,to.zero()));
  }
  Ok(Self{pairs,buffer})
 }
 fn execute(&mut self,m:&mut Memory)->Result<()>{
  // Snapshot all sources before any destination changes. write_batch validates
  // every destination before committing; scalar buffers are allocated at build.
  for (p,(_,value)) in self.pairs.iter().zip(&mut self.buffer){
   if !m.program_writable(p.to)?{return Err("read-only mixed port".into());}
   *value=m.read(p.from)?.clone();
  }
  m.write_batch(&self.buffer)
 }
}
pub struct Call{
 name:String,kind:Kind,body:Body,inputs:Copies,outputs:Copies,
 locals:Vec<(TagId,Value)>,completed:u64,
}
impl Call{
 pub fn network(name:&str,body:Body,m:&Memory)->Result<Self>{Self::build(name,Kind::Network,body,vec![],Ports::default(),m)}
 /// Imported embedded FB call: storage belongs to its enclosing instance
 /// DB. The importer validates the exact field subtree and unique ownership.
 pub fn embedded(name:&str,body:Body,ports:Ports,m:&Memory)->Result<Self>{
  Self::build(name,Kind::Network,body,vec![],ports,m)
 }
 /// FC locals are explicit Area::Local tags, reinitialized on every entry.
 /// Input destinations and output sources must belong to that local frame.
 pub fn fc(name:&str,body:Body,locals:Vec<(TagId,Value)>,ports:Ports,m:&Memory)->Result<Self>{
  Self::build(name,Kind::Fc,body,locals,ports,m)
 }
 /// FB owns an existing instance DB and retains memory/state across scans.
 /// Its input/output fields are explicit DB tags, not dynamic name lookup.
 pub fn fb(name:&str,db:u32,body:Body,ports:Ports,m:&Memory)->Result<Self>{
  Self::build(name,Kind::Fb{db},body,vec![],ports,m)
 }
 /// FB temporary fields are separate from instance DB and reset per entry.
 pub fn fb_with_temps(name:&str,db:u32,body:Body,temps:Vec<(TagId,Value)>,ports:Ports,m:&Memory)->Result<Self>{
  Self::build(name,Kind::Fb{db},body,temps,ports,m)
 }
 fn build(name:&str,kind:Kind,body:Body,locals:Vec<(TagId,Value)>,ports:Ports,m:&Memory)->Result<Self>{
  if name.is_empty()||name.len()>128||locals.len()>MAX_PORTS{return Err("invalid mixed block name or local count".into());}
  let mut local_ids=HashSet::new();
  for (id,v) in &locals{
   if !local_ids.insert(*id)||m.tag_area(*id)?!=Area::Local||!m.program_writable(*id)?||
    matches!(v,Value::String(_))||std::mem::discriminant(v)!=std::mem::discriminant(m.read(*id)?)||
    matches!(v,Value::Real(x) if !x.is_finite())||matches!(v,Value::LReal(x) if !x.is_finite()){
    return Err("invalid mixed FC local".into());
   }
  }
  match kind{
   Kind::Network=>{},
   Kind::Fc=>{
    for p in &ports.inputs{if !local_ids.contains(&p.to)||local_ids.contains(&p.from){return Err("FC input must target its local frame".into());}}
    for p in &ports.outputs{if !local_ids.contains(&p.from)||local_ids.contains(&p.to){return Err("FC output must originate in its local frame".into());}}
   },
   Kind::Fb{db}=>{
    if db==0||!m.has_db(db){return Err("mixed FB instance DB missing".into());}
    for p in &ports.inputs{if m.tag_area(p.to)?!=Area::Db(db)||m.tag_area(p.from)?==Area::Db(db){return Err("FB input must target its instance DB".into());}}
    for p in &ports.outputs{if m.tag_area(p.from)?!=Area::Db(db)||m.tag_area(p.to)?==Area::Db(db){return Err("FB output must originate in its instance DB".into());}}
   }
  }
  Ok(Self{name:name.into(),kind,body,inputs:Copies::new(ports.inputs,m)?,outputs:Copies::new(ports.outputs,m)?,locals,completed:0})
 }
 pub fn name(&self)->&str{&self.name}
 pub fn kind(&self)->Kind{self.kind}
 pub fn completed_calls(&self)->u64{self.completed}
 pub fn children(&self)->Option<&[Call]>{match &self.body{Body::Calls(c)=>Some(c),_=>None}}
 pub fn chart(&self)->Option<&Chart>{match &self.body{Body::Sequential(c)=>Some(c),_=>None}}
 fn execute(&mut self,m:&mut Memory,elapsed:Duration,check:&mut dyn FnMut(&mut Memory)->Result<()>)->Result<()>{
  let result=(||->Result<()>{
   check(m)?;
   for (id,_) in &self.locals{if m.tag_area(*id)?!=Area::Local||!m.program_writable(*id)?{return Err("invalid FC local storage".into());}}
   m.write_batch(&self.locals)?;
   self.inputs.execute(m)?;
   self.body.execute(m,elapsed,check)?;
   check(m)?;
   self.outputs.execute(m)?;
   self.completed=self.completed.saturating_add(1);
   Ok(())
  })();
  result.map_err(|e|format!("{}: {e}",self.name))
 }
 fn reset(&mut self)->Result<()>{self.completed=0;self.body.reset()}
}
pub struct MixedProgram{calls:Vec<Call>,completed:u64}
impl MixedProgram{
 pub fn new(calls:Vec<Call>)->Result<Self>{
  // Owned tree, not a dynamic call registry: cycles/recursion cannot be formed.
  // Separate call nodes may share global memory but never own the same FB DB
  // or FC local tag, preventing accidental duplicate state/time accounting.
  fn visit(calls:&[Call],depth:usize,count:&mut usize,ports:&mut usize,dbs:&mut HashSet<u32>,locals:&mut HashSet<TagId>)->Result<()>{
   if calls.is_empty()||depth>MAX_DEPTH{return Err("empty or excessively nested mixed calls".into());}
   let mut names=HashSet::new();
   for c in calls{
    *count+=1;*ports+=c.locals.len()+c.inputs.pairs.len()+c.outputs.pairs.len();
    if *count>MAX_CALLS||*ports>MAX_PORTS||!names.insert(&c.name){return Err("mixed call/port limit or duplicate sibling name".into());}
    if let Kind::Fb{db}=c.kind{if !dbs.insert(db){return Err("duplicate mixed FB instance DB".into());}}
    for (id,_) in &c.locals{if !locals.insert(*id){return Err("duplicate mixed FC local ownership".into());}}
    if let Body::Calls(children)=&c.body{visit(children,depth+1,count,ports,dbs,locals)?;}
   }Ok(())
  }
  visit(&calls,1,&mut 0,&mut 0,&mut HashSet::new(),&mut HashSet::new())?;
  Ok(Self{calls,completed:0})
 }
 pub fn calls(&self)->&[Call]{&self.calls}
 pub fn completed_scans(&self)->u64{self.completed}
 pub fn scan_checkpoint(&mut self,m:&mut Memory,elapsed:Duration,check:&mut dyn FnMut(&mut Memory)->Result<()>)->Result<()>{
  for c in &mut self.calls{c.execute(m,elapsed,check)?;}
  self.completed=self.completed.saturating_add(1);Ok(())
 }
}
impl Program for MixedProgram{
 fn execute(&mut self,m:&mut Memory,elapsed:Duration)->Result<()>{self.scan_checkpoint(m,elapsed,&mut |_|Ok(()))}
 fn reset(&mut self)->Result<()>{self.completed=0;for c in &mut self.calls{c.reset()?;}Ok(())}
}
