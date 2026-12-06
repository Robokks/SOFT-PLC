//! Static named FC/FB linking to existing mixed-language call trees.
//! Call entries are explicit unconditional rung/network boundaries, not
//! arbitrary inline function expressions or FBD wires crossing call sites.
use super::{Lang,Network,compile_body};
use serde::{Serialize,Deserialize};
use serde_json::Value as J;
use softplc_core::{memory::{Memory,Area,Value,Result,TagId},tia::TiaType,mixed::{Body,Call,Ports,Transfer}};
use std::collections::{BTreeMap,HashSet};
const MAX_BLOCKS:usize=256;
const MAX_FIELDS:usize=128;
const MAX_INSTANCES:usize=512;
const MAX_ALLOCATED:usize=4096;
const MAX_DEPTH:usize=7;
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub enum BlockKind{FC,FB}
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub enum FieldSection{Input,Output,Static,Temp}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct BlockField{pub name:String,pub section:FieldSection,pub datatype:String,pub initial:String,#[serde(default)]pub retain:bool}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct BlockDefinition{pub name:String,pub kind:BlockKind,pub language:Lang,pub fields:Vec<BlockField>,pub source:String}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct NamedCall{
 pub block:String,
 #[serde(default)]pub instance_db:Option<u32>,
 #[serde(default)]pub inputs:BTreeMap<String,String>,
 #[serde(default)]pub outputs:BTreeMap<String,String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CallEntry{call:NamedCall}
fn identifier(s:&str)->bool{!s.is_empty()&&s.len()<=64&&s.as_bytes()[0].is_ascii_alphabetic()&&s.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'_')}
fn initial(f:&BlockField)->Result<Value>{let v=TiaType::parse(&f.datatype).initial(Some(&f.initial))?;if matches!(v,Value::String(_)){return Err("STRING block fields not supported by mixed scalar transfer".into());}Ok(v)}
pub fn validate(blocks:&[BlockDefinition])->Result<()>{
 if blocks.len()>MAX_BLOCKS{return Err("native block table limit".into());}
 let mut names=HashSet::new();let mut bytes=0usize;
 for b in blocks{
  if !identifier(&b.name)||!names.insert(b.name.to_ascii_uppercase())||b.fields.is_empty()||b.fields.len()>MAX_FIELDS{return Err(format!("invalid or duplicate block {}",b.name));}
  bytes=bytes.checked_add(b.source.len()).ok_or("source limit")?;
  if b.source.len()>1_000_000||bytes>4_000_000{return Err("block source limit".into());}
  let mut fields=HashSet::new();
  for f in &b.fields{
   if !identifier(&f.name)||!fields.insert(f.name.to_ascii_uppercase())||f.section==FieldSection::Static&&b.kind==BlockKind::FC{return Err(format!("invalid or duplicate field {}.{}",b.name,f.name));}
   if f.retain&&(b.kind!=BlockKind::FB||f.section==FieldSection::Temp){return Err("retain requires persistent FB field".into());}
   initial(f).map_err(|e|format!("{}.{}: {e}",b.name,f.name))?;
   if b.language==Lang::IL{
    let d=softplc_core::mitsubishi_il::Device::parse(&f.name)?;
    if d.name()!=f.name{return Err(format!("IL field {} must use canonical MELSEC device name",f.name));}
   }
  }
  if b.kind==BlockKind::FB&&!b.fields.iter().any(|f|f.section!=FieldSection::Temp){return Err("FB needs persistent instance field".into());}
 }Ok(())
}
fn entries(lang:Lang,source:&str)->Result<Option<Vec<J>>>{
 if !matches!(lang,Lang::LAD|Lang::FBD){return Ok(None);}
 let v:J=serde_json::from_str(source).map_err(|e|e.to_string())?;
 let a=v.as_array().ok_or("expected graph network array")?;
 if a.iter().any(|n|n.get("call").is_some()){if a.is_empty()||a.len()>1000{return Err("network count limit".into());}Ok(Some(a.clone()))}else{Ok(None)}
}
pub struct Linker<'a>{
 blocks:&'a[BlockDefinition],memory:&'a mut Memory,stack:Vec<String>,owned_dbs:HashSet<u32>,instances:usize,allocated:usize,next_db:u32
}
impl<'a> Linker<'a>{
 pub fn new(blocks:&'a[BlockDefinition],memory:&'a mut Memory)->Result<Self>{
  validate(blocks)?;
  Ok(Self{blocks,memory,stack:vec![],owned_dbs:HashSet::new(),instances:0,allocated:0,next_db:10000})
 }
 pub fn network(&mut self,n:&Network,scope:&Memory,path:&str,depth:usize)->Result<Call>{
  let body=self.body(n.language,&n.source,scope,path,depth)?;
  Call::network(&n.name,body,self.memory)
 }
 fn body(&mut self,lang:Lang,source:&str,scope:&Memory,path:&str,depth:usize)->Result<Body>{
  if depth>MAX_DEPTH{return Err("native block nesting limit".into());}
  let Some(items)=entries(lang,source)?else{return compile_body(lang,source,scope);};
  let mut calls=Vec::new();let mut normal=Vec::new();
  for (i,v) in items.into_iter().enumerate(){
   if v.get("call").is_none(){normal.push(v);continue;}
   if !normal.is_empty(){
    let b=compile_body(lang,&serde_json::to_string(&normal).map_err(|e|e.to_string())?,scope)?;
    calls.push(Call::network(&format!("Graph_{i}"),b,self.memory)?);normal.clear();
   }
   let c:CallEntry=serde_json::from_value(v).map_err(|e|e.to_string())?;
   calls.push(self.named(&c.call,scope,&format!("{path}.C{i}"),depth+1)?);
  }
  if !normal.is_empty(){let b=compile_body(lang,&serde_json::to_string(&normal).map_err(|e|e.to_string())?,scope)?;calls.push(Call::network("Graph_tail",b,self.memory)?);}
  Ok(Body::Calls(calls))
 }
 fn db(&mut self,wanted:Option<u32>)->Result<u32>{
  let db=if let Some(d)=wanted{d}else{
   while self.next_db<=65535&&(self.memory.has_db(self.next_db)||self.owned_dbs.contains(&self.next_db)){self.next_db+=1;}
   let n=self.next_db;self.next_db+=1;n
  };
  if db==0||db>65535||self.memory.has_db(db)||!self.owned_dbs.insert(db){return Err(format!("FB instance DB{db} invalid or already owned"));}
  Ok(db)
 }
 fn named(&mut self,c:&NamedCall,caller:&Memory,path:&str,depth:usize)->Result<Call>{
  if depth>MAX_DEPTH||self.instances>=MAX_INSTANCES{return Err("native call depth/instance limit".into());}
  let b=self.blocks.iter().find(|b|b.name.eq_ignore_ascii_case(&c.block)).ok_or_else(||format!("unknown native block {}",c.block))?.clone();
  if self.stack.iter().any(|n|n.eq_ignore_ascii_case(&b.name)){return Err(format!("recursive native block {}",b.name));}
  self.instances+=1;self.allocated+=b.fields.len();if self.allocated>MAX_ALLOCATED{return Err("native instance field limit".into());}
  let db=match b.kind{BlockKind::FC=>{if c.instance_db.is_some(){return Err("FC cannot own instance DB".into());}None},BlockKind::FB=>Some(self.db(c.instance_db)?)};
  let mut scoped=Vec::new();let mut locals=Vec::new();let mut ports=Ports::default();
  let mut inputs=HashSet::new();let mut outputs=HashSet::new();
  for f in &b.fields{
   let v=initial(f)?;
   let area=if f.section==FieldSection::Temp||db.is_none(){Area::Local}else{Area::Db(db.unwrap())};
   let symbol=match area{Area::Db(d)=>format!("DB{d}.{}",f.name),_=>format!("__native.{path}.{}",f.name)};
   let id=self.memory.declare(&symbol,area,None,v.clone())?;self.memory.set_retain(id,f.retain)?;
   if area==Area::Local{locals.push((id,v));}
   scoped.push((f.name.clone(),id,f.section==FieldSection::Input));
   match f.section{
    FieldSection::Input=>{
     let n=c.inputs.get(&f.name).ok_or_else(||format!("missing input {}.{}",b.name,f.name))?;
     let src=caller.resolve_tag(n).ok_or_else(||format!("unknown caller input {n}"))?;
     ports.inputs.push(Transfer{from:src,to:id});inputs.insert(f.name.clone());
    },
    FieldSection::Output=>{
     if let Some(n)=c.outputs.get(&f.name){
      let dst=caller.resolve_tag(n).ok_or_else(||format!("unknown caller output {n}"))?;
      if !caller.program_writable(dst)?{return Err(format!("read-only caller output {n}"));}
      ports.outputs.push(Transfer{from:id,to:dst});outputs.insert(f.name.clone());
     }
    },_=>{}
   }
  }
  if inputs.len()!=c.inputs.len()||outputs.len()!=c.outputs.len(){return Err("unknown or wrong-direction named pin".into());}
  let scope=self.memory.compile_scope(&scoped)?;
  self.stack.push(b.name.clone());let body=self.body(b.language,&b.source,&scope,path,depth);self.stack.pop();
  let body=body.map_err(|e|format!("{}: {e}",b.name))?;
  let name=format!("{}@{}",b.name,path);
  match db{Some(d)=>Call::fb_with_temps(&name,d,body,locals,ports,self.memory),None=>Call::fc(&name,body,locals,ports,self.memory)}
 }
}
