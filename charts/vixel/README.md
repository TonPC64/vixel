# Vixel Helm Chart

Official Kubernetes Helm chart for **`vixel-server`**, configured with cgroup-aware memory limits (`256Mi` request / `512Mi` limit), non-root read-only root filesystem security context, `/healthz` and `/readyz` probes, graceful `SIGTERM` draining, optional HPA/PDB, and Prometheus `ServiceMonitor`.

## Memory Sizing

By default, `vixel-server` leaves `l1_cache_bytes` and `pixel_budget_bytes` unset so cgroup v2 auto-tuning sizes them from `resources.limits.memory` (~25% L1 cache + ~50% pixel budget, leaving ~25% headroom for runtime/worker/allocator overhead and watermark memory). Under the default `512Mi` limit, that yields `128 MiB` L1 cache + `256 MiB` pixel budget (`384 MiB` combined). Note that `vixel-server` also allocates a separate image-watermark cache (`l1_cache_bytes / 4`, clamped `4–32 MiB`, or `32 MiB` at `512Mi`) and decodes image watermark overlays before normal `pixel_budget_bytes` permits are acquired. If you use image watermarks or mount a custom config / set `VIXEL_CACHE_MEMORY_MB` / `VIXEL_PIXEL_BUDGET_MB`, ensure `l1_cache_bytes + watermark_cache + pixel_budget_bytes + overhead` fits comfortably inside `resources.limits.memory` (see [docs/sizing.md](../../docs/sizing.md)).

## Security & Authentication

By default, `values.yaml` sets `VIXEL_SECURITY_MODE="public"` so the chart cannot silently run as an unauthenticated open proxy. Create a Secret containing `VIXEL_HMAC_KEYS` and `VIXEL_API_KEYS` and pass it via `envFromSecret` (for local or trusted-network testing only, set `env.VIXEL_SECURITY_MODE=dev`):

```sh
kubectl create secret generic vixel-secrets \
  --from-literal=VIXEL_HMAC_KEYS="$(openssl rand -hex 32)" \
  --from-literal=VIXEL_API_KEYS="$(openssl rand -hex 32)"
```

Operational endpoints (`/health`, `/healthz`, `/readyz`, `/metrics`, and `/openapi.json`) do not require `VIXEL_API_KEYS` so Kubernetes probes and Prometheus scrapers work; restrict `/health`, `/metrics`, and `/openapi.json` at your Ingress or `NetworkPolicy` before exposing the service publicly.

## Install

For production deployments, use [values-production.example.yaml](values-production.example.yaml) and follow the [Kubernetes Production Runbook](../../docs/runbook-kubernetes.md):

```sh
helm install vixel ./charts/vixel \
  -f ./charts/vixel/values-production.example.yaml
```
