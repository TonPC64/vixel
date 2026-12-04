use crate::engine::buffer::{ChannelLayout, PixelBuffer};

/// Computes the optimal `(left, top, crop_w, crop_h)` cover rectangle in `src` for aspect `dst_w : dst_h`
/// using a tiny downsampled analysis grid (<= 128px) + Sobel edge + saturation + skin-tone + integral image ($O(1)$ per window).
pub fn find_smart_crop(src: &PixelBuffer, dst_w: u32, dst_h: u32) -> (f64, f64, f64, f64) {
    let sw = src.width as f64;
    let sh = src.height as f64;
    if sw <= 1.0 || sh <= 1.0 || dst_w == 0 || dst_h == 0 {
        return (0.0, 0.0, sw.max(1.0), sh.max(1.0));
    }

    let src_aspect = sw / sh;
    let dst_aspect = dst_w as f64 / dst_h as f64;

    let (crop_w, crop_h) = if (src_aspect - dst_aspect).abs() < 1e-4 {
        return (0.0, 0.0, sw, sh);
    } else if src_aspect > dst_aspect {
        // Source is wider: crop horizontally
        (sh * dst_aspect, sh)
    } else {
        // Source is taller: crop vertically
        (sw, sw / dst_aspect)
    };

    // Build small analysis grid (max 96px on longest side -> <= 36 KB scratch)
    let max_dim = src.width.max(src.height);
    let scale = if max_dim > 96 {
        96.0 / max_dim as f64
    } else {
        1.0
    };
    let gw = ((sw * scale).round() as usize).max(4);
    let gh = ((sh * scale).round() as usize).max(4);

    // Sample RGB/Luma into tiny grid via nearest-neighbor stride
    let mut luma = vec![0.0f32; gw * gh];
    let mut chroma_bonus = vec![0.0f32; gw * gh];
    let bpp = src.layout.bytes_per_pixel();

    for gy in 0..gh {
        let sy = ((gy as f64 / gh as f64) * sh) as usize;
        let sy = sy.min(src.height as usize - 1);
        for gx in 0..gw {
            let sx = ((gx as f64 / gw as f64) * sw) as usize;
            let sx = sx.min(src.width as usize - 1);
            let idx = (sy * src.width as usize + sx) * bpp;

            let (r, g, b) = match src.layout {
                ChannelLayout::L8 | ChannelLayout::La8 => {
                    let v = src.data[idx] as f32;
                    (v, v, v)
                }
                ChannelLayout::Rgb8 | ChannelLayout::Rgba8 => (
                    src.data[idx] as f32,
                    src.data[idx + 1] as f32,
                    src.data[idx + 2] as f32,
                ),
            };

            let y = 0.299 * r + 0.587 * g + 0.114 * b;
            luma[gy * gw + gx] = y;

            // Saturation + warm skin-tone energy bonus
            let max_c = r.max(g).max(b);
            let min_c = r.min(g).min(b);
            let sat = if max_c > 1.0 {
                (max_c - min_c) / max_c
            } else {
                0.0
            };
            let skin = if r > 95.0 && g > 40.0 && b > 20.0 && r > g && g > b && (r - g) > 15.0 {
                0.35
            } else {
                0.0
            };
            chroma_bonus[gy * gw + gx] = sat * 0.25 + skin;
        }
    }

    // Build 2D summed-area table (integral image) of Sobel edge + chroma energy
    let stride = gw + 1;
    let mut sat_table = vec![0.0f64; (gw + 1) * (gh + 1)];

    for y in 0..gh {
        let mut row_sum = 0.0f64;
        for x in 0..gw {
            let edge = if x > 0 && x + 1 < gw && y > 0 && y + 1 < gh {
                let gx_val = -luma[(y - 1) * gw + (x - 1)] + luma[(y - 1) * gw + (x + 1)]
                    - 2.0 * luma[y * gw + (x - 1)]
                    + 2.0 * luma[y * gw + (x + 1)]
                    - luma[(y + 1) * gw + (x - 1)]
                    + luma[(y + 1) * gw + (x + 1)];
                let gy_val = -luma[(y - 1) * gw + (x - 1)]
                    - 2.0 * luma[(y - 1) * gw + x]
                    - luma[(y - 1) * gw + (x + 1)]
                    + luma[(y + 1) * gw + (x - 1)]
                    + 2.0 * luma[(y + 1) * gw + x]
                    + luma[(y + 1) * gw + (x + 1)];
                (gx_val.hypot(gy_val) / 1020.0).min(1.0)
            } else {
                0.0
            };

            let entropy = local_shannon_entropy(&luma, gw, gh, x, y);
            let energy = (edge * 0.55 + entropy * 0.25 + chroma_bonus[y * gw + x]) as f64;
            row_sum += energy;
            sat_table[(y + 1) * stride + (x + 1)] = sat_table[y * stride + (x + 1)] + row_sum;
        }
    }

    let win_w = ((crop_w * scale).round() as usize).clamp(1, gw);
    let win_h = ((crop_h * scale).round() as usize).clamp(1, gh);
    let max_x = gw - win_w;
    let max_y = gh - win_h;

    let mut best_score = f64::NEG_INFINITY;
    let mut best_gx = max_x / 2;
    let mut best_gy = max_y / 2;

    for y in 0..=max_y {
        for x in 0..=max_x {
            let x2 = x + win_w;
            let y2 = y + win_h;
            let sum = sat_table[y2 * stride + x2]
                - sat_table[y * stride + x2]
                - sat_table[y2 * stride + x]
                + sat_table[y * stride + x];

            // Gentle center/upper-third bias to break ties naturally
            let cx = (x as f64 + win_w as f64 * 0.5) / gw as f64 - 0.5;
            let cy = (y as f64 + win_h as f64 * 0.5) / gh as f64 - 0.42;
            let dist_bias = 1.0 - 0.15 * (cx * cx + cy * cy);

            let score = sum * dist_bias;
            if score > best_score {
                best_score = score;
                best_gx = x;
                best_gy = y;
            }
        }
    }

    let left = if max_x > 0 {
        (best_gx as f64 / max_x as f64) * (sw - crop_w)
    } else {
        0.0
    };
    let top = if max_y > 0 {
        (best_gy as f64 / max_y as f64) * (sh - crop_h)
    } else {
        0.0
    };

    (left.max(0.0), top.max(0.0), crop_w, crop_h)
}

/// Computes normalized local 8-bin Shannon entropy (`0.0..=1.0`) over a 3x3 neighborhood
/// so textured regions without sharp Sobel edges (foliage, fabric, hair) still score well.
#[inline]
fn local_shannon_entropy(luma: &[f32], gw: usize, gh: usize, cx: usize, cy: usize) -> f32 {
    if cx == 0 || cy == 0 || cx + 1 >= gw || cy + 1 >= gh {
        return 0.0;
    }
    let mut bins = [0u8; 8];
    for dy in [cy - 1, cy, cy + 1] {
        let row = dy * gw;
        for dx in [cx - 1, cx, cx + 1] {
            let bin = ((luma[row + dx] * (8.0 / 256.0)) as usize).min(7);
            bins[bin] += 1;
        }
    }
    // 3x3 window has 9 samples: H = -sum((c/9) * log2(c/9)) / log2(8)
    let mut h = 0.0f32;
    for &c in &bins {
        if c > 0 {
            let p = f32::from(c) / 9.0;
            h -= p * p.log2();
        }
    }
    (h / 3.0).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_smartcrop_focuses_on_high_energy_region() {
        // 200x100 wide image: flat dark gray everywhere EXCEPT a bright high-contrast warm patch near x=160..195
        let w = 200u32;
        let h = 100u32;
        let mut data = vec![30u8; (w * h * 3) as usize];
        for y in 20..80u32 {
            for x in 155..195u32 {
                let idx = ((y * w + x) * 3) as usize;
                if (x + y) % 2 == 0 {
                    data[idx] = 240;
                    data[idx + 1] = 150;
                    data[idx + 2] = 90;
                } else {
                    data[idx] = 20;
                    data[idx + 1] = 20;
                    data[idx + 2] = 20;
                }
            }
        }
        let buf = PixelBuffer::new(w, h, ChannelLayout::Rgb8, data);
        let (left, top, cw, ch) = find_smart_crop(&buf, 80, 80);
        assert_eq!((cw.round() as u32, ch.round() as u32), (100, 100));
        assert_eq!(top, 0.0);
        // Should shift strongly right (past center x=50) toward the active subject at x=155..195
        assert!(left > 75.0, "expected smartcrop left > 75.0, got {left}");
    }

    #[test]
    fn test_smartcrop_entropy_distinguishes_textured_subject_from_flat_bg() {
        // 200x100 grayscale image: flat gray everywhere except a low-contrast multi-tone textured patch on the left (x=5..45)
        let w = 200u32;
        let h = 100u32;
        let mut data = vec![120u8; (w * h) as usize];
        for y in 15..85u32 {
            for x in 5..45u32 {
                // Multi-level texture across 8 luma bins (modest local contrast, rich Shannon entropy)
                data[(y * w + x) as usize] = (((x * 17 + y * 31) % 8) * 32 + 12) as u8;
            }
        }
        let buf = PixelBuffer::new(w, h, ChannelLayout::L8, data);
        let (left, top, cw, ch) = find_smart_crop(&buf, 80, 80);
        assert_eq!((cw.round() as u32, ch.round() as u32), (100, 100));
        assert_eq!(top, 0.0);
        assert!(
            left < 25.0,
            "expected smartcrop to shift left toward textured region, got {left}"
        );
    }
}
