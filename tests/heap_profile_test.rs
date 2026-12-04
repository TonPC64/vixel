#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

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
    };

    // Start live heap profiling strictly around the image processing pipeline!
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
