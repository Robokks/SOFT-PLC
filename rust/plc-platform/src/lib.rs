//! Thread scheduling adapter. OS FFI is isolated here; the PLC core remains
//! forbid(unsafe_code). Guards are thread-affine and restore on the same thread.
use std::{marker::PhantomData,rc::Rc};
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct Config{pub core:Option<usize>,pub realtime:bool,pub fifo_priority:i32}
impl Config{
 pub fn validate(self)->Result<(),String>{
  if self.realtime&&(self.core.is_none()||!(1..=99).contains(&self.fifo_priority)){return Err("real-time requires a pinned core and priority 1..99".into());}
  Ok(())
 }
}
pub struct Guard{saved:Option<os::Saved>,_local:PhantomData<Rc<()>>}
impl Guard{
 /// Applies to the calling scan thread only, except Windows process priority
 /// class (explicit process-wide opt-in). No silent fallback on OS refusal.
 pub fn apply(c:Config)->Result<Self,String>{c.validate()?;let saved=if c.core.is_none()&&!c.realtime{None}else{Some(os::apply(c)?)};Ok(Self{saved,_local:PhantomData})}
 pub fn restore(mut self)->Result<(),String>{if let Some(s)=self.saved.take(){os::restore(s)}else{Ok(())}}
}
impl Drop for Guard{fn drop(&mut self){if let Some(s)=self.saved.take(){let _=os::restore(s);}}}
pub fn available_cores()->Result<Vec<usize>,String>{os::cores()}
/// Query the current thread mask (not the process mask).
pub fn current_affinity()->Result<Vec<usize>,String>{os::current_affinity()}
#[cfg(target_os="linux")]
mod os{
 use super::Config;
 use std::{io,mem};
 pub struct Saved{mask:libc::cpu_set_t,changed_mask:bool,policy:i32,param:libc::sched_param,changed_policy:bool}
 fn err(op:&str)->String{format!("{op}: {}",io::Error::last_os_error())}
 fn mask()->Result<libc::cpu_set_t,String>{
  // SAFETY: cpu_set_t is POD, size matches the libc ABI; pid 0 means this thread.
  unsafe{let mut m:libc::cpu_set_t=mem::zeroed();if libc::sched_getaffinity(0,mem::size_of_val(&m),&mut m)!=0{return Err(err("sched_getaffinity"));}Ok(m)}
 }
 pub fn cores()->Result<Vec<usize>,String>{let m=mask()?;Ok((0..libc::CPU_SETSIZE as usize).filter(|&i|unsafe{libc::CPU_ISSET(i,&m)}).collect())}
 pub fn current_affinity()->Result<Vec<usize>,String>{cores()}
 pub fn apply(c:Config)->Result<Saved,String>{
  let old=mask()?;
  // SAFETY: all pointers reference initialized stack objects of the specified
  // ABI size. Core index is checked before CPU_SET; scheduling pid is 0.
  unsafe{
   let policy=libc::sched_getscheduler(0);if policy<0{return Err(err("sched_getscheduler"));}
   let mut param:libc::sched_param=mem::zeroed();if libc::sched_getparam(0,&mut param)!=0{return Err(err("sched_getparam"));}
   let mut s=Saved{mask:old,changed_mask:false,policy,param,changed_policy:false};
   if let Some(i)=c.core{
    if i>=libc::CPU_SETSIZE as usize||!libc::CPU_ISSET(i,&s.mask){return Err("core outside current allowed affinity mask".into());}
    let mut target:libc::cpu_set_t=mem::zeroed();libc::CPU_ZERO(&mut target);libc::CPU_SET(i,&mut target);
    if libc::sched_setaffinity(0,mem::size_of_val(&target),&target)!=0{return Err(err("sched_setaffinity"));}s.changed_mask=true;
    match current_affinity(){Ok(v) if v==vec![i]=>{},other=>{let e=format!("affinity verification failed: {other:?}");return Err(match restore(s){Ok(())=>e,Err(r)=>format!("{e}; rollback: {r}")});}}
   }
   if c.realtime{
    let p=libc::sched_param{sched_priority:c.fifo_priority};
    if libc::sched_setscheduler(0,libc::SCHED_FIFO,&p)!=0{let e=err("SCHED_FIFO");return Err(match restore(s){Ok(())=>e,Err(r)=>format!("{e}; rollback: {r}")});}
    s.changed_policy=true;
   }
   Ok(s)
  }
 }
 pub fn restore(s:Saved)->Result<(),String>{
  let mut errors=Vec::new();
  // SAFETY: saved values were read on the same thread before changes.
  unsafe{
   if s.changed_policy&&libc::sched_setscheduler(0,s.policy,&s.param)!=0{errors.push(err("restore scheduler"));}
   if s.changed_mask&&libc::sched_setaffinity(0,mem::size_of_val(&s.mask),&s.mask)!=0{errors.push(err("restore affinity"));}
  }
  if errors.is_empty(){Ok(())}else{Err(errors.join("; "))}
 }
}
#[cfg(windows)]
mod os{
 use super::Config;
 use std::{ffi::c_void,io,sync::atomic::{AtomicBool,Ordering}};
 type Handle=*mut c_void;
 #[repr(C)]struct GroupAffinity{mask:usize,group:u16,reserved:[u16;3]}
 const REALTIME_PRIORITY_CLASS:u32=0x100;
 const THREAD_PRIORITY_HIGHEST:i32=2;
 static RT_OWNER:AtomicBool=AtomicBool::new(false);
 #[link(name="kernel32")]
 extern "system"{
  fn GetCurrentProcess()->Handle;
  fn GetCurrentThread()->Handle;
  fn GetProcessAffinityMask(process:Handle,process_mask:*mut usize,system_mask:*mut usize)->i32;
  fn SetThreadAffinityMask(thread:Handle,mask:usize)->usize;
  fn GetPriorityClass(process:Handle)->u32;
  fn SetPriorityClass(process:Handle,class:u32)->i32;
  fn GetThreadPriority(thread:Handle)->i32;
  fn SetThreadPriority(thread:Handle,priority:i32)->i32;
  fn GetActiveProcessorGroupCount()->u16;
  fn GetThreadGroupAffinity(thread:Handle,affinity:*mut GroupAffinity)->i32;
 }
 pub struct Saved{mask:Option<usize>,class:Option<u32>,priority:Option<i32>,owns_rt:bool}
 fn err(op:&str)->String{format!("{op}: {}",io::Error::last_os_error())}
 fn mask()->Result<usize,String>{
  // SAFETY: pseudo-handle is valid, outputs are stack DWORD_PTRs. Explicitly
  // reject multi-group systems instead of confusing CPU group indices.
  unsafe{if GetActiveProcessorGroupCount()!=1{return Err("Windows processor groups >1 not supported by this affinity adapter".into());}
   let(mut p,mut s)=(0usize,0usize);if GetProcessAffinityMask(GetCurrentProcess(),&mut p,&mut s)==0{return Err(err("GetProcessAffinityMask"));}if p==0{return Err("empty process affinity mask".into());}Ok(p)}
 }
 pub fn cores()->Result<Vec<usize>,String>{let m=mask()?;Ok((0..usize::BITS as usize).filter(|&i|m&(1usize<<i)!=0).collect())}
 pub fn current_affinity()->Result<Vec<usize>,String>{
  let _=mask()?;
  // SAFETY: repr(C) mirrors GROUP_AFFINITY, output storage is initialized.
  unsafe{let mut a=GroupAffinity{mask:0,group:0,reserved:[0;3]};if GetThreadGroupAffinity(GetCurrentThread(),&mut a)==0{return Err(err("GetThreadGroupAffinity"));}if a.group!=0||a.mask==0{return Err("unsupported thread affinity group".into());}Ok((0..usize::BITS as usize).filter(|&i|a.mask&(1usize<<i)!=0).collect())}
 }
 pub fn apply(c:Config)->Result<Saved,String>{
  let allowed=mask()?;
  if let Some(i)=c.core{if i>=usize::BITS as usize||allowed&(1usize<<i)==0{return Err("core outside process affinity mask".into());}}
  let mut s=Saved{mask:None,class:None,priority:None,owns_rt:false};
  if c.realtime{if RT_OWNER.compare_exchange(false,true,Ordering::AcqRel,Ordering::Acquire).is_err(){return Err("real-time process priority already owned".into());}s.owns_rt=true;}
  // SAFETY: only current-process/thread pseudo-handles, bounded bit shifts.
  let result=(||->Result<(),String>{unsafe{
   if let Some(i)=c.core{let prev=SetThreadAffinityMask(GetCurrentThread(),1usize<<i);if prev==0{return Err(err("SetThreadAffinityMask"));}s.mask=Some(prev);if current_affinity()?!=vec![i]{return Err("thread affinity verification failed".into());}}
   if c.realtime{
    let class=GetPriorityClass(GetCurrentProcess());if class==0{return Err(err("GetPriorityClass"));}
    let p=GetThreadPriority(GetCurrentThread());if p==i32::MAX{return Err(err("GetThreadPriority"));}
    if SetPriorityClass(GetCurrentProcess(),REALTIME_PRIORITY_CLASS)==0{return Err(err("REALTIME_PRIORITY_CLASS"));}s.class=Some(class);
    if SetThreadPriority(GetCurrentThread(),THREAD_PRIORITY_HIGHEST)==0{return Err(err("SetThreadPriority"));}s.priority=Some(p);
    if GetPriorityClass(GetCurrentProcess())!=REALTIME_PRIORITY_CLASS{return Err("OS did not grant realtime process class".into());}
   }Ok(())
  }})();
  match result{Ok(())=>Ok(s),Err(e)=>Err(match restore(s){Ok(())=>e,Err(r)=>format!("{e}; rollback: {r}")})}
 }
 pub fn restore(s:Saved)->Result<(),String>{
  let mut errors=Vec::new();
  // SAFETY: same calling thread; saved values from successful OS operations.
  unsafe{
   if let Some(c)=s.class{if SetPriorityClass(GetCurrentProcess(),c)==0{errors.push(err("restore process class"));}}
   if let Some(p)=s.priority{if SetThreadPriority(GetCurrentThread(),p)==0{errors.push(err("restore thread priority"));}}
   if let Some(m)=s.mask{if SetThreadAffinityMask(GetCurrentThread(),m)==0{errors.push(err("restore affinity"));}}
  }
  if s.owns_rt{RT_OWNER.store(false,Ordering::Release);}
  if errors.is_empty(){Ok(())}else{Err(errors.join("; "))}
 }
}
#[cfg(not(any(windows,target_os="linux")))]
mod os{
 use super::Config;
 pub struct Saved;
 pub fn apply(_:Config)->Result<Saved,String>{Err("OS scheduling not supported".into())}
 pub fn restore(_:Saved)->Result<(),String>{Ok(())}
 pub fn cores()->Result<Vec<usize>,String>{Err("OS affinity not supported".into())}
 pub fn current_affinity()->Result<Vec<usize>,String>{cores()}
}
