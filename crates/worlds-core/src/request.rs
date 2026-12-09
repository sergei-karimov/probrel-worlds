//! `POST /api/v0.1/runs` request body (M0 plan § 4.2).

use serde::{Deserialize, Serialize};

use crate::error::{ErrorCode, WorldsError};
use crate::experiment::Experiment;
use crate::world::Intervention;

/// Run request. Unknown fields are rejected, never silently accepted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunRequest {
    /// Client-chosen idempotency key: `[A-Za-z0-9_-]{1,64}`.
    pub request_id: String,
    pub experiment_id: String,
    /// Must equal the current revision hash of the experiment document.
    pub experiment_revision_hash: String,
    /// Optional explicit N; defaults to `experiment.execution.trajectories`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trajectory_count: Option<u32>,
    /// `set` interventions applied in order to a copy of the base input.
    #[serde(default)]
    pub interventions: Vec<Intervention>,
}

/// Maximum number of interventions in one request.
pub const MAX_INTERVENTIONS: usize = 64;

pub fn validate_request_id(id: &str) -> Result<(), WorldsError> {
    let ok = !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if ok {
        Ok(())
    } else {
        Err(
            WorldsError::new(ErrorCode::W0001, "requestId must match [A-Za-z0-9_-]{1,64}")
                .at("/requestId"),
        )
    }
}

/// The number of trajectories the run will execute.
pub fn resolve_trajectory_count(
    requested: Option<u32>,
    experiment: &Experiment,
) -> Result<u32, WorldsError> {
    let n = requested.unwrap_or(experiment.execution.trajectories);
    let max = experiment.execution.max_trajectories;
    if n == 0 || n > max {
        return Err(WorldsError::new(
            ErrorCode::W0101,
            format!("trajectoryCount must be in [1, {max}], got {n}"),
        )
        .at("/trajectoryCount")
        .with_detail("minimum", 1)
        .with_detail("maximum", max));
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn experiment(default: u32, max: u32) -> Experiment {
        serde_json::from_value(json!({
            "schemaVersion": "0.1", "id": "e", "title": "E", "pack": {"id": "p", "version": "1"},
            "baseWorldId": "base", "worldIds": ["base"], "horizonTicks": 12,
            "noise": {"mode": "empty", "namespace": "ns"},
            "execution": {"trajectories": default, "maxTrajectories": max,
                          "maxFuelPerTrajectory": 10, "maxEventsPerTrajectory": 10},
            "metricIds": ["a"]
        }))
        .unwrap()
    }

    #[test]
    fn trajectory_count_defaults_to_experiment() {
        assert_eq!(resolve_trajectory_count(None, &experiment(32, 100)), Ok(32));
    }

    #[test]
    fn trajectory_count_accepts_bounds() {
        let e = experiment(32, 100);
        assert_eq!(resolve_trajectory_count(Some(1), &e), Ok(1));
        assert_eq!(resolve_trajectory_count(Some(100), &e), Ok(100));
    }

    #[test]
    fn trajectory_count_rejects_zero_and_above_max() {
        let e = experiment(32, 100);
        assert_eq!(
            resolve_trajectory_count(Some(0), &e).unwrap_err().code,
            ErrorCode::W0101
        );
        let err = resolve_trajectory_count(Some(101), &e).unwrap_err();
        assert_eq!(err.path.as_deref(), Some("/trajectoryCount"));
    }

    #[test]
    fn request_rejects_unknown_fields() {
        let v = json!({"requestId": "r1", "experimentId": "e", "experimentRevisionHash": "h", "seed": 7});
        assert!(serde_json::from_value::<RunRequest>(v).is_err());
    }

    #[test]
    fn request_id_charset_is_enforced() {
        assert!(validate_request_id("01JREQUEST_m0-1").is_ok());
        assert!(validate_request_id("").is_err());
        assert!(validate_request_id("../x").is_err());
        assert!(validate_request_id(&"a".repeat(65)).is_err());
    }
}
