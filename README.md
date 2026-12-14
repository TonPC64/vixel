# vixel

<p align="center">
  <img src="docs/assets/vixel-logo.jpg" alt="Vixel logo" width="540">
</p>

<p align="center">
  <a href="https://github.com/TonPC64/vixel/actions/workflows/ci.yml"><img src="https://github.com/TonPC64/vixel/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/TonPC64/vixel/actions/workflows/ci.yml"><img src="https://img.shields.io/badge/clippy-strict%20(--D%20warnings)-blue.svg" alt="Clippy"></a>
  <a href="https://github.com/TonPC64/vixel/actions/workflows/ci.yml"><img src="https://img.shields.io/endpoint?url=https%3A%2F%2Fraw.githubusercontent.com%2FTonPC64%2Fvixel%2Fbadges%2Fcoverage.json" alt="Coverage"></a>
  <a href="https://github.com/TonPC64/vixel/actions/workflows/ci.yml"><img src="https://img.shields.io/badge/audit-RustSec-brightgreen.svg" alt="RustSec Audit"></a>
  <br>
  <a href="https://github.com/TonPC64/vixel/releases"><img src="https://github.com/TonPC64/vixel/actions/workflows/release.yml/badge.svg" alt="Release"></a>
  <a href="https://crates.io/crates/vixel"><img src="https://img.shields.io/crates/v/vixel.svg" alt="Crates.io"></a>
  <a href="https://www.npmjs.com/package/@tonpc64/vixel-wasm"><img src="https://img.shields.io/npm/v/%40tonpc64%2Fvixel-wasm.svg" alt="npm"></a>
  <a href="https://docs.rs/vixel"><img src="https://docs.rs/vixel/badge.svg" alt="Docs.rs"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-emerald.svg" alt="License: MIT"></a>
</p>

Fast, low-memory image processing in Rust for HTTP services, local files, and web browsers.

`vixel` runs with zero C/C++ codec or TLS dependencies (`libvips`, `ImageMagick`, and `OpenSSL` free) inside a **~15 MB** non-root container image published natively for **`linux/amd64`** and **`linux/arm64`** in both **Debian (Distroless)** and **Alpine** variants.

---

## Usage guides

Vixel 0.10.0 adds a continuous **`cargo-fuzz`** suite, zero-dependency **`vixel-sdk`** URL-signing modules (TypeScript/Node, Go, Python), an **`imgproxy` migration & container sizing guide**, an official **Kubernetes Helm chart** (`charts/vixel`), **Homebrew formula** automation, and **Cloudflare Workers / Deno / Vite** WASM starter templates — building on **OTLP/HTTP** tracing, **Google Cloud Storage (`gs://`)** and **Azure Blob Storage (`azblob://`)** backends, **named transform `[presets]`** + strict `presets_only` mode, **graceful `fallback_image` responses**, **Kubernetes `/healthz` & `/readyz` probes**, **ThumbHash**, **Trim / Pad / Extend**, **8-bit indexed palette PNG quantization**, **strict `max_bytes` byte-budget convergence** + perceptual SSIM `auto_quality`, **OpenAPI 3.1** (`/openapi.json`), pure-Rust AVIF & JPEG XL decoders, streaming PNG & animated GIF/WebP resizing, SmartCrop v2, sandboxed `.svg`/`.svgz` rasterization, BlurHash, pure-Rust lossy WebP, RFC 9110 `Accept` `q=` negotiation, ICC conversion (`moxcms`), L1-cached watermarks, and HEIC/HEIF still-photo support. You can inspect source dimensions and convert assets to JPEG, PNG, WebP, AVIF, GIF, TIFF, BlurHash, or ThumbHash. [Release notes](https://tonpc64.github.io/vixel/docs/releases.html)

The server and CLI report format, color space, channels, alpha, and orientation alongside dimensions. The server can chain HTTP transforms. The CLI applies its transform flags to local files in a fixed order. The WASM package exposes aspect-ratio-preserving resize, transform operations, header metadata, and pixel output for custom encoders.

### HTTP server

Run `vixel-server` or the Docker image to transform images over HTTP, chain operations, and serve signed proxy URLs. The Docker `latest` tag uses Alpine 3.24. With the server running on port 8080, send a photo to `/info` to read its metadata as JSON.

```sh
curl -fsS --data-binary @photo.heic http://localhost:8080/info
```

[Server installation and usage](https://tonpc64.github.io/vixel/docs/server.html) · [API reference](https://tonpc64.github.io/vixel/docs/api.html) · [OpenAPI spec](docs/openapi.json) · [Helm chart](charts/vixel/README.md) · [Homebrew formula](Formula/vixel.rb) · [URL-signing SDKs (TS/Go/Python)](sdk/README.md) · [imgproxy migration guide](docs/migration-imgproxy.md) · [Container sizing guide](docs/sizing.md)

### Local CLI

Use `vixel img info` to read local image metadata as JSON and `vixel img process` to resize, crop, convert, or apply filters. The native release (and `cargo install vixel`) includes both `vixel` and `vixel-server`.

```sh
cargo install vixel
vixel img info photo.heic
vixel img process photo.heic -o thumbnail.webp --width 800 --height 600 --fit contain
```

[CLI installation and usage](https://tonpc64.github.io/vixel/docs/cli.html)

### Rust library

Add `vixel` to your Rust project to use `ImageEngine` directly without running the HTTP server:

```sh
cargo add vixel
```

```rust
use vixel::config::AppConfig;
use vixel::engine::ImageEngine;
use vixel::engine::ops::{FitMode, Gravity, Operation, OutputFormat, TransformRequest};

let engine = ImageEngine::new(&AppConfig::default());
let input = std::fs::read("photo.jpg")?;

let req = TransformRequest {
    ops: vec![Operation::Resize {
        width: Some(800),
        height: Some(600),
        scale: None,
        fit: FitMode::Cover,
        gravity: Gravity::Center,
        enlarge: false,
    }],
    output_format: OutputFormat::Webp,
    quality: Some(82),
    ..Default::default()
};

let output = engine.execute_sync(&input, &req, None)?;
std::fs::write("thumbnail.webp", &output.bytes)?;
```

[API documentation on docs.rs](https://docs.rs/vixel) · [Crate on crates.io](https://crates.io/crates/vixel)

### WebAssembly in the browser

Install the WASM package to resize and convert images in the browser. Call `image_dimensions(input)` with the image bytes to get the displayed width and height without decoding pixels.

```sh
npm install @tonpc64/vixel-wasm
```

The live demo processes images locally. It previews photos on selection, shows the original dimensions and file size, and reports the dimensions and size of the downloadable output, encoding lossy and lossless WebP natively in pure Rust. [Live demo](https://tonpc64.github.io/vixel/) · [WASM installation and usage](https://tonpc64.github.io/vixel/docs/wasm.html) · [Example source](examples/wasm-web/) · [Edge templates (Workers / Deno / Vite)](examples/edge-templates/README.md)

---

## Benchmark Overview

The 4-vCPU Linux `x86_64` container shootout below was measured on `v0.11.0` (`ghcr.io/tonpc64/vixel:latest`, 15.6 MB) using camera JPEGs from `picsum.photos` (JPEG quality 82, 512 MiB memory limit), alongside `v0.7.0+` single-core `dhat` live-heap microbenchmarks:

![Real-Photo Throughput Comparison](docs/assets/bench-performance.svg)

![Memory Footprint & Container Size](docs/assets/bench-memory.svg)

- **Cold JPEG resize (`v0.11.0`).** Vixel led both tests at **35.9 req/s** for 12 MP (**283.5 MB** peak, zero errors) and **133.0 req/s** for 1080p (**143.9 MB** peak vs `imgproxy` at **32.8 req/s** / `510.3 MB` peak on 12 MP and **126.3 req/s** / `165.0 MB` on 1080p).
- **Warm in-memory cache (`v0.11.0`).** Vixel served **40,724.8 req/s** at `3.40 ms` p99. `imageproxy` served `4,109.1 req/s` at `105.65 ms` p99.
- **128 MiB burst (`v0.11.0`).** Vixel completed **16.8 req/s with zero errors** (`127.5 MB` peak) at concurrency 16. All four peers were OOM-killed before completing a request.
- **Streaming PNG & animation live heap (`v0.7.0`, `dhat`).** Resizing a `6000×4000` (24 MP) RGBA PNG → `400×300` JPEG peaks at **3.29 MiB** (`3,369 KiB`, vs ~91.6 MiB raw); resizing a 100-frame `256×256` GIF → `128×128` Animated WebP peaks at **1.44 MiB** (`1,477 KiB`, vs ~25 MiB if all frames buffered).

See the measured image digest, methodology, and full tables in [benchmarks/RESULTS.md](benchmarks/RESULTS.md).

On two JPEG thumbnail workloads, the current WASM build had 3–46% lower median latency than native Canvas across 10 supported JPEG and lossy WebP comparisons in Chrome, Playwright Firefox, and Playwright WebKit. [Browser results and reproduction commands](benchmarks/BROWSER_RESULTS.md)

---

## Architecture Highlights

- **Scaled IDCT & Streaming PNG/Animation (`dhat` Live Heap)**: When both source dimensions are at least `4x` the target, JPEGs decode at `1/2`, `1/4`, or `1/8` via IDCT (**1.82 MiB** peak live heap for `4000x3000` → `300x200` vs **46.88 MiB** naive `RGBA8`, 25.7× lower; `22.7 ms` vs `104.3 ms`). For `v0.7.0+`, non-interlaced PNGs `>= 2.5 MP` stream scanlines row-by-row (**3.29 MiB** peak heap for `6000x4000` RGBA → `400x300` vs ~96 MB raw), and multi-frame GIF/WebP animations stream in $O(\text{single frame})$ heap (**1.44 MiB** for 100 frames of `256x256` → `128x128` WebP vs ~26 MiB).
- **Native Channel SIMD Pipeline**: Uses `libjpeg-turbo-rs` for progressive RGB JPEGs within the decode budget, with `jpeg-decoder` (scaled IDCT) and `zune-jpeg` (full resolution) as fallbacks. `fast_image_resize` applies SIMD Lanczos3 with premultiplied alpha, and the pipeline keeps grayscale (`L8`) and opaque RGB (`Rgb8`) buffers compact through encoding.
- **Container Cgroup Auto-Tuning**: Reads `/sys/fs/cgroup/memory.max` and `cpu.max` on boot to size worker threads, L1 cache capacity, pre-fetch pipeline concurrency, and a byte-weighted pixel memory semaphore. Paired with `mimalloc` (`MIMALLOC_PURGE_DELAY=0`) and thread-local encode scratch arenas, `vixel` keeps resident memory flat under sustained load.
- **Zero-Copy Tiered Cache & Coalescing**: Byte-weighted `moka` L1 RAM cache (`bytes::Bytes`) backed by optional OpenDAL L2 storage (`disk`, `redis`, `s3`), with singleflight request deduplication on cold misses.
- **Default-Safe Fetching**: Connect-time DNS SSRF filter blocking loopback, RFC1918, link-local/IMDS (`169.254.169.254`), and IPv4-mapped IPv6 (`::ffff:127.0.0.1`) addresses; glob host allowlists; symlink-jailed local filesystem roots; constant-time HMAC-SHA256 URL verification with multi-key rotation; and header-first dimension bomb checks before pixel allocation.

---

## License

MIT © Chanwit Piromplad
