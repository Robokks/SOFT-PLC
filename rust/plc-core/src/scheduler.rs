//! Cooperative OB dispatch, with VM instruction checkpoints. No hardware preemption.
use crate::{memory::{Memory,Result,Value},runtime::Program,vm::Vm,sfc::Chart,mixed::MixedProgram};
use std::{collections::HashSet,time::{Duration,Instant}};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Kind { Startup, Main, Cyclic }
#[derive(Clone,Copy,Debug)]
pub struct Config {pub ob:u32,pub kind:Kind,pub period:Duration,pub priority:u8,pub watchdog:Duration}
#[derive(Clone,Debug,Default)]
pub struct TaskDiagnostics {
    pub cycles:u64,pub missed:u64,pub overruns:u64,pub last_duration:Duration,
    pub max_duration:Duration,pub max_release_jitter:Duration,
}
type Callback=Box<dyn FnMut(&mut Memory,Duration)->Result<()>+Send>;
enum Entry { Callback(Callback), Compiled(Vm), Sequential(Chart), Mixed(MixedProgram) }
pub struct Task {
    config:Config, entry:Option<Entry>,order:usize, diagnostics:TaskDiagnostics,
    next_us:u128,last_us:Option<u128>,
}
impl Task {
    pub fn new(config:Config,entry:impl FnMut(&mut Memory,Duration)->Result<()>+Send+'static)->Self {
        Self{config,order:0,entry:Some(Entry::Callback(Box::new(entry))),diagnostics:TaskDiagnostics::default(),next_us:0,last_us:None}
    }
    pub fn compiled(config:Config,vm:Vm)->Self{Self{config,order:0,entry:Some(Entry::Compiled(vm)),diagnostics:TaskDiagnostics::default(),next_us:0,last_us:None}}
    pub fn sequential(config:Config,chart:Chart)->Self{Self{config,order:0,entry:Some(Entry::Sequential(chart)),diagnostics:TaskDiagnostics::default(),next_us:0,last_us:None}}
    pub fn mixed(config:Config,program:MixedProgram)->Self{Self{config,order:0,entry:Some(Entry::Mixed(program)),diagnostics:TaskDiagnostics::default(),next_us:0,last_us:None}}
    pub fn mixed_program(&self)->Option<&MixedProgram>{match &self.entry{Some(Entry::Mixed(p))=>Some(p),_=>None}}
    pub fn config(&self)->Config{self.config}
    pub fn diagnostics(&self)->&TaskDiagnostics{&self.diagnostics}

}
fn duration(us:u128)->Duration {Duration::from_micros(us.min(u64::MAX as u128) as u64)}
pub struct Scheduler {tasks:Vec<Task>,clock_us:u128,first:bool}
impl Scheduler {
    pub fn new(mut tasks:Vec<Task>)->Result<Self>{
        if tasks.iter().filter(|t|t.config.kind==Kind::Main).count()!=1{return Err("exactly one main OB required".into());}
        let mut ids=HashSet::new();
        for t in &tasks{
            let c=t.config;
            if c.ob==0 || !ids.insert(c.ob) || c.priority>99 ||
              c.watchdog<Duration::from_millis(1)||c.watchdog>Duration::from_secs(60)||
              c.period<Duration::from_millis(1)||c.period>Duration::from_secs(60){return Err("invalid OB configuration".into());}
        }
        for (i,t) in tasks.iter_mut().enumerate(){t.order=i;}
        tasks.sort_by(|a,b|b.config.priority.cmp(&a.config.priority));
        let mut s=Self{tasks,clock_us:0,first:true};s.rearm();Ok(s)
    }
    pub fn tasks(&self)->&[Task]{&self.tasks}
    fn rearm(&mut self){
        self.clock_us=0;self.first=true;
        for t in &mut self.tasks {t.last_us=None;t.next_us=if t.config.kind==Kind::Main{0}else{t.config.period.as_micros()};}
    }
    fn invoke(&mut self,i:usize,m:&mut Memory,elapsed:Duration,base_us:u128,base:Instant,ancestor:Option<Instant>,preempt:bool)->Result<()>{
        let c=self.tasks[i].config;
        let cycle=m.find("System.CycleTime");
        let saved=cycle.map(|id|m.read(id).cloned()).transpose()?;
        if let Some(id)=cycle{m.write(id,Value::Time(elapsed.as_millis().min(i64::MAX as u128) as i64))?;}
        let start=Instant::now();
        let deadline=ancestor.map_or(start+c.watchdog,|a|a.min(start+c.watchdog));
        let mut entry=self.tasks[i].entry.take().ok_or("OB already active")?;
        // Cache the earliest eligible interrupt; avoid walking every OB on
        // every VM instruction. Recompute only after an interrupt dispatch.
        let mut next_interrupt=if preempt{self.next_interrupt(c.priority)}else{None};
        let mut checkpoint=|m:&mut Memory|->Result<()>{
            let now=Instant::now();
            if now>=deadline{return Err("active OB watchdog exceeded".into());}
            if let Some(due)=next_interrupt{
                let clock=base_us.saturating_add(now.saturating_duration_since(base).as_micros());
                if clock>=due{
                    self.service(m,clock,base_us,base,Some(c.priority),Some(deadline))?;
                    next_interrupt=self.next_interrupt(c.priority);
                    if Instant::now()>=deadline{return Err("active OB watchdog exceeded".into());}
                }
            }
            Ok(())
        };
        let result=match &mut entry{
            Entry::Callback(f)=>f(m,elapsed),
            Entry::Compiled(vm)=>vm.scan_checkpoint(m,elapsed,&mut checkpoint),
            Entry::Sequential(chart)=>chart.scan_checkpoint(m,elapsed,&mut checkpoint),
            Entry::Mixed(program)=>program.scan_checkpoint(m,elapsed,&mut checkpoint),
        };
        self.tasks[i].entry=Some(entry);
        let d=&mut self.tasks[i].diagnostics;let took=start.elapsed();
        d.cycles=d.cycles.saturating_add(1);d.last_duration=took;d.max_duration=d.max_duration.max(took);
        if c.kind!=Kind::Startup&&took>c.period{d.overruns=d.overruns.saturating_add(1);}
        if let (Some(id),Some(value))=(cycle,saved){m.write(id,value)?;}
        if Instant::now()>=deadline{return Err(format!("OB{} watchdog exceeded",c.ob));}
        result.map_err(|e|format!("OB{}: {e}",c.ob))
    }
    fn next_interrupt(&self,above:u8)->Option<u128>{
        self.tasks.iter().filter(|t|t.entry.is_some()&&t.config.kind==Kind::Cyclic&&t.config.priority>above).map(|t|t.next_us).min()
    }
    fn service(&mut self,m:&mut Memory,now:u128,base_us:u128,base:Instant,above:Option<u8>,ancestor:Option<Instant>)->Result<()>{
        for i in 0..self.tasks.len(){
            let t=&mut self.tasks[i];let c=t.config;
            if t.entry.is_none()||c.kind==Kind::Startup||now<t.next_us||above.is_some_and(|p|c.priority<=p||c.kind!=Kind::Cyclic){continue;}
            let period=c.period.as_micros();let late=now-t.next_us;let skipped=late/period;
            t.diagnostics.missed=t.diagnostics.missed.saturating_add(skipped.min(u64::MAX as u128) as u64);
            t.diagnostics.max_release_jitter=t.diagnostics.max_release_jitter.max(duration(late));
            t.next_us=t.next_us.saturating_add((skipped+1).saturating_mul(period));
            let delta=t.last_us.map_or(c.period,|last|duration(now.saturating_sub(last)));
            t.last_us=Some(now);
            self.invoke(i,m,delta,base_us,base,ancestor,true)?;
        }
        Ok(())
    }
    fn dispatch(&mut self,m:&mut Memory,elapsed:Duration)->Result<()> {
        if self.first{self.first=false;}else{self.clock_us=self.clock_us.saturating_add(elapsed.as_micros());}
        let now=self.clock_us;
        self.service(m,now,now,Instant::now(),None,None)
    }
}
impl Program for Scheduler {
    fn max_tick_period(&self)->Option<Duration>{self.tasks.iter().filter(|t|t.config.kind!=Kind::Startup).map(|t|t.config.period).min()}
    fn startup(&mut self,m:&mut Memory)->Result<()>{
        self.rearm();
        let mut startup:Vec<_>=(0..self.tasks.len()).filter(|&i|self.tasks[i].config.kind==Kind::Startup).collect();
        startup.sort_by_key(|&i|self.tasks[i].order);
        for i in startup{let dt=self.tasks[i].config.period;self.invoke(i,m,dt,0,Instant::now(),None,false)?;}
        Ok(())
    }
    fn execute(&mut self,m:&mut Memory,elapsed:Duration)->Result<()>{self.dispatch(m,elapsed)}
    fn execute_paced(&mut self,m:&mut Memory,_elapsed:Duration,release_delta:Duration)->Result<()>{
        self.dispatch(m,release_delta)
    }
    fn step(&mut self,m:&mut Memory,elapsed:Duration)->Result<()> {
        let i=self.tasks.iter().position(|t|t.config.kind==Kind::Main).ok_or("main OB absent")?;
        self.invoke(i,m,elapsed,self.clock_us,Instant::now(),None,false)
    }
    fn reset(&mut self)->Result<()> {
        self.rearm();for t in &mut self.tasks{t.diagnostics=TaskDiagnostics::default();match &mut t.entry{Some(Entry::Compiled(vm))=>vm.reset()?,Some(Entry::Sequential(chart))=>chart.reset()?,Some(Entry::Mixed(p))=>p.reset()?,_=>{}}}Ok(())
    }
}
