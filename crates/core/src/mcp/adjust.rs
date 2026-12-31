// i18n: literal file — MCP tool errors are English protocol responses, not UI text.
//! Adjustment tools: apply and preview the full filter set.

use procraft_mcp::{ImageBlock, ToolError, ToolOutput, ToolResult, base64_encode};
use serde_json::{Map, Value, json};

use super::args::{self, Args};
use super::util;
use super::{CoreMcpBackend, apply_touch_commands, canvas, canvas_to_window};
use crate::{
    AdjustShown, Adjustment, CanvasSession, ChromaticKind, GlitchKind, HalftoneKind, LiquifyKind, NoiseKind, PenSample,
    PerspectiveKind, PointerKind,
};

fn adjustment_from_name(name: &str) -> Result<Adjustment, ToolError> {
    match name.to_ascii_lowercase().as_str() {
        "hsb" | "hue_saturation_brightness" => Ok(Adjustment::Hsb),
        "color_balance" | "colour_balance" | "balance" => Ok(Adjustment::ColorBalance),
        "curves" | "curve" => Ok(Adjustment::Curves),
        "gradient_map" | "gradient" => Ok(Adjustment::GradientMap),
        "blur" | "gaussian_blur" | "gaussian" => Ok(Adjustment::GaussianBlur),
        "motion_blur" | "motion" => Ok(Adjustment::MotionBlur),
        "perspective_blur" | "perspective" => Ok(Adjustment::PerspectiveBlur),
        "noise" => Ok(Adjustment::Noise),
        "sharpen" => Ok(Adjustment::Sharpen),
        "bloom" => Ok(Adjustment::Bloom),
        "glitch" => Ok(Adjustment::Glitch),
        "halftone" => Ok(Adjustment::Halftone),
        "chromatic_aberration" | "chromatic" | "chroma" => Ok(Adjustment::ChromaticAberration),
        "liquify" => Ok(Adjustment::Liquify),
        "clone" | "cloning" => Ok(Adjustment::Clone),
        other => Err(ToolError::invalid_params(format!("Unknown adjustment: {other}"))),
    }
}

fn adjustment_name(adjustment: Adjustment) -> &'static str {
    match adjustment {
        Adjustment::Hsb => "hsb",
        Adjustment::ColorBalance => "color_balance",
        Adjustment::Curves => "curves",
        Adjustment::GradientMap => "gradient_map",
        Adjustment::GaussianBlur => "blur",
        Adjustment::MotionBlur => "motion_blur",
        Adjustment::PerspectiveBlur => "perspective_blur",
        Adjustment::Noise => "noise",
        Adjustment::Sharpen => "sharpen",
        Adjustment::Bloom => "bloom",
        Adjustment::Glitch => "glitch",
        Adjustment::Halftone => "halftone",
        Adjustment::ChromaticAberration => "chromatic_aberration",
        Adjustment::Liquify => "liquify",
        Adjustment::Clone => "clone",
        Adjustment::Plugin => "plugin",
    }
}

fn noise_kind_name(kind: NoiseKind) -> &'static str {
    match kind {
        NoiseKind::Clouds => "clouds",
        NoiseKind::Billows => "billows",
        NoiseKind::Ridges => "ridges",
    }
}

fn halftone_kind_name(kind: HalftoneKind) -> &'static str {
    match kind {
        HalftoneKind::FullColor => "full_color",
        HalftoneKind::ScreenPrint => "screen_print",
        HalftoneKind::Newspaper => "newspaper",
    }
}

fn chroma_kind_name(kind: ChromaticKind) -> &'static str {
    match kind {
        ChromaticKind::Perspective => "perspective",
        ChromaticKind::Displace => "displace",
    }
}

fn glitch_kind_name(kind: GlitchKind) -> &'static str {
    match kind {
        GlitchKind::Artifact => "artifact",
        GlitchKind::Wave => "wave",
        GlitchKind::Signal => "signal",
        GlitchKind::Diverge => "diverge",
    }
}

fn liquify_kind_name(kind: LiquifyKind) -> &'static str {
    match kind {
        LiquifyKind::Push => "push",
        LiquifyKind::TwirlRight => "twirl_right",
        LiquifyKind::TwirlLeft => "twirl_left",
        LiquifyKind::Pinch => "pinch",
        LiquifyKind::Expand => "expand",
        LiquifyKind::Crystals => "crystals",
        LiquifyKind::Edge => "edge",
        LiquifyKind::Reconstruct => "reconstruct",
    }
}

fn perspective_kind_name(kind: PerspectiveKind) -> &'static str {
    match kind {
        PerspectiveKind::Positional => "positional",
        PerspectiveKind::Directional => "directional",
    }
}

fn parse_noise_kind(name: &str) -> Result<NoiseKind, ToolError> {
    match name.to_ascii_lowercase().as_str() {
        "clouds" | "cloud" => Ok(NoiseKind::Clouds),
        "billows" | "billow" => Ok(NoiseKind::Billows),
        "ridges" | "ridge" => Ok(NoiseKind::Ridges),
        other => Err(ToolError::invalid_params(format!("Unknown noise kind: {other}"))),
    }
}

fn parse_halftone_kind(name: &str) -> Result<HalftoneKind, ToolError> {
    match name.to_ascii_lowercase().as_str() {
        "full_color" | "fullcolor" | "full-colour" | "full-color" => Ok(HalftoneKind::FullColor),
        "screen_print" | "screenprint" | "screen-print" => Ok(HalftoneKind::ScreenPrint),
        "newspaper" | "newsprint" => Ok(HalftoneKind::Newspaper),
        other => Err(ToolError::invalid_params(format!("Unknown halftone kind: {other}"))),
    }
}

fn parse_chroma_kind(name: &str) -> Result<ChromaticKind, ToolError> {
    match name.to_ascii_lowercase().as_str() {
        "perspective" => Ok(ChromaticKind::Perspective),
        "displace" | "displacement" => Ok(ChromaticKind::Displace),
        other => Err(ToolError::invalid_params(format!("Unknown chromatic aberration kind: {other}"))),
    }
}

fn parse_glitch_kind(name: &str) -> Result<GlitchKind, ToolError> {
    match name.to_ascii_lowercase().as_str() {
        "artifact" | "artefact" => Ok(GlitchKind::Artifact),
        "wave" => Ok(GlitchKind::Wave),
        "signal" => Ok(GlitchKind::Signal),
        "diverge" | "divergence" => Ok(GlitchKind::Diverge),
        other => Err(ToolError::invalid_params(format!("Unknown glitch kind: {other}"))),
    }
}

fn parse_liquify_kind(name: &str) -> Result<LiquifyKind, ToolError> {
    match name.to_ascii_lowercase().as_str() {
        "push" => Ok(LiquifyKind::Push),
        "twirl_right" | "twirl-right" | "twirlright" => Ok(LiquifyKind::TwirlRight),
        "twirl_left" | "twirl-left" | "twirlleft" => Ok(LiquifyKind::TwirlLeft),
        "pinch" => Ok(LiquifyKind::Pinch),
        "expand" => Ok(LiquifyKind::Expand),
        "crystals" | "crystal" => Ok(LiquifyKind::Crystals),
        "edge" => Ok(LiquifyKind::Edge),
        "reconstruct" | "restore" => Ok(LiquifyKind::Reconstruct),
        other => Err(ToolError::invalid_params(format!("Unknown liquify kind: {other}"))),
    }
}

fn parse_perspective_kind(name: &str) -> Result<PerspectiveKind, ToolError> {
    match name.to_ascii_lowercase().as_str() {
        "positional" | "position" | "all" | "around" => Ok(PerspectiveKind::Positional),
        "directional" | "direction" | "arrow" => Ok(PerspectiveKind::Directional),
        other => Err(ToolError::invalid_params(format!("Unknown perspective blur kind: {other}"))),
    }
}

fn shown_json(shown: &AdjustShown) -> Value {
    json!({
        "adjustment": shown.adjustment.map(adjustment_name),
        "amount": shown.amount,
        "pencil": shown.pencil,
        "preview": shown.preview,
        "hsb": shown.hsb,
        "balance_tone": shown.balance_tone,
        "balance": shown.balance,
        "curve_channel": shown.curve_channel,
        "curves": shown.curves,
        "gradient": shown.gradient,
        "noise_kind": noise_kind_name(shown.noise_kind),
        "noise": shown.noise,
        "noise_multi": shown.noise_multi,
        "noise_added": shown.noise_added,
        "bloom": shown.bloom,
        "halftone_kind": halftone_kind_name(shown.halftone_kind),
        "chroma_kind": chroma_kind_name(shown.chroma_kind),
        "chroma": shown.chroma,
        "glitch_kind": glitch_kind_name(shown.glitch_kind),
        "glitch": shown.glitch,
        "liquify_kind": liquify_kind_name(shown.liquify_kind),
        "liquify": shown.liquify,
        "liquify_amount": shown.liquify_amount,
        "liquified": shown.liquified,
        "clone_puck": shown.clone_puck,
        "clone_locked": shown.clone_locked,
        "perspective_kind": perspective_kind_name(shown.perspective_kind),
        "perspective_puck": shown.perspective_puck,
        "changed": shown.changed,
        "plugin": shown.plugin.as_ref().map(|p| format!("{p:?}")),
    })
}

fn pf(params: Option<&Map<String, Value>>, key: &str) -> Option<f32> {
    params.and_then(|p| p.get(key)).and_then(Value::as_f64).map(|v| v as f32)
}

fn pb(params: Option<&Map<String, Value>>, key: &str) -> Option<bool> {
    params.and_then(|p| p.get(key)).and_then(Value::as_bool)
}

fn ps<'a>(params: Option<&'a Map<String, Value>>, key: &str) -> Option<&'a str> {
    params.and_then(|p| p.get(key)).and_then(Value::as_str)
}

fn p_arr<'a>(params: Option<&'a Map<String, Value>>, key: &str) -> Option<&'a Vec<Value>> {
    params.and_then(|p| p.get(key)).and_then(Value::as_array)
}

fn number(v: &Value) -> Option<f32> {
    v.as_f64().map(|n| n as f32).filter(|n| n.is_finite())
}

fn color_value(v: &Value) -> Option<[f32; 3]> {
    match v {
        Value::String(text) => util::parse_hex_color(text).map(util::u32_rgb),
        Value::Array(items) => {
            if items.len() < 3 {
                return None;
            }
            let r = number(items.first()?)?;
            let g = number(items.get(1)?)?;
            let b = number(items.get(2)?)?;
            Some([r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0)])
        }
        Value::Object(map) => {
            let r = map.get("r").and_then(Value::as_f64)? as f32;
            let g = map.get("g").and_then(Value::as_f64)? as f32;
            let b = map.get("b").and_then(Value::as_f64)? as f32;
            Some([r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0)])
        }
        _ => None,
    }
}

fn parse_curve(value: &Value) -> Result<Vec<(f32, f32)>, ToolError> {
    let mut points: Vec<(f32, f32)> = Vec::new();
    let Some(items) = value.as_array() else {
        return Err(ToolError::invalid_params("Curve channel must be an array of [x, y] points"));
    };
    if items.iter().all(Value::is_number) {
        if items.len() % 2 != 0 || items.len() < 4 {
            return Err(ToolError::invalid_params(
                "Flat curve points need an even number of coordinates (at least two points)",
            ));
        }
        for pair in items.as_chunks::<2>().0 {
            let [x_value, y_value] = pair;
            let x = number(x_value).unwrap_or(0.0);
            let y = number(y_value).unwrap_or(0.0);
            points.push((x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)));
        }
    } else {
        for item in items {
            let (x, y) = match item {
                Value::Array(pair) if pair.len() >= 2 => {
                    let x = pair
                        .first()
                        .and_then(number)
                        .ok_or_else(|| ToolError::invalid_params("Curve point must have numeric x and y"))?;
                    let y = pair
                        .get(1)
                        .and_then(number)
                        .ok_or_else(|| ToolError::invalid_params("Curve point must have numeric x and y"))?;
                    (x, y)
                }
                Value::Object(map) => {
                    let x = map
                        .get("x")
                        .and_then(Value::as_f64)
                        .ok_or_else(|| ToolError::invalid_params("Curve point needs `x` and `y`"))?
                        as f32;
                    let y = map
                        .get("y")
                        .and_then(Value::as_f64)
                        .ok_or_else(|| ToolError::invalid_params("Curve point needs `x` and `y`"))?
                        as f32;
                    (x, y)
                }
                _ => return Err(ToolError::invalid_params("Curve points must be [x, y] pairs or {x, y} objects")),
            };
            points.push((x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)));
        }
    }
    if points.len() < 2 {
        return Err(ToolError::invalid_params("A curve needs at least two points"));
    }
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    points.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-4);
    if points.len() < 2 {
        return Err(ToolError::invalid_params("A curve needs at least two distinct x positions"));
    }
    let first = points.first().copied().unwrap_or((0.0, 0.0));
    if first.0 > 0.0 {
        points.insert(0, (0.0, first.1));
    }
    let last = points.last().copied().unwrap_or((1.0, 1.0));
    if last.0 < 1.0 {
        points.push((1.0, last.1));
    }
    Ok(points)
}

fn parse_balance_channel(value: &Value, what: &str) -> Result<[f32; 3], ToolError> {
    let mut rgb = match value {
        Value::Array(items) if items.len() >= 3 => {
            let r = items
                .first()
                .and_then(number)
                .ok_or_else(|| ToolError::invalid_params(format!("{what} must contain three numbers")))?;
            let g = items
                .get(1)
                .and_then(number)
                .ok_or_else(|| ToolError::invalid_params(format!("{what} must contain three numbers")))?;
            let b = items
                .get(2)
                .and_then(number)
                .ok_or_else(|| ToolError::invalid_params(format!("{what} must contain three numbers")))?;
            [r, g, b]
        }
        Value::Object(map) => {
            let r = map
                .get("r")
                .and_then(Value::as_f64)
                .ok_or_else(|| ToolError::invalid_params(format!("{what} needs r, g, b")))? as f32;
            let g = map
                .get("g")
                .and_then(Value::as_f64)
                .ok_or_else(|| ToolError::invalid_params(format!("{what} needs r, g, b")))? as f32;
            let b = map
                .get("b")
                .and_then(Value::as_f64)
                .ok_or_else(|| ToolError::invalid_params(format!("{what} needs r, g, b")))? as f32;
            [r, g, b]
        }
        _ => return Err(ToolError::invalid_params(format!("{what} must be [r, g, b] or {{r, g, b}}"))),
    };
    // -1..1 inputs are accepted and mapped onto the 0..1 slider range.
    if rgb.iter().any(|v| *v < 0.0) {
        rgb = rgb.map(|v| (v + 1.0) * 0.5);
    }
    Ok(rgb.map(|v| v.clamp(0.0, 1.0)))
}

fn parse_gradient_stops(params: Option<&Map<String, Value>>) -> Vec<f32> {
    let Some(stops) = p_arr(params, "stops") else {
        return vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    };
    let mut out = Vec::with_capacity(stops.len() * 4);
    let mut parsed: Vec<(f32, [f32; 3])> = Vec::new();
    for stop in stops {
        match stop {
            Value::Array(items) if items.len() >= 4 => {
                let pos = number(items.first().unwrap_or(&Value::Null)).unwrap_or(0.0);
                let r = number(items.get(1).unwrap_or(&Value::Null)).unwrap_or(0.0);
                let g = number(items.get(2).unwrap_or(&Value::Null)).unwrap_or(0.0);
                let b = number(items.get(3).unwrap_or(&Value::Null)).unwrap_or(0.0);
                parsed.push((pos.clamp(0.0, 1.0), [r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0)]));
            }
            Value::Object(map) => {
                let pos = ["position", "pos", "at", "offset"]
                    .iter()
                    .find_map(|k| map.get(*k).and_then(Value::as_f64))
                    .unwrap_or(0.0) as f32;
                let rgb = map
                    .get("color")
                    .or_else(|| map.get("colour"))
                    .or_else(|| map.get("rgb"))
                    .and_then(color_value)
                    .or_else(|| {
                        let r = map.get("r")?.as_f64()? as f32;
                        let g = map.get("g")?.as_f64()? as f32;
                        let b = map.get("b")?.as_f64()? as f32;
                        Some([r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0)])
                    })
                    .unwrap_or([0.0, 0.0, 0.0]);
                parsed.push((pos.clamp(0.0, 1.0), rgb));
            }
            _ => {}
        }
    }
    if parsed.is_empty() {
        return vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    }
    parsed.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (pos, rgb) in parsed {
        out.extend([pos, rgb[0], rgb[1], rgb[2]]);
    }
    out
}

fn canvas_point(value: &Value) -> Option<(f32, f32)> {
    match value {
        Value::Array(pair) if pair.len() >= 2 => Some((number(pair.first()?)?, number(pair.get(1)?)?)),
        Value::Object(map) => {
            let x = map.get("x")?.as_f64()? as f32;
            let y = map.get("y")?.as_f64()? as f32;
            Some((x, y))
        }
        _ => None,
    }
}

/// Parses a stroke's point list in canvas pixels into flat window points `[x, y, pressure?, ...]`.
fn stroke_points(session: &CanvasSession, value: &Value, pressure: f32) -> Result<Vec<(f32, f32, f32)>, ToolError> {
    let Some(items) = value.as_array() else {
        return Err(ToolError::invalid_params("Stroke `points` must be an array of [x, y] pairs"));
    };
    let mut out = Vec::new();
    if items.iter().all(Value::is_number) {
        if items.len() % 2 != 0 || items.len() < 2 {
            return Err(ToolError::invalid_params("Flat stroke points need pairs of coordinates"));
        }
        for pair in items.as_chunks::<2>().0 {
            let [x_value, y_value] = pair;
            let x = number(x_value).unwrap_or(0.0);
            let y = number(y_value).unwrap_or(0.0);
            let (wx, wy) = canvas_to_window(session, x, y);
            out.push((wx, wy, pressure));
        }
        return Ok(out);
    }
    for item in items {
        match item {
            Value::Array(pair) if pair.len() >= 2 => {
                let x = number(pair.first().unwrap_or(&Value::Null)).unwrap_or(0.0);
                let y = number(pair.get(1).unwrap_or(&Value::Null)).unwrap_or(0.0);
                let p = pair.get(2).and_then(number).unwrap_or(pressure).clamp(0.0, 1.0);
                let (wx, wy) = canvas_to_window(session, x, y);
                out.push((wx, wy, p));
            }
            Value::Object(map) => {
                let (x, y) =
                    canvas_point(item).ok_or_else(|| ToolError::invalid_params("Stroke point needs x and y"))?;
                let p =
                    map.get("pressure").and_then(Value::as_f64).map(|v| v as f32).unwrap_or(pressure).clamp(0.0, 1.0);
                let (wx, wy) = canvas_to_window(session, x, y);
                out.push((wx, wy, p));
            }
            _ => return Err(ToolError::invalid_params("Stroke points must be [x, y] pairs or {x, y} objects")),
        }
    }
    Ok(out)
}

fn configure(
    backend: &CoreMcpBackend,
    session: &CanvasSession,
    adjustment: Adjustment,
    params: Option<&Map<String, Value>>,
) -> Result<(), ToolError> {
    let shown = session.adjustment_shown();
    match adjustment {
        Adjustment::Hsb => {
            let hue = pf(params, "hue").unwrap_or(0.5);
            let sat = pf(params, "saturation").unwrap_or(0.5);
            let bri = pf(params, "brightness").unwrap_or(0.5);
            session.adjustment_hsb(hue, sat, bri);
        }
        Adjustment::ColorBalance => {
            let mut balance = [0.5f32; 9];
            for (i, key) in ["shadows", "midtones", "highlights"].iter().enumerate() {
                if let Some(value) = params.and_then(|p| p.get(*key)) {
                    let rgb = parse_balance_channel(value, key)?;
                    if let Some(slot) = balance.get_mut(i * 3..i * 3 + 3) {
                        slot.copy_from_slice(&rgb);
                    }
                }
            }
            session.mcp_adjust_balance(balance);
        }
        Adjustment::Curves => {
            let mut curves: [Vec<(f32, f32)>; crate::adjusting::CURVES] =
                std::array::from_fn(|_| crate::adjusting::straight());
            for (i, key) in ["all", "red", "green", "blue", "alpha"].iter().enumerate() {
                if let Some(value) = params.and_then(|p| p.get(*key))
                    && let Some(slot) = curves.get_mut(i)
                {
                    *slot = parse_curve(value)?;
                }
            }
            session.mcp_adjust_curves(curves);
        }
        Adjustment::GradientMap => {
            let stops = parse_gradient_stops(params);
            let amount = pf(params, "amount").unwrap_or(1.0);
            session.mcp_adjust_gradient(stops, amount);
        }
        Adjustment::GaussianBlur | Adjustment::Sharpen => {
            let amount = pf(params, "amount").unwrap_or(0.5);
            session.mcp_adjust_amount(amount);
        }
        Adjustment::MotionBlur => {
            let dx = pf(params, "dx").unwrap_or(120.0);
            let dy = pf(params, "dy").unwrap_or(0.0);
            session.adjustment_motion(dx, dy);
        }
        Adjustment::PerspectiveBlur => {
            let kind = match ps(params, "kind") {
                Some(name) => parse_perspective_kind(name)?,
                None => shown.perspective_kind,
            };
            let amount = pf(params, "amount").unwrap_or(0.5);
            let origin = match params.and_then(|p| p.get("origin")) {
                Some(value) => {
                    let (x, y) =
                        canvas_point(value).ok_or_else(|| ToolError::invalid_params("`origin` must be [x, y]"))?;
                    Some((x, y))
                }
                None => None,
            };
            let arrow = pf(params, "arrow").map(f32::to_radians);
            session.mcp_adjust_perspective(kind, amount, origin, arrow);
        }
        Adjustment::Noise => {
            let kind = match ps(params, "kind") {
                Some(name) => parse_noise_kind(name)?,
                None => shown.noise_kind,
            };
            let amount = pf(params, "amount").unwrap_or(0.5);
            let base: [f32; 3] = if let [scale, octaves, turbulence, ..] = shown.noise.as_slice() {
                [*scale, *octaves, *turbulence]
            } else {
                [0.0, 0.0, 0.7]
            };
            let noise = [
                pf(params, "scale").unwrap_or(base[0]),
                pf(params, "octaves").unwrap_or(base[1]),
                pf(params, "turbulence").unwrap_or(base[2]),
            ];
            let multi = pb(params, "multi").unwrap_or(shown.noise_multi);
            let added = pb(params, "added").unwrap_or(shown.noise_added);
            session.mcp_adjust_noise(kind, amount, noise, multi, added);
        }
        Adjustment::Bloom => {
            let amount = pf(params, "amount").unwrap_or(0.5);
            let base: [f32; 3] = if let [transition, size, burn, ..] = shown.bloom.as_slice() {
                [*transition, *size, *burn]
            } else {
                [1.0, 0.3, 0.35]
            };
            let bloom = [
                pf(params, "transition").unwrap_or(base[0]),
                pf(params, "size").unwrap_or(base[1]),
                pf(params, "burn").unwrap_or(base[2]),
            ];
            session.mcp_adjust_bloom(amount, bloom);
        }
        Adjustment::Glitch => {
            let kind = match ps(params, "kind") {
                Some(name) => parse_glitch_kind(name)?,
                None => shown.glitch_kind,
            };
            let amount = pf(params, "amount").unwrap_or(0.5);
            let values = p_arr(params, "values").map(|items| items.iter().filter_map(number).collect::<Vec<f32>>());
            let zoom = pf(params, "zoom");
            session.mcp_adjust_glitch(kind, amount, values, zoom);
        }
        Adjustment::Halftone => {
            let kind = match ps(params, "kind") {
                Some(name) => parse_halftone_kind(name)?,
                None => shown.halftone_kind,
            };
            let amount = pf(params, "amount").unwrap_or(0.5);
            session.mcp_adjust_halftone(kind, amount);
        }
        Adjustment::ChromaticAberration => {
            let kind = match ps(params, "kind") {
                Some(name) => parse_chroma_kind(name)?,
                None => shown.chroma_kind,
            };
            let amount = pf(params, "amount").unwrap_or(0.5);
            let dx = pf(params, "dx").unwrap_or(0.0);
            let dy = pf(params, "dy").unwrap_or(0.0);
            let base: [f32; 2] = if let [first, second, ..] = shown.chroma.as_slice() {
                [*first, *second]
            } else {
                [0.0, 0.0]
            };
            let a = pf(params, "a").unwrap_or(base[0]);
            let b = pf(params, "b").unwrap_or(base[1]);
            session.mcp_adjust_chroma(kind, amount, (dx, dy), [a, b]);
        }
        Adjustment::Liquify => {
            if let Some(name) = ps(params, "kind") {
                let kind = parse_liquify_kind(name)?;
                session.adjustment_liquify_kind(kind);
            }
            if let Some(value) = pf(params, "size") {
                session.adjustment_liquify_value(0, value);
            }
            if let Some(value) = pf(params, "pressure") {
                session.adjustment_liquify_value(1, value);
            }
            if let Some(value) = pf(params, "distortion") {
                session.adjustment_liquify_value(2, value);
            }
            if let Some(value) = pf(params, "momentum") {
                session.adjustment_liquify_value(3, value);
            }
            let amount = pf(params, "amount").unwrap_or(1.0);
            session.adjustment_liquify_amount(amount.clamp(0.0, 1.0));
            if let Some(strokes) = p_arr(params, "strokes") {
                for stroke in strokes {
                    let (points_value, pressure) = match stroke {
                        Value::Object(map) => {
                            let points = map
                                .get("points")
                                .ok_or_else(|| ToolError::invalid_params("Liquify stroke needs `points`"))?;
                            let pressure = map
                                .get("pressure")
                                .and_then(Value::as_f64)
                                .map(|v| v as f32)
                                .unwrap_or(1.0)
                                .clamp(0.0, 1.0);
                            (points, pressure)
                        }
                        other => (other, 1.0),
                    };
                    let pts = stroke_points(session, points_value, pressure)?;
                    if pts.is_empty() {
                        continue;
                    }
                    let mut flat = Vec::with_capacity(pts.len() * 4);
                    for (wx, wy, p) in &pts {
                        flat.extend([*wx, *wy, *p, 16.0]);
                    }
                    session.adjustment_liquify_stroke(flat, true, true);
                    let _ = session.adjustment_liquify_lift();
                }
            }
        }
        Adjustment::Clone => {
            if let Some(source) = params.and_then(|p| p.get("source")) {
                let (x, y) =
                    canvas_point(source).ok_or_else(|| ToolError::invalid_params("Clone `source` must be {x, y}"))?;
                let (wx, wy) = canvas_to_window(session, x, y);
                session.adjustment_clone_move(wx, wy);
            }
            if let Some(lock) = pb(params, "lock") {
                let _ = session.adjustment_clone_lock(lock);
            }
            if let Some(strokes) = p_arr(params, "strokes") {
                for stroke in strokes {
                    let (points_value, pressure) = match stroke {
                        Value::Object(map) => {
                            let points = map
                                .get("points")
                                .ok_or_else(|| ToolError::invalid_params("Clone stroke needs `points`"))?;
                            let pressure = map
                                .get("pressure")
                                .and_then(Value::as_f64)
                                .map(|v| v as f32)
                                .unwrap_or(1.0)
                                .clamp(0.0, 1.0);
                            (points, pressure)
                        }
                        other => (other, 1.0),
                    };
                    let pts = stroke_points(session, points_value, pressure)?;
                    if pts.is_empty() {
                        continue;
                    }
                    let id = backend.fresh_pointer_id();
                    let t = backend.tick_ms();
                    let samples: Vec<PenSample> = pts
                        .iter()
                        .enumerate()
                        .map(|(i, (x, y, p))| PenSample {
                            x: *x,
                            y: *y,
                            pressure: *p,
                            tilt: 0.0,
                            orientation: 0.0,
                            time_ms: t + i as f64 * 16.0,
                            roll: 0.0,
                        })
                        .collect();
                    let Some(first) = samples.first().copied() else { continue };
                    let rest = samples.get(1..).unwrap_or(&[]).to_vec();
                    let last = rest
                        .last()
                        .copied()
                        .unwrap_or_else(|| PenSample { time_ms: first.time_ms + 16.0, ..first });
                    let mut commands = session.touch_down(id, PointerKind::Stylus, vec![first]);
                    if !rest.is_empty() {
                        commands.extend(session.touch_move(id, rest));
                    }
                    commands.extend(session.touch_up(id, vec![PenSample { time_ms: last.time_ms + 16.0, ..last }]));
                    apply_touch_commands(session, &commands);
                }
            }
        }
        Adjustment::Plugin => {
            return Err(ToolError::invalid_params("Plugin filters are not adjusted through this tool"));
        }
    }
    Ok(())
}

fn start_fresh(session: &CanvasSession, adjustment: Adjustment) -> Result<(), ToolError> {
    let shown = session.adjustment_shown();
    if shown.adjustment == Some(adjustment) {
        return Ok(());
    }
    if shown.adjustment.is_some() {
        session.adjustment_end(false);
    }
    if !session.adjustment_start(adjustment) {
        return Err(ToolError::new(format!("Could not start {} on the current layer", adjustment_name(adjustment))));
    }
    Ok(())
}

fn apply(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let name = args::req_str(args, "adjustment")?;
    let adjustment = adjustment_from_name(name)?;
    let params = args::opt_object(args, "params")?;
    if adjustment == Adjustment::Clone {
        let copy = params.cloned();
        start_fresh(&session, adjustment)?;
        configure(backend, &session, adjustment, copy.as_ref())?;
    } else {
        start_fresh(&session, adjustment)?;
        configure(backend, &session, adjustment, params)?;
    }
    let ended = session.adjustment_end(true);
    args::json(json!({
        "ok": true,
        "applied": adjustment_name(adjustment),
        "ended": ended,
        "adjustment": shown_json(&session.adjustment_shown()),
        "state": canvas::state_json(backend, &session),
        "history": super::input::history_summary(&session),
    }))
}

fn png_dimensions(png: &[u8]) -> (u32, u32) {
    let be32 = |at: usize| -> u32 {
        png.get(at..at + 4)
            .and_then(|b| <[u8; 4]>::try_from(b).ok())
            .map_or(0, u32::from_be_bytes)
    };
    if png.len() >= 24 && png.get(0..8) == Some(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        (be32(16), be32(20))
    } else {
        (0, 0)
    }
}

fn preview(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let params = args::opt_object(args, "params")?;
    let target = match args::opt_str(args, "adjustment")? {
        Some(name) => Some(adjustment_from_name(name)?),
        None => None,
    };
    let commit = args::opt_bool_default(args, "commit", false)?;
    let cancel = args::opt_bool_default(args, "cancel", false)?;
    if commit && cancel {
        return Err(ToolError::invalid_params("`commit` and `cancel` cannot both be true"));
    }
    let original = args::opt_bool(args, "original")?;

    if let Some(adjustment) = target {
        start_fresh(&session, adjustment)?;
        let copy = params.cloned();
        configure(backend, &session, adjustment, copy.as_ref())?;
    } else if params.is_some() {
        let open = session.adjustment_shown().adjustment;
        match open {
            Some(adjustment) => {
                let copy = params.cloned();
                configure(backend, &session, adjustment, copy.as_ref())?;
            }
            None => return Err(ToolError::new("No adjustment is open; pass `adjustment` to start one")),
        }
    }
    if let Some(original) = original {
        session.adjustment_preview(original);
    }
    let mut committed = false;
    let mut cancelled = false;
    if commit {
        committed = session.adjustment_end(true);
    } else if cancel {
        cancelled = session.adjustment_end(false);
    }

    let mut object = Map::new();
    object.insert("ok".to_owned(), json!(true));
    object.insert("committed".to_owned(), json!(committed));
    object.insert("cancelled".to_owned(), json!(cancelled));
    object.insert("adjustment".to_owned(), shown_json(&session.adjustment_shown()));
    object.insert("state".to_owned(), canvas::state_json(backend, &session));
    object.insert("history".to_owned(), super::input::history_summary(&session));

    let want_screenshot = args::opt_bool_default(args, "screenshot", false)?;
    let mut images = Vec::new();
    if want_screenshot {
        let max_side = args::opt_u32(args, "max_side")?.unwrap_or(1024).clamp(1, 8192);
        let scope = args::opt_str(args, "scope")?.unwrap_or("canvas");
        let png = if scope == "full_ui" { backend.host.screenshot_png() } else { None };
        let (png, actual_scope) = match png {
            Some(png) => (png, "full_ui"),
            None => {
                let image = session
                    .canvas_thumbnail(max_side)
                    .ok_or_else(|| ToolError::new("Could not render the canvas preview"))?;
                (util::encode_thumbnail_png_limited(&image, max_side)?, "canvas")
            }
        };
        let (width, height) = png_dimensions(&png);
        let b64 = base64_encode(&png);
        object.insert(
            "screenshot".to_owned(),
            json!({
                "scope": actual_scope,
                "width": width,
                "height": height,
                "bytes": png.len(),
                "mime_type": "image/png",
                "png_base64": b64.clone(),
            }),
        );
        images.push(ImageBlock::png_base64(b64));
    }
    let mut out = ToolOutput::json(Value::Object(object));
    out.images = images;
    Ok(out)
}

pub(crate) fn call(backend: &CoreMcpBackend, name: &str, args: &Args) -> Option<ToolResult> {
    match name {
        "adjust.apply" => Some(apply(backend, args)),
        "adjust.preview" => Some(preview(backend, args)),
        _ => None,
    }
}
