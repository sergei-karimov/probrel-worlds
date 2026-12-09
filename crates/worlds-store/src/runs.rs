//! Immutable run directories.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use worlds_core::canonical::content_hash;
use worlds_core::error::{ErrorCode, WorldsError};
use worlds_core::manifest::{ManifestResults, RunManifest};
use worlds_core::records::{
    DiagnosticRecord, EventRecord, MetricsRecord, canonical_result_hashes, parse_jsonl, to_jsonl,
};
use worlds_core::status::RunStatus;

pub const MANIFEST_FILE: &str = "manifest.json";
pub const METRICS_FILE: &str = "metrics.jsonl";
pub const EVENTS_FILE: &str = "events.jsonl";
pub const DIAGNOSTICS_FILE: &str = "diagnostics.jsonl";
/// Largest manifest accepted when reading.
const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;

/// Run ids are ULIDs: 26 chars of Crockford base32. This also rules out any
/// path traversal through a run id.
pub fn is_valid_run_id(id: &str) -> bool {
    id.len() == 26
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b.is_ascii_uppercase() && !b"ILOU".contains(&b)))
}

fn storage_error(message: impl Into<String>) -> WorldsError {
    WorldsError::new(ErrorCode::W0400, message)
}

fn io(path: &Path, e: std::io::Error) -> WorldsError {
    storage_error(format!("{}: {e}", path.display()))
}

/// Writes `bytes` to `path` through a temporary file and an atomic rename.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), WorldsError> {
    let tmp = path.with_extension("tmp");
    let mut f = fs::File::create(&tmp).map_err(|e| io(&tmp, e))?;
    f.write_all(bytes).map_err(|e| io(&tmp, e))?;
    f.sync_all().map_err(|e| io(&tmp, e))?;
    fs::rename(&tmp, path).map_err(|e| io(path, e))
}

/// Content of a finished run, sorted canonically.
pub struct RunFiles {
    pub metrics: Vec<MetricsRecord>,
    pub events: Vec<EventRecord>,
    /// Operational records in execution order.
    pub diagnostics: Vec<DiagnosticRecord>,
}

/// A run read back from disk and verified against its manifest.
#[derive(Clone, Debug)]
pub struct StoredRun {
    pub manifest: RunManifest,
    pub metrics: Vec<MetricsRecord>,
    pub events: Vec<EventRecord>,
    /// Operational records in execution order.
    pub diagnostics: Vec<DiagnosticRecord>,
}

/// One entry of [`RunStore::list`]: a manifest, or the run id and why it
/// could not be read.
pub type ListedRun = Result<RunManifest, (String, WorldsError)>;

/// `<workspace>/runs`.
#[derive(Clone, Debug)]
pub struct RunStore {
    runs_dir: PathBuf,
}

impl RunStore {
    pub fn open(workspace: &Path) -> Result<RunStore, WorldsError> {
        let runs_dir = workspace.join("runs");
        fs::create_dir_all(&runs_dir).map_err(|e| io(&runs_dir, e))?;
        Ok(RunStore { runs_dir })
    }

    fn run_dir(&self, run_id: &str) -> Result<PathBuf, WorldsError> {
        if !is_valid_run_id(run_id) {
            return Err(WorldsError::new(ErrorCode::W0001, "invalid run id"));
        }
        Ok(self.runs_dir.join(run_id))
    }

    /// Creates the run directory and its first manifest. Fails if the run
    /// already exists: historical runs are never overwritten.
    pub fn create(&self, manifest: &RunManifest) -> Result<(), WorldsError> {
        let dir = self.run_dir(&manifest.run_id)?;
        fs::create_dir(&dir).map_err(|e| io(&dir, e))?;
        self.write_manifest(manifest)
    }

    /// Replaces the manifest of a run that is not yet terminal.
    pub fn write_manifest(&self, manifest: &RunManifest) -> Result<(), WorldsError> {
        let dir = self.run_dir(&manifest.run_id)?;
        let path = dir.join(MANIFEST_FILE);
        if let Ok(previous) = self.read_manifest(&manifest.run_id)
            && previous.status.is_terminal()
        {
            return Err(storage_error(format!(
                "run {} is finished and immutable",
                manifest.run_id
            )));
        }
        let mut bytes = serde_json::to_vec_pretty(manifest)
            .map_err(|e| storage_error(format!("manifest serialization: {e}")))?;
        bytes.push(b'\n');
        write_atomic(&path, &bytes)
    }

    /// Writes the three result files and returns their hashes and counts.
    /// The caller then writes the terminal manifest with these results.
    pub fn write_results(
        &self,
        run_id: &str,
        mut files: RunFiles,
    ) -> Result<ManifestResults, WorldsError> {
        let dir = self.run_dir(run_id)?;
        let (metrics, events, hashes) =
            canonical_result_hashes(&mut files.metrics, &mut files.events)?;
        let diagnostics = to_jsonl(&files.diagnostics)?;
        write_atomic(&dir.join(METRICS_FILE), metrics.as_bytes())?;
        write_atomic(&dir.join(EVENTS_FILE), events.as_bytes())?;
        write_atomic(&dir.join(DIAGNOSTICS_FILE), diagnostics.as_bytes())?;
        let count = |n: usize| u32::try_from(n).map_err(|_| storage_error("too many records"));
        Ok(ManifestResults {
            metrics_hash: hashes.metrics_hash,
            events_hash: hashes.events_hash,
            diagnostics_hash: content_hash(diagnostics.as_bytes()),
            metrics_records: count(files.metrics.len())?,
            events_records: count(files.events.len())?,
            diagnostics_records: count(files.diagnostics.len())?,
        })
    }

    pub fn read_manifest(&self, run_id: &str) -> Result<RunManifest, WorldsError> {
        let path = self.run_dir(run_id)?.join(MANIFEST_FILE);
        let meta = fs::metadata(&path).map_err(|e| io(&path, e))?;
        if meta.len() > MAX_MANIFEST_BYTES {
            return Err(storage_error("manifest is too large"));
        }
        let bytes = fs::read(&path).map_err(|e| io(&path, e))?;
        serde_json::from_slice(&bytes).map_err(|e| storage_error(format!("manifest.json: {e}")))
    }

    pub fn exists(&self, run_id: &str) -> bool {
        self.run_dir(run_id)
            .is_ok_and(|d| d.join(MANIFEST_FILE).is_file())
    }

    /// Manifests of every run, newest first. Unreadable entries are returned
    /// as errors next to their directory name, not dropped.
    pub fn list(&self) -> Result<Vec<ListedRun>, WorldsError> {
        let entries = fs::read_dir(&self.runs_dir).map_err(|e| io(&self.runs_dir, e))?;
        let mut ids: Vec<String> = entries
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().to_str().map(str::to_string))
            .filter(|n| is_valid_run_id(n))
            .collect();
        // ULIDs sort by creation time.
        ids.sort_unstable_by(|a, b| b.cmp(a));
        Ok(ids
            .into_iter()
            .map(|id| self.read_manifest(&id).map_err(|e| (id, e)))
            .collect())
    }

    /// Reads a finished run and verifies it: terminal status, canonical
    /// content, hashes and counters. Anything else is `W0400`.
    pub fn load(&self, run_id: &str) -> Result<StoredRun, WorldsError> {
        let manifest = self.read_manifest(run_id)?;
        if !manifest.status.is_terminal() {
            return Err(storage_error(format!(
                "run {run_id} is {:?}: results are not complete",
                manifest.status
            )));
        }
        let Some(results) = &manifest.results else {
            if manifest.status == RunStatus::Failed {
                return Ok(StoredRun {
                    manifest,
                    metrics: Vec::new(),
                    events: Vec::new(),
                    diagnostics: Vec::new(),
                });
            }
            return Err(storage_error("terminal manifest without results"));
        };
        let dir = self.run_dir(run_id)?;
        let read = |name: &str| -> Result<String, WorldsError> {
            let p = dir.join(name);
            fs::read_to_string(&p).map_err(|e| io(&p, e))
        };
        let metrics_text = read(METRICS_FILE)?;
        let events_text = read(EVENTS_FILE)?;
        let diagnostics_text = read(DIAGNOSTICS_FILE)?;
        if content_hash(metrics_text.as_bytes()) != results.metrics_hash {
            return Err(storage_error("metrics.jsonl does not match metricsHash"));
        }
        if content_hash(events_text.as_bytes()) != results.events_hash {
            return Err(storage_error("events.jsonl does not match eventsHash"));
        }
        if content_hash(diagnostics_text.as_bytes()) != results.diagnostics_hash {
            return Err(storage_error(
                "diagnostics.jsonl does not match diagnosticsHash",
            ));
        }
        let metrics: Vec<MetricsRecord> = parse_jsonl(&metrics_text, METRICS_FILE)?;
        let events: Vec<EventRecord> = parse_jsonl(&events_text, EVENTS_FILE)?;
        let diagnostics: Vec<DiagnosticRecord> = parse_jsonl(&diagnostics_text, DIAGNOSTICS_FILE)?;
        let c = manifest.counters;
        let succeeded = metrics
            .iter()
            .filter(|m| m.status == worlds_core::records::TrajectoryStatus::Success)
            .count();
        if metrics.len() != c.total as usize
            || succeeded != c.succeeded as usize
            || metrics.len() != results.metrics_records as usize
            || events.len() != results.events_records as usize
            || diagnostics.len() != results.diagnostics_records as usize
            || c.finished() != c.total
        {
            return Err(storage_error(
                "record counts do not match the manifest counters",
            ));
        }
        Ok(StoredRun {
            manifest,
            metrics,
            events,
            diagnostics,
        })
    }
}
