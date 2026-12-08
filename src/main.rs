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
    Process(Box<ProcessArgs>),
}

#[derive(Subcommand, Debug)]
enum ImageCommand {
    /// Transform a local image file
    Process(Box<ProcessArgs>),
    /// Print source image metadata as JSON
    Info {
        /// Input image file path
        input: PathBuf,
        /// Also compute and include a BlurHash placeholder string
        #[arg(long)]
        blurhash: bool,
        /// Also compute and include a base64 ThumbHash placeholder string
        #[arg(long)]
        thumbhash: bool,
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
    /// Fit mode: cover, contain, pad, smart, exact
    #[arg(long, default_value = "cover")]
    fit: String,
    /// Strip uniform border rows/columns within threshold (0..=255) before resizing
    #[arg(long)]
    trim: Option<u8>,
    /// Solid background hex color (`RRGGBB` or `RRGGBBAA`) for padding and alpha flattening
    #[arg(long)]
    bg: Option<String>,
    /// Crop/anchor gravity: center, north, south, east, west, northeast, northwest, southeast, southwest, or fp:<0..1>:<0..1>
    #[arg(long, default_value = "center")]
    gravity: String,
    /// Allow upscaling smaller images to requested width/height
    #[arg(long)]
    enlarge: bool,
    #[arg(short, long)]
    quality: Option<u8>,
    /// Strict maximum output payload size in bytes (bounded quality binary search)
    #[arg(long)]
    max_bytes: Option<usize>,
    /// Perceptual SSIM auto-quality target (0.75..=0.99)
    #[arg(long)]
    auto_quality: Option<f32>,
    /// Use lossless compression when supported by the target format (e.g. WebP VP8L)
    #[arg(long)]
    lossless: bool,
    /// Quantize PNG output to 8-bit indexed palette (PLTE + tRNS)
    #[arg(long)]
    png_quantize: bool,
    /// Preserve embedded EXIF and ICC profile metadata in output
    #[arg(long)]
    keep_metadata: bool,
    /// Explicit format override: jpeg, png, webp, avif, gif, tiff, blurhash, thumbhash
    #[arg(short, long)]
    format: Option<String>,
    /// BlurHash component grid (<X>x<Y>, 1..=9, default 4x3) when --format blurhash is used
    #[arg(long)]
    blurhash_components: Option<String>,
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
    /// Overlay watermark image file path
    #[arg(long)]
    watermark_image: Option<PathBuf>,
    /// Overlay watermark scale relative to canvas width (0.01..=1.0)
    #[arg(long, default_value_t = 0.2)]
    watermark_scale: f32,
    /// Overlay watermark X offset in pixels
    #[arg(long, default_value_t = 0)]
    watermark_x: i32,
    /// Overlay watermark Y offset in pixels
    #[arg(long, default_value_t = 0)]
    watermark_y: i32,
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let sys = SystemResources::detect();
    let cfg = AppConfig::load(cli.config.as_deref(), &sys)?;
    match cli.command {
        Commands::Img {
            command: ImageCommand::Process(args),
        }
        | Commands::Process(args) => process(*args, &cfg),
        Commands::Img {
            command:
                ImageCommand::Info {
                    input,
                    blurhash,
                    thumbhash,
                },
        } => {
            let bytes = std::fs::read(input)?;
            let engine = ImageEngine::new(&cfg);
            let mut info = ImageInfo::from(engine.inspect(&bytes)?);
            if blurhash {
                let req = TransformRequest {
                    output_format: OutputFormat::Blurhash,
                    ..Default::default()
                };
                let out = engine.execute_sync(&bytes, &req, None)?;
                info.blurhash = Some(String::from_utf8(out.bytes.to_vec())?);
            }
            if thumbhash {
                let req = TransformRequest {
                    output_format: OutputFormat::Thumbhash,
                    ..Default::default()
                };
                let out = engine.execute_sync(&bytes, &req, None)?;
                info.thumbhash = Some(String::from_utf8(out.bytes.to_vec())?);
            }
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
        trim,
        bg,
        gravity,
        enlarge,
        quality,
        max_bytes,
        auto_quality,
        lossless,
        png_quantize,
        keep_metadata,
        format,
        blurhash_components,
        rotate,
        blur,
        sharpen,
        grayscale,
        watermark,
        watermark_image,
        watermark_scale,
        watermark_x,
        watermark_y,
    } = args;
    let src_bytes = std::fs::read(&input)?;
    let engine = ImageEngine::new(cfg);

    let fit_mode = match fit.to_ascii_lowercase().as_str() {
        "contain" | "fit" => FitMode::Contain,
        "pad" | "letterbox" => FitMode::Pad,
        "smart" | "smartcrop" => FitMode::Smart,
        "exact" | "stretch" => FitMode::Exact,
        _ => FitMode::Cover,
    };

    let background = match bg.as_deref() {
        Some(hex) => Some(vixel::engine::ops::parse_hex_rgba(hex).ok_or_else(|| {
            anyhow::anyhow!("invalid --bg hex color '{hex}' (expected RRGGBB or RRGGBBAA)")
        })?),
        None => None,
    };

    let crop_gravity = Gravity::parse_strict(&gravity).map_err(|e| anyhow::anyhow!("{e}"))?;

    let mut ops = Vec::new();
    if let Some(threshold) = trim {
        ops.push(Operation::Trim {
            threshold,
            color: None,
        });
    }
    if width.is_some() || height.is_some() {
        ops.push(Operation::Resize {
            width,
            height,
            scale: None,
            fit: fit_mode,
            gravity: crop_gravity,
            enlarge,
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
    if let Some(img_path) = watermark_image {
        ops.push(Operation::WatermarkImage {
            source: img_path.to_string_lossy().into_owned(),
            opacity: 0.8,
            gravity: Gravity::SouthEast,
            scale: watermark_scale,
            x_offset: watermark_x,
            y_offset: watermark_y,
            x_offset_pct: 0.0,
            y_offset_pct: 0.0,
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

    let parsed_bh_components = if let Some(ref spec) = blurhash_components {
        let lower = spec.to_ascii_lowercase();
        let Some((xs, ys)) = lower.split_once('x') else {
            anyhow::bail!("invalid --blurhash-components '{spec}' (expected <1..9>x<1..9>)");
        };
        let cx: u8 = xs.parse()?;
        let cy: u8 = ys.parse()?;
        anyhow::ensure!(
            (1..=9).contains(&cx) && (1..=9).contains(&cy),
            "--blurhash-components values must be between 1 and 9"
        );
        Some((cx, cy))
    } else {
        None
    };

    let req = TransformRequest {
        ops,
        output_format: out_fmt,
        quality,
        max_bytes,
        auto_quality,
        lossless,
        png_quantize,
        blurhash_components: parsed_bh_components,
        background,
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
