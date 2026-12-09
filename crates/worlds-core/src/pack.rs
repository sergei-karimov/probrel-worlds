//! World Pack manifest (`pack.json`), validation document and pack hashes
//! (specification § 9).

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::canonical::{canonical_hash, content_hash};
use crate::error::{ErrorCode, WorldsError};
use crate::{ABI_VERSION, SCHEMA_VERSION};

/// `pack.json`: the single source of parameters, metrics, events and
/// presentation of a pack. Studio never infers them from the model source.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackManifest {
    pub schema_version: String,
    pub id: String,
    pub version: String,
    pub title: String,
    pub description: String,
    pub model: ModelRef,
    /// Relative path of the base World JSON.
    pub base_world: String,
    /// Relative path of the default Experiment JSON.
    pub default_experiment: String,
    /// Relative path of `validation.json`.
    pub validation: String,
    pub time: TimeSpec,
    pub parameters: Vec<ParameterSpec>,
    pub metrics: Vec<MetricSpec>,
    pub events: Vec<EventKindSpec>,
    pub presentation: Presentation,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelRef {
    pub file: String,
    pub entrypoint: String,
    pub abi_version: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TimeSpec {
    /// What one tick means, for display only (e.g. "month").
    pub tick_label: String,
    pub horizon_ticks: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParameterType {
    Integer,
    Number,
}

/// An editable input value, addressed by a JSON pointer into the world input.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ParameterSpec {
    pub path: String,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: ParameterType,
    pub minimum: f64,
    pub maximum: f64,
    pub unit: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Aggregation {
    Distribution,
    Probability,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    LowerIsBetter,
    HigherIsBetter,
    Neutral,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MetricSpec {
    pub id: String,
    pub label: String,
    pub aggregation: Aggregation,
    pub unit: String,
    pub direction: Direction,
}

/// An event kind the model may emit. Kinds are part of the pack ABI.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EventKindSpec {
    pub kind: String,
    pub label: String,
    pub value_unit: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Presentation {
    pub primary_metric: String,
}

/// Honest status of a pack model (specification § 4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValidationStatus {
    Synthetic,
    Unvalidated,
    Calibrated,
    Validated,
}

/// `validation.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ValidationDoc {
    pub schema_version: String,
    pub status: ValidationStatus,
    pub summary: String,
}

/// Lowercase ASCII letters, digits and `-`, 1..=64 chars, not starting with `-`.
pub fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && !id.starts_with('-')
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Metric and event identifiers: `[a-z0-9_.-]`, 1..=64 chars.
fn is_valid_symbol(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.' || b == b'-'
        })
}

/// A path inside the pack directory: relative, no `..`, no backslashes.
pub fn is_safe_relative_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains(':')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != ".." && part != ".")
}

fn format_error(message: impl Into<String>, path: &str) -> WorldsError {
    WorldsError::new(ErrorCode::W0001, message).at(path)
}

/// Structural validation of `pack.json` (specification § 9.3, the parts that
/// do not need other files).
pub fn validate_pack(pack: &PackManifest) -> Result<(), WorldsError> {
    if pack.schema_version != SCHEMA_VERSION {
        return Err(WorldsError::new(
            ErrorCode::W0002,
            format!(
                "unsupported pack schemaVersion `{}`; supported: `{SCHEMA_VERSION}`",
                pack.schema_version
            ),
        )
        .at("/schemaVersion"));
    }
    if pack.model.abi_version != ABI_VERSION {
        return Err(WorldsError::new(
            ErrorCode::W0002,
            format!(
                "unsupported abiVersion `{}`; supported: `{ABI_VERSION}`",
                pack.model.abi_version
            ),
        )
        .at("/model/abiVersion"));
    }
    if !is_valid_id(&pack.id) {
        return Err(format_error("pack id must match [a-z0-9-]{1,64}", "/id"));
    }
    for (pointer, path) in [
        ("/model/file", &pack.model.file),
        ("/baseWorld", &pack.base_world),
        ("/defaultExperiment", &pack.default_experiment),
        ("/validation", &pack.validation),
    ] {
        if !is_safe_relative_path(path) {
            return Err(format_error(
                format!("`{path}` must be a relative path inside the pack"),
                pointer,
            ));
        }
    }
    if !pack.model.file.ends_with(".probrel") {
        return Err(format_error(
            "model file must end with `.probrel`",
            "/model/file",
        ));
    }
    if pack.model.entrypoint.is_empty() {
        return Err(format_error(
            "entrypoint must not be empty",
            "/model/entrypoint",
        ));
    }
    if pack.time.horizon_ticks == 0 {
        return Err(format_error(
            "horizonTicks must be at least 1",
            "/time/horizonTicks",
        ));
    }

    let mut paths = BTreeSet::new();
    for (i, p) in pack.parameters.iter().enumerate() {
        let at = format!("/parameters/{i}");
        if !p.path.starts_with('/') || p.path.len() < 2 {
            return Err(format_error("parameter path must be a JSON pointer", &at));
        }
        if !paths.insert(p.path.as_str()) {
            return Err(format_error(
                format!("duplicate parameter path `{}`", p.path),
                &at,
            ));
        }
        if !p.minimum.is_finite() || !p.maximum.is_finite() || p.minimum > p.maximum {
            return Err(format_error(
                "parameter range must be finite with minimum <= maximum",
                &at,
            ));
        }
        if p.kind == ParameterType::Integer
            && (p.minimum.fract() != 0.0 || p.maximum.fract() != 0.0)
        {
            return Err(format_error(
                "integer parameter bounds must be integers",
                &at,
            ));
        }
    }

    if pack.metrics.is_empty() {
        return Err(format_error(
            "a pack declares at least one metric",
            "/metrics",
        ));
    }
    let mut metric_ids = BTreeSet::new();
    for (i, m) in pack.metrics.iter().enumerate() {
        let at = format!("/metrics/{i}");
        if !is_valid_symbol(&m.id) {
            return Err(format_error("metric id must match [a-z0-9_.-]{1,64}", &at));
        }
        if !metric_ids.insert(m.id.as_str()) {
            return Err(format_error(format!("duplicate metric id `{}`", m.id), &at));
        }
    }
    let mut kinds = BTreeSet::new();
    for (i, e) in pack.events.iter().enumerate() {
        let at = format!("/events/{i}");
        if !is_valid_symbol(&e.kind) {
            return Err(format_error("event kind must match [a-z0-9_.-]{1,64}", &at));
        }
        if !kinds.insert(e.kind.as_str()) {
            return Err(format_error(
                format!("duplicate event kind `{}`", e.kind),
                &at,
            ));
        }
    }
    if !metric_ids.contains(pack.presentation.primary_metric.as_str()) {
        return Err(format_error(
            "primaryMetric must be a declared metric",
            "/presentation/primaryMetric",
        ));
    }
    Ok(())
}

/// Validates `validation.json`.
pub fn validate_validation_doc(doc: &ValidationDoc) -> Result<(), WorldsError> {
    if doc.schema_version != SCHEMA_VERSION {
        return Err(WorldsError::new(
            ErrorCode::W0002,
            format!(
                "unsupported validation schemaVersion `{}`",
                doc.schema_version
            ),
        )
        .at("/schemaVersion"));
    }
    Ok(())
}

impl PackManifest {
    pub fn parameter(&self, path: &str) -> Option<&ParameterSpec> {
        self.parameters.iter().find(|p| p.path == path)
    }

    pub fn metric_ids(&self) -> Vec<String> {
        self.metrics.iter().map(|m| m.id.clone()).collect()
    }

    pub fn event_kinds(&self) -> Vec<String> {
        self.events.iter().map(|e| e.kind.clone()).collect()
    }
}

/// Model compute hash (specification § 9.4): everything that can change a
/// trajectory result — model source, ABI and entrypoint, the computational
/// fields of the parameter schema, the base input, noise generators (none in
/// M0) and metric/event identifiers. Labels, units, README, presentation and
/// the default-experiment reference are excluded.
pub fn model_compute_hash(
    pack: &PackManifest,
    model_source: &str,
    base_input: &Value,
) -> Result<String, WorldsError> {
    let parameters: Vec<Value> = pack
        .parameters
        .iter()
        .map(
            |p| json!({"path": p.path, "type": p.kind, "minimum": p.minimum, "maximum": p.maximum}),
        )
        .collect();
    let metrics: Vec<Value> = pack
        .metrics
        .iter()
        .map(|m| json!({"id": m.id, "aggregation": m.aggregation}))
        .collect();
    canonical_hash(&json!({
        "hashVersion": "worlds-compute-hash-m0-v1",
        "abiVersion": pack.model.abi_version,
        "entrypoint": pack.model.entrypoint,
        "modelSourceHash": content_hash(model_source.as_bytes()),
        "parameters": parameters,
        "metrics": metrics,
        "eventKinds": pack.event_kinds(),
        "horizonTicks": pack.time.horizon_ticks,
        "baseInput": base_input,
        "noiseStreams": [],
    }))
}

/// Distribution hash: every file of the pack, by relative path and content.
/// `files` may come in any order.
pub fn distribution_hash(files: &[(String, Vec<u8>)]) -> Result<String, WorldsError> {
    let mut entries: Vec<(String, String)> = files
        .iter()
        .map(|(path, bytes)| (path.clone(), content_hash(bytes)))
        .collect();
    entries.sort();
    canonical_hash(&json!({
        "hashVersion": "worlds-distribution-hash-m0-v1",
        "files": entries,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn sample_pack() -> PackManifest {
        serde_json::from_value(json!({
            "schemaVersion": "0.1",
            "id": "demo",
            "version": "0.1.0",
            "title": "Demo",
            "description": "Demo pack",
            "model": {"file": "model.probrel", "entrypoint": "simulate", "abiVersion": ABI_VERSION},
            "baseWorld": "worlds/base.world.json",
            "defaultExperiment": "experiments/default.experiment.json",
            "validation": "validation.json",
            "time": {"tickLabel": "month", "horizonTicks": 12},
            "parameters": [{
                "path": "/company/protection_score", "label": "Protection", "type": "number",
                "minimum": 0.0, "maximum": 1.0, "unit": "score"
            }],
            "metrics": [{"id": "annual_loss", "label": "Loss", "aggregation": "distribution",
                         "unit": "u", "direction": "lower_is_better"}],
            "events": [{"kind": "incident.confidentiality", "label": "C", "valueUnit": "u"}],
            "presentation": {"primaryMetric": "annual_loss"}
        }))
        .unwrap()
    }

    #[test]
    fn validate_pack_accepts_minimal_valid_pack() {
        assert_eq!(validate_pack(&sample_pack()), Ok(()));
    }

    #[test]
    fn validate_pack_rejects_unsupported_schema_version() {
        let mut pack = sample_pack();
        pack.schema_version = "9.9".into();
        let err = validate_pack(&pack).unwrap_err();
        assert_eq!(err.code, ErrorCode::W0002);
        assert_eq!(err.path.as_deref(), Some("/schemaVersion"));
    }

    #[test]
    fn validate_pack_rejects_unsupported_abi_version() {
        let mut pack = sample_pack();
        pack.model.abi_version = "0.1".into();
        assert_eq!(validate_pack(&pack).unwrap_err().code, ErrorCode::W0002);
    }

    #[test]
    fn validate_pack_rejects_duplicate_metric_id() {
        let mut pack = sample_pack();
        pack.metrics.push(pack.metrics[0].clone());
        let err = validate_pack(&pack).unwrap_err();
        assert_eq!(err.code, ErrorCode::W0001);
        assert_eq!(err.path.as_deref(), Some("/metrics/1"));
    }

    #[test]
    fn validate_pack_rejects_unknown_primary_metric() {
        let mut pack = sample_pack();
        pack.presentation.primary_metric = "nope".into();
        assert_eq!(
            validate_pack(&pack).unwrap_err().path.as_deref(),
            Some("/presentation/primaryMetric")
        );
    }

    #[test]
    fn validate_pack_rejects_inverted_parameter_range() {
        let mut pack = sample_pack();
        pack.parameters[0].minimum = 2.0;
        assert_eq!(
            validate_pack(&pack).unwrap_err().path.as_deref(),
            Some("/parameters/0")
        );
    }

    #[test]
    fn validate_pack_rejects_path_traversal_in_file_refs() {
        let mut pack = sample_pack();
        pack.model.file = "../outside.probrel".into();
        assert_eq!(
            validate_pack(&pack).unwrap_err().path.as_deref(),
            Some("/model/file")
        );
    }

    #[test]
    fn pack_manifest_rejects_unknown_fields() {
        let mut v = serde_json::to_value(sample_pack()).unwrap();
        v["surprise"] = json!(1);
        assert!(serde_json::from_value::<PackManifest>(v).is_err());
    }

    #[test]
    fn compute_hash_ignores_labels_but_not_model_source() {
        let pack = sample_pack();
        let input = json!({"company": {"protection_score": 0.7}});
        let base = model_compute_hash(&pack, "model a", &input).unwrap();
        let mut relabeled = pack.clone();
        relabeled.metrics[0].label = "Другая подпись".into();
        relabeled.title = "Renamed".into();
        assert_eq!(
            model_compute_hash(&relabeled, "model a", &input).unwrap(),
            base
        );
        assert_ne!(model_compute_hash(&pack, "model b", &input).unwrap(), base);
    }

    #[test]
    fn distribution_hash_is_independent_of_file_order() {
        let a = vec![
            ("a".to_string(), b"1".to_vec()),
            ("b".to_string(), b"2".to_vec()),
        ];
        let b = vec![a[1].clone(), a[0].clone()];
        assert_eq!(
            distribution_hash(&a).unwrap(),
            distribution_hash(&b).unwrap()
        );
    }

    #[test]
    fn safe_relative_path_rules() {
        assert!(is_safe_relative_path("worlds/base.world.json"));
        assert!(!is_safe_relative_path("/etc/passwd"));
        assert!(!is_safe_relative_path("a/../b"));
        assert!(!is_safe_relative_path("a\\b"));
        assert!(!is_safe_relative_path("C:x"));
    }
}
