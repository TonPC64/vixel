# Container Sizing & Memory Tuning Guide

Vixel automatically reads Linux cgroup v2 limits (`/sys/fs/cgroup/memory.max` and `cpu.max`) at startup to size its worker pool, L1 cache, and concurrent pixel-budget semaphore. You can run Vixel out of the box with zero flags, or tune the budgets explicitly using `VIXEL_*` environment variables.

## Benchmark Reference (4 vCPU Linux x86_64)

Measured on `ghcr.io/tonpc64/vixel:0.9.0` (15.0 MB Alpine):

| Workload | Container Limit | Throughput | p50 Latency | Peak cgroup RAM | Errors |
| --- | --- | ---: | ---: | ---: | ---: |
| Cold 12 MP JPEG → 300×200 (`c=8`) | `--memory=512m` | **30.2 req/s** | 262.98 ms | **279.1 MB** | 0 |
| Cold 1080p JPEG → 600×400 (`c=8`) | `--memory=512m` | **106.5 req/s** | 74.57 ms | **156.7 MB** | 0 |
| Warm L1 RAM Cache (`c=64`) | `--memory=512m` | **23,356.4 req/s** | 2.61 ms | **156.7 MB** | 0 |
| Burst 12 MP JPEG (`c=16`, no swap) | `--memory=128m` | **14.1 req/s** | 1,130.93 ms | **128.0 MB** | 0 |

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

### 3. High-Throughput Origin / CDN Shield (`512 MiB` – `1 GiB+` RAM)

Recommended when serving high-concurrency cold traffic or keeping hot thumbnails in RAM:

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
