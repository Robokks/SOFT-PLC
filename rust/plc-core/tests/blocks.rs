use softplc_core::{blocks::*,memory::*};
fn field(name:&str,section:Section,offset:Option<u32>)->Field{
    Field{name:name.into(),section,initial:Value::DInt(0),offset,bit:None}
}
fn counter(f:&mut Frame<'_>)->Result<()>{
    let Value::DInt(n)=*f.read("count")? else{return Err("wrong type".into())};
    let Value::DInt(x)=*f.read("inc")? else{return Err("wrong type".into())};
    let sum=n.checked_add(x).ok_or("overflow")?;
    f.write("count",Value::DInt(sum))?;
    f.write("out",Value::DInt(sum))
}
#[test]
fn fb_instances_isolate_and_db_aliases_match(){
    let mut m=Memory::default();
    let def=Definition{name:"Counter".into(),kind:Kind::Fb,fields:vec![
        field("inc",Section::Input,Some(0)),field("count",Section::Static,Some(4)),
        field("out",Section::Output,Some(8)),field("scratch",Section::Temp,None)]};
    let a=def.instantiate(&mut m,"A",101).unwrap();
    let b=def.instantiate(&mut m,"B",102).unwrap();
    let o=m.declare("result",Area::Marker,None,Value::DInt(0)).unwrap();
    let bind=Bindings{inputs:vec![("inc".into(),Value::DInt(2))],outputs:vec![("out".into(),o)]};
    def.call(&mut m,Some(&a),&bind,counter).unwrap();
    def.call(&mut m,Some(&a),&bind,counter).unwrap();
    def.call(&mut m,Some(&b),&bind,counter).unwrap();
    assert_eq!(m.read_db(101,4,None).unwrap(),Value::DInt(4));
    assert_eq!(m.read_db(102,4,None).unwrap(),Value::DInt(2));
    assert_eq!(m.read(o).unwrap(),&Value::DInt(2));
    m.write_db(101,4,None,Value::DInt(10)).unwrap();
    assert_eq!(m.read(m.find("A.count").unwrap()).unwrap(),&Value::DInt(10));
    assert_eq!(&m.image(Area::Db(101))[4..8],&10i32.to_be_bytes());
    assert!(m.write_db(101,4,None,Value::Bool(true)).is_err());
    m.reset();assert_eq!(m.read_db(101,4,None).unwrap(),Value::DInt(0));
}
#[test]
fn fc_resets_outputs_and_temps_and_requires_inputs(){
    let mut m=Memory::default();
    let out=m.declare("out",Area::Marker,None,Value::DInt(0)).unwrap();
    let fc=Definition{name:"F".into(),kind:Kind::Fc,fields:vec![field("in",Section::Input,None),field("out",Section::Output,None),field("temp",Section::Temp,None)]};
    let b=Bindings{inputs:vec![("in".into(),Value::DInt(3))],outputs:vec![("out".into(),out)]};
    fc.call(&mut m,None,&b,|f|{f.write("temp",Value::DInt(8))?;f.write("out",Value::DInt(7))}).unwrap();
    fc.call(&mut m,None,&b,|f|{assert_eq!(f.read("temp")?,&Value::DInt(0));assert_eq!(f.read("out")?,&Value::DInt(0));Ok(())}).unwrap();
    assert_eq!(m.read(out).unwrap(),&Value::DInt(0));
    assert!(fc.call(&mut m,None,&Bindings::default(),|_|Ok(())).is_err());
}
#[test]
fn invalid_instance_and_failed_call_do_not_commit(){
    let mut m=Memory::default();
    let bad=Definition{name:"Bad".into(),kind:Kind::Fb,fields:vec![field("x",Section::Static,Some(0)),field("y",Section::Static,Some(2))]};
    assert!(bad.instantiate(&mut m,"B",1).is_err());
    assert!(m.snapshot().is_empty());
    let good=Definition{name:"Good".into(),kind:Kind::Fb,fields:vec![field("x",Section::Static,Some(0))]};
    let a=good.instantiate(&mut m,"A",1).unwrap();
    assert!(good.call(&mut m,Some(&a),&Bindings::default(),|f|{f.write("x",Value::DInt(9))?;Err("fault".into())}).is_err());
    assert_eq!(m.read_db(1,0,None).unwrap(),Value::DInt(0));
}
