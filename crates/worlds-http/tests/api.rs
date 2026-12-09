//! API integration tests: the real router, runner and Probrel runtime.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use worlds_http::{AppState, Config, router};

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

struct TestServer {
    _tmp: tempfile::TempDir,
    workspace: PathBuf,
    packs: PathBuf,
    app: Router,
}

fn server() -> TestServer {
    let tmp = tempfile::tempdir().unwrap();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let packs = tmp.path().join("packs");
    copy_dir(
        &root.join("packs/m0-cyberfork"),
        &packs.join("m0-cyberfork"),
    );
    copy_dir(
        &root.join("crates/worlds-runner/tests/fixtures/packs/m0-flaky"),
        &packs.join("m0-flaky"),
    );
    let workspace = tmp.path().join("ws");
    let app = start(&workspace, &packs);
    TestServer {
        _tmp: tmp,
        workspace,
        packs,
        app,
    }
}

fn start(workspace: &Path, packs: &Path) -> Router {
    let config = Config {
        workspace: workspace.to_path_buf(),
        packs_dir: packs.to_path_buf(),
        studio_dir: None,
    };
    let state = AppState::start(&config).unwrap();
    assert!(state.pack_errors().is_empty(), "{:?}", state.pack_errors());
    router(state, None)
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<String>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    if body.is_some() {
        req = req.header("content-type", "application/json");
    }
    let res = app
        .clone()
        .oneshot(
            req.body(body.map(Body::from).unwrap_or_else(Body::empty))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

async fn get(app: &Router, uri: &str) -> (StatusCode, Value) {
    call(app, "GET", uri, None).await
}

async fn post(app: &Router, uri: &str, body: Value) -> (StatusCode, Value) {
    call(app, "POST", uri, Some(body.to_string())).await
}

async fn pack(app: &Router, id: &str) -> Value {
    let (status, p) = get(app, &format!("/api/v0.1/packs/{id}")).await;
    assert_eq!(status, StatusCode::OK);
    p
}

fn run_body(pack: &Value, request_id: &str, n: u32, interventions: Value) -> Value {
    json!({
        "requestId": request_id,
        "experimentId": pack["defaultExperiment"]["id"],
        "experimentRevisionHash": pack["defaultExperiment"]["revisionHash"],
        "trajectoryCount": n,
        "interventions": interventions,
    })
}

async fn wait_terminal(app: &Router, run_id: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let (status, run) = get(app, &format!("/api/v0.1/runs/{run_id}")).await;
        assert_eq!(status, StatusCode::OK);
        let s = run["status"].as_str().unwrap().to_string();
        if ["completed", "completed_with_errors", "failed"].contains(&s.as_str()) {
            return run;
        }
        assert!(Instant::now() < deadline, "run did not finish");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn assert_error(body: &Value, code: &str) {
    assert_eq!(body["error"]["code"], code, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .is_some_and(|m| !m.is_empty())
    );
}

#[tokio::test]
async fn lists_packs_with_validation_status() {
    let s = server();
    let (status, body) = get(&s.app, "/api/v0.1/packs").await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<&str> = body["packs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["m0-cyberfork", "m0-flaky"]);
    let p = pack(&s.app, "m0-cyberfork").await;
    assert_eq!(p["validation"]["status"], "synthetic");
    assert_eq!(p["parameters"][0]["path"], "/company/protection_score");
    assert!(
        p["defaultExperiment"]["revisionHash"]
            .as_str()
            .unwrap()
            .starts_with("blake3:")
    );
    let (status, body) = get(&s.app, "/api/v0.1/packs/nope").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_error(&body, "API_NOT_FOUND");
}

#[tokio::test]
async fn full_run_lifecycle_with_real_results() {
    let s = server();
    let p = pack(&s.app, "m0-cyberfork").await;
    let body = run_body(
        &p,
        "req-life",
        12,
        json!([{"op": "set", "path": "/company/protection_score", "value": 0.3}]),
    );
    let (status, accepted) = post(&s.app, "/api/v0.1/runs", body).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{accepted}");
    assert_eq!(accepted["status"], "queued");
    let run_id = accepted["runId"].as_str().unwrap().to_string();

    let run = wait_terminal(&s.app, &run_id).await;
    assert_eq!(run["status"], "completed");
    assert_eq!(
        run["counters"],
        json!({"total": 12, "succeeded": 12, "failed": 0})
    );
    assert_eq!(run["integrity"]["ok"], true);

    let (status, metrics) = get(&s.app, &format!("/api/v0.1/runs/{run_id}/metrics")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        metrics["denominator"],
        json!({"requested": 12, "succeeded": 12, "failed": 0})
    );
    let records = metrics["records"].as_array().unwrap();
    assert_eq!(records.len(), 12);
    assert!(
        records
            .iter()
            .all(|r| r["metrics"]["annual_loss"].is_number())
    );

    let (status, page) = get(
        &s.app,
        &format!("/api/v0.1/runs/{run_id}/metrics?offset=10&limit=5"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["records"].as_array().unwrap().len(), 2);

    let with_events = records
        .iter()
        .find(|r| r["eventCount"].as_u64().unwrap() > 0)
        .unwrap();
    let k = with_events["sampleIndex"].as_u64().unwrap();
    let (status, events) = get(
        &s.app,
        &format!("/api/v0.1/runs/{run_id}/events?sampleIndex={k}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        events["events"].as_array().unwrap().len() as u64,
        with_events["eventCount"].as_u64().unwrap()
    );
    assert_eq!(events["complete"], true);

    let (status, manifest) = get(&s.app, &format!("/api/v0.1/runs/{run_id}/manifest")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        manifest["worlds"][0]["input"]["company"]["protection_score"],
        json!(0.3)
    );
    assert_eq!(manifest["execution"]["requestedTrajectories"], 12);
    assert_eq!(
        manifest["runtime"]["probrelCommit"],
        "909710c841fd6ab39d74e1ee925ab89c706cd8c0"
    );
    assert_eq!(manifest["seedPolicy"]["id"], "worlds-m0-seed-v1");
    assert_eq!(manifest["noise"]["mode"], "empty");

    let (status, list) = get(&s.app, "/api/v0.1/runs").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["runs"][0]["runId"], run_id.as_str());

    let (status, missing) = get(
        &s.app,
        &format!("/api/v0.1/runs/{run_id}/events?sampleIndex=99"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_error(&missing, "API_NOT_FOUND");
}

#[tokio::test]
async fn sse_stream_reports_real_progress_once_each() {
    let s = server();
    let p = pack(&s.app, "m0-cyberfork").await;
    let (_, accepted) = post(
        &s.app,
        "/api/v0.1/runs",
        run_body(&p, "req-sse", 10, json!([])),
    )
    .await;
    let run_id = accepted["runId"].as_str().unwrap().to_string();

    let res = s
        .app
        .clone()
        .oneshot(
            Request::get(format!("/api/v0.1/runs/{run_id}/stream"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let mut body = res.into_body();
    let mut text = String::new();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !text.contains("event: run_completed") && !text.contains("event: run_failed") {
        let frame = tokio::time::timeout_at(deadline.into(), body.frame())
            .await
            .expect("terminal event in time");
        match frame {
            Some(Ok(f)) => {
                if let Some(d) = f.data_ref() {
                    text.push_str(std::str::from_utf8(d).unwrap());
                }
            }
            _ => break,
        }
    }
    let data: Vec<Value> = text
        .lines()
        .filter_map(|l| l.strip_prefix("data: "))
        .filter(|d| *d != "{}")
        .map(|d| serde_json::from_str(d).unwrap())
        .collect();
    let sequences: Vec<u64> = data
        .iter()
        .map(|d| d["sequence"].as_u64().unwrap())
        .collect();
    assert_eq!(
        sequences,
        (1..=sequences.len() as u64).collect::<Vec<_>>(),
        "monotonic, no gaps"
    );
    let types: Vec<&str> = data.iter().map(|d| d["type"].as_str().unwrap()).collect();
    assert_eq!(types.first(), Some(&"run_started"));
    assert_eq!(
        types
            .iter()
            .filter(|t| **t == "trajectory_completed")
            .count(),
        10
    );
    assert_eq!(
        types
            .iter()
            .filter(|t| t.starts_with("run_") && **t != "run_started")
            .count(),
        1
    );
    assert_eq!(data.last().unwrap()["counters"]["succeeded"], 10);

    // Reconnect with Last-Event-ID: only later events are sent.
    let res = s
        .app
        .clone()
        .oneshot(
            Request::get(format!("/api/v0.1/runs/{run_id}/stream"))
                .header("last-event-id", "5")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let text =
        String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    let ids: Vec<u64> = text
        .lines()
        .filter_map(|l| l.strip_prefix("id: "))
        .map(|i| i.parse().unwrap())
        .collect();
    assert_eq!(ids.first(), Some(&6));
    assert_eq!(*ids.last().unwrap(), *sequences.last().unwrap());
}

#[tokio::test]
async fn request_id_is_idempotent_and_conflicts_are_rejected() {
    let s = server();
    let p = pack(&s.app, "m0-cyberfork").await;
    let body = run_body(&p, "req-idem", 10, json!([]));
    let (s1, a) = post(&s.app, "/api/v0.1/runs", body.clone()).await;
    let (s2, b) = post(&s.app, "/api/v0.1/runs", body).await;
    assert_eq!((s1, s2), (StatusCode::ACCEPTED, StatusCode::OK));
    assert_eq!(a["runId"], b["runId"]);
    assert_eq!(b["duplicate"], true);
    let (s3, c) = post(
        &s.app,
        "/api/v0.1/runs",
        run_body(&p, "req-idem", 11, json!([])),
    )
    .await;
    assert_eq!(s3, StatusCode::CONFLICT);
    assert_error(&c, "API_REQUEST_CONFLICT");
    wait_terminal(&s.app, a["runId"].as_str().unwrap()).await;
}

#[tokio::test]
async fn invalid_requests_are_rejected_before_any_run_exists() {
    let s = server();
    let p = pack(&s.app, "m0-cyberfork").await;
    let cases = [
        (
            run_body(
                &p,
                "r1",
                10,
                json!([{"op": "set", "path": "/company/protection_score", "value": 1.5}]),
            ),
            StatusCode::UNPROCESSABLE_ENTITY,
            "W0101",
        ),
        (
            run_body(
                &p,
                "r2",
                10,
                json!([{"op": "set", "path": "/company/country", "value": "FI"}]),
            ),
            StatusCode::UNPROCESSABLE_ENTITY,
            "W0101",
        ),
        (
            run_body(
                &p,
                "r3",
                10,
                json!([{"op": "delete", "path": "/company/protection_score", "value": 0}]),
            ),
            StatusCode::UNPROCESSABLE_ENTITY,
            "W0102",
        ),
        (
            run_body(&p, "r4", 0, json!([])),
            StatusCode::UNPROCESSABLE_ENTITY,
            "W0101",
        ),
        (
            run_body(&p, "r5", 5001, json!([])),
            StatusCode::UNPROCESSABLE_ENTITY,
            "W0101",
        ),
        (
            {
                let mut b = run_body(&p, "r6", 10, json!([]));
                b["experimentRevisionHash"] = json!("blake3:stale");
                b
            },
            StatusCode::CONFLICT,
            "W0002",
        ),
        (
            {
                let mut b = run_body(&p, "r7", 10, json!([]));
                b["seed"] = json!(42);
                b
            },
            StatusCode::BAD_REQUEST,
            "W0001",
        ),
        (
            {
                let mut b = run_body(&p, "r8", 10, json!([]));
                b["experimentId"] = json!("nope");
                b
            },
            StatusCode::UNPROCESSABLE_ENTITY,
            "W0001",
        ),
    ];
    for (body, status, code) in cases {
        let (got, err) = post(&s.app, "/api/v0.1/runs", body.clone()).await;
        assert_eq!(got, status, "{body} -> {err}");
        assert_error(&err, code);
    }
    let (status, err) = call(&s.app, "POST", "/api/v0.1/runs", Some("{not json".into())).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_error(&err, "W0001");
    let huge = json!({"requestId": "x".repeat(70_000)}).to_string();
    let (status, err) = call(&s.app, "POST", "/api/v0.1/runs", Some(huge)).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_error(&err, "API_PAYLOAD_TOO_LARGE");

    let (_, list) = get(&s.app, "/api/v0.1/runs").await;
    assert!(list["runs"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn failing_trajectories_are_reported_with_denominator_and_error() {
    let s = server();
    let p = pack(&s.app, "m0-flaky").await;
    let (_, accepted) = post(
        &s.app,
        "/api/v0.1/runs",
        run_body(&p, "req-flaky", 6, json!([])),
    )
    .await;
    let run_id = accepted["runId"].as_str().unwrap().to_string();
    let run = wait_terminal(&s.app, &run_id).await;
    assert_eq!(run["status"], "completed_with_errors");
    let (_, metrics) = get(&s.app, &format!("/api/v0.1/runs/{run_id}/metrics")).await;
    assert_eq!(
        metrics["denominator"],
        json!({"requested": 6, "succeeded": 4, "failed": 2})
    );
    let (_, events) = get(
        &s.app,
        &format!("/api/v0.1/runs/{run_id}/events?sampleIndex=1"),
    )
    .await;
    assert_eq!(events["trajectory"]["status"], "failed");
    assert_eq!(events["error"]["code"], "W0301");
    assert_eq!(events["error"]["probrelCode"], "P0506");
    assert_eq!(events["complete"], false);
    assert!(events["events"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn stored_run_is_served_after_restart_without_recomputation() {
    let s = server();
    let p = pack(&s.app, "m0-cyberfork").await;
    let (_, accepted) = post(
        &s.app,
        "/api/v0.1/runs",
        run_body(&p, "req-restart", 10, json!([])),
    )
    .await;
    let run_id = accepted["runId"].as_str().unwrap().to_string();
    let before = wait_terminal(&s.app, &run_id).await;
    let (_, metrics_before) = get(&s.app, &format!("/api/v0.1/runs/{run_id}/metrics")).await;

    // A new server process on the same workspace.
    let restarted = start(&s.workspace, &s.packs);
    let (status, after) = get(&restarted, &format!("/api/v0.1/runs/{run_id}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(after["live"], false);
    assert_eq!(after["status"], before["status"]);
    assert_eq!(after["results"], before["results"]);
    let (_, metrics_after) = get(&restarted, &format!("/api/v0.1/runs/{run_id}/metrics")).await;
    assert_eq!(metrics_after, metrics_before);

    // Same requestId after restart is still idempotent.
    let (status, again) = post(
        &restarted,
        "/api/v0.1/runs",
        run_body(&p, "req-restart", 10, json!([])),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again["runId"], run_id.as_str());

    // Stream of a stored run: one terminal event from the manifest.
    let res = restarted
        .clone()
        .oneshot(
            Request::get(format!("/api/v0.1/runs/{run_id}/stream"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let text =
        String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(text.contains("event: run_completed"));
    assert!(text.contains("stored_manifest"));
}

#[tokio::test]
async fn corrupted_run_is_reported_not_served_as_success() {
    let s = server();
    let p = pack(&s.app, "m0-cyberfork").await;
    let (_, accepted) = post(
        &s.app,
        "/api/v0.1/runs",
        run_body(&p, "req-corrupt", 10, json!([])),
    )
    .await;
    let run_id = accepted["runId"].as_str().unwrap().to_string();
    wait_terminal(&s.app, &run_id).await;
    let path = s.workspace.join("runs").join(&run_id).join("events.jsonl");
    fs::write(&path, "").unwrap();
    let (_, run) = get(&s.app, &format!("/api/v0.1/runs/{run_id}")).await;
    assert_eq!(run["integrity"]["ok"], false);
    assert_eq!(run["integrity"]["error"]["code"], "W0400");
    let (status, err) = get(&s.app, &format!("/api/v0.1/runs/{run_id}/metrics")).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_error(&err, "W0400");
}

#[tokio::test]
async fn invalid_run_ids_do_not_touch_the_filesystem() {
    let s = server();
    for uri in [
        "/api/v0.1/runs/..%2F..%2Fetc",
        "/api/v0.1/runs/not-a-ulid/manifest",
        "/api/v0.1/runs/01ARZ3NDEKTSV4RRFFQ69G5FAV",
    ] {
        let (status, body) = get(&s.app, uri).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
        assert_error(&body, "API_NOT_FOUND");
    }
}
