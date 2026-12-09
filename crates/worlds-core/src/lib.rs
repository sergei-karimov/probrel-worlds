//! Pure core of Probrel Worlds (M0 scope).
//!
//! Types and checks for World Packs, worlds, interventions, experiments, run
//! requests, canonical JSON, content hashes, the M0 seed policy, Worlds ABI
//! result validation, computational records and run status. The crate performs
//! no file, network, UI or OS calls and never talks to Probrel.

pub mod abi;
pub mod canonical;
pub mod error;
pub mod experiment;
pub mod manifest;
pub mod pack;
pub mod records;
pub mod request;
pub mod seed;
pub mod status;
pub mod world;

pub use error::{ErrorCode, WorldsError};

/// Version of the Worlds host (this workspace).
pub const WORLDS_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Schema version of every Worlds JSON document in M0.
pub const SCHEMA_VERSION: &str = "0.1";

/// Worlds ABI implemented by M0.
///
/// `0.1-m0` differs from the target `0.1` ABI of the specification in one
/// visible way: the entrypoint receives `(world input, execution context)` and
/// no `NoiseBundle` argument, because M0 has no exogenous noise streams.
pub const ABI_VERSION: &str = "0.1-m0";
