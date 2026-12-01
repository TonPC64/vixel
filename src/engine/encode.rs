use crate::engine::buffer::{ChannelLayout, PixelBuffer, encode_with_scratch};
use crate::engine::ops::ResolvedFormat;
use crate::error::AppError;
use bytes::Bytes;
use image::codecs::gif::GifEncoder;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType as PngFilter, PngEncoder};
use image::codecs::tiff::TiffEncoder;
use image::codecs::webp::WebPEncoder;
use image::{ExtendedColorType, ImageEncoder};
use rgb::FromSlice;
use std::io::Cursor;

pub fn encode_buffer(
    mut buf: PixelBuffer,
    format: ResolvedFormat,
    quality: u8,
) -> Result<Bytes, AppError> {
    let quality = quality.clamp(1, 100);
    let est_cap = (buf.byte_len() / 4).clamp(4096, 4 * 1024 * 1024);

    match format {
        ResolvedFormat::Jpeg => {
            if buf.layout.has_alpha() {
                buf.flatten_alpha_for_opaque_target();
            }
            let color_type = to_extended_color_type(buf.layout);
            encode_with_scratch(est_cap, |out| {
                let mut enc = JpegEncoder::new_with_quality(out, quality);
                enc.encode(&buf.data, buf.width, buf.height, color_type)
                    .map_err(|e| AppError::Processing(format!("jpeg encode error: {e}")))
            })
        }
        ResolvedFormat::Png => {
            let color_type = to_extended_color_type(buf.layout);
            encode_with_scratch(est_cap, |out| {
                let enc =
                    PngEncoder::new_with_quality(out, CompressionType::Fast, PngFilter::Adaptive);
                enc.write_image(&buf.data, buf.width, buf.height, color_type)
                    .map_err(|e| AppError::Processing(format!("png encode error: {e}")))
            })
        }
        ResolvedFormat::Webp => {
            let color_type = to_extended_color_type(buf.layout);
            encode_with_scratch(est_cap, |out| {
                let enc = WebPEncoder::new_lossless(out);
                enc.write_image(&buf.data, buf.width, buf.height, color_type)
                    .map_err(|e| AppError::Processing(format!("webp encode error: {e}")))
            })
        }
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
    }
}

fn to_extended_color_type(layout: ChannelLayout) -> ExtendedColorType {
    match layout {
        ChannelLayout::L8 => ExtendedColorType::L8,
        ChannelLayout::La8 => ExtendedColorType::La8,
        ChannelLayout::Rgb8 => ExtendedColorType::Rgb8,
        ChannelLayout::Rgba8 => ExtendedColorType::Rgba8,
    }
}
