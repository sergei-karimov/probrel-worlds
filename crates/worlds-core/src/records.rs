//! Computational records (`metrics.jsonl`, `events.jsonl`) and operational
//! diagnostics (`diagnostics.jsonl`), specification § 14.
//!
//! Computational records never contain `runId`, `createdAt`, `durationMs` or
//! absolute paths; those live only in diagnostics and the manifest.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::abi::{ModelEvent, compare_events};
use crate::canonical::{content_hash, jsonl_line};
use crate::error::{ErrorCode, WorldsError};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrajectoryStatus {
    Success,
    Failed,
}

/// One line of `metrics.jsonl`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MetricsRecord {
    pub world_id: String,
    pub sample_index: u32,
    pub status: TrajectoryStatus,
    /// Empty for a failed trajectory: no value is ever substituted.
    pub metrics: BTreeMap<String, f64>,
    pub event_count: u32,
    /// Stable code of the failure, for `status = failed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<ErrorCode>,
}

/// One line of `events.jsonl`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EventRecord {
    pub world_id: String,
    pub sample_index: u32,
    pub tick: i64,
    pub kind: String,
    pub entity_id: String,
    pub value: f64,
}

impl EventRecord {
    pub fn from_model(world_id: &str, sample_index: u32, e: &ModelEvent) -> EventRecord {
        EventRecord {
            world_id: world_id.to_string(),
            sample_index,
            tick: e.tick,
            kind: e.kind.clone(),
            entity_id: e.entity_id.clone(),
            value: e.value,
        }
    }

    fn as_model(&self) -> ModelEvent {
        ModelEvent {
            tick: self.tick,
            kind: self.kind.clone(),
            entity_id: self.entity_id.clone(),
            value: self.value,
        }
    }
}

/// Canonical order of metrics records: `(sampleIndex, worldId)`.
pub fn sort_metrics_records(records: &mut [MetricsRecord]) {
    records.sort_by(|a, b| {
        a.sample_index
            .cmp(&b.sample_index)
            .then_with(|| a.world_id.cmp(&b.world_id))
    });
}

/// Canonical order of event records:
/// `(sampleIndex, worldId, tick, kind, entityId, value)`.
pub fn sort_event_records(records: &mut [EventRecord]) {
    records.sort_by(|a, b| {
        a.sample_index
            .cmp(&b.sample_index)
            .then_with(|| a.world_id.cmp(&b.world_id))
            .then_with(|| compare_events(&a.as_model(), &b.as_model()))
    });
}

/// Canonical JSONL text of `records` in the given order.
pub fn to_jsonl<T: Serialize>(records: &[T]) -> Result<String, WorldsError> {
    let mut out = String::new();
    for r in records {
        out.push_str(&jsonl_line(r)?);
    }
    Ok(out)
}

/// Parses JSONL produced by [`to_jsonl`]; any malformed line is `W0400`.
pub fn parse_jsonl<T: for<'de> Deserialize<'de>>(
    text: &str,
    file: &str,
) -> Result<Vec<T>, WorldsError> {
    if !text.is_empty() && !text.ends_with('\n') {
        return Err(WorldsError::new(
            ErrorCode::W0400,
            format!("{file}: missing final LF"),
        ));
    }
    text.lines()
        .enumerate()
        .map(|(i, line)| {
            serde_json::from_str(line).map_err(|e| {
                WorldsError::new(ErrorCode::W0400, format!("{file}: line {}: {e}", i + 1))
            })
        })
        .collect()
}

/// Hashes of the canonical computational content.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultHashes {
    pub metrics_hash: String,
    pub events_hash: String,
}

/// Sorts both record sets canonically and hashes their canonical JSONL.
pub fn canonical_result_hashes(
    metrics: &mut [MetricsRecord],
    events: &mut [EventRecord],
) -> Result<(String, String, ResultHashes), WorldsError> {
    sort_metrics_records(metrics);
    sort_event_records(events);
    let m = to_jsonl(metrics)?;
    let e = to_jsonl(events)?;
    let hashes = ResultHashes {
        metrics_hash: content_hash(m.as_bytes()),
        events_hash: content_hash(e.as_bytes()),
    };
    Ok((m, e, hashes))
}

/// Error of one trajectory as stored in diagnostics.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrajectoryError {
    pub code: ErrorCode,
    /// Probrel's own code (`P05xx`), when the error came from Probrel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probrel_code: Option<String>,
    /// `compile`, `input`, `execute`, `decode` or `abi`.
    pub stage: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_span: Option<SourceSpan>,
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub details: serde_json::Map<String, Value>,
}

/// Byte range and 1-based line/column of a model source location.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceSpan {
    pub start: usize,
    pub end: usize,
    pub line: usize,
    pub column: usize,
}

/// One line of `diagnostics.jsonl`: operational, may contain wall-clock data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticRecord {
    pub world_id: String,
    pub sample_index: u32,
    pub status: TrajectoryStatus,
    pub duration_ms: u64,
    pub fuel_consumed: u64,
    pub max_fuel: u64,
    /// Hex of the 32-byte trajectory seed, enough to repeat only this trajectory.
    pub seed_hex: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<TrajectoryError>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metric(i: u32) -> MetricsRecord {
        MetricsRecord {
            world_id: "base".into(),
            sample_index: i,
            status: TrajectoryStatus::Success,
            metrics: BTreeMap::from([("loss".to_string(), f64::from(i) + 0.5)]),
            event_count: 0,
            error_code: None,
        }
    }

    fn event(i: u32, tick: i64, value: f64) -> EventRecord {
        EventRecord {
            world_id: "base".into(),
            sample_index: i,
            tick,
            kind: "k".into(),
            entity_id: "e".into(),
            value,
        }
    }

    #[test]
    fn metrics_record_has_no_operational_fields() {
        let v = serde_json::to_value(metric(1)).unwrap();
        let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            ["eventCount", "metrics", "sampleIndex", "status", "worldId"]
        );
    }

    #[test]
    fn failed_record_carries_code_and_no_metrics() {
        let r = MetricsRecord {
            status: TrajectoryStatus::Failed,
            metrics: BTreeMap::new(),
            error_code: Some(ErrorCode::W0301),
            ..metric(2)
        };
        let line = jsonl_line(&r).unwrap();
        assert_eq!(
            line,
            "{\"errorCode\":\"W0301\",\"eventCount\":0,\"metrics\":{},\"sampleIndex\":2,\"status\":\"failed\",\"worldId\":\"base\"}\n"
        );
    }

    #[test]
    fn hashes_do_not_depend_on_input_order() {
        let mut m1 = vec![metric(1), metric(0)];
        let mut m2 = vec![metric(0), metric(1)];
        let mut e1 = vec![event(1, 0, 1.0), event(0, 3, 2.0), event(0, 3, 1.0)];
        let mut e2 = vec![event(0, 3, 1.0), event(1, 0, 1.0), event(0, 3, 2.0)];
        let (_, _, h1) = canonical_result_hashes(&mut m1, &mut e1).unwrap();
        let (_, _, h2) = canonical_result_hashes(&mut m2, &mut e2).unwrap();
        assert_eq!(h1, h2);
    }

    #[test]
    fn jsonl_round_trips() {
        let records = vec![metric(0), metric(1)];
        let text = to_jsonl(&records).unwrap();
        assert!(text.ends_with('\n'));
        let back: Vec<MetricsRecord> = parse_jsonl(&text, "metrics.jsonl").unwrap();
        assert_eq!(back, records);
    }

    #[test]
    fn corrupted_jsonl_is_w0400() {
        let err = parse_jsonl::<MetricsRecord>("{\"worldId\":\n", "metrics.jsonl").unwrap_err();
        assert_eq!(err.code, ErrorCode::W0400);
        let err = parse_jsonl::<MetricsRecord>("{}", "metrics.jsonl").unwrap_err();
        assert_eq!(err.code, ErrorCode::W0400);
    }

    #[test]
    fn records_with_extra_fields_are_rejected_on_read() {
        let line = "{\"durationMs\":5,\"eventCount\":0,\"metrics\":{},\"sampleIndex\":0,\"status\":\"success\",\"worldId\":\"base\"}\n";
        assert!(parse_jsonl::<MetricsRecord>(line, "metrics.jsonl").is_err());
    }
}
