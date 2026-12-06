//! Bounded initial ST/SCL statement-body frontend, compiling to the shared VM.
//! Declarations and calls are intentionally not accepted by this subset.
use crate::{memory::{Memory,Result,Value},operations::{Arithmetic,BitOp,Compare},vm::{Op,Vm}};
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
            for s in [":=","=>",",","<>","<=",">=",";","(",")","+","-","*","/","=","<",">","#"]{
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
struct Parser<'a>{tokens:Vec<Token>,pos:usize,memory:&'a Memory,code:Vec<Op>,regs:Vec<Value>}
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
        while !matches!(self.token(),Token::End)&&!self.word("END_IF")&&!self.word("ELSE")&&!self.word("ELSIF")&&!self.word("END_WHILE"){
            if self.symbol(";"){continue;}
            if self.eat_word("IF"){self.if_statement(depth+1)?;}
            else if self.eat_word("WHILE"){self.while_statement(depth+1)?;}
            else if self.eat_word("RUNG"){self.rung_statement()?;}
            else{
                let Token::Word(name)=self.take() else{return Err("expected assignment or IF".into());};
                let tag=self.memory.find(&name).ok_or_else(||format!("unknown or unsupported ST statement: {name}"))?;
                self.expect_symbol(":=")?;let src=self.expr(1,0)?;self.expect_symbol(";")?;
                self.emit(Op::Store{tag,src})?;
            }
        }Ok(())
    }
    fn while_statement(&mut self,depth:usize)->Result<()>{
        if depth>64{return Err("ST statement nesting limit".into());}
        let start=self.code.len();
        let cond=self.expr(1,0)?;self.expect_word("DO")?;
        let exit=self.emit(Op::JumpFalse{cond,target:0})?;
        self.statements(depth)?;
        self.expect_word("END_WHILE")?;self.symbol(";");
        self.emit(Op::Jump{target:start})?;
        self.patch(exit,self.code.len())?;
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
/// Compile a statement body with existing, exactly named tags. Keywords are case insensitive.
/// Untyped integers are DINT; decimals are LREAL. Other numeric types use explicit TYPE# literals.
/// Boolean operators are eager; WHILE uses the VM instruction budget. No calls, declarations or implicit conversions.
pub fn compile(source:&str,memory:&Memory,budget:usize)->Result<Vm>{
    let mut p=Parser{tokens:lex(source)?,pos:0,memory,code:Vec::new(),regs:Vec::new()};
    p.statements(0)?;
    if p.token()!=&Token::End{return Err("unexpected ST block terminator".into());}
    p.emit(Op::Halt)?;
    Vm::new(p.code,p.regs,memory,budget)
}
