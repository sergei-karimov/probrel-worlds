//! Adapter integration tests against the real, pinned Probrel runtime.
//! No mock: every test compiles and runs an actual `.probrel` model.

use serde_json::{Value, json};
use worlds_core::abi::AbiContract;
use worlds_core::error::ErrorCode;
use worlds_probrel_adapter::{CompiledModel, ExecutionContext, TrajectoryLimits};

const PACK_MODEL: &str = include_str!("../../../packs/m0-cyberfork/model.probrel");
const PACK_WORLD: &str = include_str!("../../../packs/m0-cyberfork/worlds/base.world.json");

const LIMITS: TrajectoryLimits = TrajectoryLimits {
    max_fuel: 10_000_000,
};

fn ctx(sample_index: u32) -> ExecutionContext {
    ExecutionContext {
        sample_index,
        horizon_ticks: 12,
    }
}

fn pack_contract() -> AbiContract {
    AbiContract {
        declared_metrics: vec!["annual_loss".into(), "incident_count".into()],
        required_metrics: vec!["annual_loss".into(), "incident_count".into()],
        declared_event_kinds: vec![
            "incident.confidentiality".into(),
            "incident.integrity".into(),
            "incident.availability".into(),
        ],
        horizon_ticks: 12,
        max_events: 5000,
    }
}

fn fixture_contract(metric: &str, kinds: &[&str]) -> AbiContract {
    AbiContract {
        declared_metrics: vec![metric.into()],
        required_metrics: vec![metric.into()],
        declared_event_kinds: kinds.iter().map(|k| k.to_string()).collect(),
        horizon_ticks: 12,
        max_events: 100,
    }
}

fn pack_input() -> Value {
    let world: Value = serde_json::from_str(PACK_WORLD).unwrap();
    world["input"].clone()
}

fn pack_model() -> CompiledModel {
    CompiledModel::compile(PACK_MODEL, "model.probrel", "simulate").expect("pack model compiles")
}

fn seed(byte: u8) -> [u8; 32] {
    [byte; 32]
}

#[test]
fn pack_model_runs_one_real_trajectory_with_consistent_metrics_and_events() {
    let model = pack_model();
    let run = model.run_trajectory(&pack_input(), ctx(0), seed(1), LIMITS, &pack_contract());
    let result = run.outcome.expect("trajectory succeeds");
    assert!(run.fuel_consumed > 0);

    // Invariants, not a pre-picked "nice" value.
    let count = result.metrics["incident_count"];
    assert_eq!(count, result.events.len() as f64);
    let event_sum: f64 = result.events.iter().map(|e| e.value).sum();
    let loss = result.metrics["annual_loss"];
    assert!(
        (loss - event_sum).abs() <= 1e-9 * loss.max(1.0),
        "{loss} vs {event_sum}"
    );
    for e in &result.events {
        assert!((0..12).contains(&e.tick));
        assert_eq!(e.entity_id, "company");
        assert!(e.value > 0.0, "a Gamma severity is positive");
    }
    let mut sorted = result.events.clone();
    worlds_core::abi::sort_events(&mut sorted);
    assert_eq!(sorted, result.events, "events come back in canonical order");
}

#[test]
fn pack_model_produces_events_across_trajectories() {
    // Over 20 trajectories the model must emit at least one event; with the
    // base input the expected count is about 6.6 incidents per year.
    let model = pack_model();
    let total: usize = (0..20)
        .map(|i| {
            model
                .run_trajectory(
                    &pack_input(),
                    ctx(i),
                    seed(i as u8),
                    LIMITS,
                    &pack_contract(),
                )
                .outcome
                .unwrap()
                .events
                .len()
        })
        .sum();
    assert!(total > 0);
}

#[test]
fn same_seed_gives_identical_result() {
    let model = pack_model();
    let a = model.run_trajectory(&pack_input(), ctx(3), seed(7), LIMITS, &pack_contract());
    let b = model.run_trajectory(&pack_input(), ctx(3), seed(7), LIMITS, &pack_contract());
    assert_eq!(a, b);
}

#[test]
fn recompiling_the_model_does_not_change_the_result() {
    let a = pack_model().run_trajectory(&pack_input(), ctx(0), seed(9), LIMITS, &pack_contract());
    let b = pack_model().run_trajectory(&pack_input(), ctx(0), seed(9), LIMITS, &pack_contract());
    assert_eq!(a.outcome.unwrap(), b.outcome.unwrap());
}

#[test]
fn different_seed_changes_a_continuous_draw() {
    let model = CompiledModel::compile(
        include_str!("fixtures/normal.probrel"),
        "normal.probrel",
        "simulate",
    )
    .unwrap();
    let contract = fixture_contract("x", &["draw"]);
    let input = json!({"mu": 0.0});
    let a = model
        .run_trajectory(&input, ctx(0), seed(1), LIMITS, &contract)
        .outcome
        .unwrap();
    let b = model
        .run_trajectory(&input, ctx(0), seed(2), LIMITS, &contract)
        .outcome
        .unwrap();
    assert_ne!(a.metrics["x"], b.metrics["x"]);
    assert_eq!(a.events[0].value, a.metrics["x"]);
}

#[test]
fn parameter_value_reaches_the_model() {
    // Same seed, shifted mean: Normal(mu, 1) moves by exactly the shift.
    let model = CompiledModel::compile(
        include_str!("fixtures/normal.probrel"),
        "normal.probrel",
        "simulate",
    )
    .unwrap();
    let contract = fixture_contract("x", &["draw"]);
    let a = model
        .run_trajectory(&json!({"mu": 0.0}), ctx(0), seed(4), LIMITS, &contract)
        .outcome
        .unwrap();
    let b = model
        .run_trajectory(&json!({"mu": 10.0}), ctx(0), seed(4), LIMITS, &contract)
        .outcome
        .unwrap();
    assert!((b.metrics["x"] - a.metrics["x"] - 10.0).abs() < 1e-9);
}

#[test]
fn model_runtime_error_is_structured_and_has_no_metrics() {
    let model = CompiledModel::compile(
        include_str!("fixtures/failing.probrel"),
        "failing.probrel",
        "simulate",
    )
    .unwrap();
    let contract = fixture_contract("x", &[]);
    let ok = model.run_trajectory(&json!({"shape": 2.0}), ctx(0), seed(1), LIMITS, &contract);
    assert!(
        ok.outcome.is_ok(),
        "the context record may list fields in any order"
    );

    let run = model.run_trajectory(&json!({"shape": -1.0}), ctx(0), seed(1), LIMITS, &contract);
    let err = run.outcome.expect_err("negative Gamma shape must fail");
    assert_eq!(err.code, ErrorCode::W0301);
    assert_eq!(err.stage, "execute");
    assert_eq!(err.probrel_code.as_deref(), Some("P0506"));
    let span = err.source_span.expect("source span");
    assert_eq!(span.line, 8, "points at the sample line");
}

#[test]
fn fuel_exhaustion_is_a_budget_error() {
    let model = CompiledModel::compile(
        include_str!("fixtures/endless.probrel"),
        "endless.probrel",
        "simulate",
    )
    .unwrap();
    let run = model.run_trajectory(
        &json!({"n": 0}),
        ctx(0),
        seed(1),
        TrajectoryLimits { max_fuel: 50_000 },
        &fixture_contract("x", &[]),
    );
    let err = run.outcome.unwrap_err();
    assert_eq!(err.code, ErrorCode::W0300);
    assert_eq!(err.probrel_code.as_deref(), Some("P0504"));
    assert_eq!(run.fuel_consumed, 50_000);
}

#[test]
fn conditioning_is_rejected_as_abi_violation() {
    let model = CompiledModel::compile(
        include_str!("fixtures/observe.probrel"),
        "observe.probrel",
        "simulate",
    )
    .unwrap();
    let err = model
        .run_trajectory(
            &json!({"y": 1.0}),
            ctx(0),
            seed(1),
            LIMITS,
            &fixture_contract("x", &[]),
        )
        .outcome
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::W0302);
}

#[test]
fn nested_infer_runs_through_probrel_inference() {
    let model = CompiledModel::compile(
        include_str!("fixtures/nested_infer.probrel"),
        "nested_infer.probrel",
        "simulate",
    )
    .unwrap();
    let r = model
        .run_trajectory(
            &json!({"p": 0.25}),
            ctx(0),
            seed(1),
            LIMITS,
            &fixture_contract("p_true", &[]),
        )
        .outcome
        .unwrap();
    assert!(
        (r.metrics["p_true"] - 0.25).abs() < 1e-12,
        "Enumerate is exact"
    );
}

#[test]
fn input_that_does_not_fit_the_record_is_rejected() {
    let model = pack_model();
    let mut input = pack_input();
    input["company"]
        .as_object_mut()
        .unwrap()
        .remove("employees");
    let err = model
        .run_trajectory(&input, ctx(0), seed(1), LIMITS, &pack_contract())
        .outcome
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::W0302);
    assert_eq!(err.stage, "input");
    assert_eq!(err.details["path"], "/company/employees");

    let mut extra = pack_input();
    extra["company"]["ceo"] = json!("x");
    assert!(
        model.check_input(&extra).is_err(),
        "unknown fields are not ignored"
    );

    let mut wrong = pack_input();
    wrong["company"]["employees"] = json!(180.5);
    assert!(
        model.check_input(&wrong).is_err(),
        "Int fields reject fractions"
    );
}

#[test]
fn undeclared_metric_from_the_model_is_rejected() {
    let model = pack_model();
    let mut contract = pack_contract();
    contract.declared_metrics.retain(|m| m != "incident_count");
    contract.required_metrics.retain(|m| m != "incident_count");
    let err = model
        .run_trajectory(&pack_input(), ctx(0), seed(1), LIMITS, &contract)
        .outcome
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::W0302);
    assert_eq!(err.stage, "abi");
}

#[test]
fn compile_errors_carry_probrel_diagnostics() {
    let err =
        CompiledModel::compile("model simulate( -> ", "broken.probrel", "simulate").unwrap_err();
    assert_eq!(err.code, ErrorCode::W0302);
    assert!(!err.diagnostics.is_empty());
    assert!(err.diagnostics[0].code.starts_with('P'));
}

#[test]
fn wrong_entrypoint_signature_is_rejected() {
    let err = CompiledModel::compile(
        include_str!("fixtures/wrong_signature.probrel"),
        "w.probrel",
        "simulate",
    )
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::W0302);
    let err = CompiledModel::compile(PACK_MODEL, "model.probrel", "severity_rate").unwrap_err();
    assert!(err.message.contains("must be a `model`"), "{}", err.message);
    let err = CompiledModel::compile(PACK_MODEL, "model.probrel", "nope").unwrap_err();
    assert!(err.message.contains("not defined"));
}
