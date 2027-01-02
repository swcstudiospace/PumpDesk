//! The safety register (PRD §6), inherited verbatim and compiled in.
//!
//! These constants are the owner's decision only; they are outside any
//! self-learning loop's writable set. There is deliberately NO mode
//! parameter and NO paper-mode exemption field anywhere in this schema:
//! the PR #192/#196 exemption mechanism does not exist in the rewrite
//! (asserted by the absence test in tests/absence.rs).

use rust_decimal::Decimal;
use rust_decimal_macros::dec;

/// Per-trade sizing: 2% of equity (`max_trade_fraction = 0.02`).
pub const MAX_TRADE_FRACTION: Decimal = dec!(0.02);
/// Per-token cap: 5% of equity (`max_token_fraction = 0.05`).
pub const MAX_TOKEN_FRACTION: Decimal = dec!(0.05);
/// Daily-loss halt: 5% of day-start equity (hard cap INV-C-06).
pub const DAILY_LOSS_HALT_FRACTION: Decimal = dec!(0.05);
/// Drawdown halt: 15% of peak equity (INV-R-06).
pub const DRAWDOWN_HALT_FRACTION: Decimal = dec!(0.15);
/// Stop loss: 30% (`stop_loss_pct = 30.0`).
pub const STOP_LOSS_PCT: Decimal = dec!(30.0);
/// Stop-loss fraction form (0.30) for price math.
pub const STOP_LOSS_FRACTION: Decimal = dec!(0.30);
/// Max open positions.
pub const MAX_OPEN_POSITIONS: u32 = 3;
/// Max trades per day.
pub const MAX_TRADES_PER_DAY: u32 = 20;
/// Liquidity floor: position size × 10 must be ≤ visible liquidity.
pub const LIQUIDITY_FLOOR_MULTIPLE: i64 = 10;
/// Mark freshness for halt checks: 60 s (`mtm_interval_s`).
pub const MTM_INTERVAL_S: i64 = 60;
/// Below this size a trade makes no sense (vendor MIN_TRADE_SOL = 0.01).
pub const MIN_TRADE_LAMPORTS: i64 = 10_000_000;
/// Share of the remaining daily-loss budget risked on one trade (vendor).
pub const MAX_SHARE_OF_REMAINING_BUDGET_PCT: i64 = 30;

/// The risk budget: exactly the §6 fields, nothing else.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RiskBudget {
    pub max_trade_fraction: Decimal,
    pub max_token_fraction: Decimal,
    pub daily_loss_halt_fraction: Decimal,
    pub drawdown_halt_fraction: Decimal,
    pub stop_loss_pct: Decimal,
    pub max_open_positions: u32,
    pub max_trades_per_day: u32,
    pub liquidity_floor_multiple: i64,
    pub mtm_interval_s: i64,
}

impl RiskBudget {
    /// The inherited register, verbatim.
    pub const STANDARD: RiskBudget = RiskBudget {
        max_trade_fraction: MAX_TRADE_FRACTION,
        max_token_fraction: MAX_TOKEN_FRACTION,
        daily_loss_halt_fraction: DAILY_LOSS_HALT_FRACTION,
        drawdown_halt_fraction: DRAWDOWN_HALT_FRACTION,
        stop_loss_pct: STOP_LOSS_PCT,
        max_open_positions: MAX_OPEN_POSITIONS,
        max_trades_per_day: MAX_TRADES_PER_DAY,
        liquidity_floor_multiple: LIQUIDITY_FLOOR_MULTIPLE,
        mtm_interval_s: MTM_INTERVAL_S,
    };
}

impl Default for RiskBudget {
    fn default() -> Self {
        Self::STANDARD
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_is_verbatim() {
        let b = RiskBudget::STANDARD;
        assert_eq!(b.max_trade_fraction, dec!(0.02));
        assert_eq!(b.max_token_fraction, dec!(0.05));
        assert_eq!(b.daily_loss_halt_fraction, dec!(0.05));
        assert_eq!(b.drawdown_halt_fraction, dec!(0.15));
        assert_eq!(b.stop_loss_pct, dec!(30.0));
        assert_eq!(b.max_open_positions, 3);
        assert_eq!(b.max_trades_per_day, 20);
        assert_eq!(b.liquidity_floor_multiple, 10);
        assert_eq!(b.mtm_interval_s, 60);
        assert_eq!(MIN_TRADE_LAMPORTS, 10_000_000);
    }
}
