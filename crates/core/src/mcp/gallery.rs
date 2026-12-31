// i18n: literal file — MCP tool errors are English protocol responses, not UI text.
//! Gallery tools: list, create, open, close, duplicate, delete, rename, stacks and import.

use std::sync::Arc;

use procraft_mcp::{ToolError, ToolResult};
use serde_json::{Value, json};

use super::CoreMcpBackend;
use super::args::{self, Args};
use super::util;
use crate::CanvasSession;
use crate::gallery::{GalleryArtwork, GalleryEntry};

fn artwork_json(a: &GalleryArtwork, stack: Option<&str>) -> Value {
    json!({
        "kind": "artwork",
        "dir": a.dir,
        "name": a.name,
        "width": a.width,
        "height": a.height,
        "modified_ms": a.modified_ms,
        "turns": a.turns,
        "stack": stack,
    })
}

pub(crate) fn entries_json(entries: &[GalleryEntry]) -> Value {
    let mut out = Vec::new();
    for entry in entries {
        match entry {
            GalleryEntry::Artwork { artwork } => out.push(artwork_json(artwork, None)),
            GalleryEntry::Stack { dir, name, artworks } => {
                let items: Vec<Value> = artworks.iter().map(|a| artwork_json(a, Some(name.as_str()))).collect();
                out.push(json!({
                    "kind": "stack",
                    "dir": dir,
                    "name": name,
                    "count": artworks.len(),
                    "artworks": items,
                }));
            }
        }
    }
    Value::Array(out)
}

/// Every artwork in the gallery or a stack, depth first.
fn all_artworks(entries: &[GalleryEntry]) -> Vec<GalleryArtwork> {
    let mut out = Vec::new();
    for entry in entries {
        match entry {
            GalleryEntry::Artwork { artwork } => out.push(artwork.clone()),
            GalleryEntry::Stack { artworks, .. } => out.extend(artworks.iter().cloned()),
        }
    }
    out
}

fn find_stack(entries: &[GalleryEntry], wanted: &str) -> Option<String> {
    for entry in entries {
        if let GalleryEntry::Stack { dir, name, .. } = entry {
            if dir == wanted || name == wanted {
                return Some(dir.clone());
            }
        }
    }
    None
}

fn find_artwork(entries: &[GalleryEntry], dir: Option<&str>, name: Option<&str>) -> Option<GalleryArtwork> {
    let all = all_artworks(entries);
    if let Some(dir) = dir {
        if let Some(hit) = all.iter().find(|a| a.dir == dir) {
            return Some(hit.clone());
        }
        if name.is_none() {
            if let Some(hit) = all.iter().find(|a| a.dir.ends_with(&format!("/{dir}")) || a.dir.ends_with(dir)) {
                return Some(hit.clone());
            }
        }
    }
    if let Some(name) = name {
        let lower = name.to_lowercase();
        if let Some(hit) = all.iter().find(|a| a.name.to_lowercase() == lower) {
            return Some(hit.clone());
        }
    }
    None
}

fn save_and_record(
    backend: &CoreMcpBackend,
    session: Arc<CanvasSession>,
    dir: String,
    name: Option<&str>,
) -> Result<(), ToolError> {
    if let Some(name) = name {
        let _ = session.set_name(name.to_owned());
    }
    session.save(dir.clone()).map_err(|e| ToolError::new(format!("could not save artwork: {e}")))?;
    backend.set_current(Some(session), Some(dir));
    Ok(())
}

pub(crate) fn call(backend: &CoreMcpBackend, name: &str, args: &Args) -> Option<ToolResult> {
    match name {
        "gallery.list" => Some(list(backend, args)),
        "gallery.create_canvas" => Some(create_canvas(backend, args)),
        "gallery.open" => Some(open(backend, args)),
        "gallery.close" => Some(close(backend)),
        "gallery.duplicate" => Some(duplicate(backend, args)),
        "gallery.delete" => Some(delete(backend, args)),
        "gallery.rename" => Some(rename(backend, args)),
        "gallery.create_stack" => Some(create_stack(backend, args)),
        "gallery.move_to_stack" => Some(move_to_stack(backend, args)),
        "gallery.import_image_as_canvas" => Some(import_image(backend, args)),
        _ => None,
    }
}

fn list(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let stack = args::opt_str(args, "stack")?;
    let folder = match stack {
        None | Some("") => None,
        Some(name) => {
            let entries = backend.gallery.list(None);
            match find_stack(&entries, name) {
                Some(dir) => Some(dir),
                None => return Err(ToolError::new(format!("Unknown stack: {name}"))),
            }
        }
    };
    let entries = backend.gallery.list(folder);
    args::json(json!({
        "entries": entries_json(&entries),
        "root": backend.gallery.root(),
    }))
}

fn create_canvas(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let width = args::req_u32(args, "width")?.clamp(1, 16384);
    let height = args::req_u32(args, "height")?.clamp(1, 16384);
    let dpi = args::opt_f64_default(args, "dpi", 72.0)?.clamp(1.0, 1200.0);
    let background = args::opt_color(args, "background")?.unwrap_or([1.0, 1.0, 1.0]);
    let visible = args::opt_bool_default(args, "background_visible", true)?;
    let name = args::opt_str(args, "name")?.map(str::to_owned);
    let title = name.clone().unwrap_or_else(|| "Untitled Artwork".to_owned());
    let session = CanvasSession::new_custom(width, height, dpi, background.to_vec(), visible, title.clone());
    super::prepare_session(&session);
    // Save once so the folder is a real artwork, then close/record it.
    let dir = backend.gallery.new_folder(None);
    session.save(dir.clone()).map_err(|e| ToolError::new(format!("could not save new canvas: {e}")))?;
    backend.set_current(Some(session), Some(dir.clone()));
    let effective = name.as_deref().unwrap_or(&title);
    args::json(json!({
        "ok": true,
        "dir": dir,
        "name": effective,
        "width": width,
        "height": height,
        "dpi": dpi,
        "background": background,
        "background_visible": visible,
    }))
}

fn open(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let dir_arg = args::opt_str(args, "dir")?;
    let name_arg = args::opt_str(args, "name")?;
    if dir_arg.is_none() && name_arg.is_none() {
        return Err(ToolError::invalid_params("Provide `dir` or `name` of a gallery artwork"));
    }
    let entries = backend.gallery.list(None);
    let found = find_artwork(&entries, dir_arg, name_arg).ok_or_else(|| {
        ToolError::new(format!("Artwork not found in gallery: {}", dir_arg.or(name_arg).unwrap_or_default()))
    })?;
    if let Some(current) = backend.current_session() {
        if let Some(dir) = backend.current_dir() {
            let _ = current.save(dir);
        }
    }
    let session =
        CanvasSession::open(found.dir.clone()).map_err(|e| ToolError::new(format!("could not open artwork: {e}")))?;
    super::prepare_session(&session);
    backend.set_current(Some(session), Some(found.dir.clone()));
    args::json(json!({
        "ok": true,
        "dir": found.dir,
        "name": found.name,
        "width": found.width,
        "height": found.height,
    }))
}

fn close(backend: &CoreMcpBackend) -> ToolResult {
    let Some(session) = backend.current_session() else {
        return args::json(json!({ "ok": true, "closed": false, "message": "No artwork is open" }));
    };
    let mut saved = false;
    if let Some(dir) = backend.current_dir() {
        session.save(dir).map_err(|e| ToolError::new(format!("could not save artwork before closing: {e}")))?;
        saved = true;
    }
    backend.set_current(None, None);
    args::json(json!({ "ok": true, "closed": true, "saved": saved }))
}

fn duplicate(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let dir = args::req_str(args, "dir")?.to_owned();
    if !std::path::Path::new(&dir).exists() {
        return Err(ToolError::new(format!("No such artwork folder: {dir}")));
    }
    let copy = backend.gallery.duplicate(dir.clone());
    if !std::path::Path::new(&copy).exists() {
        return Err(ToolError::new("Could not duplicate artwork"));
    }
    args::json(json!({ "ok": true, "dir": copy }))
}

fn delete(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let dir = args::req_str(args, "dir")?.to_owned();
    if backend.current_dir().as_deref() == Some(dir.as_str()) {
        backend.set_current(None, None);
    }
    let removed = backend.gallery.delete(dir.clone());
    if !removed {
        return Err(ToolError::new(format!("Could not delete: {dir}")));
    }
    args::json(json!({ "ok": true, "deleted": dir }))
}

fn rename(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let dir = args::req_str(args, "dir")?.to_owned();
    let name = args::req_str(args, "name")?.to_owned();
    if !std::path::Path::new(&dir).exists() {
        return Err(ToolError::new(format!("No such artwork folder: {dir}")));
    }
    if let Some(current) = backend.current_session() {
        if backend.current_dir().as_deref() == Some(dir.as_str()) {
            let _ = current.set_name(name.clone());
        }
    }
    backend.gallery.rename(dir.clone(), name.clone());
    args::json(json!({ "ok": true, "dir": dir, "name": name }))
}

fn resolve_dirs(backend: &CoreMcpBackend, dirs: Option<&Vec<Value>>) -> Result<Vec<String>, ToolError> {
    let Some(items) = dirs else { return Ok(Vec::new()) };
    let entries = backend.gallery.list(None);
    let all = all_artworks(&entries);
    let mut out = Vec::new();
    for item in items {
        let Some(text) = item.as_str() else {
            return Err(ToolError::invalid_params("`dirs` must contain folder names or strings"));
        };
        if let Some(hit) =
            find_artwork(&entries, Some(text), None).or_else(|| all.iter().find(|a| a.name == text).cloned())
        {
            out.push(hit.dir);
        } else if std::path::Path::new(text).exists() {
            out.push(text.to_owned());
        } else {
            return Err(ToolError::new(format!("Artwork not found: {text}")));
        }
    }
    Ok(out)
}

fn create_stack(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let name = args::req_str(args, "name")?.to_owned();
    let dirs = resolve_dirs(backend, args::opt_array(args, "dirs")?)?;
    let dir = backend.gallery.stack(dirs);
    backend.gallery.rename_stack(dir.clone(), name.clone());
    args::json(json!({ "ok": true, "dir": dir, "name": name }))
}

fn move_to_stack(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let dir = args::req_str(args, "dir")?.to_owned();
    let stack = args::opt_str(args, "stack")?.filter(|s| !s.is_empty());
    let into = match stack {
        None => backend.gallery.root(),
        Some(name) => {
            let entries = backend.gallery.list(None);
            if let Some(stack_dir) = find_stack(&entries, name) {
                stack_dir
            } else {
                return Err(ToolError::new(format!("Unknown stack: {name}")));
            }
        }
    };
    backend.gallery.move_entry(dir.clone(), 0, Some(into.clone()));
    args::json(json!({ "ok": true, "dir": dir, "stack": stack }))
}

fn import_image(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let path = args::opt_str(args, "path")?;
    let b64 = args::opt_str(args, "image_base64")?;
    let bytes = match (path, b64) {
        (Some(path), _) => util::read_file_bytes(path)?,
        (None, Some(b64)) => {
            let payload = b64.split_once(',').filter(|(h, _)| h.contains("base64")).map_or(b64, |(_, r)| r);
            procraft_mcp::base64_decode(payload).map_err(|e| ToolError::new(format!("invalid image_base64: {e}")))?
        }
        (None, None) => return Err(ToolError::invalid_params("Provide `path` or `image_base64`")),
    };
    let image = util::decode_image(&bytes)?;
    let name = args::opt_str(args, "name")?.unwrap_or("Imported Image").to_owned();
    let session = CanvasSession::from_image(image.clone(), name.clone());
    super::prepare_session(&session);
    let dir = backend.gallery.new_folder(None);
    save_and_record(backend, session, dir.clone(), None)?;
    args::json(json!({
        "ok": true,
        "dir": dir,
        "name": name,
        "width": image.width,
        "height": image.height,
    }))
}
