use crate::engine::buffer::{ChannelLayout, PixelBuffer};
use crate::engine::color;
use crate::engine::ops::ResolvedFormat;
use crate::error::AppError;
use image::{DynamicImage, ImageFormat, ImageReader, Limits};
use libjpeg_turbo_rs::{DecodeLimits, ScalingFactor};
use serde::Serialize;
use std::io::{Cursor, ErrorKind};
use zune_core::options::DecoderOptions;
use zune_jpeg::errors::DecodeErrors;

// RGBA output, decoded planes, and working space for container transforms.
pub(super) const HEIF_DECODE_BYTES_PER_PIXEL: u64 = 10;
#[cfg(feature = "jxl")]
pub(super) const JXL_DECODE_BYTES_PER_PIXEL: u64 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(into = "&'static str")]
pub enum InputFormat {
    Encodable(ResolvedFormat),
    Heic,
    Heif,
    Svg,
    Jxl,
}

impl InputFormat {
    pub const fn is_heif(self) -> bool {
        matches!(self, Self::Heic | Self::Heif)
    }

    pub const fn default_output(self) -> ResolvedFormat {
        match self {
            Self::Encodable(format) => format,
            Self::Heic | Self::Heif => ResolvedFormat::Jpeg,
            Self::Svg | Self::Jxl => ResolvedFormat::Png,
        }
    }
}

impl From<InputFormat> for &'static str {
    fn from(format: InputFormat) -> Self {
        match format {
            InputFormat::Encodable(format) => format.as_str(),
            InputFormat::Heic => "heic",
            InputFormat::Heif => "heif",
            InputFormat::Svg => "svg",
            InputFormat::Jxl => "jxl",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ImageMetadata {
    pub width: u32,
    pub height: u32,
    pub format: InputFormat,
    pub channels: u8,
    pub has_alpha: bool,
    pub orientation: u8,
    pub space: &'static str,
    #[serde(skip)]
    pub png_interlaced: bool,
    #[serde(skip)]
    pub frame_count: u32,
}

#[derive(Debug, Serialize)]
#[cfg_attr(not(target_arch = "wasm32"), derive(utoipa::ToSchema))]
pub struct ImageInfo {
    pub width: u32,
    pub height: u32,
    pub r#type: &'static str,
    pub space: &'static str,
    #[serde(rename = "hasAlpha")]
    pub has_alpha: bool,
    pub channels: u8,
    pub orientation: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blurhash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumbhash: Option<String>,
}

impl From<ImageMetadata> for ImageInfo {
    fn from(meta: ImageMetadata) -> Self {
        Self {
            width: meta.width,
            height: meta.height,
            r#type: meta.format.into(),
            space: meta.space,
            has_alpha: meta.has_alpha,
            channels: meta.channels,
            orientation: meta.orientation,
            blurhash: None,
            thumbhash: None,
        }
    }
}

impl ImageMetadata {
    /// Dimensions after applying EXIF orientation (swaps width/height for orientations 5..=8).
    pub fn oriented_dimensions(&self, auto_orient: bool) -> (u32, u32) {
        if auto_orient && matches!(self.orientation, 5..=8) {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }
}

/// Fast header-only inspection (~microseconds, near-zero heap allocation).
/// Validates resolution limits BEFORE any pixel buffer is allocated.
pub fn sniff_header(
    bytes: &[u8],
    max_dimension: u32,
    max_pixels: u64,
) -> Result<ImageMetadata, AppError> {
    if bytes.len() < 8 {
        return Err(AppError::UnsupportedFormat(
            "input payload too small to contain an image header".to_string(),
        ));
    }

    #[cfg(not(target_arch = "wasm32"))]
    if crate::engine::avif::looks_like_avif(bytes) {
        let info = crate::engine::avif::sniff_avif_header(bytes)?;
        validate_dimensions(info.width, info.height, max_dimension, max_pixels)?;
        return Ok(ImageMetadata {
            width: info.width,
            height: info.height,
            format: InputFormat::Encodable(ResolvedFormat::Avif),
            channels: info.channels,
            has_alpha: info.has_alpha,
            orientation: 1,
            space: info.space,
            png_interlaced: false,
            frame_count: 1,
        });
    }

    if let Some(format) = heif_format(bytes) {
        let info = heifer::read_info(bytes)
            .map_err(|e| AppError::Processing(format!("failed to read HEIF header: {e}")))?;
        if !info.has_primary_image {
            return Err(AppError::UnsupportedFormat(
                "HEIF without a primary still image".into(),
            ));
        }
        validate_dimensions(info.width, info.height, max_dimension, max_pixels)?;
        let heif_color = color::inspect_heif_color_and_metadata(bytes, false);
        // The decoder applies HEIF container transforms and reports display dimensions.
        return Ok(ImageMetadata {
            width: info.width,
            height: info.height,
            format,
            channels: 3 + u8::from(info.has_alpha),
            has_alpha: info.has_alpha,
            orientation: 1,
            space: heif_color.space,
            png_interlaced: false,
            frame_count: 1,
        });
    }

    #[cfg(feature = "jxl")]
    if crate::engine::jxl::looks_like_jxl(bytes) {
        let info = crate::engine::jxl::sniff_jxl_header(bytes)?;
        validate_dimensions(info.width, info.height, max_dimension, max_pixels)?;
        return Ok(ImageMetadata {
            width: info.width,
            height: info.height,
            format: InputFormat::Jxl,
            channels: info.channels,
            has_alpha: info.has_alpha,
            orientation: 1,
            space: info.space,
            png_interlaced: false,
            frame_count: 1,
        });
    }

    #[cfg(feature = "svg")]
    if crate::engine::svg::looks_like_svg(bytes) {
        let (width, height) = crate::engine::svg::sniff_svg_dimensions(bytes)?;
        validate_dimensions(width, height, max_dimension, max_pixels)?;
        return Ok(ImageMetadata {
            width,
            height,
            format: InputFormat::Svg,
            channels: 4,
            has_alpha: true,
            orientation: 1,
            space: "srgb",
            png_interlaced: false,
            frame_count: 1,
        });
    }

    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| AppError::UnsupportedFormat(e.to_string()))?;
    let img_fmt = reader
        .format()
        .ok_or_else(|| AppError::UnsupportedFormat("unrecognized magic bytes".to_string()))?;
    let format = map_image_format(img_fmt)?;
    let (width, height) = reader
        .into_dimensions()
        .map_err(|e| AppError::Processing(format!("failed to read image dimensions: {e}")))?;
    validate_dimensions(width, height, max_dimension, max_pixels)?;
    let (channels, has_alpha, space) = sniff_color_info(bytes, format);
    let png_interlaced = if img_fmt == ImageFormat::Png
        && bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        && bytes.len() >= 29
        && &bytes[12..16] == b"IHDR"
    {
        bytes[28] != 0
    } else {
        true
    };
    let frame_count = match img_fmt {
        ImageFormat::Gif => sniff_gif_frame_count(bytes),
        ImageFormat::WebP => sniff_webp_frame_count(bytes),
        _ => 1,
    };

    Ok(ImageMetadata {
        width,
        height,
        format: InputFormat::Encodable(format),
        channels,
        has_alpha,
        orientation: read_exif_orientation(bytes).unwrap_or(1),
        space,
        png_interlaced,
        frame_count,
    })
}

fn sniff_gif_frame_count(bytes: &[u8]) -> u32 {
    if bytes.len() < 13 || (!bytes.starts_with(b"GIF87a") && !bytes.starts_with(b"GIF89a")) {
        return 1;
    }
    let packed = bytes[10];
    let mut pos = 13usize;
    if packed & 0x80 != 0 {
        let gct_len = 3usize * (1usize << ((packed & 0x07) + 1));
        pos = pos.saturating_add(gct_len);
    }
    let mut frames = 0u32;
    while pos < bytes.len() {
        match bytes[pos] {
            0x2C => {
                // Image Descriptor: 10 bytes header + optional LCT + LZW min code size + sub-blocks
                if pos + 10 > bytes.len() {
                    break;
                }
                frames = frames.saturating_add(1);
                let lct_packed = bytes[pos + 9];
                pos += 10;
                if lct_packed & 0x80 != 0 {
                    let lct_len = 3usize * (1usize << ((lct_packed & 0x07) + 1));
                    pos = pos.saturating_add(lct_len);
                }
                if pos >= bytes.len() {
                    break;
                }
                pos += 1; // LZW minimum code size
                while pos < bytes.len() {
                    let sz = bytes[pos] as usize;
                    pos += 1;
                    if sz == 0 {
                        break;
                    }
                    pos = pos.saturating_add(sz);
                }
            }
            0x21 => {
                // Extension block: skip label + sub-blocks
                if pos + 2 > bytes.len() {
                    break;
                }
                pos += 2;
                while pos < bytes.len() {
                    let sz = bytes[pos] as usize;
                    pos += 1;
                    if sz == 0 {
                        break;
                    }
                    pos = pos.saturating_add(sz);
                }
            }
            0x3B => break, // Trailer
            _ => break,
        }
    }
    frames.max(1)
}

fn sniff_webp_frame_count(bytes: &[u8]) -> u32 {
    let Ok(decoder) = image_webp::WebPDecoder::new(Cursor::new(bytes)) else {
        return 1;
    };
    if decoder.is_animated() {
        decoder.num_frames().max(1)
    } else {
        1
    }
}

fn validate_dimensions(
    width: u32,
    height: u32,
    max_dimension: u32,
    max_pixels: u64,
) -> Result<(), AppError> {
    if width == 0 || height == 0 {
        return Err(AppError::BadRequest("zero-dimension image".to_string()));
    }

    if width > max_dimension || height > max_dimension {
        return Err(AppError::ImageBomb(format!(
            "dimensions {width}x{height} exceed max_src_dimension {max_dimension}"
        )));
    }

    let total_px = (width as u64).saturating_mul(height as u64);
    if total_px > max_pixels {
        return Err(AppError::ImageBomb(format!(
            "pixel count {total_px} exceeds max_src_pixels {max_pixels}"
        )));
    }

    Ok(())
}

fn heif_format(bytes: &[u8]) -> Option<InputFormat> {
    match bytes.get(4..12)? {
        b"ftypheic" | b"ftypheix" | b"ftypheim" | b"ftypheis" | b"ftyphevc" | b"ftyphevx" => {
            Some(InputFormat::Heic)
        }
        b"ftypmif1" | b"ftypmif2" | b"ftypmsf1" => Some(InputFormat::Heif),
        _ => None,
    }
}

fn map_image_format(fmt: ImageFormat) -> Result<ResolvedFormat, AppError> {
    match fmt {
        ImageFormat::Jpeg => Ok(ResolvedFormat::Jpeg),
        ImageFormat::Png => Ok(ResolvedFormat::Png),
        ImageFormat::WebP => Ok(ResolvedFormat::Webp),
        ImageFormat::Gif => Ok(ResolvedFormat::Gif),
        ImageFormat::Tiff => Ok(ResolvedFormat::Tiff),
        ImageFormat::Bmp | ImageFormat::Ico => Ok(ResolvedFormat::Png),
        other => Err(AppError::UnsupportedFormat(format!("{other:?}"))),
    }
}

fn sniff_color_info(bytes: &[u8], format: ResolvedFormat) -> (u8, bool, &'static str) {
    let inspected_space = color::inspect_color_and_metadata(bytes, format, false).space;
    match format {
        ResolvedFormat::Jpeg => {
            let mut dec = jpeg_decoder::Decoder::new(Cursor::new(bytes));
            if dec.read_info().is_ok()
                && let Some(info) = dec.info()
            {
                return match info.pixel_format {
                    jpeg_decoder::PixelFormat::L8 | jpeg_decoder::PixelFormat::L16 => {
                        (1, false, "b-w")
                    }
                    jpeg_decoder::PixelFormat::CMYK32 => (3, false, "cmyk"),
                    _ => (3, false, inspected_space),
                };
            }
            (3, false, inspected_space)
        }
        ResolvedFormat::Png => {
            // PNG IHDR byte 25 is color_type: 0=Gray, 2=RGB, 3=Indexed, 4=GrayAlpha, 6=RGBA
            if bytes.len() >= 29 && &bytes[12..16] == b"IHDR" {
                return match bytes[25] {
                    0 => (1, false, "b-w"),
                    2 => (3, false, inspected_space),
                    4 => (2, true, "b-w"),
                    6 => (4, true, inspected_space),
                    _ => (4, true, inspected_space),
                };
            }
            (4, true, inspected_space)
        }
        ResolvedFormat::Webp
        | ResolvedFormat::Gif
        | ResolvedFormat::Tiff
        | ResolvedFormat::Avif
        | ResolvedFormat::Blurhash
        | ResolvedFormat::Thumbhash => (4, true, inspected_space),
    }
}

fn read_exif_orientation(bytes: &[u8]) -> Option<u8> {
    let exif_reader = exif::Reader::new();
    let exif = exif_reader
        .read_from_container(&mut Cursor::new(bytes))
        .ok()?;
    let field = exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY)?;
    let val = field.value.get_uint(0)? as u8;
    if (1..=8).contains(&val) {
        Some(val)
    } else {
        Some(1)
    }
}

/// Decodes JPEGs with optional IDCT scaling and preserves the native channel layout.
pub fn decode_pixels(
    bytes: &[u8],
    meta: &ImageMetadata,
    idct_scale_hint: Option<(u16, u16)>,
    max_alloc_bytes: u64,
) -> Result<PixelBuffer, AppError> {
    if meta.format == InputFormat::Encodable(ResolvedFormat::Jpeg) {
        let mut decoder = jpeg_decoder::Decoder::new(Cursor::new(bytes));
        let header = decoder.read_info();
        let mut buf = if let Some(buf) = decoder
            .info()
            .filter(|info| {
                header.is_ok()
                    && info.pixel_format == jpeg_decoder::PixelFormat::RGB24
                    && info.coding_process == jpeg_decoder::CodingProcess::DctProgressive
            })
            .and_then(|_| {
                try_decode_progressive_jpeg(bytes, meta, idct_scale_hint, max_alloc_bytes)
            }) {
            buf
        } else if let Some((req_w, req_h)) = idct_scale_hint {
            header.map_err(|e| AppError::Processing(format!("jpeg header error: {e}")))?;
            decode_jpeg_scaled_idct(decoder, req_w, req_h)?
        } else {
            decode_jpeg_simd(bytes, meta.channels == 1)?
        };
        apply_source_color_transform(&mut buf, bytes, ResolvedFormat::Jpeg, meta.space);
        return Ok(buf);
    }

    #[cfg(not(target_arch = "wasm32"))]
    if meta.format == InputFormat::Encodable(ResolvedFormat::Avif) {
        return crate::engine::avif::decode_avif(bytes, meta.space, max_alloc_bytes);
    }

    if meta.format.is_heif() {
        let max_pixels = max_alloc_bytes / HEIF_DECODE_BYTES_PER_PIXEL;
        if u64::from(meta.width) * u64::from(meta.height) > max_pixels {
            return Err(AppError::ImageBomb(
                "HEIF decode exceeds the pixel memory budget".into(),
            ));
        }
        let options = heifer::Options::new()
            .with_max_threads(1)
            .with_max_pixels(max_pixels)
            .with_fallback_to_coded_color(true);
        let image = heifer::decode_srgb_rgba8(bytes, &options)
            .map_err(|e| AppError::Processing(format!("HEIF decode failed: {e}")))?;
        return Ok(PixelBuffer::new(
            image.width,
            image.height,
            ChannelLayout::Rgba8,
            image.data,
        ));
    }

    #[cfg(feature = "jxl")]
    if meta.format == InputFormat::Jxl {
        return crate::engine::jxl::decode_jxl(bytes, max_alloc_bytes);
    }

    #[cfg(not(feature = "jxl"))]
    if meta.format == InputFormat::Jxl {
        return Err(AppError::UnsupportedFormat(
            "JPEG XL support is disabled in this build".into(),
        ));
    }

    #[cfg(feature = "svg")]
    if meta.format == InputFormat::Svg {
        return crate::engine::svg::rasterize_svg(bytes, None, max_alloc_bytes, None);
    }

    let mut limits = Limits::default();
    limits.max_alloc = Some(max_alloc_bytes);

    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| AppError::Processing(e.to_string()))?;
    reader.limits(limits);

    let dyn_img = reader
        .decode()
        .map_err(|e| AppError::Processing(format!("decode failed: {e}")))?;

    let mut buf = dynamic_image_to_native_buffer(dyn_img);
    if let InputFormat::Encodable(fmt) = meta.format {
        apply_source_color_transform(&mut buf, bytes, fmt, meta.space);
    }
    Ok(buf)
}

pub(crate) fn apply_source_color_transform(
    buf: &mut PixelBuffer,
    bytes: &[u8],
    format: ResolvedFormat,
    sniffed_space: &'static str,
) {
    // Fast-path: standard sRGB images skip ICC extraction and moxcms LUT setup completely.
    if sniffed_space == "srgb" {
        return;
    }
    let src_color = color::inspect_color_and_metadata(bytes, format, false);
    if src_color.icc_profile.is_some() || src_color.cicp.is_some() {
        color::convert_pixels_to_srgb_inplace(
            buf,
            src_color.icc_profile.as_deref(),
            src_color.cicp,
        );
    }
}

fn try_decode_progressive_jpeg(
    bytes: &[u8],
    meta: &ImageMetadata,
    hint: Option<(u16, u16)>,
    max_alloc_bytes: u64,
) -> Option<PixelBuffer> {
    let max_pixels = u64::from(meta.width) * u64::from(meta.height);
    // Skip scanning when the decoder's estimate already exceeds the budget: 3 RGB, 3 plane, and 6 coefficient bytes per pixel.
    if max_pixels > max_alloc_bytes / 12 {
        return None;
    }
    let limits = DecodeLimits {
        max_width: meta.width as usize,
        max_height: meta.height as usize,
        max_pixels,
        max_scans: DecoderOptions::default().jpeg_get_max_scans(),
        max_memory: Some(max_alloc_bytes),
    };
    let mut decoder = libjpeg_turbo_rs::Decoder::new_with_limits(bytes, limits).ok()?;
    decoder.set_output_format(libjpeg_turbo_rs::PixelFormat::Rgb);
    if let Some((req_w, req_h)) = hint {
        let factors: &[(u32, u32)] = if cfg!(target_arch = "wasm32") {
            &[(1, 8), (1, 4), (3, 8), (1, 2)]
        } else {
            &[(1, 8), (1, 4), (1, 2)]
        };
        for &(numerator, denominator) in factors {
            let scale = ScalingFactor::try_new(numerator, denominator).ok()?;
            let width_fits = scale.scale_dim(meta.width as usize) >= usize::from(req_w.max(1));
            let height_fits = scale.scale_dim(meta.height as usize) >= usize::from(req_h.max(1));
            let fits = if cfg!(target_arch = "wasm32") {
                width_fits && height_fits
            } else {
                // Match jpeg-decoder's scale selection used by the native planner.
                width_fits || height_fits
            };
            if fits {
                decoder.set_scale(scale);
                break;
            }
        }
    }
    let image = decoder.decode_image().ok()?;
    Some(PixelBuffer::new(
        image.width as u32,
        image.height as u32,
        ChannelLayout::Rgb8,
        image.data,
    ))
}

fn decode_jpeg_scaled_idct(
    mut decoder: jpeg_decoder::Decoder<Cursor<&[u8]>>,
    req_w: u16,
    req_h: u16,
) -> Result<PixelBuffer, AppError> {
    let req_w = req_w.max(1);
    let req_h = req_h.max(1);
    let scale_error = |e| AppError::Processing(format!("jpeg IDCT scale error: {e}"));
    let (scaled_w, scaled_h) = decoder.scale(req_w, req_h).map_err(scale_error)?;
    if cfg!(target_arch = "wasm32") {
        // jpeg-decoder accepts a match on either axis. Require the missing axis too.
        if scaled_w < req_w {
            decoder.scale(req_w, u16::MAX).map_err(scale_error)?;
        } else if scaled_h < req_h {
            decoder.scale(u16::MAX, req_h).map_err(scale_error)?;
        }
    }

    let pixels = decoder.decode().map_err(|e| match e {
        jpeg_decoder::Error::Io(ref io) if io.kind() == ErrorKind::UnexpectedEof => {
            incomplete_jpeg()
        }
        _ => AppError::Processing(format!("jpeg IDCT decode error: {e}")),
    })?;

    let info = decoder
        .info()
        .ok_or_else(|| AppError::Processing("missing jpeg info".to_string()))?;

    let w = u32::from(info.width);
    let h = u32::from(info.height);

    match info.pixel_format {
        jpeg_decoder::PixelFormat::L8 => Ok(PixelBuffer::new(w, h, ChannelLayout::L8, pixels)),
        jpeg_decoder::PixelFormat::L16 => {
            let mut l8 = Vec::with_capacity((w as usize) * (h as usize));
            for pair in pixels.as_chunks::<2>().0 {
                let val = u16::from_ne_bytes([pair[0], pair[1]]);
                l8.push((val >> 8) as u8);
            }
            Ok(PixelBuffer::new(w, h, ChannelLayout::L8, l8))
        }
        jpeg_decoder::PixelFormat::RGB24 => Ok(PixelBuffer::new(w, h, ChannelLayout::Rgb8, pixels)),
        jpeg_decoder::PixelFormat::CMYK32 => {
            let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
            for cmyk in pixels.as_chunks::<4>().0 {
                let c = 255u16 - cmyk[0] as u16;
                let m = 255u16 - cmyk[1] as u16;
                let y = 255u16 - cmyk[2] as u16;
                let k = 255u16 - cmyk[3] as u16;
                rgb.push(((c * k + 127) / 255) as u8);
                rgb.push(((m * k + 127) / 255) as u8);
                rgb.push(((y * k + 127) / 255) as u8);
            }
            Ok(PixelBuffer::new(w, h, ChannelLayout::Rgb8, rgb))
        }
    }
}

fn decode_jpeg_simd(bytes: &[u8], is_luma: bool) -> Result<PixelBuffer, AppError> {
    use zune_core::colorspace::ColorSpace;

    let out_cs = if is_luma {
        ColorSpace::Luma
    } else {
        ColorSpace::RGB
    };
    let opts = DecoderOptions::default().jpeg_set_out_colorspace(out_cs);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(bytes, opts);
    decoder
        .decode_headers()
        .map_err(|e| AppError::Processing(format!("zune-jpeg header error: {e:?}")))?;

    let pixels = decoder.decode().map_err(|e| match e {
        DecodeErrors::ExhaustedData => incomplete_jpeg(),
        _ => AppError::Processing(format!("zune-jpeg decode error: {e:?}")),
    })?;

    let (w, h) = decoder
        .dimensions()
        .ok_or_else(|| AppError::Processing("missing zune-jpeg dimensions".to_string()))?;

    let layout = if out_cs == ColorSpace::Luma {
        ChannelLayout::L8
    } else {
        ChannelLayout::Rgb8
    };

    Ok(PixelBuffer::new(w as u32, h as u32, layout, pixels))
}

fn incomplete_jpeg() -> AppError {
    AppError::Processing("JPEG file is incomplete. Download or export the original again.".into())
}

fn dynamic_image_to_native_buffer(img: DynamicImage) -> PixelBuffer {
    let w = img.width();
    let h = img.height();
    match img {
        DynamicImage::ImageLuma8(buf) => PixelBuffer::new(w, h, ChannelLayout::L8, buf.into_raw()),
        DynamicImage::ImageLumaA8(buf) => {
            PixelBuffer::new(w, h, ChannelLayout::La8, buf.into_raw())
        }
        DynamicImage::ImageRgb8(buf) => PixelBuffer::new(w, h, ChannelLayout::Rgb8, buf.into_raw()),
        DynamicImage::ImageRgba8(buf) => {
            PixelBuffer::new(w, h, ChannelLayout::Rgba8, buf.into_raw())
        }
        other => {
            if other.color().has_alpha() {
                PixelBuffer::new(w, h, ChannelLayout::Rgba8, other.into_rgba8().into_raw())
            } else {
                PixelBuffer::new(w, h, ChannelLayout::Rgb8, other.into_rgb8().into_raw())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_incomplete_jpeg_when_pixel_data_is_truncated() {
        let mut jpeg = Vec::new();
        let mut encoder = jpeg_encoder::Encoder::new(&mut jpeg, 82);
        encoder.set_restart_interval(4);
        encoder
            .encode(
                &[128; 256 * 256 * 3],
                256,
                256,
                jpeg_encoder::ColorType::Rgb,
            )
            .unwrap();
        let scan = jpeg
            .windows(2)
            .position(|marker| marker == b"\xff\xda")
            .unwrap();
        let scan_header = u16::from_be_bytes([jpeg[scan + 2], jpeg[scan + 3]]);
        jpeg.truncate(scan + 2 + usize::from(scan_header) + 64);

        let budget = 1024 * 1024;
        let meta = sniff_header(&jpeg, 1024, budget).unwrap();
        assert_eq!((meta.width, meta.height), (256, 256));
        for hint in [None, Some((32, 32))] {
            let error = decode_pixels(&jpeg, &meta, hint, budget).err().unwrap();
            assert!(
                error.to_string().contains("JPEG file is incomplete"),
                "{error}"
            );
        }
    }

    #[test]
    fn progressive_rgb_preserves_idct_dimensions_and_budget_fallback() {
        let (width, height) = (81u16, 65u16);
        let mut jpeg = Vec::new();
        let mut encoder = jpeg_encoder::Encoder::new(&mut jpeg, 82);
        encoder.set_progressive(true);
        encoder
            .encode(
                &[128; 81 * 65 * 3],
                width,
                height,
                jpeg_encoder::ColorType::Rgb,
            )
            .unwrap();
        let meta = sniff_header(&jpeg, 1024, 1024 * 1024).unwrap();
        let budget = 1024 * 1024;
        for (hint, dims) in [
            (None, (81, 65)),
            (Some((100, 9)), (11, 9)),
            (Some((21, 18)), (21, 17)),
            (Some((22, 18)), (41, 33)),
            (Some((42, 34)), (81, 65)),
        ] {
            let fast = try_decode_progressive_jpeg(&jpeg, &meta, hint, budget).unwrap();
            let decoded = decode_pixels(&jpeg, &meta, hint, budget).unwrap();
            assert_eq!((decoded.width, decoded.height), dims);
            assert_eq!(decoded.layout, ChannelLayout::Rgb8);
            assert_eq!(decoded.data, fast.data);
            assert!(decoded.data.iter().all(|&sample| sample == 128));
        }

        let hint = (21, 18);
        assert!(try_decode_progressive_jpeg(&jpeg, &meta, Some(hint), 1024).is_none());
        let decoded = decode_pixels(&jpeg, &meta, Some(hint), 1024).unwrap();
        let fallback = decode_jpeg_scaled_idct(
            jpeg_decoder::Decoder::new(Cursor::new(&jpeg)),
            hint.0,
            hint.1,
        )
        .unwrap();
        assert_eq!((decoded.width, decoded.height), (21, 17));
        assert_eq!(decoded.data, fallback.data);
    }

    #[test]
    fn test_sniff_and_decode_all_raster_formats_and_errors() {
        let img = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            24,
            16,
            image::Rgba([20, 140, 230, 200]),
        ));

        for fmt in [
            image::ImageFormat::Png,
            image::ImageFormat::Gif,
            image::ImageFormat::WebP,
            image::ImageFormat::Tiff,
            image::ImageFormat::Bmp,
            image::ImageFormat::Ico,
        ] {
            let mut bytes = Vec::new();
            img.write_to(&mut Cursor::new(&mut bytes), fmt).unwrap();
            let meta = sniff_header(&bytes, 1024, 1_000_000).unwrap();
            assert_eq!((meta.width, meta.height), (24, 16), "format {fmt:?}");
            let decoded = decode_pixels(&bytes, &meta, None, 1_000_000).unwrap();
            assert_eq!((decoded.width, decoded.height), (24, 16), "format {fmt:?}");
        }

        // Dimension & pixel bomb rejection + corrupt bytes error
        let mut tiny_png = Vec::new();
        img.write_to(&mut Cursor::new(&mut tiny_png), image::ImageFormat::Png)
            .unwrap();
        assert!(sniff_header(&tiny_png, 10, 1_000_000).is_err());
        assert!(sniff_header(&tiny_png, 1024, 100).is_err());
        assert!(sniff_header(b"not-an-image", 1024, 1_000_000).is_err());

        // Grayscale & GrayAlpha PNG + Grayscale JPEG + Unsupported PNM + SVG/JXL decode_pixels
        let luma =
            image::DynamicImage::ImageLuma8(image::GrayImage::from_pixel(8, 6, image::Luma([120])));
        let mut luma_png = Vec::new();
        luma.write_to(&mut Cursor::new(&mut luma_png), image::ImageFormat::Png)
            .unwrap();
        let luma_meta = sniff_header(&luma_png, 1024, 1_000_000).unwrap();
        assert_eq!(
            (luma_meta.channels, luma_meta.has_alpha, luma_meta.space),
            (1, false, "b-w")
        );

        let mut luma_jpg = Vec::new();
        luma.write_to(&mut Cursor::new(&mut luma_jpg), image::ImageFormat::Jpeg)
            .unwrap();
        let jpg_meta = sniff_header(&luma_jpg, 1024, 1_000_000).unwrap();
        assert_eq!((jpg_meta.channels, jpg_meta.space), (1, "b-w"));
        assert_eq!(
            decode_pixels(&luma_jpg, &jpg_meta, None, 1_000_000)
                .unwrap()
                .layout,
            ChannelLayout::L8
        );

        let la = image::DynamicImage::ImageLumaA8(image::GrayAlphaImage::from_pixel(
            8,
            6,
            image::LumaA([120, 180]),
        ));
        let mut la_png = Vec::new();
        la.write_to(&mut Cursor::new(&mut la_png), image::ImageFormat::Png)
            .unwrap();
        let la_meta = sniff_header(&la_png, 1024, 1_000_000).unwrap();
        assert_eq!(
            (la_meta.channels, la_meta.has_alpha, la_meta.space),
            (2, true, "b-w")
        );

        // PNM (unsupported format)
        assert!(matches!(
            sniff_header(b"P6\n2 2\n255\n000000000000", 1024, 1_000_000),
            Err(AppError::UnsupportedFormat(_))
        ));

        // oriented_dimensions & decode_pixels SVG
        let mut rot_meta = la_meta.clone();
        rot_meta.orientation = 6;
        assert_eq!(rot_meta.oriented_dimensions(true), (6, 8));
        assert_eq!(rot_meta.oriented_dimensions(false), (8, 6));

        let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"12\" height=\"10\"><rect width=\"12\" height=\"10\" fill=\"red\"/></svg>";
        let svg_meta = sniff_header(svg, 1024, 1_000_000).unwrap();
        assert_eq!(svg_meta.format, InputFormat::Svg);
        let svg_buf = decode_pixels(svg, &svg_meta, None, 1_000_000).unwrap();
        assert_eq!((svg_buf.width, svg_buf.height), (12, 10));

        const RGB_JXL: &[u8] = &[
            255, 10, 8, 16, 16, 80, 92, 8, 8, 0, 1, 0, 60, 0, 75, 24, 139, 21, 194, 65, 25, 94, 32,
            0, 128, 8, 32, 8, 6,
        ];
        let jxl_meta = sniff_header(RGB_JXL, 1024, 1_000_000).unwrap();
        assert_eq!(jxl_meta.format, InputFormat::Jxl);
        let jxl_buf = decode_pixels(RGB_JXL, &jxl_meta, None, 1_000_000).unwrap();
        assert_eq!((jxl_buf.width, jxl_buf.height), (2, 2));

        // Grayscale JPEG with IDCT hint + HEIF tight memory budget guard
        let luma_idct = decode_pixels(&luma_jpg, &jpg_meta, Some((4, 4)), 1_000_000).unwrap();
        assert_eq!(luma_idct.layout, ChannelLayout::L8);
        let heif_meta = ImageMetadata {
            width: 100,
            height: 100,
            format: InputFormat::Heic,
            channels: 3,
            has_alpha: false,
            orientation: 1,
            space: "srgb",
            png_interlaced: false,
            frame_count: 1,
        };
        assert!(matches!(
            decode_pixels(&[], &heif_meta, None, 10),
            Err(AppError::ImageBomb(_))
        ));

        // validate_dimensions 0x0 error + decode_jpeg_simd truncated ExhaustedData
        assert!(validate_dimensions(0, 10, 100, 1000).is_err());
        let trunc_jpg = &luma_jpg[..20.min(luma_jpg.len())];
        assert!(decode_jpeg_simd(trunc_jpg, true).is_err());
    }
}
