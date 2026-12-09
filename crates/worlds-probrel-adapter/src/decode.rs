//! Probrel `SimulationResult` value → [`RawSimulationResult`].
//! The entrypoint's return type was checked at compile time; any shape
//! surprise here is still reported as `W0302`, never patched.

use probrel_machine::Value;
use worlds_core::abi::{ModelEvent, RawSimulationResult};
use worlds_core::records::TrajectoryError;

use crate::abi_type::ResultLayout;
use crate::abi_violation;

fn as_str(v: &Value<'_>) -> Result<String, Box<TrajectoryError>> {
    match v {
        Value::Str(s) => Ok(s.to_string()),
        _ => Err(abi_violation("expected String in SimulationResult")),
    }
}

fn as_float(v: &Value<'_>) -> Result<f64, Box<TrajectoryError>> {
    match v {
        Value::Float(x) => Ok(x.get()),
        _ => Err(abi_violation("expected Float in SimulationResult")),
    }
}

fn as_int(v: &Value<'_>) -> Result<i64, Box<TrajectoryError>> {
    match v {
        Value::Int(n) => Ok(*n),
        _ => Err(abi_violation("expected Int in SimulationResult")),
    }
}

fn tuple<'a, 'p>(v: &'a Value<'p>, arity: usize) -> Result<&'a [Value<'p>], Box<TrajectoryError>> {
    match v {
        Value::Tuple(items) if items.len() == arity => Ok(items),
        _ => Err(abi_violation(format!(
            "expected a {arity}-tuple in SimulationResult"
        ))),
    }
}

pub(crate) fn decode_result(
    layout: &ResultLayout,
    value: &Value<'_>,
) -> Result<RawSimulationResult, Box<TrajectoryError>> {
    let fields = match value {
        Value::Ctor(tag, fields) if *tag == layout.tag => fields,
        _ => {
            return Err(abi_violation(
                "entrypoint did not return the SimulationResult record",
            ));
        }
    };
    let (Some(Value::List(metrics)), Some(Value::List(events))) = (
        fields.get(layout.metrics_index),
        fields.get(layout.events_index),
    ) else {
        return Err(abi_violation("SimulationResult fields are not lists"));
    };
    let metrics = metrics
        .iter()
        .map(|m| {
            let t = tuple(m, 2)?;
            Ok((as_str(&t[0])?, as_float(&t[1])?))
        })
        .collect::<Result<Vec<_>, Box<TrajectoryError>>>()?;
    let events = events
        .iter()
        .map(|e| {
            let t = tuple(e, 4)?;
            Ok(ModelEvent {
                tick: as_int(&t[0])?,
                kind: as_str(&t[1])?,
                entity_id: as_str(&t[2])?,
                value: as_float(&t[3])?,
            })
        })
        .collect::<Result<Vec<_>, Box<TrajectoryError>>>()?;
    Ok(RawSimulationResult { metrics, events })
}
