use softplc_core::{memory::Value,operations::*};
#[test]
fn checked_integer_operations(){
    use Arithmetic::*;
    assert_eq!(arithmetic(Add,&Value::DInt(2),&Value::DInt(3)).unwrap(),Value::DInt(5));
    assert_eq!(arithmetic(Sub,&Value::Int(4),&Value::Int(7)).unwrap(),Value::Int(-3));
    assert_eq!(arithmetic(Mul,&Value::Byte(5),&Value::Byte(4)).unwrap(),Value::Byte(20));
    assert_eq!(arithmetic(Div,&Value::DInt(-7),&Value::DInt(3)).unwrap(),Value::DInt(-2));
    assert_eq!(arithmetic(Mod,&Value::DInt(-7),&Value::DInt(3)).unwrap(),Value::DInt(-1));
    assert!(arithmetic(Add,&Value::Byte(255),&Value::Byte(1)).is_err());
    assert!(arithmetic(Div,&Value::Int(i16::MIN),&Value::Int(-1)).is_err());
    assert!(arithmetic(Div,&Value::DInt(1),&Value::DInt(0)).is_err());
    assert!(arithmetic(Add,&Value::Int(1),&Value::DInt(1)).is_err());
}
#[test]
fn real_and_time_operations(){
    assert_eq!(arithmetic(Arithmetic::Mul,&Value::Real(1.5),&Value::Real(2.0)).unwrap(),Value::Real(3.0));
    assert!(arithmetic(Arithmetic::Div,&Value::LReal(1.0),&Value::LReal(-0.0)).is_err());
    assert!(arithmetic(Arithmetic::Mul,&Value::Real(f32::MAX),&Value::Real(2.0)).is_err());
    assert!(arithmetic(Arithmetic::Add,&Value::Real(f32::NAN),&Value::Real(1.0)).is_err());
    assert_eq!(arithmetic(Arithmetic::Add,&Value::Time(100),&Value::Time(50)).unwrap(),Value::Time(150));
    assert!(arithmetic(Arithmetic::Mul,&Value::Time(100),&Value::Time(50)).is_err());
}
#[test]
fn comparison_and_limit(){
    let a=Value::Int(2);let b=Value::Int(3);
    for (op,expected) in [(Compare::Eq,false),(Compare::Ne,true),(Compare::Lt,true),(Compare::Le,true),(Compare::Gt,false),(Compare::Ge,false)]{
        assert_eq!(compare(op,&a,&b).unwrap(),expected);
    }
    assert_eq!(limit(&a,&Value::Int(10),&b).unwrap(),b);
    assert_eq!(limit(&a,&Value::Int(-10),&b).unwrap(),a);
    assert!(limit(&b,&a,&a).is_err());
    assert!(compare(Compare::Eq,&Value::Real(f32::NAN),&Value::Real(0.0)).is_err());
}
#[test]
fn explicit_conversions_and_rounding(){
    use Rounding::*;
    for (x,y) in [(2.5,2),(3.5,4),(-2.5,-2),(-3.5,-4)]{
        assert_eq!(convert(&Value::LReal(x),Type::DInt,NearestEven).unwrap(),Value::DInt(y));
    }
    assert_eq!(convert(&Value::Real(-2.9),Type::Int,Truncate).unwrap(),Value::Int(-2));
    assert_eq!(convert(&Value::Time(i64::MAX),Type::Time,Truncate).unwrap(),Value::Time(i64::MAX));
    assert!(convert(&Value::LReal(9223372036854775808.0),Type::Time,Truncate).is_err());
    assert!(convert(&Value::DInt(-1),Type::Byte,Truncate).is_err());
    assert!(convert(&Value::LReal(f64::MAX),Type::Real,Truncate).is_err());
    assert!(convert(&Value::LReal(f64::NAN),Type::Bool,Truncate).is_err());
    assert_eq!(convert(&Value::Real(0.1),Type::Bool,Truncate).unwrap(),Value::Bool(true));
}
#[test]
fn math_domains_and_bit_patterns(){
    assert_eq!(absolute(&Value::Int(-5)).unwrap(),Value::Int(5));
    assert!(absolute(&Value::DInt(i32::MIN)).is_err());
    assert_eq!(sqrt(&Value::Real(9.0)).unwrap(),Value::Real(3.0));
    assert!(sqrt(&Value::Real(-1.0)).is_err());
    assert_eq!(bitwise(BitOp::Xor,&Value::Byte(0xf0),&Value::Byte(0x0f)).unwrap(),Value::Byte(255));
    assert_eq!(bitwise(BitOp::And,&Value::Bool(true),&Value::Bool(false)).unwrap(),Value::Bool(false));
    assert_eq!(bit_not(&Value::DInt(0)).unwrap(),Value::DInt(-1));
    assert_eq!(shift(Shift::Right,&Value::Int(-1),1).unwrap(),Value::Int(32767));
    assert_eq!(shift(Shift::Left,&Value::Byte(1),8).unwrap(),Value::Byte(0));
    assert_eq!(shift(Shift::RotateLeft,&Value::Byte(0x80),9).unwrap(),Value::Byte(1));
    assert_eq!(shift(Shift::RotateRight,&Value::Byte(1),1).unwrap(),Value::Byte(128));
}
#[test]
fn scaling_without_clipping(){
    assert_eq!(normalize(0.0,5.0,10.0).unwrap(),0.5);
    assert_eq!(scale(-100.0,0.5,100.0).unwrap(),0.0);
    assert_eq!(scale(0.0,1.2,100.0).unwrap(),120.0);
    assert!(normalize(1.0,1.0,1.0).is_err());
    assert!(normalize(-f64::MAX,0.0,f64::MAX).is_err());
    assert!(scale(10.0,0.5,0.0).is_err());
}
