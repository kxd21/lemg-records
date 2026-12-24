//! Real little recordings, sorted. Client and show names here are invented.
mod common;
use common::*;
use show_drop::plan::{build, Answers, Convert, Existing};

fn d(s: &str) -> chrono::NaiveDate {
    s.parse().unwrap()
}

/// The common LEMG case: a switcher project per day with the program on top
/// and the cameras in "Video ISO Files", plus everything that gets in the way.
#[test]
fn a_switcher_drive_sorts_itself_with_no_questions() {
    let v = Drive::new();
    let r = "20261119-20_Harbor Labs_Founders Week";
    for (day, date) in [("Day 1", "2026-11-19"), ("Day 2", "2026-11-20")] {
        for (clip, time) in [("01", "09:00"), ("02", "10:00")] {
            let at = format!("{date} {time}");
            v.film(&format!("{r}/{day}/Founders/Founders {clip}.mp4"), &at, 20, &format!("p{day}{clip}"));
            for cam in ["CAM 1", "CAM 2"] {
                v.film(&format!("{r}/{day}/Founders/Video ISO Files/Founders {cam} {clip}.mp4"), &at, 20, &format!("{cam}{day}{clip}"));
            }
            if have_ffmpeg() {
                v.film(&format!("{r}/{day}/Founders/Video ISO Files/Founders CAM 5 {clip}.mp4"), &at, 20, "black");
            }
        }
    }
    v.write(&format!("{r}/Day 1/Founders/Founders.drp"), b"project");
    v.write(&format!("{r}/Day 1/Founders/._Founders 01.mp4"), b"mac junk");
    std::fs::copy(v.at(&format!("{r}/Day 1/Founders/Founders 01.mp4")), v.at(&format!("{r}/Day 1/Founders 01 copy.mp4"))).unwrap();
    // The recorder lost power: the end of the file is missing.
    let whole = std::fs::read(v.at(&format!("{r}/Day 1/Founders/Video ISO Files/Founders CAM 2 01.mp4"))).unwrap();
    v.write(&format!("{r}/Day 1/Founders/Video ISO Files/Founders CAM 3 01.mp4"), &whole[..whole.len() / 2]);
    let before = v.fingerprint();

    let p = build(&scan(&path_of(&v.at(r))), &Answers::default(), None);
    assert_eq!(asks(&p), Vec::<String>::new());
    assert!(p.ready);
    assert_eq!((p.year.as_str(), p.quarter, p.folder.as_str()), ("2026", 4, r));
    let mut want = vec![];
    for (day, date) in [("Day 1", "Thu Nov 19"), ("Day 2", "Fri Nov 20")] {
        for s in ["01 9-00 AM Session", "02 10-00 AM Session"] {
            want.push(format!("{day} - {date}/{s}.mp4"));
            want.push(format!("{day} - {date}/Camera Angles/{s}/{s} - CAM 1.mp4"));
            want.push(format!("{day} - {date}/Camera Angles/{s}/{s} - CAM 2.mp4"));
        }
    }
    want.sort();
    assert_eq!(tos(&p), want);
    assert_eq!(p.not_recordings, 1, "only the project file; Mac junk is invisible");
    assert!(!have_ffmpeg() || reason(&p, "Founders CAM 5 01.mp4").contains("black"));
    assert!(reason(&p, "Founders CAM 3 01.mp4").contains("cut short"));
    assert!(reason(&p, "Founders 01 copy.mp4").contains("exact copy") || p.left_out.iter().any(|l| l.reason.contains("exact copy")));
    assert_eq!(v.fingerprint(), before, "the drive was only read");
}

#[test]
fn a_folder_already_in_lemg_order_keeps_its_names_and_numbers() {
    let v = Drive::new();
    let r = "20261119_Harbor Labs_Demo Day/Day 1 - Thu Nov 19";
    // Numbered against the clock on purpose: the numbers win.
    v.film(&format!("{r}/01 Opening - Dana & Lee.mp4"), "2026-11-19 11:00", 10, "a");
    v.film(&format!("{r}/02 Keynote.mp4"), "2026-11-19 09:00", 10, "b");
    v.film(&format!("{r}/Camera Angles/02 Keynote/02 Keynote - CAM 1.mp4"), "2026-11-19 09:00", 10, "c");
    v.film(&format!("{r}/Camera Angles/02 Keynote/02 Keynote - Slides.mp4"), "2026-11-19 09:00", 10, "d");
    v.film(&format!("{r}/Full Recordings (Unclipped)/CAM 1.mp4"), "2026-11-19 09:00", 40, "e");
    let p = build(&scan(&path_of(&v.at("20261119_Harbor Labs_Demo Day"))), &Answers::default(), None);
    assert_eq!(asks(&p), Vec::<String>::new());
    assert_eq!(
        tos(&p),
        [
            "Day 1 - Thu Nov 19/01 Opening - Dana & Lee.mp4".to_string(),
            "Day 1 - Thu Nov 19/02 Keynote.mp4".into(),
            "Day 1 - Thu Nov 19/Camera Angles/02 Keynote/02 Keynote - CAM 1.mp4".into(),
            "Day 1 - Thu Nov 19/Camera Angles/02 Keynote/02 Keynote - Slides.mp4".into(),
        ]
        .iter()
        .map(|s| s.replace("Day 1 - Thu Nov 19/", ""))
        .collect::<Vec<_>>(),
        "a one-day show has no day folder"
    );
    assert!(reason(&p, "(Unclipped)/CAM 1.mp4").contains("uncut"));
}

#[test]
fn an_unlabeled_drive_asks_only_what_it_cannot_know() {
    let v = Drive::new();
    for (clip, t) in [("0001", "09:00"), ("0002", "13:00")] {
        for ch in 1..=3 {
            v.film(&format!("AJA-ExFAT/Clip_ch{ch}_{clip}.mov"), &format!("2026-10-12 {t}"), 15, &format!("{ch}{clip}"));
        }
    }
    let s = scan(&path_of(&v.at("AJA-ExFAT")));
    let mut a = Answers::default();
    let p = build(&s, &a, None);
    assert_eq!(asks(&p), ["show", "channel:Channel 1", "channel:Channel 2", "channel:Channel 3"], "six files, four questions");
    assert!(!p.ready);
    assert_eq!((p.start, p.end), (Some(d("2026-10-12")), Some(d("2026-10-12"))), "dates came from the recordings");
    a.client = Some("Harbor Credit Union".into());
    a.show = Some("All Hands".into());
    for (c, r) in [("Channel 1", "CAM 1"), ("Channel 2", "Slides"), ("Channel 3", "Program")] {
        a.channels.insert(c.into(), r.into());
    }
    let p = build(&s, &a, None);
    assert!(p.ready, "{:#?}", p.questions);
    assert_eq!(p.folder, "20261012_Harbor Credit Union_All Hands");
    let key = p.days[0].sessions[0].key.clone();
    a.session_titles.insert(key.clone(), "Morning: Welcome?".into());
    let p = build(&s, &a, None);
    assert_eq!(
        tos(&p),
        [
            "01 Morning- Welcome.mov",
            "02 1-00 PM Session.mov",
            "Camera Angles/01 Morning- Welcome/01 Morning- Welcome - CAM 1.mov",
            "Camera Angles/01 Morning- Welcome/01 Morning- Welcome - Slides.mov",
            "Camera Angles/02 1-00 PM Session/02 1-00 PM Session - CAM 1.mov",
            "Camera Angles/02 1-00 PM Session/02 1-00 PM Session - Slides.mov",
        ]
    );
    // Run-of-show order can be changed by hand.
    a.session_order = vec![p.days[0].sessions[1].key.clone(), key];
    assert!(tos(&build(&s, &a, None))[0].starts_with("01 1-00 PM"));
}

#[test]
fn separate_recorders_meet_by_the_clock() {
    let v = Drive::new();
    let r = "20260914_Harbor_Summit";
    v.film(&format!("{r}/Program/HyperDeck_0007.mp4"), "2026-09-14 09:00", 30, "a");
    v.film(&format!("{r}/CAM 1/C0031.mp4"), "2026-09-14 09:01", 30, "b");
    v.film(&format!("{r}/CAM 2/A001_C002.mp4"), "2026-09-14 09:00", 31, "c");
    v.film(&format!("{r}/Program/HyperDeck_0008.mp4"), "2026-09-14 11:00", 30, "d");
    v.film(&format!("{r}/CAM 1/C0032.mp4"), "2026-09-14 11:00", 30, "e");
    let p = build(&scan(&path_of(&v.at(r))), &Answers::default(), None);
    assert_eq!(asks(&p), Vec::<String>::new());
    assert_eq!(p.quarter, 3);
    let s = &p.days[0].sessions;
    assert_eq!(s.iter().map(|s| s.files.len()).collect::<Vec<_>>(), [3, 2], "{:#?}", tos(&p));
}

#[test]
fn a_camera_left_rolling_is_held_back_not_guessed() {
    let v = Drive::new();
    let r = "20260914_Harbor_Summit";
    for (n, t) in [("01 Welcome", "09:00"), ("02 Panel", "09:20"), ("03 Awards", "09:40")] {
        v.film(&format!("{r}/{n}.mp4"), &format!("2026-09-14 {t}"), 15, n);
    }
    v.film(&format!("{r}/CAM 1/C0001.mp4"), "2026-09-14 08:55", 70, "roll");
    let s = scan(&path_of(&v.at(r)));
    let mut a = Answers::default();
    let p = build(&s, &a, None);
    assert!(p.ready);
    assert_eq!(p.files, 3);
    assert!(reason(&p, "C0001.mp4").contains("across several sessions"));
    a.include.insert(p.left_out[0].id.clone());
    let p = build(&s, &a, None);
    assert!(tos(&p).contains(&"Camera Angles/Full Recordings/C0001.mp4".to_string()), "{:#?}", tos(&p));
}

#[test]
fn clocks_that_are_wrong_or_missing() {
    let v = Drive::new();
    let r = "20261119-20_Harbor_Week";
    v.film(&format!("{r}/02 Keynote/PGM.mp4"), "2026-11-19 09:00", 10, "a");
    // This camera thinks it is 2019, but it sits in the session's folder.
    v.film(&format!("{r}/02 Keynote/CAM 1.mp4"), "2019-01-01 00:00", 10, "b");
    // Past midnight is still the night before.
    v.film(&format!("{r}/03 After Party/PGM.mp4"), "2026-11-20 00:30", 10, "c");
    // And this one proves nothing about its day.
    v.film(&format!("{r}/09 Mystery/PGM.mp4"), "2019-01-01 00:00", 10, "d");
    let s = scan(&path_of(&v.at(r)));
    let mut a = Answers::default();
    let p = build(&s, &a, None);
    assert_eq!(p.questions.len(), 1, "{:#?}", p.questions);
    assert_eq!(p.questions[0].kind, "day");
    a.session_days.insert(p.questions[0].about.clone(), 2);
    let p = build(&s, &a, None);
    assert!(p.ready);
    assert_eq!(
        tos(&p),
        [
            "Day 1 - Thu Nov 19/01 Keynote.mp4",
            "Day 1 - Thu Nov 19/02 After Party.mp4",
            "Day 1 - Thu Nov 19/Camera Angles/01 Keynote/01 Keynote - CAM 1.mp4",
            "Day 2 - Fri Nov 20/01 Mystery.mp4",
        ]
    );
}

#[test]
fn a_second_drive_joins_the_same_show() {
    let v = Drive::new();
    v.film("USB/Closing/PGM.mp4", "2026-11-20 15:00", 10, "a");
    v.film("USB/Closing/CAM 1.mp4", "2026-11-20 15:00", 10, "b");
    v.film("USB/Keynote/CAM 2.mp4", "2026-11-19 09:00", 10, "c");
    let there = Existing {
        folder: "20261118-20_Harbor_Week".into(),
        files: vec![
            "Day 1 - Thu Nov 19/01 Opening.mp4".into(),
            "Day 1 - Thu Nov 19/02 Keynote.mp4".into(),
            "Day 1 - Thu Nov 19/Camera Angles/02 Keynote/02 Keynote - CAM 1.mp4".into(),
        ],
    };
    let p = build(&scan(&path_of(&v.at("USB"))), &Answers::default(), Some(&there));
    assert_eq!(asks(&p), Vec::<String>::new());
    assert_eq!(p.folder, there.folder);
    assert_eq!(
        tos(&p),
        [
            "Day 1 - Thu Nov 19/Camera Angles/02 Keynote/02 Keynote - CAM 2.mp4",
            "Day 2 - Fri Nov 20/01 Closing.mp4",
            "Day 2 - Fri Nov 20/Camera Angles/01 Closing/01 Closing - CAM 1.mp4",
        ],
        "same session keeps its number, new day gets the next one"
    );
}

#[test]
fn a_drive_from_the_middle_of_a_show_asks_which_day() {
    let v = Drive::new();
    let r = "20261118-20_Harbor_Week";
    v.film(&format!("{r}/Panel/PGM.mp4"), "2026-11-20 15:00", 10, "a");
    let s = scan(&path_of(&v.at(r)));
    let p = build(&s, &Answers::default(), None);
    assert_eq!(asks(&p), ["first_day"]);
    let p = build(&s, &Answers { first_day: Some(2), ..Default::default() }, None);
    assert_eq!(tos(&p), ["Day 2 - Fri Nov 20/01 Panel.mp4"]);
}

#[test]
fn odd_names_parts_and_formats() {
    let v = Drive::new();
    let r = "20261119_Harbor_Fête";
    v.film(&format!("{r}/01 Café Q&A: “What’s next?” 🎤/PGM - Part 1 of 2.mp4"), "2026-11-19 09:00", 10, "a");
    v.film(&format!("{r}/01 Café Q&A: “What’s next?” 🎤/PGM - Part 2 of 2.mp4"), "2026-11-19 09:10", 10, "b");
    v.film_with(&format!("{r}/02 Loyalty Program Update.mov"), "2026-11-19 10:00", 1, "c", &["-c:v", "prores_ks", "-profile:v", "0"]);
    v.write(&format!("{r}/empty.mp4"), b"");
    v.write(&format!("{r}/notes.mp4"), b"this is a text file someone renamed");
    let s = scan(&path_of(&v.at(r)));
    let mut a = Answers::default();
    let p = build(&s, &a, None);
    assert_eq!(
        tos(&p),
        ["01 Café Q&A- “What’s next” 🎤 - Part 1.mp4", "01 Café Q&A- “What’s next” 🎤 - Part 2.mp4", "02 Loyalty Program Update.mov"]
    );
    assert!(reason(&p, "empty.mp4").contains("empty"));
    assert!(reason(&p, "notes.mp4").contains("isn't a readable video"));
    assert_eq!(p.hard_to_open, 1, "ProRes is flagged");
    if !have_ffmpeg() {
        return;
    }
    a.convert = Convert::HardToOpen;
    let p = build(&s, &a, None);
    assert_eq!(p.hard_to_open, 0);
    assert_eq!(p.all_files().filter(|f| f.convert).map(|f| f.to.as_str()).collect::<Vec<_>>(), ["02 Loyalty Program Update.mp4"]);
}

/// A coworker's Mac with nothing extra installed.
#[test]
fn works_without_ffmpeg() {
    let v = Drive::new();
    let r = "20261119_Harbor_Demo";
    v.film(&format!("{r}/01 Opening/PGM.mp4"), "2026-11-19 09:00", 10, "a");
    let cut = std::fs::read(v.film(&format!("{r}/01 Opening/CAM 1.mp4"), "2026-11-19 09:00", 10, "b")).unwrap();
    v.write(&format!("{r}/01 Opening/CAM 2.mp4"), &cut[..cut.len() * 2 / 3]);
    let p = build(&scan_plain(&path_of(&v.at(r))), &Answers { convert: Convert::All, ..Default::default() }, None);
    assert!(p.ready && !p.can_convert);
    assert_eq!(tos(&p), ["01 Opening.mp4", "Camera Angles/01 Opening/01 Opening - CAM 1.mp4"]);
    assert!(p.all_files().all(|f| !f.convert && f.duration_ms == Some(600_000)), "{:#?}", p);
    assert!(reason(&p, "CAM 2.mp4").contains("cut short"));
}

#[test]
fn dropping_loose_files_or_overlapping_folders() {
    let v = Drive::new();
    let a = v.film("USB/01 Talk.mp4", "2026-11-19 09:00", 5, "a");
    let s = scan(&[v.at("USB"), a.clone(), v.at("USB")]);
    assert_eq!(s.files.len(), 1);
    assert_eq!(scan(&[a]).files.len(), 1);
}

#[test]
fn two_unlabeled_recorders_at_the_same_moment_are_asked_about() {
    let v = Drive::new();
    let r = "20261119_Harbor Labs_Demo Day";
    v.film(&format!("{r}/HyperDeck_0007.mp4"), "2026-11-19 14:00", 25, "a");
    v.film(&format!("{r}/HyperDeck_0008.mov"), "2026-11-19 14:00", 25, "b");
    let s = scan_plain(&path_of(&v.at(r)));
    let p = build(&s, &Answers::default(), None);
    assert_eq!(p.questions.iter().map(|q| q.kind.as_str()).collect::<Vec<_>>(), ["angle", "angle"]);
    let angles = p.questions.iter().zip(["Program", "Slides"]).map(|(q, x)| (q.about.clone(), x.to_string())).collect();
    let p = build(&s, &Answers { angles, ..Default::default() }, None);
    assert!(p.ready);
    assert_eq!(tos(&p), ["01 2-00 PM Session.mp4", "Camera Angles/01 2-00 PM Session/01 2-00 PM Session - Slides.mov"]);
}

#[test]
fn a_channel_nobody_needs_can_be_left_out_in_one_answer() {
    let v = Drive::new();
    let r = "20261119_Harbor Labs_Demo Day";
    for (hour, n) in [("09:00", "01"), ("10:00", "02")] {
        for ch in ["1", "2"] {
            v.film(&format!("{r}/CH{ch}/Channel {ch} {n}.mp4"), &format!("2026-11-19 {hour}"), 20, &format!("{ch}{n}"));
        }
    }
    let s = scan_plain(&path_of(&v.at(r)));
    let asked = build(&s, &Answers::default(), None);
    let abouts: Vec<String> = asked.questions.iter().filter(|q| q.kind == "channel").map(|q| q.about.clone()).collect();
    assert_eq!(abouts.len(), 2, "{:#?}", asked.questions);
    let channels = [(abouts[0].clone(), "Program".to_string()), (abouts[1].clone(), "Leave out".to_string())].into();
    let p = build(&s, &Answers { channels, ..Default::default() }, None);
    assert!(p.ready, "{:#?}", p.questions);
    assert_eq!((p.files, p.left_out.len()), (2, 2));
}
