//! Local HTTP + SSE API of Probrel Worlds M0 (`/api/v0.1`).
//!
//! Handlers are thin: parse and check the request shape, call the store or
//! runner, serialize the answer or a stable JSON error. Runs execute on one
//! worker thread in submission order, so `queued` is a real state.

mod error;
mod jobs;
mod views;

use std::collections::{BTreeMap, HashMap};
use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, QueryRejection};
use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::ReceiverStream;
use tower_http::services::{ServeDir, ServeFile};
use worlds_core::error::WorldsError;
use worlds_core::request::RunRequest;
use worlds_core::status::RunStatus;
use worlds_runner::{check_pack, execute_run, now_rfc3339, prepare_run};
use worlds_store::{LoadedPack, RunStore, discover_packs, is_valid_run_id};

pub use error::ApiError;
use jobs::{Job, SseMessage};

/// Largest accepted request body.
pub const MAX_BODY_BYTES: usize = 64 * 1024;
/// Largest page of metrics records.
pub const MAX_PAGE: usize = 10_000;

/// Server configuration.
#[derive(Clone, Debug)]
pub struct Config {
    pub workspace: PathBuf,
    pub packs_dir: PathBuf,
    /// Built Studio (`apps/studio/dist`); `None` serves the API only.
    pub studio_dir: Option<PathBuf>,
}

struct QueuedRun {
    pack: Arc<LoadedPack>,
    manifest: worlds_core::manifest::RunManifest,
    job: Arc<Job>,
}

pub struct AppState {
    store: RunStore,
    packs: BTreeMap<String, Arc<LoadedPack>>,
    /// Packs that failed to load or check, by directory name. Never hidden.
    pack_errors: Vec<(String, WorldsError)>,
    jobs: Mutex<HashMap<String, Arc<Job>>>,
    /// `requestId` → (`runId`, request hash), rebuilt from manifests on start.
    requests: Mutex<HashMap<String, (String, String)>>,
    queue: Mutex<mpsc::Sender<QueuedRun>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl AppState {
    /// Opens the workspace, loads and checks packs, starts the worker.
    pub fn start(config: &Config) -> Result<Arc<AppState>, String> {
        let store = RunStore::open(&config.workspace).map_err(|e| e.to_string())?;
        let (loaded, failed) = discover_packs(&config.packs_dir);
        let mut packs = BTreeMap::new();
        let mut pack_errors: Vec<(String, WorldsError)> = failed
            .into_iter()
            .map(|(dir, e)| (dir_name(&dir), e))
            .collect();
        for pack in loaded {
            match check_pack(&pack) {
                Ok(()) => {
                    packs.insert(pack.manifest.id.clone(), Arc::new(pack));
                }
                Err(e) => pack_errors.push((dir_name(&pack.dir), e)),
            }
        }
        let mut requests = HashMap::new();
        for m in store
            .list()
            .map_err(|e| e.to_string())?
            .into_iter()
            .flatten()
        {
            requests.insert(
                m.request_id.clone(),
                (m.run_id.clone(), m.request_hash.clone()),
            );
        }
        let (tx, rx) = mpsc::channel::<QueuedRun>();
        let worker_store = store.clone();
        std::thread::Builder::new()
            .name("worlds-runner".into())
            .spawn(move || {
                for queued in rx {
                    let job = queued.job.clone();
                    execute_run(&worker_store, &queued.pack, queued.manifest, &mut |e| {
                        job.apply(e)
                    });
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Arc::new(AppState {
            store,
            packs,
            pack_errors,
            jobs: Mutex::new(HashMap::new()),
            requests: Mutex::new(requests),
            queue: Mutex::new(tx),
        }))
    }

    pub fn pack_errors(&self) -> &[(String, WorldsError)] {
        &self.pack_errors
    }

    pub fn pack_ids(&self) -> Vec<String> {
        self.packs.keys().cloned().collect()
    }

    fn job(&self, run_id: &str) -> Option<Arc<Job>> {
        lock(&self.jobs).get(run_id).cloned()
    }
}

fn dir_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The router: API under `/api/v0.1`, Studio static files elsewhere.
pub fn router(state: Arc<AppState>, studio_dir: Option<&Path>) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .route("/packs", get(list_packs))
        .route("/packs/{pack_id}", get(get_pack))
        .route("/runs", post(create_run).get(list_runs))
        .route("/runs/{run_id}", get(get_run))
        .route("/runs/{run_id}/stream", get(stream_run))
        .route("/runs/{run_id}/metrics", get(run_metrics))
        .route("/runs/{run_id}/events", get(run_events))
        .route("/runs/{run_id}/manifest", get(run_manifest))
        .fallback(|| async { ApiError::not_found("endpoint") });
    let app = Router::new().nest("/api/v0.1", api).with_state(state);
    match studio_dir {
        Some(dir) if dir.join("index.html").is_file() => app.fallback_service(
            ServeDir::new(dir).fallback(ServeFile::new(dir.join("index.html"))),
        ),
        _ => app.fallback(|| async {
            (
                StatusCode::NOT_FOUND,
                "Studio is not built. Run `npm --prefix apps/studio run build` and restart, or use the API under /api/v0.1.",
            )
        }),
    }
}

async fn health() -> Json<Value> {
    Json(json!({
        "status": "ok",
        "worldsVersion": worlds_core::WORLDS_VERSION,
        "abiVersion": worlds_core::ABI_VERSION,
    }))
}

async fn list_packs(State(s): State<Arc<AppState>>) -> Json<Value> {
    let packs: Vec<Value> = s.packs.values().map(|p| views::pack_summary(p)).collect();
    let unavailable: Vec<Value> = s
        .pack_errors
        .iter()
        .map(|(dir, e)| json!({"directory": dir, "error": e}))
        .collect();
    Json(json!({"packs": packs, "unavailable": unavailable}))
}

async fn get_pack(
    State(s): State<Arc<AppState>>,
    UrlPath(pack_id): UrlPath<String>,
) -> Result<Json<Value>, ApiError> {
    let pack = s
        .packs
        .get(&pack_id)
        .ok_or_else(|| ApiError::not_found("pack"))?;
    Ok(Json(views::pack_detail(pack)))
}

async fn create_run(
    State(s): State<Arc<AppState>>,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, ApiError> {
    let body =
        body.map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, "API_BAD_REQUEST", e.body_text()))?;
    if body.len() > MAX_BODY_BYTES {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "API_PAYLOAD_TOO_LARGE",
            format!("request body exceeds {MAX_BODY_BYTES} bytes"),
        ));
    }
    let request: RunRequest = serde_json::from_slice(&body).map_err(|e| {
        ApiError::new(
            StatusCode::BAD_REQUEST,
            "W0001",
            format!("invalid run request: {e}"),
        )
    })?;
    let pack = s
        .packs
        .values()
        .find(|p| p.experiment.id == request.experiment_id)
        .cloned()
        .ok_or_else(|| {
            let mut e = ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "W0001",
                format!("unknown experiment `{}`", request.experiment_id),
            );
            e.path = Some("/experimentId".into());
            e
        })?;

    // Holding the request index across create makes requestId idempotent.
    let mut requests = lock(&s.requests);
    let request_hash = worlds_core::canonical::canonical_hash(&request)?;
    if let Some((run_id, existing_hash)) = requests.get(&request.request_id) {
        if *existing_hash != request_hash {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "API_REQUEST_CONFLICT",
                "requestId was already used for a different request",
            ));
        }
        let status = current_status(&s, run_id);
        return Ok((StatusCode::OK, Json(views::accepted(run_id, status, true))).into_response());
    }

    let run_id = ulid::Ulid::new().to_string();
    let manifest = prepare_run(&pack, &request, &run_id, &now_rfc3339())?;
    s.store.create(&manifest)?;
    let job = Job::new(run_id.clone(), manifest.counters);
    lock(&s.jobs).insert(run_id.clone(), job.clone());
    requests.insert(
        request.request_id.clone(),
        (run_id.clone(), manifest.request_hash.clone()),
    );
    drop(requests);
    lock(&s.queue)
        .send(QueuedRun {
            pack,
            manifest,
            job,
        })
        .map_err(|_| {
            ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "API_RUNNER_STOPPED",
                "runner is not available",
            )
        })?;
    Ok((
        StatusCode::ACCEPTED,
        Json(views::accepted(&run_id, RunStatus::Queued, false)),
    )
        .into_response())
}

fn current_status(s: &AppState, run_id: &str) -> RunStatus {
    match s.job(run_id) {
        Some(job) => job.state().status,
        None => s
            .store
            .read_manifest(run_id)
            .map(|m| m.status)
            .unwrap_or(RunStatus::Failed),
    }
}

fn checked_run_id(s: &AppState, run_id: &str) -> Result<(), ApiError> {
    if is_valid_run_id(run_id) && (s.job(run_id).is_some() || s.store.exists(run_id)) {
        Ok(())
    } else {
        Err(ApiError::not_found("run"))
    }
}

async fn list_runs(State(s): State<Arc<AppState>>) -> Result<Json<Value>, ApiError> {
    let runs: Vec<Value> = s
        .store
        .list()?
        .into_iter()
        .map(|entry| match entry {
            Ok(m) => {
                let live = s.job(&m.run_id);
                views::run_summary(&m, live.as_deref())
            }
            Err((run_id, e)) => json!({"runId": run_id, "integrity": {"ok": false, "error": e}}),
        })
        .collect();
    Ok(Json(json!({ "runs": runs })))
}

async fn get_run(
    State(s): State<Arc<AppState>>,
    UrlPath(run_id): UrlPath<String>,
) -> Result<Json<Value>, ApiError> {
    checked_run_id(&s, &run_id)?;
    let manifest = s.store.read_manifest(&run_id)?;
    let live = s.job(&run_id);
    let mut view = views::run_summary(&manifest, live.as_deref());
    // A finished run is verified on every read; a broken one never looks complete.
    if live.as_ref().is_none_or(|j| j.state().status.is_terminal()) {
        view["integrity"] = match s.store.load(&run_id) {
            Ok(_) => json!({"ok": true}),
            Err(e) => json!({"ok": false, "error": e}),
        };
    }
    Ok(Json(view))
}

async fn run_manifest(
    State(s): State<Arc<AppState>>,
    UrlPath(run_id): UrlPath<String>,
) -> Result<Json<Value>, ApiError> {
    checked_run_id(&s, &run_id)?;
    let manifest = s.store.read_manifest(&run_id)?;
    Ok(Json(serde_json::to_value(manifest).map_err(|e| {
        ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "W0400", e.to_string())
    })?))
}

fn finished_run(s: &AppState, run_id: &str) -> Result<worlds_store::StoredRun, ApiError> {
    checked_run_id(s, run_id)?;
    if let Some(job) = s.job(run_id)
        && !job.state().status.is_terminal()
    {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "API_RUN_NOT_FINISHED",
            "results are available when the run has finished",
        ));
    }
    Ok(s.store.load(run_id)?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PageQuery {
    offset: Option<usize>,
    limit: Option<usize>,
}

async fn run_metrics(
    State(s): State<Arc<AppState>>,
    UrlPath(run_id): UrlPath<String>,
    query: Result<Query<PageQuery>, QueryRejection>,
) -> Result<Json<Value>, ApiError> {
    let Query(q) = query
        .map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, "API_BAD_REQUEST", e.body_text()))?;
    let run = finished_run(&s, &run_id)?;
    let offset = q.offset.unwrap_or(0);
    let limit = q.limit.unwrap_or(MAX_PAGE).min(MAX_PAGE);
    Ok(Json(views::metrics_page(&run, offset, limit)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct EventsQuery {
    sample_index: u32,
}

async fn run_events(
    State(s): State<Arc<AppState>>,
    UrlPath(run_id): UrlPath<String>,
    query: Result<Query<EventsQuery>, QueryRejection>,
) -> Result<Json<Value>, ApiError> {
    let Query(q) = query.map_err(|e| {
        ApiError::new(
            StatusCode::BAD_REQUEST,
            "API_BAD_REQUEST",
            format!("sampleIndex query parameter is required: {}", e.body_text()),
        )
    })?;
    let run = finished_run(&s, &run_id)?;
    views::trajectory_events(&run, q.sample_index)
        .map(Json)
        .ok_or_else(|| ApiError::not_found("trajectory"))
}

fn to_event(m: SseMessage) -> Result<Event, Infallible> {
    Ok(Event::default()
        .id(m.sequence.to_string())
        .event(m.event)
        .data(m.data.to_string()))
}

async fn stream_run(
    State(s): State<Arc<AppState>>,
    UrlPath(run_id): UrlPath<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    checked_run_id(&s, &run_id)?;
    let last_id: u64 = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let (tx, rx) = tokio::sync::mpsc::channel::<SseMessage>(256);
    match s.job(&run_id) {
        Some(job) => {
            let (backlog, terminal, mut live) = job.subscribe_after(last_id);
            tokio::spawn(async move {
                let mut last = last_id;
                for m in backlog {
                    last = m.sequence;
                    if tx.send(m).await.is_err() {
                        return;
                    }
                }
                if terminal {
                    return;
                }
                loop {
                    let batch = match live.recv().await {
                        Ok(m) => vec![m],
                        // Fell behind: resynchronize from the authoritative log.
                        Err(RecvError::Lagged(_)) => job.subscribe_after(last).0,
                        Err(RecvError::Closed) => return,
                    };
                    for m in batch {
                        if m.sequence <= last {
                            continue;
                        }
                        last = m.sequence;
                        let end = m.terminal;
                        if tx.send(m).await.is_err() || end {
                            return;
                        }
                    }
                }
            });
        }
        None => {
            // Not executed by this process: report the stored terminal state once.
            let manifest = s.store.read_manifest(&run_id)?;
            if let Some(m) = views::stored_terminal_message(&manifest)
                && m.sequence > last_id
            {
                let _ = tx.send(m).await;
            }
        }
    }
    let stream = ReceiverStream::new(rx).map(to_event);
    Ok(Sse::new(stream)
        .keep_alive(
            KeepAlive::new()
                .interval(Duration::from_secs(15))
                .event(Event::default().event("heartbeat").data("{}")),
        )
        .into_response())
}
