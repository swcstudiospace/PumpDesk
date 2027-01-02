//! Actuarial hedge at entry: for every opened position the engine
//! computes its hedge as data. The base case is the position's own
//! bonding-curve exit; a strategy may declare a SOL-denominated reserve
//! offset instead. An unhedged position is an explicit logged state
//! (`HedgeState::Unhedged { reason }`), never a missing code path.

use crate::budget::STOP_LOSS_FRACTION;
use crate::marks::MarkSet;
use crate::money::Money;
use rust_decimal::Decimal;

#[derive(Debug, Clone, PartialEq)]
pub struct Position {
    pub mint: String,
    pub cost_basis: Money,
    pub token_units: i64,
    pub entry_price: Decimal,
    /// True when the strategy declares a SOL reserve offset hedge.
    pub reserve_offset: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HedgeInstrument {
    /// Exit on the position's own bonding curve.
    BondingCurveExit,
    /// SOL-denominated reserve offset declared by the strategy.
    SolReserveOffset,
}

#[derive(Debug, Clone, PartialEq)]
pub enum HedgeState {
    Hedged {
        instrument: HedgeInstrument,
        /// Lamports the hedge covers (the full cost basis in the base case).
        size: Money,
        /// Price at which the stop / hedge activation fires.
        trigger_price: Decimal,
        /// Stop fraction applied (0.30 from the §6 register).
        stop_fraction: Decimal,
    },
    Unhedged {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct HedgePlan {
    pub mint: String,
    pub state: HedgeState,
}

/// Compute the hedge for `position` against `marks` at `now_epoch_s`.
/// Hedge size comes from the position's cost basis (its recorded loss
/// exposure); the trigger is the 30% stop below entry.
pub fn hedge_for(position: &Position, marks: &MarkSet, now_epoch_s: i64) -> HedgePlan {
    let unhedged = |reason: &str| HedgePlan {
        mint: position.mint.clone(),
        state: HedgeState::Unhedged {
            reason: reason.to_string(),
        },
    };
    let Some(mark) = marks.get(&position.mint) else {
        return unhedged("no_mark");
    };
    if mark.is_stale(now_epoch_s) {
        return unhedged("stale_mark");
    }
    if position.cost_basis.lamports() <= 0 || position.token_units <= 0 {
        return unhedged("empty_position");
    }
    let trigger_price = position.entry_price * (Decimal::ONE - STOP_LOSS_FRACTION);
    HedgePlan {
        mint: position.mint.clone(),
        state: HedgeState::Hedged {
            instrument: if position.reserve_offset {
                HedgeInstrument::SolReserveOffset
            } else {
                HedgeInstrument::BondingCurveExit
            },
            size: position.cost_basis,
            trigger_price,
            stop_fraction: STOP_LOSS_FRACTION,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::marks::Mark;
    use rust_decimal_macros::dec;
    use std::collections::BTreeMap;

    fn pos() -> Position {
        Position {
            mint: "M1".to_string(),
            cost_basis: Money(200_000_000),
            token_units: 1_000,
            entry_price: dec!(100),
            reserve_offset: false,
        }
    }

    fn marks(ts: i64) -> MarkSet {
        let mut m = BTreeMap::new();
        m.insert(
            "M1".to_string(),
            Mark {
                price: dec!(100),
                ts_epoch_s: ts,
                source: "curve".to_string(),
            },
        );
        MarkSet { marks: m }
    }

    #[test]
    fn base_case_is_bonding_curve_exit() {
        let plan = hedge_for(&pos(), &marks(1_000), 1_000);
        match plan.state {
            HedgeState::Hedged {
                instrument,
                size,
                trigger_price,
                stop_fraction,
            } => {
                assert_eq!(instrument, HedgeInstrument::BondingCurveExit);
                assert_eq!(size, Money(200_000_000));
                assert_eq!(trigger_price, dec!(70));
                assert_eq!(stop_fraction, dec!(0.30));
            }
            other => panic!("expected hedged, got {other:?}"),
        }
    }

    #[test]
    fn missing_mark_is_explicitly_unhedged() {
        let plan = hedge_for(&pos(), &MarkSet::default(), 1_000);
        assert_eq!(
            plan.state,
            HedgeState::Unhedged {
                reason: "no_mark".to_string()
            }
        );
    }
}
