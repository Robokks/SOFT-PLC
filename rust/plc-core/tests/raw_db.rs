use softplc_core::memory::*;
fn put(m:&mut Memory,name:&str,offset:u32,bit:Option<u8>,v:Value)->TagId{
    m.declare(name,Area::Db(1),Some(Address{area:Area::Db(1),offset,bit}),v).unwrap()
}
#[test]
fn byte_aliases_and_partial_big_endian_updates(){
    let mut m=Memory::default();
    let a=put(&mut m,"a",0,Some(0),Value::Bool(true));
    let b=put(&mut m,"b",0,Some(3),Value::Bool(false));
    let n=put(&mut m,"n",1,None,Value::DInt(0x12345678));
    assert_eq!(m.read_db_bytes(1,0,5).unwrap(),vec![1,0x12,0x34,0x56,0x78]);
    m.write_db_bytes(1,0,&[8,0x7f,0x22]).unwrap();
    assert_eq!(m.read(a).unwrap(),&Value::Bool(false));
    assert_eq!(m.read(b).unwrap(),&Value::Bool(true));
    assert_eq!(m.read(n).unwrap(),&Value::DInt(0x7f225678));
    m.write(n,Value::DInt(-1)).unwrap();
    assert_eq!(m.read_db_bytes(1,2,3).unwrap(),vec![255;3]);
}
#[test]
fn invalid_raw_write_is_atomic(){
    let mut m=Memory::default();
    let a=put(&mut m,"a",0,None,Value::Byte(1));
    let f=put(&mut m,"f",1,None,Value::Real(1.0));
    assert!(m.write_db_bytes(1,0,&[5,0x7f,0x80,0,0]).is_err());
    assert_eq!(m.read(a).unwrap(),&Value::Byte(1));
    assert_eq!(m.read(f).unwrap(),&Value::Real(1.0));
    assert!(m.read_db_bytes(1,4,2).is_err());
    assert!(m.read_db_bytes(2,0,1).is_err());
    assert!(m.read_db_bytes(1,0,65537).is_err());
    assert!(m.write_db_bytes(1,u32::MAX,&[1]).is_err());
}
#[test]
fn gaps_and_undeclared_bits_are_not_writable(){
    let mut m=Memory::default();
    put(&mut m,"flag",0,Some(2),Value::Bool(false));
    put(&mut m,"last",2,None,Value::Byte(4));
    assert_eq!(m.read_db_bytes(1,0,3).unwrap(),vec![0,0,4]);
    assert!(m.write_db_bytes(1,0,&[2]).is_err());
    assert!(m.write_db_bytes(1,1,&[1]).is_err());
    m.write_db_bytes(1,0,&[4,0,8]).unwrap();
    assert_eq!(m.read_db_bytes(1,0,3).unwrap(),vec![4,0,8]);
}
#[test]
fn string_encoding_is_validated_before_commit(){
    let mut m=Memory::default();
    let s=put(&mut m,"s",0,None,Value::String("abc".into()));
    m.write_db_bytes(1,0,b"xyz").unwrap();
    assert_eq!(m.read(s).unwrap(),&Value::String("xyz".into()));
    assert!(m.write_db_bytes(1,0,&[255]).is_err());
    assert!(m.write_db_bytes(1,0,&[0]).is_err());
    assert_eq!(m.read(s).unwrap(),&Value::String("xyz".into()));
}
