use super::{classify_from_name, ProbeContext, RecorderAdapter};
use crate::models::{Evidence, RecorderMatch};

pub struct GenericRecorderAdapter;

impl RecorderAdapter for GenericRecorderAdapter {
    fn id(&self) -> &'static str {
        "generic"
    }

    fn detect(&self, _ctx: &ProbeContext<'_>) -> Option<RecorderMatch> {
        None
    }

    fn classification_hints(&self, ctx: &ProbeContext<'_>) -> Vec<Evidence> {
        if let Some((class, why)) = classify_from_name(&format!("{} {}", ctx.relative_path, ctx.filename)) {
            vec![Evidence {
                kind: "filename".into(),
                detail: format!("{why} → {class} (untrusted; confirm)"),
            }]
        } else {
            vec![Evidence {
                kind: "unknown".into(),
                detail: "No recorder metadata matched. Technician must assign a type.".into(),
            }]
        }
    }
}
