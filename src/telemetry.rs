use crate::config::LogFormat;
use metrics_exporter_prometheus::{PrometheusBuilder, PrometheusHandle};
use std::sync::OnceLock;
use tracing_subscriber::{EnvFilter, fmt, layer::SubscriberExt, util::SubscriberInitExt};

static PROM_HANDLE: OnceLock<PrometheusHandle> = OnceLock::new();

/// Guard that flushes and shuts down optional OTLP tracing on drop.
#[derive(Default)]
pub struct TracingGuard {
    #[cfg(feature = "otlp")]
    provider: Option<opentelemetry_sdk::trace::SdkTracerProvider>,
}

impl Drop for TracingGuard {
    fn drop(&mut self) {
        #[cfg(feature = "otlp")]
        if let Some(provider) = self.provider.take() {
            let _ = provider.shutdown();
        }
    }
}

/// Initializes structured tracing (pretty or JSON), without OTLP export.
pub fn init_tracing(format: LogFormat) {
    let _ = init_tracing_with_otlp(format, None, "vixel");
}

/// Initializes structured tracing and, when compiled with `--features otlp` and an
/// OTLP endpoint is configured, attaches an OpenTelemetry OTLP/HTTP trace layer.
pub fn init_tracing_with_otlp(
    format: LogFormat,
    otlp_endpoint: Option<&str>,
    service_name: &str,
) -> TracingGuard {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("vixel=info,tower_http=info"));

    #[cfg(feature = "otlp")]
    let (otel_layer, guard) = build_otlp_layer(otlp_endpoint, service_name);

    #[cfg(not(feature = "otlp"))]
    let guard = {
        let _ = (otlp_endpoint, service_name);
        TracingGuard::default()
    };

    let registry = tracing_subscriber::registry().with(filter);

    #[cfg(feature = "otlp")]
    let registry = registry.with(otel_layer);

    match format {
        LogFormat::Json => {
            let _ = registry.with(fmt::layer().json()).try_init();
        }
        LogFormat::Pretty => {
            let _ = registry.with(fmt::layer().compact()).try_init();
        }
    }

    guard
}

#[cfg(feature = "otlp")]
fn build_otlp_layer<S>(
    otlp_endpoint: Option<&str>,
    service_name: &str,
) -> (
    Option<tracing_opentelemetry::OpenTelemetryLayer<S, opentelemetry_sdk::trace::Tracer>>,
    TracingGuard,
)
where
    S: tracing::Subscriber + for<'span> tracing_subscriber::registry::LookupSpan<'span>,
{
    use opentelemetry::trace::TracerProvider as _;
    use opentelemetry_otlp::WithExportConfig;
    use opentelemetry_sdk::Resource;

    let endpoint = otlp_endpoint
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .or_else(|| {
            std::env::var("OTEL_EXPORTER_OTLP_TRACES_ENDPOINT")
                .or_else(|_| std::env::var("OTEL_EXPORTER_OTLP_ENDPOINT"))
                .ok()
                .filter(|s| !s.trim().is_empty())
        });

    let Some(endpoint) = endpoint else {
        return (None, TracingGuard { provider: None });
    };

    let Ok(exporter) = opentelemetry_otlp::SpanExporter::builder()
        .with_http()
        .with_endpoint(endpoint)
        .build()
    else {
        return (None, TracingGuard { provider: None });
    };

    let provider = opentelemetry_sdk::trace::SdkTracerProvider::builder()
        .with_batch_exporter(exporter)
        .with_resource(
            Resource::builder()
                .with_service_name(service_name.to_string())
                .build(),
        )
        .build();

    opentelemetry::global::set_tracer_provider(provider.clone());
    let tracer = provider.tracer("vixel");
    let layer = tracing_opentelemetry::layer().with_tracer(tracer);

    (
        Some(layer),
        TracingGuard {
            provider: Some(provider),
        },
    )
}

pub fn init_metrics() -> PrometheusHandle {
    PROM_HANDLE
        .get_or_init(|| {
            PrometheusBuilder::new()
                .install_recorder()
                .expect("failed to install Prometheus recorder")
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_init_tracing_and_metrics_do_not_panic() {
        init_tracing(LogFormat::Pretty);
        init_tracing(LogFormat::Json);
        let handle = init_metrics();
        let rendered = handle.render();
        assert!(rendered.is_empty() || rendered.contains('#'));
    }

    #[tokio::test]
    async fn test_init_tracing_with_otlp_does_not_panic() {
        let _guard = init_tracing_with_otlp(
            LogFormat::Pretty,
            Some("http://127.0.0.1:4318/v1/traces"),
            "vixel-test",
        );
    }
}
