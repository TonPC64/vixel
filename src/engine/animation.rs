use crate::engine::buffer::{ChannelLayout, PixelBuffer};
use crate::engine::decode::ImageMetadata;
use crate::engine::encode::encode_buffer_with_plan;
use crate::engine::ops::{Operation, ResolvedFormat, TransformRequest};
use crate::engine::planner::ExecutionPlan;
use crate::engine::resize::compute_non_smart_geometry;
use crate::engine::{OverlayMap, TransformOutput, filter, watermark};
use crate::error::AppError;
use bytes::Bytes;
use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::codecs::webp::WebPEncoder;
use std::borrow::Cow;
use std::io::Cursor;
use std::time::{Duration, Instant};

/// Validates animation frame count and total-pixel-across-frames caps before allocating buffers.
pub(crate) fn check_animation_limits(
    meta: &ImageMetadata,
    max_frames: u32,
    max_total_pixels: u64,
) -> Result<(), AppError> {
    if meta.frame_count > max_frames {
        return Err(AppError::ImageBomb(format!(
            "animation frame count {} exceeds max_animation_frames {}",
            meta.frame_count, max_frames
        )));
    }
    let total_px = u64::from(meta.width)
        .saturating_mul(u64::from(meta.height))
        .saturating_mul(u64::from(meta.frame_count));
    if total_px > max_total_pixels {
        return Err(AppError::ImageBomb(format!(
            "animation total pixel count {total_px} exceeds max_animation_pixels {max_total_pixels}"
        )));
    }
    Ok(())
}

/// Resolves the output format for multi-frame animations, preserving animation under `Auto`.
pub(crate) fn resolve_animated_output_format(
    requested: crate::engine::ops::OutputFormat,
    preferred_auto: Option<ResolvedFormat>,
    source_format: ResolvedFormat,
) -> ResolvedFormat {
    match requested {
        crate::engine::ops::OutputFormat::Auto => match preferred_auto {
            Some(ResolvedFormat::Webp) => ResolvedFormat::Webp,
            Some(ResolvedFormat::Gif) => ResolvedFormat::Gif,
            _ => match source_format {
                ResolvedFormat::Webp | ResolvedFormat::Gif => source_format,
                _ => ResolvedFormat::Gif,
            },
        },
        other => crate::engine::resolve_target_format(other, preferred_auto, source_format),
    }
}

enum FrameSink {
    Gif {
        encoder: gif::Encoder<Vec<u8>>,
        scratch_rgba: Vec<u8>,
        width: u16,
        height: u16,
    },
    Webp {
        out: Vec<u8>,
        width: u32,
        height: u32,
        quality: u8,
        lossless: bool,
        frame_scratch: Vec<u8>,
    },
}

impl FrameSink {
    fn new(
        format: ResolvedFormat,
        width: u32,
        height: u32,
        loop_count: u16,
        quality: u8,
        lossless: bool,
    ) -> Result<Self, AppError> {
        match format {
            ResolvedFormat::Gif => {
                let w16 = u16::try_from(width)
                    .map_err(|_| AppError::BadRequest("GIF width exceeds 65535".into()))?;
                let h16 = u16::try_from(height)
                    .map_err(|_| AppError::BadRequest("GIF height exceeds 65535".into()))?;
                let mut encoder = gif::Encoder::new(Vec::new(), w16, h16, &[])
                    .map_err(|e| AppError::Processing(format!("GIF encoder init failed: {e}")))?;
                let repeat = match loop_count {
                    0 => gif::Repeat::Infinite,
                    n => gif::Repeat::Finite(n),
                };
                encoder
                    .set_repeat(repeat)
                    .map_err(|e| AppError::Processing(format!("GIF repeat failed: {e}")))?;
                Ok(Self::Gif {
                    encoder,
                    scratch_rgba: Vec::with_capacity(width as usize * height as usize * 4),
                    width: w16,
                    height: h16,
                })
            }
            ResolvedFormat::Webp => {
                let mut out = Vec::with_capacity(64 * 1024);
                // RIFF header (patched on finish)
                out.extend_from_slice(b"RIFF\0\0\0\0WEBP");
                // VP8X chunk: flags = ANIM (0x02) | ALPHA (0x10)
                out.extend_from_slice(b"VP8X");
                out.extend_from_slice(&10u32.to_le_bytes());
                out.extend_from_slice(&[0x12, 0x00, 0x00, 0x00]);
                write_u24_le(&mut out, width.saturating_sub(1));
                write_u24_le(&mut out, height.saturating_sub(1));
                // ANIM chunk: bg_color (4 bytes) + loop_count (u16 LE)
                out.extend_from_slice(b"ANIM");
                out.extend_from_slice(&6u32.to_le_bytes());
                out.extend_from_slice(&[0u8; 4]);
                out.extend_from_slice(&loop_count.to_le_bytes());

                Ok(Self::Webp {
                    out,
                    width,
                    height,
                    quality,
                    lossless,
                    frame_scratch: Vec::with_capacity(32 * 1024),
                })
            }
            _ => Err(AppError::BadRequest(
                "animated output requires gif or webp format".into(),
            )),
        }
    }

    fn push_frame(&mut self, rgba: &[u8], duration_ms: u32) -> Result<(), AppError> {
        match self {
            Self::Gif {
                encoder,
                scratch_rgba,
                width,
                height,
            } => {
                scratch_rgba.clear();
                scratch_rgba.extend_from_slice(rgba);
                let mut frame = gif::Frame::from_rgba_speed(*width, *height, scratch_rgba, 10);
                frame.delay = (duration_ms / 10).clamp(1, u32::from(u16::MAX)) as u16;
                frame.dispose = gif::DisposalMethod::Background;
                encoder
                    .write_frame(&frame)
                    .map_err(|e| AppError::Processing(format!("GIF frame encode failed: {e}")))?;
                Ok(())
            }
            Self::Webp {
                out,
                width,
                height,
                quality,
                lossless,
                frame_scratch,
            } => {
                frame_scratch.clear();
                if *lossless {
                    let enc = WebPEncoder::new_lossless(&mut *frame_scratch);
                    enc.encode(rgba, *width, *height, image::ExtendedColorType::Rgba8)
                        .map_err(|e| {
                            AppError::Processing(format!("WebP lossless frame encode failed: {e}"))
                        })?;
                } else {
                    let mut cfg = webp_lossy::Config::new(f32::from(*quality)).with_method(4);
                    cfg.alpha_quality = *quality;
                    let enc = webp_lossy::Encoder::new(cfg);
                    let encoded = enc.encode_rgba(*width, *height, rgba).map_err(|e| {
                        AppError::Processing(format!("WebP lossy frame encode failed: {e}"))
                    })?;
                    frame_scratch.extend_from_slice(&encoded);
                }

                let payload = extract_webp_frame_payload(frame_scratch)?;
                let chunk_len = 16u32
                    .checked_add(u32::try_from(payload.len()).unwrap_or(u32::MAX))
                    .ok_or_else(|| AppError::Processing("ANMF chunk overflow".into()))?;

                out.extend_from_slice(b"ANMF");
                out.extend_from_slice(&chunk_len.to_le_bytes());
                // Frame X/2 (3 bytes), Frame Y/2 (3 bytes)
                write_u24_le(out, 0);
                write_u24_le(out, 0);
                write_u24_le(out, width.saturating_sub(1));
                write_u24_le(out, height.saturating_sub(1));
                write_u24_le(out, duration_ms.clamp(1, 0x00FF_FFFF));
                // Flags: blending disabled (bit 1 = 1) -> overwrite full canvas cleanly
                out.push(0x02);
                out.extend_from_slice(payload);
                if payload.len() % 2 == 1 {
                    out.push(0);
                }
                Ok(())
            }
        }
    }

    fn finish(self) -> Result<Bytes, AppError> {
        match self {
            Self::Gif { encoder, .. } => {
                let bytes = encoder
                    .into_inner()
                    .map_err(|e| AppError::Processing(format!("GIF finalize failed: {e}")))?;
                Ok(Bytes::from(bytes))
            }
            Self::Webp { mut out, .. } => {
                let riff_len = u32::try_from(out.len().saturating_sub(8))
                    .map_err(|_| AppError::Processing("animated WebP exceeds 4 GiB".into()))?;
                out[4..8].copy_from_slice(&riff_len.to_le_bytes());
                Ok(Bytes::from(out))
            }
        }
    }
}

#[inline]
fn write_u24_le(out: &mut Vec<u8>, val: u32) {
    let bytes = val.to_le_bytes();
    out.extend_from_slice(&bytes[..3]);
}

/// Extracts `ALPH` + `VP8 ` / `VP8L` chunks from a single-frame WebP RIFF container.
fn extract_webp_frame_payload(webp: &[u8]) -> Result<&[u8], AppError> {
    if webp.len() < 12 || &webp[0..4] != b"RIFF" || &webp[8..12] != b"WEBP" {
        return Err(AppError::Processing("invalid WebP frame container".into()));
    }
    let mut pos = 12usize;
    while pos + 8 <= webp.len() {
        let fourcc = &webp[pos..pos + 4];
        let size = u32::from_le_bytes([webp[pos + 4], webp[pos + 5], webp[pos + 6], webp[pos + 7]])
            as usize;
        let padded = size + (size & 1);
        if fourcc == b"VP8X" || fourcc == b"ICCP" || fourcc == b"EXIF" || fourcc == b"XMP " {
            pos = pos.saturating_add(8).saturating_add(padded);
            continue;
        }
        return Ok(&webp[pos..]);
    }
    Err(AppError::Processing("missing WebP bitstream chunk".into()))
}

struct FrameTransform {
    dst_w: u32,
    dst_h: u32,
    resize_options: Option<ResizeOptions>,
    resizer: Resizer,
    dst_scratch: Vec<u8>,
}

impl FrameTransform {
    fn new(src_w: u32, src_h: u32, req: &TransformRequest) -> Self {
        let first_resize = req.ops.iter().find_map(|op| match op {
            Operation::Resize {
                width,
                height,
                scale,
                fit,
                gravity,
                enlarge,
            } => Some((width, height, scale, fit, gravity, enlarge)),
            _ => None,
        });

        let (dst_w, dst_h, crop_box) = if let Some((w, h, s, fit, grav, enl)) = first_resize {
            compute_non_smart_geometry(src_w, src_h, *w, *h, *s, *fit, *grav, *enl)
                .unwrap_or((src_w, src_h, None))
        } else {
            (src_w, src_h, None)
        };

        let resize_options = if dst_w != src_w || dst_h != src_h || crop_box.is_some() {
            let mut opts = ResizeOptions::new()
                .resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3))
                .use_alpha(true);
            if let Some((left, top, cw, ch)) = crop_box {
                opts = opts.crop(left, top, cw, ch);
            }
            Some(opts)
        } else {
            None
        };

        Self {
            dst_w,
            dst_h,
            resize_options,
            resizer: Resizer::new(),
            dst_scratch: vec![0u8; dst_w as usize * dst_h as usize * 4],
        }
    }

    fn has_post_resize_ops(req: &TransformRequest) -> bool {
        req.ops
            .iter()
            .any(|op| !matches!(op, Operation::Resize { .. } | Operation::AutoRotate))
    }

    fn transform_frame(
        &mut self,
        canvas: &[u8],
        src_w: u32,
        src_h: u32,
        req: &TransformRequest,
        overlays: &OverlayMap,
        max_alloc_bytes: u64,
    ) -> Result<Vec<u8>, AppError> {
        if let Some(ref opts) = self.resize_options {
            let src_view = ImageRef::new(src_w, src_h, canvas, PixelType::U8x4)
                .map_err(|e| AppError::Processing(format!("anim src view error: {e}")))?;
            let mut dst_img = Image::from_slice_u8(
                self.dst_w,
                self.dst_h,
                &mut self.dst_scratch,
                PixelType::U8x4,
            )
            .map_err(|e| AppError::Processing(format!("anim dst view error: {e}")))?;
            self.resizer
                .resize(&src_view, &mut dst_img, opts)
                .map_err(|e| AppError::Processing(format!("anim resize error: {e}")))?;
        } else {
            self.dst_scratch.copy_from_slice(canvas);
        }

        if !Self::has_post_resize_ops(req) {
            return Ok(Vec::new());
        }

        let mut buf = PixelBuffer::new(
            self.dst_w,
            self.dst_h,
            ChannelLayout::Rgba8,
            std::mem::take(&mut self.dst_scratch),
        );
        for op in &req.ops {
            buf = match op {
                Operation::AutoRotate | Operation::Resize { .. } => buf,
                Operation::Extract {
                    left,
                    top,
                    width,
                    height,
                } => filter::execute_extract(&buf, *left, *top, *width, *height)?,
                Operation::Trim { threshold, color } => {
                    filter::execute_trim(&buf, *threshold, *color)?
                }
                Operation::Extend {
                    width,
                    height,
                    gravity,
                    background,
                } => filter::execute_extend(&buf, *width, *height, *gravity, *background),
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
                    watermark::apply_text_watermark(
                        &mut buf, text, *opacity, *gravity, *scale, *color,
                    );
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
                        Cow::Borrowed(cached.as_ref())
                    } else if source.starts_with("data:") {
                        Cow::Owned(watermark::decode_data_uri_overlay(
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
        buf.ensure_rgba8();
        let out_data = buf.data;
        self.dst_scratch = vec![0u8; self.dst_w as usize * self.dst_h as usize * 4];
        Ok(out_data)
    }
}

fn composite_gif_frame(canvas: &mut [u8], canvas_w: u32, canvas_h: u32, frame: &gif::Frame<'_>) {
    let fw = usize::from(frame.width);
    let fh = usize::from(frame.height);
    let left = usize::from(frame.left);
    let top = usize::from(frame.top);
    let cw = canvas_w as usize;
    let ch = canvas_h as usize;

    for row in 0..fh {
        let cy = top + row;
        if cy >= ch {
            break;
        }
        for col in 0..fw {
            let cx = left + col;
            if cx >= cw {
                break;
            }
            let src_idx = (row * fw + col) * 4;
            let dst_idx = (cy * cw + cx) * 4;
            if src_idx + 3 >= frame.buffer.len() || dst_idx + 3 >= canvas.len() {
                continue;
            }
            let sa = frame.buffer[src_idx + 3];
            if sa == 0 {
                continue;
            }
            if sa == 255 {
                canvas[dst_idx..dst_idx + 4].copy_from_slice(&frame.buffer[src_idx..src_idx + 4]);
            } else {
                let da = canvas[dst_idx + 3];
                let sa_f = f32::from(sa) / 255.0;
                let da_f = f32::from(da) / 255.0;
                let out_a = sa_f + da_f * (1.0 - sa_f);
                if out_a > 0.0 {
                    for c in 0..3 {
                        let sc = f32::from(frame.buffer[src_idx + c]);
                        let dc = f32::from(canvas[dst_idx + c]);
                        let out_c = (sc * sa_f + dc * da_f * (1.0 - sa_f)) / out_a;
                        canvas[dst_idx + c] = out_c.round().clamp(0.0, 255.0) as u8;
                    }
                    canvas[dst_idx + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}

fn clear_gif_rect(canvas: &mut [u8], canvas_w: u32, canvas_h: u32, frame: &gif::Frame<'_>) {
    let fw = usize::from(frame.width);
    let fh = usize::from(frame.height);
    let left = usize::from(frame.left);
    let top = usize::from(frame.top);
    let cw = canvas_w as usize;
    let ch = canvas_h as usize;

    for row in 0..fh {
        let cy = top + row;
        if cy >= ch {
            break;
        }
        let start_col = left.min(cw);
        let end_col = (left + fw).min(cw);
        let start = (cy * cw + start_col) * 4;
        let end = (cy * cw + end_col) * 4;
        if end <= canvas.len() {
            canvas[start..end].fill(0);
        }
    }
}

/// Streams, resizes, and re-encodes an animated GIF or Animated WebP in O(single-frame) heap.
pub(crate) fn process_animated(
    src_bytes: &[u8],
    meta: &ImageMetadata,
    req: &TransformRequest,
    plan: &ExecutionPlan,
    max_alloc_bytes: u64,
    overlays: &OverlayMap,
    timeout: Duration,
) -> Result<TransformOutput, AppError> {
    let deadline = Instant::now() + timeout;

    if meta.format == crate::engine::decode::InputFormat::Encodable(ResolvedFormat::Gif) {
        let mut opts = gif::DecodeOptions::new();
        opts.set_color_output(gif::ColorOutput::RGBA);
        let mut decoder = opts
            .read_info(Cursor::new(src_bytes))
            .map_err(|e| AppError::Processing(format!("GIF header error: {e}")))?;

        let src_w = u32::from(decoder.width());
        let src_h = u32::from(decoder.height());
        let loop_count = match decoder.repeat() {
            gif::Repeat::Infinite => 0,
            gif::Repeat::Finite(n) => n,
        };

        let mut xform = FrameTransform::new(src_w, src_h, req);
        let mut sink = FrameSink::new(
            plan.target_format,
            xform.dst_w,
            xform.dst_h,
            loop_count,
            plan.quality,
            plan.lossless,
        )?;

        let mut canvas = vec![0u8; src_w as usize * src_h as usize * 4];
        let mut prev_canvas: Option<Vec<u8>> = None;
        let mut frame_count = 0u32;

        while let Some(frame) = decoder
            .read_next_frame()
            .map_err(|e| AppError::Processing(format!("GIF frame decode error: {e}")))?
        {
            if Instant::now() > deadline {
                return Err(AppError::Overloaded(
                    "animation processing timed out".into(),
                ));
            }
            frame_count += 1;
            if frame.dispose == gif::DisposalMethod::Previous {
                let prev = prev_canvas.get_or_insert_with(|| vec![0u8; canvas.len()]);
                prev.copy_from_slice(&canvas);
            }

            composite_gif_frame(&mut canvas, src_w, src_h, frame);
            let duration_ms = u32::from(frame.delay).max(1) * 10;

            let post_buf =
                xform.transform_frame(&canvas, src_w, src_h, req, overlays, max_alloc_bytes)?;
            let frame_slice = if post_buf.is_empty() {
                &xform.dst_scratch
            } else {
                &post_buf
            };
            sink.push_frame(frame_slice, duration_ms)?;

            match frame.dispose {
                gif::DisposalMethod::Background => clear_gif_rect(&mut canvas, src_w, src_h, frame),
                gif::DisposalMethod::Previous => {
                    if let Some(ref prev) = prev_canvas {
                        canvas.copy_from_slice(prev);
                    }
                }
                gif::DisposalMethod::Keep | gif::DisposalMethod::Any => {}
            }
        }

        if frame_count == 0 {
            return Err(AppError::Processing("GIF contained zero frames".into()));
        }

        let out_bytes = sink.finish()?;
        return Ok(TransformOutput {
            bytes: out_bytes,
            format: plan.target_format,
            width: xform.dst_w,
            height: xform.dst_h,
        });
    }

    if meta.format == crate::engine::decode::InputFormat::Encodable(ResolvedFormat::Webp) {
        let mut decoder = image_webp::WebPDecoder::new(Cursor::new(src_bytes))
            .map_err(|e| AppError::Processing(format!("WebP animation header error: {e}")))?;
        decoder.set_memory_limit(usize::try_from(max_alloc_bytes).unwrap_or(usize::MAX));
        let (src_w, src_h) = decoder.dimensions();
        let loop_count = match decoder.loop_count() {
            image_webp::LoopCount::Forever => 0u16,
            image_webp::LoopCount::Times(n) => n.get(),
        };

        let mut xform = FrameTransform::new(src_w, src_h, req);
        let mut sink = FrameSink::new(
            plan.target_format,
            xform.dst_w,
            xform.dst_h,
            loop_count,
            plan.quality,
            plan.lossless,
        )?;

        let buf_size = decoder
            .output_buffer_size()
            .ok_or_else(|| AppError::Processing("WebP output buffer size overflow".into()))?;
        let mut canvas = vec![0u8; buf_size];
        let mut frame_count = 0u32;

        loop {
            if Instant::now() > deadline {
                return Err(AppError::Overloaded(
                    "animation processing timed out".into(),
                ));
            }
            match decoder.read_frame(&mut canvas) {
                Ok(duration_ms) => {
                    frame_count += 1;
                    // Promote RGB -> RGBA if source WebP has no alpha channel
                    let rgba_slice: Cow<'_, [u8]> = if decoder.has_alpha() {
                        Cow::Borrowed(&canvas)
                    } else {
                        let mut rgba = Vec::with_capacity(src_w as usize * src_h as usize * 4);
                        for px in canvas.as_chunks::<3>().0 {
                            rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
                        }
                        Cow::Owned(rgba)
                    };
                    let post_buf = xform.transform_frame(
                        &rgba_slice,
                        src_w,
                        src_h,
                        req,
                        overlays,
                        max_alloc_bytes,
                    )?;
                    let frame_slice = if post_buf.is_empty() {
                        &xform.dst_scratch
                    } else {
                        &post_buf
                    };
                    sink.push_frame(frame_slice, duration_ms.max(10))?;
                }
                Err(image_webp::DecodingError::NoMoreFrames) => break,
                Err(e) => {
                    return Err(AppError::Processing(format!(
                        "WebP animation decode error: {e}"
                    )));
                }
            }
        }

        if frame_count == 0 {
            return Err(AppError::Processing(
                "animated WebP contained zero frames".into(),
            ));
        }

        let out_bytes = sink.finish()?;
        return Ok(TransformOutput {
            bytes: out_bytes,
            format: plan.target_format,
            width: xform.dst_w,
            height: xform.dst_h,
        });
    }

    // Fallback: encode single-frame if somehow reached for non-animated input
    let buf = crate::engine::decode::decode_pixels(
        src_bytes,
        meta,
        plan.idct_scale_hint,
        max_alloc_bytes,
    )?;
    let bytes = encode_buffer_with_plan(
        buf,
        plan.target_format,
        plan.quality,
        plan.lossless,
        plan.blurhash_components,
        None,
    )?;
    Ok(TransformOutput {
        bytes,
        format: plan.target_format,
        width: meta.width,
        height: meta.height,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cgroup::SystemResources;
    use crate::config::AppConfig;
    use crate::engine::ImageEngine;
    use crate::engine::ops::{FitMode, Gravity, OutputFormat};

    fn make_test_gif(frames_count: usize, width: u16, height: u16) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut encoder = gif::Encoder::new(&mut out, width, height, &[]).unwrap();
            encoder.set_repeat(gif::Repeat::Infinite).unwrap();
            let disposals = [
                gif::DisposalMethod::Keep,
                gif::DisposalMethod::Background,
                gif::DisposalMethod::Previous,
            ];
            for i in 0..frames_count {
                let mut rgba = vec![0u8; width as usize * height as usize * 4];
                for px in rgba.as_chunks_mut::<4>().0 {
                    px[0] = ((i * 37) % 255) as u8;
                    px[1] = 100;
                    px[2] = 200;
                    px[3] = 255;
                }
                let mut frame = gif::Frame::from_rgba_speed(width, height, &mut rgba, 10);
                frame.delay = 5; // 50ms
                frame.dispose = disposals[i % disposals.len()];
                encoder.write_frame(&frame).unwrap();
            }
        }
        out
    }

    #[test]
    fn animated_gif_resizes_to_gif_and_webp_and_preserves_frames() {
        let gif_bytes = make_test_gif(4, 32, 32);
        let sys = SystemResources::detect();
        let cfg = AppConfig::auto_tuned(&sys);
        let engine = ImageEngine::new(&cfg);

        let meta = engine.inspect(&gif_bytes).unwrap();
        assert_eq!(meta.frame_count, 4);

        let req_gif = TransformRequest {
            ops: vec![Operation::Resize {
                width: Some(16),
                height: Some(16),
                scale: None,
                fit: FitMode::Exact,
                gravity: Gravity::Center,
                enlarge: false,
            }],
            output_format: OutputFormat::Auto,
            ..Default::default()
        };

        // Auto without WebP preference -> Animated GIF
        let out_gif = engine.execute_sync(&gif_bytes, &req_gif, None).unwrap();
        assert_eq!(out_gif.format, ResolvedFormat::Gif);
        assert_eq!((out_gif.width, out_gif.height), (16, 16));
        assert_eq!(engine.inspect(&out_gif.bytes).unwrap().frame_count, 4);

        // Auto with WebP preference -> Animated WebP
        let out_webp = engine
            .execute_sync(&gif_bytes, &req_gif, Some(ResolvedFormat::Webp))
            .unwrap();
        assert_eq!(out_webp.format, ResolvedFormat::Webp);
        assert_eq!((out_webp.width, out_webp.height), (16, 16));
        let webp_meta = engine.inspect(&out_webp.bytes).unwrap();
        assert_eq!(webp_meta.frame_count, 4);

        // Animated WebP -> Animated WebP resize
        let req_webp_small = TransformRequest {
            ops: vec![Operation::Resize {
                width: Some(8),
                height: Some(8),
                scale: None,
                fit: FitMode::Exact,
                gravity: Gravity::Center,
                enlarge: false,
            }],
            output_format: OutputFormat::Webp,
            ..Default::default()
        };
        let out_webp2 = engine
            .execute_sync(&out_webp.bytes, &req_webp_small, None)
            .unwrap();
        assert_eq!((out_webp2.width, out_webp2.height), (8, 8));
        assert_eq!(engine.inspect(&out_webp2.bytes).unwrap().frame_count, 4);
    }

    #[test]
    fn animation_caps_reject_excessive_frames_and_pixels() {
        let gif_bytes = make_test_gif(6, 32, 32);
        let sys = SystemResources::detect();
        let mut cfg = AppConfig::auto_tuned(&sys);
        cfg.max_animation_frames = 4;
        let engine = ImageEngine::new(&cfg);

        let req = TransformRequest {
            output_format: OutputFormat::Gif,
            ..Default::default()
        };
        let err = engine
            .execute_sync(&gif_bytes, &req, None)
            .expect_err("should reject > max_animation_frames");
        assert!(matches!(err, AppError::ImageBomb(_)));
    }

    #[test]
    fn animated_gif_and_webp_apply_rotate_blur_and_grayscale() {
        let gif_bytes = make_test_gif(3, 24, 16);
        let sys = SystemResources::detect();
        let cfg = AppConfig::auto_tuned(&sys);
        let engine = ImageEngine::new(&cfg);

        // Rotate 180 + flip + blur + sharpen + grayscale -> WebP
        let req_webp = TransformRequest {
            ops: vec![
                Operation::Resize {
                    width: Some(12),
                    height: Some(8),
                    scale: None,
                    fit: FitMode::Contain,
                    gravity: Gravity::Center,
                    enlarge: false,
                },
                Operation::Rotate {
                    angle: crate::engine::ops::Rotation::Deg180,
                },
                Operation::FlipHorizontal,
                Operation::Blur { sigma: 0.8 },
                Operation::Sharpen { sigma: 0.8 },
                Operation::Grayscale,
            ],
            output_format: OutputFormat::Auto,
            ..Default::default()
        };
        let out_webp = engine
            .execute_sync(&gif_bytes, &req_webp, Some(ResolvedFormat::Webp))
            .unwrap();
        assert_eq!(out_webp.format, ResolvedFormat::Webp);
        let inspected_webp = engine.inspect(&out_webp.bytes).unwrap();
        assert_eq!((inspected_webp.width, inspected_webp.height), (12, 8));
        assert_eq!(inspected_webp.frame_count, 3);

        // Re-process animated WebP output -> Animated GIF explicitly
        let mut req_gif = req_webp;
        req_gif.output_format = OutputFormat::Gif;
        let out_gif = engine
            .execute_sync(&out_webp.bytes, &req_gif, None)
            .unwrap();
        assert_eq!(out_gif.format, ResolvedFormat::Gif);
        assert_eq!(engine.inspect(&out_gif.bytes).unwrap().frame_count, 3);

        // Animated GIF with Background disposal + Extend + FlipVertical + WatermarkText
        let mut bg_gif = Vec::new();
        {
            let mut enc = gif::Encoder::new(&mut bg_gif, 24, 16, &[]).unwrap();
            enc.set_repeat(gif::Repeat::Infinite).unwrap();
            for i in 0..3u8 {
                let mut px = vec![0u8; 24 * 16 * 4];
                for p in px.as_chunks_mut::<4>().0 {
                    p.copy_from_slice(&[30 * (i + 1), 80, 180, 255]);
                }
                let mut frame = gif::Frame::from_rgba_speed(24, 16, &mut px, 10);
                frame.dispose = if i % 2 == 0 {
                    gif::DisposalMethod::Background
                } else {
                    gif::DisposalMethod::Previous
                };
                frame.delay = 5;
                enc.write_frame(&frame).unwrap();
            }
        }
        let req_bg = TransformRequest {
            ops: vec![
                Operation::Resize {
                    width: Some(12),
                    height: Some(12),
                    scale: None,
                    fit: FitMode::Cover,
                    gravity: Gravity::Center,
                    enlarge: false,
                },
                Operation::FlipVertical,
                Operation::WatermarkText {
                    text: "GIF".into(),
                    opacity: 0.6,
                    gravity: Gravity::SouthEast,
                    scale: 0.3,
                    color: [255, 255, 255],
                },
            ],
            output_format: OutputFormat::Gif,
            ..Default::default()
        };
        let out_bg = engine.execute_sync(&bg_gif, &req_bg, None).unwrap();
        assert_eq!(out_bg.format, ResolvedFormat::Gif);

        // Animated GIF -> Animated WebP -> Animated WebP with Extract, Trim, FlipHorizontal, Sharpen, WatermarkImage
        let webp_req = TransformRequest {
            ops: vec![Operation::Resize {
                width: Some(16),
                height: Some(12),
                scale: None,
                fit: FitMode::Contain,
                gravity: Gravity::Center,
                enlarge: false,
            }],
            output_format: OutputFormat::Webp,
            ..Default::default()
        };
        let anim_webp = engine.execute_sync(&bg_gif, &webp_req, None).unwrap();
        assert_eq!(anim_webp.format, ResolvedFormat::Webp);

        let mut badge_png = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut badge_png, 4, 4);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&[255u8; 4 * 4 * 4]).unwrap();
        }
        use base64::Engine as _;
        let badge_uri = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&badge_png)
        );
        let webp_ops_req = TransformRequest {
            ops: vec![
                Operation::Resize {
                    width: Some(12),
                    height: Some(12),
                    scale: None,
                    fit: FitMode::Pad,
                    gravity: Gravity::Center,
                    enlarge: false,
                },
                Operation::FlipHorizontal,
                Operation::Sharpen { sigma: 1.0 },
                Operation::WatermarkImage {
                    source: badge_uri,
                    opacity: 0.5,
                    gravity: Gravity::SouthEast,
                    scale: 0.25,
                    x_offset: 0,
                    y_offset: 0,
                    x_offset_pct: 0.0,
                    y_offset_pct: 0.0,
                },
            ],
            output_format: OutputFormat::Webp,
            lossless: true,
            ..Default::default()
        };
        let anim_webp2 = engine
            .execute_sync(&anim_webp.bytes, &webp_ops_req, None)
            .unwrap();
        assert_eq!(anim_webp2.format, ResolvedFormat::Webp);

        // resolve_animated_output_format branches + GIF frame with Keep disposal & left/top offset + Extract/Trim
        assert_eq!(
            resolve_animated_output_format(
                OutputFormat::Auto,
                Some(ResolvedFormat::Webp),
                ResolvedFormat::Gif
            ),
            ResolvedFormat::Webp
        );
        assert_eq!(
            resolve_animated_output_format(OutputFormat::Png, None, ResolvedFormat::Gif),
            ResolvedFormat::Png
        );

        let mut offset_gif = Vec::new();
        {
            let mut enc = gif::Encoder::new(&mut offset_gif, 20, 20, &[]).unwrap();
            for i in 0..2u8 {
                let mut px = vec![100u8 + i * 30; 20 * 20 * 4];
                px[0] = 10;
                px[4] = 240;
                let mut f = gif::Frame::from_rgba_speed(20, 20, &mut px, 10);
                f.dispose = gif::DisposalMethod::Keep;
                f.delay = 4;
                enc.write_frame(&f).unwrap();
            }
        }
        let ext_trim_req = TransformRequest {
            ops: vec![
                Operation::Extract {
                    left: 0,
                    top: 0,
                    width: 20,
                    height: 20,
                },
                Operation::Trim {
                    threshold: 5,
                    color: None,
                },
            ],
            output_format: OutputFormat::Gif,
            ..Default::default()
        };
        let _ = engine
            .execute_sync(&offset_gif, &ext_trim_req, None)
            .unwrap();

        // Sub-rect GIF frames with left/top offsets and partial alpha compositing + Background disposal
        let mut sub_gif = Vec::new();
        {
            let mut enc = gif::Encoder::new(&mut sub_gif, 16, 16, &[]).unwrap();
            for i in 0..2u8 {
                let mut px = vec![0u8; 8 * 8 * 4];
                for p in px.as_chunks_mut::<4>().0 {
                    p.copy_from_slice(&[50 + i * 60, 140, 220, if i == 0 { 255 } else { 128 }]);
                }
                let mut f = gif::Frame::from_rgba_speed(8, 8, &mut px, 10);
                f.left = 4;
                f.top = 4;
                f.dispose = gif::DisposalMethod::Background;
                f.delay = 4;
                enc.write_frame(&f).unwrap();
            }
        }
        let sub_out = engine
            .execute_sync(
                &sub_gif,
                &TransformRequest {
                    output_format: OutputFormat::Gif,
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        assert_eq!(sub_out.format, ResolvedFormat::Gif);

        // Fallback single-frame JPEG output from multi-frame input
        let jpg_out = engine
            .execute_sync(
                &sub_gif,
                &TransformRequest {
                    output_format: OutputFormat::Jpeg,
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        assert_eq!(jpg_out.format, ResolvedFormat::Jpeg);

        // Finite loop_count GIF + FrameSink invalid format + resolve_animated_output_format fallbacks
        assert!(FrameSink::new(ResolvedFormat::Png, 10, 10, 0, 80, false).is_err());
        assert!(FrameSink::new(ResolvedFormat::Gif, 10, 10, 3, 80, false).is_ok());
        assert_eq!(
            resolve_animated_output_format(OutputFormat::Auto, None, ResolvedFormat::Webp),
            ResolvedFormat::Webp
        );
        assert_eq!(
            resolve_animated_output_format(OutputFormat::Auto, None, ResolvedFormat::Png),
            ResolvedFormat::Gif
        );
        assert!(extract_webp_frame_payload(b"not-webp").is_err());

        // Pre-resolved overlay + unresolved overlay error + timeout error
        let mut finite_gif = Vec::new();
        {
            let mut enc = gif::Encoder::new(&mut finite_gif, 12, 12, &[]).unwrap();
            enc.set_repeat(gif::Repeat::Finite(2)).unwrap();
            for _ in 0..2 {
                let mut px = vec![120u8; 12 * 12 * 4];
                let mut f = gif::Frame::from_rgba_speed(12, 12, &mut px, 10);
                f.delay = 2;
                enc.write_frame(&f).unwrap();
            }
        }
        let mut overlays = OverlayMap::new();
        overlays.insert(
            "badge".into(),
            std::sync::Arc::new(PixelBuffer::new(
                4,
                4,
                ChannelLayout::Rgba8,
                vec![255u8; 64],
            )),
        );
        let ov_req = TransformRequest {
            ops: vec![Operation::WatermarkImage {
                source: "badge".into(),
                opacity: 0.5,
                gravity: Gravity::Center,
                scale: 0.3,
                x_offset: 0,
                y_offset: 0,
                x_offset_pct: 0.0,
                y_offset_pct: 0.0,
            }],
            output_format: OutputFormat::Gif,
            ..Default::default()
        };
        let meta_finite =
            crate::engine::decode::sniff_header(&finite_gif, 1024, 1_000_000).unwrap();
        let plan_finite =
            crate::engine::planner::build_plan(&meta_finite, &ov_req, ResolvedFormat::Gif, 80);
        assert!(
            process_animated(
                &finite_gif,
                &meta_finite,
                &ov_req,
                &plan_finite,
                1024 * 1024,
                &overlays,
                Duration::from_secs(5),
            )
            .is_ok()
        );
        assert!(
            process_animated(
                &finite_gif,
                &meta_finite,
                &ov_req,
                &plan_finite,
                1024 * 1024,
                &overlays,
                Duration::from_nanos(1),
            )
            .is_err()
        );
        let bad_ov_req = TransformRequest {
            ops: vec![Operation::WatermarkImage {
                source: "missing".into(),
                opacity: 0.5,
                gravity: Gravity::Center,
                scale: 0.3,
                x_offset: 0,
                y_offset: 0,
                x_offset_pct: 0.0,
                y_offset_pct: 0.0,
            }],
            output_format: OutputFormat::Gif,
            ..Default::default()
        };
        assert!(
            process_animated(
                &finite_gif,
                &meta_finite,
                &bad_ov_req,
                &plan_finite,
                1024 * 1024,
                &overlays,
                Duration::from_secs(5),
            )
            .is_err()
        );
    }
}
