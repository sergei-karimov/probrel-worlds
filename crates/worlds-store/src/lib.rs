//! Workspace storage for Probrel Worlds M0.
//!
//! - [`LoadedPack`]: reads and validates a pack directory and computes its
//!   hashes.
//! - [`RunStore`]: immutable run directories under `<workspace>/runs/<runId>/`
//!   with `manifest.json`, `metrics.jsonl`, `events.jsonl`, `diagnostics.jsonl`.
//!
//! Every file is written to a temporary name and renamed into place, and the
//! manifest is written last, so a partially written run never looks complete.
//! Reading a run re-verifies hashes and counters.

mod pack;
mod runs;

pub use pack::{LoadedPack, MAX_PACK_FILE_BYTES, discover_packs};
pub use runs::{ListedRun, RunFiles, RunStore, StoredRun, is_valid_run_id};
