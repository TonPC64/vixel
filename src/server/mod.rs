pub mod auth;
pub mod negotiate;
pub mod openapi;
pub mod rate_limit;
pub mod routes_proxy;
pub mod routes_rest;
pub mod routes_system;

use crate::cache::TieredCache;
use crate::cgroup::SystemResources;
use crate::config::AppConfig;
use crate::engine::buffer::PixelBuffer;
use crate::engine::ops::{Operation, TransformRequest};
use crate::engine::{ImageEngine, OverlayMap, watermark};
use crate::error::AppError;
use crate::server::auth::SecurityGuard;
use crate::server::rate_limit::{RateLimiter, rate_limit_middleware};
use crate::source::SourceResolver;
use axum::{Router, extract::DefaultBodyLimit, routing::get};
use metrics_exporter_prometheus::PrometheusHandle;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tower_http::{cors::CorsLayer, timeout::TimeoutLayer, trace::TraceLayer};

pub struct AppState {
    pub config: AppConfig,
    pub sys: SystemResources,
    pub engine: ImageEngine,
    pub sources: SourceResolver,
    pub cache: TieredCache,
    pub watermark_cache: moka::future::Cache<String, Arc<PixelBuffer>>,
    pub security: SecurityGuard,
    pub rate_limiter: RateLimiter,
    pub prom_handle: Option<PrometheusHandle>,
    pub started_at: Instant,
}

impl AppState {
    pub fn new(
        config: AppConfig,
        sys: SystemResources,
        prom_handle: Option<PrometheusHandle>,
    ) -> anyhow::Result<Arc<Self>> {
        let engine = ImageEngine::new(&config);
        let sources = SourceResolver::new(&config)?;
        let cache = TieredCache::new(&config)?;
        let security = SecurityGuard::new(&config);
        let rate_limiter = RateLimiter::new(&config);
        let wm_cap = (config.l1_cache_bytes / 4).clamp(4 * 1024 * 1024, 32 * 1024 * 1024);
        let watermark_cache = moka::future::Cache::builder()
            .max_capacity(wm_cap)
            .weigher(|_k: &String, v: &Arc<PixelBuffer>| v.byte_len().min(u32::MAX as usize) as u32)
            .time_to_live(Duration::from_secs(3600))
            .build();

        Ok(Arc::new(Self {
            config,
            sys,
            engine,
            sources,
            cache,
            watermark_cache,
            security,
            rate_limiter,
            prom_handle,
            started_at: Instant::now(),
        }))
    }

    /// Resolves and decodes `Operation::WatermarkImage` overlays through the bounded L1 `moka` cache.
    pub async fn resolve_watermark_overlays(
        &self,
        req: &TransformRequest,
    ) -> Result<OverlayMap, AppError> {
        let mut overlays = OverlayMap::new();
        for op in &req.ops {
            let Operation::WatermarkImage { source, .. } = op else {
                continue;
            };
            if overlays.contains_key(source) || source.starts_with("data:") {
                continue;
            }
            let src_key = source.clone();
            let buf = self
                .watermark_cache
                .try_get_with(src_key, async {
                    let bytes = self.fetch_watermark_source(source).await?;
                    let max_dim = self.config.max_src_dimension;
                    let max_px = self.config.max_src_pixels;
                    let budget = self.config.pixel_budget_bytes;
                    let decoded = tokio::task::spawn_blocking(move || {
                        watermark::decode_overlay_bytes(&bytes, max_dim, max_px, budget)
                    })
                    .await
                    .map_err(|e| {
                        AppError::Internal(format!("watermark decode task panicked: {e}"))
                    })??;
                    Ok::<_, AppError>(Arc::new(decoded))
                })
                .await
                .map_err(|e| (*e).clone())?;
            overlays.insert(source.clone(), buf);
        }
        Ok(overlays)
    }

    async fn fetch_configured_asset(
        &self,
        asset: &str,
        label: &str,
    ) -> Result<bytes::Bytes, AppError> {
        if asset.starts_with("http://")
            || asset.starts_with("https://")
            || asset.starts_with("http:/")
            || asset.starts_with("https:/")
            || asset.starts_with("s3:/")
            || asset.starts_with("gs:/")
            || asset.starts_with("azblob:/")
            || asset.starts_with("fs:/")
        {
            let src_ref = self.sources.parse_proxy_target(asset)?;
            return self.sources.fetch(&src_ref).await;
        }
        let raw = tokio::fs::read(asset).await.map_err(|e| {
            AppError::NotFound(format!("failed to read {label} file '{asset}': {e}"))
        })?;
        if raw.len() > self.sources.max_src_bytes() {
            return Err(AppError::PayloadTooLarge(format!(
                "{label} file exceeds max_src_bytes"
            )));
        }
        Ok(bytes::Bytes::from(raw))
    }

    /// Fetches the configured `fallback_image` bytes if configured.
    pub async fn fetch_fallback_bytes(&self) -> Option<bytes::Bytes> {
        let path_or_uri = self.config.fallback_image.as_deref()?;
        self.fetch_configured_asset(path_or_uri, "fallback")
            .await
            .ok()
    }

    async fn fetch_watermark_source(&self, source: &str) -> Result<bytes::Bytes, AppError> {
        if let Some(rest) = source.strip_prefix("preset:") {
            let (preset_name, expected_src) = rest.split_once(':').ok_or_else(|| {
                AppError::BadRequest("malformed watermark preset reference".into())
            })?;
            let preset = self.config.watermarks.get(preset_name).ok_or_else(|| {
                AppError::Forbidden(format!("unknown watermark preset '{preset_name}'"))
            })?;
            if preset.image.as_deref() != Some(expected_src) {
                return Err(AppError::Forbidden(
                    "watermark preset source mismatch".into(),
                ));
            }
            return self
                .fetch_configured_asset(expected_src, "preset watermark")
                .await;
        }

        let src_ref = self.sources.parse_proxy_target(source)?;
        self.sources.fetch(&src_ref).await
    }
}

pub fn build_router(state: Arc<AppState>) -> Router {
    let body_limit = state.config.max_src_bytes.saturating_add(1024 * 1024);
    let req_timeout = Duration::from_secs(state.config.http_timeout_secs.saturating_add(15));
    let rate_limiter = state.rate_limiter.clone();

    let protected_routes = Router::new()
        // Signed & unsigned path proxy
        .route(
            "/px/{sig}/{options}/{*target}",
            get(routes_proxy::handle_proxy),
        )
        // Direct transform, pipeline, and inspection endpoints
        .route(
            "/resize",
            get(routes_rest::handle_resize).post(routes_rest::handle_resize),
        )
        .route(
            "/fit",
            get(routes_rest::handle_fit).post(routes_rest::handle_fit),
        )
        .route(
            "/enlarge",
            get(routes_rest::handle_enlarge).post(routes_rest::handle_enlarge),
        )
        .route(
            "/crop",
            get(routes_rest::handle_crop).post(routes_rest::handle_crop),
        )
        .route(
            "/smartcrop",
            get(routes_rest::handle_smartcrop).post(routes_rest::handle_smartcrop),
        )
        .route(
            "/extract",
            get(routes_rest::handle_extract).post(routes_rest::handle_extract),
        )
        .route(
            "/thumbnail",
            get(routes_rest::handle_thumbnail).post(routes_rest::handle_thumbnail),
        )
        .route(
            "/rotate",
            get(routes_rest::handle_rotate).post(routes_rest::handle_rotate),
        )
        .route(
            "/autorotate",
            get(routes_rest::handle_autorotate).post(routes_rest::handle_autorotate),
        )
        .route(
            "/flip",
            get(routes_rest::handle_flip).post(routes_rest::handle_flip),
        )
        .route(
            "/flop",
            get(routes_rest::handle_flop).post(routes_rest::handle_flop),
        )
        .route(
            "/blur",
            get(routes_rest::handle_blur).post(routes_rest::handle_blur),
        )
        .route(
            "/sharpen",
            get(routes_rest::handle_sharpen).post(routes_rest::handle_sharpen),
        )
        .route(
            "/grayscale",
            get(routes_rest::handle_grayscale).post(routes_rest::handle_grayscale),
        )
        .route(
            "/watermark",
            get(routes_rest::handle_watermark).post(routes_rest::handle_watermark),
        )
        .route(
            "/convert",
            get(routes_rest::handle_convert).post(routes_rest::handle_convert),
        )
        .route(
            "/blurhash",
            get(routes_rest::handle_blurhash).post(routes_rest::handle_blurhash),
        )
        .route(
            "/thumbhash",
            get(routes_rest::handle_thumbhash).post(routes_rest::handle_thumbhash),
        )
        .route(
            "/pipeline",
            get(routes_rest::handle_pipeline).post(routes_rest::handle_pipeline),
        )
        .route(
            "/info",
            get(routes_rest::handle_info).post(routes_rest::handle_info),
        )
        // Image overlay watermarking endpoint (GET & POST)
        .route(
            "/watermarkimage",
            get(routes_rest::handle_watermark_image).post(routes_rest::handle_watermark_image),
        )
        .route_layer(axum::middleware::from_fn_with_state(
            rate_limiter,
            rate_limit_middleware,
        ));

    Router::new()
        .route("/", get(routes_system::handle_root))
        .route("/health", get(routes_system::handle_health))
        .route("/healthz", get(routes_system::handle_healthz))
        .route("/readyz", get(routes_system::handle_readyz))
        .route("/metrics", get(routes_system::handle_metrics))
        .route("/openapi.json", get(routes_system::handle_openapi))
        .merge(protected_routes)
        .layer(DefaultBodyLimit::max(body_limit))
        .layer(TimeoutLayer::with_status_code(
            http::StatusCode::GATEWAY_TIMEOUT,
            req_timeout,
        ))
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

pub fn startup_security_warnings(cfg: &AppConfig) -> Vec<&'static str> {
    let mut warnings = Vec::new();
    if cfg.allow_unsigned || cfg.hmac_keys.is_empty() {
        warnings.push(
            "proxy endpoint /px is accepting unsigned requests (dev mode); set security_mode = 'public' and hmac_keys before exposing publicly",
        );
    }
    if cfg.api_keys.is_empty() {
        warnings.push(
            "REST transform endpoints are unauthenticated because api_keys is empty; set api_keys (or security_mode = 'public') before exposing publicly",
        );
    }
    warnings
}

pub async fn run_server(
    cfg: AppConfig,
    sys: SystemResources,
    prom_handle: PrometheusHandle,
) -> anyhow::Result<()> {
    cfg.validate()?;
    let bind_addr: SocketAddr = format!("{}:{}", cfg.host, cfg.port).parse()?;
    let state = AppState::new(cfg.clone(), sys.clone(), Some(prom_handle))?;
    let app = build_router(state);

    let listener = tokio::net::TcpListener::bind(bind_addr).await?;
    for warning in startup_security_warnings(&cfg) {
        tracing::warn!("{warning}");
    }
    tracing::info!(
        addr = %bind_addr,
        workers = cfg.workers,
        security_mode = ?cfg.security_mode,
        allow_unsigned = cfg.allow_unsigned,
        l1_cache_mb = cfg.l1_cache_bytes / (1024 * 1024),
        pixel_budget_mb = cfg.pixel_budget_bytes / (1024 * 1024),
        in_container = sys.in_container,
        simd = ?sys.simd_features,
        "vixel HTTP server listening"
    );

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;

    tracing::info!("vixel shut down cleanly");
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SecurityMode;
    use axum::body::Body;
    use http::{Request, StatusCode};
    use tower::ServiceExt;

    #[test]
    fn test_startup_security_warnings_default_unsafe_and_public() {
        let sys = SystemResources::detect();
        let default_cfg = AppConfig::auto_tuned(&sys);
        assert_eq!(startup_security_warnings(&default_cfg).len(), 2);

        let mut unsafe_with_hmac = AppConfig::auto_tuned(&sys);
        unsafe_with_hmac.hmac_keys = vec!["k1".into()];
        unsafe_with_hmac.allow_unsigned = true;
        assert_eq!(startup_security_warnings(&unsafe_with_hmac).len(), 2);

        let mut public_cfg = AppConfig::auto_tuned(&sys);
        public_cfg.security_mode = SecurityMode::Public;
        public_cfg.allow_unsigned = false;
        public_cfg.hmac_keys = vec!["hmac-key".into()];
        public_cfg.api_keys = vec!["api-key".into()];
        assert!(startup_security_warnings(&public_cfg).is_empty());
    }

    #[tokio::test]
    async fn test_router_default_public_and_explicit_unsafe_modes() {
        let sys = SystemResources::detect();

        // 1. Default (dev) mode: unsigned /px and unauthenticated REST routes are allowed
        //    (they proceed past auth to source validation, returning 400/403 instead of 401).
        let dev_cfg = AppConfig::auto_tuned(&sys);
        let dev_app = build_router(AppState::new(dev_cfg, sys.clone(), None).unwrap());
        let dev_px = dev_app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/px/unsafe/100x100/not-a-valid-source")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_ne!(dev_px.status(), StatusCode::UNAUTHORIZED);

        let dev_rest = dev_app
            .oneshot(Request::builder().uri("/info").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_ne!(dev_rest.status(), StatusCode::UNAUTHORIZED);

        // 2. Public mode: unsigned /px and unauthenticated REST routes return 401,
        //    while /healthz remains reachable for probes.
        let mut pub_cfg = AppConfig::auto_tuned(&sys);
        pub_cfg.security_mode = SecurityMode::Public;
        pub_cfg.allow_unsigned = false;
        pub_cfg.hmac_keys = vec!["pub-hmac-key".into()];
        pub_cfg.api_keys = vec!["pub-api-key".into()];
        let pub_app = build_router(AppState::new(pub_cfg, sys.clone(), None).unwrap());

        let pub_px = pub_app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/px/unsafe/100x100/https://example.com/a.jpg")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(pub_px.status(), StatusCode::UNAUTHORIZED);

        let pub_rest_unauth = pub_app
            .clone()
            .oneshot(Request::builder().uri("/info").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(pub_rest_unauth.status(), StatusCode::UNAUTHORIZED);

        let pub_rest_auth = pub_app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/info")
                    .header("x-api-key", "pub-api-key")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_ne!(pub_rest_auth.status(), StatusCode::UNAUTHORIZED);

        let pub_healthz = pub_app
            .oneshot(
                Request::builder()
                    .uri("/healthz")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(pub_healthz.status(), StatusCode::OK);

        // 3. Explicitly unsafe configuration (hmac_keys set, allow_unsigned = true):
        //    /px/unsafe proceeds past signature check.
        let mut unsafe_cfg = AppConfig::auto_tuned(&sys);
        unsafe_cfg.hmac_keys = vec!["dev-hmac-key".into()];
        unsafe_cfg.allow_unsigned = true;
        let unsafe_app = build_router(AppState::new(unsafe_cfg, sys, None).unwrap());
        let unsafe_px = unsafe_app
            .oneshot(
                Request::builder()
                    .uri("/px/unsafe/100x100/not-a-valid-source")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_ne!(unsafe_px.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn test_rate_limit_enforced_with_retry_after_and_probes_exempt() {
        let sys = SystemResources::detect();
        let mut cfg = AppConfig::auto_tuned(&sys);
        cfg.rate_limit_rps = Some(1);
        cfg.rate_limit_burst = 2;
        cfg.max_concurrent_per_client = Some(4);
        cfg.trust_proxy_headers = false;

        let app = build_router(AppState::new(cfg, sys, None).unwrap());

        // Consume burst=2 on /info.
        for _ in 0..2 {
            let resp = app
                .clone()
                .oneshot(Request::builder().uri("/info").body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_ne!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
        }

        // 3rd request (even with spoofed X-Forwarded-For!) is rejected with 429 + Retry-After.
        let throttled = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/info")
                    .header("x-forwarded-for", "203.0.113.99")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(throttled.status(), StatusCode::TOO_MANY_REQUESTS);
        assert!(throttled.headers().contains_key(http::header::RETRY_AFTER));
        assert_eq!(
            throttled
                .headers()
                .get(http::header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );

        // /px is also rate-limited for the same client identity.
        let throttled_px = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/px/unsafe/100x100/not-a-valid-source")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(throttled_px.status(), StatusCode::TOO_MANY_REQUESTS);

        // Liveness/readiness probes and operational endpoints remain exempt.
        for probe in ["/health", "/healthz", "/readyz", "/openapi.json"] {
            let resp = app
                .clone()
                .oneshot(Request::builder().uri(probe).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::OK, "probe {probe} was throttled");
        }
    }
}
