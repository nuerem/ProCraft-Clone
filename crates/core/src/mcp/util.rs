// i18n: literal file — MCP tool errors are English protocol responses, not UI text.
//! Image and file helpers shared by the MCP tool handlers.

use std::path::Path;

use procraft_mcp::{ToolError, base64_decode, base64_encode};

use crate::layers::ThumbnailImage;

/// Encode straight-alpha RGBA8 pixels as PNG.
pub(crate) fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, ToolError> {
    let expected = (width as usize).saturating_mul(height as usize).saturating_mul(4);
    if width == 0 || height == 0 || rgba.len() != expected {
        return Err(ToolError::new(format!("image pixels do not match {width}x{height} RGBA")));
    }
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| ToolError::new(format!("PNG encoding failed: {e}")))?;
        writer.write_image_data(rgba).map_err(|e| ToolError::new(format!("PNG encoding failed: {e}")))?;
    }
    Ok(out)
}

/// Encode a premultiplied RGBA image as a straight-alpha PNG.
pub(crate) fn encode_thumbnail_png(image: &ThumbnailImage) -> Result<Vec<u8>, ToolError> {
    let straight = crate::clipboard::copy_straight(image);
    encode_png(straight.width, straight.height, &straight.rgba)
}

/// Encode an image as PNG, scaling it down (never up) so its longest side is at most `max_side`.
pub(crate) fn encode_thumbnail_png_limited(image: &ThumbnailImage, max_side: u32) -> Result<Vec<u8>, ToolError> {
    let straight = crate::clipboard::copy_straight(image);
    let (w, h) = (straight.width.max(1), straight.height.max(1));
    let longest = w.max(h);
    let limit = max_side.max(1);
    if longest <= limit {
        return encode_png(w, h, &straight.rgba);
    }
    let Some(rgba_image) = image::RgbaImage::from_raw(w, h, straight.rgba) else {
        return Err(ToolError::new("image buffer does not match its dimensions"));
    };
    let scale = limit as f32 / longest as f32;
    let nw = ((w as f32 * scale).round() as u32).max(1);
    let nh = ((h as f32 * scale).round() as u32).max(1);
    let small = image::imageops::thumbnail(&rgba_image, nw, nh);
    encode_png(small.width(), small.height(), small.as_raw())
}

/// Decode PNG/JPEG/WebP/GIF/BMP bytes into straight RGBA8.
pub(crate) fn decode_image(bytes: &[u8]) -> Result<ThumbnailImage, ToolError> {
    let decoded = image::load_from_memory(bytes).map_err(|e| ToolError::new(format!("could not decode image: {e}")))?;
    let rgba = decoded.to_rgba8();
    let (width, height) = rgba.dimensions();
    Ok(ThumbnailImage { width, height, rgba: rgba.into_raw() })
}

/// Decode base64 image data (optional data URL prefix) into straight RGBA8.
pub(crate) fn decode_base64_image(text: &str) -> Result<ThumbnailImage, ToolError> {
    let payload = text.split_once(',').filter(|(head, _)| head.contains("base64")).map_or(text, |(_, rest)| rest);
    let bytes = base64_decode(payload).map_err(|e| ToolError::new(format!("invalid image_base64: {e}")))?;
    decode_image(&bytes)
}

/// Read image file bytes from disk.
pub(crate) fn read_file_bytes(path: &str) -> Result<Vec<u8>, ToolError> {
    std::fs::read(path).map_err(|e| ToolError::new(format!("could not read `{path}`: {e}")))
}

/// Write bytes to disk, creating parent folders.
pub(crate) fn write_file_bytes(path: &str, bytes: &[u8]) -> Result<(), ToolError> {
    let target = Path::new(path);
    if let Some(parent) = target.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| ToolError::new(format!("could not create folder: {e}")))?;
    }
    std::fs::write(target, bytes).map_err(|e| ToolError::new(format!("could not write `{path}`: {e}")))
}

pub(crate) fn png_base64(bytes: &[u8]) -> String {
    base64_encode(bytes)
}

/// #RRGGBB for `0xRRGGBB`.
pub(crate) fn hex_color(rgb: u32) -> String {
    format!("#{:06X}", rgb & 0x00FF_FFFF)
}

/// Parse `#RRGGBB` (or `RRGGBB`, optional `#` with 3/6/8 digits) into `0xRRGGBB`.
pub(crate) fn parse_hex_color(text: &str) -> Option<u32> {
    let hex = text.trim().trim_start_matches('#');
    match hex.len() {
        3 => {
            let mut value = 0u32;
            for ch in hex.chars() {
                let digit = ch.to_digit(16)?;
                value = (value << 4) | digit;
            }
            let r = (value >> 8) & 0xF;
            let g = (value >> 4) & 0xF;
            let b = value & 0xF;
            Some(((r * 0x0011) << 16) | ((g * 0x0011) << 8) | (b * 0x0011))
        }
        6 | 8 => u32::from_str_radix(&hex[..6], 16).ok(),
        _ => None,
    }
}

/// A `0xRRGGBB` colour from sRGB 0..1 components.
pub(crate) fn rgb_u32(color: [f32; 3]) -> u32 {
    let channel = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    (channel(color[0]) << 16) | (channel(color[1]) << 8) | channel(color[2])
}

/// sRGB 0..1 components from `0xRRGGBB`.
pub(crate) fn u32_rgb(rgb: u32) -> [f32; 3] {
    [((rgb >> 16) & 0xFF) as f32 / 255.0, ((rgb >> 8) & 0xFF) as f32 / 255.0, (rgb & 0xFF) as f32 / 255.0]
}
