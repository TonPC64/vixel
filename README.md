# vixel

Fast, low-memory HTTP image processing server, signed CDN proxy, and CLI written in 100% pure Rust.

`vixel` runs with zero C/C++ codec or TLS dependencies (`libvips`, `ImageMagick`, and `OpenSSL` free) inside a **14.9 MB** non-root Distroless container image published natively for **`linux/amd64`** and **`linux/arm64`**.

---

## Benchmark Overview

![Memory Usage & Container Survival Comparison](docs/assets/bench-memory.svg)

![Throughput & Latency Benchmarks](docs/assets/bench-performance.svg)

Key takeaways under identical Docker cgroup constraints (`--cpus=4`):
- **Lowest Memory Footprint**: Uses **71.8 MB** RSS under 24 concurrent 12 MP (`4000x3000`) JPEG thumbnail requests (nearly half of `imgproxy`'s 136.8 MB and 3.9x less than `truss`'s 278.6 MB).
- **Survives Strict 128 MB Containers**: Under `--memory=128m --memory-swap=128m` with 24 concurrent 12 MP JPEGs, `vixel` completes **100% of requests with 0 OOMs (65.3 MB RSS)** while `imgproxy`, `truss`, `imageproxy`, and `imaginary` all terminate with `OOMKilled (Exit 137)`.
- **2x Faster WebP & 37x Lower Cached Tail Latency**: Hits **79.6 req/s** on uncached 1080p PNG → WebP (vs `imgproxy` 40.2 req/s) and **2.58 ms `p99`** at 128 concurrent warm-cache connections (vs `imageproxy` 96.2 ms).
- **Smallest Image**: **14.9 MB** Distroless image vs 49.6–82.0 MB across alternatives.

Full methodology, Criterion microbenchmarks, and raw latency percentiles are in [benchmarks/RESULTS.md](benchmarks/RESULTS.md).

---

## Installation

### 1. Prebuilt Release Binary (Linux, macOS, Windows)

Download standalone archives (with `SHA256SUMS.txt`) from [GitHub Releases](https://github.com/TonPC64/vixel/releases):

**Linux (`x86_64` static `musl` — works on any Linux distro, zero libc dependencies):**
```bash
curl -fsSL https://github.com/TonPC64/vixel/releases/latest/download/vixel-linux-x86_64-musl.tar.gz | tar -xz
sudo install -m 755 vixel-linux-x86_64-musl/vixel /usr/local/bin/vixel
```

**Linux (`arm64` / AWS Graviton / Raspberry Pi):**
```bash
curl -fsSL https://github.com/TonPC64/vixel/releases/latest/download/vixel-linux-aarch64.tar.gz | tar -xz
sudo install -m 755 vixel-linux-aarch64/vixel /usr/local/bin/vixel
```

**macOS (Apple Silicon `aarch64` or Intel `x86_64`):**
```bash
# Apple Silicon (M1/M2/M3/M4)
curl -fsSL https://github.com/TonPC64/vixel/releases/latest/download/vixel-macos-aarch64.tar.gz | tar -xz
sudo install -m 755 vixel-macos-aarch64/vixel /usr/local/bin/vixel

# Intel Mac
curl -fsSL https://github.com/TonPC64/vixel/releases/latest/download/vixel-macos-x86_64.tar.gz | tar -xz
sudo install -m 755 vixel-macos-x86_64/vixel /usr/local/bin/vixel
```

**Windows (`x86_64` PowerShell):**
```powershell
Invoke-WebRequest -Uri "https://github.com/TonPC64/vixel/releases/latest/download/vixel-windows-x86_64.zip" -OutFile vixel.zip
Expand-Archive vixel.zip -DestinationPath .
.\vixel-windows-x86_64\vixel.exe doctor
```

---

### 2. Install from Git / Source

Requires Rust `1.85+` (and `nasm` on `x86_64` hosts for `rav1e` AVX2 assembly):

```bash
# Install directly from Git via Cargo
cargo install --git https://github.com/TonPC64/vixel.git --locked

# Or clone and build a native release binary
git clone https://github.com/TonPC64/vixel.git
cd vixel
cargo build --release
./target/release/vixel serve --port 8080
```

---

### 3. Docker (`linux/amd64` & `linux/arm64` Multi-Platform)

Official GHCR manifests include both **`linux/amd64`** (x86-64 AVX2) and **`linux/arm64`** (ARMv8 NEON / AWS Graviton / Apple Silicon):

```bash
# Docker automatically selects linux/amd64 or linux/arm64 for your host
docker run -d --name vixel \
  -p 8080:8080 \
  --cpus="2" --memory="512m" \
  -e VIXEL_HMAC_KEYS="my-primary-secret" \
  -e VIXEL_AUTO_WEBP="true" \
  ghcr.io/tonpc64/vixel:latest
```

Pin a specific version or target architecture explicitly:

```bash
# Pin release version
docker pull ghcr.io/tonpc64/vixel:0.1.0

# Force architecture explicitly if needed
docker pull --platform linux/amd64 ghcr.io/tonpc64/vixel:latest
docker pull --platform linux/arm64 ghcr.io/tonpc64/vixel:latest
```

Build and push your own multi-platform image with Docker Buildx:

```bash
docker buildx build \
  --platform linux/amd64,linux/arm64 \
  -t your-registry/vixel:custom \
  --push .
```

Or run the included Compose stack (with optional Redis L2 cache and MinIO S3 storage via `--profile full`):

```bash
docker compose up -d
```

---

## Architecture Highlights

- **Scaled IDCT Decode**: Downsizing JPEGs by `2x` or more decodes `1/2`, `1/4`, or `1/8` DCT blocks directly instead of allocating the full-resolution bitmap. Resizing a 12 MP (`4000x3000`) JPEG to `300x200` peaks at **1.82 MiB** live heap vs **46.88 MiB** in standard `RGBA8` pipelines (25.7x lower) and finishes in **24.1 ms** vs **109.4 ms** (4.54x faster).
- **Native Channel SIMD Pipeline**: Combines `jpeg-decoder` (scaled IDCT), `zune-jpeg` (1:1 AVX2/NEON decode), `fast_image_resize` (AVX2/SSE4.1/NEON Lanczos3 with premultiplied alpha), and `ravif` while keeping grayscale (`L8`) and opaque RGB (`Rgb8`) buffers compact without unnecessary `Rgba8` expansion.
- **Container Cgroup Auto-Tuning**: Reads `/sys/fs/cgroup/memory.max` and `cpu.max` on boot to size worker threads, L1 cache capacity, pre-fetch pipeline concurrency, and a byte-weighted pixel memory semaphore. Paired with `mimalloc` (`MIMALLOC_PURGE_DELAY=0`) and thread-local encode scratch arenas, `vixel` keeps resident memory flat under sustained load.
- **Zero-Copy Tiered Cache & Coalescing**: Byte-weighted `moka` L1 RAM cache (`bytes::Bytes`) backed by optional OpenDAL L2 storage (`disk`, `redis`, `s3`), with singleflight request deduplication on cold misses.
- **Default-Safe Fetching**: Connect-time DNS SSRF filter blocking loopback, RFC1918, link-local/IMDS (`169.254.169.254`), and IPv4-mapped IPv6 (`::ffff:127.0.0.1`) addresses; glob host allowlists; symlink-jailed local filesystem roots; constant-time HMAC-SHA256 URL verification with multi-key rotation; and header-first dimension bomb checks before pixel allocation.

---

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

---

## CLI

```bash
# Inspect detected CPU SIMD instructions, cgroup limits, and memory budgets
vixel doctor

# Single-file CLI processing
vixel process input.jpg -o output.webp --width 800 --height 600 --fit smart -q 82

# Built-in async HTTP load & latency benchmark tool
vixel bench --url "http://localhost:8080/px/unsafe/300x200/https://..." -c 64 -d 10
```

---

## Reproducing Benchmarks

```bash
cargo test --test heap_profile_test -- --nocapture
cargo bench --bench engine_bench
./benchmarks/run_shootout.sh
python3 ./benchmarks/generate_charts.py
```

## License

MIT © Chanwit Piromplad
