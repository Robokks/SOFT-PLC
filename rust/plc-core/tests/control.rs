use softplc_core::control::*;
#[test]
fn pid_proportional_and_derivative(){
    let mut p=Pid::default();
    let c=PidConfig{kp:2.0,ki:0.0,kd:1.0,min:-100.0,max:100.0};
    assert_eq!(p.scan(c,10.0,5.0,1.0).unwrap(),10.0);
    assert_eq!(p.scan(c,10.0,6.0,1.0).unwrap(),7.0);
    assert_eq!(p.scan(c,20.0,6.0,1.0).unwrap(),28.0);
}
#[test]
fn pid_antiwindup_and_invalid_state(){
    let mut p=Pid::default();
    let c=PidConfig{kp:1.0,ki:1.0,kd:0.0,min:-10.0,max:10.0};
    for _ in 0..100{assert_eq!(p.scan(c,20.0,0.0,1.0).unwrap(),10.0);}
    assert_eq!(p.scan(c,0.0,0.0,1.0).unwrap(),0.0);
    assert_eq!(p.scan(c,1.0,0.0,1.0).unwrap(),2.0);
    assert!(p.scan(c,100.0,0.0,0.0).is_err());
    assert_eq!(p.scan(c,1.0,0.0,1.0).unwrap(),3.0);
    p.reset();assert_eq!(p.scan(c,0.0,0.0,1.0).unwrap(),0.0);
}
#[test]
fn ramp_asymmetric_and_no_overshoot(){
    let mut r=RateLimiter::new(0.0).unwrap();
    assert_eq!(r.scan(10.0,4.0,2.0,0.5).unwrap(),2.0);
    assert_eq!(r.scan(3.0,4.0,2.0,1.0).unwrap(),3.0);
    assert_eq!(r.scan(-5.0,4.0,2.0,1.0).unwrap(),1.0);
    assert!(r.scan(0.0,-1.0,2.0,1.0).is_err());
    assert_eq!(r.value(),1.0);
}
#[test]
fn overlapping_copy_and_atomic_bounds(){
    let mut a=[1,2,3,4,5];
    move_block(&mut a,0,1,4).unwrap();assert_eq!(a,[1,1,2,3,4]);
    move_block(&mut a,1,0,4).unwrap();assert_eq!(a,[1,2,3,4,4]);
    assert!(move_block(&mut a,0,usize::MAX,2).is_err());
    assert_eq!(a,[1,2,3,4,4]);
    fill_block(&mut a,1,2,9).unwrap();assert_eq!(a,[1,9,9,4,4]);
    assert!(fill_block(&mut a,4,2,0).is_err());assert_eq!(a,[1,9,9,4,4]);
}
