use crate::cache::key::{compute_cache_key, key_to_etag};
use crate::config::WatermarkPreset;
use crate::engine::ops::{
    FitMode, Gravity, Operation, OutputFormat, Rotation, TransformRequest, parse_hex_rgba,
};
use crate::error::AppError;
use crate::server::AppState;
use crate::server::negotiate::{
    build_image_response, build_not_modified_response, matches_if_none_match,
    negotiate_auto_format, should_bypass_cache,
};
use axum::{
    extract::{OriginalUri, Path, State},
    http::HeaderMap,
    response::Response,
};
use std::collections::HashMap;
use std::sync::Arc;

/// Handles `GET /px/{sig}/{options}/{*target}` proxy requests.
#[utoipa::path(
    get,
    path = "/px/{sig}/{options}/{target}",
    tag = "Proxy",
    params(
        ("sig" = String, Path, description = "HMAC-SHA256 base64url signature or `unsafe` when unsigned proxy is enabled"),
        ("options" = String, Path, description = "Comma/slash-separated transform tokens (e.g. `rs:fill:800:600,f:webp,q:85`)"),
        ("target" = String, Path, description = "Encoded/plain source URL, `s3://...`, or `local://...` target")
    ),
    responses(
        (status = 200, description = "Transformed image bytes or BlurHash string"),
        (status = 304, description = "Not modified (ETag matched)"),
        (status = 400, description = "Invalid proxy options or source"),
        (status = 403, description = "Invalid signature or SSRF/allowlist rejection")
    )
)]
pub async fn handle_proxy(
    State(state): State<Arc<AppState>>,
    OriginalUri(orig_uri): OriginalUri,
    headers: HeaderMap,
    Path((sig, options, target_path)): Path<(String, String, String)>,
) -> Result<Response, AppError> {
    // Preserve query parameters belonging to the remote image URL (e.g. presigned S3 / CDN tokens)
    let full_target = if let Some(q) = orig_uri.query() {
        format!("{target_path}?{q}")
    } else {
        target_path
    };

    let signed_payload = format!("{options}/{full_target}");
    state
        .security
        .verify_proxy_signature(&sig, &signed_payload)?;

    let source_ref = state.sources.parse_proxy_target(&full_target)?;
    let req = parse_proxy_options_with_presets(
        &options,
        &state.config.presets,
        state.config.presets_only,
        &state.config.watermarks,
    )?;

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

    let bypass = should_bypass_cache(&headers, false);
    if !bypass && matches_if_none_match(&headers, &etag) {
        metrics::counter!("vixel_http_304_total").increment(1);
        return Ok(build_not_modified_response(
            &etag,
            &state.config.cache_control,
            vary_accept,
        ));
    }

    let state_clone = state.clone();
    let req_clone = req.clone();
    match state
        .cache
        .get_or_compute(cache_key, bypass, move || async move {
            let _slot = state_clone.engine.acquire_pipeline_slot().await?;
            let overlays = state_clone.resolve_watermark_overlays(&req_clone).await?;
            let src_bytes = state_clone.sources.fetch(&source_ref).await?;
            state_clone
                .engine
                .execute_with_overlays(src_bytes, req_clone, preferred_auto, overlays)
                .await
        })
        .await
    {
        Ok((cached, tier)) => Ok(build_image_response(
            cached,
            tier,
            &state.config.cache_control,
            vary_accept,
        )),
        Err(fetch_err) => {
            if matches!(fetch_err, AppError::NotFound(_) | AppError::Upstream(_))
                && let Some(fb_bytes) = state.fetch_fallback_bytes().await
            {
                let _slot = state.engine.acquire_pipeline_slot().await?;
                let overlays = state.resolve_watermark_overlays(&req).await?;
                let out = state
                    .engine
                    .execute_with_overlays(fb_bytes, req, preferred_auto, overlays)
                    .await?;
                let fb_cached = crate::cache::CachedImage {
                    bytes: out.bytes,
                    format: out.format,
                    width: out.width,
                    height: out.height,
                    etag: format!("\"fb-{}\"", etag.trim_matches('"')),
                };
                let fb_cc = format!("public, max-age={}", state.config.fallback_cache_ttl_secs);
                let mut resp = build_image_response(
                    fb_cached,
                    crate::cache::CacheHitTier::Miss,
                    &fb_cc,
                    vary_accept,
                );
                resp.headers_mut().insert(
                    "x-vixel-fallback",
                    axum::http::HeaderValue::from_static("1"),
                );
                return Ok(resp);
            }
            Err(fetch_err)
        }
    }
}

/// Parses proxy options with optional named `[presets]` and `presets_only` enforcement.
pub fn parse_proxy_options_with_presets(
    raw_opts: &str,
    presets: &HashMap<String, String>,
    presets_only: bool,
    watermarks: &HashMap<String, WatermarkPreset>,
) -> Result<TransformRequest, AppError> {
    let trimmed = raw_opts.trim();
    if let Some(preset_name) = trimmed.strip_prefix("preset:") {
        let spec = presets.get(preset_name).ok_or_else(|| {
            AppError::BadRequest(format!("unknown transform preset '{preset_name}'"))
        })?;
        return parse_proxy_options(spec, watermarks);
    }
    if presets_only {
        if let Some(spec) = presets.get(trimmed) {
            return parse_proxy_options(spec, watermarks);
        }
        return Err(AppError::Forbidden(
            "ad-hoc proxy transform options are disabled in presets_only mode".into(),
        ));
    }
    parse_proxy_options(raw_opts, watermarks)
}

/// Parses comma-separated proxy option tokens into a `TransformRequest`.
pub fn parse_proxy_options(
    raw_opts: &str,
    presets: &HashMap<String, WatermarkPreset>,
) -> Result<TransformRequest, AppError> {
    let mut req = TransformRequest::default();
    let trimmed = raw_opts.trim();
    if trimmed.is_empty() || trimmed == "-" || trimmed.eq_ignore_ascii_case("none") {
        return Ok(req);
    }

    let mut width: Option<u32> = None;
    let mut height: Option<u32> = None;
    let mut scale: Option<f32> = None;
    let mut fit = FitMode::Cover;
    let mut gravity = Gravity::Center;
    let mut enlarge = false;
    let mut has_resize = false;

    let mut post_ops: Vec<Operation> = Vec::new();

    for token in trimmed.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        let lower = token.to_ascii_lowercase();

        // Format overrides
        if let Some(fmt) = OutputFormat::from_name(&lower) {
            req.output_format = fmt;
            continue;
        }

        match lower.as_str() {
            "fit" | "contain" => {
                fit = FitMode::Contain;
                continue;
            }
            "pad" | "letterbox" => {
                fit = FitMode::Pad;
                continue;
            }
            "fill" | "crop" | "cover" => {
                fit = FitMode::Cover;
                continue;
            }
            "smart" | "sc" | "smartcrop" => {
                fit = FitMode::Smart;
                continue;
            }
            "exact" | "stretch" => {
                fit = FitMode::Exact;
                continue;
            }
            "enlarge" | "upscale" => {
                enlarge = true;
                continue;
            }
            "top" | "north" | "bottom" | "south" | "left" | "west" | "right" | "east"
            | "northeast" | "northwest" | "southeast" | "southwest" => {
                gravity = Gravity::from_name(&lower);
                continue;
            }
            "fh" | "flop" => {
                post_ops.push(Operation::FlipHorizontal);
                continue;
            }
            "fv" | "flip" => {
                post_ops.push(Operation::FlipVertical);
                continue;
            }
            "grayscale" | "bw" | "grey" => {
                post_ops.push(Operation::Grayscale);
                continue;
            }
            "lossless" => {
                req.lossless = true;
                continue;
            }
            "pq" | "pngquant" | "quantize" => {
                req.png_quantize = true;
                continue;
            }
            "keepmeta" | "metadata" => {
                req.strip_metadata = false;
                continue;
            }
            "lqip" => {
                if !has_resize {
                    width = Some(32);
                    height = Some(32);
                    fit = FitMode::Contain;
                    has_resize = true;
                }
                if req.quality.is_none() {
                    req.quality = Some(40);
                }
                continue;
            }
            "raw" => continue,
            _ => {}
        }

        // Focal point gravity: `fp:0.8:0.2`
        if let Some(fp_spec) = lower.strip_prefix("fp:") {
            let Some((xs, ys)) = fp_spec.split_once(':') else {
                return Err(AppError::BadRequest(format!(
                    "invalid focal point '{token}' (expected fp:<x>:<y>)"
                )));
            };
            let (Ok(x), Ok(y)) = (xs.parse::<f32>(), ys.parse::<f32>()) else {
                return Err(AppError::BadRequest(format!(
                    "invalid focal point coordinates in '{token}'"
                )));
            };
            if !x.is_finite()
                || !y.is_finite()
                || !(0.0..=1.0).contains(&x)
                || !(0.0..=1.0).contains(&y)
            {
                return Err(AppError::BadRequest(format!(
                    "focal point coordinates in '{token}' must be between 0.0 and 1.0"
                )));
            }
            gravity = Gravity::focal_point(x, y);
            continue;
        }

        // Trim margins: `trim` or `trim:<threshold>` (default 10)
        if lower == "trim" || lower.starts_with("trim:") {
            let threshold = if let Some(t_str) = lower.strip_prefix("trim:") {
                t_str.parse::<u8>().map_err(|_| {
                    AppError::BadRequest(format!("invalid trim threshold '{token}' (0..=255)"))
                })?
            } else {
                10
            };
            post_ops.insert(
                0,
                Operation::Trim {
                    threshold,
                    color: None,
                },
            );
            continue;
        }

        // Background color / alpha flattening: `bg:<hex>` (RRGGBB or RRGGBBAA)
        if let Some(hex) = lower.strip_prefix("bg:") {
            let rgba = parse_hex_rgba(hex).ok_or_else(|| {
                AppError::BadRequest(format!(
                    "invalid bg hex color '{token}' (expected RRGGBB or RRGGBBAA)"
                ))
            })?;
            req.background = Some(rgba);
            continue;
        }

        // BlurHash with custom component grid: `blurhash:4x3` (1..=9)
        if let Some(bh_spec) = lower.strip_prefix("blurhash:") {
            let Some((xs, ys)) = bh_spec.split_once('x') else {
                return Err(AppError::BadRequest(format!(
                    "invalid blurhash components '{token}' (expected blurhash:<x>x<y>)"
                )));
            };
            let (Ok(cx), Ok(cy)) = (xs.parse::<u8>(), ys.parse::<u8>()) else {
                return Err(AppError::BadRequest(format!(
                    "invalid blurhash components in '{token}'"
                )));
            };
            if !(1..=9).contains(&cx) || !(1..=9).contains(&cy) {
                return Err(AppError::BadRequest(format!(
                    "blurhash components in '{token}' must be between 1 and 9"
                )));
            }
            req.output_format = OutputFormat::Blurhash;
            req.blurhash_components = Some((cx, cy));
            continue;
        }

        // Quality: q80
        if let Some(q_str) = lower.strip_prefix('q')
            && let Ok(q) = q_str.parse::<u8>()
            && (1..=100).contains(&q)
        {
            req.quality = Some(q);
            continue;
        }

        // Strict payload byte ceiling: `mb:<bytes>`
        if let Some(mb_str) = lower.strip_prefix("mb:") {
            let bytes = mb_str.parse::<usize>().map_err(|_| {
                AppError::BadRequest(format!("invalid max_bytes '{token}' (expected mb:<bytes>)"))
            })?;
            req.max_bytes = Some(bytes.max(128));
            continue;
        }

        // Perceptual auto-quality SSIM target: `aq:<0.75..0.99>`
        if let Some(aq_str) = lower.strip_prefix("aq:") {
            let ssim = aq_str.parse::<f32>().map_err(|_| {
                AppError::BadRequest(format!(
                    "invalid auto_quality '{token}' (expected aq:<0.75..0.99>)"
                ))
            })?;
            req.auto_quality = Some(ssim.clamp(0.75, 0.99));
            continue;
        }

        // Rotation: r90, r180, r270
        if let Some(r_str) = lower.strip_prefix('r')
            && let Ok(deg) = r_str.parse::<i32>()
        {
            let angle = Rotation::from_degrees(deg).ok_or_else(|| {
                AppError::BadRequest(format!("unsupported rotation angle {deg} (use 90/180/270)"))
            })?;
            post_ops.push(Operation::Rotate { angle });
            continue;
        }

        // Blur: blur:2.5
        if let Some(b_str) = lower.strip_prefix("blur:") {
            let sigma = b_str
                .parse::<f32>()
                .map_err(|_| AppError::BadRequest(format!("invalid blur sigma '{b_str}'")))?;
            post_ops.push(Operation::Blur { sigma });
            continue;
        }

        // Sharpen: sharpen:1.5
        if let Some(s_str) = lower.strip_prefix("sharpen:") {
            let sigma = s_str
                .parse::<f32>()
                .map_err(|_| AppError::BadRequest(format!("invalid sharpen sigma '{s_str}'")))?;
            post_ops.push(Operation::Sharpen { sigma });
            continue;
        }

        // Named watermark preset: `wm:copyright` or `wm:logo:0.75:southeast:16:12:0.2`
        if let Some(wm_spec) = token
            .strip_prefix("wm:")
            .or_else(|| token.strip_prefix("WM:"))
        {
            let mut parts = wm_spec.split(':');
            let wm_name = parts.next().unwrap_or("");
            let preset = presets.get(wm_name).ok_or_else(|| {
                AppError::BadRequest(format!("unknown watermark preset '{wm_name}'"))
            })?;
            if preset.image.is_none() && preset.text.is_none() {
                return Err(AppError::BadRequest(format!(
                    "watermark preset '{wm_name}' has neither 'image' nor 'text' configured"
                )));
            }

            let wm_opacity = match parts.next().filter(|s| !s.is_empty()) {
                Some(s) => {
                    let v = s.parse::<f32>().map_err(|_| {
                        AppError::BadRequest(format!("invalid watermark opacity '{s}'"))
                    })?;
                    if !v.is_finite() || !(0.0..=1.0).contains(&v) {
                        return Err(AppError::BadRequest(format!(
                            "watermark opacity '{s}' must be between 0.0 and 1.0"
                        )));
                    }
                    v
                }
                None => preset.opacity,
            };
            let wm_gravity = match parts.next().filter(|s| !s.is_empty()) {
                Some(pos) => Gravity::from_name(pos),
                None => Gravity::from_name(&preset.position),
            };
            let wm_dx = match parts.next().filter(|s| !s.is_empty()) {
                Some(s) => s.parse::<i32>().map_err(|_| {
                    AppError::BadRequest(format!("invalid watermark x_offset '{s}'"))
                })?,
                None => preset.x_offset,
            };
            let wm_dy = match parts.next().filter(|s| !s.is_empty()) {
                Some(s) => s.parse::<i32>().map_err(|_| {
                    AppError::BadRequest(format!("invalid watermark y_offset '{s}'"))
                })?,
                None => preset.y_offset,
            };
            let wm_scale = match parts.next().filter(|s| !s.is_empty()) {
                Some(s) => {
                    let v = s.parse::<f32>().map_err(|_| {
                        AppError::BadRequest(format!("invalid watermark scale '{s}'"))
                    })?;
                    if !v.is_finite() || !(0.01..=1.0).contains(&v) {
                        return Err(AppError::BadRequest(format!(
                            "watermark scale '{s}' must be between 0.01 and 1.0"
                        )));
                    }
                    v
                }
                None => preset.scale,
            };

            if let Some(ref img_src) = preset.image {
                post_ops.push(Operation::WatermarkImage {
                    source: format!("preset:{wm_name}:{img_src}"),
                    opacity: wm_opacity,
                    gravity: wm_gravity,
                    scale: wm_scale,
                    x_offset: wm_dx,
                    y_offset: wm_dy,
                    x_offset_pct: preset.x_offset_pct,
                    y_offset_pct: preset.y_offset_pct,
                });
            }
            if let Some(ref text) = preset.text {
                post_ops.push(Operation::WatermarkText {
                    text: text.clone(),
                    opacity: wm_opacity,
                    gravity: wm_gravity,
                    scale: wm_scale,
                    color: [255, 255, 255],
                });
            }
            continue;
        }

        // Scale factor: 0.5x
        if let Some(scale_part) = lower.strip_suffix('x')
            && scale_part.contains('.')
        {
            let s = scale_part
                .parse::<f32>()
                .map_err(|_| AppError::BadRequest(format!("invalid scale '{token}'")))?;
            scale = Some(s);
            has_resize = true;
            continue;
        }

        // Dimensions: `300x200`, `300x`, `x200`, `w300`, `h200`, or single integer `300` (300x300)
        if let Some((w_str, h_str)) = lower.split_once('x') {
            if !w_str.is_empty() {
                let w = w_str
                    .parse::<u32>()
                    .map_err(|_| AppError::BadRequest(format!("invalid width in '{token}'")))?;
                if w > 0 {
                    width = Some(w);
                }
            }
            if !h_str.is_empty() {
                let h = h_str
                    .parse::<u32>()
                    .map_err(|_| AppError::BadRequest(format!("invalid height in '{token}'")))?;
                if h > 0 {
                    height = Some(h);
                }
            }
            has_resize = true;
            continue;
        }

        if let Some(w_str) = lower.strip_prefix('w')
            && let Ok(w) = w_str.parse::<u32>()
        {
            width = Some(w);
            has_resize = true;
            continue;
        }
        if let Some(h_str) = lower.strip_prefix('h')
            && let Ok(h) = h_str.parse::<u32>()
        {
            height = Some(h);
            has_resize = true;
            continue;
        }

        if let Ok(sq) = lower.parse::<u32>()
            && sq > 0
        {
            width = Some(sq);
            height = Some(sq);
            has_resize = true;
            continue;
        }

        return Err(AppError::BadRequest(format!(
            "unrecognized proxy option '{token}'"
        )));
    }

    if has_resize {
        req.ops.push(Operation::Resize {
            width,
            height,
            scale,
            fit,
            gravity,
            enlarge,
        });
    }
    req.ops.extend(post_ops);

    Ok(req)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_proxy_options_grammar() {
        let mut presets = HashMap::new();
        presets.insert(
            "logo".to_string(),
            WatermarkPreset {
                text: Some("VIXEL".into()),
                opacity: 0.5,
                position: "southeast".into(),
                scale: 0.05,
                ..Default::default()
            },
        );
        presets.insert(
            "badge".to_string(),
            WatermarkPreset {
                image: Some("fs:///badge.png".into()),
                opacity: 0.8,
                position: "northeast".into(),
                scale: 0.2,
                x_offset: 8,
                y_offset: 10,
                ..Default::default()
            },
        );

        let req = parse_proxy_options(
            "300x200,smart,enlarge,q85,r90,fh,blur:1.5,sharpen:0.8,grayscale,wm:logo,wm:badge:0.6:southwest:14:18:0.25,webp",
            &presets,
        )
        .unwrap();
        assert_eq!(req.quality, Some(85));
        assert_eq!(req.output_format, OutputFormat::Webp);
        assert_eq!(req.ops.len(), 8);
        assert_eq!(
            req.ops[7],
            Operation::WatermarkImage {
                source: "preset:badge:fs:///badge.png".into(),
                opacity: 0.6,
                gravity: Gravity::SouthWest,
                scale: 0.25,
                x_offset: 14,
                y_offset: 18,
                x_offset_pct: 0.0,
                y_offset_pct: 0.0,
            }
        );

        let sq = parse_proxy_options("256,fit", &presets).unwrap();
        assert_eq!(
            sq.ops[0],
            Operation::Resize {
                width: Some(256),
                height: Some(256),
                scale: None,
                fit: FitMode::Contain,
                gravity: Gravity::Center,
                enlarge: false,
            }
        );

        let scaled = parse_proxy_options("0.5x", &presets).unwrap();
        assert_eq!(
            scaled.ops[0],
            Operation::Resize {
                width: None,
                height: None,
                scale: Some(0.5),
                fit: FitMode::Cover,
                gravity: Gravity::Center,
                enlarge: false,
            }
        );

        let fp = parse_proxy_options("200x200,fp:0.8:0.2", &presets).unwrap();
        assert_eq!(
            fp.ops[0],
            Operation::Resize {
                width: Some(200),
                height: Some(200),
                scale: None,
                fit: FitMode::Cover,
                gravity: Gravity::focal_point(0.8, 0.2),
                enlarge: false,
            }
        );
        assert!(parse_proxy_options("200x200,fp:1.5:0.2", &presets).is_err());

        let bh = parse_proxy_options("blurhash:5x4", &presets).unwrap();
        assert_eq!(bh.output_format, OutputFormat::Blurhash);
        assert_eq!(bh.blurhash_components, Some((5, 4)));
        assert!(parse_proxy_options("blurhash:10x3", &presets).is_err());

        let lqip = parse_proxy_options("lqip,webp", &presets).unwrap();
        assert_eq!(lqip.output_format, OutputFormat::Webp);
        assert_eq!(lqip.quality, Some(40));
        assert_eq!(
            lqip.ops[0],
            Operation::Resize {
                width: Some(32),
                height: Some(32),
                scale: None,
                fit: FitMode::Contain,
                gravity: Gravity::Center,
                enlarge: false,
            }
        );

        assert!(parse_proxy_options("unknown_token", &presets).is_err());
    }

    #[test]
    fn test_parse_proxy_options_extended_tokens_and_errors() {
        let presets = HashMap::new();
        let none_req = parse_proxy_options("-", &presets).unwrap();
        assert!(none_req.ops.is_empty());

        let req = parse_proxy_options(
            "0.5x,trim:15,r180,fv,lossless,keepmeta,mb:12345,bg:11223344,avif",
            &presets,
        )
        .unwrap();
        assert!(req.lossless);
        assert!(!req.strip_metadata);
        assert_eq!(req.max_bytes, Some(12345));
        assert_eq!(req.background, Some([0x11, 0x22, 0x33, 0x44]));
        assert_eq!(req.output_format, OutputFormat::Avif);

        let r270 = parse_proxy_options("300x,r270,png", &presets).unwrap();
        assert_eq!(r270.output_format, OutputFormat::Png);
        let x200 = parse_proxy_options("x200,exact,gif", &presets).unwrap();
        assert_eq!(x200.output_format, OutputFormat::Gif);
        let sq = parse_proxy_options("128,tiff", &presets).unwrap();
        assert_eq!(sq.output_format, OutputFormat::Tiff);

        let mut wm_presets = HashMap::new();
        wm_presets.insert(
            "badge".into(),
            WatermarkPreset {
                image: Some("fs:///b.png".into()),
                position: "center".into(),
                opacity: 0.5,
                scale: 0.2,
                ..Default::default()
            },
        );
        wm_presets.insert("empty".into(), WatermarkPreset::default());
        let aq_pq = parse_proxy_options(
            "enlarge,pq,raw,aq:0.92,wm:badge:0.7:top:5:5:0.3",
            &wm_presets,
        )
        .unwrap();
        assert!(aq_pq.png_quantize);
        assert_eq!(aq_pq.auto_quality, Some(0.92));

        for bad in [
            "q0",
            "q101",
            "blur:abc",
            "sharpen:abc",
            "trim:999",
            "mb:notanumber",
            "bg:zzz",
            "wm:missing_preset",
            "fp:bad",
            "fp:a:b",
            "blurhash:bad",
            "blurhash:axb",
            "aq:abc",
            "r45",
            "wm:empty",
            "wm:badge:bad",
            "wm:badge:2.0",
            "wm:badge:0.5:center:bad",
            "wm:badge:0.5:center:0:bad",
            "wm:badge:0.5:center:0:0:bad",
            "wm:badge:0.5:center:0:0:9.0",
        ] {
            assert!(
                parse_proxy_options(bad, &wm_presets).is_err(),
                "expected error for '{bad}'"
            );
        }
    }
}
