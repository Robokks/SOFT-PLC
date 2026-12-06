use softplc_core::{memory::{Memory,Area,Value},runtime::{Runtime,Program,VirtualIo,State},scheduler::{Task,Scheduler,Config,Kind}};
use std::time::Duration;
fn ms(n:u64)->Duration{Duration::from_millis(n)}
#[test]fn paced_runtime_metrics_and_reset(){
 let mut m=Memory::default();let q=m.declare("Q",Area::Output,None,Value::Bool(false)).unwrap();
 let task=Task::new(Config{ob:1,kind:Kind::Main,period:ms(2),priority:1,watchdog:ms(1000)},move|m,_|m.write(q,Value::Bool(true)));
 let mut r=Runtime::new(m,Scheduler::new(vec![task]).unwrap(),VirtualIo,ms(2),ms(1000)).unwrap();
 assert!(r.run_due().is_err());r.start().unwrap();
 for _ in 0..8{r.tick().unwrap();}
 let d=r.diagnostics();assert_eq!(d.cycles,8);assert_eq!(d.wake_samples,8);assert!(d.min.unwrap()<=d.average&&d.average<=d.max);assert!(d.min_jitter.unwrap()<=d.average_jitter&&d.average_jitter<=d.max_jitter);
 r.stop().unwrap();assert!(r.next_release().is_none());assert_eq!(r.memory().read(q).unwrap(),&Value::Bool(false));
 r.step().unwrap();assert_eq!(r.diagnostics().cycles,9);assert_eq!(r.diagnostics().wake_samples,8);
 r.reset().unwrap();assert_eq!(r.state(),State::Stop);assert_eq!(r.diagnostics().cycles,0);assert!(r.diagnostics().min.is_none());
}
#[test]fn missed_slots_are_coalesced_and_phase_is_preserved(){
 struct Slow;
 impl Program for Slow{fn execute(&mut self,_:&mut Memory,_:Duration)->Result<(),String>{std::thread::sleep(ms(12));Ok(())}}
 let mut r=Runtime::new(Memory::default(),Slow,VirtualIo,ms(2),ms(1000)).unwrap();
 r.start().unwrap();let first=r.next_release().unwrap();r.tick().unwrap();
 assert!(r.diagnostics().missed_releases>=5);assert_eq!(r.diagnostics().cycles,1);assert_eq!(r.diagnostics().overruns,1);
 let next=r.next_release().unwrap();assert_eq!(next.duration_since(first).as_nanos()%ms(2).as_nanos(),0);
}

#[test]fn jitter_does_not_defer_a_matching_main_ob(){
 let mut m=Memory::default();let id=m.declare("Count",Area::Marker,None,Value::DInt(0)).unwrap();
 let task=Task::new(Config{ob:1,kind:Kind::Main,period:ms(10),priority:1,watchdog:ms(1000)},move|m,dt|{
  assert!(dt==ms(10)||dt==ms(30));let n=match m.read(id)?{Value::DInt(v)=>*v,_=>return Err("bad count".into())};m.write(id,Value::DInt(n+1))
 });
 let mut s=Scheduler::new(vec![task]).unwrap();s.startup(&mut m).unwrap();
 for (physical,logical) in [(10,10),(8,10),(12,10),(9,10),(31,30)]{s.execute_paced(&mut m,ms(physical),ms(logical)).unwrap();}
 assert_eq!(s.tasks()[0].diagnostics().cycles,5);assert_eq!(s.tasks()[0].diagnostics().missed,2);assert_eq!(m.read(id).unwrap(),&Value::DInt(5));
}
