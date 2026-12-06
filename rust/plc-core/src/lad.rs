//! Graphical LAD directed acyclic power-flow networks lowered to typed VM operations.
use crate::{memory::{Memory,Result,TagId,Value},operations::BitOp,vm::{Op,Vm}};
#[derive(Clone,Copy,Debug)]
pub enum Node {
    Rail,
    Contact { from:usize, tag:TagId, normally_closed:bool },
    Join { left:usize,right:usize },
}
#[derive(Clone,Copy,Debug)]
pub enum CoilKind { Normal, Negated, Set, Reset }
#[derive(Clone,Copy,Debug)]
pub struct Coil { pub from:usize,pub tag:TagId,pub kind:CoilKind }
pub struct Network { pub nodes:Vec<Node>,pub coils:Vec<Coil> }
/// Nodes are indexed in topological order; each network samples contacts before coils.
/// Networks execute in supplied order. Invalid edges and non-BOOL tags are rejected.
pub fn compile(networks:&[Network],memory:&Memory,budget:usize)->Result<Vm>{
    let mut code=Vec::new();let mut regs=vec![Value::Bool(true),Value::Bool(false)];
    fn reg(regs:&mut Vec<Value>)->Result<usize>{
        if regs.len()>=100_000{return Err("LAD register limit".into());}
        let i=regs.len();regs.push(Value::Bool(false));Ok(i)
    }
    fn emit(code:&mut Vec<Op>,op:Op)->Result<()>{
        if code.len()>=100_000{return Err("LAD instruction limit".into());}
        code.push(op);Ok(())
    }
    for n in networks{
        if n.nodes.is_empty()||n.nodes.len()>100_000||n.coils.is_empty()||n.coils.len()>100_000{return Err("invalid LAD network size".into());}
        let mut power=Vec::with_capacity(n.nodes.len());
        for node in &n.nodes{
            let source=|i:usize|power.get(i).copied().ok_or_else(||String::from("LAD edge must reference an earlier node"));
            let dst=match *node{
                Node::Rail=>0,
                Node::Contact{from,tag,normally_closed}=>{
                    let a=source(from)?;
                    let b=reg(&mut regs)?;
                    emit(&mut code,Op::Load{dst:b,tag})?;
                    if normally_closed{emit(&mut code,Op::Not{dst:b,src:b})?;}
                    let dst=reg(&mut regs)?;
                    emit(&mut code,Op::Bits{dst,a,b,op:BitOp::And})?;dst
                },
                Node::Join{left,right}=>{
                    let (a,b)=(source(left)?,source(right)?);
                    let dst=reg(&mut regs)?;
                    emit(&mut code,Op::Bits{dst,a,b,op:BitOp::Or})?;dst
                },
            };power.push(dst);
        }
        for coil in &n.coils{
            let src=*power.get(coil.from).ok_or("invalid LAD coil edge")?;
            match coil.kind{
                CoilKind::Normal=>emit(&mut code,Op::Store{tag:coil.tag,src})?,
                CoilKind::Negated=>{
                    let dst=reg(&mut regs)?;
                    emit(&mut code,Op::Not{dst,src})?;
                    emit(&mut code,Op::Store{tag:coil.tag,src:dst})?;
                },
                CoilKind::Set|CoilKind::Reset=>{
                    let target=code.len()+2;
                    emit(&mut code,Op::JumpFalse{cond:src,target})?;
                    emit(&mut code,Op::Store{tag:coil.tag,src:if matches!(coil.kind,CoilKind::Set){0}else{1}})?;
                },
            }
        }
    }
    emit(&mut code,Op::Halt)?;
    Vm::new(code,regs,memory,budget)
}
