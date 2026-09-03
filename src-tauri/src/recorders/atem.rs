use super::{classify_from_name, tags_contain, ProbeContext, RecorderAdapter};
use crate::models::{Evidence, RecorderMatch};
use regex::Regex;

pub struct AtemIsoAdapter;

impl RecorderAdapter for AtemIsoAdapter {
    fn id(&self) -> &'static str {
        "atem_iso"
    }

    fn detect(&self, ctx: &ProbeContext<'_>) -> Option<RecorderMatch> {
        let path_l = ctx.relative_path.to_lowercase();
        let looks_like = path_l.contains("iso files")
            || path_l.contains("video iso")
            || path_l.contains("atem")
            || tags_contain(ctx.meta, &["atem", "blackmagic design"])
            || timestamp_iso_folder(&ctx.folder_names);
        if !looks_like {
            return None;
        }
        Some(RecorderMatch {
            recorder_type: self.id().into(),
            label: "ATEM ISO".into(),
            serial: None,
            channel: input_from(ctx),
        })
    }

    fn classification_hints(&self, ctx: &ProbeContext<'_>) -> Vec<Evidence> {
        let mut ev = Vec::new();
        let blob = format!("{} {}", ctx.relative_path, ctx.filename);
        if let Some(input) = input_from(ctx) {
            ev.push(Evidence {
                kind: "atem_input".into(),
                detail: format!("ATEM input {input} suggests camera {input} → CAM{input:0>2} (confirm if inputs were patched differently)"),
            });
        }
        if blob.to_lowercase().contains("program") || blob.to_lowercase().contains("pgm") {
            ev.push(Evidence {
                kind: "atem_program".into(),
                detail: "ATEM program output identified → PGM".into(),
            });
        }
        if let Some((class, why)) = classify_from_name(&blob) {
            ev.push(Evidence {
                kind: "filename".into(),
                detail: format!("{why} → {class} (ATEM input names are often stale; confirm)"),
            });
        }
        ev
    }
}

fn timestamp_iso_folder(folders: &[String]) -> bool {
    let re = Regex::new(r"^\d{4}-\d{2}-\d{2}").ok();
    folders.iter().any(|f| re.as_ref().map(|r| r.is_match(f)).unwrap_or(false))
        && folders.iter().any(|f| f.to_lowercase().contains("iso") || f.to_lowercase().contains("video"))
}

fn input_from(ctx: &ProbeContext<'_>) -> Option<String> {
    let blob = format!("{} {}", ctx.relative_path, ctx.filename).to_lowercase();
    for n in 1..=8 {
        if blob.contains(&format!("cam {n}"))
            || blob.contains(&format!("camera {n}"))
            || blob.contains(&format!("input {n}"))
        {
            return Some(n.to_string());
        }
    }
    None
}
