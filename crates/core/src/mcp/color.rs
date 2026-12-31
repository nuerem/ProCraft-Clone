// i18n: literal file — MCP tool errors are English protocol responses, not UI text.
//! Colour, eyedropper, flood fill and palettes.

use procraft_mcp::{ToolError, ToolResult};
use serde_json::{Value, json};

use super::args::{self, Args};
use super::util;
use super::{CoreMcpBackend, canvas_to_window};
use crate::selection::SelectionJoin;
use crate::{CanvasSession, PaletteInfo, Palettes};

fn palette_json(p: &PaletteInfo) -> Value {
    json!({
        "name": p.name,
        "colors": p.colors.iter().map(|c| c.map(util::hex_color)).collect::<Vec<_>>(),
    })
}

fn palettes_json(palettes: &Palettes) -> Value {
    let list = palettes.list();
    json!({
        "palettes": list.iter().map(palette_json).collect::<Vec<_>>(),
        "default": palettes.default_palette(),
    })
}

pub(crate) fn palette_resource_json(backend: &CoreMcpBackend) -> Value {
    palettes_json(&backend.palettes)
}

fn record_colour(backend: &CoreMcpBackend, rgb: u32) {
    let rgb = rgb & 0x00FF_FFFF;
    let mut recent = backend.recent_colours.lock();
    recent.retain(|c| *c != rgb);
    recent.insert(0, rgb);
    recent.truncate(64);
}

fn set_color(backend: &CoreMcpBackend, session: &CanvasSession, color: [f32; 3]) {
    let color = color.map(|v| v.clamp(0.0, 1.0));
    session.set_color(color[0], color[1], color[2]);
    record_colour(backend, util::rgb_u32(color));
}

fn color_set(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let r = args::req_f64(args, "r")?;
    let g = args::req_f64(args, "g")?;
    let b = args::req_f64(args, "b")?;
    let color = [r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0)];
    set_color(backend, &session, color);
    let rgb = util::rgb_u32(color);
    args::json(json!({
        "ok": true,
        "r": color[0],
        "g": color[1],
        "b": color[2],
        "hex": util::hex_color(rgb),
        "rgb": rgb,
    }))
}

fn color_eyedrop(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let x = args::req_f64(args, "x")?;
    let y = args::req_f64(args, "y")?;
    let (wx, wy) = canvas_to_window(&session, x, y);
    let pick = session.pick(wx, wy, 3).ok_or_else(|| ToolError::new("Could not read the canvas at that point"))?;
    let Some(rgb) = pick.rgb else {
        return Err(ToolError::new("No colour at that point (off the canvas or clear)"));
    };
    let color = util::u32_rgb(rgb);
    set_color(backend, &session, color);
    args::json(json!({
        "ok": true,
        "x": x,
        "y": y,
        "r": color[0],
        "g": color[1],
        "b": color[2],
        "hex": util::hex_color(rgb),
        "rgb": rgb,
    }))
}

fn color_history(backend: &CoreMcpBackend) -> ToolResult {
    let session = backend.session().ok();
    let mut out: Vec<u32> = Vec::new();
    if let Some(session) = &session {
        let history = session.shared.lock().colour_history.clone();
        if let Some(history) = history {
            for rgb in history.colours() {
                let rgb = rgb & 0x00FF_FFFF;
                if !out.contains(&rgb) {
                    out.push(rgb);
                }
            }
        }
    }
    for rgb in backend.recent_colours.lock().iter().copied() {
        if !out.contains(&rgb) {
            out.push(rgb);
        }
    }
    args::json(json!({
        "colors": out.iter().map(|c| util::hex_color(*c)).collect::<Vec<_>>(),
        "values": out,
    }))
}

fn fill_drop(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let x = args::req_f64(args, "x")?;
    let y = args::req_f64(args, "y")?;
    let threshold = args::opt_f64_default(args, "threshold", 0.15)?.clamp(0.0, 1.0);
    let commit = args::opt_bool_default(args, "commit", true)?;
    let color = match args::opt_color(args, "color")? {
        Some(c) => c,
        None => {
            let c = session.color();
            [c.first().copied().unwrap_or(0.0), c.get(1).copied().unwrap_or(0.0), c.get(2).copied().unwrap_or(0.0)]
        }
    };
    if args::has(args, "color") {
        set_color(backend, &session, color);
    }
    let (wx, wy) = canvas_to_window(&session, x, y);
    let had_selection = session.has_selection();
    session.select_by_colour(wx, wy, threshold, SelectionJoin::Add, false);
    if !session.has_selection() {
        return Err(ToolError::new("Could not select a colour region at that point"));
    }
    if !commit {
        return args::json(json!({
            "ok": true,
            "committed": false,
            "selected": true,
            "x": x,
            "y": y,
            "threshold": threshold,
            "color": color,
        }));
    }
    session.fill_selection();
    if !had_selection {
        session.select_none();
    }
    args::json(json!({
        "ok": true,
        "committed": true,
        "x": x,
        "y": y,
        "threshold": threshold,
        "color": color,
        "history": super::input::history_summary(&session),
    }))
}

fn palette_list(backend: &CoreMcpBackend) -> ToolResult {
    args::json(palettes_json(&backend.palettes))
}

fn parse_palette_colors(value: &Value) -> Result<Vec<Option<u32>>, ToolError> {
    let Some(items) = value.as_array() else {
        return Err(ToolError::invalid_params("`colors` must be an array of #RRGGBB strings or null"));
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Value::Null => out.push(None),
            Value::String(text) => {
                if text.trim().is_empty() {
                    out.push(None);
                } else if let Some(rgb) = util::parse_hex_color(text) {
                    out.push(Some(rgb));
                } else if let Ok(rgb) = text.trim().parse::<u32>() {
                    out.push(Some(rgb & 0x00FF_FFFF));
                } else {
                    return Err(ToolError::invalid_params(format!("Invalid colour: {text}")));
                }
            }
            Value::Number(n) => {
                let Some(rgb) = n.as_u64() else {
                    return Err(ToolError::invalid_params("Invalid colour number"));
                };
                out.push(Some((rgb as u32) & 0x00FF_FFFF));
            }
            _ => return Err(ToolError::invalid_params("Each colour must be a #RRGGBB string, number or null")),
        }
    }
    Ok(out)
}

fn apply_swatches(palettes: &Palettes, index: u32, colors: &[Option<u32>], slots: usize) {
    for slot in 0..slots {
        let value = colors.get(slot).copied().flatten();
        palettes.set_swatch(index, slot as u32, value);
    }
}

fn palette_create(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let name = args::req_str(args, "name")?.trim().to_owned();
    if name.is_empty() {
        return Err(ToolError::invalid_params("`name` must not be empty"));
    }
    let colors = match args.get("colors").filter(|v| !v.is_null()) {
        Some(value) => Some(parse_palette_colors(value)?),
        None => None,
    };
    let palettes = &backend.palettes;
    let before = palettes.list().len();
    palettes.add();
    let list = palettes.list();
    if list.len() != before + 1 {
        return Err(ToolError::new("Could not create a palette"));
    }
    let index = (list.len() - 1) as u32;
    palettes.rename(index, name);
    if let Some(colors) = colors {
        let slots = list.get(list.len() - 1).map_or(0, |p| p.colors.len());
        apply_swatches(palettes, index, &colors, slots);
    }
    args::json(json!({
        "ok": true,
        "index": index,
        "palette": palettes.list().get(index as usize).map(palette_json),
        "palettes": palettes_json(palettes),
    }))
}

fn palette_update(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let index = args::req_u32(args, "index")?;
    let palettes = &backend.palettes;
    let list = palettes.list();
    let Some(existing) = list.get(index as usize) else {
        return Err(ToolError::new(format!("No palette at index {index}")));
    };
    if let Some(name) = args::opt_str(args, "name")? {
        if !name.trim().is_empty() {
            palettes.rename(index, name.to_owned());
        }
    }
    if let Some(value) = args.get("colors").filter(|v| !v.is_null()) {
        let colors = parse_palette_colors(value)?;
        apply_swatches(palettes, index, &colors, existing.colors.len());
    }
    args::json(json!({
        "ok": true,
        "index": index,
        "palette": palettes.list().get(index as usize).map(palette_json),
        "palettes": palettes_json(palettes),
    }))
}

fn palette_delete(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let index = args::req_u32(args, "index")?;
    let palettes = &backend.palettes;
    let before = palettes.list().len();
    if index as usize >= before {
        return Err(ToolError::new(format!("No palette at index {index}")));
    }
    if before <= 1 {
        return Err(ToolError::new("The last palette cannot be deleted"));
    }
    palettes.delete(index);
    args::json(json!({
        "ok": true,
        "deleted": index,
        "palettes": palettes_json(palettes),
    }))
}

pub(crate) fn call(backend: &CoreMcpBackend, name: &str, args: &Args) -> Option<ToolResult> {
    match name {
        "color.set" => Some(color_set(backend, args)),
        "color.eyedrop" => Some(color_eyedrop(backend, args)),
        "color.get_history" => Some(color_history(backend)),
        "color.fill_drop" => Some(fill_drop(backend, args)),
        "palette.list" => Some(palette_list(backend)),
        "palette.create" => Some(palette_create(backend, args)),
        "palette.update" => Some(palette_update(backend, args)),
        "palette.delete" => Some(palette_delete(backend, args)),
        _ => None,
    }
}

#[allow(dead_code)]
fn _session(_: &CanvasSession) {}
