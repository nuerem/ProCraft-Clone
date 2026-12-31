// i18n: literal file — MCP tool errors are English protocol responses, not UI text.
//! Canvas state, view, crop/resize, screenshot, guides, text and reference windows.

use procraft_mcp::{ImageBlock, ToolError, ToolOutput, ToolResult, base64_encode};
use serde_json::{Map, Value, json};

use super::args::{self, Args};
use super::util;
use super::{CoreMcpBackend, layers};
use crate::{
    CanvasSession, GuideType, GuideUnit, ReferenceShows, ReferenceView, ReferenceWindowState, SymmetryType,
    TextAlignment, TextInfo,
};

pub(crate) fn state_json(backend: &CoreMcpBackend, session: &CanvasSession) -> Value {
    let info = session.info();
    let color = session.color();
    let brush = session.current_brush();
    let background = session.background();
    let guide = session.guide();
    let adjustment = session.adjustment_shown();
    let layers_value = layers::layers_json(session);
    let current = layers_value
        .get("layers")
        .and_then(Value::as_array)
        .and_then(|items| items.iter().find(|l| l.get("current").and_then(Value::as_bool) == Some(true)))
        .cloned()
        .unwrap_or(Value::Null);
    json!({
        "open": true,
        "name": session.name(),
        "dir": backend.current_dir(),
        "width": info.width,
        "height": info.height,
        "dpi": info.dpi,
        "width_mm": info.width as f32 / info.dpi.max(0.01) * 25.4,
        "height_mm": info.height as f32 / info.dpi.max(0.01) * 25.4,
        "tool": match info.tool {
            crate::ToolKind::Paint => "paint",
            crate::ToolKind::Erase => "erase",
            crate::ToolKind::Smudge => "smudge",
        },
        "size": info.size,
        "opacity": info.opacity,
        "brush_diameter": info.brush_diameter,
        "color": color,
        "brush": {
            "id": brush.id,
            "set": brush.set,
            "index": brush.index,
            "name": brush.name,
        },
        "background": {
            "r": background.r,
            "g": background.g,
            "b": background.b,
            "visible": background.visible,
        },
        "view": super::input::view_summary(session),
        "selection": {
            "active": session.has_selection(),
            "outlines": session.selection_outlines(),
        },
        "guide": {
            "on": guide.on,
            "kind": format!("{:?}", guide.kind).to_lowercase(),
            "opacity": guide.opacity,
            "thickness": guide.thickness,
            "size": guide.size,
            "unit": format!("{:?}", guide.unit).to_lowercase(),
        },
        "adjustment": {
            "open": adjustment.adjustment.map(|a| format!("{a:?}")),
            "amount": adjustment.amount,
            "preview": adjustment.preview,
            "changed": adjustment.changed,
        },
        "layer": current,
        "layers": layers_value.get("layers").cloned().unwrap_or(Value::Array(Vec::new())),
        "history": super::input::history_summary(session),
        "can_undo": info.can_undo,
        "can_redo": info.can_redo,
        "revision": info.revision,
    })
}

fn zoom_of(session: &CanvasSession) -> f32 {
    let matrix = session.view_matrix();
    let a = matrix.first().copied().unwrap_or(1.0);
    let b = matrix.get(1).copied().unwrap_or(0.0);
    (a * a + b * b).sqrt().max(0.01)
}

fn screenshot(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let scope = args::opt_str(args, "scope")?.unwrap_or("canvas");
    let max_side = args::opt_u32(args, "max_side")?.unwrap_or(2048).clamp(1, 16384);
    let return_base64 = args::opt_bool_default(args, "return_base64", true)?;
    let mut png: Option<Vec<u8>> = None;
    let mut actual_scope = "canvas";
    if scope == "full_ui" {
        if let Some(bytes) = backend.host.screenshot_png() {
            png = Some(bytes);
            actual_scope = "full_ui";
        }
    }
    let png = match png {
        Some(bytes) => bytes,
        None => {
            let image = session
                .canvas_thumbnail(max_side)
                .ok_or_else(|| ToolError::new("Could not render the canvas screenshot"))?;
            util::encode_thumbnail_png(&image)?
        }
    };
    let (width, height) = image_size(&png);
    let mut written: Option<String> = None;
    if let Some(path) = args::opt_str(args, "path")? {
        util::write_file_bytes(path, &png)?;
        written = Some(path.to_owned());
    }
    let b64 = base64_encode(&png);
    let mut object = Map::new();
    object.insert("scope".to_owned(), json!(actual_scope));
    object.insert("width".to_owned(), json!(width));
    object.insert("height".to_owned(), json!(height));
    object.insert("bytes".to_owned(), json!(png.len()));
    object.insert("mime_type".to_owned(), json!("image/png"));
    object.insert("path".to_owned(), json!(written));
    if return_base64 || written.is_none() {
        object.insert("png_base64".to_owned(), json!(b64));
    }
    let mut out = ToolOutput::json(Value::Object(object));
    if return_base64 {
        out = out.with_image(ImageBlock::png_base64(b64));
    }
    Ok(out)
}

fn image_size(png: &[u8]) -> (u32, u32) {
    // PNG IHDR: width and height are big-endian u32 at bytes 16..24.
    let be32 = |at: usize| -> u32 { png.get(at..at + 4).map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]])) };
    if png.len() >= 24 && png.get(0..8) == Some(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        (be32(16), be32(20))
    } else {
        (0, 0)
    }
}

fn set_view(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let fit = args::opt_bool(args, "fit")?.unwrap_or(false);
    let actual = args::opt_bool(args, "actual_size")?.unwrap_or(false);
    let upright = args::opt_bool(args, "upright")?.unwrap_or(false);
    let scale = args::opt_f64(args, "scale")?;
    let rotation = args::opt_f64(args, "rotation")?;
    let pan_x = args::opt_f64(args, "pan_x")?.unwrap_or(0.0);
    let pan_y = args::opt_f64(args, "pan_y")?.unwrap_or(0.0);
    let center_x = args::opt_f64(args, "center_x")?;
    let center_y = args::opt_f64(args, "center_y")?;
    let info = session.info();
    let zoom = zoom_of(&session);
    let (ww, wh) = (info.width as f32, info.height as f32);
    if fit {
        session.fit_view();
    } else if actual {
        session.settle_to_actual_size();
    } else if upright {
        session.settle_upright();
    } else if scale.is_some() || rotation.is_some() || pan_x != 0.0 || pan_y != 0.0 {
        session.view_gesture(
            ww / 2.0,
            wh / 2.0,
            pan_x * zoom,
            pan_y * zoom,
            scale.unwrap_or(1.0).max(0.01),
            rotation.unwrap_or(0.0),
        );
    }
    if let (Some(cx), Some(cy)) = (center_x, center_y) {
        // Move the view so the canvas point (cx, cy) sits at the window middle.
        let matrix = session.view_matrix();
        let a = matrix.first().copied().unwrap_or(1.0);
        let b = matrix.get(1).copied().unwrap_or(0.0);
        let c = matrix.get(2).copied().unwrap_or(0.0);
        let d = matrix.get(3).copied().unwrap_or(1.0);
        let e = matrix.get(4).copied().unwrap_or(0.0);
        let f = matrix.get(5).copied().unwrap_or(0.0);
        let det = a * d - b * c;
        if det.abs() > 1e-6 {
            let dx = ww / 2.0 - e;
            let dy = wh / 2.0 - f;
            let cur_x = (d * dx - c * dy) / det;
            let cur_y = (-b * dx + a * dy) / det;
            let pan_x = (cx - cur_x) * zoom;
            let pan_y = (cy - cur_y) * zoom;
            session.view_gesture(ww / 2.0, wh / 2.0, pan_x, pan_y, 1.0, 0.0);
        }
    }
    args::json(json!({
        "ok": true,
        "view": super::input::view_summary(&session),
        "history": super::input::history_summary(&session),
    }))
}

fn crop_resize(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let info = session.info();
    let width = args::req_f64(args, "width")?;
    let height = args::req_f64(args, "height")?;
    let x = args::opt_f64(args, "x")?.unwrap_or((info.width as f32 - width) / 2.0);
    let y = args::opt_f64(args, "y")?.unwrap_or((info.height as f32 - height) / 2.0);
    let angle = args::opt_f64(args, "angle")?.unwrap_or(0.0);
    let resample = args::opt_bool(args, "resample")?.unwrap_or(false);
    let new_width = args::opt_u32(args, "new_width")?.unwrap_or(0);
    let new_height = args::opt_u32(args, "new_height")?.unwrap_or(0);
    let keep = args::opt_bool(args, "keep")?.unwrap_or(true);
    if width <= 0.0 || height <= 0.0 {
        return Err(ToolError::invalid_params("`width` and `height` must be positive"));
    }
    let ok = session.crop_canvas(x, y, width, height, angle, resample, new_width, new_height);
    if !ok {
        let reason = session.take_failure().unwrap_or_else(|| "crop could not be applied".to_owned());
        return Err(ToolError::new(reason));
    }
    if !keep {
        let _ = session.undo();
    }
    let now = session.info();
    args::json(json!({
        "ok": true,
        "width": now.width,
        "height": now.height,
        "dpi": now.dpi,
        "history": super::input::history_summary(&session),
    }))
}

fn guide_unit(text: &str) -> Result<GuideUnit, ToolError> {
    match text {
        "px" | "pixels" | "percent" => Ok(GuideUnit::Pixels),
        "mm" | "millimeters" => Ok(GuideUnit::Millimeters),
        "cm" | "centimeters" => Ok(GuideUnit::Centimeters),
        "in" | "inches" => Ok(GuideUnit::Inches),
        other => Err(ToolError::invalid_params(format!("Unknown guide unit: {other}"))),
    }
}

fn guide_kind(text: &str) -> Result<GuideType, ToolError> {
    match text {
        "grid" => Ok(GuideType::Grid),
        "isometric" => Ok(GuideType::Isometric),
        "perspective" => Ok(GuideType::Perspective),
        "symmetry" => Ok(GuideType::Symmetry),
        other => Err(ToolError::invalid_params(format!("Unknown guide kind: {other}"))),
    }
}

fn guide_json(session: &CanvasSession) -> Value {
    let g = session.guide();
    json!({
        "on": g.on,
        "kind": match g.kind {
            GuideType::Grid => "grid",
            GuideType::Isometric => "isometric",
            GuideType::Perspective => "perspective",
            GuideType::Symmetry => "symmetry",
        },
        "opacity": g.opacity,
        "thickness": g.thickness,
        "size": g.size,
        "unit": match g.unit {
            GuideUnit::Millimeters => "mm",
            GuideUnit::Centimeters => "cm",
            GuideUnit::Inches => "in",
            GuideUnit::Pixels => "px",
        },
        "size_label": g.size_label,
        "hue": g.hue,
        "color": g.color,
        "symmetry": match g.symmetry {
            SymmetryType::Vertical => "vertical",
            SymmetryType::Horizontal => "horizontal",
            SymmetryType::Quadrant => "quadrant",
            SymmetryType::Radial => "radial",
        },
        "rotational": g.rotational,
        "assisted": g.assisted,
        "centre": g.centre,
        "handle": g.handle,
        "vanishing": g.vanishing,
        "lines": g.lines,
    })
}

fn guides(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let mut changed = false;
    if let Some(edit) = args::opt_str(args, "edit")? {
        match edit {
            "begin" => {
                session.guide_edit_begin();
            }
            "end_keep" => {
                session.guide_edit_end(true);
            }
            "end_cancel" => {
                session.guide_edit_end(false);
            }
            other => return Err(ToolError::invalid_params(format!("Unknown guide edit: {other}"))),
        }
        changed = true;
    }
    if let Some(on) = args::opt_bool(args, "on")? {
        session.set_guide_on(on);
        changed = true;
    }
    if let Some(kind) = args::opt_str(args, "kind")? {
        session.set_guide_kind(guide_kind(kind)?);
        changed = true;
    }
    let opacity = args::opt_f64(args, "opacity")?;
    let thickness = args::opt_f64(args, "thickness")?;
    let size = args::opt_f64(args, "size")?;
    let hue = args::opt_f64(args, "hue")?;
    if opacity.is_some() || thickness.is_some() || size.is_some() || hue.is_some() {
        let cur = session.guide();
        session.set_guide_look(
            opacity.unwrap_or(cur.opacity),
            thickness.unwrap_or(cur.thickness),
            size.unwrap_or(cur.size),
            hue.unwrap_or(cur.hue),
        );
        changed = true;
    }
    if let Some(unit) = args::opt_str(args, "unit")? {
        let unit = guide_unit(unit)?;
        let length = args::opt_str(args, "length")?.unwrap_or("").to_owned();
        session.set_guide_length(length, unit);
        changed = true;
    } else if let Some(length) = args::opt_str(args, "length")? {
        let cur = session.guide();
        session.set_guide_length(length.to_owned(), cur.unit);
        changed = true;
    }
    if let Some(sym) = args::opt_str(args, "symmetry")? {
        let rotational = args::opt_bool(args, "rotational")?.unwrap_or(false);
        let kind = match sym {
            "vertical" => Some(SymmetryType::Vertical),
            "horizontal" => Some(SymmetryType::Horizontal),
            "quadrant" => Some(SymmetryType::Quadrant),
            "radial" => Some(SymmetryType::Radial),
            "none" => {
                session.set_guide_on(false);
                None
            }
            other => return Err(ToolError::invalid_params(format!("Unknown symmetry: {other}"))),
        };
        if let Some(kind) = kind {
            session.set_guide_symmetry(kind, rotational);
        }
        changed = true;
    } else if let Some(rotational) = args::opt_bool(args, "rotational")? {
        let cur = session.guide();
        session.set_guide_symmetry(cur.symmetry, rotational);
        changed = true;
    }
    if let Some(assisted) = args::opt_bool(args, "assisted")? {
        session.set_guide_assisted(assisted);
        changed = true;
    }
    if let Some(centre) = args::opt_number_list(args, "centre")? {
        if centre.len() >= 2 {
            session.move_guide_centre(centre[0], centre[1]);
            changed = true;
        }
    }
    if let Some(turn) = args::opt_number_list(args, "turn")? {
        if turn.len() >= 2 {
            session.turn_guide(turn[0], turn[1]);
            changed = true;
        }
    }
    args::json(json!({
        "ok": true,
        "changed": changed,
        "guide": guide_json(&session),
        "history": super::input::history_summary(&session),
    }))
}

fn text_info_json(info: &TextInfo) -> Value {
    json!({
        "text": info.text,
        "font": info.font,
        "style": info.style,
        "size": info.size,
        "kerning": info.kerning,
        "tracking": info.tracking,
        "leading": info.leading,
        "baseline": info.baseline,
        "opacity": info.opacity,
        "align": match info.align {
            TextAlignment::Left => "left",
            TextAlignment::Center => "center",
            TextAlignment::Right => "right",
            TextAlignment::Justify => "justify",
        },
        "underline": info.underline,
        "outline": info.outline,
        "vertical": info.vertical,
        "all_caps": info.all_caps,
        "color": [info.r, info.g, info.b],
        "x": info.x,
        "y": info.y,
        "width": info.width,
    })
}

fn text(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let id = args::opt_u64(args, "id")?;
    let mut info = match id.and_then(|id| session.layer_text(id)) {
        Some(info) => info,
        None => {
            let color = session.color();
            TextInfo {
                text: String::new(),
                font: "inter".to_owned(),
                style: "Regular".to_owned(),
                size: 40.0,
                kerning: 0.0,
                tracking: 0.0,
                leading: 0.0,
                baseline: 0.0,
                opacity: 1.0,
                align: TextAlignment::Left,
                underline: false,
                outline: false,
                vertical: false,
                all_caps: false,
                r: color.first().copied().unwrap_or(0.0),
                g: color.get(1).copied().unwrap_or(0.0),
                b: color.get(2).copied().unwrap_or(0.0),
                x: 10.0,
                y: 10.0,
                width: 0.0,
                runs: Vec::new(),
            }
        }
    };
    // Inspect only: an existing layer id with no changes asked for.
    let has_changes = [
        "text",
        "x",
        "y",
        "width",
        "font",
        "style",
        "size",
        "kerning",
        "tracking",
        "leading",
        "opacity",
        "align",
        "underline",
        "outline",
        "vertical",
        "all_caps",
        "color",
        "keep",
    ]
    .iter()
    .any(|k| args::has(args, k));
    if let Some(id) = id {
        if !has_changes {
            let Some(found) = session.layer_text(id) else {
                return Err(ToolError::new(format!("Layer {id} is not a text layer")));
            };
            return args::json(json!({ "ok": true, "layer_id": id, "text": text_info_json(&found) }));
        }
    }
    if let Some(value) = args::opt_str(args, "text")? {
        info.text = value.to_owned();
    }
    if let Some(value) = args::opt_str(args, "font")? {
        info.font = value.to_owned();
    }
    if let Some(value) = args::opt_str(args, "style")? {
        info.style = value.to_owned();
    }
    for (name, slot) in [
        ("kerning", &mut info.kerning),
        ("tracking", &mut info.tracking),
        ("leading", &mut info.leading),
        ("opacity", &mut info.opacity),
        ("width", &mut info.width),
    ] {
        if let Some(value) = args::opt_f64(args, name)? {
            *slot = value;
        }
    }
    if let Some(value) = args::opt_f64(args, "size")? {
        info.size = value.max(1.0);
    }
    if let Some(align) = args::opt_str(args, "align")? {
        info.align = match align {
            "left" => TextAlignment::Left,
            "center" | "centre" => TextAlignment::Center,
            "right" => TextAlignment::Right,
            "justify" => TextAlignment::Justify,
            other => return Err(ToolError::invalid_params(format!("Unknown alignment: {other}"))),
        };
    }
    for (name, slot) in [
        ("underline", &mut info.underline),
        ("outline", &mut info.outline),
        ("vertical", &mut info.vertical),
        ("all_caps", &mut info.all_caps),
    ] {
        if let Some(value) = args::opt_bool(args, name)? {
            *slot = value;
        }
    }
    if let Some(color) = args::opt_color(args, "color")? {
        info.r = color[0];
        info.g = color[1];
        info.b = color[2];
    }
    let x = args::opt_f64(args, "x")?;
    let y = args::opt_f64(args, "y")?;
    let keep = args::opt_bool_default(args, "keep", true)?;
    // For new text without explicit placement, place it like the app's new text tool does.
    if id.is_none() && x.is_none() && y.is_none() {
        let canvas = session.info();
        info = session.new_text_placed(info, canvas.width as f32, canvas.height as f32, 2.0);
    }
    if let Some(x) = x {
        info.x = x;
    }
    if let Some(y) = y {
        info.y = y;
    }
    info.runs.clear();
    let Some(layer_id) = session.text_begin(id, info.clone()) else {
        return Err(ToolError::new("Could not start text editing on this layer"));
    };
    if has_changes {
        let _ = session.set_text(info);
    }
    let _ = session.draw_text_into_layer();
    session.text_end(keep);
    let saved = if keep { session.layer_text(layer_id) } else { None };
    args::json(json!({
        "ok": true,
        "layer_id": if keep { Some(layer_id) } else { None },
        "text": saved.as_ref().map(text_info_json),
        "history": super::input::history_summary(&session),
    }))
}

fn reference_shows(text: &str) -> Result<ReferenceShows, ToolError> {
    match text {
        "canvas" => Ok(ReferenceShows::Canvas),
        "image" => Ok(ReferenceShows::Image),
        "face" => Ok(ReferenceShows::Face),
        "model" => Ok(ReferenceShows::Model),
        other => Err(ToolError::invalid_params(format!("Unknown reference shows: {other}"))),
    }
}

fn reference_state_json(state: &ReferenceWindowState) -> Value {
    json!({
        "shown": state.shown,
        "shows": match state.shows {
            ReferenceShows::Canvas => "canvas",
            ReferenceShows::Image => "image",
            ReferenceShows::Face => "face",
            ReferenceShows::Model => "model",
        },
        "sized": state.sized,
        "width": state.width,
        "height": state.height,
        "placed": state.placed,
        "x": state.x,
        "y": state.y,
        "canvas_view": { "zoom": state.canvas_view.zoom, "x": state.canvas_view.x, "y": state.canvas_view.y },
        "image_view": { "zoom": state.image_view.zoom, "x": state.image_view.x, "y": state.image_view.y },
    })
}

fn apply_reference_patch(
    mut state: ReferenceWindowState,
    patch: &Map<String, Value>,
) -> Result<ReferenceWindowState, ToolError> {
    if let Some(v) = patch.get("shown").and_then(Value::as_bool) {
        state.shown = v;
    }
    if let Some(v) = patch.get("width").and_then(Value::as_f64) {
        state.width = v as f32;
        state.sized = true;
    }
    if let Some(v) = patch.get("height").and_then(Value::as_f64) {
        state.height = v as f32;
        state.sized = true;
    }
    if let Some(v) = patch.get("placed").and_then(Value::as_bool) {
        state.placed = v;
    }
    if let Some(v) = patch.get("x").and_then(Value::as_f64) {
        state.x = v as f32;
        state.placed = true;
    }
    if let Some(v) = patch.get("y").and_then(Value::as_f64) {
        state.y = v as f32;
        state.placed = true;
    }
    if let Some(v) = patch.get("shows").and_then(Value::as_str) {
        state.shows = reference_shows(v)?;
    }
    for (key, slot) in [("canvas_view", &mut state.canvas_view), ("image_view", &mut state.image_view)] {
        if let Some(view) = patch.get(key).and_then(Value::as_object) {
            let mut updated = *slot;
            apply_reference_view(view, &mut updated);
            *slot = updated;
        }
    }
    Ok(state)
}

fn apply_reference_view(view: &Map<String, Value>, out: &mut ReferenceView) {
    if let Some(v) = view.get("zoom").and_then(Value::as_f64) {
        out.zoom = (v as f32).max(0.01);
    }
    if let Some(v) = view.get("x").and_then(Value::as_f64) {
        out.x = v as f32;
    }
    if let Some(v) = view.get("y").and_then(Value::as_f64) {
        out.y = v as f32;
    }
}

fn png_bytes_from_args(args: &Args) -> Result<Vec<u8>, ToolError> {
    let bytes = if let Some(path) = args::opt_str(args, "image_path")? {
        util::read_file_bytes(path)?
    } else if let Some(b64) = args::opt_str(args, "image_base64")? {
        let payload = b64.split_once(',').filter(|(h, _)| h.contains("base64")).map_or(b64, |(_, r)| r);
        procraft_mcp::base64_decode(payload).map_err(|e| ToolError::new(format!("invalid image_base64: {e}")))?
    } else {
        return Err(ToolError::invalid_params("Provide `image_base64` or `image_path`"));
    };
    let image = util::decode_image(&bytes)?;
    util::encode_png(image.width, image.height, &crate::clipboard::copy_straight(&image).rgba)
}

fn reference_window(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let action = args::req_str(args, "action")?;
    let index = args::opt_u32(args, "index")?;
    let patch = args::opt_object(args, "state")?;
    match action {
        "get" => {
            let state = match index {
                Some(i) => session.reference_window_at(i),
                None => Some(session.reference_window()),
            };
            let picture = match index {
                Some(i) => session.reference_picture_at(i),
                None => session.reference_picture(),
            };
            args::json(json!({
                "ok": true,
                "count": session.reference_window_count(),
                "state": state.as_ref().map(reference_state_json),
                "has_picture": picture.is_some(),
                "picture_base64": picture.as_ref().map(|p| base64_encode(p)),
                "mime_type": "image/png",
            }))
        }
        "set" => {
            let Some(patch) = patch else {
                return Err(ToolError::invalid_params("`state` is required for action `set`"));
            };
            match index {
                Some(i) => {
                    let base = session
                        .reference_window_at(i)
                        .ok_or_else(|| ToolError::new(format!("No reference window at index {i}")))?;
                    let next = apply_reference_patch(base, patch)?;
                    session.set_reference_window_at(i, next);
                    args::json(json!({ "ok": true, "index": i, "state": reference_state_json(&next) }))
                }
                None => {
                    let base = session.reference_window();
                    let next = apply_reference_patch(base, patch)?;
                    session.set_reference_window(next);
                    args::json(json!({ "ok": true, "state": reference_state_json(&next) }))
                }
            }
        }
        "add" => {
            let base = session.reference_window();
            let base = match index {
                Some(i) => session.reference_window_at(i).unwrap_or(base),
                None => base,
            };
            let next = match patch {
                Some(patch) => apply_reference_patch(base, patch)?,
                None => base,
            };
            let added =
                session.add_reference_window(next).ok_or_else(|| ToolError::new("Could not add a reference window"))?;
            args::json(json!({
                "ok": true,
                "index": added,
                "count": session.reference_window_count(),
                "state": reference_state_json(&next),
            }))
        }
        "remove" => {
            let i = index.ok_or_else(|| ToolError::invalid_params("`index` is required for action `remove`"))?;
            session.remove_reference_window(i);
            args::json(json!({ "ok": true, "count": session.reference_window_count() }))
        }
        "picture_set" => {
            let png = png_bytes_from_args(args)?;
            match index {
                Some(i) => session.set_reference_picture_at(i, png),
                None => session.set_reference_picture(png),
            }
            args::json(json!({ "ok": true, "index": index }))
        }
        "picture_clear" => {
            match index {
                Some(i) => session.clear_reference_picture_at(i),
                None => session.clear_reference_picture(),
            }
            args::json(json!({ "ok": true, "index": index }))
        }
        other => Err(ToolError::invalid_params(format!("Unknown reference_window action: {other}"))),
    }
}

pub(crate) fn call(backend: &CoreMcpBackend, name: &str, args: &Args) -> Option<ToolResult> {
    match name {
        "canvas.get_state" => Some({
            let s = backend.session();
            s.and_then(|session| args::json(state_json(backend, &session)))
        }),
        "canvas.screenshot" => Some(screenshot(backend, args)),
        "canvas.set_view" => Some(set_view(backend, args)),
        "canvas.crop_resize" => Some(crop_resize(backend, args)),
        "canvas.guides" => Some(guides(backend, args)),
        "canvas.text" => Some(text(backend, args)),
        "canvas.reference_window" => Some(reference_window(backend, args)),
        _ => None,
    }
}
