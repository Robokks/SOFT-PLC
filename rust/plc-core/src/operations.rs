//! Checked scalar instructions. Mixed types require explicit conversion.
//! Vendor-specific overflow/status-word behavior is not emulated here.
use crate::memory::{Result,Value};
use std::cmp::Ordering;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Arithmetic { Add,Sub,Mul,Div,Mod }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Compare { Eq,Ne,Lt,Le,Gt,Ge }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Type { Bool,Byte,Int,DInt,Real,LReal,Time,String }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Rounding { Truncate,NearestEven }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BitOp { And,Or,Xor }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Shift { Left,Right,RotateLeft,RotateRight }

macro_rules! checked {
    ($a:expr,$b:expr,$op:expr,$variant:ident) => {{
        let result=match $op {
            Arithmetic::Add=>$a.checked_add(*$b),
            Arithmetic::Sub=>$a.checked_sub(*$b),
            Arithmetic::Mul=>$a.checked_mul(*$b),
            Arithmetic::Div=>$a.checked_div(*$b),
            Arithmetic::Mod=>$a.checked_rem(*$b),
        };
        result.map(Value::$variant).ok_or_else(||"integer arithmetic overflow or zero divisor".into())
    }}
}
macro_rules! floating {
    ($a:expr,$b:expr,$op:expr,$variant:ident) => {{
        if !$a.is_finite()||!$b.is_finite(){return Err("nonfinite operand".into());}
        if matches!($op,Arithmetic::Div|Arithmetic::Mod)&&*$b==0.0{return Err("zero divisor".into());}
        let v=match $op{
            Arithmetic::Add=>$a+$b,Arithmetic::Sub=>$a-$b,Arithmetic::Mul=>$a*$b,
            Arithmetic::Div=>$a/$b,Arithmetic::Mod=>$a%$b,
        };
        if !v.is_finite(){return Err("floating arithmetic overflow".into());}
        Ok(Value::$variant(v))
    }}
}
pub fn arithmetic(op:Arithmetic,a:&Value,b:&Value)->Result<Value>{
    match (a,b){
        (Value::Byte(a),Value::Byte(b))=>checked!(a,b,op,Byte),
        (Value::Int(a),Value::Int(b))=>checked!(a,b,op,Int),
        (Value::DInt(a),Value::DInt(b))=>checked!(a,b,op,DInt),
        (Value::Real(a),Value::Real(b))=>floating!(a,b,op,Real),
        (Value::LReal(a),Value::LReal(b))=>floating!(a,b,op,LReal),
        (Value::Time(a),Value::Time(b)) if matches!(op,Arithmetic::Add|Arithmetic::Sub)=>checked!(a,b,op,Time),
        _=>Err("unsupported arithmetic operand types".into()),
    }
}
fn order(a:&Value,b:&Value)->Result<Ordering>{
    let v=match (a,b){
        (Value::Bool(a),Value::Bool(b))=>Some(a.cmp(b)),
        (Value::Byte(a),Value::Byte(b))=>Some(a.cmp(b)),
        (Value::Int(a),Value::Int(b))=>Some(a.cmp(b)),
        (Value::DInt(a),Value::DInt(b))=>Some(a.cmp(b)),
        (Value::Time(a),Value::Time(b))=>Some(a.cmp(b)),
        (Value::String(a),Value::String(b))=>Some(a.cmp(b)),
        (Value::Real(a),Value::Real(b)) if a.is_finite()&&b.is_finite()=>a.partial_cmp(b),
        (Value::LReal(a),Value::LReal(b)) if a.is_finite()&&b.is_finite()=>a.partial_cmp(b),
        _=>None,
    };
    v.ok_or_else(||"incompatible or nonfinite comparison".into())
}
pub fn compare(op:Compare,a:&Value,b:&Value)->Result<bool>{
    let o=order(a,b)?;
    Ok(match op{Compare::Eq=>o.is_eq(),Compare::Ne=>!o.is_eq(),Compare::Lt=>o.is_lt(),Compare::Le=>!o.is_gt(),Compare::Gt=>o.is_gt(),Compare::Ge=>!o.is_lt()})
}
pub fn minimum(a:&Value,b:&Value)->Result<Value>{Ok(if order(a,b)?.is_gt(){b}else{a}.clone())}
pub fn maximum(a:&Value,b:&Value)->Result<Value>{Ok(if order(a,b)?.is_lt(){b}else{a}.clone())}
pub fn limit(lo:&Value,v:&Value,hi:&Value)->Result<Value>{
    if order(lo,hi)?.is_gt(){return Err("reversed limits".into());}
    minimum(&maximum(lo,v)?,hi)
}
pub fn absolute(v:&Value)->Result<Value>{
    match v{
        Value::Byte(_)=>Ok(v.clone()),
        Value::Int(n)=>n.checked_abs().map(Value::Int).ok_or_else(||"ABS overflow".into()),
        Value::DInt(n)=>n.checked_abs().map(Value::DInt).ok_or_else(||"ABS overflow".into()),
        Value::Time(n)=>n.checked_abs().map(Value::Time).ok_or_else(||"ABS overflow".into()),
        Value::Real(n) if n.is_finite()=>Ok(Value::Real(n.abs())),
        Value::LReal(n) if n.is_finite()=>Ok(Value::LReal(n.abs())),
        _=>Err("invalid ABS operand".into()),
    }
}
pub fn sqrt(v:&Value)->Result<Value>{
    match v{
        Value::Real(n) if n.is_finite()&&*n>=0.0=>Ok(Value::Real(n.sqrt())),
        Value::LReal(n) if n.is_finite()&&*n>=0.0=>Ok(Value::LReal(n.sqrt())),
        _=>Err("SQRT requires nonnegative finite REAL/LREAL".into()),
    }
}
fn integer(v:&Value,rounding:Rounding)->Result<i64>{
    match v{
        Value::Bool(n)=>Ok(i64::from(*n)),
        Value::Byte(n)=>Ok(i64::from(*n)),
        Value::Int(n)=>Ok(i64::from(*n)),
        Value::DInt(n)=>Ok(i64::from(*n)),
        Value::Time(n)=>Ok(*n),
        Value::Real(n)=>rounded(f64::from(*n),rounding),
        Value::LReal(n)=>rounded(*n,rounding),
        _=>Err("numeric conversion requires scalar".into()),
    }
}
fn rounded(n:f64,r:Rounding)->Result<i64>{
    let n=match r{Rounding::Truncate=>n.trunc(),Rounding::NearestEven=>n.round_ties_even()};
    // i64::MAX rounds up as f64, so use an exclusive upper bound.
    if !n.is_finite()||n< -9223372036854775808.0||n>=9223372036854775808.0{
        return Err("integer conversion out of range".into());
    }
    Ok(n as i64)
}
fn number(v:&Value)->Result<f64>{
    let n=match v{
        Value::Real(n)=>f64::from(*n),Value::LReal(n)=>*n,
        _=>integer(v,Rounding::Truncate)? as f64,
    };
    if !n.is_finite(){return Err("nonfinite number".into());}Ok(n)
}
pub fn convert(v:&Value,t:Type,r:Rounding)->Result<Value>{
    match t{
        Type::Bool=>Ok(Value::Bool(number(v)?!=0.0)),
        Type::Byte=>Ok(Value::Byte(u8::try_from(integer(v,r)?).map_err(|_|"BYTE range")?)),
        Type::Int=>Ok(Value::Int(i16::try_from(integer(v,r)?).map_err(|_|"INT range")?)),
        Type::DInt=>Ok(Value::DInt(i32::try_from(integer(v,r)?).map_err(|_|"DINT range")?)),
        Type::Time=>Ok(Value::Time(integer(v,r)?)),
        Type::Real=>{let n=number(v)? as f32;if !n.is_finite(){return Err("REAL range".into());}Ok(Value::Real(n))},
        Type::LReal=>Ok(Value::LReal(number(v)?)),
        Type::String=>match v{Value::String(s) if s.len()<=254&&!s.contains('\0')=>Ok(v.clone()),_=>Err("unsupported STRING conversion".into())},
    }
}
macro_rules! bits {
    ($a:expr,$b:expr,$op:expr,$variant:ident)=>{Ok(Value::$variant(match $op{BitOp::And=>$a&$b,BitOp::Or=>$a|$b,BitOp::Xor=>$a^$b}))}
}
pub fn bitwise(op:BitOp,a:&Value,b:&Value)->Result<Value>{
    match (a,b){
        (Value::Bool(a),Value::Bool(b))=>bits!(a,b,op,Bool),
        (Value::Byte(a),Value::Byte(b))=>bits!(a,b,op,Byte),
        (Value::Int(a),Value::Int(b))=>bits!(a,b,op,Int),
        (Value::DInt(a),Value::DInt(b))=>bits!(a,b,op,DInt),
        _=>Err("unsupported bitwise types".into()),
    }
}
pub fn bit_not(v:&Value)->Result<Value>{
    match v{Value::Bool(n)=>Ok(Value::Bool(!n)),Value::Byte(n)=>Ok(Value::Byte(!n)),Value::Int(n)=>Ok(Value::Int(!n)),Value::DInt(n)=>Ok(Value::DInt(!n)),_=>Err("unsupported NOT type".into())}
}
macro_rules! shifted {
    ($n:expr,$op:expr,$count:expr,$u:ty,$s:ty,$variant:ident)=>{{
        let n=$n as $u;let c=$count;
        let x=match $op{
            Shift::Left=>n.checked_shl(c).unwrap_or(0),
            Shift::Right=>n.checked_shr(c).unwrap_or(0),
            Shift::RotateLeft=>n.rotate_left(c),
            Shift::RotateRight=>n.rotate_right(c),
        };
        Ok(Value::$variant(x as $s))
    }}
}
/// Logical shifts use unsigned bit patterns; shifts beyond width yield zero.
pub fn shift(op:Shift,v:&Value,count:u32)->Result<Value>{
    match v{
        Value::Byte(n)=>shifted!(*n,op,count,u8,u8,Byte),
        Value::Int(n)=>shifted!(*n,op,count,u16,i16,Int),
        Value::DInt(n)=>shifted!(*n,op,count,u32,i32,DInt),
        _=>Err("unsupported shift type".into()),
    }
}
/// Linear normalization, without implicit clipping.
pub fn normalize(min:f64,value:f64,max:f64)->Result<f64>{
    if !min.is_finite()||!value.is_finite()||!max.is_finite()||min>=max{return Err("invalid normalization range".into());}
    let span=max-min;let delta=value-min;
    if !span.is_finite()||!delta.is_finite(){return Err("normalization overflow".into());}
    let n=delta/span;if !n.is_finite(){return Err("normalization overflow".into());}Ok(n)
}
/// Linear scaling, without implicit clipping.
pub fn scale(min:f64,value:f64,max:f64)->Result<f64>{
    if !min.is_finite()||!value.is_finite()||!max.is_finite()||min>max{return Err("invalid scale range".into());}
    let n=min+value*(max-min);if !n.is_finite(){return Err("scale overflow".into());}Ok(n)
}
