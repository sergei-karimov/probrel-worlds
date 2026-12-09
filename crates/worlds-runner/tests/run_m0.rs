//! Runner + storage integration tests with the real Probrel runtime.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::json;
use worlds_core::error::ErrorCode;
use worlds_core::manifest::RunManifest;
use worlds_core::records::TrajectoryStatus;
use worlds_core::request::RunRequest;
use worlds_core::status::RunStatus;
use worlds_core::world::Intervention;
use worlds_runner::{ProgressEvent, check_pack, execute_run, prepare_run};
use worlds_store::{LoadedPack, RunStore};

fn repo_pack() -> LoadedPack {
    LoadedPack::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs/m0-cyberfork"))
        .unwrap()
}

fn flaky_pack() -> LoadedPack {
    LoadedPack::load(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/packs/m0-flaky"),
    )
    .unwrap()
}

fn request(
    pack: &LoadedPack,
    request_id: &str,
    n: Option<u32>,
    interventions: Vec<Intervention>,
) -> RunRequest {
    RunRequest {
        request_id: request_id.into(),
        experiment_id: pack.experiment.id.clone(),
        experiment_revision_hash: pack.experiment_revision_hash.clone(),
        trajectory_count: n,
        interventions,
    }
}

fn set(path: &str, value: serde_json::Value) -> Intervention {
    Intervention {
        op: "set".into(),
        path: path.into(),
        value,
        description: None,
    }
}

fn run(store: &RunStore, pack: &LoadedPack, req: &RunRequest) -> (RunManifest, Vec<ProgressEvent>) {
    let run_id = ulid::Ulid::new().to_string();
    let manifest = prepare_run(pack, req, &run_id, "2026-12-07T00:00:00.000Z").unwrap();
    store.create(&manifest).unwrap();
    let mut events = Vec::new();
    let done = execute_run(store, pack, manifest, &mut |e| events.push(e.clone()));
    (done, events)
}

fn workspace() -> (tempfile::TempDir, RunStore) {
    let tmp = tempfile::tempdir().unwrap();
    let store = RunStore::open(tmp.path()).unwrap();
    (tmp, store)
}

fn run_dir(tmp: &Path, run_id: &str) -> PathBuf {
    tmp.join("runs").join(run_id)
}

#[test]
fn m0_pack_passes_pack_check() {
    check_pack(&repo_pack()).unwrap();
}

#[test]
fn run_executes_n_real_trajectories_with_correct_counters_and_files() {
    let (tmp, store) = workspace();
    let pack = repo_pack();
    let (m, progress) = run(&store, &pack, &request(&pack, "req-n", Some(12), vec![]));

    assert_eq!(m.status, RunStatus::Completed);
    assert_eq!(
        (m.counters.total, m.counters.succeeded, m.counters.failed),
        (12, 12, 0)
    );
    let results = m.results.as_ref().unwrap();
    assert_eq!(results.metrics_records, 12);
    assert_eq!(results.diagnostics_records, 12);

    // Progress is one fact per real completion, in order, and monotonic.
    assert!(matches!(
        progress.first(),
        Some(ProgressEvent::RunStarted { .. })
    ));
    assert!(matches!(
        progress.last(),
        Some(ProgressEvent::RunCompleted {
            status: RunStatus::Completed,
            ..
        })
    ));
    let finished: Vec<u32> = progress
        .iter()
        .filter_map(|e| match e {
            ProgressEvent::TrajectoryCompleted { counters, .. } => Some(counters.finished()),
            _ => None,
        })
        .collect();
    assert_eq!(finished, (1..=12).collect::<Vec<_>>());

    let dir = run_dir(tmp.path(), &m.run_id);
    for f in [
        "manifest.json",
        "metrics.jsonl",
        "events.jsonl",
        "diagnostics.jsonl",
    ] {
        assert!(dir.join(f).is_file(), "{f} exists");
    }
    let stored = store.load(&m.run_id).unwrap();
    let event_total: u32 = stored.metrics.iter().map(|r| r.event_count).sum();
    assert_eq!(event_total as usize, stored.events.len());
    let indices: Vec<u32> = stored.metrics.iter().map(|r| r.sample_index).collect();
    assert_eq!(indices, (0..12).collect::<Vec<_>>());

    // Computational files carry no operational fields.
    let metrics_text = fs::read_to_string(dir.join("metrics.jsonl")).unwrap();
    let events_text = fs::read_to_string(dir.join("events.jsonl")).unwrap();
    for forbidden in [
        "runId",
        "createdAt",
        "durationMs",
        tmp.path().to_str().unwrap(),
    ] {
        assert!(!metrics_text.contains(forbidden), "{forbidden} in metrics");
        assert!(!events_text.contains(forbidden), "{forbidden} in events");
    }
    let diagnostics = fs::read_to_string(dir.join("diagnostics.jsonl")).unwrap();
    assert!(diagnostics.contains("durationMs"));
}

#[test]
fn run_is_readable_after_reopening_the_workspace() {
    let (tmp, store) = workspace();
    let pack = repo_pack();
    let (m, _) = run(
        &store,
        &pack,
        &request(&pack, "req-reopen", Some(10), vec![]),
    );
    let first = store.load(&m.run_id).unwrap();
    drop(store);

    let reopened = RunStore::open(tmp.path()).unwrap();
    let again = reopened.load(&m.run_id).unwrap();
    assert_eq!(again.manifest, first.manifest);
    assert_eq!(again.metrics, first.metrics);
    assert_eq!(again.events, first.events);
    assert_eq!(reopened.list().unwrap().len(), 1);
}

#[test]
fn identical_runs_have_identical_hashes_with_different_run_ids() {
    let (_tmp, store) = workspace();
    let pack = repo_pack();
    let (a, _) = run(&store, &pack, &request(&pack, "req-a", Some(15), vec![]));
    let (b, _) = run(&store, &pack, &request(&pack, "req-b", Some(15), vec![]));
    assert_ne!(a.run_id, b.run_id);
    let (ra, rb) = (a.results.unwrap(), b.results.unwrap());
    assert_eq!(ra.metrics_hash, rb.metrics_hash);
    assert_eq!(ra.events_hash, rb.events_hash);
    assert_eq!(a.compute_revision_hash, b.compute_revision_hash);
}

#[test]
fn parameter_reaches_manifest_and_changes_computation() {
    let (_tmp, store) = workspace();
    let pack = repo_pack();
    let (base, _) = run(&store, &pack, &request(&pack, "req-base", Some(10), vec![]));
    let (changed, _) = run(
        &store,
        &pack,
        &request(
            &pack,
            "req-low",
            Some(10),
            vec![set("/company/protection_score", json!(0.1))],
        ),
    );
    assert_eq!(
        changed.worlds[0].input["company"]["protection_score"],
        json!(0.1)
    );
    assert_eq!(
        base.worlds[0].input["company"]["protection_score"],
        json!(0.7)
    );
    assert_ne!(
        changed.worlds[0].resolved_hash,
        base.worlds[0].resolved_hash
    );
    assert_ne!(
        changed.results.unwrap().metrics_hash,
        base.results.unwrap().metrics_hash
    );
    assert_eq!(changed.interventions.len(), 1);
}

#[test]
fn failed_trajectories_are_kept_and_counted_not_zeroed() {
    let (tmp, store) = workspace();
    let pack = flaky_pack();
    check_pack(&pack).unwrap();
    let (m, progress) = run(&store, &pack, &request(&pack, "req-flaky", Some(6), vec![]));

    assert_eq!(m.status, RunStatus::CompletedWithErrors);
    assert_eq!((m.counters.succeeded, m.counters.failed), (4, 2));
    let failures = progress
        .iter()
        .filter(|e| matches!(e, ProgressEvent::TrajectoryFailed { .. }))
        .count();
    assert_eq!(failures, 2);

    let stored = store.load(&m.run_id).unwrap();
    for r in &stored.metrics {
        if r.sample_index % 3 == 1 {
            assert_eq!(r.status, TrajectoryStatus::Failed);
            assert!(r.metrics.is_empty(), "no substituted metric");
            assert_eq!(r.error_code, Some(ErrorCode::W0301));
        } else {
            assert_eq!(r.status, TrajectoryStatus::Success);
            assert!(r.metrics["x"] > 0.0);
        }
    }
    assert!(stored.events.iter().all(|e| e.sample_index % 3 != 1));
    let diagnostics =
        fs::read_to_string(run_dir(tmp.path(), &m.run_id).join("diagnostics.jsonl")).unwrap();
    assert_eq!(diagnostics.matches("\"P0506\"").count(), 2);
}

#[test]
fn corrupted_results_are_a_storage_error_not_an_empty_success() {
    let (tmp, store) = workspace();
    let pack = repo_pack();
    let (m, _) = run(
        &store,
        &pack,
        &request(&pack, "req-corrupt", Some(10), vec![]),
    );
    let path = run_dir(tmp.path(), &m.run_id).join("metrics.jsonl");
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, text.replacen("\"success\"", "\"failed\"", 1)).unwrap();
    assert_eq!(store.load(&m.run_id).unwrap_err().code, ErrorCode::W0400);

    fs::write(&path, "").unwrap();
    assert_eq!(store.load(&m.run_id).unwrap_err().code, ErrorCode::W0400);
}

#[test]
fn unfinished_run_is_not_presented_as_complete() {
    let (_tmp, store) = workspace();
    let pack = repo_pack();
    let manifest = prepare_run(
        &pack,
        &request(&pack, "req-q", Some(10), vec![]),
        &ulid::Ulid::new().to_string(),
        "t",
    )
    .unwrap();
    store.create(&manifest).unwrap();
    assert_eq!(
        store.load(&manifest.run_id).unwrap_err().code,
        ErrorCode::W0400
    );
}

#[test]
fn finished_run_cannot_be_overwritten() {
    let (_tmp, store) = workspace();
    let pack = repo_pack();
    let (m, _) = run(&store, &pack, &request(&pack, "req-imm", Some(10), vec![]));
    assert!(store.create(&m).is_err());
    assert!(store.write_manifest(&m).is_err());
}

#[test]
fn prepare_rejects_invalid_requests_before_running() {
    let pack = repo_pack();
    let id = ulid::Ulid::new().to_string();

    let mut stale = request(&pack, "r", None, vec![]);
    stale.experiment_revision_hash = "blake3:00".into();
    assert_eq!(
        prepare_run(&pack, &stale, &id, "t").unwrap_err().code,
        ErrorCode::W0002
    );

    let too_many = request(&pack, "r", Some(5001), vec![]);
    assert_eq!(
        prepare_run(&pack, &too_many, &id, "t").unwrap_err().code,
        ErrorCode::W0101
    );

    let bad_param = request(
        &pack,
        "r",
        None,
        vec![set("/company/protection_score", json!(-0.1))],
    );
    assert_eq!(
        prepare_run(&pack, &bad_param, &id, "t").unwrap_err().code,
        ErrorCode::W0101
    );

    let ok = prepare_run(&pack, &request(&pack, "r", None, vec![]), &id, "t").unwrap();
    assert_eq!(ok.status, RunStatus::Queued);
    assert_eq!(
        ok.execution.requested_trajectories, 200,
        "default N from the experiment"
    );
}
