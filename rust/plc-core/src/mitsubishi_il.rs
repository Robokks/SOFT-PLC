//! Mitsubishi boolean instruction list lowered to the shared typed VM.
//! Symbolic devices must be declared in project memory. MC zones gate logic,
//! normal outputs turn off, SET/RST retain, pulse history observes gated power.
use crate::{memory::{Memory,Result,Value},operations::BitOp,vm::{Op,Vm,StatefulKind}};
pub fn compile(source:&str,m:&Memory,budget:usize)->Result<Vm>{
 if source.len()>1_000_000{return Err("IL source limit".into());}
 let mut code=Vec::new();let mut regs=vec![Value::Bool(true),Value::Bool(false),Value::Bool(false),Value::Bool(false),Value::Bool(false)];
 let mut states=Vec::new();let mut zones:Vec<(usize,usize)>=Vec::new();let mut active=false;let mut ended=false;
 // Registers: 0 true, 1 false, 2 accumulator, 3 operand, 4 temporary.
 for (line_no,line) in source.lines().enumerate(){
  let line=line.split("//").next().unwrap_or("").split(';').next().unwrap_or("").trim();
  if line.is_empty(){continue;}
  let err=|s:&str|format!("IL line {}: {s}",line_no+1);
  if ended{return Err(err("instruction after END"));}
  let mut words=line.split_whitespace();let mn=words.next().unwrap().to_ascii_uppercase();let args:Vec<_>=words.collect();
  let gate=zones.last().map(|x|x.1).unwrap_or(0);
  let tag=|name:&str|m.find(name).ok_or_else(||err("unknown device"));
  match mn.as_str(){
   "LD"|"LDI"|"AND"|"ANI"|"OR"|"ORI"=>{
    if args.len()!=1{return Err(err("expected one device"));}
    let load=mn=="LD"||mn=="LDI";if !load&&!active{return Err(err("logic before LD"));}
    code.push(Op::Load{dst:3,tag:tag(args[0])?});
    if matches!(mn.as_str(),"LDI"|"ANI"|"ORI"){code.push(Op::Not{dst:3,src:3});}
    if load{code.push(Op::Copy{dst:2,src:3});active=true;}
    else{code.push(Op::Bits{dst:2,a:2,b:3,op:if mn.starts_with("OR"){BitOp::Or}else{BitOp::And}});}
    code.push(Op::Bits{dst:2,a:2,b:gate,op:BitOp::And});
   },
   "OUT"|"SET"|"RST"|"PLS"|"PLF"=>{
    if !active||args.len()!=1{return Err(err("output requires LD and one device"));}
    let tag=tag(args[0])?;
    match mn.as_str(){
     "OUT"=>code.push(Op::Store{tag,src:2}),
     "SET"|"RST"=>{code.push(Op::Load{dst:3,tag});if mn=="RST"{code.push(Op::Not{dst:4,src:2});}code.push(Op::Bits{dst:4,a:3,b:if mn=="RST"{4}else{2},op:if mn=="RST"{BitOp::And}else{BitOp::Or}});code.push(Op::Store{tag,src:4});},
     _=>{let instance=states.len();states.push(if mn=="PLS"{StatefulKind::Rising}else{StatefulKind::Falling});code.push(Op::Edge{instance,input:2,q:4});code.push(Op::Bits{dst:4,a:4,b:gate,op:BitOp::And});code.push(Op::Store{tag,src:4});}
    }
   },
   "MC"=>{
    if !active||args.len()!=2{return Err(err("MC requires LD, nesting level and device"));}
    let level=args[0].strip_prefix('N').and_then(|s|s.parse::<usize>().ok()).ok_or_else(||err("invalid MC level"))?;
    if level!=zones.len()||level>=8{return Err(err("MC levels must nest N0 through N7"));}
    let r=regs.len();regs.push(Value::Bool(false));code.push(Op::Copy{dst:r,src:2});code.push(Op::Store{tag:tag(args[1])?,src:r});zones.push((level,r));active=false;
   },
   "MCR"=>{
    if args.len()!=1{return Err(err("MCR requires nesting level"));}
    let level=args[0].strip_prefix('N').and_then(|s|s.parse::<usize>().ok()).ok_or_else(||err("invalid MCR level"))?;
    if zones.last().map(|x|x.0)!=Some(level){return Err(err("MCR must close innermost MC"));}
    zones.pop();active=false;
   },
   "NOP"=>{if !args.is_empty(){return Err(err("unexpected NOP operand"));}},
   "END"=>{if !args.is_empty()||!zones.is_empty(){return Err(err("invalid END or unclosed MC"));}ended=true;},
   _=>return Err(err("unsupported Mitsubishi instruction"))
  }
  if code.len()>99_999||states.len()>100_000{return Err(err("IL instruction limit"));}
 }
 if !ended{return Err("IL requires END".into());}
 code.push(Op::Halt);Vm::with_stateful(code,regs,m,budget,vec![],states)
}
