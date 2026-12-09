//! JSON shapes of API responses. Pure mapping of stored or live data.

use serde_json::{Value, json};
use worlds_core::manifest::RunManifest;
use worlds_core::records::TrajectoryStatus;
use worlds_core::status::RunStatus;
use worlds_store::{LoadedPack, StoredRun};

use crate::jobs::{Job, SseMessage};

pub fn pack_summary(p: &LoadedPack) -> Value {
    json!({
        "id": p.manifest.id,
        "version": p.manifest.version,
        "title": p.manifest.title,
        "description": p.manifest.description,
        "validationStatus": p.validation.status,
    })
}

pub fn pack_detail(p: &LoadedPack) -> Value {
    let m = &p.manifest;
    let e = &p.experiment;
    json!({
        "id": m.id,
        "version": m.version,
        "title": m.title,
        "description": m.description,
        "abiVersion": m.model.abi_version,
        "entrypoint": m.model.entrypoint,
        "validation": {
            "status": p.validation.status,
            "summary": p.validation.summary,
            "documentHash": p.validation_hash,
        },
        "computeHash": p.compute_hash,
        "distributionHash": p.distribution_hash,
        "time": m.time,
        "parameters": m.parameters,
        "metrics": m.metrics,
        "events": m.events,
        "presentation": m.presentation,
        "baseWorld": {
            "id": p.base_world.id,
            "title": p.base_world.title,
            "input": p.base_world.input,
        },
        "defaultExperiment": {
            "id": e.id,
            "title": e.title,
            "revisionHash": p.experiment_revision_hash,
            "trajectories": e.execution.trajectories,
            "maxTrajectories": e.execution.max_trajectories,
            "horizonTicks": e.horizon_ticks,
            "metricIds": e.metric_ids,
            "noise": e.noise,
        },
    })
}

pub fn accepted(run_id: &str, status: RunStatus, duplicate: bool) -> Value {
    json!({
        "runId": run_id,
        "status": status,
        "streamUrl": format!("/api/v0.1/runs/{run_id}/stream"),
        "duplicate": duplicate,
    })
}

/// Run state: live state from this process if it runs it, else the manifest.
pub fn run_summary(m: &RunManifest, live: Option<&Job>) -> Value {
    let (status, counters, error) = match live {
        Some(job) => {
            let s = job.state();
            (
                s.status,
                s.counters,
                s.error.clone().or_else(|| m.error.clone()),
            )
        }
        None => (m.status, m.counters, m.error.clone()),
    };
    let mut view = json!({
        "runId": m.run_id,
        "requestId": m.request_id,
        "packId": m.pack.id,
        "packVersion": m.pack.version,
        "experimentId": m.experiment.id,
        "status": status,
        "counters": counters,
        "createdAt": m.created_at,
        "finishedAt": m.finished_at,
        "requestedTrajectories": m.execution.requested_trajectories,
        "interventions": m.interventions,
        "resolvedHash": m.worlds.first().map(|w| w.resolved_hash.clone()),
        "validationStatus": m.validation.status,
        "results": m.results,
        "error": error,
        "live": live.is_some(),
    });
    if live.is_none() && !status.is_terminal() {
        view["integrity"] = json!({
            "ok": false,
            "error": {"code": "W0400", "message": "run did not finish: the server stopped while it was active"},
        });
    }
    view
}

pub fn metrics_page(run: &StoredRun, offset: usize, limit: usize) -> Value {
    let c = run.manifest.counters;
    let records: Vec<&worlds_core::records::MetricsRecord> =
        run.metrics.iter().skip(offset).take(limit).collect();
    json!({
        "runId": run.manifest.run_id,
        "status": run.manifest.status,
        "metricIds": run.manifest.experiment.metric_ids,
        "denominator": {
            "requested": c.total,
            "succeeded": c.succeeded,
            "failed": c.failed,
        },
        "total": run.metrics.len(),
        "offset": offset,
        "limit": limit,
        "records": records,
    })
}

pub fn trajectory_events(run: &StoredRun, sample_index: u32) -> Option<Value> {
    let record = run
        .metrics
        .iter()
        .find(|r| r.sample_index == sample_index)?;
    let events: Vec<_> = run
        .events
        .iter()
        .filter(|e| e.sample_index == sample_index)
        .collect();
    let error = run
        .diagnostics
        .iter()
        .find(|d| d.sample_index == sample_index)
        .and_then(|d| d.error.clone());
    Some(json!({
        "runId": run.manifest.run_id,
        "sampleIndex": sample_index,
        "trajectory": {
            "status": record.status,
            "errorCode": record.error_code,
            "eventCount": record.event_count,
            "metrics": record.metrics,
        },
        "error": error,
        "complete": record.status == TrajectoryStatus::Success,
        "events": events,
    }))
}

/// The single terminal message for a run this process did not execute.
pub fn stored_terminal_message(m: &RunManifest) -> Option<SseMessage> {
    if !m.status.is_terminal() {
        return None;
    }
    let event = if m.error.is_some() {
        "run_failed"
    } else {
        "run_completed"
    };
    Some(SseMessage {
        sequence: 1,
        event: event.into(),
        data: json!({
            "type": event,
            "sequence": 1,
            "runId": m.run_id,
            "status": m.status,
            "counters": m.counters,
            "error": m.error,
            "source": "stored_manifest",
        }),
        terminal: true,
    })
}
