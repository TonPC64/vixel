use crate::engine::buffer::PixelBuffer;
use crate::engine::decode::{ImageInfo, InputFormat, decode_pixels, sniff_header};
use crate::engine::encode::encode_buffer;
use crate::engine::filter::apply_exif_orientation;
use crate::engine::ops::{
    FitMode, Gravity, Operation, OutputFormat, ResolvedFormat, TransformRequest,
};
use crate::engine::planner::{build_plan, estimate_resize_dims};
use crate::engine::resize::{contain_dimensions, execute_resize};
use crate::engine::{resolve_target_format, run_pipeline_pixels, run_pipeline_sync};
use js_sys::Uint8Array;
use wasm_bindgen::prelude::*;

const MAX_DIMENSION: u32 = 8_192;
const MAX_PIXELS: u64 = 24_000_000;
const MAX_INPUT_BYTES: u32 = 32 * 1024 * 1024;
const DECODE_BUDGET_BYTES: u64 = 256 * 1024 * 1024;
const DEFAULT_QUALITY: u8 = 82;
const MAX_PIPELINE_OPS: usize = 16;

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

/// Reads header metadata without decoding pixels and returns JSON matching `/info` and `vixel img info`.
#[wasm_bindgen]
pub fn image_info(input: &Uint8Array) -> Result<String, JsError> {
    check_input_size(input)?;
    let metadata = sniff_header(&input.to_vec(), u32::MAX, u64::MAX)?;
    let info = ImageInfo::from(metadata);
    serde_json::to_string(&info).map_err(|e| JsError::new(&e.to_string()))
}

/// Computes a compact BlurHash placeholder string (`components_x` and `components_y` in `1..=9`, default `4x3`).
/// Uses 1/8 scaled JPEG IDCT shrink-on-decode when possible.
#[wasm_bindgen]
pub fn blurhash(
    input: &Uint8Array,
    components_x: Option<u8>,
    components_y: Option<u8>,
) -> Result<String, JsError> {
    check_input_size(input)?;
    let cx = components_x.unwrap_or(4);
    let cy = components_y.unwrap_or(3);
    if !(1..=9).contains(&cx) || !(1..=9).contains(&cy) {
        return Err(JsError::new(
            "blurhash components must be integers from 1 to 9",
        ));
    }
    let bytes = input.to_vec();
    let metadata = sniff_header(&bytes, MAX_DIMENSION, MAX_PIXELS)?;
    let req = TransformRequest {
        output_format: OutputFormat::Blurhash,
        blurhash_components: Some((cx, cy)),
        ..Default::default()
    };
    let plan = build_plan(&metadata, &req, ResolvedFormat::Blurhash, DEFAULT_QUALITY);
    let out = run_pipeline_sync(&bytes, &metadata, &req, &plan, DECODE_BUDGET_BYTES)?;
    String::from_utf8(out.bytes.to_vec()).map_err(|e| JsError::new(&e.to_string()))
}

/// Computes a base64-encoded ThumbHash placeholder string for an image, preserving aspect ratio and alpha.
#[wasm_bindgen]
pub fn thumbhash(input: &Uint8Array) -> Result<String, JsError> {
    check_input_size(input)?;
    let bytes = input.to_vec();
    let metadata = sniff_header(&bytes, MAX_DIMENSION, MAX_PIXELS)?;
    let req = TransformRequest {
        output_format: OutputFormat::Thumbhash,
        ..Default::default()
    };
    let plan = build_plan(&metadata, &req, ResolvedFormat::Thumbhash, DEFAULT_QUALITY);
    let out = run_pipeline_sync(&bytes, &metadata, &req, &plan, DECODE_BUDGET_BYTES)?;
    String::from_utf8(out.bytes.to_vec()).map_err(|e| JsError::new(&e.to_string()))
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
        .filter(|format| {
            !matches!(
                *format,
                ResolvedFormat::Avif | ResolvedFormat::Blurhash | ResolvedFormat::Thumbhash
            )
        })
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

/// Executes a full Vixel `TransformRequest` JSON pipeline and encodes the output image.
#[wasm_bindgen]
pub fn transform(input: &Uint8Array, request_json: &str) -> Result<Vec<u8>, JsError> {
    check_input_size(input)?;
    let req: TransformRequest = serde_json::from_str(request_json)
        .map_err(|e| JsError::new(&format!("invalid transform request JSON: {e}")))?;
    let bytes = input.to_vec();
    let metadata = sniff_header(&bytes, MAX_DIMENSION, MAX_PIXELS)?;
    let target_format =
        resolve_target_format(req.output_format, None, metadata.format.default_output());
    if target_format == ResolvedFormat::Avif {
        return Err(JsError::new(
            "choose jpeg, png, webp, gif, tiff, blurhash, or thumbhash output",
        ));
    }
    validate_transform_request(&req, &metadata)?;
    let plan = build_plan(&metadata, &req, target_format, DEFAULT_QUALITY);
    let out = run_pipeline_sync(&bytes, &metadata, &req, &plan, DECODE_BUDGET_BYTES)?;
    Ok(out.bytes.into())
}

/// Executes a full Vixel `TransformRequest` JSON pipeline and returns RGBA pixels for external encoders.
#[wasm_bindgen]
pub fn transform_rgba(input: &Uint8Array, request_json: &str) -> Result<RgbaImage, JsError> {
    check_input_size(input)?;
    let req: TransformRequest = serde_json::from_str(request_json)
        .map_err(|e| JsError::new(&format!("invalid transform request JSON: {e}")))?;
    let bytes = input.to_vec();
    let metadata = sniff_header(&bytes, MAX_DIMENSION, MAX_PIXELS)?;
    validate_transform_request(&req, &metadata)?;
    let plan = build_plan(&metadata, &req, ResolvedFormat::Png, DEFAULT_QUALITY);
    let mut pixels = run_pipeline_pixels(&bytes, &metadata, &req, &plan, DECODE_BUDGET_BYTES)?;
    pixels.ensure_rgba8();
    Ok(RgbaImage {
        width: pixels.width,
        height: pixels.height,
        data: pixels.data,
    })
}

fn validate_transform_request(
    req: &TransformRequest,
    meta: &crate::engine::decode::ImageMetadata,
) -> Result<(), JsError> {
    if req.ops.len() > MAX_PIPELINE_OPS {
        return Err(JsError::new("pipeline may contain at most 16 operations"));
    }
    if let Some(q) = req.quality
        && !(1..=100).contains(&q)
    {
        return Err(JsError::new("quality must be an integer from 1 to 100"));
    }
    if let Some((cx, cy)) = req.blurhash_components
        && (!(1..=9).contains(&cx) || !(1..=9).contains(&cy))
    {
        return Err(JsError::new(
            "blurhash components must be integers from 1 to 9",
        ));
    }

    let (mut cur_w, mut cur_h) = meta.oriented_dimensions(req.auto_orient);
    for op in &req.ops {
        match op {
            Operation::AutoRotate => {
                if !req.auto_orient {
                    (cur_w, cur_h) = meta.oriented_dimensions(true);
                }
            }
            Operation::Extract {
                left,
                top,
                width,
                height,
            } => {
                if *width == 0 || *height == 0 || *width > MAX_DIMENSION || *height > MAX_DIMENSION
                {
                    return Err(JsError::new(
                        "extract width and height must be integers from 1 to 8192",
                    ));
                }
                if *left >= cur_w || *top >= cur_h {
                    return Err(JsError::new(&format!(
                        "extract offset ({left}, {top}) is outside {cur_w}x{cur_h} image"
                    )));
                }
                cur_w = (*width).min(cur_w - *left);
                cur_h = (*height).min(cur_h - *top);
            }
            Operation::Trim { .. } => {}
            Operation::Extend { width, height, .. } => {
                if *width == 0 || *height == 0 || *width > MAX_DIMENSION || *height > MAX_DIMENSION
                {
                    return Err(JsError::new(
                        "extend width and height must be integers from 1 to 8192",
                    ));
                }
                cur_w = cur_w.max(*width);
                cur_h = cur_h.max(*height);
            }
            Operation::Resize {
                width,
                height,
                scale,
                enlarge,
                ..
            } => {
                for d in [width, height].into_iter().flatten() {
                    if *d == 0 || *d > MAX_DIMENSION {
                        return Err(JsError::new(
                            "resize bounds must be integers from 1 to 8192",
                        ));
                    }
                }
                if let Some(s) = scale
                    && (!s.is_finite() || !(0.01..=8.0).contains(s))
                {
                    return Err(JsError::new("scale must be between 0.01 and 8.0"));
                }
                let (nw, nh) =
                    estimate_resize_dims(cur_w, cur_h, *width, *height, *scale, *enlarge);
                if nw > MAX_DIMENSION
                    || nh > MAX_DIMENSION
                    || u64::from(nw) * u64::from(nh) > MAX_PIXELS
                {
                    return Err(JsError::new(
                        "resized dimensions exceed 8192 px or 24 MP browser limit",
                    ));
                }
                cur_w = nw;
                cur_h = nh;
            }
            Operation::Rotate { angle } => {
                if angle.swaps_axes() {
                    std::mem::swap(&mut cur_w, &mut cur_h);
                }
            }
            Operation::Blur { sigma } | Operation::Sharpen { sigma } => {
                if !sigma.is_finite() || *sigma <= 0.0 {
                    return Err(JsError::new("filter sigma must be a positive number"));
                }
            }
            Operation::FlipHorizontal | Operation::FlipVertical | Operation::Grayscale => {}
            Operation::WatermarkText { opacity, scale, .. } => {
                if !opacity.is_finite() || !scale.is_finite() {
                    return Err(JsError::new("watermark opacity and scale must be finite"));
                }
            }
            Operation::WatermarkImage {
                source,
                opacity,
                scale,
                x_offset_pct,
                y_offset_pct,
                ..
            } => {
                if !opacity.is_finite()
                    || !scale.is_finite()
                    || !x_offset_pct.is_finite()
                    || !y_offset_pct.is_finite()
                {
                    return Err(JsError::new(
                        "watermark opacity, scale, and percentage offsets must be finite",
                    ));
                }
                if !source.starts_with("data:") {
                    return Err(JsError::new(
                        "watermarkimage in WASM requires a data:...;base64,... source URI",
                    ));
                }
            }
        }
    }
    Ok(())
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
