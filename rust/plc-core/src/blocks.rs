//! Typed block interfaces and instance DBs. Bodies are trusted Rust callbacks until the VM lands.
use crate::memory::{Address,Area,Memory,Result,TagId,Value};
use std::collections::{HashMap,HashSet};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Kind { Fb,Fc }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Section { Input,Output,Static,Temp }
#[derive(Clone,Debug,PartialEq)]
pub struct Field {
    pub name:String,pub section:Section,pub initial:Value,
    pub offset:Option<u32>,pub bit:Option<u8>,
}
#[derive(Clone,Debug,PartialEq)]
pub struct Definition {pub name:String,pub kind:Kind,pub fields:Vec<Field>}
#[derive(Clone,Debug)]
pub struct Instance {pub definition:String,pub name:String,pub db:u32,ids:Vec<Option<TagId>>,schema:Definition}
#[derive(Clone,Debug,Default)]
pub struct Bindings {pub inputs:Vec<(String,Value)>,pub outputs:Vec<(String,TagId)>}
pub struct Frame<'a>{definition:&'a Definition,values:Vec<Value>}
fn compatible(a:&Value,b:&Value)->bool {
    std::mem::discriminant(a)==std::mem::discriminant(b) && match b {
        Value::Real(v)=>v.is_finite(),Value::LReal(v)=>v.is_finite(),
        Value::String(v)=>v.len()<=254&&!v.contains('\0'),_=>true,
    }
}
impl Definition {
    pub fn validate(&self)->Result<()> {
        if self.name.is_empty(){return Err("empty block name".into());}
        let mut names=HashSet::new();
        for f in &self.fields {
            if f.name.is_empty()||!names.insert(&f.name)||!compatible(&f.initial,&f.initial){return Err("invalid field".into());}
            let persistent=self.kind==Kind::Fb&&f.section!=Section::Temp;
            if persistent!=f.offset.is_some()||(!persistent&&f.bit.is_some())||
              (self.kind==Kind::Fc&&f.section==Section::Static){return Err("invalid field storage".into());}
        }
        Ok(())
    }
    pub fn instantiate(&self,m:&mut Memory,name:&str,db:u32)->Result<Instance>{
        self.validate()?;
        if self.kind!=Kind::Fb||db==0||name.is_empty(){return Err("invalid FB instance".into());}
        // Stage declarations so an invalid instance does not partially alter memory.
        let mut staged=m.clone();let mut ids=Vec::with_capacity(self.fields.len());
        for f in &self.fields{
            let id=if let Some(offset)=f.offset {
                Some(staged.declare(&format!("{name}.{}",f.name),Area::Db(db),
                    Some(Address{area:Area::Db(db),offset,bit:f.bit}),f.initial.clone())?)
            }else{None};ids.push(id);
        }
        *m=staged;Ok(Instance{definition:self.name.clone(),name:name.into(),db,ids,schema:self.clone()})
    }
    pub fn call(&self,m:&mut Memory,instance:Option<&Instance>,bindings:&Bindings,
        body:impl FnOnce(&mut Frame<'_>)->Result<()>)->Result<()>{
        self.validate()?;
        match (self.kind,instance){
            (Kind::Fb,Some(i)) if i.definition==self.name&&i.schema==*self&&i.ids.len()==self.fields.len()=>{},
            (Kind::Fc,None)=>{},_=>return Err("block instance mismatch".into()),
        }
        let index:HashMap<&str,usize>=self.fields.iter().enumerate().map(|(i,f)|(f.name.as_str(),i)).collect();
        let mut values=Vec::with_capacity(self.fields.len());
        for (i,f) in self.fields.iter().enumerate(){
            let v=if let Some(inst)=instance{
                if let Some(id)=inst.ids[i]{
                    let offset=f.offset.ok_or("missing instance offset")?;
                    if m.find(&format!("{}.{}",inst.name,f.name))!=Some(id)||
                       m.find_address(Address{area:Area::Db(inst.db),offset,bit:f.bit})!=Some(id){
                        return Err("instance storage mismatch".into());
                    }
                    m.read(id)?.clone()
                }else{f.initial.clone()}
            }else{f.initial.clone()};
            if !compatible(&f.initial,&v){return Err("instance field type mismatch".into());}
            values.push(v);
        }
        let mut seen=HashSet::new();
        for (name,v) in &bindings.inputs{
            let i=*index.get(name.as_str()).ok_or("unknown input")?;
            if self.fields[i].section!=Section::Input||!seen.insert(i)||!compatible(&values[i],v){return Err("invalid input binding".into());}
            values[i]=v.clone();
        }
        if self.kind==Kind::Fc&&self.fields.iter().enumerate().any(|(i,f)|f.section==Section::Input&&!seen.contains(&i)){
            return Err("FC inputs must be connected".into());
        }
        let mut targets=HashSet::new();
        let mut output_fields=HashSet::new();
        let mut outputs=Vec::new();
        for (name,id) in &bindings.outputs{
            let i=*index.get(name.as_str()).ok_or("unknown output")?;
            if self.fields[i].section!=Section::Output||!output_fields.insert(i)||!targets.insert(*id)||!compatible(&values[i],m.read(*id)?){
                return Err("invalid output binding".into());
            }
            outputs.push((i,*id));
        }
        let mut frame=Frame{definition:self,values};
        body(&mut frame)?;
        let mut writes=Vec::new();
        if let Some(inst)=instance{
            for (i,id) in inst.ids.iter().enumerate(){if let Some(id)=id{writes.push((*id,frame.values[i].clone()));}}
        }
        for (i,id) in outputs{
            if writes.iter().any(|(x,_)|*x==id){return Err("output aliases instance field".into());}
            writes.push((id,frame.values[i].clone()));
        }
        m.write_batch(&writes)
    }
}
impl Frame<'_>{
    fn index(&self,name:&str)->Result<usize>{self.definition.fields.iter().position(|f|f.name==name).ok_or_else(||"unknown field".into())}
    pub fn read(&self,name:&str)->Result<&Value>{Ok(&self.values[self.index(name)?])}
    pub fn write(&mut self,name:&str,value:Value)->Result<()>{
        let i=self.index(name)?;
        if self.definition.fields[i].section==Section::Input||!compatible(&self.values[i],&value){return Err("invalid frame write".into());}
        self.values[i]=value;Ok(())
    }
}
