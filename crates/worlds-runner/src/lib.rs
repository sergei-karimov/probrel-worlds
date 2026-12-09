//! `worlds-runner`: prepares and executes M0 runs.
//!
//! The runner validates a run request, resolves the input, writes an
//! immutable run directory, calls the adapter for `sampleIndex = 0..N-1`
//! sequentially, reports every real completion through a progress callback and
//! finishes the manifest with counters, status and canonical hashes. It holds
//! no domain formulas and never interprets model events.

use std::time::{Instant, SystemTime};

use serde::Serialize;
use serde_json::json;
use worlds_core::abi::AbiContract;
use worlds_core::canonical::canonical_hash;
use worlds_core::error::{ErrorCode, WorldsError};
use worlds_core::manifest::{
    MANIFEST_KIND, ManifestExecution, ManifestExperiment, ManifestNoise, ManifestPack,
    ManifestRuntime, ManifestSeedPolicy, ManifestValidation, ManifestWorld, RunManifest,
    m0_warnings,
};
use worlds_core::records::{
    DiagnosticRecord, EventRecord, MetricsRecord, TrajectoryError, TrajectoryStatus,
};
use worlds_core::request::{
    MAX_INTERVENTIONS, RunRequest, resolve_trajectory_count, validate_request_id,
};
use worlds_core::seed::{SEED_POLICY_ID, SEED_POLICY_RULE, derive_trajectory_seed};
use worlds_core::status::{RunCounters, RunStatus};
use worlds_core::world::resolve_input;
use worlds_core::{ABI_VERSION, SCHEMA_VERSION, WORLDS_VERSION};
use worlds_probrel_adapter::{
    ADAPTER_VERSION, CompiledModel, ExecutionContext, PROBREL_COMMIT, PROBREL_VERSION,
    TrajectoryLimits,
};
use worlds_store::{LoadedPack, RunFiles, RunStore};

/// Name of the M0 execution strategy, stored in the manifest.
pub const RUNNER_KIND: &str = "sequential";

/// A real progress fact. Emitted only when it actually happened.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProgressEvent {
    RunStarted {
        counters: RunCounters,
    },
    TrajectoryCompleted {
        #[serde(rename = "sampleIndex")]
        sample_index: u32,
        counters: RunCounters,
    },
    TrajectoryFailed {
        #[serde(rename = "sampleIndex")]
        sample_index: u32,
        counters: RunCounters,
        error: TrajectoryError,
    },
    RunCompleted {
        status: RunStatus,
        counters: RunCounters,
    },
    RunFailed {
        status: RunStatus,
        counters: RunCounters,
        error: WorldsError,
    },
}

pub fn now_rfc3339() -> String {
    humantime::format_rfc3339_millis(SystemTime::now()).to_string()
}

fn contract(pack: &LoadedPack) -> AbiContract {
    AbiContract {
        declared_metrics: pack.manifest.metric_ids(),
        required_metrics: pack.experiment.metric_ids.clone(),
        declared_event_kinds: pack.manifest.event_kinds(),
        horizon_ticks: pack.experiment.horizon_ticks,
        max_events: pack.experiment.execution.max_events_per_trajectory,
    }
}

fn compile(pack: &LoadedPack) -> Result<CompiledModel, WorldsError> {
    CompiledModel::compile(
        &pack.model_source,
        &pack.manifest.model.file,
        &pack.manifest.model.entrypoint,
    )
    .map_err(|e| {
        let mut err = WorldsError::new(e.code, e.message);
        if let Ok(diags) = serde_json::to_value(&e.diagnostics) {
            err = err.with_detail("probrelDiagnostics", diags);
        }
        err
    })
}

/// Pack check (specification § 9.3): the model compiles, the entrypoint
/// matches the ABI, the base input fits the input type and a smoke trajectory
/// returns every metric declared in `pack.json`.
pub fn check_pack(pack: &LoadedPack) -> Result<(), WorldsError> {
    let model = compile(pack)?;
    model
        .check_input(&pack.base_world.input)
        .map_err(|e| WorldsError::new(e.code, e.message).at("/input"))?;
    let mut smoke = contract(pack);
    smoke.required_metrics = pack.manifest.metric_ids();
    let seed = derive_trajectory_seed("pack-check", 0, "pack-check", &pack.compute_hash)?;
    let run = model.run_trajectory(
        &pack.base_world.input,
        ExecutionContext {
            sample_index: 0,
            horizon_ticks: pack.experiment.horizon_ticks,
        },
        seed,
        TrajectoryLimits {
            max_fuel: pack.experiment.execution.max_fuel_per_trajectory,
        },
        &smoke,
    );
    run.outcome
        .map(|_| ())
        .map_err(|e| WorldsError::new(e.code, format!("smoke trajectory failed: {}", e.message)))
}

/// Validates `request` against `pack` and builds the initial `queued`
/// manifest. Nothing is written.
pub fn prepare_run(
    pack: &LoadedPack,
    request: &RunRequest,
    run_id: &str,
    created_at: &str,
) -> Result<RunManifest, WorldsError> {
    validate_request_id(&request.request_id)?;
    let exp = &pack.experiment;
    if request.experiment_id != exp.id {
        return Err(WorldsError::new(
            ErrorCode::W0001,
            format!(
                "experiment `{}` is not the default experiment of pack `{}`",
                request.experiment_id, pack.manifest.id
            ),
        )
        .at("/experimentId"));
    }
    if request.experiment_revision_hash != pack.experiment_revision_hash {
        return Err(WorldsError::new(
            ErrorCode::W0002,
            "experimentRevisionHash does not match the current experiment revision",
        )
        .at("/experimentRevisionHash")
        .with_detail("current", pack.experiment_revision_hash.clone()));
    }
    if request.interventions.len() > MAX_INTERVENTIONS {
        return Err(WorldsError::new(
            ErrorCode::W0102,
            format!("at most {MAX_INTERVENTIONS} interventions"),
        )
        .at("/interventions"));
    }
    let resolved = resolve_input(&pack.manifest, &pack.base_world, &request.interventions)?;
    let n = resolve_trajectory_count(request.trajectory_count, exp)?;
    let request_hash = canonical_hash(request)?;
    let runtime = ManifestRuntime {
        worlds_version: WORLDS_VERSION.into(),
        adapter_version: ADAPTER_VERSION.into(),
        abi_version: ABI_VERSION.into(),
        probrel_version: PROBREL_VERSION.into(),
        probrel_commit: PROBREL_COMMIT.into(),
        os: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
    };
    let execution = ManifestExecution {
        requested_trajectories: n,
        horizon_ticks: exp.horizon_ticks,
        runner: RUNNER_KIND.into(),
        max_fuel_per_trajectory: exp.execution.max_fuel_per_trajectory,
        max_events_per_trajectory: exp.execution.max_events_per_trajectory,
    };
    let compute_revision_hash = canonical_hash(&json!({
        "computeHash": pack.compute_hash,
        "experimentRevisionHash": pack.experiment_revision_hash,
        "worlds": [{"id": resolved.world_id, "resolvedHash": resolved.resolved_hash}],
        "trajectoryCount": n,
        "seedPolicy": SEED_POLICY_ID,
        "namespace": exp.noise.namespace,
        "abiVersion": ABI_VERSION,
        "adapterVersion": ADAPTER_VERSION,
        "probrelCommit": PROBREL_COMMIT,
        "maxFuelPerTrajectory": exp.execution.max_fuel_per_trajectory,
        "maxEventsPerTrajectory": exp.execution.max_events_per_trajectory,
    }))?;
    Ok(RunManifest {
        schema_version: SCHEMA_VERSION.into(),
        kind: MANIFEST_KIND.into(),
        run_id: run_id.into(),
        request_id: request.request_id.clone(),
        request_hash,
        created_at: created_at.into(),
        finished_at: None,
        status: RunStatus::Queued,
        counters: RunCounters::new(n),
        error: None,
        pack: ManifestPack {
            id: pack.manifest.id.clone(),
            version: pack.manifest.version.clone(),
            compute_hash: pack.compute_hash.clone(),
            distribution_hash: pack.distribution_hash.clone(),
            model_file: pack.manifest.model.file.clone(),
            model_source_hash: pack.model_source_hash.clone(),
            entrypoint: pack.manifest.model.entrypoint.clone(),
            abi_version: pack.manifest.model.abi_version.clone(),
        },
        experiment: ManifestExperiment {
            id: exp.id.clone(),
            revision_hash: pack.experiment_revision_hash.clone(),
            base_world_id: exp.base_world_id.clone(),
            world_ids: exp.world_ids.clone(),
            metric_ids: exp.metric_ids.clone(),
        },
        worlds: vec![ManifestWorld {
            id: resolved.world_id,
            resolved_hash: resolved.resolved_hash,
            input: resolved.input,
        }],
        interventions: request.interventions.clone(),
        compute_revision_hash,
        noise: ManifestNoise {
            mode: exp.noise.mode.clone(),
            namespace: exp.noise.namespace.clone(),
        },
        seed_policy: ManifestSeedPolicy {
            id: SEED_POLICY_ID.into(),
            rule: SEED_POLICY_RULE.into(),
        },
        execution,
        runtime,
        results: None,
        validation: ManifestValidation {
            status: pack.validation.status,
            document_hash: pack.validation_hash.clone(),
        },
        warnings: m0_warnings(),
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Ends a run as `failed` with `error`, writing whatever manifest it can.
fn fail_run(
    store: &RunStore,
    mut manifest: RunManifest,
    error: WorldsError,
    on_progress: &mut dyn FnMut(&ProgressEvent),
) -> RunManifest {
    manifest.status = RunStatus::Failed;
    manifest.finished_at = Some(now_rfc3339());
    manifest.error = Some(error.clone());
    if let Err(write_error) = store.write_manifest(&manifest) {
        manifest.error = Some(write_error);
    }
    on_progress(&ProgressEvent::RunFailed {
        status: RunStatus::Failed,
        counters: manifest.counters,
        error: manifest.error.clone().unwrap_or(error),
    });
    manifest
}

/// Executes a prepared run whose directory already exists (`RunStore::create`).
/// Returns the terminal manifest, which is also on disk.
pub fn execute_run(
    store: &RunStore,
    pack: &LoadedPack,
    mut manifest: RunManifest,
    on_progress: &mut dyn FnMut(&ProgressEvent),
) -> RunManifest {
    manifest.status = RunStatus::Running;
    if let Err(e) = store.write_manifest(&manifest) {
        return fail_run(store, manifest, e, on_progress);
    }
    on_progress(&ProgressEvent::RunStarted {
        counters: manifest.counters,
    });

    let model = match compile(pack) {
        Ok(m) => m,
        Err(e) => return fail_run(store, manifest, e, on_progress),
    };
    let contract = contract(pack);
    let world = manifest.worlds[0].clone();
    let limits = TrajectoryLimits {
        max_fuel: manifest.execution.max_fuel_per_trajectory,
    };
    let n = manifest.execution.requested_trajectories;
    let mut files = RunFiles {
        metrics: Vec::with_capacity(n as usize),
        events: Vec::new(),
        diagnostics: Vec::with_capacity(n as usize),
    };

    for sample_index in 0..n {
        let seed = match derive_trajectory_seed(
            &manifest.noise.namespace,
            sample_index,
            &world.resolved_hash,
            &manifest.pack.compute_hash,
        ) {
            Ok(s) => s,
            Err(e) => return fail_run(store, manifest, e, on_progress),
        };
        let started = Instant::now();
        let run = model.run_trajectory(
            &world.input,
            ExecutionContext {
                sample_index,
                horizon_ticks: manifest.execution.horizon_ticks,
            },
            seed,
            limits,
            &contract,
        );
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let (status, error) = match run.outcome {
            Ok(result) => {
                let event_count = u32::try_from(result.events.len()).unwrap_or(u32::MAX);
                files.events.extend(
                    result
                        .events
                        .iter()
                        .map(|e| EventRecord::from_model(&world.id, sample_index, e)),
                );
                files.metrics.push(MetricsRecord {
                    world_id: world.id.clone(),
                    sample_index,
                    status: TrajectoryStatus::Success,
                    metrics: result.metrics,
                    event_count,
                    error_code: None,
                });
                (TrajectoryStatus::Success, None)
            }
            Err(error) => {
                files.metrics.push(MetricsRecord {
                    world_id: world.id.clone(),
                    sample_index,
                    status: TrajectoryStatus::Failed,
                    metrics: Default::default(),
                    event_count: 0,
                    error_code: Some(error.code),
                });
                (TrajectoryStatus::Failed, Some(error))
            }
        };
        files.diagnostics.push(DiagnosticRecord {
            world_id: world.id.clone(),
            sample_index,
            status,
            duration_ms,
            fuel_consumed: run.fuel_consumed,
            max_fuel: limits.max_fuel,
            seed_hex: hex(&seed),
            error: error.clone(),
        });
        let counted = match status {
            TrajectoryStatus::Success => manifest.counters.record_success(),
            TrajectoryStatus::Failed => manifest.counters.record_failure(),
        };
        if let Err(e) = counted {
            return fail_run(store, manifest, e, on_progress);
        }
        let event = match error {
            None => ProgressEvent::TrajectoryCompleted {
                sample_index,
                counters: manifest.counters,
            },
            Some(error) => ProgressEvent::TrajectoryFailed {
                sample_index,
                counters: manifest.counters,
                error,
            },
        };
        on_progress(&event);
    }

    let status = match manifest.counters.terminal_status() {
        Ok(s) => s,
        Err(e) => return fail_run(store, manifest, e, on_progress),
    };
    match store.write_results(&manifest.run_id, files) {
        Ok(results) => manifest.results = Some(results),
        Err(e) => return fail_run(store, manifest, e, on_progress),
    }
    manifest.status = status;
    manifest.finished_at = Some(now_rfc3339());
    if status == RunStatus::Failed {
        manifest.error = Some(WorldsError::new(
            ErrorCode::W0301,
            "every trajectory failed; see diagnostics.jsonl",
        ));
    }
    if let Err(e) = store.write_manifest(&manifest) {
        manifest.results = None;
        return fail_run(store, manifest, e, on_progress);
    }
    let event = match &manifest.error {
        Some(error) => ProgressEvent::RunFailed {
            status,
            counters: manifest.counters,
            error: error.clone(),
        },
        None => ProgressEvent::RunCompleted {
            status,
            counters: manifest.counters,
        },
    };
    on_progress(&event);
    manifest
}
