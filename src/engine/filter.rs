use crate::engine::buffer::{ChannelLayout, PixelBuffer};
use crate::engine::ops::{Gravity, Rotation};
use crate::error::AppError;

pub fn apply_exif_orientation(buf: PixelBuffer, orientation: u8) -> PixelBuffer {
    match orientation {
        2 => {
            let mut b = buf;
            flip_horizontal_inplace(&mut b);
            b
        }
        3 => {
            let mut b = buf;
            rotate_180_inplace(&mut b);
            b
        }
        4 => {
            let mut b = buf;
            flip_vertical_inplace(&mut b);
            b
        }
        5 => {
            let mut b = rotate_90(buf);
            flip_horizontal_inplace(&mut b);
            b
        }
        6 => rotate_90(buf),
        7 => {
            let mut b = rotate_270(buf);
            flip_horizontal_inplace(&mut b);
            b
        }
        8 => rotate_270(buf),
        _ => buf,
    }
}

pub fn execute_extract(
    src: &PixelBuffer,
    left: u32,
    top: u32,
    width: u32,
    height: u32,
) -> Result<PixelBuffer, AppError> {
    if width == 0 || height == 0 {
        return Err(AppError::BadRequest(
            "extract width and height must be > 0".to_string(),
        ));
    }
    if left >= src.width || top >= src.height {
        return Err(AppError::BadRequest(format!(
            "extract offset ({left}, {top}) out of bounds for {}x{}",
            src.width, src.height
        )));
    }
    let w = width.min(src.width - left);
    let h = height.min(src.height - top);
    let bpp = src.layout.bytes_per_pixel();
    let src_row_bytes = (src.width as usize) * bpp;
    let dst_row_bytes = (w as usize) * bpp;

    let mut out = Vec::with_capacity(dst_row_bytes * (h as usize));
    for y in 0..(h as usize) {
        let start = (top as usize + y) * src_row_bytes + (left as usize) * bpp;
        out.extend_from_slice(&src.data[start..start + dst_row_bytes]);
    }

    Ok(PixelBuffer::new(w, h, src.layout, out))
}

pub fn execute_rotate(buf: PixelBuffer, angle: Rotation) -> PixelBuffer {
    match angle {
        Rotation::Deg0 => buf,
        Rotation::Deg90 => rotate_90(buf),
        Rotation::Deg180 => {
            let mut b = buf;
            rotate_180_inplace(&mut b);
            b
        }
        Rotation::Deg270 => rotate_270(buf),
    }
}

pub fn rotate_90(src: PixelBuffer) -> PixelBuffer {
    let sw = src.width as usize;
    let sh = src.height as usize;
    let bpp = src.layout.bytes_per_pixel();
    let mut dst = vec![0u8; sw * sh * bpp];

    // Tiled transpose for L1 CPU cache locality
    const TILE: usize = 32;
    for ty in (0..sh).step_by(TILE) {
        let y_end = (ty + TILE).min(sh);
        for tx in (0..sw).step_by(TILE) {
            let x_end = (tx + TILE).min(sw);
            for y in ty..y_end {
                for x in tx..x_end {
                    let src_idx = (y * sw + x) * bpp;
                    let dst_x = sh - 1 - y;
                    let dst_y = x;
                    let dst_idx = (dst_y * sh + dst_x) * bpp;
                    dst[dst_idx..dst_idx + bpp].copy_from_slice(&src.data[src_idx..src_idx + bpp]);
                }
            }
        }
    }

    PixelBuffer::new(src.height, src.width, src.layout, dst)
}

pub fn rotate_270(src: PixelBuffer) -> PixelBuffer {
    let sw = src.width as usize;
    let sh = src.height as usize;
    let bpp = src.layout.bytes_per_pixel();
    let mut dst = vec![0u8; sw * sh * bpp];

    const TILE: usize = 32;
    for ty in (0..sh).step_by(TILE) {
        let y_end = (ty + TILE).min(sh);
        for tx in (0..sw).step_by(TILE) {
            let x_end = (tx + TILE).min(sw);
            for y in ty..y_end {
                for x in tx..x_end {
                    let src_idx = (y * sw + x) * bpp;
                    let dst_x = y;
                    let dst_y = sw - 1 - x;
                    let dst_idx = (dst_y * sh + dst_x) * bpp;
                    dst[dst_idx..dst_idx + bpp].copy_from_slice(&src.data[src_idx..src_idx + bpp]);
                }
            }
        }
    }

    PixelBuffer::new(src.height, src.width, src.layout, dst)
}

/// Zero-allocation in-place 180° rotation.
pub fn rotate_180_inplace(buf: &mut PixelBuffer) {
    let bpp = buf.layout.bytes_per_pixel();
    let total_px = (buf.width as usize) * (buf.height as usize);
    let half = total_px / 2;
    for i in 0..half {
        let a = i * bpp;
        let b = (total_px - 1 - i) * bpp;
        for c in 0..bpp {
            buf.data.swap(a + c, b + c);
        }
    }
}

/// Zero-allocation in-place horizontal mirror (`flop` / `fh`).
pub fn flip_horizontal_inplace(buf: &mut PixelBuffer) {
    let w = buf.width as usize;
    let bpp = buf.layout.bytes_per_pixel();
    let row_bytes = w * bpp;
    let half_w = w / 2;

    for row in buf.data.chunks_exact_mut(row_bytes) {
        for x in 0..half_w {
            let a = x * bpp;
            let b = (w - 1 - x) * bpp;
            for c in 0..bpp {
                row.swap(a + c, b + c);
            }
        }
    }
}

/// Zero-allocation in-place vertical mirror (`flip` / `fv`).
pub fn flip_vertical_inplace(buf: &mut PixelBuffer) {
    let w = buf.width as usize;
    let h = buf.height as usize;
    let bpp = buf.layout.bytes_per_pixel();
    let row_bytes = w * bpp;
    let half_h = h / 2;

    for y in 0..half_h {
        let top_start = y * row_bytes;
        let bot_start = (h - 1 - y) * row_bytes;
        let (first, second) = buf.data.split_at_mut(bot_start);
        first[top_start..top_start + row_bytes].swap_with_slice(&mut second[..row_bytes]);
    }
}

/// Converts color buffer to compact 1-byte `L8` (or 2-byte `La8` if alpha present) using ITU-R BT.709 integer weights.
pub fn grayscale(src: PixelBuffer) -> PixelBuffer {
    let px = (src.width as usize) * (src.height as usize);
    match src.layout {
        ChannelLayout::L8 | ChannelLayout::La8 => src,
        ChannelLayout::Rgb8 => {
            let mut out = Vec::with_capacity(px);
            for rgb in src.data.as_chunks::<3>().0 {
                let y = (54 * rgb[0] as u32 + 183 * rgb[1] as u32 + 19 * rgb[2] as u32 + 128) >> 8;
                out.push(y as u8);
            }
            PixelBuffer::new(src.width, src.height, ChannelLayout::L8, out)
        }
        ChannelLayout::Rgba8 => {
            let mut out = Vec::with_capacity(px * 2);
            for rgba in src.data.as_chunks::<4>().0 {
                let y =
                    (54 * rgba[0] as u32 + 183 * rgba[1] as u32 + 19 * rgba[2] as u32 + 128) >> 8;
                out.push(y as u8);
                out.push(rgba[3]);
            }
            PixelBuffer::new(src.width, src.height, ChannelLayout::La8, out)
        }
    }
}

/// Separable $O(W \cdot H \cdot r)$ 1D Gaussian blur (horizontal pass -> vertical pass).
pub fn gaussian_blur(src: PixelBuffer, sigma: f32) -> PixelBuffer {
    let sigma = sigma.clamp(0.1, 50.0);
    let radius = ((sigma * 2.5).ceil() as usize).clamp(1, 64);
    let kernel_len = radius * 2 + 1;
    let mut kernel = Vec::with_capacity(kernel_len);
    let mut sum = 0.0f32;
    let two_sigma_sq = 2.0 * sigma * sigma;

    for i in 0..kernel_len {
        let d = i as f32 - radius as f32;
        let w = (-d * d / two_sigma_sq).exp();
        kernel.push(w);
        sum += w;
    }
    for w in &mut kernel {
        *w /= sum;
    }

    let w = src.width as usize;
    let h = src.height as usize;
    let bpp = src.layout.bytes_per_pixel();
    let mut temp = vec![0u8; src.data.len()];
    let mut dst = vec![0u8; src.data.len()];

    // Horizontal 1D pass
    for y in 0..h {
        let row_off = y * w * bpp;
        for x in 0..w {
            let mut acc = [0.0f32; 4];
            for (k_idx, &kw) in kernel.iter().enumerate() {
                let sx = (x as isize + k_idx as isize - radius as isize).clamp(0, w as isize - 1)
                    as usize;
                let s_off = row_off + sx * bpp;
                for c in 0..bpp {
                    acc[c] += src.data[s_off + c] as f32 * kw;
                }
            }
            let d_off = row_off + x * bpp;
            for c in 0..bpp {
                temp[d_off + c] = acc[c].round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    // Vertical 1D pass
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0f32; 4];
            for (k_idx, &kw) in kernel.iter().enumerate() {
                let sy = (y as isize + k_idx as isize - radius as isize).clamp(0, h as isize - 1)
                    as usize;
                let s_off = (sy * w + x) * bpp;
                for c in 0..bpp {
                    acc[c] += temp[s_off + c] as f32 * kw;
                }
            }
            let d_off = (y * w + x) * bpp;
            for c in 0..bpp {
                dst[d_off + c] = acc[c].round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    PixelBuffer::new(src.width, src.height, src.layout, dst)
}

/// Unsharp-mask sharpening (`original + amount * (original - blurred)`).
pub fn sharpen(src: PixelBuffer, sigma: f32) -> PixelBuffer {
    let blurred = gaussian_blur(src.clone(), sigma.clamp(0.3, 10.0));
    let mut out = src;
    let bpp = out.layout.bytes_per_pixel();
    let color_channels = if out.layout.has_alpha() { bpp - 1 } else { bpp };

    for (orig_px, blur_px) in out
        .data
        .chunks_exact_mut(bpp)
        .zip(blurred.data.chunks_exact(bpp))
    {
        for c in 0..color_channels {
            let o = orig_px[c] as i32;
            let b = blur_px[c] as i32;
            let s = o + ((o - b) * 3) / 2;
            orig_px[c] = s.clamp(0, 255) as u8;
        }
    }
    out
}

#[inline]
fn pixel_to_rgba(px: &[u8], layout: ChannelLayout) -> [u8; 4] {
    match layout {
        ChannelLayout::L8 => [px[0], px[0], px[0], 255],
        ChannelLayout::La8 => [px[0], px[0], px[0], px[1]],
        ChannelLayout::Rgb8 => [px[0], px[1], px[2], 255],
        ChannelLayout::Rgba8 => [px[0], px[1], px[2], px[3]],
    }
}

#[inline]
fn within_trim_threshold(px: [u8; 4], target: [u8; 4], threshold: u8) -> bool {
    if target[3] == 0 && px[3] <= threshold {
        return true;
    }
    let t = i16::from(threshold);
    (i16::from(px[0]) - i16::from(target[0])).abs() <= t
        && (i16::from(px[1]) - i16::from(target[1])).abs() <= t
        && (i16::from(px[2]) - i16::from(target[2])).abs() <= t
        && (i16::from(px[3]) - i16::from(target[3])).abs() <= t
}

/// Strips uniform border rows/columns matching `color` (or top-left pixel) within `threshold`.
/// Returns `src` unchanged if the entire image matches (solid-color safety).
pub fn execute_trim(
    src: &PixelBuffer,
    threshold: u8,
    color: Option<[u8; 4]>,
) -> Result<PixelBuffer, AppError> {
    if src.width == 0 || src.height == 0 {
        return Ok(src.clone());
    }
    let bpp = src.layout.bytes_per_pixel();
    let target = color.unwrap_or_else(|| pixel_to_rgba(&src.data[..bpp], src.layout));
    let w = src.width as usize;
    let h = src.height as usize;
    let row_stride = w * bpp;

    let row_is_trim = |y: usize| -> bool {
        let row = &src.data[y * row_stride..(y + 1) * row_stride];
        row.chunks_exact(bpp)
            .all(|px| within_trim_threshold(pixel_to_rgba(px, src.layout), target, threshold))
    };

    let mut top = 0usize;
    while top < h && row_is_trim(top) {
        top += 1;
    }
    if top == h {
        return Ok(src.clone());
    }

    let mut bottom = h - 1;
    while bottom > top && row_is_trim(bottom) {
        bottom -= 1;
    }

    let col_is_trim = |x: usize| -> bool {
        (top..=bottom).all(|y| {
            let off = y * row_stride + x * bpp;
            within_trim_threshold(
                pixel_to_rgba(&src.data[off..off + bpp], src.layout),
                target,
                threshold,
            )
        })
    };

    let mut left = 0usize;
    while left < w && col_is_trim(left) {
        left += 1;
    }
    let mut right = w - 1;
    while right > left && col_is_trim(right) {
        right -= 1;
    }

    if left == 0 && top == 0 && right + 1 == w && bottom + 1 == h {
        return Ok(src.clone());
    }

    execute_extract(
        src,
        left as u32,
        top as u32,
        (right - left + 1) as u32,
        (bottom - top + 1) as u32,
    )
}

/// Extends or pads `src` onto a `width x height` canvas filled with `background`, aligned by `gravity`.
pub fn execute_extend(
    src: &PixelBuffer,
    width: u32,
    height: u32,
    gravity: Gravity,
    background: [u8; 4],
) -> PixelBuffer {
    let cw = width.max(src.width).max(1);
    let ch = height.max(src.height).max(1);
    if cw == src.width && ch == src.height && (!src.layout.has_alpha() || background[3] == 0) {
        return src.clone();
    }

    let mut out = PixelBuffer::allocate(cw, ch, ChannelLayout::Rgba8);
    for px in out.data.as_chunks_mut::<4>().0 {
        *px = background;
    }

    let (ox, oy) = gravity.align_offset(cw, ch, src.width, src.height);
    let src_bpp = src.layout.bytes_per_pixel();
    for y in 0..src.height {
        let dst_y = (oy + y) as usize;
        for x in 0..src.width {
            let dst_x = (ox + x) as usize;
            let s_off = (y as usize * src.width as usize + x as usize) * src_bpp;
            let fg = pixel_to_rgba(&src.data[s_off..s_off + src_bpp], src.layout);
            let d_off = (dst_y * cw as usize + dst_x) * 4;
            if fg[3] == 255 {
                out.data[d_off..d_off + 4].copy_from_slice(&fg);
            } else if fg[3] > 0 {
                let sa = f32::from(fg[3]) / 255.0;
                let ba = f32::from(background[3]) / 255.0;
                let oa = sa + ba * (1.0 - sa);
                if oa > 0.0 {
                    for c in 0..3 {
                        let v = (f32::from(fg[c]) * sa
                            + f32::from(background[c]) * ba * (1.0 - sa))
                            / oa;
                        out.data[d_off + c] = v.round().clamp(0.0, 255.0) as u8;
                    }
                    out.data[d_off + 3] = (oa * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    out
}

/// Flattens `La8` or `Rgba8` alpha onto `background` in-place, converting to `Rgb8` when `background[3] == 255`.
pub fn flatten_alpha_background(buf: &mut PixelBuffer, background: [u8; 4]) {
    if !buf.layout.has_alpha() {
        return;
    }
    buf.ensure_rgba8();
    let opaque_bg = background[3] == 255;
    if opaque_bg {
        let mut rgb = Vec::with_capacity(buf.width as usize * buf.height as usize * 3);
        for px in buf.data.as_chunks::<4>().0 {
            let sa = f32::from(px[3]) / 255.0;
            for c in 0..3 {
                let v = f32::from(px[c]) * sa + f32::from(background[c]) * (1.0 - sa);
                rgb.push(v.round().clamp(0.0, 255.0) as u8);
            }
        }
        buf.layout = ChannelLayout::Rgb8;
        buf.data = rgb;
    } else {
        let ba = f32::from(background[3]) / 255.0;
        for px in buf.data.as_chunks_mut::<4>().0 {
            let sa = f32::from(px[3]) / 255.0;
            let oa = sa + ba * (1.0 - sa);
            if oa > 0.0 {
                for c in 0..3 {
                    let v =
                        (f32::from(px[c]) * sa + f32::from(background[c]) * ba * (1.0 - sa)) / oa;
                    px[c] = v.round().clamp(0.0, 255.0) as u8;
                }
            }
            px[3] = (oa * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_rgb_3x2() -> PixelBuffer {
        PixelBuffer::new(
            3,
            2,
            ChannelLayout::Rgb8,
            vec![
                1, 2, 3, 4, 5, 6, 7, 8, 9, // row 0
                10, 11, 12, 13, 14, 15, 16, 17, 18, // row 1
            ],
        )
    }

    #[test]
    fn test_rotations_and_flips_preserve_exact_pixels_on_roundtrip() {
        let orig = sample_rgb_3x2();

        let mut r90 = orig.clone();
        for _ in 0..4 {
            r90 = rotate_90(r90);
        }
        assert_eq!((r90.width, r90.height), (orig.width, orig.height));
        assert_eq!(r90.data, orig.data);

        let r90_then_270 = rotate_270(rotate_90(orig.clone()));
        assert_eq!(r90_then_270.data, orig.data);

        let mut r180 = orig.clone();
        rotate_180_inplace(&mut r180);
        rotate_180_inplace(&mut r180);
        assert_eq!(r180.data, orig.data);

        let mut fh = orig.clone();
        flip_horizontal_inplace(&mut fh);
        flip_horizontal_inplace(&mut fh);
        assert_eq!(fh.data, orig.data);

        let mut fv = orig.clone();
        flip_vertical_inplace(&mut fv);
        flip_vertical_inplace(&mut fv);
        assert_eq!(fv.data, orig.data);
    }

    #[test]
    fn test_grayscale_preserves_alpha_as_la8() {
        let rgba = PixelBuffer::new(1, 1, ChannelLayout::Rgba8, vec![255, 255, 255, 128]);
        let gray = grayscale(rgba);
        assert_eq!(gray.layout, ChannelLayout::La8);
        assert_eq!(gray.data, vec![255, 128]);
    }

    #[test]
    fn trim_extend_pad_and_alpha_flatten_behave_safely() {
        // 4x4 RGBA with 1px transparent border around 2x2 opaque red center
        let mut data = vec![0u8; 4 * 4 * 4];
        for y in 1..3 {
            for x in 1..3 {
                let off = (y * 4 + x) * 4;
                data[off..off + 4].copy_from_slice(&[200, 10, 20, 255]);
            }
        }
        let img = PixelBuffer::new(4, 4, ChannelLayout::Rgba8, data);
        let trimmed = execute_trim(&img, 5, None).unwrap();
        assert_eq!((trimmed.width, trimmed.height), (2, 2));

        // Solid-color image does not panic or produce 0x0
        let solid = PixelBuffer::new(4, 4, ChannelLayout::Rgb8, vec![255u8; 4 * 4 * 3]);
        let solid_trimmed = execute_trim(&solid, 5, None).unwrap();
        assert_eq!((solid_trimmed.width, solid_trimmed.height), (4, 4));

        // Extend 2x2 onto 6x4 white background centered
        let extended = execute_extend(&trimmed, 6, 4, Gravity::Center, [255, 255, 255, 255]);
        assert_eq!((extended.width, extended.height), (6, 4));
        assert_eq!(&extended.data[0..4], &[255, 255, 255, 255]);

        // Alpha flatten onto white removes black-matte artifact
        let mut semi = PixelBuffer::new(1, 1, ChannelLayout::Rgba8, vec![0, 0, 0, 0]);
        flatten_alpha_background(&mut semi, [255, 255, 255, 255]);
        assert_eq!(semi.layout, ChannelLayout::Rgb8);
        assert_eq!(semi.data, vec![255, 255, 255]);
    }

    #[test]
    fn test_blur_sharpen_extract_and_all_layouts() {
        for layout in [
            ChannelLayout::L8,
            ChannelLayout::La8,
            ChannelLayout::Rgb8,
            ChannelLayout::Rgba8,
        ] {
            let bpp = usize::from(layout.channels());
            let mut data = vec![40u8; 16 * 12 * bpp];
            // Bright center block so blur/sharpen/extract all observe non-uniform signal
            for y in 4..8 {
                for x in 4..12 {
                    let off = (y * 16 + x) * bpp;
                    for c in 0..bpp {
                        data[off + c] = 220;
                    }
                }
            }
            let buf = PixelBuffer::new(16, 12, layout, data);

            for orient in 1..=8 {
                let oriented = apply_exif_orientation(buf.clone(), orient);
                assert_eq!(oriented.layout, layout);
            }

            let mut r90 = rotate_90(buf.clone());
            assert_eq!((r90.width, r90.height, r90.layout), (12, 16, layout));
            rotate_180_inplace(&mut r90);
            let r270 = rotate_270(r90);
            assert_eq!((r270.width, r270.height), (16, 12));

            let mut fh = buf.clone();
            flip_horizontal_inplace(&mut fh);
            flip_vertical_inplace(&mut fh);
            assert_eq!(fh.layout, layout);

            let blurred = gaussian_blur(buf.clone(), 1.4);
            assert_eq!(
                (blurred.width, blurred.height, blurred.layout),
                (16, 12, layout)
            );

            let sharpened = sharpen(blurred, 1.2);
            assert_eq!(
                (sharpened.width, sharpened.height, sharpened.layout),
                (16, 12, layout)
            );

            let extracted = execute_extract(&buf, 4, 4, 8, 4).unwrap();
            assert_eq!(
                (extracted.width, extracted.height, extracted.layout),
                (8, 4, layout)
            );

            let extended = execute_extend(&extracted, 12, 8, Gravity::SouthEast, [10, 20, 30, 255]);
            assert_eq!((extended.width, extended.height), (12, 8));
        }

        // Out-of-bounds extract fails cleanly + explicit-color trim + all EXIF orientations
        let small = PixelBuffer::new(4, 4, ChannelLayout::Rgb8, vec![0u8; 4 * 4 * 3]);
        assert!(execute_extract(&small, 4, 0, 2, 2).is_err());
        let _ = execute_trim(&small, 5, Some([0, 0, 0, 255])).unwrap();
        for ori in 1..=8u8 {
            let out = apply_exif_orientation(small.clone(), ori);
            assert_eq!((out.width, out.height), (4, 4));
        }
    }
}
