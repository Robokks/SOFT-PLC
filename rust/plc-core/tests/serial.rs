use softplc_core::serial::{SerialConfig,SerialWire};
use serialport::{Parity,StopBits};
#[test]
fn rejects_bad_serial_configuration_without_opening_device(){
 assert!(SerialWire::open(SerialConfig{port:"socket://127.0.0.1:1",baud:19200,parity:Parity::Even,stop_bits:StopBits::One}).is_err());
 assert!(SerialWire::open(SerialConfig{port:"",baud:19200,parity:Parity::Even,stop_bits:StopBits::One}).is_err());
}
#[cfg(unix)]
#[test]
fn actual_os_pty_serial_multiunit_wire(){
 use softplc_core::modbus::{crc16,Rtu,Transport};
 use std::{io::{Read,Write},thread,time::{Duration,Instant}};
 use serialport::{SerialPort,TTYPort};
 let(mut master,slave)=TTYPort::pair().unwrap();
 master.set_timeout(Duration::from_secs(3)).unwrap();
 let peer=thread::spawn(move||{
  for unit in [1u8,2]{
   let mut req=[0;8];master.read_exact(&mut req).unwrap();
   assert_eq!(&req[..6],&[unit,3,0,0,0,1]);
   assert_eq!(crc16(&req[..6]),u16::from_le_bytes([req[6],req[7]]));
   let mut reply=vec![unit,3,2,0,unit];reply.extend(crc16(&reply).to_le_bytes());
   master.write_all(&reply[..3]).unwrap();master.write_all(&reply[3..]).unwrap();
  }
  // Keep the PTY open until the final reply has been read.
  thread::sleep(Duration::from_millis(50));
 });
 let mut rtu=Rtu::new(SerialWire::from_port(Box::new(slave)),19200,11).unwrap();
 for unit in [1u8,2]{assert_eq!(rtu.request(unit,&[3,0,0,0,1],Instant::now()+Duration::from_secs(2)).unwrap(),vec![3,2,0,unit]);}
 peer.join().unwrap();
}
