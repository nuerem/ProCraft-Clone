// i18n: literal file — MCP tool errors are English protocol responses, not UI text.
//! The MCP backend over a real ProCraft session: tools, resources, batch rollback and the
//! UniFFI [`McpServer`] lifecycle the apps drive.

mod adjust;
mod animation;
mod args;
mod brushes;
mod canvas;
mod color;
mod export;
mod gallery;
mod history;
mod input;
mod layers;
mod plugins;
mod prefs;
mod resources;
mod select;
#[cfg(test)]
mod tests;
mod transform;
mod util;

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, Weak};

use parking_lot::Mutex;
use procraft_mcp::transport::{HttpHandle, spawn_http};
use procraft_mcp::{Backend, ResourceContent, Server, ToolError, ToolResult, generate_token};
use serde_json::{Map, Value};

use crate::gallery::ArtworkStore;
use crate::palettes::Palettes;
use crate::plugins::Plugins;
use crate::{CanvasSession, MobileError, PointerKind, TouchCommand};

/// A pointer that is down, in window pixels.
#[derive(Clone, Debug)]
pub(crate) struct PointerRecord {
    pub(crate) kind: PointerKind,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) pressure: f32,
    pub(crate) tilt: f32,
    pub(crate) orientation: f32,
    pub(crate) time_ms: f64,
}

fn live_sessions() -> &'static Mutex<Vec<Weak<CanvasSession>>> {
    static LIVE: OnceLock<Mutex<Vec<Weak<CanvasSession>>>> = OnceLock::new();
    LIVE.get_or_init(|| Mutex::new(Vec::new()))
}

fn active_slot() -> &'static Mutex<Option<Weak<CanvasSession>>> {
    static ACTIVE: OnceLock<Mutex<Option<Weak<CanvasSession>>>> = OnceLock::new();
    ACTIVE.get_or_init(|| Mutex::new(None))
}

/// Keeps a weak eye on every live session, so headless tools can find the app's current one.
pub(crate) fn note_session(session: &Arc<CanvasSession>) {
    let mut live = live_sessions().lock();
    live.retain(|w| w.strong_count() > 0);
    if !live.iter().any(|w| w.ptr_eq(&Arc::downgrade(session))) {
        live.push(Arc::downgrade(session));
    }
}

pub(crate) fn note_active(session: &Arc<CanvasSession>) {
    note_session(session);
    *active_slot().lock() = Some(Arc::downgrade(session));
}

pub(crate) fn active_session() -> Result<Arc<CanvasSession>, ToolError> {
    if let Some(session) = active_slot().lock().as_ref().and_then(Weak::upgrade) {
        return Ok(session);
    }
    let mut live = live_sessions().lock();
    live.retain(|w| w.strong_count() > 0);
    live.last().and_then(Weak::upgrade).ok_or_else(|| ToolError::new("No artwork is open"))
}

/// Gives a session the window and GPU it needs to draw without an app window attached.
pub(crate) fn prepare_session(session: &Arc<CanvasSession>) {
    let info = session.info();
    let w = info.width.clamp(1, 8192);
    let h = info.height.clamp(1, 8192);
    session.show_in(w, h);
    let gpu = {
        let kept = crate::device::kept();
        match kept.as_ref() {
            Some(gpu) => Some(gpu.clone()),
            None => match procraft_gpu::Gpu::headless() {
                Ok(gpu) => Some(gpu),
                Err(e) => {
                    log::warn!("MCP headless GPU unavailable: {e}");
                    None
                }
            },
        }
    };
    if let Some(gpu) = gpu {
        session.use_gpu(gpu);
    }
    note_active(session);
}

/// Runs UI-side commands returned by the touch handler.
pub(crate) fn apply_touch_commands(session: &CanvasSession, commands: &[TouchCommand]) {
    for cmd in commands {
        match cmd {
            TouchCommand::Undo => {
                let _ = session.undo();
            }
            TouchCommand::Redo => {
                let _ = session.redo();
            }
            TouchCommand::ClearLayer => session.clear_layer(),
            TouchCommand::Fit => session.fit_view(),
            _ => {}
        }
    }
}

/// The current layer's id, if the session has layers.
pub(crate) fn current_layer_id(session: &CanvasSession) -> Option<u64> {
    session.layers().into_iter().find(|l| l.current).map(|l| l.id)
}

/// A canvas-pixel point as window pixels through the view matrix.
pub(crate) fn canvas_to_window(session: &CanvasSession, x: f32, y: f32) -> (f32, f32) {
    let m = session.view_matrix();
    let a = m.first().copied().unwrap_or(1.0);
    let b = m.get(1).copied().unwrap_or(0.0);
    let c = m.get(2).copied().unwrap_or(0.0);
    let d = m.get(3).copied().unwrap_or(1.0);
    let e = m.get(4).copied().unwrap_or(0.0);
    let f = m.get(5).copied().unwrap_or(0.0);
    (a * x + c * y + e, b * x + d * y + f)
}

pub(crate) fn args_object(arguments: &Value) -> Result<&Map<String, Value>, ToolError> {
    arguments.as_object().ok_or_else(|| ToolError::invalid_params("Tool arguments must be an object"))
}

/// The host app's hooks the backend cannot do itself (paths, UI screenshot, video export, LAN IPs).
#[uniffi::export(with_foreign)]
pub trait McpHost: Send + Sync {
    fn gallery_root(&self) -> String;
    fn palettes_path(&self) -> String;
    fn plugins_dir(&self) -> String;
    fn prefs_json(&self) -> String;
    fn set_prefs_json(&self, json: String);
    fn screenshot_png(&self) -> Option<Vec<u8>>;
    fn export_mp4(&self, path: String, fps: f32) -> bool;
    fn lan_addresses(&self) -> Vec<String>;
}

/// MCP server state as the apps show it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct McpStatus {
    pub running: bool,
    pub port: u16,
    pub allow_lan: bool,
    pub token: String,
    pub urls: Vec<String>,
}

struct SnapshotState {
    session: Option<Arc<CanvasSession>>,
    dir: Option<String>,
    undo: usize,
}

/// The backend that maps MCP tools onto a gallery, palettes, plugins and a live canvas session.
pub(crate) struct CoreMcpBackend {
    pub(crate) host: Arc<dyn McpHost>,
    pub(crate) gallery: Arc<ArtworkStore>,
    pub(crate) palettes: Arc<Palettes>,
    pub(crate) plugins: Arc<Plugins>,
    pub(crate) prefs: Mutex<Map<String, Value>>,
    session: Mutex<Option<Arc<CanvasSession>>>,
    current_dir: Mutex<Option<String>>,
    pub(crate) pointers: Mutex<HashMap<u64, PointerRecord>>,
    pub(crate) clipboard: Mutex<Option<crate::layers::ThumbnailImage>>,
    pub(crate) recent_colours: Mutex<Vec<u32>>,
    next_pointer: AtomicU64,
    start: std::time::Instant,
    snapshots: Mutex<HashMap<u64, SnapshotState>>,
    next_snapshot: AtomicU64,
}

impl CoreMcpBackend {
    fn new(
        host: Arc<dyn McpHost>,
        gallery: Arc<ArtworkStore>,
        palettes: Arc<Palettes>,
        plugins: Arc<Plugins>,
        prefs: Map<String, Value>,
        session: Option<Arc<CanvasSession>>,
    ) -> Arc<Self> {
        Arc::new(CoreMcpBackend {
            host,
            gallery,
            palettes,
            plugins,
            prefs: Mutex::new(prefs),
            session: Mutex::new(session),
            current_dir: Mutex::new(None),
            pointers: Mutex::new(HashMap::new()),
            clipboard: Mutex::new(None),
            recent_colours: Mutex::new(Vec::new()),
            next_pointer: AtomicU64::new(1),
            start: std::time::Instant::now(),
            snapshots: Mutex::new(HashMap::new()),
            next_snapshot: AtomicU64::new(1),
        })
    }

    pub(crate) fn session(&self) -> Result<Arc<CanvasSession>, ToolError> {
        let session = self.session.lock().clone().ok_or_else(|| ToolError::new("No artwork is open"))?;
        note_active(&session);
        Ok(session)
    }

    pub(crate) fn current_session(&self) -> Option<Arc<CanvasSession>> {
        self.session.lock().clone()
    }

    pub(crate) fn current_dir(&self) -> Option<String> {
        self.current_dir.lock().clone()
    }

    pub(crate) fn set_current(&self, session: Option<Arc<CanvasSession>>, dir: Option<String>) {
        if let Some(session) = &session {
            note_active(session);
        }
        *self.session.lock() = session;
        *self.current_dir.lock() = dir;
        self.pointers.lock().clear();
    }

    pub(crate) fn fresh_pointer_id(&self) -> u64 {
        self.next_pointer.fetch_add(1, Ordering::Relaxed)
    }

    pub(crate) fn active_pointer_id(&self) -> Option<u64> {
        self.pointers.lock().keys().copied().max()
    }

    pub(crate) fn tick_ms(&self) -> f64 {
        self.start.elapsed().as_secs_f64() * 1000.0
    }

    fn dispatch(&self, name: &str, args: &Map<String, Value>) -> Option<ToolResult> {
        gallery::call(self, name, args)
            .or_else(|| input::call(self, name, args))
            .or_else(|| canvas::call(self, name, args))
            .or_else(|| brushes::call(self, name, args))
            .or_else(|| layers::call(self, name, args))
            .or_else(|| color::call(self, name, args))
            .or_else(|| adjust::call(self, name, args))
            .or_else(|| select::call(self, name, args))
            .or_else(|| transform::call(self, name, args))
            .or_else(|| history::call(self, name, args))
            .or_else(|| animation::call(self, name, args))
            .or_else(|| export::call(self, name, args))
            .or_else(|| prefs::call(self, name, args))
            .or_else(|| plugins::call(self, name, args))
    }
}

impl Backend for CoreMcpBackend {
    fn call_tool(&self, name: &str, arguments: &Value) -> ToolResult {
        if name == "batch.execute" {
            return resources::run_batch(self, arguments);
        }
        let args = args_object(arguments)?;
        match self.dispatch(name, args) {
            Some(result) => result,
            None => Err(ToolError::invalid_params(format!("Unknown tool: {name}"))),
        }
    }

    fn read_resource(&self, uri: &str) -> Result<ResourceContent, ToolError> {
        resources::read(self, uri)
    }

    fn snapshot(&self) -> Option<u64> {
        let token = self.next_snapshot.fetch_add(1, Ordering::Relaxed);
        let session = self.session.lock().clone();
        let dir = self.current_dir.lock().clone();
        let undo = session.as_ref().map_or(0, |s| s.steps_ahead().0);
        self.snapshots.lock().insert(token, SnapshotState { session, dir, undo });
        Some(token)
    }

    fn rollback(&self, token: u64) {
        let Some(state) = self.snapshots.lock().remove(&token) else { return };
        if let Some(session) = &state.session {
            if session.adjustment_shown().adjustment.is_some() {
                session.adjustment_end(false);
            }
            session.text_end(false);
            if session.transform_open() {
                session.transform_end(false);
            }
        }
        self.set_current(state.session.clone(), state.dir);
        if let Some(session) = state.session {
            let mut budget = 512usize;
            while let Some(delta) = session.steps_ahead().0.checked_sub(state.undo) {
                if delta == 0 || budget == 0 {
                    break;
                }
                if session.undo().is_none() {
                    break;
                }
                budget = budget.saturating_sub(1);
            }
        }
    }
}

struct Running {
    handle: HttpHandle,
    #[allow(dead_code)]
    backend: Arc<CoreMcpBackend>,
    port: u16,
    allow_lan: bool,
}

struct ServerInner {
    host: Arc<dyn McpHost>,
    running: Option<Running>,
    token: String,
    port: u16,
    allow_lan: bool,
    session: Option<Arc<CanvasSession>>,
}

/// The app-facing MCP server control object exposed through UniFFI.
#[derive(uniffi::Object)]
pub struct McpServer {
    inner: Mutex<ServerInner>,
}

fn default_gallery_root(host: &dyn McpHost) -> String {
    let root = host.gallery_root();
    if root.trim().is_empty() {
        std::env::temp_dir().join("procraft-mcp-gallery").to_string_lossy().into_owned()
    } else {
        root
    }
}

impl ServerInner {
    fn status(&self) -> McpStatus {
        let mut urls = Vec::new();
        if let Some(running) = &self.running {
            urls.push(format!("http://127.0.0.1:{}/mcp", running.port));
            if running.allow_lan {
                for addr in self.host.lan_addresses() {
                    let addr = addr.trim();
                    if addr.is_empty() {
                        continue;
                    }
                    let url = if addr.contains(':') && !addr.starts_with('[') {
                        format!("http://[{addr}]:{}/mcp", running.port)
                    } else {
                        format!("http://{addr}:{}/mcp", running.port)
                    };
                    if !urls.contains(&url) {
                        urls.push(url);
                    }
                }
            }
        }
        McpStatus {
            running: self.running.is_some(),
            port: self.running.as_ref().map_or(self.port, |r| r.port),
            allow_lan: self.running.as_ref().map_or(self.allow_lan, |r| r.allow_lan),
            token: self.token.clone(),
            urls,
        }
    }

    fn stop_running(&mut self) {
        if let Some(running) = self.running.take() {
            self.port = running.port;
            self.allow_lan = running.allow_lan;
            running.handle.stop();
        }
    }

    fn start(&mut self, port: Option<u32>, allow_lan: bool, token: Option<String>) -> Result<McpStatus, MobileError> {
        self.stop_running();
        let requested = match port {
            Some(p) => {
                u16::try_from(p).map_err(|_| MobileError::File { reason: format!("MCP port {p} is out of range") })?
            }
            None => {
                if self.port == 0 {
                    8765
                } else {
                    self.port
                }
            }
        };
        let token = match token {
            Some(t) if !t.trim().is_empty() => t,
            Some(_) => generate_token(),
            None if !self.token.is_empty() => self.token.clone(),
            None => generate_token(),
        };
        self.token = token.clone();
        let host = Arc::clone(&self.host);
        let gallery = ArtworkStore::open(default_gallery_root(host.as_ref()));
        let palettes_file = host.palettes_path();
        let palettes = if palettes_file.trim().is_empty() {
            Palettes::open(
                std::path::Path::new(&default_gallery_root(host.as_ref()))
                    .join("palettes.json")
                    .to_string_lossy()
                    .into_owned(),
            )
        } else {
            Palettes::open(palettes_file)
        };
        let plugins_dir = host.plugins_dir();
        let plugins = if plugins_dir.trim().is_empty() {
            Plugins::with_bundled(String::new())
        } else {
            Plugins::with_bundled(plugins_dir)
        };
        let prefs = serde_json::from_str::<Value>(&host.prefs_json())
            .ok()
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        let session = self.session.clone().or_else(|| active_session().ok());
        let backend = CoreMcpBackend::new(host, gallery, palettes, plugins, prefs, session);
        let server = Arc::new(Server::new(backend.clone()).with_token(Some(token)));
        let ip = if allow_lan { IpAddr::V4(Ipv4Addr::UNSPECIFIED) } else { IpAddr::V4(Ipv4Addr::LOCALHOST) };
        let addr = SocketAddr::new(ip, requested);
        let handle = spawn_http(server, addr)
            .map_err(|e| MobileError::File { reason: format!("could not start MCP server on {addr}: {e}") })?;
        let port = handle.port();
        self.running = Some(Running { handle, backend, port, allow_lan });
        self.port = port;
        self.allow_lan = allow_lan;
        Ok(self.status())
    }
}

#[uniffi::export]
impl McpServer {
    /// A stopped MCP server that takes its paths, prefs, screenshots and hooks from `host`.
    #[uniffi::constructor]
    pub fn new(host: Arc<dyn McpHost>) -> Arc<McpServer> {
        Arc::new(McpServer {
            inner: Mutex::new(ServerInner {
                host,
                running: None,
                token: String::new(),
                port: 8765,
                allow_lan: false,
                session: None,
            }),
        })
    }

    /// Starts the server on localhost (or all interfaces with `allow_lan`), at `port` or 8765.
    pub fn start(&self, port: Option<u32>, allow_lan: bool, token: Option<String>) -> Result<McpStatus, MobileError> {
        self.inner.lock().start(port, allow_lan, token)
    }

    /// Stops the server, keeping its token and port for next time.
    pub fn stop(&self) -> McpStatus {
        let mut inner = self.inner.lock();
        inner.stop_running();
        inner.status()
    }

    pub fn status(&self) -> McpStatus {
        self.inner.lock().status()
    }

    /// Replaces the token; restarts the listener when running so it takes effect at once.
    pub fn regenerate_token(&self) -> Result<McpStatus, MobileError> {
        let mut inner = self.inner.lock();
        let token = generate_token();
        inner.token = token.clone();
        if inner.running.is_some() {
            let port = inner.running.as_ref().map(|r| u32::from(r.port));
            let allow_lan = inner.running.as_ref().is_some_and(|r| r.allow_lan);
            inner.start(port, allow_lan, Some(token))
        } else {
            Ok(inner.status())
        }
    }

    /// Points the tools at `session` (the app's open artwork), or clears it.
    pub fn set_session(&self, session: Option<Arc<CanvasSession>>) {
        let mut inner = self.inner.lock();
        if let Some(s) = &session {
            note_active(s);
        }
        inner.session = session.clone();
        if let Some(running) = &inner.running {
            running.backend.set_current(session, None);
        }
    }
}
