use crate::engine::buffer::PixelBuffer;
use crate::engine::decode::{InputFormat, decode_pixels, sniff_header};
use crate::engine::encode::encode_buffer;
use crate::engine::filter::apply_exif_orientation;
use crate::engine::ops::{FitMode, Gravity, ResolvedFormat};
use crate::engine::resize::{contain_dimensions, execute_resize};
use js_sys::Uint8Array;
use wasm_bindgen::prelude::*;

const MAX_DIMENSION: u32 = 8_192;
const MAX_PIXELS: u64 = 24_000_000;
const MAX_INPUT_BYTES: u32 = 32 * 1024 * 1024;
const DECODE_BUDGET_BYTES: u64 = 256 * 1024 * 1024;

fn check_input_size(input: &Uint8Array) -> Result<(), JsError> {
    if input.length() > MAX_INPUT_BYTES {
        return Err(JsError::new("input image exceeds 32 MiB"));
    }
    Ok(())
}

/// Reads displayed source width and height without decoding the pixels.
#[wasm_bindgen]
pub fn image_dimensions(input: &Uint8Array) -> Result<Vec<u32>, JsError> {
    check_input_size(input)?;
    // Header inspection does not allocate a pixel buffer.
    let metadata = sniff_header(&input.to_vec(), u32::MAX, u64::MAX)?;
    let (width, height) = metadata.oriented_dimensions(true);
    Ok(vec![width, height])
}

/// Fits an image inside a bounding box without enlargement and encodes it into the requested format.
#[wasm_bindgen]
pub fn resize(
    input: &Uint8Array,
    max_width: f64,
    max_height: f64,
    format: &str,
    quality: Option<f64>,
) -> Result<Vec<u8>, JsError> {
    check_input_size(input)?;
    check_bounds(max_width, max_height)?;
    let quality = quality.unwrap_or(82.0);
    if !(1.0..=100.0).contains(&quality) || quality.fract() != 0.0 {
        return Err(JsError::new("quality must be an integer from 1 to 100"));
    }
    let format = ResolvedFormat::from_name(format)
        .filter(|format| *format != ResolvedFormat::Avif)
        .ok_or_else(|| JsError::new("choose jpeg, png, webp, gif, or tiff output"))?;
    let pixels = resize_pixels(&input.to_vec(), max_width, max_height)?;
    Ok(encode_buffer(pixels, format, quality as u8)?.into())
}

/// Resized pixels in row order, with four bytes per pixel and straight alpha.
#[wasm_bindgen]
pub struct RgbaImage {
    #[wasm_bindgen(readonly)]
    pub width: u32,
    #[wasm_bindgen(readonly)]
    pub height: u32,
    data: Vec<u8>,
}

#[wasm_bindgen]
impl RgbaImage {
    /// Consumes the result and returns its RGBA bytes as a Uint8Array.
    pub fn into_data(self) -> Vec<u8> {
        self.data
    }
}

/// Fits an image inside a bounding box and returns pixels for a caller-provided encoder.
#[wasm_bindgen]
pub fn resize_rgba(
    input: &Uint8Array,
    max_width: f64,
    max_height: f64,
) -> Result<RgbaImage, JsError> {
    check_input_size(input)?;
    check_bounds(max_width, max_height)?;
    let mut pixels = resize_pixels(&input.to_vec(), max_width, max_height)?;
    pixels.ensure_rgba8();
    Ok(RgbaImage {
        width: pixels.width,
        height: pixels.height,
        data: pixels.data,
    })
}

fn check_bounds(max_width: f64, max_height: f64) -> Result<(), JsError> {
    for dimension in [max_width, max_height] {
        if !(1.0..=f64::from(MAX_DIMENSION)).contains(&dimension) || dimension.fract() != 0.0 {
            return Err(JsError::new(
                "resize bounds must be integers from 1 to 8192",
            ));
        }
    }
    Ok(())
}

fn resize_pixels(bytes: &[u8], max_width: f64, max_height: f64) -> Result<PixelBuffer, JsError> {
    let metadata = sniff_header(bytes, MAX_DIMENSION, MAX_PIXELS)?;
    let (width, height) = metadata.oriented_dimensions(true);
    // Scaled JPEG dimensions round up. Fit to the original aspect ratio.
    let (target_w, target_h) =
        contain_dimensions(width, height, max_width as u32, max_height as u32, false);
    let (raw_w, raw_h) = if matches!(metadata.orientation, 5..=8) {
        (target_h, target_w)
    } else {
        (target_w, target_h)
    };
    let hint = (metadata.format == InputFormat::Encodable(ResolvedFormat::Jpeg)
        && raw_w <= metadata.width.div_ceil(2)
        && raw_h <= metadata.height.div_ceil(2))
    .then_some((raw_w as u16, raw_h as u16));
    let pixels = decode_pixels(bytes, &metadata, hint, DECODE_BUDGET_BYTES)?;
    let pixels = apply_exif_orientation(pixels, metadata.orientation);
    Ok(execute_resize(
        pixels,
        Some(target_w),
        Some(target_h),
        None,
        FitMode::Exact,
        Gravity::Center,
        false,
    )?)
}
