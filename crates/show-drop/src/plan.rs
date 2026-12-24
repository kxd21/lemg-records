//! Turn a scan into LEMG's client folder: days, numbered sessions, the program
//! clip on top and camera angles underneath. A pure function of the scan, the
//! answers so far and what is already in Dropbox, so it can be re-run on every
//! answer and always comes out the same.
use crate::names::*;
use crate::scan::{FoundFile, Kind, Scan};
use chrono::{Duration, NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Convert {
    /// Upload the recordings exactly as they are.
    #[default]
    Never,
    /// Make a 1080p MP4 only of files a client probably can't open.
    HardToOpen,
    All,
}

/// Everything a person has told the app about this drop.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Answers {
    pub client: Option<String>,
    pub show: Option<String>,
    pub start: Option<NaiveDate>,
    pub end: Option<NaiveDate>,
    /// "Channel 4" → "Program", for the whole drop.
    pub channels: BTreeMap<String, String>,
    /// File id → angle.
    pub angles: BTreeMap<String, String>,
    pub session_titles: BTreeMap<String, String>,
    pub session_days: BTreeMap<String, u32>,
    pub session_order: Vec<String>,
    pub first_day: Option<u32>,
    pub include: BTreeSet<String>,
    pub exclude: BTreeSet<String>,
    pub convert: Convert,
    /// Name of an existing show folder to add to, or "" for a new one.
    pub add_to: Option<String>,
}

/// The show folder already in Dropbox, when adding to one.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Existing {
    pub folder: String,
    /// Paths relative to the show folder.
    pub files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Question {
    pub id: String,
    /// show | channel | angle | day | first_day | add_to
    pub kind: String,
    /// The channel name, file id or session key the answer belongs to.
    pub about: String,
    pub prompt: String,
    pub detail: String,
    pub choices: Vec<Choice>,
    pub suggestion: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlannedFile {
    pub id: String,
    pub name: String,
    pub from: String,
    pub angle: String,
    /// Path inside the show folder.
    pub to: String,
    pub size: u64,
    pub duration_ms: Option<i64>,
    pub convert: bool,
    pub hard_to_open: bool,
    pub why: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlannedSession {
    pub key: String,
    pub number: u32,
    pub title: String,
    /// The title came from a name, not from the clock.
    pub named: bool,
    pub start: Option<NaiveDateTime>,
    pub files: Vec<PlannedFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlannedDay {
    pub number: u32,
    pub date: Option<NaiveDate>,
    pub folder: String,
    pub sessions: Vec<PlannedSession>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeftOut {
    pub id: String,
    pub from: String,
    pub reason: String,
    pub size: u64,
    pub can_include: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Plan {
    pub client: String,
    pub show: String,
    pub start: Option<NaiveDate>,
    pub end: Option<NaiveDate>,
    /// Where the show details came from, in plain words.
    pub show_from: String,
    pub folder: String,
    pub year: String,
    pub quarter: u32,
    pub days: Vec<PlannedDay>,
    pub left_out: Vec<LeftOut>,
    /// Files that aren't recordings: counted, never listed one by one.
    pub not_recordings: usize,
    pub questions: Vec<Question>,
    pub warnings: Vec<String>,
    pub files: usize,
    pub bytes: u64,
    pub hard_to_open: usize,
    pub can_convert: bool,
    pub ready: bool,
}

impl Plan {
    pub fn all_files(&self) -> impl Iterator<Item = &PlannedFile> {
        self.days.iter().flat_map(|d| &d.sessions).flat_map(|s| &s.files)
    }
}

struct Item<'a> {
    f: &'a FoundFile,
    read: NameRead,
    role: Option<Role>,
    role_why: String,
    session_folder: Option<(usize, String)>,
    day: Option<DayRef>,
    span: Option<(NaiveDateTime, NaiveDateTime)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum DayRef {
    Label(u32),
    Date(NaiveDate),
}

struct Cluster<'a> {
    key: String,
    title: Option<String>,
    number: Option<u32>,
    day: Option<DayRef>,
    items: Vec<Item<'a>>,
    full_recording: bool,
    /// One of several takes from the same folder.
    take: bool,
}

impl Cluster<'_> {
    fn span(&self) -> Option<(NaiveDateTime, NaiveDateTime)> {
        let a = self.items.iter().filter_map(|i| i.span).map(|s| s.0).min()?;
        let b = self.items.iter().filter_map(|i| i.span).map(|s| s.1).max()?;
        Some((a, b))
    }
}

fn overlap(a: (NaiveDateTime, NaiveDateTime), b: (NaiveDateTime, NaiveDateTime)) -> i64 {
    (a.1.min(b.1) - a.0.max(b.0)).num_seconds().max(0)
}

fn secs(a: (NaiveDateTime, NaiveDateTime)) -> i64 {
    (a.1 - a.0).num_seconds().max(1)
}

/// Recordings before 4 AM belong to the night before.
fn show_date(t: NaiveDateTime) -> NaiveDate {
    (t - Duration::hours(4)).date()
}

fn is_recorder_name(base: &str) -> bool {
    let k = key(base);
    k.is_empty()
        || is_generic_folder(base)
        || regex_lite(&k)
}

fn regex_lite(k: &str) -> bool {
    use regex::Regex;
    use std::sync::OnceLock;
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^(clip|capture|rec|record|mvi|img|dsc|dji|gx|gh|gopr|c|a|b|movie|untitled|sc|take|file|zoom|new)?\d*(c\d+)?(bak)?\d*$").unwrap()).is_match(k)
}

pub fn build(scan: &Scan, a: &Answers, existing: Option<&Existing>) -> Plan {
    let mut plan = Plan { can_convert: scan.had_ffmpeg, ..Default::default() };
    let mut left: Vec<LeftOut> = Vec::new();

    // ---- The show -------------------------------------------------------
    let mut folders: Vec<&str> = scan.files.iter().flat_map(|f| f.folders.iter().map(String::as_str)).collect();
    folders.dedup();
    let named: BTreeSet<String> = folders.iter().filter(|f| parse_show_folder(f).is_some()).map(|f| f.to_string()).collect();
    let from_folder = existing
        .and_then(|e| parse_show_folder(&e.folder))
        .or_else(|| (named.len() == 1).then(|| parse_show_folder(named.first().unwrap())).flatten());

    // ---- What to leave out ----------------------------------------------
    let longest = scan.files.iter().filter_map(|f| f.probe.duration_ms).max().unwrap_or(0);
    let mut kept: Vec<&FoundFile> = Vec::new();
    for f in &scan.files {
        if f.kind == Kind::Other {
            plan.not_recordings += 1;
            continue;
        }
        let short = f.probe.duration_ms.filter(|d| *d < 15_000 && longest > 300_000);
        let reason: Option<(String, bool)> = if a.exclude.contains(&f.id) {
            Some(("You left it out".into(), true))
        } else if f.size == 0 {
            Some(("The file is empty (0 bytes)".into(), false))
        } else if let Some(p) = &f.probe.problem {
            Some((p.clone(), true))
        } else if let Some(twin) = &f.same_as {
            let t = scan.files.iter().find(|x| &x.id == twin).map(|x| x.shown()).unwrap_or_default();
            Some((format!("It's an exact copy of {t}"), true))
        } else if let Some(why) = f.folders.iter().find_map(|d| set_aside_folder(d)) {
            Some((why.into(), true))
        } else if f.black {
            Some(("The picture is black all the way through".into(), true))
        } else if f.kind == Kind::Audio {
            Some(("Audio files aren't part of the client folder".into(), true))
        } else if let Some(d) = short {
            Some((format!("It's only {} seconds long, so it looks like a test clip", d / 1000), true))
        } else if read_role(f.stem()).channel.is_some_and(|c| a.channels.get(&c).is_some_and(|v| v == SKIP)) {
            Some(("You left this channel out".into(), true))
        } else if read_role(f.stem()).role == Some(Role::Multiview) {
            Some(("It's the multiview, not a client angle".into(), true))
        } else {
            None
        };
        match reason {
            Some((reason, can)) if !(can && a.include.contains(&f.id) && !a.exclude.contains(&f.id)) => {
                left.push(LeftOut { id: f.id.clone(), from: f.shown(), reason, size: f.size, can_include: can });
            }
            _ => kept.push(f),
        }
    }

    // Folders every recording sits in name the show or project, not a session.
    let mut shared = 0;
    if kept.len() > 1 {
        while kept.iter().all(|f| f.folders.get(shared).is_some() && f.folders.get(shared) == kept[0].folders.get(shared)) {
            shared += 1;
        }
    }

    // ---- Read each recording ---------------------------------------------
    let known_dates = a.start.or(from_folder.as_ref().map(|s| s.start)).map(|s| {
        (s, a.end.or(from_folder.as_ref().map(|x| x.end)).unwrap_or(s).max(s))
    });
    let mut dates: Vec<NaiveDate> = kept.iter().filter_map(|f| f.start).map(show_date).collect();
    dates.sort();
    let median = dates.get(dates.len() / 2).copied();
    let trusted = |d: NaiveDate| match known_dates {
        Some((s, e)) => d >= s - Duration::days(1) && d <= e + Duration::days(1),
        None => d >= NaiveDate::from_ymd_opt(2018, 1, 1).unwrap() && median.is_none_or(|m| (d - m).num_days().abs() <= 14),
    };

    let iso_parents: BTreeSet<String> = kept
        .iter()
        .filter_map(|f| {
            let i = f.folders.iter().position(|d| key(d).ends_with("isofiles"))?;
            Some(f.folders[..i].join("/"))
        })
        .collect();

    let mut items: Vec<Item> = Vec::new();
    for f in kept {
        let read = read_role(f.stem());
        let mut role = read.role.clone();
        let mut why = "its file name".to_string();
        if role.is_none() {
            for d in f.folders.iter().rev() {
                let r = read_role(d);
                if r.role.is_some() && key(&r.base).is_empty() {
                    role = r.role;
                    why = format!("its folder, {d}");
                    break;
                }
            }
        }
        if f.kind == Kind::Audio {
            let name = if key(&read.base).is_empty() { "Audio".to_string() } else { safe_name(&read.base) };
            role = Some(Role::Audio(name));
        }
        if let Some(c) = &read.channel {
            if let Some(ans) = a.channels.get(c).and_then(|s| Role::from_label(s)) {
                role = Some(ans);
                why = format!("your answer for {c}");
            }
        }
        if role.is_none() && read.channel.is_none() && iso_parents.contains(&f.folders.join("/")) {
            role = Some(Role::Program);
            why = "it's the switched recording next to the camera files".into();
        }
        if let Some(ans) = a.angles.get(&f.id).and_then(|s| Role::from_label(s)) {
            role = Some(ans);
            why = "your answer".into();
        }

        let session_folder = f.folders.iter().enumerate().rev().find_map(|(i, d)| {
            if is_generic_folder(d) || is_day_only(d) || parse_show_folder(d).is_some() || set_aside_folder(d).is_some() {
                return None;
            }
            let (n, _) = leading_number(d);
            (i >= shared || n.is_some()).then(|| (i, d.clone()))
        });

        let label = day_number(f.stem()).or_else(|| f.folders.iter().rev().find_map(|d| day_number(d)));
        let written = || {
            let near = known_dates.map(|k| k.0).or(median);
            f.folders.iter().filter(|d| parse_show_folder(d).is_none()).rev().find_map(|d| written_date(d, near)).filter(|d| trusted(*d))
        };
        let recorded = f.start.map(show_date).filter(|d| trusted(*d));
        let day = label.map(DayRef::Label).or_else(|| written().or(recorded).map(DayRef::Date));
        let span = f.start.filter(|s| trusted(show_date(*s))).zip(f.probe.duration_ms).map(|(s, d)| (s, s + Duration::milliseconds(d)));
        items.push(Item { f, read, role, role_why: why, session_folder, day, span });
    }

    // A labelled day's date is the one most of its recordings carry.
    let mut votes: BTreeMap<u32, BTreeMap<NaiveDate, usize>> = BTreeMap::new();
    for i in &items {
        if let (Some(DayRef::Label(n)), Some(s)) = (i.day, i.span) {
            *votes.entry(n).or_default().entry(show_date(s.0)).or_default() += 1;
        }
    }
    let mut label_date: BTreeMap<u32, NaiveDate> =
        votes.iter().filter_map(|(n, v)| Some((*n, *v.iter().max_by_key(|(_, c)| **c)?.0))).collect();
    for i in &mut items {
        if let Some(DayRef::Date(d)) = i.day {
            if let Some((n, _)) = label_date.iter().find(|(_, x)| **x == d) {
                i.day = Some(DayRef::Label(*n));
            }
        }
    }

    // ---- Sessions ---------------------------------------------------------
    // "Show 01, Show 02, Show 03" is a counter, so the words name the project.
    let mut clips_per_base: BTreeMap<String, BTreeSet<u32>> = BTreeMap::new();
    for i in &items {
        if let Some(c) = i.read.clip {
            clips_per_base.entry(key(&i.read.base)).or_default().insert(c);
        }
    }
    let mut clusters: BTreeMap<(Option<DayRef>, String), Cluster> = BTreeMap::new();
    for i in items {
        let (k, title, number) = match &i.session_folder {
            Some((at, d)) => {
                let (n, t) = leading_number(d);
                let t = tidy(&strip_day(&t));
                (format!("f:{}", i.f.folders[..=*at].iter().map(|s| key(s)).collect::<Vec<_>>().join("/")), (!t.is_empty()).then_some(t), n)
            }
            None => {
                let base = strip_day(&i.read.base);
                let (n, t) = leading_number(&base);
                let counter = i.read.clip.is_some() && clips_per_base.get(&key(&i.read.base)).is_some_and(|c| c.len() > 1);
                let plain = is_recorder_name(&t) || counter;
                let clip = i.read.clip.map(|c| c.to_string()).unwrap_or_default();
                let k = match (plain && !counter, i.span) {
                    // Nothing in the name: stand alone until the clock says otherwise.
                    (true, Some(_)) => format!("t:{}", i.f.id),
                    (true, None) => format!("b:{}#{clip}", key(&t)),
                    _ => format!("b:{}#{clip}", key(&t)),
                };
                (k, (!plain).then_some(t), n)
            }
        };
        let c = clusters.entry((i.day, k.clone())).or_insert_with(|| Cluster { key: k, title, number, day: i.day, items: vec![], full_recording: false, take: false });
        c.number = c.number.or(number);
        c.items.push(i);
    }
    let mut clusters: Vec<Cluster> = clusters.into_values().collect();

    // A camera whose clock was wrong still belongs with the files that share
    // its session name, as long as only one day has them.
    let undated: Vec<usize> = (0..clusters.len()).rev().filter(|i| clusters[*i].day.is_none() && clusters[*i].key.starts_with("f:") | (clusters[*i].title.is_some() || clusters[*i].items[0].read.clip.is_some())).collect();
    for i in undated {
        let homes: Vec<usize> = (0..clusters.len()).filter(|j| *j != i && clusters[*j].day.is_some() && clusters[*j].key == clusters[i].key).collect();
        if let [home] = homes[..] {
            let c = clusters.remove(i);
            let home = if home > i { home - 1 } else { home };
            clusters[home].items.extend(c.items);
        }
    }

    // One folder can hold several takes. Back to back they are parts of one
    // session; with a real gap between them they are separate sessions.
    let mut folders_per_day: BTreeMap<Option<DayRef>, usize> = BTreeMap::new();
    for c in clusters.iter().filter(|c| c.key.starts_with("f:")) {
        *folders_per_day.entry(c.day).or_default() += 1;
    }
    let mut split: Vec<Cluster> = Vec::new();
    for mut c in clusters {
        if !c.key.starts_with("f:") || c.items.iter().any(|i| i.span.is_none()) {
            split.push(c);
            continue;
        }
        c.items.sort_by_key(|i| i.span);
        let mut takes: Vec<Vec<Item>> = Vec::new();
        let mut end: Option<NaiveDateTime> = None;
        for i in std::mem::take(&mut c.items) {
            let (from, to) = i.span.unwrap();
            if end.is_none_or(|e| from > e + Duration::minutes(3)) {
                takes.push(Vec::new());
            }
            end = Some(end.map_or(to, |e| e.max(to)));
            takes.last_mut().unwrap().push(i);
        }
        let project = takes.len() > 1 && c.number.is_none() && folders_per_day[&c.day] == 1;
        let many = takes.len() > 1;
        for (n, items) in takes.into_iter().enumerate() {
            split.push(Cluster {
                key: if many { format!("{}@{n}", c.key) } else { c.key.clone() },
                title: if project { None } else { c.title.clone() },
                number: c.number,
                day: c.day,
                items,
                full_recording: false,
                take: many,
            });
        }
    }
    let mut clusters = split;

    // Different recorders, same moment: one session. So is the same name.
    'again: loop {
        for i in 0..clusters.len() {
            for j in i + 1..clusters.len() {
                let (x, y) = (&clusters[i], &clusters[j]);
                if x.day != y.day || (x.title.is_some() && y.title.is_some() && x.title != y.title) {
                    continue;
                }
                let same_name = x.title.is_some() && x.title == y.title && !x.take && !y.take;
                let roles = |c: &Cluster| {
                    // Two files that say nothing about themselves don't clash.
                    c.items.iter().map(|i| (i.role.clone(), i.read.channel.clone())).filter(|r| *r != (None, None)).collect::<BTreeSet<_>>()
                };
                let same_time = x.span().zip(y.span()).is_some_and(|(p, q)| {
                    let o = overlap(p, q);
                    o * 10 >= secs(p) * 6 && o * 10 >= secs(q) * 6
                });
                if same_name || (same_time && roles(x).is_disjoint(&roles(y))) {
                    let y = clusters.remove(j);
                    let x = &mut clusters[i];
                    if x.title.is_none() && y.title.is_some() {
                        x.key = y.key;
                    }
                    x.title = x.title.take().or(y.title);
                    x.number = x.number.or(y.number);
                    x.items.extend(y.items);
                    continue 'again;
                }
            }
        }
        break;
    }

    // A camera left rolling across several sessions. The app doesn't cut
    // video, so this waits for a person instead of landing in one session.
    let spans: Vec<_> = clusters.iter().map(|c| (c.day, c.span())).collect();
    for (i, c) in clusters.iter_mut().enumerate() {
        let Some(me) = c.span() else { continue };
        if c.items.iter().any(|i| i.role == Some(Role::Program)) {
            continue;
        }
        let inside = spans.iter().enumerate().filter(|(j, (d, s))| {
            *j != i && *d == c.day && s.is_some_and(|s| secs(s) >= 60 && overlap(me, s) * 10 >= secs(s) * 8)
        });
        if inside.count() >= 2 {
            c.full_recording = true;
        }
    }
    for c in clusters.iter_mut().filter(|c| c.full_recording) {
        c.items.retain(|i| {
            let keep = a.include.contains(&i.f.id);
            if !keep {
                left.push(LeftOut {
                    id: i.f.id.clone(),
                    from: i.f.shown(),
                    reason: "It runs across several sessions and hasn't been cut".into(),
                    size: i.f.size,
                    can_include: true,
                });
            }
            keep
        });
    }
    clusters.retain(|c| !c.items.is_empty());

    // Text every title starts with ("Harbor 2026 - 2pm", "Harbor 2026 - 4pm").
    let titles: Vec<Vec<String>> = clusters.iter().filter_map(|c| c.title.as_ref()).map(|t| t.split(" - ").map(str::to_string).collect()).collect();
    let mut common = 0;
    if titles.len() > 1 {
        while titles.iter().all(|t| t.len() > common + 1 && t[common] == titles[0][common]) {
            common += 1;
        }
    }
    let mut hint: Option<String> = None;
    if common > 0 {
        hint = Some(titles[0][..common].join(" - "));
        for c in &mut clusters {
            if let Some(t) = &mut c.title {
                *t = t.split(" - ").skip(common).collect::<Vec<_>>().join(" - ");
            }
        }
    }

    // ---- Which day is which -----------------------------------------------
    for c in &mut clusters {
        if let Some(n) = a.session_days.get(&c.key) {
            c.day = Some(DayRef::Label(*n));
        }
    }
    if let Some((s, e)) = known_dates {
        if s == e && label_date.is_empty() && clusters.iter().all(|c| !matches!(c.day, Some(DayRef::Label(_)))) {
            for c in clusters.iter_mut().filter(|c| c.day.is_none()) {
                c.day = Some(DayRef::Date(s));
            }
        }
    }
    // Day folders already in Dropbox settle the numbering.
    if let Some(e) = existing {
        for f in &e.files {
            let top = f.split('/').next().unwrap_or("");
            if let (Some(n), Some(d)) = (day_number(top), written_date(top, known_dates.map(|k| k.0))) {
                label_date.entry(n).or_insert(d);
            }
        }
    }
    let mut loose: Vec<NaiveDate> = clusters.iter().filter_map(|c| match c.day { Some(DayRef::Date(d)) => Some(d), _ => None }).collect();
    loose.sort();
    loose.dedup();
    let anchor = label_date.iter().next().map(|(n, d)| (*n as i64, *d));
    let first_ask = loose.first().copied().filter(|d| {
        anchor.is_none() && a.first_day.is_none() && known_dates.is_some_and(|(s, _)| from_folder.is_some() && *d > s)
    });
    let day_of = |d: NaiveDate| -> u32 {
        if let Some((n, _)) = label_date.iter().find(|(_, x)| **x == d) {
            return *n;
        }
        if let Some((n, base)) = anchor {
            return (n + (d - base).num_days()).max(1) as u32;
        }
        let first = loose.first().copied().unwrap_or(d);
        a.first_day.unwrap_or(1) + (d - first).num_days().max(0) as u32
    };
    let mut date_for: BTreeMap<u32, NaiveDate> = label_date.clone();
    for d in &loose {
        date_for.entry(day_of(*d)).or_insert(*d);
    }

    // ---- Show details -------------------------------------------------------
    let guess = hint
        .or_else(|| folders.iter().find(|f| !is_generic_folder(f) && !is_day_only(f) && parse_show_folder(f).is_none() && set_aside_folder(f).is_none()).map(|f| f.to_string()))
        .or_else(|| clusters.iter().flat_map(|c| &c.items).map(|i| strip_day(&i.read.base)).find(|b| !is_recorder_name(b)))
        .map(|g| tidy(&strip_day(&g)))
        .unwrap_or_default();
    let clean = |s: &Option<String>| s.as_ref().map(|s| s.trim().to_string());
    plan.client = clean(&a.client).or(from_folder.as_ref().map(|s| s.client.clone())).unwrap_or_default();
    plan.show = clean(&a.show).or(from_folder.as_ref().map(|s| s.show.clone())).unwrap_or_else(|| guess.clone());
    plan.start = a.start.or(from_folder.as_ref().map(|s| s.start)).or(date_for.values().min().copied());
    plan.end = a.end.or(from_folder.as_ref().map(|s| s.end)).or(date_for.values().max().copied()).max(plan.start);
    plan.show_from = if existing.is_some() {
        "From the show folder in Dropbox".into()
    } else if from_folder.is_some() {
        "From the name of the folder you dropped".into()
    } else if plan.start.is_some() {
        "Dates are from the recordings".into()
    } else {
        String::new()
    };
    let show_ready = !key(&plan.client).is_empty() && !key(&plan.show).is_empty() && plan.start.is_some();
    if let Some(s) = plan.start {
        use chrono::Datelike;
        plan.year = s.year().to_string();
        plan.quarter = quarter(s);
        if show_ready {
            let n = ShowName { client: plan.client.clone(), show: plan.show.clone(), start: s, end: plan.end.unwrap_or(s) };
            plan.folder = existing.map(|e| e.folder.clone()).unwrap_or_else(|| show_folder(&n));
        }
    }
    let confirmed = from_folder.is_some() || (a.client.is_some() && a.show.is_some());
    if !show_ready || !confirmed {
        plan.questions.push(Question {
            id: "show".into(),
            kind: "show".into(),
            about: String::new(),
            prompt: "Which show is this?".into(),
            detail: "The folder you dropped doesn't say, so I need the client and show name.".into(),
            choices: vec![],
            suggestion: (!guess.is_empty()).then_some(guess),
        });
    }
    if let Some(d) = first_ask {
        let s = known_dates.unwrap().0;
        let n = (d - s).num_days() as u32 + 1;
        plan.questions.push(Question {
            id: "first_day".into(),
            kind: "first_day".into(),
            about: String::new(),
            prompt: format!("Which show day is {}?", d.format("%A, %B %-d")),
            detail: format!("The show folder starts on {}, but that could have been load-in.", s.format("%B %-d")),
            choices: (1..=n).map(|i| Choice { value: i.to_string(), label: format!("Day {i}") }).collect(),
            suggestion: Some(n.to_string()),
        });
    }

    // ---- Which angle is which ------------------------------------------------
    let mut asked: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for c in &mut clusters {
        let alone = c.items.len() == 1;
        let title = c.title.as_deref().map(key).unwrap_or_default();
        let has_program = c.items.iter().any(|i| i.role == Some(Role::Program));
        let unknown = c.items.iter().filter(|i| i.role.is_none()).count();
        for i in &mut c.items {
            if i.role.is_some() {
                continue;
            }
            if alone {
                i.role = Some(Role::Program);
                i.role_why = "it's the only recording of this session".into();
            } else if !has_program && unknown == 1 && !title.is_empty() && key(&leading_number(&strip_day(&i.read.base)).1).ends_with(&title) {
                i.role = Some(Role::Program);
                i.role_why = "it carries the session's own name, and the rest are camera angles".into();
            } else if let Some(ch) = &i.read.channel {
                asked.entry(ch.clone()).or_default().push(i.f.name.clone());
            } else {
                plan.questions.push(Question {
                    id: format!("angle:{}", i.f.id),
                    kind: "angle".into(),
                    about: i.f.id.clone(),
                    prompt: format!("Which angle is {}?", i.f.name),
                    detail: "Its name doesn't say whether it's the program or a camera.".into(),
                    choices: angle_choices(),
                    suggestion: (!has_program && unknown == 1).then(|| "Program".to_string()),
                });
            }
        }
    }
    for (ch, files) in asked {
        let n = ch.rsplit(' ').next().unwrap_or("1").to_string();
        plan.questions.push(Question {
            id: format!("channel:{ch}"),
            kind: "channel".into(),
            about: ch.clone(),
            prompt: format!("What was on {ch}?"),
            detail: match files.len() {
                1 => format!("One recording: {}", files[0]),
                n => format!("{n} recordings, such as {}", files[0]),
            },
            choices: angle_choices().into_iter().chain([Choice { value: SKIP.into(), label: SKIP.into() }]).collect(),
            suggestion: Some(format!("CAM {n}")),
        });
    }

    // ---- Lay it out --------------------------------------------------------------
    let mut days: BTreeMap<u32, Vec<Cluster>> = BTreeMap::new();
    let day_options: Vec<u32> = {
        let mut v: BTreeSet<u32> = date_for.keys().copied().collect();
        if let (Some(s), Some(e)) = (plan.start, plan.end) {
            v.extend(1..=((e - s).num_days() as u32 + 1).min(31));
        }
        v.insert(1);
        v.into_iter().collect()
    };
    for c in clusters {
        let n = match c.day {
            Some(DayRef::Label(n)) => n,
            Some(DayRef::Date(d)) => day_of(d),
            None => {
                let first = &c.items[0].f.name;
                plan.questions.push(Question {
                    id: format!("day:{}", c.key),
                    kind: "day".into(),
                    about: c.key.clone(),
                    prompt: format!("Which day is {first} from?"),
                    detail: "Its date is missing or doesn't match the show.".into(),
                    choices: day_options
                        .iter()
                        .map(|n| Choice { value: n.to_string(), label: day_folder(*n, date_for.get(n).copied()) })
                        .collect(),
                    suggestion: None,
                });
                continue;
            }
        };
        days.entry(n).or_default().push(c);
    }

    let one_day = plan.start.is_some() && plan.start == plan.end && days.len() <= 1 && !has_day_folders(existing);
    let mut used: BTreeSet<String> = existing.map(|e| e.files.iter().map(|f| f.to_lowercase()).collect()).unwrap_or_default();
    let mut clash = 0;
    for (n, mut cs) in days {
        let date = date_for.get(&n).copied().or_else(|| {
            let (at, on) = date_for.iter().next().map(|(n, d)| (*n as i64, *d)).or(plan.start.map(|s| (1, s)))?;
            let d = on + Duration::days(n as i64 - at);
            (d >= plan.start? && d <= plan.end?).then_some(d)
        });
        let there = existing.and_then(|e| {
            e.files.iter().map(|f| f.split('/').next().unwrap_or("")).find(|t| day_number(t) == Some(n)).map(str::to_string)
        });
        let folder = there.unwrap_or_else(|| if one_day { String::new() } else { day_folder(n, date) });
        let taken = sessions_in(existing, &folder);

        cs.sort_by(|x, y| {
            let at = |c: &Cluster| a.session_order.iter().position(|k| *k == c.key).unwrap_or(usize::MAX);
            let by_number = match (x.number, y.number) {
                (Some(p), Some(q)) => p.cmp(&q),
                _ => std::cmp::Ordering::Equal,
            };
            let by_time = match (x.span(), y.span()) {
                (Some(p), Some(q)) => p.0.cmp(&q.0),
                _ => std::cmp::Ordering::Equal,
            };
            x.full_recording.cmp(&y.full_recording).then(at(x).cmp(&at(y))).then(by_number).then(by_time).then_with(|| x.key.cmp(&y.key))
        });
        let mut next = taken.values().max().copied().unwrap_or(0) + 1;
        let mut sessions = Vec::new();
        for c in cs {
            let start = c.span().map(|s| s.0);
            let typed = a.session_titles.get(&c.key).map(|t| safe_name(t)).filter(|t| !t.is_empty());
            let named = typed.is_some() || c.title.is_some();
            let title = typed.or_else(|| c.title.as_deref().map(safe_name)).filter(|t| !t.is_empty()).unwrap_or_else(|| {
                if c.full_recording {
                    "Full Recordings".into()
                } else {
                    start.map(|s| s.format("%-I-%M %p Session").to_string()).unwrap_or_else(|| "Session".into())
                }
            });
            let number = if c.full_recording {
                0
            } else if let Some(n) = taken.get(&key(&title)) {
                *n
            } else {
                next += 1;
                next - 1
            };
            let mut files = lay_out(&c, &folder, number, &title, a.convert, scan.had_ffmpeg);
            for f in &mut files {
                // The same name in Dropbox is settled at upload by comparing the
                // contents; two files in this drop must never share one.
                let mut to = f.to.clone();
                let mut i = 2;
                while !used.insert(to.to_lowercase()) && !existing.is_some_and(|e| e.files.iter().any(|x| x.eq_ignore_ascii_case(&to))) {
                    let (b, e) = f.to.rsplit_once('.').unwrap_or((&f.to, ""));
                    to = format!("{b} ({i}).{e}");
                    i += 1;
                    clash += 1;
                }
                f.to = to;
            }
            sessions.push(PlannedSession { key: c.key, number, title, named, start, files });
        }
        plan.days.push(PlannedDay { number: n, date, folder, sessions });
    }

    if clash > 0 {
        plan.warnings.push("Some recordings of the same angle overlap, so the extra ones are numbered (2), (3) and so on.".into());
    }
    if !scan.unreadable.is_empty() {
        plan.warnings.push(format!("{} couldn't be read, so check nothing is missing: {}", count(scan.unreadable.len(), "item"), scan.unreadable[0]));
    }
    let mut seen_dates: BTreeMap<NaiveDate, u32> = BTreeMap::new();
    for (n, d) in &date_for {
        if let Some(other) = seen_dates.insert(*d, *n) {
            plan.warnings.push(format!("Day {other} and Day {n} were both recorded on {}. Check that the folders are labeled right.", d.format("%B %-d")));
        }
    }
    plan.files = plan.all_files().count();
    plan.bytes = plan.all_files().map(|f| f.size).sum();
    plan.hard_to_open = plan.all_files().filter(|f| f.hard_to_open && !f.convert).count();
    left.sort_by(|x, y| x.from.cmp(&y.from));
    plan.left_out = left;
    plan.ready = plan.questions.is_empty() && plan.files > 0;
    plan
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// Answer for a channel nobody needs, like bars or a spare input.
const SKIP: &str = "Leave out";

fn angle_choices() -> Vec<Choice> {
    ["Program", "CAM 1", "CAM 2", "CAM 3", "CAM 4", "CAM 5", "CAM 6", "CAM 7", "CAM 8", "Slides", "Stream"]
        .iter()
        .map(|s| Choice { value: s.to_string(), label: s.to_string() })
        .collect()
}

fn has_day_folders(e: Option<&Existing>) -> bool {
    e.is_some_and(|e| e.files.iter().any(|f| f.contains('/') && day_number(f.split('/').next().unwrap()).is_some()))
}

/// Sessions already in that day's folder: title → number.
fn sessions_in(e: Option<&Existing>, folder: &str) -> BTreeMap<String, u32> {
    let mut out = BTreeMap::new();
    let Some(e) = e else { return out };
    let prefix = if folder.is_empty() { String::new() } else { format!("{folder}/") };
    for f in &e.files {
        let Some(rest) = f.strip_prefix(&prefix) else { continue };
        let name = match rest.split('/').collect::<Vec<_>>()[..] {
            [file] => file.rsplit_once('.').map(|x| x.0).unwrap_or(file),
            [_, session, ..] => session,
            _ => continue,
        };
        if let (Some(n), t) = leading_number(name) {
            out.insert(key(&t), n);
        }
    }
    out
}

fn easy_to_open(f: &FoundFile) -> bool {
    let e = crate::probe::ext(&f.path);
    let codec = f.probe.video_codec.as_deref().unwrap_or("");
    f.kind == Kind::Audio || (matches!(e.as_str(), "mp4" | "m4v" | "mov") && matches!(codec, "avc1" | "avc3" | "hvc1" | "hev1"))
}

fn lay_out(c: &Cluster, day: &str, number: u32, title: &str, convert: Convert, can_convert: bool) -> Vec<PlannedFile> {
    let name = if c.full_recording { title.to_string() } else { format!("{number:02} {title}") };
    let mut by_role: BTreeMap<Role, Vec<&Item>> = BTreeMap::new();
    for i in &c.items {
        let role = i.role.clone().unwrap_or_else(|| Role::Other(i.read.channel.clone().unwrap_or_else(|| "Unlabeled".into())));
        by_role.entry(role).or_default().push(i);
    }
    let mut out = Vec::new();
    for (role, mut items) in by_role {
        items.sort_by(|x, y| {
            (x.read.part, x.span.map(|s| s.0), x.read.clip, &x.f.name).cmp(&(y.read.part, y.span.map(|s| s.0), y.read.clip, &y.f.name))
        });
        let doubled = items.windows(2).any(|w| matches!((w[0].span, w[1].span), (Some(a), Some(b)) if overlap(a, b) * 10 >= secs(a).min(secs(b)) * 6));
        let parts = items.len() > 1 && !doubled && !c.full_recording;
        for (n, i) in items.iter().enumerate() {
            let hard = !easy_to_open(i.f);
            let raw = crate::probe::ext(&i.f.path) == "braw";
            let conv = can_convert && !raw && i.f.kind == Kind::Video && (convert == Convert::All || (convert == Convert::HardToOpen && hard));
            let ext = if conv { "mp4".to_string() } else { crate::probe::ext(&i.f.path) };
            let part = if parts { format!(" - Part {}", n + 1) } else { String::new() };
            let label = safe_name(&role.label());
            let inner = if c.full_recording {
                format!("Camera Angles/{name}/{}.{ext}", safe_name(i.f.stem()))
            } else {
                match &role {
                    Role::Program => format!("{name}{part}.{ext}"),
                    Role::Audio(_) => format!("Audio Files/{name}/{name} - {label}{part}.{ext}"),
                    _ => format!("Camera Angles/{name}/{name} - {label}{part}.{ext}"),
                }
            };
            out.push(PlannedFile {
                id: i.f.id.clone(),
                name: i.f.name.clone(),
                from: i.f.shown(),
                angle: role.label(),
                to: if day.is_empty() { inner } else { format!("{day}/{inner}") },
                size: i.f.size,
                duration_ms: i.f.probe.duration_ms,
                convert: conv,
                hard_to_open: hard,
                why: if i.role.is_some() { format!("From {}", i.role_why) } else { "Needs your answer".into() },
            });
        }
    }
    out
}
