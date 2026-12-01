# Benchmark Shootout: `vixel` vs Rust & Go Image Servers

![Memory Usage & Container Survival Comparison](../docs/assets/bench-memory.svg)

![Throughput & Latency Benchmarks](../docs/assets/bench-performance.svg)

All containers executed under identical Docker cgroup constraints (`--cpus=4 --memory=512m`, plus a strict `--memory=128m --memory-swap=128m` survival test in Workload 4) backed by a local zero-latency `nginx:alpine` static origin container on an isolated Docker bridge network.

---

## 1. Criterion Microbenchmarks & `dhat` Live-Heap Proof

Measured in-process on Apple Silicon (NEON SIMD) via `cargo bench --bench engine_bench` and `cargo test --test heap_profile_test`:

| Benchmark (`4000x3000` 12 MP JPEG -> `300x200` JPEG) | Median Latency | Peak Live Heap (`dhat`) | Relative Efficiency |
| :--- | ---: | ---: | :--- |
| **`vixel` (1/8 IDCT Shrink-on-Decode + Native `Rgb8` + SIMD)** | **24.10 ms** | **1.82 MiB** (`1,824 KiB`) | **4.54x faster / 25.7x less RAM** |
| Standard Pure-Rust (`image::DynamicImage` + `Lanczos3`) | 109.39 ms | 46.88 MiB (`46,875 KiB`) | 1.0x baseline |

---

## 2. Containerized Server Shootout (`--cpus=4 --memory=512m`)

### Workload 1: Cold 12 MP JPEG Thumbnail (`4000x3000` -> `300x200` JPEG, `c=24`, 100% Uncached Compute)
Measures shrink-on-decode speed, SIMD resize throughput, container RSS under 24 concurrent 12 MP requests, and post-burst memory reclamation.

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle RSS | Peak / Post RSS | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **`vixel`** | **100% Rust (IDCT + SIMD)** | **39.8** | 594.55 | 656.24 | 677.17 | 11.7 MB | **71.8 MB** | **0** | **14.9 MB** |
| **`imgproxy`** | Go + C `libvips` | **59.4** | 399.89 | 444.23 | 479.01 | 20.9 MB | 136.8 MB | 0 | 82.0 MB |
| **`imaginary`** | Go + C `libvips` | 3.8 | 521.44 | 803.87 | 851.01 | 18.2 MB | 512.0 MB | 17,550 | 78.8 MB |
| **`truss`** | 100% Rust (`image` crate) | 0.7 | 686.39 | 17,272.70 | 17,684.08 | 1.7 MB | 278.6 MB | 2,994 | 49.6 MB |
| **`imageproxy`** | 100% Go (`imaging`) | 0.0 | — | — | — | 12.9 MB | 698.2 MB | **OOMKilled!** | 21.8 MB |

### Workload 2: Cold 1080p PNG -> WebP (`1920x1080` -> `600x338` WebP, `c=16`, 100% Uncached Compute)
Measures premultiplied SIMD downscaling and WebP encoding throughput.

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Peak / Post RSS | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **`vixel`** | **100% Rust (IDCT + SIMD)** | **79.6** | **198.69** | **216.68** | **224.19** | **69.8 MB** | **0** | **14.9 MB** |
| **`imgproxy`** | Go + C `libvips` | 40.2 | 394.96 | 461.00 | 493.25 | 262.0 MB | 0 | 82.0 MB |
| **`truss`** | 100% Rust (`image` crate) | 3.0 | 220.89 | 249.09 | 15,306.87 | 231.8 MB | 5,270 | 49.6 MB |
| **`imaginary`** | Go + C `libvips` | 2.7 | 851.50 | 950.24 | 951.92 | 338.1 MB | 40,518 | 78.8 MB |

### Workload 3: Warm In-Memory Cache Storm (`c=128` concurrent connections)
Measures zero-copy `Bytes` HTTP proxy throughput and `p99` tail latency when serving hot CDN assets from RAM.

| Server | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Post-Load RSS | Image Size |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| **`vixel` (Warm L1 `Bytes` Cache)** | **1,142.5** | **1.22** | **1.68** | **2.58** | **61.0 MB** | **14.9 MB** |
| **`imageproxy` (Warm RAM Cache)** | 519.5 | 34.59 | 74.09 | 96.16 | 78.5 MB | 21.8 MB |

### Workload 4: Tight-Memory Container Survival Test (`--cpus=4 --memory=128m --memory-swap=128m`, `c=24` concurrent 12 MP JPEGs)
Tests cgroup OOM resilience when 24 concurrent 12 MP JPEG requests hit a strict **128 MiB** container memory ceiling.

| Server | Req/s | p50 (ms) | p99 (ms) | Container RSS | Outcome |
| :--- | ---: | ---: | ---: | ---: | :--- |
| **`vixel` (100% Rust)** | **42.2** | **562.51** | **637.49** | **65.3 MB / 128 MB** | **SURVIVED — 100% 200 OK (0 Errors, 0 OOMs)** |
| **`imgproxy` (Go + `libvips`)** | 41.6 | 418.45 | 504.13 | 127.2 MB / 128 MB | **CRASHED — `OOMKilled` (Exit 137)** |
| **`truss` (100% Rust)** | 0.0 | — | — | 129.6 MB / 128 MB | **CRASHED — `OOMKilled` (Exit 137)** |
| **`imageproxy` (100% Go)** | 0.0 | — | — | 52.4 MB+ / 128 MB | **CRASHED — `OOMKilled` (Exit 137)** |
| **`imaginary` (Go + `libvips`)** | 0.0 | — | — | 128.0 MB / 128 MB | **CRASHED — `OOMKilled` (Exit 137)** |

---

## Reproduce Locally

```bash
./benchmarks/run_shootout.sh
```
