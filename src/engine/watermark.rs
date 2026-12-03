use crate::engine::buffer::{ChannelLayout, PixelBuffer};
use crate::engine::ops::Gravity;
#[cfg(not(target_arch = "wasm32"))]
use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
#[cfg(not(target_arch = "wasm32"))]
use std::fs;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::OnceLock;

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
}
