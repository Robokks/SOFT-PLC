use softplc_core::{blocks::*,memory::*};
#[test]
fn reject_wrong_layout_and_wrong_storage(){
    let def=Definition{name:"FB".into(),kind:Kind::Fb,fields:vec![Field{name:"count".into(),section:Section::Static,initial:Value::DInt(0),offset:Some(0),bit:None}]};
    let mut m=Memory::default();
    let inst=def.instantiate(&mut m,"A",1).unwrap();
    let mut changed=def.clone();changed.fields[0].offset=Some(4);
    assert!(changed.call(&mut m,Some(&inst),&Bindings::default(),|_|panic!("must not execute")).is_err());
    let mut other=Memory::default();
    other.declare("unrelated",Area::Local,None,Value::DInt(0)).unwrap();
    assert!(def.call(&mut other,Some(&inst),&Bindings::default(),|_|panic!("must not execute")).is_err());
}
