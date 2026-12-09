use crate::cgroup::read_current_memory_bytes;
use crate::server::AppState;
use axum::{
    Json,
    extract::State,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Serialize;
use std::sync::Arc;
use utoipa::ToSchema;

#[derive(Serialize, ToSchema)]
pub struct BannerResponse {
    pub service: &'static str,
    pub version: &'static str,
    pub engine: &'static str,
    pub proxy_route: &'static str,
    pub rest_routes: &'static [&'static str],
}

#[derive(Serialize, ToSchema)]
pub struct HealthResponse {
    pub status: &'static str,
    pub version: &'static str,
    pub uptime_secs: u64,
    pub workers_total: usize,
    pub workers_available: usize,
    pub effective_memory_bytes: u64,
    pub current_memory_bytes: Option<u64>,
    pub pixel_budget_bytes: u64,
    pub pixel_budget_used_bytes: u64,
    pub cache_l1_capacity_bytes: u64,
    pub cache_l1_used_bytes: u64,
    pub cache_hits_l1: u64,
    pub cache_hits_l2: u64,
    pub cache_misses: u64,
    pub simd_features: Vec<&'static str>,
}

/// Service banner and available route listing
#[utoipa::path(
    get,
    path = "/",
    tag = "System",
    responses(
        (status = 200, description = "Service banner and route index", body = BannerResponse)
    )
)]
pub async fn handle_root() -> Json<BannerResponse> {
    Json(BannerResponse {
        service: "vixel",
        version: env!("CARGO_PKG_VERSION"),
        engine: "pure-rust-simd",
        proxy_route: "/px/{signature}/{options}/{source_url}",
        rest_routes: &[
            "/resize",
            "/fit",
            "/enlarge",
            "/crop",
            "/smartcrop",
            "/extract",
            "/thumbnail",
            "/rotate",
            "/autorotate",
            "/flip",
            "/flop",
            "/blur",
            "/sharpen",
            "/grayscale",
            "/watermark",
            "/convert",
            "/pipeline",
            "/info",
            "/health",
            "/metrics",
        ],
    })
}

/// Runtime health, memory budget, and cache metrics
#[utoipa::path(
    get,
    path = "/health",
    tag = "System",
    responses(
        (status = 200, description = "Server health and runtime telemetry", body = HealthResponse)
    )
)]
pub async fn handle_health(State(state): State<Arc<AppState>>) -> Json<HealthResponse> {
    let (hits_l1, hits_l2, misses, l1_used) = state.cache.stats();
    Json(HealthResponse {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
        uptime_secs: state.started_at.elapsed().as_secs(),
        workers_total: state.config.workers,
        workers_available: state.engine.available_workers(),
        effective_memory_bytes: state.sys.effective_memory_bytes,
        current_memory_bytes: read_current_memory_bytes(),
        pixel_budget_bytes: state.config.pixel_budget_bytes,
        pixel_budget_used_bytes: state.engine.active_memory_budget_used_bytes(),
        cache_l1_capacity_bytes: state.config.l1_cache_bytes,
        cache_l1_used_bytes: l1_used,
        cache_hits_l1: hits_l1,
        cache_hits_l2: hits_l2,
        cache_misses: misses,
        simd_features: state.sys.simd_features.clone(),
    })
}

/// Kubernetes liveness probe (`/healthz`)
#[utoipa::path(
    get,
    path = "/healthz",
    tag = "System",
    responses(
        (status = 200, description = "Process is alive")
    )
)]
pub async fn handle_healthz() -> (StatusCode, Json<serde_json::Value>) {
    (StatusCode::OK, Json(serde_json::json!({ "status": "ok" })))
}

/// Kubernetes readiness probe (`/readyz`) checking worker capacity and optional `fs_root`
#[utoipa::path(
    get,
    path = "/readyz",
    tag = "System",
    responses(
        (status = 200, description = "Server is ready to accept traffic"),
        (status = 503, description = "Server is overloaded or fs_root is unavailable")
    )
)]
pub async fn handle_readyz(
    State(state): State<Arc<AppState>>,
) -> (StatusCode, Json<serde_json::Value>) {
    if state.engine.available_workers() == 0 {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({ "status": "overloaded" })),
        );
    }
    if let Some(ref root) = state.config.fs_root
        && !root.is_dir()
    {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({ "status": "fs_root_unavailable" })),
        );
    }
    (
        StatusCode::OK,
        Json(serde_json::json!({ "status": "ready" })),
    )
}

/// Prometheus text metrics exposition endpoint
#[utoipa::path(
    get,
    path = "/metrics",
    tag = "System",
    responses(
        (status = 200, description = "Prometheus metrics in text exposition format", content_type = "text/plain"),
        (status = 503, description = "Metrics recorder disabled")
    )
)]
pub async fn handle_metrics(State(state): State<Arc<AppState>>) -> Response {
    match state.prom_handle.as_ref() {
        Some(h) => (
            StatusCode::OK,
            [(
                header::CONTENT_TYPE,
                "text/plain; version=0.0.4; charset=utf-8",
            )],
            h.render(),
        )
            .into_response(),
        None => (StatusCode::SERVICE_UNAVAILABLE, "metrics recorder disabled").into_response(),
    }
}

/// Generated OpenAPI 3.1 specification
#[utoipa::path(
    get,
    path = "/openapi.json",
    tag = "System",
    responses(
        (status = 200, description = "OpenAPI 3.1 specification JSON")
    )
)]
pub async fn handle_openapi() -> Json<utoipa::openapi::OpenApi> {
    Json(crate::server::openapi::openapi_spec())
}
