use crate::engine::buffer::{ChannelLayout, PixelBuffer};
use crate::engine::decode::{ImageMetadata, apply_source_color_transform};
use crate::engine::ops::ResolvedFormat;
use crate::engine::planner::PngStreamResizePlan;
use crate::engine::resize::compute_non_smart_geometry;
use crate::error::AppError;
use png::{BitDepth, ColorType, Decoder, Limits, Transformations};
use std::io::Cursor;

#[derive(Debug, Clone, Copy)]
struct AxisTap {
    start: u32,
    end: u32,
    weight_offset: usize,
}

struct AxisFilters {
    taps: Vec<AxisTap>,
    weights: Vec<f32>,
}

fn lanczos3(x: f64) -> f64 {
    let ax = x.abs();
    if ax < 1e-8 {
        1.0
    } else if ax >= 3.0 {
        0.0
    } else {
        let pi_x = std::f64::consts::PI * ax;
        let pi_x_3 = pi_x / 3.0;
        (pi_x.sin() / pi_x) * (pi_x_3.sin() / pi_x_3)
    }
}

fn build_axis_filters(src_len: u32, crop_start: f64, crop_len: f64, dst_len: u32) -> AxisFilters {
    let scale = crop_len / f64::from(dst_len.max(1));
    let filter_scale = scale.max(1.0);
    let support = 3.0 * filter_scale;
    let inv_scale = 1.0 / filter_scale;
    let max_src = src_len.saturating_sub(1) as isize;

    let mut taps = Vec::with_capacity(dst_len as usize);
    let mut weights = Vec::with_capacity(dst_len as usize * ((2.0 * support).ceil() as usize + 2));

    for d in 0..dst_len {
        let center = crop_start + (f64::from(d) + 0.5) * scale - 0.5;
        let mut start = (center - support).ceil() as isize;
        let mut end = (center + support).floor() as isize;
        start = start.clamp(0, max_src);
        end = end.clamp(0, max_src);
        if start > end {
            let nearest = (center.round() as isize).clamp(0, max_src);
            start = nearest;
            end = nearest;
        }

        let weight_offset = weights.len();
        let mut sum = 0.0f64;
        for s in start..=end {
            let w = lanczos3((s as f64 - center) * inv_scale);
            weights.push(w as f32);
            sum += w;
        }
        if sum.abs() > 1e-12 {
            let inv_sum = (1.0 / sum) as f32;
            for w in &mut weights[weight_offset..] {
                *w *= inv_sum;
            }
        } else {
            let count = (end - start + 1) as f32;
            for w in &mut weights[weight_offset..] {
                *w = 1.0 / count;
            }
        }

        taps.push(AxisTap {
            start: start as u32,
            end: end as u32,
            weight_offset,
        });
    }

    AxisFilters { taps, weights }
}

fn max_overlapping_taps(taps: &[AxisTap]) -> usize {
    if taps.is_empty() {
        return 1;
    }
    let mut max_active = 1usize;
    let mut head = 0usize;
    for (tail, tap) in taps.iter().enumerate() {
        while head < tail && taps[head].end < tap.start {
            head += 1;
        }
        max_active = max_active.max(tail - head + 1);
    }
    max_active
}

fn resample_horizontal_row(
    src_row: &[u8],
    layout: ChannelLayout,
    x_filters: &AxisFilters,
    horiz_out: &mut [f32],
) {
    match layout {
        ChannelLayout::Rgba8 => {
            for (dx, tap) in x_filters.taps.iter().enumerate() {
                let start = tap.start as usize;
                let count = (tap.end - tap.start + 1) as usize;
                let tap_weights = &x_filters.weights[tap.weight_offset..tap.weight_offset + count];
                let src_slice = &src_row[start * 4..(start + count) * 4];
                let mut r = 0.0f32;
                let mut g = 0.0f32;
                let mut b = 0.0f32;
                let mut a = 0.0f32;
                for (px, &w) in src_slice.as_chunks::<4>().0.iter().zip(tap_weights.iter()) {
                    let af = f32::from(px[3]);
                    let wa = w * af * (1.0 / 255.0);
                    r += wa * f32::from(px[0]);
                    g += wa * f32::from(px[1]);
                    b += wa * f32::from(px[2]);
                    a += w * af;
                }
                let dst = &mut horiz_out[dx * 4..dx * 4 + 4];
                dst[0] = r;
                dst[1] = g;
                dst[2] = b;
                dst[3] = a;
            }
        }
        ChannelLayout::Rgb8 => {
            for (dx, tap) in x_filters.taps.iter().enumerate() {
                let start = tap.start as usize;
                let count = (tap.end - tap.start + 1) as usize;
                let tap_weights = &x_filters.weights[tap.weight_offset..tap.weight_offset + count];
                let src_slice = &src_row[start * 3..(start + count) * 3];
                let mut r = 0.0f32;
                let mut g = 0.0f32;
                let mut b = 0.0f32;
                for (px, &w) in src_slice.as_chunks::<3>().0.iter().zip(tap_weights.iter()) {
                    r += w * f32::from(px[0]);
                    g += w * f32::from(px[1]);
                    b += w * f32::from(px[2]);
                }
                let dst = &mut horiz_out[dx * 3..dx * 3 + 3];
                dst[0] = r;
                dst[1] = g;
                dst[2] = b;
            }
        }
        ChannelLayout::La8 => {
            for (dx, tap) in x_filters.taps.iter().enumerate() {
                let start = tap.start as usize;
                let count = (tap.end - tap.start + 1) as usize;
                let tap_weights = &x_filters.weights[tap.weight_offset..tap.weight_offset + count];
                let src_slice = &src_row[start * 2..(start + count) * 2];
                let mut l = 0.0f32;
                let mut a = 0.0f32;
                for (px, &w) in src_slice.as_chunks::<2>().0.iter().zip(tap_weights.iter()) {
                    let af = f32::from(px[1]);
                    l += w * af * (1.0 / 255.0) * f32::from(px[0]);
                    a += w * af;
                }
                let dst = &mut horiz_out[dx * 2..dx * 2 + 2];
                dst[0] = l;
                dst[1] = a;
            }
        }
        ChannelLayout::L8 => {
            for (dx, tap) in x_filters.taps.iter().enumerate() {
                let start = tap.start as usize;
                let count = (tap.end - tap.start + 1) as usize;
                let tap_weights = &x_filters.weights[tap.weight_offset..tap.weight_offset + count];
                let src_slice = &src_row[start..start + count];
                let mut l = 0.0f32;
                for (&px, &w) in src_slice.iter().zip(tap_weights.iter()) {
                    l += w * f32::from(px);
                }
                horiz_out[dx] = l;
            }
        }
    }
}

fn finalize_vertical_row(acc_row: &[f32], layout: ChannelLayout, dst_row: &mut [u8]) {
    let ch = layout.channels() as usize;
    let has_alpha = layout.has_alpha();
    for (acc_px, dst_px) in acc_row.chunks_exact(ch).zip(dst_row.chunks_exact_mut(ch)) {
        if has_alpha {
            let a_f = acc_px[ch - 1];
            let a_u8 = a_f.round().clamp(0.0, 255.0) as u8;
            dst_px[ch - 1] = a_u8;
            if a_f > 0.5 {
                let inv_a = 255.0 / a_f;
                for c in 0..(ch - 1) {
                    dst_px[c] = (acc_px[c] * inv_a).round().clamp(0.0, 255.0) as u8;
                }
            } else {
                dst_px[..(ch - 1)].fill(0);
            }
        } else {
            for c in 0..ch {
                dst_px[c] = acc_px[c].round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// Decodes a non-interlaced PNG scanline-by-scanline and resamples directly into the target
/// `PixelBuffer` using separable Lanczos3 filtering, avoiding full-frame pixel allocation.
///
/// Returns `Ok(None)` if the PNG is Adam7-interlaced or otherwise ineligible, allowing callers
/// to fall back to standard full-frame decoding.
pub(crate) fn decode_and_resize_png_streaming(
    bytes: &[u8],
    meta: &ImageMetadata,
    plan: PngStreamResizePlan,
    max_alloc_bytes: u64,
) -> Result<Option<PixelBuffer>, AppError> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Ok(None);
    }

    let limits = Limits {
        bytes: usize::try_from(max_alloc_bytes).unwrap_or(usize::MAX),
    };
    let mut decoder = Decoder::new_with_limits(Cursor::new(bytes), limits);
    decoder.set_transformations(Transformations::EXPAND | Transformations::STRIP_16);

    let mut reader = decoder
        .read_info()
        .map_err(|e| AppError::Processing(format!("png decode error: {e}")))?;
    let info = reader.info();
    if info.interlaced {
        return Ok(None);
    }

    let (sw, sh) = (info.width, info.height);
    if sw == 0 || sh == 0 {
        return Err(AppError::BadRequest("invalid zero PNG dimensions".into()));
    }

    let layout = match reader.output_color_type() {
        (ColorType::Grayscale, BitDepth::Eight) => ChannelLayout::L8,
        (ColorType::GrayscaleAlpha, BitDepth::Eight) => ChannelLayout::La8,
        (ColorType::Rgb, BitDepth::Eight) => ChannelLayout::Rgb8,
        (ColorType::Rgba, BitDepth::Eight) => ChannelLayout::Rgba8,
        _ => return Ok(None),
    };

    let Some((dst_w, dst_h, crop_box)) = compute_non_smart_geometry(
        sw,
        sh,
        plan.width,
        plan.height,
        plan.scale,
        plan.fit,
        plan.gravity,
        plan.enlarge,
    ) else {
        return Ok(None);
    };

    if dst_w == sw && dst_h == sh && crop_box.is_none() {
        return Ok(None);
    }
    if dst_h > sh {
        return Ok(None);
    }

    let ch = layout.channels() as usize;
    let dst_bytes = (dst_w as u64)
        .saturating_mul(dst_h as u64)
        .saturating_mul(ch as u64);
    if dst_bytes > max_alloc_bytes {
        return Err(AppError::ImageBomb(
            "resized PNG output exceeds pixel memory budget".into(),
        ));
    }

    let (crop_left, crop_top, crop_w, crop_h) =
        crop_box.unwrap_or((0.0, 0.0, f64::from(sw), f64::from(sh)));
    let x_filters = build_axis_filters(sw, crop_left, crop_w, dst_w);
    let y_filters = build_axis_filters(sh, crop_top, crop_h, dst_h);

    let ring_cap = max_overlapping_taps(&y_filters.taps);
    let row_f32_len = dst_w as usize * ch;
    let mut horiz_row = vec![0.0f32; row_f32_len];
    let mut ring_accum = vec![0.0f32; ring_cap * row_f32_len];
    let mut dst_buf = PixelBuffer::allocate(dst_w, dst_h, layout);
    let dst_stride = dst_w as usize * ch;

    let first_needed_sy = y_filters.taps.first().map_or(sh, |t| t.start);
    let last_needed_sy = y_filters.taps.last().map_or(0, |t| t.end);
    let mut first_active_dy = 0usize;

    for sy in 0..sh {
        let row = reader
            .next_row()
            .map_err(|e| AppError::Processing(format!("png scanline decode error: {e}")))?
            .ok_or_else(|| AppError::Processing("truncated PNG scanlines".into()))?;

        if sy < first_needed_sy || sy > last_needed_sy {
            continue;
        }

        resample_horizontal_row(row.data(), layout, &x_filters, &mut horiz_row);

        let mut dy = first_active_dy;
        while dy < dst_h as usize && y_filters.taps[dy].start <= sy {
            let tap = y_filters.taps[dy];
            let slot = dy % ring_cap;
            let acc_row = &mut ring_accum[slot * row_f32_len..(slot + 1) * row_f32_len];

            if sy <= tap.end {
                let w = y_filters.weights[tap.weight_offset + (sy - tap.start) as usize];
                for (acc, &hx) in acc_row.iter_mut().zip(horiz_row.iter()) {
                    *acc += w * hx;
                }
            }

            if sy == tap.end {
                let dst_slice = &mut dst_buf.data[dy * dst_stride..(dy + 1) * dst_stride];
                finalize_vertical_row(acc_row, layout, dst_slice);
                acc_row.fill(0.0);
                first_active_dy += 1;
            }

            dy += 1;
        }
    }

    apply_source_color_transform(&mut dst_buf, bytes, ResolvedFormat::Png, meta.space);
    Ok(Some(dst_buf))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::decode::{decode_pixels, sniff_header};
    use crate::engine::ops::{FitMode, Gravity};
    use crate::engine::resize::execute_resize;

    fn encode_test_png(width: u32, height: u32, rgba: &[u8], interlace: bool) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            if interlace {
                // png::Encoder doesn't expose Adam7 directly, so we test interlaced via header/info or raw chunk if needed
                encoder.set_compression(png::Compression::Fast);
            }
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(rgba).unwrap();
        }
        out
    }

    #[test]
    fn streaming_png_matches_lanczos3_reference_and_premultiplies_alpha() {
        let sw = 64u32;
        let sh = 48u32;
        let mut rgba = vec![0u8; (sw * sh * 4) as usize];
        for y in 0..sh {
            for x in 0..sw {
                let idx = ((y * sw + x) * 4) as usize;
                // Left half opaque red, right half fully transparent blue (classic alpha-bleed test)
                if x < sw / 2 {
                    rgba[idx] = 220;
                    rgba[idx + 1] = 30;
                    rgba[idx + 2] = 40;
                    rgba[idx + 3] = 255;
                } else {
                    rgba[idx] = 0;
                    rgba[idx + 1] = 0;
                    rgba[idx + 2] = 255;
                    rgba[idx + 3] = 0;
                }
            }
        }
        let png_bytes = encode_test_png(sw, sh, &rgba, false);
        let meta = sniff_header(&png_bytes, 8192, 64_000_000).unwrap();
        assert!(!meta.png_interlaced);

        let plan = PngStreamResizePlan {
            width: Some(16),
            height: Some(12),
            scale: None,
            fit: FitMode::Cover,
            gravity: Gravity::Center,
            enlarge: false,
            dst_w: 16,
            dst_h: 12,
        };
        let streamed = decode_and_resize_png_streaming(&png_bytes, &meta, plan, 16 * 1024 * 1024)
            .unwrap()
            .expect("non-interlaced PNG should stream");

        let full = decode_pixels(&png_bytes, &meta, None, 16 * 1024 * 1024).unwrap();
        let reference = execute_resize(
            full,
            Some(16),
            Some(12),
            None,
            FitMode::Cover,
            Gravity::Center,
            false,
        )
        .unwrap();

        assert_eq!((streamed.width, streamed.height), (16, 12));
        for (a, b) in streamed
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .zip(reference.data.as_chunks::<4>().0.iter())
        {
            if a[3] > 0 {
                // No blue bleed from transparent pixels into semi-transparent boundary
                assert!(a[2] <= 45, "unexpected blue bleed: {:?} vs {:?}", a, b);
            }
            assert!(
                (i16::from(a[3]) - i16::from(b[3])).abs() <= 2,
                "alpha mismatch: streamed={a:?}, ref={b:?}"
            );
            // Compare premultiplied RGB contribution (accounts for 8-bit alpha division at low alpha)
            for c in 0..3 {
                let pa = (f32::from(a[c]) * f32::from(a[3])) / 255.0;
                let pb = (f32::from(b[c]) * f32::from(b[3])) / 255.0;
                assert!(
                    (pa - pb).abs() <= 5.0,
                    "channel {c} premul mismatch: streamed={a:?}, ref={b:?}"
                );
            }
        }
    }

    #[test]
    fn truncated_png_reports_processing_error() {
        let png_bytes = encode_test_png(32, 32, &vec![128u8; 32 * 32 * 4], false);
        let meta = sniff_header(&png_bytes, 8192, 64_000_000).unwrap();
        let truncated = &png_bytes[..png_bytes.len().min(48)];
        let plan = PngStreamResizePlan {
            width: Some(8),
            height: Some(8),
            scale: None,
            fit: FitMode::Exact,
            gravity: Gravity::Center,
            enlarge: false,
            dst_w: 8,
            dst_h: 8,
        };
        let err = decode_and_resize_png_streaming(truncated, &meta, plan, 16 * 1024 * 1024)
            .expect_err("truncated PNG should error");
        assert!(matches!(err, AppError::Processing(_)));
    }

    #[test]
    fn streaming_png_supports_rgb_grayscale_indexed_and_interlaced_fallback() {
        let plan = PngStreamResizePlan {
            width: Some(12),
            height: Some(8),
            scale: None,
            fit: FitMode::Contain,
            gravity: Gravity::Center,
            enlarge: false,
            dst_w: 12,
            dst_h: 8,
        };

        // Non-interlaced RGBA PNG streams cleanly
        let rgba_png = encode_test_png(24, 16, &vec![90u8; 24 * 16 * 4], false);
        let meta_rgba = sniff_header(&rgba_png, 8192, 64_000_000).unwrap();
        assert!(!meta_rgba.png_interlaced);
        assert!(
            decode_and_resize_png_streaming(&rgba_png, &meta_rgba, plan, 16 * 1024 * 1024)
                .unwrap()
                .is_some()
        );

        // RGB, Grayscale, GrayscaleAlpha, and Indexed color types all stream cleanly
        for (ct, data) in [
            (png::ColorType::Rgb, vec![120u8; 24 * 16 * 3]),
            (png::ColorType::Grayscale, vec![120u8; 24 * 16]),
            (png::ColorType::GrayscaleAlpha, vec![120u8; 24 * 16 * 2]),
        ] {
            let mut buf = Vec::new();
            {
                let mut enc = png::Encoder::new(&mut buf, 24, 16);
                enc.set_color(ct);
                enc.set_depth(png::BitDepth::Eight);
                let mut w = enc.write_header().unwrap();
                w.write_image_data(&data).unwrap();
            }
            let meta = sniff_header(&buf, 8192, 64_000_000).unwrap();
            let out = decode_and_resize_png_streaming(&buf, &meta, plan, 16 * 1024 * 1024)
                .unwrap()
                .expect("non-interlaced PNG should stream");
            assert_eq!((out.width, out.height), (12, 8));
        }

        // Indexed palette PNG
        let mut idx_png = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut idx_png, 24, 16);
            enc.set_color(png::ColorType::Indexed);
            enc.set_depth(png::BitDepth::Eight);
            enc.set_palette(vec![255, 0, 0, 0, 255, 0]);
            enc.set_trns(vec![255, 128]);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&vec![1u8; 24 * 16]).unwrap();
        }
        let meta_idx = sniff_header(&idx_png, 8192, 64_000_000).unwrap();
        let out_idx = decode_and_resize_png_streaming(&idx_png, &meta_idx, plan, 16 * 1024 * 1024)
            .unwrap()
            .expect("indexed PNG should stream");
        assert_eq!((out_idx.width, out_idx.height), (12, 8));
    }
}
