// i18n: literal file — MCP tool errors are English protocol responses, not UI text.
//! Brush tools: the library, current brush, selection, settings, import and test strokes.

use procraft_mcp::{ImageBlock, ToolError, ToolOutput, ToolResult, base64_encode};
use serde_json::{Map, Value, json};

use super::CoreMcpBackend;
use super::args::{self, Args};
use super::util;
use crate::{BrushInfo, BrushSetInfo, CanvasSession};

fn brush_json(b: &BrushInfo) -> Value {
    json!({ "id": b.id, "set": b.set, "index": b.index, "name": b.name })
}

fn set_json(s: &BrushSetInfo) -> Value {
    json!({
        "id": s.id,
        "name": s.name,
        "icon": s.icon,
        "chosen": s.chosen,
        "brushes": s.brushes.iter().map(brush_json).collect::<Vec<_>>(),
    })
}

pub(crate) fn library_json(backend: &CoreMcpBackend) -> Value {
    match backend.current_session().or_else(|| super::active_session().ok()) {
        Some(session) => {
            let sets: Vec<Value> = session.brush_library().iter().map(set_json).collect();
            json!({ "sets": sets, "brush": brush_json(&session.current_brush()) })
        }
        None => json!({ "sets": [], "brush": null }),
    }
}

fn sets_json(sets: &[BrushSetInfo]) -> Vec<Value> {
    sets.iter().map(set_json).collect()
}

/// Resolve a `set` argument given as an index or a name against the library.
fn resolve_set(sets: &[BrushSetInfo], value: Option<&Value>) -> Result<usize, ToolError> {
    let Some(value) = value.filter(|v| !v.is_null()) else {
        return Ok(0);
    };
    if let Some(n) = value.as_i64() {
        let index = usize::try_from(n).map_err(|_| ToolError::invalid_params("`set` must not be negative"))?;
        if index < sets.len() {
            return Ok(index);
        }
        return Err(ToolError::new(format!("No brush set at index {index}")));
    }
    if let Some(name) = value.as_str() {
        if let Ok(index) = name.parse::<usize>() {
            if index < sets.len() {
                return Ok(index);
            }
        }
        let lower = name.to_lowercase();
        if let Some((index, _)) = sets.iter().enumerate().find(|(_, s)| s.name.to_lowercase() == lower) {
            return Ok(index);
        }
        if let Some((index, _)) = sets.iter().enumerate().find(|(_, s)| s.name.to_lowercase().contains(&lower)) {
            return Ok(index);
        }
        return Err(ToolError::new(format!("No brush set named `{name}`")));
    }
    Err(ToolError::invalid_params("`set` must be an index or a name"))
}

fn find_brush(sets: &[BrushSetInfo], id: u64) -> Option<(usize, u32)> {
    for (set_index, set) in sets.iter().enumerate() {
        if let Some(brush) = set.brushes.iter().find(|b| b.id == id) {
            return Some((set_index, brush.index));
        }
    }
    None
}

fn list_sets(backend: &CoreMcpBackend) -> ToolResult {
    let session = backend.session()?;
    let sets = session.brush_library();
    let brush = session.current_brush();
    args::json(json!({
        "sets": sets_json(&sets),
        "current": brush_json(&brush),
    }))
}

fn list(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let sets = session.brush_library();
    match args.get("set").filter(|v| !v.is_null()) {
        Some(value) => {
            let index = resolve_set(&sets, Some(value))?;
            let Some(set) = sets.get(index) else {
                return Err(ToolError::new("Brush set not found"));
            };
            args::json(json!({ "set": set_json(set), "sets": sets_json(&sets) }))
        }
        None => args::json(json!({ "sets": sets_json(&sets), "current": brush_json(&session.current_brush()) })),
    }
}

fn select(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    if let Some(id) = args::opt_u64(args, "id")? {
        if !session.select_brush_by_id(id) {
            return Err(ToolError::new(format!("No brush with id {id}")));
        }
    } else {
        let sets = session.brush_library();
        let set_index = resolve_set(&sets, args.get("set"))?;
        let set = sets.get(set_index).ok_or_else(|| ToolError::new("Brush set not found"))?;
        let index = args::opt_u32(args, "index")?.unwrap_or(0);
        let Some(brush) = set.brushes.get(index as usize) else {
            return Err(ToolError::new(format!("No brush at index {index} in set `{}`", set.name)));
        };
        if !session.select_brush_by_id(brush.id) && !session.select_brush(set_index as u32, index) {
            return Err(ToolError::new(format!("Could not select brush `{}`", brush.name)));
        }
    }
    let current = session.current_brush();
    args::json(json!({
        "ok": true,
        "brush": brush_json(&current),
        "sets": sets_json(&session.brush_library()),
    }))
}

fn set_size_opacity(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    if let Some(size) = args::opt_f64(args, "size")? {
        session.set_brush_size(size.clamp(0.0, 1.0));
    }
    if let Some(opacity) = args::opt_f64(args, "opacity")? {
        session.set_brush_opacity(opacity.clamp(0.0, 1.0));
    }
    let info = session.info();
    args::json(json!({
        "ok": true,
        "size": info.size,
        "opacity": info.opacity,
        "brush_diameter": info.brush_diameter,
    }))
}

fn create(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let sets = session.brush_library();
    let set_index = match args.get("set").filter(|v| !v.is_null()) {
        Some(_) => resolve_set(&sets, args.get("set"))?,
        None => 0,
    };
    let set = sets.get(set_index).ok_or_else(|| ToolError::new("No brush set to add a brush to"))?;
    let before: Vec<u64> = set.brushes.iter().map(|b| b.id).collect();
    let Some(mut new_id) = session.new_brush_by_id(set.id) else {
        return Err(ToolError::new(format!("Could not create a brush in set `{}`", set.name)));
    };
    if new_id == 0 {
        // Fall back to finding the new brush by comparing the set's list.
        if let Some(next) = session.brush_library().get(set_index) {
            if let Some(added) = next.brushes.iter().find(|b| !before.contains(&b.id)) {
                new_id = added.id;
            }
        }
    }
    if let Some(name) = args::opt_str(args, "name")? {
        if new_id != 0 {
            let _ = session.rename_brush_by_id(new_id, name.to_owned());
        }
    }
    if new_id != 0 {
        let _ = session.select_brush_by_id(new_id);
    }
    let current = session.current_brush();
    args::json(json!({
        "ok": true,
        "id": new_id,
        "brush": brush_json(&current),
        "sets": sets_json(&session.brush_library()),
    }))
}

fn duplicate(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let id = args::req_u64(args, "id")?;
    let before: Vec<u64> = session.brush_library().iter().flat_map(|s| s.brushes.iter().map(|b| b.id)).collect();
    if !session.duplicate_brush_by_id(id) {
        return Err(ToolError::new(format!("Could not duplicate brush {id}")));
    }
    let sets = session.brush_library();
    let new_id =
        sets.iter().flat_map(|s| s.brushes.iter()).find(|b| !before.contains(&b.id)).map(|b| b.id).unwrap_or(0);
    args::json(json!({
        "ok": true,
        "id": new_id,
        "source_id": id,
        "sets": sets_json(&sets),
    }))
}

fn delete(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let id = args::req_u64(args, "id")?;
    if !session.delete_brush_by_id(id) {
        return Err(ToolError::new(format!("Could not delete brush {id}")));
    }
    args::json(json!({
        "ok": true,
        "deleted": id,
        "current": brush_json(&session.current_brush()),
        "sets": sets_json(&session.brush_library()),
    }))
}

fn setting_keys(args: &Args) -> Result<Vec<String>, ToolError> {
    if let Some(keys) = args::opt_array(args, "keys")? {
        let mut out = Vec::with_capacity(keys.len());
        for key in keys {
            let Some(key) = key.as_str() else {
                return Err(ToolError::invalid_params("`keys` must contain strings"));
            };
            out.push(key.to_owned());
        }
        return Ok(out);
    }
    Ok(procraft_engine::studio::DRAWN.iter().map(|k| (*k).to_owned()).collect())
}

/// Runs `read` with `brush_id` selected in the studio, restoring the previous brush afterwards.
fn with_brush_studio<T>(
    session: &CanvasSession,
    brush_id: Option<u64>,
    keep: bool,
    body: impl FnOnce(&CanvasSession) -> T,
) -> Result<T, ToolError> {
    let previous = session.current_brush().id;
    let switching = brush_id.filter(|id| *id != previous && *id != 0);
    if let Some(id) = switching {
        if !session.select_brush_by_id(id) {
            return Err(ToolError::new(format!("No brush with id {id}")));
        }
    }
    session.studio_begin();
    let result = body(session);
    session.studio_end(keep);
    if let Some(previous) = switching.and(previous != 0) {
        let _ = session.select_brush_by_id(previous);
    }
    Ok(result)
}

fn get_settings(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let id = args::opt_u64(args, "id")?;
    let keys = setting_keys(args)?;
    let values = with_brush_studio(&session, id, false, |s| s.studio_settings(keys.clone()))?;
    let mut settings = Map::new();
    for (key, value) in keys.iter().zip(values) {
        settings.insert(key.clone(), json!(value));
    }
    let brush = session.current_brush();
    args::json(json!({
        "id": id.unwrap_or(brush.id),
        "name": brush.name,
        "settings": settings,
    }))
}

fn update_settings(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let id = args::opt_u64(args, "id")?;
    let target = id.unwrap_or_else(|| session.current_brush().id);
    if target == 0 {
        return Err(ToolError::new("No current brush to update"));
    }
    if let Some(reset) = args::opt_bool(args, "reset")? {
        if reset {
            let _ = session.reset_brush_by_id(target);
        }
    }
    if let Some(name) = args::opt_str(args, "name")? {
        let _ = session.rename_brush_by_id(target, name.to_owned());
    }
    if let Some(settings) = args::opt_object(args, "settings")? {
        if !settings.is_empty() {
            with_brush_studio(&session, Some(target), true, |s| {
                for (key, value) in settings {
                    if let Some(value) = value.as_f64() {
                        s.set_studio_setting(key.clone(), value as f32);
                    }
                }
            })?;
        }
    }
    let keys = setting_keys(args)?;
    let values = with_brush_studio(&session, Some(target), false, |s| s.studio_settings(keys.clone()))?;
    let mut settings = Map::new();
    for (key, value) in keys.iter().zip(values) {
        settings.insert(key.clone(), json!(value));
    }
    let brush = session.brush_by_id(target).unwrap_or_else(|| session.current_brush());
    args::json(json!({
        "ok": true,
        "id": id.unwrap_or(brush.id),
        "brush": brush_json(&brush),
        "settings": settings,
        "sets": sets_json(&session.brush_library()),
    }))
}

fn import(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let bytes = if let Some(path) = args::opt_str(args, "path")? {
        util::read_file_bytes(path)?
    } else if let Some(b64) = args::opt_str(args, "data_base64")? {
        let payload = b64.split_once(',').filter(|(h, _)| h.contains("base64")).map_or(b64, |(_, r)| r);
        procraft_mcp::base64_decode(payload).map_err(|e| ToolError::new(format!("invalid data_base64: {e}")))?
    } else {
        return Err(ToolError::invalid_params("Provide `path` or `data_base64`"));
    };
    let file_name = args::opt_str(args, "file_name")?.map(str::to_owned);
    let sets = session.brush_library();
    let current = session.current_brush();
    let shown = sets.get(current.set as usize).map_or(0, |s| s.id);
    let Some(set_index) = session.import_any_brushes(bytes, file_name, shown) else {
        return Err(ToolError::new("The file contained no brushes ProCraft can import"));
    };
    let sets = session.brush_library();
    args::json(json!({
        "ok": true,
        "set_index": set_index,
        "set": sets.get(set_index as usize).map(set_json),
        "sets": sets_json(&sets),
    }))
}

fn test_stroke(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let width = args::opt_u32(args, "width")?.unwrap_or(256).clamp(16, 4096);
    let height = args::opt_u32(args, "height")?.unwrap_or(256).clamp(16, 4096);
    let sets = session.brush_library();
    let (set_index, index) = if let Some(id) = args::opt_u64(args, "brush_id")? {
        find_brush(&sets, id).ok_or_else(|| ToolError::new(format!("No brush with id {id}")))?
    } else {
        let set_index = resolve_set(&sets, args.get("set"))?;
        let set = sets.get(set_index).ok_or_else(|| ToolError::new("Brush set not found"))?;
        let index = args::opt_u32(args, "index")?.unwrap_or(0);
        if index as usize >= set.brushes.len() {
            return Err(ToolError::new(format!("No brush at index {index} in set `{}`", set.name)));
        }
        (set_index, index)
    };
    let image = session
        .brush_preview(set_index as u32, index, width, height)
        .or_else(|| session.studio_preview(width, height))
        .ok_or_else(|| ToolError::new("Could not render a test stroke for this brush"))?;
    let png = util::encode_thumbnail_png_limited(&image, width.max(height))?;
    let b64 = base64_encode(&png);
    Ok(ToolOutput::json(json!({
        "ok": true,
        "set": set_index,
        "index": index,
        "width": image.width,
        "height": image.height,
        "png_base64": b64,
        "mime_type": "image/png",
    }))
    .with_image(ImageBlock::png_base64(b64)))
}

pub(crate) fn call(backend: &CoreMcpBackend, name: &str, args: &Args) -> Option<ToolResult> {
    match name {
        "brush.list_sets" => Some(list_sets(backend)),
        "brush.list" => Some(list(backend, args)),
        "brush.select" => Some(select(backend, args)),
        "brush.set_size_opacity" => Some(set_size_opacity(backend, args)),
        "brush.create" => Some(create(backend, args)),
        "brush.duplicate" => Some(duplicate(backend, args)),
        "brush.delete" => Some(delete(backend, args)),
        "brush.get_settings" => Some(get_settings(backend, args)),
        "brush.update_settings" => Some(update_settings(backend, args)),
        "brush.import" => Some(import(backend, args)),
        "brush.test_stroke" => Some(test_stroke(backend, args)),
        _ => None,
    }
}
