//! M0 RunManifest (specification § 16, M0 subset).
//!
//! The manifest answers "what exactly was computed and how to repeat it". It
//! is not a certificate of model correctness.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::WorldsError;
use crate::pack::ValidationStatus;
use crate::status::{RunCounters, RunStatus};
use crate::world::Intervention;

pub const MANIFEST_KIND: &str = "worlds-m0-run";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunManifest {
    pub schema_version: String,
    pub kind: String,
    pub run_id: String,
    pub request_id: String,
    /// Canonical hash of the request body; detects reuse of a `requestId`
    /// with a different request.
    pub request_hash: String,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
    pub status: RunStatus,
    pub counters: RunCounters,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<WorldsError>,
    pub pack: ManifestPack,
    pub experiment: ManifestExperiment,
    pub worlds: Vec<ManifestWorld>,
    /// Interventions of the request, applied in order to a copy of the base input.
    pub interventions: Vec<Intervention>,
    /// Hash of everything that determines the computational result of the run.
    pub compute_revision_hash: String,
    pub noise: ManifestNoise,
    pub seed_policy: ManifestSeedPolicy,
    pub execution: ManifestExecution,
    pub runtime: ManifestRuntime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub results: Option<ManifestResults>,
    pub validation: ManifestValidation,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManifestPack {
    pub id: String,
    pub version: String,
    pub compute_hash: String,
    pub distribution_hash: String,
    pub model_file: String,
    pub model_source_hash: String,
    pub entrypoint: String,
    pub abi_version: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManifestExperiment {
    pub id: String,
    pub revision_hash: String,
    pub base_world_id: String,
    pub world_ids: Vec<String>,
    pub metric_ids: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManifestWorld {
    pub id: String,
    pub resolved_hash: String,
    /// The resolved input passed to the model.
    pub input: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManifestNoise {
    /// Always `empty` in M0: no exogenous noise bundle, no shared noise.
    pub mode: String,
    pub namespace: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManifestSeedPolicy {
    pub id: String,
    pub rule: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManifestExecution {
    pub requested_trajectories: u32,
    pub horizon_ticks: u32,
    pub runner: String,
    pub max_fuel_per_trajectory: u64,
    pub max_events_per_trajectory: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManifestRuntime {
    pub worlds_version: String,
    pub adapter_version: String,
    pub abi_version: String,
    pub probrel_version: String,
    pub probrel_commit: String,
    pub os: String,
    pub arch: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManifestResults {
    pub metrics_hash: String,
    pub events_hash: String,
    pub diagnostics_hash: String,
    pub metrics_records: u32,
    pub events_records: u32,
    pub diagnostics_records: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManifestValidation {
    pub status: ValidationStatus,
    pub document_hash: String,
}

/// Warnings every M0 manifest carries, so no reader mistakes M0 for v0.1.
pub fn m0_warnings() -> Vec<String> {
    vec![
        "M0 walking skeleton: no shared noise; the exogenous NoiseBundle is empty.".to_string(),
        "M0: interventions apply to a copy of the base input for this run only; no persistent Fork World is created.".to_string(),
        "M0: repeatability of metrics/events hashes is checked locally; this is not strict v0.1 replay.".to_string(),
    ]
}
