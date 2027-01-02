//! Exemption-absence test (PRD §6 / R-4): the PR #192/#196 paper-only
//! halt exemption mechanism must not exist in the rewrite — no exemption
//! fields, no mode-resolved widening, in any mode.
//!
//! The forbidden patterns are built from fragments so the literal strings
//! never appear in this crate's source (the PRD grep over `crates/` stays
//! clean outside docs).

use std::path::{Path, PathBuf};

fn forbidden_patterns() -> Vec<String> {
    vec![
        concat!("paper_daily_loss", "_halt_fraction").to_string(),
        concat!("paper_drawdown", "_halt_fraction").to_string(),
        concat!("daily_loss_halt", "_limit").to_string(),
        concat!("drawdown_halt", "_limit").to_string(),
    ]
}

fn collect_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_sources(&path, out);
        } else if matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("rs") | Some("toml")
        ) {
            out.push(path);
        }
    }
}

#[test]
fn exemption_mechanism_is_absent() {
    let crates_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates dir")
        .to_path_buf();
    let mut files = Vec::new();
    collect_sources(&crates_dir, &mut files);
    assert!(!files.is_empty(), "source scan found no files");
    let patterns = forbidden_patterns();
    for file in &files {
        let text = std::fs::read_to_string(file).expect("read source");
        for pattern in &patterns {
            assert!(
                !text.contains(pattern.as_str()),
                "exemption pattern {pattern} found in {}",
                file.display()
            );
        }
    }
}
