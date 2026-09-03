use anyhow::Result;
use rusqlite::{params, Connection};
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub struct LearningContext<'a> {
    pub relative_path: &'a str,
    pub filename: &'a str,
    pub recorder_type: Option<&'a str>,
    pub recorder_serial: Option<&'a str>,
    pub recorder_channel: Option<&'a str>,
}

#[derive(Debug, Clone)]
pub struct LearnedSuggestion {
    pub classification: String,
    pub confidence: f64,
    pub support: i64,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone)]
struct Feature {
    key: String,
    label: String,
    weight: f64,
    exact_device: bool,
}

pub fn record_feedback(
    conn: &Connection,
    recording_id: i64,
    classification: &str,
) -> Result<()> {
    let source = conn.query_row(
        "SELECT sf.relative_path, sf.original_filename,
                sf.recorder_type, sf.recorder_serial, sf.recorder_channel
         FROM recordings r
         JOIN source_files sf ON sf.id=r.source_file_id
         WHERE r.id=?1",
        params![recording_id],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
            ))
        },
    )?;
    let context = LearningContext {
        relative_path: &source.0,
        filename: &source.1,
        recorder_type: source.2.as_deref(),
        recorder_serial: source.3.as_deref(),
        recorder_channel: source.4.as_deref(),
    };
    for feature in features(&context) {
        conn.execute(
            "INSERT INTO classification_feedback
                (recording_id, feature_key, classification, confirmed_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(recording_id, feature_key) DO UPDATE SET
                classification=excluded.classification,
                confirmed_at=excluded.confirmed_at",
            params![recording_id, feature.key, classification, now()],
        )?;
    }
    Ok(())
}

pub fn backfill_confirmed(conn: &Connection) -> Result<()> {
    let confirmed: Vec<(i64, String)> = {
        let mut stmt = conn.prepare(
            "SELECT id, classification FROM recordings
             WHERE classification_origin='technician'
               AND classification IS NOT NULL AND classification != ''",
        )?;
        let collected = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        collected
    };
    for (recording_id, classification) in confirmed {
        record_feedback(conn, recording_id, &classification)?;
    }
    Ok(())
}

pub fn suggest(
    conn: &Connection,
    context: &LearningContext<'_>,
) -> Result<Option<LearnedSuggestion>> {
    let current_features = features(context);
    let mut scores: HashMap<String, f64> = HashMap::new();
    let mut max_support: HashMap<String, i64> = HashMap::new();
    let mut exact_support: HashSet<String> = HashSet::new();
    let mut reasons: HashMap<String, Vec<(f64, String)>> = HashMap::new();

    for feature in &current_features {
        let mut stmt = conn.prepare(
            "SELECT classification, COUNT(DISTINCT recording_id)
             FROM classification_feedback
             WHERE feature_key=?1
             GROUP BY classification",
        )?;
        let votes: Vec<(String, i64)> = stmt
            .query_map(params![feature.key], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        let total: i64 = votes.iter().map(|vote| vote.1).sum();
        if total == 0 {
            continue;
        }
        let history_boost = 1.0 + (total as f64).ln() * 0.22;
        for (classification, count) in votes {
            let agreement = count as f64 / total as f64;
            let contribution = feature.weight * agreement * history_boost;
            *scores.entry(classification.clone()).or_default() += contribution;
            max_support
                .entry(classification.clone())
                .and_modify(|current| *current = (*current).max(count))
                .or_insert(count);
            if feature.exact_device && count > 0 {
                exact_support.insert(classification.clone());
            }
            if agreement >= 0.67 {
                reasons
                    .entry(classification)
                    .or_default()
                    .push((contribution, feature.label.clone()));
            }
        }
    }

    let mut ranked: Vec<(String, f64)> = scores.into_iter().collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    let Some((classification, top_score)) = ranked.first().cloned() else {
        return Ok(None);
    };
    let runner_up = ranked.get(1).map(|item| item.1).unwrap_or(0.0);
    let support = max_support.get(&classification).copied().unwrap_or(0);
    let exact = exact_support.contains(&classification);
    if top_score < 1.0 || top_score - runner_up < 0.6 || (support < 2 && !exact) {
        return Ok(None);
    }

    let dominance = top_score / (top_score + runner_up).max(top_score);
    let confidence = (0.62
        + dominance * 0.17
        + (support.min(5) as f64 * 0.025)
        + if exact { 0.06 } else { 0.0 })
        .min(0.93);
    let mut matched_reasons = reasons.remove(&classification).unwrap_or_default();
    matched_reasons.sort_by(|a, b| b.0.total_cmp(&a.0));
    let reasons = matched_reasons
        .into_iter()
        .map(|item| item.1)
        .take(3)
        .collect();

    Ok(Some(LearnedSuggestion {
        classification,
        confidence,
        support,
        reasons,
    }))
}

fn features(context: &LearningContext<'_>) -> Vec<Feature> {
    let mut out = Vec::new();
    if let (Some(recorder_type), Some(serial), Some(channel)) = (
        clean(context.recorder_type),
        clean(context.recorder_serial),
        clean(context.recorder_channel),
    ) {
        out.push(Feature {
            key: format!("device:{recorder_type}:{serial}:{channel}"),
            label: "same recorder serial and channel".into(),
            weight: 5.0,
            exact_device: true,
        });
    }
    if let (Some(recorder_type), Some(channel)) = (
        clean(context.recorder_type),
        clean(context.recorder_channel),
    ) {
        out.push(Feature {
            key: format!("recorder-channel:{recorder_type}:{channel}"),
            label: "same recorder model and channel".into(),
            weight: 2.8,
            exact_device: false,
        });
    }

    let filename_tokens = normalized_tokens(context.filename);
    let pattern = filename_pattern(&filename_tokens);
    if !pattern.is_empty() {
        out.push(Feature {
            key: format!("filename-pattern:{pattern}"),
            label: "matching filename pattern".into(),
            weight: 2.4,
            exact_device: false,
        });
    }

    let ignored = [
        "video", "videos", "recording", "recordings", "file", "files", "clip", "session",
        "room", "stage", "mainstage", "day", "bak", "backup", "final", "copy",
    ];
    let mut seen = HashSet::new();
    for token in filename_tokens {
        if token.len() < 3
            || token.chars().all(|c| c.is_ascii_digit())
            || ignored.contains(&token.as_str())
            || !seen.insert(token.clone())
        {
            continue;
        }
        out.push(Feature {
            key: format!("filename-token:{token}"),
            label: format!("filename cue “{token}”"),
            weight: 0.55,
            exact_device: false,
        });
        if seen.len() >= 8 {
            break;
        }
    }

    if let Some(parent) = Path::new(context.relative_path)
        .parent()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
    {
        let folder = normalized_tokens(parent).join("-");
        if !folder.is_empty() {
            out.push(Feature {
                key: format!("parent-folder:{folder}"),
                label: format!("matching “{parent}” folder"),
                weight: 1.0,
                exact_device: false,
            });
        }
    }
    out
}

fn filename_pattern(tokens: &[String]) -> String {
    let mut pattern = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        let token = &tokens[index];
        if ["cam", "camera", "input", "channel", "ch"].contains(&token.as_str()) {
            if let Some(next) = tokens.get(index + 1).filter(|next| next.chars().all(|c| c.is_ascii_digit())) {
                pattern.push(format!("{token}{next}"));
                index += 2;
                continue;
            }
        }
        if token.chars().all(|c| c.is_ascii_digit()) {
            pattern.push("#".into());
        } else {
            pattern.push(normalize_embedded_numbers(token));
        }
        index += 1;
    }
    pattern.join("-")
}

fn normalize_embedded_numbers(token: &str) -> String {
    if ["cam", "camera", "input", "channel", "ch"]
        .iter()
        .any(|prefix| token.strip_prefix(prefix).is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())))
    {
        return token.to_string();
    }
    let mut out = String::new();
    let mut in_digits = false;
    for ch in token.chars() {
        if ch.is_ascii_digit() {
            if !in_digits {
                out.push('#');
            }
            in_digits = true;
        } else {
            out.push(ch);
            in_digits = false;
        }
    }
    out
}

fn normalized_tokens(value: &str) -> Vec<String> {
    let stem = Path::new(value)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(value);
    stem.to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .collect()
}

fn clean(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| value.to_ascii_lowercase())
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE classification_feedback (
                recording_id INTEGER NOT NULL,
                feature_key TEXT NOT NULL,
                classification TEXT NOT NULL,
                confirmed_at TEXT NOT NULL,
                PRIMARY KEY(recording_id, feature_key)
            );",
        )
        .unwrap();
        conn
    }

    #[test]
    fn learns_after_two_matching_corrections() {
        let conn = test_db();
        let context = LearningContext {
            relative_path: "Playback/Playback_0042.mp4",
            filename: "Playback_0042.mp4",
            recorder_type: None,
            recorder_serial: None,
            recorder_channel: None,
        };
        for feature in features(&context) {
            for recording_id in [1, 2] {
                conn.execute(
                    "INSERT INTO classification_feedback VALUES (?1, ?2, 'GFX', 'now')",
                    params![recording_id, feature.key],
                )
                .unwrap();
            }
        }
        let learned = suggest(&conn, &context).unwrap().unwrap();
        assert_eq!(learned.classification, "GFX");
        assert!(learned.confidence >= 0.8);
        assert_eq!(learned.support, 2);
    }

    #[test]
    fn conflicting_examples_do_not_force_a_guess() {
        let conn = test_db();
        let context = LearningContext {
            relative_path: "Video ISO Files/Feed_0042.mp4",
            filename: "Feed_0042.mp4",
            recorder_type: None,
            recorder_serial: None,
            recorder_channel: None,
        };
        for feature in features(&context) {
            conn.execute(
                "INSERT INTO classification_feedback VALUES (1, ?1, 'GFX', 'now')",
                params![feature.key],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO classification_feedback VALUES (2, ?1, 'ISO', 'now')",
                params![feature.key],
            )
            .unwrap();
        }
        assert!(suggest(&conn, &context).unwrap().is_none());
    }
}
