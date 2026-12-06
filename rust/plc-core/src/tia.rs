//! Siemens Openness SimaticML import. Extraction is deliberately separate from
//! strict executable lowering. Unknown vendor elements are retained, never run.
use crate::{memory::{Memory,Area,Address,Value,Result,TagId},mixed::{Body,Call,Language,MixedProgram},fbd};
use roxmltree::{Document,Node};
use std::{collections::{HashMap,HashSet},io::{Read,Seek},path::Path};
const MAX_XML:usize=16*1024*1024;
const MAX_TOTAL:usize=128*1024*1024;
const MAX_FILES:usize=4096;
const MAX_ITEMS:usize=200_000;
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum TiaType{Bool,Byte,SInt,USInt,Int,Word,UInt,DInt,DWord,UDInt,LInt,ULInt,Real,LReal,Time,LTime,String(u16),Struct,Void,Unsupported(String)}
impl TiaType{
 pub fn parse(s:&str)->Self{
  let u=s.trim().to_ascii_uppercase();match u.as_str(){
   "BOOL"=>Self::Bool,"BYTE"=>Self::Byte,"SINT"=>Self::SInt,"USINT"=>Self::USInt,
   "INT"=>Self::Int,"WORD"=>Self::Word,"UINT"=>Self::UInt,"DINT"=>Self::DInt,"DWORD"=>Self::DWord,"UDINT"=>Self::UDInt,
   "LINT"=>Self::LInt,"ULINT"=>Self::ULInt,"REAL"=>Self::Real,"LREAL"=>Self::LReal,"TIME"=>Self::Time,"LTIME"=>Self::LTime,
   "STRING"=>Self::String(254),"STRUCT"=>Self::Struct,"VOID"=>Self::Void,
   _=>{if let Some(n)=u.strip_prefix("STRING[").and_then(|s|s.strip_suffix(']')).and_then(|s|s.trim().parse::<u16>().ok()).filter(|n|(1..=254).contains(n)){Self::String(n)}else{Self::Unsupported(s.into())}}
  }
 }
 pub fn initial(&self,s:Option<&str>)->Result<Value>{
  let raw=s.unwrap_or("").trim();let default=raw.is_empty();
  let num=raw.rsplit_once('#').map_or(raw,|(_,v)|v);
  let signed=|v:&str|->Result<i64>{if default{Ok(0)}else{v.parse::<i64>().map_err(|_|format!("invalid integer start value {raw}"))}};
  let unsigned=||->Result<u64>{
   if default{return Ok(0);}
   let u=raw.to_ascii_uppercase();let u=u.replace('_',"");
   if let Some((_,digits))=u.rsplit_once("16#"){u64::from_str_radix(digits,16).map_err(|_|"invalid hex start value".into())}
   else if let Some((_,digits))=u.rsplit_once("2#"){u64::from_str_radix(digits,2).map_err(|_|"invalid binary start value".into())}
   else{num.parse().map_err(|_|"invalid unsigned start value".into())}
  };
  let real=||->Result<f64>{if default{Ok(0.0)}else{let v=num.parse::<f64>().map_err(|_|"invalid real start value")?;if !v.is_finite(){return Err("nonfinite start value".into());}Ok(v)}};
  Ok(match self{
   Self::Bool=>Value::Bool(match raw.to_ascii_uppercase().as_str(){""|"FALSE"|"0"|"BOOL#FALSE"=>false,"TRUE"|"1"|"BOOL#TRUE"=>true,_=>return Err("invalid BOOL start value".into())}),
   Self::Byte|Self::USInt=>Value::Byte(u8::try_from(unsigned()?).map_err(|_|"BYTE range")?),
   Self::SInt=>Value::SInt(i8::try_from(signed(num)?).map_err(|_|"SINT range")?),
   Self::Int=>Value::Int(i16::try_from(signed(num)?).map_err(|_|"INT range")?),
   Self::Word=>Value::Int(u16::try_from(unsigned()?).map_err(|_|"WORD range")? as i16),
   Self::DInt=>Value::DInt(i32::try_from(signed(num)?).map_err(|_|"DINT range")?),
   Self::DWord=>Value::DInt(u32::try_from(unsigned()?).map_err(|_|"DWORD range")? as i32),
   Self::LInt=>Value::LInt(signed(num)?),Self::ULInt=>Value::ULInt(unsigned()?),
   Self::Real=>{let f=real()? as f32;if !f.is_finite(){return Err("REAL range".into());}Value::Real(f)},Self::LReal=>Value::LReal(real()?),
   Self::Time=>Value::Time(if default{0}else{time_ms(raw)?}),
   Self::String(n)=>{let text=if default{""}else{raw.strip_prefix('\'').and_then(|v|v.strip_suffix('\'')).ok_or("expected quoted STRING start value")?};if text.len()>usize::from(*n)||text.contains('\0')||text.contains('\'')||text.contains('$'){return Err("unsupported STRING escape or length".into());}Value::String(text.into())},
   _=>return Err(format!("unsupported runtime datatype {self:?}"))
  })
 }
 fn width(&self)->Option<u32>{Some(match self{Self::Bool|Self::Byte|Self::USInt|Self::SInt=>1,Self::Int|Self::Word=>2,Self::DInt|Self::DWord|Self::Real=>4,Self::LInt|Self::ULInt|Self::LReal=>8,_=>return None})}
}
fn time_ms(raw:&str)->Result<i64>{
 let u=raw.to_ascii_lowercase();let s=u.strip_prefix("time#").or_else(||u.strip_prefix("t#")).ok_or("TIME literal requires T#")?;
 let mut rest=s;let mut sum=0i64;
 while !rest.is_empty(){
  let i=rest.bytes().take_while(|b|b.is_ascii_digit()).count();if i==0{return Err("invalid TIME literal".into());}
  let n=rest[..i].parse::<i64>().map_err(|_|"TIME range")?;rest=&rest[i..];
  let (unit,mul)=if rest.starts_with("ms"){("ms",1)}else if rest.starts_with('d'){("d",86400000)}else if rest.starts_with('h'){("h",3600000)}else if rest.starts_with('m'){("m",60000)}else if rest.starts_with('s'){("s",1000)}else{return Err("invalid TIME unit".into());};
  sum=sum.checked_add(n.checked_mul(mul).ok_or("TIME overflow")?).ok_or("TIME overflow")?;rest=&rest[unit.len()..];rest=rest.strip_prefix('_').unwrap_or(rest);
 }if s.is_empty()||sum>i64::from(i32::MAX){return Err("Siemens TIME range".into());}Ok(sum)
}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub enum BlockKind{Ob,Fc,Fb,GlobalDb,InstanceDb}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum NetworkLanguage{Lad,Fbd,Stl,Scl,Other(String)}
impl NetworkLanguage{fn parse(s:&str)->Self{match s.to_ascii_uppercase().as_str(){"LAD"|"KOP"=>Self::Lad,"FBD"|"FUP"=>Self::Fbd,"STL"|"AWL"=>Self::Stl,"SCL"|"ST"=>Self::Scl,_=>Self::Other(s.into())}}}
#[derive(Clone,Debug)]
pub struct Variable{
 pub name:String,pub datatype:TiaType,pub vendor_type:String,pub section:String,pub address:Option<String>,
 pub start_value:Option<String>,pub remanence:Option<String>,pub informative:bool,pub members:Vec<Variable>,
}
#[derive(Clone,Debug)]
pub struct Access{pub uid:String,pub scope:String,pub symbol:Vec<String>,pub address:Option<String>,pub constant_type:Option<String>,pub constant:Option<String>,pub complex:bool}
#[derive(Clone,Debug)]
pub struct Part{pub uid:String,pub name:String,pub kind:String,pub negated:Vec<String>,pub card:Option<usize>,pub templates:Vec<(String,String)>,pub complex:bool}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Endpoint{Rail,Name{uid:String,pin:String},Ident(String),Open,Unsupported(String)}
#[derive(Clone,Debug)]
pub struct Wire{pub uid:String,pub endpoints:Vec<Endpoint>}
#[derive(Clone,Debug,Default)]
pub struct FlgNet{pub accesses:Vec<Access>,pub parts:Vec<Part>,pub wires:Vec<Wire>}
#[derive(Clone,Debug)]
pub struct Statement{pub mnemonic:String,pub operands:Vec<Access>,pub label:Option<String>,pub unsupported:bool}
#[derive(Clone,Debug)]
pub enum NetworkBody{Empty,Graph(FlgNet),StatementList(Vec<Statement>),Text(String),Unsupported(String)}
#[derive(Clone,Debug)]
pub struct Network{pub id:String,pub language:NetworkLanguage,pub source_xml:String,pub body:NetworkBody}
#[derive(Clone,Debug)]
pub struct Block{pub name:String,pub number:u32,pub kind:BlockKind,pub namespace:String,pub language:NetworkLanguage,pub layout:Option<String>,pub instance_of:Option<String>,pub secondary_type:Option<String>,pub variables:Vec<Variable>,pub networks:Vec<Network>,pub source_file:String}
#[derive(Clone,Debug,Default)]
pub struct TiaProject{pub udts:Vec<Udt>,pub versions:Vec<String>,pub blocks:Vec<Block>,pub tags:Vec<Variable>,pub warnings:Vec<String>}
#[derive(Clone,Debug)]
pub struct Udt{pub name:String,pub namespace:String,pub members:Vec<Variable>}
fn name<'a,'i:'a>(n:Node<'a,'i>)->&'a str{n.tag_name().name()}
fn children<'a,'i:'a>(n:Node<'a,'i>)->impl Iterator<Item=Node<'a,'i>>{n.children().filter(|c|c.is_element())}
fn child<'a,'i:'a>(n:Node<'a,'i>,key:&str)->Option<Node<'a,'i>>{children(n).find(|c|name(*c)==key)}
fn text(n:Node<'_,'_>,key:&str)->Option<String>{child(n,key).and_then(|c|c.text()).map(|s|s.trim().to_owned()).filter(|s|!s.is_empty())}
fn attr(n:Node<'_,'_>,key:&str)->String{n.attribute(key).unwrap_or("").to_owned()}
fn required(s:Option<String>,what:&str)->Result<String>{s.filter(|s|!s.is_empty()&&s.len()<=4096).ok_or_else(||format!("missing/invalid {what}"))}
fn member(n:Node<'_,'_>,section:&str,depth:usize)->Result<Variable>{
 if depth>32{return Err("TIA interface nesting limit".into());}
 let vendor_type=required(n.attribute("Datatype").map(str::to_owned),"member datatype")?;
 let mut members=Vec::new();
 for c in children(n){
  if name(c)=="Member"{members.push(member(c,section,depth+1)?);}
  else if name(c)=="Sections"{for sec in children(c).filter(|c|name(*c)=="Section"){for m in children(sec).filter(|c|name(*c)=="Member"){members.push(member(m,section,depth+1)?);}}}
 }
 Ok(Variable{name:required(n.attribute("Name").map(str::to_owned),"member name")?,datatype:TiaType::parse(&vendor_type),vendor_type,section:section.into(),
 address:n.attribute("Address").or_else(||n.attribute("LogicalAddress")).map(str::to_owned),start_value:text(n,"StartValue"),remanence:n.attribute("Remanence").map(str::to_owned),informative:n.attribute("Informative")==Some("true"),members})
}
fn access(n:Node<'_,'_>)->Access{
 let symbol=child(n,"Symbol");
 let parts=symbol.map(|s|children(s).filter(|c|name(*c)=="Component").map(|c|attr(c,"Name")).collect()).unwrap_or_default();
 let mut complex=symbol.is_some_and(|s|children(s).any(|c|name(c)!="Component"||children(c).next().is_some()));
 let addr=child(n,"Address");
 let address=addr.and_then(|a|{
  if let Some(s)=a.attribute("LogicalAddress"){return Some(s.into());}
  let bit:u32=a.attribute("BitOffset")?.parse().ok()?;
  let ty=TiaType::parse(a.attribute("Type")?);let area=a.attribute("Area")?;
  let (prefix,sub)=if area=="DB"{(format!("DB{}.DB",a.attribute("BlockNumber")?),"X")}else{(area.to_owned(),"")};
  if ty==TiaType::Bool{Some(format!("{prefix}{sub}{}.{}",bit/8,bit%8))}
  else if bit%8==0{let size=match ty.width()?{1=>"B",2=>"W",4=>"D",8=>"L",_=>return None};Some(format!("{prefix}{size}{}",bit/8))}else{None}
 });
 if addr.is_some()&&address.is_none(){complex=true;}
 let constant=child(n,"Constant");
 Access{uid:attr(n,"UId"),scope:attr(n,"Scope"),symbol:parts,address,constant_type:constant.and_then(|c|text(c,"ConstantType")),constant:constant.and_then(|c|text(c,"ConstantValue")),complex}
}
fn flg(n:Node<'_,'_>)->FlgNet{
 let mut f=FlgNet::default();
 if let Some(parts)=child(n,"Parts"){for p in children(parts){
  if name(p)=="Access"{f.accesses.push(access(p));}
  else{
   let card=children(p).find(|c|name(*c)=="TemplateValue"&&c.attribute("Name")==Some("Card")).and_then(|c|c.text()).and_then(|s|s.parse().ok());
   f.parts.push(Part{uid:attr(p,"UId"),name:p.attribute("Name").map(str::to_owned).or_else(||child(p,"CallInfo").map(|c|attr(c,"Name"))).unwrap_or_default(),kind:name(p).into(),
    negated:children(p).filter(|c|name(*c)=="Negated").map(|c|attr(c,"Name")).collect(),card,templates:children(p).filter(|c|name(*c)=="TemplateValue").map(|c|(attr(c,"Name"),c.text().unwrap_or("").trim().into())).collect(),
    complex:children(p).any(|c|!matches!(name(c),"Negated"|"TemplateValue"))||p.attribute("DisabledENO")==Some("true")});
  }
 }}
 if let Some(wires)=child(n,"Wires"){for w in children(wires){
  f.wires.push(Wire{uid:attr(w,"UId"),endpoints:children(w).map(|e|match name(e){"Powerrail"=>Endpoint::Rail,"NameCon"=>Endpoint::Name{uid:attr(e,"UId"),pin:attr(e,"Name")},"IdentCon"=>Endpoint::Ident(attr(e,"UId")),"OpenCon"=>Endpoint::Open,_=>Endpoint::Unsupported(name(e).into())}).collect()});
 }}f
}
fn statements(n:Node<'_,'_>)->Vec<Statement>{
 children(n).map(|s|{
  let tok=child(s,"StlToken");
  Statement{mnemonic:tok.map(|t|attr(t,"Text")).unwrap_or_default(),operands:children(s).filter(|c|name(*c)=="Access").map(access).collect(),
   label:child(s,"LabelDeclaration").and_then(|c|c.attribute("Name").map(str::to_owned).or_else(||c.text().map(str::to_owned))),
   unsupported:name(s)!="StlStatement"||children(s).any(|c|!matches!(name(c),"StlToken"|"Access"|"LabelDeclaration"|"Comment"|"LineComment"))||tok.is_some_and(|t|children(t).any(|c|name(c)!="IntegerAttribute"))}
 }).collect()
}
fn network(n:Node<'_,'_>,xml:&str,default:&NetworkLanguage)->Result<Network>{
 let a=child(n,"AttributeList").ok_or("compile unit has no AttributeList")?;
 let language=text(a,"ProgrammingLanguage").map(|s|NetworkLanguage::parse(&s)).unwrap_or_else(||default.clone());
 let source=child(a,"NetworkSource").ok_or("compile unit has no NetworkSource")?;
 let body=match child(source,"FlgNet").or_else(||children(source).next()){
  Some(c)=>match name(c){"FlgNet"=>NetworkBody::Graph(flg(c)),"StatementList"=>NetworkBody::StatementList(statements(c)),
   "StructuredText"|"STL"|"Source" if children(c).next().is_none()=>NetworkBody::Text(c.text().unwrap_or("").to_owned()),
   other=>NetworkBody::Unsupported(other.into())},
  None=>{let s=source.text().unwrap_or("").trim();if s.is_empty(){NetworkBody::Empty}else{NetworkBody::Text(s.into())}}
 };
 Ok(Network{id:attr(n,"ID"),language,source_xml:xml[source.range()].to_owned(),body})
}
fn parse_block(n:Node<'_,'_>,xml:&str,file:&str,kind:BlockKind)->Result<Block>{
 let a=child(n,"AttributeList").ok_or("block has no AttributeList")?;
 let language=NetworkLanguage::parse(&text(a,"ProgrammingLanguage").unwrap_or_default());
 let mut variables=Vec::new();
 if let Some(interface)=child(a,"Interface").and_then(|i|child(i,"Sections")){
  for sec in children(interface).filter(|c|name(*c)=="Section"){let section=attr(sec,"Name");for m in children(sec).filter(|c|name(*c)=="Member"){variables.push(member(m,&section,0)?);}}
 }
 let mut networks=Vec::new();
 if let Some(list)=child(n,"ObjectList"){for c in children(list).filter(|c|name(*c)=="SW.Blocks.CompileUnit"){networks.push(network(c,xml,&language)?);}}
 Ok(Block{name:required(text(a,"Name"),"block name")?,number:text(a,"Number").ok_or("missing block number")?.parse().map_err(|_|"invalid block number")?,
 kind,namespace:text(a,"Namespace").unwrap_or_default(),language,layout:text(a,"MemoryLayout"),instance_of:text(a,"InstanceOfName"),secondary_type:text(a,"SecondaryType"),variables,networks,source_file:file.into()})
}
fn parse_tag(n:Node<'_,'_>)->Result<Variable>{
 let a=child(n,"AttributeList").ok_or("PLC tag has no AttributeList")?;
 let vendor_type=required(text(a,"DataTypeName"),"tag type")?;
 Ok(Variable{name:required(text(a,"Name"),"tag name")?,datatype:TiaType::parse(&vendor_type),vendor_type,section:"Global".into(),address:text(a,"LogicalAddress"),start_value:text(a,"StartValue"),remanence:text(a,"Remanence"),informative:false,members:vec![]})
}
fn decode_xml(b:&[u8])->Result<String>{
 if b.starts_with(&[0xff,0xfe])||b.starts_with(&[0xfe,0xff]){
  if b.len()%2!=0{return Err("invalid UTF-16 XML".into());}let le=b[0]==0xff;
  let units:Vec<_>=b[2..].chunks_exact(2).map(|c|if le{u16::from_le_bytes([c[0],c[1]])}else{u16::from_be_bytes([c[0],c[1]])}).collect();
  return String::from_utf16(&units).map_err(|_|"invalid UTF-16 XML".into());
 }
 String::from_utf8(b.strip_prefix(&[0xef,0xbb,0xbf]).unwrap_or(b).to_vec()).map_err(|_|"invalid UTF-8 XML".into())
}
impl TiaProject{
 pub fn from_xml(xml:&str)->Result<Self>{let mut p=Self::default();p.add_xml("memory.xml",xml)?;Ok(p)}
 /// Add one exported file transactionally; unknown document objects are reported.
 pub fn add_xml(&mut self,file:&str,xml:&str)->Result<()>{
  if xml.len()>MAX_XML{return Err("TIA XML size limit".into());}
  let d=Document::parse_with_options(xml,roxmltree::ParsingOptions{allow_dtd:false,nodes_limit:MAX_ITEMS as u32,..Default::default()}).map_err(|e|format!("{file}: {e}"))?;
  let root=d.root_element();if name(root)!="Document"{return Err(format!("{file}: expected SimaticML Document"));}
  let mut udts=Vec::new();let mut blocks=Vec::new();let mut tags=Vec::new();let mut warnings=Vec::new();let mut versions=Vec::new();
  for n in children(root){
   let kind=match name(n){"SW.Blocks.OB"=>Some(BlockKind::Ob),"SW.Blocks.FC"=>Some(BlockKind::Fc),"SW.Blocks.FB"=>Some(BlockKind::Fb),"SW.Blocks.GlobalDB"|"SW.Blocks.DB"=>Some(BlockKind::GlobalDb),"SW.Blocks.InstanceDB"=>Some(BlockKind::InstanceDb),_=>None};
   if let Some(k)=kind{blocks.push(parse_block(n,xml,file,k)?);}
   else if name(n)=="SW.Types.PlcStruct"{
    let a=child(n,"AttributeList").ok_or("UDT missing attributes")?;
    let sections=child(a,"Interface").and_then(|i|child(i,"Sections")).ok_or("UDT missing interface")?;
    let mut members=Vec::new();for sec in children(sections).filter(|c|name(*c)=="Section"){for v in children(sec).filter(|c|name(*c)=="Member"){members.push(member(v,"None",0)?);}}
    udts.push(Udt{name:required(text(a,"Name"),"UDT name")?,namespace:text(a,"Namespace").unwrap_or_default(),members});
   }
   else if name(n)=="SW.Tags.PlcTagTable"{if let Some(o)=child(n,"ObjectList"){for t in children(o).filter(|t|name(*t)=="SW.Tags.PlcTag"){tags.push(parse_tag(t)?);}}}
   else if name(n)=="Engineering"{if let Some(v)=n.attribute("version"){versions.push(v.to_owned());}}
   else if name(n)!="DocumentInfo"{warnings.push(format!("{file}: unhandled document object {}",name(n)));}
  }
  if self.blocks.len()+blocks.len()+self.tags.len()+tags.len()>MAX_ITEMS{return Err("TIA project item limit".into());}
  let mut names=HashSet::new();let mut nums=HashSet::new();
  for b in self.blocks.iter().chain(&blocks){
   if !names.insert((b.namespace.to_ascii_lowercase(),b.name.to_ascii_lowercase()))||!nums.insert((match b.kind{BlockKind::InstanceDb=>BlockKind::GlobalDb,k=>k},b.number)){return Err(format!("duplicate TIA block {}",b.name));}
  }
  let mut names=HashSet::new();for t in self.tags.iter().chain(&tags){if !names.insert(t.name.to_ascii_lowercase()){return Err(format!("duplicate TIA global tag {}",t.name));}}
  let mut type_names=HashSet::new();
  for u in self.udts.iter().chain(&udts){if !type_names.insert((u.namespace.to_ascii_lowercase(),u.name.to_ascii_lowercase())){return Err("duplicate UDT".into());}}
  if self.udts.len()+udts.len()>MAX_ITEMS{return Err("UDT limit".into());}
  self.udts.extend(udts);self.blocks.extend(blocks);self.tags.extend(tags);self.warnings.extend(warnings);for v in versions{if !self.versions.contains(&v){self.versions.push(v);}}Ok(())
 }
 pub fn from_files<P:AsRef<Path>>(files:&[P])->Result<Self>{
  if files.is_empty()||files.len()>MAX_FILES{return Err("invalid XML file count".into());}
  let mut p=Self::default();let mut total=0usize;
  for path in files{let path=path.as_ref();let f=std::fs::File::open(path).map_err(|e|e.to_string())?;let mut b=Vec::new();f.take(MAX_XML as u64+1).read_to_end(&mut b).map_err(|e|e.to_string())?;
   total=total.checked_add(b.len()).ok_or("archive size overflow")?;if b.len()>MAX_XML||total>MAX_TOTAL{return Err("XML size limit".into());}
   p.add_xml(&path.to_string_lossy(),&decode_xml(&b)?)?;
  }p.nonempty()?;Ok(p)
 }
 /// ZIP containing exported SimaticML files; does not extract paths to disk.
 /// Native .ap17/.ap18 project databases and .zap archives without XML exports
 /// are not reverse engineered by this API.
 pub fn from_zip<R:Read+Seek>(reader:R)->Result<Self>{
  let mut zip=zip::ZipArchive::new(reader).map_err(|e|format!("not an XML export ZIP: {e}"))?;
  if zip.len()>MAX_FILES{return Err("archive entry limit".into());}
  let mut p=Self::default();let mut total=0usize;let mut count=0;
  for i in 0..zip.len(){
   let entry=zip.by_index(i).map_err(|e|e.to_string())?;
   if entry.is_dir()||!entry.name().to_ascii_lowercase().ends_with(".xml"){continue;}
   if entry.size()>MAX_XML as u64{return Err("XML archive entry limit".into());}
   let file=entry.name().to_owned();let mut b=Vec::new();entry.take(MAX_XML as u64+1).read_to_end(&mut b).map_err(|e|e.to_string())?;
   total=total.checked_add(b.len()).ok_or("archive size overflow")?;if b.len()>MAX_XML||total>MAX_TOTAL{return Err("XML archive size limit".into());}
   p.add_xml(&file,&decode_xml(&b)?)?;count+=1;
  }
  if count==0{return Err("archive has no exported XML files".into());}p.nonempty()?;Ok(p)
 }
 fn nonempty(&self)->Result<()>{if self.blocks.is_empty()&&self.tags.is_empty()&&self.udts.is_empty(){Err("no supported SimaticML project objects".into())}else{Ok(())}}
 pub fn block(&self,name:&str)->Option<&Block>{self.blocks.iter().find(|b|b.name==name&&b.namespace.is_empty()).or_else(||self.blocks.iter().find(|b|format!("{}.{}",b.namespace,b.name)==name))}
 /// Strictly load all globals/DBs. Symbolic DB fields without explicit offsets
 /// do not receive invented absolute addresses or a Siemens optimized layout.
 pub fn load_memory(&self)->Result<Memory>{
  let mut m=Memory::default();
  for t in &self.tags{let addr=t.address.as_deref().ok_or_else(||format!("tag {} has no logical address",t.name))?;let a=parse_address(addr,&t.datatype)?;let id=m.declare(&t.name,a.area,Some(a),t.datatype.initial(t.start_value.as_deref())?).map_err(|e|format!("tag {}: {e}",t.name))?;if a.area==Area::Marker&&t.remanence.as_deref().is_some_and(|r|r.eq_ignore_ascii_case("Retain")){m.set_retain(id,true)?;}}
  for b in &self.blocks{if matches!(b.kind,BlockKind::GlobalDb|BlockKind::InstanceDb){self.declare_expanded(&mut m,&qualified(b),Area::Db(b.number),&b.variables,&b.namespace)?;}}
  Ok(m)
 }
 /// Compile one selected block. Caller chooses OB scheduling and FC/FB ports.
 /// OB/FC local scalar declarations are allocated into a staged memory image;
 /// FB requires an explicit matching instance DB. No vendor CALL linking yet.
 pub fn compile_block(&self,name:&str,instance_db:Option<&str>,m:&mut Memory,budget:usize)->Result<MixedProgram>{
  let b=self.block(name).ok_or("unknown TIA block")?;
  let mut staged=m.clone();
  let local=match b.kind{
   BlockKind::Ob|BlockKind::Fc=>{if instance_db.is_some(){return Err("OB/FC does not accept an instance DB".into());}let p=qualified(b);self.declare_expanded(&mut staged,&p,Area::Local,&b.variables,&b.namespace)?;p},
   BlockKind::Fb=>{let db=self.block(instance_db.ok_or("FB requires instance DB")?).ok_or("unknown instance DB")?;
    if db.kind!=BlockKind::InstanceDb||!db.instance_of.as_deref().is_some_and(|n|n==b.name||n==qualified(b)){return Err("FB instance DB type mismatch".into());}
    qualified(db)
   },
   _=>return Err("DB has no executable body".into())
  };
  let calls=self.compile_networks(b,&local,&staged,budget,&mut vec![],&mut HashSet::new())?;
  let p=MixedProgram::new(calls)?;*m=staged;Ok(p)
 }
 fn compile_networks(&self,b:&Block,local:&str,staged:&Memory,budget:usize,stack:&mut Vec<String>,instances:&mut HashSet<String>)->Result<Vec<Call>>{
  if stack.len()>=8||stack.iter().any(|n|n==&qualified(b)){return Err("recursive or deeply nested TIA FB".into());}stack.push(qualified(b));
  let mut calls=Vec::new();let mut stl=String::new();
  // Adjacent STL networks are compiled together to preserve accumulator state
  // and labels. Other networks keep their separate graph scan boundaries.
  let flush=|s:&mut String,calls:&mut Vec<Call>,mem:&Memory|->Result<()>{if !s.is_empty(){let body=Body::compile(Language::Stl,s,mem,budget)?;calls.push(Call::network(&format!("STL_{}",calls.len()),body,mem)?);s.clear();}Ok(())};
  for (i,n) in b.networks.iter().enumerate(){
   let result=(||->Result<()>{
    match (&n.language,&n.body){
     (_,NetworkBody::Empty)=>{},
     (NetworkLanguage::Stl,NetworkBody::StatementList(v))=>{stl.push_str(&stl_source(v,&local,&staged)?);stl.push('\n');},
     (NetworkLanguage::Stl,NetworkBody::Text(s))=>{if s.contains('#')||s.contains('"'){return Err("raw STL requires resolved symbolic operands; use tokenized export".into());}stl.push_str(s);stl.push('\n');},
     (NetworkLanguage::Lad|NetworkLanguage::Fbd,NetworkBody::Graph(g))=>{
      flush(&mut stl,&mut calls,&staged)?;
      if g.parts.iter().any(|p|p.kind=="Call"){
       calls.push(self.multi_call(b,n,g,local,staged,budget,stack,instances,i)?);return Ok(());
      }
      let graph=lower_graph(g,&local,&staged)?;
      let vm=fbd::compile(&[graph],&staged,budget)?;
      calls.push(Call::network(&format!("Network_{i}"),Body::Compiled{language:Language::Fbd,vm},&staged)?);
     },
     (NetworkLanguage::Scl,NetworkBody::Text(s))=>{flush(&mut stl,&mut calls,&staged)?;if s.contains('#')||s.contains('"'){return Err("raw SCL local/symbol tokens require explicit resolution".into());}
      calls.push(Call::network(&format!("SCL_{i}"),Body::compile(Language::St,s,&staged,budget)?,&staged)?);},
     _=>return Err(format!("unsupported executable network {:?}",n.language))
    }Ok(())
   })();result.map_err(|e|format!("{} network {}: {e}",b.name,i+1))?;
  }
  flush(&mut stl,&mut calls,&staged)?;
  stack.pop();Ok(calls)
 }
 /// Explicit imported OB schedule; no guesses about Siemens hardware events.
 pub fn compile_schedule(&self,configs:&[crate::scheduler::Config],budget:usize)->Result<(Memory,crate::scheduler::Scheduler)>{
  if configs.is_empty()||configs.len()>64{return Err("invalid imported OB schedule".into());}
  let mut m=self.load_memory()?;let mut tasks=Vec::new();
  for c in configs{
   let b=self.blocks.iter().find(|b|b.kind==BlockKind::Ob&&b.number==c.ob).ok_or_else(||format!("missing OB{}",c.ob))?;
   let program=self.compile_block(&qualified(b),None,&mut m,budget)?;
   tasks.push(crate::scheduler::Task::mixed(*c,program));
  }
  Ok((m,crate::scheduler::Scheduler::new(tasks)?))
 }
 fn type_members(&self,ty:&str,namespace:&str)->Result<Option<(String,Vec<Variable>,bool)>>{
  let ty=ty.trim().trim_matches('"');
  let matches=|ns:&str,n:&str|ty==if ns.is_empty(){n.to_owned()}else{format!("{ns}.{n}")}||ns==namespace&&ty==n;
  let mut candidates=Vec::new();
  for u in &self.udts{if matches(&u.namespace,&u.name){candidates.push((format!("UDT:{}.{}",u.namespace,u.name),u.members.clone(),false));}}
  for b in &self.blocks{if b.kind==BlockKind::Fb&&matches(&b.namespace,&b.name){candidates.push((format!("FB:{}",qualified(b)),b.variables.iter().filter(|v|v.section!="Temp").cloned().collect(),true));}}
  if candidates.len()>1{return Err(format!("ambiguous aggregate type {ty}"));}Ok(candidates.pop())
 }
 fn declare_expanded(&self,m:&mut Memory,prefix:&str,area:Area,vars:&[Variable],namespace:&str)->Result<()>{
  self.expand(m,prefix,area,vars,namespace,&mut vec![],&mut 0,false)
 }
 fn expand(&self,m:&mut Memory,prefix:&str,area:Area,vars:&[Variable],namespace:&str,stack:&mut Vec<String>,count:&mut usize,inherited_retain:bool)->Result<()>{
  if stack.len()>16{return Err("aggregate nesting limit".into());}
  for v in vars{
   if v.informative||v.datatype==TiaType::Void{continue;}
   *count+=1;if *count>100000{return Err("expanded member limit".into());}
   let n=format!("{prefix}.{}",v.name);
   let retained=match v.remanence.as_deref(){Some(r) if r.eq_ignore_ascii_case("Retain")=>true,Some(r) if r.eq_ignore_ascii_case("NonRetain")=>false,_=>inherited_retain};
   if matches!(v.section.as_str(),"InOut"|"Constant"){return Err(format!("unsupported interface section {n}"));}
   if v.datatype==TiaType::Struct{
    if v.address.is_some()||v.start_value.is_some(){return Err("aggregate address/initializer unsupported".into());}
    stack.push(n.clone());self.expand(m,&n,area,&v.members,namespace,stack,count,retained)?;stack.pop();continue;
   }
   if let TiaType::Unsupported(ty)=&v.datatype{
    let (key,mut members,is_fb)=self.type_members(ty,namespace)?.ok_or_else(||format!("unsupported aggregate {n}: {ty}"))?;
    if stack.contains(&key)||v.address.is_some()||v.start_value.is_some()||is_fb&&(v.section!="Static"||!matches!(area,Area::Db(_))){return Err(format!("invalid or recursive aggregate {n}"));}
    // Instance exports may include explicit member start values. Match
    // each override against its definition; never infer a raw byte layout.
    for override_field in &v.members{
     let f=members.iter_mut().find(|f|f.name==override_field.name).ok_or("unknown expanded member")?;
     if f.datatype!=override_field.datatype{return Err("expanded member type mismatch".into());}
     if override_field.remanence.is_some(){f.remanence=override_field.remanence.clone();}
     if override_field.start_value.is_some(){f.start_value=override_field.start_value.clone();}
     if !override_field.members.is_empty(){f.members=override_field.members.clone();}
     if override_field.address.is_some(){f.address=override_field.address.clone();}
    }
    stack.push(key);self.expand(m,&n,area,&members,namespace,stack,count,retained)?;stack.pop();continue;
   }
   if !v.members.is_empty(){return Err(format!("unsupported aggregate {n}"));}
   let a=v.address.as_deref().map(|s|parse_address(s,&v.datatype)).transpose()?;
   let id=m.declare(&n,area,a,v.datatype.initial(v.start_value.as_deref()).map_err(|e|format!("{n}: {e}"))?)?;
   if retained&&matches!(area,Area::Db(_))&&v.section!="Temp"{m.set_retain(id,true)?;}
  }Ok(())
 }
 fn multi_call(&self,parent:&Block,n:&Network,g:&FlgNet,local:&str,m:&Memory,budget:usize,stack:&mut Vec<String>,instances:&mut HashSet<String>,index:usize)->Result<Call>{
  use crate::mixed::{Ports,Transfer};
  if parent.kind!=BlockKind::Fb||g.parts.len()!=1||g.parts[0].kind!="Call"{return Err("only standalone unconditional embedded FB calls supported".into());}
  let doc=Document::parse_with_options(&n.source_xml,roxmltree::ParsingOptions{allow_dtd:false,nodes_limit:MAX_ITEMS as u32,..Default::default()}).map_err(|e|e.to_string())?;
  let node=doc.descendants().find(|x|x.is_element()&&name(*x)=="Call").ok_or("missing Call")?;
  let ci=child(node,"CallInfo").ok_or("missing CallInfo")?;
  if ci.attribute("BlockType")!=Some("FB"){return Err("embedded call must be FB".into());}
  let callee=required(ci.attribute("Name").map(str::to_owned),"callee")?;
  let b=self.block(&callee).or_else(||self.block(&format!("{}.{}",parent.namespace,callee))).ok_or("unknown embedded FB")?;
  if b.kind!=BlockKind::Fb||b.variables.iter().any(|v|v.section=="Temp"||v.section=="InOut"||v.section=="Constant"){return Err("embedded FB TEMP/InOut/Constant not supported".into());}
  let inst=child(ci,"Instance").ok_or("missing multi-instance reference")?;
  if inst.attribute("Scope")!=Some("LocalVariable"){return Err("expected local multi-instance".into());}
  let components:Vec<_>=children(inst).collect();
  if components.len()!=1||name(components[0])!="Component"||children(components[0]).next().is_some(){return Err("unsupported multi-instance path".into());}
  let field=required(components[0].attribute("Name").map(str::to_owned),"instance name")?;
  let v=parent.variables.iter().find(|v|v.name==field&&v.section=="Static").ok_or("missing static FB instance")?;
  let (key,_,is_fb)=self.type_members(&v.vendor_type,&parent.namespace)?.ok_or("unknown instance datatype")?;
  if !is_fb||key!=format!("FB:{}",qualified(b)){return Err("multi-instance datatype mismatch".into());}
  let prefix=format!("{local}.{field}");
  if !instances.insert(prefix.clone()){return Err("duplicate embedded FB invocation".into());}
  let uid=&g.parts[0].uid;let mut en=false;let mut seen=HashSet::new();let mut ports=Ports::default();
  for w in &g.wires{
   if w.endpoints.len()!=2{return Err("unsupported embedded FB wire".into());}
   let pin=w.endpoints.iter().find_map(|e|match e{Endpoint::Name{uid:u,pin} if u==uid=>Some(pin.as_str()),_=>None}).ok_or("missing embedded call pin")?;
   if !seen.insert(pin){return Err("duplicate embedded pin".into());}
   if pin=="en"{if !w.endpoints.contains(&Endpoint::Rail){return Err("conditional embedded FB enable unsupported".into());}en=true;continue;}
   if pin=="eno"{if !w.endpoints.contains(&Endpoint::Open){return Err("connected ENO unsupported".into());}continue;}
   let param=b.variables.iter().find(|v|v.name==pin&&matches!(v.section.as_str(),"Input"|"Output")).ok_or("unsupported embedded parameter")?;
   if let Some(decl)=children(ci).find(|x|name(*x)=="Parameter"&&x.attribute("Name")==Some(pin)){if decl.attribute("Section")!=Some(param.section.as_str())||decl.attribute("Type").map(TiaType::parse)!=Some(param.datatype.clone()){return Err("embedded parameter metadata mismatch".into());}}
   if w.endpoints.contains(&Endpoint::Open)&&param.section=="Output"{continue;}
   let a=w.endpoints.iter().find_map(|e|match e{Endpoint::Ident(id)=>g.accesses.iter().find(|a|&a.uid==id),_=>None}).ok_or("embedded pin must bind variable")?;
   let outer=access_tag(a,local,m)?;let inner=m.find(&format!("{prefix}.{pin}")).ok_or("missing embedded field")?;
   if param.section=="Input"{ports.inputs.push(Transfer{from:outer,to:inner});}else{ports.outputs.push(Transfer{from:inner,to:outer});}
  }
  if !en||b.variables.iter().any(|v|v.section=="Input"&&!seen.contains(v.name.as_str())){return Err("embedded FB requires rail enable and all inputs".into());}
  let children=self.compile_networks(b,&prefix,m,budget,stack,instances)?;
  Call::embedded(&format!("Embedded_{index}_{field}"),Body::Calls(children),ports,m)
 }
}
fn qualified(b:&Block)->String{if b.namespace.is_empty(){b.name.clone()}else{format!("{}.{}",b.namespace,b.name)}}
fn declare_members(m:&mut Memory,prefix:&str,area:Area,vars:&[Variable])->Result<()>{
 for v in vars{
  if v.informative||v.datatype==TiaType::Void{continue;}
  let n=format!("{prefix}.{}",v.name);
  if v.datatype==TiaType::Struct{declare_members(m,&n,area,&v.members)?;continue;}
  if !v.members.is_empty(){return Err(format!("unsupported aggregate {n}"));}
  if matches!(v.section.as_str(),"InOut"|"Constant"){return Err(format!("unsupported interface section for {n}"));}
  let a=v.address.as_deref().map(|s|parse_address(s,&v.datatype)).transpose()?;
  m.declare(&n,area,a,v.datatype.initial(v.start_value.as_deref()).map_err(|e|format!("{n}: {e}"))?).map_err(|e|format!("{n}: {e}"))?;
 }Ok(())
}
fn parse_address(raw:&str,ty:&TiaType)->Result<Address>{
 let s:String=raw.chars().filter(|c|!c.is_ascii_whitespace()).map(|c|c.to_ascii_uppercase()).collect();
 let s=s.strip_prefix('%').unwrap_or(&s);
 let (area,rest)=if let Some(db)=s.strip_prefix("DB"){let (num,r)=db.split_once('.').ok_or("invalid DB address")?;(Area::Db(num.parse().map_err(|_|"invalid DB number")?),r.strip_prefix("DB").ok_or("invalid DB field")?)}
 else{let a=match s.as_bytes().first(){Some(b'I'|b'E')=>Area::Input,Some(b'Q'|b'A')=>Area::Output,Some(b'M')=>Area::Marker,_=>return Err("unsupported TIA address area".into())};(a,&s[1..])};
 let (offset,bit,width)=if ty==&TiaType::Bool{let (o,b)=rest.strip_prefix('X').unwrap_or(rest).split_once('.').ok_or("BOOL address requires bit")?;let b:u8=b.parse().map_err(|_|"invalid bit")?;if b>7{return Err("invalid bit".into());}(o,Some(b),1)}
 else{let (w,r)=match rest.as_bytes().first(){Some(b'B')=>(1,&rest[1..]),Some(b'W')=>(2,&rest[1..]),Some(b'D')=>(4,&rest[1..]),Some(b'L')=>(8,&rest[1..]),_=>return Err("missing address width".into())};(r,None,w)};
 if ty.width()!=Some(width){return Err("TIA address type/width mismatch or unsupported raw layout".into());}
 Ok(Address{area,offset:offset.parse().map_err(|_|"invalid byte offset")?,bit})
}
fn access_tag(a:&Access,local:&str,m:&Memory)->Result<TagId>{
 if a.complex{return Err("complex TIA access unsupported".into());}
 let s=match a.scope.as_str(){
  "LocalVariable"=>format!("{local}.{}",a.symbol.join(".")),
  "GlobalVariable"=>a.symbol.join("."),
  "Address"=>a.address.clone().ok_or("missing absolute address")?,
  _=>return Err(format!("unsupported variable scope {}",a.scope))
 };
 if s.is_empty(){return Err("empty symbol".into());}m.resolve_tag(&s).ok_or_else(||format!("unresolved TIA symbol {s}"))
}
fn access_value(a:&Access)->Result<Value>{
 if a.complex||!matches!(a.scope.as_str(),"LiteralConstant"|"TypedConstant"){return Err("not a supported constant".into());}
 let v=a.constant.as_deref().ok_or("missing constant value")?;
 let ty=a.constant_type.as_deref().map(TiaType::parse).unwrap_or_else(||if v.to_ascii_uppercase().starts_with("T#")||v.to_ascii_uppercase().starts_with("TIME#"){TiaType::Time}else if matches!(v.to_ascii_uppercase().as_str(),"TRUE"|"FALSE"){TiaType::Bool}else{TiaType::Unsupported("untyped constant".into())});
 ty.initial(Some(v))
}
fn stl_source(st:&[Statement],local:&str,m:&Memory)->Result<String>{
 let mut out=String::new();
 for s in st{
  if s.unsupported{return Err("unsupported tokenized STL statement".into());}
  if let Some(l)=&s.label{if l.is_empty()||!l.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_'){return Err("invalid STL label".into());}out.push_str(l);out.push_str(": ");}
  let mn=match s.mnemonic.as_str(){"Assign"=>"=","Rise"=>"FP","Fall"=>"FN","NEG"=>"NOT","A_BRACK"=>"A(","AN_BRACK"=>"AN(","O_BRACK"=>"O(","ON_BRACK"=>"ON(","X_BRACK"=>"X(","XN_BRACK"=>"XN(","BRACKET"=>")","ADD_I"=>"+I","ADD_D"=>"+D","ADD_R"=>"+R","SUB_I"=>"-I","SUB_D"=>"-D","SUB_R"=>"-R","MUL_I"=>"*I","MUL_D"=>"*D","MUL_R"=>"*R","DIV_I"=>"/I","DIV_D"=>"/D","DIV_R"=>"/R","MOD_D"=>"MOD","EQ_I"=>"==I","EQ_D"=>"==D","EQ_R"=>"==R","NE_I"=>"<>I","NE_D"=>"<>D","NE_R"=>"<>R","LT_I"=>"<I","LT_D"=>"<D","LT_R"=>"<R","LE_I"=>"<=I","LE_D"=>"<=D","LE_R"=>"<=R","GT_I"=>">I","GT_D"=>">D","GT_R"=>">R","GE_I"=>">=I","GE_D"=>">=D","GE_R"=>">=R","ABS_R"=>"ABS","NEG_I"=>"NEGI","NEG_D"=>"NEGD","NEG_R"=>"NEGR","CAC"=>"TAK","NOP_0"=>"NOP 0","NOP_1"=>"NOP 1","XW"=>"XOW","XD"=>"XOD","EMPTY_LINE"|"COMMENT"=>"",v=>v};
  if !mn.bytes().all(|b|b.is_ascii_alphanumeric()||b"_+-*/<>=() ".contains(&b)){return Err("invalid STL mnemonic".into());}
  out.push_str(mn);
  if s.operands.len()>1{return Err("multi-operand STL token unsupported".into());}
  for a in &s.operands{
   let operand=if matches!(a.scope.as_str(),"LiteralConstant"|"TypedConstant"){match access_value(a)?{
    Value::Int(v)=>format!("INT#{v}"),Value::DInt(v)=>format!("DINT#{v}"),Value::Real(v)=>format!("REAL#{v}"),Value::LReal(v)=>format!("LREAL#{v}"),Value::Bool(v)=>if v{"TRUE".into()}else{"FALSE".into()},_=>return Err("unsupported STL literal type".into())}}
   else if a.scope=="Label"&&!a.complex&&a.symbol.len()==1{a.symbol[0].clone()}
   else{
    let _=access_tag(a,local,m)?;
    let s=match a.scope.as_str(){"LocalVariable"=>format!("{local}.{}",a.symbol.join(".")),"GlobalVariable"=>a.symbol.join("."),_=>a.address.clone().ok_or("missing address")?};
    if s.contains('"')||s.contains(';')||s.contains('\n')||s.contains('\r')||s.contains("//"){return Err("unsupported STL symbol characters".into());}format!("\"{s}\"")
   };
   // Absolute addresses must not be quoted, because quoted missing symbols
   // deliberately do not resolve through the address fallback.
   out.push(' ');if a.scope=="Address"{out.push_str(operand.trim_matches('"'));}else{out.push_str(&operand);}
  }out.push('\n');
 }Ok(out)
}

type Key=(String,String);
struct Lower{
 nodes:Vec<fbd::Node>,wires:Vec<fbd::Wire>,
 inputs:HashMap<Key,fbd::Pin>,outputs:HashMap<Key,fbd::Pin>,
 // An enable input is accepted only on a wire directly driven by powerrail.
 unconditional:HashSet<Key>,eno:HashSet<Key>,
}
impl Lower{
 fn new()->Self{Self{nodes:Vec::new(),wires:Vec::new(),inputs:HashMap::new(),outputs:HashMap::new(),unconditional:HashSet::new(),eno:HashSet::new()}}
 fn node(&mut self,kind:fbd::Kind)->String{let id=format!("n{}",self.nodes.len());self.nodes.push(fbd::Node{id:id.clone(),kind});id}
 fn pin(id:&str,p:&str)->fbd::Pin{fbd::Pin{node:id.into(),pin:p.into()}}
 fn wire(&mut self,a:fbd::Pin,b:fbd::Pin){self.wires.push(fbd::Wire{from:a,to:b});}
 fn input(&mut self,uid:&str,p:&str,id:&str,port:&str){self.inputs.insert((uid.into(),p.into()),Self::pin(id,port));}
 fn output(&mut self,uid:&str,p:&str,id:&str,port:&str){self.outputs.insert((uid.into(),p.into()),Self::pin(id,port));}
 fn binary(&mut self,p:&Part,kind:fbd::Kind,card:usize)->Result<()>{
  if !(2..=32).contains(&card){return Err("unsupported block cardinality".into());}
  let mut id=self.node(kind.clone());self.input(&p.uid,"in1",&id,"IN1");self.input(&p.uid,"in2",&id,"IN2");
  for i in 3..=card{let next=self.node(kind.clone());self.wire(Self::pin(&id,"OUT"),Self::pin(&next,"IN1"));self.input(&p.uid,&format!("in{i}"),&next,"IN2");id=next;}
  self.output(&p.uid,"out",&id,"OUT");Ok(())
 }
}
/// Lower a strict subset of FlgNet. Contacts use an explicit AND of power
/// flow and operand, parallel merges use OR, and terminal coils preserve mode.
/// FBD arithmetic/comparison only supports unconditional enable: conditional
/// EN/ENO and instance calls are rejected rather than evaluating incorrectly.
pub fn lower_graph(g:&FlgNet,local:&str,m:&Memory)->Result<fbd::Network>{
 use crate::operations::{Arithmetic as A,Compare as C};
 use fbd::Kind as K;
 if g.parts.is_empty()||g.parts.len()>10000||g.accesses.len()>20000||g.wires.len()>40000{return Err("empty or oversized FlgNet".into());}
 let mut ids=HashSet::new();let mut access=HashMap::new();
 for a in &g.accesses{if a.uid.is_empty()||!ids.insert(&a.uid){return Err("duplicate/invalid access UID".into());}access.insert(a.uid.as_str(),a);}
 for p in &g.parts{if p.uid.is_empty()||!ids.insert(&p.uid){return Err("duplicate/invalid part UID".into());}}
 let mut l=Lower::new();let mut consumed=HashSet::new();
 for p in &g.parts{
  if p.kind!="Part"||p.complex{return Err(format!("unsupported FlgNet part {}",p.name));}
  let k=p.name.to_ascii_uppercase();
  if matches!(k.as_str(),"CONTACT"|"COIL"|"SCOIL"|"RCOIL"|"NCOIL"){
   // Operand connection is separate from the power-flow wire.
   let candidates:Vec<_>=g.wires.iter().enumerate().filter(|(_,w)|w.endpoints.iter().any(|e|matches!(e,Endpoint::Name{uid,pin} if uid==&p.uid&&pin.eq_ignore_ascii_case("operand")))).collect();
   if candidates.len()!=1{return Err("contact/coil requires one operand wire".into());}
   let (idx,w)=candidates[0];if w.endpoints.len()!=2||!consumed.insert(idx){return Err("invalid contact/coil operand connection".into());}
   let a=w.endpoints.iter().find_map(|e|if let Endpoint::Ident(id)=e{access.get(id.as_str()).copied()}else{None}).ok_or("missing contact/coil operand")?;
   let tag=access_tag(a,local,m)?;
   if !p.templates.is_empty()||p.negated.iter().any(|x|!x.eq_ignore_ascii_case("operand"))||p.negated.len()>1{return Err("unsupported contact/coil modifier".into());}
   let neg=!p.negated.is_empty();
   if k=="CONTACT"{
    let contact=l.node(K::Contact{tag,nc:neg});let and=l.node(K::And);
    l.wire(Lower::pin(&contact,"OUT"),Lower::pin(&and,"IN2"));
    l.input(&p.uid,"in",&and,"IN1");l.output(&p.uid,"out",&and,"OUT");
   }else{
    let mode=match k.as_str(){"SCOIL" if !neg=>fbd::Coil::Set,"RCOIL" if !neg=>fbd::Coil::Reset,"COIL" if neg=>fbd::Coil::Negated,"NCOIL" if !neg=>fbd::Coil::Negated,"COIL"=>fbd::Coil::Normal,_=>return Err("unsupported coil negation".into())};
    let coil=l.node(K::Coil{tag,mode});l.input(&p.uid,"in",&coil,"IN");
    // Coil power continuation changes same-network memory semantics. Reject
    // any connected coil out rather than assuming the VM's deferred writes.
   }
   continue;
  }
  if !p.negated.is_empty(){return Err("unsupported negated FB pin".into());}
  let logical=matches!(k.as_str(),"O"|"OR"|"A"|"AND"|"XOR"|"NOT");
  if p.templates.iter().any(|(key,value)|match key.as_str(){"Card"=>value.parse::<usize>().ok()!=p.card,"SrcType" if !logical=>!matches!(TiaType::parse(value),TiaType::Int|TiaType::DInt|TiaType::Real|TiaType::LReal),_=>true}){return Err(format!("unsupported template in {}",p.name));}
  let kind=match k.as_str(){
   "O"|"OR"=>K::Or,"A"|"AND"=>K::And,"XOR"=>K::Xor,"NOT"=>K::Not,
   "ADD"=>K::Math(A::Add),"SUB"=>K::Math(A::Sub),"MUL"=>K::Math(A::Mul),"DIV"=>K::Math(A::Div),
   "EQ"=>K::Compare(C::Eq),"NE"=>K::Compare(C::Ne),"LT"=>K::Compare(C::Lt),"GT"=>K::Compare(C::Gt),"LE"=>K::Compare(C::Le),"GE"=>K::Compare(C::Ge),
   _=>return Err(format!("unsupported FlgNet instruction {}",p.name))
  };
  if k=="NOT"{if p.card.is_some(){return Err("invalid NOT cardinality".into());}let id=l.node(kind);l.input(&p.uid,"in",&id,"IN");l.output(&p.uid,"out",&id,"OUT");}
  else{let card=p.card.unwrap_or(2);if card!=2&&!matches!(k.as_str(),"O"|"OR"|"A"|"AND"){return Err("unsupported multi-input arithmetic/comparison".into());}l.binary(p,kind,card)?;}
  if !logical{l.unconditional.insert((p.uid.clone(),"en".into()));l.eno.insert((p.uid.clone(),"eno".into()));}
 }
 let rail=l.node(K::Constant(Value::Bool(true)));
 let mut read_nodes=HashMap::<String,String>::new();
 for (i,w) in g.wires.iter().enumerate(){
  if consumed.contains(&i){continue;}
  let mut source=None;let mut sinks=Vec::new();let mut ident=None;let mut open=0;let mut en=0;let mut eno=0;
  for e in &w.endpoints{
   match e{
    Endpoint::Rail=>{if source.replace(Lower::pin(&rail,"OUT")).is_some(){return Err("multiple wire sources".into());}},
    Endpoint::Ident(uid)=>{if ident.replace(access.get(uid.as_str()).copied().ok_or("unknown IdentCon UID")?).is_some(){return Err("multiple variable endpoints".into());}},
    Endpoint::Name{uid,pin}=>{
     let key=(uid.clone(),pin.to_ascii_lowercase());
     if let Some(p)=l.outputs.get(&key){if source.replace(p.clone()).is_some(){return Err("multiple named output sources".into());}}
     else if let Some(p)=l.inputs.get(&key){sinks.push(p.clone());}
     else if l.unconditional.contains(&key){en+=1;}
     else if l.eno.contains(&key){eno+=1;}
     else{return Err(format!("unsupported FlgNet pin {uid}.{pin}"));}
    },
    Endpoint::Open=>open+=1,
    Endpoint::Unsupported(s)=>return Err(format!("unsupported wire endpoint {s}"))
   }
  }
  if eno>0{
   if eno==1&&open==1&&source.is_none()&&ident.is_none()&&sinks.is_empty()&&en==0{continue;}
   return Err("connected ENO is unsupported".into());
  }
  if en>0&&(source.as_ref().map(|p|p.node.as_str())!=Some(rail.as_str())||ident.is_some()){return Err("conditional EN unsupported".into());}
  if let Some(a)=ident{
   if source.is_some(){
    if a.complex{return Err("unsupported output access".into());}
    let tag=access_tag(a,local,m)?;let id=l.node(K::Write(tag));sinks.push(Lower::pin(&id,"IN"));
   }else{
    let id=if let Some(id)=read_nodes.get(&a.uid){id.clone()}else{
     let kind=if matches!(a.scope.as_str(),"LiteralConstant"|"TypedConstant"){K::Constant(access_value(a)?)}else{K::Read(access_tag(a,local,m)?)};
     let id=l.node(kind);read_nodes.insert(a.uid.clone(),id.clone());id
    };source=Some(Lower::pin(&id,"OUT"));
   }
  }
  if open>0&&(!sinks.is_empty()||source.is_none()||open!=1||ident.is_some()||en!=0){return Err("unsupported open input or mixed open wire".into());}
  if sinks.is_empty()&&open==0&&en==0{return Err("wire has no destination".into());}
  let source=source.ok_or("wire has no source")?;
  for s in sinks{l.wire(source.clone(),s);}
 }
 Ok(fbd::Network{nodes:l.nodes,wires:l.wires})
}
