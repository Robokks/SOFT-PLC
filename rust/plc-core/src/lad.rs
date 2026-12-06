//! Graphical LAD directed acyclic power-flow networks lowered to typed VM operations.
use crate::{memory::{Memory,Result,TagId,Value},operations::{BitOp,Arithmetic,Compare},vm::{Op,Vm,TimerKind,StatefulKind}};
#[derive(Clone,Copy,Debug)]
pub enum Node {
    Rail,
    Contact { from:usize, tag:TagId, normally_closed:bool },
    EdgeContact { from:usize, tag:TagId, falling:bool },
    Join { left:usize,right:usize },
    Compare { from:usize,a:Operand,b:Operand,op:Compare },
    Math { from:usize,a:Operand,b:Operand,op:Arithmetic,out:TagId },
    Timer { from:usize,kind:TimerKind,preset:Operand,q:Option<TagId>,et:Option<TagId> },
    Counter { from:usize,down:bool,control:Operand,preset:Operand,q:Option<TagId>,cv:Option<TagId> },
    Latch { from:usize,reset:Operand,reset_dominant:bool,q:Option<TagId> },
    Edge { from:usize,falling:bool,q:Option<TagId> },
}
#[derive(Clone,Copy,Debug)]
pub enum Operand { Tag(TagId), Bool(bool), Int(i16), DInt(i32), Real(f32), LReal(f64), Time(i64) }
#[derive(Clone,Copy,Debug)]
pub enum CoilKind { Normal, Negated, Set, Reset }
#[derive(Clone,Copy,Debug)]
pub struct Coil { pub from:usize,pub tag:TagId,pub kind:CoilKind }
pub struct Network { pub nodes:Vec<Node>,pub coils:Vec<Coil> }
/// Nodes are indexed in topological order; each network samples contacts before coils.
/// Networks execute in supplied order. Invalid edges and non-BOOL tags are rejected.
pub fn compile(networks:&[Network],memory:&Memory,budget:usize)->Result<Vm>{
    let mut code=Vec::new();let mut regs=vec![Value::Bool(true),Value::Bool(false)];let mut timers=Vec::new();let mut states=Vec::new();
    fn reg(regs:&mut Vec<Value>)->Result<usize>{typed(regs,Value::Bool(false))}
    fn typed(regs:&mut Vec<Value>,v:Value)->Result<usize>{
        if regs.len()>=100_000{return Err("LAD register limit".into());}
        let i=regs.len();regs.push(v);Ok(i)
    }
    fn emit(code:&mut Vec<Op>,op:Op)->Result<()>{
        if code.len()>=100_000{return Err("LAD instruction limit".into());}
        code.push(op);Ok(())
    }
    fn operand(o:Operand,m:&Memory,regs:&mut Vec<Value>,code:&mut Vec<Op>)->Result<usize>{
        let v=match o{Operand::Tag(tag)=>{let i=typed(regs,m.read(tag)?.zero())?;emit(code,Op::Load{dst:i,tag})?;return Ok(i);},Operand::Bool(x)=>Value::Bool(x),Operand::Int(x)=>Value::Int(x),Operand::DInt(x)=>Value::DInt(x),Operand::Real(x)=>Value::Real(x),Operand::LReal(x)=>Value::LReal(x),Operand::Time(x)=>Value::Time(x)};
        typed(regs,v)
    }
    fn store(code:&mut Vec<Op>,tag:Option<TagId>,src:usize)->Result<()>{if let Some(tag)=tag{emit(code,Op::Store{tag,src})?;}Ok(())}
    for n in networks{
        if n.nodes.is_empty()||n.nodes.len()>100_000||n.coils.len()>100_000{return Err("invalid LAD network size".into());}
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
                Node::EdgeContact{from,tag,falling}=>{
                    let a=source(from)?;let b=reg(&mut regs)?;let pulse=reg(&mut regs)?;let dst=reg(&mut regs)?;
                    emit(&mut code,Op::Load{dst:b,tag})?;
                    let instance=states.len();states.push(if falling{StatefulKind::Falling}else{StatefulKind::Rising});
                    emit(&mut code,Op::Edge{instance,input:b,q:pulse})?;
                    emit(&mut code,Op::Bits{dst,a,b:pulse,op:BitOp::And})?;dst
                },
                Node::Join{left,right}=>{
                    let (a,b)=(source(left)?,source(right)?);
                    let dst=reg(&mut regs)?;
                    emit(&mut code,Op::Bits{dst,a,b,op:BitOp::Or})?;dst
                },
                Node::Compare{from,a,b,op}=>{
                    let input=source(from)?;let a=operand(a,memory,&mut regs,&mut code)?;let b=operand(b,memory,&mut regs,&mut code)?;
                    let cmp=reg(&mut regs)?;let dst=reg(&mut regs)?;
                    emit(&mut code,Op::Compare{dst:cmp,a,b,op})?;emit(&mut code,Op::Bits{dst,a:input,b:cmp,op:BitOp::And})?;dst
                },
                Node::Math{from,a,b,op,out}=>{
                    let input=source(from)?;let a=operand(a,memory,&mut regs,&mut code)?;let b=operand(b,memory,&mut regs,&mut code)?;
                    let dst=typed(&mut regs,memory.read(out)?.zero())?;
                    let target=code.len()+3;emit(&mut code,Op::JumpFalse{cond:input,target})?;
                    emit(&mut code,Op::Arithmetic{dst,a,b,op})?;emit(&mut code,Op::Store{tag:out,src:dst})?;input
                },
                Node::Timer{from,kind,preset,q,et}=>{
                    let input=source(from)?;let preset=operand(preset,memory,&mut regs,&mut code)?;
                    let qr=reg(&mut regs)?;let er=typed(&mut regs,Value::Time(0))?;
                    let instance=timers.len();timers.push(kind);
                    emit(&mut code,Op::Timer{instance,input,preset,q:qr,et:er})?;store(&mut code,q,qr)?;store(&mut code,et,er)?;qr
                },
                Node::Counter{from,down,control,preset,q,cv}=>{
                    let input=source(from)?;let control=operand(control,memory,&mut regs,&mut code)?;let preset=operand(preset,memory,&mut regs,&mut code)?;
                    let qr=reg(&mut regs)?;let cr=typed(&mut regs,Value::DInt(0))?;
                    let instance=states.len();states.push(if down{StatefulKind::Ctd}else{StatefulKind::Ctu});
                    emit(&mut code,Op::Counter{instance,input,control,preset,q:qr,cv:cr})?;store(&mut code,q,qr)?;store(&mut code,cv,cr)?;qr
                },
                Node::Latch{from,reset,reset_dominant,q}=>{
                    let set=source(from)?;let reset=operand(reset,memory,&mut regs,&mut code)?;let qr=reg(&mut regs)?;
                    let instance=states.len();states.push(if reset_dominant{StatefulKind::Rs}else{StatefulKind::Sr});
                    emit(&mut code,Op::Latch{instance,set,reset,q:qr})?;store(&mut code,q,qr)?;qr
                },
                Node::Edge{from,falling,q}=>{
                    let input=source(from)?;let qr=reg(&mut regs)?;let instance=states.len();states.push(if falling{StatefulKind::Falling}else{StatefulKind::Rising});
                    emit(&mut code,Op::Edge{instance,input,q:qr})?;store(&mut code,q,qr)?;qr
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
    Vm::with_stateful(code,regs,memory,budget,timers,states)
}

/// Parse graphical networks from JSON, including legacy Studio branches/coils and nested
/// series/parallel groups. Node identity is its source position; FB instances belong to
/// their node and persist across scans. No silent acceptance of unsupported fields.
pub fn parse_json(source:&str,memory:&Memory)->Result<Vec<Network>>{
    use serde_json::Value as J;
    if source.len()>1_000_000{return Err("LAD JSON too large".into());}
    let root:J=serde_json::from_str(source).map_err(|e|e.to_string())?;
    let nets=root.as_array().ok_or("expected LAD network array")?;
    if nets.is_empty()||nets.len()>1000{return Err("invalid LAD network count".into());}
    fn fields(v:&J,allowed:&[&str])->Result<()>{let o=v.as_object().ok_or("expected LAD object")?;if o.keys().any(|k|!allowed.contains(&k.as_str())){return Err("unsupported LAD field".into());}Ok(())}
    fn tag(v:&J,m:&Memory)->Result<TagId>{let n=v.as_str().ok_or("expected LAD tag name")?;m.find(n).ok_or_else(||format!("unknown LAD tag {n}"))}
    fn optional(v:&J,m:&Memory)->Result<Option<TagId>>{if v.is_null(){Ok(None)}else{Ok(Some(tag(v,m)?))}}
    fn operand(v:&J,m:&Memory)->Result<Operand>{
        if v.is_string(){return Ok(Operand::Tag(tag(v,m)?));}
        if let Some(b)=v.as_bool(){return Ok(Operand::Bool(b));}
        if let Some(i)=v.as_i64(){return Ok(Operand::DInt(i32::try_from(i).map_err(|_|"DINT literal range")?));}
        fields(v,&["type","value"])?;
        let t=v["type"].as_str().ok_or("expected operand type")?;
        let val=&v["value"];
        match t.to_ascii_uppercase().as_str(){
            "INT"=>Ok(Operand::Int(i16::try_from(val.as_i64().ok_or("INT literal")?).map_err(|_|"INT range")?)),
            "DINT"=>Ok(Operand::DInt(i32::try_from(val.as_i64().ok_or("DINT literal")?).map_err(|_|"DINT range")?)),
            "REAL"=>{let x=val.as_f64().ok_or("REAL literal")? as f32;if !x.is_finite(){return Err("REAL range".into());}Ok(Operand::Real(x))},
            "LREAL"=>Ok(Operand::LReal(val.as_f64().filter(|v|v.is_finite()).ok_or("LREAL literal")?)),
            "TIME"=>Ok(Operand::Time(val.as_i64().filter(|v|*v>=0).ok_or("TIME milliseconds")?)),
            _=>Err("unsupported LAD literal type".into())
        }
    }
    fn push(nodes:&mut Vec<Node>,node:Node)->Result<usize>{if nodes.len()>=100_000{return Err("LAD node limit".into());}let i=nodes.len();nodes.push(node);Ok(i)}
    fn series(row:&J,mut from:usize,nodes:&mut Vec<Node>,m:&Memory,depth:usize)->Result<usize>{
        if depth>32{return Err("LAD nesting limit".into());}
        let items=row.as_array().ok_or("expected LAD series array")?;
        if items.len()>1000{return Err("LAD series limit".into());}
        for v in items{
            if v.get("parallel").is_some(){fields(v,&["parallel"])?;from=parallel(&v["parallel"],from,nodes,m,depth+1)?;continue;}
            if v.get("series").is_some(){fields(v,&["series"])?;from=series(&v["series"],from,nodes,m,depth+1)?;continue;}
            let kind=v.get("kind").map(|x|x.as_str().ok_or("invalid LAD kind")).transpose()?.unwrap_or("contact");
            let node=match kind.to_ascii_uppercase().as_str(){
                "CONTACT"=>{fields(v,&["kind","tag","nc"])?;Node::Contact{from,tag:tag(&v["tag"],m)?,normally_closed:v.get("nc").map(|x|x.as_bool().ok_or("invalid NC flag")).transpose()?.unwrap_or(false)}},
                "P"|"N"=>{fields(v,&["kind","tag"])?;Node::EdgeContact{from,tag:tag(&v["tag"],m)?,falling:kind.eq_ignore_ascii_case("N")}},
                "EQ"|"NE"|"LT"|"LE"|"GT"|"GE"=>{fields(v,&["kind","a","b"])?;let op=match kind.to_ascii_uppercase().as_str(){"EQ"=>Compare::Eq,"NE"=>Compare::Ne,"LT"=>Compare::Lt,"LE"=>Compare::Le,"GT"=>Compare::Gt,_=>Compare::Ge};Node::Compare{from,a:operand(&v["a"],m)?,b:operand(&v["b"],m)?,op}},
                "ADD"|"SUB"|"MUL"|"DIV"|"MOD"=>{fields(v,&["kind","a","b","out"])?;let op=match kind.to_ascii_uppercase().as_str(){"ADD"=>Arithmetic::Add,"SUB"=>Arithmetic::Sub,"MUL"=>Arithmetic::Mul,"DIV"=>Arithmetic::Div,_=>Arithmetic::Mod};Node::Math{from,a:operand(&v["a"],m)?,b:operand(&v["b"],m)?,op,out:tag(&v["out"],m)?}},
                "TON"|"TOF"|"TP"=>{fields(v,&["kind","pt","q","et"])?;Node::Timer{from,kind:match kind.to_ascii_uppercase().as_str(){"TON"=>TimerKind::Ton,"TOF"=>TimerKind::Tof,_=>TimerKind::Tp},preset:operand(&v["pt"],m)?,q:optional(&v["q"],m)?,et:optional(&v["et"],m)?}},
                "CTU"|"CTD"=>{fields(v,&["kind","control","pv","q","cv"])?;Node::Counter{from,down:kind.eq_ignore_ascii_case("CTD"),control:operand(&v["control"],m)?,preset:operand(&v["pv"],m)?,q:optional(&v["q"],m)?,cv:optional(&v["cv"],m)?}},
                "SR"|"RS"=>{fields(v,&["kind","reset","q"])?;Node::Latch{from,reset:operand(&v["reset"],m)?,reset_dominant:kind.eq_ignore_ascii_case("RS"),q:optional(&v["q"],m)?}},
                "R_TRIG"|"F_TRIG"=>{fields(v,&["kind","q"])?;Node::Edge{from,falling:kind.eq_ignore_ascii_case("F_TRIG"),q:optional(&v["q"],m)?}},
                _=>return Err(format!("unsupported LAD element {kind}"))
            };from=push(nodes,node)?;
        }Ok(from)
    }
    fn parallel(v:&J,from:usize,nodes:&mut Vec<Node>,m:&Memory,depth:usize)->Result<usize>{
        if depth>32{return Err("LAD nesting limit".into());}
        let rows=v.as_array().ok_or("expected parallel branches")?;if rows.is_empty()||rows.len()>32{return Err("invalid LAD branch count".into());}
        let mut joined=None;for row in rows{let end=series(row,from,nodes,m,depth+1)?;joined=Some(if let Some(left)=joined{push(nodes,Node::Join{left,right:end})?}else{end});}joined.ok_or("empty branches".into())
    }
    let mut result=Vec::new();
    for n in nets{
        fields(n,&["language","title","branches","coils"])?;
        if let Some(l)=n.get("language"){if !l.as_str().is_some_and(|s|s.eq_ignore_ascii_case("LAD")||s.eq_ignore_ascii_case("LADDER")){return Err("non-LAD network".into());}}
        let mut nodes=vec![Node::Rail];let end=parallel(&n["branches"],0,&mut nodes,memory,0)?;
        let empty=Vec::new();let coils=n.get("coils").map(|v|v.as_array().ok_or("invalid LAD coils")).transpose()?.unwrap_or(&empty);
        if coils.len()>1000{return Err("LAD coil limit".into());}
        let mut out=Vec::new();
        for c in coils{fields(c,&["tag","mode"])?;let kind=match c.get("mode").map(|v|v.as_str().ok_or("invalid coil mode")).transpose()?.unwrap_or("coil"){"coil"|"normal"=>CoilKind::Normal,"negated"=>CoilKind::Negated,"set"=>CoilKind::Set,"reset"=>CoilKind::Reset,_=>return Err("unsupported coil mode".into())};out.push(Coil{from:end,tag:tag(&c["tag"],memory)?,kind});}
        if out.is_empty()&&!nodes.iter().any(|n|matches!(n,Node::Math{..}|Node::Timer{..}|Node::Counter{..}|Node::Latch{..}|Node::Edge{..})){return Err("LAD network has no outputs or blocks".into());}
        result.push(Network{nodes,coils:out});
    }Ok(result)
}
pub fn compile_json(source:&str,memory:&Memory,budget:usize)->Result<Vm>{compile(&parse_json(source,memory)?,memory,budget)}
