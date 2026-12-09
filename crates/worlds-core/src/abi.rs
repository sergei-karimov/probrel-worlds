//! Worlds ABI result checks (specification § 11.2–11.3).
//!
//! The adapter decodes a Probrel `SimulationResult` into [`RawSimulationResult`]
//! and passes it through [`validate_result`], which enforces the ABI rules and
//! puts events into canonical order. Nothing is ever replaced by a default.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::{ErrorCode, WorldsError};

/// The model result exactly as decoded from Probrel values.
#[derive(Clone, Debug, PartialEq)]
pub struct RawSimulationResult {
    pub metrics: Vec<(String, f64)>,
    pub events: Vec<ModelEvent>,
}

/// `(tick, kind, entityId, value)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelEvent {
    pub tick: i64,
    pub kind: String,
    pub entity_id: String,
    pub value: f64,
}

/// A trajectory result that satisfies the ABI.
#[derive(Clone, Debug, PartialEq)]
pub struct TrajectoryResult {
    pub metrics: BTreeMap<String, f64>,
    /// Sorted by `(tick, kind, entityId, value)` with IEEE 754 totalOrder.
    pub events: Vec<ModelEvent>,
}

/// What the result of one trajectory is checked against.
#[derive(Clone, Debug)]
pub struct AbiContract {
    /// Metrics declared in `pack.json`.
    pub declared_metrics: Vec<String>,
    /// Metrics the experiment requires (subset of declared).
    pub required_metrics: Vec<String>,
    /// Event kinds declared in `pack.json`.
    pub declared_event_kinds: Vec<String>,
    pub horizon_ticks: u32,
    pub max_events: u32,
}

/// Canonical event order: `(tick, kind, entityId, value)`, `value` by totalOrder.
pub fn compare_events(a: &ModelEvent, b: &ModelEvent) -> Ordering {
    a.tick
        .cmp(&b.tick)
        .then_with(|| a.kind.cmp(&b.kind))
        .then_with(|| a.entity_id.cmp(&b.entity_id))
        .then_with(|| a.value.total_cmp(&b.value))
}

pub fn sort_events(events: &mut [ModelEvent]) {
    events.sort_by(compare_events);
}

fn violation(message: impl Into<String>) -> WorldsError {
    WorldsError::new(ErrorCode::W0302, message)
}

/// Enforces the ABI on one result. Errors: `W0302` for ABI violations,
/// `W0300` when the event budget is exceeded.
pub fn validate_result(
    raw: RawSimulationResult,
    contract: &AbiContract,
) -> Result<TrajectoryResult, WorldsError> {
    let mut metrics = BTreeMap::new();
    for (id, value) in raw.metrics {
        if !contract.declared_metrics.contains(&id) {
            return Err(
                violation(format!("metric `{id}` is not declared in pack.json"))
                    .with_detail("metricId", id),
            );
        }
        if !value.is_finite() {
            return Err(violation(format!("metric `{id}` is not finite: {value}"))
                .with_detail("metricId", id));
        }
        if metrics.insert(id.clone(), value).is_some() {
            return Err(
                violation(format!("metric `{id}` is returned more than once"))
                    .with_detail("metricId", id),
            );
        }
    }
    for id in &contract.required_metrics {
        if !metrics.contains_key(id) {
            return Err(violation(format!("required metric `{id}` is missing"))
                .with_detail("metricId", id.clone()));
        }
    }
    if raw.events.len() > contract.max_events as usize {
        return Err(WorldsError::new(
            ErrorCode::W0300,
            format!(
                "trajectory emitted {} events, budget is {}",
                raw.events.len(),
                contract.max_events
            ),
        )
        .with_detail("eventCount", raw.events.len())
        .with_detail("maxEventsPerTrajectory", contract.max_events));
    }
    for (i, e) in raw.events.iter().enumerate() {
        if e.tick < 0 || e.tick > i64::from(contract.horizon_ticks) {
            return Err(violation(format!(
                "event {i} has tick {} outside [0, {}]",
                e.tick, contract.horizon_ticks
            )));
        }
        if !contract.declared_event_kinds.contains(&e.kind) {
            return Err(violation(format!(
                "event kind `{}` is not declared in pack.json",
                e.kind
            )));
        }
        if !e.value.is_finite() {
            return Err(violation(format!(
                "event {i} value is not finite: {}",
                e.value
            )));
        }
    }
    let mut events = raw.events;
    sort_events(&mut events);
    Ok(TrajectoryResult { metrics, events })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contract() -> AbiContract {
        AbiContract {
            declared_metrics: vec!["loss".into(), "count".into()],
            required_metrics: vec!["loss".into()],
            declared_event_kinds: vec!["a".into(), "b".into()],
            horizon_ticks: 12,
            max_events: 3,
        }
    }

    fn ev(tick: i64, kind: &str, entity: &str, value: f64) -> ModelEvent {
        ModelEvent {
            tick,
            kind: kind.into(),
            entity_id: entity.into(),
            value,
        }
    }

    fn raw(metrics: &[(&str, f64)], events: Vec<ModelEvent>) -> RawSimulationResult {
        RawSimulationResult {
            metrics: metrics.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
            events,
        }
    }

    #[test]
    fn valid_result_is_accepted_and_events_sorted() {
        let r = validate_result(
            raw(
                &[("loss", 1.0)],
                vec![
                    ev(5, "b", "x", 1.0),
                    ev(2, "a", "x", 3.0),
                    ev(2, "a", "x", -1.0),
                ],
            ),
            &contract(),
        )
        .unwrap();
        assert_eq!(r.metrics["loss"], 1.0);
        assert_eq!(
            r.events,
            vec![
                ev(2, "a", "x", -1.0),
                ev(2, "a", "x", 3.0),
                ev(5, "b", "x", 1.0)
            ]
        );
    }

    #[test]
    fn canonical_events_include_value_in_sort_key() {
        let mut a = vec![ev(1, "a", "e", 2.0), ev(1, "a", "e", 1.0)];
        let mut b = vec![ev(1, "a", "e", 1.0), ev(1, "a", "e", 2.0)];
        sort_events(&mut a);
        sort_events(&mut b);
        assert_eq!(a, b);
        assert_eq!(a[0].value, 1.0);
    }

    #[test]
    fn negative_zero_orders_before_positive_zero() {
        assert_eq!(
            compare_events(&ev(0, "a", "", -0.0), &ev(0, "a", "", 0.0)),
            Ordering::Less
        );
    }

    #[test]
    fn duplicate_metric_is_w0302() {
        let err =
            validate_result(raw(&[("loss", 1.0), ("loss", 2.0)], vec![]), &contract()).unwrap_err();
        assert_eq!(err.code, ErrorCode::W0302);
    }

    #[test]
    fn unknown_metric_is_w0302_not_ignored() {
        let err = validate_result(raw(&[("loss", 1.0), ("mystery", 2.0)], vec![]), &contract())
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::W0302);
        assert_eq!(err.details["metricId"], "mystery");
    }

    #[test]
    fn missing_required_metric_is_w0302() {
        let err = validate_result(raw(&[("count", 1.0)], vec![]), &contract()).unwrap_err();
        assert_eq!(err.code, ErrorCode::W0302);
    }

    #[test]
    fn non_finite_metric_is_rejected_not_zeroed() {
        let err =
            validate_result(raw(&[("loss", f64::INFINITY)], vec![]), &contract()).unwrap_err();
        assert_eq!(err.code, ErrorCode::W0302);
    }

    #[test]
    fn tick_outside_horizon_is_w0302() {
        let err = validate_result(
            raw(&[("loss", 1.0)], vec![ev(13, "a", "", 0.0)]),
            &contract(),
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::W0302);
        let err = validate_result(
            raw(&[("loss", 1.0)], vec![ev(-1, "a", "", 0.0)]),
            &contract(),
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::W0302);
    }

    #[test]
    fn undeclared_event_kind_is_w0302() {
        let err = validate_result(
            raw(&[("loss", 1.0)], vec![ev(0, "zzz", "", 0.0)]),
            &contract(),
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::W0302);
    }

    #[test]
    fn event_budget_exceeded_is_w0300() {
        let events = (0..4).map(|i| ev(i, "a", "", 0.0)).collect();
        let err = validate_result(raw(&[("loss", 1.0)], events), &contract()).unwrap_err();
        assert_eq!(err.code, ErrorCode::W0300);
    }
}
