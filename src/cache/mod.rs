pub mod key;

use crate::config::{AppConfig, L2Backend};
use crate::engine::TransformOutput;
use crate::engine::ops::ResolvedFormat;
use crate::error::AppError;
use crate::source::storage::build_s3_operator;
use bytes::{Bytes, BytesMut};
use moka::future::Cache;
use opendal::{Operator, services};
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

const L2_MAGIC: &[u8; 4] = b"VX01";
const L2_HEADER_LEN: usize = 13;

#[derive(Debug, Clone)]
pub struct CachedImage {
    pub bytes: Bytes,
    pub format: ResolvedFormat,
    pub width: u32,
    pub height: u32,
    pub etag: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheHitTier {
    L1Memory,
    L2Store,
    Miss,
}

impl CacheHitTier {
    pub const fn header_value(self) -> &'static str {
        match self {
            Self::L1Memory => "HIT-L1",
            Self::L2Store => "HIT-L2",
            Self::Miss => "MISS",
        }
    }
}

#[derive(Clone)]
pub struct TieredCache {
    l1: Cache<String, CachedImage>,
    l2: Option<Operator>,
    l2_prefix: String,
    hits_l1: Arc<AtomicU64>,
    hits_l2: Arc<AtomicU64>,
    misses: Arc<AtomicU64>,
}

impl TieredCache {
    pub fn new(cfg: &AppConfig) -> anyhow::Result<Self> {
        let l1 = Cache::builder()
            .max_capacity(cfg.l1_cache_bytes)
            .weigher(|_k: &String, v: &CachedImage| {
                (v.bytes.len().saturating_add(128)).min(u32::MAX as usize) as u32
            })
            .time_to_idle(Duration::from_secs(cfg.l2_cache.ttl_secs.max(60)))
            .build();

        let (l2, l2_prefix) = match cfg.l2_cache.backend {
            L2Backend::None => (None, String::new()),
            L2Backend::Disk => {
                std::fs::create_dir_all(&cfg.l2_cache.disk_dir)?;
                let root_str = cfg.l2_cache.disk_dir.to_string_lossy().to_string();
                let builder = services::Fs::default().root(&root_str);
                let op = Operator::new(builder)?.finish();
                (Some(op), String::new())
            }
            L2Backend::Redis => {
                let endpoint = cfg
                    .l2_cache
                    .redis_url
                    .as_deref()
                    .unwrap_or("redis://127.0.0.1:6379");
                let builder = services::Redis::default()
                    .endpoint(endpoint)
                    .default_ttl(Duration::from_secs(cfg.l2_cache.ttl_secs.max(60)));
                let op = Operator::new(builder)?.finish();
                (Some(op), "vixel:".to_string())
            }
            L2Backend::S3 => {
                let s3_cfg = cfg.s3.as_ref().ok_or_else(|| {
                    anyhow::anyhow!("L2 cache backend 's3' requires [s3] configuration")
                })?;
                let op = build_s3_operator(s3_cfg, &s3_cfg.bucket)?;
                (Some(op), cfg.l2_cache.s3_prefix.clone())
            }
        };

        Ok(Self {
            l1,
            l2,
            l2_prefix,
            hits_l1: Arc::new(AtomicU64::new(0)),
            hits_l2: Arc::new(AtomicU64::new(0)),
            misses: Arc::new(AtomicU64::new(0)),
        })
    }

    pub fn stats(&self) -> (u64, u64, u64, u64) {
        (
            self.hits_l1.load(Ordering::Relaxed),
            self.hits_l2.load(Ordering::Relaxed),
            self.misses.load(Ordering::Relaxed),
            self.l1.weighted_size(),
        )
    }

    /// Looks up L1 -> L2 -> Singleflight-coalesced compute closure!
    pub async fn get_or_compute<F, Fut>(
        &self,
        cache_key: String,
        bypass_cache: bool,
        compute: F,
    ) -> Result<(CachedImage, CacheHitTier), AppError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<TransformOutput, AppError>>,
    {
        let etag = key::key_to_etag(&cache_key);

        if bypass_cache {
            let out = compute().await?;
            let img = CachedImage {
                bytes: out.bytes,
                format: out.format,
                width: out.width,
                height: out.height,
                etag,
            };
            self.misses.fetch_add(1, Ordering::Relaxed);
            return Ok((img, CacheHitTier::Miss));
        }

        // Fast lock-free L1 check
        if let Some(hit) = self.l1.get(&cache_key).await {
            self.hits_l1.fetch_add(1, Ordering::Relaxed);
            metrics::counter!("vixel_cache_requests_total", "tier" => "l1_hit").increment(1);
            return Ok((hit, CacheHitTier::L1Memory));
        }

        let tier_tracker = Arc::new(AtomicU64::new(0)); // 0=coalesced L1, 1=L2 hit, 2=fresh miss
        let tracker_clone = tier_tracker.clone();
        let l2_clone = self.l2.clone();
        let l2_prefix = self.l2_prefix.clone();
        let key_for_loader = cache_key.clone();
        let etag_clone = etag.clone();

        let entry = self
            .l1
            .try_get_with(cache_key.clone(), async move {
                // Check L2 store inside singleflight so concurrent misses don't stampede Redis/S3!
                if let Some(ref op) = l2_clone
                    && let Some(l2_img) =
                        read_l2_entry(op, &l2_prefix, &key_for_loader, &etag_clone).await
                {
                    tracker_clone.store(1, Ordering::Relaxed);
                    return Ok(l2_img);
                }

                tracker_clone.store(2, Ordering::Relaxed);
                let out = compute().await?;
                let created = CachedImage {
                    bytes: out.bytes,
                    format: out.format,
                    width: out.width,
                    height: out.height,
                    etag: etag_clone,
                };

                if let Some(op) = l2_clone {
                    let encoded_env = encode_l2_envelope(&created);
                    let path = format_l2_path(&l2_prefix, &key_for_loader);
                    tokio::spawn(async move {
                        let _ = op.write(&path, encoded_env).await;
                    });
                }

                Ok::<CachedImage, AppError>(created)
            })
            .await
            .map_err(|arc_err| (*arc_err).clone())?;

        match tier_tracker.load(Ordering::Relaxed) {
            1 => {
                self.hits_l2.fetch_add(1, Ordering::Relaxed);
                metrics::counter!("vixel_cache_requests_total", "tier" => "l2_hit").increment(1);
                Ok((entry, CacheHitTier::L2Store))
            }
            2 => {
                self.misses.fetch_add(1, Ordering::Relaxed);
                metrics::counter!("vixel_cache_requests_total", "tier" => "miss").increment(1);
                Ok((entry, CacheHitTier::Miss))
            }
            _ => {
                // Coalesced waiter got result from in-flight leader!
                self.hits_l1.fetch_add(1, Ordering::Relaxed);
                metrics::counter!("vixel_cache_requests_total", "tier" => "coalesced_hit")
                    .increment(1);
                Ok((entry, CacheHitTier::L1Memory))
            }
        }
    }

    #[allow(dead_code)]
    fn write_l2_background(&self, cache_key: &str, img: &CachedImage) {
        if let Some(ref op) = self.l2 {
            let op = op.clone();
            let path = format_l2_path(&self.l2_prefix, cache_key);
            let env = encode_l2_envelope(img);
            tokio::spawn(async move {
                let _ = op.write(&path, env).await;
            });
        }
    }
}

fn format_l2_path(prefix: &str, key: &str) -> String {
    let shard = &key[..key.len().min(2)];
    format!("{prefix}{shard}/{key}.vxl")
}

fn format_to_u8(fmt: ResolvedFormat) -> u8 {
    match fmt {
        ResolvedFormat::Jpeg => 1,
        ResolvedFormat::Png => 2,
        ResolvedFormat::Webp => 3,
        ResolvedFormat::Avif => 4,
        ResolvedFormat::Gif => 5,
        ResolvedFormat::Tiff => 6,
        ResolvedFormat::Blurhash => 7,
        ResolvedFormat::Thumbhash => 8,
    }
}

fn u8_to_format(b: u8) -> Option<ResolvedFormat> {
    match b {
        1 => Some(ResolvedFormat::Jpeg),
        2 => Some(ResolvedFormat::Png),
        3 => Some(ResolvedFormat::Webp),
        4 => Some(ResolvedFormat::Avif),
        5 => Some(ResolvedFormat::Gif),
        6 => Some(ResolvedFormat::Tiff),
        7 => Some(ResolvedFormat::Blurhash),
        8 => Some(ResolvedFormat::Thumbhash),
        _ => None,
    }
}

fn encode_l2_envelope(img: &CachedImage) -> Bytes {
    let mut buf = BytesMut::with_capacity(L2_HEADER_LEN + img.bytes.len());
    buf.extend_from_slice(L2_MAGIC);
    buf.extend_from_slice(&[format_to_u8(img.format)]);
    buf.extend_from_slice(&img.width.to_le_bytes());
    buf.extend_from_slice(&img.height.to_le_bytes());
    buf.extend_from_slice(&img.bytes);
    buf.freeze()
}

async fn read_l2_entry(op: &Operator, prefix: &str, key: &str, etag: &str) -> Option<CachedImage> {
    let path = format_l2_path(prefix, key);
    let raw = op.read(&path).await.ok()?.to_bytes();
    if raw.len() <= L2_HEADER_LEN || &raw[0..4] != L2_MAGIC {
        return None;
    }
    let format = u8_to_format(raw[4])?;
    let width = u32::from_le_bytes([raw[5], raw[6], raw[7], raw[8]]);
    let height = u32::from_le_bytes([raw[9], raw[10], raw[11], raw[12]]);
    // Zero-copy slice off the OpenDAL buffer!
    let bytes = raw.slice(L2_HEADER_LEN..);
    Some(CachedImage {
        bytes,
        format,
        width,
        height,
        etag: etag.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_l2_format_roundtrip_for_all_resolved_formats() {
        for fmt in [
            ResolvedFormat::Jpeg,
            ResolvedFormat::Png,
            ResolvedFormat::Webp,
            ResolvedFormat::Avif,
            ResolvedFormat::Gif,
            ResolvedFormat::Tiff,
            ResolvedFormat::Blurhash,
            ResolvedFormat::Thumbhash,
        ] {
            let code = format_to_u8(fmt);
            assert_eq!(u8_to_format(code), Some(fmt));
        }
        assert_eq!(u8_to_format(255), None);
    }
}
