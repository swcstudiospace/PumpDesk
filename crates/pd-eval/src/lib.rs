//! pd-eval: the judge for the PumpDesk self-learning loop (PRD
//! section 5, Wave 4 U4.3).
//!
//! The fleet application orchestrates the candidate lifecycle; this
//! crate decides promotion. The rule is the owner's recorded
//! discipline, versioned as `promotion-rule/1`:
//!
//! * a candidate promotes on a win on TWO independent recorded
//!   datasets;
//! * promotion datasets must be disjoint from the candidate's
//!   generation datasets — the evaluator refuses any overlap;
//! * a win means beating the incumbent scorecard on net PnL on a
//!   dataset AND satisfying the inherited floors on that dataset
//!   (profit factor >= 1.2, drawdown <= 0.15, >= 50 closed trades,
//!   from the PRD section 6 register);
//! * hostile evaluation: the degraded-input run (dropped events and
//!   stale-mark intervals) must also satisfy the floors and beat the
//!   incumbent's degraded net PnL, and the worst-window drawdown
//!   must stay within the drawdown floor. A candidate that wins on
//!   clean data and fails the degraded run does not promote.
//!
//! Authority bound: this crate reads strategy definitions through
//! the pd-engine validation surface. A definition carrying a
//! section 6 safety parameter is refused before evaluation; the
//! evaluator has no write path to safety parameters, position
//! limits, halt/breaker configuration, or its own rule.

use rust_decimal::Decimal;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::str::FromStr;

pub const RULE_VERSION: &str = "promotion-rule/1";
pub const MIN_PROMOTION_DATASETS: usize = 2;
pub const MIN_PROFIT_FACTOR: &str = "1.2";
pub const MAX_DRAWDOWN: &str = "0.15";
pub const MIN_CLOSED_TRADES: u64 = 50;

/// One scorecard for one dataset. `worst_window_drawdown` is the
/// hostile-evaluation window figure; the degraded run's scorecard is
/// carried separately in `DatasetEvaluation`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Scorecard {
    pub net_pnl_lamports: i64,
    pub profit_factor: Decimal,
    pub max_drawdown: Decimal,
    pub worst_window_drawdown: Decimal,
    pub closed_trades: u64,
}

/// A candidate's (or incumbent's) result on one recorded dataset:
/// the clean run and the degraded-input run.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DatasetEvaluation {
    pub dataset_id: String,
    pub clean: Scorecard,
    pub degraded: Scorecard,
}

/// A loop candidate. `generation_dataset_ids` are recorded at
/// generation time and are the disjointness baseline for promotion.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub candidate_id: String,
    pub strategy_id: String,
    pub params: serde_json::Value,
    pub generation_dataset_ids: Vec<String>,
}

/// Why a promotion was refused. Each variant is a recorded reason on
/// the lifecycle transition the orchestrator writes to the ledger.
#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    /// Fewer than MIN_PROMOTION_DATASETS promotion datasets.
    InsufficientDatasets { provided: usize },
    /// A promotion dataset overlaps the generation set.
    OverlappingDataset { dataset_id: String },
    /// The incumbent has no scorecard for a promotion dataset.
    IncumbentMissing { dataset_id: String },
    /// A floor failed on a dataset's clean run.
    FloorsNotMet { dataset_id: String, detail: String },
    /// The degraded-input run failed its floors or its PnL bar.
    DegradedRunFails { dataset_id: String, detail: String },
    /// Clean net PnL did not beat the incumbent on a dataset.
    DoesNotBeatIncumbent { dataset_id: String },
    /// The candidate definition failed pd-engine validation.
    InvalidDefinition { reason: String },
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::InsufficientDatasets { provided } => {
                write!(
                    f,
                    "insufficient datasets: {provided} provided, {MIN_PROMOTION_DATASETS} required"
                )
            }
            Refusal::OverlappingDataset { dataset_id } => {
                write!(
                    f,
                    "promotion dataset {dataset_id} overlaps the generation set"
                )
            }
            Refusal::IncumbentMissing { dataset_id } => {
                write!(f, "incumbent has no scorecard for dataset {dataset_id}")
            }
            Refusal::FloorsNotMet { dataset_id, detail } => {
                write!(f, "floors not met on {dataset_id}: {detail}")
            }
            Refusal::DegradedRunFails { dataset_id, detail } => {
                write!(f, "degraded run fails on {dataset_id}: {detail}")
            }
            Refusal::DoesNotBeatIncumbent { dataset_id } => {
                write!(f, "clean net PnL does not beat incumbent on {dataset_id}")
            }
            Refusal::InvalidDefinition { reason } => {
                write!(f, "definition refused before evaluation: {reason}")
            }
        }
    }
}

impl std::error::Error for Refusal {}

/// Evidence recorded on a promotion transition.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PromotionEvidence {
    pub candidate_id: String,
    pub dataset_ids: Vec<String>,
    pub scorecard_hash: String,
    pub rule_version: String,
}

fn floors() -> (Decimal, Decimal) {
    (
        Decimal::from_str(MIN_PROFIT_FACTOR).expect("floor literal parses"),
        Decimal::from_str(MAX_DRAWDOWN).expect("floor literal parses"),
    )
}

fn check_floors(card: &Scorecard) -> Result<(), String> {
    let (min_pf, max_dd) = floors();
    if card.profit_factor < min_pf {
        return Err(format!(
            "profit factor {} below {min_pf}",
            card.profit_factor
        ));
    }
    if card.max_drawdown > max_dd {
        return Err(format!("drawdown {} above {max_dd}", card.max_drawdown));
    }
    if card.worst_window_drawdown > max_dd {
        return Err(format!(
            "worst-window drawdown {} above {max_dd}",
            card.worst_window_drawdown
        ));
    }
    if card.closed_trades < MIN_CLOSED_TRADES {
        return Err(format!(
            "closed trades {} below {MIN_CLOSED_TRADES}",
            card.closed_trades
        ));
    }
    Ok(())
}

/// Judge a candidate for promotion.
///
/// `promotion` holds the candidate's evaluations on the proposed
/// promotion datasets; `incumbent` holds the incumbent's evaluations,
/// keyed by dataset id. Returns the recorded evidence on success.
pub fn judge(
    candidate: &Candidate,
    promotion: &[DatasetEvaluation],
    incumbent: &[DatasetEvaluation],
) -> Result<PromotionEvidence, Refusal> {
    // Authority bound first: a definition reaching for the safety
    // register is refused before any evaluation is considered.
    if let Err(reason) =
        pd_engine::definitions::validate_definition_value(&candidate.strategy_id, &candidate.params)
    {
        return Err(Refusal::InvalidDefinition { reason });
    }

    if promotion.len() < MIN_PROMOTION_DATASETS {
        return Err(Refusal::InsufficientDatasets {
            provided: promotion.len(),
        });
    }

    let generation: BTreeSet<&str> = candidate
        .generation_dataset_ids
        .iter()
        .map(String::as_str)
        .collect();

    for eval in promotion {
        if generation.contains(eval.dataset_id.as_str()) {
            return Err(Refusal::OverlappingDataset {
                dataset_id: eval.dataset_id.clone(),
            });
        }
    }

    for eval in promotion {
        let incumbent_eval = incumbent
            .iter()
            .find(|e| e.dataset_id == eval.dataset_id)
            .ok_or_else(|| Refusal::IncumbentMissing {
                dataset_id: eval.dataset_id.clone(),
            })?;

        check_floors(&eval.clean).map_err(|detail| Refusal::FloorsNotMet {
            dataset_id: eval.dataset_id.clone(),
            detail,
        })?;

        if eval.clean.net_pnl_lamports <= incumbent_eval.clean.net_pnl_lamports {
            return Err(Refusal::DoesNotBeatIncumbent {
                dataset_id: eval.dataset_id.clone(),
            });
        }

        // Hostile evaluation: the degraded-input run must clear the
        // same floors and beat the incumbent's degraded net PnL.
        check_floors(&eval.degraded).map_err(|detail| Refusal::DegradedRunFails {
            dataset_id: eval.dataset_id.clone(),
            detail,
        })?;

        if eval.degraded.net_pnl_lamports <= incumbent_eval.degraded.net_pnl_lamports {
            return Err(Refusal::DegradedRunFails {
                dataset_id: eval.dataset_id.clone(),
                detail: format!(
                    "degraded net PnL {} does not beat incumbent {}",
                    eval.degraded.net_pnl_lamports, incumbent_eval.degraded.net_pnl_lamports
                ),
            });
        }
    }

    let canonical = serde_json::to_string(promotion).expect("scorecards serialize");
    let mut hasher = Sha256::new();
    hasher.update(canonical.as_bytes());
    let scorecard_hash = format!("{:x}", hasher.finalize());

    Ok(PromotionEvidence {
        candidate_id: candidate.candidate_id.clone(),
        dataset_ids: promotion.iter().map(|e| e.dataset_id.clone()).collect(),
        scorecard_hash,
        rule_version: RULE_VERSION.to_string(),
    })
}
