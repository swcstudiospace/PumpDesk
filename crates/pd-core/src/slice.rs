//! Per-strategy slices: port of `risk/strategy_slice.py` /
//! `risk/strategy_kill.py` semantics. A strategy kill refuses that
//! strategy's buys and never refuses its sells.

use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Buy,
    Sell,
}

/// May `strategy_id` trade `side` while `kills` holds the active strategy
/// kills? Sells always pass; buys pass unless the strategy is killed.
pub fn strategy_may_trade(kills: &BTreeSet<String>, strategy_id: &str, side: Side) -> bool {
    match side {
        Side::Sell => true,
        Side::Buy => !kills.contains(strategy_id),
    }
}

/// Lamports a strategy may still add in one mint: its per-token slice of
/// equity (the desk-wide `max_token_fraction`) less only the cost basis
/// the strategy itself holds in the mint (a position opened by another
/// strategy's ticket is not charged to this one).
pub fn strategy_cap(
    equity_lamports: i64,
    max_token_numer: i64,
    max_token_denom: i64,
    strategy_basis_lamports: i64,
) -> i64 {
    let cap = equity_lamports as i128 * max_token_numer as i128 / max_token_denom as i128;
    (cap - strategy_basis_lamports as i128) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kill_refuses_buys_never_sells() {
        let mut kills = BTreeSet::new();
        kills.insert("legacy_screening".to_string());
        assert!(!strategy_may_trade(&kills, "legacy_screening", Side::Buy));
        assert!(strategy_may_trade(&kills, "legacy_screening", Side::Sell));
        assert!(strategy_may_trade(&kills, "mean_reversion", Side::Buy));
    }

    #[test]
    fn cap_is_slice_less_own_basis() {
        // 5% of 10 SOL = 500M; own basis 125M -> 375M room.
        assert_eq!(
            strategy_cap(10_000_000_000, 5, 100, 125_000_000),
            375_000_000
        );
    }
}
