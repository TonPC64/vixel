use crate::engine::decode::sniff_header;
use crate::engine::ops::{FitMode, Gravity, Operation, ResolvedFormat, TransformRequest};
use crate::engine::planner::build_plan;
use crate::engine::run_pipeline_sync;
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
    for dimension in [max_width, max_height] {
        if !(1.0..=f64::from(MAX_DIMENSION)).contains(&dimension) || dimension.fract() != 0.0 {
            return Err(JsError::new(
                "resize bounds must be integers from 1 to 8192",
            ));
        }
    }
    let quality = quality.unwrap_or(82.0);
    if !(1.0..=100.0).contains(&quality) || quality.fract() != 0.0 {
        return Err(JsError::new("quality must be an integer from 1 to 100"));
    }
    let format = ResolvedFormat::from_name(format)
        .filter(|format| *format != ResolvedFormat::Avif)
        .ok_or_else(|| JsError::new("choose jpeg, png, webp, gif, or tiff output"))?;

    let bytes = input.to_vec();
    let metadata = sniff_header(&bytes, MAX_DIMENSION, MAX_PIXELS)?;
    let request = TransformRequest {
        ops: vec![Operation::Resize {
            width: Some(max_width as u32),
            height: Some(max_height as u32),
            scale: None,
            fit: FitMode::Contain,
            gravity: Gravity::Center,
            enlarge: false,
        }],
        output_format: format.into(),
        ..Default::default()
    };
    let plan = build_plan(&metadata, &request, format, quality as u8);
    let result = run_pipeline_sync(&bytes, &metadata, &request, &plan, DECODE_BUDGET_BYTES)?;
    Ok(result.bytes.into())
}
