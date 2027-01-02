//! Window-1 qualification test (PRD U2.1 verify).
//!
//! Folds the staged window-1 ledger (out-of-repo fixture; see the fixture
//! README in the scratch fixtures directory) and asserts the recorded
//! counts, then verifies the full 20,297-event hash chain.
//!
//! The fixture is not committed (17 MB sqlite), so this test runs only when
//! the fixture is present: `PD_WINDOW1_LEDGER` env var, or the default
//! Texas scratch path. CI runs it as a no-op skip; the staged run is the
//! evidence.

use pd_ledger::{fold_all, LedgerState, LedgerStore};
use std::path::PathBuf;

fn fixture_path() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("PD_WINDOW1_LEDGER") {
        let p = PathBuf::from(p);
        if p.exists() {
            return Some(p);
        }
    }
    let default = PathBuf::from(
        "/data/dev/scratch/pumpdesk-actuarial-rewrite-2027-01-02/fixtures/window-1/ledger.sqlite",
    );
    if default.exists() {
        Some(default)
    } else {
        None
    }
}

#[test]
fn window1_fold_and_chain() {
    let Some(path) = fixture_path() else {
        eprintln!("window-1 fixture not staged; skipping (see fixture README)");
        return;
    };
    let mut store = LedgerStore::open(&path).expect("open window-1 ledger");
    assert_eq!(store.count().unwrap(), 20_297);
    let initial_equity: i64 = store
        .get_meta("initial_equity_lamports")
        .unwrap()
        .expect("initial equity meta")
        .parse()
        .unwrap();
    assert_eq!(initial_equity, 10_000_000_000);
    let state = fold_all(
        &store,
        LedgerState::initial("paper", initial_equity, "2026-12-02"),
        None,
    )
    .unwrap();
    assert_eq!(state.opened_total, 399, "PositionOpened count");
    assert_eq!(state.closed_total, 398, "PositionClosed count");
    assert_eq!(state.fills_total, 797, "FillRecorded count");
    assert_eq!(state.seq, 20_297);
    assert!(store.verify().unwrap(), "full hash chain verifies");
}
