// i18n: literal file — MCP tool errors are English protocol responses, not UI text.
//! Animation Assist, frame list/add/delete and settings tools.

use procraft_mcp::{ToolError, ToolResult};
use serde_json::{Map, Value, json};

use super::args::{self, Args};
use super::util;
use super::{CoreMcpBackend, canvas, current_layer_id};
use crate::animation::AnimationPlayback;
use crate::{AnimationSettings, CanvasSession};

fn playback_name(playback: AnimationPlayback) -> &'static str {
    match playback {
        AnimationPlayback::Loop => "loop",
        AnimationPlayback::PingPong => "ping_pong",
        AnimationPlayback::OneShot => "one_shot",
    }
}

fn parse_playback(name: &str) -> Result<AnimationPlayback, ToolError> {
    match name.to_ascii_lowercase().as_str() {
        "loop" | "repeat" => Ok(AnimationPlayback::Loop),
        "ping_pong" | "pingpong" | "ping-pong" | "bounce" => Ok(AnimationPlayback::PingPong),
        "one_shot" | "oneshot" | "one-shot" | "once" => Ok(AnimationPlayback::OneShot),
        other => Err(ToolError::invalid_params(format!("Unknown animation playback: {other}"))),
    }
}

pub(crate) fn settings_json(settings: &AnimationSettings) -> Value {
    json!({
        "fps": settings.fps,
        "onion_frames": settings.onion_frames,
        "onion_opacity": settings.onion_opacity,
        "playback": playback_name(settings.playback),
        "blend_primary": settings.blend_primary,
        "before": settings.before,
        "after": settings.after,
        "background": settings.background,
        "foreground": settings.foreground,
        "pages": settings.pages,
    })
}

pub(crate) fn frames_json(session: &CanvasSession) -> Value {
    let ids = session.animation_frames();
    let layers = session.layers();
    let current = session.current_frame();
    let current_layer = current_layer_id(session);
    let frames: Vec<Value> = ids
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let layer = layers.iter().find(|l| l.id == *id);
            json!({
                "index": i,
                "id": id,
                "name": layer.map(|l| l.name.clone()),
                "hold": session.frame_hold(*id),
                "current": current == Some(i as u32) || current_layer == Some(*id),
                "visible": layer.map(|l| l.visible),
            })
        })
        .collect();
    let settings = session.animation_settings();
    json!({
        "enabled": settings.is_some(),
        "settings": settings.as_ref().map(settings_json),
        "frames": frames,
        "frames_ids": ids,
        "sequence": session.animation_sequence(),
        "play_order": session.animation_play_order(),
        "current_frame": current,
        "frame_count": session.animation_frame_count(),
    })
}

fn toggle(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let current_on = session.animation_settings().is_some_and(|s| !s.pages);
    let on = args::opt_bool(args, "on")?.unwrap_or(!current_on);
    let changed = session.set_animation_assist(on);
    args::json(json!({
        "ok": true,
        "changed": changed,
        "on": on,
        "animation": frames_json(&session),
        "state": canvas::state_json(backend, &session),
    }))
}

fn list_frames(backend: &CoreMcpBackend) -> ToolResult {
    let session = backend.session()?;
    args::json(json!({
        "ok": true,
        "animation": frames_json(&session),
    }))
}

fn add_frame(backend: &CoreMcpBackend) -> ToolResult {
    let session = backend.session()?;
    let id = session.add_frame();
    if id == 0 {
        return Err(ToolError::new("Could not add a frame (the canvas has no room)"));
    }
    args::json(json!({
        "ok": true,
        "id": id,
        "animation": frames_json(&session),
        "state": canvas::state_json(backend, &session),
        "history": super::input::history_summary(&session),
    }))
}

fn delete_frame(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let ids = session.animation_frames();
    let id = if let Some(id) = args::opt_u64(args, "id")? {
        id
    } else if let Some(index) = args::opt_u32(args, "index")? {
        *ids.get(index as usize)
            .ok_or_else(|| ToolError::invalid_params(format!("No animation frame at index {index}")))?
    } else if let Some(index) = session.current_frame() {
        *ids.get(index as usize).ok_or_else(|| ToolError::new("No current animation frame"))?
    } else {
        current_layer_id(&session).ok_or_else(|| ToolError::new("No current layer to delete as a frame"))?
    };
    if !ids.contains(&id) {
        return Err(ToolError::not_found(format!("Frame not found: {id}")));
    }
    if !session.delete_layer(id) {
        return Err(ToolError::new(format!("Could not delete frame {id} (it may be locked or the only layer)")));
    }
    args::json(json!({
        "ok": true,
        "deleted": id,
        "animation": frames_json(&session),
        "state": canvas::state_json(backend, &session),
        "history": super::input::history_summary(&session),
    }))
}

fn bool_or_int(params: &Map<String, Value>, key: &str) -> Option<bool> {
    match params.get(key) {
        Some(Value::Bool(b)) => Some(*b),
        Some(Value::Number(n)) => n.as_f64().map(|v| v != 0.0),
        _ => None,
    }
}

fn color_list(value: &Value) -> Option<Vec<f32>> {
    match value {
        Value::String(text) => util::parse_hex_color(text).map(|rgb| util::u32_rgb(rgb).to_vec()),
        Value::Array(items) if items.len() >= 3 => {
            let mut out = Vec::with_capacity(items.len().min(8));
            for item in items.iter().take(8) {
                let n = item.as_f64()? as f32;
                out.push(n.clamp(0.0, 1.0));
            }
            Some(out)
        }
        Value::Number(n) => {
            let v = n.as_f64()? as f32;
            // A single channel value: keep a valid sRGB triple/gradient.
            Some(vec![v.clamp(0.0, 1.0)])
        }
        _ => None,
    }
}

fn set_settings(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let Some(mut settings) = session.animation_settings() else {
        return Err(ToolError::new("Animation Assist is not on; turn it on with animation.toggle"));
    };
    let params = args;
    if let Some(fps) = args::opt_i64(params, "fps")? {
        settings.fps = u32::try_from(fps).unwrap_or(1).clamp(1, 60);
    }
    if let Some(frames) = args::opt_i64(params, "onion_frames")? {
        settings.onion_frames = u32::try_from(frames).unwrap_or(0).clamp(0, 20);
    }
    if let Some(opacity) = args::opt_f64(params, "onion_opacity")? {
        settings.onion_opacity = opacity.clamp(0.0, 1.0);
    }
    if let Some(playback) = args::opt_str(params, "playback")? {
        settings.playback = parse_playback(playback)?;
    }
    if let Some(blend) = args::opt_bool(params, "blend_primary")? {
        settings.blend_primary = blend;
    }
    if let Some(value) = params.get("before").filter(|v| !v.is_null()) {
        if let Some(color) = color_list(value) {
            settings.before = color;
        } else if value.as_i64().is_none() {
            return Err(ToolError::invalid_params("`before` must be a colour array or hex string"));
        }
    }
    if let Some(value) = params.get("after").filter(|v| !v.is_null()) {
        if let Some(color) = color_list(value) {
            settings.after = color;
        } else if value.as_i64().is_none() {
            return Err(ToolError::invalid_params("`after` must be a colour array or hex string"));
        }
    }
    if let Some(background) = bool_or_int(params, "background") {
        settings.background = background;
    }
    if let Some(foreground) = bool_or_int(params, "foreground") {
        settings.foreground = foreground;
    }
    if let Some(pages) = bool_or_int(params, "pages") {
        settings.pages = pages;
    }
    session.set_animation_settings(settings);
    args::json(json!({
        "ok": true,
        "animation": frames_json(&session),
        "state": canvas::state_json(backend, &session),
    }))
}

pub(crate) fn call(backend: &CoreMcpBackend, name: &str, args: &Args) -> Option<ToolResult> {
    match name {
        "animation.toggle" => Some(toggle(backend, args)),
        "animation.list_frames" => Some(list_frames(backend)),
        "animation.add_frame" => Some(add_frame(backend)),
        "animation.delete_frame" => Some(delete_frame(backend, args)),
        "animation.set_settings" => Some(set_settings(backend, args)),
        _ => None,
    }
}
