//! Scan-driven standard FBs. TON/TOF/CTU/CTD preserve the original C++ ST
//! library's observable semantics for nonnegative presets and elapsed time.
use crate::memory::Result;

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct TimerOutput { pub q:bool, pub et:i64 }
fn valid_time(pt:i64,dt:i64)->Result<()> {
    if pt<0||dt<0 {Err("negative timer preset or elapsed time".into())}else{Ok(())}
}
fn advance(et:i64,pt:i64,dt:i64)->i64 {et.saturating_add(dt).min(pt)}
#[derive(Clone,Debug,Default)]
pub struct Ton { out:TimerOutput }
impl Ton {
    pub fn scan(&mut self,input:bool,pt:i64,dt:i64)->Result<TimerOutput>{
        valid_time(pt,dt)?;
        self.out=if input {let et=advance(self.out.et,pt,dt);TimerOutput{q:et>=pt,et}}
        else{TimerOutput::default()};
        Ok(self.out)
    }
    pub fn reset(&mut self){*self=Self::default();}
}
#[derive(Clone,Debug,Default)]
pub struct Tof { out:TimerOutput }
impl Tof {
    pub fn scan(&mut self,input:bool,pt:i64,dt:i64)->Result<TimerOutput>{
        valid_time(pt,dt)?;
        if input {self.out=TimerOutput{q:true,et:0};}
        else if self.out.q {let et=advance(self.out.et,pt,dt);self.out=TimerOutput{q:et<pt,et};}
        Ok(self.out)
    }
    pub fn reset(&mut self){*self=Self::default();}
}
/// Pulse timer: rising edge starts a non-retriggerable pulse. Elapsed time
/// starts on subsequent calls, even if IN falls. A completed pulse retains ET
/// while IN stays high; IN low clears ET. Preset is captured at trigger.
#[derive(Clone,Debug,Default)]
pub struct Tp {out:TimerOutput,previous:bool,preset:i64}
impl Tp {
    pub fn scan(&mut self,input:bool,pt:i64,dt:i64)->Result<TimerOutput>{
        valid_time(pt,dt)?;
        let rise=input&&!self.previous;self.previous=input;
        if self.out.q {
            self.out.et=advance(self.out.et,self.preset,dt);
            self.out.q=self.out.et<self.preset;
            if !self.out.q&&!input{self.out.et=0;}
        }else if rise{
            self.preset=pt;self.out=TimerOutput{q:pt>0,et:0};
        }else if !input{self.out.et=0;}
        Ok(self.out)
    }
    pub fn reset(&mut self){*self=Self::default();}
}
/// Retentive on-delay: reset dominates IN; paused ET is retained. Q follows
/// ET >= PT when not reset. This is an explicitly defined extension.
#[derive(Clone,Debug,Default)]
pub struct Tonr {out:TimerOutput}
impl Tonr {
    pub fn scan(&mut self,input:bool,reset:bool,pt:i64,dt:i64)->Result<TimerOutput>{
        valid_time(pt,dt)?;
        if reset{self.out=TimerOutput::default();}
        else{if input{self.out.et=advance(self.out.et,pt,dt);}self.out.q=self.out.et>=pt;}
        Ok(self.out)
    }
    pub fn reset(&mut self){*self=Self::default();}
}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct CounterOutput {pub q:bool,pub cv:i32}
#[derive(Clone,Debug,Default)]
pub struct Ctu {cv:i32,previous:bool}
impl Ctu {
    /// Nonretentive-to-reset MELSEC up counter: saturates at the preset.
    pub fn scan_saturating(&mut self,cu:bool,pv:i32)->Result<CounterOutput>{
        if pv<=0{return Err("counter preset must be positive".into());}
        if cu&&!self.previous&&self.cv<pv{self.cv+=1;}self.previous=cu;
        Ok(CounterOutput{q:self.cv>=pv,cv:self.cv})
    }
    pub fn scan(&mut self,cu:bool,r:bool,pv:i32)->Result<CounterOutput>{
        if r{self.cv=0;self.previous=false;}
        else{
            if cu&&!self.previous{self.cv=self.cv.checked_add(1).ok_or("CTU overflow")?;}
            self.previous=cu;
        }
        Ok(CounterOutput{q:self.cv>=pv,cv:self.cv})
    }
    pub fn reset(&mut self){*self=Self::default();}
}
#[derive(Clone,Debug,Default)]
pub struct Ctd {cv:i32,previous:bool}
impl Ctd {
    pub fn scan(&mut self,cd:bool,ld:bool,pv:i32)->CounterOutput{
        if ld{self.cv=pv;self.previous=false;}
        else{if cd&&!self.previous&&self.cv>0{self.cv-=1;}self.previous=cd;}
        CounterOutput{q:self.cv<=0,cv:self.cv}
    }
    pub fn reset(&mut self){*self=Self::default();}
}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct UpDownOutput {pub qu:bool,pub qd:bool,pub cv:i32}
/// Reset dominates load; simultaneous rising edges cancel. Unlike legacy CTU,
/// CTUD saturates at DINT bounds. Edges during reset/load are consumed.
#[derive(Clone,Debug,Default)]
pub struct Ctud {cv:i32,up:bool,down:bool}
impl Ctud {
    pub fn scan(&mut self,cu:bool,cd:bool,r:bool,ld:bool,pv:i32)->UpDownOutput{
        let u=cu&&!self.up;let d=cd&&!self.down;
        if r{self.cv=0;}else if ld{self.cv=pv;}
        else if u&&!d{self.cv=self.cv.saturating_add(1);}
        else if d&&!u{self.cv=self.cv.saturating_sub(1);}
        self.up=cu;self.down=cd;
        UpDownOutput{qu:self.cv>=pv,qd:self.cv<=0,cv:self.cv}
    }
    pub fn reset(&mut self){*self=Self::default();}
}
#[derive(Clone,Debug,Default)]
pub struct RisingEdge {previous:bool}
impl RisingEdge {
    pub fn scan(&mut self,input:bool)->bool{let q=input&&!self.previous;self.previous=input;q}
    pub fn reset(&mut self){*self=Self::default();}
}
#[derive(Clone,Debug,Default)]
pub struct FallingEdge {previous:bool}
impl FallingEdge {
    pub fn scan(&mut self,input:bool)->bool{let q=!input&&self.previous;self.previous=input;q}
    pub fn reset(&mut self){*self=Self::default();}
}
#[derive(Clone,Debug,Default)]
pub struct Sr {q:bool}
impl Sr {
    pub fn scan(&mut self,set:bool,reset:bool)->bool{self.q=set||(self.q&&!reset);self.q}
    pub fn reset(&mut self){*self=Self::default();}
}
#[derive(Clone,Debug,Default)]
pub struct Rs {q:bool}
impl Rs {
    pub fn scan(&mut self,set:bool,reset:bool)->bool{self.q=!reset&&(set||self.q);self.q}
    pub fn reset(&mut self){*self=Self::default();}
}
