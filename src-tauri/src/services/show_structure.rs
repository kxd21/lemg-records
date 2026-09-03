use crate::models::FolderPlacement;
use regex::Regex;
use std::sync::OnceLock;

pub fn place_folder(folder: &str) -> FolderPlacement {
    let trimmed = folder.trim().trim_matches('/');
    let label = if trimmed.is_empty() {
        "Drive root".to_string()
    } else {
        trimmed.to_string()
    };
    FolderPlacement {
        day_number: parse_day_number(&label),
        room_name: parse_room_name(&label),
        session_title: parse_session_title(&label),
        source_prefix: label,
    }
}

fn day_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\bday\s+(\d+)\b").expect("day regex"))
}

fn room_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\broom\s+(\d+[a-z]?)\b").expect("room regex"))
}

fn parse_day_number(label: &str) -> Option<i64> {
    day_re()
        .captures(label)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse().ok())
}

fn parse_room_name(label: &str) -> String {
    let lower = label.to_lowercase();
    if lower.contains("mainstage") || lower.contains("main stage") {
        return "Mainstage".into();
    }
    if let Some(c) = room_re().captures(label) {
        return format!("Room {}", c.get(1).map(|m| m.as_str()).unwrap_or(""));
    }
    if lower.contains("breakout") {
        return "Breakouts".into();
    }
    if lower.contains("ballroom") {
        return "Ballroom".into();
    }
    label.to_string()
}

fn parse_session_title(label: &str) -> String {
    let mut title = label.to_string();
    if let Some(c) = day_re().captures(&title) {
        if let Some(full) = c.get(0) {
            title = title.replacen(full.as_str(), " ", 1);
        }
    }
    title = title.replace('_', " ");
    for prefix in ["610 ", "Mainstage ", "Main Stage "] {
        if let Some(rest) = title.strip_prefix(prefix) {
            title = rest.to_string();
        }
    }
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if title.is_empty() {
        label.to_string()
    } else {
        title
    }
}

pub fn default_expected_roles(room_name: &str) -> Vec<String> {
    let lower = room_name.to_lowercase();
    if lower.contains("mainstage") || lower.contains("ballroom") {
        vec![
            "CAM01".into(),
            "CAM02".into(),
            "CAM03".into(),
            "CAM04".into(),
            "GFX".into(),
            "ISO".into(),
        ]
    } else if lower.contains("breakout") || lower.contains("room") {
        vec!["CAM01".into(), "CAM02".into(), "CAM03".into(), "GFX".into()]
    } else {
        vec!["CAM01".into(), "GFX".into(), "ISO".into()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_cesium_mainstage_session() {
        let p = place_folder("610_Mainstage_Cesium Dev Con Day 2 Closing Session");
        assert_eq!(p.day_number, Some(2));
        assert_eq!(p.room_name, "Mainstage");
        assert!(p.session_title.to_lowercase().contains("closing"));
    }

    #[test]
    fn places_breakouts() {
        let p = place_folder("Breakouts");
        assert_eq!(p.room_name, "Breakouts");
        assert_eq!(p.session_title, "Breakouts");
    }
}
