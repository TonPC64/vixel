# Benchmark Results: `vixel` (`v0.7.0`) vs Rust & Go Image Servers

![Real-Photo Throughput Comparison](../docs/assets/bench-performance.svg)

![Memory Footprint & Container Size](../docs/assets/bench-memory.svg)

## Methodology

- The shootout ran on one GitHub Actions Linux `x86_64` runner with 4 vCPUs and cgroup v2 using `ghcr.io/tonpc64/vixel:0.7.0` (Debian amd64). [Benchmark run](https://github.com/TonPC64/vixel/actions/runs/47989299846) · [Release build](https://github.com/TonPC64/vixel/actions/runs/47982520263)
- The benchmark harness pulls the peer servers' `latest` tags (`imgproxy`, `imaginary`, `truss`, `imageproxy`).
- The same 12 MP and 1080p JPEGs from `picsum.photos` were served by a local `nginx:alpine` container. Resize requests used the dimensions below and JPEG quality 82. Codec implementations can produce different output bytes at the same quality setting.
- Throughput counts completed 2xx responses per second. Latency percentiles use those responses. `—` indicates unavailable readings.
- Peak memory is the largest reading from cgroup v2 `memory.peak` and `docker stats`. Idle and post-load memory come from `docker stats`. Image size comes from `docker image inspect` / OCI layers.

---

## Workload 1: Cold 12 MP Camera Photo (`4000x3000` JPEG → `300x200` JPEG `q=82`, `c=8`, `--cpus=4 --memory=512m`, uncached)

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel (`v0.7.0`)** | Pure Rust (IDCT + SIMD) | 35.9 | 216.18 | 294.27 | 362.32 | 12.1 MB | **292.6 MB** | 139.9 MB | 0 | 19.2 MB |
| **imgproxy** | Go + C libvips | 32.6 | 248.35 | 293.06 | 327.12 | 15.8 MB | 509.6 MB | 489.5 MB | 0 | 85.0 MB |
| **truss** | Pure Rust (image crate) | 7.9 | 962.99 | 1762.19 | 2090.47 | 4.7 MB | 512.0 MB | 99.2 MB | 0 | 50.6 MB |
| **imaginary** | Go + C libvips | 2.4 | 405.09 | 2052.15 | 2109.45 | 6.6 MB | 511.9 MB | 0.0 MB | 397898 (OOMKilled) | 78.8 MB |
| **imageproxy** | Pure Go (imaging) | 0.3 | 18154.11 | 20760.20 | 20760.20 | 11.6 MB | 512.0 MB | 0.0 MB | 3 (OOMKilled) | 23.2 MB |

---

## Workload 2: Cold 1080p Camera Photo (`1920x1080` JPEG → `600x400` JPEG `q=82`, `c=8`, `--cpus=4 --memory=512m`, uncached)

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel (`v0.7.0`)** | Pure Rust (IDCT + SIMD) | 130.3 | 60.45 | 74.91 | 88.13 | 9.8 MB | 159.4 MB | 119.3 MB | 0 | 19.2 MB |
| **imgproxy** | Go + C libvips | 126.1 | 62.81 | 86.00 | 97.82 | 15.4 MB | 157.6 MB | 146.4 MB | 0 | 85.0 MB |
| **truss** | Pure Rust (image crate) | 44.1 | 182.90 | 249.06 | 280.43 | 4.9 MB | 226.3 MB | 225.8 MB | 0 | 50.6 MB |
| **imaginary** | Go + C libvips | 32.2 | 177.70 | 627.35 | 900.35 | 6.7 MB | 512.6 MB | 499.3 MB | 0 | 78.8 MB |
| **imageproxy** | Pure Go (imaging) | 25.7 | 308.05 | 395.00 | 427.97 | 11.1 MB | 252.2 MB | 130.6 MB | 0 | 23.2 MB |

---

## Workload 3: Warm In-Memory Cache (`c=64`, `--cpus=4 --memory=512m`)

Tests the built-in memory caches of Vixel and imageproxy (`imgproxy` and `imaginary` are stateless by design and rely on an external CDN for response caching).

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel (`v0.7.0`)** | Pure Rust (L1 RAM Cache) | 40414.7 | 1.52 | 2.65 | 3.35 | 119.1 MB | 159.4 MB | 82.2 MB | 0 | 19.2 MB |
| **imageproxy** | Pure Go (RAM Cache) | 4050.6 | 11.11 | 38.67 | 101.85 | 10.9 MB | 158.1 MB | 53.1 MB | 0 | 23.2 MB |

---

## Workload 4: Tight 128 MiB Container Burst (`--cpus=4 --memory=128m --memory-swap=128m`, `c=16` × 12 MP JPEG)

Uncached 12 MP to 300×200 JPEG at quality 82 with swap disabled.

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel (`v0.7.0`)** | Pure Rust (IDCT + SIMD) | 17.4 | 916.17 | 937.63 | 1025.28 | 9.5 MB | **127.8 MB** | 47.6 MB | 0 | 19.2 MB |
| **imgproxy** | Go + C libvips | 0.0 | 0.00 | 0.00 | 0.00 | 15.2 MB | 15.2 MB | 0.0 MB | 501922 (OOMKilled) | 85.0 MB |
| **imaginary** | Go + C libvips | 0.0 | 0.00 | 0.00 | 0.00 | 6.8 MB | 6.8 MB | 0.0 MB | 521566 (OOMKilled) | 78.8 MB |
| **truss** | Pure Rust (image crate) | 0.0 | 0.00 | 0.00 | 0.00 | 5.0 MB | 5.0 MB | 0.0 MB | 503949 (OOMKilled) | 50.6 MB |
| **imageproxy** | Pure Go (imaging) | 0.0 | 0.00 | 0.00 | 0.00 | 11.7 MB | 11.7 MB | 0.0 MB | 523411 (OOMKilled) | 23.2 MB |

The runner captured only idle memory for peers that were OOM-killed immediately upon burst. Error totals include failed connection attempts after container exit.

## Results at a glance

- Vixel `v0.7.0` led uncached throughput in every workload: **35.9 req/s** on 12 MP (**292.6 MB** peak under the 512 MB cap, **0 errors**) and **130.3 req/s** on 1080p (vs `imgproxy` at **32.6** and **126.1 req/s**).
- Warm L1 cache throughput reached **40,414.7 req/s** (`1.52 ms` p50, `3.35 ms` p99).
- Under the strict **128 MiB** container limit (`c=16` × 12 MP), Vixel completed **17.4 req/s with zero errors** (`127.8 MB` peak), whereas all four peers were OOM-killed before completing a single request.
- Vixel's `v0.7.0` Debian Distroless image measured **19.2 MB**, the smallest in the comparison.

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
