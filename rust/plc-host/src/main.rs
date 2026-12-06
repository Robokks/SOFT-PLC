use softplc_host::{Project,parse_input,put,diagnostics,snapshot};
use std::{path::Path,sync::{Arc,atomic::{AtomicBool,Ordering}}};
fn main()->Result<(),String>{
 let mut args=std::env::args().skip(1);let path=args.next().ok_or("Usage: softplc-runtime PROJECT.json [--scans N] [--input NAME=VALUE] [--core N] [--io CONFIG.json] [--allow-external true]")?;
 if path=="--version"{println!("SOFT PLC runtime ABI 1.0");return Ok(());}
 let mut scans=0u64;let mut inputs=Vec::new();let mut affinity=softplc_platform::Config::default();let mut io=None;let mut external=false;
 while let Some(a)=args.next(){let v=args.next().ok_or("missing option value")?;match a.as_str(){
 "--scans"=>scans=v.parse().map_err(|_|"invalid scan count")?,
 "--input"=>{let(n,value)=v.split_once('=').ok_or("expected NAME=VALUE")?;inputs.push((n.to_owned(),value.to_owned()));},
 "--core"=>affinity.core=Some(v.parse().map_err(|_|"invalid core")?),
 "--io"=>io=Some(v),
 "--allow-external"=>{if v!="true"{return Err("external opt-in must be true".into());}external=true;},
 _=>return Err(format!("unknown option {a}"))
 }}
 let project=Project::load(Path::new(&path))?;
 if let Some(path)=io{
  if !inputs.is_empty(){return Err("virtual input overrides cannot be combined with network I/O".into());}
  return connected(&project,Path::new(&path),external,scans,affinity);
 }
 if external{return Err("--allow-external requires --io".into());}
 let mut cpu=project.compile()?;
 for (name,v) in inputs{let old=softplc_host::get(&cpu,&name)?;let v=parse_input(old,&v)?;put(&mut cpu,&name,v)?;}
 let running=Arc::new(AtomicBool::new(true));let flag=running.clone();ctrlc::set_handler(move||flag.store(false,Ordering::Release)).map_err(|e|e.to_string())?;
 let guard=softplc_platform::Guard::apply(affinity)?;
 cpu.start()?;let mut done=0;
 let result=(||->Result<(),String>{while running.load(Ordering::Acquire)&&(scans==0||done<scans){cpu.tick()?;done+=1;}Ok(())})();
 // Capture output before STOP zeroes it; no physical I/O is connected.
 println!("{}",serde_json::json!({"diagnostics":diagnostics(&cpu),"tags":snapshot(&cpu)}));
 let stop=cpu.stop();let restore=guard.restore();result?;stop?;restore?;Ok(())
}

fn connected(project:&Project,path:&Path,external:bool,scans:u64,affinity:softplc_platform::Config)->Result<(),String>{
 use softplc_host::connected::{Config,Connected};
 let config=Config::load(path)?;
 let running=Arc::new(AtomicBool::new(true));let flag=running.clone();ctrlc::set_handler(move||flag.store(false,Ordering::Release)).map_err(|e|e.to_string())?;
 // Workers are created before applying scan-thread affinity, so their
 // inherited masks are not restricted to the scan core.
 let mut c=Connected::build(project,&config,external)?;
 for e in &c.endpoints{eprintln!("{} {:?} {:?}: {:?}",e.name,e.protocol,e.role,e.address);}
 let guard=softplc_platform::Guard::apply(affinity)?;
 c.cpu.start()?;let mut done=0;
 let result=(||->Result<(),String>{while running.load(Ordering::Acquire)&&(scans==0||done<scans){c.cpu.tick()?;done+=1;}Ok(())})();
 let final_image=serde_json::json!({"diagnostics":diagnostics(&c.cpu),"tags":snapshot(&c.cpu)});
 // Restore scan affinity before waiting for network worker shutdown.
 let restore=guard.restore();let stop=c.shutdown();
 println!("{final_image}");result?;restore?;stop?;Ok(())
}
