use std::collections::HashMap;
pub type Result<T> = std::result::Result<T,String>;
pub type TagId = usize;
#[derive(Clone,Debug,PartialEq,serde::Serialize,serde::Deserialize)]
pub enum Value { Bool(bool), SInt(i8), LInt(i64), ULInt(u64), Byte(u8), Int(i16), DInt(i32), Real(f32), LReal(f64), Time(i64), String(String) }
impl Value {
    pub fn zero(&self)->Self {
        match self { Self::Bool(_)=>Self::Bool(false), Self::SInt(_)=>Self::SInt(0), Self::LInt(_)=>Self::LInt(0), Self::ULInt(_)=>Self::ULInt(0), Self::Byte(_)=>Self::Byte(0), Self::Int(_)=>Self::Int(0), Self::DInt(_)=>Self::DInt(0), Self::Real(_)=>Self::Real(0.0), Self::LReal(_)=>Self::LReal(0.0), Self::Time(_)=>Self::Time(0), Self::String(_)=>Self::String(String::new()) }
    }
    fn valid(&self)->bool {
        match self { Self::Real(v)=>v.is_finite(), Self::LReal(v)=>v.is_finite(), Self::String(v)=>v.len()<=254 && !v.contains('\0'), _=>true }
    }
    fn compatible(&self,v:&Self)->bool { std::mem::discriminant(self)==std::mem::discriminant(v) && v.valid() }
    fn width(&self)->usize {
        match self {Self::Bool(_)|Self::Byte(_)|Self::SInt(_)=>1,Self::Int(_)=>2,Self::DInt(_)|Self::Real(_)=>4,Self::LReal(_)|Self::Time(_)|Self::LInt(_)|Self::ULInt(_)=>8,Self::String(_)=>256}
    }
    fn decode(&self, b:&[u8])->Result<Self>{
        if b.len()!=self.width(){return Err("invalid field width".into());}
        let v=match self{
            Self::Bool(_)=>Self::Bool(b[0]!=0),
            Self::Byte(_)=>Self::Byte(b[0]),
            Self::SInt(_)=>Self::SInt(b[0] as i8),
            Self::LInt(_)=>Self::LInt(i64::from_be_bytes(b.try_into().map_err(|_|"LINT width")?)),
            Self::ULInt(_)=>Self::ULInt(u64::from_be_bytes(b.try_into().map_err(|_|"ULINT width")?)),
            Self::Int(_)=>Self::Int(i16::from_be_bytes(b.try_into().map_err(|_|"INT width")?)),
            Self::DInt(_)=>Self::DInt(i32::from_be_bytes(b.try_into().map_err(|_|"DINT width")?)),
            Self::Real(_)=>Self::Real(f32::from_be_bytes(b.try_into().map_err(|_|"REAL width")?)),
            Self::LReal(_)=>Self::LReal(f64::from_be_bytes(b.try_into().map_err(|_|"LREAL width")?)),
            Self::Time(_)=>Self::Time(i64::from_be_bytes(b.try_into().map_err(|_|"TIME width")?)),
            Self::String(_)=>{
                let end=b.iter().position(|x|*x==0).ok_or("unterminated STRING")?;
                if b[end..].iter().any(|x|*x!=0){return Err("noncanonical STRING padding".into());}
                Self::String(std::str::from_utf8(&b[..end]).map_err(|_|"invalid UTF-8")?.into())
            }
        };
        if !v.valid(){return Err("invalid raw value".into());}Ok(v)
    }
    fn bytes(&self)->Vec<u8> {
        match self { Self::Bool(v)=>vec![u8::from(*v)],Self::Byte(v)=>vec![*v],Self::SInt(v)=>vec![*v as u8],Self::LInt(v)=>v.to_be_bytes().to_vec(),Self::ULInt(v)=>v.to_be_bytes().to_vec(),Self::Int(v)=>v.to_be_bytes().to_vec(),Self::DInt(v)=>v.to_be_bytes().to_vec(),Self::Real(v)=>v.to_be_bytes().to_vec(),Self::LReal(v)=>v.to_be_bytes().to_vec(),Self::Time(v)=>v.to_be_bytes().to_vec(),Self::String(v)=>{let mut b=vec![0;256];b[..v.len()].copy_from_slice(v.as_bytes());b} }
    }
}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash,serde::Serialize,serde::Deserialize)]
pub enum Area { Input, Output, Marker, Db(u32), Local }
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash,serde::Serialize,serde::Deserialize)]
pub struct Address { pub area:Area, pub offset:u32, pub bit:Option<u8> }
#[derive(Clone,Debug)]
struct Tag { name:String, initial:Value, value:Value, area:Area, address:Option<Address>, retain:bool }
#[derive(Clone,Default,Debug)]
pub struct Memory { tags:Vec<Tag>, names:HashMap<String,TagId>, addresses:HashMap<Address,TagId>, occupied:HashMap<(Area,u32),u8> }
impl Memory {
    pub fn declare(&mut self,name:&str,area:Area,address:Option<Address>,initial:Value)->Result<TagId> {
        if name.is_empty() || self.names.contains_key(name) || !initial.valid(){return Err("invalid or duplicate tag".into());}
        let id=self.tags.len();
        if let Some(a)=address {
            if a.area!=area || area==Area::Local{return Err("invalid area".into());}
            let mask=match (&initial,a.bit){(Value::Bool(_),Some(b @ 0..=7))=>1u8<<b,(Value::Bool(_),_)|(_,Some(_))=>return Err("invalid bit".into()),_=>255};
            let end=a.offset.checked_add(initial.width() as u32).filter(|n|*n<=16*1024*1024).ok_or("address too large")?;
            if (a.offset..end).any(|i|self.occupied.get(&(area,i)).copied().unwrap_or(0)&mask!=0){return Err("overlapping address".into());}
            for i in a.offset..end{*self.occupied.entry((area,i)).or_default()|=mask;}
            self.addresses.insert(a,id);
        }
        self.tags.push(Tag{name:name.into(),value:initial.clone(),initial,area,address,retain:false});
        self.names.insert(name.into(),id);Ok(id)
    }
    /// Build-time symbolic scope for a compiled block. IDs are unchanged so
    /// generated VM instructions address the original runtime memory. Only
    /// explicitly supplied names are visible; input fields are read-only
    /// during compilation. Never execute against this temporary view.
    pub fn compile_scope(&self,fields:&[(String,TagId,bool)])->Result<Self>{
        let mut scoped=self.clone();scoped.names.clear();scoped.addresses.clear();scoped.occupied.clear();
        for (name,id,readonly) in fields{
            let t=scoped.tags.get_mut(*id).ok_or("invalid scoped tag")?;
            if name.is_empty()||scoped.names.insert(name.clone(),*id).is_some(){return Err("duplicate scoped tag".into());}
            if *readonly{t.area=Area::Input;}
        }Ok(scoped)
    }
    /// PLC code cannot overwrite the input image or runtime-owned cycle time.
    pub fn tag_area(&self,id:TagId)->Result<Area>{Ok(self.tags.get(id).ok_or("invalid tag")?.area)}
    pub fn is_input(&self,id:TagId)->Result<bool>{Ok(self.tags.get(id).ok_or("invalid tag")?.area==Area::Input)}
    pub fn is_output(&self,id:TagId)->Result<bool>{Ok(self.tags.get(id).ok_or("invalid tag")?.area==Area::Output)}
    pub fn program_writable(&self,id:TagId)->Result<bool>{
        let t=self.tags.get(id).ok_or("invalid tag")?;
        Ok(t.area!=Area::Input&&t.name!="System.CycleTime")
    }
    /// Only marker and DB storage may survive a restart. Inputs, physical
    /// outputs, local frames and runtime-owned cycle time never persist.
    pub fn set_retain(&mut self,id:TagId,retain:bool)->Result<()>{
        let t=self.tags.get_mut(id).ok_or("invalid retain tag")?;
        if retain&&(!matches!(t.area,Area::Marker|Area::Db(_))||t.name=="System.CycleTime"){return Err("retain requires marker or DB storage".into());}
        t.retain=retain;Ok(())
    }
    pub fn retained_count(&self)->usize{self.tags.iter().filter(|t|t.retain).count()}
    pub(crate) fn retained_ids(&self)->Vec<TagId>{self.tags.iter().enumerate().filter_map(|(i,t)|t.retain.then_some(i)).collect()}
    pub(crate) fn retain_schema(&self,ids:&[TagId])->Result<Vec<u8>>{
        let entries:Vec<_>=ids.iter().map(|&id|{let t=&self.tags[id];(&t.name,t.area,t.address,&t.initial)}).collect();
        serde_json::to_vec(&entries).map_err(|e|e.to_string())
    }
    pub fn has_db(&self,db:u32)->bool{self.tags.iter().any(|t|t.area==Area::Db(db))}
    pub fn find(&self,name:&str)->Option<TagId>{self.names.get(name).copied()}
    pub fn resolve_tag(&self,n:&str)->Option<TagId>{
  let n=n.trim();
  if let Some(id)=self.find(n.trim_matches('"')){return Some(id);}
  // Quoted names must resolve symbolically; never reinterpret a missing symbol as an address.
  if n.starts_with('"')||n.ends_with('"'){return None;}
  let normalized:String=n.chars().filter(|c|!c.is_ascii_whitespace()).map(|c|c.to_ascii_uppercase()).collect();
  let text=normalized.strip_prefix('%').unwrap_or(&normalized);
  let (area,rest)=if let Some(db)=text.strip_prefix("DB"){
   let (number,offset)=db.split_once('.')?;
   (Area::Db(number.parse().ok()?),offset.strip_prefix("DB")?)
  }else{
   let area=match text.as_bytes().first()?{b'I'|b'E'=>Area::Input,b'Q'|b'A'=>Area::Output,b'M'=>Area::Marker,_=>return None};
   (area,&text[1..])
  };
  let (offset,bit,width)=if let Some(v)=rest.strip_prefix('B'){(v.parse().ok()?,None,1)}
   else if let Some(v)=rest.strip_prefix('W'){(v.parse().ok()?,None,2)}
   else if let Some(v)=rest.strip_prefix('D'){(v.parse().ok()?,None,4)}
   else{let (offset,bit)=rest.strip_prefix('X').unwrap_or(rest).split_once('.')?;let bit:u8=bit.parse().ok()?;if bit>7{return None;}(offset.parse().ok()?,Some(bit),1)};
  let id=self.find_address(Address{area,offset,bit})?;
  let v=self.read(id).ok()?;
  if match (bit,width,v){
   (Some(_),1,Value::Bool(_))|(None,1,Value::Byte(_))|(None,2,Value::Int(_))|(None,4,Value::DInt(_)|Value::Real(_))=>true,_=>false
  }{Some(id)}else{None}
 }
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
    /// Byte aliases of declared DB fields. Gaps read zero; writes cannot set undeclared bits.
    /// Limit transfers to 64 KiB; invalid writes leave the entire DB unchanged.
    fn db_range(&self,db:u32,offset:u32,len:usize)->Result<(usize,usize)>{
        if len==0||len>65536{return Err("invalid DB transfer length".into());}
        let start=offset as usize;
        let end=start.checked_add(len).ok_or("DB range overflow")?;
        let size=self.tags.iter().filter_map(|t|t.address.filter(|a|a.area==Area::Db(db)).map(|a|a.offset as usize+t.initial.width())).max().ok_or("unknown DB")?;
        if end>size{return Err("DB range out of bounds".into());}Ok((start,end))
    }
    pub fn read_db_bytes(&self,db:u32,offset:u32,len:usize)->Result<Vec<u8>>{
        let (start,end)=self.db_range(db,offset,len)?;
        let mut out=vec![0;len];
        for t in &self.tags{
            let Some(a)=t.address.filter(|a|a.area==Area::Db(db)) else{continue;};
            let base=a.offset as usize;
            let lo=start.max(base);let hi=end.min(base+t.initial.width());
            if lo>=hi{continue;}
            if let Some(bit)=a.bit{
                if t.value==Value::Bool(true){out[base-start]|=1<<bit;}
            }else{
                let bytes=t.value.bytes();out[lo-start..hi-start].copy_from_slice(&bytes[lo-base..hi-base]);
            }
        }
        Ok(out)
    }
    pub fn write_db_bytes(&mut self,db:u32,offset:u32,bytes:&[u8])->Result<()>{
        let (start,end)=self.db_range(db,offset,bytes.len())?;
        for (i,b) in bytes.iter().enumerate(){
            let mask=self.occupied.get(&(Area::Db(db),(start+i) as u32)).copied().unwrap_or(0);
            if b&!mask!=0{return Err("write to undeclared DB bits".into());}
        }
        let mut changes=Vec::new();
        for (id,t) in self.tags.iter().enumerate(){
            let Some(a)=t.address.filter(|a|a.area==Area::Db(db)) else{continue;};
            let base=a.offset as usize;
            let lo=start.max(base);let hi=end.min(base+t.initial.width());
            if lo>=hi{continue;}
            let v=if let Some(bit)=a.bit{
                Value::Bool(bytes[base-start]&(1<<bit)!=0)
            }else{
                let mut data=t.value.bytes();data[lo-base..hi-base].copy_from_slice(&bytes[lo-start..hi-start]);
                t.initial.decode(&data)?
            };
            changes.push((id,v));
        }
        self.write_batch(&changes)
    }
    pub fn inputs(&mut self,values:&[(TagId,Value)])->Result<()>{
        for (id,v) in values{let t=self.tags.get(*id).ok_or("invalid tag")?;if t.area!=Area::Input||!t.initial.compatible(v){return Err("invalid input batch".into());}}
        for (id,v) in values{self.write(*id,v.clone())?;}Ok(())
    }
    pub fn zero_outputs(&mut self){for t in &mut self.tags{if t.area==Area::Output{t.value=t.initial.zero();}}}
    pub fn reset(&mut self){for t in &mut self.tags{t.value=t.initial.clone();}self.zero_outputs();}
    /// Bounded monitoring snapshot; avoids cloning the entire process image.
    pub fn watch_snapshot(&self,limit:usize)->Vec<(String,Value,bool)>{
        self.tags.iter().take(limit).map(|t|(t.name.clone(),t.value.clone(),t.area==Area::Input)).collect()
    }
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
