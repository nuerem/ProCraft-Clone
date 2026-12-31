// i18n: literal file — MCP tool errors are English protocol responses, not UI text.
//! MCP resources and direct `batch.execute` support.

use procraft_mcp::{ImageBlock, ResourceBody, ResourceContent, ToolError, ToolOutput, ToolResult, base64_encode};
use serde_json::{Map, Value, json};

use super::args;
use super::gallery::entries_json;
use super::util;
use super::{CoreMcpBackend, brushes, canvas, color, layers};

fn text(uri: &str, mime: &str, value: Value) -> ResourceContent {
    ResourceContent { uri: uri.to_owned(), mime_type: mime.to_owned(), body: ResourceBody::Text(value.to_string()) }
}

pub(crate) fn read(backend: &CoreMcpBackend, uri: &str) -> Result<ResourceContent, ToolError> {
    match uri {
        "procraft://canvas/state" => match backend.current_session() {
            Some(session) => {
                let value = canvas::state_json(backend, &session);
                Ok(text(uri, "application/json", value))
            }
            None => Ok(text(uri, "application/json", json!({ "open": false }))),
        },
        "procraft://layers" => match backend.current_session() {
            Some(session) => Ok(text(uri, "application/json", layers::layers_json(&session))),
            None => Ok(text(uri, "application/json", json!({ "layers": [], "open": false }))),
        },
        "procraft://brushes" => Ok(text(uri, "application/json", brushes::library_json(backend))),
        "procraft://palette" => Ok(text(uri, "application/json", color::palette_resource_json(backend))),
        "procraft://gallery" => {
            let entries = backend.gallery.list(None);
            Ok(text(
                uri,
                "application/json",
                json!({ "root": backend.gallery.root(), "entries": entries_json(&entries) }),
            ))
        }
        "procraft://canvas/preview.png" => {
            let session = backend.session()?;
            let image =
                session.canvas_thumbnail(1024).ok_or_else(|| ToolError::new("Could not render a canvas preview"))?;
            let png = util::encode_thumbnail_png_limited(&image, 1024)?;
            Ok(ResourceContent {
                uri: uri.to_owned(),
                mime_type: "image/png".to_owned(),
                body: ResourceBody::Blob { base64: base64_encode(&png), mime_type: "image/png".to_owned() },
            })
        }
        other => Err(ToolError::not_found(format!("Unknown resource: {other}"))),
    }
}

fn batch_failure(
    backend: &CoreMcpBackend,
    index: usize,
    tool: &str,
    message: &str,
    token: Option<u64>,
    results: Vec<Value>,
) -> ToolError {
    let rolled_back = if let Some(token) = token {
        procraft_mcp::Backend::rollback(backend, token);
        true
    } else {
        false
    };
    let mut data = Map::new();
    data.insert("failed_step".to_owned(), json!(index));
    data.insert("tool".to_owned(), json!(tool));
    data.insert("rolled_back".to_owned(), json!(rolled_back));
    data.insert("completed".to_owned(), json!(results));
    ToolError::new(format!("Step {} ({tool}) failed: {message}", index + 1)).with_data(Value::Object(data))
}

/// Runs `batch.execute` directly against `backend` (the MCP crate's server does the same when
/// the call arrives over a transport).
pub(crate) fn run_batch(backend: &CoreMcpBackend, arguments: &Value) -> ToolResult {
    let Some(steps) = arguments.get("steps").and_then(Value::as_array) else {
        return Err(ToolError::invalid_params("`steps` must be an array of {tool, arguments}"));
    };
    if steps.is_empty() {
        return Err(ToolError::invalid_params("`steps` must not be empty"));
    }
    let atomic = arguments.get("atomic").and_then(Value::as_bool).unwrap_or(true);
    let token = if atomic { procraft_mcp::Backend::snapshot(backend) } else { None };
    let names = procraft_mcp::tool_names();
    let mut results = Vec::with_capacity(steps.len());
    let mut images: Vec<ImageBlock> = Vec::new();
    for (index, step) in steps.iter().enumerate() {
        let Some(tool) = step.get("tool").and_then(Value::as_str) else {
            return Err(batch_failure(backend, index, "?", "Each step needs a `tool` name", token, results));
        };
        if tool == "batch.execute" {
            return Err(batch_failure(backend, index, tool, "Nested batch.execute is not allowed", token, results));
        }
        if !names.contains(&tool) {
            return Err(batch_failure(backend, index, tool, &format!("Unknown tool: {tool}"), token, results));
        }
        let step_args = match step.get("arguments") {
            None | Some(Value::Null) => json!({}),
            Some(v @ Value::Object(_)) => v.clone(),
            Some(_) => {
                return Err(batch_failure(backend, index, tool, "`arguments` must be an object", token, results));
            }
        };
        match procraft_mcp::Backend::call_tool(backend, tool, &step_args) {
            Ok(out) => {
                images.extend(out.images);
                results.push(json!({ "tool": tool, "ok": true, "result": out.value }));
            }
            Err(e) => {
                return Err(batch_failure(backend, index, tool, &e.message, token, results));
            }
        }
    }
    let mut screenshot = Value::Null;
    let shot_spec = arguments.get("screenshot");
    let want_shot = matches!(shot_spec, Some(Value::Bool(true)) | Some(Value::Object(_)));
    if want_shot {
        let mut shot_args = Map::new();
        if let Some(Value::Object(map)) = shot_spec {
            for (k, v) in map {
                shot_args.insert(k.clone(), v.clone());
            }
        }
        if !shot_args.contains_key("scope") {
            shot_args.insert("scope".to_owned(), json!("canvas"));
        }
        shot_args.entry("return_base64".to_owned()).or_insert(json!(true));
        match procraft_mcp::Backend::call_tool(backend, "canvas.screenshot", &Value::Object(shot_args)) {
            Ok(out) => {
                images.extend(out.images);
                screenshot = out.value;
            }
            Err(e) => {
                return Err(batch_failure(backend, steps.len(), "canvas.screenshot", &e.message, token, results));
            }
        }
    }
    let _ = args::parse(arguments);
    Ok(ToolOutput {
        value: json!({
            "ok": true,
            "executed": results.len(),
            "results": results,
            "screenshot": screenshot,
            "rolled_back": false,
        }),
        images,
    })
}
