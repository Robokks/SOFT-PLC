//! Cooperative, scan-boundary OB dispatch. No hardware preemption.
use crate::{memory::{Memory,Result,Value},runtime::Program};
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
type Entry=Box<dyn FnMut(&mut Memory,Duration)->Result<()>+Send>;
pub struct Task {
    config:Config, entry:Entry, diagnostics:TaskDiagnostics,
    next_us:u128,last_us:Option<u128>,
}
impl Task {
    pub fn new(config:Config,entry:impl FnMut(&mut Memory,Duration)->Result<()>+Send+'static)->Self {
        Self{config,entry:Box::new(entry),diagnostics:TaskDiagnostics::default(),next_us:0,last_us:None}
    }
    pub fn config(&self)->Config{self.config}
    pub fn diagnostics(&self)->&TaskDiagnostics{&self.diagnostics}
    fn invoke(&mut self,m:&mut Memory,elapsed:Duration)->Result<()> {
        let cycle=m.find("System.CycleTime");
        let saved=cycle.map(|id|m.read(id).cloned()).transpose()?;
        if let Some(id)=cycle{m.write(id,Value::Time(elapsed.as_millis().min(i64::MAX as u128) as i64))?;}
        let start=Instant::now();
        let result=(self.entry)(m,elapsed);
        let duration=start.elapsed();
        let d=&mut self.diagnostics;
        d.cycles=d.cycles.saturating_add(1);d.last_duration=duration;d.max_duration=d.max_duration.max(duration);
        if self.config.kind!=Kind::Startup && duration>self.config.period{d.overruns=d.overruns.saturating_add(1);}
        if let (Some(id),Some(value))=(cycle,saved){m.write(id,value)?;}
        if duration>self.config.watchdog{return Err(format!("OB{} watchdog exceeded",self.config.ob));}
        result.map_err(|e|format!("OB{}: {e}",self.config.ob))
    }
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
        tasks.sort_by(|a,b|b.config.priority.cmp(&a.config.priority).then(a.config.ob.cmp(&b.config.ob)));
        let mut s=Self{tasks,clock_us:0,first:true};s.rearm();Ok(s)
    }
    pub fn tasks(&self)->&[Task]{&self.tasks}
    fn rearm(&mut self){
        self.clock_us=0;self.first=true;
        for t in &mut self.tasks {t.last_us=None;t.next_us=if t.config.kind==Kind::Main{0}else{t.config.period.as_micros()};}
    }
    fn dispatch(&mut self,m:&mut Memory,elapsed:Duration)->Result<()> {
        if self.first{self.first=false;}else{self.clock_us=self.clock_us.saturating_add(elapsed.as_micros());}
        let now=self.clock_us;
        for t in &mut self.tasks {
            if t.config.kind==Kind::Startup || now<t.next_us{continue;}
            let period=t.config.period.as_micros();
            let late=now-t.next_us;
            let skipped=late/period;
            t.diagnostics.missed=t.diagnostics.missed.saturating_add(skipped.min(u64::MAX as u128) as u64);
            t.diagnostics.max_release_jitter=t.diagnostics.max_release_jitter.max(duration(late));
            // Coalesce overdue releases; preserve fixed period phase.
            t.next_us=t.next_us.saturating_add((skipped+1).saturating_mul(period));
            let delta=t.last_us.map_or(t.config.period,|last|duration(now-last));
            t.last_us=Some(now);
            t.invoke(m,delta)?;
        }
        Ok(())
    }
}
impl Program for Scheduler {
    fn startup(&mut self,m:&mut Memory)->Result<()>{
        self.rearm();
        for t in &mut self.tasks {if t.config.kind==Kind::Startup{t.invoke(m,Duration::ZERO)?;}}
        Ok(())
    }
    fn execute(&mut self,m:&mut Memory,elapsed:Duration)->Result<()>{self.dispatch(m,elapsed)}
    fn step(&mut self,m:&mut Memory,elapsed:Duration)->Result<()> {
        self.tasks.iter_mut().find(|t|t.config.kind==Kind::Main).ok_or("main OB absent")?.invoke(m,elapsed)
    }
    fn reset(&mut self)->Result<()> {
        self.rearm();for t in &mut self.tasks{t.diagnostics=TaskDiagnostics::default();}Ok(())
    }
}
