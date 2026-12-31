// i18n: literal file — MCP backend tests use protocol strings, not UI text.
//! End-to-end tests of the MCP backend over a real headless session and of the server lifecycle.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use procraft_mcp::{Backend, ResourceBody, base64_decode};
use serde_json::{Map, Value, json};

use super::{CoreMcpBackend, McpHost, McpServer};
use crate::gallery::ArtworkStore;
use crate::palettes::Palettes;
use crate::plugins::Plugins;

struct TestHost {
    root: PathBuf,
    prefs: Mutex<String>,
}

impl TestHost {
    fn new(name: &str) -> Arc<Self> {
        let root = std::env::temp_dir().join(format!("procraft-mcp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("gallery")).unwrap();
        std::fs::create_dir_all(root.join("plugins")).unwrap();
        Arc::new(TestHost { root, prefs: Mutex::new("{}".to_owned()) })
    }

    fn path(&self, part: &str) -> String {
        self.root.join(part).to_string_lossy().into_owned()
    }
}

impl McpHost for TestHost {
    fn gallery_root(&self) -> String {
        self.path("gallery")
    }

    fn palettes_path(&self) -> String {
        self.path("palettes.json")
    }

    fn plugins_dir(&self) -> String {
        self.path("plugins")
    }

    fn prefs_json(&self) -> String {
        self.prefs.lock().clone()
    }

    fn set_prefs_json(&self, json: String) {
        *self.prefs.lock() = json;
    }

    fn screenshot_png(&self) -> Option<Vec<u8>> {
        None
    }

    fn export_mp4(&self, _path: String, _fps: f32) -> bool {
        false
    }

    fn lan_addresses(&self) -> Vec<String> {
        Vec::new()
    }
}

fn backend(host: &Arc<TestHost>) -> Arc<CoreMcpBackend> {
    let host_dyn: Arc<dyn McpHost> = host.clone();
    CoreMcpBackend::new(
        host_dyn,
        ArtworkStore::open(host.path("gallery")),
        Palettes::open(host.path("palettes.json")),
        Plugins::with_bundled(host.path("plugins")),
        Map::new(),
        None,
    )
}

fn call(backend: &CoreMcpBackend, tool: &str, args: Value) -> Value {
    let out = backend.call_tool(tool, &args).unwrap_or_else(|e| panic!("{tool} failed: {}", e.message));
    out.value
}

fn decode_png(value: &Value) -> image::RgbaImage {
    assert_eq!(value["mime_type"], "image/png", "{value}");
    let bytes = base64_decode(value["png_base64"].as_str().unwrap()).unwrap();
    assert_eq!(bytes.get(0..8), Some(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A][..]), "PNG signature");
    image::load_from_memory(&bytes).unwrap().to_rgba8()
}

fn red_pixels(image: &image::RgbaImage) -> usize {
    image.pixels().filter(|p| p.0[0] > 180 && p.0[1] < 90 && p.0[2] < 90 && p.0[3] > 128).count()
}

#[test]
fn backend_drives_canvas_input_layers_history_and_png() {
    if procraft_gpu::Gpu::headless().is_err() {
        eprintln!("skipped: no headless GPU");
        return;
    }
    let host = TestHost::new("backend");
    let backend = backend(&host);

    // gallery.create_canvas makes a real artwork folder and opens it.
    let created = call(&backend, "gallery.create_canvas", json!({ "width": 128, "height": 128, "name": "MCP Test" }));
    assert_eq!(created["ok"].as_bool(), Some(true), "{created}");
    assert_eq!(created["width"].as_u64(), Some(128));
    assert_eq!(created["height"].as_u64(), Some(128));
    assert_eq!(created["name"], "MCP Test");
    let dir = created["dir"].as_str().unwrap().to_owned();
    assert!(std::path::Path::new(&dir).is_dir(), "{dir}");
    let listed = call(&backend, "gallery.list", json!({}));
    assert!(
        listed["entries"].as_array().unwrap().iter().any(|e| e["dir"] == dir.as_str() && e["name"] == "MCP Test"),
        "{listed}"
    );

    // Layers: start with one, create another, rename and set opacity, duplicate, delete.
    let layers = call(&backend, "layer.list", json!({}));
    assert_eq!(layers["layers"].as_array().unwrap().len(), 1, "{layers}");
    let created_layer = call(&backend, "layer.create", json!({ "name": "Ink" }));
    assert_eq!(created_layer["layers"].as_array().unwrap().len(), 2, "{created_layer}");
    let ink_id = created_layer["id"].as_u64().unwrap();
    let props = call(&backend, "layer.set_props", json!({ "id": ink_id, "name": "Ink Layer", "opacity": 0.8 }));
    assert_eq!(props["layer"]["name"], "Ink Layer", "{props}");
    assert!((props["layer"]["opacity"].as_f64().unwrap() - 0.8).abs() < 1e-4, "{props}");
    let changed: Vec<&str> = props["changed"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(changed.contains(&"name") && changed.contains(&"opacity"), "{props}");
    let duplicated = call(&backend, "layer.duplicate", json!({ "id": ink_id }));
    let copy_id = duplicated["id"].as_u64().unwrap();
    assert_ne!(copy_id, ink_id);
    let deleted = call(&backend, "layer.delete", json!({ "id": copy_id }));
    assert_eq!(deleted["layers"].as_array().unwrap().len(), 2, "{deleted}");
    let selected = call(&backend, "layer.select", json!({ "id": ink_id }));
    assert_eq!(selected["layer"]["current"].as_bool(), Some(true), "{selected}");

    // A blank canvas screenshots as a valid white PNG.
    let blank = call(&backend, "canvas.screenshot", json!({ "max_side": 128 }));
    assert_eq!(blank["scope"], "canvas");
    assert_eq!(blank["width"].as_u64(), Some(128));
    assert_eq!(blank["height"].as_u64(), Some(128));
    let blank_img = decode_png(&blank);
    assert!(
        blank_img.pixels().all(|p| p.0[0] > 240 && p.0[1] > 240 && p.0[2] > 240 && p.0[3] == 255),
        "a new canvas with the default white background should be white"
    );

    // Pointer input: down/move/up paints a red stroke through the real touch handler.
    call(&backend, "brush.update_settings", json!({ "settings": { "streamline": 0.0 }, "keys": ["streamline"] }));
    let colored = call(&backend, "color.set", json!({ "r": 1.0, "g": 0.0, "b": 0.0 }));
    assert_eq!(colored["hex"], "#FF0000", "{colored}");
    let down = call(&backend, "input.pointer_down", json!({ "x": 16.0, "y": 16.0, "pointer": "finger" }));
    assert_eq!(down["ok"].as_bool(), Some(true), "{down}");
    let pointer = down["id"].as_u64().unwrap();
    for (x, y) in [(32.0, 32.0), (64.0, 64.0), (96.0, 96.0)] {
        let moved = call(&backend, "input.pointer_move", json!({ "id": pointer, "x": x, "y": y }));
        assert_eq!(moved["ok"].as_bool(), Some(true), "{moved}");
    }
    let up = call(&backend, "input.pointer_up", json!({ "id": pointer, "x": 112.0, "y": 112.0 }));
    assert_eq!(up["ok"].as_bool(), Some(true), "{up}");
    assert_eq!(up["history"]["can_undo"].as_bool(), Some(true), "{up}");
    let painted = call(&backend, "canvas.screenshot", json!({ "max_side": 128 }));
    let painted_img = decode_png(&painted);
    assert!(red_pixels(&painted_img) > 0, "expected red pixels after the stroke");
    assert!(painted["bytes"].as_u64().unwrap() > 0);

    // History: undo removes the stroke, redo restores it.
    let stack = call(&backend, "history.get_stack", json!({}));
    assert!(stack["undo_count"].as_u64().unwrap() >= 1, "{stack}");
    let undone = call(&backend, "history.undo", json!({ "steps": 1 }));
    assert_eq!(undone["undone"], 1, "{undone}");
    let after_undo = decode_png(&call(&backend, "canvas.screenshot", json!({ "max_side": 128 })));
    assert_eq!(red_pixels(&after_undo), 0, "undo should clear the stroke");
    let redone = call(&backend, "history.redo", json!({ "steps": 1 }));
    assert_eq!(redone["redone"], 1, "{redone}");
    let after_redo = decode_png(&call(&backend, "canvas.screenshot", json!({ "max_side": 128 })));
    assert!(red_pixels(&after_redo) > 0, "redo should restore the stroke");

    // A failed atomic batch rolls the session back to where it began.
    let failed = backend
        .call_tool(
            "batch.execute",
            &json!({
                "steps": [
                    { "tool": "layer.create", "arguments": { "name": "Temporary" } },
                    { "tool": "layer.delete", "arguments": { "id": 999_999_999u64 } }
                ],
                "atomic": true
            }),
        )
        .unwrap_err();
    assert!(failed.message.contains("Step 2"), "{}", failed.message);
    assert_eq!(failed.data.unwrap()["rolled_back"].as_bool(), Some(true));
    let after_batch = call(&backend, "layer.list", json!({}));
    assert_eq!(after_batch["layers"].as_array().unwrap().len(), 2, "{after_batch}");

    // Resources serve live state, layers, gallery and a PNG preview.
    let state = backend.read_resource("procraft://canvas/state").unwrap();
    let ResourceBody::Text(text) = state.body else { panic!("canvas/state should be JSON text") };
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["open"].as_bool(), Some(true));
    assert_eq!(value["name"], "MCP Test");
    assert_eq!(value["width"].as_u64(), Some(128));
    assert_eq!(value["dir"], dir.as_str());
    let layers_resource = backend.read_resource("procraft://layers").unwrap();
    let ResourceBody::Text(text) = layers_resource.body else { panic!("layers should be JSON text") };
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["layers"].as_array().unwrap().len(), 2);
    let gallery_resource = backend.read_resource("procraft://gallery").unwrap();
    let ResourceBody::Text(text) = gallery_resource.body else { panic!("gallery should be JSON text") };
    let value: Value = serde_json::from_str(&text).unwrap();
    assert!(value["entries"].as_array().unwrap().iter().any(|e| e["dir"] == dir.as_str()));
    let preview = backend.read_resource("procraft://canvas/preview.png").unwrap();
    assert_eq!(preview.mime_type, "image/png");
    let ResourceBody::Blob { base64, .. } = preview.body else { panic!("preview should be a blob") };
    let bytes = base64_decode(&base64).unwrap();
    assert_eq!(bytes.get(0..8), Some(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A][..]));

    // Closing saves and stores the artwork for the gallery.
    let closed = call(&backend, "gallery.close", json!({}));
    assert_eq!(closed["closed"].as_bool(), Some(true), "{closed}");
    assert_eq!(closed["saved"].as_bool(), Some(true), "{closed}");
}

fn http_request(port: u16, request: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

#[test]
fn mcp_server_lifecycle_starts_stops_and_authenticates() {
    let host = TestHost::new("server");
    let host_dyn: Arc<dyn McpHost> = host;
    let server = McpServer::new(host_dyn);
    let initial = server.status();
    assert!(!initial.running);
    assert!(initial.urls.is_empty());

    let started = server.start(Some(0), false, None).expect("MCP server should bind an ephemeral port");
    assert!(started.running);
    assert!(started.port > 0);
    assert!(!started.allow_lan);
    assert!(started.token.starts_with("pc_"));
    assert_eq!(started.urls, vec![format!("http://127.0.0.1:{}/mcp", started.port)]);

    let health = http_request(started.port, "GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    assert!(health.starts_with("HTTP/1.1 200"), "{health}");

    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }).to_string();
    let denied_req = format!(
        "POST /mcp HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    );
    let denied = http_request(started.port, &denied_req);
    assert!(denied.starts_with("HTTP/1.1 401"), "{denied}");
    assert!(denied.contains("WWW-Authenticate: Bearer"), "{denied}");

    let allowed_req = format!(
        "POST /mcp HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
        started.token,
        body.len(),
        body
    );
    let allowed = http_request(started.port, &allowed_req);
    assert!(allowed.starts_with("HTTP/1.1 200"), "{allowed}");
    assert!(allowed.contains("gallery.create_canvas") && allowed.contains("batch.execute"), "{allowed}");

    let stopped = server.stop();
    assert!(!stopped.running);
    assert!(stopped.urls.is_empty());
    assert_eq!(stopped.token, started.token);
    assert_eq!(stopped.port, started.port);

    let renewed = server.regenerate_token().expect("token regeneration");
    assert!(renewed.token.starts_with("pc_"));
    assert_ne!(renewed.token, started.token);

    let restarted = server.start(Some(0), false, None).expect("MCP server should restart");
    assert!(restarted.running);
    assert_eq!(restarted.token, renewed.token);
    assert_eq!(restarted.urls, vec![format!("http://127.0.0.1:{}/mcp", restarted.port)]);
    server.stop();
}
