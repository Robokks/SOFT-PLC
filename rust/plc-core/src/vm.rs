//! Bounded, typed register IR shared by future language frontends.
use crate::{memory::{Memory,Result,TagId,Value},operations::{self,Arithmetic,Compare,BitOp},runtime::Program};
use std::time::Duration;
use crate::stl::{AwlOp,AwlState};
use crate::instructions::{Ton,Tof,Tp,Tonr,Ctu,Ctd,Ctud,RisingEdge,FallingEdge,Sr,Rs};
#[derive(Clone,Copy,Debug)]
pub enum StatefulKind { Tonr,Ctu,Ctd,Ctud,Rising,Falling,Sr,Rs }
#[derive(Clone,Debug)]
enum Stateful { Tonr(Tonr),Ctu(Ctu),Ctd(Ctd),Ctud(Ctud),Rising(RisingEdge),Falling(FallingEdge),Sr(Sr),Rs(Rs) }
impl Stateful {
 fn new(k:StatefulKind)->Self {match k {StatefulKind::Tonr=>Self::Tonr(Tonr::default()),StatefulKind::Ctu=>Self::Ctu(Ctu::default()),StatefulKind::Ctd=>Self::Ctd(Ctd::default()),StatefulKind::Ctud=>Self::Ctud(Ctud::default()),StatefulKind::Rising=>Self::Rising(RisingEdge::default()),StatefulKind::Falling=>Self::Falling(FallingEdge::default()),StatefulKind::Sr=>Self::Sr(Sr::default()),StatefulKind::Rs=>Self::Rs(Rs::default())}}
}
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
    Convert{dst:usize,src:usize,to:operations::Type,rounding:operations::Rounding},
    Bits{dst:usize,a:usize,b:usize,op:BitOp}, Not{dst:usize,src:usize},
    Timer{instance:usize,input:usize,preset:usize,q:usize,et:usize},
    Retentive{instance:usize,input:usize,reset:usize,preset:usize,q:usize,et:usize},
    Counter{instance:usize,input:usize,control:usize,preset:usize,q:usize,cv:usize},
    UpDown{instance:usize,up:usize,down:usize,reset:usize,load:usize,preset:usize,qu:usize,qd:usize,cv:usize},
    Edge{instance:usize,input:usize,q:usize}, Latch{instance:usize,set:usize,reset:usize,q:usize},
    ResetInstance{timer:bool,instance:usize,cond:usize},
    MelsecCounter{instance:usize,input:usize,preset:usize,q:usize,cv:usize},
    Awl(AwlOp),
    Jump{target:usize}, JumpFalse{cond:usize,target:usize}, Halt,
}
pub struct Vm {awl:AwlState,code:Vec<Op>,initial:Vec<Value>,regs:Vec<Value>,budget:usize,timers:Vec<Timer>,timer_called:Vec<bool>,timer_kinds:Vec<TimerKind>,states:Vec<Stateful>,state_kinds:Vec<StatefulKind>,state_called:Vec<bool>}
fn scalar(v:&Value)->bool{match v{Value::String(_)=>false,Value::Real(x)=>x.is_finite(),Value::LReal(x)=>x.is_finite(),_=>true}}
fn same(a:&Value,b:&Value)->bool{std::mem::discriminant(a)==std::mem::discriminant(b)}
impl Vm {
    pub fn new(code:Vec<Op>,initial:Vec<Value>,memory:&Memory,budget:usize)->Result<Self>{
        Self::with_timers(code,initial,memory,budget,Vec::new())
    }
    pub fn with_timers(code:Vec<Op>,initial:Vec<Value>,memory:&Memory,budget:usize,timer_kinds:Vec<TimerKind>)->Result<Self>{
        Self::with_stateful(code,initial,memory,budget,timer_kinds,Vec::new())
    }
    pub fn with_stateful(code:Vec<Op>,initial:Vec<Value>,memory:&Memory,budget:usize,timer_kinds:Vec<TimerKind>,state_kinds:Vec<StatefulKind>)->Result<Self>{
        if state_kinds.len()>100_000{return Err("too many stateful instances".into());}
        if timer_kinds.len()>100_000{return Err("too many timer instances".into());}
        if code.is_empty()||code.len()>100_000||initial.len()>100_000||budget==0||budget>1_000_000||initial.iter().any(|v|!scalar(v)){
            return Err("invalid VM resource limits or register type".into());
        }
        let vm=Self{awl:AwlState::default(),code,regs:initial.clone(),initial,budget,timers:timer_kinds.iter().copied().map(Timer::new).collect(),timer_called:vec![false;timer_kinds.len()],timer_kinds,states:state_kinds.iter().copied().map(Stateful::new).collect(),state_called:vec![false;state_kinds.len()],state_kinds};
        for op in &vm.code{vm.validate(*op,memory)?;}
        Ok(vm)
    }
    fn reg(&self,i:usize)->Result<&Value>{self.initial.get(i).ok_or_else(||"invalid register".into())}
    fn types(&self,dst:usize,src:&Value)->Result<()>{
        if !scalar(src)||!same(self.reg(dst)?,src){return Err("VM type mismatch".into());}Ok(())
    }
    fn target(&self,i:usize)->Result<()>{if i>=self.code.len(){Err("invalid jump target".into())}else{Ok(())}}
    fn bools(&self,ids:&[usize])->Result<()> {for &i in ids {self.types(i,&Value::Bool(false))?;}Ok(())}
    fn kind(&self,i:usize)->Result<StatefulKind>{self.state_kinds.get(i).copied().ok_or_else(||"invalid stateful instance".into())}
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
            Op::Convert{dst,src,to,rounding}=>self.types(dst,&operations::convert(&self.reg(src)?.zero(),to,rounding)?),
            Op::Compare{dst,a,b,..}=>{if !same(self.reg(a)?,self.reg(b)?){return Err("comparison type mismatch".into());}self.types(dst,&Value::Bool(false))},
            Op::Bits{dst,a,b,op}=>self.types(dst,&operations::bitwise(op,self.reg(a)?,self.reg(b)?)?),
            Op::Not{dst,src}=>self.types(dst,&operations::bit_not(self.reg(src)?)?),
            Op::Timer{instance,input,preset,q,et}=>{
                if instance>=self.timers.len(){return Err("invalid timer instance".into());}
                self.types(input,&Value::Bool(false))?;self.types(preset,&Value::Time(0))?;
                self.types(q,&Value::Bool(false))?;self.types(et,&Value::Time(0))
            },
            Op::Retentive{instance,input,reset,preset,q,et}=>{
                if !matches!(self.kind(instance)?,StatefulKind::Tonr){return Err("TONR instance mismatch".into());}
                self.bools(&[input,reset,q])?;self.types(preset,&Value::Time(0))?;self.types(et,&Value::Time(0))
            },
            Op::Counter{instance,input,control,preset,q,cv}=>{
                if !matches!(self.kind(instance)?,StatefulKind::Ctu|StatefulKind::Ctd){return Err("counter instance mismatch".into());}
                self.bools(&[input,control,q])?;self.types(preset,&Value::DInt(0))?;self.types(cv,&Value::DInt(0))
            },
            Op::UpDown{instance,up,down,reset,load,preset,qu,qd,cv}=>{
                if !matches!(self.kind(instance)?,StatefulKind::Ctud)||qu==qd{return Err("CTUD instance or output mismatch".into());}
                self.bools(&[up,down,reset,load,qu,qd])?;self.types(preset,&Value::DInt(0))?;self.types(cv,&Value::DInt(0))
            },
            Op::Edge{instance,input,q}=>{
                if !matches!(self.kind(instance)?,StatefulKind::Rising|StatefulKind::Falling){return Err("edge instance mismatch".into());}self.bools(&[input,q])
            },
            Op::Latch{instance,set,reset,q}=>{
                if !matches!(self.kind(instance)?,StatefulKind::Sr|StatefulKind::Rs){return Err("latch instance mismatch".into());}self.bools(&[set,reset,q])
            },
            Op::ResetInstance{timer,instance,cond}=>{
                if timer{if instance>=self.timers.len(){return Err("invalid timer reset".into());}}
                else if !matches!(self.kind(instance)?,StatefulKind::Ctu){return Err("invalid counter reset".into());}
                self.bools(&[cond])
            },
            Op::MelsecCounter{instance,input,preset,q,cv}=>{
                if !matches!(self.kind(instance)?,StatefulKind::Ctu){return Err("MELSEC counter instance mismatch".into());}
                self.bools(&[input,q])?;self.types(preset,&Value::DInt(0))?;self.types(cv,&Value::DInt(0))
            },
            Op::Awl(op)=>op.validate(m,&self.initial,self.code.len()),
            Op::Jump{target}=>self.target(target),
            Op::JumpFalse{cond,target}=>{self.types(cond,&Value::Bool(false))?;self.target(target)},
            Op::Halt=>Ok(()),
        }
    }
    fn boolean(&self,i:usize)->Result<bool>{if let Value::Bool(v)=self.regs[i]{Ok(v)}else{Err("BOOL expected".into())}}
    fn time(&self,i:usize)->Result<i64>{if let Value::Time(v)=self.regs[i]{Ok(v)}else{Err("TIME expected".into())}}
    fn dint(&self,i:usize)->Result<i32>{if let Value::DInt(v)=self.regs[i]{Ok(v)}else{Err("DINT expected".into())}}
    fn take_state(&mut self,i:usize)->Result<&mut Stateful>{
        if self.state_called[i]{return Err("stateful instance called twice in scan".into());}
        self.state_called[i]=true;Ok(&mut self.states[i])
    }
    pub fn scan(&mut self,m:&mut Memory)->Result<()>{
        self.scan_elapsed(m,Duration::ZERO)
    }
    pub fn scan_elapsed(&mut self,m:&mut Memory,elapsed:Duration)->Result<()>{
        self.scan_checkpoint(m,elapsed,|_|Ok(()))
    }
    /// Cooperative checkpoint before each instruction; no OS-level preemption.
    pub fn scan_checkpoint(&mut self,m:&mut Memory,elapsed:Duration,mut checkpoint:impl FnMut(&mut Memory)->Result<()>)->Result<()>{
        self.awl=AwlState::default();
        self.regs.clone_from_slice(&self.initial);
        self.timer_called.fill(false);
        self.state_called.fill(false);
        let dt=i64::try_from(elapsed.as_millis()).map_err(|_|"elapsed time overflow")?;
        let mut pc=0;
        for _ in 0..self.budget{
            checkpoint(m)?;
            let op=*self.code.get(pc).ok_or("VM fell off program without HALT")?;
            pc+=1;
            match op{
                Op::Load{dst,tag}=>{let v=m.read(tag)?;self.types(dst,v)?;self.regs[dst]=v.clone();},
                Op::Store{tag,src}=>{if !m.program_writable(tag)?{return Err("read-only program tag".into());}m.write(tag,self.regs[src].clone())?;},
                Op::Copy{dst,src}=>self.regs[dst]=self.regs[src].clone(),
                Op::Arithmetic{dst,a,b,op}=>self.regs[dst]=operations::arithmetic(op,&self.regs[a],&self.regs[b])?,
                Op::Convert{dst,src,to,rounding}=>self.regs[dst]=operations::convert(&self.regs[src],to,rounding)?,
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
                Op::Retentive{instance,input,reset,preset,q,et}=>{
                    let (i,r,p)=(self.boolean(input)?,self.boolean(reset)?,self.time(preset)?);
                    let Stateful::Tonr(t)=self.take_state(instance)? else{return Err("TONR mismatch".into());};
                    let out=t.scan(i,r,p,dt)?;self.regs[q]=Value::Bool(out.q);self.regs[et]=Value::Time(out.et);
                },
                Op::Counter{instance,input,control,preset,q,cv}=>{
                    let (i,c,p)=(self.boolean(input)?,self.boolean(control)?,self.dint(preset)?);
                    let out=match self.take_state(instance)?{Stateful::Ctu(t)=>t.scan(i,c,p)?,Stateful::Ctd(t)=>t.scan(i,c,p),_=>return Err("counter mismatch".into())};
                    self.regs[q]=Value::Bool(out.q);self.regs[cv]=Value::DInt(out.cv);
                },
                Op::UpDown{instance,up,down,reset,load,preset,qu,qd,cv}=>{
                    let (u,d,r,l,p)=(self.boolean(up)?,self.boolean(down)?,self.boolean(reset)?,self.boolean(load)?,self.dint(preset)?);
                    let Stateful::Ctud(t)=self.take_state(instance)? else{return Err("CTUD mismatch".into());};
                    let out=t.scan(u,d,r,l,p);self.regs[qu]=Value::Bool(out.qu);self.regs[qd]=Value::Bool(out.qd);self.regs[cv]=Value::DInt(out.cv);
                },
                Op::Edge{instance,input,q}=>{
                    let i=self.boolean(input)?;
                    let out=match self.take_state(instance)?{Stateful::Rising(t)=>t.scan(i),Stateful::Falling(t)=>t.scan(i),_=>return Err("edge mismatch".into())};
                    self.regs[q]=Value::Bool(out);
                },
                Op::Latch{instance,set,reset,q}=>{
                    let (s,r)=(self.boolean(set)?,self.boolean(reset)?);
                    let out=match self.take_state(instance)?{Stateful::Sr(t)=>t.scan(s,r),Stateful::Rs(t)=>t.scan(s,r),_=>return Err("latch mismatch".into())};
                    self.regs[q]=Value::Bool(out);
                },
                Op::ResetInstance{timer,instance,cond}=>{
                    if self.boolean(cond)?{if timer{self.timers[instance]=Timer::new(self.timer_kinds[instance]);}
                    else{self.states[instance]=Stateful::new(self.state_kinds[instance]);}}
                },
                Op::MelsecCounter{instance,input,preset,q,cv}=>{
                    let (i,p)=(self.boolean(input)?,self.dint(preset)?);
                    let Stateful::Ctu(c)=self.take_state(instance)? else{return Err("MELSEC counter mismatch".into());};
                    let out=c.scan_saturating(i,p)?;self.regs[q]=Value::Bool(out.q);self.regs[cv]=Value::DInt(out.cv);
                },
                Op::Awl(op)=>{if let Some(target)=self.awl.execute(op,m,&mut self.regs)?{pc=target;}},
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
    fn reset(&mut self)->Result<()>{self.awl=AwlState::default();self.regs.clone_from_slice(&self.initial);for (timer,kind) in self.timers.iter_mut().zip(&self.timer_kinds){*timer=Timer::new(*kind);}self.timer_called.fill(false);for (state,kind) in self.states.iter_mut().zip(&self.state_kinds){*state=Stateful::new(*kind);}self.state_called.fill(false);Ok(())}
}
