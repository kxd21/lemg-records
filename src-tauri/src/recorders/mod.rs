use crate::models::{Evidence, RecorderMatch};
use crate::services::metadata_extractor::MediaMetadata;
use std::path::Path;

pub mod aja;
pub mod atem;
pub mod generic;
pub mod hyperdeck;

pub struct ProbeContext<'a> {
    pub relative_path: &'a str,
    pub filename: &'a str,
    pub folder_names: Vec<String>,
    pub size_bytes: u64,
    pub meta: &'a MediaMetadata,
}

pub trait RecorderAdapter: Send + Sync {
    fn id(&self) -> &'static str;
    fn detect(&self, ctx: &ProbeContext<'_>) -> Option<RecorderMatch>;
    fn classification_hints(&self, ctx: &ProbeContext<'_>) -> Vec<Evidence>;
}

pub fn adapters() -> Vec<Box<dyn RecorderAdapter>> {
    vec![
        Box::new(aja::AjaKiProGoAdapter),
        Box::new(atem::AtemIsoAdapter),
        Box::new(hyperdeck::BlackmagicHyperDeckAdapter),
        Box::new(generic::GenericRecorderAdapter),
    ]
}

pub fn folder_names(relative: &str) -> Vec<String> {
    Path::new(relative)
        .components()
        .filter_map(|c| c.as_os_str().to_str().map(|s| s.to_string()))
        .collect()
}

pub fn tags_contain(meta: &MediaMetadata, needles: &[&str]) -> bool {
    let blob = format!(
        "{} {}",
        meta.raw.to_string().to_lowercase(),
        crate::services::metadata_extractor::tags_blob(meta).to_lowercase()
    );
    needles.iter().any(|n| blob.contains(&n.to_lowercase()))
}

pub fn classify_from_name(text: &str) -> Option<(String, String)> {
    let words = normalized_words(text);
    if has_any(&words, &["gfx", "graphic", "graphics", "slides", "keynote", "powerpoint", "ppt", "presentation"]) {
        return Some(("GFX".into(), "Filename or folder suggests GFX".into()));
    }
    if has_any(&words, &["program", "pgm", "switcher"]) {
        return Some(("PGM".into(), "Filename or folder suggests PGM / program switch".into()));
    }
    if has_any(&words, &["multiview", "multiviewer", "quadview", "quad"] ) {
        return Some(("MULTIVIEW".into(), "Filename or folder suggests multiview".into()));
    }
    if has_any(&words, &["audio", "mix", "sound", "boardmix"]) {
        return Some(("AUDIO".into(), "Filename or folder suggests an audio feed".into()));
    }
    if has_any(&words, &["slate", "clapper"]) {
        return Some(("SLATE".into(), "Filename or folder suggests a slate".into()));
    }
    if has_any(&words, &["wide", "roomwide", "stagewide"]) {
        return Some(("WIDE".into(), "Filename or folder suggests a wide camera".into()));
    }
    if let Some(n) = camera_number(&words) {
        let id = format!("CAM{n:02}");
        return Some((id, format!("Filename or folder identifies camera {n}")));
    }
    // ISO is deliberately last: a broad folder such as "Video ISO Files" must
    // not override a specific CAM 2, GFX, or PGM filename inside that folder.
    if has_any(&words, &["iso", "isolated"]) {
        return Some(("ISO".into(), "Filename or folder suggests an isolated feed".into()));
    }
    None
}

fn normalized_words(text: &str) -> Vec<String> {
    text.to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

fn has_any(words: &[String], candidates: &[&str]) -> bool {
    words.iter().any(|word| candidates.iter().any(|candidate| word == candidate))
}

fn camera_number(words: &[String]) -> Option<u32> {
    const PREFIXES: &[&str] = &["camera", "cam", "input", "channel", "ch"];
    for (index, word) in words.iter().enumerate() {
        for prefix in PREFIXES {
            let value = if word == prefix {
                words.get(index + 1).and_then(|next| next.parse::<u32>().ok())
            } else {
                word.strip_prefix(prefix).and_then(|rest| rest.parse::<u32>().ok())
            };
            if let Some(n @ 1..=12) = value {
                return Some(n);
            }
        }
    }
    None
}

pub fn detect_best(ctx: &ProbeContext<'_>) -> (Option<RecorderMatch>, Vec<Evidence>) {
    for adapter in adapters() {
        if adapter.id() == "generic" {
            continue;
        }
        if let Some(m) = adapter.detect(ctx) {
            let mut evidence = adapter.classification_hints(ctx);
            evidence.insert(
                0,
                Evidence {
                    kind: "recorder".into(),
                    detail: format!("Detected {}", m.label),
                },
            );
            return (Some(m), evidence);
        }
    }
    let generic = generic::GenericRecorderAdapter;
    (None, generic.classification_hints(ctx))
}

#[cfg(test)]
mod tests {
    use super::classify_from_name;

    #[test]
    fn specific_roles_win_over_an_iso_parent_folder() {
        let root = "Breakouts/Video ISO Files";
        assert_eq!(
            classify_from_name(&format!("{root}/Session CAM 2.mp4")).map(|hint| hint.0),
            Some("CAM02".into())
        );
        assert_eq!(
            classify_from_name(&format!("{root}/Session PGM.mp4")).map(|hint| hint.0),
            Some("PGM".into())
        );
        assert_eq!(
            classify_from_name(&format!("{root}/Session GFX.mp4")).map(|hint| hint.0),
            Some("GFX".into())
        );
    }

    #[test]
    fn recorder_channel_filenames_map_to_camera_roles() {
        assert_eq!(
            classify_from_name("AJA/Clip_ch3_0007_0001_bak.mp4").map(|hint| hint.0),
            Some("CAM03".into())
        );
    }
}
