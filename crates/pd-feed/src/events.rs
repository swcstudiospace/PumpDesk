//! The internal provenance event schema (PRD §3): every adapter emits
//! exactly this shape; raw payloads ride in the dataset's `feed.jsonl`
//! and are referenced by `raw_ref`, never copied into the event.

use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MarketEvent {
    /// Adapter id: portal_ws | solana_rpc | jupiter_quote | pumpfun_rest.
    pub source: String,
    /// Feed stream name (the live_recorder streams: pumpportal, logs,
    /// transaction, config — plus solana_rpc for RPC polls).
    pub stream: String,
    /// Source-claimed timestamp (ISO-8601 UTC), when the source gives one.
    pub ts_utc: String,
    /// Local receive timestamp (ISO-8601 UTC).
    pub received_ts_utc: String,
    pub mint: Option<String>,
    pub kind: String,
    /// sha256 of the raw payload bytes, hex.
    pub payload_hash: String,
    /// Reference into feed.jsonl, e.g. `feed.jsonl:42` (1-based line).
    pub raw_ref: String,
}

impl MarketEvent {
    pub fn payload_hash_of(raw: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(raw);
        format!("{:x}", h.finalize())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        source: &str,
        stream: &str,
        ts_utc: &str,
        received_ts_utc: &str,
        mint: Option<String>,
        kind: &str,
        raw: &[u8],
        raw_ref: String,
    ) -> Self {
        Self {
            source: source.to_string(),
            stream: stream.to_string(),
            ts_utc: ts_utc.to_string(),
            received_ts_utc: received_ts_utc.to_string(),
            mint,
            kind: kind.to_string(),
            payload_hash: Self::payload_hash_of(raw),
            raw_ref,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_is_sha256_of_raw() {
        // sha256("") is a known constant.
        assert_eq!(
            MarketEvent::payload_hash_of(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
