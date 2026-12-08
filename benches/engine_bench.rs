use criterion::{Criterion, black_box, criterion_group, criterion_main};
use image::{ImageBuffer, Rgb, Rgba, imageops::FilterType};
use std::io::Cursor;
use vixel::cgroup::SystemResources;
use vixel::config::AppConfig;
use vixel::engine::ImageEngine;
use vixel::engine::ops::{FitMode, Gravity, Operation, OutputFormat, TransformRequest};

fn generate_12mp_jpeg() -> Vec<u8> {
    let img = ImageBuffer::from_fn(4000, 3000, |x, y| {
        Rgb([(x % 251) as u8, (y % 251) as u8, ((x + y) % 251) as u8])
    });
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85)
        .encode(&img, 4000, 3000, image::ExtendedColorType::Rgb8)
        .unwrap();
    out
}

fn generate_1080p_rgba_png() -> Vec<u8> {
    let img = ImageBuffer::from_fn(1920, 1080, |x, y| {
        Rgba([(x % 255) as u8, (y % 255) as u8, 160, 220])
    });
    let mut cur = Cursor::new(Vec::new());
    img.write_to(&mut cur, image::ImageFormat::Png).unwrap();
    cur.into_inner()
}

fn bench_engine(c: &mut Criterion) {
    let jpeg_12mp = generate_12mp_jpeg();
    let png_1080p = generate_1080p_rgba_png();

    let sys = SystemResources::detect();
    let cfg = AppConfig::auto_tuned(&sys);
    let engine = ImageEngine::new(&cfg);

    let thumb_req = TransformRequest {
        ops: vec![Operation::Resize {
            width: Some(300),
            height: Some(200),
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

    let mut group = c.benchmark_group("12mp_jpeg_to_300x200");
    group.sample_size(20);

    group.bench_function("vixel_idct_simd_rgb8", |b| {
        b.iter(|| {
            let out = engine
                .execute_sync(black_box(&jpeg_12mp), &thumb_req, None)
                .unwrap();
            black_box(out.bytes);
        })
    });

    // Baseline representing standard pure-Rust image servers (e.g. naive DynamicImage + Lanczos3)
    group.bench_function("naive_image_crate_lanczos3", |b| {
        b.iter(|| {
            let decoded = image::load_from_memory(black_box(&jpeg_12mp)).unwrap();
            let resized = decoded.resize_to_fill(300, 200, FilterType::Lanczos3);
            let mut out = Vec::with_capacity(32 * 1024);
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82)
                .encode(
                    resized.as_bytes(),
                    resized.width(),
                    resized.height(),
                    resized.color().into(),
                )
                .unwrap();
            black_box(out);
        })
    });
    group.finish();

    let webp_req = TransformRequest {
        ops: vec![Operation::Resize {
            width: Some(600),
            height: Some(338),
            scale: None,
            fit: FitMode::Contain,
            gravity: Gravity::Center,
            enlarge: false,
        }],
        output_format: OutputFormat::Webp,
        quality: Some(80),
        lossless: false,
        blurhash_components: None,
        strip_metadata: true,
        auto_orient: true,
        ..Default::default()
    };

    let mut alpha_group = c.benchmark_group("1080p_rgba_png_to_600w_webp");
    alpha_group.sample_size(15);
    alpha_group.bench_function("vixel_premultiplied_simd", |b| {
        b.iter(|| {
            let out = engine
                .execute_sync(black_box(&png_1080p), &webp_req, None)
                .unwrap();
            black_box(out.bytes);
        })
    });
    alpha_group.finish();
}

criterion_group!(benches, bench_engine);
criterion_main!(benches);
