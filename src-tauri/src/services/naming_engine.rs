use crate::config::AppConfig;
use anyhow::Result;
use std::collections::HashMap;
use std::path::Path;

pub fn normalize_show_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if c.is_whitespace() || matches!(c, '-' | '_' | '/' | '\\') {
            if !out.ends_with('_') {
                out.push('_');
            }
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    while out.starts_with('_') {
        out.remove(0);
    }
    if out.is_empty() {
        "Untitled_Show".into()
    } else {
        out
    }
}

/// Folder / filename-safe token from a session or room label.
pub fn normalize_token(name: &str) -> String {
    let n = normalize_show_name(name);
    if n.is_empty() {
        "Session".into()
    } else {
        n
    }
}

pub fn collision_safe_path(dir: &Path, stem: &str, ext: &str) -> Result<std::path::PathBuf> {
    let mut candidate = dir.join(format!("{stem}.{ext}"));
    if !candidate.exists() {
        return Ok(candidate);
    }
    for n in 2..10_000 {
        candidate = dir.join(format!("{stem}_{n:03}.{ext}"));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    anyhow::bail!("could not find a collision-safe name for {stem}");
}

#[derive(Debug, Clone)]
pub struct NamingInput {
    pub classification: Option<String>,
    pub session_title: Option<String>,
    pub room_name: Option<String>,
    pub day_date: Option<String>,
}

pub fn assign_sequence_stems(
    config: &AppConfig,
    show_normalized: &str,
    show_date: &str,
    inputs: &[NamingInput],
) -> Vec<(i64, String)> {
    let mut counts: HashMap<String, i64> = HashMap::new();
    let mut out = Vec::new();
    for input in inputs {
        let Some(class) = input.classification.as_deref() else {
            out.push((0, String::new()));
            continue;
        };
        let token = config.token_for_type(class);
        let session = normalize_token(input.session_title.as_deref().unwrap_or("Session"));
        let room = normalize_token(input.room_name.as_deref().unwrap_or("Room"));
        let day = input
            .day_date
            .clone()
            .unwrap_or_else(|| show_date.to_string());
        let seq_key = format!("{session}|{token}");
        let seq = counts.entry(seq_key).or_insert(0);
        *seq += 1;
        let stem = render_filename(config, show_normalized, show_date, &session, &room, &day, &token, *seq);
        out.push((*seq, stem));
    }
    out
}

pub fn render_filename(
    config: &AppConfig,
    show: &str,
    date: &str,
    session: &str,
    room: &str,
    day: &str,
    type_token: &str,
    seq: i64,
) -> String {
    crate::config::render_template(
        &config.filename_template,
        &[
            ("show", show.to_string()),
            ("date", date.to_string()),
            ("session", session.to_string()),
            ("room", room.to_string()),
            ("day", day.to_string()),
            ("type", type_token.to_string()),
            ("seq", format!("{seq:03}")),
        ],
    )
}

/// Calendar quarter from an ISO date (`YYYY-MM-DD` → `Q1`…`Q4`).
pub fn quarter_from_date(date: &str) -> String {
    let month = date
        .get(5..7)
        .and_then(|m| m.parse::<u32>().ok())
        .unwrap_or(1);
    match month {
        1..=3 => "Q1".into(),
        4..=6 => "Q2".into(),
        7..=9 => "Q3".into(),
        _ => "Q4".into(),
    }
}

pub fn year_from_date(date: &str) -> String {
    date.get(0..4).unwrap_or("0000").to_string()
}

pub fn delivery_folder(
    template: &str,
    nas_root: &str,
    year: &str,
    quarter: &str,
    show_name: &str,
    session: &str,
    type_folder: &str,
) -> String {
    crate::config::render_template(
        template,
        &[
            ("nas_root", nas_root.trim_end_matches('/').to_string()),
            ("year", year.to_string()),
            ("quarter", quarter.to_string()),
            ("show_name", show_name.to_string()),
            ("session", session.to_string()),
            ("type", type_folder.to_string()),
        ],
    )
}

/// Preview still path next to a delivered video: `…/{type}/Preview/{stem}.jpg`.
pub fn preview_beside_video(video_path: &Path) -> std::path::PathBuf {
    let parent = video_path.parent().unwrap_or_else(|| Path::new("."));
    let stem = video_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("preview");
    parent.join("Preview").join(format!("{stem}.jpg"))
}

/// Local staging still for a verified export: `{stem}.preview.jpg`.
pub fn staging_preview_path(video_path: &Path) -> std::path::PathBuf {
    video_path.with_extension("preview.jpg")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_show_name() {
        assert_eq!(
            normalize_show_name("Electricities Annual Conference"),
            "Electricities_Annual_Conference"
        );
    }

    #[test]
    fn filename_includes_session() {
        let cfg = AppConfig::default();
        let stem = render_filename(
            &cfg,
            "Cesium_Dev",
            "2026-04-08",
            "Closing_Session",
            "Mainstage",
            "2026-04-09",
            "CAM01",
            1,
        );
        assert!(stem.contains("Closing_Session"));
        assert!(stem.contains("CAM01"));
    }

    #[test]
    fn quarter_from_april_is_q2() {
        assert_eq!(quarter_from_date("2026-04-08"), "Q2");
        assert_eq!(quarter_from_date("2026-01-15"), "Q1");
        assert_eq!(quarter_from_date("2026-07-01"), "Q3");
        assert_eq!(quarter_from_date("2026-12-31"), "Q4");
    }
}
