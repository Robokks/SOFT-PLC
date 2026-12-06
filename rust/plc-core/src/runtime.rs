use crate::memory::{Memory,Result,Value};
use std::time::{Duration,Instant};
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum State{Stop,Run,Fault}
#[derive(Default,Debug,Clone)]
pub struct Diagnostics{pub cycles:u64,pub overruns:u64,pub last:Duration,pub max:Duration,pub min:Option<Duration>,pub jitter:Duration,pub max_jitter:Duration,pub resyncs:u64,pub missed_releases:u64,pub wake_samples:u64,pub min_jitter:Option<Duration>,pub average:Duration,pub average_jitter:Duration,scan_total_ns:u128,wake_total_ns:u128}
impl Diagnostics{
    fn scan_sample(&mut self,d:Duration,period:Duration){
        self.cycles=self.cycles.saturating_add(1);self.last=d;self.max=self.max.max(d);
        self.min=Some(self.min.map_or(d,|v|v.min(d)));self.scan_total_ns=self.scan_total_ns.saturating_add(d.as_nanos());
        self.average=mean(self.scan_total_ns,self.cycles);if d>period{self.overruns=self.overruns.saturating_add(1);}
    }
    fn wake_sample(&mut self,j:Duration){
        self.wake_samples=self.wake_samples.saturating_add(1);self.jitter=j;self.max_jitter=self.max_jitter.max(j);
        self.min_jitter=Some(self.min_jitter.map_or(j,|v|v.min(j)));self.wake_total_ns=self.wake_total_ns.saturating_add(j.as_nanos());
        self.average_jitter=mean(self.wake_total_ns,self.wake_samples);
    }
}
fn nanos(n:u128)->Duration{Duration::new((n/1_000_000_000).min(u64::MAX as u128) as u64,(n%1_000_000_000)as u32)}
fn mean(total:u128,count:u64)->Duration{if count==0{Duration::ZERO}else{nanos(total/u128::from(count))}}
// First release strictly after completion, retaining the original phase.
// Coalesce missed slots, never issue a catch-up burst.
fn advance(due:Instant,now:Instant,period:Duration)->(Instant,u64){
    let elapsed=now.saturating_duration_since(due).as_nanos();
    let p=period.as_nanos();let skipped=elapsed/p;let remainder=elapsed%p;
    (now+nanos(p-remainder),skipped.min(u64::MAX as u128) as u64)
}
pub trait Program{
    fn max_tick_period(&self)->Option<Duration>{None}
    fn startup(&mut self,_:&mut Memory)->Result<()>{Ok(())}
    fn execute(&mut self,m:&mut Memory,elapsed:Duration)->Result<()>;
    /// Paced release delta is separate from measured physical elapsed time.
    fn execute_paced(&mut self,m:&mut Memory,elapsed:Duration,_release_delta:Duration)->Result<()>{self.execute(m,elapsed)}
    fn step(&mut self,m:&mut Memory,elapsed:Duration)->Result<()>{self.execute(m,elapsed)}
    fn reset(&mut self)->Result<()>{Ok(())}
}
pub trait Io{fn set_fault(&mut self,_:bool){} fn read_inputs(&mut self,m:&mut Memory)->Result<()>;fn write_outputs(&mut self,m:&Memory)->Result<()>;fn safe_outputs(&mut self,m:&Memory)->Result<()>{self.write_outputs(m)}}
pub struct VirtualIo;
impl Io for VirtualIo{fn read_inputs(&mut self,_:&mut Memory)->Result<()>{Ok(())}fn write_outputs(&mut self,_:&Memory)->Result<()>{Ok(())}}
pub struct Runtime<P,I>{memory:Memory,diagnostics:Diagnostics,program:P,io:I,state:State,fault:Option<String>,period:Duration,watchdog:Duration,previous:Option<Instant>,previous_release:Option<Instant>,next:Option<Instant>,retain:Option<crate::retain::Store>}
impl<P:Program,I:Io> Runtime<P,I>{
    pub fn new(mut memory:Memory,program:P,io:I,period:Duration,watchdog:Duration)->Result<Self>{
        if period<Duration::from_millis(1)||period>Duration::from_secs(60)||watchdog<Duration::from_millis(1)||watchdog>Duration::from_secs(60){return Err("invalid timing".into());}
        if program.max_tick_period().is_some_and(|p|period>p){return Err("runtime tick exceeds shortest OB period".into());}
        memory.zero_outputs();Ok(Self{memory,program,io,state:State::Stop,fault:None,period,watchdog,previous:None,previous_release:None,next:None,retain:None,diagnostics:Diagnostics::default()})
    }
    /// Attach persistence only to a newly constructed STOP runtime, before
    /// startup OB execution or any scan. A failed restore leaves it unchanged.
    pub fn with_retention(mut self,path:&std::path::Path,identity:[u8;32])->Result<Self>{
        if self.state!=State::Stop||self.diagnostics.cycles!=0||self.retain.is_some(){return Err("retention requires fresh CPU".into());}
        self.retain=Some(crate::retain::Store::open(path,identity,&mut self.memory)?);Ok(self)
    }
    pub fn retain_status(&self)->Option<crate::retain::Status>{self.retain.as_ref().map(|s|s.status())}
    pub fn state(&self)->State{self.state}
    pub fn memory(&self)->&Memory{&self.memory}
    pub fn program(&self)->&P{&self.program}
    pub fn diagnostics(&self)->&Diagnostics{&self.diagnostics}
    pub fn period(&self)->Duration{self.period}
    pub fn next_release(&self)->Option<Instant>{if self.state==State::Run{self.next}else{None}}
    pub fn fault(&self)->Option<&str>{self.fault.as_deref()}
    fn safe(&mut self)->Result<()>{self.memory.zero_outputs();self.io.safe_outputs(&self.memory)}
    fn fail(&mut self,e:String)->String{self.state=State::Fault;self.io.set_fault(true);let e=match self.safe(){Ok(())=>e,Err(s)=>format!("{e}; zero output delivery failed: {s}")};self.fault=Some(e.clone());e}
    pub fn start(&mut self)->Result<()>{
        if self.state==State::Fault{return Err("reset required".into());}if self.state==State::Run{return Ok(());}
        if let Err(e)=self.safe(){return Err(self.fail(e));}
        let t=Instant::now();if let Err(e)=self.program.startup(&mut self.memory){return Err(self.fail(e));}
        if t.elapsed()>self.watchdog{return Err(self.fail("startup watchdog".into()));}
        self.state=State::Run;self.previous=None;self.previous_release=None;self.next=Some(Instant::now());Ok(())
    }
    pub fn stop(&mut self)->Result<()>{if self.state!=State::Fault{self.state=State::Stop;}self.previous=None;self.previous_release=None;self.next=None;self.safe().map_err(|e|self.fail(e))}
    pub fn reset(&mut self)->Result<()>{if self.state==State::Run{return Err("stop before reset".into());}self.memory.reset();if let Some(s)=&self.retain{if let Err(e)=s.restore_cached(&mut self.memory){return Err(self.fail(e));}}if let Err(e)=self.program.reset(){return Err(self.fail(e));}if let Err(e)=self.safe(){return Err(self.fail(e));}self.state=State::Stop;self.io.set_fault(false);self.fault=None;self.previous=None;self.previous_release=None;self.next=None;self.diagnostics=Diagnostics::default();Ok(())}
    pub fn step(&mut self)->Result<()>{if self.state!=State::Stop{return Err("STOP required".into());}self.scan(false,Instant::now(),None)}
    pub fn run_once(&mut self)->Result<()>{if self.state!=State::Run{return Err("RUN required".into());}self.scan(true,Instant::now(),None)}
    fn scan(&mut self,publish:bool,t:Instant,release_delta:Option<Duration>)->Result<()>{
        let elapsed=self.previous.map_or(self.period,|p|t.duration_since(p));self.previous=if publish{Some(t)}else{None};
        let r:Result<()>=(||{self.io.read_inputs(&mut self.memory)?;if let Some(id)=self.memory.find("System.CycleTime"){self.memory.write(id,Value::Time(elapsed.as_millis().min(i64::MAX as u128) as i64))?;}if publish{if let Some(dt)=release_delta{self.program.execute_paced(&mut self.memory,elapsed,dt)?;}else{self.program.execute(&mut self.memory,elapsed)?;}}else{self.program.step(&mut self.memory,elapsed)?;}if t.elapsed()>self.watchdog{return Err("watchdog exceeded".into());}if publish{self.io.write_outputs(&self.memory)?;}else{self.safe()?;}if t.elapsed()>self.watchdog{return Err("I/O watchdog exceeded".into());}if let Some(s)=&mut self.retain{s.save(&self.memory)?;}if t.elapsed()>self.watchdog{return Err("retention/scan watchdog exceeded".into());}Ok(())})();
        self.diagnostics.scan_sample(t.elapsed(),self.period);r.map_err(|e|self.fail(e))
    }
    /// Nonblocking absolute-deadline scan. External event loops wait until
    /// next_release, then call this. An early wake does not execute logic.
    pub fn run_due(&mut self)->Result<bool>{
        if self.state!=State::Run{return Err("RUN required".into());}
        let due=self.next.ok_or("missing scan release")?;let start=Instant::now();
        if start<due{return Ok(false);}
        let late=start.duration_since(due);
        self.diagnostics.wake_sample(late);
        // Execute the most recent release slot if wake-up is multiple periods
        // late. Dispatch on that grid, not on variable wake-up intervals.
        let effective=start-nanos(late.as_nanos()%self.period.as_nanos());
        let delta=self.previous_release.map_or(self.period,|p|effective.duration_since(p));
        self.previous_release=Some(effective);
        self.scan(true,start,Some(delta))?;
        let (next,skipped)=advance(due,Instant::now(),self.period);
        self.next=Some(next);
        if skipped>0{self.diagnostics.resyncs=self.diagnostics.resyncs.saturating_add(1);self.diagnostics.missed_releases=self.diagnostics.missed_releases.saturating_add(skipped);}
        Ok(true)
    }
    /// Paced scan on the calling thread. Sleep until the absolute release;
    /// no spin or timer-resolution changes by default.
    pub fn tick(&mut self)->Result<()>{
        loop{let due=self.next_release().ok_or("RUN required")?;
            let remaining=due.saturating_duration_since(Instant::now());
            if !remaining.is_zero(){std::thread::sleep(remaining);}
            if self.run_due()?{return Ok(());}
        }
    }
}

// Offline simulator only: external drivers retain exclusive ownership of real inputs.
impl<P:Program> Runtime<P,VirtualIo>{
 pub fn set_virtual_inputs(&mut self,values:&[(usize,Value)])->Result<()>{
  if values.len()>10000{return Err("simulation input limit".into());}
  let mut seen=std::collections::HashSet::new();
  for (id,_) in values{if !self.memory.is_input(*id)?||!seen.insert(*id){return Err("invalid or duplicate simulation input".into());}}
  self.memory.write_batch(values)
 }
 pub fn set_virtual_input(&mut self,name:&str,value:Value)->Result<()>{let id=self.memory.find(name).ok_or("unknown simulation input")?;if !self.memory.is_input(id)?{return Err("only simulation input tags may be edited".into());}self.memory.write(id,value)}
}

#[cfg(test)]
mod timing_tests{
 use super::*;
 #[test]fn phase_preserved_without_catchup(){
  let t=Instant::now();let p=Duration::from_millis(10);
  for (ms,next,miss) in [(0,10,0),(9,10,0),(10,20,1),(27,30,2),(1001,1010,100)]{
   let (n,k)=advance(t,t+Duration::from_millis(ms),p);assert_eq!(n.duration_since(t),Duration::from_millis(next));assert_eq!(k,miss);
  }
 }
 #[test]fn exact_metrics_and_separate_samples(){
  let mut d=Diagnostics::default();let p=Duration::from_micros(10);
  for n in [2,5,14]{d.scan_sample(Duration::from_micros(n),p);}
  for n in [0,4]{d.wake_sample(Duration::from_micros(n));}
  assert_eq!(d.average,Duration::from_micros(7));assert_eq!(d.min,Some(Duration::from_micros(2)));assert_eq!(d.max,Duration::from_micros(14));assert_eq!(d.overruns,1);
  assert_eq!(d.wake_samples,2);assert_eq!(d.average_jitter,Duration::from_micros(2));assert_eq!(d.min_jitter,Some(Duration::ZERO));assert_eq!(d.max_jitter,Duration::from_micros(4));
 }
}
