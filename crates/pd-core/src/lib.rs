//! pd-core: risk + hedging math — the ONLY place safety math lives.
//!
//! Pure, deterministic, no I/O, no clock reads (time is an input).
//! Interface frozen as `pd-core-iface/1` (see INTERFACE.md).
//! Paper only: no live-order, wallet or signing code path exists here.

pub mod breakers;
pub mod budget;
pub mod halts;
pub mod hedge;
pub mod marks;
pub mod money;
pub mod sizing;
pub mod slice;

pub use breakers::{BreakerState, DataStaleBreaker, ExecErrorsBreaker, LossVelocityBreaker};
pub use budget::RiskBudget;
pub use halts::{evaluate_halts, HaltInputs, HaltReason, HaltVerdict};
pub use hedge::{hedge_for, HedgePlan, HedgeState, Position};
pub use marks::{attempt_close, Mark, MarkSet, StaleExit};
pub use money::{Money, MoneyError};
pub use sizing::{size_position, MintFacts, Reject};
pub use slice::{strategy_may_trade, Side};
