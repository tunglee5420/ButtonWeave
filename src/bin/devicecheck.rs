#[path = "../iohid.rs"]
mod iohid;
#[path = "../hidpp.rs"]
mod hidpp;

use hidpp::{DeviceSession, Hidpp, FEAT_SMART_SHIFT, FEAT_THUMB_WHEEL};

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_else(|| "status".to_string());
    let (t, _rx) = Hidpp::open().expect("open");
    let s = DeviceSession::discover(&t).expect("discover");
    let tw_idx = s.index(FEAT_THUMB_WHEEL).expect("thumb wheel feature");
    let ss_idx = s.index(FEAT_SMART_SHIFT).expect("smart shift feature");
    let report = |label: &str| {
        let controls = s.read_controls(&t).unwrap_or_default();
        println!("--- {label}");
        println!("tw mode: {:?}", t.request(tw_idx, 0x10, &[]));
        println!("smartshift: {:?}", t.request(ss_idx, 0x00, &[]));
        for c in &controls {
            if c.is_divertable() && !c.is_virtual() && c.cid != 0x50 && c.cid != 0x51 {
                println!(
                    "cid=0x{:04X} flags=0x{:04X} mapped=0x{:04X} diverted={}",
                    c.cid,
                    c.mapping_flags,
                    c.mapped_to,
                    c.is_diverted()
                );
            }
        }
    };
    report("before");
    if arg == "clean" {
        let controls = s.read_controls(&t).unwrap_or_default();
        for c in &controls {
            if c.is_divertable()
                && !c.is_virtual()
                && c.cid != 0x50
                && c.cid != 0x51
                && c.is_diverted()
                && c.mapping_flags & 0x0004 == 0
            {
                let r = s.set_cid_reporting(&t, c.cid, false, Some(c.mapped_to));
                println!("release cid 0x{:04X}: {r:?}", c.cid);
            }
        }
        let inv = s.read_thumbwheel_mode(&t).map(|m| m.1).unwrap_or(false);
        println!("thumbwheel native: {:?}", s.set_thumbwheel_mode(&t, false, inv));
        report("after");
    } else if arg == "thumb-on" {
        let inv = s.read_thumbwheel_mode(&t).map(|m| m.1).unwrap_or(false);
        println!("thumbwheel on: {:?}", s.set_thumbwheel_mode(&t, true, inv));
        report("after");
    } else if arg == "thumb-off" {
        let inv = s.read_thumbwheel_mode(&t).map(|m| m.1).unwrap_or(false);
        println!("thumbwheel off: {:?}", s.set_thumbwheel_mode(&t, false, inv));
        report("after");
    } else if arg == "ratchet" {
        // Restore the factory-style ratcheted damping observed on this mouse
        // (mode 2 = ratchet, threshold 12).
        println!("smartshift ratchet: {:?}", t.request(ss_idx, 0x10, &[2, 12]));
        report("after");
    }
}
