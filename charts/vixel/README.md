# Vixel Helm Chart

Official Kubernetes Helm chart for **`vixel-server`**, configured with cgroup-aware memory limits (`256Mi` request / `512Mi` limit), non-root read-only root filesystem security context, `/healthz` and `/readyz` probes, graceful `SIGTERM` draining, optional HPA/PDB, and Prometheus `ServiceMonitor`.

## Install

```sh
helm install vixel ./charts/vixel \
  --set env.VIXEL_ALLOWED_HOSTS='picsum.photos,*.picsum.photos' \
  --set autoscaling.enabled=true \
  --set podDisruptionBudget.enabled=true
```
