//! pd-feed: datasource adapters + recorder (PRD §3).
//!
//! Replay mode first, live endpoints last. Every adapter emits the
//! internal provenance schema (`MarketEvent`); raw payloads are recorded
//! verbatim to the dataset's `feed.jsonl`. The read-only boundary is
//! validated at startup: TLS-only, keyless endpoints, credential-bearing
//! URLs refused. Paper only: quote-only Jupiter, no swap execution, no
//! wallet, no keys anywhere. Pyth is excluded by name (parked, paid).

pub mod adapters;
pub mod boundary;
pub mod events;
pub mod recorder;

pub use boundary::{validate_endpoint, BoundaryError};
pub use events::MarketEvent;
pub use recorder::Recorder;
