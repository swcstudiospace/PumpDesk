//! Hash-chained SQLite store: port of `ledger/store.py`.
//!
//! Single writer discipline is the caller's; every append reads the chain
//! head, computes `(seq, prev_hash, hash)` over canonical JSON and inserts.
//! The hash input covers `prev_hash, seq, ts_utc, source, correlation_id,
//! idempotency_key, type, payload_json`. Genesis `prev_hash` is 64 zeros.
//! The DDL below is the old schema verbatim (events + snapshots + meta +
//! strategy sidecar tables, append-only triggers, the three M-2026-1120
//! indexes).

use crate::canonical::{canonical_json, CanonicalError};
use rusqlite::{params, Connection};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub const GENESIS_PREV_HASH: &str =
    "0000000000000000000000000000000000000000000000000000000000000000";
pub const SCHEMA_VERSION: &str = "1";
pub const SOURCES: [&str; 3] = ["paper", "replay", "manual"];

const SCHEMA: &str = "
PRAGMA journal_mode = WAL;
PRAGMA synchronous = FULL;
PRAGMA busy_timeout = 5000;
CREATE TABLE IF NOT EXISTS events (
  seq             INTEGER PRIMARY KEY,
  ts_utc          TEXT    NOT NULL,
  source          TEXT    NOT NULL,
  correlation_id  TEXT    NOT NULL,
  idempotency_key TEXT    NOT NULL UNIQUE,
  type            TEXT    NOT NULL,
  payload_json    TEXT    NOT NULL,
  prev_hash       TEXT    NOT NULL,
  hash            TEXT    NOT NULL UNIQUE
);
CREATE TRIGGER IF NOT EXISTS events_append_only_u BEFORE UPDATE ON events
BEGIN SELECT RAISE(ABORT, 'ledger is append-only'); END;
CREATE TRIGGER IF NOT EXISTS events_append_only_d BEFORE DELETE ON events
BEGIN SELECT RAISE(ABORT, 'ledger is append-only'); END;
CREATE TABLE IF NOT EXISTS snapshots (
  seq         INTEGER PRIMARY KEY,
  ts_utc      TEXT    NOT NULL,
  state_json  TEXT    NOT NULL
);
CREATE TRIGGER IF NOT EXISTS snapshots_append_only_u BEFORE UPDATE ON snapshots
BEGIN SELECT RAISE(ABORT, 'ledger is append-only'); END;
CREATE TRIGGER IF NOT EXISTS snapshots_append_only_d BEFORE DELETE ON snapshots
BEGIN SELECT RAISE(ABORT, 'ledger is append-only'); END;
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS idx_events_type_ts ON events (type, ts_utc, seq);
CREATE INDEX IF NOT EXISTS idx_events_correlation ON events (correlation_id, seq);
CREATE INDEX IF NOT EXISTS idx_events_ts_seq ON events (ts_utc, seq);
CREATE TABLE IF NOT EXISTS strategy_ticket_refs (
  ticket_id   TEXT PRIMARY KEY,
  strategy_id TEXT NOT NULL,
  event_id    TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS strategy_state (
  strategy_id TEXT PRIMARY KEY,
  state_json  TEXT NOT NULL,
  state_hash  TEXT NOT NULL
);
";

#[derive(Debug, thiserror::Error)]
pub enum LedgerError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("canonical json: {0}")]
    Canonical(#[from] CanonicalError),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("ledger inconsistent at seq {seq}: {detail}")]
    Inconsistent { seq: i64, detail: String },
    #[error("{0}")]
    Invalid(String),
}

/// One stored ledger row, in `read()` shape (payload parsed).
#[derive(Debug, Clone, PartialEq)]
pub struct LedgerEvent {
    pub seq: i64,
    pub ts_utc: String,
    pub source: String,
    pub correlation_id: String,
    pub idempotency_key: String,
    pub event_type: String,
    pub payload: Value,
    pub payload_json: String,
    pub prev_hash: String,
    pub hash: String,
}

/// Append input for one event (payload as a JSON value; canonicalised on
/// append, floats rejected).
#[derive(Debug, Clone)]
pub struct AppendEvent {
    pub ts_utc: String,
    pub source: String,
    pub correlation_id: String,
    pub idempotency_key: String,
    pub event_type: String,
    pub payload: Value,
}

#[allow(clippy::too_many_arguments)]
fn row_hash(
    prev_hash: &str,
    seq: i64,
    ts_utc: &str,
    source: &str,
    correlation_id: &str,
    idempotency_key: &str,
    event_type: &str,
    payload_json: &str,
) -> Result<String, LedgerError> {
    let body = serde_json::json!({
        "correlation_id": correlation_id,
        "idempotency_key": idempotency_key,
        "payload_json": payload_json,
        "prev_hash": prev_hash,
        "seq": seq,
        "source": source,
        "ts_utc": ts_utc,
        "type": event_type,
    });
    let canonical = canonical_json(&body)?;
    let mut hasher = Sha256::new();
    hasher.update(canonical.as_bytes());
    Ok(format!("{:x}", hasher.finalize()))
}

fn check_envelope(e: &AppendEvent) -> Result<(), LedgerError> {
    if !SOURCES.contains(&e.source.as_str()) {
        return Err(LedgerError::Invalid(format!(
            "source must be one of {SOURCES:?}, got {:?}",
            e.source
        )));
    }
    if e.ts_utc.is_empty()
        || e.correlation_id.is_empty()
        || e.idempotency_key.is_empty()
        || e.event_type.is_empty()
    {
        return Err(LedgerError::Invalid(
            "ts_utc, correlation_id, idempotency_key and type are required".into(),
        ));
    }
    if !e.payload.is_object() {
        return Err(LedgerError::Invalid("payload must be a mapping".into()));
    }
    Ok(())
}

pub struct LedgerStore {
    conn: Connection,
    inconsistent: bool,
}

impl LedgerStore {
    /// Open (creating if needed) a ledger at `path` and apply the schema.
    pub fn open(path: &std::path::Path) -> Result<Self, LedgerError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| LedgerError::Invalid(e.to_string()))?;
            }
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self {
            conn,
            inconsistent: false,
        })
    }

    /// Open an in-memory ledger (tests).
    pub fn open_in_memory() -> Result<Self, LedgerError> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self {
            conn,
            inconsistent: false,
        })
    }

    fn require_consistent(&self) -> Result<(), LedgerError> {
        if self.inconsistent {
            return Err(LedgerError::Inconsistent {
                seq: 0,
                detail: "ledger is INCONSISTENT: appends refused".into(),
            });
        }
        Ok(())
    }

    /// Append one event; returns the stored row. Duplicate idempotency keys
    /// are refused by the UNIQUE constraint.
    pub fn append(&mut self, event: &AppendEvent) -> Result<LedgerEvent, LedgerError> {
        let stored = self.append_batch(std::slice::from_ref(event))?;
        Ok(stored.into_iter().next().expect("one in, one out"))
    }

    /// Append many events atomically with per-row hash chaining; any error
    /// rolls the whole batch back.
    pub fn append_batch(
        &mut self,
        events: &[AppendEvent],
    ) -> Result<Vec<LedgerEvent>, LedgerError> {
        if events.is_empty() {
            return Ok(Vec::new());
        }
        self.require_consistent()?;
        let tx = self.conn.transaction()?;
        let (mut seq, mut prev_hash) = match head_of(&tx)? {
            None => (1, GENESIS_PREV_HASH.to_string()),
            Some((s, h)) => (s + 1, h),
        };
        let mut stored = Vec::with_capacity(events.len());
        for e in events {
            check_envelope(e)?;
            let payload_json = canonical_json(&e.payload)?;
            let hash = row_hash(
                &prev_hash,
                seq,
                &e.ts_utc,
                &e.source,
                &e.correlation_id,
                &e.idempotency_key,
                &e.event_type,
                &payload_json,
            )?;
            tx.execute(
                "INSERT INTO events (seq, ts_utc, source, correlation_id, idempotency_key, type, payload_json, prev_hash, hash) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![seq, e.ts_utc, e.source, e.correlation_id, e.idempotency_key, e.event_type, payload_json, prev_hash, hash],
            )?;
            stored.push(LedgerEvent {
                seq,
                ts_utc: e.ts_utc.clone(),
                source: e.source.clone(),
                correlation_id: e.correlation_id.clone(),
                idempotency_key: e.idempotency_key.clone(),
                event_type: e.event_type.clone(),
                payload: e.payload.clone(),
                payload_json,
                prev_hash: prev_hash.clone(),
                hash: hash.clone(),
            });
            seq += 1;
            prev_hash = hash;
        }
        tx.commit()?;
        Ok(stored)
    }

    /// Recompute every row hash in seq order; on mismatch the store latches
    /// inconsistent and appends are refused (the old store's behaviour).
    pub fn verify(&mut self) -> Result<bool, LedgerError> {
        let events = self.read_all()?;
        let mut expected_prev = GENESIS_PREV_HASH.to_string();
        for e in &events {
            if e.prev_hash != expected_prev {
                self.inconsistent = true;
                return Err(LedgerError::Inconsistent {
                    seq: e.seq,
                    detail: "prev_hash does not chain".into(),
                });
            }
            let recomputed = row_hash(
                &e.prev_hash,
                e.seq,
                &e.ts_utc,
                &e.source,
                &e.correlation_id,
                &e.idempotency_key,
                &e.event_type,
                &e.payload_json,
            )?;
            if recomputed != e.hash {
                self.inconsistent = true;
                return Err(LedgerError::Inconsistent {
                    seq: e.seq,
                    detail: "hash mismatch".into(),
                });
            }
            expected_prev = e.hash.clone();
        }
        self.inconsistent = false;
        Ok(true)
    }

    pub fn count(&self) -> Result<i64, LedgerError> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))?)
    }

    /// All events in seq order (full fold read; served by the seq PK).
    pub fn read_all(&self) -> Result<Vec<LedgerEvent>, LedgerError> {
        self.read_since(0, None)
    }

    /// Events with `seq > since_seq`, optionally filtered to `types`, in seq
    /// order. Type filtering uses `idx_events_type_ts`; the seq scan uses the
    /// PK, so a cached fold resumes in O(new events), never re-reading the
    /// whole ledger per step (R-8).
    pub fn read_since(
        &self,
        since_seq: i64,
        types: Option<&[&str]>,
    ) -> Result<Vec<LedgerEvent>, LedgerError> {
        let (sql, binds): (String, Vec<String>) = match types {
            Some(ts) if !ts.is_empty() => {
                let placeholders = vec!["?"; ts.len()].join(",");
                (
                    format!(
                        "SELECT seq, ts_utc, source, correlation_id, idempotency_key, type, payload_json, prev_hash, hash FROM events WHERE seq > ? AND type IN ({placeholders}) ORDER BY seq ASC"
                    ),
                    ts.iter().map(|s| s.to_string()).collect(),
                )
            }
            _ => (
                "SELECT seq, ts_utc, source, correlation_id, idempotency_key, type, payload_json, prev_hash, hash FROM events WHERE seq > ? ORDER BY seq ASC".to_string(),
                Vec::new(),
            ),
        };
        let mut stmt = self.conn.prepare(&sql)?;
        let mut all: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(binds.len() + 1);
        all.push(&since_seq);
        for b in &binds {
            all.push(b);
        }
        let rows = stmt.query_map(all.as_slice(), |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, String>(8)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (
                seq,
                ts_utc,
                source,
                correlation_id,
                idempotency_key,
                event_type,
                payload_json,
                prev_hash,
                hash,
            ) = r?;
            let payload: Value = serde_json::from_str(&payload_json)?;
            out.push(LedgerEvent {
                seq,
                ts_utc,
                source,
                correlation_id,
                idempotency_key,
                event_type,
                payload,
                payload_json,
                prev_hash,
                hash,
            });
        }
        Ok(out)
    }

    /// The event stored under `idempotency_key`, if any.
    pub fn by_key(&self, idempotency_key: &str) -> Result<Option<LedgerEvent>, LedgerError> {
        let all = self.read_since(0, None)?;
        Ok(all
            .into_iter()
            .find(|e| e.idempotency_key == idempotency_key))
    }

    pub fn get_meta(&self, key: &str) -> Result<Option<String>, LedgerError> {
        let mut stmt = self.conn.prepare("SELECT value FROM meta WHERE key = ?")?;
        let mut rows = stmt.query(params![key])?;
        match rows.next()? {
            Some(row) => Ok(Some(row.get(0)?)),
            None => Ok(None),
        }
    }

    pub fn set_meta(&mut self, key: &str, value: &str) -> Result<(), LedgerError> {
        self.conn.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn latest_snapshot_seq(&self) -> Result<Option<i64>, LedgerError> {
        let mut stmt = self
            .conn
            .prepare("SELECT seq FROM snapshots ORDER BY seq DESC LIMIT 1")?;
        let mut rows = stmt.query([])?;
        match rows.next()? {
            Some(row) => Ok(Some(row.get(0)?)),
            None => Ok(None),
        }
    }

    pub fn write_snapshot(
        &mut self,
        seq: i64,
        ts_utc: &str,
        state_json: &str,
    ) -> Result<(), LedgerError> {
        self.conn.execute(
            "INSERT INTO snapshots (seq, ts_utc, state_json) VALUES (?1, ?2, ?3)",
            params![seq, ts_utc, state_json],
        )?;
        Ok(())
    }
}

fn head_of(tx: &rusqlite::Transaction) -> Result<Option<(i64, String)>, LedgerError> {
    let mut stmt = tx.prepare("SELECT seq, hash FROM events ORDER BY seq DESC LIMIT 1")?;
    let mut rows = stmt.query([])?;
    match rows.next()? {
        Some(row) => Ok(Some((row.get(0)?, row.get(1)?))),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ev(key: &str, ty: &str) -> AppendEvent {
        AppendEvent {
            ts_utc: "2026-12-02T21:26:57Z".into(),
            source: "paper".into(),
            correlation_id: "desk".into(),
            idempotency_key: key.into(),
            event_type: ty.into(),
            payload: json!({"source": "paper"}),
        }
    }

    #[test]
    fn append_verify_and_genesis() {
        let mut store = LedgerStore::open_in_memory().unwrap();
        let first = store.append(&ev("k1", "JournalNote")).unwrap();
        assert_eq!(first.seq, 1);
        assert_eq!(first.prev_hash, GENESIS_PREV_HASH);
        let second = store.append(&ev("k2", "JournalNote")).unwrap();
        assert_eq!(second.prev_hash, first.hash);
        assert!(store.verify().unwrap());
        assert_eq!(store.count().unwrap(), 2);
    }

    #[test]
    fn duplicate_key_refused_atomically() {
        let mut store = LedgerStore::open_in_memory().unwrap();
        store.append(&ev("k1", "JournalNote")).unwrap();
        let batch = vec![ev("k2", "JournalNote"), ev("k1", "JournalNote")];
        assert!(store.append_batch(&batch).is_err());
        assert_eq!(store.count().unwrap(), 1);
    }

    #[test]
    fn float_payload_refused() {
        let mut store = LedgerStore::open_in_memory().unwrap();
        let mut e = ev("k1", "JournalNote");
        e.payload = json!({"x": 1.5});
        assert!(store.append(&e).is_err());
    }
}
