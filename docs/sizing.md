# Container Sizing & Memory Tuning Guide

Vixel automatically reads Linux cgroup v2 limits (`/sys/fs/cgroup/memory.max` and `cpu.max`) at startup to size its worker pool, L1 cache, and concurrent pixel-budget semaphore. You can run Vixel out of the box with zero flags, or tune the budgets explicitly using `VIXEL_*` environment variables.

## How Cache, Pixel Budget, and Runtime Overhead Fit Together

Vixel's two primary memory budgets can be occupied **concurrently**:

1. **`l1_cache_bytes` (`VIXEL_CACHE_MEMORY_MB`)**: In-memory zero-copy `Bytes` cache for hot encoded responses.
2. **`pixel_budget_bytes` (`VIXEL_PIXEL_BUDGET_MB`)**: Byte-weighted semaphore capping in-flight decoded RGBA/frame pixel buffers across concurrent requests.
3. **Watermark Cache & Overlay Decodes**: Separate in-memory `moka` cache for decoded image watermark overlays (`l1_cache_bytes / 4`, clamped to `4–32 MiB`), plus in-flight image watermark decodes that run before normal `pixel_budget_bytes` semaphore permits are acquired.
4. **Process & Runtime Overhead**: Binary/shared-library pages, Tokio async runtime, `workers` blocking threads, HTTP/TLS sockets, compressed source/output buffers, and `mimalloc` allocator overhead.

Because `l1_cache_bytes + watermark_cache + pixel_budget_bytes + overhead` must stay below your Kubernetes `resources.limits.memory` (or Docker `--memory`) to avoid cgroup OOM kills, Vixel's cgroup auto-tuning allocates **25% of `memory.max`** to `l1_cache_bytes` and **50% of `memory.max`** to `pixel_budget_bytes` (75% combined, leaving 25% for runtime overhead and watermark memory).

| Container Memory Limit | Auto-Tuned `l1_cache_bytes` | Auto-Tuned `pixel_budget_bytes` | Combined Primary Budget | Watermark Cache (`wm_cap`) | Remaining Headroom |
| --- | ---: | ---: | ---: | ---: | ---: |
| `128 MiB` | `32 MiB` | `64 MiB` | `96 MiB` | `8 MiB` | `24 MiB` |
| `256 MiB` | `64 MiB` | `128 MiB` | `192 MiB` | `16 MiB` | `48 MiB` |
| `512 MiB` (Helm default) | `128 MiB` | `256 MiB` | `384 MiB` | `32 MiB` | `96 MiB` |
| `1 GiB` | `256 MiB` | `512 MiB` | `768 MiB` | `32 MiB` | `224 MiB` |

> **Tip:** Leave `l1_cache_bytes` and `pixel_budget_bytes` unset in [config.example.toml](../config.example.toml) and container deployments so cgroup auto-tuning adapts automatically when `resources.limits.memory` changes.
>
> **Image Watermarks:** `AppState` allocates the `4–32 MiB` watermark cache on top of `l1_cache_bytes`, and `WatermarkImage` overlays are decoded before `pixel_budget_bytes` permits are acquired (each overlay decode is bounded by `max_src_dimension`, `max_src_pixels`, and `pixel_budget_bytes`, without consuming a `pixel_budget_bytes` permit). If you serve image watermarks—especially large overlays or under high concurrency—reserve extra container memory or reduce `VIXEL_CACHE_MEMORY_MB` / `VIXEL_PIXEL_BUDGET_MB` to leave sufficient headroom.

## Benchmark Reference (4 vCPU Linux x86_64)

Measured on `ghcr.io/tonpc64/vixel:0.10.0` (20.2 MB):

| Workload | Container Limit | Throughput | p50 Latency | Peak cgroup RAM | Errors |
| --- | --- | ---: | ---: | ---: | ---: |
| Cold 12 MP JPEG → 300×200 (`c=8`) | `--memory=512m` | **30.9 req/s** | 257.86 ms | **287.0 MB** | 0 |
| Cold 1080p JPEG → 600×400 (`c=8`) | `--memory=512m` | **108.0 req/s** | 73.59 ms | **151.3 MB** | 0 |
| Warm L1 RAM Cache (`c=64`) | `--memory=512m` | **24,091.3 req/s** | 2.52 ms | **151.3 MB** | 0 |
| Burst 12 MP JPEG (`c=16`, no swap) | `--memory=128m` | **14.8 req/s** | 1,080.24 ms | **127.6 MB** | 0 |

## Recommended Profiles

### 1. Tight Edge / Sidecar Container (`128 MiB` RAM)

Best for small Kubernetes sidecars, Fly.io micro-VMs, or low-traffic endpoints handling occasional large JPEGs or streaming PNGs:

```env
VIXEL_WORKERS=2
VIXEL_CACHE_MEMORY_MB=16
VIXEL_PIXEL_BUDGET_MB=48
VIXEL_MAX_SRC_MB=16
VIXEL_MAX_SRC_PIXELS=50000000
VIXEL_MAX_ANIMATION_PIXELS=25000000
VIXEL_QUEUE_TIMEOUT_MS=5000
```

- Keeps concurrent decoded frame allocations strictly bounded so burst requests queue cleanly instead of hitting the cgroup OOM killer.
- Rely on an upstream CDN or `VIXEL_L2_BACKEND=disk` / `redis` when L1 RAM is `16 MiB`.

### 2. General-Purpose Microservice (`256 MiB` RAM)

Balanced default for Cloud Run (`256Mi`–`512Mi`), Render, Railway, or multi-replica Kubernetes pods:

```env
VIXEL_WORKERS=2
VIXEL_CACHE_MEMORY_MB=64
VIXEL_PIXEL_BUDGET_MB=128
VIXEL_MAX_SRC_MB=32
VIXEL_QUEUE_TIMEOUT_MS=5000
```

- Absorbs concurrent 12 MP camera photo bursts and animated GIF/WebP resizes while maintaining a healthy `64 MiB` zero-copy L1 hot cache.

### 3. High-Throughput Origin / CDN Shield (`1 GiB+` RAM)

Recommended when serving high-concurrency cold traffic or keeping hot thumbnails in RAM (`256 MiB` L1 + `512 MiB` pixel budget = `768 MiB` combined, leaving `256 MiB+` runtime headroom):

```env
# Leave VIXEL_WORKERS=0 to auto-detect from cgroup cpu.max
VIXEL_CACHE_MEMORY_MB=256
VIXEL_PIXEL_BUDGET_MB=512
VIXEL_MAX_SRC_MB=32
VIXEL_L2_BACKEND=disk
```

- For `1 GiB+` containers, increase `VIXEL_CACHE_MEMORY_MB` proportionally (e.g., `512` on a `2 GiB` node) to maximize L1 hit rates (`>23k req/s`).
- Leave `MIMALLOC_PURGE_DELAY=0` (set in Vixel's Dockerfiles) so freed decode buffers return to the OS promptly between bursts.

## Backpressure & Guardrail Tuning

- **`VIXEL_PIXEL_BUDGET_MB`**: Controls the byte-weighted semaphore across concurrent decode/resize operations. Lower this if you process many 24 MP+ PNGs or animated WebPs concurrently.
- **`VIXEL_QUEUE_TIMEOUT_MS`**: Max milliseconds a request waits for a worker/memory permit before returning `503 Service Unavailable` (allowing Kubernetes `/readyz` or upstream load balancers to shed load cleanly).
- **`VIXEL_MAX_ANIMATION_FRAMES` / `VIXEL_MAX_ANIMATION_PIXELS` / `VIXEL_ANIMATION_TIMEOUT_MS`**: Protects CPU and memory against pathological multi-hundred-frame GIF/WebP uploads.
