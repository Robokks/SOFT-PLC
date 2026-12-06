use softplc_platform::{Config,Guard,available_cores};
#[test]fn default_and_invalid_configuration(){
 Guard::apply(Config::default()).unwrap().restore().unwrap();
 assert!(Guard::apply(Config{realtime:true,core:None,fifo_priority:1}).is_err());
 assert!(Guard::apply(Config{realtime:true,core:Some(0),fifo_priority:0}).is_err());
 assert!(Guard::apply(Config{core:Some(usize::MAX),..Default::default()}).is_err());
}
#[cfg(any(windows,target_os="linux"))]
#[test]fn pin_and_restore_on_owned_thread(){
 std::thread::spawn(||{
  let before=available_cores().unwrap();assert!(!before.is_empty());
  let core=before[0];let g=Guard::apply(Config{core:Some(core),..Default::default()}).unwrap();
  // Linux reports current thread's affinity. Windows reports process mask;
  // SetThreadAffinityMask itself verifies the selected thread on success.
  #[cfg(target_os="linux")]assert_eq!(available_cores().unwrap(),vec![core]);
  g.restore().unwrap();assert_eq!(available_cores().unwrap(),before);
 }).join().unwrap();
}
