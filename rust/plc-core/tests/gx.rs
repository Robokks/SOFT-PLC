use softplc_core::{gx::{GxProject,Config,XyRadix,PouKind,Network},tia::TiaType,memory::{Memory,Value},runtime::Program,scheduler::{Scheduler,Task,Config as Ob,Kind}};
use std::time::Duration;
fn cfg()->Config{Config::new(XyRadix::Hexadecimal)}
const XML:&str=r#"<project xmlns="http://www.plcopen.org/xml/tc6_0201"><fileHeader companyName="Synthetic"/><contentHeader name="GX_Example"/><types><dataTypes/><pous>
<pou name="Main" pouType="program"><interface><localVars><variable name="Command" address="M0"><type><BOOL/></type></variable><variable name="Count" address="D0"><type><INT/></type></variable></localVars></interface>
<body><ST><p xmlns="http://www.w3.org/1999/xhtml">Command := X10; Count := INT#7;</p></ST></body></pou>
<pou name="Output" pouType="program"><body><IL><p xmlns="http://www.w3.org/1999/xhtml">LD M0
OUT Y10
END</p></IL></body></pou>
<pou name="Ladder" pouType="program"><body><LD>
<leftPowerRail localId="1"><connectionPointOut/></leftPowerRail>
<contact localId="2"><connectionPointIn><connection refLocalId="1"/></connectionPointIn><connectionPointOut/><variable>X10</variable></contact>
<contact localId="3" negated="true"><connectionPointIn><connection refLocalId="2"/></connectionPointIn><connectionPointOut/><variable>X11</variable></contact>
<coil localId="4"><connectionPointIn><connection refLocalId="3"/></connectionPointIn><connectionPointOut/><variable>Y11</variable></coil>
<rightPowerRail localId="5"><connectionPointIn><connection refLocalId="4"/></connectionPointIn></rightPowerRail>
</LD></body></pou>
<pou name="F" pouType="function"><interface><returnType><INT/></returnType></interface><body><ST><p xmlns="http://www.w3.org/1999/xhtml"> </p></ST></body></pou>
<pou name="FB" pouType="functionBlock"><body><ST><p xmlns="http://www.w3.org/1999/xhtml"> </p></ST></body></pou>
</pous></types><instances><configurations/></instances></project>"#;
fn set(m:&mut Memory,n:&str,v:Value){m.write(m.find(n).unwrap(),v).unwrap();}
fn get(m:&Memory,n:&str)->Value{m.read(m.find(n).unwrap()).unwrap().clone()}
#[test]fn xml_extracts_pous_types_devices_and_bodies(){
 let p=GxProject::from_xml(XML,cfg()).unwrap();assert_eq!(p.name.as_deref(),Some("GX_Example"));assert_eq!(p.programs.len(),5);assert_eq!(p.program("F").unwrap().kind,PouKind::Function);assert_eq!(p.program("F").unwrap().return_type,Some(TiaType::Int));assert_eq!(p.program("FB").unwrap().kind,PouKind::FunctionBlock);
 assert_eq!(p.program("Main").unwrap().variables[1].datatype,TiaType::Int);assert!(matches!(&p.program("Ladder").unwrap().networks[0],Network::LadderXml(_)));
 let x=p.devices.iter().find(|d|d.address=="X10").unwrap();assert_eq!(x.number,16);assert_eq!(x.canonical,"X20");assert_eq!(x.datatype,TiaType::Bool);
 assert!(p.devices.iter().any(|d|d.address=="D0"&&d.datatype==TiaType::Int));
}
#[test]fn xml_st_il_and_ladder_execute_shared_memory(){
 let p=GxProject::from_xml(XML,cfg()).unwrap();let mut m=p.load_memory().unwrap();set(&mut m,"X20",Value::Bool(true));
 let mut st=p.compile_program("Main",&m,100).unwrap();let mut il=p.compile_program("Output",&m,100).unwrap();let mut ld=p.compile_program("Ladder",&m,100).unwrap();
 let dt=Duration::from_millis(10);st.execute(&mut m,dt).unwrap();il.execute(&mut m,dt).unwrap();ld.execute(&mut m,dt).unwrap();
 assert_eq!(get(&m,"D0"),Value::Int(7));assert_eq!(get(&m,"Y20"),Value::Bool(true));assert_eq!(get(&m,"Y21"),Value::Bool(true));
 set(&mut m,"X21",Value::Bool(true));ld.execute(&mut m,dt).unwrap();assert_eq!(get(&m,"Y21"),Value::Bool(false));
}
fn csv()->String{concat!("\"Demo\"\r\n","\"PLC Information:\"\t\"FX3U\"\r\n","\"Step No.\"\t\"Line Statement\"\t\"Instruction\"\t\"I/O (Device)\"\t\"Blank\"\t\"P/I Statement\"\t\"Note\"\r\n",
"\"0\"\t\"Start\"\t\"\"\t\"\"\t\"\"\t\"\"\t\"\"\r\n",
"\"1\"\t\"\"\t\"LD\"\t\"X0\"\t\"\"\t\"\"\t\"\"\r\n",
"\"2\"\t\"\"\t\"OUT\"\t\"T0\"\t\"\"\t\"\"\t\"\"\r\n",
"\"\"\t\"\"\t\"\"\t\"K2\"\t\"\"\t\"\"\t\"\"\r\n",
"\"3\"\t\"\"\t\"LD\"\t\"T0\"\t\"\"\t\"\"\t\"\"\r\n",
"\"4\"\t\"\"\t\"OUT\"\t\"Y0\"\t\"\"\t\"\"\t\"\"\r\n",
"\"5\"\t\"\"\t\"LD\"\t\"X1\"\t\"\"\t\"\"\t\"\"\r\n",
"\"6\"\t\"\"\t\"OUT\"\t\"C0\"\t\"\"\t\"\"\t\"\"\r\n",
"\"\"\t\"\"\t\"\"\t\"K1\"\t\"\"\t\"\"\t\"\"\r\n",
"\"7\"\t\"\"\t\"LD\"\t\"C0\"\t\"\"\t\"\"\t\"\"\r\n",
"\"8\"\t\"\"\t\"OUT\"\t\"Y1\"\t\"\"\t\"\"\t\"\"\r\n",
"\"9\"\t\"\"\t\"END\"\t\"\"\t\"\"\t\"\"\t\"\"\r\n").into()}
#[test]fn gx_utf16_list_export_timer_counter_actual_ob(){
 let mut bytes=vec![255,254];for u in csv().encode_utf16(){bytes.extend(u.to_le_bytes());}
 let mut c=Config::new(XyRadix::Octal);c.timers.timer_base_ms=10;
 let p=GxProject::from_csv("MAIN",&bytes,c).unwrap();assert_eq!(p.cpu.as_deref(),Some("FX3U"));assert_eq!(p.devices.len(),6);
 if let Network::Listed(rows)=&p.programs[0].networks[0]{assert_eq!(rows[2].operands,vec!["T0","K2"]);}else{panic!("listed")}
 let mut m=p.load_memory().unwrap();let program=p.compile_program("MAIN",&m,1000).unwrap();let dt=Duration::from_millis(10);
 let mut s=Scheduler::new(vec![Task::mixed(Ob{ob:1,kind:Kind::Main,period:dt,priority:1,watchdog:Duration::from_secs(1)},program)]).unwrap();s.startup(&mut m).unwrap();
 set(&mut m,"X0",Value::Bool(true));set(&mut m,"X1",Value::Bool(true));s.execute(&mut m,dt).unwrap();assert_eq!(get(&m,"Y0"),Value::Bool(false));assert_eq!(get(&m,"Y1"),Value::Bool(true));s.execute(&mut m,dt).unwrap();assert_eq!(get(&m,"Y0"),Value::Bool(true));
}
#[test]fn label_csv_merges_and_resolves_to_same_device(){
 let mut p=GxProject::from_xml(XML,cfg()).unwrap();p.add_labels_csv(b"Class\tLabel Name\tData Type\tDevice\nVAR_GLOBAL\tSpeed\tWord [signed]\tD0\n").unwrap();
 assert_eq!(p.globals[0].datatype,TiaType::Int);let m=p.load_memory().unwrap();assert!(m.find("Speed").is_none());assert!(m.find("D0").is_some());
 assert!(p.add_labels_csv(b"Label Name\tData Type\tDevice\nSpeed\tINT\tD1\n").is_err());assert_eq!(p.globals.len(),1);
}
#[test]fn strict_unsupported_and_invalid_addresses(){
 assert!(GxProject::from_xml("<!DOCTYPE project [<!ENTITY x 'bad'>]><project>&x;</project>",cfg()).is_err());
 let p=GxProject::from_xml(&XML.replace("X10","X100"),cfg()).unwrap();let m=p.load_memory().unwrap();assert!(p.compile_program("Main",&m,100).is_err());
 let p=GxProject::from_xml(&XML.replace("<contact localId=\"2\">","<contact localId=\"2\" edge=\"rising\">"),cfg()).unwrap();let m=p.load_memory().unwrap();assert!(p.compile_program("Ladder",&m,100).is_err());
 let p=GxProject::from_csv("MAIN",csv().replace("\"LD\"\t\"X0\"","\"CALL\"\t\"P0\"").as_bytes(),Config::new(XyRadix::Octal)).unwrap();let m=p.load_memory().unwrap();assert!(p.compile_program("MAIN",&m,100).is_err());
 assert!(GxProject::from_csv("MAIN",b"bad",cfg()).is_err());
}
#[test]fn octal_and_hex_are_distinct(){
 let a=GxProject::from_xml(XML,Config::new(XyRadix::Octal)).unwrap();let b=GxProject::from_xml(XML,cfg()).unwrap();
 assert_eq!(a.devices.iter().find(|d|d.address=="X10").unwrap().number,8);assert_eq!(b.devices.iter().find(|d|d.address=="X10").unwrap().number,16);
}

#[test]fn jump_label_named_like_device_is_not_rebased(){
 let x=r#"<project><types><pous><pou name="Jump" pouType="program"><body><IL>LD X10
CJ X11
LD X10
OUT Y10
X11: LD X10
OUT Y11
END</IL></body></pou></pous></types></project>"#;
 let p=GxProject::from_xml(x,cfg()).unwrap();let mut m=p.load_memory().unwrap();set(&mut m,"X20",Value::Bool(true));let mut v=p.compile_program("Jump",&m,100).unwrap();v.execute(&mut m,Duration::from_millis(10)).unwrap();
 assert_eq!(get(&m,"Y20"),Value::Bool(false));assert_eq!(get(&m,"Y21"),Value::Bool(true));
}
#[test]fn refuses_multi_coil_feedback_and_timer_alias_coil(){
 let more=r#"<contact localId="6"><connectionPointIn><connection refLocalId="1"/></connectionPointIn><connectionPointOut/><variable>Y11</variable></contact><coil localId="7"><connectionPointIn><connection refLocalId="6"/></connectionPointIn><connectionPointOut/><variable>Y12</variable></coil>"#;
 let x=XML.replace("<rightPowerRail localId=\"5\">",&format!("{more}<rightPowerRail localId=\"5\">"));
 let p=GxProject::from_xml(&x,cfg()).unwrap();let m=p.load_memory().unwrap();assert!(p.compile_program("Ladder",&m,100).is_err());
 let x=XML.replace("<pou name=\"Ladder\" pouType=\"program\">","<pou name=\"Ladder\" pouType=\"program\"><interface><localVars><variable name=\"TimerDone\" address=\"T0\"><type><BOOL/></type></variable></localVars></interface>").replace("<variable>Y11</variable>","<variable>TimerDone</variable>");
 let p=GxProject::from_xml(&x,cfg()).unwrap();let m=p.load_memory().unwrap();assert!(p.compile_program("Ladder",&m,100).is_err());
}
