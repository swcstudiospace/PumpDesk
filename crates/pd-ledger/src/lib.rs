//! pd-ledger: hash-chained append-only SQLite event store.
//!
//! Faithful Rust port of the old desk's `ledger/store.py`,
//! `core/idempotency.py` (canonical JSON) and `ledger/reducer.py` (fold).
//! Paper only: this crate stores paper/replay/manual events; it has no
//! live-order, wallet or signing code path.

pub mod canonical;
pub mod fold;
pub mod store;

pub use canonical::{canonical_json, CanonicalError};
pub use fold::{fold_all, FoldCache, LedgerState};
pub use store::{LedgerError, LedgerEvent, LedgerStore, GENESIS_PREV_HASH};
