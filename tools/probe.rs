#[path = "../src/hidpp.rs"]
mod hidpp;
#[path = "../src/iohid.rs"]
mod iohid;

use hidpp::{DeviceSession, Hidpp};
use std::time::Duration;

fn main() {
    println!("permissions: {:?}", permissions_snapshot());
    let (transport, rx) = match Hidpp::open() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("OPEN FAILED: {e}");
            std::process::exit(1);
        }
    };
    println!("opened on HID++ index 0x{:02x}", transport.device_index());
    let session = match DeviceSession::discover(&transport) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("DISCOVER FAILED: {e}");
            std::process::exit(1);
        }
    };
    let meta = session.read_meta(&transport);
    println!("meta: {meta:#?}");
    match session.read_controls(&transport) {
        Ok(controls) => {
            let ridx = session.index(hidpp::FEAT_REPROG_CONTROLS_V4).unwrap();
            for c in &controls {
                println!(
                    "#{:02} cid=0x{:04X} task=0x{:04X} flags=0x{:04X} (div={} rep={} virt={} pers={}) pos={} group={} gmask=0x{:02X} mflags=0x{:04X} mapped=0x{:04X}",
                    c.index, c.cid, c.task_id, c.flags,
                    c.flags & 0x20 != 0, c.flags & 0x10 != 0, c.flags & 0x80 != 0, c.flags & 0x40 != 0,
                    c.pos, c.group, c.group_mask, c.mapping_flags, c.mapped_to
                );
                if c.cid == 0x0053 || c.cid == 0x0052 {
                    let raw = transport.request(ridx, 0x20, &c.cid.to_be_bytes());
                    println!("    raw getCidReporting(0x{:04X}) = {:02X?}", c.cid, raw);
                }
            }
        }
        Err(e) => eprintln!("READ CONTROLS FAILED: {e}"),
    }
    println!("waiting 1s for any notifications...");
    let deadline = std::time::Instant::now() + Duration::from_millis(1000);
    while std::time::Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(150)) {
            Ok(ev) => println!("event: {ev:?}"),
            Err(_) => {}
        }
    }
    transport.shutdown();
}

fn permissions_snapshot() -> (bool, bool) {
    #[link(name = "IOKit", kind = "framework")]
    extern "C" {
        fn IOHIDCheckAccess(request_type: u32) -> u32;
    }
    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> u8;
    }
    unsafe { (IOHIDCheckAccess(1) == 0, AXIsProcessTrusted() != 0) }
}
