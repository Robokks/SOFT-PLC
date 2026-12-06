//! Typed wire graph compiled once into the shared scan VM.
//! Within a network, tag reads precede all tag writes. Networks execute in
//! declaration order. Graph feedback must explicitly use a tag across scans.
use crate::{memory::{Memory,Result,TagId,Value},operations::{self,Arithmetic,Compare,BitOp,Type,Rounding},vm::{Op,Vm,TimerKind,StatefulKind}};
use std::collections::{HashMap,HashSet,BinaryHeap};
use std::cmp::Reverse;
use serde_json::Value as J;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Coil{Normal,Negated,Set,Reset}
#[derive(Clone,Debug)]
pub enum Kind{
 Read(TagId),Contact{tag:TagId,nc:bool},Constant(Value),Write(TagId),Coil{tag:TagId,mode:Coil},
 And,Or,Not,Xor,Math(Arithmetic),Compare(Compare),Convert{to:Type,rounding:Rounding},
 Ton,Tof,Ctu,Ctd,Sr,Rs,
}
#[derive(Clone,Debug)]
pub struct Node{pub id:String,pub kind:Kind}
#[derive(Clone,Debug)]
pub struct Pin{pub node:String,pub pin:String}
#[derive(Clone,Debug)]
pub struct Wire{pub from:Pin,pub to:Pin}
#[derive(Clone,Debug)]
pub struct Network{pub nodes:Vec<Node>,pub wires:Vec<Wire>}
impl Kind{
 fn inputs(&self)->&'static[&'static str]{match self{
  Self::Read(_)|Self::Contact{..}|Self::Constant(_)=>&[],
  Self::Write(_)|Self::Coil{..}|Self::Not|Self::Convert{..}=>&["IN"],
  Self::And|Self::Or|Self::Xor|Self::Math(_)|Self::Compare(_)=>&["IN1","IN2"],
  Self::Ton|Self::Tof=>&["IN","PT"],Self::Ctu=>&["CU","R","PV"],Self::Ctd=>&["CD","LD","PV"],Self::Sr|Self::Rs=>&["S","R"],
 }}
 fn outputs(&self)->&'static[&'static str]{match self{
  Self::Write(_)|Self::Coil{..}=>&[],
  Self::Ton|Self::Tof=>&["Q","ET"],Self::Ctu|Self::Ctd=>&["Q","CV"],Self::Sr|Self::Rs=>&["Q"],_=>&["OUT"],
 }}
}
fn id_ok(s:&str)->bool{!s.is_empty()&&s.len()<=64&&s.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'_'||c==b'-')}
fn fields(v:&J,allowed:&[&str])->Result<()>{if v.as_object().ok_or("expected FBD object")?.keys().any(|k|!allowed.contains(&k.as_str())){return Err("unsupported FBD field".into());}Ok(())}
fn string<'a>(v:&'a J,key:&str)->Result<&'a str>{v[key].as_str().ok_or_else(||format!("expected string field {key}"))}
fn tag(v:&J,m:&Memory)->Result<TagId>{let s=string(v,"tag")?;m.resolve_tag(s).ok_or_else(||format!("unknown or mismatched FBD tag {s}"))}
fn ty(s:&str)->Result<Type>{Ok(match s.to_ascii_uppercase().as_str(){
 "BOOL"=>Type::Bool,"BYTE"=>Type::Byte,"INT"=>Type::Int,"DINT"=>Type::DInt,"REAL"=>Type::Real,"LREAL"=>Type::LReal,"TIME"=>Type::Time,_=>return Err("unsupported FBD type".into())})}
fn zero(t:Type)->Result<Value>{Ok(match t{Type::Bool=>Value::Bool(false),Type::Byte=>Value::Byte(0),Type::Int=>Value::Int(0),Type::DInt=>Value::DInt(0),Type::Real=>Value::Real(0.0),Type::LReal=>Value::LReal(0.0),Type::Time=>Value::Time(0),Type::String=>return Err("FBD STRING unsupported".into())})}
fn constant(v:&J,t:Type)->Result<Value>{
 let i=||v.as_i64().ok_or("expected integer constant");
 let f=||v.as_f64().filter(|x|x.is_finite()).ok_or("expected finite number");
 Ok(match t{Type::Bool=>Value::Bool(v.as_bool().ok_or("expected BOOL constant")?),Type::Byte=>Value::Byte(u8::try_from(i()?).map_err(|_|"BYTE range")?),Type::Int=>Value::Int(i16::try_from(i()?).map_err(|_|"INT range")?),Type::DInt=>Value::DInt(i32::try_from(i()?).map_err(|_|"DINT range")?),Type::Time=>Value::Time(i()?),Type::Real=>{let n=f()? as f32;if !n.is_finite(){return Err("REAL range".into());}Value::Real(n)},Type::LReal=>Value::LReal(f()?),Type::String=>return Err("FBD STRING unsupported".into())})
}
fn parse_node(v:&J,m:&Memory)->Result<Node>{
 let id=string(v,"id")?.to_owned();if !id_ok(&id){return Err("invalid FBD node ID".into());}
 let k=string(v,"kind")?.to_ascii_uppercase();
 let kind=match k.as_str(){
 "READ"=>{fields(v,&["id","kind","tag"])?;Kind::Read(tag(v,m)?)},
 "CONTACT"=>{fields(v,&["id","kind","tag","nc"])?;Kind::Contact{tag:tag(v,m)?,nc:v.get("nc").map(|x|x.as_bool().ok_or("invalid NC flag")).transpose()?.unwrap_or(false)}},
 "CONSTANT"=>{fields(v,&["id","kind","type","value"])?;Kind::Constant(constant(&v["value"],ty(string(v,"type")?)?)?)},
 "WRITE"=>{fields(v,&["id","kind","tag"])?;Kind::Write(tag(v,m)?)},
 "COIL"=>{fields(v,&["id","kind","tag","mode"])?;let mode=match v.get("mode").map(|x|x.as_str().ok_or("invalid coil mode")).transpose()?.unwrap_or("normal"){"normal"=>Coil::Normal,"negated"=>Coil::Negated,"set"=>Coil::Set,"reset"=>Coil::Reset,_=>return Err("unknown coil mode".into())};Kind::Coil{tag:tag(v,m)?,mode}},
 "CONVERT"=>{fields(v,&["id","kind","to","rounding"])?;let rounding=match v.get("rounding").map(|x|x.as_str().ok_or("invalid rounding")).transpose()?.unwrap_or("truncate"){"truncate"=>Rounding::Truncate,"nearest_even"=>Rounding::NearestEven,_=>return Err("unknown rounding mode".into())};Kind::Convert{to:ty(string(v,"to")?)?,rounding}},
 _=>{fields(v,&["id","kind"])?;match k.as_str(){
 "AND"=>Kind::And,"OR"=>Kind::Or,"XOR"=>Kind::Xor,"NOT"=>Kind::Not,
 "ADD"=>Kind::Math(Arithmetic::Add),"SUB"=>Kind::Math(Arithmetic::Sub),"MUL"=>Kind::Math(Arithmetic::Mul),"DIV"=>Kind::Math(Arithmetic::Div),"MOD"=>Kind::Math(Arithmetic::Mod),
 "EQ"=>Kind::Compare(Compare::Eq),"NE"=>Kind::Compare(Compare::Ne),"LT"=>Kind::Compare(Compare::Lt),"GT"=>Kind::Compare(Compare::Gt),"LE"=>Kind::Compare(Compare::Le),"GE"=>Kind::Compare(Compare::Ge),
 "TON"=>Kind::Ton,"TOF"=>Kind::Tof,"CTU"=>Kind::Ctu,"CTD"=>Kind::Ctd,"SR"=>Kind::Sr,"RS"=>Kind::Rs,_=>return Err(format!("unsupported FBD block {k}"))}}
 };Ok(Node{id,kind})
}
fn pin(v:&J)->Result<Pin>{fields(v,&["node","pin"])?;Ok(Pin{node:string(v,"node")?.into(),pin:string(v,"pin")?.to_ascii_uppercase()})}
pub fn parse_json(source:&str,m:&Memory)->Result<Vec<Network>>{
 if source.len()>1_000_000{return Err("FBD source limit".into());}
 let root:J=serde_json::from_str(source).map_err(|e|e.to_string())?;
 let arr=root.as_array().ok_or("expected FBD network array")?;
 if arr.is_empty()||arr.len()>1000{return Err("invalid FBD network count".into());}
 let mut nets=Vec::new();
 for n in arr{
  fields(n,&["language","title","nodes","wires"])?;
  if n.get("language").is_some()&&!string(n,"language")?.eq_ignore_ascii_case("FBD"){return Err("non-FBD network".into());}
  let nodes=n["nodes"].as_array().ok_or("expected FBD nodes")?;let wires=n["wires"].as_array().ok_or("expected FBD wires")?;
  if nodes.is_empty()||nodes.len()>10000||wires.len()>40000{return Err("FBD network limits".into());}
  let nodes=nodes.iter().map(|v|parse_node(v,m)).collect::<Result<Vec<_>>>()?;
  let wires=wires.iter().map(|v|{fields(v,&["from","to"])?;Ok(Wire{from:pin(&v["from"])?,to:pin(&v["to"])?})}).collect::<Result<Vec<_>>>()?;
  nets.push(Network{nodes,wires});
 }Ok(nets)
}
struct Graph{order:Vec<usize>,incoming:Vec<Vec<(usize,usize)>>}
fn graph(n:&Network)->Result<Graph>{
 let len=n.nodes.len();
 if len==0||len>10000||n.wires.len()>40000{return Err("FBD network limits".into());}
 let mut ids=HashMap::new();
 for (i,node) in n.nodes.iter().enumerate(){if !id_ok(&node.id)||ids.insert(node.id.as_str(),i).is_some(){return Err("invalid or duplicate FBD node ID".into());}}
 let mut inputs:Vec<Vec<Option<(usize,usize)>>>=n.nodes.iter().map(|x|vec![None;x.kind.inputs().len()]).collect();
 let mut indegree=vec![0usize;len];let mut next=vec![Vec::new();len];
 for w in &n.wires{
  let a=*ids.get(w.from.node.as_str()).ok_or("unknown source node")?;let b=*ids.get(w.to.node.as_str()).ok_or("unknown destination node")?;
  let out=n.nodes[a].kind.outputs().iter().position(|p|p.eq_ignore_ascii_case(&w.from.pin)).ok_or("unknown output pin")?;
  let input=n.nodes[b].kind.inputs().iter().position(|p|p.eq_ignore_ascii_case(&w.to.pin)).ok_or("unknown input pin")?;
  if inputs[b][input].replace((a,out)).is_some(){return Err("multiple drivers for FBD input".into());}
  indegree[b]+=1;next[a].push(b);
 }
 let incoming=inputs.into_iter().map(|v|v.into_iter().collect::<Option<Vec<_>>>().ok_or("unconnected FBD input".to_owned())).collect::<Result<Vec<_>>>()?;
 let mut ready=BinaryHeap::new();for (i,&d) in indegree.iter().enumerate(){if d==0{ready.push(Reverse(i));}}
 let mut order=Vec::with_capacity(len);
 while let Some(Reverse(i))=ready.pop(){order.push(i);for &j in &next[i]{indegree[j]-=1;if indegree[j]==0{ready.push(Reverse(j));}}}
 if order.len()!=len{return Err("FBD cycle: use explicit tag feedback between scans".into());}Ok(Graph{order,incoming})
}
pub fn execution_order(n:&Network)->Result<Vec<String>>{Ok(graph(n)?.order.into_iter().map(|i|n.nodes[i].id.clone()).collect())}
struct Builder<'a>{m:&'a Memory,regs:Vec<Value>,code:Vec<Op>,timers:Vec<TimerKind>,states:Vec<StatefulKind>}
impl Builder<'_>{
 fn reg(&mut self,v:Value)->Result<usize>{if self.regs.len()>=100000||matches!(v,Value::String(_)){return Err("FBD register limit or unsupported type".into());}let i=self.regs.len();self.regs.push(v);Ok(i)}
 fn boolean(&mut self)->Result<usize>{self.reg(Value::Bool(false))}
 fn emit(&mut self,op:Op)->Result<()>{if self.code.len()>=99999{return Err("FBD code limit".into());}self.code.push(op);Ok(())}
 fn require_bool(&self,i:usize)->Result<()>{if !matches!(self.regs[i],Value::Bool(_)){return Err("FBD BOOL pin required".into());}Ok(())}
 fn read(&mut self,tag:TagId)->Result<usize>{let dst=self.reg(self.m.read(tag)?.zero())?;self.emit(Op::Load{dst,tag})?;Ok(dst)}
 fn state(&mut self,kind:StatefulKind)->usize{let i=self.states.len();self.states.push(kind);i}
 fn network(&mut self,n:&Network)->Result<()>{
  let g=graph(n)?;let mut outputs:Vec<Vec<usize>>=vec![Vec::new();n.nodes.len()];
  let mut stores=Vec::new();let mut written=HashSet::new();
  for i in g.order{
   let a=g.incoming[i].iter().map(|&(j,p)|outputs[j][p]).collect::<Vec<_>>();
   let out=match &n.nodes[i].kind{
    Kind::Read(tag)=>vec![self.read(*tag)?],
    Kind::Contact{tag,nc}=>{let r=self.read(*tag)?;self.require_bool(r)?;if *nc{self.emit(Op::Not{dst:r,src:r})?;}vec![r]},
    Kind::Constant(v)=>vec![self.reg(v.clone())?],
    Kind::Write(tag)|Kind::Coil{tag,..}=>{
     if !written.insert(*tag){return Err("multiple writes to same tag in one FBD network".into());}
     let mut src=a[0];
     if let Kind::Coil{mode,..}=&n.nodes[i].kind{
      self.require_bool(src)?;
      match mode{Coil::Normal=>{},Coil::Negated=>{let dst=self.boolean()?;self.emit(Op::Not{dst,src})?;src=dst;},
       Coil::Set|Coil::Reset=>{let old=self.read(*tag)?;self.require_bool(old)?;let dst=self.boolean()?;
        if *mode==Coil::Reset{let inv=self.boolean()?;self.emit(Op::Not{dst:inv,src})?;self.emit(Op::Bits{dst,a:old,b:inv,op:BitOp::And})?;}
        else{self.emit(Op::Bits{dst,a:old,b:src,op:BitOp::Or})?;}src=dst;
       }
      }
     }
     if !self.m.program_writable(*tag)?{return Err("read-only FBD destination".into());}
     stores.push(Op::Store{tag:*tag,src});vec![]
    },
    Kind::And|Kind::Or|Kind::Xor=>{self.require_bool(a[0])?;self.require_bool(a[1])?;let dst=self.boolean()?;let op=match &n.nodes[i].kind{Kind::And=>BitOp::And,Kind::Or=>BitOp::Or,_=>BitOp::Xor};self.emit(Op::Bits{dst,a:a[0],b:a[1],op})?;vec![dst]},
    Kind::Not=>{self.require_bool(a[0])?;let dst=self.boolean()?;self.emit(Op::Not{dst,src:a[0]})?;vec![dst]},
    Kind::Math(op)=>{let dst=self.reg(self.regs[a[0]].zero())?;self.emit(Op::Arithmetic{dst,a:a[0],b:a[1],op:*op})?;vec![dst]},
    Kind::Compare(op)=>{operations::compare(*op,&self.regs[a[0]].zero(),&self.regs[a[1]].zero())?;let dst=self.boolean()?;self.emit(Op::Compare{dst,a:a[0],b:a[1],op:*op})?;vec![dst]},
    Kind::Convert{to,rounding}=>{let dst=self.reg(zero(*to)?)?;self.emit(Op::Convert{dst,src:a[0],to:*to,rounding:*rounding})?;vec![dst]},
    Kind::Ton|Kind::Tof=>{let instance=self.timers.len();self.timers.push(if matches!(&n.nodes[i].kind,Kind::Ton){TimerKind::Ton}else{TimerKind::Tof});
     let q=self.boolean()?;let et=self.reg(Value::Time(0))?;self.emit(Op::Timer{instance,input:a[0],preset:a[1],q,et})?;vec![q,et]},
    Kind::Ctu|Kind::Ctd=>{let instance=self.state(if matches!(&n.nodes[i].kind,Kind::Ctu){StatefulKind::Ctu}else{StatefulKind::Ctd});
     let q=self.boolean()?;let cv=self.reg(Value::DInt(0))?;self.emit(Op::Counter{instance,input:a[0],control:a[1],preset:a[2],q,cv})?;vec![q,cv]},
    Kind::Sr|Kind::Rs=>{let instance=self.state(if matches!(&n.nodes[i].kind,Kind::Sr){StatefulKind::Sr}else{StatefulKind::Rs});
     let q=self.boolean()?;self.emit(Op::Latch{instance,set:a[0],reset:a[1],q})?;vec![q]},
   };outputs[i]=out;
  }
  for op in stores{self.emit(op)?;}Ok(())
 }
}
pub fn compile(networks:&[Network],m:&Memory,budget:usize)->Result<Vm>{
 if networks.is_empty()||networks.len()>1000{return Err("invalid FBD network count".into());}
 let mut b=Builder{m,regs:Vec::new(),code:Vec::new(),timers:Vec::new(),states:Vec::new()};
 for (i,n) in networks.iter().enumerate(){b.network(n).map_err(|e|format!("FBD network {}: {e}",i+1))?;}
 b.code.push(Op::Halt);Vm::with_stateful(b.code,b.regs,m,budget,b.timers,b.states)
}
pub fn compile_json(source:&str,m:&Memory,budget:usize)->Result<Vm>{compile(&parse_json(source,m)?,m,budget)}
