use crate::engine::buffer::{ChannelLayout, PixelBuffer};
use crate::engine::ops::{FitMode, Gravity};
use crate::engine::smartcrop::find_smart_crop;
use crate::error::AppError;
use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, MulDiv, PixelType, ResizeAlg, ResizeOptions, Resizer};

pub fn execute_resize(
    src: PixelBuffer,
    width: Option<u32>,
    height: Option<u32>,
    scale: Option<f32>,
    fit: FitMode,
    gravity: Gravity,
    enlarge: bool,
) -> Result<PixelBuffer, AppError> {
    let sw = src.width;
    let sh = src.height;
    if sw == 0 || sh == 0 {
        return Err(AppError::BadRequest(
            "invalid zero source dimensions".into(),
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

    let mut options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3));
    if let Some((left, top, cw, ch)) = crop_box {
        options = options.crop(left, top, cw, ch);
    }

    let mut resizer = Resizer::new();

    if src.layout.has_alpha() {
        // Premultiply alpha before SIMD Lanczos3 to prevent dark edge fringes on transparent PNG/WebP
        let mut src_owned = src;
        let mut src_img = Image::from_slice_u8(sw, sh, &mut src_owned.data, pixel_type)
            .map_err(|e| AppError::Processing(format!("src image view error: {e}")))?;
        let mul_div = MulDiv::default();
        mul_div
            .multiply_alpha_inplace(&mut src_img)
            .map_err(|e| AppError::Processing(format!("alpha premultiply error: {e}")))?;

        let mut dst_img = Image::from_slice_u8(dst_w, dst_h, &mut dst_buf.data, pixel_type)
            .map_err(|e| AppError::Processing(format!("dst image view error: {e}")))?;

        resizer
            .resize(&src_img, &mut dst_img, &options)
            .map_err(|e| AppError::Processing(format!("SIMD resize error: {e}")))?;

        mul_div
            .divide_alpha_inplace(&mut dst_img)
            .map_err(|e| AppError::Processing(format!("alpha unpremultiply error: {e}")))?;
    } else {
        let src_view = ImageRef::new(sw, sh, &src.data, pixel_type)
            .map_err(|e| AppError::Processing(format!("src image ref error: {e}")))?;
        let mut dst_img = Image::from_slice_u8(dst_w, dst_h, &mut dst_buf.data, pixel_type)
            .map_err(|e| AppError::Processing(format!("dst image view error: {e}")))?;

        resizer
            .resize(&src_view, &mut dst_img, &options)
            .map_err(|e| AppError::Processing(format!("SIMD resize error: {e}")))?;
    }

    Ok(dst_buf)
}

type CropBox = (f64, f64, f64, f64);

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
    if let Some(s) = scale {
        let s = if !enlarge { s.min(1.0) } else { s }.max(0.001);
        let w = ((sw as f32 * s).round() as u32).max(1);
        let h = ((sh as f32 * s).round() as u32).max(1);
        return (w, h, None);
    }

    let w_opt = width.filter(|&w| w > 0);
    let h_opt = height.filter(|&h| h > 0);

    match (w_opt, h_opt) {
        (None, None) => (sw, sh, None),
        (Some(mut tw), None) => {
            if !enlarge && tw > sw {
                tw = sw;
            }
            let ratio = tw as f64 / sw as f64;
            let th = ((sh as f64 * ratio).round() as u32).max(1);
            (tw.max(1), th, None)
        }
        (None, Some(mut th)) => {
            if !enlarge && th > sh {
                th = sh;
            }
            let ratio = th as f64 / sh as f64;
            let tw = ((sw as f64 * ratio).round() as u32).max(1);
            (tw, th.max(1), None)
        }
        (Some(mut tw), Some(mut th)) => match fit {
            FitMode::Contain => {
                let scale_w = tw as f64 / sw as f64;
                let scale_h = th as f64 / sh as f64;
                let mut r = scale_w.min(scale_h);
                if !enlarge && r > 1.0 {
                    r = 1.0;
                }
                let out_w = ((sw as f64 * r).round() as u32).max(1);
                let out_h = ((sh as f64 * r).round() as u32).max(1);
                (out_w, out_h, None)
            }
            FitMode::Exact => {
                if !enlarge {
                    tw = tw.min(sw);
                    th = th.min(sh);
                }
                (tw.max(1), th.max(1), None)
            }
            FitMode::Cover => {
                if !enlarge {
                    tw = tw.min(sw);
                    th = th.min(sh);
                }
                let src_aspect = sw as f64 / sh as f64;
                let dst_aspect = tw as f64 / th as f64;
                if (src_aspect - dst_aspect).abs() < 1e-4 {
                    (tw, th, None)
                } else if src_aspect > dst_aspect {
                    let cw = sh as f64 * dst_aspect;
                    let ch = sh as f64;
                    let (ox, _) = gravity.align_offset(sw, sh, cw.round() as u32, sh);
                    (tw, th, Some((ox as f64, 0.0, cw, ch)))
                } else {
                    let cw = sw as f64;
                    let ch = sw as f64 / dst_aspect;
                    let (_, oy) = gravity.align_offset(sw, sh, sw, ch.round() as u32);
                    (tw, th, Some((0.0, oy as f64, cw, ch)))
                }
            }
            FitMode::Smart => {
                if !enlarge {
                    tw = tw.min(sw);
                    th = th.min(sh);
                }
                let crop = find_smart_crop(src_buf, tw, th);
                (tw, th, Some(crop))
            }
        },
    }
}
