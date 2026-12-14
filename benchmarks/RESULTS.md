# Benchmark Results: `vixel` (`v0.11.0`) vs Rust & Go Image Servers

![Real-Photo Throughput Comparison](../docs/assets/bench-performance.svg)

![Memory Footprint & Container Size](../docs/assets/bench-memory.svg)

## Methodology

- The shootout ran on one GitHub Actions Linux `x86_64` runner with 4 vCPUs and cgroup v2 using `ghcr.io/tonpc64/vixel:latest` (`0.11.0`, 15.6 MB). [Benchmark run](https://github.com/TonPC64/vixel/actions/runs/49240194287)
- The benchmark harness pulls the peer servers' `latest` tags (`imgproxy`, `imaginary`, `truss`, `imageproxy`).
- The same 12 MP and 1080p JPEGs from `picsum.photos` were served by a local `nginx:alpine` container. Resize requests used the dimensions below and JPEG quality 82. Codec implementations can produce different output bytes at the same quality setting.
- Throughput counts completed 2xx responses per second. Latency percentiles use those responses. `—` indicates unavailable readings.
- Peak memory is the largest reading from cgroup v2 `memory.peak` and `docker stats`. Idle and post-load memory come from `docker stats`. Image size comes from `docker image inspect` / OCI layers.

---

## Workload 1: Cold 12 MP Camera Photo (`4000x3000` JPEG → `300x200` JPEG `q=82`, `c=8`, `--cpus=4 --memory=512m`, uncached)

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel (`v0.11.0`)** | Pure Rust (IDCT + SIMD) | 35.9 | 216.06 | 289.10 | 346.99 | 10.2 MB | **283.5 MB** | 126.9 MB | 0 | 15.6 MB |
| **imgproxy** | Go + C libvips | 32.8 | 242.51 | 299.06 | 330.96 | 13.1 MB | 510.3 MB | 482.0 MB | 0 | 98.7 MB |
| **truss** | Pure Rust (image crate) | 7.1 | 870.68 | 1986.95 | 3414.98 | 4.9 MB | 512.0 MB | 150.1 MB | 0 | 50.6 MB |
| **imaginary** | Go + C libvips | 2.0 | 534.86 | 1349.44 | 1621.25 | 6.6 MB | 512.0 MB | 0.0 MB | 369695 (OOMKilled) | 78.8 MB |
| **imageproxy** | Pure Go (imaging) | 0.3 | 17894.97 | 18040.42 | 18040.42 | 11.9 MB | 512.0 MB | 0.0 MB | 3 (OOMKilled) | 23.2 MB |

---

## Workload 2: Cold 1080p Camera Photo (`1920x1080` JPEG → `600x400` JPEG `q=82`, `c=8`, `--cpus=4 --memory=512m`, uncached)

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel (`v0.11.0`)** | Pure Rust (IDCT + SIMD) | 133.0 | 59.78 | 68.43 | 78.06 | 10.6 MB | **143.9 MB** | 112.8 MB | 0 | 15.6 MB |
| **imgproxy** | Go + C libvips | 126.3 | 62.01 | 86.46 | 101.33 | 12.6 MB | 165.0 MB | 154.0 MB | 0 | 98.7 MB |
| **imaginary** | Go + C libvips | 54.2 | 120.65 | 320.71 | 468.92 | 6.4 MB | 512.4 MB | 473.9 MB | 0 | 78.8 MB |
| **truss** | Pure Rust (image crate) | 43.9 | 186.72 | 253.01 | 274.91 | 4.7 MB | 246.0 MB | 245.5 MB | 0 | 50.6 MB |
| **imageproxy** | Pure Go (imaging) | 23.9 | 323.63 | 451.10 | 562.21 | 11.2 MB | 242.0 MB | 204.8 MB | 0 | 23.2 MB |

---

## Workload 3: Warm In-Memory Cache (`c=64`, `--cpus=4 --memory=512m`)

Tests the built-in memory caches of Vixel and imageproxy (`imgproxy` and `imaginary` are stateless by design and rely on an external CDN for response caching).

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel (`v0.11.0`)** | Pure Rust (L1 RAM Cache) | 40724.8 | 1.50 | 2.64 | 3.40 | 112.3 MB | 154.5 MB | 68.9 MB | 0 | 15.6 MB |
| **imageproxy** | Pure Go (RAM Cache) | 4109.1 | 11.06 | 38.14 | 105.65 | 10.9 MB | 154.2 MB | 45.2 MB | 0 | 23.2 MB |

---

## Workload 4: Tight 128 MiB Container Burst (`--cpus=4 --memory=128m --memory-swap=128m`, `c=16` × 12 MP JPEG)

Uncached 12 MP to 300×200 JPEG at quality 82 with swap disabled.

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel (`v0.11.0`)** | Pure Rust (IDCT + SIMD) | 16.8 | 953.17 | 972.80 | 976.42 | 9.9 MB | **127.5 MB** | 38.5 MB | 0 | 15.6 MB |
| **imgproxy** | Go + C libvips | 0.0 | 0.00 | 0.00 | 0.00 | 13.2 MB | 13.2 MB | 0.0 MB | 501348 (OOMKilled) | 98.7 MB |
| **imaginary** | Go + C libvips | 0.0 | 0.00 | 0.00 | 0.00 | 6.4 MB | 6.4 MB | 0.0 MB | 517296 (OOMKilled) | 78.8 MB |
| **truss** | Pure Rust (image crate) | 0.0 | 0.00 | 0.00 | 0.00 | 5.2 MB | 5.2 MB | 0.0 MB | 510219 (OOMKilled) | 50.6 MB |
| **imageproxy** | Pure Go (imaging) | 0.0 | 0.00 | 0.00 | 0.00 | 11.9 MB | 11.9 MB | 0.0 MB | 533856 (OOMKilled) | 23.2 MB |

The runner captured only idle memory for peers that were OOM-killed immediately upon burst. Error totals include failed connection attempts after container exit.

## Results at a glance

- Vixel `v0.11.0` led uncached throughput in every workload: **35.9 req/s** on 12 MP (**283.5 MB** peak under the 512 MB cap, **0 errors**) and **133.0 req/s** on 1080p (**143.9 MB** peak vs `imgproxy` at **126.3 req/s** / **165.0 MB**).
- Warm L1 cache throughput reached **40,724.8 req/s** (`1.50 ms` p50, `3.40 ms` p99).
- Under the strict **128 MiB** container limit (`c=16` × 12 MP), Vixel completed **16.8 req/s with zero errors** (`127.5 MB` peak), whereas all four peers were OOM-killed before completing a single request.
- Vixel's `v0.11.0` container image measured **15.6 MB** (including GCS, Azure Blob, and OTLP support), the smallest in the comparison.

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
image=ghcr.io/tonpc64/vixel:0.11.0
gh workflow run benchmark.yml -f "image=$image"

# Or run locally with Docker:
docker pull "$image"
VIXEL_BENCH_IMAGE="$image" ./benchmarks/run_shootout.sh
```
