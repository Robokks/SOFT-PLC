//! Bounded IEC-style sequential charts with explicit scan semantics.
//! Actions run for the current marking, then guards are evaluated and a
//! deterministic nonconflicting transition set is committed simultaneously.
//! Newly entered steps run their actions on the following scan.
use crate::{memory::{Memory,Result,TagId,Value},instructions::Ton,runtime::Program,vm::Vm};
use std::{collections::HashSet,time::Duration};
const MAX_ITEMS:usize=4096;
const MAX_DEPTH:usize=8;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Qualifier{N,S,R,P,L(Duration),D(Duration),SD(Duration),DS(Duration),SL(Duration)}
impl Qualifier{
 fn duration(self)->Option<Duration>{match self{Self::L(d)|Self::D(d)|Self::SD(d)|Self::DS(d)|Self::SL(d)=>Some(d),_=>None}}
}
#[derive(Clone,Copy,Debug)]
pub struct Binding{pub action:usize,pub qualifier:Qualifier}
#[derive(Clone,Debug)]
pub struct Step{pub name:String,pub initial:bool,pub actions:Vec<Binding>}
#[derive(Clone,Copy,Debug)]
pub enum Guard{Always,Bool{tag:TagId,negated:bool},Ton{preset:Duration,enable:Option<TagId>}}
#[derive(Clone,Debug)]
pub struct Transition{pub from:Vec<usize>,pub to:Vec<usize>,pub guard:Guard}
/// A body runs only while its action is enabled. Its own written tags are not
/// implicitly cleared on disable; use status tags for nonstored Boolean outputs.
pub enum Body{None,Compiled(Vm),Nested(Box<Chart>)}
pub struct Action{pub name:String,pub status:Option<TagId>,pub body:Body}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct StepState{
 pub active:bool,pub elapsed:Duration,pub last_duration:Duration,pub total_active:Duration,pub activations:u64,
}
#[derive(Clone,Copy,Default)]
struct Timing{pending:Option<Duration>,limited:Option<Duration>}
struct Bound{step:usize,action:usize,q:Qualifier,timing:Timing}
#[derive(Clone,Copy,Default)]
struct ActionState{stored:bool,enabled:bool,request:bool,reset:bool}
pub struct Chart{
 steps:Vec<Step>,transitions:Vec<Transition>,actions:Vec<Action>,
 state:Vec<StepState>,entered:Vec<bool>,bindings:Vec<Bound>,action_state:Vec<ActionState>,
 timers:Vec<Ton>,selected:Vec<bool>,reserved:Vec<bool>,
 now:Duration,depth:usize,size:usize,
}
fn bool_tag(m:&Memory,tag:TagId)->Result<bool>{if let Value::Bool(v)=m.read(tag)?{Ok(*v)}else{Err("SFC guard/status requires BOOL".into())}}
fn valid_duration(d:Duration)->bool{d>=Duration::from_millis(1)&&d<=Duration::from_secs(86400)&&d.subsec_nanos()%1_000_000==0}
fn names<'a>(iter:impl Iterator<Item=&'a str>)->Result<()>{
 let mut set=HashSet::new();for n in iter{if n.is_empty()||n.len()>128||!set.insert(n){return Err("invalid or duplicate SFC name".into());}}Ok(())
}
impl Chart{
 pub fn new(steps:Vec<Step>,transitions:Vec<Transition>,actions:Vec<Action>,m:&Memory)->Result<Self>{
  if steps.is_empty()||!steps.iter().any(|s|s.initial)||steps.len()>MAX_ITEMS||transitions.len()>MAX_ITEMS||actions.len()>MAX_ITEMS{return Err("invalid SFC chart size or initial marking".into());}
  names(steps.iter().map(|s|s.name.as_str()))?;names(actions.iter().map(|a|a.name.as_str()))?;
  let mut size=steps.len()+transitions.len()+actions.len();let mut depth=1;let mut outputs=HashSet::new();
  for a in &actions{
   if let Some(tag)=a.status{bool_tag(m,tag)?;if !m.program_writable(tag)?||!outputs.insert(tag){return Err("read-only or duplicate SFC action status".into());}}
   if let Body::Nested(child)=&a.body{depth=depth.max(1+child.depth);size=size.checked_add(child.size).ok_or("SFC size overflow")?;}
  }
  let mut bindings=Vec::new();
  for (step,s) in steps.iter().enumerate(){
   for b in &s.actions{
    if b.action>=actions.len()||b.qualifier.duration().is_some_and(|d|!valid_duration(d)){return Err("invalid SFC action binding or duration".into());}
    size+=1;if size>MAX_ITEMS{return Err("SFC total size limit".into());}
    bindings.push(Bound{step,action:b.action,q:b.qualifier,timing:Timing::default()});
   }
  }
  for t in &transitions{
   for side in [&t.from,&t.to]{
    if side.is_empty()||side.len()>steps.len(){return Err("empty or excessive SFC transition endpoints".into());}
    let mut unique=HashSet::new();for &i in side{if i>=steps.len()||!unique.insert(i){return Err("invalid or duplicate transition endpoint".into());}}
    size+=side.len();if size>MAX_ITEMS{return Err("SFC total size limit".into());}
   }
   match t.guard{
    Guard::Always=>{},Guard::Bool{tag,..}=>{bool_tag(m,tag)?;},
    Guard::Ton{preset,enable}=>{if !valid_duration(preset){return Err("invalid SFC TON preset".into());}if let Some(tag)=enable{bool_tag(m,tag)?;}}
   }
  }
  if depth>MAX_DEPTH||size>MAX_ITEMS{return Err("SFC nesting or total size limit".into());}
  let n=steps.len();let t=transitions.len();let a=actions.len();
  let mut chart=Self{steps,transitions,actions,state:vec![StepState::default();n],entered:vec![false;n],bindings,action_state:vec![ActionState::default();a],timers:vec![Ton::default();t],selected:vec![false;t],reserved:vec![false;n],now:Duration::ZERO,depth,size};
  chart.reset()?;Ok(chart)
 }
 pub fn step(&self,index:usize)->Option<&StepState>{self.state.get(index)}
 pub fn action_enabled(&self,index:usize)->Option<bool>{self.action_state.get(index).map(|a|a.enabled)}
 pub fn nested(&self,index:usize)->Option<&Chart>{match &self.actions.get(index)?.body{Body::Nested(c)=>Some(c),_=>None}}
 pub fn scan(&mut self,m:&mut Memory,elapsed:Duration)->Result<()>{self.scan_checkpoint(m,elapsed,&mut |_|Ok(()))}
 pub fn scan_checkpoint(&mut self,m:&mut Memory,elapsed:Duration,checkpoint:&mut dyn FnMut(&mut Memory)->Result<()>)->Result<()>{
  checkpoint(m)?;
  // Evaluate qualifiers at the start of the action phase, using accumulated
  // active time from completed scans. Timed actions never use wall time.
  for a in &mut self.action_state{a.request=false;a.reset=false;}
  for b in &mut self.bindings{
   checkpoint(m)?;
   let s=self.state[b.step];let enter=self.entered[b.step];let a=&mut self.action_state[b.action];
   match b.q{
    Qualifier::N=>a.request|=s.active,
    Qualifier::S=>{if enter{a.stored=true;}},
    Qualifier::R=>a.reset|=enter,
    Qualifier::P=>a.request|=enter,
    Qualifier::L(d)=>a.request|=s.active&&s.elapsed<d,
    Qualifier::D(d)=>a.request|=s.active&&s.elapsed>=d,
    Qualifier::SD(d)|Qualifier::DS(d)=>{
     if enter{b.timing.pending=Some(self.now.saturating_add(d));}
     if matches!(b.q,Qualifier::DS(_))&&!s.active{b.timing.pending=None;}
     if b.timing.pending.is_some_and(|until|self.now>=until){a.stored=true;b.timing.pending=None;}
    },
    Qualifier::SL(d)=>{
     if enter{b.timing.limited=Some(self.now.saturating_add(d));}
     if b.timing.limited.is_some_and(|until|self.now>=until){b.timing.limited=None;}
     a.request|=b.timing.limited.is_some();
    }
   }
  }
  // Reset wins over simultaneous stored, timed and nonstored requests for
  // the same action. It also cancels pending delayed/stored activations.
  for b in &mut self.bindings{if self.action_state[b.action].reset{b.timing=Timing::default();}}
  for (i,a) in self.action_state.iter_mut().enumerate(){
   if a.reset{a.stored=false;}a.enabled=!a.reset&&(a.stored||a.request);
   checkpoint(m)?;
   if let Some(tag)=self.actions[i].status{if !m.program_writable(tag)?{return Err("read-only SFC status".into());}m.write(tag,Value::Bool(a.enabled))?;}
  }
  for (i,a) in self.actions.iter_mut().enumerate(){
   checkpoint(m)?;
   if self.action_state[i].enabled{match &mut a.body{
    Body::None=>{},Body::Compiled(vm)=>vm.scan_checkpoint(m,elapsed,&mut *checkpoint)?,
    Body::Nested(child)=>child.scan_checkpoint(m,elapsed,checkpoint)?,
   }}
  }
  self.entered.fill(false);
  // All guards see the same marking. Timed guards run even if an earlier
  // alternative transition wins, and reset once predecessors go inactive.
  let dt=i64::try_from(elapsed.as_millis()).map_err(|_|"SFC elapsed overflow")?;
  self.selected.fill(false);self.reserved.fill(false);
  for (i,t) in self.transitions.iter().enumerate(){
   checkpoint(m)?;
   let active=t.from.iter().all(|&s|self.state[s].active);
   let ready=match t.guard{
    Guard::Always=>active,
    Guard::Bool{tag,negated}=>active&&(bool_tag(m,tag)?^negated),
    Guard::Ton{preset,enable}=>{
     let en=match enable{Some(tag)=>bool_tag(m,tag)?,None=>true};
     self.timers[i].scan(active&&en,preset.as_millis() as i64,dt)?.q
    }
   };
   // Alternatives use declaration priority. Parallel disjoint transitions
   // can fire together. Do not merge tokens into an already-active step.
   if ready&&t.from.iter().chain(&t.to).all(|&s|!self.reserved[s])
    &&t.to.iter().all(|&s|!self.state[s].active||t.from.contains(&s)){
    self.selected[i]=true;for &s in t.from.iter().chain(&t.to){self.reserved[s]=true;}
   }
  }
  self.now=self.now.saturating_add(elapsed);
  for s in &mut self.state{if s.active{s.elapsed=s.elapsed.saturating_add(elapsed);s.total_active=s.total_active.saturating_add(elapsed);}}
  // No callbacks within the marking commit; transitions cannot cascade in
  // the same scan, even with unconditional guards.
  for (i,t) in self.transitions.iter().enumerate(){
   if self.selected[i]{for &j in &t.from{let s=&mut self.state[j];s.active=false;s.last_duration=s.elapsed;s.elapsed=Duration::ZERO;}
    self.timers[i].reset();}
  }
  for (i,t) in self.transitions.iter().enumerate(){
   if self.selected[i]{for &j in &t.to{let s=&mut self.state[j];s.active=true;s.elapsed=Duration::ZERO;s.activations=s.activations.saturating_add(1);self.entered[j]=true;}}
  }
  // A predecessor exit invalidates all its alternative TON guards, even
  // when a self-loop makes it active again in the next marking.
  for (i,t) in self.transitions.iter().enumerate(){if t.from.iter().any(|&j|self.entered[j]||!self.state[j].active){self.timers[i].reset();}}
  Ok(())
 }
}
impl Program for Chart{
 fn execute(&mut self,m:&mut Memory,elapsed:Duration)->Result<()>{self.scan(m,elapsed)}
 fn reset(&mut self)->Result<()>{
  self.now=Duration::ZERO;
  for (i,s) in self.steps.iter().enumerate(){self.state[i]=StepState{active:s.initial,activations:u64::from(s.initial),..StepState::default()};self.entered[i]=s.initial;}
  self.action_state.fill(ActionState::default());self.selected.fill(false);self.reserved.fill(false);
  for b in &mut self.bindings{b.timing=Timing::default();}
  for timer in &mut self.timers{timer.reset();}
  for a in &mut self.actions{match &mut a.body{Body::None=>{},Body::Compiled(vm)=>vm.reset()?,Body::Nested(c)=>c.reset()?,}}
  Ok(())
 }
}
