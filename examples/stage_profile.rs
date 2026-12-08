//! Single-thread per-stage timing for the JPEG -> JPEG resize path on real photos.
//!
//! Usage: RAYON_NUM_THREADS=1 cargo run --release --example stage_profile -- <photo.jpg> <target_w> <target_h> [...]

use std::io::Cursor;
use std::time::{Duration, Instant};
use vixel::cgroup::SystemResources;
use vixel::config::AppConfig;
use vixel::engine::ImageEngine;
use vixel::engine::buffer::PixelBuffer;
use vixel::engine::decode::{decode_pixels, sniff_header};
use vixel::engine::encode::encode_buffer;
use vixel::engine::ops::{
    FitMode, Gravity, Operation, OutputFormat, ResolvedFormat, TransformRequest,
};
use vixel::engine::resize::execute_resize;

/// Runs `f` for at least ~1.5 s (after a short warm-up) and returns the mean in milliseconds.
fn mean_ms<T>(mut f: impl FnMut() -> T) -> f64 {
    for _ in 0..3 {
        std::hint::black_box(f());
    }
    let budget = Duration::from_millis(1500);
    let start = Instant::now();
    let mut n = 0u32;
    while start.elapsed() < budget || n < 5 {
        std::hint::black_box(f());
        n += 1;
    }
    start.elapsed().as_secs_f64() * 1000.0 / n as f64
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || !args.len().is_multiple_of(3) {
        eprintln!("usage: stage_profile <photo.jpg> <target_w> <target_h> [...]");
        std::process::exit(2);
    }

    println!("| Image | Stage | ms/op |");
    println!("| :--- | :--- | ---: |");

    for chunk in args.chunks(3) {
        let path = &chunk[0];
        let tw: u32 = chunk[1].parse().expect("target_w");
        let th: u32 = chunk[2].parse().expect("target_h");
        let name = std::path::Path::new(path)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string();
        let bytes = std::fs::read(path).expect("read photo");
        let meta = sniff_header(&bytes, 16_384, 100_000_000).expect("sniff");
        let max_alloc = 1u64 << 30;

        let row = |stage: &str, ms: f64| println!("| {name} | {stage} | {ms:.2} |");

        row(
            "sniff_header",
            mean_ms(|| sniff_header(&bytes, 16_384, 100_000_000).unwrap()),
        );

        // Decoders
        row(
            "decode: engine full-res",
            mean_ms(|| decode_pixels(&bytes, &meta, None, max_alloc).unwrap()),
        );
        row(
            "decode: zune-jpeg full-res",
            mean_ms(|| zune_jpeg::JpegDecoder::new(&bytes).decode().unwrap()),
        );
        row(
            "decode: jpeg-decoder full-res",
            mean_ms(|| {
                let mut d = jpeg_decoder::Decoder::new(Cursor::new(&bytes[..]));
                d.decode().unwrap()
            }),
        );
        for (label, mult) in [("1x target", 1u32), ("2x target (current planner)", 2u32)] {
            let rw = tw.saturating_mul(mult).clamp(1, u16::MAX as u32) as u16;
            let rh = th.saturating_mul(mult).clamp(1, u16::MAX as u32) as u16;
            let hint = Some((rw, rh));
            let buf = decode_pixels(&bytes, &meta, hint, max_alloc).unwrap();
            row(
                &format!(
                    "decode: engine IDCT-scaled hint {label} -> {}x{}",
                    buf.width, buf.height
                ),
                mean_ms(|| decode_pixels(&bytes, &meta, hint, max_alloc).unwrap()),
            );
            row(
                &format!("decode: jpeg-decoder IDCT-scaled hint {label}"),
                mean_ms(|| {
                    let mut d = jpeg_decoder::Decoder::new(Cursor::new(&bytes[..]));
                    d.scale(rw, rh).unwrap();
                    d.decode().unwrap()
                }),
            );
        }

        // Resize / encode on the full-res decode
        let full = decode_pixels(&bytes, &meta, None, max_alloc).unwrap();
        let clone_of =
            |b: &PixelBuffer| PixelBuffer::new(b.width, b.height, b.layout, b.data.clone());
        let clone_ms = mean_ms(|| clone_of(&full));
        let resize_ms = mean_ms(|| {
            execute_resize(
                clone_of(&full),
                Some(tw),
                Some(th),
                None,
                FitMode::Cover,
                Gravity::Center,
                false,
            )
            .unwrap()
        }) - clone_ms;
        row(
            "resize: Lanczos3 full-res -> target (clone cost removed)",
            resize_ms,
        );

        let small = execute_resize(
            clone_of(&full),
            Some(tw),
            Some(th),
            None,
            FitMode::Cover,
            Gravity::Center,
            false,
        )
        .unwrap();
        let small_clone_ms = mean_ms(|| clone_of(&small));
        let enc_ms = mean_ms(|| encode_buffer(clone_of(&small), ResolvedFormat::Jpeg, 82).unwrap())
            - small_clone_ms;
        let enc_bytes = encode_buffer(clone_of(&small), ResolvedFormat::Jpeg, 82)
            .unwrap()
            .len();
        row(
            &format!("encode: jpeg-encoder q82 4:2:0 ({enc_bytes} bytes)"),
            enc_ms,
        );

        let mut legacy_len = 0usize;
        let legacy_ms = mean_ms(|| {
            let mut out = Vec::with_capacity(64 * 1024);
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82)
                .encode(
                    &small.data,
                    small.width,
                    small.height,
                    image::ExtendedColorType::Rgb8,
                )
                .unwrap();
            legacy_len = out.len();
            out
        });
        row(
            &format!("encode: image-crate JpegEncoder q82 4:4:4 ({legacy_len} bytes)"),
            legacy_ms,
        );

        // End-to-end
        let sys = SystemResources::detect();
        let cfg = AppConfig::auto_tuned(&sys);
        let engine = ImageEngine::new(&cfg);
        let req = TransformRequest {
            ops: vec![Operation::Resize {
                width: Some(tw),
                height: Some(th),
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
        row(
            "END-TO-END execute_sync",
            mean_ms(|| engine.execute_sync(&bytes, &req, None).unwrap()),
        );
    }
}
