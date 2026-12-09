# Benchmark Results: `vixel` (`v0.10.0`) vs Rust & Go Image Servers

![Real-Photo Throughput Comparison](../docs/assets/bench-performance.svg)

![Memory Footprint & Container Size](../docs/assets/bench-memory.svg)

## Methodology

- The shootout ran on one GitHub Actions Linux `x86_64` runner with 4 vCPUs and cgroup v2 using `ghcr.io/tonpc64/vixel:0.10.0` (20.2 MB). [Benchmark run](https://github.com/TonPC64/vixel/actions/runs/48273043120) · [Release build](https://github.com/TonPC64/vixel/actions/runs/48262130166)
- The benchmark harness pulls the peer servers' `latest` tags (`imgproxy`, `imaginary`, `truss`, `imageproxy`).
- The same 12 MP and 1080p JPEGs from `picsum.photos` were served by a local `nginx:alpine` container. Resize requests used the dimensions below and JPEG quality 82. Codec implementations can produce different output bytes at the same quality setting.
- Throughput counts completed 2xx responses per second. Latency percentiles use those responses. `—` indicates unavailable readings.
- Peak memory is the largest reading from cgroup v2 `memory.peak` and `docker stats`. Idle and post-load memory come from `docker stats`. Image size comes from `docker image inspect` / OCI layers.

---

## Workload 1: Cold 12 MP Camera Photo (`4000x3000` JPEG → `300x200` JPEG `q=82`, `c=8`, `--cpus=4 --memory=512m`, uncached)

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel (`v0.10.0`)** | Pure Rust (IDCT + SIMD) | 30.9 | 257.86 | 272.12 | 288.19 | 12.5 MB | **287.0 MB** | 125.5 MB | 0 | 20.2 MB |
| **imgproxy** | Go + C libvips | 23.3 | 336.93 | 460.39 | 498.07 | 15.2 MB | 481.0 MB | 479.0 MB | 0 | 85.0 MB |
| **truss** | Pure Rust (image crate) | 6.5 | 1165.88 | 1916.41 | 2212.48 | 4.7 MB | 512.0 MB | 281.2 MB | 0 | 50.6 MB |
| **imaginary** | Go + C libvips | 2.5 | 1144.41 | 3261.16 | 3263.13 | 6.8 MB | 512.0 MB | 0.0 MB | 150942 (OOMKilled) | 78.8 MB |
| **imageproxy** | Pure Go (imaging) | 0.2 | 19583.15 | 22352.96 | 22352.96 | 11.9 MB | 512.0 MB | 0.0 MB | 3 (OOMKilled) | 23.2 MB |

---

## Workload 2: Cold 1080p Camera Photo (`1920x1080` JPEG → `600x400` JPEG `q=82`, `c=8`, `--cpus=4 --memory=512m`, uncached)

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel (`v0.10.0`)** | Pure Rust (IDCT + SIMD) | 108.0 | 73.59 | 81.39 | 93.09 | 9.9 MB | **151.3 MB** | 107.8 MB | 0 | 20.2 MB |
| **imgproxy** | Go + C libvips | 99.7 | 79.06 | 106.94 | 118.18 | 15.5 MB | 156.2 MB | 138.6 MB | 0 | 85.0 MB |
| **imaginary** | Go + C libvips | 39.3 | 151.28 | 537.51 | 657.84 | 6.2 MB | 512.3 MB | 500.6 MB | 0 | 78.8 MB |
| **truss** | Pure Rust (image crate) | 35.8 | 225.02 | 302.18 | 327.78 | 4.7 MB | 206.6 MB | 205.8 MB | 0 | 50.6 MB |
| **imageproxy** | Pure Go (imaging) | 20.8 | 375.05 | 484.94 | 503.04 | 11.1 MB | 235.1 MB | 182.1 MB | 0 | 23.2 MB |

---

## Workload 3: Warm In-Memory Cache (`c=64`, `--cpus=4 --memory=512m`)

Tests the built-in memory caches of Vixel and imageproxy (`imgproxy` and `imaginary` are stateless by design and rely on an external CDN for response caching).

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel (`v0.10.0`)** | Pure Rust (L1 RAM Cache) | 24091.3 | 2.52 | 4.57 | 5.78 | 107.3 MB | 151.3 MB | 66.8 MB | 0 | 20.2 MB |
| **imageproxy** | Pure Go (RAM Cache) | 3520.7 | 14.83 | 43.52 | 59.64 | 11.3 MB | 154.6 MB | 39.8 MB | 0 | 23.2 MB |

---

## Workload 4: Tight 128 MiB Container Burst (`--cpus=4 --memory=128m --memory-swap=128m`, `c=16` × 12 MP JPEG)

Uncached 12 MP to 300×200 JPEG at quality 82 with swap disabled.

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel (`v0.10.0`)** | Pure Rust (IDCT + SIMD) | 14.8 | 1080.24 | 1099.39 | 1105.05 | 9.9 MB | **127.6 MB** | 52.1 MB | 0 | 20.2 MB |
| **imgproxy** | Go + C libvips | 0.0 | 0.00 | 0.00 | 0.00 | 15.1 MB | 15.1 MB | 0.0 MB | 358341 (OOMKilled) | 85.0 MB |
| **imaginary** | Go + C libvips | 0.0 | 0.00 | 0.00 | 0.00 | 6.3 MB | 6.3 MB | 0.0 MB | 354940 (OOMKilled) | 78.8 MB |
| **truss** | Pure Rust (image crate) | 0.0 | 0.00 | 0.00 | 0.00 | 5.0 MB | 5.0 MB | 0.0 MB | 346787 (OOMKilled) | 50.6 MB |
| **imageproxy** | Pure Go (imaging) | 0.0 | 0.00 | 0.00 | 0.00 | 11.2 MB | 11.2 MB | 0.0 MB | 357463 (OOMKilled) | 23.2 MB |

The runner captured only idle memory for peers that were OOM-killed immediately upon burst. Error totals include failed connection attempts after container exit.

## Results at a glance

- Vixel `v0.10.0` led uncached throughput in every workload: **30.9 req/s** on 12 MP (**287.0 MB** peak under the 512 MB cap, **0 errors**) and **108.0 req/s** on 1080p (**151.3 MB** peak vs `imgproxy` at **99.7 req/s** / **156.2 MB**).
- Warm L1 cache throughput reached **24,091.3 req/s** (`2.52 ms` p50, `5.78 ms` p99).
- Under the strict **128 MiB** container limit (`c=16` × 12 MP), Vixel completed **14.8 req/s with zero errors** (`127.6 MB` peak), whereas all four peers were OOM-killed before completing a single request.
- Vixel's `v0.10.0` container image measured **20.2 MB** (including GCS, Azure Blob, and OTLP support), the smallest in the comparison.

---

## Criterion Single-Core Engine & `dhat` Live-Heap Microbenchmark

These measurements are from `cargo bench --bench engine_bench` and `cargo test --test heap_profile_test`.

| Workload / Pipeline | Single-Core Latency | Peak Live Heap (`dhat`) | Notes |
| :--- | ---: | ---: | :--- |
| **`vixel` JPEG (`4000x3000` 12 MP → `300x200`, `1/8` IDCT + SIMD)** | **24.33 ms** | **1.82 MiB** | Decodes scaled DCT blocks directly; keeps 3-byte `Rgb8` |
| Standard Pure-Rust (`image::DynamicImage` + `Lanczos3`) | 112.10 ms | 46.88 MiB | Materializes full `4000x3000` `RGBA8` bitmap before resize |
| **`vixel` Streaming PNG (`6000x4000` 24 MP RGBA → `400x300` JPEG, `v0.7.0+`)** | — | **3.29 MiB** | Row-by-row scanline decode + Lanczos3 ring buffer (vs ~91.6 MiB raw) |
| **`vixel` Streaming Animation (`100× 256x256` GIF → `128x128` WebP, `v0.7.0+`)** | — | **1.44 MiB** | $O(\text{single frame})$ canvas + reuse (vs ~25 MiB if 100 frames buffered) |

---

## Reproduce

```bash
# Run on GitHub Actions (4-vCPU Linux x86_64):
image=ghcr.io/tonpc64/vixel:0.10.0
gh workflow run benchmark.yml -f "image=$image"

# Or run locally with Docker:
docker pull "$image"
VIXEL_BENCH_IMAGE="$image" ./benchmarks/run_shootout.sh
```
