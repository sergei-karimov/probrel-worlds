//! World documents, `set` interventions and input resolution
//! (specification § 10, M0 subset: one base world, `set` on a copy).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::SCHEMA_VERSION;
use crate::canonical::canonical_hash;
use crate::error::{ErrorCode, WorldsError};
use crate::pack::{PackManifest, ParameterSpec, ParameterType, is_valid_id};

/// A World JSON document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct World {
    pub schema_version: String,
    pub id: String,
    pub pack_id: String,
    pub pack_version: String,
    pub parent_id: Option<String>,
    pub title: String,
    pub input: Value,
    /// Reserved; must be empty in v0.1.
    pub observations: Vec<Value>,
    pub interventions: Vec<Intervention>,
}

/// One intervention. M0 supports only `op = "set"` on a declared parameter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Intervention {
    pub op: String,
    pub path: String,
    pub value: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// The input actually passed to the model, with its canonical hash.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedInput {
    pub world_id: String,
    pub input: Value,
    pub resolved_hash: String,
}

/// Checks that `value` is admissible for `param` and returns its normalized
/// JSON form (integers stay integers, numbers become finite floats).
pub fn check_parameter_value(param: &ParameterSpec, value: &Value) -> Result<Value, WorldsError> {
    let err = |msg: String| WorldsError::new(ErrorCode::W0101, msg).at(param.path.clone());
    match param.kind {
        ParameterType::Integer => {
            let n = value
                .as_i64()
                .ok_or_else(|| err(format!("`{}` must be an integer", param.path)))?;
            let x = n as f64;
            if x < param.minimum || x > param.maximum {
                return Err(err(format!(
                    "`{}` must be in [{}, {}], got {n}",
                    param.path, param.minimum, param.maximum
                )));
            }
            Ok(Value::from(n))
        }
        ParameterType::Number => {
            let x = value
                .as_f64()
                .filter(|x| x.is_finite())
                .ok_or_else(|| err(format!("`{}` must be a finite number", param.path)))?;
            if x < param.minimum || x > param.maximum {
                return Err(err(format!(
                    "`{}` must be in [{}, {}], got {x}",
                    param.path, param.minimum, param.maximum
                )));
            }
            serde_json::Number::from_f64(x)
                .map(Value::Number)
                .ok_or_else(|| err("not representable".into()))
        }
    }
}

/// Validates a base world against its pack: identity, M0 restrictions and
/// that every declared parameter exists in the input with an admissible value.
pub fn validate_base_world(pack: &PackManifest, world: &World) -> Result<(), WorldsError> {
    if world.schema_version != SCHEMA_VERSION {
        return Err(WorldsError::new(
            ErrorCode::W0002,
            format!("unsupported world schemaVersion `{}`", world.schema_version),
        )
        .at("/schemaVersion"));
    }
    if !is_valid_id(&world.id) {
        return Err(
            WorldsError::new(ErrorCode::W0001, "world id must match [a-z0-9-]{1,64}").at("/id"),
        );
    }
    if world.pack_id != pack.id || world.pack_version != pack.version {
        return Err(WorldsError::new(
            ErrorCode::W0100,
            format!(
                "world belongs to pack `{}@{}`, expected `{}@{}`",
                world.pack_id, world.pack_version, pack.id, pack.version
            ),
        )
        .at("/packId"));
    }
    if world.parent_id.is_some() {
        return Err(WorldsError::new(
            ErrorCode::W0100,
            "M0 supports only a base world without parent",
        )
        .at("/parentId"));
    }
    if !world.observations.is_empty() {
        return Err(WorldsError::new(
            ErrorCode::W0100,
            "observations are reserved and must be empty in v0.1",
        )
        .at("/observations"));
    }
    if !world.interventions.is_empty() {
        return Err(
            WorldsError::new(ErrorCode::W0102, "a base world carries no interventions")
                .at("/interventions"),
        );
    }
    if !world.input.is_object() {
        return Err(
            WorldsError::new(ErrorCode::W0001, "world input must be an object").at("/input"),
        );
    }
    for param in &pack.parameters {
        let current = world.input.pointer(&param.path).ok_or_else(|| {
            WorldsError::new(
                ErrorCode::W0101,
                format!(
                    "parameter path `{}` does not exist in the base input",
                    param.path
                ),
            )
            .at(param.path.clone())
        })?;
        check_parameter_value(param, current)?;
    }
    Ok(())
}

/// Applies `interventions` in order to a **copy** of the base input. The base
/// world is not modified; nothing here creates a persistent world.
pub fn resolve_input(
    pack: &PackManifest,
    base: &World,
    interventions: &[Intervention],
) -> Result<ResolvedInput, WorldsError> {
    let mut input = base.input.clone();
    for (i, iv) in interventions.iter().enumerate() {
        if iv.op != "set" {
            return Err(WorldsError::new(
                ErrorCode::W0102,
                format!(
                    "unsupported intervention op `{}`; M0 supports only `set`",
                    iv.op
                ),
            )
            .at(format!("/interventions/{i}/op")));
        }
        let param = pack.parameter(&iv.path).ok_or_else(|| {
            WorldsError::new(
                ErrorCode::W0101,
                format!(
                    "`{}` is not an editable parameter of pack `{}`",
                    iv.path, pack.id
                ),
            )
            .at(iv.path.clone())
        })?;
        let value = check_parameter_value(param, &iv.value)?;
        let slot = input.pointer_mut(&iv.path).ok_or_else(|| {
            WorldsError::new(
                ErrorCode::W0101,
                format!("parameter path `{}` does not exist in the input", iv.path),
            )
            .at(iv.path.clone())
        })?;
        *slot = value;
    }
    let resolved_hash = canonical_hash(&input)?;
    Ok(ResolvedInput {
        world_id: base.id.clone(),
        input,
        resolved_hash,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn pack() -> PackManifest {
        serde_json::from_value(json!({
            "schemaVersion": "0.1", "id": "demo", "version": "0.1.0", "title": "D", "description": "D",
            "model": {"file": "model.probrel", "entrypoint": "simulate", "abiVersion": crate::ABI_VERSION},
            "baseWorld": "w.json", "defaultExperiment": "e.json", "validation": "validation.json",
            "time": {"tickLabel": "month", "horizonTicks": 12},
            "parameters": [
                {"path": "/company/protection_score", "label": "P", "type": "number", "minimum": 0.0, "maximum": 1.0, "unit": "s"},
                {"path": "/company/employees", "label": "E", "type": "integer", "minimum": 1.0, "maximum": 1000.0, "unit": "p"}
            ],
            "metrics": [{"id": "m", "label": "M", "aggregation": "distribution", "unit": "u", "direction": "neutral"}],
            "events": [],
            "presentation": {"primaryMetric": "m"}
        }))
        .unwrap()
    }

    fn base() -> World {
        serde_json::from_value(json!({
            "schemaVersion": "0.1", "id": "base", "packId": "demo", "packVersion": "0.1.0",
            "parentId": null, "title": "Base",
            "input": {"company": {"protection_score": 0.7, "employees": 180, "country": "EE"}},
            "observations": [], "interventions": []
        }))
        .unwrap()
    }

    fn set(path: &str, value: Value) -> Intervention {
        Intervention {
            op: "set".into(),
            path: path.into(),
            value,
            description: None,
        }
    }

    #[test]
    fn base_world_validates() {
        assert_eq!(validate_base_world(&pack(), &base()), Ok(()));
    }

    #[test]
    fn base_world_rejects_non_empty_observations() {
        let mut w = base();
        w.observations.push(json!({}));
        assert_eq!(
            validate_base_world(&pack(), &w).unwrap_err().code,
            ErrorCode::W0100
        );
    }

    #[test]
    fn base_world_rejects_missing_parameter_path() {
        let mut w = base();
        w.input = json!({"company": {"employees": 3}});
        let err = validate_base_world(&pack(), &w).unwrap_err();
        assert_eq!(err.code, ErrorCode::W0101);
        assert_eq!(err.path.as_deref(), Some("/company/protection_score"));
    }

    #[test]
    fn resolve_applies_set_to_a_copy_and_keeps_base() {
        let base = base();
        let resolved = resolve_input(
            &pack(),
            &base,
            &[set("/company/protection_score", json!(0.25))],
        )
        .unwrap();
        assert_eq!(resolved.input["company"]["protection_score"], json!(0.25));
        assert_eq!(base.input["company"]["protection_score"], json!(0.7));
        assert_eq!(resolved.world_id, "base");
    }

    #[test]
    fn resolve_applies_interventions_in_order() {
        let resolved = resolve_input(
            &pack(),
            &base(),
            &[
                set("/company/protection_score", json!(0.1)),
                set("/company/protection_score", json!(0.9)),
            ],
        )
        .unwrap();
        assert_eq!(resolved.input["company"]["protection_score"], json!(0.9));
    }

    #[test]
    fn resolve_rejects_out_of_range_parameter() {
        let err = resolve_input(
            &pack(),
            &base(),
            &[set("/company/protection_score", json!(1.5))],
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::W0101);
        assert_eq!(err.path.as_deref(), Some("/company/protection_score"));
    }

    #[test]
    fn resolve_rejects_non_numeric_value() {
        let err = resolve_input(
            &pack(),
            &base(),
            &[set("/company/protection_score", json!("high"))],
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::W0101);
    }

    #[test]
    fn resolve_rejects_fractional_integer_parameter() {
        let err =
            resolve_input(&pack(), &base(), &[set("/company/employees", json!(2.5))]).unwrap_err();
        assert_eq!(err.code, ErrorCode::W0101);
    }

    #[test]
    fn resolve_rejects_undeclared_path() {
        let err =
            resolve_input(&pack(), &base(), &[set("/company/country", json!("FI"))]).unwrap_err();
        assert_eq!(err.code, ErrorCode::W0101);
    }

    #[test]
    fn resolve_rejects_unsupported_op() {
        let mut iv = set("/company/protection_score", json!(0.5));
        iv.op = "delete".into();
        assert_eq!(
            resolve_input(&pack(), &base(), &[iv]).unwrap_err().code,
            ErrorCode::W0102
        );
    }

    #[test]
    fn resolved_hash_depends_on_value_not_on_spelling() {
        let a = resolve_input(
            &pack(),
            &base(),
            &[set("/company/protection_score", json!(0.5))],
        )
        .unwrap();
        let b: Value = serde_json::from_str("0.50").unwrap();
        let b = resolve_input(&pack(), &base(), &[set("/company/protection_score", b)]).unwrap();
        let c = resolve_input(
            &pack(),
            &base(),
            &[set("/company/protection_score", json!(0.6))],
        )
        .unwrap();
        assert_eq!(a.resolved_hash, b.resolved_hash);
        assert_ne!(a.resolved_hash, c.resolved_hash);
    }

    #[test]
    fn intervention_rejects_unknown_fields() {
        let v = json!({"op": "set", "path": "/a", "value": 1, "code": "rm -rf"});
        assert!(serde_json::from_value::<Intervention>(v).is_err());
    }
}
