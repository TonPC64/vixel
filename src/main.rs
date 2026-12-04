#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;
use vixel::cgroup::SystemResources;
use vixel::config::AppConfig;
use vixel::engine::ImageEngine;
use vixel::engine::decode::ImageInfo;
use vixel::engine::ops::{
    FitMode, Gravity, Operation, OutputFormat, ResolvedFormat, Rotation, TransformRequest,
};

#[derive(Parser, Debug)]
#[command(name = "vixel", version, about = "Process local images with Vixel")]
struct Cli {
    /// Optional path to TOML configuration file
    #[arg(short, long, global = true, env = "VIXEL_CONFIG")]
    config: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Image processing commands
    Img {
        #[command(subcommand)]
        command: ImageCommand,
    },
    #[command(hide = true)]
    Process(ProcessArgs),
}

#[derive(Subcommand, Debug)]
enum ImageCommand {
    /// Transform a local image file
    Process(ProcessArgs),
    /// Print source image metadata as JSON
    Info {
        /// Input image file path
        input: PathBuf,
    },
}

#[derive(Args, Debug)]
struct ProcessArgs {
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
    /// Use lossless compression when supported by the target format (e.g. WebP VP8L)
    #[arg(long)]
    lossless: bool,
    /// Preserve embedded EXIF and ICC profile metadata in output
    #[arg(long)]
    keep_metadata: bool,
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
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let sys = SystemResources::detect();
    let cfg = AppConfig::load(cli.config.as_deref(), &sys)?;
    match cli.command {
        Commands::Img {
            command: ImageCommand::Process(args),
        }
        | Commands::Process(args) => process(args, &cfg),
        Commands::Img {
            command: ImageCommand::Info { input },
        } => {
            let bytes = std::fs::read(input)?;
            let info = ImageInfo::from(ImageEngine::new(&cfg).inspect(&bytes)?);
            println!("{}", serde_json::to_string(&info)?);
            Ok(())
        }
    }
}

fn process(args: ProcessArgs, cfg: &AppConfig) -> anyhow::Result<()> {
    let ProcessArgs {
        input,
        output,
        width,
        height,
        fit,
        quality,
        lossless,
        keep_metadata,
        format,
        rotate,
        blur,
        sharpen,
        grayscale,
        watermark,
    } = args;
    let src_bytes = std::fs::read(&input)?;
    let engine = ImageEngine::new(cfg);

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
        anyhow::ensure!(
            !ext.eq_ignore_ascii_case("heic") && !ext.eq_ignore_ascii_case("heif"),
            "HEIC and HEIF are input-only formats; choose a different output extension"
        );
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
        lossless,
        strip_metadata: !keep_metadata,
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
