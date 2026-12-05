//! Explicit project control extensions; not vendor PID compatibility.
use crate::memory::Result;
#[derive(Clone,Copy,Debug)]
pub struct PidConfig {pub kp:f64,pub ki:f64,pub kd:f64,pub min:f64,pub max:f64}
#[derive(Clone,Copy,Debug,Default)]
pub struct Pid {integral:f64,previous:Option<f64>}
impl Pid {
    pub fn reset(&mut self){*self=Self::default();}
    /// Parallel PID, derivative on measurement, conditional integration.
    /// dt is seconds; invalid inputs leave state unchanged.
    pub fn scan(&mut self,c:PidConfig,setpoint:f64,measurement:f64,dt:f64)->Result<f64>{
        if ![c.kp,c.ki,c.kd,c.min,c.max,setpoint,measurement,dt].iter().all(|x|x.is_finite())
            || c.min>c.max||dt<=0.0||c.kp<0.0||c.ki<0.0||c.kd<0.0{return Err("invalid PID parameters".into());}
        let error=setpoint-measurement;
        let p=c.kp*error;
        let d=match self.previous{Some(prev) if c.kd!=0.0=>-c.kd*(measurement-prev)/dt,_=>0.0};
        let delta=c.ki*error*dt;
        let candidate=self.integral+delta;
        let trial=p+candidate+d;
        if ![error,p,d,delta,candidate,trial].iter().all(|x|x.is_finite()){return Err("PID overflow".into());}
        let integral=if (trial>c.max&&delta>0.0)||(trial<c.min&&delta<0.0){self.integral}else{candidate};
        let output=p+integral+d;
        if !output.is_finite(){return Err("PID output overflow".into());}
        self.integral=integral;self.previous=Some(measurement);
        Ok(output.clamp(c.min,c.max))
    }
}
#[derive(Clone,Copy,Debug)]
pub struct RateLimiter {value:f64}
impl RateLimiter {
    pub fn new(value:f64)->Result<Self>{if !value.is_finite(){return Err("invalid initial value".into());}Ok(Self{value})}
    pub fn value(&self)->f64{self.value}
    /// Rise/fall are positive units per second; dt is seconds.
    pub fn scan(&mut self,target:f64,rise:f64,fall:f64,dt:f64)->Result<f64>{
        if ![target,rise,fall,dt].iter().all(|x|x.is_finite())||rise<0.0||fall<0.0||dt<0.0{return Err("invalid ramp parameters".into());}
        let delta=target-self.value;let up=rise*dt;let down=fall*dt;
        if ![delta,up,down].iter().all(|x|x.is_finite()){return Err("ramp overflow".into());}
        let next=if delta>up{self.value+up}else if delta< -down{self.value-down}else{target};
        if !next.is_finite(){return Err("ramp overflow".into());}
        self.value=next;Ok(next)
    }
}
/// Fixed-storage copy with memmove semantics, no allocation.
pub fn move_block<T:Copy>(data:&mut [T],source:usize,dest:usize,count:usize)->Result<()>{
    let end=source.checked_add(count).ok_or("source overflow")?;
    let dest_end=dest.checked_add(count).ok_or("destination overflow")?;
    if end>data.len()||dest_end>data.len(){return Err("block range out of bounds".into());}
    data.copy_within(source..end,dest);Ok(())
}
pub fn fill_block<T:Copy>(data:&mut [T],start:usize,count:usize,value:T)->Result<()>{
    let end=start.checked_add(count).ok_or("fill overflow")?;
    let range=data.get_mut(start..end).ok_or("fill range out of bounds")?;
    range.fill(value);Ok(())
}
