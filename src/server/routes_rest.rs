use crate::cache::key::{compute_cache_key, key_to_etag};
use crate::engine::ops::{FitMode, Gravity, Operation, OutputFormat, Rotation, TransformRequest};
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
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Default, Deserialize)]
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
    #[serde(alias = "format")]
    pub r#type: Option<String>,
    pub nocrop: Option<bool>,
    pub force: Option<bool>,
    pub enlarge: Option<bool>,
    pub gravity: Option<String>,
    pub rotate: Option<i32>,
    pub sigma: Option<f32>,
    pub text: Option<String>,
    pub opacity: Option<f32>,
    pub rgb: Option<String>,
    pub stripmeta: Option<bool>,
    pub nocache: Option<bool>,
    pub operations: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PipelineStepJson {
    operation: String,
    #[serde(default)]
    params: RestParams,
}

#[derive(Debug, Serialize)]
pub struct InfoResponse {
    pub width: u32,
    pub height: u32,
    pub r#type: &'static str,
    pub space: &'static str,
    #[serde(rename = "hasAlpha")]
    pub has_alpha: bool,
    pub channels: u8,
    pub orientation: u8,
}

macro_rules! action_handler {
    ($fn_name:ident, $action:expr) => {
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

action_handler!(handle_resize, "resize");
action_handler!(handle_fit, "fit");
action_handler!(handle_enlarge, "enlarge");
action_handler!(handle_crop, "crop");
action_handler!(handle_smartcrop, "smartcrop");
action_handler!(handle_extract, "extract");
action_handler!(handle_thumbnail, "thumbnail");
action_handler!(handle_rotate, "rotate");
action_handler!(handle_autorotate, "autorotate");
action_handler!(handle_flip, "flip");
action_handler!(handle_flop, "flop");
action_handler!(handle_blur, "blur");
action_handler!(handle_sharpen, "sharpen");
action_handler!(handle_grayscale, "grayscale");
action_handler!(handle_watermark, "watermark");
action_handler!(handle_convert, "convert");
action_handler!(handle_pipeline, "pipeline");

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
    let meta = state.engine.inspect(&bytes)?;

    Ok(Json(InfoResponse {
        width: meta.width,
        height: meta.height,
        r#type: meta.format.as_str(),
        space: meta.space,
        has_alpha: meta.has_alpha,
        channels: meta.channels,
        orientation: meta.orientation,
    }))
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
    let req = build_transform_from_action(action, &params)?;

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
            let src_bytes = state_clone.sources.fetch(&source_ref).await?;
            state_clone
                .engine
                .execute(src_bytes, req, preferred_auto)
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
) -> Result<TransformRequest, AppError> {
    let mut req = TransformRequest {
        ops: Vec::new(),
        output_format: parse_format_param(params.r#type.as_deref())?,
        quality: params.quality,
        strip_metadata: params.stripmeta.unwrap_or(true),
        auto_orient: true,
    };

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
            if let Some(op) = single_action_to_op(&step.operation, &step.params)? {
                req.ops.push(op);
            }
        }
        return Ok(req);
    }

    if let Some(op) = single_action_to_op(action, params)? {
        req.ops.push(op);
    }
    Ok(req)
}

fn single_action_to_op(action: &str, p: &RestParams) -> Result<Option<Operation>, AppError> {
    let gravity = p
        .gravity
        .as_deref()
        .map(Gravity::from_name)
        .unwrap_or(Gravity::Center);

    match action.to_ascii_lowercase().as_str() {
        "resize" => {
            let fit = if p.force.unwrap_or(false) {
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
            let text = p.text.clone().ok_or_else(|| {
                AppError::BadRequest("watermark requires 'text' parameter".into())
            })?;
            let color = parse_rgb_param(p.rgb.as_deref());
            Ok(Some(Operation::WatermarkText {
                text,
                opacity: p.opacity.unwrap_or(0.6),
                gravity,
                scale: 0.05,
                color,
            }))
        }
        "convert" => Ok(None),
        other => Err(AppError::BadRequest(format!(
            "unsupported operation '{other}'"
        ))),
    }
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
