# vixel

[![CI](https://github.com/TonPC64/vixel/actions/workflows/ci.yml/badge.svg)](https://github.com/TonPC64/vixel/actions/workflows/ci.yml)
[![Release](https://github.com/TonPC64/vixel/actions/workflows/release.yml/badge.svg)](https://github.com/TonPC64/vixel/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-emerald.svg)](LICENSE)

Fast, low-memory HTTP image processing server, signed CDN proxy, and CLI written in 100% pure Rust.

`vixel` runs with zero C/C++ codec or TLS dependencies (`libvips`, `ImageMagick`, and `OpenSSL` free) inside a **~15 MB** non-root container image published natively for **`linux/amd64`** and **`linux/arm64`** in both **Debian (Distroless)** and **Alpine** variants.

---

## Try in 10 Seconds with Docker

Start `vixel` locally with a single command (automatically pulls `linux/amd64` or `linux/arm64` for your machine):

```bash
docker run -d --name vixel -p 8080:8080 ghcr.io/tonpc64/vixel:latest
```

Now test it immediately in your browser or terminal (uses live sample photos from [picsum.photos](https://picsum.photos)):

```bash
# 1. Proxy & smart-crop a 1600x1200 photo to 400x300 (auto-serves WebP to browsers)
open "http://localhost:8080/px/unsafe/400x300,smart/https://picsum.photos/id/1025/1600/1200.jpg"

# 2. Inspect remote image dimensions & metadata (<50µs header sniff after fetch)
curl -s "http://localhost:8080/info?url=https://picsum.photos/id/1015/1920/1080.jpg"

# 3. Convert a remote photo to grayscale + watermark via JSON pipeline
curl -G -s "http://localhost:8080/pipeline" \
  --data-urlencode "url=https://picsum.photos/id/237/1200/800.jpg" \
  --data-urlencode 'operations=[
    {"operation":"smartcrop","params":{"width":500,"height":500}},
    {"operation":"watermark","params":{"text":"VIXEL","opacity":0.8}},
    {"operation":"convert","params":{"type":"webp"}}
  ]' -o puppy.webp

# 4. Inspect live worker pool, memory budget, and SIMD status
curl -s http://localhost:8080/health
```

### Common Docker Recipes

**Serve & resize images from a local folder:**
```bash
docker run -d --name vixel \
  -p 8080:8080 \
  -v "$PWD/images:/images:ro" \
  -e VIXEL_FS_ROOT="/images" \
  ghcr.io/tonpc64/vixel:latest

# Fetch /images/banner.jpg resized to 600x400:
curl "http://localhost:8080/px/unsafe/600x400,fit/fs:///banner.jpg" -o banner-small.jpg
```

**Production setup (HMAC-signed URLs + domain allowlist + memory cap):**
```bash
# 1. Start locked-down container (unsigned URLs automatically disabled when VIXEL_HMAC_KEYS is set)
docker run -d --name vixel \
  -p 8080:8080 \
  --cpus="2" --memory="512m" \
  -e VIXEL_HMAC_KEYS="my-production-secret" \
  -e VIXEL_ALLOWED_HOSTS="picsum.photos,*.picsum.photos" \
  -e VIXEL_AUTO_WEBP="true" \
  --restart unless-stopped \
  ghcr.io/tonpc64/vixel:latest

# 2. Generate a signed URL using the container itself (no local CLI install needed)
SIGNED_PATH=$(docker run --rm ghcr.io/tonpc64/vixel:latest \
  sign --key my-production-secret "400x300,smart,q85/https://picsum.photos/id/1025/1600/1200.jpg")
echo "http://localhost:8080${SIGNED_PATH}"
```

---

## One-Click Cloud Deploy

`vixel` respects `PORT` out of the box, boots in `<10 ms`, and ships a **14.9 MB** image—making it ideal for serverless scale-to-zero and PaaS platforms:

| Platform | Deploy | Notes |
| :--- | :--- | :--- |
| **Render** | [![Deploy to Render](https://render.com/images/deploy-to-render-button.svg)](https://render.com/deploy?repo=https://github.com/TonPC64/vixel) | Uses [`render.yaml`](render.yaml) prebuilt GHCR image + auto-generated `VIXEL_HMAC_KEYS` |
| **Google Cloud Run** | [![Run on Google Cloud](https://deploy.cloud.run/button.svg)](https://deploy.cloud.run/?git_repo=https://github.com/TonPC64/vixel) | Scale-to-zero serverless container (`PORT` auto-detected) |
| **Railway** | [![Deploy on Railway](https://railway.com/button.svg)](https://railway.com/new/template?template=https://github.com/TonPC64/vixel) | Configured via [`railway.json`](railway.json) with `/health` probe |
| **DigitalOcean** | [![Deploy to DO](https://www.deploytodo.com/do-btn-blue.svg)](https://cloud.digitalocean.com/apps/new?repo=https://github.com/TonPC64/vixel/tree/main) | Configured via [`.do/deploy.template.yaml`](.do/deploy.template.yaml) |

Or deploy in one CLI command to **Google Cloud Run** (any GCP project) or **Fly.io**:

```bash
# Google Cloud Run — Fast (~20s) deploy via Artifact Registry (note: Cloud Run rejects ghcr.io/* directly)
./scripts/deploy-gcp.sh YOUR_PROJECT_ID asia-southeast1

# Or build & deploy directly from source on Cloud Run Gen2:
gcloud run deploy vixel \
  --source . \
  --project YOUR_PROJECT_ID \
  --region asia-southeast1 \
  --execution-environment gen2 \
  --memory 512Mi \
  --allow-unauthenticated

# Fly.io (uses included fly.toml with scale-to-zero auto_stop_machines)
fly launch --copy-config --yes
```

> **GHCR Package Visibility:** Make sure `ghcr.io/tonpc64/vixel` package visibility is set to **Public** in GitHub Package Settings so cloud providers can pull `ghcr.io/tonpc64/vixel:latest` without registry credentials.

---

## Benchmark Overview

Measured on dedicated 4-vCPU Linux `x86_64` (cgroup v2, `--cpus=4 --memory=512m`) using real camera photographs from `picsum.photos` (`4000x3000` 12 MP & `1920x1080` 1080p) at identical `JPEG q=82` output settings:

![Real-Photo Throughput Comparison](docs/assets/bench-performance.svg)

![Memory Footprint & Container Size](docs/assets/bench-memory.svg)

Summary of measured trade-offs:
- **Fastest Memory-Safe Pure-Rust / Pure-Go Server**: **2.2x–3.3x faster than `truss`** (`79.2` vs `35.8 req/s` on 1080p; `18.6` vs `5.7 req/s` on 12 MP) and **3.8x faster than `imageproxy`** (`79.2` vs `20.7 req/s`; `imageproxy` and `imaginary` hit the 512 MB OOM limit on 12 MP bursts).
- **Honest Comparison vs C `libvips` (`imgproxy`)**: `imgproxy`'s C `libjpeg-turbo` + `libvips` pipeline is ~20–25% faster on raw uncached JPEG RPS (`100.3` vs `79.2 req/s` on 1080p; `23.3` vs `18.6 req/s` on 12 MP), while `vixel` reaches ~80% of C `libvips` throughput in **100% pure Rust** with **37% lower peak cgroup RAM** (`270.7 MB` vs `432.7 MB`), **2.9x lower settled post-burst RSS** (`117.4 MB` vs `342.0 MB`), and a **5.3x smaller container** (`15.9 MB` vs `85.0 MB`).
- **Built-in Zero-Copy L1 RAM Cache**: Serves **25,510 req/s** (`p99 = 5.51 ms` at `c=64`) vs `imageproxy` **3,409 req/s** (`p99 = 60.24 ms`).

Full methodology, verifiable GitHub Actions run logs, and raw percentile tables are in [benchmarks/RESULTS.md](benchmarks/RESULTS.md).

---

## Other Installation Methods

### 1. Universal One-Line Installer (All Supported Devices)

Auto-detects your OS and CPU architecture (`Linux x86_64` static `musl`, `Linux arm64` / Raspberry Pi / AWS Graviton, `macOS Apple Silicon`, `macOS Intel`, or `Windows x86_64`), verifies `SHA256SUMS.txt`, and installs `vixel`:

**Linux, macOS, Raspberry Pi, WSL:**
```bash
curl -fsSL https://raw.githubusercontent.com/TonPC64/vixel/main/install.sh | sh
```

*(Optional overrides: `VIXEL_VERSION=v0.1.0`, `VIXEL_INSTALL_DIR=/usr/local/bin`, or `VIXEL_LIBC=gnu`)*

**Windows (PowerShell):**
```powershell
irm https://raw.githubusercontent.com/TonPC64/vixel/main/install.ps1 | iex
```

Manual archives and checksums are also available directly on [GitHub Releases](https://github.com/TonPC64/vixel/releases).

### 2. Install from Git / Source

Requires Rust `1.87+` (and `nasm` on `x86_64` hosts for `rav1e` AVX2 assembly):

```bash
# Install directly from Git via Cargo
cargo install --git https://github.com/TonPC64/vixel.git --locked

# Or clone and build a native release binary
git clone https://github.com/TonPC64/vixel.git
cd vixel
cargo build --release
./target/release/vixel serve --port 8080
```

### 3. Docker Variants (Debian & Alpine · Multi-Version · `amd64` + `arm64`)

Every release publishes multi-arch (`linux/amd64` + `linux/arm64`) manifests in two base flavours across full SemVer tags:

| Variant | Tags (`X.Y.Z` = e.g. `0.1.4`) | Base Image | Use Case |
| :--- | :--- | :--- | :--- |
| **Debian (Default)** | `:latest`, `:debian`, `:bookworm`, `:X.Y.Z`, `:X.Y`, `:X`, `:X.Y.Z-bookworm` | `gcr.io/distroless/cc-debian12:nonroot` (~15.9 MB) | Hardened production runtime (no shell/package manager) |
| **Alpine (3.21–3.24)** | `:alpine`, `:alpine3.24`, `:alpine3.23`, `:alpine3.22`, `:alpine3.21`, `:X.Y.Z-alpine`, `:X.Y.Z-alpine3.24`..`3.21` | `alpine:3.24` (default) / `3.23` / `3.22` / `3.21` (~15 MB, static `musl`) | Environments preferring Alpine or interactive `/bin/sh` debugging |

```bash
# Default Debian Distroless (pinned version or latest)
docker pull ghcr.io/tonpc64/vixel:0.1.4
docker pull ghcr.io/tonpc64/vixel:latest

# Alpine variants (3.24 latest, 3.23, 3.22, 3.21)
docker pull ghcr.io/tonpc64/vixel:alpine
docker pull ghcr.io/tonpc64/vixel:0.1.4-alpine3.24
docker pull ghcr.io/tonpc64/vixel:0.1.4-alpine3.23
docker pull ghcr.io/tonpc64/vixel:0.1.4-alpine3.22
docker pull ghcr.io/tonpc64/vixel:0.1.4-alpine3.21

# Build Debian or any Alpine version locally
docker build -f Dockerfile -t vixel:bookworm .
docker build -f Dockerfile.alpine --build-arg ALPINE_VERSION=3.24 -t vixel:alpine .

# Run Docker Compose stack (add --profile full for Redis L2 cache + MinIO S3 storage)
docker compose up -d
```

---

## Architecture Highlights

- **Scaled IDCT Decode**: When both source dimensions are at least `4x` the target, the planner can decode JPEGs at `1/2`, `1/4`, or `1/8` resolution before resizing. In the live-heap benchmark, resizing a 12 MP (`4000x3000`) JPEG to `300x200` peaks at **1.82 MiB** vs **46.88 MiB** in standard `RGBA8` pipelines (25.7x lower) and finishes in **24.1 ms** vs **109.4 ms** (4.54x faster).
- **Native Channel SIMD Pipeline**: Uses `libjpeg-turbo-rs` for progressive RGB JPEGs within the decode budget, with `jpeg-decoder` (scaled IDCT) and `zune-jpeg` (full resolution) as fallbacks. `fast_image_resize` applies SIMD Lanczos3 with premultiplied alpha, and the pipeline keeps grayscale (`L8`) and opaque RGB (`Rgb8`) buffers compact through encoding.
- **Container Cgroup Auto-Tuning**: Reads `/sys/fs/cgroup/memory.max` and `cpu.max` on boot to size worker threads, L1 cache capacity, pre-fetch pipeline concurrency, and a byte-weighted pixel memory semaphore. Paired with `mimalloc` (`MIMALLOC_PURGE_DELAY=0`) and thread-local encode scratch arenas, `vixel` keeps resident memory flat under sustained load.
- **Zero-Copy Tiered Cache & Coalescing**: Byte-weighted `moka` L1 RAM cache (`bytes::Bytes`) backed by optional OpenDAL L2 storage (`disk`, `redis`, `s3`), with singleflight request deduplication on cold misses.
- **Default-Safe Fetching**: Connect-time DNS SSRF filter blocking loopback, RFC1918, link-local/IMDS (`169.254.169.254`), and IPv4-mapped IPv6 (`::ffff:127.0.0.1`) addresses; glob host allowlists; symlink-jailed local filesystem roots; constant-time HMAC-SHA256 URL verification with multi-key rotation; and header-first dimension bomb checks before pixel allocation.

---

## HTTP API

### Signed URL Proxy (`/px/...`)

Sign a transformation path for direct CDN and browser `<img src>` delivery:

```bash
$ vixel sign --key my-primary-secret "300x200,smart,q85/https://picsum.photos/id/1015/1920/1080.jpg"
/px/7rB1xL9.../300x200,smart,q85/https://picsum.photos/id/1015/1920/1080.jpg
```

Comma-separated proxy options:
- **Dimensions**: `300x200`, `300x` (width only), `x200` (height only), `300` (`300x300`), `0.5x` (scale factor)
- **Fit**: `cover` / `fill` / `crop` (default), `fit` / `contain`, `smart` (Sobel edge + saturation/skin-tone crop), `exact`, `enlarge`
- **Gravity**: `center`, `top`/`north`, `bottom`/`south`, `left`/`west`, `right`/`east`, `northeast`, `northwest`, `southeast`, `southwest`
- **Filters & Orientation**: `q80` (`1..100`), `r90` / `r180` / `r270`, `fh` (flip horizontal), `fv` (flip vertical), `blur:2.5`, `sharpen:1.2`, `grayscale`, `wm:<preset>`
- **Format**: `auto` (negotiates `image/avif` or `image/webp` from `Accept` with `Vary: Accept`), `jpeg`, `png`, `webp`, `avif`, `gif`, `tiff`
- **Sources**: `https://picsum.photos/id/237/1200/800.jpg`, `fs:///path/in/root.jpg`, `s3://bucket/key.jpg`

Set `VIXEL_ALLOW_UNSIGNED=true` on trusted internal networks to allow `/px/unsafe/{options}/{source}`.

### Transform, Upload & Pipeline Endpoints

Every action endpoint accepts `GET` (`?url=`, `?file=`, `?s3=`) and `POST` (raw image bytes or `multipart/form-data`), with optional `X-API-Key` or `Authorization: Bearer` authentication:

```bash
# Resize a remote URL directly to WebP via GET
curl -s "http://localhost:8080/resize?width=400&height=300&nocrop=true&type=webp&url=https://picsum.photos/id/1025/1600/1200.jpg" \
  -o pug.webp

# Or upload a local image file directly via POST
curl -X POST "http://localhost:8080/resize?width=400&height=300&nocrop=true&type=webp" \
  --data-binary @pug.webp -o pug-reencoded.webp

# Header-only metadata inspection (<50µs, zero pixel decode)
curl -s "http://localhost:8080/info?url=https://picsum.photos/id/1015/1920/1080.jpg"

# Multi-step in-memory JSON pipeline (single decode, zero intermediate re-encoding)
curl -G -s "http://localhost:8080/pipeline" \
  --data-urlencode "url=https://picsum.photos/id/237/1200/800.jpg" \
  --data-urlencode 'operations=[
    {"operation":"smartcrop","params":{"width":600,"height":600}},
    {"operation":"sharpen","params":{"sigma":1.0}},
    {"operation":"watermark","params":{"text":"© Vixel","opacity":0.7}},
    {"operation":"convert","params":{"type":"webp"}}
  ]' -o final.webp
```

Endpoints: `/resize`, `/fit`, `/enlarge`, `/crop`, `/smartcrop`, `/extract`, `/thumbnail`, `/rotate`, `/autorotate`, `/flip`, `/flop`, `/blur`, `/sharpen`, `/grayscale`, `/watermark`, `/convert`, `/pipeline`, `/info`, `/health`, `/metrics`.

---

## CLI

```bash
# Inspect detected CPU SIMD instructions, cgroup limits, and memory budgets
vixel doctor

# Download a sample photo and process it locally from the CLI
curl -fsSL "https://picsum.photos/id/1025/1600/1200.jpg" -o sample.jpg
vixel process sample.jpg -o output.webp --width 800 --height 600 --fit smart -q 82

# Built-in async HTTP load & latency benchmark tool
vixel bench --url "http://localhost:8080/px/unsafe/300x200/https://picsum.photos/id/1025/1600/1200.jpg" -c 64 -d 10
```

## License

MIT © Chanwit Piromplad
