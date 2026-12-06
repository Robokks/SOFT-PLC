use softplc_core::{tia::{TiaProject,BlockKind,TiaType,NetworkBody},memory::{Value,Memory},runtime::Program,scheduler::{Task,Scheduler,Config,Kind}};
use std::{io::{Cursor,Write},time::Duration};
const XML:&str=r#"<?xml version="1.0" encoding="utf-8"?>
<Document><Engineering version="V18"/>
<SW.Tags.PlcTagTable ID="1"><AttributeList><Name>Tags</Name></AttributeList><ObjectList>
<SW.Tags.PlcTag ID="2"><AttributeList><Name>Start</Name><DataTypeName>Bool</DataTypeName><LogicalAddress>%I0.0</LogicalAddress></AttributeList></SW.Tags.PlcTag>
<SW.Tags.PlcTag ID="3"><AttributeList><Name>Stop</Name><DataTypeName>Bool</DataTypeName><LogicalAddress>%I0.1</LogicalAddress></AttributeList></SW.Tags.PlcTag>
<SW.Tags.PlcTag ID="4"><AttributeList><Name>Motor</Name><DataTypeName>Bool</DataTypeName><LogicalAddress>%Q0.0</LogicalAddress></AttributeList></SW.Tags.PlcTag>
<SW.Tags.PlcTag ID="5"><AttributeList><Name>Flag</Name><DataTypeName>Bool</DataTypeName><LogicalAddress>%M0.0</LogicalAddress></AttributeList></SW.Tags.PlcTag>
</ObjectList></SW.Tags.PlcTagTable>
<SW.Blocks.GlobalDB ID="6"><AttributeList><Name>Data</Name><Number>1</Number><ProgrammingLanguage>DB</ProgrammingLanguage><MemoryLayout>Optimized</MemoryLayout>
<Interface><Sections xmlns="http://www.siemens.com/automation/Openness/SW/Interface/v5"><Section Name="Static">
<Member Name="Count" Datatype="DInt"><StartValue>5</StartValue></Member>
<Member Name="WordValue" Datatype="Word"><StartValue>W#16#FFFF</StartValue></Member>
<Member Name="DWordValue" Datatype="DWord"><StartValue>DW#16#FFFFFFFF</StartValue></Member>
<Member Name="Delay" Datatype="Time"><StartValue>T#1s_20ms</StartValue></Member>
<Member Name="Label" Datatype="String[20]"><StartValue>'PLC'</StartValue></Member>
<Member Name="Nested" Datatype="Struct"><Member Name="Speed" Datatype="Real"><StartValue>12.5</StartValue></Member></Member>
</Section></Sections></Interface></AttributeList></SW.Blocks.GlobalDB>
<SW.Blocks.FC ID="7"><AttributeList><Name>Scale</Name><Number>2</Number><ProgrammingLanguage>STL</ProgrammingLanguage><Interface><Sections xmlns="http://www.siemens.com/automation/Openness/SW/Interface/v5"><Section Name="Input"><Member Name="In" Datatype="Int"/></Section><Section Name="Return"><Member Name="Ret_Val" Datatype="Void"/></Section></Sections></Interface></AttributeList></SW.Blocks.FC>
<SW.Blocks.FB ID="8"><AttributeList><Name>Controller</Name><Number>3</Number><ProgrammingLanguage>FBD</ProgrammingLanguage><Interface><Sections xmlns="http://www.siemens.com/automation/Openness/SW/Interface/v5"><Section Name="Static"><Member Name="Enabled" Datatype="Bool"/></Section></Sections></Interface></AttributeList></SW.Blocks.FB>
<SW.Blocks.InstanceDB ID="9"><AttributeList><Name>ControllerDB</Name><Number>4</Number><InstanceOfName>Controller</InstanceOfName><ProgrammingLanguage>DB</ProgrammingLanguage><Interface><Sections xmlns="http://www.siemens.com/automation/Openness/SW/Interface/v5"><Section Name="Static"><Member Name="Enabled" Datatype="Bool"/></Section></Sections></Interface></AttributeList></SW.Blocks.InstanceDB>
<SW.Blocks.OB ID="10"><AttributeList><Name>Main</Name><Number>1</Number><ProgrammingLanguage>LAD</ProgrammingLanguage></AttributeList><ObjectList>
<SW.Blocks.CompileUnit ID="11"><AttributeList><ProgrammingLanguage>LAD</ProgrammingLanguage><NetworkSource><FlgNet xmlns="http://www.siemens.com/automation/Openness/SW/NetworkSource/FlgNet/v4"><Parts>
<Access Scope="GlobalVariable" UId="21"><Symbol><Component Name="Start"/></Symbol></Access>
<Access Scope="GlobalVariable" UId="22"><Symbol><Component Name="Stop"/></Symbol></Access>
<Access Scope="GlobalVariable" UId="23"><Symbol><Component Name="Motor"/></Symbol></Access>
<Part Name="Contact" UId="24"/><Part Name="Contact" UId="25"><Negated Name="operand"/></Part><Part Name="Coil" UId="26"/>
</Parts><Wires>
<Wire UId="30"><Powerrail/><NameCon UId="24" Name="in"/></Wire>
<Wire UId="31"><IdentCon UId="21"/><NameCon UId="24" Name="operand"/></Wire>
<Wire UId="32"><NameCon UId="24" Name="out"/><NameCon UId="25" Name="in"/></Wire>
<Wire UId="33"><IdentCon UId="22"/><NameCon UId="25" Name="operand"/></Wire>
<Wire UId="34"><NameCon UId="25" Name="out"/><NameCon UId="26" Name="in"/></Wire>
<Wire UId="35"><NameCon UId="26" Name="operand"/><IdentCon UId="23"/></Wire>
</Wires></FlgNet></NetworkSource></AttributeList></SW.Blocks.CompileUnit>
<SW.Blocks.CompileUnit ID="12"><AttributeList><ProgrammingLanguage>STL</ProgrammingLanguage><NetworkSource><StatementList xmlns="http://www.siemens.com/automation/Openness/SW/NetworkSource/StatementList/v3">
<StlStatement UId="41"><StlToken Text="A"/><Access Scope="GlobalVariable" UId="42"><Symbol><Component Name="Motor"/></Symbol></Access></StlStatement>
<StlStatement UId="43"><StlToken Text="Assign"/><Access Scope="GlobalVariable" UId="44"><Symbol><Component Name="Flag"/></Symbol></Access></StlStatement>
</StatementList></NetworkSource></AttributeList></SW.Blocks.CompileUnit>
</ObjectList></SW.Blocks.OB>
</Document>"#;
fn get(m:&Memory,n:&str)->Value{m.read(m.find(n).unwrap()).unwrap().clone()}
fn put(m:&mut Memory,n:&str,v:Value){m.write(m.find(n).unwrap(),v).unwrap();}
#[test]
fn extract_all_block_kinds_types_networks_and_addresses(){
 let p=TiaProject::from_xml(XML).unwrap();assert_eq!(p.versions,vec!["V18"]);assert_eq!(p.blocks.len(),5);assert_eq!(p.tags.len(),4);
 assert_eq!(p.block("Main").unwrap().kind,BlockKind::Ob);assert_eq!(p.block("Scale").unwrap().kind,BlockKind::Fc);assert_eq!(p.block("Controller").unwrap().kind,BlockKind::Fb);
 assert_eq!(p.block("ControllerDB").unwrap().instance_of.as_deref(),Some("Controller"));
 let d=p.block("Data").unwrap();assert_eq!(d.kind,BlockKind::GlobalDb);assert_eq!(d.variables[1].datatype,TiaType::Word);assert_eq!(d.variables[2].datatype,TiaType::DWord);assert_eq!(d.variables[4].datatype,TiaType::String(20));assert_eq!(d.variables[5].members[0].name,"Speed");
 assert_eq!(p.tags[0].address.as_deref(),Some("%I0.0"));
 let n=&p.block("Main").unwrap().networks;assert_eq!(n.len(),2);assert!(n[0].source_xml.contains("FlgNet"));
 match &n[0].body{NetworkBody::Graph(g)=>{assert_eq!(g.parts.len(),3);assert_eq!(g.wires.len(),6);assert_eq!(g.accesses[0].symbol,vec!["Start"]);},_=>panic!("not graph")}
 match &n[1].body{NetworkBody::StatementList(s)=>assert_eq!(s[1].mnemonic,"Assign"),_=>panic!("not STL")}
}
#[test]
fn import_memory_and_execute_lad_stl_in_one_ob(){
 let p=TiaProject::from_xml(XML).unwrap();let mut m=p.load_memory().unwrap();
 assert_eq!(get(&m,"Data.Count"),Value::DInt(5));assert_eq!(get(&m,"Data.WordValue"),Value::Int(-1));assert_eq!(get(&m,"Data.DWordValue"),Value::DInt(-1));assert_eq!(get(&m,"Data.Delay"),Value::Time(1020));assert_eq!(get(&m,"Data.Label"),Value::String("PLC".into()));assert_eq!(get(&m,"Data.Nested.Speed"),Value::Real(12.5));
 let program=p.compile_block("Main",None,&mut m,1000).unwrap();let dt=Duration::from_millis(10);
 let scheduler=Scheduler::new(vec![Task::mixed(Config{ob:1,kind:Kind::Main,period:dt,priority:1,watchdog:Duration::from_secs(1)},program)]).unwrap();
 let mut scheduler=scheduler;scheduler.startup(&mut m).unwrap();put(&mut m,"Start",Value::Bool(true));scheduler.execute(&mut m,dt).unwrap();
 assert_eq!(get(&m,"Motor"),Value::Bool(true));assert_eq!(get(&m,"Flag"),Value::Bool(true));
 put(&mut m,"Stop",Value::Bool(true));scheduler.execute(&mut m,dt).unwrap();
 assert_eq!(get(&m,"Motor"),Value::Bool(false));assert_eq!(get(&m,"Flag"),Value::Bool(false));
}
#[test]
fn fbd_numeric_wires_and_local_fc_interface(){
 let xml=r#"<Document><SW.Blocks.FC ID="0"><AttributeList><Name>Math</Name><Number>1</Number><ProgrammingLanguage>FBD</ProgrammingLanguage><Interface><Sections xmlns="http://www.siemens.com/automation/Openness/SW/Interface/v5"><Section Name="Input"><Member Name="A" Datatype="DInt"/></Section><Section Name="Output"><Member Name="B" Datatype="DInt"/></Section></Sections></Interface></AttributeList><ObjectList><SW.Blocks.CompileUnit ID="1"><AttributeList><NetworkSource><FlgNet xmlns="http://www.siemens.com/automation/Openness/SW/NetworkSource/FlgNet/v5"><Parts>
 <Access Scope="LocalVariable" UId="1"><Symbol><Component Name="A"/></Symbol></Access>
 <Access Scope="LiteralConstant" UId="2"><Constant><ConstantType>DInt</ConstantType><ConstantValue>5</ConstantValue></Constant></Access>
 <Access Scope="LocalVariable" UId="3"><Symbol><Component Name="B"/></Symbol></Access>
 <Part Name="Add" UId="4"><TemplateValue Name="Card" Type="Cardinality">2</TemplateValue><TemplateValue Name="SrcType" Type="Type">DInt</TemplateValue></Part>
 </Parts><Wires><Wire UId="5"><Powerrail/><NameCon UId="4" Name="en"/></Wire>
 <Wire UId="6"><IdentCon UId="1"/><NameCon UId="4" Name="in1"/></Wire>
 <Wire UId="7"><IdentCon UId="2"/><NameCon UId="4" Name="in2"/></Wire>
 <Wire UId="8"><NameCon UId="4" Name="out"/><IdentCon UId="3"/></Wire>
 <Wire UId="9"><NameCon UId="4" Name="eno"/><OpenCon UId="10"/></Wire>
 </Wires></FlgNet></NetworkSource></AttributeList></SW.Blocks.CompileUnit></ObjectList></SW.Blocks.FC></Document>"#;
 let p=TiaProject::from_xml(xml).unwrap();let mut m=p.load_memory().unwrap();let mut v=p.compile_block("Math",None,&mut m,100).unwrap();
 put(&mut m,"Math.A",Value::DInt(37));v.execute(&mut m,Duration::from_millis(10)).unwrap();assert_eq!(get(&m,"Math.B"),Value::DInt(42));
}
#[test]
fn zip_reader_multiple_files_and_utf16(){
 let mut z=zip::ZipWriter::new(Cursor::new(Vec::new()));let opts=zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
 z.start_file("blocks/export.xml",opts).unwrap();z.write_all(XML.as_bytes()).unwrap();
 z.start_file("tags/more.xml",opts).unwrap();
 let more=r#"<Document><SW.Tags.PlcTagTable ID="0"><ObjectList><SW.Tags.PlcTag ID="1"><AttributeList><Name>Extra</Name><DataTypeName>Int</DataTypeName><LogicalAddress>%MW10</LogicalAddress></AttributeList></SW.Tags.PlcTag></ObjectList></SW.Tags.PlcTagTable></Document>"#;
 let mut utf16=vec![0xff,0xfe];for c in more.encode_utf16(){utf16.extend(c.to_le_bytes());}z.write_all(&utf16).unwrap();
 let p=TiaProject::from_zip(z.finish().unwrap()).unwrap();assert_eq!(p.tags.len(),5);assert_eq!(get(&p.load_memory().unwrap(),"Extra"),Value::Int(0));
}
#[test]
fn strict_rejection_preserves_metadata_and_atomic_memory(){
 let mut p=TiaProject::from_xml(XML).unwrap();let n=p.blocks.len();assert!(p.add_xml("duplicate.xml",XML).is_err());assert_eq!(p.blocks.len(),n);
 assert!(TiaProject::from_xml("<!DOCTYPE Document [<!ENTITY x 'text'>]><Document>&x;</Document>").is_err());
 let bad=XML.replace("Name=\"Contact\" UId=\"24\"","Name=\"GET\" UId=\"24\"");
 let p=TiaProject::from_xml(&bad).unwrap();let mut m=p.load_memory().unwrap();assert!(p.compile_block("Main",None,&mut m,100).is_err());assert!(m.find("Main.X").is_none());
 let p=TiaProject::from_xml(&XML.replace("<Member Name=\"Count\" Datatype=\"DInt\">","<Member Name=\"Count\" Datatype=\"Array[0..3] of DInt\">")).unwrap();assert!(p.load_memory().is_err());assert!(matches!(p.block("Data").unwrap().variables[0].datatype,TiaType::Unsupported(_)));
 assert!(TiaProject::from_xml(&XML.replace("%Q0.0","%I0.0")).unwrap().load_memory().is_err());
}
#[test]
fn type_mapping_and_invalid_start_values(){
 for (t,s,v) in [("Bool","TRUE",Value::Bool(true)),("Int","-32768",Value::Int(-32768)),("Real","REAL#2.5",Value::Real(2.5)),("DInt","DINT#123",Value::DInt(123)),("Word","16#8000",Value::Int(-32768)),("DWord","16#80000000",Value::DInt(i32::MIN)),("USInt","255",Value::Byte(255)),("LInt","-9223372036854775808",Value::LInt(i64::MIN)),("ULInt","18446744073709551615",Value::ULInt(u64::MAX))]{assert_eq!(TiaType::parse(t).initial(Some(s)).unwrap(),v);}
 for (t,s) in [("Int","32768"),("Word","65536"),("Real","NaN"),("Bool","maybe"),("Time","T#100d"),("String[2]","'ABC'")]{assert!(TiaType::parse(t).initial(Some(s)).is_err());}
}
