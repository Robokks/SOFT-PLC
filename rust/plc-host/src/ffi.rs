//! C ABI v1. Pointers are borrowed only during the call. No Rust allocation
//! crosses the ABI. The caller must supply valid buffers of stated sizes.
use super::*;
use std::{cell::RefCell,collections::BTreeMap,sync::{Mutex,OnceLock},panic::{catch_unwind,AssertUnwindSafe}};
const OK:i32=0;const EARLY:i32=1;const BUFFER:i32=2;const INVALID:i32=-1;const RUNTIME:i32=-2;const PANIC:i32=-3;
const MAX_HANDLES:usize=16;
struct Registry{next:u64,cpus:BTreeMap<u64,Cpu>}
static REGISTRY:OnceLock<Mutex<Registry>>=OnceLock::new();
fn registry()->&'static Mutex<Registry>{REGISTRY.get_or_init(||Mutex::new(Registry{next:1,cpus:BTreeMap::new()}))}
thread_local!{static ERROR:RefCell<String>=const{RefCell::new(String::new())};}
fn err(code:i32,message:impl Into<String>)->i32{ERROR.with(|e|*e.borrow_mut()=message.into());code}
fn guard(f:impl FnOnce()->i32)->i32{match catch_unwind(AssertUnwindSafe(f)){Ok(v)=>v,Err(_)=>err(PANIC,"internal panic; stop using this DLL instance and reload process")}}
fn with_cpu(h:u64,f:impl FnOnce(&mut Cpu)->i32)->i32{
 let Ok(mut r)=registry().lock()else{return err(PANIC,"runtime registry poisoned");};
 match r.cpus.get_mut(&h){Some(c)=>f(c),None=>err(INVALID,"invalid or destroyed handle")}
}
fn result(r:Result<()>)->i32{match r{Ok(())=>OK,Err(e)=>err(RUNTIME,e)}}
/// SAFETY: caller guarantees a readable buffer of exactly n bytes.
unsafe fn input<'a>(p:*const u8,n:u32)->Result<&'a str>{
 if p.is_null()||n==0||n as usize>MAX_BUFFER{return Err("invalid input buffer".into());}
 let b=unsafe{std::slice::from_raw_parts(p,n as usize)};let s=std::str::from_utf8(b).map_err(|_|"invalid UTF-8")?;
 if s.contains('\0'){return Err("embedded NUL".into());}Ok(s)
}
/// SAFETY: caller guarantees writable, nonoverlapping buffers. Unaligned
/// scalar pointers are allowed (LabVIEW clusters may be packed).
unsafe fn output(s:&str,p:*mut u8,cap:u32,needed:*mut u32)->i32{
 if needed.is_null()||s.len()>=MAX_BUFFER{return err(INVALID,"invalid output length pointer or size");}
 let n=s.len()+1;unsafe{needed.write_unaligned(n as u32);}
 if (cap as usize)<n{return BUFFER;}
 if p.is_null(){return err(INVALID,"null output buffer");}
 unsafe{std::ptr::copy_nonoverlapping(s.as_ptr(),p,s.len());p.add(s.len()).write(0);}OK
}
#[no_mangle]pub extern "C" fn softplc_abi_version()->u32{0x0001_0000}
#[no_mangle]pub unsafe extern "C" fn softplc_create(path:*const u8,len:u32,out:*mut u64)->i32{guard(||{
 if out.is_null(){return err(INVALID,"null handle output");}unsafe{out.write_unaligned(0);}
 let path=match unsafe{input(path,len)}{Ok(v)=>v,Err(e)=>return err(INVALID,e)};
 let mut r=match registry().lock(){Ok(v)=>v,Err(_)=>return err(PANIC,"registry poisoned")};
 if r.cpus.len()>=MAX_HANDLES{return err(INVALID,"runtime instance limit");}
 let cpu=match Project::load(std::path::Path::new(path)).and_then(|p|p.compile()){Ok(v)=>v,Err(e)=>return err(RUNTIME,e)};
 let h=r.next;let Some(next)=h.checked_add(1)else{return err(INVALID,"handle exhaustion");};r.next=next;r.cpus.insert(h,cpu);
 unsafe{out.write_unaligned(h);}OK
})}
#[no_mangle]pub extern "C" fn softplc_destroy(h:u64)->i32{guard(||{
 let Ok(mut r)=registry().lock()else{return err(PANIC,"registry poisoned");};
 if let Some(mut c)=r.cpus.remove(&h){result(c.stop())}else{err(INVALID,"invalid or destroyed handle")}
})}
#[no_mangle]pub extern "C" fn softplc_start(h:u64)->i32{guard(||with_cpu(h,|c|result(c.start())))}
#[no_mangle]pub extern "C" fn softplc_stop(h:u64)->i32{guard(||with_cpu(h,|c|result(c.stop())))}
#[no_mangle]pub extern "C" fn softplc_reset(h:u64)->i32{guard(||with_cpu(h,|c|result(c.reset())))}
#[no_mangle]pub extern "C" fn softplc_step(h:u64)->i32{guard(||with_cpu(h,|c|result(c.step())))}
#[no_mangle]pub extern "C" fn softplc_scan(h:u64)->i32{guard(||with_cpu(h,|c|match c.run_due(){Ok(true)=>OK,Ok(false)=>EARLY,Err(e)=>err(RUNTIME,e)}))}
#[no_mangle]pub unsafe extern "C" fn softplc_state(h:u64,out:*mut u32)->i32{guard(||{
 if out.is_null(){return err(INVALID,"null state output");}with_cpu(h,|c|{unsafe{out.write_unaligned(state(c));}OK})
})}
#[no_mangle]pub unsafe extern "C" fn softplc_read_json(h:u64,name:*const u8,len:u32,buf:*mut u8,cap:u32,needed:*mut u32)->i32{guard(||{
 let n=match unsafe{input(name,len)}{Ok(v)=>v,Err(e)=>return err(INVALID,e)};
 with_cpu(h,|c|match get(c,n){Ok(v)=>unsafe{output(&value_json(v).to_string(),buf,cap,needed)},Err(e)=>err(RUNTIME,e)})
})}
#[no_mangle]pub unsafe extern "C" fn softplc_write_json(h:u64,name:*const u8,len:u32,value:*const u8,value_len:u32)->i32{guard(||{
 let (n,v)=match (unsafe{input(name,len)},unsafe{input(value,value_len)}){(Ok(n),Ok(v))=>(n,v),_=>return err(INVALID,"invalid UTF-8 input")};
 let v:J=match serde_json::from_str(v){Ok(v)=>v,Err(e)=>return err(INVALID,e.to_string())};
 with_cpu(h,|c|result(get(c,n).and_then(|old|decode_value(old,&v)).and_then(|v|put(c,n,v))))
})}
#[no_mangle]pub unsafe extern "C" fn softplc_write_batch_json(h:u64,buf:*const u8,len:u32)->i32{guard(||{
 let s=match unsafe{input(buf,len)}{Ok(v)=>v,Err(e)=>return err(INVALID,e)};with_cpu(h,|c|result(write_batch(c,s)))
})}
#[no_mangle]pub unsafe extern "C" fn softplc_snapshot_json(h:u64,buf:*mut u8,cap:u32,needed:*mut u32)->i32{guard(||with_cpu(h,|c|unsafe{output(&snapshot(c).to_string(),buf,cap,needed)}))}
#[no_mangle]pub unsafe extern "C" fn softplc_diagnostics_json(h:u64,buf:*mut u8,cap:u32,needed:*mut u32)->i32{guard(||with_cpu(h,|c|unsafe{output(&diagnostics(c).to_string(),buf,cap,needed)}))}
#[no_mangle]pub unsafe extern "C" fn softplc_last_error(buf:*mut u8,cap:u32,needed:*mut u32)->i32{guard(||{
 let s=ERROR.with(|e|e.borrow().clone());unsafe{output(&s,buf,cap,needed)}
})}
// Numeric paths avoid JSON allocation for common LabVIEW scan-loop I/O.
#[no_mangle]pub unsafe extern "C" fn softplc_read_i64(h:u64,name:*const u8,len:u32,out:*mut i64)->i32{guard(||{
 if out.is_null(){return err(INVALID,"null numeric output");}let n=match unsafe{input(name,len)}{Ok(v)=>v,Err(e)=>return err(INVALID,e)};
 with_cpu(h,|c|{let v=match get(c,n){Ok(Value::Bool(x))=>i64::from(*x),Ok(Value::Byte(x))=>i64::from(*x),Ok(Value::SInt(x))=>i64::from(*x),Ok(Value::Int(x))=>i64::from(*x),Ok(Value::DInt(x))=>i64::from(*x),Ok(Value::LInt(x)|Value::Time(x))=>*x,_=>return err(RUNTIME,"tag is not a signed integer/BOOL")};unsafe{out.write_unaligned(v);}OK})
})}
#[no_mangle]pub unsafe extern "C" fn softplc_write_i64(h:u64,name:*const u8,len:u32,v:i64)->i32{guard(||{
 let n=match unsafe{input(name,len)}{Ok(v)=>v,Err(e)=>return err(INVALID,e)};
 with_cpu(h,|c|{let value=match get(c,n){Ok(Value::Bool(_)) if v==0||v==1=>Ok(Value::Bool(v==1)),Ok(old @ (Value::Byte(_)|Value::SInt(_)|Value::Int(_)|Value::DInt(_)|Value::LInt(_)|Value::Time(_)))=>decode_value(old,&json!(v)),_=>Err("tag is not a signed integer/BOOL or value outside range".into())};result(value.and_then(|v|put(c,n,v)))})
})}
#[no_mangle]pub unsafe extern "C" fn softplc_read_f64(h:u64,name:*const u8,len:u32,out:*mut f64)->i32{guard(||{
 if out.is_null(){return err(INVALID,"null numeric output");}let n=match unsafe{input(name,len)}{Ok(v)=>v,Err(e)=>return err(INVALID,e)};
 with_cpu(h,|c|{let v=match get(c,n){Ok(Value::Real(x))=>f64::from(*x),Ok(Value::LReal(x))=>*x,_=>return err(RUNTIME,"tag is not REAL/LREAL")};unsafe{out.write_unaligned(v);}OK})
})}
#[no_mangle]pub unsafe extern "C" fn softplc_write_f64(h:u64,name:*const u8,len:u32,v:f64)->i32{guard(||{
 let n=match unsafe{input(name,len)}{Ok(v)=>v,Err(e)=>return err(INVALID,e)};
 if !v.is_finite(){return err(INVALID,"nonfinite input");}
 with_cpu(h,|c|{let value=match get(c,n){Ok(old @ (Value::Real(_)|Value::LReal(_)))=>decode_value(old,&json!(v)),_=>Err("tag is not REAL/LREAL".into())};result(value.and_then(|v|put(c,n,v)))})
})}
