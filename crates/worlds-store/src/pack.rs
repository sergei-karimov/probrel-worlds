//! Loading a World Pack directory.

use std::fs;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde_json::Value;
use worlds_core::canonical::{canonical_hash, content_hash};
use worlds_core::error::{ErrorCode, WorldsError};
use worlds_core::experiment::{Experiment, validate_experiment};
use worlds_core::pack::{
    PackManifest, ValidationDoc, distribution_hash, model_compute_hash, validate_pack,
    validate_validation_doc,
};
use worlds_core::world::{World, validate_base_world};

/// Upper bound on any single pack file.
pub const MAX_PACK_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// Upper bound on the number of files in a pack.
const MAX_PACK_FILES: usize = 256;

/// A pack that passed structural validation, with its hashes.
#[derive(Clone, Debug)]
pub struct LoadedPack {
    pub dir: PathBuf,
    pub manifest: PackManifest,
    pub model_source: String,
    pub base_world: World,
    pub experiment: Experiment,
    pub validation: ValidationDoc,
    pub validation_hash: String,
    pub model_source_hash: String,
    pub compute_hash: String,
    pub distribution_hash: String,
    /// Canonical hash of the default experiment document.
    pub experiment_revision_hash: String,
}

fn io_error(path: &Path, e: std::io::Error) -> WorldsError {
    WorldsError::new(
        ErrorCode::W0001,
        format!("cannot read {}: {e}", path.display()),
    )
}

fn read_limited(path: &Path) -> Result<Vec<u8>, WorldsError> {
    let meta = fs::symlink_metadata(path).map_err(|e| io_error(path, e))?;
    if !meta.is_file() {
        return Err(WorldsError::new(
            ErrorCode::W0001,
            format!("{} is not a regular file", path.display()),
        ));
    }
    if meta.len() > MAX_PACK_FILE_BYTES {
        return Err(WorldsError::new(
            ErrorCode::W0001,
            format!("{} exceeds {MAX_PACK_FILE_BYTES} bytes", path.display()),
        ));
    }
    fs::read(path).map_err(|e| io_error(path, e))
}

fn parse<T: DeserializeOwned>(bytes: &[u8], what: &str) -> Result<T, WorldsError> {
    serde_json::from_slice(bytes)
        .map_err(|e| WorldsError::new(ErrorCode::W0001, format!("{what}: {e}")))
}

/// Every regular file of the pack, by `/`-separated relative path.
fn pack_files(root: &Path) -> Result<Vec<(String, Vec<u8>)>, WorldsError> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir).map_err(|e| io_error(&dir, e))?;
        for entry in entries {
            let entry = entry.map_err(|e| io_error(&dir, e))?;
            let path = entry.path();
            let ty = entry.file_type().map_err(|e| io_error(&path, e))?;
            if ty.is_symlink() {
                return Err(WorldsError::new(
                    ErrorCode::W0001,
                    format!("symlinks are not allowed in packs: {}", path.display()),
                ));
            } else if ty.is_dir() {
                stack.push(path);
            } else if ty.is_file() {
                let rel = path
                    .strip_prefix(root)
                    .map_err(|_| WorldsError::new(ErrorCode::W0001, "file outside pack"))?
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                out.push((rel, read_limited(&path)?));
                if out.len() > MAX_PACK_FILES {
                    return Err(WorldsError::new(ErrorCode::W0001, "too many files in pack"));
                }
            }
        }
    }
    Ok(out)
}

impl LoadedPack {
    /// Reads `dir/pack.json` and the files it references, validates them and
    /// computes compute, distribution and experiment-revision hashes.
    pub fn load(dir: &Path) -> Result<LoadedPack, WorldsError> {
        let files = pack_files(dir)?;
        let file = |rel: &str| -> Result<&[u8], WorldsError> {
            files
                .iter()
                .find(|(p, _)| p == rel)
                .map(|(_, b)| b.as_slice())
                .ok_or_else(|| {
                    WorldsError::new(ErrorCode::W0001, format!("missing pack file `{rel}`"))
                })
        };
        let manifest: PackManifest = parse(file("pack.json")?, "pack.json")?;
        validate_pack(&manifest)?;
        if dir.file_name().and_then(|n| n.to_str()) != Some(manifest.id.as_str()) {
            return Err(WorldsError::new(
                ErrorCode::W0001,
                format!(
                    "pack directory must be named after the pack id `{}`",
                    manifest.id
                ),
            ));
        }
        let model_source = String::from_utf8(file(&manifest.model.file)?.to_vec())
            .map_err(|_| WorldsError::new(ErrorCode::W0001, "model source is not UTF-8"))?;
        let base_world: World = parse(file(&manifest.base_world)?, &manifest.base_world)?;
        validate_base_world(&manifest, &base_world)?;
        let experiment_bytes = file(&manifest.default_experiment)?;
        let experiment: Experiment = parse(experiment_bytes, &manifest.default_experiment)?;
        validate_experiment(&manifest, &base_world, &experiment)?;
        let experiment_value: Value = parse(experiment_bytes, &manifest.default_experiment)?;
        let validation_bytes = file(&manifest.validation)?;
        let validation: ValidationDoc = parse(validation_bytes, &manifest.validation)?;
        validate_validation_doc(&validation)?;

        Ok(LoadedPack {
            dir: dir.to_path_buf(),
            model_source_hash: content_hash(model_source.as_bytes()),
            compute_hash: model_compute_hash(&manifest, &model_source, &base_world.input)?,
            distribution_hash: distribution_hash(&files)?,
            experiment_revision_hash: canonical_hash(&experiment_value)?,
            validation_hash: content_hash(validation_bytes),
            manifest,
            model_source,
            base_world,
            experiment,
            validation,
        })
    }
}

/// Loads every subdirectory of `packs_dir` that contains `pack.json`.
/// Returns successes and failures separately so failures are never hidden.
pub fn discover_packs(packs_dir: &Path) -> (Vec<LoadedPack>, Vec<(PathBuf, WorldsError)>) {
    let mut ok = Vec::new();
    let mut failed = Vec::new();
    let Ok(entries) = fs::read_dir(packs_dir) else {
        failed.push((
            packs_dir.to_path_buf(),
            WorldsError::new(ErrorCode::W0001, "packs directory is not readable"),
        ));
        return (ok, failed);
    };
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.join("pack.json").is_file())
        .collect();
    dirs.sort();
    for dir in dirs {
        match LoadedPack::load(&dir) {
            Ok(p) => ok.push(p),
            Err(e) => failed.push((dir, e)),
        }
    }
    (ok, failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_pack() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs/m0-cyberfork")
    }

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

    #[test]
    fn m0_pack_loads_with_hashes() {
        let pack = LoadedPack::load(&repo_pack()).unwrap();
        assert_eq!(pack.manifest.id, "m0-cyberfork");
        assert!(pack.compute_hash.starts_with("blake3:"));
        assert!(pack.experiment_revision_hash.starts_with("blake3:"));
        assert_ne!(pack.compute_hash, pack.distribution_hash);
    }

    #[test]
    fn readme_change_keeps_compute_hash_but_changes_distribution_hash() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("m0-cyberfork");
        copy_dir(&repo_pack(), &dir);
        let before = LoadedPack::load(&dir).unwrap();
        fs::write(dir.join("README.md"), "changed").unwrap();
        let after = LoadedPack::load(&dir).unwrap();
        assert_eq!(before.compute_hash, after.compute_hash);
        assert_ne!(before.distribution_hash, after.distribution_hash);
    }

    #[test]
    fn model_change_changes_compute_hash() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("m0-cyberfork");
        copy_dir(&repo_pack(), &dir);
        let before = LoadedPack::load(&dir).unwrap();
        let src = fs::read_to_string(dir.join("model.probrel")).unwrap();
        fs::write(dir.join("model.probrel"), format!("{src}\n// edit\n")).unwrap();
        assert_ne!(
            before.compute_hash,
            LoadedPack::load(&dir).unwrap().compute_hash
        );
    }

    #[test]
    fn missing_model_file_is_w0001() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("m0-cyberfork");
        copy_dir(&repo_pack(), &dir);
        fs::remove_file(dir.join("model.probrel")).unwrap();
        let err = LoadedPack::load(&dir).unwrap_err();
        assert_eq!(err.code, ErrorCode::W0001);
    }

    #[test]
    fn discover_reports_broken_packs_instead_of_hiding_them() {
        let tmp = tempfile::tempdir().unwrap();
        copy_dir(&repo_pack(), &tmp.path().join("m0-cyberfork"));
        fs::create_dir_all(tmp.path().join("broken")).unwrap();
        fs::write(tmp.path().join("broken/pack.json"), "{").unwrap();
        let (ok, failed) = discover_packs(tmp.path());
        assert_eq!(ok.len(), 1);
        assert_eq!(failed.len(), 1);
    }
}
