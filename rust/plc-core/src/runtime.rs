use crate::memory::{Memory,Result,Value};
use std::time::{Duration,Instant};
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum State{Stop,Run,Fault}
#[derive(Default,Debug)]
pub struct Diagnostics{pub cycles:u64,pub overruns:u64,pub last:Duration,pub max:Duration,pub min:Option<Duration>,pub jitter:Duration,pub max_jitter:Duration,pub resyncs:u64}
pub trait Program{
    fn max_tick_period(&self)->Option<Duration>{None}
    fn startup(&mut self,_:&mut Memory)->Result<()>{Ok(())}
    fn execute(&mut self,m:&mut Memory,elapsed:Duration)->Result<()>;
    fn step(&mut self,m:&mut Memory,elapsed:Duration)->Result<()>{self.execute(m,elapsed)}
    fn reset(&mut self)->Result<()>{Ok(())}
}
pub trait Io{fn set_fault(&mut self,_:bool){} fn read_inputs(&mut self,m:&mut Memory)->Result<()>;fn write_outputs(&mut self,m:&Memory)->Result<()>;fn safe_outputs(&mut self,m:&Memory)->Result<()>{self.write_outputs(m)}}
pub struct VirtualIo;
impl Io for VirtualIo{fn read_inputs(&mut self,_:&mut Memory)->Result<()>{Ok(())}fn write_outputs(&mut self,_:&Memory)->Result<()>{Ok(())}}
pub struct Runtime<P,I>{memory:Memory,diagnostics:Diagnostics,program:P,io:I,state:State,fault:Option<String>,period:Duration,watchdog:Duration,previous:Option<Instant>,next:Option<Instant>}
impl<P:Program,I:Io> Runtime<P,I>{
    pub fn new(mut memory:Memory,program:P,io:I,period:Duration,watchdog:Duration)->Result<Self>{
        if period<Duration::from_millis(1)||period>Duration::from_secs(60)||watchdog<Duration::from_millis(1)||watchdog>Duration::from_secs(60){return Err("invalid timing".into());}
        if program.max_tick_period().is_some_and(|p|period>p){return Err("runtime tick exceeds shortest OB period".into());}
        memory.zero_outputs();Ok(Self{memory,program,io,state:State::Stop,fault:None,period,watchdog,previous:None,next:None,diagnostics:Diagnostics::default()})
    }
    pub fn state(&self)->State{self.state}
    pub fn memory(&self)->&Memory{&self.memory}
    pub fn program(&self)->&P{&self.program}
    pub fn diagnostics(&self)->&Diagnostics{&self.diagnostics}
    pub fn fault(&self)->Option<&str>{self.fault.as_deref()}
    fn safe(&mut self)->Result<()>{self.memory.zero_outputs();self.io.safe_outputs(&self.memory)}
    fn fail(&mut self,e:String)->String{self.state=State::Fault;self.io.set_fault(true);let e=match self.safe(){Ok(())=>e,Err(s)=>format!("{e}; zero output delivery failed: {s}")};self.fault=Some(e.clone());e}
    pub fn start(&mut self)->Result<()>{
        if self.state==State::Fault{return Err("reset required".into());}if self.state==State::Run{return Ok(());}
        if let Err(e)=self.safe(){return Err(self.fail(e));}
        let t=Instant::now();if let Err(e)=self.program.startup(&mut self.memory){return Err(self.fail(e));}
        if t.elapsed()>self.watchdog{return Err(self.fail("startup watchdog".into()));}
        self.state=State::Run;self.previous=None;self.next=Some(Instant::now());Ok(())
    }
    pub fn stop(&mut self)->Result<()>{if self.state!=State::Fault{self.state=State::Stop;}self.previous=None;self.next=None;self.safe().map_err(|e|self.fail(e))}
    pub fn reset(&mut self)->Result<()>{if self.state==State::Run{return Err("stop before reset".into());}self.memory.reset();if let Err(e)=self.program.reset(){return Err(self.fail(e));}if let Err(e)=self.safe(){return Err(self.fail(e));}self.state=State::Stop;self.io.set_fault(false);self.fault=None;self.previous=None;self.next=None;self.diagnostics=Diagnostics::default();Ok(())}
    pub fn step(&mut self)->Result<()>{if self.state!=State::Stop{return Err("STOP required".into());}self.scan(false)}
    pub fn run_once(&mut self)->Result<()>{if self.state!=State::Run{return Err("RUN required".into());}self.scan(true)}
    fn scan(&mut self,publish:bool)->Result<()>{
        let t=Instant::now();let elapsed=self.previous.map_or(self.period,|p|t.duration_since(p));self.previous=if publish{Some(t)}else{None};
        let r:Result<()>=(||{self.io.read_inputs(&mut self.memory)?;if let Some(id)=self.memory.find("System.CycleTime"){self.memory.write(id,Value::Time(elapsed.as_millis().min(i64::MAX as u128) as i64))?;}if publish{self.program.execute(&mut self.memory,elapsed)?;}else{self.program.step(&mut self.memory,elapsed)?;}if t.elapsed()>self.watchdog{return Err("watchdog exceeded".into());}if publish{self.io.write_outputs(&self.memory)?;}else{self.safe()?;}if t.elapsed()>self.watchdog{return Err("I/O watchdog exceeded".into());}Ok(())})();
        let d=t.elapsed();let x=&mut self.diagnostics;x.cycles=x.cycles.saturating_add(1);x.last=d;x.max=x.max.max(d);x.min=Some(x.min.map_or(d,|v|v.min(d)));if d>self.period{x.overruns=x.overruns.saturating_add(1);}r.map_err(|e|self.fail(e))
    }
    pub fn tick(&mut self)->Result<()>{
        if self.state!=State::Run{return Err("RUN required".into());}let due=self.next.unwrap_or_else(Instant::now);std::thread::sleep(due.saturating_duration_since(Instant::now()));let j=Instant::now().saturating_duration_since(due);self.diagnostics.jitter=j;self.diagnostics.max_jitter=self.diagnostics.max_jitter.max(j);self.run_once()?;
        let next=due+self.period;let now=Instant::now();self.next=if next<=now{self.diagnostics.resyncs=self.diagnostics.resyncs.saturating_add(1);Some(now+self.period)}else{Some(next)};Ok(())
    }
}

// Offline simulator only: external drivers retain exclusive ownership of real inputs.
impl<P:Program> Runtime<P,VirtualIo>{
 pub fn set_virtual_input(&mut self,name:&str,value:Value)->Result<()>{let id=self.memory.find(name).ok_or("unknown simulation input")?;if !self.memory.is_input(id)?{return Err("only simulation input tags may be edited".into());}self.memory.write(id,value)}
}
