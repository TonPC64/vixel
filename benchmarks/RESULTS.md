# Benchmark Results: `vixel` vs Rust & Go Image Servers

![Real-Photo Throughput Comparison](../docs/assets/bench-performance.svg)

![Memory Footprint & Container Size](../docs/assets/bench-memory.svg)

## Methodology & Fairness Notes

- **Environment**: Dedicated GitHub Actions Linux `x86_64` runner (4 vCPU, cgroup v2) — verifiable in [Workflow Run `46596381990`](https://github.com/TonPC64/vixel/actions/runs/46596381990).
- **Real Photographic Inputs**: Actual camera photographs downloaded from `picsum.photos` (`photo_12mp.jpg` `4000x3000` landscape & `photo_1080p.jpg` `1920x1080` portrait) served from a local `nginx:alpine` container on an isolated Docker bridge network so external internet variance is zero.
- **Identical Output Spec**: Every server decodes the exact same source JPEG, performs a cover/fill resize, and encodes lossy JPEG at `quality=82` (`Accept`-based WebP/AVIF auto-negotiation disabled for apples-to-apples codec comparison).
- **Rate Limits Disabled**: Concurrency throttles and per-IP rate limits were disabled on `truss` (`TRUSS_RATE_LIMIT_RPS=0`, `TRUSS_MAX_CONCURRENT_TRANSFORMS=64`) and `imaginary` so no server returned artificial `429`/`503` rejections.
- **Memory Accounting**: Peak memory reads the Linux kernel cgroup v2 high-water mark (`memory.peak`) alongside 100ms RSS sampling; `Post-Load RSS` is measured after the burst completes to show allocator retention/fragmentation.

---

## Workload 1: Cold 12 MP Camera Photo (`4000x3000` JPEG → `300x200` JPEG `q=82`, `c=8`, `--cpus=4 --memory=512m`, uncached)

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle RSS | Peak cgroup RAM | Post-Load RSS | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **imgproxy** | Go + C `libvips` | **23.3** | **343.78** | **442.95** | **494.17** | 15.6 MB | 432.7 MB | 342.0 MB | 0 | 85.0 MB |
| **vixel** | **100% Rust (IDCT + SIMD)** | **18.6** | 414.67 | 558.04 | 614.27 | 12.2 MB | **270.7 MB** | **117.4 MB** | **0** | **15.9 MB** |
| **truss** | 100% Rust (`image` crate) | 5.7 | 1280.92 | 2297.80 | 2493.91 | 4.7 MB | 512.0 MB | 205.8 MB | 0 | 50.6 MB |
| **imaginary** | Go + C `libvips` | 2.7 | 2182.11 | 3950.11 | 4021.87 | 6.6 MB | 512.0 MB | — | OOMKilled | 78.8 MB |
| **imageproxy** | 100% Go (`imaging`) | 0.1 | 18225.07 | 22280.30 | 22280.30 | 11.5 MB | 512.0 MB | — | OOMKilled | 23.2 MB |

---

## Workload 2: Cold 1080p Camera Photo (`1920x1080` JPEG → `600x400` JPEG `q=82`, `c=8`, `--cpus=4 --memory=512m`, uncached)

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle RSS | Peak cgroup RAM | Post-Load RSS | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **imgproxy** | Go + C `libvips` | **100.3** | **78.40** | **106.71** | 122.38 | 15.2 MB | 159.1 MB | 118.8 MB | 0 | 85.0 MB |
| **vixel** | **100% Rust (IDCT + SIMD)** | **79.2** | 99.99 | 109.82 | **120.92** | 9.4 MB | **150.9 MB** | **100.7 MB** | **0** | **15.9 MB** |
| **imaginary** | Go + C `libvips` | 40.7 | 150.76 | 478.56 | 698.85 | 6.5 MB | 512.5 MB | 504.9 MB | 0 | 78.8 MB |
| **truss** | 100% Rust (`image` crate) | 35.8 | 227.23 | 307.98 | 334.98 | 4.7 MB | 226.2 MB | 225.4 MB | 0 | 50.6 MB |
| **imageproxy** | 100% Go (`imaging`) | 20.7 | 381.81 | 471.95 | 491.74 | 11.6 MB | 250.9 MB | 218.5 MB | 0 | 23.2 MB |

---

## Workload 3: Built-in Warm In-Memory Cache (`c=64`, `--cpus=4 --memory=512m`)

*Note: `imgproxy` and `imaginary` omit built-in response caches by design (intending an external CDN in front); this compares servers with integrated in-memory caching.*

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle RSS | Peak cgroup RAM | Post-Load RSS | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **vixel** | **Pure Rust (`moka` zero-copy `Bytes`)** | **25,509.5** | **2.40** | **4.27** | **5.51** | 100.5 MB | **150.9 MB** | 68.1 MB | 0 | **15.9 MB** |
| **imageproxy** | Pure Go (`memory` cache) | 3,409.4 | 15.62 | 43.91 | 60.24 | 11.3 MB | 155.4 MB | 41.8 MB | 0 | 23.2 MB |

---

## Criterion Single-Core Engine & `dhat` Live-Heap Microbenchmark

Isolates why `vixel` outperforms naive pure-Rust `image` pipelines (`cargo bench --bench engine_bench` & `cargo test --test heap_profile_test`):

| Pipeline (`4000x3000` 12 MP JPEG → `300x200` JPEG) | Single-Core Latency | Peak Live Heap (`dhat`) | Notes |
| :--- | ---: | ---: | :--- |
| **`vixel` (`1/8` IDCT + Native `Rgb8` + `fast_image_resize` SIMD)** | **24.10 ms** | **1.82 MiB** | Decodes scaled DCT blocks directly; keeps 3-byte `Rgb8` |
| Standard Pure-Rust (`image::DynamicImage` + `Lanczos3`) | 109.39 ms | 46.88 MiB | Materializes full `4000x3000` `RGBA8` bitmap before resize |

---

## Summary of Real Trade-Offs

1. **vs `imgproxy` (`Go + C libvips / libjpeg-turbo`)**: `imgproxy`'s C `libjpeg-turbo` + `libvips` pipeline is ~20–25% faster on raw uncached JPEG throughput (`100.3` vs `79.2 req/s` on 1080p; `23.3` vs `18.6 req/s` on 12 MP). In exchange, `vixel` eliminates the entire C/C++ codec dependency tree (`15.9 MB` vs `85.0 MB` container), uses **37% less peak cgroup RAM** and **2.9x less post-load RSS** (`117.4 MB` vs `342.0 MB`) on 12 MP bursts, and includes built-in L1/L2 caching, `/pipeline` JSON workflows, and a standalone CLI.
2. **vs Pure-Rust & Pure-Go Servers (`truss`, `imageproxy`)**: `vixel` is **2.2x–3.3x faster than `truss`** and **3.8x faster than `imageproxy`** on uncached camera JPEGs while using significantly less memory (`imageproxy` OOMs at 512 MB on 8 concurrent 12 MP JPEGs).

## Reproduce

```bash
# Run on GitHub Actions (4-vCPU Linux x86_64):
gh workflow run benchmark.yml

# Or run locally with Docker:
./benchmarks/run_shootout.sh
```
