use crate::cache::key::{compute_cache_key, key_to_etag};
use crate::config::WatermarkPreset;
pub use crate::engine::decode::ImageInfo as InfoResponse;
use crate::engine::ops::{
    FitMode, Gravity, Operation, OutputFormat, Rotation, TransformRequest, parse_hex_rgba,
};
use crate::error::AppError;
use crate::server::AppState;
use crate::server::negotiate::{
    build_image_response, build_not_modified_response, matches_if_none_match,
    negotiate_auto_format, should_bypass_cache,
};
use crate::source::SourceRef;
use crate::source::upload::extract_upload_bytes;
use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, Method},
    response::Response,
};
use bytes::Bytes;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;
use utoipa::{IntoParams, ToSchema};

#[derive(Debug, Clone, Default, Deserialize, IntoParams, ToSchema)]
#[into_params(parameter_in = Query)]
#[serde(default)]
pub struct RestParams {
    pub url: Option<String>,
    pub file: Option<String>,
    pub s3: Option<String>,

    pub width: Option<u32>,
    pub height: Option<u32>,
    pub scale: Option<f32>,
    pub top: Option<u32>,
    pub left: Option<u32>,
    pub areawidth: Option<u32>,
    pub areaheight: Option<u32>,

    pub quality: Option<u8>,
    pub max_bytes: Option<usize>,
    pub auto_quality: Option<f32>,
    pub lossless: Option<bool>,
    pub png_quantize: Option<bool>,
    #[serde(alias = "format")]
    pub r#type: Option<String>,
    pub nocrop: Option<bool>,
    pub force: Option<bool>,
    pub enlarge: Option<bool>,
    pub gravity: Option<String>,
    pub rotate: Option<i32>,
    pub sigma: Option<f32>,
    pub text: Option<String>,
    pub image: Option<String>,
    pub preset: Option<String>,
    pub opacity: Option<f32>,
    pub x_offset: Option<i32>,
    pub y_offset: Option<i32>,
    pub x_offset_pct: Option<f32>,
    pub y_offset_pct: Option<f32>,
    pub rgb: Option<String>,
    pub bg: Option<String>,
    pub trim: Option<u8>,
    pub fit: Option<String>,
    pub stripmeta: Option<bool>,
    pub nocache: Option<bool>,
    pub blurhash: Option<bool>,
    pub thumbhash: Option<bool>,
    pub operations: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PipelineStepJson {
    operation: String,
    #[serde(default)]
    params: RestParams,
}

macro_rules! action_handler {
    ($fn_name:ident, $action:expr, $path:literal, $summary:literal) => {
        #[doc = $summary]
        #[utoipa::path(
            get,
            post,
            path = $path,
            tag = "Transform",
            params(RestParams),
            request_body(content = Vec<u8>, content_type = "application/octet-stream", description = "Optional raw image bytes or multipart/form-data upload (POST)"),
            responses(
                (status = 200, description = "Processed image binary or BlurHash string"),
                (status = 304, description = "Not modified (ETag matched)"),
                (status = 400, description = "Invalid parameters or image input"),
                (status = 401, description = "Missing or invalid API key")
            )
        )]
        pub async fn $fn_name(
            State(state): State<Arc<AppState>>,
            method: Method,
            headers: HeaderMap,
            Query(params): Query<RestParams>,
            body: Bytes,
        ) -> Result<Response, AppError> {
            execute_rest_action(state, $action, method, headers, params, body).await
        }
    };
}

action_handler!(
    handle_resize,
    "resize",
    "/resize",
    "Resize an image to target dimensions"
);
action_handler!(
    handle_fit,
    "fit",
    "/fit",
    "Fit an image within width/height bounds preserving aspect ratio"
);
action_handler!(
    handle_enlarge,
    "enlarge",
    "/enlarge",
    "Resize an image allowing upscaling"
);
action_handler!(
    handle_crop,
    "crop",
    "/crop",
    "Crop an image using dimensions and gravity"
);
action_handler!(
    handle_smartcrop,
    "smartcrop",
    "/smartcrop",
    "Entropy-guided smart crop"
);
action_handler!(
    handle_extract,
    "extract",
    "/extract",
    "Extract a rectangular region by coordinates"
);
action_handler!(
    handle_thumbnail,
    "thumbnail",
    "/thumbnail",
    "Generate a square or bounded thumbnail"
);
action_handler!(
    handle_rotate,
    "rotate",
    "/rotate",
    "Rotate an image by 90, 180, or 270 degrees"
);
action_handler!(
    handle_autorotate,
    "autorotate",
    "/autorotate",
    "Auto-orient an image using EXIF orientation"
);
action_handler!(handle_flip, "flip", "/flip", "Flip an image vertically");
action_handler!(handle_flop, "flop", "/flop", "Flop an image horizontally");
action_handler!(handle_blur, "blur", "/blur", "Apply Gaussian blur");
action_handler!(
    handle_sharpen,
    "sharpen",
    "/sharpen",
    "Apply sharpening filter"
);
action_handler!(
    handle_grayscale,
    "grayscale",
    "/grayscale",
    "Convert an image to grayscale"
);
action_handler!(
    handle_watermark,
    "watermark",
    "/watermark",
    "Overlay a text watermark"
);
action_handler!(
    handle_watermark_image,
    "watermarkimage",
    "/watermarkimage",
    "Overlay an image watermark"
);
action_handler!(
    handle_convert,
    "convert",
    "/convert",
    "Convert an image to another format"
);
action_handler!(
    handle_blurhash,
    "blurhash",
    "/blurhash",
    "Compute a BlurHash placeholder string"
);
action_handler!(
    handle_thumbhash,
    "thumbhash",
    "/thumbhash",
    "Compute a ThumbHash placeholder string"
);
action_handler!(
    handle_pipeline,
    "pipeline",
    "/pipeline",
    "Execute a JSON-encoded multi-step transform pipeline"
);

/// Inspect image metadata (dimensions, format, color space, alpha, orientation, optional BlurHash)
#[utoipa::path(
    get,
    post,
    path = "/info",
    tag = "Inspection",
    params(RestParams),
    request_body(content = Vec<u8>, content_type = "application/octet-stream", description = "Optional raw image bytes or multipart/form-data upload (POST)"),
    responses(
        (status = 200, description = "Image metadata JSON", body = InfoResponse),
        (status = 400, description = "Invalid image input or source"),
        (status = 401, description = "Missing or invalid API key")
    )
)]
pub async fn handle_info(
    State(state): State<Arc<AppState>>,
    method: Method,
    headers: HeaderMap,
    Query(params): Query<RestParams>,
    body: Bytes,
) -> Result<Json<InfoResponse>, AppError> {
    state.security.verify_api_key(&headers)?;
    let source = resolve_rest_source(&state, &method, &headers, &params, body).await?;
    let bytes = state.sources.fetch(&source).await?;
    let mut info: InfoResponse = state.engine.inspect(&bytes)?.into();
    if params.blurhash.unwrap_or(false) {
        let req = TransformRequest {
            output_format: OutputFormat::Blurhash,
            ..Default::default()
        };
        let out = state.engine.execute(bytes.clone(), req, None).await?;
        info.blurhash = String::from_utf8(out.bytes.to_vec()).ok();
    }
    if params.thumbhash.unwrap_or(false) {
        let req = TransformRequest {
            output_format: OutputFormat::Thumbhash,
            ..Default::default()
        };
        let out = state.engine.execute(bytes, req, None).await?;
        info.thumbhash = String::from_utf8(out.bytes.to_vec()).ok();
    }
    Ok(Json(info))
}

async fn execute_rest_action(
    state: Arc<AppState>,
    action: &str,
    method: Method,
    headers: HeaderMap,
    params: RestParams,
    body: Bytes,
) -> Result<Response, AppError> {
    state.security.verify_api_key(&headers)?;

    let source_ref = resolve_rest_source(&state, &method, &headers, &params, body).await?;
    let req = build_transform_from_action(action, &params, &state.config.watermarks)?;

    let vary_accept = req.output_format == OutputFormat::Auto
        && (state.config.auto_avif || state.config.auto_webp);
    let preferred_auto = if req.output_format == OutputFormat::Auto {
        negotiate_auto_format(&headers, state.config.auto_avif, state.config.auto_webp)
    } else {
        None
    };

    let cache_key = compute_cache_key(
        &source_ref,
        &req,
        preferred_auto,
        state.config.default_quality,
    );
    let etag = key_to_etag(&cache_key);

    let bypass = should_bypass_cache(&headers, params.nocache.unwrap_or(false));
    if method == Method::GET && !bypass && matches_if_none_match(&headers, &etag) {
        metrics::counter!("vixel_http_304_total").increment(1);
        return Ok(build_not_modified_response(
            &etag,
            &state.config.cache_control,
            vary_accept,
        ));
    }

    let state_clone = state.clone();
    let (cached, tier) = state
        .cache
        .get_or_compute(cache_key, bypass, move || async move {
            let _slot = state_clone.engine.acquire_pipeline_slot().await?;
            let overlays = state_clone.resolve_watermark_overlays(&req).await?;
            let src_bytes = state_clone.sources.fetch(&source_ref).await?;
            state_clone
                .engine
                .execute_with_overlays(src_bytes, req, preferred_auto, overlays)
                .await
        })
        .await?;

    Ok(build_image_response(
        cached,
        tier,
        &state.config.cache_control,
        vary_accept,
    ))
}

async fn resolve_rest_source(
    state: &AppState,
    method: &Method,
    headers: &HeaderMap,
    params: &RestParams,
    body: Bytes,
) -> Result<SourceRef, AppError> {
    if *method == Method::POST && !body.is_empty() {
        let bytes = extract_upload_bytes(headers, body, state.sources.max_src_bytes()).await?;
        return Ok(SourceRef::from_inline(bytes));
    }

    if let Some(ref url) = params.url {
        return state.sources.parse_proxy_target(url);
    }
    if let Some(ref file) = params.file {
        return Ok(SourceRef::LocalFile(file.clone()));
    }
    if let Some(ref s3) = params.s3 {
        if let Some((bucket, key)) = s3.trim_start_matches('/').split_once('/') {
            return Ok(SourceRef::S3 {
                bucket: Some(bucket.to_string()),
                key: key.to_string(),
            });
        }
        return Ok(SourceRef::S3 {
            bucket: None,
            key: s3.clone(),
        });
    }

    Err(AppError::BadRequest(
        "missing image source: provide POST body or ?url= / ?file= / ?s3= query parameter".into(),
    ))
}

fn build_transform_from_action(
    action: &str,
    params: &RestParams,
    presets: &HashMap<String, WatermarkPreset>,
) -> Result<TransformRequest, AppError> {
    let mut req = TransformRequest {
        ops: Vec::new(),
        output_format: parse_format_param(params.r#type.as_deref())?,
        quality: params.quality,
        max_bytes: params.max_bytes,
        auto_quality: params.auto_quality,
        lossless: params.lossless.unwrap_or(false),
        png_quantize: params.png_quantize.unwrap_or(false),
        blurhash_components: None,
        background: params.bg.as_deref().and_then(parse_hex_rgba),
        strip_metadata: params.stripmeta.unwrap_or(true),
        auto_orient: true,
    };

    if action == "blurhash" {
        req.output_format = OutputFormat::Blurhash;
        return Ok(req);
    }
    if action == "thumbhash" {
        req.output_format = OutputFormat::Thumbhash;
        return Ok(req);
    }

    if action == "pipeline" {
        let raw_ops = params.operations.as_deref().ok_or_else(|| {
            AppError::BadRequest("missing 'operations' JSON array parameter for /pipeline".into())
        })?;
        let steps: Vec<PipelineStepJson> = serde_json::from_str(raw_ops)
            .map_err(|e| AppError::BadRequest(format!("invalid pipeline operations JSON: {e}")))?;
        if steps.is_empty() || steps.len() > 16 {
            return Err(AppError::BadRequest(
                "pipeline must contain between 1 and 16 operations".into(),
            ));
        }

        for step in steps {
            if let Some(ref fmt_name) = step.params.r#type {
                req.output_format = parse_format_param(Some(fmt_name))?;
            }
            if let Some(q) = step.params.quality {
                req.quality = Some(q);
            }
            if let Some(lossless) = step.params.lossless {
                req.lossless = lossless;
            }
            if let Some(op) = single_action_to_op(&step.operation, &step.params, presets)? {
                req.ops.push(op);
            }
        }
        return Ok(req);
    }

    if let Some(op) = single_action_to_op(action, params, presets)? {
        req.ops.push(op);
    }
    Ok(req)
}

fn single_action_to_op(
    action: &str,
    p: &RestParams,
    presets: &HashMap<String, WatermarkPreset>,
) -> Result<Option<Operation>, AppError> {
    let gravity = p
        .gravity
        .as_deref()
        .map(Gravity::from_name)
        .unwrap_or(Gravity::Center);

    match action.to_ascii_lowercase().as_str() {
        "resize" => {
            let fit = if p.fit.as_deref().is_some_and(|f| {
                f.eq_ignore_ascii_case("pad") || f.eq_ignore_ascii_case("letterbox")
            }) {
                FitMode::Pad
            } else if p.force.unwrap_or(false) {
                FitMode::Exact
            } else if p.nocrop.unwrap_or(false) {
                FitMode::Contain
            } else {
                FitMode::Cover
            };
            Ok(Some(Operation::Resize {
                width: p.width,
                height: p.height,
                scale: p.scale,
                fit,
                gravity,
                enlarge: p.enlarge.unwrap_or(false),
            }))
        }
        "fit" => Ok(Some(Operation::Resize {
            width: p.width,
            height: p.height,
            scale: p.scale,
            fit: FitMode::Contain,
            gravity,
            enlarge: p.enlarge.unwrap_or(false),
        })),
        "enlarge" => Ok(Some(Operation::Resize {
            width: p.width,
            height: p.height,
            scale: p.scale,
            fit: FitMode::Cover,
            gravity,
            enlarge: true,
        })),
        "crop" => Ok(Some(Operation::Resize {
            width: p.width,
            height: p.height,
            scale: None,
            fit: FitMode::Cover,
            gravity,
            enlarge: p.enlarge.unwrap_or(false),
        })),
        "smartcrop" => Ok(Some(Operation::Resize {
            width: p.width,
            height: p.height,
            scale: None,
            fit: FitMode::Smart,
            gravity,
            enlarge: p.enlarge.unwrap_or(false),
        })),
        "thumbnail" => Ok(Some(Operation::Resize {
            width: p.width.or(Some(200)),
            height: p.height.or(Some(200)),
            scale: None,
            fit: FitMode::Cover,
            gravity,
            enlarge: false,
        })),
        "extract" => {
            let w = p.areawidth.or(p.width).ok_or_else(|| {
                AppError::BadRequest("extract requires 'areawidth' or 'width'".into())
            })?;
            let h = p.areaheight.or(p.height).ok_or_else(|| {
                AppError::BadRequest("extract requires 'areaheight' or 'height'".into())
            })?;
            Ok(Some(Operation::Extract {
                left: p.left.unwrap_or(0),
                top: p.top.unwrap_or(0),
                width: w,
                height: h,
            }))
        }
        "rotate" => {
            let deg = p.rotate.unwrap_or(90);
            let angle = Rotation::from_degrees(deg).ok_or_else(|| {
                AppError::BadRequest(format!(
                    "unsupported rotate={deg} (expected 0, 90, 180, 270)"
                ))
            })?;
            Ok(Some(Operation::Rotate { angle }))
        }
        "autorotate" => Ok(Some(Operation::AutoRotate)),
        "flip" => Ok(Some(Operation::FlipVertical)),
        "flop" => Ok(Some(Operation::FlipHorizontal)),
        "blur" => Ok(Some(Operation::Blur {
            sigma: p.sigma.unwrap_or(2.0),
        })),
        "sharpen" => Ok(Some(Operation::Sharpen {
            sigma: p.sigma.unwrap_or(1.0),
        })),
        "grayscale" | "bw" => Ok(Some(Operation::Grayscale)),
        "watermark" => {
            if p.image.is_some() || p.preset.is_some() {
                return build_watermark_image_op(p, gravity, presets);
            }
            let text = p.text.clone().ok_or_else(|| {
                AppError::BadRequest(
                    "watermark requires 'text', 'image', or 'preset' parameter".into(),
                )
            })?;
            let color = parse_rgb_param(p.rgb.as_deref());
            Ok(Some(Operation::WatermarkText {
                text,
                opacity: p.opacity.unwrap_or(0.6),
                gravity,
                scale: p.scale.unwrap_or(0.05),
                color,
            }))
        }
        "watermarkimage" => build_watermark_image_op(p, gravity, presets),
        "trim" => {
            let threshold = p.trim.unwrap_or(10);
            let color = p.bg.as_deref().and_then(parse_hex_rgba);
            Ok(Some(Operation::Trim { threshold, color }))
        }
        "convert" | "blurhash" | "thumbhash" => Ok(None),
        other => Err(AppError::BadRequest(format!(
            "unsupported operation '{other}'"
        ))),
    }
}

fn build_watermark_image_op(
    p: &RestParams,
    default_gravity: Gravity,
    presets: &HashMap<String, WatermarkPreset>,
) -> Result<Option<Operation>, AppError> {
    if let Some(ref preset_name) = p.preset {
        let preset = presets.get(preset_name).ok_or_else(|| {
            AppError::BadRequest(format!("unknown watermark preset '{preset_name}'"))
        })?;
        let gravity = p
            .gravity
            .as_deref()
            .map(Gravity::from_name)
            .unwrap_or_else(|| Gravity::from_name(&preset.position));
        if let Some(ref img_src) = preset.image {
            return Ok(Some(Operation::WatermarkImage {
                source: format!("preset:{preset_name}:{img_src}"),
                opacity: p.opacity.unwrap_or(preset.opacity),
                gravity,
                scale: p.scale.unwrap_or(preset.scale),
                x_offset: p.x_offset.unwrap_or(preset.x_offset),
                y_offset: p.y_offset.unwrap_or(preset.y_offset),
                x_offset_pct: p.x_offset_pct.unwrap_or(preset.x_offset_pct),
                y_offset_pct: p.y_offset_pct.unwrap_or(preset.y_offset_pct),
            }));
        }
        if let Some(ref text) = preset.text {
            return Ok(Some(Operation::WatermarkText {
                text: text.clone(),
                opacity: p.opacity.unwrap_or(preset.opacity),
                gravity,
                scale: p.scale.unwrap_or(preset.scale),
                color: parse_rgb_param(p.rgb.as_deref()),
            }));
        }
        return Err(AppError::BadRequest(format!(
            "watermark preset '{preset_name}' has neither 'image' nor 'text'"
        )));
    }

    let img_src = p.image.as_deref().ok_or_else(|| {
        AppError::BadRequest("watermarkimage requires 'image' or 'preset' parameter".into())
    })?;
    if img_src.starts_with("preset:") {
        return Err(AppError::Forbidden(
            "use 'preset' parameter to reference named watermark presets".into(),
        ));
    }

    Ok(Some(Operation::WatermarkImage {
        source: img_src.to_string(),
        opacity: p.opacity.unwrap_or(0.8),
        gravity: default_gravity,
        scale: p.scale.unwrap_or(0.2),
        x_offset: p.x_offset.unwrap_or(0),
        y_offset: p.y_offset.unwrap_or(0),
        x_offset_pct: p.x_offset_pct.unwrap_or(0.0),
        y_offset_pct: p.y_offset_pct.unwrap_or(0.0),
    }))
}

fn parse_format_param(fmt: Option<&str>) -> Result<OutputFormat, AppError> {
    match fmt {
        None | Some("") => Ok(OutputFormat::Auto),
        Some(s) => OutputFormat::from_name(s)
            .ok_or_else(|| AppError::UnsupportedFormat(format!("unknown output format '{s}'"))),
    }
}

fn parse_rgb_param(raw: Option<&str>) -> [u8; 3] {
    let Some(s) = raw else {
        return [255, 255, 255];
    };
    let parts: Vec<u8> = s
        .split(',')
        .filter_map(|p| p.trim().parse::<u8>().ok())
        .collect();
    if parts.len() == 3 {
        [parts[0], parts[1], parts[2]]
    } else {
        [255, 255, 255]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rest_param_parsing_and_error_branches() {
        let presets = HashMap::new();
        assert_eq!(parse_rgb_param(Some("10, 20, 30")), [10, 20, 30]);
        assert_eq!(parse_rgb_param(Some("bad")), [255, 255, 255]);
        assert_eq!(parse_rgb_param(None), [255, 255, 255]);

        assert!(parse_format_param(Some("unknown_fmt")).is_err());
        assert_eq!(parse_format_param(Some("")).unwrap(), OutputFormat::Auto);

        let p = RestParams {
            width: Some(100),
            height: Some(80),
            fit: Some("pad".into()),
            bg: Some("11223344".into()),
            gravity: Some("fp:0.3:0.7".into()),
            auto_quality: Some(0.9),
            max_bytes: Some(5000),
            ..Default::default()
        };
        let req = build_transform_from_action("resize", &p, &presets).unwrap();
        assert_eq!(req.background, Some([0x11, 0x22, 0x33, 0x44]));
        assert_eq!(req.max_bytes, Some(5000));

        // Invalid pipeline & missing watermark errors
        let bad_pipe = RestParams {
            operations: Some("not-json".into()),
            ..Default::default()
        };
        assert!(build_transform_from_action("pipeline", &bad_pipe, &presets).is_err());

        let missing_wm = RestParams {
            preset: Some("nope".into()),
            ..Default::default()
        };
        assert!(build_transform_from_action("watermark", &missing_wm, &presets).is_err());
        assert!(build_transform_from_action("watermarkimage", &missing_wm, &presets).is_err());

        let bad_action = RestParams::default();
        assert!(build_transform_from_action("unknown_action", &bad_action, &presets).is_err());

        // Exercise remaining single_action_to_op & build_watermark_image_op branches
        let mut presets = HashMap::new();
        presets.insert(
            "text_p".into(),
            WatermarkPreset {
                text: Some("CONFIDENTIAL".into()),
                position: "center".into(),
                opacity: 0.4,
                scale: 0.15,
                ..Default::default()
            },
        );
        presets.insert("empty_p".into(), WatermarkPreset::default());

        let text_wm = build_transform_from_action(
            "watermarkimage",
            &RestParams {
                preset: Some("text_p".into()),
                ..Default::default()
            },
            &presets,
        )
        .unwrap();
        assert!(matches!(text_wm.ops[0], Operation::WatermarkText { .. }));

        assert!(
            build_transform_from_action(
                "watermarkimage",
                &RestParams {
                    preset: Some("empty_p".into()),
                    ..Default::default()
                },
                &presets
            )
            .is_err()
        );
        assert!(
            build_transform_from_action(
                "watermarkimage",
                &RestParams {
                    image: Some("preset:hack".into()),
                    ..Default::default()
                },
                &presets
            )
            .is_err()
        );
        assert!(
            build_transform_from_action(
                "watermarkimage",
                &RestParams {
                    image: Some("data:image/png;base64,AAAA".into()),
                    ..Default::default()
                },
                &presets
            )
            .is_ok()
        );
        assert!(
            build_transform_from_action("watermarkimage", &RestParams::default(), &presets)
                .is_err()
        );

        for (action, params) in [
            (
                "extract",
                RestParams {
                    left: Some(1),
                    top: Some(2),
                    areawidth: Some(10),
                    areaheight: Some(10),
                    ..Default::default()
                },
            ),
            (
                "smartcrop",
                RestParams {
                    width: Some(100),
                    height: Some(100),
                    ..Default::default()
                },
            ),
            ("thumbnail", RestParams::default()),
            ("trim", RestParams::default()),
            ("flip", RestParams::default()),
            ("flop", RestParams::default()),
            ("grayscale", RestParams::default()),
            ("autorotate", RestParams::default()),
            ("thumbhash", RestParams::default()),
            (
                "blur",
                RestParams {
                    sigma: Some(2.0),
                    ..Default::default()
                },
            ),
            (
                "sharpen",
                RestParams {
                    sigma: Some(1.5),
                    ..Default::default()
                },
            ),
            (
                "convert",
                RestParams {
                    r#type: Some("webp".into()),
                    ..Default::default()
                },
            ),
        ] {
            assert!(
                build_transform_from_action(action, &params, &presets).is_ok(),
                "action {action} should succeed"
            );
        }
        assert!(
            build_transform_from_action(
                "rotate",
                &RestParams {
                    rotate: Some(45),
                    ..Default::default()
                },
                &presets
            )
            .is_err()
        );
    }
}
