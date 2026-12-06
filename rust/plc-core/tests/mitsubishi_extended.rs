use softplc_core::{memory::{Memory,Value},mitsubishi_il::{self,Device,Config,declare_device},runtime::{Program,Runtime,VirtualIo,State},scheduler::{Config as Ob,Kind,Scheduler,Task}};
use std::time::Duration;
fn setup(names:&[&str])->Memory{let mut m=Memory::default();for n in names{declare_device(&mut m,n).unwrap();}m}
fn put(m:&mut Memory,n:&str,v:Value){m.write(m.find(n).unwrap(),v).unwrap();}
fn b(m:&mut Memory,n:&str,v:bool){put(m,n,Value::Bool(v))}
fn read(m:&Memory,n:&str)->bool{m.read(m.find(n).unwrap()).unwrap()==&Value::Bool(true)}
#[test]fn address_ranges_and_io_protection(){
 let mut m=setup(&["X377","Y377","M7679","S999","T255","C255","D7999","SM400","SD0"]);
 assert_eq!(Device::parse("x0377").unwrap().name(),"X377");
 for n in ["X400","X8","Y400","M7680","S1000","T256","C256","D8000","SM10000","SD-1"]{assert!(Device::parse(n).is_err(),"{n}");}
 b(&mut m,"X377",true);b(&mut m,"SM400",true);
 let mut v=mitsubishi_il::compile("LD X0377\nAND SM400\nOUT Y377\nSET S999\nEND",&m,100).unwrap();v.scan(&mut m).unwrap();
 assert!(read(&m,"Y377"));assert!(read(&m,"S999"));m.zero_outputs();assert!(!read(&m,"Y377"));
 for src in ["LD X377\nOUT X377\nEND","LD X377\nSET SM400\nEND","LD D7999\nOUT Y377\nEND","LD X377\nOUT SD0\nEND"]{assert!(mitsubishi_il::compile(src,&m,100).is_err());}
}
#[test]fn all_pulse_contacts(){
 let mut m=setup(&["X0","X1","Y0","Y1","Y2","Y3","Y4","Y5"]);
 let mut v=mitsubishi_il::compile("LDP X0\nOUT Y0\nLDF X0\nOUT Y1\nLD X1\nANDP X0\nOUT Y2\nLD X1\nANDF X0\nOUT Y3\nLDI X1\nORP X0\nOUT Y4\nLDI X1\nORF X0\nOUT Y5\nEND",&m,200).unwrap();
 b(&mut m,"X1",true);
 for (x,r,f) in [(false,false,false),(true,true,false),(true,false,false),(false,false,true),(false,false,false)]{b(&mut m,"X0",x);v.scan(&mut m).unwrap();for (n,e) in [("Y0",r),("Y1",f),("Y2",r),("Y3",f),("Y4",r),("Y5",f)]{assert_eq!(read(&m,n),e);}}
}
#[test]fn motor_start_stop_and_stack_branches(){
 let mut m=setup(&["X0","X1","X2","X3","Y0","Y1","Y2","M0"]);
 let src="LD X0\nOR M0\nANI X1\nOUT M0\nLD M0\nMPS\nAND X2\nOUT Y0\nMRD\nAND X3\nOUT Y1\nMPP\nOUT Y2\nEND";
 let mut v=mitsubishi_il::compile(src,&m,200).unwrap();
 for (start,stop,p,q,motor) in [(true,false,true,false,true),(false,false,false,true,true),(false,true,true,true,false),(false,false,true,true,false)]{
  for (n,x) in [("X0",start),("X1",stop),("X2",p),("X3",q)]{b(&mut m,n,x);}v.scan(&mut m).unwrap();
  assert_eq!(read(&m,"M0"),motor);assert_eq!(read(&m,"Y0"),motor&&p);assert_eq!(read(&m,"Y1"),motor&&q);assert_eq!(read(&m,"Y2"),motor);
 }
}
#[test]fn three_level_master_control(){
 let mut m=setup(&["X0","X1","X2","X3","M0","M1","M2","Y0","Y1","Y2","Y3"]);
 let mut v=mitsubishi_il::compile("LD X0\nMC N0 M0\nLD X1\nMC N1 M1\nLD X2\nMC N2 M2\nLD X3\nOUT Y0\nMCR N2\nLD X3\nOUT Y1\nMCR N1\nLD X3\nOUT Y2\nMCR N0\nLD X3\nOUT Y3\nEND",&m,200).unwrap();
 for bits in 0..16{let a=bits&1!=0;let c=bits&2!=0;let d=bits&4!=0;let e=bits&8!=0;for(n,x)in [("X0",a),("X1",c),("X2",d),("X3",e)]{b(&mut m,n,x);}v.scan(&mut m).unwrap();
 for(n,x)in [("Y0",a&&c&&d&&e),("Y1",a&&c&&e),("Y2",a&&e),("Y3",e)]{assert_eq!(read(&m,n),x);}}
}
#[test]fn six_comparisons_and_constants(){
 let mut m=setup(&["D0","D1","SD0","Y0","Y1","Y2","Y3","Y4","Y5"]);
 let mut v=mitsubishi_il::compile("LD= D0 K10\nOUT Y0\nLD<> D0 H000A\nOUT Y1\nLD< D0 D1\nOUT Y2\nLD> D0 SD0\nOUT Y3\nLD<= D0 K10\nOUT Y4\nLD>= D0 K10\nOUT Y5\nEND",&m,200).unwrap();
 put(&mut m,"D1",Value::Int(12));put(&mut m,"SD0",Value::Int(8));
 for x in [-10,8,9,10,12,13]{put(&mut m,"D0",Value::Int(x));v.scan(&mut m).unwrap();for(n,e)in [("Y0",x==10),("Y1",x!=10),("Y2",x<12),("Y3",x>8),("Y4",x<=10),("Y5",x>=10)]{assert_eq!(read(&m,n),e);}}
}
#[test]fn immediate_and_delayed_jumps(){
 let mut m=setup(&["X0","X1","Y0","Y1"]);
 let mut v=mitsubishi_il::compile("LD X0\nCJ P0\nLD X1\nOUT Y0\nP0:\nLD X1\nOUT Y1\nEND",&m,100).unwrap();
 b(&mut m,"X0",true);b(&mut m,"X1",true);v.scan(&mut m).unwrap();assert!(!read(&m,"Y0"));assert!(read(&m,"Y1"));
 let mut v=mitsubishi_il::compile("LD X0\nSCJ P0\nLD X1\nOUT Y0\nP0\nLD X1\nOUT Y1\nEND",&m,100).unwrap();
 v.scan(&mut m).unwrap();assert!(read(&m,"Y0"));b(&mut m,"X1",false);v.scan(&mut m).unwrap();assert!(read(&m,"Y0"));assert!(!read(&m,"Y1"));
 b(&mut m,"X0",false);v.scan(&mut m).unwrap();assert!(!read(&m,"Y0"));
}
#[test]fn timer_and_counter_through_scheduler(){
 let mut m=setup(&["X0","X1","X2","T0","C0","Y0","Y1"]);
 m.declare("C0.CV",softplc_core::memory::Area::Marker,None,Value::DInt(0)).unwrap();
 let mut cfg=Config::default();cfg.timer_overrides.insert(0,10);
 let v=mitsubishi_il::compile_with_config("LD X0\nOUT T0 K3\nLD T0\nOUT Y0\nLD X1\nOUT C0 K2\nLD X2\nRST C0\nLD C0\nOUT Y1\nEND",&m,200,&cfg).unwrap();
 let dt=Duration::from_millis(10);let mut s=Scheduler::new(vec![Task::compiled(Ob{ob:1,kind:Kind::Main,period:dt,priority:1,watchdog:Duration::from_secs(1)},v)]).unwrap();
 s.startup(&mut m).unwrap();b(&mut m,"X0",true);
 for (i,p) in [true,false,true,false,true].into_iter().enumerate(){b(&mut m,"X1",p);s.execute(&mut m,dt).unwrap();assert_eq!(read(&m,"Y0"),i>=2);assert_eq!(read(&m,"Y1"),i>=2);}
 assert_eq!(m.read(m.find("C0.CV").unwrap()).unwrap(),&Value::DInt(2));
 b(&mut m,"X0",false);b(&mut m,"X2",true);s.execute(&mut m,dt).unwrap();assert!(!read(&m,"Y0"));assert!(!read(&m,"Y1"));
 assert_eq!(m.read(m.find("C0.CV").unwrap()).unwrap(),&Value::DInt(0));
 s.reset().unwrap();s.startup(&mut m).unwrap();b(&mut m,"X2",false);b(&mut m,"X0",true);s.execute(&mut m,dt).unwrap();assert!(!read(&m,"Y0"));
}
#[test]fn malformed_control_flow_and_budget_fault(){
 let mut m=setup(&["X0","Y0","M0","T0","C0","D0"]);b(&mut m,"X0",true);
 for s in ["LD X0\nMPP\nEND","LD X0\nMPS\nEND","LD X0\nCJ missing\nEND","LD X0\nMC N0 M0\nP0: LD X0\nMCR N0\nEND","LD X0\nOUT T0 K0\nEND","LD X0\nRST C0\nEND","LD= D0 K32768\nOUT Y0\nEND","LD X0\nOUT X0\nEND"]{assert!(mitsubishi_il::compile(s,&m,100).is_err(),"{s}");}
 let v=mitsubishi_il::compile("P0: LD X0\nCJ P0\nEND",&m,100).unwrap();let mut r=Runtime::new(m,v,VirtualIo,Duration::from_millis(10),Duration::from_secs(1)).unwrap();
 r.start().unwrap();assert!(r.run_once().is_err());assert_eq!(r.state(),State::Fault);
}
