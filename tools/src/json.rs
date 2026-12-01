//! Reading the JSON that seats and saves report, failing where Python's subscripts
//! raised.
use anyhow::{Context, Result};
use serde_json::Value;

/// `value` at `pointer`, failing when it is missing, as Python's `KeyError` and
/// `IndexError` did.
pub fn at<'a>(value: &'a Value, pointer: &str) -> Result<&'a Value> {
    value
        .pointer(pointer)
        .with_context(|| format!("The seat or save reported no {pointer}"))
}

/// The list at `pointer`.
pub fn list<'a>(value: &'a Value, pointer: &str) -> Result<&'a Vec<Value>> {
    at(value, pointer)?
        .as_array()
        .with_context(|| format!("The seat or save reported no list at {pointer}"))
}

/// The last item of the list at `pointer`, Python's `[-1]`.
pub fn last<'a>(value: &'a Value, pointer: &str) -> Result<&'a Value> {
    list(value, pointer)?
        .last()
        .with_context(|| format!("The seat or save reported an empty {pointer}"))
}

/// The string at `pointer`, failing when it is missing or not a string.
pub fn text<'a>(value: &'a Value, pointer: &str) -> Result<&'a str> {
    at(value, pointer)?
        .as_str()
        .with_context(|| format!("The seat or save reported no text at {pointer}"))
}

/// The number at `pointer`, failing when it is missing or not a number.
pub fn number(value: &Value, pointer: &str) -> Result<f64> {
    at(value, pointer)?
        .as_f64()
        .with_context(|| format!("The seat or save reported no number at {pointer}"))
}

/// The array `value` must be, which Python indexed without a default: `what` names
/// it when it is not one.
pub fn array<'a>(value: &'a Value, what: &str) -> Result<&'a [Value]> {
    value
        .as_array()
        .map(Vec::as_slice)
        .with_context(|| format!("The seat reported no {what} array"))
}

/// Python's `value is None` for a member it indexed.
pub fn is_none(reply: &Value, pointer: &str) -> Result<bool> {
    Ok(at(reply, pointer)?.is_null())
}

/// A value as Python's f-string writes it: a string without its quotes.
pub fn plain(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}
