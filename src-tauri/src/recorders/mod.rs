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
    let t = text.to_lowercase();
    if t.contains("gfx") || t.contains("graphic") || t.contains("slides") || t.contains("keynote") || t.contains("powerpoint")
    {
        return Some(("GFX".into(), "Filename or folder suggests GFX".into()));
    }
    if t.contains("program") || t.contains("pgm") || t.contains("switcher") || t.contains("program out")
    {
        return Some(("PGM".into(), "Filename or folder suggests PGM / program switch".into()));
    }
    if t.contains("_iso") || t.contains("iso ") || t.contains("/iso") || t.contains(" iso") || t.contains("video iso")
    {
        return Some(("ISO".into(), "Filename or folder suggests ISO".into()));
    }
    for (n, id) in [
        ("cam 12", "CAM12"),
        ("cam12", "CAM12"),
        ("cam 11", "CAM11"),
        ("cam11", "CAM11"),
        ("cam 10", "CAM10"),
        ("cam10", "CAM10"),
        ("camera 8", "CAM08"),
        ("cam 8", "CAM08"),
        ("cam8", "CAM08"),
        ("camera 7", "CAM07"),
        ("cam 7", "CAM07"),
        ("cam7", "CAM07"),
        ("camera 6", "CAM06"),
        ("cam 6", "CAM06"),
        ("cam6", "CAM06"),
        ("camera 5", "CAM05"),
        ("cam 5", "CAM05"),
        ("cam5", "CAM05"),
        ("camera 4", "CAM04"),
        ("cam 4", "CAM04"),
        ("cam4", "CAM04"),
        ("input 4", "CAM04"),
        ("channel 4", "CAM04"),
        ("camera 3", "CAM03"),
        ("cam 3", "CAM03"),
        ("cam3", "CAM03"),
        ("input 3", "CAM03"),
        ("channel 3", "CAM03"),
        ("camera 2", "CAM02"),
        ("cam 2", "CAM02"),
        ("cam2", "CAM02"),
        ("input 2", "CAM02"),
        ("channel 2", "CAM02"),
        ("camera 1", "CAM01"),
        ("cam 1", "CAM01"),
        ("cam1", "CAM01"),
        ("input 1", "CAM01"),
        ("channel 1", "CAM01"),
    ] {
        if t.contains(n) {
            return Some((id.into(), format!("Name contains '{n}'")));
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
