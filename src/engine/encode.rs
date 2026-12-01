use crate::engine::buffer::{ChannelLayout, PixelBuffer, encode_with_scratch};
use crate::engine::ops::ResolvedFormat;
use crate::error::AppError;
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
                enc.encode(&buf.data, w, h, color_type)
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
}
