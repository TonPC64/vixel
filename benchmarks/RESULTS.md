# Benchmark Results: `vixel` (`v0.9.0`) vs Rust & Go Image Servers

![Real-Photo Throughput Comparison](../docs/assets/bench-performance.svg)

![Memory Footprint & Container Size](../docs/assets/bench-memory.svg)

## Methodology

- The shootout ran on one GitHub Actions Linux `x86_64` runner with 4 vCPUs and cgroup v2 using `ghcr.io/tonpc64/vixel:latest` (Alpine amd64 built from `4313c40`). [Benchmark run](https://github.com/TonPC64/vixel/actions/runs/48214609111) · [Main build](https://github.com/TonPC64/vixel/actions/runs/4811043511)
- The benchmark harness pulls the peer servers' `latest` tags (`imgproxy`, `imaginary`, `truss`, `imageproxy`).
- The same 12 MP and 1080p JPEGs from `picsum.photos` were served by a local `nginx:alpine` container. Resize requests used the dimensions below and JPEG quality 82. Codec implementations can produce different output bytes at the same quality setting.
- Throughput counts completed 2xx responses per second. Latency percentiles use those responses. `—` indicates unavailable readings.
- Peak memory is the largest reading from cgroup v2 `memory.peak` and `docker stats`. Idle and post-load memory come from `docker stats`. Image size comes from `docker image inspect` / OCI layers.

---

## Workload 1: Cold 12 MP Camera Photo (`4000x3000` JPEG → `300x200` JPEG `q=82`, `c=8`, `--cpus=4 --memory=512m`, uncached)

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel (`v0.9.0`)** | Pure Rust (IDCT + SIMD) | 30.2 | 262.98 | 286.10 | 366.58 | 9.8 MB | **279.1 MB** | 123.6 MB | 0 | 15.0 MB |
| **imgproxy** | Go + C libvips | 22.8 | 340.46 | 471.35 | 517.04 | 15.8 MB | 509.3 MB | 370.5 MB | 0 | 85.0 MB |
| **truss** | Pure Rust (image crate) | 6.6 | 1100.98 | 1609.16 | 2148.70 | 5.1 MB | 512.0 MB | 164.6 MB | 0 | 50.6 MB |
| **imaginary** | Go + C libvips | 2.5 | 983.19 | 2785.26 | 2787.76 | 6.3 MB | 512.0 MB | 0.0 MB | 167457 (OOMKilled) | 78.8 MB |
| **imageproxy** | Pure Go (imaging) | 0.1 | 12697.74 | 16262.29 | 16262.29 | 11.3 MB | 512.0 MB | 0.0 MB | 5 (OOMKilled) | 23.2 MB |

---

## Workload 2: Cold 1080p Camera Photo (`1920x1080` JPEG → `600x400` JPEG `q=82`, `c=8`, `--cpus=4 --memory=512m`, uncached)

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel (`v0.9.0`)** | Pure Rust (IDCT + SIMD) | 106.5 | 74.57 | 84.02 | 98.94 | 9.5 MB | **156.7 MB** | 114.9 MB | 0 | 15.0 MB |
| **imgproxy** | Go + C libvips | 98.1 | 81.02 | 108.10 | 121.58 | 15.3 MB | 154.1 MB | 124.1 MB | 0 | 85.0 MB |
| **imaginary** | Go + C libvips | 45.6 | 125.43 | 440.31 | 660.71 | 6.6 MB | 512.3 MB | 496.7 MB | 0 | 78.8 MB |
| **truss** | Pure Rust (image crate) | 35.5 | 228.85 | 304.70 | 323.18 | 4.7 MB | 226.1 MB | 225.6 MB | 0 | 50.6 MB |
| **imageproxy** | Pure Go (imaging) | 20.7 | 381.04 | 477.81 | 491.08 | 11.8 MB | 230.5 MB | 163.0 MB | 0 | 23.2 MB |

---

## Workload 3: Warm In-Memory Cache (`c=64`, `--cpus=4 --memory=512m`)

Tests the built-in memory caches of Vixel and imageproxy (`imgproxy` and `imaginary` are stateless by design and rely on an external CDN for response caching).

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel (`v0.9.0`)** | Pure Rust (L1 RAM Cache) | 23356.4 | 2.61 | 4.69 | 6.00 | 114.8 MB | 156.7 MB | 68.2 MB | 0 | 15.0 MB |
| **imageproxy** | Pure Go (RAM Cache) | 3343.7 | 15.48 | 46.90 | 63.46 | 11.2 MB | 157.0 MB | 39.8 MB | 0 | 23.2 MB |

---

## Workload 4: Tight 128 MiB Container Burst (`--cpus=4 --memory=128m --memory-swap=128m`, `c=16` × 12 MP JPEG)

Uncached 12 MP to 300×200 JPEG at quality 82 with swap disabled.

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel (`v0.9.0`)** | Pure Rust (IDCT + SIMD) | 14.1 | 1130.93 | 1145.34 | 1276.79 | 9.8 MB | **128.0 MB** | 38.1 MB | 0 | 15.0 MB |
| **imgproxy** | Go + C libvips | 0.0 | 0.00 | 0.00 | 0.00 | 15.4 MB | 15.4 MB | 0.0 MB | 346827 (OOMKilled) | 85.0 MB |
| **imaginary** | Go + C libvips | 0.0 | 0.00 | 0.00 | 0.00 | 6.2 MB | 6.2 MB | 0.0 MB | 346333 (OOMKilled) | 78.8 MB |
| **truss** | Pure Rust (image crate) | 0.0 | 0.00 | 0.00 | 0.00 | 4.8 MB | 4.8 MB | 0.0 MB | 335793 (OOMKilled) | 50.6 MB |
| **imageproxy** | Pure Go (imaging) | 0.0 | 0.00 | 0.00 | 0.00 | 11.4 MB | 11.4 MB | 0.0 MB | 347263 (OOMKilled) | 23.2 MB |

The runner captured only idle memory for peers that were OOM-killed immediately upon burst. Error totals include failed connection attempts after container exit.

## Results at a glance

- Vixel `v0.9.0` led uncached throughput in every workload: **30.2 req/s** on 12 MP (**279.1 MB** peak under the 512 MB cap, **0 errors**) and **106.5 req/s** on 1080p (vs `imgproxy` at **22.8** and **98.1 req/s**).
- Warm L1 cache throughput reached **23,356.4 req/s** (`2.61 ms` p50, `6.00 ms` p99).
- Under the strict **128 MiB** container limit (`c=16` × 12 MP), Vixel completed **14.1 req/s with zero errors** (`128.0 MB` peak), whereas all four peers were OOM-killed before completing a single request.
- Vixel's `v0.9.0` Alpine image measured **15.0 MB**, the smallest in the comparison even with GCS and Azure Blob backends enabled.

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
image=ghcr.io/tonpc64/vixel:latest
gh workflow run benchmark.yml -f "image=$image"

# Or run locally with Docker:
docker pull "$image"
VIXEL_BENCH_IMAGE="$image" ./benchmarks/run_shootout.sh
```
