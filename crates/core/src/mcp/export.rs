// i18n: literal file — MCP tool errors are English protocol responses, not UI text.
//! Export tools: still images, animation (GIF/APNG/MP4) and recorded timelapse.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use procraft_engine::formats::GifWriter;
use procraft_mcp::{ToolError, ToolResult, base64_encode};
use serde_json::{Map, Value, json};

use super::args::{self, Args};
use super::util;
use super::{CoreMcpBackend, canvas};
use crate::TimeLapse;
use crate::layers::ThumbnailImage;

fn temp_path(prefix: &str, ext: &str) -> String {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let name = format!("procraft-{prefix}-{}-{nanos}.{ext}", std::process::id());
    std::env::temp_dir().join(name).to_string_lossy().into_owned()
}

fn ensure_parent(path: &str) -> Result<(), ToolError> {
    if let Some(parent) = Path::new(path).parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| ToolError::new(format!("Could not create export folder: {e}")))?;
    }
    Ok(())
}

fn export_error(e: crate::MobileError) -> ToolError {
    ToolError::new(e.to_string())
}

fn export_image(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let format = args::req_str(args, "format")?.to_ascii_lowercase();
    let path_arg = args::opt_str(args, "path")?.map(str::to_owned);
    let default_b64 = path_arg.is_none();
    let return_base64 = args::opt_bool_default(args, "return_base64", default_b64)?;
    let layers = args::opt_bool_default(args, "layers", false)?;
    let quality = args::opt_u32(args, "quality")?.unwrap_or(90).clamp(1, 100) as u8;
    let ext = match format.as_str() {
        "png" => "png",
        "jpeg" | "jpg" => "jpg",
        "psd" => "psd",
        "pdf" => "pdf",
        "tiff" | "tif" => "tif",
        other => return Err(ToolError::invalid_params(format!("Unknown export format: {other}"))),
    };
    if path_arg.is_none() && !return_base64 {
        return Err(ToolError::invalid_params("Provide `path` or set `return_base64` to true"));
    }
    let target = path_arg.clone().unwrap_or_else(|| temp_path("export", ext));
    ensure_parent(&target)?;
    let result = match format.as_str() {
        "png" => session.export_png(target.clone()),
        "jpeg" | "jpg" => session.export_jpeg(target.clone()),
        "psd" => session.export_psd(target.clone()),
        "pdf" => session.export_pdf(target.clone(), layers, quality),
        "tiff" | "tif" => session.export_tiff(target.clone()),
        _ => return Err(ToolError::invalid_params(format!("Unknown export format: {format}"))),
    };
    result.map_err(export_error)?;
    let bytes = std::fs::read(&target).map_err(|e| ToolError::new(format!("Could not read exported file: {e}")))?;
    let info = session.info();
    let mut object = Map::new();
    object.insert("ok".to_owned(), json!(true));
    object.insert("format".to_owned(), json!(format));
    object.insert("width".to_owned(), json!(info.width));
    object.insert("height".to_owned(), json!(info.height));
    object.insert("bytes".to_owned(), json!(bytes.len()));
    if let Some(path) = &path_arg {
        object.insert("path".to_owned(), json!(path));
    } else {
        object.insert("path".to_owned(), json!(Value::Null));
        let _ = std::fs::remove_file(&target);
    }
    if return_base64 {
        let b64 = base64_encode(&bytes);
        object.insert("base64".to_owned(), json!(b64));
        object.insert(
            "mime_type".to_owned(),
            json!(match format.as_str() {
                "png" => "image/png",
                "jpeg" | "jpg" => "image/jpeg",
                "psd" => "image/vnd.adobe.photoshop",
                "pdf" => "application/pdf",
                "tiff" | "tif" => "image/tiff",
                _ => "application/octet-stream",
            }),
        );
    }
    let _ = backend;
    args::json(serde_json::Value::Object(object))
}

fn export_animation(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let session = backend.session()?;
    let format = args::opt_str(args, "format")?.unwrap_or("gif").to_ascii_lowercase();
    let settings_fps = session.animation_settings().map_or(12.0, |s| s.fps as f32);
    let fps = args::opt_f64(args, "fps")?.unwrap_or(settings_fps).clamp(0.1, 120.0);
    let max_side = args::opt_u32(args, "max_side")?.unwrap_or(0).min(16384);
    let dither = args::opt_bool_default(args, "dither", true)?;
    let per_frame_palette = args::opt_bool_default(args, "per_frame_palette", false)?;
    let transparent = args::opt_bool_default(args, "transparent", false)?;
    let path_arg = args::opt_str(args, "path")?.map(str::to_owned);
    let ext = match format.as_str() {
        "gif" => "gif",
        "apng" => "png",
        "mp4" => "mp4",
        other => return Err(ToolError::invalid_params(format!("Unknown animation export format: {other}"))),
    };
    let path = path_arg.clone().unwrap_or_else(|| temp_path("animation", ext));
    ensure_parent(&path)?;
    match format.as_str() {
        "gif" => session
            .export_gif(path.clone(), max_side, fps, dither, per_frame_palette, transparent)
            .map_err(export_error)?,
        "apng" => session.export_apng(path.clone(), max_side, fps, transparent).map_err(export_error)?,
        "mp4" => {
            if !backend.host.export_mp4(path.clone(), fps) {
                return Err(ToolError::new(
                    "MP4 export is not available (the host video exporter is missing or failed)",
                ));
            }
        }
        other => return Err(ToolError::invalid_params(format!("Unknown animation export format: {other}"))),
    }
    let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    if bytes == 0 && format != "mp4" {
        return Err(ToolError::new("The animation export wrote no bytes"));
    }
    args::json(json!({
        "ok": true,
        "format": format,
        "path": path_arg,
        "written": Some(path),
        "bytes": bytes,
        "fps": fps,
        "max_side": max_side,
        "frames": session.animation_frame_count(),
        "history": super::input::history_summary(&session),
    }))
}

fn fit_frame(image: &ThumbnailImage, target_w: u32, target_h: u32) -> Result<Vec<u8>, ToolError> {
    let (w, h) = (image.width.max(1), image.height.max(1));
    if w == target_w && h == target_h {
        return Ok(image.rgba.clone());
    }
    let Some(rgba) = image::RgbaImage::from_raw(w, h, image.rgba.clone()) else {
        return Err(ToolError::new("Timelapse frame pixels do not match its dimensions"));
    };
    let resized = image::imageops::resize(&rgba, target_w, target_h, image::imageops::FilterType::Triangle);
    Ok(resized.into_raw())
}

fn write_apng(path: &str, w: u32, h: u32, frames: &[Vec<u8>], fps: f32) -> Result<(), ToolError> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let delay = (1000.0 / fps.clamp(0.1, 1000.0)).round().clamp(1.0, 65535.0) as u16;
        if frames.len() > 1 {
            encoder
                .set_animated(frames.len() as u32, 0)
                .map_err(|e| ToolError::new(format!("APNG encoding failed: {e}")))?;
            encoder.set_frame_delay(delay, 1000).map_err(|e| ToolError::new(format!("APNG encoding failed: {e}")))?;
        }
        let mut writer = encoder.write_header().map_err(|e| ToolError::new(format!("APNG encoding failed: {e}")))?;
        for frame in frames {
            writer.write_image_data(frame).map_err(|e| ToolError::new(format!("APNG encoding failed: {e}")))?;
        }
    }
    util::write_file_bytes(path, &out)
}

fn write_gif(path: &str, w: u32, h: u32, frames: &[Vec<u8>], fps: f32, dither: bool) -> Result<(), ToolError> {
    let total_pixels = (w as usize).saturating_mul(h as usize).saturating_mul(frames.len().max(1));
    let stride = (total_pixels / (1 << 18)).max(1);
    let mut samples: Vec<[u8; 4]> = Vec::new();
    for frame in frames {
        let mut at = 0usize;
        while at + 3 < frame.len() {
            if let (Some(r), Some(g), Some(b)) = (frame.get(at), frame.get(at + 1), frame.get(at + 2)) {
                samples.push([*r, *g, *b, 255]);
            }
            at += stride.saturating_mul(4);
        }
    }
    if samples.is_empty() {
        return Err(ToolError::new("No pixels to encode in the timelapse"));
    }
    let delay_cs = ((100.0 / fps.clamp(0.5, 100.0)).round() as u16).max(1);
    let mut writer = GifWriter::shared(w, h, &samples);
    for frame in frames {
        let encoded = writer.encoded_frame(frame, delay_cs, dither);
        writer.add_encoded(&encoded);
    }
    let bytes = writer.finish();
    util::write_file_bytes(path, &bytes)
}

fn export_timelapse(backend: &CoreMcpBackend, args: &Args) -> ToolResult {
    let format = args::opt_str(args, "format")?.unwrap_or("gif").to_ascii_lowercase();
    if format != "gif" && format != "apng" {
        return Err(ToolError::invalid_params(format!("Unknown timelapse export format: {format}")));
    }
    let fps = args::opt_f64(args, "fps")?.unwrap_or(12.0).clamp(0.1, 60.0);
    let max_side = args::opt_u32(args, "max_side")?.unwrap_or(0).min(8192);
    let dither = args::opt_bool_default(args, "dither", true)?;
    let _transparent = args::opt_bool_default(args, "transparent", false)?;
    let path_arg = args::opt_str(args, "path")?.map(str::to_owned);
    let dir = backend
        .current_dir()
        .or_else(|| {
            let session = backend.session().ok()?;
            let _ = canvas::state_json(backend, &session);
            None
        })
        .ok_or_else(|| {
            ToolError::new(
                "No artwork folder is known; open the artwork from the gallery before exporting its timelapse",
            )
        })?;
    let ext = if format == "gif" { "gif" } else { "png" };
    let path = path_arg.clone().unwrap_or_else(|| temp_path("timelapse", ext));
    ensure_parent(&path)?;

    let lapse = TimeLapse::new(dir);
    let count = lapse.count();
    let mut frames: Vec<ThumbnailImage> = Vec::new();
    for i in 0..count {
        if let Some(frame) = lapse.frame(i) {
            frames.push(frame);
        }
    }
    if frames.is_empty() {
        return Err(ToolError::new("No timelapse frames are available to export"));
    }
    let first = frames.first().ok_or_else(|| ToolError::new("No timelapse frames"))?;
    let (fw, fh) = (first.width.max(1), first.height.max(1));
    let longest = fw.max(fh);
    let (tw, th) = if max_side > 0 && longest > max_side {
        let scale = max_side as f32 / longest as f32;
        (((fw as f32 * scale).round() as u32).max(1), ((fh as f32 * scale).round() as u32).max(1))
    } else {
        (fw, fh)
    };
    let mut encoded_frames: Vec<Vec<u8>> = Vec::with_capacity(frames.len());
    for frame in &frames {
        encoded_frames.push(fit_frame(frame, tw, th)?);
    }
    if format == "gif" {
        write_gif(&path, tw, th, &encoded_frames, fps, dither)?;
    } else {
        write_apng(&path, tw, th, &encoded_frames, fps)?;
    }
    let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    args::json(json!({
        "ok": true,
        "format": format,
        "path": path_arg,
        "written": path,
        "bytes": bytes,
        "frames": encoded_frames.len(),
        "recorded_frames": count,
        "width": tw,
        "height": th,
        "fps": fps,
    }))
}

pub(crate) fn call(backend: &CoreMcpBackend, name: &str, args: &Args) -> Option<ToolResult> {
    match name {
        "export.image" => Some(export_image(backend, args)),
        "export.animation" => Some(export_animation(backend, args)),
        "export.timelapse" => Some(export_timelapse(backend, args)),
        _ => None,
    }
}
