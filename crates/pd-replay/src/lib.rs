//! pd-replay: dataset loader + deterministic replay harness.
//!
//! Datasets are directories of `manifest.json` + `events.jsonl` (+
//! optional `feed.jsonl`, `gaps.jsonl`) in the old desk's
//! `replay/live_recorder.py` format. Loading verifies the manifest's
//! sha256 digests. The runner is a pure function of the dataset bytes:
//! two runs over the same dataset produce byte-identical output.

pub mod dataset;
pub mod reproduce;
pub mod runner;
pub mod ts;

pub use dataset::{load_dataset, Dataset, DatasetError, Manifest};
pub use reproduce::{reproduce_window1, ReproductionReport};
pub use runner::run_replay;
