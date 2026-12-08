#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

static PROFILER_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

use image::{ImageBuffer, Rgb};
use vixel::cgroup::SystemResources;
use vixel::config::AppConfig;
use vixel::engine::ImageEngine;
use vixel::engine::ops::{FitMode, Gravity, Operation, OutputFormat, TransformRequest};

/// Proves mathematically via `dhat` that downsizing a 12 MP (4000x3000) JPEG—which would occupy
/// 48.0 MiB as a naive `RGBA8` bitmap—uses **under 4.5 MiB peak live heap** in `vixel` thanks to
/// 1/8 IDCT shrink-on-decode + native 3-byte `Rgb8` channels!
#[test]
fn test_idct_shrink_on_decode_heap_ceiling() {
    // Setup outside profiler: generate a 4000x3000 (12 MP) JPEG in memory
    let width = 4000u32;
    let height = 3000u32;
    let img = ImageBuffer::from_fn(width, height, |x, y| {
        Rgb([(x % 251) as u8, (y % 251) as u8, ((x ^ y) % 251) as u8])
    });
    let mut jpeg_bytes = Vec::with_capacity(2 * 1024 * 1024);
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg_bytes, 85)
        .encode(&img, width, height, image::ExtendedColorType::Rgb8)
        .unwrap();
    drop(img);

    let sys = SystemResources::detect();
    let cfg = AppConfig::auto_tuned(&sys);
    let engine = ImageEngine::new(&cfg);

    let req = TransformRequest {
        ops: vec![Operation::Resize {
            width: Some(250),
            height: Some(180),
            scale: None,
            fit: FitMode::Cover,
            gravity: Gravity::Center,
            enlarge: false,
        }],
        output_format: OutputFormat::Jpeg,
        quality: Some(82),
        lossless: false,
        blurhash_components: None,
        strip_metadata: true,
        auto_orient: true,
        ..Default::default()
    };

    // Start live heap profiling strictly around the image processing pipeline!
    let _guard = PROFILER_LOCK.lock().unwrap();
    let _profiler = dhat::Profiler::builder().testing().build();

    let out = engine.execute_sync(&jpeg_bytes, &req, None).unwrap();
    assert_eq!((out.width, out.height), (250, 180));

    let stats = dhat::HeapStats::get();
    let naive_rgba_bytes = (width as usize) * (height as usize) * 4; // 48,000,000 bytes (~45.78 MiB)
    let ceiling_bytes = 4_500_000usize; // 4.5 MB strict ceiling (>10x lower than naive decode!)

    println!(
        "12MP -> 250x180 peak live heap: {} KiB (vs {} KiB naive RGBA8 = {:.1}x reduction)",
        stats.max_bytes / 1024,
        naive_rgba_bytes / 1024,
        naive_rgba_bytes as f64 / stats.max_bytes.max(1) as f64
    );

    assert!(
        stats.max_bytes < ceiling_bytes,
        "peak live heap {} bytes exceeded 4.5 MB ceiling (IDCT shrink-on-decode regression!)",
        stats.max_bytes
    );
}

/// Proves via `dhat` that downsizing a 6000x4000 (24 MP) non-interlaced RGBA PNG (~96 MB raw)
/// to 400x300 keeps peak working pixel heap under 4 MiB via row-by-row streaming decode + resize.
#[test]
fn test_streaming_png_decode_heap_ceiling() {
    let width = 6000u32;
    let height = 4000u32;
    let mut png_bytes = Vec::with_capacity(2 * 1024 * 1024);
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().unwrap();
        let row = vec![128u8; (width * 4) as usize];
        let mut stream = writer.stream_writer().unwrap();
        use std::io::Write;
        for _ in 0..height {
            stream.write_all(&row).unwrap();
        }
        stream.finish().unwrap();
    }

    let sys = SystemResources::detect();
    let cfg = AppConfig::auto_tuned(&sys);
    let engine = ImageEngine::new(&cfg);

    let req = TransformRequest {
        ops: vec![Operation::Resize {
            width: Some(400),
            height: Some(300),
            scale: None,
            fit: FitMode::Cover,
            gravity: Gravity::Center,
            enlarge: false,
        }],
        output_format: OutputFormat::Jpeg,
        quality: Some(82),
        lossless: false,
        blurhash_components: None,
        strip_metadata: true,
        auto_orient: true,
        ..Default::default()
    };

    let _guard = PROFILER_LOCK.lock().unwrap();
    let _profiler = dhat::Profiler::builder().testing().build();

    let out = engine.execute_sync(&png_bytes, &req, None).unwrap();
    assert_eq!((out.width, out.height), (400, 300));

    let stats = dhat::HeapStats::get();
    let ceiling_bytes = 4 * 1024 * 1024usize; // 4 MiB strict ceiling (vs ~96 MB naive RGBA8)
    println!(
        "6000x4000 RGBA PNG -> 400x300 peak live heap: {} KiB",
        stats.max_bytes / 1024,
    );
    assert!(
        stats.max_bytes < ceiling_bytes,
        "peak live heap {} bytes exceeded 4 MiB ceiling (streaming PNG regression!)",
        stats.max_bytes
    );
}

/// Proves via `dhat` that resizing a 100-frame 256x256 animated GIF to 128x128 keeps peak heap
/// at O(single frame) rather than O(100 frames) (~26 MiB).
#[test]
fn test_animated_gif_100_frames_heap_ceiling() {
    let width = 256u16;
    let height = 256u16;
    let frames = 100usize;
    let mut gif_bytes = Vec::with_capacity(512 * 1024);
    {
        let mut encoder = gif::Encoder::new(&mut gif_bytes, width, height, &[]).unwrap();
        encoder.set_repeat(gif::Repeat::Infinite).unwrap();
        let mut rgba = vec![0u8; width as usize * height as usize * 4];
        for i in 0..frames {
            for (j, px) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                px[0] = ((i + j) % 251) as u8;
                px[1] = 120;
                px[2] = 180;
                px[3] = 255;
            }
            let mut frame = gif::Frame::from_rgba_speed(width, height, &mut rgba, 10);
            frame.delay = 4;
            frame.dispose = gif::DisposalMethod::Keep;
            encoder.write_frame(&frame).unwrap();
        }
    }

    let sys = SystemResources::detect();
    let cfg = AppConfig::auto_tuned(&sys);
    let engine = ImageEngine::new(&cfg);

    let req = TransformRequest {
        ops: vec![Operation::Resize {
            width: Some(128),
            height: Some(128),
            scale: None,
            fit: FitMode::Exact,
            gravity: Gravity::Center,
            enlarge: false,
        }],
        output_format: OutputFormat::Webp,
        quality: Some(75),
        lossless: false,
        blurhash_components: None,
        strip_metadata: true,
        auto_orient: true,
        ..Default::default()
    };

    let _guard = PROFILER_LOCK.lock().unwrap();
    let _profiler = dhat::Profiler::builder().testing().build();

    let out = engine.execute_sync(&gif_bytes, &req, None).unwrap();
    assert_eq!((out.width, out.height), (128, 128));

    let stats = dhat::HeapStats::get();
    let ceiling_bytes = 3 * 1024 * 1024usize; // 3 MiB ceiling (vs ~26 MiB if all 100 frames buffered)
    println!(
        "100-frame 256x256 GIF -> 128x128 WebP peak live heap: {} KiB",
        stats.max_bytes / 1024,
    );
    assert!(
        stats.max_bytes < ceiling_bytes,
        "peak live heap {} bytes exceeded 3 MiB ceiling (animation O(N) heap regression!)",
        stats.max_bytes
    );
}
