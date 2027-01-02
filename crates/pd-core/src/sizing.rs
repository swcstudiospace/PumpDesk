//! Position sizing: port of `risk/sizing.py` plus the PRD §2 caps.
//!
//! Formula (vendor-identical): `min(max_trade × clamp(score, 0, 1),
//! remaining_daily_loss_budget × 0.30)`, in integer lamports.
//! The §2 caps are applied first, in this fixed order:
//! max_open_positions → max_trades_per_day → already_open → per-token cap
//! room → (formula) → liquidity floor (10×) → minimum trade size.

use crate::budget::{RiskBudget, MIN_TRADE_LAMPORTS};
use crate::money::{Money, MoneyError};
use rust_decimal::Decimal;

#[derive(Debug, Clone, PartialEq)]
pub struct MintFacts {
    /// Vendor score; clamped to 0..=1 exactly like the vendor.
    pub score: Decimal,
    /// Lamports this desk already holds in the mint (cost basis).
    pub mint_exposure: Money,
    pub open_positions: u32,
    pub trades_today: u32,
    /// Visible liquidity in lamports (curve reserves side).
    pub liquidity: Money,
    /// Remaining daily-loss budget in lamports.
    pub remaining_daily_loss_budget: Money,
    pub already_open: bool,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Reject {
    #[error("max_open_positions")]
    MaxOpenPositions,
    #[error("max_trades_per_day")]
    MaxTradesPerDay,
    #[error("already_open")]
    AlreadyOpen,
    #[error("max_token_fraction: no per-token room remains")]
    TokenCapExhausted,
    #[error("below_liquidity_floor")]
    BelowLiquidityFloor,
    #[error("size_too_small")]
    SizeTooSmall,
    #[error("overflow in sizing math")]
    Overflow(#[from] MoneyError),
}

/// Size a position in lamports. Never exceeds any cap; every arithmetic
/// step is checked.
pub fn size_position(
    equity: Money,
    budget: &RiskBudget,
    facts: &MintFacts,
) -> Result<Money, Reject> {
    if facts.open_positions >= budget.max_open_positions {
        return Err(Reject::MaxOpenPositions);
    }
    if facts.trades_today >= budget.max_trades_per_day {
        return Err(Reject::MaxTradesPerDay);
    }
    if facts.already_open {
        return Err(Reject::AlreadyOpen);
    }
    if equity.lamports() <= 0 {
        return Err(Reject::SizeTooSmall);
    }
    // Per-trade ceiling: equity × max_trade_fraction (2%), integer-exact.
    let max_trade = equity.fraction(2, 100)?;
    // Per-token room: equity × max_token_fraction (5%) less held exposure.
    let token_cap = equity.fraction(5, 100)?;
    let token_room = token_cap.checked_sub(facts.mint_exposure)?;
    if token_room.lamports() <= 0 {
        return Err(Reject::TokenCapExhausted);
    }
    // Vendor formula in integer math: score is a Decimal in 0..=1 after
    // clamping; by_score = floor(max_trade × clamped score).
    let clamped = facts.score.clamp(Decimal::ZERO, Decimal::ONE);
    let by_score_dec = Decimal::from(max_trade.lamports()) * clamped;
    // Non-negative, so truncation is floor — matching the vendor's lamport
    // rounding at this precision.
    let by_score: i64 = by_score_dec
        .trunc()
        .to_string()
        .parse()
        .map_err(|_| Reject::Overflow(MoneyError::Overflow))?;
    let by_budget = facts
        .remaining_daily_loss_budget
        .fraction(crate::budget::MAX_SHARE_OF_REMAINING_BUDGET_PCT, 100)?;
    let size = Money(
        by_score
            .min(by_budget.lamports())
            .min(token_room.lamports()),
    );
    // Liquidity floor: size × multiple must not exceed visible liquidity.
    let required = size
        .lamports()
        .checked_mul(budget.liquidity_floor_multiple)
        .ok_or(Reject::Overflow(MoneyError::Overflow))?;
    if required > facts.liquidity.lamports() {
        return Err(Reject::BelowLiquidityFloor);
    }
    if size.lamports() < MIN_TRADE_LAMPORTS {
        return Err(Reject::SizeTooSmall);
    }
    Ok(size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    fn facts(score: Decimal) -> MintFacts {
        MintFacts {
            score,
            mint_exposure: Money::ZERO,
            open_positions: 0,
            trades_today: 0,
            liquidity: Money(10_000_000_000),
            remaining_daily_loss_budget: Money(500_000_000),
            already_open: false,
        }
    }

    #[test]
    fn vendor_formula() {
        // equity 10 SOL: max_trade = 200_000_000; score 1 -> by_score 200M;
        // by_budget = 500M * 0.30 = 150M -> size 150M.
        let size = size_position(
            Money(10_000_000_000),
            &RiskBudget::STANDARD,
            &facts(dec!(1)),
        )
        .unwrap();
        assert_eq!(size, Money(150_000_000));
    }

    #[test]
    fn score_clamped() {
        let size = size_position(
            Money(10_000_000_000),
            &RiskBudget::STANDARD,
            &MintFacts {
                remaining_daily_loss_budget: Money(10_000_000_000),
                ..facts(dec!(2))
            },
        )
        .unwrap();
        assert_eq!(size, Money(200_000_000));
    }

    #[test]
    fn caps_reject_in_order() {
        let b = RiskBudget::STANDARD;
        let eq = Money(10_000_000_000);
        assert_eq!(
            size_position(
                eq,
                &b,
                &MintFacts {
                    open_positions: 3,
                    ..facts(dec!(1))
                }
            ),
            Err(Reject::MaxOpenPositions)
        );
        assert_eq!(
            size_position(
                eq,
                &b,
                &MintFacts {
                    trades_today: 20,
                    ..facts(dec!(1))
                }
            ),
            Err(Reject::MaxTradesPerDay)
        );
        assert_eq!(
            size_position(
                eq,
                &b,
                &MintFacts {
                    liquidity: Money(1),
                    ..facts(dec!(1))
                }
            ),
            Err(Reject::BelowLiquidityFloor)
        );
    }
}
