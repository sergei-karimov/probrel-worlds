//! JSON → Probrel input values, driven by the entrypoint's [`AbiType`].
//! Every mismatch is an error; nothing is defaulted or dropped.

use std::rc::Rc;

use probrel_machine::Value;
use probrel_machine::value::ValueList;
use serde_json::Value as Json;
use worlds_core::error::ErrorCode;
use worlds_core::records::TrajectoryError;

use crate::AbiType;

fn input_error(path: &str, message: String) -> Box<TrajectoryError> {
    let pointer = if path.is_empty() { "/" } else { path };
    let mut details = serde_json::Map::new();
    details.insert("path".into(), Json::from(pointer));
    Box::new(TrajectoryError {
        code: ErrorCode::W0302,
        probrel_code: None,
        stage: "input".into(),
        message: format!("input at `{pointer}` does not fit the model: {message}"),
        source_span: None,
        details,
    })
}

pub(crate) fn encode<'p>(
    ty: &AbiType,
    json: &Json,
    path: &str,
) -> Result<Value<'p>, Box<TrajectoryError>> {
    match ty {
        AbiType::Int => json
            .as_i64()
            .map(Value::Int)
            .ok_or_else(|| input_error(path, "expected an integer".into())),
        AbiType::Float => {
            let x = json
                .as_f64()
                .filter(|x| x.is_finite())
                .ok_or_else(|| input_error(path, "expected a finite number".into()))?;
            Value::float(x, || "input".into()).map_err(|_| input_error(path, "NaN".into()))
        }
        AbiType::Bool => json
            .as_bool()
            .map(Value::Bool)
            .ok_or_else(|| input_error(path, "expected a boolean".into())),
        AbiType::Str => json
            .as_str()
            .map(Value::str)
            .ok_or_else(|| input_error(path, "expected a string".into())),
        AbiType::List(elem) => {
            let items = json
                .as_array()
                .ok_or_else(|| input_error(path, "expected an array".into()))?;
            let values = items
                .iter()
                .enumerate()
                .map(|(i, item)| encode(elem, item, &format!("{path}/{i}")))
                .collect::<Result<Vec<_>, _>>()?;
            let list: ValueList<'p> = values.into_iter().collect();
            Ok(Value::List(list))
        }
        AbiType::Tuple(types) => {
            let items = json
                .as_array()
                .filter(|a| a.len() == types.len())
                .ok_or_else(|| {
                    input_error(path, format!("expected an array of {} items", types.len()))
                })?;
            let values = types
                .iter()
                .zip(items)
                .enumerate()
                .map(|(i, (t, item))| encode(t, item, &format!("{path}/{i}")))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Value::Tuple(Rc::from(values)))
        }
        AbiType::Record { name, tag, fields } => {
            let object = json.as_object().ok_or_else(|| {
                input_error(path, format!("expected an object for record `{name}`"))
            })?;
            if let Some(extra) = object.keys().find(|k| !fields.iter().any(|(n, _)| n == *k)) {
                return Err(input_error(
                    path,
                    format!("field `{extra}` is not part of record `{name}`"),
                ));
            }
            let values = fields
                .iter()
                .map(|(field, t)| {
                    let child = format!("{path}/{field}");
                    let v = object.get(field).ok_or_else(|| {
                        input_error(&child, format!("missing field of record `{name}`"))
                    })?;
                    encode(t, v, &child)
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Value::Ctor(*tag, Rc::from(values)))
        }
    }
}
