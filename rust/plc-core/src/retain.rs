//! Synchronous, two-generation durable checkpoints. No physical outputs or
//! temporary execution state are stored. One live owner per checkpoint base.
use crate::memory::{Memory,Result,TagId,Value};
use serde::{Serialize,Deserialize};
use sha2::{Digest,Sha256};
use std::{fs::{self,File,OpenOptions},io::{Read,Write},path::{Path,PathBuf}};
const MAX:usize=16*1024*1024;
const MAGIC:&[u8;8]=b"SPLCRET1";
pub fn digest(bytes:&[u8])->[u8;32]{Sha256::digest(bytes).into()}
pub fn digest_file(path:&Path)->Result<[u8;32]>{
 let mut file=File::open(path).map_err(|e|format!("retain import identity: {e}"))?;
 let mut hash=Sha256::new();let mut buf=[0u8;65536];let mut total=0usize;
 loop{let n=file.read(&mut buf).map_err(|e|e.to_string())?;if n==0{break;}total+=n;if total>256*1024*1024{return Err("retain import identity size limit".into());}hash.update(&buf[..n]);}
 Ok(hash.finalize().into())
}
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Checkpoint{version:u32,identity:[u8;32],schema:[u8;32],generation:u64,values:Vec<Value>}
#[derive(Clone,Copy,Debug,Serialize)]
pub struct Status{pub retained_tags:usize,pub generation:u64,pub restored_generation:Option<u64>,pub recovered_previous:bool}
pub struct Store{_lock:File,paths:[PathBuf;2],ids:Vec<TagId>,identity:[u8;32],schema:[u8;32],generation:u64,restored:Option<u64>,recovered:bool,last:Vec<Value>}
fn sibling(base:&Path,suffix:&str)->PathBuf{let mut n=base.as_os_str().to_os_string();n.push(suffix);PathBuf::from(n)}
enum ReadSlot{Missing,Invalid,Valid(Checkpoint)}
fn read_slot(path:&Path)->Result<ReadSlot>{
 let f=match File::open(path){Ok(f)=>f,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(ReadSlot::Missing),Err(e)=>return Err(format!("retain read: {e}"))};
 let mut b=Vec::new();f.take(MAX as u64+1).read_to_end(&mut b).map_err(|e|format!("retain read: {e}"))?;
 if b.len()<40||b.len()>MAX||&b[..8]!=MAGIC||digest(&b[40..]).as_slice()!=&b[8..40]{return Ok(ReadSlot::Invalid);}
 match serde_json::from_slice::<Checkpoint>(&b[40..]){
  Ok(c) if c.version==1&&c.generation>0=>Ok(ReadSlot::Valid(c)),_=>Ok(ReadSlot::Invalid)
 }
}
fn changes(ids:&[TagId],values:&[Value])->Result<Vec<(TagId,Value)>>{
 if ids.len()!=values.len(){return Err("retain value count mismatch".into());}
 Ok(ids.iter().copied().zip(values.iter().cloned()).collect())
}
impl Store{
 pub fn open(path:&Path,identity:[u8;32],m:&mut Memory)->Result<Self>{
  let name=path.file_name().ok_or("invalid checkpoint base path")?;
  let dir=path.parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or(Path::new("."));
  let base=fs::canonicalize(dir).map_err(|e|format!("retain directory: {e}"))?.join(name);
  let lock=OpenOptions::new().read(true).write(true).create(true).truncate(false).open(sibling(&base,".lock")).map_err(|e|format!("retain lock: {e}"))?;
  fs2::FileExt::try_lock_exclusive(&lock).map_err(|e|format!("retain checkpoint already owned or lock failed: {e}"))?;
  let ids=m.retained_ids();if ids.is_empty()||ids.len()>100000{return Err("retain requires 1..100000 marked tags".into());}
  let schema=digest(&m.retain_schema(&ids)?);
  let paths=[sibling(&base,".0"),sibling(&base,".1")];
  let mut newest:Option<Checkpoint>=None;let mut invalid=false;
  for (slot,p) in paths.iter().enumerate(){match read_slot(p)?{
   ReadSlot::Missing=>{},ReadSlot::Invalid=>invalid=true,ReadSlot::Valid(c)=>{
    // A checksum-valid foreign file is a configuration mismatch, not
    // a torn write. Never silently restore a different project/schema.
    if c.identity!=identity||c.schema!=schema{return Err("retain project/schema mismatch; use a new checkpoint base".into());}
    if c.generation%2!=slot as u64{return Err("retain slot generation mismatch".into());}
    let mut staged=m.clone();
    if changes(&ids,&c.values).and_then(|v|staged.write_batch(&v)).is_err(){invalid=true;continue;}
    if newest.as_ref().is_none_or(|n|c.generation>n.generation){newest=Some(c);}
   }
  }}
  if newest.is_none()&&invalid{return Err("no valid retain checkpoint; explicit operator recovery required".into());}
  let (generation,restored,last)=if let Some(c)=newest{m.write_batch(&changes(&ids,&c.values)?)?;(c.generation,Some(c.generation),c.values)}else{(0,None,ids.iter().map(|&id|m.read(id).cloned()).collect::<Result<Vec<_>>>()?)};
  Ok(Self{_lock:lock,paths,ids,identity,schema,generation,restored,recovered:invalid,last})
 }
 pub fn status(&self)->Status{Status{retained_tags:self.ids.len(),generation:self.generation,restored_generation:self.restored,recovered_previous:self.recovered}}
 pub fn restore_cached(&self,m:&mut Memory)->Result<()>{m.write_batch(&changes(&self.ids,&self.last)?)}
 pub fn save(&mut self,m:&Memory)->Result<()>{
  let generation=self.generation.checked_add(1).ok_or("retain generation exhausted")?;
  let values=self.ids.iter().map(|&id|m.read(id).cloned()).collect::<Result<Vec<_>>>()?;
  let c=Checkpoint{version:1,identity:self.identity,schema:self.schema,generation,values};
  let b=serde_json::to_vec(&c).map_err(|e|e.to_string())?;
  if b.len()>MAX-40{return Err("retain checkpoint size limit".into());}
  let path=&self.paths[(generation%2)as usize];let dir=path.parent().ok_or("retain directory missing")?;
  // Same-directory temp, durable content, atomic replacement of only the
  // inactive slot. The other generation is never removed during this save.
  let mut f=tempfile::NamedTempFile::new_in(dir).map_err(|e|format!("retain temporary file: {e}"))?;
  f.write_all(MAGIC).and_then(|_|f.write_all(&digest(&b))).and_then(|_|f.write_all(&b)).and_then(|_|f.as_file().sync_all()).map_err(|e|format!("retain sync: {e}"))?;
  f.persist(path).map_err(|e|format!("retain atomic replace: {e}"))?;
  #[cfg(unix)]
  File::open(dir).and_then(|d|d.sync_all()).map_err(|e|format!("retain directory sync: {e}"))?;
  self.generation=generation;self.last=c.values;Ok(())
 }
}
