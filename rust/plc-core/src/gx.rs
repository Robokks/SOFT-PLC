//! GX Works interchange importer: IEC/PLCopen-shaped XML and documented
//! GX Works2/3 English instruction-list exports. No proprietary GXW/GX3 decoder.
use crate::{memory::{Memory,Area,Result,Value,TagId},mitsubishi_il::{self,Device,DeviceKind},mixed::{Body,Call,Language,MixedProgram},fbd,tia::TiaType};
use roxmltree::{Document,Node};
use std::collections::{BTreeMap,HashMap,HashSet};
const LIMIT:usize=16*1024*1024;
const ITEMS:usize=100_000;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum XyRadix{Octal,Hexadecimal}
#[derive(Clone,Debug)]
pub struct Config{pub xy_radix:XyRadix,pub timers: mitsubishi_il::Config,pub series:Series,pub ranges:Option<DeviceRanges>}
#[derive(Clone,Copy,Debug,PartialEq,Eq,serde::Serialize,serde::Deserialize)]
pub enum Series{Legacy,Q,IqR}
impl Default for Series{fn default()->Self{Self::Legacy}}
#[derive(Clone,Copy,Debug,PartialEq,Eq,serde::Serialize,serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceRanges{pub x_max:u16,pub y_max:u16,pub m_max:u16,pub d_max:u16}
impl Config{
 pub fn new(xy_radix:XyRadix)->Self{Self{xy_radix,timers:Default::default(),series:Series::Legacy,ranges:None}}
 pub fn with_series(mut self,series:Series)->Self{self.series=series;if series!=Series::Legacy{self.xy_radix=XyRadix::Hexadecimal;}self}
 pub fn with_ranges(mut self,ranges:DeviceRanges)->Self{self.ranges=Some(ranges);self}
 pub fn limits(&self)->DeviceRanges{self.ranges.unwrap_or(match self.series{
  Series::Legacy=>DeviceRanges{x_max:255,y_max:255,m_max:7679,d_max:7999},
  Series::Q=>DeviceRanges{x_max:0x1fff,y_max:0x1fff,m_max:8191,d_max:8191},
  Series::IqR=>DeviceRanges{x_max:0x2fff,y_max:0x2fff,m_max:12287,d_max:18431},
 })}
 fn validate(&self)->Result<()>{
  let r=self.limits();let io=match self.series{Series::Legacy=>255,Series::Q=>0x1fff,Series::IqR=>0x2fff};
  if r.x_max>io||r.y_max>io||self.series==Series::Legacy&&self.ranges.is_some()||self.series!=Series::Legacy&&self.xy_radix!=XyRadix::Hexadecimal{return Err("invalid GX device profile".into());}Ok(())
 }
 fn infer_cpu(&mut self,cpu:&str){if self.series!=Series::Legacy{return;}let s=cpu.trim().to_ascii_uppercase();if s.starts_with("IQ-R")||s.starts_with("MELSEC IQ-R")||s.starts_with('R')&&s.as_bytes().get(1).is_some_and(u8::is_ascii_digit){*self=self.clone().with_series(Series::IqR);}else if s.starts_with('Q')&&s.as_bytes().get(1).is_some_and(u8::is_ascii_digit){*self=self.clone().with_series(Series::Q);}}
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum PouKind{Program,Function,FunctionBlock}
#[derive(Clone,Debug)]
pub struct Variable{pub name:String,pub datatype:TiaType,pub section:String,pub address:Option<String>,pub initial:Option<String>}
#[derive(Clone,Debug)]
pub struct Instruction{pub step:Option<u32>,pub mnemonic:String,pub operands:Vec<String>,pub statement:String,pub note:String,pub pi:String}
#[derive(Clone,Debug)]
pub enum Network{St(String),Il(String),LadderXml(String),Listed(Vec<Instruction>),Unsupported(String)}
#[derive(Clone,Debug)]
pub struct Pou{pub name:String,pub kind:PouKind,pub return_type:Option<TiaType>,pub variables:Vec<Variable>,pub networks:Vec<Network>}
#[derive(Clone,Debug)]
pub struct GxDevice{pub address:String,pub canonical:String,pub kind:DeviceKind,pub number:u16,pub datatype:TiaType}
#[derive(Clone,Debug)]
pub struct GxProject{pub config:Config,pub name:Option<String>,pub cpu:Option<String>,pub globals:Vec<Variable>,pub programs:Vec<Pou>,pub devices:Vec<GxDevice>,pub warnings:Vec<String>}
fn ident(s:&str)->bool{!s.is_empty()&&s.len()<=128&&(s.as_bytes()[0].is_ascii_alphabetic()||s.starts_with('_'))&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_')}
fn key(s:&str)->String{s.to_ascii_uppercase()}
fn device_like(s:&str)->bool{
 let s=key(s.trim_start_matches('%'));
 let tail=s.strip_prefix("SM").or_else(||s.strip_prefix("SD")).or_else(||s.get(1..).filter(|_|matches!(s.as_bytes().first(),Some(b'X'|b'Y'|b'M'|b'S'|b'T'|b'C'|b'D'))));
 tail.is_some_and(|v|v.as_bytes().first().is_some_and(|b|b.is_ascii_digit())||((s.starts_with('X')||s.starts_with('Y'))&&!v.is_empty()&&v.bytes().all(|b|b.is_ascii_hexdigit())))
}
fn device(s:&str,config:&Config)->Result<Device>{
 let s=key(s.trim().trim_start_matches('%'));
 if config.xy_radix==XyRadix::Hexadecimal&&(s.starts_with('X')||s.starts_with('Y')){
  let n=u16::from_str_radix(&s[1..],16).map_err(|_|"invalid hexadecimal X/Y")?;
  let r=config.limits();if n>if s.starts_with('X'){r.x_max}else{r.y_max}{return Err("X/Y outside configured device range".into());}
  return Device::parse_extended(&format!("{}{:o}",&s[..1],n));
 }
 let d=if config.series==Series::Legacy{Device::parse(&s)?}else{Device::parse_extended(&s)?};let r=config.limits();
 let max=match d.kind{DeviceKind::M=>r.m_max,DeviceKind::D=>r.d_max,_=>u16::MAX};if d.number>max{return Err("device outside configured range".into());}Ok(d)
}
fn devtype(d:Device)->TiaType{if matches!(d.kind,DeviceKind::D|DeviceKind::SD){TiaType::Int}else{TiaType::Bool}}
fn local<'a,'i:'a>(n:Node<'a,'i>)->&'a str{n.tag_name().name()}
fn children<'a,'i:'a>(n:Node<'a,'i>)->impl Iterator<Item=Node<'a,'i>>{n.children().filter(|c|c.is_element())}
fn child<'a,'i:'a>(n:Node<'a,'i>,s:&str)->Option<Node<'a,'i>>{children(n).find(|c|local(*c)==s)}
fn attr<'a,'i:'a>(n:Node<'a,'i>,s:&str)->Result<&'a str>{n.attribute(s).ok_or_else(||format!("missing {s}"))}
fn xml(s:&str)->Result<Document<'_>>{
 if s.len()>LIMIT{return Err("GX XML size limit".into());}
 Document::parse_with_options(s,roxmltree::ParsingOptions{allow_dtd:false,nodes_limit:ITEMS as u32,..Default::default()}).map_err(|e|e.to_string())
}
fn vars(n:Node<'_,'_>,section:&str)->Result<Vec<Variable>>{
 let mut result=Vec::new();
 for v in children(n).filter(|c|local(*c)=="variable"){
  let name=attr(v,"name")?.to_owned();if !ident(&name){return Err("unsupported variable identifier".into());}
  let t=child(v,"type").and_then(|t|children(t).next()).ok_or("missing variable type")?;
  let datatype=match local(t){
   "derived"=>TiaType::Unsupported(t.attribute("name").unwrap_or("derived").into()),
   "string"|"STRING"=>TiaType::parse(&format!("STRING[{}]",t.attribute("length").unwrap_or("254"))),
   n=>TiaType::parse(n)
  };
  let initial=child(v,"initialValue").map(|i|child(i,"simpleValue").and_then(|v|v.attribute("value")).map(str::to_owned).ok_or("unsupported variable initializer")).transpose()?;
  result.push(Variable{name,datatype,section:section.into(),address:v.attribute("address").map(str::to_owned),initial});
 }Ok(result)
}
fn decode(bytes:&[u8])->Result<String>{
 if bytes.len()>LIMIT{return Err("GX export size limit".into());}
 if bytes.starts_with(&[255,254])||bytes.starts_with(&[254,255]){
  if bytes.len()%2!=0{return Err("invalid UTF-16 export".into());}
  let le=bytes[0]==255;let units=bytes[2..].chunks_exact(2).map(|b|if le{u16::from_le_bytes([b[0],b[1]])}else{u16::from_be_bytes([b[0],b[1]])}).collect::<Vec<_>>();
  String::from_utf16(&units).map_err(|_|"invalid UTF-16".into())
 }else{String::from_utf8(bytes.strip_prefix(&[239,187,191]).unwrap_or(bytes).to_vec()).map_err(|_|"expected UTF-8 or BOM UTF-16 export".into())}
}
fn text_body(n:Node<'_,'_>)->Result<String>{
 if n.descendants().filter(|x|x.is_element()&&*x!=n).any(|x|!matches!(local(x),"p"|"div"|"span"|"br"|"body"|"xhtml")){return Err("unsupported structured program body".into());}
 let mut out=String::new();
 for x in n.descendants(){if x.is_text(){out.push_str(x.text().unwrap_or(""));}else if x.is_element()&&matches!(local(x),"p"|"br"|"div"){out.push('\n');}}
 Ok(out)
}
// Lex only identifier spans; preserve comments, literals and punctuation for
// the actual ST compiler. Do not discover or rewrite device names in comments.
fn st_map(source:&str,mut map:impl FnMut(&str)->Result<String>)->Result<String>{
 let b=source.as_bytes();let mut i=0;let mut out=String::new();
 while i<b.len(){let start=i;
  if b[i..].starts_with(b"//"){while i<b.len()&&b[i]!=b'\n'{i+=1;}}
  else if b[i..].starts_with(b"(*"){i+=2;while i<b.len()&&!b[i..].starts_with(b"*)"){if b[i..].starts_with(b"(*"){return Err("nested ST comment".into());}i+=1;}if i==b.len(){return Err("unterminated comment".into());}i+=2;}
  else if matches!(b[i],b'\''|b'"'){let q=b[i];i+=1;while i<b.len()&&b[i]!=q{i+=1;}if i==b.len(){return Err("unterminated ST string".into());}i+=1;}
  else if b[i].is_ascii_alphabetic()||b[i]==b'_'{i+=1;while i<b.len()&&(b[i].is_ascii_alphanumeric()||matches!(b[i],b'_'|b'.')){i+=1;}out.push_str(&map(&source[start..i])?);continue;}
  else{let c=source[i..].chars().next().ok_or("invalid ST text")?;i+=c.len_utf8();}
  out.push_str(&source[start..i]);
 }Ok(out)
}
fn il_map(source:&str,mut map:impl FnMut(&str)->Result<String>)->Result<String>{
 let mut out=String::new();
 for raw in source.lines(){let line=raw.split("//").next().unwrap_or("").split(';').next().unwrap_or("").trim();if line.is_empty(){continue;}
  let line=if let Some((l,r))=line.split_once(':'){out.push_str(l);out.push_str(": ");r.trim()}else{line};
  let mut it=line.split(|c:char|c.is_ascii_whitespace()||c==',').filter(|s|!s.is_empty());
  if let Some(mn)=it.next(){out.push_str(mn);for (index,arg) in it.enumerate(){out.push(' ');if matches!(key(mn).as_str(),"CJ"|"SCJ"|"MCR")||(key(mn)=="MC"&&index==0){out.push_str(arg);}else{out.push_str(&map(arg)?);}}}
  out.push('\n');
 }Ok(out)
}
impl GxProject{
 pub fn new(config:Config)->Self{Self{config,name:None,cpu:None,globals:vec![],programs:vec![],devices:vec![],warnings:vec![]}}
 pub fn from_xml(source:&str,config:Config)->Result<Self>{
  let doc=xml(source)?;let root=doc.root_element();if local(root)!="project"{return Err("expected IEC/PLCopen project XML".into());}
  let mut p=Self::new(config);p.name=child(root,"contentHeader").and_then(|n|n.attribute("name")).map(str::to_owned);
  for g in root.descendants().filter(|n|n.is_element()&&local(*n)=="globalVars"){p.globals.extend(vars(g,"globalVars")?);}
  let types=child(root,"types").ok_or("missing project types")?;
  let pous=child(types,"pous").ok_or("missing project POUs")?;
  for n in children(pous).filter(|n|local(*n)=="pou"){
   let name=attr(n,"name")?.to_owned();if !ident(&name){return Err("invalid POU name".into());}
   let kind=match attr(n,"pouType")?{"program"=>PouKind::Program,"function"=>PouKind::Function,"functionBlock"=>PouKind::FunctionBlock,_=>return Err("unsupported POU type".into())};
   let mut variables=vec![];let mut return_type=None;if let Some(interface)=child(n,"interface"){for sec in children(interface){if local(sec)=="returnType"{let t=children(sec).next().ok_or("missing return datatype")?;return_type=Some(if local(t)=="derived"{TiaType::Unsupported(t.attribute("name").unwrap_or("derived").into())}else{TiaType::parse(local(t))});}else{variables.extend(vars(sec,local(sec))?);}}}
   let mut networks=vec![];
   for body in children(n).filter(|n|local(*n)=="body"){for b in children(body){
    networks.push(match local(b){"ST"=>match text_body(b){Ok(s)=>Network::St(s),Err(_)=>Network::Unsupported(source[b.range()].into())},
     "IL"=>match text_body(b){Ok(s)=>Network::Il(s),Err(_)=>Network::Unsupported(source[b.range()].into())},
     "LD"=>Network::LadderXml(source[b.range()].into()),_=>Network::Unsupported(source[b.range()].into())});
   }}
   p.programs.push(Pou{name,kind,return_type,variables,networks});
  }
  if p.programs.is_empty(){return Err("no POUs in XML".into());}p.refresh()?;Ok(p)
 }
 pub fn from_xml_bytes(bytes:&[u8],config:Config)->Result<Self>{Self::from_xml(&decode(bytes)?,config)}
 /// Bundle of GX Works2/3 PLCopen XML exports, not a proprietary GXW/GX3
 /// project database. All XML files must be valid supported project exports.
 pub fn from_export_zip<R:std::io::Read+std::io::Seek>(reader:R,config:Config)->Result<Self>{
  use std::io::Read;
  let mut z=zip::ZipArchive::new(reader).map_err(|e|e.to_string())?;
  if z.len()>4096{return Err("GX export archive entry limit".into());}
  let mut result:Option<Self>=None;let mut total=0usize;
  for i in 0..z.len(){let e=z.by_index(i).map_err(|e|e.to_string())?;
   if e.is_dir()||!e.name().to_ascii_lowercase().ends_with(".xml"){continue;}
   if e.size()>LIMIT as u64{return Err("GX export archive XML limit".into());}
   let mut b=Vec::new();e.take(LIMIT as u64+1).read_to_end(&mut b).map_err(|e|e.to_string())?;
   total=total.checked_add(b.len()).ok_or("archive size overflow")?;if b.len()>LIMIT||total>128*1024*1024{return Err("GX export archive size limit".into());}
   let p=Self::from_xml_bytes(&b,config.clone())?;
   if let Some(r)=&mut result{r.add_programs(p)?;}else{result=Some(p);}
  }
  result.ok_or("no GX PLCopen XML exports in archive".into())
 }
 /// GX Works2/3 listed ladder instruction export, English column names.
 /// The POU name is supplied from the exported program filename, not project title.
 pub fn from_csv(name:&str,bytes:&[u8],config:Config)->Result<Self>{
  let mut p=Self::new(config);let s=decode(bytes)?;
  let mut reader=csv::ReaderBuilder::new().has_headers(false).delimiter(b'\t').flexible(true).from_reader(s.as_bytes());
  let mut rows=reader.records();
  let title=rows.next().ok_or("missing project title")?.map_err(|e|e.to_string())?;
  p.name=title.get(0).map(str::to_owned);
  let cpu=rows.next().ok_or("missing CPU row")?.map_err(|e|e.to_string())?;
  p.cpu=cpu.get(1).filter(|s|!s.trim().is_empty()).or_else(||cpu.get(0)).map(str::to_owned);
  if let Some(cpu)=&p.cpu{p.config.infer_cpu(cpu);}
  let header=rows.next().ok_or("missing instruction header")?.map_err(|e|e.to_string())?;
  let find=|n:&str|header.iter().position(|s|s.replace(' ',"").eq_ignore_ascii_case(n)).ok_or_else(||format!("missing GX CSV column {n}"));
  let step=find("StepNo.")?;let statement=find("LineStatement")?;let instruction=find("Instruction")?;let operand=find("I/O(Device)")?;let pi=find("P/IStatement").or_else(|_|find("PIStatement"))?;let note=find("Note")?;
  let mut list:Vec<Instruction>=Vec::new();
  for row in rows{let row=row.map_err(|e|e.to_string())?;let get=|i|row.get(i).unwrap_or("").trim();
   let mn=get(instruction);let op=get(operand);
   let step=if get(step).is_empty(){None}else{Some(get(step).parse::<u32>().map_err(|_|"invalid step number")?)};
   if mn.is_empty()&&!op.is_empty(){
    let last=list.last_mut().ok_or("orphan operand continuation")?;
    if step.is_some()||last.mnemonic.is_empty()||!get(statement).is_empty()||!get(pi).is_empty(){return Err("ambiguous operand continuation".into());}
    last.operands.push(op.into());
   }else{list.push(Instruction{step,mnemonic:mn.into(),operands:if op.is_empty(){vec![]}else{vec![op.into()]},statement:get(statement).into(),note:get(note).into(),pi:get(pi).into()});}
   if list.len()>ITEMS{return Err("instruction limit".into());}
  }
  p.programs.push(Pou{name:name.into(),kind:PouKind::Program,return_type:None,variables:vec![],networks:vec![Network::Listed(list)]});p.refresh()?;Ok(p)
 }
 /// Add GX global label CSV with documented English headers; extra comment
 /// columns are metadata only. Unsupported types survive until strict load.
 pub fn add_labels_csv(&mut self,bytes:&[u8])->Result<()>{
  let s=decode(bytes)?;let mut r=csv::ReaderBuilder::new().delimiter(b'\t').flexible(true).from_reader(s.as_bytes());
  let h=r.headers().map_err(|e|e.to_string())?.clone();
  let find=|names:&[&str]|h.iter().position(|s|names.iter().any(|n|s.trim().eq_ignore_ascii_case(n)));
  let label=find(&["Label Name"]).ok_or("missing Label Name column")?;
  let datatype=find(&["Data Type"]).ok_or("missing Data Type column")?;
  let address=find(&["Device","Assigned Device","Assignment Device"]).ok_or("missing device column")?;
  let initial=find(&["Initial Value"]);
  let mut staged=self.clone();
  for row in r.records(){let row=row.map_err(|e|e.to_string())?;let g=|i|row.get(i).unwrap_or("").trim();
   let name=g(label);if name.is_empty(){continue;}if !ident(name){return Err("unsupported label name".into());}
   let t=g(datatype);let t=match t.to_ascii_uppercase().as_str(){"BIT"=>"BOOL","WORD [SIGNED]"=>"INT","WORD [UNSIGNED]"=>"WORD","DOUBLE WORD [SIGNED]"=>"DINT","DOUBLE WORD [UNSIGNED]"=>"DWORD","FLOAT (SINGLE PRECISION)"=>"REAL",_=>t};
   staged.globals.push(Variable{name:name.into(),datatype:TiaType::parse(t),section:"globalVars".into(),address:Some(g(address)).filter(|v|!v.is_empty()).map(str::to_owned),initial:initial.map(g).filter(|v|!v.is_empty()).map(str::to_owned)});
   if staged.globals.len()>ITEMS{return Err("label limit".into());}
  }staged.refresh()?;*self=staged;Ok(())
 }
 pub fn add_programs(&mut self,other:GxProject)->Result<()>{
  if self.config.series!=other.config.series||self.config.ranges!=other.config.ranges||self.config.xy_radix!=other.config.xy_radix||self.config.timers.timer_base_ms!=other.config.timers.timer_base_ms||self.config.timers.timer_overrides!=other.config.timers.timer_overrides{return Err("inconsistent GX addressing or timer configuration".into());}
  if let (Some(a),Some(b))=(&self.cpu,&other.cpu){if a!=b{return Err("inconsistent GX CPU metadata".into());}}
  let mut staged=self.clone();if staged.cpu.is_none(){staged.cpu=other.cpu;}if staged.name.is_none(){staged.name=other.name;}
  staged.programs.extend(other.programs);staged.globals.extend(other.globals);staged.warnings.extend(other.warnings);staged.refresh()?;*self=staged;Ok(())
 }
 fn refresh(&mut self)->Result<()>{
  self.config.validate()?;
  if self.programs.len()>4096||self.globals.len()>ITEMS{return Err("GX project limit".into());}
  let mut names=HashSet::new();for p in &self.programs{if !ident(&p.name)||!names.insert(key(&p.name)){return Err("invalid/duplicate POU name".into());}}
  let mut globals=HashSet::new();for v in &self.globals{if !ident(&v.name)||!globals.insert(key(&v.name)){return Err("invalid/duplicate global label".into());}}
  let mut devs=BTreeMap::new();
  let mut add=|s:&str|->Result<()>{
   if device_like(s){if let Ok(d)=device(s,&self.config){devs.entry(d.name()).or_insert_with(||GxDevice{address:s.into(),canonical:d.name(),kind:d.kind,number:d.number,datatype:devtype(d)});}}
   Ok(())
  };
  for v in &self.globals{if let Some(a)=&v.address{add(a)?;}}
  for p in &self.programs{
   let mut locals=HashSet::new();for v in &p.variables{if !locals.insert(key(&v.name)){return Err("duplicate local label".into());}if let Some(a)=&v.address{add(a)?;}}
   for n in &p.networks{match n{
    Network::St(s)=>{st_map(s,|w|{add(w)?;Ok(w.into())})?;},
    Network::Il(s)=>{il_map(s,|w|{add(w)?;Ok(w.into())})?;},
    Network::Listed(rows)=>for r in rows{for op in &r.operands{for w in op.split(|c:char|c.is_ascii_whitespace()||c==','){add(w)?;}}},
    Network::LadderXml(s)=>{let d=xml(s)?;for v in d.root_element().descendants().filter(|n|n.is_element()&&local(*n)=="variable"){if let Some(s)=v.text(){add(s.trim())?;}}},
    Network::Unsupported(_)=>{}
   }}
  }
  self.devices=devs.into_values().collect();Ok(())
 }
 pub fn program(&self,name:&str)->Option<&Pou>{self.programs.iter().find(|p|p.name.eq_ignore_ascii_case(name))}
 /// All discovered device tags use the same offsets as the MELSEC IL engine.
 /// Address-backed labels resolve to those canonical tags; no duplicated image.
 pub fn load_memory(&self)->Result<Memory>{
  let mut m=Memory::default();for d in &self.devices{if self.config.series==Series::Legacy{mitsubishi_il::declare_device(&mut m,&d.canonical)?;}else{declare_series_device(&mut m,d)?;}}
  let mut initialized=HashSet::new();
  for v in &self.globals{load_var(v,&v.name,Area::Marker,&self.config,&mut m,&mut initialized)?;}
  for p in &self.programs{for v in &p.variables{
   if !matches!(v.section.as_str(),"localVars"|"inputVars"|"outputVars"|"tempVars"|"externalVars"){return Err(format!("unsupported POU variable section {}",v.section));}
   if v.section=="externalVars"{let g=self.globals.iter().find(|g|g.name.eq_ignore_ascii_case(&v.name)).ok_or("unknown external label")?;if g.datatype!=v.datatype||v.address.is_some()||v.initial.is_some(){return Err("external label mismatch".into());}continue;}
   load_var(v,&format!("{}.{}",p.name,v.name),Area::Local,&self.config,&mut m,&mut initialized)?;
  }}Ok(m)
 }
 fn resolve(&self,p:&Pou,s:&str,m:&Memory)->Result<String>{
  let s=s.trim();let global=self.globals.iter().find(|v|v.name.eq_ignore_ascii_case(s));
  let (v,name)=if let Some(v)=p.variables.iter().find(|v|v.name.eq_ignore_ascii_case(s)){
   if v.section=="externalVars"{let g=global.ok_or("missing external label")?;(Some(g),g.name.clone())}else{(Some(v),format!("{}.{}",p.name,v.name))}
  }else if let Some(v)=global{(Some(v),v.name.clone())}else{(None,s.into())};
  let resolved=if let Some(v)=v{if let Some(a)=&v.address{device(a,&self.config)?.name()}else{name}}
   else if device_like(s){device(s,&self.config)?.name()}else{name};
  if m.find(&resolved).is_none(){return Err(format!("unresolved GX symbol {s}"));}Ok(resolved)
 }
 /// Compile selected POU, not an implicit task schedule. FC/FB calling and
 /// automatic local frame/instance setup remain the caller's responsibility.
 pub fn compile_program(&self,name:&str,m:&Memory,budget:usize)->Result<MixedProgram>{
  let p=self.program(name).ok_or("unknown GX POU")?;let mut calls=vec![];
  for (i,n) in p.networks.iter().enumerate(){
   let body=(||->Result<Body>{match n{
    Network::St(s)=>{let s=st_map(s,|w|if device_like(w)||self.globals.iter().chain(&p.variables).any(|v|v.name.eq_ignore_ascii_case(w)){self.resolve(p,w,m)}else{Ok(w.into())})?;Body::compile(Language::St,&s,m,budget)},
    Network::Il(s)=>self.compile_il(p,s,m,budget),
    Network::Listed(rows)=>{let mut s=String::new();for row in rows{
     if !row.pi.is_empty(){return Err("P/I statement unsupported".into());}
     if row.mnemonic.is_empty(){continue;}
     s.push_str(&row.mnemonic);for arg in &row.operands{s.push(' ');s.push_str(arg);}s.push('\n');
    }self.compile_il(p,&s,m,budget)},
    Network::LadderXml(s)=>{let graph=self.lower_ladder(p,s,m)?;Ok(Body::Compiled{language:Language::Fbd,vm:fbd::compile(&[graph],m,budget)?})},
    Network::Unsupported(_)=>Err("unsupported GX network body".into())
   }})().map_err(|e|format!("{} network {}: {e}",p.name,i+1))?;
   calls.push(Call::network(&format!("Network_{i}"),body,m)?);
  }MixedProgram::new(calls)
 }
 fn compile_il(&self,p:&Pou,s:&str,m:&Memory,budget:usize)->Result<Body>{
  let s=il_map(s,|w|if device_like(w)||self.globals.iter().chain(&p.variables).any(|v|v.name.eq_ignore_ascii_case(w)){self.resolve(p,w,m)}else{Ok(w.into())})?;
  Ok(Body::Compiled{language:Language::Il,vm:mitsubishi_il::compile_with_config(&s,m,budget,&self.config.timers)?})
 }
 fn lower_ladder(&self,p:&Pou,s:&str,m:&Memory)->Result<fbd::Network>{
  let doc=xml(s)?;let root=doc.root_element();
  let mut nodes=Vec::new();let mut wires=Vec::new();let mut outputs=HashMap::<String,String>::new();let mut ids=HashSet::new();
  let mut pending=Vec::<(String,Vec<String>,String)>::new();let mut right=Vec::new();let mut reads=HashSet::new();let mut writes=HashSet::new();
  fn pin(n:&str,p:&str)->fbd::Pin{fbd::Pin{node:n.into(),pin:p.into()}}
  fn wire(a:&str,b:&str,p:&str)->fbd::Wire{fbd::Wire{from:pin(a,"OUT"),to:pin(b,p)}}
  fn add(nodes:&mut Vec<fbd::Node>,kind:fbd::Kind)->String{let id=format!("n{}",nodes.len());nodes.push(fbd::Node{id:id.clone(),kind});id}
  fn incoming(n:Node<'_,'_>)->Result<Vec<String>>{
   let input=child(n,"connectionPointIn").ok_or("missing ladder input")?;
   let mut src=vec![];for c in children(input){if local(c)=="connection"{if c.attribute("formalParameter").is_some(){return Err("unsupported formal pin".into());}src.push(attr(c,"refLocalId")?.into());}else if local(c)!="relPosition"{return Err("unknown ladder input element".into());}}
   if src.is_empty(){return Err("unconnected ladder input".into());}Ok(src)
  }
  for n in children(root){
   if local(n)=="comment"{continue;}
   let id=attr(n,"localId")?.to_owned();if !ids.insert(id.clone()){return Err("duplicate ladder localId".into());}
   match local(n){
    "leftPowerRail"=>{if children(n).any(|c|!matches!(local(c),"position"|"connectionPointOut")){return Err("unsupported left rail".into());}outputs.insert(id,add(&mut nodes,fbd::Kind::Constant(Value::Bool(true))));},
    "contact"|"coil"=>{
     if children(n).any(|c|!matches!(local(c),"position"|"connectionPointIn"|"connectionPointOut"|"variable"))||n.attribute("edge").is_some_and(|s|s!="none"){return Err("unsupported ladder contact/coil element".into());}
     let v=child(n,"variable").and_then(|x|x.text()).ok_or("missing ladder variable")?;
     let resolved=self.resolve(p,v,m)?;let tag=m.find(&resolved).ok_or("unknown ladder tag")?;
     let neg=match n.attribute("negated").unwrap_or("false"){"true"|"1"=>true,"false"|"0"=>false,_=>return Err("invalid negation".into())};
     let storage=n.attribute("storage").unwrap_or("none");
     let src=incoming(n)?;
     if local(n)=="contact"{reads.insert(tag);if storage!="none"{return Err("unsupported contact storage".into());}let read=add(&mut nodes,fbd::Kind::Contact{tag,nc:neg});let and=add(&mut nodes,fbd::Kind::And);
      wires.push(wire(&read,&and,"IN2"));outputs.insert(id,and.clone());pending.push((and,src,"IN1".into()));
     }else{
      let mode=match(storage,neg){("none",false)=>fbd::Coil::Normal,("none",true)=>fbd::Coil::Negated,("set",false)=>fbd::Coil::Set,("reset",false)=>fbd::Coil::Reset,_=>return Err("unsupported coil mode".into())};
      // Timer/counter coils must use listed IL with a preset, not a BOOL write.
      if Device::parse(&resolved).is_ok_and(|d|matches!(d.kind,DeviceKind::T|DeviceKind::C)){return Err("timer/counter ladder coil requires listed IL preset".into());}
      if !writes.insert(tag){return Err("duplicate coil destination".into());}let coil=add(&mut nodes,fbd::Kind::Coil{tag,mode});pending.push((coil,src,"IN".into()));right.push(id);
     }
    },
    "rightPowerRail"=>{for cp in children(n).filter(|c|local(*c)=="connectionPointIn"){for c in children(cp).filter(|c|local(*c)=="connection"){pending.push((String::new(),vec![attr(c,"refLocalId")?.into()],String::new()));}}},
    _=>return Err(format!("unsupported ladder node {}",local(n)))
   }
  }
  for (dst,src,port) in pending{
   if dst.is_empty(){if src.iter().any(|s|!right.contains(s)){return Err("right rail must follow terminal coil".into());}continue;}
   let mut sources=src.iter().map(|s|outputs.get(s).cloned().ok_or("unknown source or coil continuation")).collect::<std::result::Result<Vec<_>,_>>()?.into_iter();
   let mut from=sources.next().ok_or("empty ladder wire")?;
   for other in sources{let or=add(&mut nodes,fbd::Kind::Or);wires.push(wire(&from,&or,"IN1"));wires.push(wire(&other,&or,"IN2"));from=or;}
   wires.push(wire(&from,&dst,&port));
  }
  if right.is_empty(){return Err("ladder has no output coil".into());}
  // FBD graph reads are evaluated before stores. Multiple-coil feedback
  // can require vendor rung-order semantics; do not guess that order.
  if writes.len()>1&&reads.iter().any(|t|writes.contains(t)){return Err("multi-coil ladder feedback requires explicit rung boundaries".into());}
  Ok(fbd::Network{nodes,wires})
 }
}
fn load_var(v:&Variable,name:&str,area:Area,config:&Config,m:&mut Memory,initialized:&mut HashSet<TagId>)->Result<()>{
 let initial=v.datatype.initial(v.initial.as_deref())?;
 if let Some(a)=&v.address{
  let d=device(a,config)?;let id=m.find(&d.name()).ok_or("missing device declaration")?;
  if std::mem::discriminant(m.read(id)?)!=std::mem::discriminant(&initial){return Err(format!("device datatype mismatch for {name}"));}
  if v.initial.is_some(){if !initialized.insert(id){return Err("multiple initializers for one device".into());}
   // Device defaults are owned by the device declaration; reject nonzero
   // initial values until initialization can be applied across CPU RESET.
   if initial!=initial.zero(){return Err("nonzero mapped-device initial value unsupported".into());}}
 }else{m.declare(name,area,None,initial)?;}
 Ok(())
}

// Separate, nonoverlapping synthetic process image for extended profiles.
// Canonical X/Y names remain octal internally for compatibility with IL.
fn declare_series_device(m:&mut Memory,d:&GxDevice)->Result<TagId>{
 use crate::memory::Address;
 let n=u32::from(d.number);
 let (area,offset,bit)=match d.kind{
 DeviceKind::X=>(Area::Input,n/8,Some((n%8)as u8)),
 DeviceKind::Y=>(Area::Output,n/8,Some((n%8)as u8)),
 DeviceKind::M=>(Area::Marker,n/8,Some((n%8)as u8)),
 DeviceKind::S=>(Area::Marker,16384+n/8,Some((n%8)as u8)),
 DeviceKind::T=>(Area::Marker,18432+n/8,Some((n%8)as u8)),
 DeviceKind::C=>(Area::Marker,20480+n/8,Some((n%8)as u8)),
 DeviceKind::D=>(Area::Marker,32768+n*2,None),
 DeviceKind::SM=>(Area::Input,16384+n/8,Some((n%8)as u8)),
 DeviceKind::SD=>(Area::Input,32768+n*2,None),
 };
 m.declare(&d.canonical,area,Some(Address{area,offset,bit}),d.datatype.initial(None)?)
}
