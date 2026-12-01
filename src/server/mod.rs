pub mod auth;
pub mod negotiate;
pub mod routes_proxy;
pub mod routes_rest;
pub mod routes_system;

use crate::cache::TieredCache;
use crate::cgroup::SystemResources;
use crate::config::AppConfig;
use crate::engine::ImageEngine;
use crate::server::auth::SecurityGuard;
use crate::source::SourceResolver;
use axum::{
    Router,
    extract::DefaultBodyLimit,
    routing::{get, post},
};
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
    pub security: SecurityGuard,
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

        Ok(Arc::new(Self {
            config,
            sys,
            engine,
            sources,
            cache,
            security,
            prom_handle,
            started_at: Instant::now(),
        }))
    }
}

pub fn build_router(state: Arc<AppState>) -> Router {
    let body_limit = state.config.max_src_bytes.saturating_add(1024 * 1024);
    let req_timeout = Duration::from_secs(state.config.http_timeout_secs.saturating_add(15));

    Router::new()
        .route("/", get(routes_system::handle_root))
        .route("/health", get(routes_system::handle_health))
        .route("/metrics", get(routes_system::handle_metrics))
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
            "/pipeline",
            get(routes_rest::handle_pipeline).post(routes_rest::handle_pipeline),
        )
        .route(
            "/info",
            get(routes_rest::handle_info).post(routes_rest::handle_info),
        )
        // Alias POST /watermarkimage for compatibility
        .route("/watermarkimage", post(routes_rest::handle_watermark))
        .layer(DefaultBodyLimit::max(body_limit))
        .layer(TimeoutLayer::with_status_code(
            http::StatusCode::GATEWAY_TIMEOUT,
            req_timeout,
        ))
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

pub async fn run_server(
    cfg: AppConfig,
    sys: SystemResources,
    prom_handle: PrometheusHandle,
) -> anyhow::Result<()> {
    let bind_addr: SocketAddr = format!("{}:{}", cfg.host, cfg.port).parse()?;
    let state = AppState::new(cfg.clone(), sys.clone(), Some(prom_handle))?;
    let app = build_router(state);

    let listener = tokio::net::TcpListener::bind(bind_addr).await?;
    tracing::info!(
        addr = %bind_addr,
        workers = cfg.workers,
        l1_cache_mb = cfg.l1_cache_bytes / (1024 * 1024),
        pixel_budget_mb = cfg.pixel_budget_bytes / (1024 * 1024),
        in_container = sys.in_container,
        simd = ?sys.simd_features,
        "vixel HTTP server listening"
    );

    axum::serve(listener, app)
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
