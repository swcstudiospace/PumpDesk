//! pd-engine binary: JSON-lines protocol over stdin/stdout.
//!
//! One request per line, one reply per line, protocol `pd-core-iface/1`
//! (see crates/pd-engine/PROTOCOL.md). The process keeps serving after
//! malformed lines; EOF on stdin ends it cleanly.

use std::io::{BufRead, Write};

fn main() {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = pd_engine::handle_line(&line);
        if writeln!(out, "{reply}").is_err() || out.flush().is_err() {
            break;
        }
    }
}
