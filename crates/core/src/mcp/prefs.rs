// i18n: literal file — MCP tool errors are English protocol responses, not UI text.
//! App preferences tools.

use procraft_mcp::{ToolError, ToolResult};
use serde_json::{Map, Value, json};

use super::CoreMcpBackend;
use super::args::{self, Args};

fn all_prefs(backend: &CoreMcpBackend) -> Map<String, Value> {
    backend.prefs.lock().clone()
}

fn persist(backend: &CoreMcpBackend, prefs: &Map<String, Value>) {
    backend.host.set_prefs_json(Value::Object(prefs.clone()).to_string());
}

fn get(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let prefs = all_prefs(backend);
    let Some(keys) = args::opt_array(args, "keys")? else {
        return args::json(json!({ "prefs": Value::Object(prefs) }));
    };
    let mut selected = Map::new();
    for key in keys {
        let Some(key) = key.as_str() else {
            return Err(ToolError::invalid_params("`keys` must be an array of strings"));
        };
        let value = prefs.get(key).cloned().unwrap_or(Value::Null);
        selected.insert(key.to_owned(), value);
    }
    args::json(json!({ "prefs": Value::Object(selected) }))
}

fn set(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let mut incoming = Map::new();
    if args::has(args, "values") {
        let values = args::req_object(args, "values")?;
        for (key, value) in values {
            incoming.insert(key.clone(), value.clone());
        }
    }
    if let Some(key) = args::opt_str(args, "key")? {
        if !args::has(args, "value") {
            return Err(ToolError::invalid_params("`value` is required with `key`"));
        }
        let value = args.get("value").cloned().unwrap_or(Value::Null);
        incoming.insert(key.to_owned(), value);
    }
    if incoming.is_empty() {
        return Err(ToolError::invalid_params("Provide `key` and `value`, or a `values` object"));
    }
    let updated = {
        let mut prefs = backend.prefs.lock();
        for (key, value) in &incoming {
            prefs.insert(key.clone(), value.clone());
        }
        prefs.clone()
    };
    persist(backend, &updated);
    let mut changed = Map::new();
    for key in incoming.keys() {
        changed.insert(key.clone(), updated.get(key).cloned().unwrap_or(Value::Null));
    }
    args::json(json!({
        "ok": true,
        "changed": Value::Object(changed),
        "prefs": Value::Object(updated),
    }))
}

pub(crate) fn call(backend: &CoreMcpBackend, name: &str, args: &Args) -> Option<ToolResult> {
    match name {
        "prefs.get" => Some(get(backend, args)),
        "prefs.set" => Some(set(backend, args)),
        _ => None,
    }
}
