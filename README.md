# vixel

Fast, low-memory HTTP image processing server, signed CDN proxy, and CLI written in 100% pure Rust.

`vixel` runs with zero C/C++ codec or TLS dependencies (`libvips`, `ImageMagick`, and `OpenSSL` free) inside a **14.9 MB** non-root Distroless container image.

## Architecture Highlights

- **Scaled IDCT Decode**: Downsizing JPEGs by `2x` or more decodes `1/2`, `1/4`, or `1/8` DCT blocks directly instead of allocating the full-resolution bitmap. Resizing a 12 MP (`4000x3000`) JPEG to `300x200` peaks at **1.82 MiB** live heap vs **46.88 MiB** in standard `RGBA8` pipelines (25.7x lower) and finishes in **24.1 ms** vs **109.4 ms** (4.54x faster).
- **Native Channel SIMD Pipeline**: Combines `jpeg-decoder` (scaled IDCT), `zune-jpeg` (1:1 AVX2/NEON decode), `fast_image_resize` (AVX2/SSE4.1/NEON Lanczos3 with premultiplied alpha), and `ravif` while keeping grayscale (`L8`) and opaque RGB (`Rgb8`) buffers compact without unnecessary `Rgba8` expansion.
- **Container Cgroup Auto-Tuning**: Reads `/sys/fs/cgroup/memory.max` and `cpu.max` on boot to size worker threads, L1 cache capacity, pre-fetch pipeline concurrency, and a byte-weighted pixel memory semaphore. Paired with `mimalloc` (`MIMALLOC_PURGE_DELAY=0`) and thread-local encode scratch arenas, `vixel` keeps resident memory flat under sustained load.
- **Zero-Copy Tiered Cache & Coalescing**: Byte-weighted `moka` L1 RAM cache (`bytes::Bytes`) backed by optional OpenDAL L2 storage (`disk`, `redis`, `s3`), with singleflight request deduplication on cold misses.
- **Default-Safe Fetching**: Connect-time DNS SSRF filter blocking loopback, RFC1918, link-local/IMDS (`169.254.169.254`), and IPv4-mapped IPv6 (`::ffff:127.0.0.1`) addresses; glob host allowlists; symlink-jailed local filesystem roots; constant-time HMAC-SHA256 URL verification with multi-key rotation; and header-first dimension bomb checks before pixel allocation.

## Quick Start

### Docker

```bash
docker run -d --name vixel \
  -p 8080:8080 \
  --cpus="2" --memory="512m" \
  -e VIXEL_HMAC_KEYS="my-primary-secret" \
  -e VIXEL_AUTO_WEBP="true" \
  ghcr.io/tonpc64/vixel:latest
```

### Prebuilt Binaries

Download standalone archives for Linux (`x86_64`, `x86_64-musl`, `aarch64`), macOS (`aarch64`, `x86_64`), and Windows (`x86_64`) from [GitHub Releases](https://github.com/TonPC64/vixel/releases):

```bash
curl -fsSL https://github.com/TonPC64/vixel/releases/latest/download/vixel-linux-x86_64-musl.tar.gz | tar -xz
./vixel-linux-x86_64-musl/vixel serve --port 8080
```

### Build from Source

```bash
git clone https://github.com/TonPC64/vixel.git
cd vixel
cargo build --release

# Inspect CPU SIMD features, cgroup limits, and computed memory budgets
./target/release/vixel doctor

# Start the HTTP server
./target/release/vixel serve --port 8080
```

## HTTP API

### Signed URL Proxy (`/px/...`)

Sign a transformation path for direct CDN and browser `<img src>` delivery:

```bash
$ vixel sign --key my-primary-secret "300x200,smart,q85/https://images.example.com/hero.jpg"
/px/n8Z.../300x200,smart,q85/https://images.example.com/hero.jpg
```

Comma-separated proxy options:
- **Dimensions**: `300x200`, `300x` (width only), `x200` (height only), `300` (`300x300`), `0.5x` (scale factor)
- **Fit**: `cover` / `fill` / `crop` (default), `fit` / `contain`, `smart` (Sobel edge + saturation/skin-tone crop), `exact`, `enlarge`
- **Gravity**: `center`, `top`/`north`, `bottom`/`south`, `left`/`west`, `right`/`east`, `northeast`, `northwest`, `southeast`, `southwest`
- **Filters & Orientation**: `q80` (`1..100`), `r90` / `r180` / `r270`, `fh` (flip horizontal), `fv` (flip vertical), `blur:2.5`, `sharpen:1.2`, `grayscale`, `wm:<preset>`
- **Format**: `auto` (negotiates `image/avif` or `image/webp` from `Accept` with `Vary: Accept`), `jpeg`, `png`, `webp`, `avif`, `gif`, `tiff`
- **Sources**: `https://...`, `http://...`, `fs:///path/in/root.jpg`, `s3://bucket/key.jpg`

Set `VIXEL_ALLOW_UNSIGNED=true` on trusted internal networks to allow `/px/unsafe/{options}/{source}`.

### Transform, Upload & Pipeline Endpoints

Every action endpoint accepts `GET` (`?url=`, `?file=`, `?s3=`) and `POST` (raw image bytes or `multipart/form-data`), with optional `X-API-Key` or `Authorization: Bearer` authentication:

```bash
# Upload and resize to WebP
curl -X POST "http://localhost:8080/resize?width=400&height=300&nocrop=true&type=webp" \
  --data-binary @photo.jpg -o thumb.webp

# Header-only metadata inspection (<50µs, zero pixel decode)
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

Endpoints: `/resize`, `/fit`, `/enlarge`, `/crop`, `/smartcrop`, `/extract`, `/thumbnail`, `/rotate`, `/autorotate`, `/flip`, `/flop`, `/blur`, `/sharpen`, `/grayscale`, `/watermark`, `/convert`, `/pipeline`, `/info`, `/health`, `/metrics`.

## CLI

```bash
# Single-file CLI processing
vixel process input.jpg -o output.webp --width 800 --height 600 --fit smart -q 82

# Built-in async HTTP load & latency benchmark tool
vixel bench --url "http://localhost:8080/px/unsafe/300x200/https://..." -c 64 -d 10
```

## Benchmarks

Containerized comparison under identical Docker cgroup constraints (`--cpus=4`) backed by a local `nginx` static origin:

| Metric / Workload | `vixel` (Pure Rust) | `imgproxy` (Go+vips) | `truss` (Pure Rust) | `imaginary` (Go+vips) | `imageproxy` (Pure Go) |
| :--- | ---: | ---: | ---: | ---: | ---: |
| **Docker Image Size** | **14.9 MB** | 82.0 MB | 49.6 MB | 78.8 MB | 21.8 MB |
| **12 MP JPEG -> 300x200 RSS** (`c=24`, 512M) | **71.8 MB** (39.8 rps) | 136.8 MB (59.4 rps) | 278.6 MB (0.7 rps) | 512.0 MB (3.8 rps) | 698.2 MB (`OOMKilled`) |
| **1080p PNG -> WebP** (`c=16`, 512M) | **79.6 rps (69.8 MB)** | 40.2 rps (262.0 MB) | 3.0 rps (231.8 MB) | 2.7 rps (338.1 MB) | — |
| **Warm RAM Cache `p99` Latency** (`c=128`) | **2.58 ms (1,143 rps)** | — | — | — | 96.16 ms (520 rps) |
| **128 MB Strict Cgroup Survival** (`c=24` 12 MP) | **SURVIVED (0 OOM, 65 MB)** | `OOMKilled` | `OOMKilled` | `OOMKilled` | `OOMKilled` |

Run locally:

```bash
cargo test --test heap_profile_test -- --nocapture
cargo bench --bench engine_bench
./benchmarks/run_shootout.sh
```

Full methodology and latency breakdowns are in [benchmarks/RESULTS.md](benchmarks/RESULTS.md).

## License

MIT © Chanwit Piromplad
