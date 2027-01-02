//! Breakers as pure state machines: port of `risk/breakers.py` domain
//! breakers with the exact REVIEW constants. Time is an input (epoch
//! seconds); all money comparisons are integer cross-multiplications.

use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakerState {
    Closed,
    Open,
    HalfOpen,
}

/// Qualifying ExecErrors reject reasons (exact set from the old code).
pub const EXEC_ERROR_REASONS: [&str; 4] = [
    "tx_dropped",
    "slippage_exceeded",
    "quote_unavailable",
    "rpc_error",
];

/// Shared open/half-open lifecycle: after `cooldown_s` an open breaker
/// goes half-open and admits exactly one probe.
#[derive(Debug, Clone)]
struct Lifecycle {
    opened_at: Option<i64>,
    half_open: bool,
    probe_inflight: bool,
    cooldown_s: i64,
}

impl Lifecycle {
    fn new(cooldown_s: i64) -> Self {
        Self {
            opened_at: None,
            half_open: false,
            probe_inflight: false,
            cooldown_s,
        }
    }

    fn state(&mut self, now: i64) -> BreakerState {
        if let Some(opened) = self.opened_at {
            if now - opened >= self.cooldown_s {
                self.opened_at = None;
                self.half_open = true;
                return BreakerState::HalfOpen;
            }
            return BreakerState::Open;
        }
        if self.half_open {
            BreakerState::HalfOpen
        } else {
            BreakerState::Closed
        }
    }

    fn is_open(&mut self, now: i64) -> bool {
        self.state(now) == BreakerState::Open
    }

    fn trip(&mut self, at: i64) {
        self.opened_at = Some(at);
        self.half_open = false;
        self.probe_inflight = false;
    }

    fn close(&mut self) {
        self.opened_at = None;
        self.half_open = false;
        self.probe_inflight = false;
    }

    fn admit_probe(&mut self, now: i64) -> bool {
        if self.state(now) != BreakerState::HalfOpen || self.probe_inflight {
            return false;
        }
        self.probe_inflight = true;
        true
    }

    fn resolve_probe(&mut self, now: i64, ok: bool) -> bool {
        if !self.probe_inflight {
            return false;
        }
        self.probe_inflight = false;
        if ok {
            self.close();
        } else {
            self.trip(now);
        }
        true
    }
}

/// DataStale: 120 s silence or 3 consecutive misses; 60 s cooldown;
/// reset = 3 fresh ticks within 30 s.
#[derive(Debug, Clone)]
pub struct DataStaleBreaker {
    life: Lifecycle,
    pub last_tick: Option<i64>,
    pub consecutive_misses: u32,
    fresh_ticks: Vec<i64>,
    prev_tick: Option<i64>,
}

impl Default for DataStaleBreaker {
    fn default() -> Self {
        Self::new()
    }
}

impl DataStaleBreaker {
    pub const SILENCE_S: i64 = 120;
    pub const MAX_MISSES: u32 = 3;
    pub const COOLDOWN_S: i64 = 60;
    pub const RESET_OK: usize = 3;
    pub const FRESH_WINDOW_S: i64 = 30;

    pub fn new() -> Self {
        Self {
            life: Lifecycle::new(Self::COOLDOWN_S),
            last_tick: None,
            consecutive_misses: 0,
            fresh_ticks: Vec::new(),
            prev_tick: None,
        }
    }

    pub fn state(&mut self, now: i64) -> BreakerState {
        self.life.state(now)
    }

    pub fn is_open(&mut self, now: i64) -> bool {
        self.life.is_open(now)
    }

    /// A fresh price arrived. While half-open, ticks count toward the
    /// 3-in-30 s reset; a gap over the fresh window restarts the streak.
    pub fn note_tick(&mut self, ts: i64) {
        if let Some(prev) = self.prev_tick {
            if ts - prev > Self::FRESH_WINDOW_S {
                self.fresh_ticks.clear();
            }
        }
        self.prev_tick = Some(ts);
        self.last_tick = Some(ts);
        self.consecutive_misses = 0;
        if self.life.half_open {
            self.fresh_ticks.push(ts);
            let n = self.fresh_ticks.len();
            if n >= Self::RESET_OK {
                let window = self.fresh_ticks[n - 1] - self.fresh_ticks[n - Self::RESET_OK];
                if window <= Self::FRESH_WINDOW_S {
                    self.fresh_ticks.clear();
                    self.life.close();
                }
            }
        }
    }

    /// A price read failed; 3 consecutive misses trip (anchored at `now`).
    pub fn note_miss(&mut self, now: i64) {
        self.consecutive_misses += 1;
        if self.consecutive_misses >= Self::MAX_MISSES && !self.life.is_open(now) {
            self.life.trip(now);
        }
    }

    /// Judge silence lazily at `now`. `subscribed` is false for an idle
    /// desk (no subscribed mint), which is never stale.
    pub fn evaluate(&mut self, now: i64, subscribed: bool) -> BreakerState {
        let state = self.life.state(now);
        if state != BreakerState::Closed || !subscribed {
            return state;
        }
        if let Some(last) = self.last_tick {
            if now - last >= Self::SILENCE_S {
                self.life.trip(now);
                return BreakerState::Open;
            }
        }
        BreakerState::Closed
    }

    pub fn admit_probe(&mut self, now: i64) -> bool {
        self.life.admit_probe(now)
    }

    pub fn resolve_probe(&mut self, now: i64, ok: bool) -> bool {
        self.life.resolve_probe(now, ok)
    }
}

/// LossVelocity: 2% equity drop over a rolling 15 min window; 30 min
/// cooldown; reset when the 5-min window loss drops below 0.5%.
#[derive(Debug, Clone)]
pub struct LossVelocityBreaker {
    life: Lifecycle,
    points: VecDeque<(i64, i64)>,
}

impl Default for LossVelocityBreaker {
    fn default() -> Self {
        Self::new()
    }
}

impl LossVelocityBreaker {
    pub const WINDOW_S: i64 = 900;
    pub const COOLDOWN_S: i64 = 1800;
    pub const RESET_WINDOW_S: i64 = 300;
    // 2% and 0.5% as basis points for integer cross-multiplication.
    pub const LOSS_BPS: i64 = 200;
    pub const RESET_BPS: i64 = 50;

    pub fn new() -> Self {
        Self {
            life: Lifecycle::new(Self::COOLDOWN_S),
            points: VecDeque::new(),
        }
    }

    pub fn state(&mut self, now: i64) -> BreakerState {
        self.life.state(now)
    }

    pub fn is_open(&mut self, now: i64) -> bool {
        self.life.is_open(now)
    }

    pub fn note_equity(&mut self, ts: i64, equity_lamports: i64) {
        self.points.push_back((ts, equity_lamports));
        let horizon = Self::WINDOW_S.max(Self::RESET_WINDOW_S);
        while self.points.len() > 1 {
            if self.points[0].0 < ts - horizon {
                self.points.pop_front();
            } else {
                break;
            }
        }
    }

    /// True when the window loss is at least `bps` basis points of the
    /// oldest in-window equity: (old - new) * 10_000 >= old * bps.
    fn window_loss_at_least(&self, now: i64, window_s: i64, bps: i64) -> Option<bool> {
        let in_window: Vec<i64> = self
            .points
            .iter()
            .filter(|(ts, _)| *ts >= now - window_s)
            .map(|(_, eq)| *eq)
            .collect();
        if in_window.len() < 2 {
            return None;
        }
        let old = in_window[0];
        let new = in_window[in_window.len() - 1];
        if old <= 0 {
            return None;
        }
        Some((old as i128 - new as i128) * 10_000 >= old as i128 * bps as i128)
    }

    /// True when the window loss is strictly below `bps`.
    fn window_loss_below(&self, now: i64, window_s: i64, bps: i64) -> Option<bool> {
        self.window_loss_at_least(now, window_s, bps).map(|b| !b)
    }

    pub fn evaluate(&mut self, now: i64) -> BreakerState {
        let state = self.life.state(now);
        if state != BreakerState::Closed {
            if self.window_loss_below(now, Self::RESET_WINDOW_S, Self::RESET_BPS) == Some(true) {
                self.life.close();
                return BreakerState::Closed;
            }
            return state;
        }
        if self.window_loss_at_least(now, Self::WINDOW_S, Self::LOSS_BPS) == Some(true) {
            self.life.trip(now);
            return BreakerState::Open;
        }
        BreakerState::Closed
    }

    pub fn admit_probe(&mut self, now: i64) -> bool {
        self.life.admit_probe(now)
    }

    pub fn resolve_probe(&mut self, now: i64, ok: bool) -> bool {
        self.life.resolve_probe(now, ok)
    }
}

/// ExecErrors: 3 qualifying rejects within 10 min; 15 min cooldown;
/// reset by one filled probe order.
#[derive(Debug, Clone)]
pub struct ExecErrorsBreaker {
    life: Lifecycle,
    rejects: VecDeque<i64>,
}

impl Default for ExecErrorsBreaker {
    fn default() -> Self {
        Self::new()
    }
}

impl ExecErrorsBreaker {
    pub const MAX_REJECTS: usize = 3;
    pub const WINDOW_S: i64 = 600;
    pub const COOLDOWN_S: i64 = 900;

    pub fn new() -> Self {
        Self {
            life: Lifecycle::new(Self::COOLDOWN_S),
            rejects: VecDeque::new(),
        }
    }

    pub fn state(&mut self, now: i64) -> BreakerState {
        self.life.state(now)
    }

    pub fn is_open(&mut self, now: i64) -> bool {
        self.life.is_open(now)
    }

    pub fn in_window_rejects(&self) -> usize {
        self.rejects.len()
    }

    /// Count a rejection; only the qualifying reasons count. Trips at 3
    /// in-window rejects.
    pub fn note_reject(&mut self, ts: i64, reason: &str) {
        if !EXEC_ERROR_REASONS.contains(&reason) {
            return;
        }
        self.rejects.push_back(ts);
        while let Some(front) = self.rejects.front() {
            if *front < ts - Self::WINDOW_S {
                self.rejects.pop_front();
            } else {
                break;
            }
        }
        if self.rejects.len() >= Self::MAX_REJECTS && !self.life.is_open(ts) {
            self.life.trip(ts);
        }
    }

    /// One filled probe order resolves the breaker (old reset path).
    pub fn note_probe_fill(&mut self) {
        self.life.close();
        self.rejects.clear();
    }

    pub fn admit_probe(&mut self, now: i64) -> bool {
        self.life.admit_probe(now)
    }

    pub fn resolve_probe(&mut self, now: i64, ok: bool) -> bool {
        let resolved = self.life.resolve_probe(now, ok);
        if resolved && ok {
            self.rejects.clear();
        }
        resolved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_stale_misses_and_silence() {
        let mut b = DataStaleBreaker::new();
        b.note_tick(0);
        b.note_miss(10);
        b.note_miss(20);
        assert_eq!(b.state(20), BreakerState::Closed);
        b.note_miss(30);
        assert_eq!(b.state(30), BreakerState::Open);
        // Cooldown 60 s -> half-open at t=90.
        assert_eq!(b.state(90), BreakerState::HalfOpen);
        // 3 fresh ticks within 30 s close it.
        b.note_tick(91);
        b.note_tick(95);
        b.note_tick(100);
        assert_eq!(b.state(100), BreakerState::Closed);

        let mut s = DataStaleBreaker::new();
        s.note_tick(0);
        assert_eq!(s.evaluate(119, true), BreakerState::Closed);
        assert_eq!(s.evaluate(120, true), BreakerState::Open);
        // An idle desk is never stale.
        let mut idle = DataStaleBreaker::new();
        assert_eq!(idle.evaluate(10_000, false), BreakerState::Closed);
    }

    #[test]
    fn loss_velocity_trip_and_reset() {
        let mut b = LossVelocityBreaker::new();
        b.note_equity(0, 10_000_000_000);
        b.note_equity(60, 9_900_000_000); // 1% down: no trip
        assert_eq!(b.evaluate(60), BreakerState::Closed);
        b.note_equity(120, 9_790_000_000); // 2.1% down over the window: trip
        assert_eq!(b.evaluate(120), BreakerState::Open);
        // Still open during cooldown; reset needs a calm 5-min window.
        b.note_equity(400, 9_780_000_000);
        assert_eq!(b.evaluate(400), BreakerState::Closed);
    }

    #[test]
    fn exec_errors_qualifying_only() {
        let mut b = ExecErrorsBreaker::new();
        b.note_reject(0, "data_stale");
        b.note_reject(10, "tx_dropped");
        b.note_reject(20, "slippage_exceeded");
        assert_eq!(b.state(20), BreakerState::Closed);
        b.note_reject(30, "rpc_error");
        assert_eq!(b.state(30), BreakerState::Open);
        // Window slides: rejects older than 10 min stop counting.
        let mut c = ExecErrorsBreaker::new();
        c.note_reject(0, "tx_dropped");
        c.note_reject(601, "tx_dropped");
        c.note_reject(602, "tx_dropped");
        assert_eq!(c.state(602), BreakerState::Closed);
    }
}
