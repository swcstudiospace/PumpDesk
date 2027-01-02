//! The in-repo window-1 derived subset fixture loads, verifies against
//! its manifest digests, and replays deterministically.

use pd_replay::{load_dataset, run_replay};
use std::path::PathBuf;

#[test]
fn window1_subset_loads_and_replays_deterministically() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/replay/window1-subset");
    let dataset = load_dataset(&dir).expect("subset dataset loads and verifies");
    assert_eq!(dataset.manifest.dataset, "window1-subset");
    assert!(!dataset.events.is_empty());
    let halts = dataset
        .events
        .iter()
        .filter(|e| e.get("type").and_then(|v| v.as_str()) == Some("HaltSet"))
        .count();
    assert_eq!(halts, 2, "both recorded HaltSet rows are in the subset");
    let first = run_replay(&dataset);
    let second = run_replay(&dataset);
    assert_eq!(first, second);
}
