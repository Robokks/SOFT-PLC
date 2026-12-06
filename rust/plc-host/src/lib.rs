//! Headless shared runtime API. All external input is simulated/host-supplied.
pub use softplc_project::{Project,Cpu,parse_input};
use softplc_core::{memory::{Value,Result},runtime::{State,Runtime,Program,Io}};
use serde_json::{Value as J,json,Map};
pub const MAX_BUFFER:usize=16*1024*1024;
pub fn state<P:Program,I:Io>(c:&Runtime<P,I>)->u32{match c.state(){State::Stop=>0,State::Run=>1,State::Fault=>2}}
pub fn value_json(v:&Value)->J{match v{
 Value::Bool(x)=>json!(x),Value::Byte(x)=>json!(x),Value::SInt(x)=>json!(x),Value::Int(x)=>json!(x),Value::DInt(x)=>json!(x),
 Value::LInt(x)=>json!(x),Value::ULInt(x)=>json!(x),Value::Real(x)=>json!(x),Value::LReal(x)=>json!(x),Value::Time(x)=>json!(x),Value::String(x)=>json!(x)
}}
pub fn diagnostics<P:Program,I:Io>(c:&Runtime<P,I>)->J{let d=c.diagnostics();json!({"state":state(c),"retention":c.retain_status(),"fault":c.fault(),"period_ms":c.period().as_millis() as u64,"cycles":d.cycles,"overruns":d.overruns,"missed_releases":d.missed_releases,"scan_min_ns":d.min.map(|x|x.as_nanos().min(u64::MAX as u128)as u64),"scan_mean_ns":d.average.as_nanos().min(u64::MAX as u128)as u64,"scan_max_ns":d.max.as_nanos().min(u64::MAX as u128)as u64,"jitter_max_ns":d.max_jitter.as_nanos().min(u64::MAX as u128)as u64})}
pub fn snapshot<P:Program,I:Io>(c:&Runtime<P,I>)->J{
 let mut map=Map::new();
 for (name,value) in c.memory().snapshot(){map.insert(name,value_json(&value));}
 J::Object(map)
}
pub fn get<'a,P:Program,I:Io>(c:&'a Runtime<P,I>,name:&str)->Result<&'a Value>{let id=c.memory().resolve_tag(name).ok_or("unknown tag")?;c.memory().read(id)}
pub fn put(c:&mut Cpu,name:&str,value:Value)->Result<()>{
 let id=c.memory().resolve_tag(name).ok_or("unknown tag")?;
 c.set_virtual_inputs(&[(id,value)])
}
pub fn decode_value(old:&Value,v:&J)->Result<Value>{
 let i=||v.as_i64().ok_or("expected integer".to_string());
 let u=||v.as_u64().ok_or("expected unsigned integer".to_string());
 let f=||v.as_f64().filter(|x|x.is_finite()).ok_or("expected finite number".to_string());
 Ok(match old{
 Value::Bool(_)=>Value::Bool(v.as_bool().ok_or("expected BOOL")?),
 Value::Byte(_)=>Value::Byte(u8::try_from(u()?).map_err(|_|"BYTE range")?),
 Value::SInt(_)=>Value::SInt(i8::try_from(i()?).map_err(|_|"SINT range")?),
 Value::Int(_)=>Value::Int(i16::try_from(i()?).map_err(|_|"INT range")?),
 Value::DInt(_)=>Value::DInt(i32::try_from(i()?).map_err(|_|"DINT range")?),
 Value::LInt(_)=>Value::LInt(i()?),Value::ULInt(_)=>Value::ULInt(u()?),
 Value::Time(_)=>Value::Time(i()?),
 Value::Real(_)=>{let x=f()? as f32;if !x.is_finite(){return Err("REAL range".into());}Value::Real(x)},
 Value::LReal(_)=>Value::LReal(f()?),
 Value::String(_)=>Value::String(v.as_str().filter(|s|s.len()<=254&&!s.contains('\0')).ok_or("STRING range")?.into()),
 })
}
/// An array of [name,value] pairs allows duplicate aliases to be detected.
pub fn write_batch(c:&mut Cpu,source:&str)->Result<()>{
 let pairs:Vec<(String,J)>=serde_json::from_str(source).map_err(|e|e.to_string())?;
 if pairs.len()>10000{return Err("batch size limit".into());}
 let values=pairs.iter().map(|(name,v)|{let id=c.memory().resolve_tag(name).ok_or("unknown tag")?;Ok((id,decode_value(c.memory().read(id)?,v)?))}).collect::<Result<Vec<_>>>()?;
 c.set_virtual_inputs(&values)
}
mod ffi;

pub mod connected;

pub mod supervisory;
