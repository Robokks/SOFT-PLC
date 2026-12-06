//! Typed Siemens STL/AWL frontend, lowered to shared VM IR.
//! Checked arithmetic rather than S7 wrapping/overflow continuation; not a CPU emulator.
use crate::{memory::{Address,Area,Memory,Result,TagId,Value},operations::{self,Arithmetic,Compare,BitOp,Type,Rounding},vm::{Op,Vm,TimerKind,StatefulKind},st::FbKind};
use std::collections::HashMap;
#[derive(Clone,Copy,Debug)]
pub enum Operand{Tag(TagId),Literal(usize),Rlo,Br,Status}
#[derive(Clone,Copy,Debug)]
pub enum Coil{Normal,Set,Reset}
#[derive(Clone,Copy,Debug)]
pub enum Unary{Abs,Square,Sqrt,Neg(Type),Convert(Type,Type,Rounding)}
#[derive(Clone,Copy,Debug)]
pub enum Condition{Rlo(bool),Br(bool),Zero(bool),Positive,Negative,Nonnegative,Nonpositive}
#[derive(Clone,Copy,Debug)]
pub enum AwlOp{
 Load(Operand),Transfer(TagId),Swap,Push,Pop,
 Binary(Arithmetic,Option<Type>),Word(BitOp,Type),Unary(Unary),Comparison(Compare,Option<Type>),
 Logic(BitOp,bool,Operand),Open(BitOp,bool),Close,OrGroup,Invert,SetRlo(bool),Save,
 Coil(Coil,TagId),Edge(TagId,bool),Jump(Condition,usize),GetRlo(usize),CallEnd,
}
#[derive(Clone,Copy,Debug,Default)]
struct Status{rlo:bool,or:bool,sta:bool,fc:bool,br:bool,cc:Option<std::cmp::Ordering>,group:bool,group_true:bool}
impl Status{
 fn result(&self)->bool{self.rlo||self.group_true}
 fn end(&mut self){self.rlo=self.result();self.fc=false;self.or=false;self.group=false;self.group_true=false;}
 fn logic(&mut self,op:BitOp,neg:bool,raw:bool){
  let v=raw^neg;self.sta=raw;
  self.rlo=if !self.fc{v}else{match op{BitOp::And=>self.rlo&&v,BitOp::Or=>self.rlo||v,BitOp::Xor=>self.rlo^v}};
  self.fc=true;self.or=self.group_true;
 }
 fn word(&self)->i32{
  let cc=match self.cc{Some(std::cmp::Ordering::Less)=>1,Some(std::cmp::Ordering::Greater)=>2,_=>0};
  i32::from(self.fc)|(i32::from(self.result())<<1)|(i32::from(self.sta)<<2)|(i32::from(self.or)<<3)|(cc<<6)|(i32::from(self.br)<<8)
 }
}
pub(crate) struct AwlState{a:Option<Value>,b:Option<Value>,status:Status,stack:[Option<(Status,BitOp,bool)>;7],depth:usize}
impl Default for AwlState{fn default()->Self{Self{a:None,b:None,status:Status::default(),stack:[None;7],depth:0}}}
fn bool_value(v:&Value)->Result<bool>{if let Value::Bool(b)=v{Ok(*b)}else{Err("STL BOOL expected".into())}}
fn numeric(v:&Value)->bool{matches!(v,Value::Byte(_)|Value::Int(_)|Value::DInt(_)|Value::Real(_)|Value::LReal(_))}
fn typ(v:&Value,t:Type)->bool{matches!((v,t),(Value::Byte(_),Type::Byte)|(Value::Int(_),Type::Int)|(Value::DInt(_),Type::DInt)|(Value::Real(_),Type::Real)|(Value::LReal(_),Type::LReal))}
fn require_type(v:&Value,t:Option<Type>)->Result<()>{if !numeric(v)||t.is_some_and(|t|!typ(v,t)){return Err("STL accumulator type mismatch".into());}Ok(())}
fn tag_bool(m:&Memory,id:TagId,write:bool)->Result<()>{bool_value(m.read(id)?)?;if write&&!m.program_writable(id)?{return Err("read-only STL tag".into());}Ok(())}
fn operand_type(o:Operand,m:&Memory,r:&[Value])->Result<Value>{Ok(match o{Operand::Tag(id)=>m.read(id)?.zero(),Operand::Literal(i)=>r.get(i).ok_or("invalid STL literal")?.clone(),Operand::Rlo|Operand::Br=>Value::Bool(false),Operand::Status=>Value::DInt(0)})}
impl AwlOp{
 pub(crate) fn validate(self,m:&Memory,r:&[Value],len:usize)->Result<()>{
  match self{
   Self::Load(o)=>require_type(&operand_type(o,m,r)?,None),
   Self::Transfer(id)=>{if !m.program_writable(id)?{return Err("read-only STL transfer".into());}require_type(m.read(id)?,None)},
   Self::Logic(_,_,o)=>bool_value(&operand_type(o,m,r)?).map(|_|()),
   Self::Coil(_,id)|Self::Edge(id,_)=>tag_bool(m,id,true),
   Self::Jump(_,pc) if pc>=len=>Err("invalid STL jump".into()),
   Self::GetRlo(i)=>bool_value(r.get(i).ok_or("invalid STL register")?).map(|_|()),
   _=>Ok(())
  }
 }
}
impl AwlState{
 fn read(&self,o:Operand,m:&Memory,r:&[Value])->Result<Value>{Ok(match o{Operand::Tag(id)=>m.read(id)?.clone(),Operand::Literal(i)=>r.get(i).ok_or("invalid literal")?.clone(),Operand::Rlo=>Value::Bool(self.status.result()),Operand::Br=>Value::Bool(self.status.br),Operand::Status=>Value::DInt(self.status.word())})}
 fn accu(&self)->Result<&Value>{self.a.as_ref().ok_or_else(||"ACCU1 uninitialized".into())}
 fn pair(&self,t:Option<Type>)->Result<(&Value,&Value)>{let a=self.accu()?;let b=self.b.as_ref().ok_or("ACCU2 uninitialized")?;require_type(a,t)?;require_type(b,t)?;Ok((b,a))}
 fn code(&mut self,v:&Value)->Result<()>{
  let zero=v.zero();self.status.cc=Some(if operations::compare(Compare::Lt,v,&zero)?{std::cmp::Ordering::Less}else if operations::compare(Compare::Gt,v,&zero)?{std::cmp::Ordering::Greater}else{std::cmp::Ordering::Equal});Ok(())
 }
 pub(crate) fn execute(&mut self,op:AwlOp,m:&mut Memory,r:&mut[Value])->Result<Option<usize>>{
  match op{
   AwlOp::Load(o)=>{let v=self.read(o,m,r)?;require_type(&v,None)?;self.b=self.a.take();self.a=Some(v);},
   AwlOp::Transfer(id)=>{if !m.program_writable(id)?{return Err("read-only STL transfer".into());}m.write(id,self.accu()?.clone())?;},
   AwlOp::Swap=>{self.pair(None)?;std::mem::swap(&mut self.a,&mut self.b);},
   AwlOp::Push=>{self.b=Some(self.accu()?.clone());},
   AwlOp::Pop=>{self.a=Some(self.b.as_ref().ok_or("ACCU2 uninitialized")?.clone());},
   AwlOp::Binary(op,t)=>{let (b,a)=self.pair(t)?;let v=operations::arithmetic(op,b,a)?;self.code(&v)?;self.a=Some(v);},
   AwlOp::Word(op,t)=>{let (b,a)=self.pair(Some(t))?;let v=operations::bitwise(op,b,a)?;self.code(&v)?;self.a=Some(v);},
   AwlOp::Unary(op)=>{
    let a=self.accu()?;let v=match op{Unary::Abs=>operations::absolute(a)?,Unary::Square=>operations::arithmetic(Arithmetic::Mul,a,a)?,Unary::Sqrt=>operations::sqrt(a)?,Unary::Neg(t)=>{require_type(a,Some(t))?;operations::arithmetic(Arithmetic::Sub,&a.zero(),a)?},Unary::Convert(from,to,r)=>{require_type(a,Some(from))?;operations::convert(a,to,r)?}};
    self.code(&v)?;self.a=Some(v);
   },
   AwlOp::Comparison(op,t)=>{let (b,a)=self.pair(t)?;let cmp=operations::compare(op,b,a)?;let cc=if operations::compare(Compare::Lt,b,a)?{std::cmp::Ordering::Less}else if operations::compare(Compare::Gt,b,a)?{std::cmp::Ordering::Greater}else{std::cmp::Ordering::Equal};self.status.cc=Some(cc);self.status.rlo=cmp;self.status.fc=true;self.status.or=false;self.status.sta=true;self.status.group=false;self.status.group_true=false;},
   AwlOp::Logic(op,n,o)=>{let v=bool_value(&self.read(o,m,r)?)?;self.status.logic(op,n,v);},
   AwlOp::Open(op,n)=>{if self.depth>=7{return Err("STL branch stack overflow".into());}self.stack[self.depth]=Some((self.status,op,n));self.depth+=1;self.status=Status{br:self.status.br,..Status::default()};},
   AwlOp::Close=>{if self.depth==0||!self.status.fc{return Err("invalid STL branch close".into());}let inner=self.status.result();self.depth-=1;let (s,op,n)=self.stack[self.depth].take().ok_or("branch stack empty")?;let cc=self.status.cc;self.status=s;self.status.cc=cc.or(s.cc);self.status.logic(op,n,inner);self.status.sta=true;},
   AwlOp::OrGroup=>{if !self.status.fc{return Err("empty AND group".into());}self.status.group=true;self.status.group_true=self.status.result();self.status.or=self.status.group_true;self.status.fc=false;self.status.sta=true;},
   AwlOp::Invert=>{self.status.rlo=!self.status.result();self.status.group_true=false;self.status.group=false;self.status.sta=true;},
   AwlOp::SetRlo(v)=>{self.status.end();self.status.rlo=v;self.status.sta=v;},
   AwlOp::Save=>self.status.br=self.status.result(),
   AwlOp::Coil(kind,id)=>{
    if !m.program_writable(id)?{return Err("read-only STL coil".into());}
    let v=self.status.result();let old=bool_value(m.read(id)?)?;
    let out=match kind{Coil::Normal=>v,Coil::Set=>old||v,Coil::Reset=>old&&!v};
    m.write(id,Value::Bool(out))?;self.status.end();self.status.sta=out;
   },
   AwlOp::Edge(id,falling)=>{
    if !m.program_writable(id)?{return Err("read-only STL edge memory".into());}
    let before=bool_value(m.read(id)?)?;let now=self.status.result();m.write(id,Value::Bool(now))?;
    self.status.end();self.status.rlo=if falling{before&&!now}else{!before&&now};self.status.sta=true;self.status.fc=true;
   },
   AwlOp::Jump(c,pc)=>{
    let take=match c{
     Condition::Rlo(v)=>{let take=self.status.result()==v;self.status.end();self.status.rlo=true;self.status.sta=true;take},
     Condition::Br(v)=>{let take=self.status.br==v;self.status.end();self.status.sta=true;take},
     _=>{let cc=self.status.cc.ok_or("condition code uninitialized")?;match c{Condition::Zero(v)=>cc.is_eq()==v,Condition::Positive=>cc.is_gt(),Condition::Negative=>cc.is_lt(),Condition::Nonnegative=>!cc.is_lt(),Condition::Nonpositive=>!cc.is_gt(),_=>unreachable!()}}
    };if take{return Ok(Some(pc));}
   },
   AwlOp::GetRlo(i)=>r[i]=Value::Bool(self.status.result()),
   AwlOp::CallEnd=>{self.status.end();self.status.sta=true;}
  }Ok(None)
 }
}
#[derive(Clone,Copy)]
struct Instance{kind:FbKind,index:usize}
struct Builder<'a>{m:&'a Memory,code:Vec<Op>,regs:Vec<Value>,timers:Vec<TimerKind>,states:Vec<StatefulKind>,instances:HashMap<String,Instance>,labels:HashMap<String,usize>,jumps:Vec<(usize,String)>,depth:usize}
impl Builder<'_>{
 fn emit(&mut self,op:Op)->Result<usize>{if self.code.len()>=100_000{return Err("STL code limit".into());}let i=self.code.len();self.code.push(op);Ok(i)}
 fn awl(&mut self,op:AwlOp)->Result<usize>{self.emit(Op::Awl(op))}
 fn reg(&mut self,v:Value)->Result<usize>{if self.regs.len()>=100_000{return Err("STL register limit".into());}let i=self.regs.len();self.regs.push(v);Ok(i)}
 fn resolve(&self,n:&str)->Option<TagId>{
  let n=n.trim();
  if let Some(id)=self.m.find(n.trim_matches('"')){return Some(id);}
  // Quoted names must resolve symbolically; never reinterpret a missing symbol as an address.
  if n.starts_with('"')||n.ends_with('"'){return None;}
  let normalized:String=n.chars().filter(|c|!c.is_ascii_whitespace()).map(|c|c.to_ascii_uppercase()).collect();
  let text=normalized.strip_prefix('%').unwrap_or(&normalized);
  let (area,rest)=if let Some(db)=text.strip_prefix("DB"){
   let (number,offset)=db.split_once('.')?;
   (Area::Db(number.parse().ok()?),offset.strip_prefix("DB")?)
  }else{
   let area=match text.as_bytes().first()?{b'I'|b'E'=>Area::Input,b'Q'|b'A'=>Area::Output,b'M'=>Area::Marker,_=>return None};
   (area,&text[1..])
  };
  let (offset,bit,width)=if let Some(v)=rest.strip_prefix('B'){(v.parse().ok()?,None,1)}
   else if let Some(v)=rest.strip_prefix('W'){(v.parse().ok()?,None,2)}
   else if let Some(v)=rest.strip_prefix('D'){(v.parse().ok()?,None,4)}
   else{let (offset,bit)=rest.strip_prefix('X').unwrap_or(rest).split_once('.')?;let bit:u8=bit.parse().ok()?;if bit>7{return None;}(offset.parse().ok()?,Some(bit),1)};
  let id=self.m.find_address(Address{area,offset,bit})?;
  let v=self.m.read(id).ok()?;
  if match (bit,width,v){
   (Some(_),1,Value::Bool(_))|(None,1,Value::Byte(_))|(None,2,Value::Int(_))|(None,4,Value::DInt(_)|Value::Real(_))=>true,_=>false
  }{Some(id)}else{None}
 }
 fn tag(&self,n:&str)->Result<TagId>{self.resolve(n).ok_or_else(||format!("unknown or mismatched STL tag {n}"))}
 fn operand(&mut self,s:&str)->Result<Operand>{
  let s=s.trim();match s.to_ascii_uppercase().as_str(){"RLO"=>return Ok(Operand::Rlo),"BR"=>return Ok(Operand::Br),"STW"=>return Ok(Operand::Status),_=>{}}
  if let Some(id)=self.resolve(s){return Ok(Operand::Tag(id));}
  let u=s.to_ascii_uppercase();
  let v=if u=="TRUE"{Value::Bool(true)}else if u=="FALSE"{Value::Bool(false)}
   else if let Some(n)=u.strip_prefix("INT#"){Value::Int(n.parse().map_err(|_|"invalid INT literal")?)}
   else if let Some(n)=u.strip_prefix("DINT#").or_else(||u.strip_prefix("L#")){Value::DInt(n.parse().map_err(|_|"invalid DINT literal")?)}
   else if let Some(n)=u.strip_prefix("REAL#"){Value::Real(n.parse().map_err(|_|"invalid REAL literal")?)}
   else if let Some(n)=u.strip_prefix("LREAL#"){Value::LReal(n.parse().map_err(|_|"invalid LREAL literal")?)}
   else if let Some(n)=u.strip_prefix("T#").or_else(||u.strip_prefix("TIME#")){
    let split=n.find(|c:char|!c.is_ascii_digit()).ok_or("TIME unit required")?;let val:i64=n[..split].parse().map_err(|_|"invalid TIME literal")?;
    let factor=match &n[split..]{"MS"=>1,"S"=>1000,"M"=>60000,"H"=>3600000,"D"=>86400000,_=>return Err("unsupported TIME unit".into())};Value::Time(val.checked_mul(factor).ok_or("TIME overflow")?)
   }else if let Ok(n)=s.parse::<i32>(){Value::DInt(n)}
   else if let Ok(n)=s.parse::<f64>(){Value::LReal(n)}
   else{return Err(format!("unknown STL operand {s}"));};
  Ok(Operand::Literal(self.reg(v)?))
 }
 fn input(&mut self,s:&str)->Result<usize>{match self.operand(s)?{Operand::Literal(i)=>Ok(i),Operand::Tag(tag)=>{let dst=self.reg(self.m.read(tag)?.zero())?;self.emit(Op::Load{dst,tag})?;Ok(dst)},Operand::Rlo=>{let dst=self.reg(Value::Bool(false))?;self.awl(AwlOp::GetRlo(dst))?;Ok(dst)},_=>Err("unsupported CALL input".into())}}
 fn call(&mut self,s:&str)->Result<()>{
  if self.depth!=0{return Err("CALL inside STL branch not supported".into());}
  let (name,pins)=s.split_once('(').ok_or("CALL requires named instance pins")?;
  let b=*self.instances.get(name.trim()).ok_or("undeclared CALL instance")?;
  let pins=pins.strip_suffix(')').ok_or("CALL closing parenthesis")?;
  let (inputs,outputs):(&[&str],&[&str])=match b.kind{
   FbKind::Ton|FbKind::Tof|FbKind::Tp=>(&["IN","PT"],&["Q","ET"]),
   FbKind::Tonr=>(&["IN","R","PT"],&["Q","ET"]),
   FbKind::Ctu=>(&["CU","R","PV"],&["Q","CV"]),
   FbKind::Ctd=>(&["CD","LD","PV"],&["Q","CV"]),
   FbKind::Ctud=>(&["CU","CD","R","LD","PV"],&["QU","QD","CV"]),
   FbKind::RTrig|FbKind::FTrig=>(&["CLK"],&["Q"]),
   FbKind::Sr|FbKind::Rs=>(&["S","R"],&["Q"])
  };
  let mut ins=vec![None;inputs.len()];let mut outs=vec![None;outputs.len()];
  for p in pins.split(',').filter(|p|!p.trim().is_empty()){
   if let Some((k,v))=p.split_once(":="){let i=inputs.iter().position(|x|x.eq_ignore_ascii_case(k.trim())).ok_or("unknown CALL input")?;if ins[i].is_some(){return Err("duplicate CALL input".into());}ins[i]=Some(self.input(v)?);}
   else if let Some((k,v))=p.split_once("=>"){let i=outputs.iter().position(|x|x.eq_ignore_ascii_case(k.trim())).ok_or("unknown CALL output")?;let tag=self.tag(v)?;if outs[i].is_some()||outs.contains(&Some(tag)){return Err("duplicate CALL output".into());}outs[i]=Some(tag);}
   else{return Err("invalid CALL pin syntax".into());}
  }
  let a=ins.into_iter().collect::<Option<Vec<_>>>().ok_or("missing CALL input")?;
  let mut o=Vec::new();for p in outputs{o.push(self.reg(match *p{"ET"=>Value::Time(0),"CV"=>Value::DInt(0),_=>Value::Bool(false)})?);}
  let instance=b.index;let op=match b.kind{
   FbKind::Ton|FbKind::Tof|FbKind::Tp=>Op::Timer{instance,input:a[0],preset:a[1],q:o[0],et:o[1]},
   FbKind::Tonr=>Op::Retentive{instance,input:a[0],reset:a[1],preset:a[2],q:o[0],et:o[1]},
   FbKind::Ctu|FbKind::Ctd=>Op::Counter{instance,input:a[0],control:a[1],preset:a[2],q:o[0],cv:o[1]},
   FbKind::Ctud=>Op::UpDown{instance,up:a[0],down:a[1],reset:a[2],load:a[3],preset:a[4],qu:o[0],qd:o[1],cv:o[2]},
   FbKind::RTrig|FbKind::FTrig=>Op::Edge{instance,input:a[0],q:o[0]},
   FbKind::Sr|FbKind::Rs=>Op::Latch{instance,set:a[0],reset:a[1],q:o[0]}
  };self.emit(op)?;for (tag,src) in outs.into_iter().zip(o){if let Some(tag)=tag{self.emit(Op::Store{tag,src})?;}}self.awl(AwlOp::CallEnd)?;Ok(())
 }
 fn line(&mut self,line:&str)->Result<()>{
  let mut line=line.trim();
  if let Some((label,tail))=line.split_once(':'){
   if !label.chars().any(char::is_whitespace)&&!label.is_empty()&&label.bytes().all(|x|x.is_ascii_alphanumeric()||x==b'_'){
    if self.depth!=0||self.labels.insert(label.to_ascii_uppercase(),self.code.len()).is_some(){return Err("duplicate label or label inside branch".into());}line=tail.trim();
   }
  }
  if line.is_empty(){return Ok(());}
  let (mn,arg)=line.split_once(char::is_whitespace).unwrap_or((line,""));let mn=mn.to_ascii_uppercase();let arg=arg.trim();
  let noarg=||if arg.is_empty(){Ok(())}else{Err("unexpected instruction operand".to_owned())};
  let logic=|m:&str|match m.as_bytes()[0]{b'A'=>BitOp::And,b'O'=>BitOp::Or,_=>BitOp::Xor};
  let op=match mn.as_str(){
   "L"=>AwlOp::Load(self.operand(arg)?),"T"=>AwlOp::Transfer(self.tag(arg)?),
   "A"|"AN"|"O"|"ON"|"X"|"XN" if !arg.is_empty()=>AwlOp::Logic(logic(&mn),mn.ends_with('N'),self.operand(arg)?),
   "O"=>AwlOp::OrGroup,
   "A("|"AN("|"O("|"ON("|"X("|"XN("=>{noarg()?;if self.depth>=7{return Err("STL branch nesting limit".into());}self.depth+=1;AwlOp::Open(logic(&mn),mn.contains('N'))},
   ")"=>{noarg()?;if self.depth==0{return Err("unmatched close branch".into());}self.depth-=1;AwlOp::Close},
   "="|"S"|"R"=>{if self.depth!=0{return Err("coil inside STL branch unsupported".into());}AwlOp::Coil(match mn.as_str(){"="=>Coil::Normal,"S"=>Coil::Set,_=>Coil::Reset},self.tag(arg)?)},
   "NOT"=>{noarg()?;AwlOp::Invert},"SET"|"CLR"=>{noarg()?;AwlOp::SetRlo(mn=="SET")},"SAVE"=>{noarg()?;AwlOp::Save},
   "FP"|"FN"=>AwlOp::Edge(self.tag(arg)?,mn=="FN"),
   "TAK"=>{noarg()?;AwlOp::Swap},"PUSH"=>{noarg()?;AwlOp::Push},"POP"=>{noarg()?;AwlOp::Pop},
   "ABS"|"SQR"|"SQRT"|"NEGI"|"NEGD"|"NEGR"=>{noarg()?;AwlOp::Unary(match mn.as_str(){"ABS"=>Unary::Abs,"SQR"=>Unary::Square,"SQRT"=>Unary::Sqrt,"NEGI"=>Unary::Neg(Type::Int),"NEGD"=>Unary::Neg(Type::DInt),_=>Unary::Neg(Type::Real)})},
   "ITD"|"DTR"|"RND"|"TRUNC"=>{noarg()?;AwlOp::Unary(Unary::Convert(match mn.as_str(){"ITD"=>Type::Int,"DTR"=>Type::DInt,_=>Type::Real},if mn=="DTR"{Type::Real}else{Type::DInt},if mn=="RND"{Rounding::NearestEven}else{Rounding::Truncate}))},
   "AW"|"OW"|"XOW"|"AD"|"OD"|"XOD"=>{noarg()?;AwlOp::Word(logic(&mn),if mn.ends_with('W'){Type::Int}else{Type::DInt})},
   "JC"|"JCN"|"JU"|"JBI"|"JNBI"|"JZ"|"JN"|"JP"|"JM"|"JPZ"|"JMZ"=>{
    if self.depth!=0||arg.is_empty(){return Err("jump requires label outside branch".into());}
    let idx=if mn=="JU"{self.emit(Op::Jump{target:0})?}else{self.awl(AwlOp::Jump(match mn.as_str(){"JC"=>Condition::Rlo(true),"JCN"=>Condition::Rlo(false),"JBI"=>Condition::Br(true),"JNBI"=>Condition::Br(false),"JZ"=>Condition::Zero(true),"JN"=>Condition::Zero(false),"JP"=>Condition::Positive,"JM"=>Condition::Negative,"JPZ"=>Condition::Nonnegative,_=>Condition::Nonpositive},0))?};
    self.jumps.push((idx,arg.to_ascii_uppercase()));return Ok(());
   },
   "NOP"=>{if !matches!(arg,""|"0"|"1"){return Err("invalid NOP operand".into());}return Ok(());},
   "BE"|"BEU"=>{noarg()?;if self.depth!=0{return Err("block end inside branch".into());}self.emit(Op::Halt)?;return Ok(());},
   "CALL"=>return self.call(arg),
   _=>{
    noarg()?;
    let (base,t)=match mn.as_str(){ "MOD"=>("MOD",None),_ if mn.ends_with('I')=>(&mn[..mn.len()-1],Some(Type::Int)),_ if mn.ends_with('D')=>(&mn[..mn.len()-1],Some(Type::DInt)),_ if mn.ends_with('R')=>(&mn[..mn.len()-1],Some(Type::Real)),_ =>(mn.as_str(),None)};
    match base{
     "+"|"-"|"*"|"/"|"MOD"=>AwlOp::Binary(match base{"+"=>Arithmetic::Add,"-"=>Arithmetic::Sub,"*"=>Arithmetic::Mul,"/"=>Arithmetic::Div,_=>Arithmetic::Mod},t),
     "=="|"<>"|"<"|">"|"<="|">="=>AwlOp::Comparison(match base{"=="=>Compare::Eq,"<>"=>Compare::Ne,"<"=>Compare::Lt,">"=>Compare::Gt,"<="=>Compare::Le,_=>Compare::Ge},t),
     _=>return Err(format!("unsupported STL instruction {mn}"))
    }
   }
  };self.awl(op)?;Ok(())
 }
}
pub fn compile(source:&str,memory:&Memory,budget:usize)->Result<Vm>{compile_with_instances(source,memory,budget,&[])}
/// Standard FB calls use project-supplied named instances and explicit pin bindings.
/// Numeric operands are typed rather than raw S7 accumulator bit reinterpretations.
pub fn compile_with_instances(source:&str,memory:&Memory,budget:usize,definitions:&[(&str,FbKind)])->Result<Vm>{
 if source.len()>1_000_000||definitions.len()>100_000{return Err("STL resource limit".into());}
 let mut b=Builder{m:memory,code:Vec::new(),regs:Vec::new(),timers:Vec::new(),states:Vec::new(),instances:HashMap::new(),labels:HashMap::new(),jumps:Vec::new(),depth:0};
 for &(name,kind) in definitions{
  if name.is_empty()||b.instances.contains_key(name){return Err("duplicate or invalid STL instance".into());}
  let index=match kind{
   FbKind::Ton|FbKind::Tof|FbKind::Tp=>{let i=b.timers.len();b.timers.push(match kind{FbKind::Ton=>TimerKind::Ton,FbKind::Tof=>TimerKind::Tof,_=>TimerKind::Tp});i},
   _=>{let i=b.states.len();b.states.push(match kind{FbKind::Tonr=>StatefulKind::Tonr,FbKind::Ctu=>StatefulKind::Ctu,FbKind::Ctd=>StatefulKind::Ctd,FbKind::Ctud=>StatefulKind::Ctud,FbKind::RTrig=>StatefulKind::Rising,FbKind::FTrig=>StatefulKind::Falling,FbKind::Sr=>StatefulKind::Sr,FbKind::Rs=>StatefulKind::Rs,_=>return Err("invalid STL FB kind".into())});i}
  };b.instances.insert(name.into(),Instance{kind,index});
 }
 for (n,line) in source.lines().enumerate(){let line=line.split("//").next().unwrap_or("");for statement in line.split(';'){b.line(statement).map_err(|e|format!("STL line {}: {e}",n+1))?;}}
 if b.depth!=0{return Err("unclosed STL branch".into());}b.emit(Op::Halt)?;
 for (i,name) in b.jumps{let target=*b.labels.get(&name).ok_or_else(||format!("unknown STL label {name}"))?;b.code[i]=match b.code[i]{Op::Jump{..}=>Op::Jump{target},Op::Awl(AwlOp::Jump(c,_))=>Op::Awl(AwlOp::Jump(c,target)),_=>return Err("invalid jump patch".into())};}
 Vm::with_stateful(b.code,b.regs,memory,budget,b.timers,b.states)
}
