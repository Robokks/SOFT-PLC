//! Single owner of the offline CPU; bounded command queue and coalesced snapshots.
use crate::project::{Project,Cpu,parse_input,tick_period};
use softplc_core::{memory::Value,runtime::State};
use std::{sync::{Arc,Mutex,atomic::{AtomicBool,Ordering},mpsc::{self,SyncSender,Receiver,RecvTimeoutError}},thread::{self,JoinHandle},time::{Duration,Instant}};
pub enum Command{Build(Project),Run,Stop,Reset,Step,Input(String,String)}
#[derive(Clone,Debug)]
pub struct Watch{pub name:String,pub value:Value,pub input:bool}
#[derive(Clone,Debug)]
pub struct Snapshot{pub loaded:bool,pub state:State,pub message:String,pub fault:Option<String>,pub cycles:u64,pub scan_us:u128,pub max_us:u128,pub overruns:u64,pub tags:Vec<Watch>}
impl Default for Snapshot{fn default()->Self{Self{loaded:false,state:State::Stop,message:"Build a project to start offline simulation".into(),fault:None,cycles:0,scan_us:0,max_us:0,overruns:0,tags:vec![]}}}
pub struct Worker{tx:SyncSender<Command>,snapshot:Arc<Mutex<Snapshot>>,closing:Arc<AtomicBool>,join:Option<JoinHandle<()>>}
impl Worker{
 pub fn new()->Self{let(tx,rx)=mpsc::sync_channel(16);let snapshot=Arc::new(Mutex::new(Snapshot::default()));let closing=Arc::new(AtomicBool::new(false));let s=snapshot.clone();let c=closing.clone();let join=thread::spawn(move||run(rx,s,c));Self{tx,snapshot,closing,join:Some(join)}}
 pub fn send(&self,c:Command)->Result<(),String>{self.tx.try_send(c).map_err(|e|format!("command not queued: {e}"))}
 pub fn snapshot(&self)->Snapshot{self.snapshot.lock().map(|s|s.clone()).unwrap_or_default()}
}
impl Drop for Worker{fn drop(&mut self){self.closing.store(true,Ordering::Release);if let Some(t)=self.join.take(){let _=t.join();}}}
fn publish(cpu:&Option<Cpu>,message:&str,shared:&Mutex<Snapshot>){
 let mut s=Snapshot{message:message.into(),..Default::default()};
 if let Some(c)=cpu{let d=c.diagnostics();s.loaded=true;s.state=c.state();s.fault=c.fault().map(str::to_owned);s.cycles=d.cycles;s.scan_us=d.last.as_micros();s.max_us=d.max.as_micros();s.overruns=d.overruns;
  s.tags=c.memory().snapshot().into_iter().take(10000).map(|(name,value)|{let input=c.memory().find(&name).and_then(|id|c.memory().is_input(id).ok()).unwrap_or(false);Watch{name,value,input}}).collect();}
 if let Ok(mut dst)=shared.lock(){*dst=s;}
}
fn run(rx:Receiver<Command>,shared:Arc<Mutex<Snapshot>>,closing:Arc<AtomicBool>){
 let mut cpu:Option<Cpu>=None;let mut next=Instant::now();let mut last=Instant::now();let mut message=String::new();
 while !closing.load(Ordering::Acquire){
  let running=cpu.as_ref().is_some_and(|c|c.state()==State::Run);
  let wait=if running{next.saturating_duration_since(Instant::now()).min(Duration::from_millis(50))}else{Duration::from_millis(50)};
  let mut changed=false;
  match rx.recv_timeout(wait){
   Ok(cmd)=>{changed=true;let result=(||->Result<String,String>{match cmd{
    Command::Build(p)=>{if cpu.as_ref().is_some_and(|c|c.state()==State::Run){return Err("STOP before build".into());}
     // A failed build removes the old executable to avoid running stale code.
     cpu=None;cpu=Some(p.compile()?);Ok("Build succeeded — offline CPU STOP".into())},
    other=>{let c=cpu.as_mut().ok_or("build first")?;match other{
     Command::Run=>{c.start()?;next=Instant::now();Ok("Offline CPU RUN".into())},
     Command::Stop=>{c.stop()?;Ok("CPU stopped; output image zeroed".into())},
     Command::Reset=>{c.reset()?;Ok("CPU reset".into())},
     Command::Step=>{c.step()?;Ok("Single scan complete; outputs masked by STOP".into())},
     Command::Input(n,v)=>{c.set_virtual_input(&n,parse_input(c.memory().read(c.memory().find(&n).ok_or("unknown tag")?)?,&v)?)?;Ok(format!("Input {n} updated"))},
     Command::Build(_)=>unreachable!()
    }}
   }})();message=result.unwrap_or_else(|e|format!("Error: {e}"));},
   Err(RecvTimeoutError::Disconnected)=>break,Err(RecvTimeoutError::Timeout)=>{}
  }
  if let Some(c)=&mut cpu{if c.state()==State::Run&&Instant::now()>=next{let period=tick_period(c);
   if let Err(e)=c.run_once(){message=format!("FAULT: {e}");changed=true;}
   let due=next+period;let now=Instant::now();next=if due<=now{now+period}else{due};
  }}
  if changed||last.elapsed()>=Duration::from_millis(100){publish(&cpu,&message,&shared);last=Instant::now();}
 }
 if let Some(c)=&mut cpu{let _=c.stop();}
}
