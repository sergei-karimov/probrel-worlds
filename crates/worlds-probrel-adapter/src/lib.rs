//! `worlds-probrel-adapter`: the only crate of Probrel Worlds that knows
//! Probrel types.
//!
//! It compiles a `.probrel` model through Probrel's library crates
//! (`probrel-syntax` → `probrel-types` → `probrel-core`), checks the
//! entrypoint against Worlds ABI `0.1-m0` using the **typed HIR**, builds
//! Probrel input values from JSON, runs one trajectory on Probrel's CEK machine
//! (`probrel_machine::run`) answering each `sample` from a ChaCha20 generator
//! seeded by the Worlds seed policy, and decodes the returned
//! `SimulationResult` value. Nothing here parses human-readable output: model
//! `print`s go to a sink.
//!
//! ABI `0.1-m0` entrypoint shape:
//!
//! ```text
//! model <entrypoint>(input: <InputRecord>, context: <ContextRecord>) -> <ResultRecord>
//! <ContextRecord> = { sample_index: Int, horizon_ticks: Int }      (any field order)
//! <ResultRecord>  = { metrics: List<(String, Float)>,
//!                     events: List<(Int, String, String, Float)> } (any field order)
//! ```
//!
//! `<InputRecord>` may nest records, lists and tuples of `Int`, `Float`,
//! `Bool` and `String`; JSON object keys map 1:1 to record field names.

mod abi_type;
mod decode;
mod encode;

use std::rc::Rc;

use probrel_core::ir::{GlobalId, Program};
use probrel_machine::value::ModelValue;
use probrel_machine::{Machine, RuntimeError, Step, Value, run};
use probrel_syntax::{Diagnostic, Span};
use rand_chacha::ChaCha20Rng;
use rand_core::SeedableRng;
use serde_json::Value as Json;
use worlds_core::abi::{AbiContract, TrajectoryResult, validate_result};
use worlds_core::error::ErrorCode;
use worlds_core::records::{SourceSpan, TrajectoryError};

pub use abi_type::AbiType;
use abi_type::{ContextLayout, ResultLayout};

/// Version of this adapter.
pub const ADAPTER_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Exact Probrel commit this adapter is built against (must match the `rev`
/// in the workspace `Cargo.toml`; a test checks `Cargo.lock`).
pub const PROBREL_COMMIT: &str = "909710c841fd6ab39d74e1ee925ab89c706cd8c0";
/// Probrel workspace version at [`PROBREL_COMMIT`].
pub const PROBREL_VERSION: &str = "0.2.1";

/// Depth limit for nested `infer` inside a trajectory (Probrel's default).
const MAX_INFER_DEPTH: u32 = 16;
/// Path limit for `Enumerate` in a nested `infer` (Probrel's default).
const MAX_ENUMERATE_PATHS: u64 = 1_000_000;

/// A model compile or ABI error, with rendered Probrel diagnostics.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("{code}: {message}")]
pub struct ModelError {
    pub code: ErrorCode,
    pub message: String,
    /// Probrel diagnostics (code, message, span), when they exist.
    pub diagnostics: Vec<ProbrelDiagnostic>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbrelDiagnostic {
    pub code: String,
    pub message: String,
    pub span: SourceSpan,
    /// Rendered for humans (no colour).
    pub rendered: String,
}

/// What a trajectory sees besides its input (ABI 0.1-m0). No global seed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExecutionContext {
    pub sample_index: u32,
    pub horizon_ticks: u32,
}

/// Limits of one trajectory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrajectoryLimits {
    pub max_fuel: u64,
}

/// Outcome of one trajectory plus the budget it used.
#[derive(Clone, Debug, PartialEq)]
pub struct TrajectoryRun {
    pub outcome: Result<TrajectoryResult, TrajectoryError>,
    pub fuel_consumed: u64,
}

/// A compiled, ABI-checked model. Compile once, run many trajectories.
pub struct CompiledModel {
    source: String,
    program: Program,
    entry: GlobalId,
    input_type: AbiType,
    context: ContextLayout,
    result: ResultLayout,
}

impl std::fmt::Debug for CompiledModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CompiledModel")
            .field("entry", &self.entry)
            .field("input_type", &self.input_type)
            .finish_non_exhaustive()
    }
}

pub(crate) fn source_span(source: &str, span: Span) -> SourceSpan {
    let range = span.range();
    let start = range.start.min(source.len());
    let before = &source.as_bytes()[..start];
    let line = before.iter().filter(|&&b| b == b'\n').count() + 1;
    let line_start = before
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |p| p + 1);
    SourceSpan {
        start: range.start,
        end: range.end,
        line,
        column: start - line_start + 1,
    }
}

fn to_diagnostic(source: &str, file: &str, d: &Diagnostic) -> ProbrelDiagnostic {
    ProbrelDiagnostic {
        code: d.code.to_string(),
        message: d.message.clone(),
        span: source_span(source, d.span),
        rendered: d.render(file, source, false),
    }
}

impl CompiledModel {
    /// Parses, type-checks and lowers `source`, then checks that `entrypoint`
    /// is a model with the ABI `0.1-m0` signature.
    pub fn compile(
        source: &str,
        file_name: &str,
        entrypoint: &str,
    ) -> Result<CompiledModel, ModelError> {
        let parsed = probrel_syntax::parse(source);
        if !parsed.diagnostics.is_empty() {
            return Err(compile_error(
                source,
                file_name,
                "model does not parse",
                &parsed.diagnostics,
            ));
        }
        let checked = probrel_types::check(&parsed.program);
        let Some(hir) = checked.hir else {
            return Err(compile_error(
                source,
                file_name,
                "model does not type-check",
                &checked.diagnostics,
            ));
        };
        let program = probrel_core::lower(&hir);
        let signature = abi_type::check_entrypoint(&hir, &program, entrypoint)?;
        Ok(CompiledModel {
            source: source.to_string(),
            program,
            entry: signature.entry,
            input_type: signature.input,
            context: signature.context,
            result: signature.result,
        })
    }

    /// The input type the entrypoint expects, derived from Probrel's HIR.
    pub fn input_type(&self) -> &AbiType {
        &self.input_type
    }

    /// Checks that `input` fits the entrypoint's input type without running.
    pub fn check_input(&self, input: &Json) -> Result<(), Box<TrajectoryError>> {
        encode::encode(&self.input_type, input, "").map(|_| ())
    }

    /// Runs one trajectory and enforces the ABI on its result.
    ///
    /// Every failure is returned as a [`TrajectoryError`]; no metric or event
    /// is ever substituted.
    pub fn run_trajectory(
        &self,
        input: &Json,
        context: ExecutionContext,
        seed: [u8; 32],
        limits: TrajectoryLimits,
        contract: &AbiContract,
    ) -> TrajectoryRun {
        let mut fuel = limits.max_fuel;
        let outcome = match self.execute(input, context, seed, &mut fuel) {
            Err(e) => Err(*e),
            Ok(raw) => validate_result(raw, contract).map_err(|e| TrajectoryError {
                code: e.code,
                probrel_code: None,
                stage: "abi".into(),
                message: e.message,
                source_span: None,
                details: e.details,
            }),
        };
        TrajectoryRun {
            outcome,
            fuel_consumed: limits.max_fuel - fuel,
        }
    }

    fn execute(
        &self,
        input: &Json,
        context: ExecutionContext,
        seed: [u8; 32],
        fuel: &mut u64,
    ) -> Result<worlds_core::abi::RawSimulationResult, Box<TrajectoryError>> {
        let program = &self.program;
        let input_value = encode::encode(&self.input_type, input, "")?;
        let context_value = self.context.build(context);
        let model = ModelValue {
            global: self.entry,
            args: Rc::from(vec![input_value, context_value]),
        };
        let mut machine = Machine::start_model(program, &model);
        let mut rng = ChaCha20Rng::from_seed(seed);
        // Model `print` output is not part of the ABI and is discarded.
        let mut sink = std::io::sink();
        let max_fuel = *fuel;
        loop {
            match run(machine, fuel, &mut sink) {
                Step::Done(value) => return decode::decode_result(&self.result, &value),
                Step::Error(e) => return Err(self.runtime_error(ErrorCode::W0301, &e)),
                Step::OutOfFuel(m) => {
                    let e = RuntimeError::new(
                        probrel_machine::codes::OUT_OF_FUEL,
                        format!("trajectory exceeded maxFuelPerTrajectory = {max_fuel}"),
                        m.span(),
                    );
                    return Err(self.runtime_error(ErrorCode::W0300, &e));
                }
                Step::Sample { dist, k, .. } => {
                    let Value::Dist(d) = &dist else {
                        return Err(abi_violation("`sample` received a non-distribution value"));
                    };
                    let value = d
                        .sample(&mut rng)
                        .map_err(|u| self.runtime_error(ErrorCode::W0301, &u.at(k.span())))?;
                    machine = k.resume(value);
                }
                Step::Observe { k, .. } | Step::Factor { k, .. } => {
                    let mut err = abi_violation(
                        "conditioning (`observe`, `factor`, `condition`) is not part of Worlds trajectories in ABI 0.1-m0",
                    );
                    err.source_span = Some(source_span(&self.source, k.span()));
                    return Err(err);
                }
                Step::Infer {
                    strategy,
                    model,
                    addr,
                    k,
                } => {
                    let Value::Model(inner) = &model else {
                        return Err(abi_violation("`infer` received a non-model value"));
                    };
                    let limits = probrel_infer::Limits {
                        fuel: max_fuel,
                        max_paths: MAX_ENUMERATE_PATHS,
                        max_depth: MAX_INFER_DEPTH,
                    };
                    // Same as Probrel's driver for an `infer` reached at depth 0:
                    // the nested seed is derived from the trajectory seed and the
                    // address, and the nested run starts at depth 1.
                    let dist = probrel_infer::infer(
                        program,
                        &strategy,
                        inner,
                        &seed,
                        &addr,
                        1,
                        &limits,
                        k.span(),
                        &mut sink,
                    )
                    .map_err(|e| self.runtime_error(ErrorCode::W0301, &e))?;
                    machine = k.resume(Value::Dist(dist));
                }
            }
        }
    }

    fn runtime_error(&self, code: ErrorCode, e: &RuntimeError) -> Box<TrajectoryError> {
        Box::new(TrajectoryError {
            code,
            probrel_code: Some(e.code.to_string()),
            stage: "execute".into(),
            message: e.message.clone(),
            source_span: Some(source_span(&self.source, e.span)),
            details: serde_json::Map::new(),
        })
    }
}

pub(crate) fn abi_violation(message: impl Into<String>) -> Box<TrajectoryError> {
    Box::new(TrajectoryError {
        code: ErrorCode::W0302,
        probrel_code: None,
        stage: "decode".into(),
        message: message.into(),
        source_span: None,
        details: serde_json::Map::new(),
    })
}

fn compile_error(source: &str, file: &str, what: &str, diags: &[Diagnostic]) -> ModelError {
    let errors: Vec<ProbrelDiagnostic> = diags
        .iter()
        .filter(|d| d.is_error())
        .map(|d| to_diagnostic(source, file, d))
        .collect();
    let first = errors
        .first()
        .map(|d| format!(": {} {}", d.code, d.message))
        .unwrap_or_default();
    ModelError {
        code: ErrorCode::W0302,
        message: format!("{what}{first}"),
        diagnostics: errors,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_span_reports_line_and_column() {
        let s = source_span("ab\ncd\nef", Span::new(4, 5));
        assert_eq!((s.line, s.column), (2, 2));
    }

    #[test]
    fn probrel_commit_matches_cargo_lock() {
        let lock = include_str!("../../../Cargo.lock");
        let needle = format!("Probrel.git?rev={PROBREL_COMMIT}#{PROBREL_COMMIT}");
        let probrel_sources: Vec<&str> =
            lock.lines().filter(|l| l.contains("Probrel.git")).collect();
        assert!(!probrel_sources.is_empty());
        assert!(
            probrel_sources.iter().all(|l| l.contains(&needle)),
            "Cargo.lock Probrel sources {probrel_sources:?} do not match {PROBREL_COMMIT}"
        );
    }
}
