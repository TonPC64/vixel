use crate::config::AppConfig;
use crate::error::AppError;
use axum::{
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use moka::future::Cache;
use std::net::{IpAddr, SocketAddr};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};

#[derive(Debug)]
struct TokenBucket {
    tokens: f64,
    last_refill: Instant,
}

#[derive(Debug)]
struct ClientState {
    bucket: Mutex<TokenBucket>,
    in_flight: AtomicUsize,
}

/// Bounded per-client token-bucket rate limiter and in-flight concurrency limiter.
#[derive(Clone)]
pub struct RateLimiter {
    enabled: bool,
    rps: Option<u32>,
    burst: u32,
    max_concurrent: Option<usize>,
    trust_proxy_headers: bool,
    clients: Cache<String, Arc<ClientState>>,
}

impl RateLimiter {
    pub fn new(cfg: &AppConfig) -> Self {
        let rps = cfg.rate_limit_rps.filter(|&r| r > 0);
        let max_concurrent = cfg.max_concurrent_per_client.filter(|&c| c > 0);
        let enabled = rps.is_some() || max_concurrent.is_some();
        let clients = Cache::builder()
            .max_capacity(10_000)
            .time_to_idle(Duration::from_secs(300))
            .build();

        Self {
            enabled,
            rps,
            burst: cfg.rate_limit_burst.max(1),
            max_concurrent,
            trust_proxy_headers: cfg.trust_proxy_headers,
            clients,
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Resolves the rate-limit identity for an incoming request.
    ///
    /// Preference order:
    /// 1. Hashed API key (`key:<blake3>`) when `X-API-Key`, `API-Key`, or `Authorization: Bearer` is present.
    /// 2. Trusted forwarded client IP (`X-Forwarded-For` leftmost entry or `X-Real-IP`) **only** when
    ///    `trust_proxy_headers = true`.
    /// 3. Direct TCP peer `ConnectInfo<SocketAddr>` IP (`ip:<addr>`).
    /// 4. Fallback `"global:anonymous"` when no peer address is available (e.g. in-memory test routers).
    pub fn client_identity(&self, headers: &HeaderMap, peer: Option<SocketAddr>) -> String {
        if let Some(api_key) = extract_api_key(headers) {
            let digest = blake3::hash(api_key.as_bytes()).to_hex();
            return format!("key:{digest}");
        }

        if self.trust_proxy_headers
            && let Some(forwarded_ip) = extract_forwarded_ip(headers)
        {
            return format!("ip:{forwarded_ip}");
        }

        if let Some(addr) = peer {
            return format!("ip:{}", addr.ip());
        }

        "global:anonymous".to_string()
    }

    /// Attempts to acquire both a rate-limit token and a per-client concurrency slot.
    pub async fn check_and_acquire(
        &self,
        identity: &str,
    ) -> Result<Option<ConcurrencyPermit>, u64> {
        if !self.enabled {
            return Ok(None);
        }

        let initial_tokens = self.burst as f64;
        let state = self
            .clients
            .get_with(identity.to_string(), async {
                Arc::new(ClientState {
                    bucket: Mutex::new(TokenBucket {
                        tokens: initial_tokens,
                        last_refill: Instant::now(),
                    }),
                    in_flight: AtomicUsize::new(0),
                })
            })
            .await;

        // 1. Check per-client concurrency limit first so rejected requests don't consume tokens.
        let permit = if let Some(limit) = self.max_concurrent {
            let mut cur = state.in_flight.load(Ordering::Relaxed);
            loop {
                if cur >= limit {
                    metrics::counter!("vixel_rate_limited_total", "reason" => "concurrency")
                        .increment(1);
                    return Err(1);
                }
                match state.in_flight.compare_exchange_weak(
                    cur,
                    cur + 1,
                    Ordering::AcqRel,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => {
                        break Some(ConcurrencyPermit {
                            state: state.clone(),
                        });
                    }
                    Err(actual) => cur = actual,
                }
            }
        } else {
            None
        };

        // 2. Check token bucket rate limit.
        if let Some(rps) = self.rps {
            let mut bucket = state.bucket.lock().expect("token bucket mutex poisoned");
            let now = Instant::now();
            let elapsed = now.duration_since(bucket.last_refill).as_secs_f64();
            let capacity = self.burst as f64;
            bucket.tokens = (bucket.tokens + elapsed * (rps as f64)).min(capacity);
            bucket.last_refill = now;

            if bucket.tokens < 1.0 {
                let missing = 1.0 - bucket.tokens;
                let wait_secs = (missing / (rps as f64)).ceil().max(1.0) as u64;
                drop(bucket);
                drop(permit);
                metrics::counter!("vixel_rate_limited_total", "reason" => "rate").increment(1);
                return Err(wait_secs);
            }
            bucket.tokens -= 1.0;
        }

        Ok(permit)
    }
}

#[derive(Debug)]
pub struct ConcurrencyPermit {
    state: Arc<ClientState>,
}

impl Drop for ConcurrencyPermit {
    fn drop(&mut self) {
        self.state.in_flight.fetch_sub(1, Ordering::Release);
    }
}

/// Axum middleware enforcing per-client request rate and concurrency limits.
pub async fn rate_limit_middleware(
    State(limiter): State<RateLimiter>,
    req: Request,
    next: Next,
) -> Response {
    if !limiter.is_enabled() {
        return next.run(req).await;
    }

    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0);
    let identity = limiter.client_identity(req.headers(), peer);

    let _permit = match limiter.check_and_acquire(&identity).await {
        Ok(permit) => permit,
        Err(retry_after_secs) => {
            let mut resp =
                AppError::Overloaded("request rate or concurrency limit exceeded".into())
                    .into_response();
            *resp.status_mut() = StatusCode::TOO_MANY_REQUESTS;
            if let Ok(val) = HeaderValue::from_str(&retry_after_secs.to_string()) {
                resp.headers_mut().insert(http::header::RETRY_AFTER, val);
            }
            resp.headers_mut().insert(
                http::header::CACHE_CONTROL,
                HeaderValue::from_static("no-store"),
            );
            return resp;
        }
    };

    next.run(req).await
}

fn extract_api_key(headers: &HeaderMap) -> Option<&str> {
    headers
        .get("x-api-key")
        .or_else(|| headers.get("api-key"))
        .and_then(|v| v.to_str().ok())
        .or_else(|| {
            headers
                .get(http::header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.strip_prefix("Bearer "))
        })
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn extract_forwarded_ip(headers: &HeaderMap) -> Option<IpAddr> {
    if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
        for part in xff.split(',') {
            if let Ok(ip) = part.trim().parse::<IpAddr>() {
                return Some(ip);
            }
        }
    }
    if let Some(xri) = headers.get("x-real-ip").and_then(|v| v.to_str().ok())
        && let Ok(ip) = xri.trim().parse::<IpAddr>()
    {
        return Some(ip);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cgroup::SystemResources;

    #[test]
    fn test_client_identity_ignores_spoofed_headers_by_default() {
        let mut cfg = AppConfig::auto_tuned(&SystemResources::detect());
        cfg.rate_limit_rps = Some(10);
        let limiter = RateLimiter::new(&cfg);

        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", "1.2.3.4".parse().unwrap());
        headers.insert("x-real-ip", "5.6.7.8".parse().unwrap());

        let peer: SocketAddr = "198.51.100.10:4321".parse().unwrap();
        assert_eq!(
            limiter.client_identity(&headers, Some(peer)),
            "ip:198.51.100.10"
        );

        // When trust_proxy_headers = true, forwarded IP is honored.
        cfg.trust_proxy_headers = true;
        let trusted_limiter = RateLimiter::new(&cfg);
        assert_eq!(
            trusted_limiter.client_identity(&headers, Some(peer)),
            "ip:1.2.3.4"
        );

        // API key takes precedence and is hashed (never stored raw).
        headers.insert("x-api-key", "secret-client-token".parse().unwrap());
        let key_id = trusted_limiter.client_identity(&headers, Some(peer));
        assert!(key_id.starts_with("key:"));
        assert!(!key_id.contains("secret-client-token"));
    }

    #[tokio::test]
    async fn test_token_bucket_and_concurrency_limits() {
        let mut cfg = AppConfig::auto_tuned(&SystemResources::detect());
        cfg.rate_limit_rps = Some(1);
        cfg.rate_limit_burst = 2;
        cfg.max_concurrent_per_client = Some(1);
        let limiter = RateLimiter::new(&cfg);

        // 1st request acquires permit and consumes 1 token.
        let p1 = limiter.check_and_acquire("ip:203.0.113.1").await.unwrap();
        // 2nd concurrent request is rejected due to concurrency=1.
        assert_eq!(
            limiter
                .check_and_acquire("ip:203.0.113.1")
                .await
                .unwrap_err(),
            1
        );
        // Drop 1st permit; 2nd request can now acquire (uses 2nd burst token).
        drop(p1);
        let p2 = limiter.check_and_acquire("ip:203.0.113.1").await.unwrap();
        drop(p2);
        // 3rd immediate request exceeds burst=2 -> rejected with Retry-After >= 1.
        assert!(limiter.check_and_acquire("ip:203.0.113.1").await.is_err());

        // Different client identity has an independent quota.
        assert!(limiter.check_and_acquire("ip:203.0.113.2").await.is_ok());
    }
}
