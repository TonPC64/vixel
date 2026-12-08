use crate::engine::buffer::{ChannelLayout, PixelBuffer, encode_with_scratch};
use crate::engine::color::EncodeMetadata;
use crate::engine::ops::{FitMode, Gravity, ResolvedFormat};
use crate::engine::resize::{contain_dimensions, execute_resize};
use crate::error::AppError;
use base64::Engine as _;
use bytes::Bytes;
use image::codecs::gif::GifEncoder;
use image::codecs::png::{CompressionType, FilterType as PngFilter, PngEncoder};
use image::codecs::tiff::TiffEncoder;
use image::codecs::webp::WebPEncoder;
use image::{ExtendedColorType, ImageEncoder};
use jpeg_encoder::{ColorType as JpegColor, Encoder as JpegEncoder, SamplingFactor};
#[cfg(not(target_arch = "wasm32"))]
use rgb::FromSlice;
use std::io::Cursor;

pub fn encode_buffer(
    buf: PixelBuffer,
    format: ResolvedFormat,
    quality: u8,
) -> Result<Bytes, AppError> {
    encode_buffer_full(buf, format, quality, false, None)
}

pub fn encode_buffer_with_options(
    buf: PixelBuffer,
    format: ResolvedFormat,
    quality: u8,
    lossless: bool,
) -> Result<Bytes, AppError> {
    encode_buffer_full(buf, format, quality, lossless, None)
}

pub fn encode_buffer_full(
    buf: PixelBuffer,
    format: ResolvedFormat,
    quality: u8,
    lossless: bool,
    metadata: Option<&EncodeMetadata>,
) -> Result<Bytes, AppError> {
    encode_buffer_with_plan(buf, format, quality, lossless, (4, 3), metadata)
}

pub fn encode_buffer_with_plan(
    buf: PixelBuffer,
    format: ResolvedFormat,
    quality: u8,
    lossless: bool,
    blurhash_components: (u8, u8),
    metadata: Option<&EncodeMetadata>,
) -> Result<Bytes, AppError> {
    encode_buffer_with_plan_options(
        buf,
        format,
        quality,
        lossless,
        false,
        blurhash_components,
        metadata,
    )
}

pub fn encode_buffer_with_plan_options(
    mut buf: PixelBuffer,
    format: ResolvedFormat,
    quality: u8,
    lossless: bool,
    png_quantize: bool,
    blurhash_components: (u8, u8),
    metadata: Option<&EncodeMetadata>,
) -> Result<Bytes, AppError> {
    let quality = quality.clamp(1, 100);
    let est_cap = (buf.byte_len() / 4).clamp(4096, 4 * 1024 * 1024);

    match format {
        ResolvedFormat::Jpeg => {
            if buf.layout.has_alpha() {
                buf.flatten_alpha_for_opaque_target();
            }
            let color_type = match buf.layout {
                ChannelLayout::L8 | ChannelLayout::La8 => JpegColor::Luma,
                _ => JpegColor::Rgb,
            };
            let (w, h) = (
                u16::try_from(buf.width)
                    .map_err(|_| AppError::Processing("jpeg width exceeds 65535".to_string()))?,
                u16::try_from(buf.height)
                    .map_err(|_| AppError::Processing("jpeg height exceeds 65535".to_string()))?,
            );
            encode_with_scratch(est_cap, |out| {
                // SIMD (AVX2 / SSE2 runtime-dispatched) pure-Rust encoder. Like libvips/libjpeg-turbo
                // defaults, use 4:2:0 chroma subsampling below q90 and full 4:4:4 at q90+.
                let mut enc = JpegEncoder::new(out, quality);
                if quality < 90 {
                    enc.set_sampling_factor(SamplingFactor::F_2_2);
                } else {
                    enc.set_sampling_factor(SamplingFactor::F_1_1);
                }
                if let Some(meta) = metadata {
                    if color_type == JpegColor::Rgb
                        && let Some(ref icc) = meta.icc_profile
                    {
                        let _ = enc.add_icc_profile(icc);
                    }
                    if let Some(ref exif) = meta.exif {
                        let mut app1 = Vec::with_capacity(6 + exif.len());
                        app1.extend_from_slice(b"Exif\0\0");
                        app1.extend_from_slice(exif);
                        if app1.len() <= 65_533 {
                            let _ = enc.add_app_segment(1, app1);
                        }
                    }
                }
                enc.encode(&buf.data, w, h, color_type)
                    .map_err(|e| AppError::Processing(format!("jpeg encode error: {e}")))
            })
        }
        ResolvedFormat::Png => {
            if !lossless && png_quantize {
                return encode_quantized_png(&mut buf, quality, metadata);
            }
            let color_type = to_extended_color_type(buf.layout);
            let is_rgb = matches!(buf.layout, ChannelLayout::Rgb8 | ChannelLayout::Rgba8);
            encode_with_scratch(est_cap, |out| {
                let mut enc =
                    PngEncoder::new_with_quality(out, CompressionType::Fast, PngFilter::Adaptive);
                if let Some(meta) = metadata {
                    if is_rgb && let Some(ref icc) = meta.icc_profile {
                        let _ = enc.set_icc_profile(icc.clone());
                    }
                    if let Some(ref exif) = meta.exif {
                        let _ = enc.set_exif_metadata(exif.clone());
                    }
                }
                enc.write_image(&buf.data, buf.width, buf.height, color_type)
                    .map_err(|e| AppError::Processing(format!("png encode error: {e}")))
            })
        }
        ResolvedFormat::Webp => {
            if lossless {
                let color_type = to_extended_color_type(buf.layout);
                let is_rgb = matches!(buf.layout, ChannelLayout::Rgb8 | ChannelLayout::Rgba8);
                encode_with_scratch(est_cap, |out| {
                    let mut enc = WebPEncoder::new_lossless(out);
                    if let Some(meta) = metadata {
                        if is_rgb && let Some(ref icc) = meta.icc_profile {
                            let _ = enc.set_icc_profile(icc.clone());
                        }
                        if let Some(ref exif) = meta.exif {
                            let _ = enc.set_exif_metadata(exif.clone());
                        }
                    }
                    enc.write_image(&buf.data, buf.width, buf.height, color_type)
                        .map_err(|e| AppError::Processing(format!("webp encode error: {e}")))
                })
            } else {
                buf.ensure_rgb_or_rgba();
                let mut cfg = webp_lossy::Config::new(f32::from(quality)).with_method(4);
                cfg.alpha_quality = quality;
                let mut enc = webp_lossy::Encoder::new(cfg);
                if let Some(meta) = metadata {
                    if let Some(ref icc) = meta.icc_profile {
                        enc.set_icc_profile(icc.clone());
                    }
                    if let Some(ref exif) = meta.exif {
                        enc.set_exif(exif.clone());
                    }
                }
                let encoded = match buf.layout {
                    ChannelLayout::Rgb8 => enc.encode_rgb(buf.width, buf.height, &buf.data),
                    ChannelLayout::Rgba8 => enc.encode_rgba(buf.width, buf.height, &buf.data),
                    _ => unreachable!("ensure_rgb_or_rgba guarantees Rgb8 or Rgba8"),
                }
                .map_err(|e| AppError::Processing(format!("webp lossy encode error: {e}")))?;
                Ok(Bytes::from(encoded))
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        ResolvedFormat::Avif => {
            buf.ensure_rgb_or_rgba();
            let enc = ravif::Encoder::new()
                .with_quality(quality as f32)
                .with_speed(7)
                .with_alpha_quality(quality as f32);

            let res = match buf.layout {
                ChannelLayout::Rgb8 => {
                    let img =
                        ravif::Img::new(buf.data.as_rgb(), buf.width as usize, buf.height as usize);
                    enc.encode_rgb(img)
                }
                ChannelLayout::Rgba8 => {
                    let img = ravif::Img::new(
                        buf.data.as_rgba(),
                        buf.width as usize,
                        buf.height as usize,
                    );
                    enc.encode_rgba(img)
                }
                _ => unreachable!("ensure_rgb_or_rgba guarantees Rgb8 or Rgba8"),
            }
            .map_err(|e| AppError::Processing(format!("avif encode error: {e}")))?;

            Ok(Bytes::from(res.avif_file))
        }
        #[cfg(target_arch = "wasm32")]
        ResolvedFormat::Avif => Err(AppError::UnsupportedFormat("AVIF output".into())),
        ResolvedFormat::Gif => {
            buf.ensure_rgba8();
            encode_with_scratch(est_cap, |out| {
                let mut enc = GifEncoder::new_with_speed(out, 10);
                enc.encode(&buf.data, buf.width, buf.height, ExtendedColorType::Rgba8)
                    .map_err(|e| AppError::Processing(format!("gif encode error: {e}")))
            })
        }
        ResolvedFormat::Tiff => {
            let color_type = to_extended_color_type(buf.layout);
            let mut cursor = Cursor::new(Vec::with_capacity(est_cap));
            let enc = TiffEncoder::new(&mut cursor);
            enc.write_image(&buf.data, buf.width, buf.height, color_type)
                .map_err(|e| AppError::Processing(format!("tiff encode error: {e}")))?;
            Ok(Bytes::from(cursor.into_inner()))
        }
        ResolvedFormat::Blurhash => {
            if buf.width > 32 || buf.height > 32 {
                let (tw, th) = contain_dimensions(buf.width, buf.height, 32, 32, false);
                buf = execute_resize(
                    buf,
                    Some(tw),
                    Some(th),
                    None,
                    FitMode::Exact,
                    Gravity::Center,
                    false,
                )?;
            }
            buf.ensure_rgba8();
            let cx = u32::from(blurhash_components.0.clamp(1, 9));
            let cy = u32::from(blurhash_components.1.clamp(1, 9));
            let hash = blurhash::encode(cx, cy, buf.width, buf.height, &buf.data)
                .map_err(|e| AppError::Processing(format!("blurhash encode error: {e}")))?;
            Ok(Bytes::from(hash.into_bytes()))
        }
        ResolvedFormat::Thumbhash => {
            if buf.width > 100 || buf.height > 100 {
                let (tw, th) = contain_dimensions(buf.width, buf.height, 100, 100, false);
                buf = execute_resize(
                    buf,
                    Some(tw),
                    Some(th),
                    None,
                    FitMode::Exact,
                    Gravity::Center,
                    false,
                )?;
            }
            buf.ensure_rgba8();
            let raw =
                thumbhash::rgba_to_thumb_hash(buf.width as usize, buf.height as usize, &buf.data);
            let encoded = base64::engine::general_purpose::STANDARD.encode(raw);
            Ok(Bytes::from(encoded.into_bytes()))
        }
    }
}

fn encode_quantized_png(
    buf: &mut PixelBuffer,
    quality: u8,
    metadata: Option<&EncodeMetadata>,
) -> Result<Bytes, AppError> {
    buf.ensure_rgba8();
    let sample_fac = ((101 - i32::from(quality.clamp(1, 100))) / 3).clamp(1, 30);
    let nq = color_quant::NeuQuant::new(sample_fac, 256, &buf.data);
    let palette_rgba = nq.color_map_rgba();

    let mut plte = Vec::with_capacity(256 * 3);
    let mut trns = Vec::with_capacity(256);
    for rgba in palette_rgba.as_chunks::<4>().0 {
        plte.extend_from_slice(&rgba[..3]);
        trns.push(rgba[3]);
    }
    while trns.last() == Some(&255) {
        trns.pop();
    }

    let mut indices = Vec::with_capacity(buf.width as usize * buf.height as usize);
    for px in buf.data.as_chunks::<4>().0 {
        indices.push(nq.index_of(px) as u8);
    }

    let est_cap = (indices.len() / 2).clamp(4096, 4 * 1024 * 1024);
    encode_with_scratch(est_cap, |out| {
        let mut enc = png::Encoder::new(out, buf.width, buf.height);
        enc.set_color(png::ColorType::Indexed);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Balanced);
        enc.set_palette(plte);
        if !trns.is_empty() {
            enc.set_trns(trns);
        }
        let mut writer = enc
            .write_header()
            .map_err(|e| AppError::Processing(format!("png quantize header error: {e}")))?;
        if let Some(meta) = metadata
            && let Some(ref icc) = meta.icc_profile
        {
            let _ = writer.write_chunk(png::chunk::iCCP, icc);
        }
        writer
            .write_image_data(&indices)
            .map_err(|e| AppError::Processing(format!("png quantize write error: {e}")))
    })
}

fn to_extended_color_type(layout: ChannelLayout) -> ExtendedColorType {
    match layout {
        ChannelLayout::L8 => ExtendedColorType::L8,
        ChannelLayout::La8 => ExtendedColorType::La8,
        ChannelLayout::Rgb8 => ExtendedColorType::Rgb8,
        ChannelLayout::Rgba8 => ExtendedColorType::Rgba8,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient_rgb(w: u32, h: u32) -> PixelBuffer {
        let mut data = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            for x in 0..w {
                data.extend_from_slice(&[(x * 4) as u8, (y * 4) as u8, ((x + y) * 2) as u8]);
            }
        }
        PixelBuffer::new(w, h, ChannelLayout::Rgb8, data)
    }

    fn decode_dims(bytes: &[u8]) -> (u16, u16, jpeg_decoder::PixelFormat) {
        let mut dec = jpeg_decoder::Decoder::new(Cursor::new(bytes));
        dec.decode().expect("valid jpeg");
        let info = dec.info().unwrap();
        (info.width, info.height, info.pixel_format)
    }

    #[test]
    fn jpeg_rgb_roundtrip_420_and_444() {
        for q in [82u8, 95u8] {
            let out = encode_buffer(gradient_rgb(61, 47), ResolvedFormat::Jpeg, q).unwrap();
            let (w, h, fmt) = decode_dims(&out);
            assert_eq!((w, h), (61, 47));
            assert_eq!(fmt, jpeg_decoder::PixelFormat::RGB24);
        }
    }

    #[test]
    fn jpeg_420_is_smaller_than_444_for_same_image() {
        let lo = encode_buffer(gradient_rgb(128, 96), ResolvedFormat::Jpeg, 89).unwrap();
        let hi = encode_buffer(gradient_rgb(128, 96), ResolvedFormat::Jpeg, 90).unwrap();
        assert!(lo.len() < hi.len());
    }

    #[test]
    fn jpeg_grayscale_and_alpha_flatten() {
        let gray = PixelBuffer::new(16, 16, ChannelLayout::L8, vec![128u8; 256]);
        let out = encode_buffer(gray, ResolvedFormat::Jpeg, 82).unwrap();
        assert_eq!(decode_dims(&out).2, jpeg_decoder::PixelFormat::L8);

        let rgba = PixelBuffer::new(8, 8, ChannelLayout::Rgba8, vec![200u8; 8 * 8 * 4]);
        let out = encode_buffer(rgba, ResolvedFormat::Jpeg, 82).unwrap();
        assert_eq!(decode_dims(&out).2, jpeg_decoder::PixelFormat::RGB24);
    }

    #[test]
    fn webp_lossy_respects_quality_alpha_and_lossless_toggle() {
        // Textured noisy photograph-like buffer so VP8 lossy is meaningfully smaller than lossless VP8L
        let (w, h) = (128u32, 96u32);
        let mut noisy = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            for x in 0..w {
                let r = ((x * 37 + y * 13 + (x ^ y) * 7) & 0xFF) as u8;
                let g = ((x * 19 + y * 53 + (x * y) % 97) & 0xFF) as u8;
                let b = ((x * 71 + y * 29 + (x + y) * 3) & 0xFF) as u8;
                noisy.extend_from_slice(&[r, g, b]);
            }
        }
        let buf = PixelBuffer::new(w, h, ChannelLayout::Rgb8, noisy);

        let q35 = encode_buffer_with_options(buf.clone(), ResolvedFormat::Webp, 35, false).unwrap();
        let q92 = encode_buffer_with_options(buf.clone(), ResolvedFormat::Webp, 92, false).unwrap();
        let vp8l = encode_buffer_with_options(buf.clone(), ResolvedFormat::Webp, 80, true).unwrap();

        assert_eq!(&q35[..4], b"RIFF");
        assert_eq!(&q35[12..16], b"VP8 ");
        assert_eq!(&vp8l[12..16], b"VP8L");
        assert!(
            q35.len() < q92.len(),
            "expected q35 ({}) < q92 ({})",
            q35.len(),
            q92.len()
        );
        assert!(
            q92.len() < vp8l.len(),
            "expected lossy q92 ({}) < lossless VP8L ({})",
            q92.len(),
            vp8l.len()
        );

        let dec_vp8l = image::load_from_memory(&vp8l).unwrap().to_rgb8();
        assert_eq!(dec_vp8l.into_raw(), buf.data);

        // Semi-transparent RGBA lossy WebP preserves alpha channel via ALPH chunk
        let mut rgba_data = vec![0u8; 32 * 32 * 4];
        for (i, px) in rgba_data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *px = [220, 90, 40, if i % 2 == 0 { 255 } else { 64 }];
        }
        let rgba_buf = PixelBuffer::new(32, 32, ChannelLayout::Rgba8, rgba_data);
        let rgba_webp =
            encode_buffer_with_options(rgba_buf, ResolvedFormat::Webp, 80, false).unwrap();
        let dec_rgba = image::load_from_memory(&rgba_webp).unwrap().to_rgba8();
        assert_eq!((dec_rgba.width(), dec_rgba.height()), (32, 32));
        assert_eq!(dec_rgba.get_pixel(0, 0)[3], 255);
        assert!((dec_rgba.get_pixel(1, 0)[3] as i16 - 64).abs() <= 4);
    }

    #[test]
    fn blurhash_encode_produces_valid_hash_from_large_buffer() {
        let buf = gradient_rgb(128, 96);
        let out = encode_buffer_with_plan(buf, ResolvedFormat::Blurhash, 80, false, (4, 3), None)
            .unwrap();
        let hash = std::str::from_utf8(&out).unwrap();
        assert!(hash.len() >= 6, "unexpectedly short blurhash '{hash}'");
        // Verify blurhash decodes back cleanly
        let decoded = blurhash::decode(hash, 32, 24, 1.0).unwrap();
        assert_eq!(decoded.len(), 32 * 24 * 4);
    }

    #[test]
    fn thumbhash_encode_preserves_aspect_and_alpha() {
        let mut data = vec![0u8; 160 * 80 * 4];
        for (i, px) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            px[0] = (i % 251) as u8;
            px[1] = 100;
            px[2] = 200;
            px[3] = if i % 2 == 0 { 128 } else { 255 };
        }
        let buf = PixelBuffer::new(160, 80, ChannelLayout::Rgba8, data);
        let out = encode_buffer_with_plan(buf, ResolvedFormat::Thumbhash, 80, false, (4, 3), None)
            .unwrap();
        let b64 = std::str::from_utf8(&out).unwrap();
        use base64::Engine as _;
        let raw = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .unwrap();
        let (dw, dh, rgba) = thumbhash::thumb_hash_to_rgba(&raw).unwrap();
        assert!(dw > dh, "expected landscape aspect ratio {dw}x{dh}");
        assert_eq!(rgba.len(), dw * dh * 4);
    }

    #[test]
    fn quantized_png_produces_indexed_plte_trns_and_shrinks_payload() {
        let mut data = vec![0u8; 64 * 64 * 4];
        for (i, px) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            px[0] = ((i * 3) % 256) as u8;
            px[1] = ((i * 5) % 256) as u8;
            px[2] = ((i * 7) % 256) as u8;
            px[3] = if i % 4 == 0 { 128 } else { 255 };
        }
        let buf = PixelBuffer::new(64, 64, ChannelLayout::Rgba8, data);
        let lossless = encode_buffer_with_plan_options(
            buf.clone(),
            ResolvedFormat::Png,
            100,
            true,
            false,
            (4, 3),
            None,
        )
        .unwrap();
        let quant = encode_buffer_with_plan_options(
            buf,
            ResolvedFormat::Png,
            80,
            false,
            true,
            (4, 3),
            None,
        )
        .unwrap();
        assert!(
            quant.len() < lossless.len(),
            "expected quantized PNG ({}) < lossless RGBA PNG ({})",
            quant.len(),
            lossless.len()
        );
        let dec = png::Decoder::new(std::io::Cursor::new(&quant))
            .read_info()
            .unwrap();
        assert_eq!(dec.info().color_type, png::ColorType::Indexed);
        assert!(dec.info().palette.is_some());
    }

    #[test]
    fn encode_supports_gif_tiff_avif_png_and_webp_across_layouts() {
        for layout in [
            ChannelLayout::L8,
            ChannelLayout::La8,
            ChannelLayout::Rgb8,
            ChannelLayout::Rgba8,
        ] {
            let buf = PixelBuffer::new(
                16,
                12,
                layout,
                vec![140u8; 16 * 12 * usize::from(layout.channels())],
            );
            for fmt in [
                ResolvedFormat::Png,
                ResolvedFormat::Gif,
                ResolvedFormat::Tiff,
                ResolvedFormat::Webp,
                ResolvedFormat::Avif,
            ] {
                let res = encode_buffer_with_plan_options(
                    buf.clone(),
                    fmt,
                    75,
                    false,
                    false,
                    (4, 3),
                    None,
                );
                if fmt == ResolvedFormat::Tiff && layout == ChannelLayout::La8 {
                    assert!(res.is_err(), "TIFF should reject La8");
                } else {
                    let encoded = res.unwrap();
                    assert!(!encoded.is_empty(), "empty output for {fmt:?} / {layout:?}");
                }
            }
        }

        let rgb = gradient_rgb(8, 8);
        assert!(
            !encode_buffer(rgb.clone(), ResolvedFormat::Png, 80)
                .unwrap()
                .is_empty()
        );
        assert!(
            !encode_buffer_with_options(rgb.clone(), ResolvedFormat::Webp, 80, true)
                .unwrap()
                .is_empty()
        );
        let meta = EncodeMetadata {
            icc_profile: crate::engine::color::canonical_srgb_icc_bytes(),
            exif: Some(b"II*\x00\x08\x00\x00\x00\x00\x00\x00\x00".to_vec()),
        };
        assert!(
            !encode_buffer_full(rgb.clone(), ResolvedFormat::Webp, 80, false, Some(&meta))
                .unwrap()
                .is_empty()
        );
        assert!(
            !encode_buffer_full(rgb, ResolvedFormat::Webp, 80, true, Some(&meta))
                .unwrap()
                .is_empty()
        );
        let rgb2 = gradient_rgb(8, 8);
        assert!(
            !encode_buffer_full(rgb2.clone(), ResolvedFormat::Jpeg, 85, false, Some(&meta))
                .unwrap()
                .is_empty()
        );
        assert!(
            !encode_buffer_full(rgb2.clone(), ResolvedFormat::Png, 85, false, Some(&meta))
                .unwrap()
                .is_empty()
        );
        assert!(
            !encode_buffer_with_plan_options(
                rgb2,
                ResolvedFormat::Png,
                80,
                false,
                true,
                (4, 3),
                Some(&meta)
            )
            .unwrap()
            .is_empty()
        );
    }
}
