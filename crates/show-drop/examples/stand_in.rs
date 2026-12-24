//! A stand-in Dropbox and an invented show, for trying the app by hand:
//!
//!     cargo run --example stand_in
//!     LEMG_STAND_IN_DROPBOX=<printed address> LEMG_DROPBOX_APP_KEY=test-key npm run tauri dev
#[path = "../tests/common/mod.rs"]
mod common;
use common::*;

fn main() {
    let m = Mock::start();
    let v = Drive::new();
    let r = "20261119-20_Harbor Labs_Founders Week";
    for (day, date) in [("Day 1", "2026-11-19"), ("Day 2", "2026-11-20")] {
        for (name, time) in [("Opening Remarks", "09:00"), ("Investor Panel", "10:30")] {
            let at = format!("{date} {time}");
            v.film(&format!("{r}/{day}/{name}/{name} - Program.mp4"), &at, 40, &format!("p{day}{name}"));
            v.film(&format!("{r}/{day}/{name}/{name} - CAM 1.mp4"), &at, 40, &format!("1{day}{name}"));
            v.film(&format!("{r}/{day}/{name}/{name} - CAM 2.mp4"), &at, 40, &format!("2{day}{name}"));
        }
    }
    v.film(&format!("{r}/Day 1/Opening Remarks/Opening Remarks - CAM 3.mp4"), "2026-11-19 09:00", 40, "black");
    v.film(&format!("{r}/Day 2/HyperDeck_0007.mp4"), "2026-11-20 14:00", 25, "deck");
    v.film(&format!("{r}/Day 2/HyperDeck_0008.mov"), "2026-11-20 14:00", 25, "deck2");
    v.write(&format!("{r}/Day 1/notes.txt"), b"call sheet");
    let whole = std::fs::read(v.at(&format!("{r}/Day 2/Investor Panel/Investor Panel - CAM 2.mp4"))).unwrap();
    v.write(&format!("{r}/Day 2/Investor Panel/Investor Panel - CAM 4.mp4"), &whole[..whole.len() / 3]);
    println!("dropbox {}\nshow {}", m.url, v.at(r).display());
    // Type "tree" to see what arrived; the rest make trouble on purpose.
    for line in std::io::stdin().lines().map_while(Result::ok) {
        match line.trim() {
            "tree" => m.w().tree().iter().for_each(|t| println!("{t}")),
            "offline" => m.w().offline = true,
            "online" => m.w().offline = false,
            "slow" => m.w().slow = 700,
            "fast" => m.w().slow = 0,
            "theirs" => m.w().put(&format!("/LEMG - Event Records/2026/Q4(OCT - DEC)/{r}/Day 1 - Thu Nov 19/01 Doors.mp4"), b"theirs"),
            _ => {}
        }
        println!("ok");
    }
}
