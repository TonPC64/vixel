#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

use clap::{Parser, Subcommand};
use std::path::PathBuf;
use vixel::cgroup::SystemResources;
use vixel::config::AppConfig;
use vixel::engine::ImageEngine;
use vixel::engine::ops::{
    FitMode, Gravity, Operation, OutputFormat, ResolvedFormat, Rotation, TransformRequest,
};
use vixel::server::auth::SecurityGuard;

#[derive(Parser, Debug)]
#[command(
    name = "vixel",
    version,
    about = "High-velocity, minimal-memory Pure-Rust HTTP image processor, signed proxy, and CLI"
)]
struct Cli {
    /// Optional path to TOML configuration file
    #[arg(short, long, global = true, env = "VIXEL_CONFIG")]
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
    /// Transform an image file directly from the command line using the SIMD engine
    Process {
        /// Input image file path
        input: PathBuf,
        /// Output image file path
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long)]
        width: Option<u32>,
        #[arg(long)]
        height: Option<u32>,
        /// Fit mode: cover, contain, smart, exact
        #[arg(long, default_value = "cover")]
        fit: String,
        #[arg(short, long)]
        quality: Option<u8>,
        /// Explicit format override: jpeg, png, webp, avif, gif, tiff
        #[arg(short, long)]
        format: Option<String>,
        #[arg(long)]
        rotate: Option<i32>,
        #[arg(long)]
        blur: Option<f32>,
        #[arg(long)]
        sharpen: Option<f32>,
        #[arg(long)]
        grayscale: bool,
        #[arg(long)]
        watermark: Option<String>,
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

            vixel::telemetry::init_tracing(cfg.log_format);
            let prom = vixel::telemetry::init_metrics();

            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(cfg.workers.max(2))
                .max_blocking_threads((cfg.workers * 2).max(4))
                .enable_all()
                .build()?;

            runtime.block_on(vixel::server::run_server(cfg, sys, prom))
        }
        Commands::Process {
            input,
            output,
            width,
            height,
            fit,
            quality,
            format,
            rotate,
            blur,
            sharpen,
            grayscale,
            watermark,
        } => {
            let src_bytes = std::fs::read(&input)?;
            let engine = ImageEngine::new(&cfg);

            let fit_mode = match fit.to_ascii_lowercase().as_str() {
                "contain" | "fit" => FitMode::Contain,
                "smart" | "smartcrop" => FitMode::Smart,
                "exact" | "stretch" => FitMode::Exact,
                _ => FitMode::Cover,
            };

            let mut ops = Vec::new();
            if width.is_some() || height.is_some() {
                ops.push(Operation::Resize {
                    width,
                    height,
                    scale: None,
                    fit: fit_mode,
                    gravity: Gravity::Center,
                    enlarge: false,
                });
            }
            if let Some(deg) = rotate {
                let angle = Rotation::from_degrees(deg)
                    .ok_or_else(|| anyhow::anyhow!("unsupported rotation {deg}"))?;
                ops.push(Operation::Rotate { angle });
            }
            if let Some(s) = blur {
                ops.push(Operation::Blur { sigma: s });
            }
            if let Some(s) = sharpen {
                ops.push(Operation::Sharpen { sigma: s });
            }
            if grayscale {
                ops.push(Operation::Grayscale);
            }
            if let Some(text) = watermark {
                ops.push(Operation::WatermarkText {
                    text,
                    opacity: 0.65,
                    gravity: Gravity::SouthEast,
                    scale: 0.05,
                    color: [255, 255, 255],
                });
            }

            let out_fmt = if let Some(ref fmt_str) = format {
                OutputFormat::from_name(fmt_str)
                    .ok_or_else(|| anyhow::anyhow!("unknown format '{fmt_str}'"))?
            } else if let Some(ext) = output.extension().and_then(|e| e.to_str()) {
                ResolvedFormat::from_name(ext)
                    .map(OutputFormat::from)
                    .unwrap_or(OutputFormat::Auto)
            } else {
                OutputFormat::Auto
            };

            let req = TransformRequest {
                ops,
                output_format: out_fmt,
                quality,
                strip_metadata: true,
                auto_orient: true,
            };

            let t0 = std::time::Instant::now();
            let result = engine.execute_sync(&src_bytes, &req, None)?;
            std::fs::write(&output, &result.bytes)?;
            println!(
                "Processed {} -> {} ({}x{} {}, {} bytes) in {:.2}ms",
                input.display(),
                output.display(),
                result.width,
                result.height,
                result.format.as_str(),
                result.bytes.len(),
                t0.elapsed().as_secs_f64() * 1000.0
            );
            Ok(())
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
