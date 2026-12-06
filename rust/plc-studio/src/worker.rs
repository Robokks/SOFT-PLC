//! Single owner of offline or explicitly connected CPU. Bounded commands and latest-only monitoring.
use crate::project::{Project,Cpu,parse_input};
use softplc_core::{memory::{Value,Memory,Result as PlcResult},runtime::{State,Diagnostics},exchange::LinkHealth};
use softplc_host::connected::{Connected,Config as IoConfig,Endpoint};
use std::path::PathBuf;
use softplc_platform::{Config as Scheduling,Guard};
use std::{sync::{Arc,Mutex,atomic::{AtomicBool,Ordering},mpsc::{self,SyncSender,Receiver,RecvTimeoutError}},thread::{self,JoinHandle},time::{Duration,Instant}};
pub enum Command{Build(Project),BuildConnected{project:Project,path:PathBuf,allow_external:bool},Disconnect,Run,Stop,Reset,Step,Input(String,String),Configure(Scheduling)}
enum Instance{Offline(Cpu),Connected(Connected)}
impl Instance{
 fn state(&self)->State{match self{Self::Offline(c)=>c.state(),Self::Connected(c)=>c.cpu.state()}}
 fn memory(&self)->&Memory{match self{Self::Offline(c)=>c.memory(),Self::Connected(c)=>c.cpu.memory()}}
 fn diagnostics(&self)->&Diagnostics{match self{Self::Offline(c)=>c.diagnostics(),Self::Connected(c)=>c.cpu.diagnostics()}}
 fn fault(&self)->Option<&str>{match self{Self::Offline(c)=>c.fault(),Self::Connected(c)=>c.cpu.fault()}}
 fn next_release(&self)->Option<Instant>{match self{Self::Offline(c)=>c.next_release(),Self::Connected(c)=>c.cpu.next_release()}}
 fn start(&mut self)->PlcResult<()>{match self{Self::Offline(c)=>c.start(),Self::Connected(c)=>c.cpu.start()}}
 fn stop(&mut self)->PlcResult<()>{match self{Self::Offline(c)=>c.stop(),Self::Connected(c)=>c.cpu.stop()}}
 fn reset(&mut self)->PlcResult<()>{match self{Self::Offline(c)=>c.reset(),Self::Connected(c)=>c.cpu.reset()}}
 fn step(&mut self)->PlcResult<()>{match self{Self::Offline(c)=>c.step(),Self::Connected(_)=>Err("STEP unavailable with connected I/O".into())}}
 fn run_due(&mut self)->PlcResult<bool>{match self{Self::Offline(c)=>c.run_due(),Self::Connected(c)=>c.cpu.run_due()}}
 fn shutdown(&mut self)->PlcResult<()>{match self{Self::Offline(c)=>c.stop(),Self::Connected(c)=>c.shutdown()}}
 fn input(&mut self,n:&str,v:&str)->PlcResult<()>{match self{Self::Offline(c)=>{let value=parse_input(c.memory().read(c.memory().find(n).ok_or("unknown tag")?)?,v)?;c.set_virtual_input(n,value)},Self::Connected(_)=>Err("host writes disabled for connected runtime".into())}}
 fn connected(&self)->bool{matches!(self,Self::Connected(_))}
 fn mode(&self)->&'static str{if self.connected(){"Connected"}else{"Offline"}}
}
#[derive(Clone,Debug)]
pub struct ConnectionWatch{pub endpoint:Endpoint,pub health:LinkHealth}
#[derive(Clone,Debug)]
pub struct Watch{pub name:String,pub value:Value,pub input:bool}
#[derive(Clone,Debug)]
pub struct Snapshot{
 pub loaded:bool,pub connected:bool,pub connections:Vec<ConnectionWatch>,pub state:State,pub message:String,pub fault:Option<String>,pub cycles:u64,
 pub scan_us:u128,pub min_us:Option<u128>,pub max_us:u128,pub mean_us:u128,pub overruns:u64,
 pub jitter_us:u128,pub min_jitter_us:Option<u128>,pub max_jitter_us:u128,pub mean_jitter_us:u128,
 pub wake_samples:u64,pub missed_releases:u64,pub resyncs:u64,pub tags:Vec<Watch>,
 pub scheduling:Scheduling,pub scheduling_active:bool,pub available_cores:Vec<usize>,
}
impl Default for Snapshot{fn default()->Self{Self{
 loaded:false,connected:false,connections:vec![],state:State::Stop,message:"Build a project to start offline simulation".into(),fault:None,cycles:0,
 scan_us:0,min_us:None,max_us:0,mean_us:0,overruns:0,jitter_us:0,min_jitter_us:None,max_jitter_us:0,mean_jitter_us:0,
 wake_samples:0,missed_releases:0,resyncs:0,tags:vec![],scheduling:Scheduling::default(),scheduling_active:false,available_cores:vec![],
}}}
pub struct Worker{tx:SyncSender<Command>,snapshot:Arc<Mutex<Arc<Snapshot>>>,closing:Arc<AtomicBool>,join:Option<JoinHandle<()>>}
impl Worker{
 pub fn new()->Self{
  let(tx,rx)=mpsc::sync_channel(16);let snapshot=Arc::new(Mutex::new(Arc::new(Snapshot::default())));
  let closing=Arc::new(AtomicBool::new(false));let s=snapshot.clone();let c=closing.clone();
  let join=thread::spawn(move||run(rx,s,c));Self{tx,snapshot,closing,join:Some(join)}
 }
 pub fn send(&self,c:Command)->Result<(),String>{self.tx.try_send(c).map_err(|e|format!("command not queued: {e}"))}
 pub fn snapshot(&self)->Arc<Snapshot>{self.snapshot.lock().map(|s|Arc::clone(&s)).unwrap_or_default()}
}
impl Drop for Worker{fn drop(&mut self){self.closing.store(true,Ordering::Release);if let Some(t)=self.join.take(){let _=t.join();}}}
fn publish(cpu:&Option<Instance>,message:&str,shared:&Mutex<Arc<Snapshot>>,scheduling:Scheduling,active:bool,cores:&[usize]){
 let mut s=Snapshot{message:message.into(),scheduling,scheduling_active:active,available_cores:cores.to_vec(),..Default::default()};
 if let Some(c)=cpu{
  let d=c.diagnostics();s.loaded=true;s.connected=c.connected();if let Instance::Connected(c)=c{s.connections=c.endpoints.iter().cloned().zip(c.health()).map(|(endpoint,health)|ConnectionWatch{endpoint,health}).collect();}s.state=c.state();s.fault=c.fault().map(str::to_owned);s.cycles=d.cycles;
  s.scan_us=d.last.as_micros();s.min_us=d.min.map(|v|v.as_micros());s.max_us=d.max.as_micros();s.mean_us=d.average.as_micros();s.overruns=d.overruns;
  s.jitter_us=d.jitter.as_micros();s.min_jitter_us=d.min_jitter.map(|v|v.as_micros());s.max_jitter_us=d.max_jitter.as_micros();s.mean_jitter_us=d.average_jitter.as_micros();
  s.wake_samples=d.wake_samples;s.missed_releases=d.missed_releases;s.resyncs=d.resyncs;
  s.tags=c.memory().watch_snapshot(10000).into_iter().map(|(name,value,input)|Watch{name,value,input}).collect();
 }
 // The scan owner never waits for a UI-held snapshot lock; drop old data
 // outside the lock. UI readers retain an Arc rather than cloning all tags.
 let next=Arc::new(s);if let Ok(mut dst)=shared.try_lock(){let old=std::mem::replace(&mut *dst,next);drop(dst);drop(old);}
}
fn restore(guard:&mut Option<Guard>)->Result<(),String>{
 if let Some(g)=guard.take(){g.restore()}else{Ok(())}
}
fn run(rx:Receiver<Command>,shared:Arc<Mutex<Arc<Snapshot>>>,closing:Arc<AtomicBool>){
 let mut cpu:Option<Instance>=None;let mut last=Instant::now();
 let mut message="Build a project to start offline simulation".to_owned();
 let mut config=Scheduling::default();let mut guard:Option<Guard>=None;let mut restore_failed=false;
 let cores=softplc_platform::available_cores().unwrap_or_default();
 publish(&cpu,&message,&shared,config,false,&cores);
 while !closing.load(Ordering::Acquire){
  let wait=cpu.as_ref().and_then(|c|c.next_release()).map(|t|t.saturating_duration_since(Instant::now()).min(Duration::from_millis(50))).unwrap_or(Duration::from_millis(50));
  let mut changed=false;
  match rx.recv_timeout(wait){
   Ok(cmd)=>{changed=true;let result=(||->Result<String,String>{match cmd{
    Command::Configure(c)=>{
     if cpu.as_ref().is_some_and(|c|c.state()==State::Run){return Err("STOP before changing scheduling".into());}
     if restore_failed{return Err("OS scheduling restoration failed; restart Studio".into());}
     c.validate()?;if c.core.is_some_and(|i|!cores.contains(&i)){return Err("core unavailable".into());}
     config=c;Ok("Scheduling configured for next RUN".into())
    },
    Command::Build(p)=>{
     if cpu.as_ref().is_some_and(|c|c.state()==State::Run){return Err("STOP before build".into());}
     if let Some(mut old)=cpu.take(){old.shutdown()?;}
     cpu=Some(Instance::Offline(p.compile()?));Ok("Build succeeded — offline CPU STOP".into())
    },
    Command::BuildConnected{project,path,allow_external}=>{
     if cpu.as_ref().is_some_and(|c|c.state()==State::Run){return Err("STOP before connected build".into());}
     if let Some(mut old)=cpu.take(){old.shutdown()?;}
     let io=IoConfig::load(&path)?;
     cpu=Some(Instance::Connected(Connected::build(&project,&io,allow_external)?));
     Ok("Connected CPU built in STOP; RUN requires explicit command".into())
    },
    Command::Disconnect=>{
     if cpu.as_ref().is_some_and(|c|c.state()==State::Run){return Err("STOP before disconnect".into());}
     if let Some(mut old)=cpu.take(){old.shutdown()?;}
     Ok("Disconnected; build required".into())
    },
    other=>{let c=cpu.as_mut().ok_or("build first")?;match other{
     Command::Run=>{
      if restore_failed{return Err("OS scheduling restoration failed; restart Studio".into());}
      if c.state()==State::Run{return Ok(format!("{} CPU RUN",c.mode()));}
      if c.state()==State::Fault{return Err("reset required".into());}
      let g=Guard::apply(config)?;
      if let Err(e)=c.start(){if let Err(r)=g.restore(){restore_failed=true;return Err(format!("{e}; {r}"));}return Err(e);}
      guard=Some(g);Ok(format!("{} CPU RUN",c.mode()))
     },
     Command::Stop=>{
      let result=c.stop();if let Err(e)=restore(&mut guard){restore_failed=true;return Err(e);}result?;
      Ok("CPU stopped; output image zeroed".into())
     },
     Command::Reset=>{c.reset()?;Ok("CPU reset".into())},
     Command::Step=>{c.step()?;Ok("Single scan complete; outputs masked by STOP".into())},
     Command::Input(n,v)=>{c.input(&n,&v)?;Ok(format!("Input {n} updated"))},
     Command::Build(_)|Command::BuildConnected{..}|Command::Disconnect|Command::Configure(_)=>unreachable!()
    }}
   }})();message=result.unwrap_or_else(|e|format!("Error: {e}"));},
   Err(RecvTimeoutError::Disconnected)=>break,Err(RecvTimeoutError::Timeout)=>{}
  }
  if let Some(c)=&mut cpu{
   if c.state()==State::Run{
    if let Err(e)=c.run_due(){message=format!("FAULT: {e}");changed=true;}
   }
   if c.state()!=State::Run&&guard.is_some(){if let Err(e)=restore(&mut guard){restore_failed=true;message=format!("{message}; OS scheduling restore failed: {e}");}changed=true;}
  }
  if changed||last.elapsed()>=Duration::from_millis(100){publish(&cpu,&message,&shared,config,guard.is_some()&&(config.core.is_some()||config.realtime),&cores);last=Instant::now();}
 }
 if let Some(c)=&mut cpu{let _=c.stop();}
 let _=restore(&mut guard);
 if let Some(mut c)=cpu.take(){let _=c.shutdown();}
}
