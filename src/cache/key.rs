use crate::engine::ops::{ResolvedFormat, TransformRequest};
use crate::source::SourceRef;

pub fn compute_cache_key(
    source: &SourceRef,
    req: &TransformRequest,
    preferred_auto: Option<ResolvedFormat>,
    default_quality: u8,
) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"vixel:v1|");
    hasher.update(source.canonical_id().as_bytes());
    hasher.update(b"|auto:");
    if let Some(fmt) = preferred_auto {
        hasher.update(fmt.as_str().as_bytes());
    } else {
        hasher.update(b"origin");
    }
    hasher.update(b"|dq:");
    hasher.update(&[default_quality]);
    hasher.update(b"|req:");
    if let Ok(req_bytes) = serde_json::to_vec(req) {
        hasher.update(&req_bytes);
    }
    hasher.finalize().to_hex().to_string()
}

pub fn key_to_etag(cache_key: &str) -> String {
    let short = &cache_key[..cache_key.len().min(24)];
    format!("\"vx-{short}\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cache_key_differentiates_negotiated_formats_and_quality() {
        let src = SourceRef::RemoteUrl("https://cdn.example.com/a.jpg".to_string());
        let req = TransformRequest::default();

        let k_orig = compute_cache_key(&src, &req, None, 82);
        let k_webp = compute_cache_key(&src, &req, Some(ResolvedFormat::Webp), 82);
        let k_avif = compute_cache_key(&src, &req, Some(ResolvedFormat::Avif), 82);
        let k_q90 = compute_cache_key(&src, &req, Some(ResolvedFormat::Webp), 90);

        assert_ne!(k_orig, k_webp);
        assert_ne!(k_webp, k_avif);
        assert_ne!(k_webp, k_q90);

        let etag = key_to_etag(&k_webp);
        assert!(etag.starts_with("\"vx-") && etag.ends_with('"'));

        let req_lossless = TransformRequest {
            lossless: true,
            ..Default::default()
        };
        let k_lossless = compute_cache_key(&src, &req_lossless, Some(ResolvedFormat::Webp), 82);
        assert_ne!(k_webp, k_lossless);
    }
}
