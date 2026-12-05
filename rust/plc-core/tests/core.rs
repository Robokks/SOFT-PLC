use softplc_core::{memory::*,runtime::*};
use std::time::Duration;
#[test]
fn memory_layout_and_atomic_inputs(){
    let mut m=Memory::default();
    let a=m.declare("a",Area::Db(1),Some(Address{area:Area::Db(1),offset:0,bit:Some(0)}),Value::Bool(true)).unwrap();
    m.declare("b",Area::Db(1),Some(Address{area:Area::Db(1),offset:0,bit:Some(2)}),Value::Bool(true)).unwrap();
    m.declare("n",Area::Db(1),Some(Address{area:Area::Db(1),offset:1,bit:None}),Value::Int(0x1234)).unwrap();
    assert_eq!(m.image(Area::Db(1)),vec![5,0x12,0x34]);
    assert!(m.write(a,Value::Int(1)).is_err());
    assert!(m.declare("overlap",Area::Db(1),Some(Address{area:Area::Db(1),offset:0,bit:None}),Value::Byte(0)).is_err());
    let i=m.declare("i",Area::Input,None,Value::Bool(false)).unwrap();
    assert!(m.inputs(&[(i,Value::Bool(true)),(a,Value::Bool(false))]).is_err());
    assert_eq!(m.read(i).unwrap(),&Value::Bool(false));
}
struct Logic{q:TagId,fail:bool}
impl Program for Logic{fn execute(&mut self,m:&mut Memory,_:Duration)->Result<()>{m.write(self.q,Value::Bool(true))?;if self.fail{Err("test fault".into())}else{Ok(())}}}
#[test]
fn run_stop_step_fault_reset(){
    for fail in [false,true]{
        let mut m=Memory::default();let q=m.declare("q",Area::Output,None,Value::Bool(false)).unwrap();
        let mut r=Runtime::new(m,Logic{q,fail},VirtualIo,Duration::from_millis(10),Duration::from_secs(1)).unwrap();
        r.start().unwrap();
        if fail{assert!(r.run_once().is_err());assert_eq!(r.state(),State::Fault);assert!(r.start().is_err());}
        else{r.run_once().unwrap();assert_eq!(r.memory().read(q).unwrap(),&Value::Bool(true));r.stop().unwrap();r.step().unwrap();}
        assert_eq!(r.memory().read(q).unwrap(),&Value::Bool(false));r.reset().unwrap();assert_eq!(r.state(),State::Stop);
    }
}
