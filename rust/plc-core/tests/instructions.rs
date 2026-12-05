use softplc_core::instructions::*;
#[test]
fn ton_legacy_accumulates_on_first_scan_and_resets(){
    let mut t=Ton::default();
    assert_eq!(t.scan(true,30,10).unwrap(),TimerOutput{q:false,et:10});
    assert_eq!(t.scan(true,30,25).unwrap(),TimerOutput{q:true,et:30});
    assert!(t.scan(true,-1,10).is_err());
    assert_eq!(t.scan(true,30,0).unwrap(),TimerOutput{q:true,et:30});
    assert_eq!(t.scan(false,30,10).unwrap(),TimerOutput::default());
    assert!(t.scan(true,0,0).unwrap().q);
}
#[test]
fn tof_legacy_keeps_et_after_timeout(){
    let mut t=Tof::default();
    assert_eq!(t.scan(false,25,10).unwrap(),TimerOutput::default());
    assert!(t.scan(true,25,10).unwrap().q);
    assert_eq!(t.scan(false,25,10).unwrap(),TimerOutput{q:true,et:10});
    assert_eq!(t.scan(false,25,20).unwrap(),TimerOutput{q:false,et:25});
    assert_eq!(t.scan(false,25,100).unwrap(),TimerOutput{q:false,et:25});
    assert_eq!(t.scan(true,25,10).unwrap(),TimerOutput{q:true,et:0});
}
#[test]
fn tp_ignores_retrigger_and_captures_preset(){
    let mut t=Tp::default();
    assert_eq!(t.scan(true,30,10).unwrap(),TimerOutput{q:true,et:0});
    assert_eq!(t.scan(false,50,10).unwrap(),TimerOutput{q:true,et:10});
    assert_eq!(t.scan(true,50,10).unwrap(),TimerOutput{q:true,et:20});
    assert_eq!(t.scan(true,50,10).unwrap(),TimerOutput{q:false,et:30});
    assert!(!t.scan(true,50,10).unwrap().q);
    t.scan(false,50,10).unwrap();
    assert!(t.scan(true,50,10).unwrap().q);
}
#[test]
fn retentive_timer_and_saturating_elapsed(){
    let mut t=Tonr::default();
    assert_eq!(t.scan(true,false,30,15).unwrap().et,15);
    assert_eq!(t.scan(false,false,30,100).unwrap().et,15);
    assert!(t.scan(true,false,30,15).unwrap().q);
    assert_eq!(t.scan(true,true,30,100).unwrap(),TimerOutput::default());
    let mut t=Ton::default();t.scan(true,i64::MAX,i64::MAX-1).unwrap();
    assert_eq!(t.scan(true,i64::MAX,10).unwrap().et,i64::MAX);
}
#[test]
fn ctu_legacy_edges_reset_and_preset(){
    let mut c=Ctu::default();
    assert_eq!(c.scan(true,false,2).unwrap().cv,1);
    assert_eq!(c.scan(true,false,2).unwrap().cv,1);
    c.scan(false,false,2).unwrap();
    assert!(c.scan(true,false,2).unwrap().q);
    assert_eq!(c.scan(true,true,2).unwrap().cv,0);
    assert_eq!(c.scan(true,false,2).unwrap().cv,1);
}
#[test]
fn ctd_legacy_load_edges_and_zero_floor(){
    let mut c=Ctd::default();
    assert_eq!(c.scan(true,true,2).cv,2);
    assert_eq!(c.scan(true,false,2).cv,1);
    assert_eq!(c.scan(true,false,2).cv,1);
    c.scan(false,false,2);
    assert!(c.scan(true,false,2).q);
    c.scan(false,false,2);
    assert_eq!(c.scan(true,false,2).cv,0);
}
#[test]
fn ctud_priority_cancel_and_bounds(){
    let mut c=Ctud::default();
    assert_eq!(c.scan(true,true,false,false,10).cv,0);
    c.scan(false,false,false,true,i32::MAX);
    assert_eq!(c.scan(true,false,false,false,10).cv,i32::MAX);
    assert_eq!(c.scan(true,false,true,true,10).cv,0);
    assert_eq!(c.scan(true,false,false,false,10).cv,0);
    c.scan(false,false,false,true,i32::MIN);
    assert_eq!(c.scan(false,true,false,false,10).cv,i32::MIN);
}
#[test]
fn edges_latches_and_instance_isolation(){
    let (mut a,mut b)=(RisingEdge::default(),RisingEdge::default());
    assert!(a.scan(true));assert!(!a.scan(true));assert!(b.scan(true));
    a.scan(false);assert!(a.scan(true));a.reset();assert!(a.scan(true));
    let mut f=FallingEdge::default();assert!(!f.scan(false));f.scan(true);assert!(f.scan(false));assert!(!f.scan(false));
    let mut sr=Sr::default();let mut rs=Rs::default();
    assert!(sr.scan(true,true));assert!(!rs.scan(true,true));assert!(sr.scan(false,false));
    assert!(!sr.scan(false,true));assert!(rs.scan(true,false));assert!(rs.scan(false,false));
}
