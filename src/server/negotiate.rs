use crate::cache::{CacheHitTier, CachedImage};
use crate::engine::ops::ResolvedFormat;
use axum::{
    body::Body,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::Response,
};

pub fn negotiate_auto_format(
    headers: &HeaderMap,
    auto_avif: bool,
    auto_webp: bool,
) -> Option<ResolvedFormat> {
    if !auto_avif && !auto_webp {
        return None;
    }
    let accept = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    if auto_avif && accept.contains("image/avif") {
        return Some(ResolvedFormat::Avif);
    }
    if auto_webp && accept.contains("image/webp") {
        return Some(ResolvedFormat::Webp);
    }
    None
}

pub fn should_bypass_cache(headers: &HeaderMap, query_nocache: bool) -> bool {
    if query_nocache {
        return true;
    }
    if let Some(cc) = headers
        .get(header::CACHE_CONTROL)
        .and_then(|v| v.to_str().ok())
    {
        if cc.contains("no-cache") || cc.contains("no-store") {
            return true;
        }
    }
    false
}

pub fn matches_if_none_match(headers: &HeaderMap, etag: &str) -> bool {
    let Some(inm) = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    inm.split(',').any(|item| {
        let t = item.trim();
        t == "*" || t == etag || t.trim_start_matches("W/") == etag
    })
}

pub fn build_not_modified_response(etag: &str, cache_control: &str, vary_accept: bool) -> Response {
    let mut builder = Response::builder()
        .status(StatusCode::NOT_MODIFIED)
        .header(header::ETAG, etag)
        .header(header::CACHE_CONTROL, cache_control);

    if vary_accept {
        builder = builder.header(header::VARY, "Accept");
    }

    builder.body(Body::empty()).unwrap()
}

pub fn build_image_response(
    img: CachedImage,
    tier: CacheHitTier,
    cache_control: &str,
    vary_accept: bool,
) -> Response {
    let len = img.bytes.len();
    let dims = format!("{}x{}", img.width, img.height);
    let mut builder = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, img.format.mime_type())
        .header(header::CONTENT_LENGTH, len)
        .header(header::ETAG, img.etag)
        .header(header::CACHE_CONTROL, cache_control)
        .header(
            "x-vixel-cache",
            HeaderValue::from_static(tier.header_value()),
        )
        .header("x-content-type-options", "nosniff");

    if let Ok(dim_val) = HeaderValue::from_str(&dims) {
        builder = builder.header("x-image-dimensions", dim_val);
    }
    if vary_accept {
        builder = builder.header(header::VARY, "Accept");
    }

    // Zero-copy Body::from(Bytes)
    builder.body(Body::from(img.bytes)).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_accept_header_negotiation_priority() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::ACCEPT,
            "text/html,image/avif,image/webp,*/*;q=0.8".parse().unwrap(),
        );
        assert_eq!(
            negotiate_auto_format(&headers, true, true),
            Some(ResolvedFormat::Avif)
        );
        assert_eq!(
            negotiate_auto_format(&headers, false, true),
            Some(ResolvedFormat::Webp)
        );
        assert_eq!(negotiate_auto_format(&headers, false, false), None);
    }

    #[test]
    fn test_if_none_match_and_cache_bypass() {
        let etag = "\"vx-1234567890abcdef\"";
        let mut headers = HeaderMap::new();
        headers.insert(
            header::IF_NONE_MATCH,
            "W/\"vx-1234567890abcdef\", \"other\"".parse().unwrap(),
        );
        assert!(matches_if_none_match(&headers, etag));

        headers.insert(header::CACHE_CONTROL, "no-cache".parse().unwrap());
        assert!(should_bypass_cache(&headers, false));
    }
}
