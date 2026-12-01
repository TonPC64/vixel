# vixel

**Velocity + Pixel** — A cloud-native, ultra-low-memory HTTP image processing server, signed CDN proxy, and CLI written in **100% Pure Rust**.

`vixel` merges the signed path-based CDN proxy ergonomics of [willnorris/imageproxy](https://github.com/willnorris/imageproxy) with the rich REST, upload, and JSON `/pipeline` API of [h2non/imaginary](https://github.com/h2non/imaginary)—with **zero C/C++ codec dependencies (`libvips` / `ImageMagick` / `OpenSSL` free)** and a **~20 MB non-root Distroless container image**.

---

## Why `vixel`?

- **Up to 25x–85x Lower Peak Decode RAM**: Downscaling large JPEGs (`>= 2x`) uses scaled IDCT (`1/2`, `1/4`, `1/8`) so full-resolution bitmaps are never materialized in memory (`1.8 MiB` peak live heap on a 12 MP JPEG vs `46.8 MiB` in naive `RGBA8` pipelines).
- **Dual-Path SIMD Engine**: Combines `jpeg-decoder` (scaled IDCT), `zune-jpeg` (1:1 AVX2/NEON decode), and `fast_image_resize` (AVX2/SSE4.1/NEON Lanczos3 with premultiplied alpha) while preserving native `L8` / `Rgb8` / `Rgba8` channel layouts.
- **Docker Cgroup v2 Auto-Tuning & OOM Immunity**: Automatically reads `/sys/fs/cgroup/memory.max` and `cpu.max` on container startup to size worker pools, L1 `moka` cache bytes, and a **byte-weighted pixel memory semaphore** so sudden bursts of huge images queue cleanly instead of triggering `OOMKilled (Exit 137)`.
- **Flat Resident Memory**: Uses `mimalloc` + reusable thread-local encode scratch arenas (`ScratchArena`) to prevent OS heap fragmentation over millions of requests.
- **Zero-Copy Tiered Caching + Singleflight**: Byte-weighted `moka` L1 RAM cache (`bytes::Bytes`) + pluggable OpenDAL L2 cache (`disk`, `redis`, `s3`) with built-in request coalescing.
- **Hardened Security**: Connect-time DNS SSRF guard (blocks `127.0.0.0/8`, RFC1918, `169.254.169.254`, and IPv4-mapped IPv6 `::ffff:127.0.0.1` against DNS rebinding), glob host allowlists, symlink-safe jailed filesystem roots, constant-time HMAC-SHA256 URL signing with key rotation, and header-first pixel-bomb rejection.

---

## Quick Start

### Run with Docker

```bash
docker run -d --name vixel \
  -p 8080:8080 \
  --cpus="2" --memory="512m" \
  -e VIXEL_HMAC_KEYS="my-primary-secret" \
  -e VIXEL_AUTO_WEBP="true" \
  ghcr.io/tonpc64/vixel:latest
```

### Build from Source

```bash
git clone https://github.com/TonPC64/vixel.git
cd vixel
cargo build --release

# Inspect detected CPU SIMD & auto-tuned memory budgets
./target/release/vixel doctor

# Start HTTP server
./target/release/vixel serve --port 8080
```

---

## Dual HTTP API

### 1. Path Proxy Mode (`imageproxy` style — `/px/...`)

Generate a signed URL with the CLI:

```bash
$ vixel sign --key my-primary-secret "300x200,smart,q85/https://images.example.com/hero.jpg"
/px/n8Z.../300x200,smart,q85/https://images.example.com/hero.jpg
```

Supported comma-separated options:
- **Size & Scale**: `300x200`, `300x` (width only), `x200` (height only), `300` (`300x300`), `0.5x` (scale factor)
- **Fit Modes**: `cover` / `fill` / `crop` (default), `fit` / `contain`, `smart` (Sobel + saturation/skin-tone smart crop), `exact`, `enlarge`
- **Gravity**: `center`, `top`/`north`, `bottom`/`south`, `left`/`west`, `right`/`east`, `northeast`, `northwest`, `southeast`, `southwest`
- **Transforms & Filters**: `q80` (`1..100`), `r90` / `r180` / `r270`, `fh` (flip horizontal), `fv` (flip vertical), `blur:2.5`, `sharpen:1.2`, `grayscale`, `wm:<preset>`
- **Output Format**: `auto` (default via `Accept: image/avif,image/webp`), `jpeg`, `png`, `webp`, `avif`, `gif`, `tiff`
- **Source Schemes**: `https://...`, `http://...`, `fs:///path/in/jail.jpg`, `s3://bucket/key.jpg`

*(For internal networks, set `VIXEL_ALLOW_UNSIGNED=true` to allow `/px/unsafe/{options}/{source_url}`).*

### 2. REST, Upload & Pipeline Mode (`imaginary` style)

All endpoints accept `GET` (`?url=`, `?file=`, `?s3=`) and `POST` (raw binary body or `multipart/form-data`):

```bash
# Resize an uploaded image directly to WebP
curl -X POST "http://localhost:8080/resize?width=400&height=300&nocrop=true&type=webp" \
  --data-binary @photo.jpg -o thumb.webp

# Fast header-only metadata inspection (<50µs, zero pixel decode)
curl -X POST "http://localhost:8080/info" --data-binary @photo.jpg

# Multi-step in-memory JSON pipeline (single decode, zero intermediate re-encoding)
curl -X POST --data-binary @photo.jpg \
  --get --data-urlencode 'operations=[
    {"operation":"smartcrop","params":{"width":600,"height":600}},
    {"operation":"sharpen","params":{"sigma":1.0}},
    {"operation":"watermark","params":{"text":"© Vixel","opacity":0.7}},
    {"operation":"convert","params":{"type":"webp"}}
  ]' \
  "http://localhost:8080/pipeline" -o final.webp
```

Available endpoints: `/resize`, `/fit`, `/enlarge`, `/crop`, `/smartcrop`, `/extract`, `/thumbnail`, `/rotate`, `/autorotate`, `/flip`, `/flop`, `/blur`, `/sharpen`, `/grayscale`, `/watermark`, `/convert`, `/pipeline`, `/info`, `/health`, `/metrics`.

---

## Standalone CLI

```bash
# Local file processing
vixel process input.jpg -o output.webp --width 800 --height 600 --fit smart -q 82

# Built-in async HTTP benchmark tool
vixel bench --url "http://localhost:8080/px/unsafe/300x200/https://..." -c 64 -d 10
```

---

## Benchmarks (`vixel` vs `imgproxy`, `truss`, `imaginary`, `imageproxy`)

Containerized shootout under identical Docker cgroup constraints (`--cpus=4`), zero-latency local `nginx` origin:

| Metric / Workload | `vixel` (Pure Rust) | `imgproxy` (Go+vips) | `truss` (Pure Rust) | `imaginary` (Go+vips) | `imageproxy` (Pure Go) |
| :--- | ---: | ---: | ---: | ---: | ---: |
| **Docker Image Size** | **14.9 MB** | 82.0 MB | 49.6 MB | 78.8 MB | 21.8 MB |
| **12 MP JPEG -> 300x200 RSS** (`c=24`, 512M) | **71.8 MB** (39.8 rps) | 136.8 MB (59.4 rps) | 278.6 MB (0.7 rps) | 512.0 MB (3.8 rps) | 698.2 MB (`OOMKilled`) |
| **1080p PNG -> WebP** (`c=16`, 512M) | **79.6 rps (69.8 MB)** | 40.2 rps (262.0 MB) | 3.0 rps (231.8 MB) | 2.7 rps (338.1 MB) | — |
| **Warm RAM Cache `p99` Latency** (`c=128`) | **2.58 ms (1,143 rps)** | — | — | — | 96.16 ms (520 rps) |
| **128 MB Strict Cgroup Survival** (`c=24` 12 MP) | **SURVIVED (0 OOM, 65 MB)** | `OOMKilled` | `OOMKilled` | `OOMKilled` | `OOMKilled` |

Reproduce both benchmark suites locally:

```bash
# 1. Criterion microbenchmarks (24.1ms vs 109.4ms = 4.54x faster) + dhat heap ceiling (1.82 MiB vs 46.88 MiB = 25.7x lower)
cargo test --test heap_profile_test -- --nocapture
cargo bench --bench engine_bench

# 2. Containerized competitor shootout (--cpus=4 --memory=512m & 128m)
./benchmarks/run_shootout.sh
```

See [benchmarks/RESULTS.md](benchmarks/RESULTS.md) for full methodology and latency breakdowns.

---

## License

MIT © Chanwit Piromplad
