//! Property tests (PRD §2): no input yields a size above the caps, and
//! halts are monotone in loss.

use pd_core::{
    evaluate_halts, size_position, HaltInputs, HaltReason, HaltVerdict, MintFacts, Money,
    RiskBudget,
};
use proptest::prelude::*;
use rust_decimal::Decimal;

fn facts(
    score: Decimal,
    exposure: i64,
    open: u32,
    trades: u32,
    liquidity: i64,
    remaining: i64,
) -> MintFacts {
    MintFacts {
        score,
        mint_exposure: Money(exposure),
        open_positions: open,
        trades_today: trades,
        liquidity: Money(liquidity),
        remaining_daily_loss_budget: Money(remaining),
        already_open: false,
    }
}

proptest! {
    #[test]
    fn size_never_exceeds_caps(
        equity in 1_000_000_000i64..100_000_000_000,
        score_bps in 0i64..200,
        exposure in 0i64..50_000_000,
        remaining in 0i64..1_000_000_000,
    ) {
        let score = Decimal::from(score_bps) / Decimal::from(100);
        let f = facts(score, exposure, 0, 0, i64::MAX / 2, remaining);
        if let Ok(size) = size_position(Money(equity), &RiskBudget::STANDARD, &f) {
            let max_trade = equity * 2 / 100;
            let token_room = equity * 5 / 100 - exposure;
            let by_budget = remaining * 30 / 100;
            prop_assert!(size.lamports() <= max_trade);
            prop_assert!(size.lamports() <= token_room);
            prop_assert!(size.lamports() <= by_budget);
            prop_assert!(size.lamports() >= pd_core::budget::MIN_TRADE_LAMPORTS);
        }
    }

    #[test]
    fn halts_monotone_in_loss(
        day_start in 1_000_000_000i64..100_000_000_000,
        equity in 0i64..100_000_000_000,
        extra_loss in 0i64..50_000_000_000,
    ) {
        let inputs = HaltInputs {
            kill_latched: false,
            halt_active: false,
            halt_reason: String::new(),
            cleared_today: false,
            day_start_equity: Money(day_start),
            peak_equity: Money(day_start),
            mtm_age_s: Some(1),
            open_breakers: Vec::new(),
            mtm_interval_s: 60,
        };
        let verdict = evaluate_halts(&inputs, Money(equity));
        if verdict == HaltVerdict::Halt(HaltReason::DailyLoss) {
            let lower = (equity - extra_loss).max(0);
            // A strictly worse equity still trips the daily-loss halt first
            // (5% trips before the 15% drawdown when peak == day_start).
            prop_assert_eq!(
                evaluate_halts(&inputs, Money(lower)),
                HaltVerdict::Halt(HaltReason::DailyLoss)
            );
        }
    }
}
