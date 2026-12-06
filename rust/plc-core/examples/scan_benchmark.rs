//! Actual typed VM/OB/VirtualIo benchmark. Host scheduler latency is measured,
//! not promised. The only default assertions are correctness and invariants.
use softplc_core::{memory::{Memory,Area,Value},operations::Arithmetic,vm::{Vm,Op},runtime::{Runtime,VirtualIo},scheduler::{Scheduler,Config,Kind,Task}};
use softplc_platform::{Config as Scheduling,Guard};
use std::{time::{Duration,Instant},io::{self,Write}};
fn ms(n:u64)->Duration{Duration::from_millis(n)}
fn quantile(sorted:&[u128],percent:usize)->u128{
 let idx=(sorted.len()*percent).div_ceil(100).saturating_sub(1);sorted[idx]
}
fn run(tags:usize,period:u64,scans:usize,config:Scheduling,updates:usize,max_p99:Option<u128>)->Result<(),String>{
 if tags==0||tags>100_000||updates==0||updates>tags||updates>30_000||scans<2||scans>100_000||!(1..=60_000).contains(&period){return Err("invalid benchmark limits".into());}
 let mut m=Memory::default();let mut code=Vec::with_capacity(updates*3+1);
 for i in 0..tags{
  let id=m.declare(&format!("D{i}"),Area::Marker,None,Value::DInt(0))?;
  if i<updates{code.extend([Op::Load{dst:0,tag:id},Op::Arithmetic{dst:0,a:0,b:1,op:Arithmetic::Add},Op::Store{tag:id,src:0}]);}
 }
 code.push(Op::Halt);let instructions=code.len();
 let vm=Vm::new(code,vec![Value::DInt(0),Value::DInt(1)],&m,instructions)?;
 let s=Scheduler::new(vec![Task::compiled(Config{ob:1,kind:Kind::Main,period:ms(period),priority:1,watchdog:ms(1000)},vm)])?;
 let mut r=Runtime::new(m,s,VirtualIo,ms(period),ms(1000))?;
 let mut wake=Vec::with_capacity(scans);let mut durations=Vec::with_capacity(scans);
 let g=Guard::apply(config)?;
 let result=(||->Result<_,String>{
  r.start()?;let start=Instant::now();
  for _ in 0..scans{r.tick()?;let d=r.diagnostics();wake.push(d.jitter.as_nanos());durations.push(d.last.as_nanos());}
  let wall=start.elapsed();r.stop()?;Ok(wall)
 })();
 let restore=g.restore();let wall=result?;restore?;
 // Each CPU release invokes the real main OB at most once, and the actual
 // VM writes are checked. Sub-microsecond rounding in the scheduler's
 // logical clock may cause a main release to be deferred; report its count.
 let ob=r.program().tasks()[0].diagnostics();
 let d=r.diagnostics();
 if d.cycles!=scans as u64||d.wake_samples!=scans as u64||ob.cycles==0||ob.cycles>d.cycles{return Err("scan/OB accounting mismatch".into());}
 for id in 0..updates{if r.memory().read(id)?!=&Value::DInt(ob.cycles as i32){return Err("VM update count mismatch".into());}}
 if updates<tags&&r.memory().read(updates)?!=&Value::DInt(0){return Err("unmodified tag corrupted".into());}
 wake.sort_unstable();durations.sort_unstable();
 let scan_min=d.min.ok_or("missing minimum")?.as_nanos();
 if scan_min!=durations[0]||d.max.as_nanos()!=*durations.last().unwrap()||d.average.as_nanos()!=durations.iter().sum::<u128>()/scans as u128||
 d.min_jitter.ok_or("missing minimum wake")?.as_nanos()!=wake[0]||d.max_jitter.as_nanos()!=*wake.last().unwrap()||d.average_jitter.as_nanos()!=wake.iter().sum::<u128>()/scans as u128{
  return Err("timing statistics mismatch".into());
 }
 let p99=quantile(&wake,99);
 println!("{tags},{updates},{period},{scans},{},{instructions},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",ob.cycles,wall.as_nanos(),scan_min,d.average.as_nanos(),quantile(&durations,50),quantile(&durations,95),quantile(&durations,99),d.max.as_nanos(),wake[0],d.average_jitter.as_nanos(),quantile(&wake,50),quantile(&wake,95),p99,d.max_jitter.as_nanos(),d.overruns,d.missed_releases);
 io::stdout().flush().map_err(|e|e.to_string())?;
 if max_p99.is_some_and(|v|p99>v){return Err(format!("p99 wake lateness {p99} ns exceeds configured target"));}Ok(())
}
fn main()->Result<(),String>{
 let mut args=std::env::args().skip(1);let mut tags=vec![1_000,10_000,100_000];let mut periods=vec![1,2,5,10,20,50];let mut scans=100usize;let mut updates=256usize;let mut config=Scheduling::default();let mut max_p99=None;
 while let Some(arg)=args.next(){
  let value=args.next().ok_or_else(||format!("missing value for {arg}"))?;
  match arg.as_str(){
   "--tags"=>tags=value.split(',').map(|v|v.parse::<usize>().map_err(|_|"invalid tags".to_string())).collect::<Result<_,_>>()?,
   "--period-ms"=>periods=value.split(',').map(|v|v.parse::<u64>().map_err(|_|"invalid period".to_string())).collect::<Result<_,_>>()?,
   "--scans"=>scans=value.parse().map_err(|_|"invalid scans")?,
   "--updates"=>updates=value.parse().map_err(|_|"invalid updates")?,
   "--core"=>config.core=Some(value.parse().map_err(|_|"invalid core")?),
   "--fifo-priority"=>{config.realtime=true;config.fifo_priority=value.parse().map_err(|_|"invalid priority")?;},
   "--max-p99-wake-us"=>{let us:u128=value.parse().map_err(|_|"invalid p99 target")?;max_p99=Some(us.checked_mul(1000).ok_or("p99 target overflow")?);},
   _=>return Err(format!("unknown argument {arg}")),
  }
 }
 config.validate()?;if tags.len()*periods.len()>64{return Err("benchmark matrix too large".into());}
 eprintln!("OS={} architecture={} scheduling={config:?}; wake lateness relative to absolute release; ns",std::env::consts::OS,std::env::consts::ARCH);
 println!("tags,updated_tags,period_ms,runtime_scans,main_ob_cycles,vm_instructions,wall_ns,scan_min_ns,scan_mean_ns,scan_p50_ns,scan_p95_ns,scan_p99_ns,scan_max_ns,wake_min_ns,wake_mean_ns,wake_p50_ns,wake_p95_ns,wake_p99_ns,wake_max_ns,execution_overruns,missed_releases");
 for n in tags{for &p in &periods{run(n,p,scans,config,updates,max_p99)?;}}Ok(())
}
