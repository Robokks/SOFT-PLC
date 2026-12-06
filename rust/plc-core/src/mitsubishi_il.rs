//! MELSEC IL subset, compiled to common typed VM instructions.
//! Device ranges and timer resolution are explicit project choices, not a CPU simulator.
use crate::{memory::{Memory,Area,Address,Result,TagId,Value},operations::{BitOp,Compare},vm::{Op,Vm,StatefulKind,TimerKind}};
use std::collections::{HashMap,HashSet};
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub enum DeviceKind{X,Y,M,S,T,C,D,SM,SD}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub struct Device{pub kind:DeviceKind,pub number:u16}
impl Device{
 pub fn parse(text:&str)->Result<Self>{Self::parse_range(text,false)}
 pub fn parse_extended(text:&str)->Result<Self>{Self::parse_range(text,true)}
 fn parse_range(text:&str,extended:bool)->Result<Self>{
  let s=text.to_ascii_uppercase();let (kind,rest,max,radix)=if let Some(v)=s.strip_prefix("SM"){(DeviceKind::SM,v,9999,10)}
  else if let Some(v)=s.strip_prefix("SD"){(DeviceKind::SD,v,9999,10)}
  else{let rest=s.get(1..).ok_or("invalid device")?;match s.as_bytes().first(){
   Some(b'X')=>(DeviceKind::X,rest,255,8),Some(b'Y')=>(DeviceKind::Y,rest,255,8),
   Some(b'M')=>(DeviceKind::M,rest,7679,10),Some(b'S')=>(DeviceKind::S,rest,999,10),
   Some(b'T')=>(DeviceKind::T,rest,255,10),Some(b'C')=>(DeviceKind::C,rest,255,10),
   Some(b'D')=>(DeviceKind::D,rest,7999,10),_=>return Err("unknown device area".into())}};
  if rest.is_empty()||!rest.bytes().all(|b|b.is_ascii_digit()){return Err("invalid device number".into());}
  let number=u16::from_str_radix(rest,radix).map_err(|_|"invalid device radix or range")?;
  let max=if extended&&matches!(kind,DeviceKind::X|DeviceKind::Y|DeviceKind::M|DeviceKind::D){u16::MAX}else{max};
  if number>max{return Err("device number outside configured range".into());}Ok(Self{kind,number})
 }
 pub fn name(self)->String{let prefix=match self.kind{DeviceKind::X=>"X",DeviceKind::Y=>"Y",DeviceKind::M=>"M",DeviceKind::S=>"S",DeviceKind::T=>"T",DeviceKind::C=>"C",DeviceKind::D=>"D",DeviceKind::SM=>"SM",DeviceKind::SD=>"SD"};
  if matches!(self.kind,DeviceKind::X|DeviceKind::Y){format!("{prefix}{:o}",self.number)}else{format!("{prefix}{}",self.number)}
 }
 fn word(self)->bool{matches!(self.kind,DeviceKind::D|DeviceKind::SD)}
 fn special(self)->bool{matches!(self.kind,DeviceKind::SM|DeviceKind::SD)}
}
/// Declare individual devices without allocating the entire PLC address space.
/// T/C tags are contacts; elapsed/count values are exposed separately as Tn.CV/Cn.CV
/// when declared by the caller. Special devices are read-only externally supplied tags.
pub fn declare_device(m:&mut Memory,text:&str)->Result<TagId>{
 let d=Device::parse(text)?;let n=u32::from(d.number);
 let (area,offset,bit)=match d.kind{
  DeviceKind::X=>(Area::Input,n/8,Some((n%8)as u8)),
  DeviceKind::Y=>(Area::Output,n/8,Some((n%8)as u8)),
  DeviceKind::M=>(Area::Marker,n/8,Some((n%8)as u8)),
  DeviceKind::S=>(Area::Marker,1024+n/8,Some((n%8)as u8)),
  DeviceKind::T=>(Area::Marker,1280+n/8,Some((n%8)as u8)),
  DeviceKind::C=>(Area::Marker,1344+n/8,Some((n%8)as u8)),
  DeviceKind::D=>(Area::Marker,4096+n*2,None),
  DeviceKind::SM=>(Area::Input,4096+n/8,Some((n%8)as u8)),
  DeviceKind::SD=>(Area::Input,8192+n*2,None),
 };
 m.declare(&d.name(),area,Some(Address{area,offset,bit}),if d.word(){Value::Int(0)}else{Value::Bool(false)})
}
#[derive(Clone,Debug)]
pub struct Config{pub timer_base_ms:u32,pub timer_overrides:HashMap<u16,u32>}
impl Default for Config{fn default()->Self{Self{timer_base_ms:100,timer_overrides:HashMap::new()}}}
impl Config{
 fn base(&self,n:u16)->Result<u32>{let v=self.timer_overrides.get(&n).copied().unwrap_or(self.timer_base_ms);if v==0||v>60_000{return Err("invalid timer time base".into());}Ok(v)}
}
#[derive(Clone,Debug)]
struct Line{number:usize,label:Option<String>,mn:String,args:Vec<String>}
fn label_ok(s:&str)->bool{!s.is_empty()&&s.len()<=64&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_')&&s.as_bytes()[0].is_ascii_alphabetic()}
fn lex(source:&str)->Result<Vec<Line>>{
 if source.len()>1_000_000{return Err("IL source limit".into());}
 let mut out=Vec::new();
 for (i,raw) in source.lines().enumerate(){
  let mut s=raw.split("//").next().unwrap_or("").split(';').next().unwrap_or("").trim();
  if s.is_empty(){continue;}let mut label=None;
  if let Some((l,r))=s.split_once(':'){let l=l.trim();if !label_ok(l){return Err(format!("IL line {}: invalid label",i+1));}label=Some(l.to_ascii_uppercase());s=r.trim();}
  let mut words=s.split(|c:char|c.is_ascii_whitespace()||c==',').filter(|x|!x.is_empty());
  let mut mn=words.next().unwrap_or("").to_ascii_uppercase();
  let args:Vec<_>=words.map(str::to_owned).collect();
  // GX-style standalone P0 pointer label, as well as P0: / named labels.
  if label.is_none()&&args.is_empty()&&mn.strip_prefix('P').is_some_and(|x|!x.is_empty()&&x.bytes().all(|b|b.is_ascii_digit())){label=Some(std::mem::take(&mut mn));}
  out.push(Line{number:i+1,label,mn,args});
  if out.len()>100_000{return Err("IL line limit".into());}
 }Ok(out)
}
#[derive(Clone,Copy)]struct Instance{timer:bool,id:usize,contact:TagId,current:Option<TagId>}
struct Builder<'a>{m:&'a Memory,config:&'a Config,code:Vec<Op>,regs:Vec<Value>,states:Vec<StatefulKind>,timers:Vec<TimerKind>,devices:HashMap<Device,Instance>,coils:HashSet<Device>,zones:Vec<(usize,usize)>,stack:Vec<usize>,active:bool,ended:bool,labels:HashMap<String,usize>,jumps:Vec<(usize,String)>,pending_label:bool}
impl Builder<'_>{
 fn emit(&mut self,op:Op)->Result<usize>{if self.code.len()>=99_999{return Err("IL code limit".into());}let i=self.code.len();self.code.push(op);Ok(i)}
 fn reg(&mut self,v:Value)->Result<usize>{if self.regs.len()>=100_000{return Err("IL register limit".into());}let i=self.regs.len();self.regs.push(v);Ok(i)}
 fn state(&mut self,k:StatefulKind)->Result<usize>{if self.states.len()>=100_000{return Err("IL state limit".into());}let i=self.states.len();self.states.push(k);Ok(i)}
 fn tag(&self,s:&str,write:bool)->Result<(Device,TagId)>{
  let d=Device::parse(s).or_else(|_|Device::parse_extended(s))?;let id=self.m.find(&d.name()).or_else(||self.m.find(s)).ok_or("undeclared IL device")?;
  let v=self.m.read(id)?;
  if d.word(){if !matches!(v,Value::Int(_)|Value::DInt(_)){return Err("word device requires INT or DINT".into());}}
  else if !matches!(v,Value::Bool(_)){return Err("bit device requires BOOL".into());}
  if write&&(d.kind==DeviceKind::X||d.special()||!self.m.program_writable(id)?){return Err("read-only IL device".into());}
  Ok((d,id))
 }
 fn bit(&self,s:&str,write:bool)->Result<(Device,TagId)>{let (d,id)=self.tag(s,write)?;if d.word(){return Err("word device used as contact or coil".into());}Ok((d,id))}
 fn instance(&mut self,d:Device,contact:TagId)->Result<Instance>{
  if let Some(i)=self.devices.get(&d){return Ok(*i);}
  let timer=d.kind==DeviceKind::T;
  let id=if timer{let i=self.timers.len();self.timers.push(TimerKind::Ton);i}else{self.state(StatefulKind::Ctu)?};
  let current=self.m.find(&format!("{}.CV",d.name()));
  if let Some(tag)=current{if !self.m.program_writable(tag)?||!matches!(self.m.read(tag)?,Value::DInt(_)){return Err("T/C current value must be writable DINT".into());}}
  let i=Instance{timer,id,contact,current};self.devices.insert(d,i);Ok(i)
 }
 fn gate(&self)->usize{self.zones.last().map(|x|x.1).unwrap_or(0)}
 fn gated(&mut self)->Result<()>{self.emit(Op::Bits{dst:2,a:2,b:self.gate(),op:BitOp::And})?;Ok(())}
 fn need(&self)->Result<()>{if self.active{Ok(())}else{Err("instruction requires preceding LD".into())}}
 fn edge(&mut self,input:usize,fall:bool)->Result<usize>{let q=self.reg(Value::Bool(false))?;let instance=self.state(if fall{StatefulKind::Falling}else{StatefulKind::Rising})?;self.emit(Op::Edge{instance,input,q})?;Ok(q)}
 fn logic(&mut self,mn:&str,arg:&str)->Result<()>{
  let load=mn.starts_with("LD");if !load{self.need()?;}
  let (_,tag)=self.bit(arg,false)?;self.emit(Op::Load{dst:3,tag})?;
  let src=if mn.ends_with('P')||mn.ends_with('F'){self.edge(3,mn.ends_with('F'))?}else{if matches!(mn,"LDI"|"ANI"|"ORI"){self.emit(Op::Not{dst:3,src:3})?;}3};
  if load{self.emit(Op::Copy{dst:2,src})?;self.active=true;}
  else{self.emit(Op::Bits{dst:2,a:2,b:src,op:if mn.starts_with("OR"){BitOp::Or}else{BitOp::And}})?;}
  self.gated()
 }
 fn literal(s:&str)->Result<i32>{
  let u=s.to_ascii_uppercase();
  if let Some(v)=u.strip_prefix('H'){i32::from_str_radix(v,16).map_err(|_|"invalid hex literal".into())}
  else{u.strip_prefix('K').unwrap_or(&u).parse().map_err(|_|"invalid integer literal".into())}
 }
 fn numeric_type(&self,s:&str)->Result<Option<Value>>{if let Ok((d,id))=self.tag(s,false){if !d.word(){return Err("comparison requires word device".into());}Ok(Some(self.m.read(id)?.zero()))}else{Self::literal(s)?;Ok(None)}}
 fn operand(&mut self,s:&str,ty:&Value)->Result<usize>{
  if let Ok((d,tag))=self.tag(s,false){if !d.word(){return Err("comparison requires word".into());}let dst=self.reg(self.m.read(tag)?.zero())?;self.emit(Op::Load{dst,tag})?;return Ok(dst);}
  let v=Self::literal(s)?;self.reg(match ty{Value::Int(_)=>Value::Int(i16::try_from(v).map_err(|_|"INT constant out of range")?),Value::DInt(_)=>Value::DInt(v),_=>return Err("unsupported comparison type".into())})
 }
 fn compare(&mut self,mn:&str,a:&str,b:&str)->Result<()>{
  let ta=self.numeric_type(a)?;let tb=self.numeric_type(b)?;
  if let (Some(a),Some(b))=(&ta,&tb){if std::mem::discriminant(a)!=std::mem::discriminant(b){return Err("mixed comparison width".into());}}
  let ty=ta.or(tb).unwrap_or(Value::Int(0));let a=self.operand(a,&ty)?;let b=self.operand(b,&ty)?;
  let op=match mn{"LD="=>Compare::Eq,"LD<>"=>Compare::Ne,"LD<"=>Compare::Lt,"LD>"=>Compare::Gt,"LD<="=>Compare::Le,_=>Compare::Ge};
  self.emit(Op::Compare{dst:2,a,b,op})?;self.active=true;self.gated()
 }
 fn coil(&mut self,mn:&str,args:&[String])->Result<()>{
  self.need()?;if args.is_empty(){return Err("missing coil device".into());}
  let (d,tag)=self.bit(&args[0],true)?;
  if matches!(d.kind,DeviceKind::T|DeviceKind::C){
   let i=self.instance(d,tag)?;
   match mn{
    "OUT"=>{if args.len()!=2||!self.coils.insert(d){return Err("T/C requires one unique OUT with preset".into());}
     let preset=Self::literal(&args[1])?;if !(1..=32767).contains(&preset){return Err("T/C preset must be 1..32767".into());}
     let q=self.reg(Value::Bool(false))?;
     if i.timer{let base=i64::from(self.config.base(d.number)?);let p=self.reg(Value::Time(i64::from(preset)*base))?;let et=self.reg(Value::Time(0))?;
      self.emit(Op::Timer{instance:i.id,input:2,preset:p,q,et})?;
      // The existing VM timer ET is TIME milliseconds. Tn.CV optional is unsupported
      // until a typed time-to-tick operation is available; reject at configuration.
      if i.current.is_some(){return Err("Tn.CV not supported; use timer contact".into());}
     }else{let p=self.reg(Value::DInt(preset))?;let cv=self.reg(Value::DInt(0))?;
      self.emit(Op::MelsecCounter{instance:i.id,input:2,preset:p,q,cv})?;
      if let Some(tag)=i.current{self.emit(Op::Store{tag,src:cv})?;}
     }
     self.emit(Op::Store{tag:i.contact,src:q})?;
    },
    "RST"=>{if args.len()!=1{return Err("RST requires one device".into());}
     self.emit(Op::ResetInstance{timer:i.timer,instance:i.id,cond:2})?;
     let skip=self.emit(Op::JumpFalse{cond:2,target:0})?;self.emit(Op::Store{tag,src:1})?;
     if let Some(tag)=i.current{let zero=self.reg(Value::DInt(0))?;self.emit(Op::Store{tag,src:zero})?;}
     self.code[skip]=Op::JumpFalse{cond:2,target:self.code.len()};
    },
    _=>return Err("unsupported T/C coil instruction".into())
   }return Ok(());
  }
  if args.len()!=1{return Err("unexpected coil operand".into());}
  match mn{
   "OUT"=>{self.emit(Op::Store{tag,src:2})?;},
   "SET"|"RST"=>{self.emit(Op::Load{dst:3,tag})?;if mn=="RST"{self.emit(Op::Not{dst:4,src:2})?;}
    self.emit(Op::Bits{dst:4,a:3,b:if mn=="RST"{4}else{2},op:if mn=="RST"{BitOp::And}else{BitOp::Or}})?;self.emit(Op::Store{tag,src:4})?;},
   _=>{let q=self.edge(2,mn=="PLF")?;self.emit(Op::Bits{dst:q,a:q,b:self.gate(),op:BitOp::And})?;self.emit(Op::Store{tag,src:q})?;}
  }Ok(())
 }
 fn line(&mut self,l:&Line)->Result<()>{
  if self.ended{return Err("instruction after END".into());}
  if let Some(label)=&l.label{
   if !self.zones.is_empty()||!self.stack.is_empty()||self.labels.insert(label.clone(),self.code.len()).is_some(){return Err("duplicate label or label inside MC/stack".into());}
   self.active=false;self.pending_label=true;
  }
  let mn=l.mn.as_str();let a=&l.args;
  if mn.is_empty(){return Ok(());}
  if self.pending_label&&!(mn.starts_with("LD")||mn=="NOP"||mn=="END"){return Err("label must begin independent LD or END".into());}
  if mn!="NOP"{self.pending_label=false;}
  match mn{
   "LD"|"LDI"|"LDP"|"LDF"|"AND"|"ANI"|"ANDP"|"ANDF"|"OR"|"ORI"|"ORP"|"ORF"=>{if a.len()!=1{return Err("expected one contact".into());}self.logic(mn,&a[0])?;},
   "LD="|"LD<>"|"LD<"|"LD>"|"LD<="|"LD>="=>{if a.len()!=2{return Err("comparison requires two operands".into());}self.compare(mn,&a[0],&a[1])?;},
   "OUT"|"SET"|"RST"|"PLS"|"PLF"=>self.coil(mn,a)?,
   "MPS"|"MRD"|"MPP"=>{self.need()?;if !a.is_empty(){return Err("unexpected stack operand".into());}
    if mn=="MPS"{if self.stack.len()>=11{return Err("IL stack overflow".into());}let dst=self.reg(Value::Bool(false))?;self.emit(Op::Copy{dst,src:2})?;self.stack.push(dst);}
    else{let src=*self.stack.last().ok_or("IL stack underflow")?;self.emit(Op::Copy{dst:2,src})?;if mn=="MPP"{self.stack.pop();}}
   },
   "MC"=>{self.need()?;if a.len()!=2||!self.stack.is_empty(){return Err("MC requires level, relay, empty stack".into());}
    let level=a[0].to_ascii_uppercase().strip_prefix('N').and_then(|s|s.parse::<usize>().ok()).ok_or("invalid MC level")?;
    if level!=self.zones.len()||level>=8{return Err("MC levels must nest N0 through N7".into());}
    let (d,tag)=self.bit(&a[1],true)?;if d.kind!=DeviceKind::M{return Err("MC requires internal M relay".into());}
    let r=self.reg(Value::Bool(false))?;self.emit(Op::Copy{dst:r,src:2})?;self.emit(Op::Store{tag,src:r})?;self.zones.push((level,r));self.active=false;
   },
   "MCR"=>{if a.len()!=1||!self.stack.is_empty(){return Err("MCR requires level and empty stack".into());}
    let level=a[0].to_ascii_uppercase().strip_prefix('N').and_then(|s|s.parse::<usize>().ok()).ok_or("invalid MCR level")?;
    if self.zones.last().map(|x|x.0)!=Some(level){return Err("MCR must close innermost MC".into());}self.zones.pop();self.active=false;
   },
   "CJ"|"SCJ"=>{self.need()?;if a.len()!=1||!label_ok(&a[0])||!self.zones.is_empty()||!self.stack.is_empty(){return Err("jump requires label outside MC/stack".into());}
    let cond=if mn=="SCJ"{let rising=self.edge(2,false)?;let delayed=self.reg(Value::Bool(false))?;self.emit(Op::Not{dst:delayed,src:rising})?;self.emit(Op::Bits{dst:delayed,a:2,b:delayed,op:BitOp::And})?;delayed}else{2};
    let skip=self.emit(Op::JumpFalse{cond,target:0})?;let jump=self.emit(Op::Jump{target:0})?;
    self.code[skip]=Op::JumpFalse{cond,target:self.code.len()};self.jumps.push((jump,a[0].to_ascii_uppercase()));self.active=false;
   },
   "NOP"=>if !a.is_empty(){return Err("unexpected NOP operand".into());},
   "END"=>{if !a.is_empty()||!self.zones.is_empty()||!self.stack.is_empty(){return Err("invalid END or unclosed MC/stack".into());}self.ended=true;},
   _=>return Err(format!("unsupported Mitsubishi instruction {mn}"))
  }Ok(())
 }
}
pub fn compile(source:&str,m:&Memory,budget:usize)->Result<Vm>{compile_with_config(source,m,budget,&Config::default())}
pub fn compile_with_config(source:&str,m:&Memory,budget:usize,config:&Config)->Result<Vm>{
 config.base(0)?;if config.timer_overrides.iter().any(|(&n,&v)|n>255||v==0||v>60_000){return Err("invalid timer override".into());}
 let mut b=Builder{m,config,code:Vec::new(),regs:vec![Value::Bool(true),Value::Bool(false),Value::Bool(false),Value::Bool(false),Value::Bool(false)],states:Vec::new(),timers:Vec::new(),devices:HashMap::new(),coils:HashSet::new(),zones:Vec::new(),stack:Vec::new(),active:false,ended:false,labels:HashMap::new(),jumps:Vec::new(),pending_label:false};
 for l in lex(source)?{b.line(&l).map_err(|e|format!("IL line {}: {e}",l.number))?;}
 if !b.ended{return Err("IL requires END".into());}
 if b.devices.keys().any(|d|!b.coils.contains(d)){return Err("RST refers to T/C with no OUT coil".into());}
 b.code.push(Op::Halt);
 for (i,label) in b.jumps{let target=*b.labels.get(&label).ok_or_else(||format!("unknown IL label {label}"))?;b.code[i]=Op::Jump{target};}
 Vm::with_stateful(b.code,b.regs,m,budget,b.timers,b.states)
}
