#[cfg(not(target_arch = "wasm32"))]
pub mod animation;
#[cfg(not(target_arch = "wasm32"))]
pub mod avif;
pub mod buffer;
pub mod color;
pub mod decode;
pub mod encode;
pub mod filter;
#[cfg(feature = "jxl")]
pub mod jxl;
pub mod ops;
pub mod planner;
pub mod png_stream;
pub mod resize;
pub mod smartcrop;
#[cfg(feature = "svg")]
pub mod svg;
pub mod watermark;

#[cfg(not(target_arch = "wasm32"))]
use crate::config::AppConfig;
#[cfg(not(target_arch = "wasm32"))]
use crate::engine::decode::sniff_header;
use crate::engine::decode::{ImageMetadata, InputFormat, decode_pixels};
use crate::engine::encode::encode_buffer_with_plan_options;
use crate::engine::ops::{Operation, OutputFormat, ResolvedFormat, TransformRequest};
#[cfg(not(target_arch = "wasm32"))]
use crate::engine::planner::build_plan;
use crate::error::AppError;
use bytes::Bytes;
use std::collections::HashMap;
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::time::{Duration, Instant};
#[cfg(not(target_arch = "wasm32"))]
use tokio::sync::Semaphore;

/// Pre-resolved watermark overlays keyed by `Operation::WatermarkImage::source`.
pub type OverlayMap = HashMap<String, Arc<buffer::PixelBuffer>>;

/// Granularity for the byte-weighted pixel memory semaphore: 1 permit = 64 KiB of live pixel buffers.
/// Using 64 KiB chunks allows up to 256 TiB budgets inside Tokio's `u32` `acquire_many` permit API!
#[cfg(not(target_arch = "wasm32"))]
const PERMIT_UNIT_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone)]
pub struct TransformOutput {
    pub bytes: Bytes,
    pub format: ResolvedFormat,
    pub width: u32,
    pub height: u32,
}

#[cfg(feature = "svg")]
pub type SvgFontDb = Arc<resvg::usvg::fontdb::Database>;
#[cfg(not(feature = "svg"))]
#[derive(Debug, Clone, Default)]
pub struct SvgFontDb;

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone)]
pub struct ImageEngine {
    max_src_dimension: u32,
    max_src_pixels: u64,
    max_animation_frames: u32,
    max_animation_pixels: u64,
    animation_timeout: Duration,
    pixel_budget_bytes: u64,
    default_quality: u8,
    queue_timeout: Duration,
    pipeline_semaphore: Arc<Semaphore>,
    worker_semaphore: Arc<Semaphore>,
    memory_semaphore: Arc<Semaphore>,
    total_memory_permits: u32,
    svg_fonts: SvgFontDb,
}

#[cfg(not(target_arch = "wasm32"))]
impl ImageEngine {
    pub fn new(cfg: &AppConfig) -> Self {
        let workers = cfg.workers.max(1);
        let total_memory_permits =
            (cfg.pixel_budget_bytes / PERMIT_UNIT_BYTES).clamp(16, u32::MAX as u64 / 2) as u32;

        #[cfg(feature = "svg")]
        let svg_fonts = svg::load_font_database(cfg.svg_fonts_dir.as_deref());
        #[cfg(not(feature = "svg"))]
        let svg_fonts = SvgFontDb;

        Self {
            max_src_dimension: cfg.max_src_dimension,
            max_src_pixels: cfg.max_src_pixels,
            max_animation_frames: cfg.max_animation_frames,
            max_animation_pixels: cfg.max_animation_pixels,
            animation_timeout: Duration::from_millis(cfg.animation_timeout_ms.max(100)),
            pixel_budget_bytes: cfg.pixel_budget_bytes,
            default_quality: cfg.default_quality,
            queue_timeout: Duration::from_millis(cfg.queue_timeout_ms.max(100)),
            pipeline_semaphore: Arc::new(Semaphore::new(workers + 1)),
            worker_semaphore: Arc::new(Semaphore::new(workers)),
            memory_semaphore: Arc::new(Semaphore::new(total_memory_permits as usize)),
            total_memory_permits,
            svg_fonts,
        }
    }

    pub async fn acquire_pipeline_slot(
        &self,
    ) -> Result<tokio::sync::OwnedSemaphorePermit, AppError> {
        tokio::time::timeout(
            self.queue_timeout,
            self.pipeline_semaphore.clone().acquire_owned(),
        )
        .await
        .map_err(|_| AppError::Overloaded("timed out waiting for pipeline admission slot".into()))?
        .map_err(|_| AppError::Internal("pipeline semaphore closed".into()))
    }

    pub fn active_memory_budget_used_bytes(&self) -> u64 {
        let avail = self.memory_semaphore.available_permits() as u64;
        let total = self.total_memory_permits as u64;
        total.saturating_sub(avail) * PERMIT_UNIT_BYTES
    }

    pub fn available_workers(&self) -> usize {
        self.worker_semaphore.available_permits()
    }

    /// Header-only inspection (< 50 microseconds, zero bitmap decode).
    pub fn inspect(&self, src_bytes: &[u8]) -> Result<ImageMetadata, AppError> {
        sniff_header(src_bytes, self.max_src_dimension, self.max_src_pixels)
    }

    /// Resolves `OutputFormat::Auto` based on negotiated preference or original source format.
    pub fn resolve_output_format(
        requested: OutputFormat,
        preferred_auto: Option<ResolvedFormat>,
        source_format: ResolvedFormat,
    ) -> ResolvedFormat {
        resolve_target_format(requested, preferred_auto, source_format)
    }

    /// Executes the full zero-waste pipeline under both CPU worker & byte-weighted pixel RAM admission control.
    pub async fn execute(
        &self,
        src_bytes: Bytes,
        req: TransformRequest,
        preferred_auto_format: Option<ResolvedFormat>,
    ) -> Result<TransformOutput, AppError> {
        self.execute_with_overlays(src_bytes, req, preferred_auto_format, OverlayMap::new())
            .await
    }

    /// Executes the pipeline with pre-resolved L1-cached watermark image overlays.
    pub async fn execute_with_overlays(
        &self,
        src_bytes: Bytes,
        req: TransformRequest,
        preferred_auto_format: Option<ResolvedFormat>,
        overlays: OverlayMap,
    ) -> Result<TransformOutput, AppError> {
        let start = Instant::now();
        let meta = self.inspect(&src_bytes)?;
        let is_animated = meta.frame_count > 1;
        let target_format = if is_animated {
            animation::resolve_animated_output_format(
                req.output_format,
                preferred_auto_format,
                meta.format.default_output(),
            )
        } else {
            Self::resolve_output_format(
                req.output_format,
                preferred_auto_format,
                meta.format.default_output(),
            )
        };
        let run_animated =
            is_animated && matches!(target_format, ResolvedFormat::Gif | ResolvedFormat::Webp);
        if run_animated {
            animation::check_animation_limits(
                &meta,
                self.max_animation_frames,
                self.max_animation_pixels,
            )?;
        }

        // Fast-path passthrough: if zero ops, same format, no forced quality/lossless re-encode, and orientation==1
        if req.ops.is_empty()
            && meta.format == InputFormat::Encodable(target_format)
            && req.quality.is_none()
            && !req.lossless
            && (!req.auto_orient || meta.orientation <= 1)
            && !req.strip_metadata
        {
            return Ok(TransformOutput {
                bytes: src_bytes,
                format: target_format,
                width: meta.width,
                height: meta.height,
            });
        }

        let plan = build_plan(&meta, &req, target_format, self.default_quality);

        // Compute byte-weighted permits needed (capped at total pool capacity so a valid large image can run solo)
        let needed_permits = ((plan.estimated_peak_bytes.div_ceil(PERMIT_UNIT_BYTES)) as u32)
            .clamp(1, self.total_memory_permits);

        let _mem_permit = tokio::time::timeout(
            self.queue_timeout,
            self.memory_semaphore.acquire_many(needed_permits),
        )
        .await
        .map_err(|_| {
            metrics::counter!("vixel_overloaded_total", "reason" => "pixel_memory_budget")
                .increment(1);
            AppError::Overloaded(format!(
                "timed out waiting for {} KiB pixel memory permit",
                (needed_permits as u64 * PERMIT_UNIT_BYTES) / 1024
            ))
        })?
        .map_err(|_| AppError::Internal("memory semaphore closed".into()))?;

        let _cpu_permit = tokio::time::timeout(self.queue_timeout, self.worker_semaphore.acquire())
            .await
            .map_err(|_| {
                metrics::counter!("vixel_overloaded_total", "reason" => "worker_queue")
                    .increment(1);
                AppError::Overloaded("timed out waiting for CPU worker slot".into())
            })?
            .map_err(|_| AppError::Internal("worker semaphore closed".into()))?;

        let max_alloc = self.pixel_budget_bytes;
        let svg_fonts = self.svg_fonts.clone();
        let anim_timeout = self.animation_timeout;
        let out = tokio::task::spawn_blocking(move || {
            if run_animated {
                animation::process_animated(
                    &src_bytes,
                    &meta,
                    &req,
                    &plan,
                    max_alloc,
                    &overlays,
                    anim_timeout,
                )
            } else {
                run_pipeline_sync_with_overlays(
                    &src_bytes,
                    &meta,
                    &req,
                    &plan,
                    max_alloc,
                    &overlays,
                    Some(&svg_fonts),
                )
            }
        })
        .await
        .map_err(|e| AppError::Internal(format!("worker task panicked: {e}")))??;

        metrics::histogram!(
            "vixel_transform_duration_seconds",
            "format" => out.format.as_str()
        )
        .record(start.elapsed().as_secs_f64());

        Ok(out)
    }

    /// Synchronous entrypoint for the CLI (`vixel img process`) and Criterion benchmarks.
    pub fn execute_sync(
        &self,
        src_bytes: &[u8],
        req: &TransformRequest,
        preferred_auto_format: Option<ResolvedFormat>,
    ) -> Result<TransformOutput, AppError> {
        let meta = self.inspect(src_bytes)?;
        let is_animated = meta.frame_count > 1;
        let target_format = if is_animated {
            animation::resolve_animated_output_format(
                req.output_format,
                preferred_auto_format,
                meta.format.default_output(),
            )
        } else {
            Self::resolve_output_format(
                req.output_format,
                preferred_auto_format,
                meta.format.default_output(),
            )
        };
        let run_animated =
            is_animated && matches!(target_format, ResolvedFormat::Gif | ResolvedFormat::Webp);
        if run_animated {
            animation::check_animation_limits(
                &meta,
                self.max_animation_frames,
                self.max_animation_pixels,
            )?;
        }
        let mut overlays = OverlayMap::new();
        for op in &req.ops {
            if let Operation::WatermarkImage { source, .. } = op
                && !overlays.contains_key(source)
            {
                let ov = if source.starts_with("data:") {
                    watermark::decode_data_uri_overlay(
                        source,
                        self.max_src_dimension,
                        self.max_src_pixels,
                        self.pixel_budget_bytes,
                    )?
                } else {
                    let bytes = std::fs::read(source).map_err(|e| {
                        AppError::BadRequest(format!(
                            "failed to read watermark image '{source}': {e}"
                        ))
                    })?;
                    watermark::decode_overlay_bytes(
                        &bytes,
                        self.max_src_dimension,
                        self.max_src_pixels,
                        self.pixel_budget_bytes,
                    )?
                };
                overlays.insert(source.clone(), Arc::new(ov));
            }
        }
        let plan = build_plan(&meta, req, target_format, self.default_quality);
        if run_animated {
            return animation::process_animated(
                src_bytes,
                &meta,
                req,
                &plan,
                self.pixel_budget_bytes,
                &overlays,
                self.animation_timeout,
            );
        }
        run_pipeline_sync_with_overlays(
            src_bytes,
            &meta,
            req,
            &plan,
            self.pixel_budget_bytes,
            &overlays,
            Some(&self.svg_fonts),
        )
    }
}

pub(crate) fn resolve_target_format(
    requested: OutputFormat,
    preferred_auto: Option<ResolvedFormat>,
    source_format: ResolvedFormat,
) -> ResolvedFormat {
    match requested {
        OutputFormat::Auto => preferred_auto.unwrap_or(source_format),
        OutputFormat::Jpeg => ResolvedFormat::Jpeg,
        OutputFormat::Png => ResolvedFormat::Png,
        OutputFormat::Webp => ResolvedFormat::Webp,
        OutputFormat::Avif => ResolvedFormat::Avif,
        OutputFormat::Gif => ResolvedFormat::Gif,
        OutputFormat::Tiff => ResolvedFormat::Tiff,
        OutputFormat::Blurhash => ResolvedFormat::Blurhash,
        OutputFormat::Thumbhash => ResolvedFormat::Thumbhash,
    }
}

#[cfg(feature = "svg")]
fn decode_svg_pixels(
    src_bytes: &[u8],
    target_size: Option<(u32, u32)>,
    max_alloc_bytes: u64,
    svg_fonts: Option<&SvgFontDb>,
) -> Result<buffer::PixelBuffer, AppError> {
    svg::rasterize_svg(src_bytes, target_size, max_alloc_bytes, svg_fonts)
}

#[cfg(not(feature = "svg"))]
fn decode_svg_pixels(
    _src_bytes: &[u8],
    _target_size: Option<(u32, u32)>,
    _max_alloc_bytes: u64,
    _svg_fonts: Option<&SvgFontDb>,
) -> Result<buffer::PixelBuffer, AppError> {
    Err(AppError::UnsupportedFormat(
        "SVG support is disabled in this build".into(),
    ))
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn run_pipeline_pixels(
    src_bytes: &[u8],
    meta: &ImageMetadata,
    req: &TransformRequest,
    plan: &planner::ExecutionPlan,
    max_alloc_bytes: u64,
) -> Result<buffer::PixelBuffer, AppError> {
    let empty = OverlayMap::new();
    run_pipeline_pixels_with_overlays(src_bytes, meta, req, plan, max_alloc_bytes, &empty, None)
}

pub(crate) fn run_pipeline_pixels_with_overlays(
    src_bytes: &[u8],
    meta: &ImageMetadata,
    req: &TransformRequest,
    plan: &planner::ExecutionPlan,
    max_alloc_bytes: u64,
    overlays: &OverlayMap,
    svg_fonts: Option<&SvgFontDb>,
) -> Result<buffer::PixelBuffer, AppError> {
    let mut stream_consumed_first_resize = false;
    let mut buf = if meta.format == InputFormat::Svg {
        decode_svg_pixels(src_bytes, plan.svg_raster_size, max_alloc_bytes, svg_fonts)?
    } else if let Some(stream_plan) = plan.png_stream_resize {
        if let Some(resized) = png_stream::decode_and_resize_png_streaming(
            src_bytes,
            meta,
            stream_plan,
            max_alloc_bytes,
        )? {
            stream_consumed_first_resize = true;
            resized
        } else {
            decode_pixels(src_bytes, meta, plan.idct_scale_hint, max_alloc_bytes)?
        }
    } else {
        decode_pixels(src_bytes, meta, plan.idct_scale_hint, max_alloc_bytes)?
    };

    if plan.apply_exif_before_ops {
        buf = filter::apply_exif_orientation(buf, meta.orientation);
    }

    let mut pending_stream_resize = stream_consumed_first_resize;
    for op in &req.ops {
        if pending_stream_resize {
            if matches!(op, Operation::AutoRotate) && (req.auto_orient || meta.orientation <= 1) {
                continue;
            }
            if matches!(op, Operation::Resize { .. }) {
                pending_stream_resize = false;
                continue;
            }
        }
        buf = match op {
            Operation::AutoRotate => {
                // Already applied via plan.apply_exif_before_ops if auto_orient was true;
                // apply now only if auto_orient was false on the request
                if !req.auto_orient && meta.orientation > 1 {
                    filter::apply_exif_orientation(buf, meta.orientation)
                } else {
                    buf
                }
            }
            Operation::Extract {
                left,
                top,
                width,
                height,
            } => filter::execute_extract(&buf, *left, *top, *width, *height)?,
            Operation::Trim { threshold, color } => filter::execute_trim(&buf, *threshold, *color)?,
            Operation::Extend {
                width,
                height,
                gravity,
                background,
            } => filter::execute_extend(&buf, *width, *height, *gravity, *background),
            Operation::Resize {
                width,
                height,
                scale,
                fit,
                gravity,
                enlarge,
            } => resize::execute_resize_with_background(
                buf,
                *width,
                *height,
                *scale,
                *fit,
                *gravity,
                *enlarge,
                req.background,
            )?,
            Operation::Rotate { angle } => filter::execute_rotate(buf, *angle),
            Operation::FlipHorizontal => {
                filter::flip_horizontal_inplace(&mut buf);
                buf
            }
            Operation::FlipVertical => {
                filter::flip_vertical_inplace(&mut buf);
                buf
            }
            Operation::Blur { sigma } => filter::gaussian_blur(buf, *sigma),
            Operation::Sharpen { sigma } => filter::sharpen(buf, *sigma),
            Operation::Grayscale => filter::grayscale(buf),
            Operation::WatermarkText {
                text,
                opacity,
                gravity,
                scale,
                color,
            } => {
                watermark::apply_text_watermark(&mut buf, text, *opacity, *gravity, *scale, *color);
                buf
            }
            Operation::WatermarkImage {
                source,
                opacity,
                gravity,
                scale,
                x_offset,
                y_offset,
                x_offset_pct,
                y_offset_pct,
            } => {
                let ov_cow = if let Some(cached) = overlays.get(source) {
                    std::borrow::Cow::Borrowed(cached.as_ref())
                } else if source.starts_with("data:") {
                    std::borrow::Cow::Owned(watermark::decode_data_uri_overlay(
                        source,
                        8192,
                        16_000_000,
                        max_alloc_bytes,
                    )?)
                } else {
                    return Err(AppError::BadRequest(format!(
                        "unresolved watermark image source '{source}'"
                    )));
                };
                watermark::apply_image_watermark(
                    &mut buf,
                    &ov_cow,
                    *opacity,
                    *gravity,
                    *scale,
                    *x_offset,
                    *y_offset,
                    *x_offset_pct,
                    *y_offset_pct,
                )?;
                buf
            }
        };
    }

    if let Some(bg) = req.background {
        filter::flatten_alpha_background(&mut buf, bg);
    }

    Ok(buf)
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn run_pipeline_sync(
    src_bytes: &[u8],
    meta: &ImageMetadata,
    req: &TransformRequest,
    plan: &planner::ExecutionPlan,
    max_alloc_bytes: u64,
) -> Result<TransformOutput, AppError> {
    let empty = OverlayMap::new();
    run_pipeline_sync_with_overlays(src_bytes, meta, req, plan, max_alloc_bytes, &empty, None)
}

pub(crate) fn run_pipeline_sync_with_overlays(
    src_bytes: &[u8],
    meta: &ImageMetadata,
    req: &TransformRequest,
    plan: &planner::ExecutionPlan,
    max_alloc_bytes: u64,
    overlays: &OverlayMap,
    svg_fonts: Option<&SvgFontDb>,
) -> Result<TransformOutput, AppError> {
    let buf = run_pipeline_pixels_with_overlays(
        src_bytes,
        meta,
        req,
        plan,
        max_alloc_bytes,
        overlays,
        svg_fonts,
    )?;
    let final_w = buf.width;
    let final_h = buf.height;

    let preserved_meta = if !req.strip_metadata {
        let src_meta = match meta.format {
            InputFormat::Encodable(fmt) => color::inspect_color_and_metadata(src_bytes, fmt, true),
            InputFormat::Heic | InputFormat::Heif => {
                color::inspect_heif_color_and_metadata(src_bytes, true)
            }
            InputFormat::Svg | InputFormat::Jxl => color::SourceColorAndMetadata {
                space: "srgb",
                ..Default::default()
            },
        };
        let converted_to_srgb = !matches!(meta.space, "srgb" | "b-w");
        let orientation_applied = plan.apply_exif_before_ops
            || (meta.orientation > 1
                && req.ops.iter().any(|op| matches!(op, Operation::AutoRotate)));
        Some(color::prepare_preserved_metadata(
            &src_meta,
            converted_to_srgb,
            orientation_applied,
        ))
    } else {
        None
    };

    let encoded = encode_with_budget_and_quality(buf, req, plan, preserved_meta.as_ref())?;

    Ok(TransformOutput {
        bytes: encoded,
        format: plan.target_format,
        width: final_w,
        height: final_h,
    })
}

fn is_lossy_adjustable(format: ResolvedFormat, lossless: bool, png_quantize: bool) -> bool {
    match format {
        ResolvedFormat::Jpeg | ResolvedFormat::Avif => true,
        ResolvedFormat::Webp => !lossless,
        ResolvedFormat::Png => !lossless && png_quantize,
        _ => false,
    }
}

fn encode_with_budget_and_quality(
    buf: buffer::PixelBuffer,
    req: &TransformRequest,
    plan: &planner::ExecutionPlan,
    metadata: Option<&color::EncodeMetadata>,
) -> Result<Bytes, AppError> {
    let adjustable = is_lossy_adjustable(plan.target_format, plan.lossless, plan.png_quantize);
    if !adjustable || (req.max_bytes.is_none() && req.auto_quality.is_none()) {
        return encode_buffer_with_plan_options(
            buf,
            plan.target_format,
            plan.quality,
            plan.lossless,
            plan.png_quantize,
            plan.blurhash_components,
            metadata,
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    let deadline = Some(Instant::now() + Duration::from_secs(5));
    #[cfg(target_arch = "wasm32")]
    let deadline: Option<()> = None;

    let deadline_reached = |dl: Option<_>| -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(d) = dl {
            return Instant::now() >= d;
        }
        #[cfg(target_arch = "wasm32")]
        let _ = dl;
        false
    };

    let mut best_q = plan.quality;
    let mut best_bytes = encode_buffer_with_plan_options(
        buf.clone(),
        plan.target_format,
        best_q,
        plan.lossless,
        plan.png_quantize,
        plan.blurhash_components,
        metadata,
    )?;

    if let Some(target_ssim) = req.auto_quality {
        let target_ssim = target_ssim.clamp(0.75, 0.99);
        let mut lo = 30u8;
        let mut hi = best_q.max(30);
        for _ in 0..4 {
            if lo >= hi || deadline_reached(deadline) {
                break;
            }
            let mid = lo + (hi - lo) / 2;
            let cand = encode_buffer_with_plan_options(
                buf.clone(),
                plan.target_format,
                mid,
                plan.lossless,
                plan.png_quantize,
                plan.blurhash_components,
                metadata,
            )?;
            let ssim = estimate_encoded_luma_ssim(&buf, &cand).unwrap_or(1.0);
            if ssim >= target_ssim {
                best_bytes = cand;
                best_q = mid;
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
    }

    if let Some(max_bytes) = req.max_bytes
        && best_bytes.len() > max_bytes
    {
        let mut lo = 10u8;
        let mut hi = best_q.saturating_sub(1).max(lo);
        let mut smallest_bytes = best_bytes;
        let mut best_fit: Option<Bytes> = None;

        // Up to 4 additional passes (<= 5 total with initial encode)
        for _ in 0..4 {
            if lo > hi || deadline_reached(deadline) {
                break;
            }
            let mid = lo + (hi - lo) / 2;
            let cand = encode_buffer_with_plan_options(
                buf.clone(),
                plan.target_format,
                mid,
                plan.lossless,
                plan.png_quantize,
                plan.blurhash_components,
                metadata,
            )?;
            if cand.len() < smallest_bytes.len() {
                smallest_bytes = cand.clone();
            }
            if cand.len() <= max_bytes {
                best_fit = Some(cand);
                if mid == hi {
                    break;
                }
                lo = mid + 1;
            } else {
                if mid == lo {
                    break;
                }
                hi = mid - 1;
            }
        }
        return Ok(best_fit.unwrap_or(smallest_bytes));
    }

    Ok(best_bytes)
}

fn estimate_encoded_luma_ssim(src: &buffer::PixelBuffer, encoded: &[u8]) -> Option<f32> {
    let dec = image::load_from_memory(encoded).ok()?.to_luma8();
    if dec.width() != src.width || dec.height() != src.height {
        return None;
    }
    let bpp = src.layout.bytes_per_pixel();
    let n = (src.width as usize).saturating_mul(src.height as usize);
    if n == 0 {
        return Some(1.0);
    }
    let step = (n / 4096).max(1);
    let mut sum_x = 0.0f64;
    let mut sum_y = 0.0f64;
    let mut sum_xx = 0.0f64;
    let mut sum_yy = 0.0f64;
    let mut sum_xy = 0.0f64;
    let mut count = 0.0f64;

    let dec_raw = dec.as_raw();
    for i in (0..n).step_by(step) {
        let off = i * bpp;
        let x = match src.layout {
            buffer::ChannelLayout::L8 | buffer::ChannelLayout::La8 => f64::from(src.data[off]),
            buffer::ChannelLayout::Rgb8 | buffer::ChannelLayout::Rgba8 => {
                0.299 * f64::from(src.data[off])
                    + 0.587 * f64::from(src.data[off + 1])
                    + 0.114 * f64::from(src.data[off + 2])
            }
        };
        let y = f64::from(dec_raw[i]);
        sum_x += x;
        sum_y += y;
        sum_xx += x * x;
        sum_yy += y * y;
        sum_xy += x * y;
        count += 1.0;
    }

    let ux = sum_x / count;
    let uy = sum_y / count;
    let vx = (sum_xx / count - ux * ux).max(0.0);
    let vy = (sum_yy / count - uy * uy).max(0.0);
    let cxy = sum_xy / count - ux * uy;
    let c1 = (0.01f64 * 255.0).powi(2);
    let c2 = (0.03f64 * 255.0).powi(2);
    let ssim =
        ((2.0 * ux * uy + c1) * (2.0 * cxy + c2)) / ((ux * ux + uy * uy + c1) * (vx + vy + c2));
    Some(ssim.clamp(0.0, 1.0) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cgroup::SystemResources;

    #[test]
    fn max_bytes_and_auto_quality_converge_within_budget() {
        let mut data = vec![0u8; 256 * 256 * 3];
        for (i, px) in data.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            px[0] = ((i * 13) % 251) as u8;
            px[1] = ((i * 29) % 251) as u8;
            px[2] = ((i * 47) % 251) as u8;
        }
        let mut png_bytes = Vec::new();
        use image::ImageEncoder as _;
        image::codecs::png::PngEncoder::new(&mut png_bytes)
            .write_image(&data, 256, 256, image::ExtendedColorType::Rgb8)
            .unwrap();

        let sys = SystemResources::detect();
        let cfg = AppConfig::auto_tuned(&sys);
        let engine = ImageEngine::new(&cfg);

        // Tight max_bytes budget for JPEG (q95 is ~40 KB; binary search converges <= 25 KB)
        let req = TransformRequest {
            output_format: OutputFormat::Jpeg,
            quality: Some(95),
            max_bytes: Some(25_000),
            ..Default::default()
        };
        let out = engine.execute_sync(&png_bytes, &req, None).unwrap();
        assert!(
            out.bytes.len() <= 25_000,
            "expected <= 25000 bytes, got {}",
            out.bytes.len()
        );

        // Perceptual auto_quality targeting
        let aq_req = TransformRequest {
            output_format: OutputFormat::Jpeg,
            quality: Some(95),
            auto_quality: Some(0.92),
            ..Default::default()
        };
        let aq_out = engine.execute_sync(&png_bytes, &aq_req, None).unwrap();
        assert!(!aq_out.bytes.is_empty());

        // Exercise WatermarkImage (data URI), Extend, and WebP max_bytes convergence
        let mut badge_png = Vec::new();
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            8,
            8,
            image::Rgba([200, 100, 50, 200]),
        ))
        .write_to(
            &mut std::io::Cursor::new(&mut badge_png),
            image::ImageFormat::Png,
        )
        .unwrap();
        use base64::Engine as _;
        let badge_uri = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&badge_png)
        );
        let complex_req = TransformRequest {
            ops: vec![
                Operation::AutoRotate,
                Operation::Extend {
                    width: 140,
                    height: 140,
                    gravity: crate::engine::ops::Gravity::Center,
                    background: [10, 20, 30, 255],
                },
                Operation::WatermarkImage {
                    source: badge_uri,
                    opacity: 0.7,
                    gravity: crate::engine::ops::Gravity::SouthEast,
                    scale: 0.2,
                    x_offset: 4,
                    y_offset: 4,
                    x_offset_pct: 0.0,
                    y_offset_pct: 0.0,
                },
            ],
            output_format: OutputFormat::Webp,
            max_bytes: Some(12000),
            ..Default::default()
        };
        let complex_out = engine.execute_sync(&png_bytes, &complex_req, None).unwrap();
        assert_eq!(complex_out.format, ResolvedFormat::Webp);
        assert!(!complex_out.bytes.is_empty());

        // Exercise remaining pipeline ops (Extract, Trim, Rotate, Flips, Blur, Sharpen, Grayscale, WatermarkText)
        let _ = engine.available_workers();
        assert_eq!(engine.active_memory_budget_used_bytes(), 0);
        assert_eq!(
            ImageEngine::resolve_output_format(
                OutputFormat::Auto,
                Some(ResolvedFormat::Avif),
                ResolvedFormat::Jpeg,
            ),
            ResolvedFormat::Avif
        );
        let ops_req = TransformRequest {
            ops: vec![
                Operation::AutoRotate,
                Operation::Extract {
                    left: 8,
                    top: 8,
                    width: 64,
                    height: 64,
                },
                Operation::Trim {
                    threshold: 5,
                    color: None,
                },
                Operation::Rotate {
                    angle: crate::engine::ops::Rotation::Deg90,
                },
                Operation::FlipHorizontal,
                Operation::FlipVertical,
                Operation::Blur { sigma: 1.0 },
                Operation::Sharpen { sigma: 1.0 },
                Operation::Grayscale,
                Operation::WatermarkText {
                    text: "TEST".into(),
                    opacity: 0.5,
                    gravity: crate::engine::ops::Gravity::Center,
                    scale: 0.2,
                    color: [255, 255, 255],
                },
            ],
            auto_orient: false,
            output_format: OutputFormat::Png,
            png_quantize: true,
            ..Default::default()
        };
        let ops_out = engine.execute_sync(&png_bytes, &ops_req, None).unwrap();
        assert_eq!(ops_out.format, ResolvedFormat::Png);

        let bh_req = TransformRequest {
            output_format: OutputFormat::Blurhash,
            ..Default::default()
        };
        assert_eq!(
            engine
                .execute_sync(&png_bytes, &bh_req, None)
                .unwrap()
                .format,
            ResolvedFormat::Blurhash
        );
        let th_req = TransformRequest {
            output_format: OutputFormat::Thumbhash,
            ..Default::default()
        };
        assert_eq!(
            engine
                .execute_sync(&png_bytes, &th_req, None)
                .unwrap()
                .format,
            ResolvedFormat::Thumbhash
        );
    }

    #[tokio::test]
    async fn engine_async_execute_handles_svg_and_raster() {
        let sys = SystemResources::detect();
        let cfg = AppConfig::auto_tuned(&sys);
        let engine = ImageEngine::new(&cfg);
        let svg = Bytes::from_static(
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><rect width="20" height="20" fill="blue"/></svg>"#,
        );
        let req = TransformRequest {
            ops: vec![Operation::Resize {
                width: Some(10),
                height: Some(10),
                scale: None,
                fit: crate::engine::ops::FitMode::Contain,
                gravity: crate::engine::ops::Gravity::Center,
                enlarge: false,
            }],
            output_format: OutputFormat::Png,
            ..Default::default()
        };
        let out = engine.execute(svg, req, None).await.unwrap();
        assert_eq!(
            (out.width, out.height, out.format),
            (10, 10, ResolvedFormat::Png)
        );

        // Async animated GIF execution through ImageEngine::execute
        let mut gif_bytes = Vec::new();
        {
            let mut enc = gif::Encoder::new(&mut gif_bytes, 12, 12, &[]).unwrap();
            for _ in 0..2 {
                let mut px = vec![120u8; 12 * 12 * 4];
                let mut f = gif::Frame::from_rgba_speed(12, 12, &mut px, 10);
                f.delay = 5;
                enc.write_frame(&f).unwrap();
            }
        }
        let anim_req = TransformRequest {
            output_format: OutputFormat::Gif,
            ..Default::default()
        };
        let anim_out = engine
            .execute(Bytes::from(gif_bytes), anim_req, None)
            .await
            .unwrap();
        assert_eq!(anim_out.format, ResolvedFormat::Gif);

        // WebP auto_quality + quantized PNG max_bytes + strip_metadata=false
        let mut raw_png = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(64, 64, |x, y| {
            image::Rgb([(x * 4) as u8, (y * 4) as u8, ((x + y) * 2) as u8])
        }))
        .write_to(
            &mut std::io::Cursor::new(&mut raw_png),
            image::ImageFormat::Png,
        )
        .unwrap();

        let webp_aq = TransformRequest {
            output_format: OutputFormat::Webp,
            quality: Some(90),
            auto_quality: Some(0.90),
            strip_metadata: false,
            ..Default::default()
        };
        assert!(
            !engine
                .execute_sync(&raw_png, &webp_aq, None)
                .unwrap()
                .bytes
                .is_empty()
        );

        let png_mb = TransformRequest {
            output_format: OutputFormat::Png,
            png_quantize: true,
            max_bytes: Some(4096),
            ..Default::default()
        };
        assert!(
            engine
                .execute_sync(&raw_png, &png_mb, None)
                .unwrap()
                .bytes
                .len()
                <= 4096
        );

        let avif_mb = TransformRequest {
            output_format: OutputFormat::Avif,
            max_bytes: Some(8192),
            ..Default::default()
        };
        assert!(
            !engine
                .execute_sync(&raw_png, &avif_mb, None)
                .unwrap()
                .bytes
                .is_empty()
        );

        // Zero-op passthrough fast path
        let passthrough_req = TransformRequest {
            strip_metadata: false,
            ..Default::default()
        };
        let pt = engine
            .execute(Bytes::from(raw_png.clone()), passthrough_req, None)
            .await
            .unwrap();
        assert_eq!(pt.bytes.as_ref(), raw_png.as_slice());

        // Pre-resolved watermark overlay + unresolved overlay error
        let mut overlays = OverlayMap::new();
        overlays.insert(
            "ov1".into(),
            std::sync::Arc::new(buffer::PixelBuffer::new(
                4,
                4,
                buffer::ChannelLayout::Rgba8,
                vec![255u8; 64],
            )),
        );
        let ov_req = TransformRequest {
            ops: vec![Operation::WatermarkImage {
                source: "ov1".into(),
                opacity: 0.5,
                gravity: crate::engine::ops::Gravity::Center,
                scale: 0.25,
                x_offset: 0,
                y_offset: 0,
                x_offset_pct: 0.0,
                y_offset_pct: 0.0,
            }],
            output_format: OutputFormat::Png,
            ..Default::default()
        };
        assert!(
            engine
                .execute_with_overlays(Bytes::from(raw_png.clone()), ov_req, None, overlays.clone())
                .await
                .is_ok()
        );
        let bad_ov = TransformRequest {
            ops: vec![Operation::WatermarkImage {
                source: "missing".into(),
                opacity: 0.5,
                gravity: crate::engine::ops::Gravity::Center,
                scale: 0.25,
                x_offset: 0,
                y_offset: 0,
                x_offset_pct: 0.0,
                y_offset_pct: 0.0,
            }],
            ..Default::default()
        };
        assert!(
            engine
                .execute_with_overlays(Bytes::from(raw_png), bad_ov, None, overlays)
                .await
                .is_err()
        );
    }
}
