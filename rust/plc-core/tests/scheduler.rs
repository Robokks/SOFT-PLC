use softplc_core::{memory::*,runtime::*,scheduler::*};
use std::{sync::{Arc,Mutex},time::Duration};
fn ms(n:u64)->Duration{Duration::from_millis(n)}
fn cfg(ob:u32,kind:Kind,period:u64,priority:u8)->Config{Config{ob,kind,period:ms(period),priority,watchdog:ms(1000)}}
#[test]
fn priorities_periods_startup_and_coalescing(){
    let log=Arc::new(Mutex::new(Vec::new()));
    let tasks=[cfg(1,Kind::Main,10,1),cfg(35,Kind::Cyclic,20,5),cfg(100,Kind::Startup,10,1)].into_iter().map(|c|{
        let l=log.clone();Task::new(c,move |_,dt|{l.lock().unwrap().push((c.ob,dt.as_millis()));Ok(())})
    }).collect();
    let mut s=Scheduler::new(tasks).unwrap();let mut m=Memory::default();
    s.startup(&mut m).unwrap();s.execute(&mut m,ms(10)).unwrap();
    s.execute(&mut m,ms(20)).unwrap();s.execute(&mut m,ms(65)).unwrap();
    assert_eq!(*log.lock().unwrap(),vec![(100,10),(1,10),(35,20),(1,20),(35,65),(1,65)]);
    let d=s.tasks().iter().find(|t|t.config().ob==35).unwrap().diagnostics();
    assert_eq!(d.cycles,2);assert_eq!(d.missed,2);
    log.lock().unwrap().clear();s.step(&mut m,ms(10)).unwrap();
    assert_eq!(*log.lock().unwrap(),vec![(1,10)]);
}
#[test]
fn startup_fault_masks_outputs(){
    let mut m=Memory::default();let q=m.declare("Q",Area::Output,None,Value::Bool(false)).unwrap();
    let s=Scheduler::new(vec![
        Task::new(cfg(1,Kind::Main,10,1),|_,_|Ok(())),
        Task::new(cfg(100,Kind::Startup,10,1),move |m,_|{m.write(q,Value::Bool(true))?;Err("bad startup".into())})
    ]).unwrap();
    let mut r=Runtime::new(m,s,VirtualIo,ms(10),ms(1000)).unwrap();
    assert!(r.start().is_err());assert_eq!(r.state(),State::Fault);
    assert_eq!(r.memory().read(q).unwrap(),&Value::Bool(false));
    assert!(r.fault().unwrap().contains("OB100"));
}
#[test]
fn validation_and_cycle_time_restore(){
    assert!(Scheduler::new(vec![]).is_err());
    assert!(Scheduler::new(vec![Task::new(cfg(1,Kind::Main,10,1),|_,_|Ok(())),Task::new(cfg(1,Kind::Cyclic,20,2),|_,_|Ok(()))]).is_err());
    let mut m=Memory::default();let dt=m.declare("System.CycleTime",Area::Local,None,Value::Time(99)).unwrap();
    let mut s=Scheduler::new(vec![Task::new(cfg(1,Kind::Main,10,1),move|m,_|{assert_eq!(m.read(dt)?,&Value::Time(10));Ok(())})]).unwrap();
    s.startup(&mut m).unwrap();s.execute(&mut m,ms(10)).unwrap();assert_eq!(m.read(dt).unwrap(),&Value::Time(99));
}

#[test]
fn compiled_ob_reset_and_period_validation(){
    use softplc_core::st;
    let mut m=Memory::default();let q=m.declare("Q",Area::Output,None,Value::Bool(false)).unwrap();
    let vm=st::compile_with_instances("T(IN := TRUE, PT := T#20ms, Q => Q);",&m,100,&[("T",st::FbKind::Ton)]).unwrap();
    let mut s=Scheduler::new(vec![Task::compiled(cfg(1,Kind::Main,10,1),vm)]).unwrap();
    s.startup(&mut m).unwrap();s.execute(&mut m,ms(10)).unwrap();s.execute(&mut m,ms(10)).unwrap();
    assert_eq!(m.read(q).unwrap(),&Value::Bool(true));
    s.reset().unwrap();s.startup(&mut m).unwrap();s.execute(&mut m,ms(10)).unwrap();
    assert_eq!(m.read(q).unwrap(),&Value::Bool(false));
    assert!(Runtime::new(m,s,VirtualIo,ms(20),ms(1000)).is_err());
}
#[test]
fn compiled_checkpoint_services_higher_priority_and_restores_cycle_time(){
    use softplc_core::st;
    let mut m=Memory::default();
    let i=m.declare("I",Area::Marker,None,Value::DInt(0)).unwrap();
    let flag=m.declare("Flag",Area::Marker,None,Value::Bool(false)).unwrap();
    let dt=m.declare("System.CycleTime",Area::Local,None,Value::Time(99)).unwrap();
    let vm=st::compile("WHILE NOT Flag DO I := I + 1; END_WHILE;",&m,1_000_000).unwrap();
    let mut s=Scheduler::new(vec![Task::compiled(cfg(1,Kind::Main,10,1),vm),Task::new(cfg(35,Kind::Cyclic,1,5),move|m,_|{assert_eq!(m.read(dt)?,&Value::Time(1));m.write(flag,Value::Bool(true))})]).unwrap();
    s.startup(&mut m).unwrap();s.execute(&mut m,ms(1)).unwrap();
    assert_eq!(m.read(flag).unwrap(),&Value::Bool(true));assert!(matches!(m.read(i).unwrap(),Value::DInt(n) if *n>=0));
    assert_eq!(m.read(dt).unwrap(),&Value::Time(99));
}
