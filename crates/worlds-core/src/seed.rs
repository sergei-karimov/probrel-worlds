//! M0 seed policy `worlds-m0-seed-v1` (specification § 13.4).
//!
//! The 32-byte seed of trajectory `sampleIndex` is
//!
//! ```text
//! BLAKE3.derive_key(
//!     context  = "probrel-worlds worlds-m0-seed-v1 endogenous",
//!     material = JCS(["worlds-m0-seed-v1", "endogenous", namespace,
//!                     sampleIndex, resolvedHash, modelComputeHash]))
//! ```
//!
//! and is used directly as the ChaCha20 seed of the trajectory (the same
//! generator Probrel's own driver uses). No wall-clock time, `runId`, thread or
//! order of completion enters the seed.

use serde_json::json;

use crate::canonical::canonical_json;
use crate::error::WorldsError;

pub const SEED_POLICY_ID: &str = "worlds-m0-seed-v1";
const DERIVE_CONTEXT: &str = "probrel-worlds worlds-m0-seed-v1 endogenous";

/// Human-readable statement of the rule, stored in the run manifest.
pub const SEED_POLICY_RULE: &str = "seed = BLAKE3.derive_key(\"probrel-worlds worlds-m0-seed-v1 endogenous\", JCS([\"worlds-m0-seed-v1\", \"endogenous\", namespace, sampleIndex, resolvedHash, modelComputeHash])); used as ChaCha20 seed";

/// Derives the seed of one trajectory.
pub fn derive_trajectory_seed(
    namespace: &str,
    sample_index: u32,
    resolved_hash: &str,
    model_compute_hash: &str,
) -> Result<[u8; 32], WorldsError> {
    let material = canonical_json(&json!([
        SEED_POLICY_ID,
        "endogenous",
        namespace,
        sample_index,
        resolved_hash,
        model_compute_hash
    ]))?;
    Ok(blake3::derive_key(DERIVE_CONTEXT, material.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed(ns: &str, i: u32, r: &str, m: &str) -> [u8; 32] {
        derive_trajectory_seed(ns, i, r, m).unwrap()
    }

    #[test]
    fn seed_is_deterministic() {
        assert_eq!(seed("ns", 3, "r", "m"), seed("ns", 3, "r", "m"));
    }

    #[test]
    fn seed_depends_on_every_component() {
        let s = seed("ns", 3, "r", "m");
        assert_ne!(s, seed("ns2", 3, "r", "m"));
        assert_ne!(s, seed("ns", 4, "r", "m"));
        assert_ne!(s, seed("ns", 3, "r2", "m"));
        assert_ne!(s, seed("ns", 3, "r", "m2"));
    }

    #[test]
    fn seed_components_cannot_be_shifted_into_each_other() {
        // JCS array framing keeps ("ab","c") and ("a","bc") apart.
        assert_ne!(seed("ns", 0, "ab", "c"), seed("ns", 0, "a", "bc"));
    }

    #[test]
    fn seed_policy_v1_is_frozen() {
        // Pinned value: changing the derivation requires a new policy id.
        let s = seed("m0", 0, "blake3:r", "blake3:m");
        let hex: String = s.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex.len(), 64);
        assert_eq!(hex, FROZEN_SEED_HEX);
    }

    const FROZEN_SEED_HEX: &str =
        "6ff53e4b217111ee3a4375c14a5e878271afb4f24863cafc3613814d6c427d3f";
}
