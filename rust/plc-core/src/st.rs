//! Bounded initial ST/SCL statement-body frontend, compiling to the shared VM.
//! Standard FB calls use explicit instance declarations supplied by the project loader.
use crate::{memory::{Memory,Result,Value},operations::{Arithmetic,BitOp,Compare},vm::{Op,Vm,TimerKind,StatefulKind}};
#[derive(Debug,Clone,PartialEq)]
enum Token { Word(String), Number(String), Symbol(&'static str), End }
fn lex(source:&str)->Result<Vec<Token>>{
    if source.len()>1_000_000{return Err("ST source too large".into());}
    let b=source.as_bytes();let mut i=0;let mut out=Vec::new();
    while i<b.len(){
        if b[i].is_ascii_whitespace(){i+=1;continue;}
        if b[i..].starts_with(b"//"){while i<b.len()&&b[i]!=b'\n'{i+=1;}continue;}
        if b[i..].starts_with(b"(*"){
            i+=2;while i<b.len()&&!b[i..].starts_with(b"*)"){
                if b[i..].starts_with(b"(*"){return Err("nested comment unsupported".into());}i+=1;
            }
            if i==b.len(){return Err("unterminated comment".into());}i+=2;continue;
        }
        let start=i;
        let t=if b[i].is_ascii_alphabetic()||b[i]==b'_'{
            i+=1;while i<b.len()&&(b[i].is_ascii_alphanumeric()||b[i]==b'_'||b[i]==b'.'){i+=1;}
            Token::Word(source[start..i].into())
        }else if b[i].is_ascii_digit(){
            i+=1;while i<b.len()&&b[i].is_ascii_digit(){i+=1;}
            if i<b.len()&&b[i]==b'.'{i+=1;while i<b.len()&&b[i].is_ascii_digit(){i+=1;}}
            Token::Number(source[start..i].into())
        }else{
            let mut found=None;
            for s in [":=","=>",",",":","<>","<=",">=",";","(",")","+","-","*","/","=","<",">","#"]{
                if b[i..].starts_with(s.as_bytes()){found=Some(s);break;}
            }
            let s=found.ok_or_else(||format!("unsupported ST character at byte {i}"))?;
            i+=s.len();Token::Symbol(s)
        };
        out.push(t);if out.len()>100_000{return Err("too many ST tokens".into());}
    }
    out.push(Token::End);Ok(out)
}
#[derive(Clone,Copy)]
enum Binary{Math(Arithmetic),Compare(Compare),Bits(BitOp)}
/// Standard FB type for a named, persistent instance.
#[derive(Clone,Copy,Debug)]
pub enum FbKind { Ton,Tof,Tp,Tonr,Ctu,Ctd,Ctud,RTrig,FTrig,Sr,Rs }
#[derive(Clone,Copy)]
struct Bound {kind:FbKind,index:usize}
impl FbKind {
    fn pins(self)->(&'static [&'static str], &'static [&'static str]){
        match self{
            Self::Ton|Self::Tof|Self::Tp=>(&["IN","PT"],&["Q","ET"]),
            Self::Tonr=>(&["IN","R","PT"],&["Q","ET"]),
            Self::Ctu=>(&["CU","R","PV"],&["Q","CV"]),
            Self::Ctd=>(&["CD","LD","PV"],&["Q","CV"]),
            Self::Ctud=>(&["CU","CD","R","LD","PV"],&["QU","QD","CV"]),
            Self::RTrig|Self::FTrig=>(&["CLK"],&["Q"]),
            Self::Sr|Self::Rs=>(&["S","R"],&["Q"]),
        }
    }
}
struct Parser<'a>{tokens:Vec<Token>,pos:usize,memory:&'a Memory,code:Vec<Op>,regs:Vec<Value>,instances:std::collections::HashMap<String,Bound>,loop_exits:Vec<Vec<usize>>}
impl Parser<'_>{
    fn token(&self)->&Token{&self.tokens[self.pos]}
    fn take(&mut self)->Token{let t=self.token().clone();if t!=Token::End{self.pos+=1;}t}
    fn word(&self,w:&str)->bool{matches!(self.token(),Token::Word(s) if s.eq_ignore_ascii_case(w))}
    fn eat_word(&mut self,w:&str)->bool{if self.word(w){self.take();true}else{false}}
    fn symbol(&mut self,s:&str)->bool{if matches!(self.token(),Token::Symbol(t) if *t==s){self.take();true}else{false}}
    fn expect_symbol(&mut self,s:&str)->Result<()>{if self.symbol(s){Ok(())}else{Err(format!("expected {s} at token {}",self.pos))}}
    fn expect_word(&mut self,w:&str)->Result<()>{if self.eat_word(w){Ok(())}else{Err(format!("expected {w} at token {}",self.pos))}}
    fn reg(&mut self,v:Value)->Result<usize>{
        if self.regs.len()>=100_000{return Err("ST register limit".into());}
        if matches!(v,Value::String(_)){return Err("STRING not supported in ST subset".into());}
        let n=self.regs.len();self.regs.push(v);Ok(n)
    }
    fn emit(&mut self,op:Op)->Result<usize>{
        if self.code.len()>=100_000{return Err("ST code limit".into());}
        let n=self.code.len();self.code.push(op);Ok(n)
    }
    fn patch(&mut self,i:usize,target:usize)->Result<()>{
        match &mut self.code[i]{Op::Jump{target:t}|Op::JumpFalse{target:t,..}=>{*t=target;Ok(())},_=>Err("internal ST branch error".into())}
    }
    fn binary(&self)->Option<(u8,Binary)>{
        use Arithmetic as A;use BitOp as B;use Compare as C;
        let (p,op)=match self.token(){
            Token::Word(s) if s.eq_ignore_ascii_case("OR")=>(1,Binary::Bits(B::Or)),
            Token::Word(s) if s.eq_ignore_ascii_case("XOR")=>(2,Binary::Bits(B::Xor)),
            Token::Word(s) if s.eq_ignore_ascii_case("AND")=>(3,Binary::Bits(B::And)),
            Token::Symbol("=")=>(4,Binary::Compare(C::Eq)),Token::Symbol("<>")=>(4,Binary::Compare(C::Ne)),
            Token::Symbol("<")=>(4,Binary::Compare(C::Lt)),Token::Symbol("<=")=>(4,Binary::Compare(C::Le)),
            Token::Symbol(">")=>(4,Binary::Compare(C::Gt)),Token::Symbol(">=")=>(4,Binary::Compare(C::Ge)),
            Token::Symbol("+")=>(5,Binary::Math(A::Add)),Token::Symbol("-")=>(5,Binary::Math(A::Sub)),
            Token::Symbol("*")=>(6,Binary::Math(A::Mul)),Token::Symbol("/")=>(6,Binary::Math(A::Div)),
            Token::Word(s) if s.eq_ignore_ascii_case("MOD")=>(6,Binary::Math(A::Mod)),
            _=>return None,
        };Some((p,op))
    }
    fn literal(&mut self,kind:&str,s:&str)->Result<usize>{
        let bad=||format!("invalid {kind} literal: {s}");
        let v=match kind{
            "BYTE"=>Value::Byte(s.parse().map_err(|_|bad())?),
            "INT"=>Value::Int(s.parse().map_err(|_|bad())?),
            "DINT"=>Value::DInt(s.parse().map_err(|_|bad())?),
            "REAL"=>{let x:f32=s.parse().map_err(|_|bad())?;if !x.is_finite(){return Err(bad());}Value::Real(x)},
            "LREAL"=>{let x:f64=s.parse().map_err(|_|bad())?;if !x.is_finite(){return Err(bad());}Value::LReal(x)},
            _=>return Err("unsupported typed ST literal".into()),
        };self.reg(v)
    }
    fn time_literal(&mut self)->Result<usize>{
        let Token::Number(n)=self.take() else{return Err("expected TIME magnitude".into());};
        let Token::Word(unit)=self.take() else{return Err("expected TIME unit".into());};
        let factor=match unit.to_ascii_lowercase().as_str(){"ms"=>1,"s"=>1000,"m"=>60000,"h"=>3600000,"d"=>86400000,_=>return Err("unsupported TIME unit".into())};
        let n:i64=n.parse().map_err(|_|"TIME requires integral magnitude")?;
        self.reg(Value::Time(n.checked_mul(factor).ok_or("TIME overflow")?))
    }
    fn prefix(&mut self,depth:usize)->Result<usize>{
        if depth>64{return Err("ST expression nesting limit".into());}
        if self.eat_word("NOT"){let src=self.prefix(depth+1)?;let dst=self.reg(self.regs[src].zero())?;self.emit(Op::Not{dst,src})?;return Ok(dst);}
        if self.symbol("-"){
            let src=self.prefix(depth+1)?;
            if !matches!(self.regs[src],Value::Int(_)|Value::DInt(_)|Value::Real(_)|Value::LReal(_)){return Err("invalid unary minus type".into());}
            let a=self.reg(self.regs[src].zero())?;let dst=self.reg(self.regs[src].zero())?;
            self.emit(Op::Arithmetic{dst,a,b:src,op:Arithmetic::Sub})?;return Ok(dst);
        }
        if self.symbol("("){let r=self.expr(1,depth+1)?;self.expect_symbol(")")?;return Ok(r);}
        match self.take(){
            Token::Number(s)=>self.literal(if s.contains('.'){"LREAL"}else{"DINT"},&s),
            Token::Word(s) if s.eq_ignore_ascii_case("TRUE")=>self.reg(Value::Bool(true)),
            Token::Word(s) if s.eq_ignore_ascii_case("FALSE")=>self.reg(Value::Bool(false)),
            Token::Word(s)=>{
                if self.symbol("#"){
                    if s.eq_ignore_ascii_case("T")||s.eq_ignore_ascii_case("TIME"){return self.time_literal();}
                    let negative=self.symbol("-");
                    let Token::Number(n)=self.take() else{return Err("expected typed numeric literal".into());};
                    let n=if negative{format!("-{n}")}else{n};return self.literal(&s.to_ascii_uppercase(),&n);
                }
                let tag=self.memory.find(&s).ok_or_else(||format!("unknown ST tag: {s}"))?;
                let dst=self.reg(self.memory.read(tag)?.zero())?;self.emit(Op::Load{dst,tag})?;Ok(dst)
            },
            _=>Err(format!("expected ST expression at token {}",self.pos)),
        }
    }
    fn expr(&mut self,min:u8,depth:usize)->Result<usize>{
        if depth>64{return Err("ST expression nesting limit".into());}
        let mut a=self.prefix(depth+1)?;
        while let Some((p,op))=self.binary(){
            if p<min{break;}self.take();let b=self.expr(p+1,depth+1)?;
            let dst=self.reg(match op{Binary::Compare(_)=>Value::Bool(false),_=>self.regs[a].zero()})?;
            self.emit(match op{Binary::Math(op)=>Op::Arithmetic{dst,a,b,op},Binary::Compare(op)=>Op::Compare{dst,a,b,op},Binary::Bits(op)=>Op::Bits{dst,a,b,op}})?;
            a=dst;
        }Ok(a)
    }
    fn statements(&mut self,depth:usize)->Result<()>{
        if depth>64{return Err("ST statement nesting limit".into());}
        while !matches!(self.token(),Token::End)&&!self.word("END_IF")&&!self.word("ELSE")&&!self.word("ELSIF")&&!self.word("END_WHILE")&&!self.word("UNTIL")&&!self.word("END_REPEAT")&&!self.word("END_FOR")&&!self.word("END_CASE")&&!matches!(self.token(),Token::Number(_)|Token::Symbol("-")){
            if self.symbol(";"){continue;}
            if self.eat_word("IF"){self.if_statement(depth+1)?;}
            else if self.eat_word("WHILE"){self.while_statement(depth+1)?;}
            else if self.eat_word("REPEAT"){self.repeat_statement(depth+1)?;}
            else if self.eat_word("FOR"){self.for_statement(depth+1)?;}
            else if self.eat_word("CASE"){self.case_statement(depth+1)?;}
            else if self.eat_word("EXIT"){
                self.expect_symbol(";")?;
                if self.loop_exits.is_empty(){return Err("EXIT outside loop".into());}
                let jump=self.emit(Op::Jump{target:0})?;
                self.loop_exits.last_mut().ok_or("EXIT outside loop")?.push(jump);
            }
            else if self.eat_word("RUNG"){self.rung_statement()?;}
            else{
                let Token::Word(name)=self.take() else{return Err("expected assignment or IF".into());};
                if self.symbol("("){self.call(&name)?;continue;}
                let tag=self.memory.find(&name).ok_or_else(||format!("unknown or unsupported ST statement: {name}"))?;
                self.expect_symbol(":=")?;let src=self.expr(1,0)?;self.expect_symbol(";")?;
                self.emit(Op::Store{tag,src})?;
            }
        }Ok(())
    }
    fn call(&mut self,name:&str)->Result<()>{
        let bound=*self.instances.get(name).ok_or_else(||format!("unknown FB instance: {name}"))?;
        let (inputs,outputs)=bound.kind.pins();
        let mut ins=vec![None;inputs.len()];
        let mut outs=vec![None;outputs.len()];
        if !self.symbol(")"){
            loop{
                let Token::Word(pin)=self.take() else{return Err("expected FB pin name".into());};
                if self.symbol(":="){
                    let i=inputs.iter().position(|x|x.eq_ignore_ascii_case(&pin)).ok_or("unknown FB input")?;
                    if ins[i].is_some(){return Err("duplicate FB input".into());}
                    ins[i]=Some(self.expr(1,0)?);
                }else if self.symbol("=>"){
                    let i=outputs.iter().position(|x|x.eq_ignore_ascii_case(&pin)).ok_or("unknown FB output")?;
                    if outs[i].is_some(){return Err("duplicate FB output".into());}
                    let Token::Word(tag)=self.take() else{return Err("expected FB output tag".into());};
                    let id=self.memory.find(&tag).ok_or("unknown FB output tag")?;
                    if outs.contains(&Some(id)){return Err("aliased FB outputs".into());}
                    outs[i]=Some(id);
                }else{return Err("expected := or => in FB call".into());}
                if self.symbol(")"){break;}self.expect_symbol(",")?;
            }
        }
        self.expect_symbol(";")?;
        let a=ins.into_iter().collect::<Option<Vec<_>>>().ok_or("missing required FB input")?;
        let mut o=Vec::new();
        for p in outputs{
            o.push(self.reg(match *p{"ET"=>Value::Time(0),"CV"=>Value::DInt(0),_=>Value::Bool(false)})?);
        }
        let instance=bound.index;
        let op=match bound.kind{
            FbKind::Ton|FbKind::Tof|FbKind::Tp=>Op::Timer{instance,input:a[0],preset:a[1],q:o[0],et:o[1]},
            FbKind::Tonr=>Op::Retentive{instance,input:a[0],reset:a[1],preset:a[2],q:o[0],et:o[1]},
            FbKind::Ctu|FbKind::Ctd=>Op::Counter{instance,input:a[0],control:a[1],preset:a[2],q:o[0],cv:o[1]},
            FbKind::Ctud=>Op::UpDown{instance,up:a[0],down:a[1],reset:a[2],load:a[3],preset:a[4],qu:o[0],qd:o[1],cv:o[2]},
            FbKind::RTrig|FbKind::FTrig=>Op::Edge{instance,input:a[0],q:o[0]},
            FbKind::Sr|FbKind::Rs=>Op::Latch{instance,set:a[0],reset:a[1],q:o[0]},
        };
        self.emit(op)?;
        for (tag,src) in outs.into_iter().zip(o){if let Some(tag)=tag{self.emit(Op::Store{tag,src})?;}}
        Ok(())
    }
    fn while_statement(&mut self,depth:usize)->Result<()>{
        if depth>64{return Err("ST statement nesting limit".into());}
        let start=self.code.len();
        let cond=self.expr(1,0)?;self.expect_word("DO")?;
        let exit=self.emit(Op::JumpFalse{cond,target:0})?;
        self.loop_exits.push(Vec::new());
        self.statements(depth)?;
        self.expect_word("END_WHILE")?;self.symbol(";");
        self.emit(Op::Jump{target:start})?;
        self.patch(exit,self.code.len())?;
        self.finish_loop()
    }
    fn finish_loop(&mut self)->Result<()>{
        let exits=self.loop_exits.pop().ok_or("internal loop stack error")?;
        for i in exits{self.patch(i,self.code.len())?;}
        Ok(())
    }
    fn repeat_statement(&mut self,depth:usize)->Result<()>{
        if depth>64{return Err("ST statement nesting limit".into());}
        let start=self.code.len();
        self.loop_exits.push(Vec::new());
        self.statements(depth)?;
        self.expect_word("UNTIL")?;
        let cond=self.expr(1,0)?;
        self.expect_word("END_REPEAT")?;self.symbol(";");
        self.emit(Op::JumpFalse{cond,target:start})?;
        self.finish_loop()
    }
    fn signed_dint(&mut self)->Result<i32>{
        let negative=self.symbol("-");
        let Token::Number(n)=self.take() else{return Err("expected integral DINT literal".into());};
        let n=if negative{format!("-{n}")}else{n};
        n.parse::<i32>().map_err(|_|"invalid DINT literal".into())
    }
    // Bounds evaluated once, step is an explicit nonzero signed DINT constant.
    // A checked increment that cannot be represented faults, never wraps.
    fn for_statement(&mut self,depth:usize)->Result<()>{
        if depth>64{return Err("ST statement nesting limit".into());}
        let Token::Word(name)=self.take() else{return Err("expected FOR control tag".into());};
        let tag=self.memory.find(&name).ok_or("unknown FOR control tag")?;
        if !matches!(self.memory.read(tag)?,Value::DInt(_))||!self.memory.program_writable(tag)?{
            return Err("FOR requires writable DINT control tag".into());
        }
        self.expect_symbol(":=")?;
        let first=self.expr(1,0)?;
        self.expect_word("TO")?;
        let last=self.expr(1,0)?;
        let step=if self.eat_word("BY"){self.signed_dint()?}else{1};
        if step==0{return Err("FOR step cannot be zero".into());}
        self.expect_word("DO")?;
        self.emit(Op::Store{tag,src:first})?;
        let step_reg=self.reg(Value::DInt(step))?;
        let current=self.reg(Value::DInt(0))?;
        let next=self.reg(Value::DInt(0))?;
        let cond=self.reg(Value::Bool(false))?;
        let head=self.code.len();
        self.emit(Op::Load{dst:current,tag})?;
        self.emit(Op::Compare{dst:cond,a:current,b:last,op:if step>0{Compare::Le}else{Compare::Ge}})?;
        let exit=self.emit(Op::JumpFalse{cond,target:0})?;
        self.loop_exits.push(Vec::new());
        let body=self.code.len();
        self.statements(depth)?;
        self.expect_word("END_FOR")?;self.symbol(";");
        if self.code[body..].iter().any(|op|matches!(op,Op::Store{tag:t,..} if *t==tag)){
            return Err("FOR body cannot write control tag".into());
        }
        self.emit(Op::Arithmetic{dst:next,a:current,b:step_reg,op:Arithmetic::Add})?;
        self.emit(Op::Store{tag,src:next})?;
        self.emit(Op::Jump{target:head})?;
        self.patch(exit,self.code.len())?;
        self.finish_loop()
    }
    // Integer selector evaluated once. Disjoint literal labels; no fallthrough.
    fn case_statement(&mut self,depth:usize)->Result<()>{
        if depth>64{return Err("ST statement nesting limit".into());}
        let selector=self.expr(1,0)?;
        if !matches!(self.regs[selector],Value::DInt(_)){return Err("CASE requires DINT selector".into());}
        self.expect_word("OF")?;
        let mut labels=std::collections::HashSet::new();
        let mut ends=Vec::new();
        while matches!(self.token(),Token::Number(_)|Token::Symbol("-")){
            let mut cond=None;
            loop{
                let label=self.signed_dint()?;
                if !labels.insert(label){return Err("duplicate CASE label".into());}
                let b=self.reg(Value::DInt(label))?;
                let eq=self.reg(Value::Bool(false))?;
                self.emit(Op::Compare{dst:eq,a:selector,b,op:Compare::Eq})?;
                cond=Some(if let Some(a)=cond{
                    let dst=self.reg(Value::Bool(false))?;
                    self.emit(Op::Bits{dst,a,b:eq,op:BitOp::Or})?;dst
                }else{eq});
                if !self.symbol(","){break;}
            }
            self.expect_symbol(":")?;
            let skip=self.emit(Op::JumpFalse{cond:cond.ok_or("missing CASE label")?,target:0})?;
            self.statements(depth)?;
            ends.push(self.emit(Op::Jump{target:0})?);
            self.patch(skip,self.code.len())?;
        }
        if labels.is_empty(){return Err("CASE needs at least one label".into());}
        if self.eat_word("ELSE"){self.statements(depth)?;}
        self.expect_word("END_CASE")?;self.symbol(";");
        for i in ends{self.patch(i,self.code.len())?;}
        Ok(())
    }
    // Legacy C++ project RUNG syntax: evaluate once, apply coils in source order.
    fn rung_statement(&mut self)->Result<()>{
        let cond=self.expr(1,0)?;
        if !matches!(self.regs[cond],Value::Bool(_)){return Err("RUNG condition must be BOOL".into());}
        self.expect_symbol("=>")?;
        loop{
            let mode=if self.eat_word("SET"){Some(true)}else if self.eat_word("RESET"){Some(false)}else{None};
            let Token::Word(name)=self.take() else{return Err("expected RUNG coil".into());};
            let tag=self.memory.find(&name).ok_or_else(||format!("unknown RUNG coil: {name}"))?;
            if let Some(value)=mode{
                let skip=self.emit(Op::JumpFalse{cond,target:0})?;
                let src=self.reg(Value::Bool(value))?;
                self.emit(Op::Store{tag,src})?;
                self.patch(skip,self.code.len())?;
            }else{
                self.emit(Op::Store{tag,src:cond})?;
            }
            if !self.symbol(","){break;}
        }
        self.expect_symbol(";")
    }
    fn if_statement(&mut self,depth:usize)->Result<()>{
        if depth>64{return Err("ST statement nesting limit".into());}
        let mut ends=Vec::new();
        loop{
            let cond=self.expr(1,0)?;self.expect_word("THEN")?;
            let false_jump=self.emit(Op::JumpFalse{cond,target:0})?;
            self.statements(depth)?;
            if self.word("ELSIF")||self.word("ELSE"){
                ends.push(self.emit(Op::Jump{target:0})?);
                self.patch(false_jump,self.code.len())?;
                if self.eat_word("ELSIF"){continue;}
                self.expect_word("ELSE")?;self.statements(depth)?;break;
            }
            self.patch(false_jump,self.code.len())?;break;
        }
        self.expect_word("END_IF")?;self.symbol(";");
        for i in ends{self.patch(i,self.code.len())?;}Ok(())
    }
}
/// Compile with no declared FB instances.
pub fn compile(source:&str,memory:&Memory,budget:usize)->Result<Vm>{
    compile_with_instances(source,memory,budget,&[])
}
/// Compile with project-supplied named standard FB instances.
/// All inputs must be bound at each call; outputs may be omitted.
/// Instance names and tags match exactly; pin names and keywords ignore case.
/// One execution per instance per scan, enforced by the VM.
/// TIME literals accept a single integral magnitude and unit (ms/s/m/h/d).
pub fn compile_with_instances(source:&str,memory:&Memory,budget:usize,definitions:&[(&str,FbKind)])->Result<Vm>{
    if definitions.len()>100_000{return Err("too many FB instances".into());}
    let mut instances=std::collections::HashMap::new();
    let mut timers=Vec::new();let mut states=Vec::new();
    for &(name,kind) in definitions{
        if name.is_empty()||memory.find(name).is_some()||instances.contains_key(name){return Err("invalid or duplicate FB instance name".into());}
        let timer=match kind{FbKind::Ton=>Some(TimerKind::Ton),FbKind::Tof=>Some(TimerKind::Tof),FbKind::Tp=>Some(TimerKind::Tp),_=>None};
        let index=if let Some(t)=timer{let i=timers.len();timers.push(t);i}else{
            let s=match kind{
                FbKind::Tonr=>StatefulKind::Tonr,FbKind::Ctu=>StatefulKind::Ctu,FbKind::Ctd=>StatefulKind::Ctd,
                FbKind::Ctud=>StatefulKind::Ctud,FbKind::RTrig=>StatefulKind::Rising,FbKind::FTrig=>StatefulKind::Falling,
                FbKind::Sr=>StatefulKind::Sr,FbKind::Rs=>StatefulKind::Rs,_=>return Err("invalid FB type".into()),
            };let i=states.len();states.push(s);i
        };
        instances.insert(name.to_owned(),Bound{kind,index});
    }
    let mut p=Parser{tokens:lex(source)?,pos:0,memory,code:Vec::new(),regs:Vec::new(),instances,loop_exits:Vec::new()};
    p.statements(0)?;
    if p.token()!=&Token::End{return Err("unexpected ST block terminator".into());}
    p.emit(Op::Halt)?;
    Vm::with_stateful(p.code,p.regs,memory,budget,timers,states)
}
