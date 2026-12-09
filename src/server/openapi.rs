use crate::server::{routes_proxy, routes_rest, routes_system};
use utoipa::openapi::security::{ApiKey, ApiKeyValue, HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::{Modify, OpenApi};

struct SecurityAddon;

impl Modify for SecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "api_key",
                SecurityScheme::ApiKey(ApiKey::Header(ApiKeyValue::new("x-api-key"))),
            );
            components.add_security_scheme(
                "bearer_auth",
                SecurityScheme::Http(HttpBuilder::new().scheme(HttpAuthScheme::Bearer).build()),
            );
        }
    }
}

/// Code-derived OpenAPI 3.1 specification for the Vixel HTTP server.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "Vixel HTTP API",
        version = env!("CARGO_PKG_VERSION"),
        description = "High-velocity Pure-Rust HTTP image processor, signed proxy, and metadata inspection service.",
        license(name = "MIT", url = "https://github.com/TonPC64/vixel/blob/main/LICENSE")
    ),
    servers(
        (url = "http://localhost:9000", description = "Local Vixel server")
    ),
    modifiers(&SecurityAddon),
    tags(
        (name = "System", description = "Service banner, health telemetry, Prometheus metrics, and OpenAPI schema"),
        (name = "Proxy", description = "HMAC-signed or unsigned URL-based image proxy"),
        (name = "Transform", description = "Direct REST image transformation endpoints (GET & POST)"),
        (name = "Inspection", description = "Image metadata and BlurHash inspection")
    ),
    paths(
        routes_system::handle_root,
        routes_system::handle_health,
        routes_system::handle_healthz,
        routes_system::handle_readyz,
        routes_system::handle_metrics,
        routes_system::handle_openapi,
        routes_proxy::handle_proxy,
        routes_rest::handle_resize,
        routes_rest::handle_fit,
        routes_rest::handle_enlarge,
        routes_rest::handle_crop,
        routes_rest::handle_smartcrop,
        routes_rest::handle_extract,
        routes_rest::handle_thumbnail,
        routes_rest::handle_rotate,
        routes_rest::handle_autorotate,
        routes_rest::handle_flip,
        routes_rest::handle_flop,
        routes_rest::handle_blur,
        routes_rest::handle_sharpen,
        routes_rest::handle_grayscale,
        routes_rest::handle_watermark,
        routes_rest::handle_watermark_image,
        routes_rest::handle_convert,
        routes_rest::handle_blurhash,
        routes_rest::handle_thumbhash,
        routes_rest::handle_pipeline,
        routes_rest::handle_info
    ),
    components(
        schemas(
            routes_system::BannerResponse,
            routes_system::HealthResponse,
            routes_rest::RestParams,
            routes_rest::InfoResponse
        )
    )
)]
pub struct ApiDoc;

/// Build the OpenAPI 3.1 specification from server route annotations.
pub fn openapi_spec() -> utoipa::openapi::OpenApi {
    ApiDoc::openapi()
}

/// Serialize the OpenAPI 3.1 specification as pretty-printed JSON with a trailing newline.
pub fn openapi_json_pretty() -> Result<String, serde_json::Error> {
    let mut json = serde_json::to_string_pretty(&openapi_spec())?;
    json.push('\n');
    Ok(json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn openapi_spec_contains_expected_routes() {
        let spec = openapi_spec();
        assert_eq!(spec.info.title, "Vixel HTTP API");
        assert_eq!(spec.info.version, env!("CARGO_PKG_VERSION"));
        for route in [
            "/",
            "/health",
            "/healthz",
            "/readyz",
            "/metrics",
            "/openapi.json",
            "/px/{sig}/{options}/{target}",
            "/resize",
            "/pipeline",
            "/info",
        ] {
            assert!(
                spec.paths.paths.contains_key(route),
                "missing route in OpenAPI spec: {route}"
            );
        }
    }

    #[test]
    fn openapi_spec_matches_committed_file() {
        let generated = openapi_json_pretty().expect("serialize OpenAPI spec");
        let spec_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/openapi.json");

        if std::env::var_os("UPDATE_OPENAPI").is_some() {
            std::fs::write(&spec_path, &generated).expect("write docs/openapi.json");
            return;
        }

        let committed = std::fs::read_to_string(&spec_path).unwrap_or_else(|e| {
            panic!(
                "Failed to read {}: {e}. Run `UPDATE_OPENAPI=1 cargo test openapi_spec_matches_committed_file` to generate it.",
                spec_path.display()
            )
        });
        assert_eq!(
            committed, generated,
            "docs/openapi.json is out of date with server routes. Run `UPDATE_OPENAPI=1 cargo test openapi_spec_matches_committed_file` to regenerate it."
        );
    }
}
