use crate::cache::{CacheHitTier, CachedImage};
use crate::engine::ops::ResolvedFormat;
use axum::{
    body::Body,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::Response,
};

/// Negotiates `OutputFormat::Auto` from RFC 9110 `Accept` header quality weights (`q=0.000..=1.000`).
///
/// Only explicit `image/avif` and `image/webp` advertisements with `q > 0` trigger next-gen format
/// upgrades (wildcards like `image/*` or `*/*` fall back to `None` so legacy clients/CLI tools
/// receive the origin format). Equal `q` weights break ties in favor of `Avif` over `Webp`.
pub fn negotiate_auto_format(
    headers: &HeaderMap,
    auto_avif: bool,
    auto_webp: bool,
) -> Option<ResolvedFormat> {
    if !auto_avif && !auto_webp {
        return None;
    }

    let mut avif_q: Option<u16> = None;
    let mut webp_q: Option<u16> = None;

    for val in headers.get_all(header::ACCEPT) {
        let Ok(raw) = val.to_str() else {
            continue;
        };
        for item in raw.split(',') {
            let Some((media_type, q)) = parse_accept_item(item) else {
                continue;
            };
            if auto_avif && media_type.eq_ignore_ascii_case("image/avif") {
                avif_q = Some(avif_q.map_or(q, |prev| prev.max(q)));
            } else if auto_webp && media_type.eq_ignore_ascii_case("image/webp") {
                webp_q = Some(webp_q.map_or(q, |prev| prev.max(q)));
            }
        }
    }

    let avif_score = avif_q.unwrap_or(0);
    let webp_score = webp_q.unwrap_or(0);

    if avif_score == 0 && webp_score == 0 {
        None
    } else if avif_score >= webp_score {
        Some(ResolvedFormat::Avif)
    } else {
        Some(ResolvedFormat::Webp)
    }
}

/// Parses a single RFC 9110 `Accept` list member into `(type/subtype, q_millis)`.
/// Returns `None` if the media range or its `q=` weight is syntactically invalid.
fn parse_accept_item(item: &str) -> Option<(&str, u16)> {
    let mut params = item.split(';');
    let media_type = params.next()?.trim();
    let (ty, sub) = media_type.split_once('/')?;
    if ty.is_empty()
        || sub.is_empty()
        || ty.bytes().any(|b| b.is_ascii_whitespace())
        || sub.bytes().any(|b| b.is_ascii_whitespace())
    {
        return None;
    }

    let mut q_millis: u16 = 1000;
    for param in params {
        let param = param.trim();
        if param.is_empty() {
            continue;
        }
        let Some((k, v)) = param.split_once('=') else {
            continue;
        };
        if k.trim().eq_ignore_ascii_case("q") {
            q_millis = parse_qvalue(v.trim())?;
            // Per RFC 9110 §12.5.1, `q` separates media-type params from accept-ext;
            // first `q=` wins if a client repeats parameters after accept-ext.
            break;
        }
    }

    Some((media_type, q_millis))
}

/// Parses an RFC 9110 §12.4.2 `qvalue` (`0`..=`1`, up to 3 decimal places) as thousandths `0..=1000`.
fn parse_qvalue(s: &str) -> Option<u16> {
    let bytes = s.as_bytes();
    match bytes.first()? {
        b'1' => {
            if bytes.len() == 1 {
                return Some(1000);
            }
            if bytes[1] != b'.' || bytes.len() > 5 {
                return None;
            }
            if bytes[2..].iter().all(|&b| b == b'0') {
                Some(1000)
            } else {
                None
            }
        }
        b'0' => {
            if bytes.len() == 1 {
                return Some(0);
            }
            if bytes[1] != b'.' || bytes.len() > 5 {
                return None;
            }
            let mut val: u16 = 0;
            let mut mult: u16 = 100;
            for &b in &bytes[2..] {
                if !b.is_ascii_digit() {
                    return None;
                }
                val += u16::from(b - b'0') * mult;
                mult /= 10;
            }
            Some(val)
        }
        _ => None,
    }
}

pub fn should_bypass_cache(headers: &HeaderMap, query_nocache: bool) -> bool {
    if query_nocache {
        return true;
    }
    if let Some(cc) = headers
        .get(header::CACHE_CONTROL)
        .and_then(|v| v.to_str().ok())
        && (cc.contains("no-cache") || cc.contains("no-store"))
    {
        return true;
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
    fn test_accept_q_factor_weights_and_zero_rejection() {
        // Explicit q=0 rejects AVIF and selects WebP
        let mut h = HeaderMap::new();
        h.insert(
            header::ACCEPT,
            "image/avif;q=0, image/webp;q=0.9".parse().unwrap(),
        );
        assert_eq!(
            negotiate_auto_format(&h, true, true),
            Some(ResolvedFormat::Webp)
        );

        // Higher client q-weight wins over server default Avif > Webp preference
        h.insert(
            header::ACCEPT,
            "image/webp;q=0.9, image/avif;q=0.5".parse().unwrap(),
        );
        assert_eq!(
            negotiate_auto_format(&h, true, true),
            Some(ResolvedFormat::Webp)
        );

        // Equal q-weights tie-break in favor of Avif
        h.insert(
            header::ACCEPT,
            "image/webp;q=0.800, image/avif;q=0.8".parse().unwrap(),
        );
        assert_eq!(
            negotiate_auto_format(&h, true, true),
            Some(ResolvedFormat::Avif)
        );

        // Both explicitly rejected with q=0 -> fallback to origin (None)
        h.insert(
            header::ACCEPT,
            "image/avif;q=0.0, image/webp;q=0, image/*;q=0.8"
                .parse()
                .unwrap(),
        );
        assert_eq!(negotiate_auto_format(&h, true, true), None);

        // Wildcard-only Accept (e.g. curl or legacy browser) stays on origin format
        h.insert(
            header::ACCEPT,
            "image/png, image/*;q=0.8, */*;q=0.5".parse().unwrap(),
        );
        assert_eq!(negotiate_auto_format(&h, true, true), None);
    }

    #[test]
    fn test_accept_multiple_headers_params_and_malformed_tokens() {
        let mut h = HeaderMap::new();
        h.append(
            header::ACCEPT,
            "image/avifextra, image/webp;profile=1;q=0.6, garbage;q=99"
                .parse()
                .unwrap(),
        );
        h.append(
            header::ACCEPT,
            "image/avif;q=1.5, image/avif;Q=0.75".parse().unwrap(),
        );
        // `image/avifextra` is not `image/avif`, `q=1.5` is invalid and ignored, `Q=0.75` > `0.6`
        assert_eq!(
            negotiate_auto_format(&h, true, true),
            Some(ResolvedFormat::Avif)
        );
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
