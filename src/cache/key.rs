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
