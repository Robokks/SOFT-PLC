use softplc_core::{memory::{Memory,Area,Value},runtime::{Runtime,State,VirtualIo},scheduler::{Config,Kind,Scheduler,Task},st};
use std::time::Duration;
fn ms(n:u64)->Duration{Duration::from_millis(n)}
fn task(m:&Memory,ob:u32,kind:Kind,period:u64,priority:u8,source:&str)->Task{Task::compiled(Config{ob,kind,period:ms(period),priority,watchdog:ms(1000)},st::compile(source,m,1_000_000).unwrap())}
fn get(r:&Runtime<Scheduler,VirtualIo>,name:&str)->i32{match r.memory().read(r.memory().find(name).unwrap()).unwrap(){Value::DInt(v)=>*v,_=>panic!("type")}}
fn main(){
 let mut m=Memory::default();
 for name in ["DB1.A","DB1.Startups","DB1.Order"]{m.declare(name,Area::Db(1),None,Value::DInt(0)).unwrap();}
 m.declare("DB1.Flag",Area::Db(1),None,Value::Bool(false)).unwrap();
 m.declare("Motor",Area::Output,None,Value::Bool(false)).unwrap();
 let tasks=vec![
 task(&m,1,Kind::Main,100,1,"DB1.A := DB1.A + 1; Motor := TRUE;"),
 task(&m,102,Kind::Startup,10,1,"DB1.Startups := DB1.Startups + 1; DB1.Order := DB1.Order * 10 + 2;"),
 task(&m,100,Kind::Startup,10,10,"DB1.Order := DB1.Order * 10 + 1;"),
 task(&m,35,Kind::Cyclic,5,12,"IF DB1.A > 0 THEN DB1.Flag := TRUE; END_IF;")];
 let mut r=Runtime::new(m,Scheduler::new(tasks).unwrap(),VirtualIo,ms(1),ms(1000)).unwrap();
 r.step().unwrap();println!("step={},{}",get(&r,"DB1.A"),get(&r,"DB1.Startups"));
 r.reset().unwrap();r.start().unwrap();
 for _ in 0..100{r.tick().unwrap();if r.memory().read(r.memory().find("DB1.Flag").unwrap()).unwrap()==&Value::Bool(true){break;}}
 assert_eq!(r.memory().read(r.memory().find("DB1.Flag").unwrap()).unwrap(),&Value::Bool(true));
 r.stop().unwrap();println!("run={},{},{}",get(&r,"DB1.Startups"),get(&r,"DB1.Order"),r.state()==State::Stop);
 assert_eq!(r.memory().read(r.memory().find("Motor").unwrap()).unwrap(),&Value::Bool(false));
 r.start().unwrap();r.tick().unwrap();r.stop().unwrap();println!("restart={}",get(&r,"DB1.Startups"));
 r.reset().unwrap();println!("reset={},{}",get(&r,"DB1.A"),get(&r,"DB1.Order"));
 preemption();fault(false);fault(true);
}
fn memory()->Memory{
 let mut m=Memory::default();
 m.declare("DB1.A",Area::Db(1),None,Value::DInt(0)).unwrap();
 m.declare("DB1.Flag",Area::Db(1),None,Value::Bool(false)).unwrap();
 m.declare("DB1.Order",Area::Db(1),None,Value::DInt(0)).unwrap();
 m.declare("Motor",Area::Output,None,Value::Bool(false)).unwrap();m
}
fn bool_tag(r:&Runtime<Scheduler,VirtualIo>,n:&str)->bool{r.memory().read(r.memory().find(n).unwrap()).unwrap()==&Value::Bool(true)}
fn preemption(){
 let m=memory();
 let tasks=vec![
  task(&m,1,Kind::Main,100,1,"WHILE NOT DB1.Flag DO DB1.A := DB1.A + 1; END_WHILE; DB1.Order := 7;"),
  task(&m,35,Kind::Cyclic,2,12,"IF DB1.A > 0 THEN DB1.Flag := TRUE; END_IF;")];
 let mut r=Runtime::new(m,Scheduler::new(tasks).unwrap(),VirtualIo,ms(1),ms(1000)).unwrap();
 r.start().unwrap();r.tick().unwrap();
 assert_eq!(r.state(),State::Run);
 assert!(get(&r,"DB1.A")>0);assert!(bool_tag(&r,"DB1.Flag"));assert_eq!(get(&r,"DB1.Order"),7);
 println!("preemption={},{},{}",get(&r,"DB1.A")>0,bool_tag(&r,"DB1.Flag"),get(&r,"DB1.Order"));
 r.stop().unwrap();
}
fn fault(watchdog:bool){
 let m=memory();let source=if watchdog{"Motor := TRUE; WHILE TRUE DO DB1.A := DB1.A + 1; END_WHILE;"}else{"Motor := TRUE; DB1.A := 1 / DB1.A;"};
 let mut cfg=Config{ob:1,kind:Kind::Main,period:ms(10),priority:1,watchdog:ms(1000)};
 if watchdog{cfg.watchdog=ms(1);}
 let vm=st::compile(source,&m,1_000_000).unwrap();
 let mut r=Runtime::new(m,Scheduler::new(vec![Task::compiled(cfg,vm)]).unwrap(),VirtualIo,ms(1),ms(1000)).unwrap();
 r.start().unwrap();assert!(r.tick().is_err());
 let matched=if watchdog{r.fault().unwrap().contains("watchdog")}else{r.fault().unwrap().contains("zero")};
 println!("{}={},{},{},{}",if watchdog{"watchdog"}else{"fault"},r.state()==State::Fault,!bool_tag(&r,"Motor"),matched,r.start().is_err());
 r.reset().unwrap();assert_eq!(r.state(),State::Stop);assert_eq!(get(&r,"DB1.A"),0);
}

