//! Dataset loading: `manifest.json` + `events.jsonl` (+ optional
//! `feed.jsonl` / `gaps.jsonl`), with sha256 verification of every file
//! the manifest lists — the acceptance rule of the old `seal_directory`.

use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum DatasetError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("manifest field missing: {0}")]
    MissingField(String),
    #[error("sha256 mismatch for {file}: manifest {expected}, actual {actual}")]
    DigestMismatch {
        file: String,
        expected: String,
        actual: String,
    },
    #[error("{file} line {line}: not a JSON object")]
    BadLine { file: String, line: usize },
    #[error("dataset file listed in manifest is missing: {0}")]
    MissingFile(String),
}

#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    pub dataset: String,
    pub recorded_from_utc: String,
    pub recorded_to_utc: String,
    #[serde(default)]
    pub seed_hint: i64,
    #[serde(default)]
    pub provenance: Option<String>,
    #[serde(default)]
    pub sources: BTreeMap<String, String>,
    pub sha256: BTreeMap<String, String>,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone)]
pub struct Dataset {
    pub dir: PathBuf,
    pub manifest: Manifest,
    pub events: Vec<Value>,
    pub feed: Vec<Value>,
    pub gaps: Vec<Value>,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

fn read_jsonl(dir: &Path, name: &str, required: bool) -> Result<Vec<Value>, DatasetError> {
    let path = dir.join(name);
    if !path.exists() {
        if required {
            return Err(DatasetError::MissingFile(name.to_string()));
        }
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(&path)?;
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let value: Value = serde_json::from_str(line)?;
        if !value.is_object() {
            return Err(DatasetError::BadLine {
                file: name.to_string(),
                line: i + 1,
            });
        }
        out.push(value);
    }
    Ok(out)
}

/// Load and verify a dataset directory. Every file named in the
/// manifest's sha256 map must exist and digest-match.
pub fn load_dataset(dir: &Path) -> Result<Dataset, DatasetError> {
    let manifest_text = std::fs::read_to_string(dir.join("manifest.json"))?;
    let manifest: Manifest = serde_json::from_str(&manifest_text)?;
    for (name, expected) in &manifest.sha256 {
        let path = dir.join(name);
        if !path.exists() {
            return Err(DatasetError::MissingFile(name.clone()));
        }
        let actual = sha256_hex(&std::fs::read(&path)?);
        if &actual != expected {
            return Err(DatasetError::DigestMismatch {
                file: name.clone(),
                expected: expected.clone(),
                actual,
            });
        }
    }
    Ok(Dataset {
        dir: dir.to_path_buf(),
        events: read_jsonl(dir, "events.jsonl", true)?,
        feed: read_jsonl(dir, "feed.jsonl", false)?,
        gaps: read_jsonl(dir, "gaps.jsonl", false)?,
        manifest,
    })
}

/// Seal a dataset directory: digest the data files present and write
/// `manifest.json`, then accept it with `load_dataset` (the old
/// `seal_directory` contract — a dataset the loader refuses is never
/// sealed). Used by the pd-feed recorder.
pub fn seal_dataset(
    dir: &Path,
    dataset: &str,
    recorded_from_utc: &str,
    recorded_to_utc: &str,
    sources: &BTreeMap<String, String>,
    notes: &str,
) -> Result<Manifest, DatasetError> {
    let mut sha256 = BTreeMap::new();
    for name in ["events.jsonl", "feed.jsonl", "gaps.jsonl"] {
        let path = dir.join(name);
        if path.exists() {
            sha256.insert(name.to_string(), sha256_hex(&std::fs::read(&path)?));
        }
    }
    let manifest = serde_json::json!({
        "dataset": dataset,
        "recorded_from_utc": recorded_from_utc,
        "recorded_to_utc": recorded_to_utc,
        "seed_hint": 0,
        "sources": sources,
        "sha256": sha256,
        "notes": notes,
    });
    let text = serde_json::to_string_pretty(&manifest)? + "\n";
    std::fs::write(dir.join("manifest.json"), text)?;
    let loaded = load_dataset(dir)?;
    Ok(loaded.manifest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_mismatch_refused() {
        let dir = std::env::temp_dir().join("pd-replay-test-digest");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("events.jsonl"), "{\"a\":1}\n").unwrap();
        let manifest = serde_json::json!({
            "dataset": "t", "recorded_from_utc": "2026-01-01T00:00:00Z",
            "recorded_to_utc": "2026-01-01T00:01:00Z",
            "sha256": {"events.jsonl": "0".repeat(64)}, "notes": ""
        });
        std::fs::write(
            dir.join("manifest.json"),
            serde_json::to_string(&manifest).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            load_dataset(&dir),
            Err(DatasetError::DigestMismatch { .. })
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
