//! Fixed-size latest-image mailboxes; the scan never waits for a worker lock.
use crate::{memory::{Memory,Result,TagId,Value},runtime::Io};
use std::{sync::{Arc,Mutex,TryLockError,atomic::{AtomicU64,AtomicBool,Ordering}},time::{Duration,Instant}};
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Failure{Fault,Zero,Hold}
#[derive(Clone,Debug)]
pub struct Image{pub epoch:u64,pub enabled:bool,pub values:Vec<Value>,at:Instant}
struct Input{epoch:u64,values:Vec<Value>,good:bool,at:Instant,seq:u64,failure:Option<(u64,u64)>}
struct Shared{epoch:AtomicU64,faulted:AtomicBool,policy:Failure,output:Mutex<Image>,input:Mutex<Input>,lease:Duration}
pub struct ScanLink{shared:Arc<Shared>,inputs:Vec<TagId>,outputs:Vec<TagId>,zeros:Vec<Value>,policy:Failure,lease:Duration,seen:u64,seen_failure:Option<(u64,u64)>,created:Instant,last_good:Option<Instant>,active:bool}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum LinkState{Waiting,Fresh,Stale,Failed,Busy}
#[derive(Clone,Copy,Debug)]
pub struct LinkHealth{pub epoch:u64,pub state:LinkState,pub age_ms:Option<u64>,pub local_cpu_ready:bool}
#[derive(Clone)]
pub struct WorkerLink{shared:Arc<Shared>,input_types:Vec<Value>}
fn same(a:&Value,b:&Value)->bool{std::mem::discriminant(a)==std::mem::discriminant(b)&&match b{Value::Real(x)=>x.is_finite(),Value::LReal(x)=>x.is_finite(),Value::String(s)=>s.len()<=254&&!s.contains('\0'),_=>true}}
pub fn link(m:&Memory,inputs:Vec<TagId>,outputs:Vec<TagId>,policy:Failure,lease:Duration)->Result<(ScanLink,WorkerLink)>{
 if inputs.len()>128||outputs.len()>128||lease<Duration::from_millis(10)||lease>Duration::from_secs(180){return Err("invalid I/O mapping or lease".into());}
 let mut seen=std::collections::HashSet::new();
 let mut zeros=Vec::new();
 for &id in &inputs{if !seen.insert(id)||!m.program_writable(id)? && !m.is_input(id)? || m.is_output(id)?{return Err("invalid input mapping".into());}let v=m.read(id)?.zero();if !same(&v,&v){return Err("unsupported input type".into());}zeros.push(v);}
 let mut out=Vec::new();for &id in &outputs{let v=m.read(id)?.zero();if !same(&v,&v){return Err("unsupported output type".into());}out.push(v);}
 let now=Instant::now();let shared=Arc::new(Shared{epoch:AtomicU64::new(0),faulted:AtomicBool::new(false),policy,output:Mutex::new(Image{epoch:0,enabled:false,values:out,at:now}),input:Mutex::new(Input{epoch:0,values:zeros.clone(),good:false,at:now,seq:0,failure:None}),lease});
 Ok((ScanLink{shared:shared.clone(),inputs,outputs,zeros:zeros.clone(),policy,lease,seen:0,seen_failure:None,created:now,last_good:None,active:false},WorkerLink{shared,input_types:zeros}))
}
impl WorkerLink{
 /// Observation only: freshness of the published input mailbox, not a
 /// guarantee of peer connectivity or remote device readiness.
 pub fn health(&self)->LinkHealth{
  let epoch=self.epoch();let local_cpu_ready=self.ready();
  let (state,age_ms)=match self.shared.input.try_lock(){
   Ok(i) if i.epoch!=epoch||i.seq==0=>(LinkState::Waiting,None),
   Ok(i)=>{let age=i.at.elapsed();let state=if !i.good{LinkState::Failed}else if age>self.shared.lease{LinkState::Stale}else{LinkState::Fresh};(state,Some(age.as_millis().min(u64::MAX as u128)as u64))},
   Err(TryLockError::WouldBlock)=>(LinkState::Busy,None),
   Err(TryLockError::Poisoned(_))=>(LinkState::Failed,None),
  };LinkHealth{epoch,state,age_ms,local_cpu_ready}
 }
 pub fn types(&self)->Result<(Vec<Value>,Vec<Value>)>{let out=self.shared.output.lock().map_err(|_|"output mailbox poisoned")?;Ok((self.input_types.clone(),out.values.iter().map(Value::zero).collect()))}
 pub fn ready(&self)->bool{!self.shared.faulted.load(Ordering::Acquire)}
 pub fn failure_policy(&self)->Failure{self.shared.policy}
 pub fn epoch(&self)->u64{self.shared.epoch.load(Ordering::Acquire)}
 pub fn output(&self)->Result<Image>{
  let out=self.shared.output.lock().map_err(|_|"output mailbox poisoned")?;
  let epoch=self.epoch();if !self.ready()||out.epoch!=epoch||out.at.elapsed()>self.shared.lease{return Ok(Image{epoch,enabled:false,values:out.values.iter().map(Value::zero).collect(),at:Instant::now()});}Ok(out.clone())
 }
 pub fn publish(&self,epoch:u64,values:&[Value])->Result<bool>{
  if values.len()!=self.input_types.len()||!values.iter().zip(&self.input_types).all(|(a,b)|same(b,a)){return Err("invalid input image".into());}
  let mut i=self.shared.input.lock().map_err(|_|"input mailbox poisoned")?;
  if epoch!=self.epoch(){return Ok(false);}
  i.values.clone_from_slice(values);i.epoch=epoch;i.good=true;i.at=Instant::now();i.seq=i.seq.wrapping_add(1);Ok(true)
 }
 pub fn failed(&self,epoch:u64)->Result<()>{
  let mut i=self.shared.input.lock().map_err(|_|"input mailbox poisoned")?;
  if epoch==self.epoch(){i.epoch=epoch;i.good=false;i.at=Instant::now();i.seq=i.seq.wrapping_add(1);i.failure=Some((epoch,i.seq));}Ok(())
 }
}
impl ScanLink{
 fn transition(&mut self,active:bool){if self.active!=active{self.shared.epoch.fetch_add(1,Ordering::AcqRel);self.active=active;self.created=Instant::now();self.last_good=None;}}
 fn publish_output(&mut self,m:&Memory,enabled:bool)->Result<()>{
  self.transition(enabled);
  match self.shared.output.try_lock(){
   Ok(mut out)=>{out.epoch=self.shared.epoch.load(Ordering::Acquire);out.enabled=enabled;out.at=Instant::now();for (v,id) in out.values.iter_mut().zip(&self.outputs){*v=if enabled{m.read(*id)?.clone()}else{v.zero()};}Ok(())},
   Err(TryLockError::WouldBlock)=>Ok(()),Err(TryLockError::Poisoned(_))=>Err("output mailbox poisoned".into())
  }
 }
 fn failure(&self,m:&mut Memory)->Result<()>{match self.policy{Failure::Fault=>Err("I/O link failure or expired lease".into()),Failure::Hold=>Ok(()),Failure::Zero=>{for (&id,v) in self.inputs.iter().zip(&self.zeros){m.write(id,v.clone())?;}Ok(())}}}
}
impl Io for ScanLink{
 fn set_fault(&mut self,fault:bool){self.shared.faulted.store(fault,Ordering::Release);}
 fn read_inputs(&mut self,m:&mut Memory)->Result<()>{
  let mut bad=false;
  match self.shared.input.try_lock(){
   Ok(i)=>{if let Some(f)=i.failure{if Some(f)!=self.seen_failure{self.seen_failure=Some(f);if f.0==self.shared.epoch.load(Ordering::Acquire)&&self.policy==Failure::Fault{bad=true;}}}if i.seq!=self.seen{self.seen=i.seq;if i.epoch==self.shared.epoch.load(Ordering::Acquire){if i.good&&i.at.elapsed()<=self.lease{
     for (&id,v) in self.inputs.iter().zip(&i.values){if !same(m.read(id)?,v){return Err("input schema changed".into());}}
     for (&id,v) in self.inputs.iter().zip(&i.values){m.write(id,v.clone())?;}self.last_good=Some(i.at);
    }else{bad=true;}}}},
   Err(TryLockError::WouldBlock)=>{},Err(TryLockError::Poisoned(_))=>return Err("input mailbox poisoned".into())
  }
  if bad||self.last_good.unwrap_or(self.created).elapsed()>self.lease{self.failure(m)?;}Ok(())
 }
 fn write_outputs(&mut self,m:&Memory)->Result<()>{self.publish_output(m,true)}
 fn safe_outputs(&mut self,m:&Memory)->Result<()>{self.shared.epoch.fetch_add(1,Ordering::AcqRel);self.active=false;self.created=Instant::now();self.last_good=None;self.publish_output(m,false)}
}
/// Multiple independent links; reject overlapping input ownership at construction.
pub struct Links{links:Vec<ScanLink>}
impl Links{
 pub fn new(links:Vec<ScanLink>)->Result<Self>{if links.len()>8{return Err("at most eight I/O links".into());}let mut ids=std::collections::HashSet::new();for l in &links{for id in &l.inputs{if !ids.insert(*id){return Err("duplicate I/O input owner".into());}}}Ok(Self{links})}
}
impl Io for Links{
 fn set_fault(&mut self,fault:bool){for l in &mut self.links{l.set_fault(fault);}}
 fn read_inputs(&mut self,m:&mut Memory)->Result<()>{for l in &mut self.links{l.read_inputs(m)?;}Ok(())}
 fn write_outputs(&mut self,m:&Memory)->Result<()>{for l in &mut self.links{l.write_outputs(m)?;}Ok(())}
 fn safe_outputs(&mut self,m:&Memory)->Result<()>{let mut error=None;for l in &mut self.links{if let Err(e)=l.safe_outputs(m){error=Some(e);}}error.map_or(Ok(()),Err)}
}
