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
 r.reset().unwrap();println!("reset={},{}",get(&r,"DB1.A"),get(&r,"DB1.Order"));
}
