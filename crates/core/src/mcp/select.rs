// i18n: literal file — MCP tool errors are English protocol responses, not UI text.
//! Selection tools: automatic, freehand, shape, feather, invert, clear and bounds.

use procraft_mcp::{ToolError, ToolResult};
use serde_json::{Value, json};

use super::args::{self, Args};
use super::canvas_to_window;
use super::{CoreMcpBackend, canvas};
use crate::CanvasSession;
use crate::selection::SelectionJoin;

fn join_of(args: &Args) -> Result<SelectionJoin, ToolError> {
    match args::opt_str(args, "mode")?.unwrap_or("add").to_ascii_lowercase().as_str() {
        "add" | "replace" | "new" => Ok(SelectionJoin::Add),
        "remove" | "subtract" => Ok(SelectionJoin::Remove),
        other => Err(ToolError::invalid_params(format!("Unknown selection mode: {other}"))),
    }
}

pub(crate) fn bounds_json(session: &CanvasSession) -> Value {
    let bounds = session.plugin_selection_bounds();
    let bounds_json = match bounds {
        Some([x, y, width, height]) => json!({ "x": x, "y": y, "width": width, "height": height }),
        None => Value::Null,
    };
    json!({
        "active": session.has_selection(),
        "bounds": bounds_json,
        "outlines": session.selection_outlines(),
    })
}

fn canvas_point(value: &Value) -> Option<(f32, f32)> {
    match value {
        Value::Array(items) if items.len() >= 2 => {
            Some((items.first()?.as_f64()? as f32, items.get(1)?.as_f64()? as f32))
        }
        Value::Object(map) => {
            let x = map.get("x")?.as_f64()? as f32;
            let y = map.get("y")?.as_f64()? as f32;
            Some((x, y))
        }
        _ => None,
    }
}

fn points_json(session: &CanvasSession, value: &Value) -> Result<Vec<f32>, ToolError> {
    let Some(items) = value.as_array() else {
        return Err(ToolError::invalid_params("`points` must be an array of [x, y] points"));
    };
    // A flat list of numbers is accepted too.
    if items.iter().all(Value::is_number) {
        if items.len() < 4 || items.len() % 2 != 0 {
            return Err(ToolError::invalid_params(
                "`points` needs an even number of coordinates (at least two points)",
            ));
        }
        let mut out = Vec::with_capacity(items.len());
        for pair in items.as_chunks::<2>().0 {
            let [x_value, y_value] = pair;
            let x = x_value.as_f64().unwrap_or(0.0) as f32;
            let y = y_value.as_f64().unwrap_or(0.0) as f32;
            let (wx, wy) = canvas_to_window(session, x, y);
            out.push(wx);
            out.push(wy);
        }
        return Ok(out);
    }
    if items.len() < 3 {
        return Err(ToolError::invalid_params("`points` needs at least three points"));
    }
    let mut out = Vec::with_capacity(items.len() * 2);
    for item in items {
        let (x, y) =
            canvas_point(item).ok_or_else(|| ToolError::invalid_params("Each point must be [x, y] numbers"))?;
        let (wx, wy) = canvas_to_window(session, x, y);
        out.push(wx);
        out.push(wy);
    }
    Ok(out)
}

fn selection_result(backend: &CoreMcpBackend, session: &CanvasSession, message: &str) -> ToolResult {
    args::json(json!({
        "ok": true,
        "message": message,
        "selection": bounds_json(session),
        "state": canvas::state_json(backend, session),
    }))
}

pub(crate) fn call(backend: &CoreMcpBackend, name: &str, args: &Args) -> Option<ToolResult> {
    match name {
        "select.automatic" => Some(automatic(backend, args)),
        "select.freehand" => Some(freehand(backend, args)),
        "select.shape" => Some(shape(backend, args)),
        "select.feather" => Some(feather(backend, args)),
        "select.invert" => Some(invert(backend)),
        "select.clear" => Some(clear(backend)),
        "select.get_bounds" => Some(get_bounds(backend)),
        _ => None,
    }
}

fn automatic(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let x = args::req_f64(args, "x")?;
    let y = args::req_f64(args, "y")?;
    let threshold = args::opt_f64_default(args, "threshold", 0.25)?.clamp(0.0, 1.0);
    let join = join_of(args)?;
    let (wx, wy) = canvas_to_window(&session, x, y);
    session.select_by_colour(wx, wy, threshold, join, false);
    selection_result(backend, &session, "automatic selection")
}

fn freehand(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let points = args.get("points").ok_or_else(|| ToolError::invalid_params("Missing required array `points`"))?;
    let flat = points_json(&session, points)?;
    let join = join_of(args)?;
    session.select_polygon(flat, join);
    selection_result(backend, &session, "freehand selection")
}

fn shape(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let kind = args::opt_str(args, "shape")?.unwrap_or("rect").to_ascii_lowercase();
    let ellipse = match kind.as_str() {
        "rect" | "rectangle" => false,
        "ellipse" | "oval" | "circle" => true,
        other => return Err(ToolError::invalid_params(format!("Unknown shape: {other}"))),
    };
    let x0 = args::req_f64(args, "x0")?;
    let y0 = args::req_f64(args, "y0")?;
    let x1 = args::req_f64(args, "x1")?;
    let y1 = args::req_f64(args, "y1")?;
    let join = join_of(args)?;
    let (wx0, wy0) = canvas_to_window(&session, x0, y0);
    let (wx1, wy1) = canvas_to_window(&session, x1, y1);
    session.select_shape(ellipse, wx0, wy0, wx1, wy1, join);
    selection_result(backend, &session, "shape selection")
}

fn feather(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let amount = args::req_f64(args, "amount")?.clamp(0.0, 1.0);
    let done = args::opt_bool_default(args, "done", true)?;
    if !session.has_selection() {
        return Err(ToolError::new("There is no selection to feather"));
    }
    session.select_feather(amount);
    if done {
        session.select_feather_done();
    } else {
        session.select_feather_let_go();
    }
    args::json(json!({
        "ok": true,
        "amount": amount,
        "done": done,
        "selection": bounds_json(&session),
    }))
}

fn invert(backend: &CoreMcpBackend) -> ToolResult {
    let session = backend.session()?;
    session.select_invert();
    selection_result(backend, &session, "selection inverted")
}

fn clear(backend: &CoreMcpBackend) -> ToolResult {
    let session = backend.session()?;
    session.select_none();
    selection_result(backend, &session, "selection cleared")
}

fn get_bounds(backend: &CoreMcpBackend) -> ToolResult {
    let session = backend.session()?;
    let selection = bounds_json(&session);
    args::json(json!({
        "active": selection.get("active").cloned().unwrap_or(Value::Bool(false)),
        "bounds": selection.get("bounds").cloned().unwrap_or(Value::Null),
        "outlines": selection.get("outlines").cloned().unwrap_or(Value::Array(Vec::new())),
    }))
}
