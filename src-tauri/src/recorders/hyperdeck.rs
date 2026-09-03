use super::{classify_from_name, tags_contain, ProbeContext, RecorderAdapter};
use crate::models::{Evidence, RecorderMatch};
use regex::Regex;

pub struct BlackmagicHyperDeckAdapter;

impl RecorderAdapter for BlackmagicHyperDeckAdapter {
    fn id(&self) -> &'static str {
        "hyperdeck"
    }

    fn detect(&self, ctx: &ProbeContext<'_>) -> Option<RecorderMatch> {
        let path_l = ctx.relative_path.to_lowercase();
        let name_l = ctx.filename.to_lowercase();
        let hyper = tags_contain(ctx.meta, &["hyperdeck", "hyper deck"])
            || path_l.contains("hyperdeck")
            || name_l.contains("hyperdeck")
            || looks_like_bmd_clip(&name_l);
        if !hyper {
            return None;
        }
        Some(RecorderMatch {
            recorder_type: self.id().into(),
            label: "HyperDeck".into(),
            serial: serial_from(ctx),
            channel: None,
        })
    }

    fn classification_hints(&self, ctx: &ProbeContext<'_>) -> Vec<Evidence> {
        let mut ev = Vec::new();
        if let Some((class, why)) = classify_from_name(&format!("{} {}", ctx.relative_path, ctx.filename)) {
            ev.push(Evidence {
                kind: "filename".into(),
                detail: format!("{why} → {class}"),
            });
        } else {
            ev.push(Evidence {
                kind: "identity".into(),
                detail: "HyperDeck detected without a saved identity profile".into(),
            });
        }
        ev
    }
}

fn looks_like_bmd_clip(name: &str) -> bool {
    Regex::new(r"^a\d{3}_c\d{3}")
        .ok()
        .map(|r| r.is_match(name))
        .unwrap_or(false)
}

fn serial_from(ctx: &ProbeContext<'_>) -> Option<String> {
    ctx.meta
        .tags
        .get("serial")
        .or_else(|| ctx.meta.tags.get("device_serial"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}
