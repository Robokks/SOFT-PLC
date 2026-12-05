use std::collections::HashMap;
pub type Result<T> = std::result::Result<T,String>;
pub type TagId = usize;
#[derive(Clone,Debug,PartialEq)]
pub enum Value { Bool(bool), Byte(u8), Int(i16), DInt(i32), Real(f32), LReal(f64), Time(i64), String(String) }
impl Value {
    pub fn zero(&self)->Self {
        match self { Self::Bool(_)=>Self::Bool(false), Self::Byte(_)=>Self::Byte(0), Self::Int(_)=>Self::Int(0), Self::DInt(_)=>Self::DInt(0), Self::Real(_)=>Self::Real(0.0), Self::LReal(_)=>Self::LReal(0.0), Self::Time(_)=>Self::Time(0), Self::String(_)=>Self::String(String::new()) }
    }
    fn valid(&self)->bool {
        match self { Self::Real(v)=>v.is_finite(), Self::LReal(v)=>v.is_finite(), Self::String(v)=>v.len()<=254 && !v.contains('\0'), _=>true }
    }
    fn compatible(&self,v:&Self)->bool { std::mem::discriminant(self)==std::mem::discriminant(v) && v.valid() }
    fn bytes(&self)->Vec<u8> {
        match self { Self::Bool(v)=>vec![u8::from(*v)],Self::Byte(v)=>vec![*v],Self::Int(v)=>v.to_be_bytes().to_vec(),Self::DInt(v)=>v.to_be_bytes().to_vec(),Self::Real(v)=>v.to_be_bytes().to_vec(),Self::LReal(v)=>v.to_be_bytes().to_vec(),Self::Time(v)=>v.to_be_bytes().to_vec(),Self::String(v)=>{let mut b=vec![0;256];b[..v.len()].copy_from_slice(v.as_bytes());b} }
    }
}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub enum Area { Input, Output, Marker, Db(u32), Local }
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub struct Address { pub area:Area, pub offset:u32, pub bit:Option<u8> }
#[derive(Clone,Debug)]
struct Tag { name:String, initial:Value, value:Value, area:Area, address:Option<Address> }
#[derive(Clone,Default,Debug)]
pub struct Memory { tags:Vec<Tag>, names:HashMap<String,TagId>, addresses:HashMap<Address,TagId>, occupied:HashMap<(Area,u32),u8> }
impl Memory {
    pub fn declare(&mut self,name:&str,area:Area,address:Option<Address>,initial:Value)->Result<TagId> {
        if name.is_empty() || self.names.contains_key(name) || !initial.valid(){return Err("invalid or duplicate tag".into());}
        let id=self.tags.len();
        if let Some(a)=address {
            if a.area!=area || area==Area::Local{return Err("invalid area".into());}
            let mask=match (&initial,a.bit){(Value::Bool(_),Some(b @ 0..=7))=>1u8<<b,(Value::Bool(_),_)|(_,Some(_))=>return Err("invalid bit".into()),_=>255};
            let end=a.offset.checked_add(initial.bytes().len() as u32).filter(|n|*n<=16*1024*1024).ok_or("address too large")?;
            if (a.offset..end).any(|i|self.occupied.get(&(area,i)).copied().unwrap_or(0)&mask!=0){return Err("overlapping address".into());}
            for i in a.offset..end{*self.occupied.entry((area,i)).or_default()|=mask;}
            self.addresses.insert(a,id);
        }
        self.tags.push(Tag{name:name.into(),value:initial.clone(),initial,area,address});
        self.names.insert(name.into(),id);Ok(id)
    }
    pub fn find(&self,name:&str)->Option<TagId>{self.names.get(name).copied()}
    pub fn find_address(&self,a:Address)->Option<TagId>{self.addresses.get(&a).copied()}
    pub fn read(&self,id:TagId)->Result<&Value>{self.tags.get(id).map(|t|&t.value).ok_or_else(||"invalid tag".into())}
    pub fn write(&mut self,id:TagId,v:Value)->Result<()>{
        let t=self.tags.get_mut(id).ok_or("invalid tag")?;
        if !t.initial.compatible(&v){return Err("invalid typed write".into());}t.value=v;Ok(())
    }
    pub fn write_batch(&mut self, values:&[(TagId,Value)])->Result<()> {
        for (id,v) in values {
            let t=self.tags.get(*id).ok_or("invalid tag")?;
            if !t.initial.compatible(v){return Err("invalid typed batch".into());}
        }
        for (id,v) in values {self.write(*id,v.clone())?;}
        Ok(())
    }
    pub fn read_db(&self,db:u32,offset:u32,bit:Option<u8>)->Result<Value>{
        let id=self.find_address(Address{area:Area::Db(db),offset,bit}).ok_or("undeclared DB address")?;
        self.read(id).cloned()
    }
    pub fn write_db(&mut self,db:u32,offset:u32,bit:Option<u8>,value:Value)->Result<()>{
        let id=self.find_address(Address{area:Area::Db(db),offset,bit}).ok_or("undeclared DB address")?;
        self.write(id,value)
    }
    pub fn inputs(&mut self,values:&[(TagId,Value)])->Result<()>{
        for (id,v) in values{let t=self.tags.get(*id).ok_or("invalid tag")?;if t.area!=Area::Input||!t.initial.compatible(v){return Err("invalid input batch".into());}}
        for (id,v) in values{self.write(*id,v.clone())?;}Ok(())
    }
    pub fn zero_outputs(&mut self){for t in &mut self.tags{if t.area==Area::Output{t.value=t.initial.zero();}}}
    pub fn reset(&mut self){for t in &mut self.tags{t.value=t.initial.clone();}self.zero_outputs();}
    pub fn snapshot(&self)->Vec<(String,Value)>{self.tags.iter().map(|t|(t.name.clone(),t.value.clone())).collect()}
    pub fn image(&self,area:Area)->Vec<u8>{
        let mut b=Vec::new();
        for t in &self.tags{if let Some(a)=t.address.filter(|a|a.area==area){
            let start=a.offset as usize;let v=t.value.bytes();let end=start+v.len();
            if b.len()<end{b.resize(end,0);}
            if let Some(bit)=a.bit{if v[0]!=0{b[start]|=1<<bit;}}else{b[start..end].copy_from_slice(&v);}
        }}b
    }
}
