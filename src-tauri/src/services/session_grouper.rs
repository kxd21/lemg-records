use crate::models::DriveSession;
use crate::services::media_scanner::FoundMedia;
use std::collections::BTreeMap;

pub fn top_prefix(relative: &str) -> String {
    let normalized = relative.replace('\\', "/");
    match normalized.split_once('/') {
        Some((first, _)) if !first.is_empty() => first.to_string(),
        _ => String::new(),
    }
}

pub fn belongs_to_prefix(relative: &str, prefix: &str) -> bool {
    let relative = relative.replace('\\', "/");
    if prefix.is_empty() {
        return !relative.contains('/');
    }
    relative == prefix || relative.starts_with(&format!("{prefix}/"))
}

pub fn group_by_top_folder(files: &[FoundMedia]) -> Vec<DriveSession> {
    let mut map: BTreeMap<String, Vec<&FoundMedia>> = BTreeMap::new();
    for file in files {
        map.entry(top_prefix(&file.relative)).or_default().push(file);
    }
    map.into_iter()
        .map(|(id, group)| {
            let label = if id.is_empty() {
                "Drive root".to_string()
            } else {
                id.clone()
            };
            let bytes = group.iter().map(|f| f.size_bytes).sum();
            let sample_paths: Vec<String> = group
                .iter()
                .map(|f| f.relative.clone())
                .take(8)
                .collect();
            let sample_names = group
                .iter()
                .filter_map(|f| {
                    std::path::Path::new(&f.relative)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(|s| s.to_string())
                })
                .take(8)
                .collect();
            let mut media_times: Vec<String> = group
                .iter()
                .filter_map(|f| f.created.as_ref().or(f.modified.as_ref()).cloned())
                .collect();
            media_times.sort();
            DriveSession {
                id,
                label,
                file_count: group.len() as u64,
                bytes,
                sample_names,
                sample_paths,
                first_media_at: media_times.first().cloned(),
                last_media_at: media_times.last().cloned(),
                already_ingested: false,
                previous_show_name: None,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn f(rel: &str) -> FoundMedia {
        FoundMedia {
            path: PathBuf::from(rel),
            relative: rel.into(),
            size_bytes: 10,
            modified: None,
            created: None,
        }
    }

    #[test]
    fn splits_two_shows_by_top_folder() {
        let files = vec![
            f("610_Mainstage_Cesium Dev Con Day 2 Closing Session/Video ISO Files/CAM 1.mp4"),
            f("610_Mainstage_Cesium Dev Con Day 2 Reality Modeling/Video ISO Files/CAM 1.mp4"),
            f("Breakouts/Video ISO Files/CAM 1.mp4"),
            f("CARDPARTY4 072626 2/CARDPARTY4 072626 01.mp4"),
        ];
        let groups = group_by_top_folder(&files);
        assert_eq!(groups.len(), 4);
        assert!(groups.iter().any(|g| g.id.starts_with("CARDPARTY4")));
        assert!(groups.iter().any(|g| g.id.contains("Cesium")));
        assert!(belongs_to_prefix(&files[3].relative, "CARDPARTY4 072626 2"));
        assert!(!belongs_to_prefix(&files[3].relative, "Breakouts"));
    }
}
