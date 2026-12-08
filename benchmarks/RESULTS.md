# Benchmark Results: `vixel` (`v0.6.0`) vs Rust & Go Image Servers

![Real-Photo Throughput Comparison](../docs/assets/bench-performance.svg)

![Memory Footprint & Container Size](../docs/assets/bench-memory.svg)

## Methodology

- The shootout ran on one GitHub Actions Linux `x86_64` runner with 4 vCPUs and cgroup v2. Vixel used the `v0.6.0` Debian amd64 image built from `99c04d2`. [Benchmark run](https://github.com/TonPC64/vixel/actions/runs/47387193430) · [Release build](https://github.com/TonPC64/vixel/actions/runs/47346300574)
- Vixel image `ghcr.io/tonpc64/vixel@sha256:c4d841a8baa57287f11d0d6d83c8d738cedaf720db451ce3c76de4ede0ba8507` (`v0.6.0` Debian; `v0.6.0-alpine` is 12.8 MiB compressed). The benchmark harness pulls the peer servers' `latest` tags.
- The same 12 MP and 1080p JPEGs from `picsum.photos` were served by a local `nginx:alpine` container. Resize requests used the dimensions below and JPEG quality 82. Codec implementations can produce different output bytes at the same quality setting.
- Throughput counts completed 2xx responses per second. Latency percentiles use those responses. `—` indicates unavailable readings.
- Peak memory is the largest reading from cgroup v2 `memory.peak` and `docker stats`. Idle and post-load memory come from `docker stats`. If a container is OOM-killed immediately upon burst, cgroup teardown can leave only idle/pre-kill samples (`—` shown when only idle RSS was captured prior to OOM teardown). Image size comes from `docker image inspect` / OCI layers.

---

## Workload 1: Cold 12 MP Camera Photo (`4000x3000` JPEG → `300x200` JPEG `q=82`, `c=8`, `--cpus=4 --memory=512m`, uncached)

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | 2xx | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel (`v0.6.0`)** | Pure Rust (IDCT + SIMD) | 37.6 | 207.73 | 305.40 | 323.76 | 12.2 MiB | 273.9 MiB | 115.0 MiB | 307 | 0 | 17.4 MiB |
| **imgproxy** | Go + C libvips | 16.7 | 245.21 | 314.25 | 332.36 | 15.4 MiB | 491.5 MiB | — | 134 | 559119 (OOMKilled) | 85.0 MiB |
| **imaginary** | Go + C libvips | 0.4 | 142.71 | 215.11 | 215.11 | 6.5 MiB | — | — | 3 | 1137046 (OOMKilled) | 78.8 MiB |
| **truss** | Pure Rust (image crate) | 0.0 | — | — | — | 5.1 MiB | — | — | 0 | 1127569 (OOMKilled) | 50.6 MiB |
| **imageproxy** | Pure Go (imaging) | 0.0 | — | — | — | 11.1 MiB | — | — | 0 | 1193251 (OOMKilled) | 23.2 MiB |

---

## Workload 2: Cold 1080p Camera Photo (`1920x1080` JPEG → `600x400` JPEG `q=82`, `c=8`, `--cpus=4 --memory=512m`, uncached)

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | 2xx | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel (`v0.6.0`)** | Pure Rust (IDCT + SIMD) | 150.2 | 52.96 | 58.10 | 65.38 | 10.0 MiB | 164.4 MiB | 125.0 MiB | 1209 | 0 | 17.4 MiB |
| **imgproxy** | Go + C libvips | 125.4 | 61.91 | 91.00 | 103.65 | 15.2 MiB | 153.1 MiB | 141.8 MiB | 1010 | 0 | 85.0 MiB |
| **truss** | Pure Rust (image crate) | 43.4 | 181.99 | 262.02 | 341.90 | 4.9 MiB | 226.3 MiB | 225.8 MiB | 352 | 0 | 50.6 MiB |
| **imageproxy** | Pure Go (imaging) | 27.2 | 283.69 | 401.19 | 484.85 | 11.5 MiB | 260.6 MiB | 171.6 MiB | 223 | 0 | 23.2 MiB |
| **imaginary** | Go + C libvips | 11.0 | 75.28 | 109.25 | 119.89 | 6.7 MiB | — | — | 88 | 1047670 (OOMKilled) | 78.8 MiB |

---

## Workload 3: Warm In-Memory Cache (`c=64`, `--cpus=4 --memory=512m`)

Tests the built-in memory caches of Vixel and imageproxy (`imgproxy` and `imaginary` are stateless by design and rely on an external CDN for response caching).

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | 2xx | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel (`v0.6.0`)** | Pure Rust (L1 RAM Cache) | 57047.1 | 1.08 | 1.84 | 2.26 | 124.9 MiB | 164.5 MiB | 80.1 MiB | 342398 | 0 | 17.4 MiB |
| **imageproxy** | Pure Go (RAM Cache) | 4641.1 | 9.07 | 35.25 | 108.69 | 11.4 MiB | 155.1 MiB | 45.1 MiB | 27981 | 0 | 23.2 MiB |

---

## Workload 4: Tight 128 MiB Container Burst (`--cpus=4 --memory=128m --memory-swap=128m`, `c=16` × 12 MP JPEG)

Uncached 12 MP to 300×200 JPEG at quality 82 with swap disabled.

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | 2xx | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel (`v0.6.0`)** | Pure Rust (IDCT + SIMD) | 19.5 | 816.97 | 838.68 | 845.83 | 9.5 MiB | 128.0 MiB | 29.4 MiB | 132 | 0 | 17.4 MiB |
| **imgproxy** | Go + C libvips | 0.0 | — | — | — | 15.3 MiB | — | — | 0 | 815440 (OOMKilled) | 85.0 MiB |
| **imaginary** | Go + C libvips | 0.0 | — | — | — | 6.3 MiB | — | — | 0 | 860842 (OOMKilled) | 78.8 MiB |
| **truss** | Pure Rust (image crate) | 0.0 | — | — | — | 5.0 MiB | — | — | 0 | 846686 (OOMKilled) | 50.6 MiB |
| **imageproxy** | Pure Go (imaging) | 0.0 | — | — | — | 11.2 MiB | — | — | 0 | 878273 (OOMKilled) | 23.2 MiB |

The runner captured only idle memory for peers that were OOM-killed immediately upon burst. Error totals include failed connection attempts after container exit.

## Results at a glance

- Vixel `v0.6.0` led uncached throughput in every workload: **37.6 req/s** on 12 MP (the only server to complete the 12 MP `c=8` run with **0 errors**, peaking at **273.9 MiB** under the 512 MiB cap) and **150.2 req/s** on 1080p (**20% higher** than `imgproxy` at 125.4 req/s).
- Warm L1 cache throughput reached **57,047.1 req/s** (`1.08 ms` p50, `2.26 ms` p99).
- Under the strict **128 MiB** container limit (`c=16` × 12 MP), Vixel completed **132 requests with zero errors** (`19.5 req/s`), whereas all four peers were OOM-killed before completing a single request.
- Vixel's `v0.6.0` image measured **17.4 MiB** on Debian Distroless (**12.8 MiB** compressed on Alpine), the smallest in the comparison.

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
