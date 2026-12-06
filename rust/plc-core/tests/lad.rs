use softplc_core::{lad::*,memory::*};
#[test]
fn series_parallel_and_ordered_networks(){
 let mut m=Memory::default();
 let a=m.declare("A",Area::Input,None,Value::Bool(false)).unwrap();
 let b=m.declare("B",Area::Input,None,Value::Bool(false)).unwrap();
 let c=m.declare("C",Area::Input,None,Value::Bool(false)).unwrap();
 let q=m.declare("Q",Area::Output,None,Value::Bool(false)).unwrap();
 let r=m.declare("R",Area::Output,None,Value::Bool(false)).unwrap();
 let nets=[Network{nodes:vec![Node::Rail,Node::Contact{from:0,tag:a,normally_closed:false},Node::Contact{from:0,tag:b,normally_closed:false},Node::Join{left:1,right:2},Node::Contact{from:3,tag:c,normally_closed:true}],coils:vec![Coil{from:4,tag:q,kind:CoilKind::Normal}]},Network{nodes:vec![Node::Rail,Node::Contact{from:0,tag:q,normally_closed:false}],coils:vec![Coil{from:1,tag:r,kind:CoilKind::Negated}]}];
 let mut v=compile(&nets,&m,100).unwrap();
 for bits in 0..8{let (x,y,z)=(bits&1!=0,bits&2!=0,bits&4!=0);for (t,w) in [(a,x),(b,y),(c,z)]{m.write(t,Value::Bool(w)).unwrap();}v.scan(&mut m).unwrap();let expected=(x||y)&&!z;assert_eq!(m.read(q).unwrap(),&Value::Bool(expected));assert_eq!(m.read(r).unwrap(),&Value::Bool(!expected));}
}
#[test]
fn latch_and_invalid_graph(){
 let mut m=Memory::default();
 let a=m.declare("A",Area::Marker,None,Value::Bool(false)).unwrap();
 let b=m.declare("B",Area::Marker,None,Value::Bool(false)).unwrap();
 let q=m.declare("Q",Area::Output,None,Value::Bool(false)).unwrap();
 let n=Network{nodes:vec![Node::Rail,Node::Contact{from:0,tag:a,normally_closed:false},Node::Contact{from:0,tag:b,normally_closed:false}],coils:vec![Coil{from:1,tag:q,kind:CoilKind::Set},Coil{from:2,tag:q,kind:CoilKind::Reset}]};
 let mut v=compile(&[n],&m,100).unwrap();
 for (x,y,w) in [(true,false,true),(false,false,true),(true,true,false),(false,false,false)]{m.write(a,Value::Bool(x)).unwrap();m.write(b,Value::Bool(y)).unwrap();v.scan(&mut m).unwrap();assert_eq!(m.read(q).unwrap(),&Value::Bool(w));}
 let bad=Network{nodes:vec![Node::Join{left:0,right:0}],coils:vec![Coil{from:0,tag:q,kind:CoilKind::Normal}]};assert!(compile(&[bad],&m,100).is_err());
 let d=m.declare("D",Area::Marker,None,Value::DInt(0)).unwrap();
 let bad=Network{nodes:vec![Node::Rail,Node::Contact{from:0,tag:d,normally_closed:false}],coils:vec![Coil{from:1,tag:q,kind:CoilKind::Normal}]};assert!(compile(&[bad],&m,100).is_err());
}
