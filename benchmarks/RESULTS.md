# Benchmark Results: `vixel` vs Rust & Go Image Servers

![Real-Photo Throughput Comparison](../docs/assets/bench-performance.svg)

![Memory Footprint & Container Size](../docs/assets/bench-memory.svg)

## Methodology

- The shootout ran on one GitHub Actions Linux `x86_64` runner with 4 vCPUs and cgroup v2. Vixel used the Debian amd64 image built from `a5f7c1a`. [Benchmark run](https://github.com/TonPC64/vixel/actions/runs/46616187931) · [Build](https://github.com/TonPC64/vixel/actions/runs/46615206249)
- Vixel image `ghcr.io/tonpc64/vixel@sha256:7052ba15e4464bdcbd33e6203e022ac7c65880f092739d30d013807fb26f7932`. The benchmark harness pulls the peer servers' `latest` tags.
- The same 12 MP and 1080p JPEGs from `picsum.photos` were served by a local `nginx:alpine` container. Resize requests used the dimensions below and JPEG quality 82. Codec implementations can produce different output bytes at the same quality setting.
- Throughput counts completed 2xx responses per second. Latency percentiles use those responses. `—` indicates unavailable readings.
- Peak memory is the largest reading from cgroup v2 `memory.peak` and `docker stats`. Idle and post-load memory come from `docker stats`. If a container is OOM-killed, cgroup teardown can leave only pre-kill samples, so its recorded peak may understate memory use. Image size comes from `docker image inspect`. Memory and size are shown in MiB.

---

## Workload 1: Cold 12 MP Camera Photo (`4000x3000` JPEG → `300x200` JPEG `q=82`, `c=8`, `--cpus=4 --memory=512m`, uncached)

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | 2xx | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel** | Pure Rust (IDCT + SIMD) | 34.5 | 225.96 | 323.32 | 343.26 | 11.9 MiB | 275.9 MiB | 111.1 MiB | 282 | 0 | 15.9 MiB |
| **imgproxy** | Go + C libvips | 30.3 | 252.31 | 357.97 | 548.02 | 15.4 MiB | 512.7 MiB | 456.6 MiB | 247 | 0 | 85.0 MiB |
| **truss** | Pure Rust (image crate) | 7.7 | 928.02 | 1733.99 | 1991.45 | 5.0 MiB | 512.0 MiB | 214.5 MiB | 70 | 0 | 50.6 MiB |
| **imaginary** | Go + C libvips | 2.6 | 1181.69 | 2004.02 | 2243.12 | 6.9 MiB | 512.0 MiB | — | 21 | 375089 (OOMKilled) | 78.8 MiB |
| **imageproxy** | Pure Go (imaging) | 0.3 | 13520.93 | 17057.35 | 17057.35 | 11.4 MiB | 512.0 MiB | — | 5 | 4 (OOMKilled) | 23.2 MiB |

---

## Workload 2: Cold 1080p Camera Photo (`1920x1080` JPEG → `600x400` JPEG `q=82`, `c=8`, `--cpus=4 --memory=512m`, uncached)

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | 2xx | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel** | Pure Rust (IDCT + SIMD) | 127.2 | 62.55 | 71.91 | 79.76 | 9.6 MiB | 158.0 MiB | 128.6 MiB | 1025 | 0 | 15.9 MiB |
| **imgproxy** | Go + C libvips | 123.1 | 64.02 | 87.17 | 95.78 | 16.1 MiB | 159.3 MiB | 157.9 MiB | 990 | 0 | 85.0 MiB |
| **imaginary** | Go + C libvips | 51.4 | 122.36 | 332.10 | 482.92 | 6.6 MiB | 512.3 MiB | 506.1 MiB | 420 | 0 | 78.8 MiB |
| **truss** | Pure Rust (image crate) | 43.5 | 184.97 | 259.09 | 289.04 | 5.0 MiB | 226.3 MiB | 225.4 MiB | 351 | 0 | 50.6 MiB |
| **imageproxy** | Pure Go (imaging) | 24.0 | 320.95 | 449.70 | 547.09 | 11.4 MiB | 262.4 MiB | 171.2 MiB | 196 | 0 | 23.2 MiB |

---

## Workload 3: Warm In-Memory Cache (`c=64`, `--cpus=4 --memory=512m`)

Tests the built-in memory caches of Vixel and imageproxy.

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | 2xx | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel** | Pure Rust (L1 RAM Cache) | 40413.3 | 1.51 | 2.66 | 3.45 | 128.4 MiB | 161.4 MiB | 63.5 MiB | 242541 | 0 | 15.9 MiB |
| **imageproxy** | Pure Go (RAM Cache) | 3971.4 | 11.26 | 39.24 | 108.74 | 11.2 MiB | 155.9 MiB | 50.8 MiB | 23979 | 0 | 23.2 MiB |

---

## Workload 4: Tight 128 MiB Container Burst (`--cpus=4 --memory=128m --memory-swap=128m`, `c=16` × 12 MP JPEG)

Uncached 12 MP to 300×200 JPEG at quality 82 with swap disabled.

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle | Peak | Post-load | 2xx | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel** | Pure Rust (IDCT + SIMD) | 17.2 | 929.67 | 1030.73 | 1044.77 | 11.3 MiB | 126.7 MiB | 31.4 MiB | 118 | 0 | 15.9 MiB |
| **imgproxy** | Go + C libvips | 0.0 | — | — | — | 16.1 MiB | — | — | 0 | 511469 (OOMKilled) | 85.0 MiB |
| **imaginary** | Go + C libvips | 0.0 | — | — | — | 6.2 MiB | — | — | 0 | 511794 (OOMKilled) | 78.8 MiB |
| **truss** | Pure Rust (image crate) | 0.0 | — | — | — | 4.9 MiB | — | — | 0 | 489538 (OOMKilled) | 50.6 MiB |
| **imageproxy** | Pure Go (imaging) | 0.0 | — | — | — | 11.3 MiB | — | — | 0 | 518979 (OOMKilled) | 23.2 MiB |

The runner captured only idle memory for the four peers in this burst. Error totals include failed connection attempts after the servers exited.

## Results at a glance

- Vixel led uncached throughput in this run, by 14% on 12 MP and 3% on 1080p relative to `imgproxy`. Vixel's 12 MP peak was 46% lower. Its Debian image measured 15.9 MiB, the smallest in the comparison.
- Vixel completed all four workloads without errors. It was the only server to return a successful response under the 128 MiB limit.

---

## Earlier Criterion Single-Core Engine & `dhat` Live-Heap Microbenchmark

These measurements are from a separate engine-only run using `cargo bench --bench engine_bench` and `cargo test --test heap_profile_test`.

| Pipeline (`4000x3000` 12 MP JPEG → `300x200` JPEG) | Single-Core Latency | Peak Live Heap (`dhat`) | Notes |
| :--- | ---: | ---: | :--- |
| **`vixel` (`1/8` IDCT + Native `Rgb8` + `fast_image_resize` SIMD)** | **24.10 ms** | **1.82 MiB** | Decodes scaled DCT blocks directly; keeps 3-byte `Rgb8` |
| Standard Pure-Rust (`image::DynamicImage` + `Lanczos3`) | 109.39 ms | 46.88 MiB | Materializes full `4000x3000` `RGBA8` bitmap before resize |

---

## Reproduce

```bash
# Run on GitHub Actions (4-vCPU Linux x86_64):
image=ghcr.io/tonpc64/vixel@sha256:7052ba15e4464bdcbd33e6203e022ac7c65880f092739d30d013807fb26f7932
gh workflow run benchmark.yml -f "image=$image"

# Or run locally with Docker:
docker pull "$image"
VIXEL_BENCH_IMAGE="$image" ./benchmarks/run_shootout.sh
```
