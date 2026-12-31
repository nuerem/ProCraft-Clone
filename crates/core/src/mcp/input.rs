// i18n: literal file — MCP tool errors are English protocol responses, not UI text.
//! Input tools: pointer events, taps, strokes, gestures and keyboard shortcuts.

use procraft_mcp::{ToolError, ToolResult};
use serde_json::json;

use super::args::{self, Args};
use super::{CoreMcpBackend, PointerRecord, apply_touch_commands};
use crate::{CanvasSession, KeyShortcut, PenSample, PointerKind, TouchCommand};

fn pointer_kind(name: Option<&str>) -> Result<PointerKind, ToolError> {
    match name.unwrap_or("finger").to_ascii_lowercase().as_str() {
        "finger" | "touch" => Ok(PointerKind::Finger),
        "stylus" | "pen" => Ok(PointerKind::Stylus),
        "eraser" | "stylus_eraser" | "stylus-eraser" => Ok(PointerKind::StylusEraser),
        "mouse" | "pointer" => Ok(PointerKind::Mouse),
        other => Err(ToolError::invalid_params(format!("Unknown pointer kind: {other}"))),
    }
}

fn canvas_to_window(session: &CanvasSession, x: f32, y: f32) -> (f32, f32) {
    let m = session.view_matrix();
    let a = m.first().copied().unwrap_or(1.0);
    let b = m.get(1).copied().unwrap_or(0.0);
    let c = m.get(2).copied().unwrap_or(0.0);
    let d = m.get(3).copied().unwrap_or(1.0);
    let e = m.get(4).copied().unwrap_or(0.0);
    let f = m.get(5).copied().unwrap_or(0.0);
    (a * x + c * y + e, b * x + d * y + f)
}

fn window_to_canvas(session: &CanvasSession, x: f32, y: f32) -> (f32, f32) {
    let m = session.view_matrix();
    let a = m.first().copied().unwrap_or(1.0);
    let b = m.get(1).copied().unwrap_or(0.0);
    let c = m.get(2).copied().unwrap_or(0.0);
    let d = m.get(3).copied().unwrap_or(1.0);
    let e = m.get(4).copied().unwrap_or(0.0);
    let f = m.get(5).copied().unwrap_or(0.0);
    let det = a * d - b * c;
    if det.abs() < 1e-9 {
        return (x, y);
    }
    let (px, py) = (x - e, y - f);
    ((d * px - c * py) / det, (-b * px + a * py) / det)
}

fn make_sample(rec: &PointerRecord) -> PenSample {
    PenSample {
        x: rec.x,
        y: rec.y,
        pressure: rec.pressure,
        tilt: rec.tilt,
        orientation: rec.orientation,
        time_ms: rec.time_ms,
        roll: 0.0,
    }
}

fn touch_commands_json(commands: &[TouchCommand]) -> Vec<&'static str> {
    commands.iter().map(command_name).collect()
}

fn command_name(cmd: &TouchCommand) -> &'static str {
    match cmd {
        TouchCommand::Undo => "undo",
        TouchCommand::Redo => "redo",
        TouchCommand::ClearLayer => "clear_layer",
        TouchCommand::Fit => "fit",
        TouchCommand::QuickShapeLast => "quickshape_last",
        TouchCommand::ShapeSnapped => "shape_snapped",
        TouchCommand::ShapeChanged => "shape_changed",
        TouchCommand::ShapeEnded => "shape_ended",
        TouchCommand::StrokeEnded => "stroke_ended",
        TouchCommand::ViewMoved => "view_moved",
        TouchCommand::ViewSettles => "view_settles",
        TouchCommand::Pick { .. } => "pick",
        TouchCommand::PickDone => "pick_done",
        TouchCommand::PickCancel => "pick_cancel",
        TouchCommand::CopyPaste => "copy_paste",
        TouchCommand::QuickMenu { .. } => "quick_menu",
        TouchCommand::LayerSelect { .. } => "layer_select",
        TouchCommand::TextTouched { .. } => "text_touched",
        TouchCommand::ToolChanged => "tool_changed",
        TouchCommand::BrushChanged => "brush_changed",
        _ => "other",
    }
}

pub(crate) fn call(backend: &CoreMcpBackend, name: &str, args: &Args) -> Option<ToolResult> {
    match name {
        "input.pointer_down" => Some(pointer_down(backend, args)),
        "input.pointer_move" => Some(pointer_move(backend, args)),
        "input.pointer_up" => Some(pointer_up(backend, args)),
        "input.pointer_cancel" => Some(pointer_cancel(backend, args)),
        "input.tap" => Some(tap(backend, args)),
        "input.double_tap" => Some(double_tap(backend, args)),
        "input.long_press" => Some(long_press(backend, args)),
        "input.stroke" => Some(stroke(backend, args)),
        "input.gesture" => Some(gesture(backend, args)),
        "input.key" => Some(key(backend, args)),
        _ => None,
    }
}

fn pointer_down(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let x = args::req_f64(args, "x")?;
    let y = args::req_f64(args, "y")?;
    let kind = pointer_kind(args::opt_str(args, "pointer")?)?;
    let id = args::opt_u64(args, "id")?.unwrap_or_else(|| backend.fresh_pointer_id());
    let (wx, wy) = canvas_to_window(&session, x, y);
    let rec = PointerRecord {
        kind,
        x: wx,
        y: wy,
        pressure: args::opt_f64_default(args, "pressure", 1.0)?.clamp(0.0, 1.0),
        tilt: args::opt_f64_default(args, "tilt", 0.0)?,
        orientation: args::opt_f64_default(args, "orientation", 0.0)?,
        time_ms: args::opt_f64(args, "time_ms")?.map_or_else(|| backend.tick_ms(), f64::from),
    };
    backend.pointers.lock().insert(id, rec.clone());
    let commands = session.touch_down(id, kind, vec![make_sample(&rec)]);
    apply_touch_commands(&session, &commands);
    args::json(json!({
        "ok": true,
        "id": id,
        "x": rec.x,
        "y": rec.y,
        "commands": touch_commands_json(&commands),
    }))
}

fn pointer_move(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let id = match args::opt_u64(args, "id")? {
        Some(id) => id,
        None => backend.active_pointer_id().ok_or_else(|| ToolError::new("No pointer is active"))?,
    };
    let existing = backend.pointers.lock().get(&id).cloned().ok_or_else(|| ToolError::new("Pointer is not down"))?;
    let x = args::opt_f64(args, "x")?;
    let y = args::opt_f64(args, "y")?;
    let (wx, wy) = match (x, y) {
        (Some(x), Some(y)) => {
            let (wx, wy) = canvas_to_window(&session, x, y);
            (wx, wy)
        }
        (Some(x), None) => (canvas_to_window(&session, x, 0.0).0, existing.y),
        (None, Some(y)) => (existing.x, canvas_to_window(&session, 0.0, y).1),
        (None, None) => return Err(ToolError::invalid_params("Provide `x` and/or `y`")),
    };
    let rec = PointerRecord {
        kind: existing.kind,
        x: wx,
        y: wy,
        pressure: args::opt_f64_default(args, "pressure", existing.pressure)?.clamp(0.0, 1.0),
        tilt: args::opt_f64_default(args, "tilt", existing.tilt)?,
        orientation: args::opt_f64_default(args, "orientation", existing.orientation)?,
        time_ms: args::opt_f64(args, "time_ms")?.map_or_else(|| backend.tick_ms(), f64::from),
    };
    backend.pointers.lock().insert(id, rec.clone());
    let commands = session.touch_move(id, vec![make_sample(&rec)]);
    apply_touch_commands(&session, &commands);
    args::json(json!({
        "ok": true,
        "id": id,
        "x": rec.x,
        "y": rec.y,
        "commands": touch_commands_json(&commands),
    }))
}

fn pointer_up(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let id = match args::opt_u64(args, "id")? {
        Some(id) => id,
        None => backend.active_pointer_id().ok_or_else(|| ToolError::new("No pointer is active"))?,
    };
    let mut rec = backend.pointers.lock().get(&id).cloned().ok_or_else(|| ToolError::new("Pointer is not down"))?;
    if let Some(x) = args::opt_f64(args, "x")? {
        rec.x = canvas_to_window(&session, x, 0.0).0;
    }
    if let Some(y) = args::opt_f64(args, "y")? {
        rec.y = canvas_to_window(&session, 0.0, y).1;
    }
    if let Some(p) = args::opt_f64(args, "pressure")? {
        rec.pressure = p.clamp(0.0, 1.0);
    }
    rec.time_ms = args::opt_f64(args, "time_ms")?.map_or_else(|| backend.tick_ms(), f64::from);
    backend.pointers.lock().remove(&id);
    let commands = session.touch_up(id, vec![make_sample(&rec)]);
    apply_touch_commands(&session, &commands);
    args::json(json!({
        "ok": true,
        "id": id,
        "commands": touch_commands_json(&commands),
        "history": history_summary(&session),
    }))
}

fn pointer_cancel(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let id = match args::opt_u64(args, "id")? {
        Some(id) => id,
        None => backend.active_pointer_id().ok_or_else(|| ToolError::new("No pointer is active"))?,
    };
    backend.pointers.lock().remove(&id);
    let commands = session.touch_cancel_one(id);
    apply_touch_commands(&session, &commands);
    args::json(json!({ "ok": true, "id": id, "commands": touch_commands_json(&commands) }))
}

fn tap_with(
    backend: &CoreMcpBackend,
    session: &CanvasSession,
    x: f32,
    y: f32,
    kind: PointerKind,
    at: f64,
) -> Vec<TouchCommand> {
    let id = backend.fresh_pointer_id();
    let (wx, wy) = canvas_to_window(session, x, y);
    let down = PointerRecord { kind, x: wx, y: wy, pressure: 1.0, tilt: 0.0, orientation: 0.0, time_ms: at };
    let mut out = session.touch_down(id, kind, vec![make_sample(&down)]);
    apply_touch_commands(session, &out);
    let up = PointerRecord { time_ms: at + 40.0, ..down };
    let more = session.touch_up(id, vec![make_sample(&up)]);
    apply_touch_commands(session, &more);
    out.extend(more);
    out
}

fn tap(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let x = args::req_f64(args, "x")?;
    let y = args::req_f64(args, "y")?;
    let kind = pointer_kind(args::opt_str(args, "pointer")?)?;
    let at = backend.tick_ms();
    let commands = tap_with(backend, &session, x, y, kind, at);
    args::json(json!({ "ok": true, "commands": touch_commands_json(&commands), "history": history_summary(&session) }))
}

fn double_tap(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let x = args::req_f64(args, "x")?;
    let y = args::req_f64(args, "y")?;
    let at = backend.tick_ms();
    let mut commands = tap_with(backend, &session, x, y, PointerKind::Finger, at);
    let second = tap_with(backend, &session, x, y, PointerKind::Finger, at + 90.0);
    let did_undo = second.iter().any(|c| matches!(c, TouchCommand::Undo));
    commands.extend(second);
    if !did_undo {
        session.undo();
    }
    args::json(json!({ "ok": true, "commands": touch_commands_json(&commands), "history": history_summary(&session) }))
}

fn long_press(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let x = args::req_f64(args, "x")?;
    let y = args::req_f64(args, "y")?;
    let duration = args::opt_f64_default(args, "duration_ms", 650.0)?.max(0.0);
    let kind = pointer_kind(args::opt_str(args, "pointer")?)?;
    let id = backend.fresh_pointer_id();
    let (wx, wy) = canvas_to_window(&session, x, y);
    let at = backend.tick_ms();
    let rec = PointerRecord { kind, x: wx, y: wy, pressure: 1.0, tilt: 0.0, orientation: 0.0, time_ms: at };
    let mut commands = session.touch_down(id, kind, vec![make_sample(&rec)]);
    commands.extend(session.touch_tick(at + f64::from(duration)));
    commands.extend(session.touch_up(id, vec![PenSample { time_ms: at + f64::from(duration), ..make_sample(&rec) }]));
    apply_touch_commands(&session, &commands);
    args::json(json!({ "ok": true, "commands": touch_commands_json(&commands), "history": history_summary(&session) }))
}

fn stroke(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let items =
        args::opt_array(args, "points")?.ok_or_else(|| ToolError::invalid_params("Missing required array `points`"))?;
    if items.is_empty() {
        return Err(ToolError::invalid_params("`points` must not be empty"));
    }
    let kind = pointer_kind(args::opt_str(args, "pointer")?)?;
    let cancel = args::opt_bool_default(args, "end_cancel", false)?;
    let id = backend.fresh_pointer_id();
    let base_time = backend.tick_ms();
    let mut samples = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let Some(obj) = item.as_object() else {
            return Err(ToolError::invalid_params("Each point must be an object with x and y"));
        };
        let x = args::req_f64(obj, "x")?;
        let y = args::req_f64(obj, "y")?;
        let (wx, wy) = canvas_to_window(&session, x, y);
        let time_ms = args::opt_f64(obj, "time_ms")?.map_or(base_time + i as f64 * 16.0, f64::from);
        samples.push(PenSample {
            x: wx,
            y: wy,
            pressure: args::opt_f64_default(obj, "pressure", 1.0)?.clamp(0.0, 1.0),
            tilt: args::opt_f64_default(obj, "tilt", 0.0)?,
            orientation: args::opt_f64_default(obj, "orientation", 0.0)?,
            time_ms,
            roll: 0.0,
        });
    }
    let mut commands = Vec::new();
    let Some(first) = samples.first().copied() else {
        return Err(ToolError::invalid_params("`points` must not be empty"));
    };
    let rest = samples.get(1..).unwrap_or_default();
    commands.extend(session.touch_down(id, kind, vec![first]));
    if !rest.is_empty() {
        commands.extend(session.touch_move(id, rest.to_vec()));
    }
    let last = samples.last().copied().unwrap_or(first);
    if cancel {
        let mut cancelled = session.touch_cancel_one(id);
        applied_cancel(&mut cancelled);
        commands.extend(session.touch_cancel());
    } else {
        commands.extend(session.touch_up(id, vec![PenSample { time_ms: last.time_ms + 16.0, ..last }]));
    }
    apply_touch_commands(&session, &commands);
    args::json(json!({
        "ok": true,
        "points": samples.len(),
        "commands": touch_commands_json(&commands),
        "history": history_summary(&session),
    }))
}

fn applied_cancel(_commands: &mut [TouchCommand]) {}

fn gesture(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let name = args::req_str(args, "gesture")?.to_ascii_lowercase();
    let steps = args::opt_u32(args, "steps")?.unwrap_or(1).max(1);
    match name.as_str() {
        "pinch_zoom" => {
            let scale = args::opt_f64(args, "scale")?.unwrap_or(1.25).max(0.01);
            let (px, py) = pivot_window(&session, args)?;
            session.view_gesture(px, py, 0.0, 0.0, scale, 0.0);
            args::json(json!({ "ok": true, "gesture": name, "scale": scale, "view": view_summary(&session) }))
        }
        "rotate" => {
            let rotation = args::opt_f64(args, "rotation")?.unwrap_or(0.2);
            let (px, py) = pivot_window(&session, args)?;
            session.view_gesture(px, py, 0.0, 0.0, 1.0, rotation);
            args::json(json!({ "ok": true, "gesture": name, "rotation": rotation, "view": view_summary(&session) }))
        }
        "pan" => {
            let dx = args::opt_f64(args, "dx")?.unwrap_or(40.0);
            let dy = args::opt_f64(args, "dy")?.unwrap_or(40.0);
            let (px, py) = pivot_window(&session, args)?;
            session.view_gesture(px, py, dx, dy, 1.0, 0.0);
            args::json(json!({ "ok": true, "gesture": name, "view": view_summary(&session) }))
        }
        "two_finger_undo" => {
            let mut undone = Vec::new();
            for _ in 0..steps {
                if let Some(step) = session.undo() {
                    undone.push(step);
                } else if !undone.is_empty() || session.info().can_undo {
                    undone.push(String::new());
                }
            }
            args::json(
                json!({ "ok": true, "gesture": name, "undone": undone.len(), "history": history_summary(&session) }),
            )
        }
        "three_finger_redo" => {
            let mut redone = Vec::new();
            for _ in 0..steps {
                if let Some(step) = session.redo() {
                    redone.push(step);
                } else if !redone.is_empty() || session.info().can_redo {
                    redone.push(String::new());
                }
            }
            args::json(
                json!({ "ok": true, "gesture": name, "redone": redone.len(), "history": history_summary(&session) }),
            )
        }
        "quickshape_snap_hold" => quickshape_snap_hold(backend, &session, args),
        "scrub_to_clear" => {
            session.clear_layer();
            args::json(json!({ "ok": true, "gesture": name, "history": history_summary(&session) }))
        }
        "quickfit" => {
            session.fit_view();
            session.settle_to_fit();
            args::json(json!({ "ok": true, "gesture": name, "view": view_summary(&session) }))
        }
        other => Err(ToolError::invalid_params(format!("Unknown gesture: {other}"))),
    }
}

fn pivot_window(session: &CanvasSession, args: &Args) -> Result<(f32, f32), ToolError> {
    let x = args::opt_f64(args, "x")?;
    let y = args::opt_f64(args, "y")?;
    match (x, y) {
        (Some(x), Some(y)) => Ok(canvas_to_window(session, x, y)),
        _ => {
            let info = session.info();
            let m = session.view_matrix();
            let e = m.get(4).copied().unwrap_or(0.0);
            let f = m.get(5).copied().unwrap_or(0.0);
            let _ = info;
            Ok((e, f))
        }
    }
}

fn quickshape_snap_hold(backend: &CoreMcpBackend, session: &CanvasSession, args: &Args) -> ToolResult {
    let x = args::opt_f64(args, "x")?.unwrap_or(50.0);
    let y = args::opt_f64(args, "y")?.unwrap_or(50.0);
    let dx = args::opt_f64(args, "dx")?.unwrap_or(120.0);
    let dy = args::opt_f64(args, "dy")?.unwrap_or(0.0);
    let id = backend.fresh_pointer_id();
    let t = backend.tick_ms();
    let start = canvas_to_window(session, x, y);
    let end = canvas_to_window(session, x + dx, y + dy);
    let first = PenSample { x: start.0, y: start.1, pressure: 1.0, tilt: 0.0, orientation: 0.0, time_ms: t, roll: 0.0 };
    let mut commands = session.touch_down(id, PointerKind::Stylus, vec![first]);
    let mids: Vec<PenSample> = (1..=8)
        .map(|i| {
            let k = i as f32 / 8.0;
            PenSample {
                x: start.0 + (end.0 - start.0) * k,
                y: start.1 + (end.1 - start.1) * k,
                pressure: 1.0,
                tilt: 0.0,
                orientation: 0.0,
                time_ms: t + f64::from(i) * 16.0,
                roll: 0.0,
            }
        })
        .collect();
    commands.extend(session.touch_move(id, mids));
    commands.extend(session.touch_tick(t + 1200.0));
    let snapped = session.quickshape_hold().map(|info| format!("{:?}", info.kind));
    commands.extend(session.touch_up(
        id,
        vec![PenSample {
            time_ms: t + 1220.0,
            ..PenSample { x: end.0, y: end.1, pressure: 1.0, tilt: 0.0, orientation: 0.0, time_ms: t, roll: 0.0 }
        }],
    ));
    apply_touch_commands(session, &commands);
    let shape = snapped.or_else(|| session.quickshape_last().map(|info| format!("{:?}", info.kind)));
    args::json(json!({
        "ok": true,
        "gesture": "quickshape_snap_hold",
        "snapped": shape.is_some(),
        "shape": shape,
        "history": history_summary(session),
    }))
}

pub(crate) fn history_summary(session: &CanvasSession) -> serde_json::Value {
    let info = session.info();
    json!({
        "can_undo": info.can_undo,
        "can_redo": info.can_redo,
        "revision": info.revision,
        "edits": session.edits(),
    })
}

pub(crate) fn view_summary(session: &CanvasSession) -> serde_json::Value {
    let matrix = session.view_matrix();
    let zoom = {
        let a = matrix.first().copied().unwrap_or(1.0);
        let b = matrix.get(1).copied().unwrap_or(0.0);
        (a * a + b * b).sqrt()
    };
    let rotation = matrix.get(1).copied().unwrap_or(0.0).atan2(matrix.first().copied().unwrap_or(1.0));
    json!({
        "matrix": matrix,
        "zoom": zoom,
        "rotation": rotation,
        "turn": session.view_turn(),
        "moving": session.view_moving(),
    })
}

fn key(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let name = args::req_str(args, "key")?.to_ascii_lowercase();
    let command = args::opt_bool_default(args, "command", false)?;
    let shift = args::opt_bool_default(args, "shift", false)?;
    let alt = args::opt_bool_default(args, "alt", false)?;
    let step = if shift { 0.1 } else { 0.05 };
    let mut handled = true;
    let mut result = json!({ "ok": true, "key": name });
    match name.as_str() {
        "undo" => {
            let step_name = session.undo();
            if let Some(obj) = result.as_object_mut() {
                obj.insert("step".into(), json!(step_name));
            }
        }
        "redo" => {
            let step_name = session.redo();
            if let Some(obj) = result.as_object_mut() {
                obj.insert("step".into(), json!(step_name));
            }
        }
        "quickshape" | "quickshape_last" => {
            let info = session.quickshape_last().or_else(|| session.quickshape_hold());
            if let Some(obj) = result.as_object_mut() {
                obj.insert("shape".into(), json!(info.map(|i| format!("{:?}", i.kind))));
            }
        }
        "clear_layer" => session.clear_layer(),
        "pick_colour" | "eyedrop" | "eyedropper" => {
            session.set_tool(crate::ToolKind::Paint);
        }
        "fit_view" | "fit" => {
            session.fit_view();
        }
        "actual_size" => session.settle_to_actual_size(),
        "turn_view" => {
            let by = if shift { -std::f32::consts::FRAC_PI_2 } else { std::f32::consts::FRAC_PI_2 };
            session.key_view(KeyShortcut::TurnView { by });
        }
        "upright" => {
            session.settle_upright();
        }
        "quick_menu" => {}
        "brush_size_up" => {
            session.key_view(KeyShortcut::BrushSize { by: step });
        }
        "brush_size_down" => {
            session.key_view(KeyShortcut::BrushSize { by: -step });
        }
        "opacity_up" => {
            let v = session.info().opacity + step;
            session.set_brush_opacity(v.clamp(0.0, 1.0));
        }
        "opacity_down" => {
            let v = session.info().opacity - step;
            session.set_brush_opacity(v.clamp(0.0, 1.0));
        }
        "swap_colour" | "swap_colors" => {
            let c = session.color();
            let r = c.first().copied().unwrap_or(0.0);
            let g = c.get(1).copied().unwrap_or(0.0);
            let b = c.get(2).copied().unwrap_or(0.0);
            session.set_color(1.0 - r, 1.0 - g, 1.0 - b);
        }
        "paint" => session.set_tool(crate::ToolKind::Paint),
        "erase" | "eraser" => session.set_tool(crate::ToolKind::Erase),
        "smudge" => session.set_tool(crate::ToolKind::Smudge),
        "duplicate_layer" => {
            let id = current_layer_id(&session);
            if let Some(id) = id {
                let _ = session.duplicate_layer(id);
            }
        }
        "copy_layer" => {
            if let Some(image) = session.copy_layer() {
                *backend.clipboard.lock() = Some(image);
            }
        }
        "cut_layer" => {
            session.cut_layer();
        }
        "paste" => {}
        "copy_canvas" => {
            let _ = session.copy_canvas();
        }
        "deselect" => session.select_none(),
        "grey_view" => {
            let on = !session.grey_view();
            session.set_grey_view(on);
        }
        "zoom_in" => {
            session.key_view(KeyShortcut::ZoomView { by: 1.25 });
        }
        "zoom_out" => {
            session.key_view(KeyShortcut::ZoomView { by: 0.8 });
        }
        "pan_left" => {
            session.key_view(KeyShortcut::PanView { dx: -1.0, dy: 0.0 });
        }
        "pan_right" => {
            session.key_view(KeyShortcut::PanView { dx: 1.0, dy: 0.0 });
        }
        "pan_up" => {
            session.key_view(KeyShortcut::PanView { dx: 0.0, dy: -1.0 });
        }
        "pan_down" => {
            session.key_view(KeyShortcut::PanView { dx: 0.0, dy: 1.0 });
        }
        "left" | "right" | "up" | "down" => {
            let (dx, dy) = match name.as_str() {
                "left" => (-1.0, 0.0),
                "right" => (1.0, 0.0),
                "up" => (0.0, -1.0),
                _ => (0.0, 1.0),
            };
            if command {
                session.key_view(KeyShortcut::PanView { dx, dy });
            } else if session.transform_open() {
                session.transform_nudge(dx, dy);
            } else {
                handled = false;
            }
        }
        _ => {
            let mapped = crate::keys::key_shortcut(name.clone(), command, shift, alt, session.transform_open());
            match mapped {
                Some(shortcut) => {
                    if !session.key_view(shortcut) {
                        handled = false;
                    }
                }
                None => handled = false,
            }
        }
    }
    if let Some(obj) = result.as_object_mut() {
        obj.insert("handled".into(), json!(handled));
        obj.insert("view".into(), view_summary(&session));
    }
    args::json(result)
}

fn current_layer_id(session: &CanvasSession) -> Option<u64> {
    session.layers().into_iter().find(|l| l.current).map(|l| l.id)
}

pub(crate) fn canvas_point(session: &CanvasSession, wx: f32, wy: f32) -> (f32, f32) {
    window_to_canvas(session, wx, wy)
}
