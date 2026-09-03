use super::{classify_from_name, tags_contain, ProbeContext, RecorderAdapter};
use crate::models::{Evidence, RecorderMatch};

pub struct AjaKiProGoAdapter;

impl RecorderAdapter for AjaKiProGoAdapter {
    fn id(&self) -> &'static str {
        "aja_ki_pro_go"
    }

    fn detect(&self, ctx: &ProbeContext<'_>) -> Option<RecorderMatch> {
        let path_l = ctx.relative_path.to_lowercase();
        let aja = tags_contain(ctx.meta, &["aja", "ki pro", "kipro", "ki-pro"])
            || path_l.contains("kipro")
            || path_l.contains("ki pro")
            || path_l.contains("/aja");
        if !aja {
            return None;
        }
        Some(RecorderMatch {
            recorder_type: self.id().into(),
            label: "Ki Pro GO".into(),
            serial: serial_from(ctx),
            channel: channel_from(ctx),
        })
    }

    fn classification_hints(&self, ctx: &ProbeContext<'_>) -> Vec<Evidence> {
        let mut ev = Vec::new();
        if let Some(ch) = channel_from(ctx) {
            ev.push(Evidence {
                kind: "channel".into(),
                detail: format!("Ki Pro GO Channel {ch} suggests camera {ch} → CAM{ch:0>2} (confirm or remember a different mapping)"),
            });
        }
        if let Some((class, why)) = classify_from_name(&format!("{} {}", ctx.relative_path, ctx.filename)) {
            ev.push(Evidence {
                kind: "filename".into(),
                detail: format!("{why} → {class} (hint only; confirm before transcode)"),
            });
        }
        ev
    }
}

fn channel_from(ctx: &ProbeContext<'_>) -> Option<String> {
    let blob = format!("{} {}", ctx.relative_path, ctx.filename).to_lowercase();
    for n in 1..=8 {
        if blob.contains(&format!("channel {n}"))
            || blob.contains(&format!("channel{n}"))
            || blob.contains(&format!("ch{n}"))
            || blob.contains(&format!("ch_{n}"))
        {
            return Some(n.to_string());
        }
    }
    None
}

fn serial_from(ctx: &ProbeContext<'_>) -> Option<String> {
    ctx.meta
        .tags
        .get("com.aja.device_serial")
        .or_else(|| ctx.meta.tags.get("serial"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}
