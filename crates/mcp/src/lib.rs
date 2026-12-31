//! ProCraft's Model Context Protocol (MCP) server.
//!
//! This crate is protocol and transport only: the catalog of tools, JSON-RPC 2.0 framing,
//! resources, atomic `batch.execute`, authorization and the stdio, Streamable HTTP/SSE and
//! WebSocket transports. Everything a tool does is routed through [`Backend`], which
//! `procraft-core` implements over the real session, gesture handler, gallery, plugins and tools.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

pub mod transport;

pub const SERVER_NAME: &str = "procraft";
pub const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");
const CATALOG_JSON: &str = include_str!("catalog.json");

const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];
const DEFAULT_PROTOCOL_VERSION: &str = "2025-03-26";

const INSTRUCTIONS: &str = "ProCraft is a painting and animation app. Use gallery.create_canvas to start a canvas, then brush.select, color.set and input.stroke or input.pointer_* to draw. Layer, selection, adjustment, transform, history, animation and export tools act on the same live session as the app UI. Read procraft://canvas/state for a quick overview. Canvas coordinates are canvas pixels unless a tool says otherwise.";

/// The MCP tool catalog: every tool with its description and JSON Schema, parsed once.
pub fn catalog() -> &'static [Value] {
    static CATALOG: OnceLock<Vec<Value>> = OnceLock::new();
    CATALOG.get_or_init(|| serde_json::from_str(CATALOG_JSON).unwrap_or_default())
}

/// Names of all tools in the catalog.
pub fn tool_names() -> Vec<&'static str> {
    catalog().iter().filter_map(|t| t.get("name").and_then(Value::as_str)).collect()
}

fn catalog_schema(name: &str) -> Option<&'static Value> {
    catalog().iter().find(|t| t.get("name").and_then(Value::as_str) == Some(name))
}

/// An image returned by a tool (base64 data and MIME type).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageBlock {
    pub data: String,
    pub mime_type: String,
}

impl ImageBlock {
    pub fn png_base64(data: impl Into<String>) -> Self {
        ImageBlock { data: data.into(), mime_type: "image/png".to_owned() }
    }
}

/// The result of a tool call: a JSON value and any images to attach as MCP image content.
#[derive(Clone, Debug, Default)]
pub struct ToolOutput {
    pub value: Value,
    pub images: Vec<ImageBlock>,
}

impl ToolOutput {
    pub fn json(value: Value) -> Self {
        ToolOutput { value, images: Vec::new() }
    }

    pub fn with_image(mut self, image: ImageBlock) -> Self {
        self.images.push(image);
        self
    }
}

/// A tool failure. A `protocol_code` turns it into a JSON-RPC error; otherwise `tools/call`
/// answers with `isError: true` and the message as text.
#[derive(Clone, Debug)]
pub struct ToolError {
    pub message: String,
    pub protocol_code: Option<i64>,
    pub data: Option<Value>,
}

impl ToolError {
    pub fn new(message: impl Into<String>) -> Self {
        ToolError { message: message.into(), protocol_code: None, data: None }
    }

    pub fn invalid_params(message: impl Into<String>) -> Self {
        ToolError::new(message).with_protocol(-32602)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        ToolError::new(message).with_protocol(-32002)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        ToolError { message: message.into(), protocol_code: None, data: None }
    }

    pub fn with_protocol(mut self, code: i64) -> Self {
        self.protocol_code = Some(code);
        self
    }

    pub fn with_data(mut self, data: Value) -> Self {
        self.data = Some(data);
        self
    }
}

impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ToolError {}

pub type ToolResult = Result<ToolOutput, ToolError>;

/// Resource body: text JSON or binary base64.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResourceBody {
    Text(String),
    Blob { base64: String, mime_type: String },
}

/// One resource read.
#[derive(Clone, Debug)]
pub struct ResourceContent {
    pub uri: String,
    pub mime_type: String,
    pub body: ResourceBody,
}

/// A resource listed by `resources/list`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceSpec {
    pub uri: String,
    pub name: String,
    pub description: String,
    pub mime_type: String,
}

/// The six resources every ProCraft MCP backend exposes.
pub fn default_resources() -> Vec<ResourceSpec> {
    let spec = |uri: &str, name: &str, description: &str, mime_type: &str| ResourceSpec {
        uri: uri.to_owned(),
        name: name.to_owned(),
        description: description.to_owned(),
        mime_type: mime_type.to_owned(),
    };
    vec![
        spec(
            "procraft://canvas/state",
            "Canvas state",
            "Current artwork, size, view matrix, selection, tool, colour and brush state",
            "application/json",
        ),
        spec(
            "procraft://layers",
            "Layers",
            "The current layer stack with ids, names, visibility, opacity and blend modes",
            "application/json",
        ),
        spec("procraft://brushes", "Brushes", "Brush sets and current brush of the brush library", "application/json"),
        spec("procraft://palette", "Palette", "Active palette and recently used colours", "application/json"),
        spec("procraft://gallery", "Gallery", "Saved gallery artworks and stacks", "application/json"),
        spec("procraft://canvas/preview.png", "Canvas preview", "A PNG preview of the current canvas", "image/png"),
    ]
}

/// What the protocol server calls into: the real core session, gallery, plugins and preferences.
pub trait Backend: Send + Sync {
    /// Run one catalog tool. `arguments` is always a JSON object (possibly empty).
    fn call_tool(&self, name: &str, arguments: &Value) -> ToolResult;

    /// Read one `procraft://` resource.
    fn read_resource(&self, uri: &str) -> Result<ResourceContent, ToolError>;

    /// Resources listed by `resources/list`; defaults to [`default_resources`].
    fn list_resources(&self) -> Vec<ResourceSpec> {
        default_resources()
    }

    /// Capture a rollback token for `batch.execute`, if the backend can undo a batch.
    fn snapshot(&self) -> Option<u64> {
        None
    }

    /// Roll the session back to a token from [`Backend::snapshot`].
    fn rollback(&self, _token: u64) {}
}

/// Server identity reported by `initialize`.
#[derive(Clone, Debug)]
pub struct ServerInfo {
    pub name: String,
    pub version: String,
    pub instructions: String,
}

impl Default for ServerInfo {
    fn default() -> Self {
        ServerInfo {
            name: SERVER_NAME.to_owned(),
            version: SERVER_VERSION.to_owned(),
            instructions: INSTRUCTIONS.to_owned(),
        }
    }
}

/// JSON-RPC 2.0 + MCP server over any [`Backend`]. Transports share one `Arc<Server>`.
pub struct Server {
    backend: Arc<dyn Backend>,
    token: Option<String>,
    info: ServerInfo,
}

impl Server {
    pub fn new(backend: Arc<dyn Backend>) -> Self {
        Server { backend, token: None, info: ServerInfo::default() }
    }

    pub fn with_token(mut self, token: Option<String>) -> Self {
        self.token = token.filter(|t| !t.is_empty());
        self
    }

    pub fn with_info(mut self, info: ServerInfo) -> Self {
        self.info = info;
        self
    }

    pub fn set_token(&mut self, token: Option<String>) {
        self.token = token.filter(|t| !t.is_empty());
    }

    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    pub fn backend(&self) -> &Arc<dyn Backend> {
        &self.backend
    }

    pub fn info(&self) -> &ServerInfo {
        &self.info
    }

    /// Whether a presented token is accepted (always true when no token is configured).
    pub fn authorize(&self, presented: Option<&str>) -> bool {
        match self.token.as_deref() {
            None => true,
            Some(expected) => presented.is_some_and(|p| constant_time_eq(p, expected)),
        }
    }

    /// Whether an HTTP request's Authorization header, X-MCP-Token header or `token` query
    /// parameter authorizes it.
    pub fn authorize_request(
        &self,
        authorization: Option<&str>,
        x_mcp_token: Option<&str>,
        query_token: Option<&str>,
    ) -> bool {
        if self.token.is_none() {
            return true;
        }
        let bearer = authorization.and_then(bearer_token);
        self.authorize(bearer.or(x_mcp_token).or(query_token))
    }

    /// Handle one JSON-RPC message (single request, notification or batch). `None` means the
    /// message was a notification or all-notification batch and needs no reply.
    pub fn handle_json(&self, text: &str) -> Option<String> {
        match serde_json::from_str::<Value>(text) {
            Ok(value) => self.handle_value(&value).map(|v| v.to_string()),
            Err(e) => Some(error_response(Value::Null, -32700, &format!("Parse error: {e}"), None).to_string()),
        }
    }

    pub fn handle_value(&self, request: &Value) -> Option<Value> {
        if let Some(batch) = request.as_array() {
            if batch.is_empty() {
                return Some(error_response(Value::Null, -32600, "Invalid Request: empty batch", None));
            }
            let mut answers = Vec::new();
            for item in batch {
                if let Some(answer) = self.handle_one(item) {
                    answers.push(answer);
                }
            }
            if answers.is_empty() { None } else { Some(Value::Array(answers)) }
        } else {
            self.handle_one(request)
        }
    }

    fn handle_one(&self, request: &Value) -> Option<Value> {
        let Some(obj) = request.as_object() else {
            return Some(error_response(Value::Null, -32600, "Invalid Request", None));
        };
        let id = obj.get("id").cloned();
        let method = obj.get("method").and_then(Value::as_str);
        if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return respond(id, Err((-32600, "Invalid Request: jsonrpc must be \"2.0\"".to_owned(), None)));
        }
        let Some(method) = method else {
            return respond(id, Err((-32600, "Invalid Request: missing method".to_owned(), None)));
        };
        let params = obj.get("params").cloned().unwrap_or(Value::Null);
        match method {
            "notifications/initialized"
            | "notifications/cancelled"
            | "notifications/progress"
            | "notifications/roots/list_changed" => None,
            "initialize" => respond(id, Ok(self.initialize_result(&params))),
            "ping" => respond(id, Ok(json!({}))),
            "logging/setLevel" => respond(id, Ok(json!({}))),
            "tools/list" => respond(id, Ok(json!({ "tools": catalog() }))),
            "tools/call" => match self.handle_tools_call(&params) {
                Ok(result) => respond(id, Ok(result)),
                Err(e) => {
                    if let Some(code) = e.protocol_code {
                        respond(id, Err((code, e.message, e.data)))
                    } else {
                        respond(id, Ok(tool_error_result(&e.message, None)))
                    }
                }
            },
            "resources/list" => {
                let resources: Vec<Value> = self
                    .backend
                    .list_resources()
                    .into_iter()
                    .map(|r| json!({ "uri": r.uri, "name": r.name, "description": r.description, "mimeType": r.mime_type }))
                    .collect();
                respond(id, Ok(json!({ "resources": resources })))
            }
            "resources/templates/list" => respond(id, Ok(json!({ "resourceTemplates": [] }))),
            "resources/read" => respond(id, self.handle_resources_read(&params)),
            "prompts/list" => respond(id, Ok(json!({ "prompts": [] }))),
            _ => respond(id, Err((-32601, format!("Method not found: {method}"), None))),
        }
    }

    fn initialize_result(&self, params: &Value) -> Value {
        let requested = params.get("protocolVersion").and_then(Value::as_str);
        let version = requested.filter(|v| PROTOCOL_VERSIONS.contains(v)).unwrap_or(DEFAULT_PROTOCOL_VERSION);
        json!({
            "protocolVersion": version,
            "capabilities": {
                "tools": { "listChanged": false },
                "resources": { "subscribe": false, "listChanged": false },
                "logging": {}
            },
            "serverInfo": { "name": self.info.name, "version": self.info.version },
            "instructions": self.info.instructions
        })
    }

    fn handle_resources_read(&self, params: &Value) -> Result<Value, (i64, String, Option<Value>)> {
        let Some(uri) = params.get("uri").and_then(Value::as_str) else {
            return Err((-32602, "Missing resource uri".to_owned(), None));
        };
        match self.backend.read_resource(uri) {
            Ok(content) => {
                let item = match content.body {
                    ResourceBody::Text(text) => json!({
                        "uri": content.uri, "mimeType": content.mime_type, "text": text
                    }),
                    ResourceBody::Blob { base64, mime_type } => json!({
                        "uri": content.uri, "mimeType": mime_type, "blob": base64
                    }),
                };
                Ok(json!({ "contents": [item] }))
            }
            Err(e) => Err((e.protocol_code.unwrap_or(-32000), e.message, e.data)),
        }
    }

    fn handle_tools_call(&self, params: &Value) -> Result<Value, ToolError> {
        let Some(name) = params.get("name").and_then(Value::as_str) else {
            return Err(ToolError::invalid_params("Missing tool name"));
        };
        if catalog_schema(name).is_none() {
            return Err(ToolError::invalid_params(format!("Unknown tool: {name}")));
        }
        let arguments = match params.get("arguments") {
            None | Some(Value::Null) => json!({}),
            Some(v @ Value::Object(_)) => v.clone(),
            Some(_) => return Err(ToolError::invalid_params("Tool arguments must be an object")),
        };
        if name == "batch.execute" {
            return match self.run_batch(&arguments) {
                Ok(out) => Ok(tool_output_result(out)),
                Err(e) => Err(e),
            };
        }
        match self.backend.call_tool(name, &arguments) {
            Ok(out) => Ok(tool_output_result(out)),
            Err(e) => {
                if e.protocol_code.is_some() {
                    Err(e)
                } else {
                    Ok(tool_error_result(&e.message, e.data))
                }
            }
        }
    }

    /// `batch.execute`: run steps in order, roll back on failure when atomic, optionally capture a
    /// final screenshot. Nested batches are rejected.
    pub fn run_batch(&self, arguments: &Value) -> ToolResult {
        let Some(steps) = arguments.get("steps").and_then(Value::as_array) else {
            return Err(ToolError::invalid_params("`steps` must be an array of {tool, arguments}"));
        };
        if steps.is_empty() {
            return Err(ToolError::invalid_params("`steps` must not be empty"));
        }
        let atomic = arguments.get("atomic").and_then(Value::as_bool).unwrap_or(true);
        let token = if atomic { self.backend.snapshot() } else { None };
        let mut results = Vec::with_capacity(steps.len());
        let mut images: Vec<ImageBlock> = Vec::new();
        for (index, step) in steps.iter().enumerate() {
            let Some(tool) = step.get("tool").and_then(Value::as_str) else {
                return Err(self.batch_failure(index, "?", "Each step needs a `tool` name", token, results));
            };
            if tool == "batch.execute" {
                return Err(self.batch_failure(index, tool, "Nested batch.execute is not allowed", token, results));
            }
            if catalog_schema(tool).is_none() {
                return Err(self.batch_failure(index, tool, &format!("Unknown tool: {tool}"), token, results));
            }
            let args = match step.get("arguments") {
                None | Some(Value::Null) => json!({}),
                Some(v @ Value::Object(_)) => v.clone(),
                Some(_) => {
                    return Err(self.batch_failure(index, tool, "`arguments` must be an object", token, results));
                }
            };
            match self.backend.call_tool(tool, &args) {
                Ok(out) => {
                    images.extend(out.images);
                    results.push(json!({ "tool": tool, "ok": true, "result": out.value }));
                }
                Err(e) => {
                    return Err(self.batch_failure(index, tool, &e.message, token, results));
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
            match self.backend.call_tool("canvas.screenshot", &Value::Object(shot_args)) {
                Ok(out) => {
                    images.extend(out.images);
                    screenshot = out.value;
                }
                Err(e) => {
                    return Err(self.batch_failure(steps.len(), "canvas.screenshot", &e.message, token, results));
                }
            }
        }
        Ok(ToolOutput {
            value: json!({
                "ok": true,
                "executed": results.len(),
                "results": results,
                "screenshot": screenshot,
                "rolled_back": false
            }),
            images,
        })
    }

    fn batch_failure(
        &self,
        index: usize,
        tool: &str,
        message: &str,
        token: Option<u64>,
        results: Vec<Value>,
    ) -> ToolError {
        let rolled_back = if let Some(token) = token {
            self.backend.rollback(token);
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
}

fn respond(id: Option<Value>, outcome: Result<Value, (i64, String, Option<Value>)>) -> Option<Value> {
    let id = id?;
    Some(match outcome {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message, data)) => error_response(id, code, &message, data),
    })
}

fn error_response(id: Value, code: i64, message: &str, data: Option<Value>) -> Value {
    let mut error = Map::new();
    error.insert("code".to_owned(), json!(code));
    error.insert("message".to_owned(), json!(message));
    if let Some(data) = data {
        error.insert("data".to_owned(), data);
    }
    json!({ "jsonrpc": "2.0", "id": id, "error": Value::Object(error) })
}

fn tool_result_json(content: Vec<Value>, is_error: bool, structured: Option<Value>) -> Value {
    let mut map = Map::new();
    map.insert("content".to_owned(), Value::Array(content));
    map.insert("isError".to_owned(), Value::Bool(is_error));
    if let Some(structured) = structured {
        map.insert("structuredContent".to_owned(), structured);
    }
    Value::Object(map)
}

fn tool_output_result(out: ToolOutput) -> Value {
    let mut content = Vec::new();
    if !out.value.is_null() {
        content.push(json!({ "type": "text", "text": out.value.to_string() }));
    }
    for image in out.images {
        content.push(json!({ "type": "image", "data": image.data, "mimeType": image.mime_type }));
    }
    let structured = if out.value.is_object() { Some(out.value) } else { None };
    tool_result_json(content, false, structured)
}

fn tool_error_result(message: &str, data: Option<Value>) -> Value {
    let text = match data {
        Some(data) => format!("{message}\n{}", data),
        None => message.to_owned(),
    };
    tool_result_json(vec![json!({ "type": "text", "text": text })], true, None)
}

/// The token from an `Authorization` header, accepting `Bearer <token>` (case-insensitive scheme).
pub fn bearer_token(header: &str) -> Option<&str> {
    let trimmed = header.trim();
    let (scheme, rest) = trimmed.split_once(' ')?;
    if scheme.eq_ignore_ascii_case("bearer") {
        let token = rest.trim();
        if token.is_empty() { None } else { Some(token) }
    } else {
        None
    }
}

/// Constant-time string comparison for tokens.
pub fn constant_time_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    diff == 0
}

/// A fresh bearer token for an MCP server (`pc_` followed by 48 hex characters).
pub fn generate_token() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut hasher = Sha256::new();
    hasher.update(now.to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    hasher.update(count.to_le_bytes());
    let digest = hasher.finalize();
    let mut out = String::from("pc_");
    for byte in digest.iter().take(24) {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Standard base64 encoding (for images and other binary payloads in tool results).
pub fn base64_encode(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// Standard base64 decoding, ignoring ASCII whitespace.
pub fn base64_decode(text: &str) -> Result<Vec<u8>, String> {
    use base64::Engine as _;
    let trimmed: String = text.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    base64::engine::general_purpose::STANDARD.decode(trimmed).map_err(|e| format!("invalid base64: {e}"))
}

/// Key/value preferences snapshot used by `prefs.get`.
pub fn preferences_json(values: BTreeMap<String, Value>) -> Value {
    let mut map = Map::new();
    for (k, v) in values {
        map.insert(k, v);
    }
    Value::Object(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_has_every_required_tool_and_schema() {
        let names = tool_names();
        assert_eq!(names.len(), catalog().len());
        for required in [
            "gallery.list",
            "gallery.create_canvas",
            "gallery.open",
            "gallery.close",
            "gallery.duplicate",
            "gallery.delete",
            "gallery.rename",
            "gallery.create_stack",
            "gallery.move_to_stack",
            "gallery.import_image_as_canvas",
            "input.pointer_down",
            "input.pointer_move",
            "input.pointer_up",
            "input.pointer_cancel",
            "input.tap",
            "input.double_tap",
            "input.long_press",
            "input.stroke",
            "input.gesture",
            "input.key",
            "canvas.get_state",
            "canvas.screenshot",
            "canvas.set_view",
            "canvas.crop_resize",
            "canvas.guides",
            "canvas.text",
            "canvas.reference_window",
            "brush.list_sets",
            "brush.list",
            "brush.select",
            "brush.set_size_opacity",
            "brush.create",
            "brush.duplicate",
            "brush.delete",
            "brush.get_settings",
            "brush.update_settings",
            "brush.import",
            "brush.test_stroke",
            "layer.list",
            "layer.create",
            "layer.create_group",
            "layer.duplicate",
            "layer.delete",
            "layer.reorder",
            "layer.select",
            "layer.set_props",
            "layer.merge_down",
            "layer.merge_group",
            "layer.flatten",
            "layer.clear",
            "layer.fill",
            "layer.invert",
            "layer.copy",
            "layer.paste",
            "layer.get_pixels",
            "layer.set_pixels",
            "color.set",
            "color.eyedrop",
            "color.get_history",
            "color.fill_drop",
            "palette.list",
            "palette.create",
            "palette.update",
            "palette.delete",
            "adjust.apply",
            "adjust.preview",
            "select.automatic",
            "select.freehand",
            "select.shape",
            "select.feather",
            "select.invert",
            "select.clear",
            "select.get_bounds",
            "transform.start",
            "transform.apply",
            "transform.cancel",
            "recolor.apply",
            "history.undo",
            "history.redo",
            "history.get_stack",
            "animation.toggle",
            "animation.list_frames",
            "animation.add_frame",
            "animation.delete_frame",
            "animation.set_settings",
            "export.image",
            "export.animation",
            "export.timelapse",
            "prefs.get",
            "prefs.set",
            "plugins.list",
            "plugins.enable",
            "plugins.disable",
            "plugins.get_controls",
            "plugins.set_control",
            "batch.execute",
        ] {
            assert!(names.contains(&required), "missing tool {required}");
        }
        for tool in catalog() {
            assert_eq!(tool.get("inputSchema").and_then(|s| s.get("type")).and_then(Value::as_str), Some("object"));
        }
        let create = catalog_schema("gallery.create_canvas").unwrap();
        let required: Vec<&str> =
            create["inputSchema"]["required"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert_eq!(required, vec!["width", "height"]);
    }

    #[test]
    fn token_generation_is_unique_and_prefixed() {
        let a = generate_token();
        let b = generate_token();
        assert!(a.starts_with("pc_") && a.len() == 51, "{a}");
        assert_ne!(a, b);
        assert!(constant_time_eq(&a, &a));
        assert!(!constant_time_eq(&a, &b));
        assert_eq!(bearer_token("Bearer abc"), Some("abc"));
        assert_eq!(bearer_token("bearer  abc "), Some("abc"));
        assert_eq!(bearer_token("Basic abc"), None);
    }
}
