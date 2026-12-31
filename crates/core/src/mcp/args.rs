// i18n: literal file — MCP tool errors are English protocol responses, not UI text.
//! Typed access to MCP tool arguments, with clear `ToolError`s for missing or mistyped fields.

use procraft_mcp::{ToolError, ToolOutput, ToolResult};
use serde_json::{Map, Value};

pub(crate) type Args = Map<String, Value>;

pub(crate) fn parse(args: &Value) -> Result<&Args, ToolError> {
    args.as_object().ok_or_else(|| ToolError::invalid_params("Tool arguments must be an object"))
}

pub(crate) fn has(args: &Args, key: &str) -> bool {
    args.get(key).is_some_and(|v| !v.is_null())
}

pub(crate) fn opt_f64(args: &Args, key: &str) -> Result<Option<f32>, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_f64()
            .map(|n| Some(n as f32))
            .ok_or_else(|| ToolError::invalid_params(format!("`{key}` must be a number"))),
    }
}

pub(crate) fn opt_f64_default(args: &Args, key: &str, default: f32) -> Result<f32, ToolError> {
    Ok(opt_f64(args, key)?.unwrap_or(default))
}

pub(crate) fn req_f64(args: &Args, key: &str) -> Result<f32, ToolError> {
    opt_f64(args, key)?.ok_or_else(|| ToolError::invalid_params(format!("Missing required number `{key}`")))
}

pub(crate) fn opt_bool(args: &Args, key: &str) -> Result<Option<bool>, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_bool().map(Some).ok_or_else(|| ToolError::invalid_params(format!("`{key}` must be a boolean"))),
    }
}

pub(crate) fn opt_bool_default(args: &Args, key: &str, default: bool) -> Result<bool, ToolError> {
    Ok(opt_bool(args, key)?.unwrap_or(default))
}

pub(crate) fn req_bool(args: &Args, key: &str) -> Result<bool, ToolError> {
    opt_bool(args, key)?.ok_or_else(|| ToolError::invalid_params(format!("Missing required boolean `{key}`")))
}

pub(crate) fn opt_str<'a>(args: &'a Args, key: &str) -> Result<Option<&'a str>, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.as_str())),
        Some(_) => Err(ToolError::invalid_params(format!("`{key}` must be a string"))),
    }
}

pub(crate) fn req_str<'a>(args: &'a Args, key: &str) -> Result<&'a str, ToolError> {
    opt_str(args, key)?.ok_or_else(|| ToolError::invalid_params(format!("Missing required string `{key}`")))
}

pub(crate) fn opt_i64(args: &Args, key: &str) -> Result<Option<i64>, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_i64().map(Some).ok_or_else(|| ToolError::invalid_params(format!("`{key}` must be an integer"))),
    }
}

pub(crate) fn req_i64(args: &Args, key: &str) -> Result<i64, ToolError> {
    opt_i64(args, key)?.ok_or_else(|| ToolError::invalid_params(format!("Missing required integer `{key}`")))
}

pub(crate) fn opt_u64(args: &Args, key: &str) -> Result<Option<u64>, ToolError> {
    match opt_i64(args, key)? {
        None => Ok(None),
        Some(n) => {
            u64::try_from(n).map(Some).map_err(|_| ToolError::invalid_params(format!("`{key}` must not be negative")))
        }
    }
}

pub(crate) fn req_u64(args: &Args, key: &str) -> Result<u64, ToolError> {
    opt_u64(args, key)?.ok_or_else(|| ToolError::invalid_params(format!("Missing required integer `{key}`")))
}

pub(crate) fn opt_u32(args: &Args, key: &str) -> Result<Option<u32>, ToolError> {
    match opt_i64(args, key)? {
        None => Ok(None),
        Some(n) => u32::try_from(n)
            .map(Some)
            .map_err(|_| ToolError::invalid_params(format!("`{key}` must be between 0 and {}", u32::MAX))),
    }
}

pub(crate) fn req_u32(args: &Args, key: &str) -> Result<u32, ToolError> {
    opt_u32(args, key)?.ok_or_else(|| ToolError::invalid_params(format!("Missing required integer `{key}`")))
}

/// A 0..1 sRGB colour from a three-number array.
pub(crate) fn opt_color(args: &Args, key: &str) -> Result<Option<[f32; 3]>, ToolError> {
    let Some(value) = args.get(key).filter(|v| !v.is_null()) else { return Ok(None) };
    let Some(items) = value.as_array() else {
        return Err(ToolError::invalid_params(format!("`{key}` must be an array of three numbers")));
    };
    if items.len() < 3 {
        return Err(ToolError::invalid_params(format!("`{key}` must be an array of three numbers")));
    }
    let mut out = [0.0f32; 3];
    for (i, item) in items.iter().take(3).enumerate() {
        let Some(n) = item.as_f64() else {
            return Err(ToolError::invalid_params(format!("`{key}` must contain numbers")));
        };
        if let Some(slot) = out.get_mut(i) {
            *slot = (n as f32).clamp(0.0, 1.0);
        }
    }
    Ok(Some(out))
}

pub(crate) fn req_color(args: &Args, key: &str) -> Result<[f32; 3], ToolError> {
    opt_color(args, key)?.ok_or_else(|| ToolError::invalid_params(format!("Missing required colour `{key}`")))
}

pub(crate) fn opt_array<'a>(args: &'a Args, key: &str) -> Result<Option<&'a Vec<Value>>, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) => Ok(Some(items)),
        Some(_) => Err(ToolError::invalid_params(format!("`{key}` must be an array"))),
    }
}

pub(crate) fn opt_object<'a>(args: &'a Args, key: &str) -> Result<Option<&'a Map<String, Value>>, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(map)) => Ok(Some(map)),
        Some(_) => Err(ToolError::invalid_params(format!("`{key}` must be an object"))),
    }
}

pub(crate) fn req_object<'a>(args: &'a Args, key: &str) -> Result<&'a Map<String, Value>, ToolError> {
    opt_object(args, key)?.ok_or_else(|| ToolError::invalid_params(format!("Missing required object `{key}`")))
}

/// A numeric array (`[x, y, ...]`), clamped to numbers; returns an error on anything else.
pub(crate) fn number_list(value: &Value, what: &str) -> Result<Vec<f32>, ToolError> {
    let Some(items) = value.as_array() else {
        return Err(ToolError::invalid_params(format!("{what} must be an array of numbers")));
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Some(n) = item.as_f64() else {
            return Err(ToolError::invalid_params(format!("{what} must contain only numbers")));
        };
        out.push(n as f32);
    }
    Ok(out)
}

pub(crate) fn opt_number_list(args: &Args, key: &str) -> Result<Option<Vec<f32>>, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => number_list(value, &format!("`{key}`")).map(Some),
    }
}

pub(crate) fn json(value: Value) -> ToolResult {
    Ok(ToolOutput::json(value))
}

pub(crate) fn ok(message: impl Into<String>) -> ToolResult {
    Ok(ToolOutput::json(serde_json::json!({ "ok": true, "message": message.into() })))
}

pub(crate) fn error(message: impl Into<String>) -> ToolError {
    ToolError::new(message)
}

/// Read a required numeric field from an object used as parameters (adjustments, state).
pub(crate) fn field_f64(map: &Map<String, Value>, key: &str) -> Option<f32> {
    map.get(key).and_then(Value::as_f64).map(|n| n as f32)
}

pub(crate) fn field_bool(map: &Map<String, Value>, key: &str) -> Option<bool> {
    map.get(key).and_then(Value::as_bool)
}

pub(crate) fn field_str<'a>(map: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    map.get(key).and_then(Value::as_str)
}
