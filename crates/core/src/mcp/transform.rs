// i18n: literal file — MCP tool errors are English protocol responses, not UI text.
//! Transform and recolor tools.

use procraft_mcp::{ToolError, ToolResult};
use serde_json::{Value, json};

use super::args::{self, Args};
use super::canvas_to_window;
use super::{CoreMcpBackend, canvas};
use crate::{CanvasSession, TransformAction, TransformBox, TransformHandle, TransformKind};

fn box_json(session: &CanvasSession, b: &TransformBox) -> Value {
    let mut window_corners = Vec::new();
    for pair in b.corners.chunks_exact(2) {
        let x = pair.first().copied().unwrap_or(0.0);
        let y = pair.get(1).copied().unwrap_or(0.0);
        let (wx, wy) = canvas_to_window(session, x, y);
        window_corners.push(wx);
        window_corners.push(wy);
    }
    json!({
        "corners": b.corners,
        "window_corners": window_corners,
        "can_undo": b.can_undo,
        "mesh": b.mesh,
        "grid": b.grid,
        "width": b.width,
        "height": b.height,
        "angle": b.angle,
        "snap_lines": b.snap_lines,
        "handles": ["corner_0", "corner_1", "corner_2", "corner_3", "edge_0", "edge_1", "edge_2", "edge_3", "rotate", "turn", "move"],
    })
}

fn current_box(session: &CanvasSession) -> Option<TransformBox> {
    session.transform_box()
}

fn ensure_open(session: &CanvasSession) -> Result<TransformBox, ToolError> {
    if !session.transform_open() {
        let refused = session.transform_begin();
        if refused.is_none() {
            let why = session.transform_refusal();
            return Err(ToolError::new(format!("Could not start transform: {why}")));
        }
        return refused.ok_or_else(|| ToolError::new("Could not start transform"));
    }
    current_box(session).ok_or_else(|| ToolError::new("No transform is open"))
}

fn box_center(b: &TransformBox) -> Option<(f32, f32)> {
    let corners = &b.corners;
    if corners.len() < 8 {
        return None;
    }
    let x0 = *corners.first()?;
    let y0 = *corners.get(1)?;
    let x2 = *corners.get(4)?;
    let y2 = *corners.get(5)?;
    Some(((x0 + x2) * 0.5, (y0 + y2) * 0.5))
}

/// Moves the open transform's content so its box centre lands at canvas point (x, y).
fn move_center_to(session: &CanvasSession, x: f32, y: f32) -> Result<Option<TransformBox>, ToolError> {
    let Some(b) = current_box(session) else {
        return Ok(None);
    };
    let Some((cx, cy)) = box_center(&b) else {
        return Ok(Some(b));
    };
    let (sx, sy) = canvas_to_window(session, cx, cy);
    let (tx, ty) = canvas_to_window(session, x, y);
    session.transform_grab(TransformHandle::Move, sx, sy);
    let during = session.transform_drag(tx, ty);
    let after = session.transform_release();
    Ok(after.or(during))
}

fn shift_center_by(session: &CanvasSession, dx: f32, dy: f32) -> Result<Option<TransformBox>, ToolError> {
    let Some(b) = current_box(session) else {
        return Ok(None);
    };
    let Some((cx, cy)) = box_center(&b) else {
        return Ok(Some(b));
    };
    move_center_to(session, cx + dx, cy + dy)
}

fn kind_from_name(name: &str) -> Result<TransformKind, ToolError> {
    match name.to_ascii_lowercase().as_str() {
        "freeform" | "free" => Ok(TransformKind::Freeform),
        "uniform" => Ok(TransformKind::Uniform),
        "distort" | "distortion" => Ok(TransformKind::Distort),
        "warp" => Ok(TransformKind::Warp),
        other => Err(ToolError::invalid_params(format!("Unknown transform kind: {other}"))),
    }
}

fn start(backend: &CoreMcpBackend) -> ToolResult {
    let session = backend.session()?;
    let Some(b) = session.transform_begin() else {
        return Err(ToolError::new(format!("Could not start transform: {}", session.transform_refusal())));
    };
    args::json(json!({
        "ok": true,
        "box": box_json(&session, &b),
        "history": super::input::history_summary(&session),
    }))
}

fn apply(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let action = args::opt_str(args, "action")?.unwrap_or("apply").to_ascii_lowercase();
    let commit = args::opt_bool(args, "commit")?;

    if action == "cancel" {
        let had = session.transform_open();
        let message = if had { session.transform_end(false) } else { None };
        return args::json(json!({
            "ok": true,
            "open": false,
            "cancelled": had,
            "message": message,
            "history": super::input::history_summary(&session),
        }));
    }
    if action == "commit" {
        let had = session.transform_open();
        if !had {
            return args::json(json!({ "ok": true, "open": false, "committed": false }));
        }
        let message = session.transform_end(commit.unwrap_or(true));
        return args::json(json!({
            "ok": true,
            "open": false,
            "committed": commit.unwrap_or(true),
            "message": message,
            "history": super::input::history_summary(&session),
        }));
    }

    // Everything else takes a change while a transform is open (starting one if needed).
    let mut current = ensure_open(&session)?;

    match action.as_str() {
        "flip_horizontal" | "flip_h" => {
            if let Some(b) = session.transform_apply(TransformAction::FlipHorizontal) {
                current = b;
            }
        }
        "flip_vertical" | "flip_v" => {
            if let Some(b) = session.transform_apply(TransformAction::FlipVertical) {
                current = b;
            }
        }
        "rotate_90_ccw" => {
            let angle = current.angle;
            if let Some(b) = session.transform_set_angle(angle - 90.0) {
                current = b;
            }
        }
        "rotate_90_cw" => {
            let angle = current.angle;
            if let Some(b) = session.transform_set_angle(angle + 90.0) {
                current = b;
            }
        }
        "rotate_180" => {
            let angle = current.angle;
            if let Some(b) = session.transform_set_angle(angle + 180.0) {
                current = b;
            }
        }
        "reset" => {
            if let Some(b) = session.transform_apply(TransformAction::Reset) {
                current = b;
            }
        }
        "apply" | "update" | "set" | "" => {
            if let Some(kind) = args::opt_str(args, "kind")? {
                let kind = kind_from_name(kind)?;
                if let Some(b) = session.transform_set_kind(kind) {
                    current = b;
                }
            }
            let width = args::opt_f64(args, "width")?;
            let height = args::opt_f64(args, "height")?;
            if width.is_some() || height.is_some() {
                let w = width.unwrap_or(current.width);
                let h = height.unwrap_or(current.height);
                if let Some(b) = session.transform_set_size(w, h) {
                    current = b;
                }
            }
            if let Some(angle) = args::opt_f64(args, "angle")? {
                if let Some(b) = session.transform_set_angle(angle) {
                    current = b;
                }
            }
            let x = args::opt_f64(args, "x")?;
            let y = args::opt_f64(args, "y")?;
            if let (Some(x), Some(y)) = (x, y) {
                if let Some(b) = move_center_to(&session, x, y)? {
                    current = b;
                }
            }
            let nx = args::opt_f64(args, "nudge_x")?.unwrap_or(0.0);
            let ny = args::opt_f64(args, "nudge_y")?.unwrap_or(0.0);
            if nx != 0.0 || ny != 0.0 {
                if let Some(b) = shift_center_by(&session, nx, ny)? {
                    current = b;
                }
            }
            if commit.unwrap_or(true) {
                let message = session.transform_end(true);
                return args::json(json!({
                    "ok": true,
                    "open": false,
                    "committed": true,
                    "message": message,
                    "box": Value::Null,
                    "history": super::input::history_summary(&session),
                }));
            }
        }
        other => {
            return Err(ToolError::invalid_params(format!("Unknown transform action: {other}")));
        }
    }

    let still_open = session.transform_open();
    if still_open && commit == Some(true) {
        let message = session.transform_end(true);
        return args::json(json!({
            "ok": true,
            "open": false,
            "committed": true,
            "message": message,
            "box": Value::Null,
            "history": super::input::history_summary(&session),
        }));
    }
    args::json(json!({
        "ok": true,
        "open": still_open,
        "committed": false,
        "box": current_box(&session).map(|b| box_json(&session, &b)).unwrap_or(Value::Null),
        "state": canvas::state_json(backend, &session),
    }))
}

fn cancel(backend: &CoreMcpBackend) -> ToolResult {
    let session = backend.session()?;
    let had = session.transform_open();
    let message = if had { session.transform_end(false) } else { None };
    args::json(json!({
        "ok": true,
        "cancelled": had,
        "message": message,
        "history": super::input::history_summary(&session),
    }))
}

fn recolor_apply(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let x = args::req_f64(args, "x")?;
    let y = args::req_f64(args, "y")?;
    let color = args::req_color(args, "color")?;
    let threshold = args::opt_f64_default(args, "threshold", 0.25)?.clamp(0.0, 1.0);
    let (wx, wy) = canvas_to_window(&session, x, y);
    if session.recolor_on() {
        session.recolor_end();
    }
    session.recolor_start(wx, wy, color[0], color[1], color[2], threshold);
    let done = session.recolor_on();
    if done {
        session.recolor_end();
    }
    args::json(json!({
        "ok": done,
        "filled": done,
        "x": x,
        "y": y,
        "color": color,
        "threshold": threshold,
        "history": super::input::history_summary(&session),
    }))
}

pub(crate) fn call(backend: &CoreMcpBackend, name: &str, args: &Args) -> Option<ToolResult> {
    match name {
        "transform.start" => Some(start(backend)),
        "transform.apply" => Some(apply(backend, args)),
        "transform.cancel" => Some(cancel(backend)),
        "recolor.apply" => Some(recolor_apply(backend, args)),
        _ => None,
    }
}
