// i18n: literal file — MCP tool errors are English protocol responses, not UI text.
//! Undo/redo history tools.

use procraft_mcp::ToolResult;
use serde_json::{Value, json};

use super::args::{self, Args};
use super::{CoreMcpBackend, canvas};
use crate::CanvasSession;

fn stack_json(session: &CanvasSession) -> Value {
    let info = session.info();
    let (undo_count, redo_count) = session.steps_ahead();
    let (undo_names, redo_names) = {
        let st = session.shared.lock();
        st.canvas.as_deref().map(procraft_gpu::Canvas::history_names).unwrap_or_default()
    };
    json!({
        "can_undo": info.can_undo,
        "can_redo": info.can_redo,
        "undo_count": undo_count,
        "redo_count": redo_count,
        "undo_names": undo_names,
        "redo_names": redo_names,
        "next_undo": undo_names.last(),
        "next_redo": redo_names.first(),
        "edits": session.edits(),
        "revision": info.revision,
    })
}

fn steps_of(args: &Args) -> Result<usize, procraft_mcp::ToolError> {
    let steps = args::opt_i64(args, "steps")?.unwrap_or(1);
    if steps < 1 {
        return Err(procraft_mcp::ToolError::invalid_params("`steps` must be at least 1"));
    }
    Ok(usize::try_from(steps).unwrap_or(usize::MAX).min(10_000))
}

fn undo(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let steps = steps_of(args)?;
    let before = session.steps_ahead();
    let mut names = Vec::new();
    for _ in 0..steps {
        if !session.info().can_undo {
            break;
        }
        if let Some(name) = session.undo() {
            names.push(name);
        }
    }
    let after = session.steps_ahead();
    let undone = before.0.saturating_sub(after.0);
    args::json(json!({
        "ok": true,
        "undone": undone,
        "names": names,
        "stack": stack_json(&session),
        "state": canvas::state_json(backend, &session),
    }))
}

fn redo(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let steps = steps_of(args)?;
    let before = session.steps_ahead();
    let mut names = Vec::new();
    for _ in 0..steps {
        if !session.info().can_redo {
            break;
        }
        if let Some(name) = session.redo() {
            names.push(name);
        }
    }
    let after = session.steps_ahead();
    let redone = before.1.saturating_sub(after.1);
    args::json(json!({
        "ok": true,
        "redone": redone,
        "names": names,
        "stack": stack_json(&session),
        "state": canvas::state_json(backend, &session),
    }))
}

fn get_stack(backend: &CoreMcpBackend) -> ToolResult {
    let session = backend.session()?;
    args::json(stack_json(&session))
}

pub(crate) fn call(backend: &CoreMcpBackend, name: &str, args: &Args) -> Option<ToolResult> {
    match name {
        "history.undo" => Some(undo(backend, args)),
        "history.redo" => Some(redo(backend, args)),
        "history.get_stack" => Some(get_stack(backend)),
        _ => None,
    }
}
