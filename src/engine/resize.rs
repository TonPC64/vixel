use crate::engine::buffer::{ChannelLayout, PixelBuffer};
use crate::engine::ops::{FitMode, Gravity};
use crate::engine::smartcrop::find_smart_crop;
use crate::error::AppError;
use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};

pub fn execute_resize(
    src: PixelBuffer,
    width: Option<u32>,
    height: Option<u32>,
    scale: Option<f32>,
    fit: FitMode,
    gravity: Gravity,
    enlarge: bool,
) -> Result<PixelBuffer, AppError> {
    execute_resize_with_background(src, width, height, scale, fit, gravity, enlarge, None)
}

#[allow(clippy::too_many_arguments)]
pub fn execute_resize_with_background(
    src: PixelBuffer,
    width: Option<u32>,
    height: Option<u32>,
    scale: Option<f32>,
    fit: FitMode,
    gravity: Gravity,
    enlarge: bool,
    background: Option<[u8; 4]>,
) -> Result<PixelBuffer, AppError> {
    let sw = src.width;
    let sh = src.height;
    if sw == 0 || sh == 0 {
        return Err(AppError::BadRequest(
            "invalid zero source dimensions".into(),
        ));
    }

    if fit == FitMode::Pad
        && scale.is_none()
        && let (Some(tw), Some(th)) = (width.filter(|&w| w > 0), height.filter(|&h| h > 0))
    {
        let mut tw = tw;
        let mut th = th;
        if !enlarge {
            tw = tw.min(sw);
            th = th.min(sh);
        }
        let (inner_w, inner_h) = contain_dimensions(sw, sh, tw, th, enlarge);
        let resized = execute_resize(
            src,
            Some(inner_w),
            Some(inner_h),
            None,
            FitMode::Exact,
            gravity,
            enlarge,
        )?;
        let bg = background.unwrap_or([255, 255, 255, 255]);
        return Ok(crate::engine::filter::execute_extend(
            &resized, tw, th, gravity, bg,
        ));
    }

    let (dst_w, dst_h, crop_box) =
        compute_geometry(sw, sh, width, height, scale, fit, gravity, enlarge, &src);

    // Fast no-op bypass if target dimensions and crop match source 1:1
    if dst_w == sw && dst_h == sh && crop_box.is_none() {
        return Ok(src);
    }

    let pixel_type = match src.layout {
        ChannelLayout::L8 => PixelType::U8,
        ChannelLayout::La8 => PixelType::U8x2,
        ChannelLayout::Rgb8 => PixelType::U8x3,
        ChannelLayout::Rgba8 => PixelType::U8x4,
    };

    let mut dst_buf = PixelBuffer::allocate(dst_w, dst_h, src.layout);

    let mut options = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3))
        .use_alpha(true);
    if let Some((left, top, cw, ch)) = crop_box {
        options = options.crop(left, top, cw, ch);
    }

    let src_view = ImageRef::new(sw, sh, &src.data, pixel_type)
        .map_err(|e| AppError::Processing(format!("src image ref error: {e}")))?;
    let mut dst_img = Image::from_slice_u8(dst_w, dst_h, &mut dst_buf.data, pixel_type)
        .map_err(|e| AppError::Processing(format!("dst image view error: {e}")))?;
    Resizer::new()
        .resize(&src_view, &mut dst_img, &options)
        .map_err(|e| AppError::Processing(format!("SIMD resize error: {e}")))?;

    Ok(dst_buf)
}

pub(crate) type CropBox = (f64, f64, f64, f64);

pub(crate) fn contain_dimensions(sw: u32, sh: u32, tw: u32, th: u32, enlarge: bool) -> (u32, u32) {
    let scale_w = f64::from(tw) / f64::from(sw);
    let scale_h = f64::from(th) / f64::from(sh);
    let scale = scale_w.min(scale_h);
    let scale = if enlarge { scale } else { scale.min(1.0) };
    (
        ((f64::from(sw) * scale).round() as u32).max(1),
        ((f64::from(sh) * scale).round() as u32).max(1),
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn compute_non_smart_geometry(
    sw: u32,
    sh: u32,
    width: Option<u32>,
    height: Option<u32>,
    scale: Option<f32>,
    fit: FitMode,
    gravity: Gravity,
    enlarge: bool,
) -> Option<(u32, u32, Option<CropBox>)> {
    if let Some(s) = scale {
        let s = if !enlarge { s.min(1.0) } else { s }.max(0.001);
        let w = ((sw as f32 * s).round() as u32).max(1);
        let h = ((sh as f32 * s).round() as u32).max(1);
        return Some((w, h, None));
    }

    let w_opt = width.filter(|&w| w > 0);
    let h_opt = height.filter(|&h| h > 0);

    match (w_opt, h_opt) {
        (None, None) => Some((sw, sh, None)),
        (Some(mut tw), None) => {
            if !enlarge && tw > sw {
                tw = sw;
            }
            let ratio = tw as f64 / sw as f64;
            let th = ((sh as f64 * ratio).round() as u32).max(1);
            Some((tw.max(1), th, None))
        }
        (None, Some(mut th)) => {
            if !enlarge && th > sh {
                th = sh;
            }
            let ratio = th as f64 / sh as f64;
            let tw = ((sw as f64 * ratio).round() as u32).max(1);
            Some((tw, th.max(1), None))
        }
        (Some(mut tw), Some(mut th)) => match fit {
            FitMode::Contain => {
                let (out_w, out_h) = contain_dimensions(sw, sh, tw, th, enlarge);
                Some((out_w, out_h, None))
            }
            FitMode::Pad => {
                if !enlarge {
                    tw = tw.min(sw);
                    th = th.min(sh);
                }
                Some((tw.max(1), th.max(1), None))
            }
            FitMode::Exact => {
                if !enlarge {
                    tw = tw.min(sw);
                    th = th.min(sh);
                }
                Some((tw.max(1), th.max(1), None))
            }
            FitMode::Cover => {
                if !enlarge {
                    tw = tw.min(sw);
                    th = th.min(sh);
                }
                let src_aspect = sw as f64 / sh as f64;
                let dst_aspect = tw as f64 / th as f64;
                if (src_aspect - dst_aspect).abs() < 1e-4 {
                    Some((tw, th, None))
                } else if src_aspect > dst_aspect {
                    let cw = sh as f64 * dst_aspect;
                    let ch = sh as f64;
                    let (ox, _) = gravity.align_offset(sw, sh, cw.round() as u32, sh);
                    Some((tw, th, Some((ox as f64, 0.0, cw, ch))))
                } else {
                    let cw = sw as f64;
                    let ch = sw as f64 / dst_aspect;
                    let (_, oy) = gravity.align_offset(sw, sh, sw, ch.round() as u32);
                    Some((tw, th, Some((0.0, oy as f64, cw, ch))))
                }
            }
            FitMode::Smart => None,
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_geometry(
    sw: u32,
    sh: u32,
    width: Option<u32>,
    height: Option<u32>,
    scale: Option<f32>,
    fit: FitMode,
    gravity: Gravity,
    enlarge: bool,
    src_buf: &PixelBuffer,
) -> (u32, u32, Option<CropBox>) {
    if let Some(geom) =
        compute_non_smart_geometry(sw, sh, width, height, scale, fit, gravity, enlarge)
    {
        return geom;
    }

    let mut tw = width.filter(|&w| w > 0).unwrap_or(sw);
    let mut th = height.filter(|&h| h > 0).unwrap_or(sh);
    if !enlarge {
        tw = tw.min(sw);
        th = th.min(sh);
    }
    let crop = find_smart_crop(src_buf, tw, th);
    (tw, th, Some(crop))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resize_premultiplies_alpha_once() {
        let src = PixelBuffer::new(
            2,
            1,
            ChannelLayout::Rgba8,
            vec![200, 0, 0, 128, 0, 0, 255, 0],
        );
        let resized = execute_resize(
            src,
            Some(1),
            Some(1),
            None,
            FitMode::Exact,
            Gravity::Center,
            false,
        )
        .unwrap();
        assert!((197..=201).contains(&resized.data[0]), "{:?}", resized.data);
        assert_eq!(&resized.data[1..], &[0, 0, 64]);
    }

    #[test]
    fn resize_covers_all_fit_modes_and_layouts() {
        for layout in [
            ChannelLayout::L8,
            ChannelLayout::La8,
            ChannelLayout::Rgb8,
            ChannelLayout::Rgba8,
        ] {
            let src = PixelBuffer::new(
                40,
                20,
                layout,
                vec![110u8; 40 * 20 * usize::from(layout.channels())],
            );
            for fit in [
                FitMode::Contain,
                FitMode::Cover,
                FitMode::Exact,
                FitMode::Smart,
                FitMode::Pad,
            ] {
                let out = execute_resize(
                    src.clone(),
                    Some(16),
                    Some(16),
                    None,
                    fit,
                    Gravity::Center,
                    false,
                )
                .unwrap();
                assert!(out.width <= 16 && out.height <= 16);
            }

            let scaled = execute_resize(
                src.clone(),
                None,
                None,
                Some(0.5),
                FitMode::Contain,
                Gravity::Center,
                false,
            )
            .unwrap();
            assert_eq!((scaled.width, scaled.height), (20, 10));

            let enlarged = execute_resize(
                src,
                Some(60),
                Some(30),
                None,
                FitMode::Contain,
                Gravity::Center,
                true,
            )
            .unwrap();
            assert_eq!((enlarged.width, enlarged.height), (60, 30));
        }

        // Portrait cover crop (src_aspect < dst_aspect) + zero-dim error + 1:1 no-op bypass
        let portrait = PixelBuffer::new(20, 40, ChannelLayout::Rgb8, vec![90u8; 20 * 40 * 3]);
        let cov = execute_resize_with_background(
            portrait.clone(),
            Some(16),
            Some(16),
            None,
            FitMode::Cover,
            Gravity::Center,
            false,
            None,
        )
        .unwrap();
        assert_eq!((cov.width, cov.height), (16, 16));
        let noop = execute_resize(
            portrait,
            None,
            None,
            None,
            FitMode::Contain,
            Gravity::Center,
            false,
        )
        .unwrap();
        assert_eq!((noop.width, noop.height), (20, 40));
        assert!(
            execute_resize(
                PixelBuffer::new(0, 10, ChannelLayout::Rgb8, vec![]),
                Some(10),
                Some(10),
                None,
                FitMode::Contain,
                Gravity::Center,
                false
            )
            .is_err()
        );
    }
}
