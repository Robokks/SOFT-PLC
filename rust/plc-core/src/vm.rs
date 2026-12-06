//! Bounded, typed register IR shared by future language frontends.
use crate::{memory::{Memory,Result,TagId,Value},operations::{self,Arithmetic,Compare,BitOp},runtime::Program};
use std::time::Duration;
use crate::instructions::{Ton,Tof,Tp};
#[derive(Clone,Copy,Debug)]
pub enum TimerKind { Ton,Tof,Tp }
#[derive(Clone,Debug)]
enum Timer { Ton(Ton),Tof(Tof),Tp(Tp) }
impl Timer {
    fn new(kind:TimerKind)->Self{match kind{TimerKind::Ton=>Self::Ton(Ton::default()),TimerKind::Tof=>Self::Tof(Tof::default()),TimerKind::Tp=>Self::Tp(Tp::default())}}
    fn scan(&mut self,input:bool,pt:i64,dt:i64)->Result<crate::instructions::TimerOutput>{match self{Self::Ton(t)=>t.scan(input,pt,dt),Self::Tof(t)=>t.scan(input,pt,dt),Self::Tp(t)=>t.scan(input,pt,dt)}}
}
#[derive(Clone,Copy,Debug)]
pub enum Op {
    Load{dst:usize,tag:TagId}, Store{tag:TagId,src:usize},
    Copy{dst:usize,src:usize}, Arithmetic{dst:usize,a:usize,b:usize,op:Arithmetic},
    Compare{dst:usize,a:usize,b:usize,op:Compare},
    Bits{dst:usize,a:usize,b:usize,op:BitOp}, Not{dst:usize,src:usize},
    Timer{instance:usize,input:usize,preset:usize,q:usize,et:usize},
    Jump{target:usize}, JumpFalse{cond:usize,target:usize}, Halt,
}
pub struct Vm {code:Vec<Op>,initial:Vec<Value>,regs:Vec<Value>,budget:usize,timers:Vec<Timer>,timer_called:Vec<bool>,timer_kinds:Vec<TimerKind>}
fn scalar(v:&Value)->bool{match v{Value::String(_)=>false,Value::Real(x)=>x.is_finite(),Value::LReal(x)=>x.is_finite(),_=>true}}
fn same(a:&Value,b:&Value)->bool{std::mem::discriminant(a)==std::mem::discriminant(b)}
impl Vm {
    pub fn new(code:Vec<Op>,initial:Vec<Value>,memory:&Memory,budget:usize)->Result<Self>{
        Self::with_timers(code,initial,memory,budget,Vec::new())
    }
    pub fn with_timers(code:Vec<Op>,initial:Vec<Value>,memory:&Memory,budget:usize,timer_kinds:Vec<TimerKind>)->Result<Self>{
        if timer_kinds.len()>100_000{return Err("too many timer instances".into());}
        if code.is_empty()||code.len()>100_000||initial.len()>100_000||budget==0||budget>1_000_000||initial.iter().any(|v|!scalar(v)){
            return Err("invalid VM resource limits or register type".into());
        }
        let vm=Self{code,regs:initial.clone(),initial,budget,timers:timer_kinds.iter().copied().map(Timer::new).collect(),timer_called:vec![false;timer_kinds.len()],timer_kinds};
        for op in &vm.code{vm.validate(*op,memory)?;}
        Ok(vm)
    }
    fn reg(&self,i:usize)->Result<&Value>{self.initial.get(i).ok_or_else(||"invalid register".into())}
    fn types(&self,dst:usize,src:&Value)->Result<()>{
        if !scalar(src)||!same(self.reg(dst)?,src){return Err("VM type mismatch".into());}Ok(())
    }
    fn target(&self,i:usize)->Result<()>{if i>=self.code.len(){Err("invalid jump target".into())}else{Ok(())}}
    fn validate(&self,op:Op,m:&Memory)->Result<()>{
        match op{
            Op::Load{dst,tag}=>self.types(dst,m.read(tag)?),
            Op::Store{tag,src}=>{if !m.program_writable(tag)?||!same(m.read(tag)?,self.reg(src)?){return Err("store type mismatch".into());}Ok(())},
            Op::Copy{dst,src}=>self.types(dst,self.reg(src)?),
            Op::Arithmetic{dst,a,b,op}=>{
                let (a,b)=(self.reg(a)?,self.reg(b)?);
                if !same(a,b)||!matches!(a,Value::Byte(_)|Value::Int(_)|Value::DInt(_)|Value::Real(_)|Value::LReal(_)|Value::Time(_))||
                    (matches!(a,Value::Time(_))&&!matches!(op,Arithmetic::Add|Arithmetic::Sub)){return Err("unsupported arithmetic types".into());}
                self.types(dst,a)
            },
            Op::Compare{dst,a,b,..}=>{if !same(self.reg(a)?,self.reg(b)?){return Err("comparison type mismatch".into());}self.types(dst,&Value::Bool(false))},
            Op::Bits{dst,a,b,op}=>self.types(dst,&operations::bitwise(op,self.reg(a)?,self.reg(b)?)?),
            Op::Not{dst,src}=>self.types(dst,&operations::bit_not(self.reg(src)?)?),
            Op::Timer{instance,input,preset,q,et}=>{
                if instance>=self.timers.len(){return Err("invalid timer instance".into());}
                self.types(input,&Value::Bool(false))?;self.types(preset,&Value::Time(0))?;
                self.types(q,&Value::Bool(false))?;self.types(et,&Value::Time(0))
            },
            Op::Jump{target}=>self.target(target),
            Op::JumpFalse{cond,target}=>{self.types(cond,&Value::Bool(false))?;self.target(target)},
            Op::Halt=>Ok(()),
        }
    }
    pub fn scan(&mut self,m:&mut Memory)->Result<()>{
        self.scan_elapsed(m,Duration::ZERO)
    }
    pub fn scan_elapsed(&mut self,m:&mut Memory,elapsed:Duration)->Result<()>{
        self.regs.clone_from_slice(&self.initial);
        self.timer_called.fill(false);
        let dt=i64::try_from(elapsed.as_millis()).map_err(|_|"elapsed time overflow")?;
        let mut pc=0;
        for _ in 0..self.budget{
            let op=*self.code.get(pc).ok_or("VM fell off program without HALT")?;
            pc+=1;
            match op{
                Op::Load{dst,tag}=>{let v=m.read(tag)?;self.types(dst,v)?;self.regs[dst]=v.clone();},
                Op::Store{tag,src}=>{if !m.program_writable(tag)?{return Err("read-only program tag".into());}m.write(tag,self.regs[src].clone())?;},
                Op::Copy{dst,src}=>self.regs[dst]=self.regs[src].clone(),
                Op::Arithmetic{dst,a,b,op}=>self.regs[dst]=operations::arithmetic(op,&self.regs[a],&self.regs[b])?,
                Op::Compare{dst,a,b,op}=>self.regs[dst]=Value::Bool(operations::compare(op,&self.regs[a],&self.regs[b])?),
                Op::Bits{dst,a,b,op}=>self.regs[dst]=operations::bitwise(op,&self.regs[a],&self.regs[b])?,
                Op::Not{dst,src}=>self.regs[dst]=operations::bit_not(&self.regs[src])?,
                Op::Timer{instance,input,preset,q,et}=>{
                    if self.timer_called[instance]{return Err("timer instance called twice in scan".into());}
                    let Value::Bool(input)=self.regs[input] else{return Err("timer input type".into());};
                    let Value::Time(pt)=self.regs[preset] else{return Err("timer preset type".into());};
                    let out=self.timers[instance].scan(input,pt,dt)?;
                    self.timer_called[instance]=true;
                    self.regs[q]=Value::Bool(out.q);self.regs[et]=Value::Time(out.et);
                },
                Op::Jump{target}=>pc=target,
                Op::JumpFalse{cond,target}=>if self.regs[cond]==Value::Bool(false){pc=target;},
                Op::Halt=>return Ok(()),
            }
        }
        Err("VM instruction budget exceeded".into())
    }
}
impl Program for Vm{
    fn execute(&mut self,m:&mut Memory,elapsed:Duration)->Result<()>{self.scan_elapsed(m,elapsed)}
    fn reset(&mut self)->Result<()>{self.regs.clone_from_slice(&self.initial);for (timer,kind) in self.timers.iter_mut().zip(&self.timer_kinds){*timer=Timer::new(*kind);}self.timer_called.fill(false);Ok(())}
}
