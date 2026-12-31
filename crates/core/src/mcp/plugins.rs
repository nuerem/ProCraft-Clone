// i18n: literal file — MCP tool errors are English protocol responses, not UI text.
//! Plugin tools: list, enable/disable, inspect and change controls.

use std::path::Path;

use procraft_mcp::{ToolError, ToolResult};
use serde_json::{Value, json};

use super::CoreMcpBackend;
use super::args::{self, Args};
use super::util;
use crate::plugins::{
    PluginAction, PluginControl, PluginFileKind, PluginInfo, PluginPlace, PluginSlider, PluginSource,
};
use crate::{PluginFolder, Plugins};

fn place_name(place: PluginPlace) -> &'static str {
    match place {
        PluginPlace::Card => "card",
        PluginPlace::Adjustments => "adjustments",
        PluginPlace::Layer => "layer",
        PluginPlace::Frame => "frame",
        PluginPlace::Canvas => "canvas",
        PluginPlace::Pen => "pen",
        PluginPlace::Layers => "layers",
    }
}

fn parse_place(name: &str) -> Result<PluginPlace, ToolError> {
    match name.to_ascii_lowercase().as_str() {
        "card" => Ok(PluginPlace::Card),
        "adjustments" => Ok(PluginPlace::Adjustments),
        "layer" => Ok(PluginPlace::Layer),
        "frame" => Ok(PluginPlace::Frame),
        "canvas" => Ok(PluginPlace::Canvas),
        "pen" => Ok(PluginPlace::Pen),
        "layers" => Ok(PluginPlace::Layers),
        other => Err(ToolError::invalid_params(format!("Unknown plugin place: {other}"))),
    }
}

fn source_name(source: PluginSource) -> &'static str {
    match source {
        PluginSource::File => "file",
        PluginSource::Catalogue => "catalogue",
    }
}

fn slider_json(s: &PluginSlider) -> Value {
    json!({
        "key": s.key,
        "label": s.label,
        "value": s.value,
        "least": s.least,
        "most": s.most,
        "step": s.step,
        "starts": s.starts,
        "shown_times": s.shown_times,
        "unit": s.unit,
        "at_least": s.at_least,
        "names": s.names,
        "live": s.live,
        "lifts": s.lifts,
        "resets_to": s.resets_to,
    })
}

pub(crate) fn control_json(control: &PluginControl) -> Value {
    match control {
        PluginControl::Switch { control } => json!({
            "kind": "switch",
            "key": control.key,
            "label": control.label,
            "on": control.on,
            "starts": control.starts,
        }),
        PluginControl::Slider { control } => {
            let mut out = slider_json(control);
            if let Some(map) = out.as_object_mut() {
                map.insert("kind".to_owned(), json!("slider"));
            }
            out
        }
        PluginControl::Colour { control } => json!({
            "kind": "colour",
            "key": control.key,
            "label": control.label,
            "value": [
                (control.hue.value / 360.0).clamp(0.0, 1.0),
                control.saturation.value,
                control.brightness.value,
            ],
            "hue": slider_json(&control.hue),
            "saturation": slider_json(&control.saturation),
            "brightness": slider_json(&control.brightness),
        }),
        PluginControl::File { control } => json!({
            "kind": "file",
            "key": control.key,
            "label": control.label,
            "accepts": match control.accepts {
                PluginFileKind::Sound => "sound",
                PluginFileKind::Picture => "picture",
            },
            "chosen": control.chosen,
        }),
        PluginControl::Folder { control } => folder_json(control),
        PluginControl::Texture { control } => json!({
            "kind": "texture",
            "key": control.key,
            "label": control.label,
            "own": control.own,
            "value": control.value,
            "starts": control.starts,
        }),
    }
}

fn folder_json(control: &PluginFolder) -> Value {
    json!({
        "kind": "folder",
        "key": control.key,
        "label": control.label,
        "chosen": control.chosen,
        "location": control.location,
    })
}

fn action_json(action: &PluginAction) -> Value {
    json!({
        "key": action.key,
        "label": action.label,
        "place": place_name(action.place),
    })
}

fn plugin_json(plugin: &PluginInfo) -> Value {
    json!({
        "id": plugin.id,
        "name": plugin.name,
        "description": plugin.description,
        "version": plugin.version,
        "publisher": plugin.publisher,
        "source": source_name(plugin.source),
        "experimental": plugin.experimental,
        "on": plugin.on,
        "problem": plugin.problem,
        "holds": plugin.holds.iter().map(|p| format!("{p:?}").to_lowercase()).collect::<Vec<_>>(),
        "controls": plugin.controls.iter().map(control_json).collect::<Vec<_>>(),
        "actions": plugin.actions.iter().map(action_json).collect::<Vec<_>>(),
        "kinds": plugin.kinds.iter().map(|k| format!("{k:?}")).collect::<Vec<_>>(),
        "layer_kinds": plugin.layer_kinds.iter().map(|k| format!("{k:?}")).collect::<Vec<_>>(),
        "permissions": plugin.permissions.iter().map(|p| format!("{p:?}")).collect::<Vec<_>>(),
        "experimental_api": plugin.api,
        "held_back": plugin.held_back,
    })
}

fn list(backend: &CoreMcpBackend) -> ToolResult {
    let plugins = backend.plugins.plugins();
    args::json(json!({
        "plugins": plugins.iter().map(plugin_json).collect::<Vec<_>>(),
    }))
}

fn enable(backend: &CoreMcpBackend, args: &Args, on: bool) -> ToolResult {
    let id = args::req_str(args, "id")?.to_owned();
    if !backend.plugins.set_on(id.clone(), on) {
        return Err(ToolError::not_found(format!("Plugin not found: {id}")));
    }
    let found = backend.plugins.plugins().into_iter().find(|p| p.id == id);
    args::json(json!({
        "ok": true,
        "id": id,
        "on": on,
        "plugin": found.as_ref().map(plugin_json).unwrap_or(Value::Null),
    }))
}

fn find_plugin_controls(backend: &CoreMcpBackend, id: &str) -> Option<Vec<PluginControl>> {
    backend.plugins.plugins().into_iter().find(|p| p.id == id).map(|p| p.controls)
}

fn get_controls(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let id = args::opt_str(args, "id")?;
    let place = match args::opt_str(args, "place")? {
        Some(name) => Some(parse_place(name)?),
        None => None,
    };
    if let Some(id) = id {
        let Some(controls) = find_plugin_controls(backend, id) else {
            return Err(ToolError::not_found(format!("Plugin not found: {id}")));
        };
        let controls: Vec<Value> = if let Some(place) = place {
            if place == PluginPlace::Card {
                controls.iter().map(control_json).collect()
            } else {
                let allowed: Vec<String> =
                    backend.plugins.controls_in(place).iter().map(|c| c.key().to_owned()).collect();
                controls.iter().filter(|c| allowed.contains(&c.key().to_owned())).map(control_json).collect()
            }
        } else {
            controls.iter().map(control_json).collect()
        };
        return args::json(json!({ "id": id, "place": place.map(place_name), "controls": controls }));
    }
    if let Some(place) = place {
        let controls: Vec<Value> = backend.plugins.controls_in(place).iter().map(control_json).collect();
        return args::json(json!({ "place": place_name(place), "controls": controls }));
    }
    let plugins: Vec<Value> = backend
        .plugins
        .plugins()
        .iter()
        .map(|p| {
            json!({
                "id": p.id,
                "name": p.name,
                "on": p.on,
                "controls": p.controls.iter().map(control_json).collect::<Vec<_>>(),
            })
        })
        .collect();
    args::json(json!({ "plugins": plugins }))
}

fn all_controls(plugins: &Plugins) -> Vec<PluginControl> {
    let mut out = Vec::new();
    for plugin in plugins.plugins() {
        out.extend(plugin.controls);
    }
    for place in [
        PluginPlace::Adjustments,
        PluginPlace::Layer,
        PluginPlace::Frame,
        PluginPlace::Canvas,
        PluginPlace::Pen,
        PluginPlace::Layers,
    ] {
        for control in plugins.controls_in(place) {
            if !out.iter().any(|c| c.key() == control.key()) {
                out.push(control);
            }
        }
    }
    out
}

fn find_control(plugins: &Plugins, id: &str, key: &str) -> (String, Option<PluginControl>) {
    let prefixed = if key.starts_with(&format!("{id}.")) { key.to_owned() } else { format!("{id}.{key}") };
    let controls = all_controls(plugins);
    let direct = controls.iter().find(|c| c.key() == key || c.key() == prefixed).cloned();
    let resolved = match &direct {
        Some(c) => c.key().to_owned(),
        None => prefixed,
    };
    (resolved, direct)
}

fn parse_colour(value: &Value) -> Result<[f32; 3], ToolError> {
    let (h, s, b) = match value {
        Value::Array(items) if items.len() >= 3 => {
            let h = items
                .first()
                .and_then(Value::as_f64)
                .ok_or_else(|| ToolError::invalid_params("colour needs numbers"))? as f32;
            let s =
                items.get(1).and_then(Value::as_f64).ok_or_else(|| ToolError::invalid_params("colour needs numbers"))?
                    as f32;
            let b =
                items.get(2).and_then(Value::as_f64).ok_or_else(|| ToolError::invalid_params("colour needs numbers"))?
                    as f32;
            (h, s, b)
        }
        Value::Object(map) => {
            let number = |keys: &[&str]| -> Result<f32, ToolError> {
                for k in keys {
                    if let Some(n) = map.get(*k).and_then(Value::as_f64) {
                        return Ok(n as f32);
                    }
                }
                Err(ToolError::invalid_params(format!("colour is missing `{}`", keys.join("/"))))
            };
            (
                number(&["hue", "h", "hue_degrees", "h_deg"])?,
                number(&["saturation", "s", "sat"])?,
                number(&["brightness", "b", "value", "v", "bright"])?,
            )
        }
        _ => return Err(ToolError::invalid_params("colour value must be [h, s, b] or {hue, saturation, brightness}")),
    };
    let h = if (1.0..=360.0).contains(&h) { h / 360.0 } else { h };
    Ok([h.clamp(0.0, 1.0), s.clamp(0.0, 1.0), b.clamp(0.0, 1.0)])
}

fn control_value<'a>(args: &'a Args, kind: &str) -> Result<&'a Value, ToolError> {
    args.get("value").ok_or_else(|| ToolError::invalid_params(format!("Missing required `value` for {kind} control")))
}

fn set_switch_control(plugins: &Plugins, key: &str, args: &Args) -> Result<Value, ToolError> {
    let value = control_value(args, "switch")?;
    let on = match value {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().unwrap_or(0.0) != 0.0,
        _ => return Err(ToolError::invalid_params("Switch value must be a boolean")),
    };
    if !plugins.set_switch(key.to_owned(), on) {
        return Err(ToolError::not_found(format!("Plugin switch not found: {key}")));
    }
    Ok(json!(on))
}

fn set_slider_control(plugins: &Plugins, key: &str, args: &Args) -> Result<Value, ToolError> {
    let value = control_value(args, "slider")?;
    let number = value.as_f64().ok_or_else(|| ToolError::invalid_params("Slider value must be a number"))? as f32;
    match plugins.set_slider(key.to_owned(), number) {
        Some(v) => Ok(json!(v)),
        None => Err(ToolError::not_found(format!("Plugin slider not found: {key}"))),
    }
}

fn set_colour_control(plugins: &Plugins, key: &str, args: &Args) -> Result<Value, ToolError> {
    let value = control_value(args, "colour")?;
    let [h, s, b] = parse_colour(value)?;
    let changed = plugins.set_colour(key.to_owned(), h, s, b);
    if changed.is_empty() {
        // Either the colour control doesn't exist or the value was already there; tell them apart.
        let exists = all_controls(plugins).iter().any(|c| c.key() == key && matches!(c, PluginControl::Colour { .. }));
        if !exists {
            return Err(ToolError::not_found(format!("Plugin colour control not found: {key}")));
        }
    }
    Ok(json!({
        "value": [h, s, b],
        "changed": changed.iter().map(control_json).collect::<Vec<_>>(),
    }))
}

fn set_texture_control(plugins: &Plugins, key: &str, args: &Args) -> Result<Value, ToolError> {
    let value = control_value(args, "texture")?;
    let number = value
        .as_i64()
        .or_else(|| value.as_f64().map(|v| v.round() as i64))
        .ok_or_else(|| ToolError::invalid_params("Texture value must be an integer"))?;
    let n = i32::try_from(number).map_err(|_| ToolError::invalid_params("Texture value is out of range"))?;
    match plugins.set_texture(key.to_owned(), n) {
        Some(v) => Ok(json!(v)),
        None => Err(ToolError::not_found(format!("Plugin texture control not found: {key}"))),
    }
}

fn set_path_control(
    plugins: &Plugins,
    key: &str,
    control: Option<&PluginControl>,
    kind: &str,
    args: &Args,
) -> Result<Value, ToolError> {
    let value = control_value(args, "file/folder")?;
    let path = value.as_str().ok_or_else(|| ToolError::invalid_params("File/folder value must be a path string"))?;
    let name =
        Path::new(path).file_name().and_then(|s| s.to_str()).filter(|s| !s.is_empty()).unwrap_or("Folder").to_owned();
    let Some(control) = control else {
        return Err(ToolError::not_found(format!("Plugin control not found: {key}")));
    };
    match control {
        PluginControl::File { control } => {
            if kind == "folder" {
                return Err(ToolError::invalid_params(format!("Control `{key}` takes a file, not a folder")));
            }
            let bytes = util::read_file_bytes(path)?;
            let done = match control.accepts {
                PluginFileKind::Picture => plugins.set_picture_file(key.to_owned(), name.clone(), bytes),
                PluginFileKind::Sound => plugins.set_sound_file(key.to_owned(), name.clone(), bytes),
            };
            if !done {
                return Err(ToolError::new(format!(
                    "Could not set `{key}` from `{path}` (wrong file type or unreadable)"
                )));
            }
            Ok(json!({ "path": path, "name": name, "accepts": match control.accepts {
                PluginFileKind::Sound => "sound",
                PluginFileKind::Picture => "picture",
            } }))
        }
        PluginControl::Folder { .. } => {
            if kind == "file" {
                return Err(ToolError::invalid_params(format!("Control `{key}` takes a folder, not a file")));
            }
            if !plugins.set_folder(key.to_owned(), path.to_owned(), name.clone()) {
                return Err(ToolError::new(format!("Could not set folder `{key}` to `{path}`")));
            }
            Ok(json!({ "location": path, "name": name }))
        }
        _ => Err(ToolError::invalid_params(format!("Control `{key}` does not take a file or folder"))),
    }
}

fn set_control(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let id = args::req_str(args, "id")?.to_owned();
    let key_arg = args::req_str(args, "key")?.to_owned();
    let (key, control) = find_control(&backend.plugins, &id, &key_arg);
    let explicit_kind = args::opt_str(args, "kind")?.map(str::to_ascii_lowercase);
    let inferred = match &control {
        Some(PluginControl::Switch { .. }) => "switch",
        Some(PluginControl::Slider { .. }) => "slider",
        Some(PluginControl::Colour { .. }) => "colour",
        Some(PluginControl::Texture { .. }) => "texture",
        Some(PluginControl::File { .. }) | Some(PluginControl::Folder { .. }) => "text",
        None => "",
    };
    let kind = explicit_kind.as_deref().unwrap_or(inferred);
    if kind.is_empty() {
        return Err(ToolError::not_found(format!("Plugin control not found: {id} / {key_arg}")));
    }
    let value = match kind {
        "clear" => {
            let done = backend.plugins.clear_file(key.clone());
            if !done {
                return Err(ToolError::not_found(format!("Plugin file/folder control not found: {key}")));
            }
            json!(true)
        }
        "switch" => set_switch_control(&backend.plugins, &key, args)?,
        "slider" => set_slider_control(&backend.plugins, &key, args)?,
        "colour" | "color" => set_colour_control(&backend.plugins, &key, args)?,
        "texture" => set_texture_control(&backend.plugins, &key, args)?,
        "text" | "file" | "folder" => set_path_control(&backend.plugins, &key, control.as_ref(), kind, args)?,
        other => return Err(ToolError::invalid_params(format!("Unknown plugin control kind: {other}"))),
    };
    let current = all_controls(&backend.plugins)
        .into_iter()
        .find(|c| c.key() == key)
        .map(|c| control_json(&c))
        .unwrap_or(Value::Null);
    args::json(json!({
        "ok": true,
        "id": id,
        "key": key,
        "kind": kind,
        "value": value,
        "control": current,
    }))
}

pub(crate) fn call(backend: &CoreMcpBackend, name: &str, args: &Args) -> Option<ToolResult> {
    match name {
        "plugins.list" => Some(list(backend)),
        "plugins.enable" => Some(enable(backend, args, true)),
        "plugins.disable" => Some(enable(backend, args, false)),
        "plugins.get_controls" => Some(get_controls(backend, args)),
        "plugins.set_control" => Some(set_control(backend, args)),
        _ => None,
    }
}
