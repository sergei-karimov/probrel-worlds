//! Entry-point signature check against Worlds ABI `0.1-m0`, using Probrel's
//! typed HIR (never the source text).

use probrel_core::ir::{GlobalId, Program, Tag};
use probrel_machine::Value;
use probrel_syntax::ast::FnKind;
use probrel_types::hir;
use probrel_types::ty::Ty;
use worlds_core::error::ErrorCode;

use crate::{ExecutionContext, ModelError};

/// Deepest nesting of record/list/tuple types accepted in the input.
const MAX_TYPE_DEPTH: usize = 16;

/// The subset of Probrel types the ABI accepts as model input.
#[derive(Clone, Debug, PartialEq)]
pub enum AbiType {
    Int,
    Float,
    Bool,
    Str,
    List(Box<AbiType>),
    Tuple(Vec<AbiType>),
    Record {
        name: String,
        tag: Tag,
        /// Fields in declaration order (the order of the Probrel value).
        fields: Vec<(String, AbiType)>,
    },
}

/// Where `sample_index` and `horizon_ticks` go in the context record.
#[derive(Clone, Debug)]
pub(crate) struct ContextLayout {
    tag: Tag,
    /// `true` at position i if field i is `sample_index`, else `horizon_ticks`.
    sample_index_first: bool,
}

impl ContextLayout {
    pub(crate) fn build<'p>(&self, ctx: ExecutionContext) -> Value<'p> {
        let sample = Value::Int(i64::from(ctx.sample_index));
        let horizon = Value::Int(i64::from(ctx.horizon_ticks));
        let fields = if self.sample_index_first {
            vec![sample, horizon]
        } else {
            vec![horizon, sample]
        };
        Value::Ctor(self.tag, fields.into())
    }
}

/// Where `metrics` and `events` are in the result record.
#[derive(Clone, Debug)]
pub(crate) struct ResultLayout {
    pub(crate) tag: Tag,
    pub(crate) metrics_index: usize,
    pub(crate) events_index: usize,
}

pub(crate) struct Signature {
    pub(crate) entry: GlobalId,
    pub(crate) input: AbiType,
    pub(crate) context: ContextLayout,
    pub(crate) result: ResultLayout,
}

fn abi_error(message: impl Into<String>) -> ModelError {
    ModelError {
        code: ErrorCode::W0302,
        message: message.into(),
        diagnostics: Vec::new(),
    }
}

/// A user record: a non-prelude enum with one variant whose fields all have names.
fn record_of(hir: &hir::Program, id: u32) -> Option<&hir::VariantDef> {
    let def = hir.enums.get(id as usize)?;
    if def.prelude || def.variants.len() != 1 {
        return None;
    }
    let v = &def.variants[0];
    (!v.field_names.is_empty() && v.field_names.len() == v.fields.len()).then_some(v)
}

fn record_tag(hir: &hir::Program, program: &Program, id: u32) -> Result<Tag, ModelError> {
    // Core keeps the HIR enum numbering; confirm by name rather than assume.
    let hir_name = &hir.enums[id as usize].name;
    match program.enums.get(id as usize) {
        Some(e) if &e.name == hir_name => Ok(Tag {
            enum_id: id,
            variant: 0,
        }),
        _ => Err(abi_error(format!(
            "record `{hir_name}` has no matching enum in Probrel core"
        ))),
    }
}

fn convert(
    hir: &hir::Program,
    program: &Program,
    ty: &Ty,
    depth: usize,
) -> Result<AbiType, ModelError> {
    if depth > MAX_TYPE_DEPTH {
        return Err(abi_error("input type is nested too deeply"));
    }
    Ok(match ty {
        Ty::Int => AbiType::Int,
        Ty::Float => AbiType::Float,
        Ty::Bool => AbiType::Bool,
        Ty::Str => AbiType::Str,
        Ty::List(elem) => AbiType::List(Box::new(convert(hir, program, elem, depth + 1)?)),
        Ty::Tuple(items) => AbiType::Tuple(
            items
                .iter()
                .map(|t| convert(hir, program, t, depth + 1))
                .collect::<Result<_, _>>()?,
        ),
        Ty::Enum(id) => {
            let Some(v) = record_of(hir, *id) else {
                return Err(abi_error(format!(
                    "input type `{}` is not a record",
                    hir.enums.get(*id as usize).map_or("?", |e| e.name.as_str())
                )));
            };
            let fields = v
                .field_names
                .iter()
                .zip(&v.fields)
                .map(|(n, t)| Ok((n.clone(), convert(hir, program, t, depth + 1)?)))
                .collect::<Result<_, ModelError>>()?;
            AbiType::Record {
                name: hir.enums[*id as usize].name.clone(),
                tag: record_tag(hir, program, *id)?,
                fields,
            }
        }
        other => {
            return Err(abi_error(format!(
                "type {other:?} is not supported in ABI 0.1-m0 input"
            )));
        }
    })
}

fn record_fields<'h>(
    hir: &'h hir::Program,
    ty: &Ty,
    what: &str,
) -> Result<(u32, &'h hir::VariantDef), ModelError> {
    match ty {
        Ty::Enum(id) => record_of(hir, *id)
            .map(|v| (*id, v))
            .ok_or_else(|| abi_error(format!("{what} must be a record"))),
        _ => Err(abi_error(format!("{what} must be a record"))),
    }
}

fn exact_fields(
    v: &hir::VariantDef,
    expected: &[(&str, Ty)],
    what: &str,
) -> Result<Vec<usize>, ModelError> {
    if v.field_names.len() != expected.len() {
        return Err(abi_error(format!(
            "{what} must have exactly the fields {:?}",
            expected.iter().map(|(n, _)| *n).collect::<Vec<_>>()
        )));
    }
    expected
        .iter()
        .map(|(name, ty)| {
            let i = v
                .field_names
                .iter()
                .position(|n| n == name)
                .ok_or_else(|| abi_error(format!("{what} lacks field `{name}`")))?;
            if &v.fields[i] != ty {
                return Err(abi_error(format!("{what}.{name} must have type {ty:?}")));
            }
            Ok(i)
        })
        .collect()
}

pub(crate) fn check_entrypoint(
    hir: &hir::Program,
    program: &Program,
    entrypoint: &str,
) -> Result<Signature, ModelError> {
    let def = hir
        .globals
        .iter()
        .find(|g| g.name == entrypoint)
        .ok_or_else(|| abi_error(format!("entrypoint `{entrypoint}` is not defined")))?;
    if def.kind != FnKind::Model {
        return Err(abi_error(format!(
            "entrypoint `{entrypoint}` must be a `model`"
        )));
    }
    if !def.scheme.gens.is_empty() {
        return Err(abi_error("entrypoint must not be generic"));
    }
    let Ty::Fn(params, ret) = &def.scheme.ty else {
        return Err(abi_error("entrypoint must be a function"));
    };
    if params.len() != 2 {
        return Err(abi_error(
            "entrypoint must take exactly (input, context) in ABI 0.1-m0",
        ));
    }
    let input = convert(hir, program, &params[0], 0)?;
    if !matches!(input, AbiType::Record { .. }) {
        return Err(abi_error("entrypoint input must be a record"));
    }

    let (ctx_id, ctx) = record_fields(hir, &params[1], "context")?;
    let ctx_pos = exact_fields(
        ctx,
        &[("sample_index", Ty::Int), ("horizon_ticks", Ty::Int)],
        "context",
    )?;
    let context = ContextLayout {
        tag: record_tag(hir, program, ctx_id)?,
        sample_index_first: ctx_pos[0] == 0,
    };

    let (res_id, res) = record_fields(hir, ret, "result")?;
    let res_pos = exact_fields(
        res,
        &[
            (
                "metrics",
                Ty::List(Box::new(Ty::Tuple(vec![Ty::Str, Ty::Float]))),
            ),
            (
                "events",
                Ty::List(Box::new(Ty::Tuple(vec![
                    Ty::Int,
                    Ty::Str,
                    Ty::Str,
                    Ty::Float,
                ]))),
            ),
        ],
        "result",
    )?;
    let result = ResultLayout {
        tag: record_tag(hir, program, res_id)?,
        metrics_index: res_pos[0],
        events_index: res_pos[1],
    };

    let entry = program
        .globals
        .iter()
        .position(|g| g.name == entrypoint && g.kind == FnKind::Model)
        .ok_or_else(|| abi_error("entrypoint is missing in Probrel core"))?;
    Ok(Signature {
        entry: entry as GlobalId,
        input,
        context,
        result,
    })
}
