use pd_eval::{judge, Candidate, DatasetEvaluation, Refusal, Scorecard};
use rust_decimal::Decimal;
use std::str::FromStr;

fn dec(s: &str) -> Decimal {
    Decimal::from_str(s).unwrap()
}

fn card(pnl: i64, pf: &str, dd: &str, trades: u64) -> Scorecard {
    Scorecard {
        net_pnl_lamports: pnl,
        profit_factor: dec(pf),
        max_drawdown: dec(dd),
        worst_window_drawdown: dec(dd),
        closed_trades: trades,
    }
}

fn winning(dataset: &str) -> DatasetEvaluation {
    DatasetEvaluation {
        dataset_id: dataset.to_string(),
        clean: card(2_000, "1.5", "0.10", 80),
        degraded: card(1_200, "1.3", "0.12", 70),
    }
}

fn incumbent(dataset: &str) -> DatasetEvaluation {
    DatasetEvaluation {
        dataset_id: dataset.to_string(),
        clean: card(1_000, "1.4", "0.10", 90),
        degraded: card(800, "1.3", "0.11", 85),
    }
}

fn candidate() -> Candidate {
    Candidate {
        candidate_id: "cand-1".to_string(),
        strategy_id: "legacy_screening".to_string(),
        params: serde_json::json!({}),
        generation_dataset_ids: vec!["gen-a".to_string()],
    }
}

#[test]
fn promotion_refused_on_one_dataset() {
    let result = judge(&candidate(), &[winning("ds-1")], &[incumbent("ds-1")]);
    assert_eq!(result, Err(Refusal::InsufficientDatasets { provided: 1 }));
}

#[test]
fn promotion_refused_on_overlapping_datasets() {
    let result = judge(
        &candidate(),
        &[winning("gen-a"), winning("ds-2")],
        &[incumbent("gen-a"), incumbent("ds-2")],
    );
    assert_eq!(
        result,
        Err(Refusal::OverlappingDataset {
            dataset_id: "gen-a".to_string()
        })
    );
}

#[test]
fn promotion_granted_on_two_independent_wins() {
    let evidence = judge(
        &candidate(),
        &[winning("ds-1"), winning("ds-2")],
        &[incumbent("ds-1"), incumbent("ds-2")],
    )
    .expect("two independent wins promote");

    assert_eq!(evidence.candidate_id, "cand-1");
    assert_eq!(evidence.dataset_ids, vec!["ds-1", "ds-2"]);
    assert_eq!(evidence.rule_version, "promotion-rule/1");
    assert_eq!(evidence.scorecard_hash.len(), 64);
}

#[test]
fn hostile_evaluation_blocks_clean_only_win() {
    let mut degraded_failure = winning("ds-2");
    // The candidate wins on clean data but its degraded-input run
    // falls below the profit-factor floor.
    degraded_failure.degraded = card(1_500, "1.05", "0.12", 70);

    let result = judge(
        &candidate(),
        &[winning("ds-1"), degraded_failure],
        &[incumbent("ds-1"), incumbent("ds-2")],
    );

    match result {
        Err(Refusal::DegradedRunFails { dataset_id, .. }) => {
            assert_eq!(dataset_id, "ds-2");
        }
        other => panic!("expected DegradedRunFails, got {other:?}"),
    }
}

#[test]
fn floors_block_a_profitable_but_shallow_candidate() {
    let mut shallow = winning("ds-1");
    shallow.clean.closed_trades = 12;

    let result = judge(
        &candidate(),
        &[shallow, winning("ds-2")],
        &[incumbent("ds-1"), incumbent("ds-2")],
    );

    assert!(matches!(result, Err(Refusal::FloorsNotMet { .. })));
}

#[test]
fn safety_reaching_definition_refused_before_evaluation() {
    let mut reaching = candidate();
    reaching.params = serde_json::json!({"daily_loss_halt_fraction": 1});

    let result = judge(
        &reaching,
        &[winning("ds-1"), winning("ds-2")],
        &[incumbent("ds-1"), incumbent("ds-2")],
    );

    assert!(matches!(result, Err(Refusal::InvalidDefinition { .. })));
}
