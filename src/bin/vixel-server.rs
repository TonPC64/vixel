#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

use clap::{Parser, Subcommand};
use std::path::PathBuf;
use vixel::cgroup::SystemResources;
use vixel::config::AppConfig;
use vixel::server::auth::SecurityGuard;

#[derive(Parser, Debug)]
#[command(
    name = "vixel-server",
    version,
    about = "Pure-Rust HTTP image processor and signed proxy"
)]
struct Cli {
    /// Optional path to TOML configuration file
    #[arg(short = 'C', long, global = true, env = "VIXEL_CONFIG")]
    config: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Start the HTTP proxy and REST image server (default when invoked with no subcommand)
    Serve {
        #[arg(long)]
        host: Option<String>,
        #[arg(short, long)]
        port: Option<u16>,
        #[arg(short, long)]
        workers: Option<usize>,
    },
    /// Generate an HMAC-SHA256 signed /px/... proxy path
    Sign {
        /// Secret HMAC key
        #[arg(short, long, env = "VIXEL_SIGN_KEY")]
        key: String,
        /// Payload in the form "<options>/<source_url>", e.g. "300x200,smart/https://example.com/a.jpg"
        payload: String,
    },
    /// Inspect detected CPU SIMD instructions, cgroup v2 limits, and auto-tuned memory budgets
    Doctor,
    /// Configuration utilities
    Config {
        #[command(subcommand)]
        command: ConfigCommands,
    },
    /// Built-in async HTTP load & latency benchmark runner
    Bench {
        /// Target HTTP URL (supports `{seq}` placeholder for cold-cache testing)
        #[arg(short, long)]
        url: String,
        #[arg(short, long, default_value_t = 32)]
        concurrency: usize,
        #[arg(short, long, default_value_t = 5)]
        duration: u64,
        #[arg(long)]
        accept: Option<String>,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand, Debug)]
enum ConfigCommands {
    /// Validate configuration file and environment overrides
    Validate,
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let sys = SystemResources::detect();
    let mut cfg = AppConfig::load(cli.config.as_deref(), &sys)?;

    match cli.command.unwrap_or(Commands::Serve {
        host: None,
        port: None,
        workers: None,
    }) {
        Commands::Serve {
            host,
            port,
            workers,
        } => {
            if let Some(h) = host {
                cfg.host = h;
            }
            if let Some(p) = port {
                cfg.port = p;
            }
            if let Some(w) = workers.filter(|&w| w > 0) {
                cfg.workers = w;
            }
            cfg.validate()?;

            let prom = vixel::telemetry::init_metrics();

            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(cfg.workers.max(2))
                .max_blocking_threads(cfg.workers.max(2))
                .enable_all()
                .build()?;

            runtime.block_on(async move {
                let _tracing_guard = vixel::telemetry::init_tracing_with_otlp(
                    cfg.log_format,
                    cfg.otlp_endpoint.as_deref(),
                    &cfg.otlp_service_name,
                );
                vixel::server::run_server(cfg, sys, prom).await
            })
        }
        Commands::Sign { key, payload } => {
            let trimmed = payload.trim_start_matches('/');
            let sig = SecurityGuard::sign_path(&key, trimmed);
            println!("/px/{sig}/{trimmed}");
            Ok(())
        }
        Commands::Doctor => {
            let report = serde_json::json!({
                "version": env!("CARGO_PKG_VERSION"),
                "allocator": "mimalloc",
                "system": sys,
                "auto_tuned_budgets": {
                    "workers": cfg.workers,
                    "l1_cache_mb": cfg.l1_cache_bytes / (1024 * 1024),
                    "pixel_budget_mb": cfg.pixel_budget_bytes / (1024 * 1024),
                    "max_src_mb": cfg.max_src_bytes / (1024 * 1024),
                    "max_src_dimension": cfg.max_src_dimension,
                    "max_src_megapixels": cfg.max_src_pixels / 1_000_000,
                }
            });
            println!("{}", serde_json::to_string_pretty(&report)?);
            Ok(())
        }
        Commands::Config { command } => match command {
            ConfigCommands::Validate => {
                cfg.validate()?;
                println!("config ok");
                Ok(())
            }
        },
        Commands::Bench {
            url,
            concurrency,
            duration,
            accept,
            json,
        } => {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?;
            rt.block_on(vixel::bench_cli::run_http_bench(
                url,
                concurrency,
                duration,
                accept,
                json,
            ))?;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Cli;
    use clap::CommandFactory;

    #[test]
    fn server_commands_have_valid_arguments() {
        Cli::command().debug_assert();
    }
}
