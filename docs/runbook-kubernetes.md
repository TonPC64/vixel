# Kubernetes Production Runbook

This runbook describes how to operate **`vixel-server`** safely in public and high-availability Kubernetes deployments using [charts/vixel/values-production.example.yaml](../charts/vixel/values-production.example.yaml).

## 1. Security & Edge Controls

### Fail-Closed Authentication (`VIXEL_SECURITY_MODE=public`)
- Both [charts/vixel/values.yaml](../charts/vixel/values.yaml) and [values-production.example.yaml](../charts/vixel/values-production.example.yaml) set `VIXEL_SECURITY_MODE: "public"`.
- Pods will refuse to start unless `envFromSecret` (or `env`) provides non-empty `VIXEL_HMAC_KEYS` and `VIXEL_API_KEYS` with `allow_unsigned = false`.
- Create the Secret before installing or upgrading:

```sh
kubectl create secret generic vixel-prod-secrets \
  --from-literal=VIXEL_HMAC_KEYS="$(openssl rand -hex 32)" \
  --from-literal=VIXEL_API_KEYS="$(openssl rand -hex 32)"
```

### TLS & Ingress Authentication
- Terminate TLS at your Ingress controller, Gateway API proxy, or CDN (never expose plain HTTP directly to the internet).
- If REST endpoints (`/resize`, `/pipeline`, `/info`, etc.) are internal-only, block them at the Ingress and route only `/px/` publicly. Otherwise require `X-API-Key` or `Authorization: Bearer <key>` (`VIXEL_API_KEYS`).

### Request Limits & Upstream Host Allowlists
- Set `VIXEL_ALLOWED_HOSTS` to a comma-separated list of approved origin host globs (e.g. `cdn.example.com,*.cdn.example.com`) and keep `VIXEL_ALLOW_PRIVATE_IPS="false"`.
- Enable in-process per-client quotas (`VIXEL_RATE_LIMIT_RPS=20`, `VIXEL_RATE_LIMIT_BURST=40`, `VIXEL_MAX_CONCURRENT_PER_CLIENT=8`).
- Only set `VIXEL_TRUST_PROXY_HEADERS="true"` when your Ingress/CDN strips untrusted client `X-Forwarded-For` / `X-Real-IP` headers.
- Pair in-process limits with edge/CDN rate limiting and request body size limits.

### Restricting `/metrics`, `/health`, and `/openapi.json`
- `/healthz` and `/readyz` are minimal probe endpoints used by kubelet.
- `/health` (detailed runtime/cgroup info), `/metrics` (Prometheus), and `/openapi.json` are unauthenticated by default so cluster scrapers can reach them.
- **Do not expose `/metrics`, `/health`, or `/openapi.json` on a public Ingress.** Deny them in your Ingress rules or restrict pod access to the Ingress and Prometheus namespaces via `NetworkPolicy`:

```yaml
apiVersion: networking.k8s.io/v1
kind: NetworkPolicy
metadata:
  name: vixel-ingress-and-monitoring
spec:
  podSelector:
    matchLabels:
      app.kubernetes.io/name: vixel
  policyTypes:
    - Ingress
  ingress:
    - from:
        - namespaceSelector:
            matchLabels:
              kubernetes.io/metadata.name: ingress-nginx
        - namespaceSelector:
            matchLabels:
              kubernetes.io/metadata.name: monitoring
      ports:
        - protocol: TCP
          port: 8080
```

## 2. Resource Sizing & HPA Caveats

- Leave `l1_cache_bytes` and `pixel_budget_bytes` unset in production so cgroup v2 auto-tuning sizes them from `resources.limits.memory` (~25% L1 cache, ~50% pixel budget, ~25% headroom). See [docs/sizing.md](sizing.md).
- **CPU-only HPA caveat:** `charts/vixel/templates/hpa.yaml` scales solely on `cpu` utilization. Workloads bottlenecked on slow upstream origin fetches or memory/pixel-budget permits (`429` responses) may not raise CPU utilization enough to trigger scale-out. Alert on `vixel_rate_limited_total`, `http_request_duration_seconds`, and container memory alongside HPA CPU.

## 3. Immutable Images, Staged Rollout & Rollback

### Image Pinning
- Always pin `image.tag` to an immutable release version or digest (for example `0.10.0@sha256:<digest>`), never `latest`.

### Staged Rollout
1. Deploy to staging with the production values profile and verify the checklist below.
2. Render and diff manifests before applying to production:
   ```sh
   helm diff upgrade vixel ./charts/vixel -f charts/vixel/values-production.example.yaml
   ```
3. Roll out to production and wait for readiness:
   ```sh
   helm upgrade --install vixel ./charts/vixel \
     -f charts/vixel/values-production.example.yaml \
     --wait --timeout 5m
   kubectl rollout status deployment/vixel
   ```

### Rollback Procedure
If error rates, latency, or OOMKills spike after an upgrade:
```sh
helm history vixel
helm rollback vixel <previous-revision> --wait --timeout 5m
kubectl rollout status deployment/vixel
```

## 4. Production Validation Checklist

Run these checks in staging (and smoke-check after production rollout):

- [ ] **Startup & fail-closed auth:**
  - `GET /px/unsafe/100x100/https://cdn.example.com/test.jpg` returns `401 Unauthorized`.
  - `GET /info` without `X-API-Key` returns `401 Unauthorized`.
  - Signed `/px/<sig>/...` succeeds with `200 OK`.
- [ ] **Probes:**
  - `GET /healthz` and `GET /readyz` return `200 OK` and are not throttled when a client hits `429`.
- [ ] **Edge isolation:**
  - Public Ingress returns `403`/`404` for `/metrics`, `/health`, and `/openapi.json`.
- [ ] **Rate & concurrency limits:**
  - Bursting past `VIXEL_RATE_LIMIT_BURST` returns `429 Too Many Requests` with `Retry-After`.
- [ ] **Graceful shutdown:**
  - Deleting one pod (`kubectl delete pod <pod>`) logs `vixel shut down cleanly` before `terminationGracePeriodSeconds` expires with zero dropped in-flight requests.
- [ ] **Multi-replica & PDB behavior:**
  - At least 2 replicas stay `Ready` across nodes (`kubectl get pdb`, `kubectl get pods -o wide`), and `kubectl drain` respects `minAvailable`.
