// i18n: literal file — MCP tool errors are English protocol responses, not UI text.
//! Layer tools: list, create, group, duplicate, delete, reorder, properties, merge, clear, fill,
//! invert, copy/paste and pixels.

use procraft_engine::document::LayerId;
use procraft_engine::geom::IRect;
use procraft_mcp::{ImageBlock, ToolError, ToolOutput, ToolResult, base64_encode};
use serde_json::{Value, json};

use super::args::{self, Args};
use super::util;
use super::{CoreMcpBackend, current_layer_id};
use crate::CanvasSession;
use crate::layers::{LayerInfo, LayerType, ThumbnailImage};

fn layer_json(layer: &LayerInfo) -> Value {
    let kind = match layer.kind {
        LayerType::Paint => "paint",
        LayerType::Group => "group",
        LayerType::Mask => "mask",
    };
    json!({
        "id": layer.id,
        "name": layer.name,
        "kind": kind,
        "visible": layer.visible,
        "opacity": layer.opacity,
        "blend": layer.blend,
        "alpha_locked": layer.alpha_lock,
        "clipped": layer.clipped,
        "locked": layer.locked,
        "current": layer.current,
        "picked": layer.picked,
        "group": layer.parent,
        "collapsed": layer.collapsed,
        "text": layer.text,
        "plugin_kind": layer.plugin_kind,
        "depth": layer.depth,
        "can_merge": layer.can_merge,
        "can_combine": layer.can_combine,
        "can_clip": layer.can_clip,
    })
}

pub(crate) fn layers_json(session: &CanvasSession) -> Value {
    let layers: Vec<Value> = session.layers().iter().map(layer_json).collect();
    json!({ "layers": layers })
}

fn layers_list(session: &CanvasSession) -> Value {
    layers_json(session).get("layers").cloned().unwrap_or_else(|| json!([]))
}

fn find_layer(session: &CanvasSession, id: u64) -> Option<LayerInfo> {
    session.layers().into_iter().find(|l| l.id == id)
}

fn target_id(session: &CanvasSession, args: &Args) -> Result<u64, ToolError> {
    match args::opt_u64(args, "id")? {
        Some(id) => Ok(id),
        None => current_layer_id(session).ok_or_else(|| ToolError::new("No current layer")),
    }
}

fn require_layer(session: &CanvasSession, id: u64) -> Result<LayerInfo, ToolError> {
    find_layer(session, id).ok_or_else(|| ToolError::new(format!("Unknown layer id {id}")))
}

pub(crate) fn call(backend: &CoreMcpBackend, name: &str, args: &Args) -> Option<ToolResult> {
    let _ = backend;
    match name {
        "layer.list" => Some(list(args)),
        "layer.create" => Some(create(args)),
        "layer.create_group" => Some(create_group(args)),
        "layer.duplicate" => Some(duplicate(args)),
        "layer.delete" => Some(delete(args)),
        "layer.reorder" => Some(reorder(args)),
        "layer.select" => Some(select(args)),
        "layer.set_props" => Some(set_props(args)),
        "layer.merge_down" => Some(merge_down(args)),
        "layer.merge_group" => Some(merge_group(args)),
        "layer.flatten" => Some(flatten(args)),
        "layer.clear" => Some(clear(args)),
        "layer.fill" => Some(fill(args)),
        "layer.invert" => Some(invert(args)),
        "layer.copy" => Some(copy(backend, args)),
        "layer.paste" => Some(paste(backend, args)),
        "layer.get_pixels" => Some(get_pixels(args)),
        "layer.set_pixels" => Some(set_pixels(args)),
        _ => None,
    }
}

fn session() -> Result<std::sync::Arc<CanvasSession>, ToolError> {
    super::active_session()
}

fn list(args: &Args) -> ToolResult {
    let _ = args;
    let s = session()?;
    let layers: Vec<Value> = s.layers().iter().map(layer_json).collect();
    let current = current_layer_id(&s);
    args::json(json!({ "layers": layers, "current": current }))
}

fn create(args: &Args) -> ToolResult {
    let s = session()?;
    if let Some(above) = args::opt_u64(args, "above_id")?
        && !s.select_layer(above)
    {
        return Err(ToolError::new(format!("Unknown layer id {above}")));
    }
    let id = s.add_layer();
    if let Some(name) = args::opt_str(args, "name")? {
        s.rename_layer(id, name.to_owned());
    }
    args::json(json!({ "ok": true, "id": id, "layers": layers_list(&s) }))
}

fn create_group(args: &Args) -> ToolResult {
    let s = session()?;
    let name = args::opt_str(args, "name")?;
    if let Some(items) = args::opt_array(args, "layers")? {
        let ids: Vec<u64> = items
            .iter()
            .map(|v| v.as_u64().ok_or_else(|| ToolError::invalid_params("`layers` must contain layer ids")))
            .collect::<Result<_, _>>()?;
        if let Some(first) = ids.first().copied() {
            if !s.select_layer(first) {
                return Err(ToolError::new(format!("Unknown layer id {first}")));
            }
            for id in ids.iter().skip(1) {
                let _ = s.pick_layer(*id);
            }
        }
    }
    let id = s.group_picked();
    if let Some(name) = name {
        s.rename_layer(id, name.to_owned());
    }
    args::json(json!({ "ok": true, "id": id, "layers": layers_list(&s) }))
}

fn duplicate(args: &Args) -> ToolResult {
    let s = session()?;
    let id = target_id(&s, args)?;
    let new_id = s.duplicate_layer(id).ok_or_else(|| ToolError::new(format!("Could not duplicate layer {id}")))?;
    args::json(json!({ "ok": true, "id": new_id, "layer": find_layer(&s, new_id).map(|l| layer_json(&l)) }))
}

fn delete(args: &Args) -> ToolResult {
    let s = session()?;
    let id = target_id(&s, args)?;
    if !s.delete_layer(id) {
        return Err(ToolError::new(format!("Could not delete layer {id}")));
    }
    args::json(json!({ "ok": true, "deleted": id, "layers": layers_list(&s) }))
}

fn reorder(args: &Args) -> ToolResult {
    let s = session()?;
    let id = args::req_u64(args, "id")?;
    let position = args::req_u32(args, "position")?;
    if !s.move_layer(id, position) {
        return Err(ToolError::new(format!("Could not move layer {id} to position {position}")));
    }
    args::json(json!({ "ok": true, "layers": layers_list(&s) }))
}

fn select(args: &Args) -> ToolResult {
    let s = session()?;
    let id = args::req_u64(args, "id")?;
    if !s.select_layer(id) {
        return Err(ToolError::new(format!("Unknown layer id {id}")));
    }
    args::json(json!({ "ok": true, "id": id, "layer": find_layer(&s, id).map(|l| layer_json(&l)) }))
}

fn set_props(args: &Args) -> ToolResult {
    let s = session()?;
    let id = target_id(&s, args)?;
    let layer = require_layer(&s, id)?;
    let mut changed = Vec::new();
    if let Some(name) = args::opt_str(args, "name")?
        && s.rename_layer(id, name.to_owned())
    {
        changed.push("name");
    }
    if let Some(visible) = args::opt_bool(args, "visible")? {
        let _ = s.set_layer_visible(id, visible);
        changed.push("visible");
    }
    if let Some(opacity) = args::opt_f64(args, "opacity")? {
        let _ = s.set_layer_opacity(id, opacity.clamp(0.0, 1.0), true);
        changed.push("opacity");
    }
    if let Some(blend) = args::opt_u32(args, "blend")? {
        let _ = s.set_layer_blend(id, blend);
        changed.push("blend");
    }
    if let Some(locked) = args::opt_bool(args, "locked")? {
        let _ = s.set_layer_locked(id, locked);
        changed.push("locked");
    }
    if let Some(alpha) = args::opt_bool(args, "alpha_locked")? {
        let _ = s.set_layer_alpha_lock(id, alpha);
        changed.push("alpha_locked");
    }
    if let Some(clipped) = args::opt_bool(args, "clipped")? {
        let _ = s.set_layer_clipped(id, clipped);
        changed.push("clipped");
    }
    if let Some(collapsed) = args::opt_bool(args, "group_collapsed")? {
        if layer.kind != LayerType::Group {
            return Err(ToolError::new("`group_collapsed` applies to a group layer"));
        }
        let _ = s.set_group_collapsed(id, collapsed);
        changed.push("group_collapsed");
    }
    args::json(json!({
        "ok": true,
        "id": id,
        "changed": changed,
        "layer": find_layer(&s, id).map(|l| layer_json(&l)),
    }))
}

fn merge_down(args: &Args) -> ToolResult {
    let s = session()?;
    let id = target_id(&s, args)?;
    if !s.merge_down(id) {
        return Err(ToolError::new(format!("Could not merge layer {id} down")));
    }
    args::json(json!({ "ok": true, "layers": layers_list(&s) }))
}

fn merge_group(args: &Args) -> ToolResult {
    let s = session()?;
    if let Some(id) = args::opt_u64(args, "id")? {
        let merged = s.flatten_group(id).ok_or_else(|| ToolError::new(format!("Could not flatten group {id}")))?;
        args::json(json!({ "ok": true, "id": merged, "layers": layers_list(&s) }))
    } else if s.merge_picked() {
        args::json(json!({ "ok": true, "layers": layers_list(&s) }))
    } else {
        Err(ToolError::new("Could not merge the current and picked layers"))
    }
}

fn flatten(args: &Args) -> ToolResult {
    let s = session()?;
    if let Some(id) = args::opt_u64(args, "id")? {
        let merged = s.flatten_group(id).ok_or_else(|| ToolError::new(format!("Could not flatten group {id}")))?;
        return args::json(json!({ "ok": true, "id": merged, "layers": layers_list(&s) }));
    }
    // Whole artwork: pick every layer and merge the chosen ones into the lowest.
    let _ = s.pick_all_layers();
    if !s.merge_picked() {
        let _ = s.select_layer(current_layer_id(&s).unwrap_or(0));
        return Err(ToolError::new("Could not flatten the artwork (some layers may be locked or grouped)"));
    }
    args::json(json!({ "ok": true, "layers": layers_list(&s) }))
}

fn clear(args: &Args) -> ToolResult {
    let s = session()?;
    let id = target_id(&s, args)?;
    require_layer(&s, id)?;
    if current_layer_id(&s) != Some(id) && !s.select_layer(id) {
        return Err(ToolError::new(format!("Unknown layer id {id}")));
    }
    s.clear_layer();
    args::json(json!({ "ok": true, "id": id, "history": super::input::history_summary(&s) }))
}

fn fill(args: &Args) -> ToolResult {
    let s = session()?;
    let id = target_id(&s, args)?;
    require_layer(&s, id)?;
    let color = match args::opt_color(args, "color")? {
        Some(c) => c,
        None => {
            let c = s.color();
            [c.first().copied().unwrap_or(0.0), c.get(1).copied().unwrap_or(0.0), c.get(2).copied().unwrap_or(0.0)]
        }
    };
    s.set_color(color[0], color[1], color[2]);
    if !s.fill_layer(id) {
        return Err(ToolError::new(format!("Could not fill layer {id} (locked, group, or alpha-locked empty)")));
    }
    args::json(json!({ "ok": true, "id": id, "color": color, "history": super::input::history_summary(&s) }))
}

fn invert(args: &Args) -> ToolResult {
    let s = session()?;
    let id = target_id(&s, args)?;
    require_layer(&s, id)?;
    if !s.invert_layer(id) {
        return Err(ToolError::new(format!("Could not invert layer {id}")));
    }
    args::json(json!({ "ok": true, "id": id, "history": super::input::history_summary(&s) }))
}

fn copy(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let s = session()?;
    let id = target_id(&s, args)?;
    let layer = require_layer(&s, id)?;
    let current = layer.current;
    let image = if current && s.has_selection() {
        s.copy_layer().ok_or_else(|| ToolError::new("Could not copy the selected pixels"))?
    } else {
        s.copy_layer_contents(id).ok_or_else(|| ToolError::new(format!("Could not read pixels of layer {id}")))?
    };
    let png = util::encode_thumbnail_png(&image)?;
    *backend.clipboard.lock() = Some(image.clone());
    Ok(ToolOutput::json(json!({
        "ok": true,
        "id": id,
        "width": image.width,
        "height": image.height,
        "png_base64": base64_encode(&png),
        "mime_type": "image/png",
    }))
    .with_image(ImageBlock::png_base64(base64_encode(&png))))
}

fn paste(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let s = session()?;
    let name = args::opt_str(args, "name")?.map(str::to_owned);
    if let Some(above) = args::opt_u64(args, "above_id")?
        && !s.select_layer(above)
    {
        return Err(ToolError::new(format!("Unknown layer id {above}")));
    }
    let new_id = if let Some(b64) = args::opt_str(args, "image_base64")? {
        let image = util::decode_base64_image(b64)?;
        s.insert_image(image, false).ok_or_else(|| ToolError::new("Could not paste image as a new layer"))?
    } else {
        let stored = backend.clipboard.lock().clone().ok_or_else(|| {
            ToolError::invalid_params("Nothing copied yet: call layer.copy or provide `image_base64`")
        })?;
        s.paste(stored).ok_or_else(|| ToolError::new("Could not paste copied pixels"))?
    };
    if let Some(name) = name {
        s.rename_layer(new_id, name);
    }
    args::json(json!({
        "ok": true,
        "id": new_id,
        "layer": find_layer(&s, new_id).map(|l| layer_json(&l)),
        "layers": layers_list(&s),
    }))
}

fn get_pixels(args: &Args) -> ToolResult {
    let s = session()?;
    let id = target_id(&s, args)?;
    require_layer(&s, id)?;
    let image =
        s.copy_layer_contents(id).ok_or_else(|| ToolError::new(format!("Could not read pixels of layer {id}")))?;
    let format = args::opt_str(args, "format")?.unwrap_or("png");
    match format {
        "raw" => {
            let straight = crate::clipboard::copy_straight(&image);
            let data = base64_encode(&straight.rgba);
            Ok(ToolOutput::json(json!({
                "id": id,
                "format": "raw",
                "width": image.width,
                "height": image.height,
                "rgba_base64": data,
            })))
        }
        "png" => {
            let png = match args::opt_u32(args, "max_side")? {
                Some(max_side) => util::encode_thumbnail_png_limited(&image, max_side)?,
                None => util::encode_thumbnail_png(&image)?,
            };
            let b64 = base64_encode(&png);
            Ok(ToolOutput::json(json!({
                "id": id,
                "format": "png",
                "width": image.width,
                "height": image.height,
                "png_base64": b64,
                "mime_type": "image/png",
            }))
            .with_image(ImageBlock::png_base64(b64)))
        }
        other => Err(ToolError::invalid_params(format!("Unknown format: {other}"))),
    }
}

fn set_pixels(args: &Args) -> ToolResult {
    let s = session()?;
    let id = target_id(&s, args)?;
    let layer = require_layer(&s, id)?;
    if layer.locked {
        return Err(ToolError::new(format!("Layer {id} is locked")));
    }
    let b64 = args::req_str(args, "image_base64")?;
    let format = args::opt_str(args, "format")?.unwrap_or("png");
    let image: ThumbnailImage = match format {
        "png" => util::decode_base64_image(b64)?,
        "raw" => {
            let width = args::req_u32(args, "width")?;
            let height = args::req_u32(args, "height")?;
            let payload = b64.split_once(',').filter(|(h, _)| h.contains("base64")).map_or(b64, |(_, r)| r);
            let bytes = procraft_mcp::base64_decode(payload)
                .map_err(|e| ToolError::invalid_params(format!("invalid base64: {e}")))?;
            if bytes.len() != (width as usize).saturating_mul(height as usize).saturating_mul(4) {
                return Err(ToolError::invalid_params("Raw RGBA length does not match width x height x 4"));
            }
            ThumbnailImage { width, height, rgba: bytes }
        }
        other => return Err(ToolError::invalid_params(format!("Unknown format: {other}"))),
    };
    let info = s.info();
    let (cw, ch) = (info.width, info.height);
    let mut full = vec![0u8; (cw as usize).saturating_mul(ch as usize).saturating_mul(4)];
    let copy_w = image.width.min(cw) as usize;
    let copy_h = image.height.min(ch) as usize;
    for y in 0..copy_h {
        for x in 0..copy_w {
            let Some(px) = image.rgba.get((y * image.width as usize + x) * 4..((y * image.width as usize + x) * 4 + 4))
            else {
                continue;
            };
            let [red, green, blue, alpha] = px else {
                continue;
            };
            let a = u16::from(*alpha);
            let dst = (y * cw as usize + x) * 4;
            if let Some(out) = full.get_mut(dst..dst + 4)
                && let [out_r, out_g, out_b, out_a] = out
            {
                *out_r = ((u16::from(*red) * a + 127) / 255) as u8;
                *out_g = ((u16::from(*green) * a + 127) / 255) as u8;
                *out_b = ((u16::from(*blue) * a + 127) / 255) as u8;
                *out_a = *alpha;
            }
        }
    }
    {
        let mut guard = s.shared.lock();
        let st = &mut *guard;
        st.finish_stroke();
        st.settle();
        st.rewrite_layer(LayerId(id), IRect::new(0, 0, cw as i32, ch as i32), full);
        s.shared.frame(st);
    }
    args::json(json!({
        "ok": true,
        "id": id,
        "width": cw,
        "height": ch,
        "history": super::input::history_summary(&s),
    }))
}
