//! Experiment documents (specification § 13.1, M0 subset).

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::SCHEMA_VERSION;
use crate::error::{ErrorCode, WorldsError};
use crate::pack::{PackManifest, is_valid_id};
use crate::world::World;

/// Hard upper bound on trajectories of one M0 run, whatever an experiment says.
pub const MAX_TRAJECTORIES_HARD_LIMIT: u32 = 10_000;
/// Hard upper bound on the fuel of one trajectory.
pub const MAX_FUEL_HARD_LIMIT: u64 = 1_000_000_000;
/// Hard upper bound on events of one trajectory.
pub const MAX_EVENTS_HARD_LIMIT: u32 = 100_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Experiment {
    pub schema_version: String,
    pub id: String,
    pub title: String,
    pub pack: PackRef,
    pub base_world_id: String,
    pub world_ids: Vec<String>,
    pub horizon_ticks: u32,
    pub noise: NoiseConfig,
    pub execution: ExecutionConfig,
    pub metric_ids: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackRef {
    pub id: String,
    pub version: String,
}

/// M0 supports only `mode = "empty"`: no exogenous noise streams. The
/// namespace still feeds the seed policy of endogenous model randomness.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NoiseConfig {
    pub mode: String,
    pub namespace: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExecutionConfig {
    /// Default number of trajectories.
    pub trajectories: u32,
    /// Upper bound a run request may ask for.
    pub max_trajectories: u32,
    pub max_fuel_per_trajectory: u64,
    pub max_events_per_trajectory: u32,
}

fn bad(message: impl Into<String>, path: &str) -> WorldsError {
    WorldsError::new(ErrorCode::W0001, message).at(path)
}

/// Validates the experiment against its pack and base world.
pub fn validate_experiment(
    pack: &PackManifest,
    base: &World,
    exp: &Experiment,
) -> Result<(), WorldsError> {
    if exp.schema_version != SCHEMA_VERSION {
        return Err(WorldsError::new(
            ErrorCode::W0002,
            format!(
                "unsupported experiment schemaVersion `{}`",
                exp.schema_version
            ),
        )
        .at("/schemaVersion"));
    }
    if !is_valid_id(&exp.id) {
        return Err(bad("experiment id must match [a-z0-9-]{1,64}", "/id"));
    }
    if exp.pack.id != pack.id || exp.pack.version != pack.version {
        return Err(bad("experiment refers to another pack or version", "/pack"));
    }
    if exp.base_world_id != base.id {
        return Err(bad(
            "baseWorldId must name the pack's base world",
            "/baseWorldId",
        ));
    }
    if exp.world_ids != [base.id.clone()] {
        return Err(WorldsError::new(
            ErrorCode::W0100,
            "M0 runs exactly one world: worldIds must be [baseWorldId]",
        )
        .at("/worldIds"));
    }
    if exp.horizon_ticks != pack.time.horizon_ticks {
        return Err(bad(
            "horizonTicks must equal the pack horizon in M0",
            "/horizonTicks",
        ));
    }
    if exp.noise.mode != "empty" {
        return Err(WorldsError::new(
            ErrorCode::W0200,
            format!(
                "noise mode `{}` is not available in M0; only `empty`",
                exp.noise.mode
            ),
        )
        .at("/noise/mode"));
    }
    let ns = &exp.noise.namespace;
    if ns.is_empty()
        || ns.len() > 64
        || !ns
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(bad(
            "noise namespace must match [A-Za-z0-9_-]{1,64}",
            "/noise/namespace",
        ));
    }
    let e = &exp.execution;
    if e.max_trajectories == 0 || e.max_trajectories > MAX_TRAJECTORIES_HARD_LIMIT {
        return Err(bad(
            format!("maxTrajectories must be in [1, {MAX_TRAJECTORIES_HARD_LIMIT}]"),
            "/execution/maxTrajectories",
        ));
    }
    if e.trajectories == 0 || e.trajectories > e.max_trajectories {
        return Err(bad(
            "trajectories must be in [1, maxTrajectories]",
            "/execution/trajectories",
        ));
    }
    if e.max_fuel_per_trajectory == 0 || e.max_fuel_per_trajectory > MAX_FUEL_HARD_LIMIT {
        return Err(bad(
            "maxFuelPerTrajectory is out of range",
            "/execution/maxFuelPerTrajectory",
        ));
    }
    if e.max_events_per_trajectory == 0 || e.max_events_per_trajectory > MAX_EVENTS_HARD_LIMIT {
        return Err(bad(
            "maxEventsPerTrajectory is out of range",
            "/execution/maxEventsPerTrajectory",
        ));
    }
    if exp.metric_ids.is_empty() {
        return Err(bad("metricIds must not be empty", "/metricIds"));
    }
    let declared = pack.metric_ids();
    let mut seen = BTreeSet::new();
    for (i, id) in exp.metric_ids.iter().enumerate() {
        if !seen.insert(id) {
            return Err(bad(
                format!("duplicate metric id `{id}`"),
                &format!("/metricIds/{i}"),
            ));
        }
        if !declared.contains(id) {
            return Err(bad(
                format!("metric `{id}` is not declared in pack.json"),
                &format!("/metricIds/{i}"),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    fn pack() -> PackManifest {
        serde_json::from_value(json!({
            "schemaVersion": "0.1", "id": "demo", "version": "0.1.0", "title": "D", "description": "D",
            "model": {"file": "model.probrel", "entrypoint": "simulate", "abiVersion": crate::ABI_VERSION},
            "baseWorld": "w.json", "defaultExperiment": "e.json", "validation": "validation.json",
            "time": {"tickLabel": "month", "horizonTicks": 12},
            "parameters": [],
            "metrics": [
                {"id": "a", "label": "A", "aggregation": "distribution", "unit": "u", "direction": "neutral"},
                {"id": "b", "label": "B", "aggregation": "distribution", "unit": "u", "direction": "neutral"}
            ],
            "events": [], "presentation": {"primaryMetric": "a"}
        }))
        .unwrap()
    }

    fn base() -> World {
        serde_json::from_value(json!({
            "schemaVersion": "0.1", "id": "base", "packId": "demo", "packVersion": "0.1.0",
            "parentId": null, "title": "Base", "input": {}, "observations": [], "interventions": []
        }))
        .unwrap()
    }

    fn exp() -> Experiment {
        serde_json::from_value(json!({
            "schemaVersion": "0.1", "id": "demo-default", "title": "Default",
            "pack": {"id": "demo", "version": "0.1.0"},
            "baseWorldId": "base", "worldIds": ["base"], "horizonTicks": 12,
            "noise": {"mode": "empty", "namespace": "ns-1"},
            "execution": {"trajectories": 32, "maxTrajectories": 1000,
                          "maxFuelPerTrajectory": 1000000, "maxEventsPerTrajectory": 100},
            "metricIds": ["a"]
        }))
        .unwrap()
    }

    #[test]
    fn valid_experiment_passes() {
        assert_eq!(validate_experiment(&pack(), &base(), &exp()), Ok(()));
    }

    #[test]
    fn duplicate_metric_id_is_rejected() {
        let mut e = exp();
        e.metric_ids = vec!["a".into(), "a".into()];
        let err = validate_experiment(&pack(), &base(), &e).unwrap_err();
        assert_eq!(err.path.as_deref(), Some("/metricIds/1"));
    }

    #[test]
    fn unknown_metric_id_is_rejected() {
        let mut e = exp();
        e.metric_ids = vec!["zzz".into()];
        assert_eq!(
            validate_experiment(&pack(), &base(), &e).unwrap_err().code,
            ErrorCode::W0001
        );
    }

    #[test]
    fn shared_noise_is_not_available_in_m0() {
        let mut e = exp();
        e.noise.mode = "shared".into();
        assert_eq!(
            validate_experiment(&pack(), &base(), &e).unwrap_err().code,
            ErrorCode::W0200
        );
    }

    #[test]
    fn second_world_is_rejected_in_m0() {
        let mut e = exp();
        e.world_ids.push("other".into());
        assert_eq!(
            validate_experiment(&pack(), &base(), &e).unwrap_err().code,
            ErrorCode::W0100
        );
    }

    #[test]
    fn default_trajectories_above_max_are_rejected() {
        let mut e = exp();
        e.execution.trajectories = 2000;
        assert_eq!(
            validate_experiment(&pack(), &base(), &e)
                .unwrap_err()
                .path
                .as_deref(),
            Some("/execution/trajectories")
        );
    }
}
