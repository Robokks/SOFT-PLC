use softplc_core::{memory::{Memory,Area,Address,Value,Result},runtime::{Runtime,Program,VirtualIo,State}};
use std::{path::{Path,PathBuf},time::Duration};
fn slot(p:&Path,n:u64)->PathBuf{let mut s=p.as_os_str().to_os_string();s.push(format!(".{n}"));s.into()}
struct Logic{fault:bool}
impl Program for Logic{
 fn execute(&mut self,m:&mut Memory,_:Duration)->Result<()>{
  let id=m.find("Count").unwrap();let Value::DInt(n)=*m.read(id)? else{unreachable!()};m.write(id,Value::DInt(n+1))?;
  m.write(m.find("DbSaved").unwrap(),Value::Bool(true))?;
  m.write(m.find("Scratch").unwrap(),Value::DInt(99))?;
  m.write(m.find("Output").unwrap(),Value::Bool(true))?;
  if self.fault{return Err("injected logic fault".into());}Ok(())
 }
}
fn cpu(path:&Path,identity:[u8;32],fault:bool)->Result<Runtime<Logic,VirtualIo>>{
 let mut m=Memory::default();let id=m.declare("Count",Area::Marker,Some(Address{area:Area::Marker,offset:0,bit:None}),Value::DInt(10))?;m.set_retain(id,true)?;
 let id=m.declare("DbSaved",Area::Db(2),None,Value::Bool(false))?;m.set_retain(id,true)?;
 m.declare("Scratch",Area::Marker,None,Value::DInt(7))?;
 m.declare("Output",Area::Output,None,Value::Bool(false))?;
 Runtime::new(m,Logic{fault},VirtualIo,Duration::from_millis(10),Duration::from_secs(5))?.with_retention(path,identity)
}
fn read(c:&Runtime<Logic,VirtualIo>,name:&str)->Value{c.memory().read(c.memory().find(name).unwrap()).unwrap().clone()}
#[test]fn every_scan_persists_and_restart_resets_nonretain(){
 let d=tempfile::tempdir().unwrap();let p=d.path().join("retain");let identity=[1;32];
 let mut c=cpu(&p,identity,false).unwrap();assert_eq!(c.retain_status().unwrap().generation,0);
 c.start().unwrap();
 for n in 1..=3{c.run_once().unwrap();assert_eq!(c.retain_status().unwrap().generation,n);assert!(slot(&p,n%2).is_file());}
 assert_eq!(read(&c,"Count"),Value::DInt(13));assert_eq!(read(&c,"Scratch"),Value::DInt(99));assert_eq!(read(&c,"Output"),Value::Bool(true));
 drop(c); // abrupt destruction, no STOP checkpoint
 let mut c=cpu(&p,identity,false).unwrap();assert_eq!(c.state(),State::Stop);assert_eq!(c.retain_status().unwrap().restored_generation,Some(3));
 assert_eq!(read(&c,"Count"),Value::DInt(13));assert_eq!(read(&c,"DbSaved"),Value::Bool(true));assert_eq!(read(&c,"Scratch"),Value::DInt(7));assert_eq!(read(&c,"Output"),Value::Bool(false));
 c.start().unwrap();c.run_once().unwrap();c.stop().unwrap();c.reset().unwrap();assert_eq!(read(&c,"Count"),Value::DInt(14));assert_eq!(read(&c,"Scratch"),Value::DInt(7));
}
#[test]fn torn_latest_falls_back_and_both_invalid_fail_closed(){
 let d=tempfile::tempdir().unwrap();let p=d.path().join("retain");let id=[2;32];
 let mut c=cpu(&p,id,false).unwrap();c.start().unwrap();c.run_once().unwrap();c.run_once().unwrap();drop(c);
 std::fs::write(slot(&p,0),b"torn checkpoint").unwrap();let mut c=cpu(&p,id,false).unwrap();assert_eq!(read(&c,"Count"),Value::DInt(11));assert!(c.retain_status().unwrap().recovered_previous);
 c.start().unwrap();c.run_once().unwrap();drop(c);assert_eq!(cpu(&p,id,false).unwrap().retain_status().unwrap().restored_generation,Some(2));
 std::fs::write(slot(&p,0),b"bad").unwrap();std::fs::write(slot(&p,1),b"bad").unwrap();assert!(cpu(&p,id,false).err().unwrap().contains("no valid"));
}
#[test]fn file_lock_schema_identity_and_faulted_scan(){
 let d=tempfile::tempdir().unwrap();let p=d.path().join("retain");let id=[3;32];
 let mut c=cpu(&p,id,false).unwrap();assert!(cpu(&p,id,false).is_err());c.start().unwrap();c.run_once().unwrap();drop(c);
 assert!(cpu(&p,[4;32],false).err().unwrap().contains("mismatch"));
 let mut c=cpu(&p,id,true).unwrap();c.start().unwrap();assert!(c.run_once().is_err());assert_eq!(c.state(),State::Fault);assert_eq!(read(&c,"Output"),Value::Bool(false));assert_eq!(c.retain_status().unwrap().generation,1);drop(c);
 let mut c=cpu(&p,id,false).unwrap();assert_eq!(read(&c,"Count"),Value::DInt(11));
 // Make the inactive destination a directory, so atomic replacement fails.
 std::fs::create_dir(slot(&p,0)).unwrap();c.start().unwrap();assert!(c.run_once().is_err());assert_eq!(c.state(),State::Fault);assert_eq!(read(&c,"Output"),Value::Bool(false));assert_eq!(c.retain_status().unwrap().generation,1);drop(c);
 std::fs::remove_dir(slot(&p,0)).unwrap();assert_eq!(read(&cpu(&p,id,false).unwrap(),"Count"),Value::DInt(11));
}
#[test]fn safety_areas_cannot_be_retained(){
 let mut m=Memory::default();for (name,area) in [("I",Area::Input),("Q",Area::Output),("L",Area::Local),("System.CycleTime",Area::Marker)]{let id=m.declare(name,area,None,Value::Bool(false)).unwrap();assert!(m.set_retain(id,true).is_err());}assert_eq!(m.retained_count(),0);
}
