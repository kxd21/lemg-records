//! What a file or folder name can prove: the show, the day, the session and
//! which angle a recording is.
use chrono::{Datelike, NaiveDate};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
use unicode_normalization::UnicodeNormalization;

macro_rules! re {
    ($s:expr) => {{
        static R: OnceLock<Regex> = OnceLock::new();
        R.get_or_init(|| Regex::new($s).expect("regex"))
    }};
}

/// Lower-case letters and digits only, for comparing names.
pub fn key(s: &str) -> String {
    s.nfkd().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// A name every coworker's computer and Dropbox will accept.
pub fn safe_name(s: &str) -> String {
    let mapped: String = s
        .nfc()
        .filter(|c| !matches!(c, '<' | '>' | '"' | '?' | '*'))
        .map(|c| match c {
            '/' | '\\' | ':' | '|' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let mut out = mapped.split_whitespace().collect::<Vec<_>>().join(" ");
    while out.ends_with(['.', ' ']) {
        out.pop();
    }
    let out = out.trim_start().to_string();
    // Leave room for " - CAM 12 - Part 10.mp4" under Dropbox's 255 limit.
    let mut cut = String::new();
    for c in out.chars() {
        if cut.len() + c.len_utf8() > 160 {
            break;
        }
        cut.push(c);
    }
    cut.trim_end().to_string()
}

/// `20261119-20_Client_Show`, LEMG's show folder name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShowName {
    pub client: String,
    pub show: String,
    pub start: NaiveDate,
    pub end: NaiveDate,
}

pub fn parse_show_folder(name: &str) -> Option<ShowName> {
    let c = re!(r"^\s*(\d{8})(?:-(\d{8}|\d{4}|\d{2}))?_(.+)$").captures(name)?;
    let start = NaiveDate::parse_from_str(&c[1], "%Y%m%d").ok()?;
    let end = match c.get(2).map(|m| m.as_str()) {
        None => start,
        Some(d) if d.len() == 2 => start.with_day(d.parse().ok()?)?,
        Some(d) if d.len() == 4 => {
            let e = NaiveDate::from_ymd_opt(start.year(), d[..2].parse().ok()?, d[2..].parse().ok()?)?;
            if e < start { e.with_year(start.year() + 1)? } else { e }
        }
        Some(d) => NaiveDate::parse_from_str(d, "%Y%m%d").ok()?,
    };
    if end < start {
        return None;
    }
    let rest = c[3].trim();
    let (client, show) = match rest.split_once('_') {
        Some((a, b)) => (a.trim().to_string(), b.trim().to_string()),
        None => (String::new(), rest.to_string()),
    };
    Some(ShowName { client, show, start, end })
}

pub fn date_span(start: NaiveDate, end: NaiveDate) -> String {
    let head = start.format("%Y%m%d").to_string();
    if end <= start {
        head
    } else if (start.year(), start.month()) == (end.year(), end.month()) {
        format!("{head}-{}", end.format("%d"))
    } else if start.year() == end.year() {
        format!("{head}-{}", end.format("%m%d"))
    } else {
        format!("{head}-{}", end.format("%Y%m%d"))
    }
}

pub fn show_folder(n: &ShowName) -> String {
    // "_" separates the three parts, so it can't also appear inside one.
    let part = |s: &str| safe_name(&s.replace('_', " "));
    format!("{}_{}_{}", date_span(n.start, n.end), part(&n.client), part(&n.show))
}

pub fn quarter(d: NaiveDate) -> u32 {
    (d.month() - 1) / 3 + 1
}

/// Used only when the year has no folder for that quarter yet.
pub fn new_quarter_folder(q: u32) -> &'static str {
    match q {
        1 => "Q1(JAN - MAR)",
        2 => "Q2(APR - JUNE)",
        3 => "Q3(JULY - SEP)",
        _ => "Q4(OCT - DEC)",
    }
}

pub fn is_quarter_folder(name: &str, q: u32) -> bool {
    let c = re!(r"(?i)^\s*q([1-4])(?:[^0-9a-z]|$)").captures(name);
    c.is_some_and(|c| c[1].parse() == Ok(q))
}

pub fn day_folder(n: u32, date: Option<NaiveDate>) -> String {
    match date {
        Some(d) => format!("Day {n} - {}", d.format("%a %b %-d")),
        None => format!("Day {n}"),
    }
}

const NUMBER_WORDS: [&str; 10] = ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"];

/// "Day 2", "Day_Two", "GS_D3", "ABC26_D2-01".
pub fn day_number(s: &str) -> Option<u32> {
    let spaced = s.replace('_', " ");
    if let Some(c) = re!(r"(?i)\bday\s*-?\s*(\d{1,2}|one|two|three|four|five|six|seven|eight|nine|ten)\b").captures(&spaced) {
        let v = c[1].to_ascii_lowercase();
        let n = v.parse().ok().or_else(|| NUMBER_WORDS.iter().position(|w| *w == v).map(|i| i as u32 + 1));
        return n.filter(|n| (1..=31).contains(n));
    }
    let c = re!(r"\bD(\d{1,2})\b").captures(&spaced)?;
    c[1].parse().ok().filter(|n| (1..=31).contains(n))
}

/// A folder that is only a day: "Day 1 - Thu Nov 19", "GS_D3", "Friday 11-20".
pub fn is_day_only(s: &str) -> bool {
    let rest = strip_day(s);
    key(&rest).is_empty() || matches!(key(&rest).as_str(), "gs" | "general" | "generalsession" | "generalsessions")
}

pub fn strip_day(s: &str) -> String {
    let t = s.replace('_', " ");
    let t = re!(r"(?i)\bday\s*-?\s*(\d{1,2}|one|two|three|four|five|six|seven|eight|nine|ten)\b").replace_all(&t, " ");
    let t = re!(r"\bD\d{1,2}\b").replace_all(&t, " ");
    let t = re!(r"(?i)\b(mon|tues?|wed(nes)?|thu(rs)?|fri|sat(ur)?|sun)(day)?\b").replace_all(&t, " ");
    let t = re!(r"(?i)\b(jan(uary)?|feb(ruary)?|mar(ch)?|apr(il)?|may|june?|july?|aug(ust)?|sept?(ember)?|oct(ober)?|nov(ember)?|dec(ember)?)\.?\s+\d{1,2}\b(,?\s*20\d\d)?").replace_all(&t, " ");
    let t = re!(r"\b(20\d{6}|20\d\d-\d\d-\d\d|\d{1,2}[-/]\d{1,2}([-/]\d{2,4})?)\b").replace_all(&t, " ");
    tidy(&t)
}

/// A full date written in a name.
pub fn written_date(s: &str, near: Option<NaiveDate>) -> Option<NaiveDate> {
    let t = s.replace('_', " ");
    if let Some(c) = re!(r"\b(20\d\d)-?(\d\d)-?(\d\d)\b").captures(&t) {
        return NaiveDate::from_ymd_opt(c[1].parse().ok()?, c[2].parse().ok()?, c[3].parse().ok()?);
    }
    let year = near?.year();
    if let Some(c) = re!(r"(?i)\b(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\.?\s+(\d{1,2})\b").captures(&t) {
        let m = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"]
            .iter()
            .position(|m| *m == c[1].to_ascii_lowercase())? as u32;
        return NaiveDate::from_ymd_opt(year, m + 1, c[2].parse().ok()?);
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "name", rename_all = "snake_case")]
pub enum Role {
    Program,
    Cam(u32),
    Slides,
    Stream,
    Multiview,
    Audio(String),
    Other(String),
}

impl Role {
    pub fn label(&self) -> String {
        match self {
            Role::Program => "Program".into(),
            Role::Cam(n) => format!("CAM {n}"),
            Role::Slides => "Slides".into(),
            Role::Stream => "Stream".into(),
            Role::Multiview => "Multiview".into(),
            Role::Audio(s) | Role::Other(s) => s.clone(),
        }
    }

    /// What a person typed or picked.
    pub fn from_label(s: &str) -> Option<Role> {
        let t = safe_name(s);
        if t.is_empty() {
            return None;
        }
        Some(match read_role(&t).role {
            Some(r) => r,
            None => Role::Other(t),
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NameRead {
    pub role: Option<Role>,
    /// A recorder channel ("Channel 4") that doesn't say which angle it was.
    pub channel: Option<String>,
    /// Trailing clip number.
    pub clip: Option<u32>,
    pub part: Option<u32>,
    /// What is left once the angle, clip and part are taken out.
    pub base: String,
}

pub fn tidy(s: &str) -> String {
    let t = s.replace('_', " ");
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    let t = re!(r"(\s-)+\s").replace_all(&t, " - ").to_string();
    t.trim_matches(|c: char| c.is_whitespace() || matches!(c, '-' | ',' | '.')).to_string()
}

/// Read one file stem or one folder name.
pub fn read_role(raw: &str) -> NameRead {
    let mut out = NameRead::default();
    let mut s = raw.replace('_', " ");

    if let Some(m) = re!(r"(?i)\b(?:part|pt)\.?\s*(\d{1,2})\s+of\s+\d{1,2}\b").captures(&s) {
        out.part = m[1].parse().ok();
        s = s.replacen(&m[0], " ", 1);
    }

    // Numbered cameras can sit anywhere in the name.
    if let Some(m) = re!(r"(?i)\b(?:camera|cam)\s*-?\s*#?0?(\d{1,2})\b(?:\s*-?\s*(?:close|wide|tight|rear|audience|graphics|gfx)\b)?").captures(&s) {
        let n: u32 = m[1].parse().unwrap_or(0);
        let gfx = re!(r"(?i)graphics|gfx").is_match(&m[0]);
        out.role = Some(if gfx { Role::Slides } else { Role::Cam(n) });
        s = s.replacen(&m[0], " ", 1);
    } else if let Some(m) = re!(r"(?i)\b(?:(channel|ch|input|iso))\s*-?\s*0?(\d{1,2})\b").captures(&s) {
        let kind = match m[1].to_ascii_lowercase().as_str() {
            "input" => "Input",
            "iso" => "ISO",
            _ => "Channel",
        };
        out.channel = Some(format!("{kind} {}", &m[2]));
        s = s.replacen(&m[0], " ", 1);
    }

    // A clip counter at the very end: "Show 02", "Show CAM 1 02".
    let end = tidy(&s);
    if let Some(m) = re!(r"^(.*?)[\s-]+(\d{2,4})$").captures(&end) {
        let n: u32 = m[2].parse().unwrap_or(0);
        let year = (1990..=2100).contains(&n);
        if !year {
            out.clip = Some(n);
            s = m[1].to_string();
        }
    } else if re!(r"^\d{1,4}$").is_match(&end) && (out.role.is_some() || out.channel.is_some()) {
        out.clip = end.parse().ok();
        s = String::new();
    }

    // Words such as "program" also turn up in session titles, so they only
    // count at the start or end of the name.
    if out.role.is_none() {
        let t = tidy(&s);
        let words: [(&Regex, Role); 4] = [
            (re!(r"(?i)^(?:cam(?:era)?[\s-]*(?:switch(?:ed|er)?|cut)|switched|switcher|program(?:\s*feed)?|pgm|prg|prog)\b|\b(?:cam(?:era)?[\s-]*(?:switch(?:ed|er)?|cut)|switched|switcher|program(?:\s*feed)?|pgm|prg|prog)$"), Role::Program),
            (re!(r"(?i)^(?:gfx(?:\s*switch)?|graphics?|slides?|ppt|powerpoint)\b|\b(?:gfx(?:\s*switch)?|graphics?|slides?|ppt|powerpoint)$"), Role::Slides),
            (re!(r"(?i)^(?:multi[\s-]*view(?:er)?|quad[\s-]*view)\b|\b(?:multi[\s-]*view(?:er)?|quad[\s-]*view)$"), Role::Multiview),
            (re!(r"(?i)^(?:live\s*)?stream\b|\b(?:live\s*)?stream(?:\s*recording)?$"), Role::Stream),
        ];
        for (r, role) in words {
            if let Some(m) = r.find(&t) {
                s = format!("{} {}", &t[..m.start()], &t[m.end()..]);
                out.role = Some(role);
                out.channel = None;
                break;
            }
        }
    }
    if out.role.is_none() && out.channel.is_none() {
        let t = tidy(&s);
        if let Some(m) = re!(r"(?i)(?:^|\s-\s|^.*\s)(wide|tight|close|audience|rear|handheld|jib)$").captures(&t) {
            let w = m[1].to_string();
            let label = w[..1].to_uppercase() + &w[1..].to_lowercase();
            s = t[..t.len() - w.len()].to_string();
            out.role = Some(Role::Other(label));
        }
    }
    out.base = tidy(&s);
    out
}

/// Folders recorders and editors make that don't name a session.
pub fn is_generic_folder(s: &str) -> bool {
    let k = key(s);
    if k.is_empty() || k.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    const WORDS: &[&str] = &[
        "videoisofiles", "isofiles", "iso", "isos", "videofiles", "video", "videos", "media", "clips", "clip",
        "footage", "recordings", "recording", "records", "cameraangles", "angles", "individualcameras", "cameras",
        "cams", "audiofiles", "audio", "sessions", "dcim", "private", "stream", "contents", "untitled", "aja", "kipro",
        "hyperdeck", "atem", "export", "exports", "final", "finals", "dropbox", "dropboxupload", "upload", "driveroot",
        "generalsession", "generalsessions", "generalsessionfootage", "gs", "1080p", "raw", "ssd", "capture", "captures",
        "avchd", "bdmv",
    ];
    if WORDS.contains(&k.as_str()) {
        return true;
    }
    if re!(r"^(untitled|aja|kipro|ssd|disk|drive|usb|noname|hyperdeck)\d*(exfat)?\d*$").is_match(&k) {
        return true;
    }
    let r = read_role(s);
    (r.role.is_some() || r.channel.is_some()) && key(&r.base).is_empty()
}

/// Folders whose contents never belong in what the client sees.
pub fn set_aside_folder(s: &str) -> Option<&'static str> {
    let k = key(s);
    if k.contains("needtobedeleted") || k.contains("suggesteddelete") || k == "delete" || k == "trash" {
        Some("It's in a folder marked for deletion")
    } else if k.contains("unclipped") || k.starts_with("fullrecording") {
        Some("It's an uncut full recording")
    } else if k.starts_with("proxies") || k == "proxy" {
        Some("It's a small proxy copy, not the real recording")
    } else if k.contains("testrecord") || k == "test" || k == "tests" {
        Some("It's in a test folder")
    } else {
        None
    }
}

/// "02 Keynote - Name" → (Some(2), "Keynote - Name").
pub fn leading_number(s: &str) -> (Option<u32>, String) {
    let t = tidy(s);
    if let Some(c) = re!(r"^(\d{1,2})(?:\s*-\s+|\s+|\.\s*)(\D.*|\d{1,2}(?::\d\d)?\s*[ap]m\b.*)$").captures(&t) {
        return (c[1].parse().ok(), tidy(&c[2]));
    }
    (None, t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn show_folders_round_trip() {
        for (s, a, b) in [
            ("20261119-20_Harbor Labs_Founders Week", d(2026, 11, 19), d(2026, 11, 20)),
            ("20240627_Harbor Labs_Awards Night", d(2024, 6, 27), d(2024, 6, 27)),
            ("20250331-0402_HARBOR_Summit II", d(2025, 3, 31), d(2025, 4, 2)),
            ("20261230-20270102_Harbor_New Year", d(2026, 12, 30), d(2027, 1, 2)),
        ] {
            let n = parse_show_folder(s).unwrap();
            assert_eq!((n.start, n.end), (a, b), "{s}");
            assert_eq!(show_folder(&n), s);
        }
        assert!(parse_show_folder("20261345_Nope_X").is_none());
        assert!(parse_show_folder("Random folder").is_none());
        let n = ShowName { client: "A_B: C/D".into(), show: "What?*".into(), start: d(2026, 1, 2), end: d(2026, 1, 2) };
        assert_eq!(show_folder(&n), "20260102_A B- C-D_What");
    }

    #[test]
    fn quarters_match_however_they_were_typed() {
        assert!(is_quarter_folder("Q3(JULY - SEP)", 3));
        assert!(is_quarter_folder("Q3 (Jul-Sep)", 3));
        assert!(is_quarter_folder("q4", 4));
        assert!(!is_quarter_folder("Q3(JULY - SEP)", 4));
        assert!(!is_quarter_folder("Q32", 3));
        assert_eq!(quarter(d(2026, 12, 31)), 4);
        assert_eq!(quarter(d(2026, 1, 1)), 1);
    }

    #[test]
    fn days() {
        assert_eq!(day_number("Day 1 - Thu Nov 19"), Some(1));
        assert_eq!(day_number("Day_Two_Morning"), Some(2));
        assert_eq!(day_number("GS_D3"), Some(3));
        assert_eq!(day_number("ABC26_D2-01_PROGRAM"), Some(2));
        assert_eq!(day_number("Holiday 2"), None);
        assert_eq!(day_number("3D Printing"), None);
        assert!(is_day_only("Day 1 - Thu Nov 19"));
        assert!(is_day_only("GS_D3"));
        assert!(!is_day_only("Harbor Con Day 2 Closing Session"));
        assert_eq!(day_folder(1, Some(d(2026, 11, 19))), "Day 1 - Thu Nov 19");
    }

    #[test]
    fn roles() {
        let r = |s: &str| read_role(s);
        assert_eq!(r("Harbor 2026 CAM 1 02"), NameRead { role: Some(Role::Cam(1)), clip: Some(2), base: "Harbor 2026".into(), ..Default::default() });
        assert_eq!(r("Harbor 2026 02"), NameRead { clip: Some(2), base: "Harbor 2026".into(), ..Default::default() });
        assert_eq!(r("Harbor 2026"), NameRead { base: "Harbor 2026".into(), ..Default::default() });
        assert_eq!(r("Harbor 2026 - 2pm - Cam Switch").role, Some(Role::Program));
        assert_eq!(r("05 Pitch Party 1 + Reverse Pitch - CAM 2").base, "05 Pitch Party 1 + Reverse Pitch");
        assert_eq!(r("02 Keynote - Slides"), NameRead { role: Some(Role::Slides), base: "02 Keynote".into(), ..Default::default() });
        assert_eq!(r("NT26_D2-01_CAMERA-CUT").role, Some(Role::Program));
        assert_eq!(r("CAM6-Graphics").role, Some(Role::Slides));
        assert_eq!(r("CAM1-Close").role, Some(Role::Cam(1)));
        // Session titles that only look like angles.
        assert_eq!(r("02 Keynote").role, None);
        assert_eq!(r("03 Loyalty Program Update").role, None);
        assert_eq!(r("Camera Obscura Talk").role, None);
        // A recorder channel is a question, not an answer.
        let c = r("Clip_ch3_0007");
        assert_eq!((c.role, c.channel.as_deref(), c.clip), (None, Some("Channel 3"), Some(7)));
        assert_eq!(r("Keynote - CAM 1 - Part 2 of 2").part, Some(2));
        assert_eq!(Role::from_label("cam 05"), Some(Role::Cam(5)));
        assert_eq!(Role::from_label("Jib"), Some(Role::Other("Jib".into())));
    }

    #[test]
    fn folders_and_titles() {
        for g in ["Video ISO Files", "CAM 1", "PROGRAM", "AJA-ExFAT 2", "Camera Angles", "0001"] {
            assert!(is_generic_folder(g), "{g}");
        }
        for s in ["Closing Session", "02 Keynote", "Pitch Party 1", "Slides Workshop"] {
            assert!(!is_generic_folder(s), "{s}");
        }
        assert_eq!(leading_number("02 Keynote - Name"), (Some(2), "Keynote - Name".into()));
        assert_eq!(leading_number("01 - 9AM - Our World"), (Some(1), "9AM - Our World".into()));
        assert_eq!(leading_number("2026 Outlook"), (None, "2026 Outlook".into()));
        assert_eq!(leading_number("100 Women"), (None, "100 Women".into()));
        assert!(set_aside_folder("NEED TO BE DELETED").is_some());
        assert!(set_aside_folder("Full Recordings (Unclipped)").is_some());
        assert!(set_aside_folder("Test Kitchen Live").is_none());
    }

    #[test]
    fn unsafe_names() {
        assert_eq!(safe_name("3:30pm / Q&A?  "), "3-30pm - Q&A");
        assert_eq!(safe_name("Ends with dots..."), "Ends with dots");
        assert_eq!(safe_name("Cafe\u{301}"), "Café");
        assert!(safe_name(&"é".repeat(400)).len() <= 160);
    }
}
