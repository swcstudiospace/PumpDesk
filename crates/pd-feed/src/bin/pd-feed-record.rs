//! pd-feed-record: a bounded paper recording session against the live
//! public feeds (PRD U2.4 verify). Records PumpPortal websocket frames
//! and Solana RPC slot polls into a sealed replay dataset. Paper only:
//! subscribe/read methods only, no orders, no wallet, no keys.
//!
//! Usage: pd-feed-record --out <dir> --secs <seconds>

use pd_feed::adapters::{PortalWs, SolanaRpc};
use pd_feed::{MarketEvent, Recorder};
use pd_replay::ts::format_ts_utc;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn now_epoch_s() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = arg_value(&args, "--out").expect("--out <dir> is required");
    let secs: u64 = arg_value(&args, "--secs")
        .and_then(|v| v.parse().ok())
        .unwrap_or(600);
    let dir = std::path::PathBuf::from(&out);

    // Boundary validation at startup, before any transport exists.
    let portal_endpoint = PortalWs::endpoint().expect("portal endpoint validates");
    let rpc = SolanaRpc::new().expect("rpc adapter constructs");

    // Portal thread: connect, subscribe, forward raw frames.
    let (tx, rx) = mpsc::channel::<String>();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_in_thread = stop.clone();
    let portal_thread = std::thread::spawn(move || {
        let (mut socket, _resp) = match tungstenite::connect(portal_endpoint) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("portal connect failed: {e}");
                return;
            }
        };
        for method in ["subscribeNewToken", "subscribeMigration"] {
            let frame = PortalWs::subscribe_frame(method).expect("allowlisted");
            if socket
                .send(tungstenite::Message::Text(frame.to_string()))
                .is_err()
            {
                return;
            }
        }
        // Read with a short timeout so the thread notices shutdown via
        // channel drop; frames are forwarded verbatim.
        match socket.get_mut() {
            tungstenite::stream::MaybeTlsStream::Plain(stream) => {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
            }
            tungstenite::stream::MaybeTlsStream::Rustls(stream) => {
                let _ = stream
                    .sock
                    .set_read_timeout(Some(Duration::from_millis(500)));
            }
            _ => {}
        }
        loop {
            match socket.read() {
                Ok(tungstenite::Message::Text(text)) => {
                    if tx.send(text.to_string()).is_err() {
                        return;
                    }
                }
                Ok(tungstenite::Message::Binary(bytes)) => {
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    if tx.send(text).is_err() {
                        return;
                    }
                }
                Ok(tungstenite::Message::Close(_)) => return,
                Ok(_) => {}
                Err(tungstenite::Error::Io(e))
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        || e.kind() == std::io::ErrorKind::TimedOut =>
                {
                    if stop_in_thread.load(std::sync::atomic::Ordering::Relaxed) {
                        return;
                    }
                }
                Err(_) => return,
            }
        }
    });

    let mut recorder = Recorder::create(&dir).expect("recorder creates");
    let started = now_epoch_s();
    let deadline = started + secs as i64;
    let mut last_poll = 0i64;
    let mut portal_frames = 0u64;
    let mut rpc_polls = 0u64;
    let mut gaps: Vec<(i64, i64)> = Vec::new();
    let mut last_frame_at = started;

    while now_epoch_s() < deadline {
        // Drain portal frames.
        loop {
            match rx.try_recv() {
                Ok(text) => {
                    let now = now_epoch_s();
                    if now - last_frame_at > 120 && last_frame_at != started {
                        gaps.push((last_frame_at, now));
                    }
                    last_frame_at = now;
                    portal_frames += 1;
                    let payload: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
                    let line = recorder
                        .record_frame(now, "pumpportal", &payload)
                        .expect("record frame");
                    let mint = payload
                        .get("mint")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let ts_claimed = payload
                        .get("timestamp")
                        .and_then(Value::as_i64)
                        .map(format_ts_utc)
                        .unwrap_or_else(|| format_ts_utc(now));
                    let event = MarketEvent::new(
                        "portal_ws",
                        "pumpportal",
                        &ts_claimed,
                        &format_ts_utc(now),
                        mint,
                        "portal_frame",
                        text.as_bytes(),
                        format!("feed.jsonl:{line}"),
                    );
                    recorder.record_event(&event).expect("record event");
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => break,
            }
        }
        // RPC slot poll every 5 s.
        let now = now_epoch_s();
        if now - last_poll >= 5 {
            last_poll = now;
            match rpc.current_slot() {
                Ok(slot) => {
                    rpc_polls += 1;
                    let payload = serde_json::json!({"method": "getAccountInfo", "slot": slot});
                    let line = recorder
                        .record_frame(now, "solana_rpc", &payload)
                        .expect("record frame");
                    let event = MarketEvent::new(
                        "solana_rpc",
                        "solana_rpc",
                        &format_ts_utc(now),
                        &format_ts_utc(now),
                        None,
                        "rpc_slot",
                        payload.to_string().as_bytes(),
                        format!("feed.jsonl:{line}"),
                    );
                    recorder.record_event(&event).expect("record event");
                }
                Err(e) => eprintln!("rpc poll failed: {e}"),
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }

    for (gap_start, gap_end) in &gaps {
        let _ = recorder.record_gap(
            &format_ts_utc(*gap_start),
            &format_ts_utc(*gap_end),
            "pumpportal",
        );
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    drop(rx);
    let _ = portal_thread.join();

    let mut sources = BTreeMap::new();
    sources.insert("portal_ws".to_string(), portal_endpoint.to_string());
    sources.insert(
        "solana_rpc".to_string(),
        pd_feed::adapters::SOLANA_RPC_ENDPOINT.to_string(),
    );
    let events = recorder.event_lines();
    let frames = recorder.feed_lines();
    let manifest = recorder
        .seal(
            &sources,
            "pd-feed-record paper recording session (portal_ws + solana_rpc, public feeds)",
        )
        .expect("seal dataset");
    println!(
        "sealed dataset {} at {}: {} events, {} feed frames, {} portal frames, {} rpc polls, window {}..{}",
        manifest.dataset,
        dir.display(),
        events,
        frames,
        portal_frames,
        rpc_polls,
        manifest.recorded_from_utc,
        manifest.recorded_to_utc
    );
}
