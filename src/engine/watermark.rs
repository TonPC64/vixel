use crate::engine::buffer::{ChannelLayout, PixelBuffer};
use crate::engine::decode::{decode_pixels, sniff_header};
use crate::engine::filter::apply_exif_orientation;
use crate::engine::ops::{FitMode, Gravity};
use crate::engine::resize::{contain_dimensions, execute_resize};
use crate::error::AppError;
#[cfg(not(target_arch = "wasm32"))]
use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64_STD};
use std::borrow::Cow;
#[cfg(not(target_arch = "wasm32"))]
use std::fs;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::OnceLock;

/// Maximum inline `data:...;base64,...` watermark payload accepted (8 MiB).
const MAX_DATA_URI_BYTES: usize = 8 * 1024 * 1024;

#[cfg(not(target_arch = "wasm32"))]
static SYSTEM_FONT: OnceLock<Option<FontArc>> = OnceLock::new();

#[cfg(not(target_arch = "wasm32"))]
fn load_optional_ttf() -> Option<FontArc> {
    SYSTEM_FONT
        .get_or_init(|| {
            let candidates = [
                std::env::var("VIXEL_FONT_PATH").ok(),
                Some("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".to_string()),
                Some("/System/Library/Fonts/Supplemental/Arial.ttf".to_string()),
                Some("/System/Library/Fonts/Helvetica.ttc".to_string()),
            ];
            for path in candidates.into_iter().flatten() {
                if let Ok(bytes) = fs::read(&path)
                    && let Ok(font) = FontArc::try_from_vec(bytes)
                {
                    return Some(font);
                }
            }
            None
        })
        .clone()
}

/// Renders anti-aliased text directly in-place onto `L8`, `La8`, `Rgb8`, or `Rgba8` without promoting channel layout!
pub fn apply_text_watermark(
    buf: &mut PixelBuffer,
    text: &str,
    opacity: f32,
    gravity: Gravity,
    scale: f32,
    color: [u8; 3],
) {
    if text.trim().is_empty() || buf.width < 8 || buf.height < 8 {
        return;
    }
    let opacity = opacity.clamp(0.02, 1.0);
    let scale_ratio = scale.clamp(0.015, 0.35);
    let px_height = ((buf.height.min(buf.width) as f32) * scale_ratio).clamp(12.0, 240.0);
    let margin = ((px_height * 0.5).round() as u32)
        .min(buf.width / 8)
        .min(buf.height / 8);

    #[cfg(not(target_arch = "wasm32"))]
    if let Some(font) = load_optional_ttf() {
        render_ttf_watermark(buf, &font, text, px_height, margin, opacity, gravity, color);
        return;
    }
    render_builtin_bitmap_watermark(buf, text, px_height, margin, opacity, gravity, color);
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::too_many_arguments)]
fn render_ttf_watermark(
    buf: &mut PixelBuffer,
    font: &FontArc,
    text: &str,
    px_height: f32,
    margin: u32,
    opacity: f32,
    gravity: Gravity,
    color: [u8; 3],
) {
    let scaled = font.as_scaled(PxScale::from(px_height));
    let mut glyphs = Vec::with_capacity(text.len());
    let mut pen_x = 0.0f32;
    let mut prev_id = None;

    for ch in text.chars() {
        let id = scaled.glyph_id(ch);
        if let Some(prev) = prev_id {
            pen_x += scaled.kern(prev, id);
        }
        let glyph = id.with_scale_and_position(
            PxScale::from(px_height),
            ab_glyph::point(pen_x, scaled.ascent()),
        );
        pen_x += scaled.h_advance(id);
        prev_id = Some(id);
        glyphs.push(glyph);
    }

    let text_w = (pen_x.ceil() as u32).max(1);
    let text_h = ((scaled.ascent() - scaled.descent()).ceil() as u32).max(1);

    let avail_w = buf.width.saturating_sub(margin * 2).max(1);
    let avail_h = buf.height.saturating_sub(margin * 2).max(1);
    let (ox, oy) = gravity.align_offset(avail_w, avail_h, text_w.min(avail_w), text_h.min(avail_h));
    let base_x = (margin + ox) as i32;
    let base_y = (margin + oy) as i32;

    for glyph in glyphs {
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, cov| {
                let alpha = cov * opacity;
                if alpha <= 0.004 {
                    return;
                }
                let px = base_x + bounds.min.x as i32 + gx as i32;
                let py = base_y + bounds.min.y as i32 + gy as i32;
                if px >= 0 && py >= 0 && (px as u32) < buf.width && (py as u32) < buf.height {
                    blend_pixel(buf, px as u32, py as u32, color, alpha);
                }
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_builtin_bitmap_watermark(
    buf: &mut PixelBuffer,
    text: &str,
    px_height: f32,
    margin: u32,
    opacity: f32,
    gravity: Gravity,
    color: [u8; 3],
) {
    let cell_scale = ((px_height / 8.0).round() as u32).max(1);
    let glyph_advance = 6 * cell_scale;
    let chars: Vec<char> = text.chars().take(128).collect();
    let text_w = (chars.len() as u32) * glyph_advance;
    let text_h = 8 * cell_scale;

    let avail_w = buf.width.saturating_sub(margin * 2).max(1);
    let avail_h = buf.height.saturating_sub(margin * 2).max(1);
    let (ox, oy) = gravity.align_offset(avail_w, avail_h, text_w.min(avail_w), text_h.min(avail_h));
    let start_x = margin + ox;
    let start_y = margin + oy;

    for (i, &ch) in chars.iter().enumerate() {
        let bitmap = basic_ascii_5x7(ch);
        let gx_base = start_x + (i as u32) * glyph_advance;
        for row in 0..7u32 {
            let row_bits = bitmap[row as usize];
            for col in 0..5u32 {
                if (row_bits >> (4 - col)) & 1 == 1 {
                    for sy in 0..cell_scale {
                        for sx in 0..cell_scale {
                            let px = gx_base + col * cell_scale + sx;
                            let py = start_y + row * cell_scale + sy;
                            if px < buf.width && py < buf.height {
                                blend_pixel(buf, px, py, color, opacity);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Decodes a watermark image asset and normalizes its EXIF orientation.
pub fn decode_overlay_bytes(
    bytes: &[u8],
    max_dimension: u32,
    max_pixels: u64,
    max_alloc_bytes: u64,
) -> Result<PixelBuffer, AppError> {
    let meta = sniff_header(bytes, max_dimension, max_pixels)?;
    let buf = decode_pixels(bytes, &meta, None, max_alloc_bytes)?;
    Ok(apply_exif_orientation(buf, meta.orientation))
}

/// Decodes an inline `data:image/...;base64,...` watermark URI.
pub fn decode_data_uri_overlay(
    uri: &str,
    max_dimension: u32,
    max_pixels: u64,
    max_alloc_bytes: u64,
) -> Result<PixelBuffer, AppError> {
    let rest = uri
        .strip_prefix("data:")
        .ok_or_else(|| AppError::BadRequest("expected data: URI for inline watermark".into()))?;
    let (header, b64_payload) = rest
        .split_once(',')
        .ok_or_else(|| AppError::BadRequest("malformed data: watermark URI".into()))?;
    if !header.to_ascii_lowercase().contains(";base64") {
        return Err(AppError::BadRequest(
            "data: watermark URI must be ;base64 encoded".into(),
        ));
    }
    if b64_payload.len() > MAX_DATA_URI_BYTES * 4 / 3 + 16 {
        return Err(AppError::BadRequest(
            "inline watermark data URI exceeds 8 MiB limit".into(),
        ));
    }
    let decoded = BASE64_STD
        .decode(b64_payload.trim())
        .map_err(|e| AppError::BadRequest(format!("invalid base64 watermark payload: {e}")))?;
    if decoded.len() > MAX_DATA_URI_BYTES {
        return Err(AppError::BadRequest(
            "decoded inline watermark exceeds 8 MiB limit".into(),
        ));
    }
    decode_overlay_bytes(&decoded, max_dimension, max_pixels, max_alloc_bytes)
}

/// Composites a decoded watermark overlay onto `L8`, `La8`, `Rgb8`, or `Rgba8` using Porter-Duff `over`
/// alpha blending, proportional canvas scaling, `Gravity` anchoring, and pixel/percentage offsets.
#[allow(clippy::too_many_arguments)]
pub fn apply_image_watermark(
    buf: &mut PixelBuffer,
    overlay: &PixelBuffer,
    opacity: f32,
    gravity: Gravity,
    scale: f32,
    x_offset: i32,
    y_offset: i32,
    x_offset_pct: f32,
    y_offset_pct: f32,
) -> Result<(), AppError> {
    if buf.width < 4
        || buf.height < 4
        || overlay.width == 0
        || overlay.height == 0
        || !opacity.is_finite()
        || !scale.is_finite()
        || !x_offset_pct.is_finite()
        || !y_offset_pct.is_finite()
    {
        return Ok(());
    }
    let opacity = opacity.clamp(0.01, 1.0);
    let scale_ratio = scale.clamp(0.01, 1.0);

    let max_wm_w = ((buf.width as f32) * scale_ratio).round().max(1.0) as u32;
    let max_wm_h = buf.height;
    let (wm_w, wm_h) = contain_dimensions(overlay.width, overlay.height, max_wm_w, max_wm_h, true);

    let scaled: Cow<'_, PixelBuffer> = if wm_w == overlay.width && wm_h == overlay.height {
        Cow::Borrowed(overlay)
    } else {
        Cow::Owned(execute_resize(
            overlay.clone(),
            Some(wm_w),
            Some(wm_h),
            None,
            FitMode::Exact,
            Gravity::Center,
            true,
        )?)
    };

    let (ax, ay) = gravity.align_offset(buf.width, buf.height, scaled.width, scaled.height);
    let dx = x_offset
        .saturating_add(((buf.width as f32) * x_offset_pct.clamp(-1.0, 1.0)).round() as i32);
    let dy = y_offset
        .saturating_add(((buf.height as f32) * y_offset_pct.clamp(-1.0, 1.0)).round() as i32);

    // Positive offsets inset inward from East/South edges and move rightward/downward from West/North/Center
    let base_x = match gravity {
        Gravity::East | Gravity::NorthEast | Gravity::SouthEast => (ax as i32).saturating_sub(dx),
        _ => (ax as i32).saturating_add(dx),
    };
    let base_y = match gravity {
        Gravity::South | Gravity::SouthWest | Gravity::SouthEast => (ay as i32).saturating_sub(dy),
        _ => (ay as i32).saturating_add(dy),
    };

    let ov_bpp = scaled.layout.bytes_per_pixel();
    let ov_w = scaled.width as usize;

    for oy in 0..scaled.height {
        let py = base_y + oy as i32;
        if py < 0 || (py as u32) >= buf.height {
            continue;
        }
        let row_off = (oy as usize) * ov_w * ov_bpp;
        for ox in 0..scaled.width {
            let px = base_x + ox as i32;
            if px < 0 || (px as u32) >= buf.width {
                continue;
            }
            let s_idx = row_off + (ox as usize) * ov_bpp;
            let (sr, sg, sb, sa) = match scaled.layout {
                ChannelLayout::L8 => {
                    let l = scaled.data[s_idx];
                    (l, l, l, 255)
                }
                ChannelLayout::La8 => {
                    let l = scaled.data[s_idx];
                    (l, l, l, scaled.data[s_idx + 1])
                }
                ChannelLayout::Rgb8 => (
                    scaled.data[s_idx],
                    scaled.data[s_idx + 1],
                    scaled.data[s_idx + 2],
                    255,
                ),
                ChannelLayout::Rgba8 => (
                    scaled.data[s_idx],
                    scaled.data[s_idx + 1],
                    scaled.data[s_idx + 2],
                    scaled.data[s_idx + 3],
                ),
            };
            if sa == 0 {
                continue;
            }
            let src_a = (f32::from(sa) / 255.0) * opacity;
            if src_a <= 1.0 / 512.0 {
                continue;
            }
            composite_over_pixel(buf, px as u32, py as u32, [sr, sg, sb], src_a);
        }
    }

    Ok(())
}

/// Straight-alpha Porter-Duff `source over destination` pixel blend across all 4 `ChannelLayout`s.
#[inline]
fn composite_over_pixel(buf: &mut PixelBuffer, x: u32, y: u32, src_rgb: [u8; 3], src_a: f32) {
    let bpp = buf.layout.bytes_per_pixel();
    let idx = ((y as usize) * (buf.width as usize) + (x as usize)) * bpp;
    let inv = 1.0 - src_a;

    match buf.layout {
        ChannelLayout::L8 => {
            let fg_l =
                0.299 * src_rgb[0] as f32 + 0.587 * src_rgb[1] as f32 + 0.114 * src_rgb[2] as f32;
            buf.data[idx] = (buf.data[idx] as f32 * inv + fg_l * src_a)
                .round()
                .clamp(0.0, 255.0) as u8;
        }
        ChannelLayout::La8 => {
            let fg_l =
                0.299 * src_rgb[0] as f32 + 0.587 * src_rgb[1] as f32 + 0.114 * src_rgb[2] as f32;
            let dst_a = f32::from(buf.data[idx + 1]) / 255.0;
            let out_a = src_a + dst_a * inv;
            if out_a > 1e-6 {
                let out_l = (fg_l * src_a + f32::from(buf.data[idx]) * dst_a * inv) / out_a;
                buf.data[idx] = out_l.round().clamp(0.0, 255.0) as u8;
            }
            buf.data[idx + 1] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
        ChannelLayout::Rgb8 => {
            buf.data[idx] = (buf.data[idx] as f32 * inv + src_rgb[0] as f32 * src_a)
                .round()
                .clamp(0.0, 255.0) as u8;
            buf.data[idx + 1] = (buf.data[idx + 1] as f32 * inv + src_rgb[1] as f32 * src_a)
                .round()
                .clamp(0.0, 255.0) as u8;
            buf.data[idx + 2] = (buf.data[idx + 2] as f32 * inv + src_rgb[2] as f32 * src_a)
                .round()
                .clamp(0.0, 255.0) as u8;
        }
        ChannelLayout::Rgba8 => {
            let dst_a = f32::from(buf.data[idx + 3]) / 255.0;
            let out_a = src_a + dst_a * inv;
            if out_a > 1e-6 {
                for c in 0..3 {
                    let out_c = (f32::from(src_rgb[c]) * src_a
                        + f32::from(buf.data[idx + c]) * dst_a * inv)
                        / out_a;
                    buf.data[idx + c] = out_c.round().clamp(0.0, 255.0) as u8;
                }
            }
            buf.data[idx + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}

#[inline]
fn blend_pixel(buf: &mut PixelBuffer, x: u32, y: u32, color: [u8; 3], alpha: f32) {
    let bpp = buf.layout.bytes_per_pixel();
    let idx = ((y as usize) * (buf.width as usize) + (x as usize)) * bpp;
    let inv = 1.0 - alpha;

    match buf.layout {
        ChannelLayout::L8 | ChannelLayout::La8 => {
            let fg_l = 0.299 * color[0] as f32 + 0.587 * color[1] as f32 + 0.114 * color[2] as f32;
            buf.data[idx] = (buf.data[idx] as f32 * inv + fg_l * alpha)
                .round()
                .clamp(0.0, 255.0) as u8;
        }
        ChannelLayout::Rgb8 | ChannelLayout::Rgba8 => {
            buf.data[idx] = (buf.data[idx] as f32 * inv + color[0] as f32 * alpha)
                .round()
                .clamp(0.0, 255.0) as u8;
            buf.data[idx + 1] = (buf.data[idx + 1] as f32 * inv + color[1] as f32 * alpha)
                .round()
                .clamp(0.0, 255.0) as u8;
            buf.data[idx + 2] = (buf.data[idx + 2] as f32 * inv + color[2] as f32 * alpha)
                .round()
                .clamp(0.0, 255.0) as u8;
        }
    }
}

/// Compact zero-dependency 5x7 fallback font for Distroless containers without system fonts.
fn basic_ascii_5x7(c: char) -> [u8; 7] {
    match c.to_ascii_uppercase() {
        'A' => [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'B' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
        ],
        'C' | '©' => [
            0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110,
        ],
        'D' => [
            0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100,
        ],
        'E' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
        'F' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'G' => [
            0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01111,
        ],
        'H' => [
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'I' => [
            0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        'J' => [
            0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100,
        ],
        'K' => [
            0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
        ],
        'L' => [
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
        'M' => [
            0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001,
        ],
        'N' => [
            0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001,
        ],
        'O' | '0' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'P' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'Q' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101,
        ],
        'R' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
        ],
        'S' | '5' => [
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        'T' => [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'U' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'V' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100,
        ],
        'W' => [
            0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b10101, 0b01010,
        ],
        'X' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001,
        ],
        'Y' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'Z' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111,
        ],
        '3' => [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '6' => [
            0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110,
        ],
        '-' => [
            0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000,
        ],
        '.' => [
            0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100,
        ],
        ':' => [
            0b00000, 0b01100, 0b01100, 0b00000, 0b01100, 0b01100, 0b00000,
        ],
        '/' => [
            0b00001, 0b00010, 0b00100, 0b00100, 0b01000, 0b10000, 0b00000,
        ],
        '@' => [
            0b01110, 0b10001, 0b10111, 0b10101, 0b10111, 0b10000, 0b01110,
        ],
        '_' => [
            0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b11111,
        ],
        '!' => [
            0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100,
        ],
        '+' => [
            0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000,
        ],
        '(' => [
            0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010,
        ],
        ')' => [
            0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000,
        ],
        '#' => [
            0b01010, 0b11111, 0b01010, 0b01010, 0b11111, 0b01010, 0b00000,
        ],
        '&' => [
            0b01100, 0b10010, 0b10100, 0b01000, 0b10101, 0b10010, 0b01101,
        ],
        ' ' => [0; 7],
        _ => [
            0b01110, 0b10001, 0b00010, 0b00100, 0b00100, 0b00000, 0b00100,
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_watermark_blends_in_place_without_changing_channel_layout() {
        let mut buf = PixelBuffer::new(120, 80, ChannelLayout::Rgb8, vec![20u8; 120 * 80 * 3]);
        apply_text_watermark(
            &mut buf,
            "VIXEL",
            0.85,
            Gravity::Center,
            0.2,
            [255, 255, 255],
        );
        assert_eq!(buf.layout, ChannelLayout::Rgb8);
        assert!(
            buf.data.iter().any(|&v| v > 20),
            "watermark should modify target pixels"
        );
    }

    #[test]
    fn test_image_watermark_alpha_blending_and_offsets_across_layouts() {
        // 100x80 dark opaque RGB base + 20x20 half-transparent red RGBA logo
        let mut base = PixelBuffer::new(100, 80, ChannelLayout::Rgb8, vec![20u8; 100 * 80 * 3]);
        let mut logo_data = Vec::with_capacity(20 * 20 * 4);
        for _ in 0..(20 * 20) {
            logo_data.extend_from_slice(&[220, 40, 20, 128]);
        }
        let logo = PixelBuffer::new(20, 20, ChannelLayout::Rgba8, logo_data);

        apply_image_watermark(
            &mut base,
            &logo,
            1.0,
            Gravity::SouthEast,
            0.2, // 20% of 100px width -> 20x20
            10,  // 10px inset from right -> x in 70..90
            8,   // 8px inset from bottom -> y in 52..72
            0.0,
            0.0,
        )
        .unwrap();

        assert_eq!(base.layout, ChannelLayout::Rgb8);
        // Bottom-right corner (99, 79) should remain untouched (20, 20, 20) due to (10, 8) inset
        let corner_idx = (79 * 100 + 99) * 3;
        assert_eq!(&base.data[corner_idx..corner_idx + 3], &[20, 20, 20]);

        // Inside inset logo region (80, 60): blended ~50% between 20 and 220 -> ~120
        let hit_idx = (60 * 100 + 80) * 3;
        assert!(
            (115..=126).contains(&base.data[hit_idx]),
            "expected ~120 red channel, got {}",
            base.data[hit_idx]
        );

        // Porter-Duff over transparent RGBA canvas preserves straight-alpha color without dark halo
        let mut trans_canvas =
            PixelBuffer::new(40, 40, ChannelLayout::Rgba8, vec![0u8; 40 * 40 * 4]);
        apply_image_watermark(
            &mut trans_canvas,
            &logo,
            1.0,
            Gravity::Center,
            0.5,
            0,
            0,
            0.0,
            0.0,
        )
        .unwrap();
        let center_idx = (20 * 40 + 20) * 4;
        assert_eq!(
            &trans_canvas.data[center_idx..center_idx + 4],
            &[220, 40, 20, 128]
        );
    }

    #[test]
    fn test_text_and_image_watermark_across_all_layouts_and_gravities() {
        for layout in [
            ChannelLayout::L8,
            ChannelLayout::La8,
            ChannelLayout::Rgb8,
            ChannelLayout::Rgba8,
        ] {
            let bpp = usize::from(layout.channels());
            let mut canvas = PixelBuffer::new(120, 80, layout, vec![30u8; 120 * 80 * bpp]);
            apply_text_watermark(
                &mut canvas,
                "VIXEL 0123456789-.:/!?",
                0.7,
                Gravity::NorthWest,
                0.15,
                [240, 200, 120],
            );
            assert_eq!(canvas.layout, layout);
            assert!(canvas.data.iter().any(|&v| v != 30));

            let overlay = PixelBuffer::new(16, 16, layout, vec![200u8; 16 * 16 * bpp]);
            apply_image_watermark(
                &mut canvas,
                &overlay,
                0.8,
                Gravity::SouthWest,
                0.2,
                0,
                0,
                0.05,
                0.05,
            )
            .unwrap();
            assert_eq!(canvas.layout, layout);
        }
    }

    #[test]
    fn test_watermark_all_gravities_and_edge_clipping() {
        let mut canvas = PixelBuffer::new(90, 70, ChannelLayout::Rgba8, vec![25u8; 90 * 70 * 4]);
        let overlay = PixelBuffer::new(24, 24, ChannelLayout::Rgba8, vec![200u8; 24 * 24 * 4]);
        for gravity in [
            Gravity::Center,
            Gravity::North,
            Gravity::NorthEast,
            Gravity::East,
            Gravity::SouthEast,
            Gravity::South,
            Gravity::SouthWest,
            Gravity::West,
            Gravity::NorthWest,
            Gravity::focal_point(0.25, 0.75),
        ] {
            apply_text_watermark(&mut canvas, "HI", 0.5, gravity, 0.1, [255, 255, 255]);
            apply_image_watermark(&mut canvas, &overlay, 0.5, gravity, 0.25, -8, -8, 0.0, 0.0)
                .unwrap();
        }
        assert!(canvas.data.iter().any(|&v| v != 25));

        // Full 5x7 font alphabet + symbols + empty text early return
        apply_text_watermark(&mut canvas, "", 0.5, Gravity::Center, 0.1, [255, 255, 255]);
        apply_text_watermark(
            &mut canvas,
            "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-.:/@_!+()#& ?",
            0.8,
            Gravity::Center,
            0.9,
            [255, 255, 255],
        );

        // Call builtin bitmap watermark directly (bypassing system TTF on Linux/macOS)
        let mut bmp_canvas =
            PixelBuffer::new(320, 40, ChannelLayout::Rgba8, vec![10u8; 320 * 40 * 4]);
        render_builtin_bitmap_watermark(
            &mut bmp_canvas,
            "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-.:/@_!+()#& ?",
            16.0,
            2,
            0.8,
            Gravity::Center,
            [240, 220, 180],
        );
        assert!(bmp_canvas.data.iter().any(|&v| v != 10));

        // decode_data_uri_overlay valid + error branches + L8/La8/Rgb8 overlays
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, 4, 4);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&[220u8; 4 * 4 * 4]).unwrap();
        }
        let data_uri = format!("data:image/png;base64,{}", BASE64_STD.encode(&png_bytes));
        let decoded_ov = decode_data_uri_overlay(&data_uri, 1024, 100_000, 1024 * 1024).unwrap();
        assert_eq!((decoded_ov.width, decoded_ov.height), (4, 4));
        assert!(decode_data_uri_overlay("https://example.com", 1024, 100, 1024).is_err());
        assert!(decode_data_uri_overlay("data:image/png", 1024, 100, 1024).is_err());
        assert!(decode_data_uri_overlay("data:image/png,abc", 1024, 100, 1024).is_err());
        assert!(decode_data_uri_overlay("data:image/png;base64,!!!", 1024, 100, 1024).is_err());

        for ov_layout in [ChannelLayout::L8, ChannelLayout::La8, ChannelLayout::Rgb8] {
            let ov = PixelBuffer::new(
                8,
                8,
                ov_layout,
                vec![128u8; 8 * 8 * ov_layout.bytes_per_pixel()],
            );
            apply_image_watermark(
                &mut canvas,
                &ov,
                0.5,
                Gravity::NorthWest,
                0.2,
                4,
                4,
                0.0,
                0.0,
            )
            .unwrap();
        }
    }
}
