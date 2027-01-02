//! Recorder writing the live_recorder dataset format: a directory of
//! `events.jsonl` + `feed.jsonl` + `gaps.jsonl`, sealed by a
//! `manifest.json` whose sha256 map the replay loader verifies.
//!
//! Ordering contract (from the old recorder): a feed frame is durable
//! in `feed.jsonl` BEFORE the observation it produces is appended to
//! `events.jsonl`, so callers record the frame first.

use crate::events::MarketEvent;
use pd_ledger::canonical_json;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum RecorderError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("canonical: {0}")]
    Canonical(#[from] pd_ledger::CanonicalError),
    #[error("dataset: {0}")]
    Dataset(#[from] pd_replay::DatasetError),
    #[error("dataset directory holds foreign entries: {0}")]
    Conflict(String),
    #[error("recorder is sealed")]
    Sealed,
}

pub struct Recorder {
    dir: PathBuf,
    events: File,
    feed: File,
    gaps: Option<File>,
    feed_lines: u64,
    event_lines: u64,
    first_ts_utc: Option<String>,
    last_ts_utc: Option<String>,
    sealed: bool,
}

fn append_file(path: &Path) -> Result<File, RecorderError> {
    Ok(OpenOptions::new().create(true).append(true).open(path)?)
}

impl Recorder {
    /// Start a fresh dataset in `dir` (created if needed). Refuses a
    /// directory holding anything but the recorder's own data files.
    pub fn create(dir: &Path) -> Result<Self, RecorderError> {
        if dir.exists() {
            for entry in std::fs::read_dir(dir)? {
                let name = entry?.file_name().to_string_lossy().into_owned();
                if !matches!(
                    name.as_str(),
                    "events.jsonl" | "feed.jsonl" | "gaps.jsonl" | "manifest.json"
                ) {
                    return Err(RecorderError::Conflict(name));
                }
            }
        }
        std::fs::create_dir_all(dir)?;
        Ok(Self {
            events: append_file(&dir.join("events.jsonl"))?,
            feed: append_file(&dir.join("feed.jsonl"))?,
            gaps: None,
            dir: dir.to_path_buf(),
            feed_lines: 0,
            event_lines: 0,
            first_ts_utc: None,
            last_ts_utc: None,
            sealed: false,
        })
    }

    fn write_line(file: &mut File, value: &Value) -> Result<(), RecorderError> {
        let line = canonical_json(value)?;
        file.write_all(line.as_bytes())?;
        file.write_all(b"\n")?;
        file.flush()?;
        file.sync_data()?;
        Ok(())
    }

    /// Append one raw feed frame (`{ts, stream, payload}`, the old
    /// record_frame shape) and return its 1-based line number for use as
    /// a MarketEvent `raw_ref`. Frames are recorded VERBATIM: payloads
    /// may carry float leaves (vendor prices), so frames serialise with
    /// plain sorted-key JSON — the float-forbidding canonical form is
    /// the ledger hash chain's, not the recorder's (the old recorder
    /// used `json.dumps(..., sort_keys=True, allow_nan=False)`).
    pub fn record_frame(
        &mut self,
        ts_epoch_s: i64,
        stream: &str,
        payload: &Value,
    ) -> Result<u64, RecorderError> {
        if self.sealed {
            return Err(RecorderError::Sealed);
        }
        let line = json!({"payload": payload, "stream": stream, "ts": ts_epoch_s});
        let text = serde_json::to_string(&line)?;
        self.feed.write_all(text.as_bytes())?;
        self.feed.write_all(b"\n")?;
        self.feed.flush()?;
        self.feed.sync_data()?;
        self.feed_lines += 1;
        Ok(self.feed_lines)
    }

    /// Append one MarketEvent to events.jsonl.
    pub fn record_event(&mut self, event: &MarketEvent) -> Result<(), RecorderError> {
        if self.sealed {
            return Err(RecorderError::Sealed);
        }
        let value = serde_json::to_value(event)?;
        Self::write_line(&mut self.events, &value)?;
        self.event_lines += 1;
        if self.first_ts_utc.is_none() {
            self.first_ts_utc = Some(event.received_ts_utc.clone());
        }
        self.last_ts_utc = Some(event.received_ts_utc.clone());
        Ok(())
    }

    /// Append one closed feed gap to gaps.jsonl.
    pub fn record_gap(
        &mut self,
        start_ts_utc: &str,
        end_ts_utc: &str,
        stream: &str,
    ) -> Result<(), RecorderError> {
        if self.sealed {
            return Err(RecorderError::Sealed);
        }
        if self.gaps.is_none() {
            self.gaps = Some(append_file(&self.dir.join("gaps.jsonl"))?);
        }
        let line = json!({
            "end_ts_utc": end_ts_utc,
            "start_ts_utc": start_ts_utc,
            "stream": stream,
        });
        Self::write_line(self.gaps.as_mut().expect("just opened"), &line)?;
        Ok(())
    }

    pub fn feed_lines(&self) -> u64 {
        self.feed_lines
    }

    pub fn event_lines(&self) -> u64 {
        self.event_lines
    }

    /// Seal: write the manifest (digests of the data files) and accept
    /// the dataset with the replay loader.
    pub fn seal(
        mut self,
        sources: &BTreeMap<String, String>,
        notes: &str,
    ) -> Result<pd_replay::Manifest, RecorderError> {
        self.events.flush()?;
        self.feed.flush()?;
        let from = self.first_ts_utc.clone().unwrap_or_default();
        let to = self.last_ts_utc.clone().unwrap_or_default();
        let dataset_name = self
            .dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "dataset".to_string());
        self.sealed = true;
        Ok(pd_replay::dataset::seal_dataset(
            &self.dir,
            &dataset_name,
            &from,
            &to,
            sources,
            notes,
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_and_seal_roundtrip() {
        let dir = std::env::temp_dir().join("pd-feed-test-dataset");
        let _ = std::fs::remove_dir_all(&dir);
        let mut rec = Recorder::create(&dir).unwrap();
        let payload = json!({"method": "subscribeNewToken"});
        let line = rec
            .record_frame(1_765_000_000, "pumpportal", &payload)
            .unwrap();
        let event = MarketEvent::new(
            "portal_ws",
            "pumpportal",
            "2026-12-05T00:00:00Z",
            "2026-12-05T00:00:01Z",
            None,
            "portal_frame",
            payload.to_string().as_bytes(),
            format!("feed.jsonl:{line}"),
        );
        rec.record_event(&event).unwrap();
        let mut sources = BTreeMap::new();
        sources.insert(
            "portal_ws".to_string(),
            "wss://pumpportal.fun/api/data".to_string(),
        );
        let manifest = rec.seal(&sources, "test").unwrap();
        assert_eq!(manifest.dataset, "pd-feed-test-dataset");
        let loaded = pd_replay::load_dataset(&dir).unwrap();
        assert_eq!(loaded.events.len(), 1);
        assert_eq!(loaded.feed.len(), 1);
        let out1 = pd_replay::run_replay(&loaded);
        let out2 = pd_replay::run_replay(&loaded);
        assert_eq!(out1, out2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
