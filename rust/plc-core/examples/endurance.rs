//! Fixed-workload allocator-accounted endurance runner. No physical I/O.
use softplc_core::{memory::{Memory,Area,Value},operations::Arithmetic,vm::{Op,Vm},scheduler::{Scheduler,Task,Config,Kind},runtime::{Runtime,VirtualIo}};
use std::{alloc::{GlobalAlloc,Layout,System},sync::atomic::{AtomicUsize,Ordering::Relaxed},time::{Duration,Instant}};
struct Tracked;
static LIVE:AtomicUsize=AtomicUsize::new(0);
static PEAK:AtomicUsize=AtomicUsize::new(0);
// SAFETY: forward the exact allocation layout to System; only successful
// allocations are counted. Default realloc/alloc_zeroed use these methods.
unsafe impl GlobalAlloc for Tracked{
 unsafe fn alloc(&self,l:Layout)->*mut u8{let p=unsafe{System.alloc(l)};if !p.is_null(){let n=LIVE.fetch_add(l.size(),Relaxed)+l.size();PEAK.fetch_max(n,Relaxed);}p}
 unsafe fn dealloc(&self,p:*mut u8,l:Layout){LIVE.fetch_sub(l.size(),Relaxed);unsafe{System.dealloc(p,l)};}
}
#[global_allocator]static ALLOC:Tracked=Tracked;
fn ms(n:u64)->Duration{Duration::from_millis(n)}
fn main()->Result<(),String>{
 let mut seconds=60u64;let mut scans=0u64;let mut period=10u64;let mut tags=10000usize;let mut updates=256usize;let mut growth=0usize;let mut max_jitter=None;
 let mut a=std::env::args().skip(1);while let Some(k)=a.next(){let v=a.next().ok_or("missing argument value")?;let n=v.parse::<u64>().map_err(|_|"invalid argument")?;match k.as_str(){
 "--seconds"=>seconds=n,"--scans"=>scans=n,"--period-ms"=>period=n,"--tags"=>tags=usize::try_from(n).map_err(|_|"tag count")?,"--updates"=>updates=usize::try_from(n).map_err(|_|"update count")?,"--allow-growth-bytes"=>growth=usize::try_from(n).map_err(|_|"growth limit")?,"--max-jitter-us"=>max_jitter=Some(Duration::from_micros(n)),_=>return Err(format!("unknown argument {k}"))}}
 if !(1..=259200).contains(&seconds)||scans>10000000||!(1..=50).contains(&period)||tags==0||tags>100000||updates==0||updates>tags||updates>30000{return Err("invalid endurance configuration".into());}
 let mut m=Memory::default();let mut code=Vec::new();
 for i in 0..tags{let id=m.declare(&format!("D{i}"),Area::Marker,None,Value::DInt(0))?;if i<updates{code.extend([Op::Load{dst:0,tag:id},Op::Arithmetic{dst:0,a:0,b:1,op:Arithmetic::Add},Op::Store{tag:id,src:0}]);}}
 code.push(Op::Halt);let budget=code.len();let vm=Vm::new(code,vec![Value::DInt(0),Value::DInt(1)],&m,budget)?;
 let dt=ms(period);let s=Scheduler::new(vec![Task::compiled(Config{ob:1,kind:Kind::Main,period:dt,priority:1,watchdog:ms(1000)},vm)])?;
 let mut r=Runtime::new(m,s,VirtualIo,dt,ms(1000))?;
 // Warm up real VM and scheduler using single-step scans, then reset.
 for _ in 0..1000{r.step()?;}r.reset()?;
 // Initialize stdout before the allocation baseline.
 println!("mode,scans,wall_ms,live_bytes,peak_bytes,scan_min_ns,scan_mean_ns,scan_max_ns,jitter_max_ns,overruns,missed");
 r.start()?;let base=LIVE.load(Relaxed);PEAK.store(base,Relaxed);let start=Instant::now();let mut count=0u64;let mut last_report=Instant::now();
 // Accelerated mode uses actual VM step while STOP, not wall-clock pacing.
 // Keep this separate from the paced test so jitter is never misrepresented.
 if scans>0{r.stop()?;}
 loop{
  if scans>0{if count>=scans{break;}r.step()?;}else{if start.elapsed()>=Duration::from_secs(seconds){break;}r.tick()?;}
  count+=1;
  if count%1024==0||last_report.elapsed()>=Duration::from_secs(1){
   let current=LIVE.load(Relaxed);if current>base.saturating_add(growth){return Err(format!("live allocation growth: baseline={base}, current={current}"));}
   last_report=Instant::now();
  }
 }
 r.stop()?;let d=r.diagnostics();let live=LIVE.load(Relaxed);
 if count==0||d.cycles!=count||live>base.saturating_add(growth){return Err("endurance accounting or live allocation growth".into());}
 for id in 0..updates{if r.memory().read(id)?!=&Value::DInt(count as i32){return Err("endurance VM update count mismatch".into());}}
 if updates<tags&&r.memory().read(updates)?!=&Value::DInt(0){return Err("unmodified tag corrupted".into());}
 if scans==0&&d.wake_samples!=count{return Err("missing paced timing samples".into());}
 if scans>0&&d.wake_samples!=0{return Err("accelerated mode has unexpected jitter samples".into());}
 if let Some(limit)=max_jitter{if scans>0{return Err("jitter target requires paced mode".into());}if d.max_jitter>limit{return Err("maximum wake jitter target exceeded".into());}}
 println!("{},{count},{},{live},{},{},{},{},{},{},{}",if scans>0{"accelerated"}else{"paced"},start.elapsed().as_millis(),PEAK.load(Relaxed),d.min.unwrap_or_default().as_nanos(),d.average.as_nanos(),d.max.as_nanos(),d.max_jitter.as_nanos(),d.overruns,d.missed_releases);
 Ok(())
}
