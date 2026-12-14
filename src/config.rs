use crate::cgroup::SystemResources;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub host: String,
    pub port: u16,
    pub workers: usize,
    pub log_format: LogFormat,

    // Memory & Admission Guardrails
    pub l1_cache_bytes: u64,
    pub pixel_budget_bytes: u64,
    pub max_src_bytes: usize,
    pub max_src_dimension: u32,
    pub max_src_pixels: u64,
    pub max_animation_frames: u32,
    pub max_animation_pixels: u64,
    pub animation_timeout_ms: u64,
    pub queue_timeout_ms: u64,

    // Content Negotiation & Encoding Defaults
    pub auto_webp: bool,
    pub auto_avif: bool,
    pub default_quality: u8,
    pub strip_metadata: bool,
    pub cache_control: String,

    // Security & Auth
    pub security_mode: SecurityMode,
    pub hmac_keys: Vec<String>,
    pub allow_unsigned: bool,
    pub api_keys: Vec<String>,
    pub allowed_hosts: Vec<String>,
    pub allow_private_ips: bool,
    pub rate_limit_rps: Option<u32>,
    pub rate_limit_burst: u32,
    pub max_concurrent_per_client: Option<usize>,
    pub trust_proxy_headers: bool,

    // Sources
    pub http_timeout_secs: u64,
    pub http_user_agent: String,
    pub fs_root: Option<PathBuf>,
    /// Optional directory of `.ttf` / `.otf` / `.ttc` fonts for SVG `<text>` rendering (opt-in to keep container ~15 MB).
    pub svg_fonts_dir: Option<PathBuf>,
    pub s3: Option<S3Config>,
    pub gcs: Option<GcsConfig>,
    pub azblob: Option<AzblobConfig>,

    // L2 Cache
    pub l2_cache: L2CacheConfig,

    // Fallback image on upstream fetch failure (local path or source URI)
    pub fallback_image: Option<String>,
    pub fallback_cache_ttl_secs: u64,

    // Named transform presets & presets-only mode
    pub presets: HashMap<String, String>,
    pub presets_only: bool,

    // Named Watermark Presets (for safe /px/... usage)
    pub watermarks: HashMap<String, WatermarkPreset>,

    // Optional OpenTelemetry (OTLP) distributed tracing (requires `otlp` Cargo feature)
    pub otlp_endpoint: Option<String>,
    pub otlp_service_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogFormat {
    Pretty,
    Json,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SecurityMode {
    #[default]
    Dev,
    Public,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct S3Config {
    pub bucket: String,
    pub region: String,
    pub endpoint: Option<String>,
    pub access_key_id: Option<String>,
    pub secret_access_key: Option<String>,
    pub root: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GcsConfig {
    pub bucket: String,
    pub endpoint: Option<String>,
    pub credential_path: Option<String>,
    pub root: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AzblobConfig {
    pub container: String,
    pub endpoint: Option<String>,
    pub account_name: Option<String>,
    pub account_key: Option<String>,
    pub sas_token: Option<String>,
    pub root: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct L2CacheConfig {
    pub backend: L2Backend,
    pub ttl_secs: u64,
    pub disk_dir: PathBuf,
    pub redis_url: Option<String>,
    pub s3_prefix: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum L2Backend {
    None,
    Disk,
    Redis,
    S3,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WatermarkPreset {
    pub text: Option<String>,
    /// Local path or source URI (`fs:///...`, `s3://...`, `https://...`) for image overlays.
    pub image: Option<String>,
    pub opacity: f32,
    pub position: String,
    pub scale: f32,
    pub x_offset: i32,
    pub y_offset: i32,
    pub x_offset_pct: f32,
    pub y_offset_pct: f32,
}

impl Default for WatermarkPreset {
    fn default() -> Self {
        Self {
            text: None,
            image: None,
            opacity: 0.65,
            position: "southeast".to_string(),
            scale: 0.15,
            x_offset: 0,
            y_offset: 0,
            x_offset_pct: 0.0,
            y_offset_pct: 0.0,
        }
    }
}

impl Default for L2CacheConfig {
    fn default() -> Self {
        Self {
            backend: L2Backend::None,
            ttl_secs: 86_400,
            disk_dir: PathBuf::from("/tmp/vixel-cache"),
            redis_url: None,
            s3_prefix: "vixel-cache/".to_string(),
        }
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self::auto_tuned(&SystemResources::detect())
    }
}

impl AppConfig {
    pub fn auto_tuned(sys: &SystemResources) -> Self {
        // Container-aware memory sizing:
        // L1 Cache = 25% of effective RAM (clamped to 16 MiB ..= 1 GiB by default)
        // Pixel working budget = 50% of effective RAM (clamped to 32 MiB ..= 2 GiB by default)
        let quarter_ram = sys.effective_memory_bytes / 4;
        let half_ram = sys.effective_memory_bytes / 2;

        let l1_cache_bytes = if sys.in_container {
            quarter_ram.max(8 * 1024 * 1024)
        } else {
            quarter_ram.clamp(32 * 1024 * 1024, 512 * 1024 * 1024)
        };

        let pixel_budget_bytes = if sys.in_container {
            half_ram.max(32 * 1024 * 1024)
        } else {
            half_ram.clamp(64 * 1024 * 1024, 2 * 1024 * 1024 * 1024)
        };

        // Cap default worker concurrency inside tight-memory containers (~64 MiB per worker)
        // so e.g. a 128 MiB pod on a 32-core Kubernetes node spawns 2 workers instead of 32.
        let ram_worker_cap = (sys.effective_memory_bytes / (64 * 1024 * 1024)).max(1) as usize;
        let workers = if sys.in_container {
            sys.effective_cpus.min(ram_worker_cap).max(1)
        } else {
            sys.effective_cpus
        };

        Self {
            host: "0.0.0.0".to_string(),
            port: 8080,
            workers,
            log_format: LogFormat::Pretty,
            l1_cache_bytes,
            pixel_budget_bytes,
            max_src_bytes: 32 * 1024 * 1024, // 32 MiB
            max_src_dimension: 16_384,
            max_src_pixels: 100_000_000, // 100 MP
            max_animation_frames: 250,
            max_animation_pixels: 100_000_000, // 100 MP total across frames
            animation_timeout_ms: 30_000,
            queue_timeout_ms: 30_000,
            auto_webp: true,
            auto_avif: false,
            default_quality: 82,
            strip_metadata: true,
            cache_control: "public, max-age=31536000, immutable".to_string(),
            security_mode: SecurityMode::Dev,
            hmac_keys: Vec::new(),
            allow_unsigned: true,
            api_keys: Vec::new(),
            allowed_hosts: Vec::new(),
            allow_private_ips: false,
            rate_limit_rps: None,
            rate_limit_burst: 20,
            max_concurrent_per_client: None,
            trust_proxy_headers: false,
            http_timeout_secs: 15,
            http_user_agent: format!("vixel/{}", env!("CARGO_PKG_VERSION")),
            fs_root: None,
            svg_fonts_dir: None,
            s3: None,
            gcs: None,
            azblob: None,
            l2_cache: L2CacheConfig::default(),
            fallback_image: None,
            fallback_cache_ttl_secs: 60,
            presets: HashMap::new(),
            presets_only: false,
            watermarks: HashMap::new(),
            otlp_endpoint: None,
            otlp_service_name: "vixel".to_string(),
        }
    }

    pub fn load(config_path: Option<&Path>, sys: &SystemResources) -> anyhow::Result<Self> {
        let mut cfg = if let Some(path) = config_path {
            let content = fs::read_to_string(path)?;
            let raw: toml::Table = toml::from_str(&content)?;
            let mut parsed: AppConfig = toml::from_str(&content)?;
            let tuned = Self::auto_tuned(sys);
            if !raw.contains_key("l1_cache_bytes") {
                parsed.l1_cache_bytes = tuned.l1_cache_bytes;
            }
            if !raw.contains_key("pixel_budget_bytes") {
                parsed.pixel_budget_bytes = tuned.pixel_budget_bytes;
            }
            if parsed.workers == 0 || !raw.contains_key("workers") {
                parsed.workers = tuned.workers;
            }
            if parsed.security_mode == SecurityMode::Public && !raw.contains_key("allow_unsigned") {
                parsed.allow_unsigned = false;
            }
            parsed
        } else {
            Self::auto_tuned(sys)
        };

        cfg.apply_env_overrides();
        Ok(cfg)
    }

    pub fn apply_env_overrides(&mut self) {
        if let Ok(v) = std::env::var("VIXEL_HOST") {
            self.host = v;
        }
        if let Ok(v) = std::env::var("VIXEL_PORT").or_else(|_| std::env::var("PORT"))
            && let Ok(p) = v.parse()
        {
            self.port = p;
        }
        if let Ok(v) = std::env::var("VIXEL_WORKERS")
            && let Ok(w) = v.parse::<usize>()
            && w > 0
        {
            self.workers = w;
        }
        if let Ok(v) = std::env::var("VIXEL_LOG_FORMAT")
            && v.eq_ignore_ascii_case("json")
        {
            self.log_format = LogFormat::Json;
        }
        if let Ok(v) = std::env::var("VIXEL_CACHE_MEMORY_MB")
            && let Ok(mb) = v.parse::<u64>()
        {
            self.l1_cache_bytes = mb * 1024 * 1024;
        }
        if let Ok(v) = std::env::var("VIXEL_PIXEL_BUDGET_MB")
            && let Ok(mb) = v.parse::<u64>()
        {
            self.pixel_budget_bytes = mb * 1024 * 1024;
        }
        if let Ok(v) = std::env::var("VIXEL_MAX_SRC_MB")
            && let Ok(mb) = v.parse::<usize>()
        {
            self.max_src_bytes = mb * 1024 * 1024;
        }
        parse_env_u32("VIXEL_MAX_SRC_DIMENSION", &mut self.max_src_dimension);
        parse_env_u64("VIXEL_MAX_SRC_PIXELS", &mut self.max_src_pixels);
        parse_env_u32("VIXEL_MAX_ANIMATION_FRAMES", &mut self.max_animation_frames);
        parse_env_u64("VIXEL_MAX_ANIMATION_PIXELS", &mut self.max_animation_pixels);
        parse_env_u64("VIXEL_ANIMATION_TIMEOUT_MS", &mut self.animation_timeout_ms);
        parse_env_u64("VIXEL_QUEUE_TIMEOUT_MS", &mut self.queue_timeout_ms);
        if let Ok(v) = std::env::var("VIXEL_SECURITY_MODE") {
            if v.eq_ignore_ascii_case("public") {
                self.security_mode = SecurityMode::Public;
                if std::env::var("VIXEL_ALLOW_UNSIGNED").is_err() {
                    self.allow_unsigned = false;
                }
            } else if v.eq_ignore_ascii_case("dev") {
                self.security_mode = SecurityMode::Dev;
            }
        }
        if let Ok(v) = std::env::var("VIXEL_HMAC_KEYS") {
            self.hmac_keys = v
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if !self.hmac_keys.is_empty() && std::env::var("VIXEL_ALLOW_UNSIGNED").is_err() {
                self.allow_unsigned = false;
            }
        }
        if let Ok(v) = std::env::var("VIXEL_ALLOW_UNSIGNED") {
            self.allow_unsigned = matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes");
        }
        if let Ok(v) = std::env::var("VIXEL_API_KEYS") {
            self.api_keys = v
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
        if let Ok(v) = std::env::var("VIXEL_ALLOWED_HOSTS") {
            self.allowed_hosts = v
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
        if let Ok(v) = std::env::var("VIXEL_ALLOW_PRIVATE_IPS") {
            self.allow_private_ips =
                matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes");
        }
        if let Ok(v) = std::env::var("VIXEL_RATE_LIMIT_RPS")
            && let Ok(rps) = v.parse::<u32>()
        {
            self.rate_limit_rps = (rps > 0).then_some(rps);
        }
        parse_env_u32("VIXEL_RATE_LIMIT_BURST", &mut self.rate_limit_burst);
        if let Ok(v) = std::env::var("VIXEL_MAX_CONCURRENT_PER_CLIENT")
            && let Ok(max_c) = v.parse::<usize>()
        {
            self.max_concurrent_per_client = (max_c > 0).then_some(max_c);
        }
        if let Ok(v) = std::env::var("VIXEL_TRUST_PROXY_HEADERS") {
            self.trust_proxy_headers = parse_bool_flag(&v);
        }
        if let Ok(v) = std::env::var("VIXEL_AUTO_WEBP") {
            self.auto_webp = matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes");
        }
        if let Ok(v) = std::env::var("VIXEL_AUTO_AVIF") {
            self.auto_avif = parse_bool_flag(&v);
        }
        if let Ok(v) = std::env::var("VIXEL_DEFAULT_QUALITY")
            && let Ok(q) = v.parse::<u8>()
        {
            self.default_quality = q;
        }
        if let Ok(v) = std::env::var("VIXEL_STRIP_METADATA") {
            self.strip_metadata = parse_bool_flag(&v);
        }
        if let Ok(v) = std::env::var("VIXEL_CACHE_CONTROL")
            && !v.trim().is_empty()
        {
            self.cache_control = v;
        }
        parse_env_u64("VIXEL_HTTP_TIMEOUT_SECS", &mut self.http_timeout_secs);
        if let Ok(v) = std::env::var("VIXEL_HTTP_USER_AGENT")
            && !v.trim().is_empty()
        {
            self.http_user_agent = v;
        }
        if let Ok(v) = std::env::var("VIXEL_FS_ROOT")
            && !v.trim().is_empty()
        {
            self.fs_root = Some(PathBuf::from(v));
        }
        if let Ok(v) = std::env::var("VIXEL_SVG_FONTS_DIR")
            && !v.trim().is_empty()
        {
            self.svg_fonts_dir = Some(PathBuf::from(v));
        }
        if let Ok(v) = std::env::var("VIXEL_L2_BACKEND") {
            self.l2_cache.backend = match v.to_ascii_lowercase().as_str() {
                "disk" | "fs" => L2Backend::Disk,
                "redis" => L2Backend::Redis,
                "s3" => L2Backend::S3,
                _ => L2Backend::None,
            };
        }
        if let Ok(v) = std::env::var("VIXEL_L2_DISK_DIR") {
            self.l2_cache.disk_dir = PathBuf::from(v);
        }
        parse_env_u64("VIXEL_L2_TTL_SECS", &mut self.l2_cache.ttl_secs);
        if let Ok(v) = std::env::var("VIXEL_L2_S3_PREFIX")
            && !v.trim().is_empty()
        {
            self.l2_cache.s3_prefix = v;
        }
        if let Ok(v) = std::env::var("VIXEL_REDIS_URL") {
            self.l2_cache.redis_url = Some(v);
        }
        if let Ok(bucket) = std::env::var("VIXEL_S3_BUCKET")
            && !bucket.is_empty()
        {
            self.s3 = Some(S3Config {
                bucket,
                region: std::env::var("VIXEL_S3_REGION")
                    .unwrap_or_else(|_| "us-east-1".to_string()),
                endpoint: std::env::var("VIXEL_S3_ENDPOINT").ok(),
                access_key_id: std::env::var("VIXEL_S3_ACCESS_KEY").ok(),
                secret_access_key: std::env::var("VIXEL_S3_SECRET_KEY").ok(),
                root: std::env::var("VIXEL_S3_ROOT").ok(),
            });
        }
        if let Ok(v) = std::env::var("VIXEL_FALLBACK_IMAGE")
            && !v.trim().is_empty()
        {
            self.fallback_image = Some(v);
        }
        parse_env_u64(
            "VIXEL_FALLBACK_CACHE_TTL_SECS",
            &mut self.fallback_cache_ttl_secs,
        );
        if let Ok(v) = std::env::var("VIXEL_PRESETS")
            && !v.trim().is_empty()
        {
            self.presets.extend(parse_presets_env(&v));
        }
        if let Ok(v) = std::env::var("VIXEL_PRESETS_ONLY") {
            self.presets_only = parse_bool_flag(&v);
        }
        if let Ok(bucket) = std::env::var("VIXEL_GCS_BUCKET")
            && !bucket.is_empty()
        {
            self.gcs = Some(GcsConfig {
                bucket,
                endpoint: std::env::var("VIXEL_GCS_ENDPOINT").ok(),
                credential_path: std::env::var("VIXEL_GCS_CREDENTIAL_PATH").ok(),
                root: std::env::var("VIXEL_GCS_ROOT").ok(),
            });
        }
        if let Ok(container) = std::env::var("VIXEL_AZBLOB_CONTAINER")
            && !container.is_empty()
        {
            self.azblob = Some(AzblobConfig {
                container,
                endpoint: std::env::var("VIXEL_AZBLOB_ENDPOINT").ok(),
                account_name: std::env::var("VIXEL_AZBLOB_ACCOUNT_NAME").ok(),
                account_key: std::env::var("VIXEL_AZBLOB_ACCOUNT_KEY").ok(),
                sas_token: std::env::var("VIXEL_AZBLOB_SAS_TOKEN").ok(),
                root: std::env::var("VIXEL_AZBLOB_ROOT").ok(),
            });
        }
        if let Ok(endpoint) = std::env::var("VIXEL_OTLP_ENDPOINT")
            .or_else(|_| std::env::var("OTEL_EXPORTER_OTLP_TRACES_ENDPOINT"))
            .or_else(|_| std::env::var("OTEL_EXPORTER_OTLP_ENDPOINT"))
            && !endpoint.trim().is_empty()
        {
            self.otlp_endpoint = Some(endpoint);
        }
        if let Ok(service_name) =
            std::env::var("VIXEL_OTLP_SERVICE_NAME").or_else(|_| std::env::var("OTEL_SERVICE_NAME"))
            && !service_name.trim().is_empty()
        {
            self.otlp_service_name = service_name;
        }
    }

    /// Validates configuration invariants for `vixel-server config validate` and startup checks.
    pub fn validate(&self) -> anyhow::Result<()> {
        if self.workers == 0 {
            anyhow::bail!("workers must be >= 1");
        }
        if !(1..=100).contains(&self.default_quality) {
            anyhow::bail!(
                "default_quality {} must be between 1 and 100",
                self.default_quality
            );
        }
        if self.security_mode == SecurityMode::Public {
            if self.allow_unsigned {
                anyhow::bail!("security_mode = 'public' requires allow_unsigned = false");
            }
            if self.hmac_keys.is_empty() {
                anyhow::bail!("security_mode = 'public' requires at least one hmac_keys entry");
            }
            if self.api_keys.is_empty() {
                anyhow::bail!("security_mode = 'public' requires at least one api_keys entry");
            }
        }
        if !self.allow_unsigned && self.hmac_keys.is_empty() {
            anyhow::bail!("allow_unsigned = false requires at least one hmac_keys entry");
        }
        if self.l2_cache.backend == L2Backend::S3 && self.s3.is_none() {
            anyhow::bail!("l2_cache.backend = 's3' requires [s3] configuration");
        }
        if self.l2_cache.backend == L2Backend::Redis && self.l2_cache.redis_url.is_none() {
            anyhow::bail!("l2_cache.backend = 'redis' requires l2_cache.redis_url");
        }
        if self.rate_limit_rps.is_some_and(|r| r > 0) && self.rate_limit_burst == 0 {
            anyhow::bail!("rate_limit_burst must be >= 1 when rate_limit_rps is enabled");
        }
        if self.presets_only && self.presets.is_empty() {
            anyhow::bail!("presets_only = true requires at least one [presets] entry");
        }
        for (name, spec) in &self.presets {
            if name.trim().is_empty() || spec.trim().is_empty() {
                anyhow::bail!("preset '{name}' must have a non-empty name and option string");
            }
        }
        Ok(())
    }
}

fn parse_bool_flag(v: &str) -> bool {
    matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes")
}

fn parse_env_u32(name: &str, target: &mut u32) {
    if let Ok(v) = std::env::var(name)
        && let Ok(parsed) = v.parse::<u32>()
    {
        *target = parsed;
    }
}

fn parse_env_u64(name: &str, target: &mut u64) {
    if let Ok(v) = std::env::var(name)
        && let Ok(parsed) = v.parse::<u64>()
    {
        *target = parsed;
    }
}

fn parse_presets_env(raw: &str) -> HashMap<String, String> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{')
        && let Ok(map) = serde_json::from_str::<HashMap<String, String>>(trimmed)
    {
        return map;
    }
    trimmed
        .split(';')
        .filter_map(|entry| {
            let (name, spec) = entry.split_once('=')?;
            let name = name.trim();
            let spec = spec.trim();
            (!name.is_empty() && !spec.is_empty()).then(|| (name.to_string(), spec.to_string()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_auto_tuned_container_vs_host_budgets() {
        let container_sys = SystemResources {
            host_cpus: 16,
            cgroup_cpus: Some(2.0),
            effective_cpus: 2,
            host_memory_bytes: 32 * 1024 * 1024 * 1024,
            cgroup_memory_bytes: Some(256 * 1024 * 1024),
            effective_memory_bytes: 256 * 1024 * 1024,
            in_container: true,
            simd_features: vec!["AVX2"],
        };
        let cfg = AppConfig::auto_tuned(&container_sys);
        assert_eq!(cfg.workers, 2);
        assert_eq!(cfg.l1_cache_bytes, 64 * 1024 * 1024);
        assert_eq!(cfg.pixel_budget_bytes, 128 * 1024 * 1024);

        let bare_sys = SystemResources {
            host_cpus: 8,
            cgroup_cpus: None,
            effective_cpus: 8,
            host_memory_bytes: 64 * 1024 * 1024 * 1024,
            cgroup_memory_bytes: None,
            effective_memory_bytes: 64 * 1024 * 1024 * 1024,
            in_container: false,
            simd_features: vec!["NEON"],
        };
        let bare_cfg = AppConfig::auto_tuned(&bare_sys);
        assert_eq!(bare_cfg.workers, 8);
        assert_eq!(bare_cfg.l1_cache_bytes, 512 * 1024 * 1024);
        assert_eq!(bare_cfg.pixel_budget_bytes, 2 * 1024 * 1024 * 1024);
    }

    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    const APP_CONFIG_ENV_KEYS: &[&str] = &[
        "VIXEL_HOST",
        "VIXEL_PORT",
        "PORT",
        "VIXEL_WORKERS",
        "VIXEL_LOG_FORMAT",
        "VIXEL_CACHE_MEMORY_MB",
        "VIXEL_PIXEL_BUDGET_MB",
        "VIXEL_MAX_SRC_MB",
        "VIXEL_SECURITY_MODE",
        "VIXEL_HMAC_KEYS",
        "VIXEL_ALLOW_UNSIGNED",
        "VIXEL_API_KEYS",
        "VIXEL_ALLOWED_HOSTS",
        "VIXEL_ALLOW_PRIVATE_IPS",
        "VIXEL_RATE_LIMIT_RPS",
        "VIXEL_RATE_LIMIT_BURST",
        "VIXEL_MAX_CONCURRENT_PER_CLIENT",
        "VIXEL_TRUST_PROXY_HEADERS",
        "VIXEL_AUTO_WEBP",
        "VIXEL_AUTO_AVIF",
        "VIXEL_FS_ROOT",
        "VIXEL_SVG_FONTS_DIR",
        "VIXEL_L2_BACKEND",
        "VIXEL_L2_DISK_DIR",
        "VIXEL_REDIS_URL",
        "VIXEL_S3_BUCKET",
        "VIXEL_S3_REGION",
        "VIXEL_S3_ENDPOINT",
        "VIXEL_S3_ACCESS_KEY",
        "VIXEL_S3_SECRET_KEY",
        "VIXEL_S3_ROOT",
        "VIXEL_GCS_BUCKET",
        "VIXEL_GCS_ENDPOINT",
        "VIXEL_GCS_CREDENTIAL_PATH",
        "VIXEL_GCS_ROOT",
        "VIXEL_AZBLOB_CONTAINER",
        "VIXEL_AZBLOB_ENDPOINT",
        "VIXEL_AZBLOB_ACCOUNT_NAME",
        "VIXEL_AZBLOB_ACCOUNT_KEY",
        "VIXEL_AZBLOB_SAS_TOKEN",
        "VIXEL_AZBLOB_ROOT",
        "VIXEL_OTLP_ENDPOINT",
        "OTEL_EXPORTER_OTLP_TRACES_ENDPOINT",
        "OTEL_EXPORTER_OTLP_ENDPOINT",
        "VIXEL_OTLP_SERVICE_NAME",
        "OTEL_SERVICE_NAME",
        "VIXEL_MAX_SRC_DIMENSION",
        "VIXEL_MAX_SRC_PIXELS",
        "VIXEL_MAX_ANIMATION_FRAMES",
        "VIXEL_MAX_ANIMATION_PIXELS",
        "VIXEL_ANIMATION_TIMEOUT_MS",
        "VIXEL_QUEUE_TIMEOUT_MS",
        "VIXEL_DEFAULT_QUALITY",
        "VIXEL_STRIP_METADATA",
        "VIXEL_CACHE_CONTROL",
        "VIXEL_HTTP_TIMEOUT_SECS",
        "VIXEL_HTTP_USER_AGENT",
        "VIXEL_L2_TTL_SECS",
        "VIXEL_L2_S3_PREFIX",
        "VIXEL_FALLBACK_IMAGE",
        "VIXEL_FALLBACK_CACHE_TTL_SECS",
        "VIXEL_PRESETS",
        "VIXEL_PRESETS_ONLY",
    ];

    /// Snapshots and clears a set of environment variables, restoring their prior
    /// values on drop. Callers must hold `ENV_LOCK`.
    struct EnvRestore {
        saved: Vec<(&'static str, Option<std::ffi::OsString>)>,
    }

    impl EnvRestore {
        fn clear(keys: &[&'static str]) -> Self {
            let saved = keys
                .iter()
                .map(|&k| {
                    let prev = std::env::var_os(k);
                    unsafe {
                        std::env::remove_var(k);
                    }
                    (k, prev)
                })
                .collect();
            Self { saved }
        }
    }

    impl Drop for EnvRestore {
        fn drop(&mut self) {
            unsafe {
                for (k, prev) in self.saved.drain(..) {
                    match prev {
                        Some(v) => std::env::set_var(k, v),
                        None => std::env::remove_var(k),
                    }
                }
            }
        }
    }

    /// Acquires `ENV_LOCK`, snapshots and clears `APP_CONFIG_ENV_KEYS` (or a
    /// custom key slice), and restores prior values before releasing the lock.
    struct EnvGuard {
        _restore: EnvRestore,
        _lock: std::sync::MutexGuard<'static, ()>,
    }

    impl EnvGuard {
        fn clear(keys: &[&'static str]) -> Self {
            let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let _restore = EnvRestore::clear(keys);
            Self { _restore, _lock }
        }
    }

    #[test]
    fn test_toml_file_load_and_example_config() {
        let _env_guard = EnvGuard::clear(APP_CONFIG_ENV_KEYS);
        let sys = SystemResources::detect();
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("config.example.toml");
        let cfg = AppConfig::load(Some(&example), &sys).expect("parse config.example.toml");
        assert!(cfg.port > 0);

        let dir = tempfile::tempdir().unwrap();
        let custom = dir.path().join("custom.toml");
        std::fs::write(
            &custom,
            r#"
host = "127.0.0.1"
port = 9123
workers = 3
allow_unsigned = false
auto_webp = true
auto_avif = false
allowed_hosts = ["cdn.example.com"]
api_keys = ["k1"]
hmac_keys = ["h1"]
"#,
        )
        .unwrap();
        let loaded = AppConfig::load(Some(&custom), &sys).unwrap();
        assert_eq!(loaded.host, "127.0.0.1");
        assert_eq!(loaded.port, 9123);
        assert_eq!(loaded.workers, 3);
        assert!(!loaded.allow_unsigned);
        assert_eq!(loaded.allowed_hosts, vec!["cdn.example.com"]);

        // Test apply_env_overrides directly via temp env vars
        unsafe {
            std::env::set_var("VIXEL_WORKERS", "5");
            std::env::set_var("VIXEL_LOG_FORMAT", "json");
            std::env::set_var("VIXEL_CACHE_MEMORY_MB", "32");
            std::env::set_var("VIXEL_PIXEL_BUDGET_MB", "64");
            std::env::set_var("VIXEL_MAX_SRC_MB", "10");
            std::env::set_var("VIXEL_HMAC_KEYS", "k1, k2");
            std::env::set_var("VIXEL_ALLOW_UNSIGNED", "true");
            std::env::set_var("VIXEL_API_KEYS", "api1");
            std::env::set_var("VIXEL_ALLOWED_HOSTS", "a.com, b.com");
            std::env::set_var("VIXEL_ALLOW_PRIVATE_IPS", "true");
            std::env::set_var("VIXEL_AUTO_WEBP", "false");
            std::env::set_var("VIXEL_AUTO_AVIF", "true");
            std::env::set_var("VIXEL_FS_ROOT", "/tmp");
            std::env::set_var("VIXEL_SVG_FONTS_DIR", "/tmp");
            std::env::set_var("VIXEL_L2_BACKEND", "disk");
            std::env::set_var("VIXEL_L2_DISK_DIR", "/tmp/vixel-l2");
            std::env::set_var("VIXEL_REDIS_URL", "redis://127.0.0.1:6379");
            std::env::set_var("VIXEL_S3_BUCKET", "my-bucket");
            std::env::set_var("VIXEL_OTLP_ENDPOINT", "http://127.0.0.1:4318/v1/traces");
            std::env::set_var("VIXEL_OTLP_SERVICE_NAME", "vixel-edge");
            std::env::set_var("VIXEL_MAX_SRC_DIMENSION", "4096");
            std::env::set_var("VIXEL_MAX_SRC_PIXELS", "25000000");
            std::env::set_var("VIXEL_MAX_ANIMATION_FRAMES", "120");
            std::env::set_var("VIXEL_MAX_ANIMATION_PIXELS", "50000000");
            std::env::set_var("VIXEL_ANIMATION_TIMEOUT_MS", "15000");
            std::env::set_var("VIXEL_QUEUE_TIMEOUT_MS", "2500");
            std::env::set_var("VIXEL_DEFAULT_QUALITY", "75");
            std::env::set_var("VIXEL_STRIP_METADATA", "false");
            std::env::set_var("VIXEL_CACHE_CONTROL", "public, max-age=3600");
            std::env::set_var("VIXEL_HTTP_TIMEOUT_SECS", "20");
            std::env::set_var("VIXEL_HTTP_USER_AGENT", "vixel-custom/1.0");
            std::env::set_var("VIXEL_L2_TTL_SECS", "43200");
            std::env::set_var("VIXEL_L2_S3_PREFIX", "custom-prefix/");
            std::env::set_var("VIXEL_FALLBACK_CACHE_TTL_SECS", "30");
            std::env::set_var("VIXEL_PRESETS", "thumb=150x150,webp;card=400x300,cover");
        }
        let env_cfg = AppConfig::load(None, &sys).unwrap();
        assert_eq!(env_cfg.max_src_dimension, 4096);
        assert_eq!(env_cfg.max_src_pixels, 25_000_000);
        assert_eq!(env_cfg.max_animation_frames, 120);
        assert_eq!(env_cfg.max_animation_pixels, 50_000_000);
        assert_eq!(env_cfg.animation_timeout_ms, 15_000);
        assert_eq!(env_cfg.queue_timeout_ms, 2_500);
        assert_eq!(env_cfg.default_quality, 75);
        assert!(!env_cfg.strip_metadata);
        assert_eq!(env_cfg.cache_control, "public, max-age=3600");
        assert_eq!(env_cfg.http_timeout_secs, 20);
        assert_eq!(env_cfg.http_user_agent, "vixel-custom/1.0");
        assert_eq!(env_cfg.l2_cache.ttl_secs, 43_200);
        assert_eq!(env_cfg.l2_cache.s3_prefix, "custom-prefix/");
        assert_eq!(env_cfg.fallback_cache_ttl_secs, 30);
        assert_eq!(
            env_cfg.presets.get("thumb").map(String::as_str),
            Some("150x150,webp")
        );
        assert_eq!(
            env_cfg.presets.get("card").map(String::as_str),
            Some("400x300,cover")
        );
        assert_eq!(
            env_cfg.otlp_endpoint.as_deref(),
            Some("http://127.0.0.1:4318/v1/traces")
        );
        assert_eq!(env_cfg.otlp_service_name, "vixel-edge");
        assert_eq!(env_cfg.workers, 5);
        assert_eq!(env_cfg.log_format, LogFormat::Json);
        assert_eq!(env_cfg.l1_cache_bytes, 32 * 1024 * 1024);
        assert_eq!(env_cfg.pixel_budget_bytes, 64 * 1024 * 1024);
        assert_eq!(env_cfg.max_src_bytes, 10 * 1024 * 1024);
        assert_eq!(env_cfg.hmac_keys, vec!["k1", "k2"]);
        assert!(env_cfg.allow_unsigned);
        assert_eq!(env_cfg.api_keys, vec!["api1"]);
        assert_eq!(env_cfg.allowed_hosts, vec!["a.com", "b.com"]);
        assert!(env_cfg.allow_private_ips);
        assert!(!env_cfg.auto_webp);
        assert!(env_cfg.auto_avif);
        assert_eq!(env_cfg.l2_cache.backend, L2Backend::Disk);
        assert!(env_cfg.s3.is_some());
        assert!(env_cfg.validate().is_ok());

        let mut bad_cfg = env_cfg.clone();
        bad_cfg.workers = 0;
        assert!(bad_cfg.validate().is_err());
        bad_cfg.workers = 2;
        bad_cfg.default_quality = 0;
        assert!(bad_cfg.validate().is_err());
        bad_cfg.default_quality = 80;
        bad_cfg.presets.clear();
        bad_cfg.presets_only = true;
        assert!(bad_cfg.validate().is_err());
        bad_cfg
            .presets
            .insert("avatar".into(), "256x256,webp".into());
        assert!(bad_cfg.validate().is_ok());
        bad_cfg.allow_unsigned = false;
        bad_cfg.hmac_keys.clear();
        assert!(bad_cfg.validate().is_err());
        assert!(AppConfig::load(Some(&dir.path().join("missing.toml")), &sys).is_err());
        let bad_toml = dir.path().join("bad.toml");
        std::fs::write(&bad_toml, "not = [valid").unwrap();
        assert!(AppConfig::load(Some(&bad_toml), &sys).is_err());
    }

    fn parse_k8s_memory_bytes(s: &str) -> u64 {
        let s = s.trim().trim_matches('"').trim_matches('\'');
        if let Some(mib) = s.strip_suffix("Mi") {
            mib.parse::<u64>().expect("valid Mi value") * 1024 * 1024
        } else if let Some(gib) = s.strip_suffix("Gi") {
            gib.parse::<u64>().expect("valid Gi value") * 1024 * 1024 * 1024
        } else {
            panic!("unsupported Kubernetes memory unit in values.yaml: {s}");
        }
    }

    fn helm_default_memory_limit_bytes() -> u64 {
        let values_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("charts/vixel/values.yaml");
        let content = fs::read_to_string(&values_path).expect("read charts/vixel/values.yaml");
        let mut in_resources = false;
        let mut in_limits = false;
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if !line.starts_with(' ') {
                in_resources = trimmed.starts_with("resources:");
                in_limits = false;
                continue;
            }
            if in_resources && trimmed.starts_with("limits:") {
                in_limits = true;
                continue;
            }
            if in_limits && let Some(val) = trimmed.strip_prefix("memory:") {
                return parse_k8s_memory_bytes(val);
            }
        }
        panic!("resources.limits.memory not found in charts/vixel/values.yaml");
    }

    fn assert_example_config_fits_helm_default_memory_limit() {
        let _env_restore = EnvRestore::clear(APP_CONFIG_ENV_KEYS);
        let helm_limit_bytes = helm_default_memory_limit_bytes();
        let example_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("config.example.toml");
        let example_content = fs::read_to_string(&example_path).expect("read config.example.toml");
        let raw: toml::Table = toml::from_str(&example_content).expect("parse example TOML");

        // Prefer leaving memory budgets unset in config.example.toml so cgroup auto-tuning applies.
        assert!(
            !raw.contains_key("l1_cache_bytes"),
            "config.example.toml should omit l1_cache_bytes so cgroup auto-tuning applies"
        );
        assert!(
            !raw.contains_key("pixel_budget_bytes"),
            "config.example.toml should omit pixel_budget_bytes so cgroup auto-tuning applies"
        );

        let helm_sys = SystemResources {
            host_cpus: 16,
            cgroup_cpus: Some(2.0),
            effective_cpus: 2,
            host_memory_bytes: 32 * 1024 * 1024 * 1024,
            cgroup_memory_bytes: Some(helm_limit_bytes),
            effective_memory_bytes: helm_limit_bytes,
            in_container: true,
            simd_features: vec![],
        };
        let cfg = AppConfig::load(Some(&example_path), &helm_sys)
            .expect("load config.example.toml with Helm 512Mi cgroup");
        cfg.validate().expect("example config should be valid");

        let combined_budget = cfg.l1_cache_bytes + cfg.pixel_budget_bytes;
        let max_safe_budget = (helm_limit_bytes * 3) / 4;
        assert!(
            combined_budget <= max_safe_budget,
            "combined memory budget ({combined_budget} B) exceeds 75% of Helm limit ({helm_limit_bytes} B)"
        );
        assert_eq!(cfg.l1_cache_bytes, helm_limit_bytes / 4);
        assert_eq!(cfg.pixel_budget_bytes, helm_limit_bytes / 2);
    }

    #[test]
    fn test_example_config_fits_helm_default_memory_limit() {
        let _env_guard = EnvGuard::clear(APP_CONFIG_ENV_KEYS);
        assert_example_config_fits_helm_default_memory_limit();
    }

    #[test]
    fn test_example_config_fits_helm_default_memory_limit_ignores_inherited_env_overrides() {
        let _env_guard = EnvGuard::clear(APP_CONFIG_ENV_KEYS);
        unsafe {
            std::env::set_var("VIXEL_CACHE_MEMORY_MB", "4096");
            std::env::set_var("VIXEL_PIXEL_BUDGET_MB", "8192");
        }

        assert_example_config_fits_helm_default_memory_limit();

        assert_eq!(
            std::env::var("VIXEL_CACHE_MEMORY_MB").as_deref(),
            Ok("4096")
        );
        assert_eq!(
            std::env::var("VIXEL_PIXEL_BUDGET_MB").as_deref(),
            Ok("8192")
        );
    }

    #[test]
    fn test_security_mode_public_validation_and_helm_defaults() {
        let _env_guard = EnvGuard::clear(APP_CONFIG_ENV_KEYS);
        let sys = SystemResources::detect();

        // Public mode without keys fails validation.
        let mut cfg = AppConfig::auto_tuned(&sys);
        cfg.security_mode = SecurityMode::Public;
        cfg.allow_unsigned = false;
        assert!(cfg.validate().is_err());

        // Public mode with hmac_keys but no api_keys fails validation.
        cfg.hmac_keys = vec!["hmac-secret".into()];
        assert!(cfg.validate().is_err());

        // Public mode with allow_unsigned = true fails validation even with keys.
        cfg.api_keys = vec!["api-secret".into()];
        cfg.allow_unsigned = true;
        assert!(cfg.validate().is_err());

        // Public mode with allow_unsigned = false, hmac_keys, and api_keys passes.
        cfg.allow_unsigned = false;
        assert!(cfg.validate().is_ok());

        // TOML with security_mode = "public" defaults allow_unsigned = false.
        let mut file = tempfile::NamedTempFile::new().unwrap();
        std::io::Write::write_all(
            &mut file,
            br#"
security_mode = "public"
hmac_keys = ["h1"]
api_keys = ["a1"]
"#,
        )
        .unwrap();
        let loaded = AppConfig::load(Some(file.path()), &sys).unwrap();
        assert_eq!(loaded.security_mode, SecurityMode::Public);
        assert!(!loaded.allow_unsigned);
        assert!(loaded.validate().is_ok());

        // Env VIXEL_SECURITY_MODE=public sets SecurityMode::Public and allow_unsigned = false.
        unsafe {
            std::env::set_var("VIXEL_SECURITY_MODE", "public");
        }
        let env_only = AppConfig::load(None, &sys).unwrap();
        assert_eq!(env_only.security_mode, SecurityMode::Public);
        assert!(!env_only.allow_unsigned);
        assert!(env_only.validate().is_err());

        // Helm values.yaml must default to VIXEL_SECURITY_MODE: "public" so it cannot
        // silently run as an unauthenticated open proxy.
        let values_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("charts/vixel/values.yaml");
        let values = fs::read_to_string(&values_path).expect("read charts/vixel/values.yaml");
        assert!(
            values.contains("VIXEL_SECURITY_MODE: \"public\""),
            "charts/vixel/values.yaml must set VIXEL_SECURITY_MODE: \"public\""
        );

        let prod_values_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("charts/vixel/values-production.example.yaml");
        let prod_values = fs::read_to_string(&prod_values_path)
            .expect("read charts/vixel/values-production.example.yaml");
        assert!(
            prod_values.contains("VIXEL_SECURITY_MODE: \"public\""),
            "charts/vixel/values-production.example.yaml must set VIXEL_SECURITY_MODE: \"public\""
        );
    }
}
