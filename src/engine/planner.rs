#[cfg(feature = "jxl")]
use crate::engine::decode::JXL_DECODE_BYTES_PER_PIXEL;
use crate::engine::decode::{HEIF_DECODE_BYTES_PER_PIXEL, ImageMetadata, InputFormat};
use crate::engine::ops::{FitMode, Gravity, Operation, ResolvedFormat, TransformRequest};
use crate::engine::resize::contain_dimensions;

#[derive(Debug, Clone, Copy)]
pub struct PngStreamResizePlan {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub scale: Option<f32>,
    pub fit: FitMode,
    pub gravity: Gravity,
    pub enlarge: bool,
    pub dst_w: u32,
    pub dst_h: u32,
}

/// Execution plan produced before allocating pixel buffers.
/// Computes JPEG IDCT shrink-on-decode hints and exact peak memory permit size.
#[derive(Debug, Clone)]
pub struct ExecutionPlan {
    pub idct_scale_hint: Option<(u16, u16)>,
    pub svg_raster_size: Option<(u32, u32)>,
    pub png_stream_resize: Option<PngStreamResizePlan>,
    pub estimated_peak_bytes: u64,
    pub apply_exif_before_ops: bool,
    pub target_format: ResolvedFormat,
    pub quality: u8,
    pub lossless: bool,
    pub png_quantize: bool,
    pub blurhash_components: (u8, u8),
}

pub fn build_plan(
    meta: &ImageMetadata,
    req: &TransformRequest,
    negotiated_format: ResolvedFormat,
    default_quality: u8,
) -> ExecutionPlan {
    let apply_exif = req.auto_orient && meta.orientation > 1;
    let (oriented_w, oriented_h) = meta.oriented_dimensions(apply_exif);

    // Inspect the first geometric op: if the pipeline starts directly with a Resize (no prior Extract),
    // and the source is JPEG, we can safely shrink-on-decode via IDCT (1/2, 1/4, 1/8) with 2x Nyquist margin!
    let mut idct_scale_hint = None;
    let mut svg_raster_size = None;
    let mut png_stream_resize = None;
    let mut post_first_op_pixels = (oriented_w as u64) * (oriented_h as u64);

    if let Some(Operation::Resize {
        width,
        height,
        scale,
        fit,
        gravity,
        enlarge,
    }) = req
        .ops
        .iter()
        .find(|op| !matches!(op, Operation::AutoRotate))
    {
        let (dst_w, dst_h) =
            estimate_resize_dims(oriented_w, oriented_h, *width, *height, *scale, *enlarge);
        post_first_op_pixels = (dst_w as u64) * (dst_h as u64);

        let is_first_pixel_op = req
            .ops
            .iter()
            .find(|op| {
                !matches!(op, Operation::AutoRotate) || (!req.auto_orient && meta.orientation > 1)
            })
            .is_some_and(|op| matches!(op, Operation::Resize { .. }));

        if meta.format == InputFormat::Encodable(ResolvedFormat::Png)
            && !meta.png_interlaced
            && u64::from(meta.width) * u64::from(meta.height) >= 2_500_000
            && (!apply_exif || !matches!(meta.orientation, 5..=8))
            && is_first_pixel_op
            && !matches!(fit, FitMode::Smart | FitMode::Pad)
        {
            let (actual_w, actual_h) = if *fit == FitMode::Contain && scale.is_none() {
                if let (Some(tw), Some(th)) = (width.filter(|&w| w > 0), height.filter(|&h| h > 0))
                {
                    contain_dimensions(oriented_w, oriented_h, tw, th, *enlarge)
                } else {
                    (dst_w, dst_h)
                }
            } else {
                (dst_w, dst_h)
            };
            if actual_h <= meta.height
                && (u64::from(actual_w) * u64::from(actual_h))
                    < (u64::from(meta.width) * u64::from(meta.height))
            {
                post_first_op_pixels = u64::from(actual_w) * u64::from(actual_h);
                png_stream_resize = Some(PngStreamResizePlan {
                    width: *width,
                    height: *height,
                    scale: *scale,
                    fit: *fit,
                    gravity: *gravity,
                    enlarge: *enlarge,
                    dst_w: actual_w,
                    dst_h: actual_h,
                });
            }
        } else if meta.format == InputFormat::Svg
            && !req
                .ops
                .iter()
                .any(|op| matches!(op, Operation::Extract { .. }))
        {
            // Rasterize vectors directly at target dimensions before any pixel resampling.
            let raster_dims = match fit {
                FitMode::Cover | FitMode::Smart => {
                    let scale_w = f64::from(dst_w) / f64::from(oriented_w.max(1));
                    let scale_h = f64::from(dst_h) / f64::from(oriented_h.max(1));
                    let s = scale_w.max(scale_h);
                    (
                        ((f64::from(oriented_w) * s).round() as u32).max(dst_w),
                        ((f64::from(oriented_h) * s).round() as u32).max(dst_h),
                    )
                }
                FitMode::Contain => {
                    let scale_w = f64::from(dst_w) / f64::from(oriented_w.max(1));
                    let scale_h = f64::from(dst_h) / f64::from(oriented_h.max(1));
                    let s = scale_w.min(scale_h);
                    (
                        ((f64::from(oriented_w) * s).round() as u32).max(1),
                        ((f64::from(oriented_h) * s).round() as u32).max(1),
                    )
                }
                FitMode::Exact | FitMode::Pad => (dst_w, dst_h),
            };
            svg_raster_size = Some(raster_dims);
        } else if meta.format == InputFormat::Encodable(ResolvedFormat::Jpeg) {
            // Map target dimensions back to un-oriented JPEG grid if EXIF swaps axes
            let (raw_target_w, raw_target_h) = if apply_exif && matches!(meta.orientation, 5..=8) {
                (dst_h, dst_w)
            } else {
                (dst_w, dst_h)
            };

            // Request 2x target dimensions from IDCT scaler so Lanczos3 has rich high-frequency detail
            let nyquist_w = raw_target_w.saturating_mul(2);
            let nyquist_h = raw_target_h.saturating_mul(2);

            if nyquist_w <= meta.width / 2 && nyquist_h <= meta.height / 2 {
                let req_w = nyquist_w.clamp(1, u16::MAX as u32) as u16;
                let req_h = nyquist_h.clamp(1, u16::MAX as u32) as u16;
                idct_scale_hint = Some((req_w, req_h));
            }
        }
    } else if matches!(
        negotiated_format,
        ResolvedFormat::Blurhash | ResolvedFormat::Thumbhash
    ) && meta.format == InputFormat::Encodable(ResolvedFormat::Jpeg)
        && !req
            .ops
            .iter()
            .any(|op| matches!(op, Operation::Extract { .. }))
        && meta.width >= 64
        && meta.height >= 64
    {
        // Placeholders only need <= 32x32 (BlurHash) or <= 100x100 (ThumbHash), so shrink via IDCT!
        let dim = if negotiated_format == ResolvedFormat::Thumbhash {
            100
        } else {
            32
        };
        idct_scale_hint = Some((dim, dim));
    }

    // Estimate decoded source buffer size after IDCT scaling or direct SVG rasterization
    let decoded_pixels = if let Some((rw, rh)) = svg_raster_size {
        u64::from(rw) * u64::from(rh)
    } else if let Some((rw, rh)) = idct_scale_hint {
        // jpeg-decoder chooses 1/8, 1/4, or 1/2 >= (rw, rh); worst case is 2x requested hint
        let approx_w = (rw as u64 * 2).min(meta.width as u64);
        let approx_h = (rh as u64 * 2).min(meta.height as u64);
        approx_w * approx_h
    } else {
        (meta.width as u64) * (meta.height as u64)
    };

    let bpp = (meta.channels.max(1) as u64).min(4);
    let (decode_bpp, resize_bpp) =
        if meta.format.is_heif() || meta.format == InputFormat::Encodable(ResolvedFormat::Avif) {
            (HEIF_DECODE_BYTES_PER_PIXEL, 4)
        } else if meta.format == InputFormat::Jxl {
            #[cfg(feature = "jxl")]
            {
                (JXL_DECODE_BYTES_PER_PIXEL, 4)
            }
            #[cfg(not(feature = "jxl"))]
            {
                (bpp, bpp.max(3))
            }
        } else {
            (bpp, bpp.max(3))
        };
    let src_buf_bytes = if meta.frame_count > 1
        && matches!(
            negotiated_format,
            ResolvedFormat::Gif | ResolvedFormat::Webp
        ) {
        // Animated pipeline keeps 1 RGBA canvas + optional DisposePrevious backup (2 * src_w * src_h * 4).
        (meta.width as u64) * (meta.height as u64) * 8
    } else if let Some(stream) = png_stream_resize {
        // Streaming PNG decode allocates one scanline + compact horizontal/vertical f32 ring buffers.
        u64::from(meta.width) * decode_bpp + u64::from(stream.dst_w) * 160
    } else {
        decoded_pixels * decode_bpp
    };
    let dst_buf_bytes = post_first_op_pixels * resize_bpp;
    let max_extend_bytes = req
        .ops
        .iter()
        .filter_map(|op| match op {
            Operation::Extend { width, height, .. } => Some(
                u64::from(*width)
                    .saturating_mul(u64::from(*height))
                    .saturating_mul(4),
            ),
            _ => None,
        })
        .max()
        .unwrap_or(0);
    let dst_buf_bytes = dst_buf_bytes.max(max_extend_bytes);
    let max_overlay_bytes = req
        .ops
        .iter()
        .filter_map(|op| match op {
            Operation::WatermarkImage { scale, .. } => {
                let s = f64::from(scale.clamp(0.01, 1.0));
                let overlay_px = ((post_first_op_pixels as f64) * s * s).ceil() as u64;
                Some(overlay_px.saturating_mul(4))
            }
            _ => None,
        })
        .max()
        .unwrap_or(0);
    let png_quantize = req.png_quantize || (!req.lossless && req.quality.is_some_and(|q| q < 100));
    let quant_scratch = if negotiated_format == ResolvedFormat::Png && png_quantize {
        post_first_op_pixels
            .saturating_mul(2)
            .saturating_add(64 * 1024)
    } else {
        0
    };
    // Floor at 512 KiB, sum of source + destination + temporary resized watermark buffers
    let estimated_peak_bytes =
        (src_buf_bytes + dst_buf_bytes + max_overlay_bytes + quant_scratch).max(512 * 1024);

    let quality = req.quality.unwrap_or(default_quality).clamp(1, 100);
    let (bh_x, bh_y) = req.blurhash_components.unwrap_or((4, 3));
    let blurhash_components = (bh_x.clamp(1, 9), bh_y.clamp(1, 9));

    ExecutionPlan {
        idct_scale_hint,
        svg_raster_size,
        png_stream_resize,
        estimated_peak_bytes,
        apply_exif_before_ops: apply_exif,
        target_format: negotiated_format,
        quality,
        lossless: req.lossless,
        png_quantize,
        blurhash_components,
    }
}

pub fn estimate_resize_dims(
    src_w: u32,
    src_h: u32,
    width: Option<u32>,
    height: Option<u32>,
    scale: Option<f32>,
    enlarge: bool,
) -> (u32, u32) {
    if let Some(s) = scale {
        let s = if !enlarge { s.min(1.0) } else { s }.max(0.001);
        let w = ((src_w as f32 * s).round() as u32).max(1);
        let h = ((src_h as f32 * s).round() as u32).max(1);
        return (w, h);
    }

    let (mut tw, mut th) = match (width.filter(|&w| w > 0), height.filter(|&h| h > 0)) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => {
            let ratio = w as f64 / src_w.max(1) as f64;
            let h = ((src_h as f64 * ratio).round() as u32).max(1);
            (w, h)
        }
        (None, Some(h)) => {
            let ratio = h as f64 / src_h.max(1) as f64;
            let w = ((src_w as f64 * ratio).round() as u32).max(1);
            (w, h)
        }
        (None, None) => (src_w, src_h),
    };

    if !enlarge {
        if tw > src_w && height.is_none() {
            tw = src_w;
            th = src_h;
        } else {
            tw = tw.min(src_w);
            th = th.min(src_h);
        }
    }

    (tw.max(1), th.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ops::{FitMode, Gravity, OutputFormat};

    #[test]
    fn test_planner_idct_hint_and_exif_axis_swap() {
        let meta = ImageMetadata {
            width: 6000,
            height: 4000,
            format: InputFormat::Encodable(ResolvedFormat::Jpeg),
            channels: 3,
            has_alpha: false,
            orientation: 6, // 90° CW -> oriented is 4000x6000
            space: "srgb",
            png_interlaced: false,
            frame_count: 1,
        };
        let req = TransformRequest {
            ops: vec![Operation::Resize {
                width: Some(300),
                height: Some(200),
                scale: None,
                fit: FitMode::Cover,
                gravity: Gravity::Center,
                enlarge: false,
            }],
            output_format: OutputFormat::Jpeg,
            quality: Some(80),
            lossless: false,
            blurhash_components: None,
            strip_metadata: true,
            auto_orient: true,
            ..Default::default()
        };

        let plan = build_plan(&meta, &req, ResolvedFormat::Jpeg, 82);
        // Oriented target is 300x200 -> un-oriented JPEG grid target is 200x300 -> 2x Nyquist = (400, 600)
        assert_eq!(plan.idct_scale_hint, Some((400, 600)));
        assert!(plan.apply_exif_before_ops);
        assert!(plan.estimated_peak_bytes < 5 * 1024 * 1024);
    }

    #[test]
    fn test_planner_disables_idct_when_extract_is_first() {
        let meta = ImageMetadata {
            width: 6000,
            height: 4000,
            format: InputFormat::Encodable(ResolvedFormat::Jpeg),
            channels: 3,
            has_alpha: false,
            orientation: 1,
            space: "srgb",
            png_interlaced: false,
            frame_count: 1,
        };
        let req = TransformRequest {
            ops: vec![
                Operation::Extract {
                    left: 100,
                    top: 100,
                    width: 800,
                    height: 600,
                },
                Operation::Resize {
                    width: Some(200),
                    height: Some(150),
                    scale: None,
                    fit: FitMode::Cover,
                    gravity: Gravity::Center,
                    enlarge: false,
                },
            ],
            ..Default::default()
        };
        let plan = build_plan(&meta, &req, ResolvedFormat::Jpeg, 82);
        assert_eq!(plan.idct_scale_hint, None);
    }

    #[test]
    fn test_planner_uses_idct_hint_for_blurhash() {
        let meta = ImageMetadata {
            width: 4000,
            height: 3000,
            format: InputFormat::Encodable(ResolvedFormat::Jpeg),
            channels: 3,
            has_alpha: false,
            orientation: 1,
            space: "srgb",
            png_interlaced: false,
            frame_count: 1,
        };
        let req = TransformRequest {
            output_format: OutputFormat::Blurhash,
            ..Default::default()
        };
        let plan = build_plan(&meta, &req, ResolvedFormat::Blurhash, 82);
        assert_eq!(plan.idct_scale_hint, Some((32, 32)));
    }

    #[test]
    fn test_planner_png_streaming_checks_interlace_and_op_order() {
        let resize_req = TransformRequest {
            ops: vec![Operation::Resize {
                width: Some(400),
                height: Some(300),
                scale: None,
                fit: FitMode::Cover,
                gravity: Gravity::Center,
                enlarge: false,
            }],
            output_format: OutputFormat::Png,
            ..Default::default()
        };

        let non_interlaced = ImageMetadata {
            width: 6000,
            height: 4000,
            format: InputFormat::Encodable(ResolvedFormat::Png),
            channels: 4,
            has_alpha: true,
            orientation: 1,
            space: "srgb",
            png_interlaced: false,
            frame_count: 1,
        };
        let stream_plan = build_plan(&non_interlaced, &resize_req, ResolvedFormat::Png, 82);
        assert!(stream_plan.png_stream_resize.is_some());
        assert!(stream_plan.estimated_peak_bytes < 2 * 1024 * 1024);

        let interlaced = ImageMetadata {
            png_interlaced: true,
            ..non_interlaced.clone()
        };
        let adam7_plan = build_plan(&interlaced, &resize_req, ResolvedFormat::Png, 82);
        assert!(adam7_plan.png_stream_resize.is_none());
        assert!(adam7_plan.estimated_peak_bytes > 90 * 1024 * 1024);
    }

    #[test]
    fn test_planner_extend_watermark_quantize_and_resize_dims() {
        assert_eq!(
            estimate_resize_dims(400, 200, None, None, Some(2.0), false),
            (400, 200)
        );
        assert_eq!(
            estimate_resize_dims(400, 200, None, None, Some(2.0), true),
            (800, 400)
        );
        assert_eq!(
            estimate_resize_dims(400, 200, Some(200), None, None, false),
            (200, 100)
        );
        assert_eq!(
            estimate_resize_dims(400, 200, None, Some(100), None, false),
            (200, 100)
        );
        assert_eq!(
            estimate_resize_dims(400, 200, Some(800), None, None, false),
            (400, 200)
        );
        assert_eq!(
            estimate_resize_dims(400, 200, None, None, None, false),
            (400, 200)
        );

        let meta = ImageMetadata {
            width: 800,
            height: 600,
            format: InputFormat::Encodable(ResolvedFormat::Png),
            channels: 4,
            has_alpha: true,
            orientation: 1,
            space: "srgb",
            png_interlaced: false,
            frame_count: 1,
        };
        let req = TransformRequest {
            ops: vec![
                Operation::Extend {
                    width: 1000,
                    height: 800,
                    gravity: Gravity::Center,
                    background: [0, 0, 0, 255],
                },
                Operation::WatermarkImage {
                    source: "badge.png".into(),
                    opacity: 0.5,
                    gravity: Gravity::SouthEast,
                    scale: 0.25,
                    x_offset: 0,
                    y_offset: 0,
                    x_offset_pct: 0.0,
                    y_offset_pct: 0.0,
                },
            ],
            output_format: OutputFormat::Png,
            quality: Some(80),
            blurhash_components: Some((12, 0)),
            ..Default::default()
        };
        let plan = build_plan(&meta, &req, ResolvedFormat::Png, 82);
        assert!(plan.png_quantize);
        assert_eq!(plan.blurhash_components, (9, 1));
        assert!(plan.estimated_peak_bytes > 1000 * 800 * 4);
    }
}
