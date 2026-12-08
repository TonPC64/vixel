# Benchmark Results: `vixel` (`v0.8.0`) vs Rust & Go Image Servers

![Real-Photo Throughput Comparison](../docs/assets/bench-performance.svg)

![Memory Footprint & Container Size](../docs/assets/bench-memory.svg)

## Methodology

- The shootout ran on one GitHub Actions Linux `x86_64` runner with 4 vCPUs and cgroup v2 using `ghcr.io/tonpc64/vixel:0.8.0` (Debian amd64). [Benchmark run](https://github.com/TonPC64/vixel/actions/runs/48011738223) · [Release build](https://github.com/TonPC64/vixel/actions/runs/48008824989)
- The benchmark harness pulls the peer servers' `latest` tags (`imgproxy`, `imaginary`, `truss`, `imageproxy`).
- The same 12 MP and 1080p JPEGs from `picsum.photos` were served by a local `nginx:alpine` container. Resize requests used the dimensions below and JPEG quality 82. Codec implementations can produce different output bytes at the same quality setting.
- Throughput counts completed 2xx responses per second. Latency percentiles use those responses. `—` indicates unavailable readings.
- Peak memory is the largest reading from cgroup v2 `memory.peak` and `docker stats`. Idle and post-load memory come from `docker stats`. Image size comes from `docker image inspect` / OCI layers.

---

## Workload 1: Cold 12 MP Camera Photo (`4000x3000` JPEG → `300x200` JPEG `q=82`, `c=8`, `--cpus=4 --memory=512m`, uncached)

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel (`v0.8.0`)** | Pure Rust (IDCT + SIMD) | 31.4 | 248.12 | 310.26 | 371.21 | 12.4 MB | **282.1 MB** | 123.6 MB | 0 | 19.5 MB |
| **imgproxy** | Go + C libvips | 23.0 | 336.01 | 480.51 | 512.35 | 15.8 MB | 506.5 MB | 391.9 MB | 0 | 85.0 MB |
| **truss** | Pure Rust (image crate) | 6.3 | 1143.94 | 1879.66 | 2322.97 | 4.6 MB | 512.0 MB | 165.6 MB | 0 | 50.6 MB |
| **imaginary** | Go + C libvips | 2.4 | 546.13 | 2814.24 | 2942.47 | 6.3 MB | 512.0 MB | 0.0 MB | 133559 (OOMKilled) | 78.8 MB |
| **imageproxy** | Pure Go (imaging) | 0.1 | 18898.60 | 22148.11 | 22148.11 | 11.5 MB | 512.0 MB | 511.8 MB | 5 | 23.2 MB |

---

## Workload 2: Cold 1080p Camera Photo (`1920x1080` JPEG → `600x400` JPEG `q=82`, `c=8`, `--cpus=4 --memory=512m`, uncached)

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel (`v0.8.0`)** | Pure Rust (IDCT + SIMD) | 109.9 | 72.17 | 81.47 | 91.63 | 9.6 MB | 157.0 MB | 118.3 MB | 0 | 19.5 MB |
| **imgproxy** | Go + C libvips | 99.8 | 79.08 | 108.45 | 122.38 | 15.4 MB | 152.6 MB | 148.8 MB | 0 | 85.0 MB |
| **imaginary** | Go + C libvips | 36.6 | 172.67 | 548.37 | 761.80 | 6.2 MB | 512.3 MB | 505.1 MB | 0 | 78.8 MB |
| **truss** | Pure Rust (image crate) | 35.1 | 228.17 | 304.12 | 334.69 | 4.9 MB | 226.2 MB | 225.2 MB | 0 | 50.6 MB |
| **imageproxy** | Pure Go (imaging) | 20.8 | 379.39 | 467.51 | 497.99 | 11.6 MB | 247.1 MB | 139.4 MB | 0 | 23.2 MB |

---

## Workload 3: Warm In-Memory Cache (`c=64`, `--cpus=4 --memory=512m`)

Tests the built-in memory caches of Vixel and imageproxy (`imgproxy` and `imaginary` are stateless by design and rely on an external CDN for response caching).

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel (`v0.8.0`)** | Pure Rust (L1 RAM Cache) | 24075.7 | 2.54 | 4.50 | 5.76 | 118.3 MB | 157.0 MB | 75.2 MB | 0 | 19.5 MB |
| **imageproxy** | Pure Go (RAM Cache) | 3349.5 | 15.47 | 46.01 | 63.13 | 11.3 MB | 154.8 MB | 40.0 MB | 0 | 23.2 MB |

---

## Workload 4: Tight 128 MiB Container Burst (`--cpus=4 --memory=128m --memory-swap=128m`, `c=16` × 12 MP JPEG)

Uncached 12 MP to 300×200 JPEG at quality 82 with swap disabled.

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel (`v0.8.0`)** | Pure Rust (IDCT + SIMD) | 14.5 | 1095.31 | 1128.82 | 1227.94 | 9.6 MB | **127.5 MB** | 48.2 MB | 0 | 19.5 MB |
| **imgproxy** | Go + C libvips | 0.0 | 0.00 | 0.00 | 0.00 | 15.8 MB | 15.8 MB | 0.0 MB | 357943 (OOMKilled) | 85.0 MB |
| **imaginary** | Go + C libvips | 0.0 | 0.00 | 0.00 | 0.00 | 6.5 MB | 6.5 MB | 0.0 MB | 357007 (OOMKilled) | 78.8 MB |
| **truss** | Pure Rust (image crate) | 0.0 | 0.00 | 0.00 | 0.00 | 5.0 MB | 5.0 MB | 0.0 MB | 343546 (OOMKilled) | 50.6 MB |
| **imageproxy** | Pure Go (imaging) | 0.0 | 0.00 | 0.00 | 0.00 | 11.6 MB | 11.6 MB | 0.0 MB | 356032 (OOMKilled) | 23.2 MB |

The runner captured only idle memory for peers that were OOM-killed immediately upon burst. Error totals include failed connection attempts after container exit.

## Results at a glance

- Vixel `v0.8.0` led uncached throughput in every workload: **31.4 req/s** on 12 MP (**282.1 MB** peak under the 512 MB cap, **0 errors**) and **109.9 req/s** on 1080p (vs `imgproxy` at **23.0** and **99.8 req/s**).
- Warm L1 cache throughput reached **24,075.7 req/s** (`2.54 ms` p50, `5.76 ms` p99).
- Under the strict **128 MiB** container limit (`c=16` × 12 MP), Vixel completed **14.5 req/s with zero errors** (`127.5 MB` peak), whereas all four peers were OOM-killed before completing a single request.
- Vixel's `v0.8.0` Debian Distroless image measured **19.5 MB**, the smallest in the comparison.

---

## Criterion Single-Core Engine & `dhat` Live-Heap Microbenchmark

These measurements are from `cargo bench --bench engine_bench` and `cargo test --test heap_profile_test`.

| Workload / Pipeline | Single-Core Latency | Peak Live Heap (`dhat`) | Notes |
| :--- | ---: | ---: | :--- |
| **`vixel` JPEG (`4000x3000` 12 MP → `300x200`, `1/8` IDCT + SIMD)** | **22.73 ms** | **1.82 MiB** | Decodes scaled DCT blocks directly; keeps 3-byte `Rgb8` |
| Standard Pure-Rust (`image::DynamicImage` + `Lanczos3`) | 104.33 ms | 46.88 MiB | Materializes full `4000x3000` `RGBA8` bitmap before resize |
| **`vixel` Streaming PNG (`6000x4000` 24 MP RGBA → `400x300` JPEG, `v0.7.0+`)** | — | **3.29 MiB** | Row-by-row scanline decode + Lanczos3 ring buffer (vs ~91.6 MiB raw) |
| **`vixel` Streaming Animation (`100× 256x256` GIF → `128x128` WebP, `v0.7.0+`)** | — | **1.44 MiB** | $O(\text{single frame})$ canvas + reuse (vs ~25 MiB if 100 frames buffered) |

---

## Reproduce

```bash
# Run on GitHub Actions (4-vCPU Linux x86_64):
image=ghcr.io/tonpc64/vixel@sha256:c4d841a8baa57287f11d0d6d83c8d738cedaf720db451ce3c76de4ede0ba8507
gh workflow run benchmark.yml -f "image=$image"

# Or run locally with Docker:
docker pull "$image"
VIXEL_BENCH_IMAGE="$image" ./benchmarks/run_shootout.sh
```
