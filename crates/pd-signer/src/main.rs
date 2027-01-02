//! The 2.0 desk-signer arrives in phase 9. Until then this binary refuses to
//! run, loads no key and signs nothing.

use std::process::ExitCode;

/// The desk's "live refused" exit code.
const EXIT_LIVE_REFUSED: u8 = 3;

fn main() -> ExitCode {
    eprintln!("desk-signer 2.0 is not built yet: it loads no key and signs nothing");
    ExitCode::from(EXIT_LIVE_REFUSED)
}
