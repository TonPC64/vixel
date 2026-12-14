# Vixel Release Notes

Detailed release history for **`TonPC64/vixel`**, covering pure-Rust codec additions, API changes, memory/throughput improvements, and container releases. For step-by-step release instructions, see the [Publish & Release Guide](https://github.com/TonPC64/vixel/blob/main/docs/release.md).

## v0.11.0 — Production Hardening & Deployment Readiness

**Released:** `v0.11.0` ([GitHub Release](https://github.com/TonPC64/vixel/releases/tag/v0.11.0) · [PR #73](https://github.com/TonPC64/vixel/pull/73) · [PR #74](https://github.com/TonPC64/vixel/pull/74) · [PR #75](https://github.com/TonPC64/vixel/pull/75) · [PR #76](https://github.com/TonPC64/vixel/pull/76) · [PR #77](https://github.com/TonPC64/vixel/pull/77))

### Highlights in v0.11.0
- **Explicit Public Security Mode ([#67](https://github.com/TonPC64/vixel/issues/67))**: Added `security_mode` (`dev` | `public`, `VIXEL_SECURITY_MODE`). Default `dev` keeps local development convenient with startup warnings for unauthenticated routes, while `public` fails closed at `AppConfig::validate()` and in `SecurityGuard` unless `allow_unsigned = false`, `hmac_keys` is non-empty, and `api_keys` is non-empty.
- **Per-Client Rate & Concurrency Limits ([#68](https://github.com/TonPC64/vixel/issues/68))**: Added bounded token-bucket rate limiting and RAII per-client concurrency limits (`rate_limit_rps`, `rate_limit_burst`, `max_concurrent_per_client`, `trust_proxy_headers` defaulting to `false`), returning `429 Too Many Requests` with `Retry-After` while exempting probes, `/metrics`, and `/openapi.json`.
- **Zero-Ignore RustSec Dependency Audit ([#69](https://github.com/TonPC64/vixel/issues/69))**: Upgraded `opendal` to `0.60` (`http-transport-reqwest-rustls-no-provider` + `rustls`/`ring` + `reqsign-rustcrypto`), resolving `RUSTSEC-2023-0071` (`rsa`), `RUSTSEC-2026-0194`, and `RUSTSEC-2026-0195` (`quick-xml`), and removed all `--ignore` flags from `cargo audit` in CI.
- **Container Memory Alignment ([#71](https://github.com/TonPC64/vixel/issues/71))**: Left `l1_cache_bytes` and `pixel_budget_bytes` unset in [config.example.toml](../config.example.toml) so cgroup v2 auto-tuning sizes them from the container memory limit (with tests validating against the Helm `512Mi` default).
- **Production Helm Profile & Kubernetes Runbook ([#70](https://github.com/TonPC64/vixel/issues/70))**: Added [charts/vixel/values-production.example.yaml](../charts/vixel/values-production.example.yaml) and [docs/runbook-kubernetes.md](runbook-kubernetes.md) covering TLS, Ingress auth, `/metrics`/`/health`/`/openapi.json` isolation, CPU-only HPA caveats, immutable image pinning, staged rollout/rollback, and validation checklists.

### Migration Notes (`v0.10.0` → `v0.11.0`)
- **Helm Chart Default (`VIXEL_SECURITY_MODE="public"`):** [charts/vixel/values.yaml](../charts/vixel/values.yaml) now defaults to `VIXEL_SECURITY_MODE="public"`. Before deploying or upgrading, create a Secret with `VIXEL_HMAC_KEYS` and `VIXEL_API_KEYS` and pass `envFromSecret` (or explicitly set `env.VIXEL_SECURITY_MODE="dev"` for local/trusted testing).
- **Rust MSRV:** `Cargo.toml` `rust-version` bumped from `1.88` to `1.95` due to `opendal 0.60`.

## v0.10.0 — Hardening, Fuzzing & Ecosystem DX

**Released:** `v0.10.0` ([GitHub Release](https://github.com/TonPC64/vixel/releases/tag/v0.10.0) · [PR #58](https://github.com/TonPC64/vixel/pull/58) · [PR #61](https://github.com/TonPC64/vixel/pull/61) · [PR #62](https://github.com/TonPC64/vixel/pull/62) · [PR #63](https://github.com/TonPC64/vixel/pull/63) · [PR #64](https://github.com/TonPC64/vixel/pull/64))

### Highlights in v0.10.0
- **Continuous `cargo-fuzz` Suite & AVIF OOM Fix ([#26](https://github.com/TonPC64/vixel/issues/26))**: Added `fuzz/` (`sniff_header`, `proxy_options`, `icc_extract`, `svg_sanitize`, `decode_image`) + nightly CI workflow, and fixed an ISO-BMFF box-bounds OOM DoS in `avif-parse` uncovered by the fuzzer.
- **Zero-Dependency `vixel-sdk` & Migration / Sizing Guides ([#27](https://github.com/TonPC64/vixel/issues/27))**: Added TypeScript/Node (`@tonpc64/vixel-sdk`), Go (`github.com/TonPC64/vixel/sdk/go`), and Python (`vixel-sdk`) HMAC-SHA256 signing SDKs verified against `vixel-server sign` golden vectors, plus the [imgproxy Migration Guide](migration-imgproxy.md) and [Container Sizing Guide](sizing.md).
- **Helm Chart, Homebrew Automation & Edge WASM Templates ([#28](https://github.com/TonPC64/vixel/issues/28))**: Added `charts/vixel` (cgroup-aware defaults, `/healthz` + `/readyz` probes, numeric non-root `runAsUser: 65532`, HPA/PDB, Prometheus `ServiceMonitor`), automated `Formula/vixel.rb` generation in `release.yml`, and Cloudflare Workers, Deno, and Vite starter templates for `@tonpc64/vixel-wasm`.

## v0.9.1 — OTLP Distributed Tracing & Complete Env Config

**Released:** `v0.9.1` ([GitHub Release](https://github.com/TonPC64/vixel/releases/tag/v0.9.1) · [PR #55](https://github.com/TonPC64/vixel/pull/55) · [PR #56](https://github.com/TonPC64/vixel/pull/56))

### Highlights in v0.9.1
- **OpenTelemetry OTLP/HTTP Distributed Tracing ([#24](https://github.com/TonPC64/vixel/issues/24))**: Added `otlp` Cargo feature (enabled in `default`, toggleable via `--no-default-features`) using `opentelemetry-otlp` (`http-proto` + `reqwest-rustls`), activated at runtime via `VIXEL_OTLP_ENDPOINT` / `OTEL_EXPORTER_OTLP_ENDPOINT` / `OTEL_EXPORTER_OTLP_TRACES_ENDPOINT` and `VIXEL_OTLP_SERVICE_NAME` / `OTEL_SERVICE_NAME` with zero overhead when unset and clean span flushing on shutdown.
- **Complete `VIXEL_*` Environment Config Overrides**: Added env overrides for all remaining `AppConfig` fields (`VIXEL_MAX_SRC_DIMENSION`, `VIXEL_MAX_SRC_PIXELS`, `VIXEL_MAX_ANIMATION_FRAMES`, `VIXEL_MAX_ANIMATION_PIXELS`, `VIXEL_ANIMATION_TIMEOUT_MS`, `VIXEL_QUEUE_TIMEOUT_MS`, `VIXEL_DEFAULT_QUALITY`, `VIXEL_STRIP_METADATA`, `VIXEL_CACHE_CONTROL`, `VIXEL_HTTP_TIMEOUT_SECS`, `VIXEL_HTTP_USER_AGENT`, `VIXEL_L2_TTL_SECS`, `VIXEL_L2_S3_PREFIX`, `VIXEL_FALLBACK_CACHE_TTL_SECS`, and `VIXEL_PRESETS`).

## v0.9.0 — CDN Protocol & Multi-Cloud Ops

**Released:** `v0.9.0` ([GitHub Release](https://github.com/TonPC64/vixel/releases/tag/v0.9.0) · [PR #53](https://github.com/TonPC64/vixel/pull/53))

### Highlights in v0.9.0
- **Multi-Cloud Storage Sources (GCS & Azure Blob)**: Enabled `gcs` (`gs://bucket/key`) and `azblob` (`azblob://container/key`) OpenDAL backends in default builds, configurable via `[gcs]` / `VIXEL_GCS_*` and `[azblob]` / `VIXEL_AZBLOB_*`.
- **Named Transform Presets & `presets_only` Mode**: Added `[presets]` in `AppConfig` so `/px/...` proxy URLs can reference `preset:<name>`, plus `presets_only = true` (`VIXEL_PRESETS_ONLY=true`) to reject arbitrary non-preset transforms with `403 Forbidden`.
- **Graceful Upstream Fallback Images**: Added `fallback_image` and `fallback_cache_ttl_secs` (`VIXEL_FALLBACK_IMAGE`, `VIXEL_FALLBACK_CACHE_TTL_SECS`) to serve a placeholder image with `X-Vixel-Fallback: 1` and short-TTL `Cache-Control` on upstream `404`/`502` errors.
- **Kubernetes Probes & Config Validation**: Added `/healthz` (liveness) and `/readyz` (readiness checking worker availability and `fs_root`) endpoints, plus `AppConfig::validate()` and `vixel-server config validate`.

## v0.8.0 — ThumbHash, Trim/Pad/Extend, Palette PNG & Byte Budgets

**Released:** `v0.8.0` ([GitHub Release](https://github.com/TonPC64/vixel/releases/tag/v0.8.0) · [PR #33](https://github.com/TonPC64/vixel/pull/33))

### Highlights in v0.8.0
- **ThumbHash Placeholders ([#18](https://github.com/TonPC64/vixel/issues/18))**: Added compact aspect-preserving, alpha-aware ThumbHash generation across the engine, CLI (`-f thumbhash`, `img info --thumbhash`), REST (`GET`/`POST /thumbhash`, `/info?thumbhash=true`), proxy (`thumbhash`), and WASM (`thumbhash(input)`).
- **Border Trim, Pad & Extend ([#19](https://github.com/TonPC64/vixel/issues/19))**: Added `trim` (uniform border stripping with configurable threshold `0..=255`), `pad` / `letterbox` fit mode with `bg` (`RRGGBB` / `RRGGBBAA`) fill, and canvas `extend`.
- **8-bit Indexed Palette PNG Quantization ([#20](https://github.com/TonPC64/vixel/issues/20))**: Added `png_quantize` (`--png-quantize` in CLI, `png_quantize=true` in REST/WASM) to write `PLTE` + `tRNS` indexed PNGs for major payload savings on UI/graphic assets.
- **Strict Byte-Budget & Perceptual Auto-Quality ([#21](https://github.com/TonPC64/vixel/issues/21))**: Added `max_bytes` (`--max-bytes`, `mb:<bytes>` in proxy) bounded-quality convergence and `auto_quality` (`0.75..=0.99`) perceptual SSIM targeting.
- **Code-Derived OpenAPI 3.1 Spec & Interactive UI**: Added `GET /openapi.json`, committed [`docs/openapi.json`](https://github.com/TonPC64/vixel/blob/main/docs/openapi.json) with CI drift detection, and published the [Interactive API Reference](https://tonpc64.github.io/vixel/docs/api.html).

## v0.7.0 — Next-Gen Decoders & Streaming Formats

**Released:** `v0.7.0` ([GitHub Release](https://github.com/TonPC64/vixel/releases/tag/v0.7.0) · [PR #30](https://github.com/TonPC64/vixel/pull/30) · [PR #32](https://github.com/TonPC64/vixel/pull/32))

### Highlights in v0.7.0
- **Pure-Rust AVIF Input Decoding ([#9](https://github.com/TonPC64/vixel/issues/9))**: Decodes `.avif` (`ftypavif` / `ftypavis`) 8-, 10-, and 12-bit images with optional alpha via `avif-parse` + `rav1d` (`default-features = false`, single-threaded, zero C/ASM dependencies) and routes embedded ICC/CICP profiles through `moxcms` to sRGB.
- **Row-by-Row Streaming PNG Decode & Resize ([#10](https://github.com/TonPC64/vixel/issues/10))**: Inspects the PNG `IHDR` interlace byte in `sniff_header()` and `planner.rs`; for non-interlaced PNGs `>= 2.5 MP` where `resize` is the first geometric operation, streams scanlines via `png::Reader::next_row()` into a separable `f32` Lanczos3 ring buffer with premultiplied alpha (**3.29 MiB** peak live heap for `6000×4000` RGBA → `400×300`, vs ~91.6 MiB raw).
- **Pure-Rust JPEG XL (`.jxl`) Input Decoding ([#11](https://github.com/TonPC64/vixel/issues/11))**: Feature-gated behind `jxl` (`jxl-oxide` with `Moxcms`, `JxlThreadPool::none()`, and `AllocTracker`), supporting bare codestreams (`0xFF 0x0A`) and ISO-BMFF `.jxl` containers.
- **Streaming Animated GIF & Animated WebP Resizing ([#12](https://github.com/TonPC64/vixel/issues/12))**: Resizes multi-frame GIFs (`Keep`, `Background`, `Previous` disposal) and Animated WebPs frame-by-frame in $O(\text{single frame})$ memory (**1.44 MiB** peak live heap for 100 frames of `256×256` → `128×128` WebP), with `type=auto` animation preservation and `max_animation_frames`, `max_animation_pixels`, and `animation_timeout_ms` guardrails.

### API & Config Changes in v0.7.0
- `/info` and `vixel img info` now report `"type": "avif"` and `"type": "jxl"`.
- Added `max_animation_frames` (default `250`), `max_animation_pixels` (default `100_000_000`), and `animation_timeout_ms` (default `30_000`) to `AppConfig` and [config.example.toml](../config.example.toml).
- Browser WASM demo updated to highlight streaming large-PNG decode and `.jxl` input support.

---

## v0.6.0 — Smart Media, Vector & LQIP

**Released:** `v0.6.0` ([GitHub Release](https://github.com/TonPC64/vixel/releases/tag/v0.6.0) · [PR #14](https://github.com/TonPC64/vixel/pull/14))

### Highlights in v0.6.0
- **SmartCrop v2 ([#5](https://github.com/TonPC64/vixel/issues/5))**: Added local Shannon entropy scoring to `FitMode::Smart` and normalized focal-point anchors (`fp:<0..1>:<0..1>`) for `Gravity`.
- **Sandboxed SVG Rasterization ([#7](https://github.com/TonPC64/vixel/issues/7))**: Added pure-Rust `.svg` and `.svgz` rasterization via `resvg` + `tiny-skia` behind the `svg` Cargo feature, with strict XML node limits and opt-in `VIXEL_SVG_FONTS_DIR`.
- **BlurHash & LQIP Placeholders ([#8](https://github.com/TonPC64/vixel/issues/8))**: Added sub-millisecond `blurhash` generation over `1/8` scaled JPEG IDCT buffers (`/blurhash`, `/info?blurhash=true`, `vixel img info --blurhash`, and WASM `blurhash()`).

---

## v0.5.0 — CDN Core & Color Accuracy

**Released:** `v0.5.0` ([GitHub Release](https://github.com/TonPC64/vixel/releases/tag/v0.5.0))

### Highlights in v0.5.0
- **Pure-Rust Lossy WebP Encoding ([#2](https://github.com/TonPC64/vixel/issues/2))**: Integrated `webp-lossy` (SIMD VP8 + VP8L alpha) scaled by `quality`, with `lossless` toggle for VP8L.
- **RFC 9110 `Accept` `q=` Negotiation ([#3](https://github.com/TonPC64/vixel/issues/3))**: Upgraded `OutputFormat::Auto` negotiation to respect `q=` weights and `q=0` rejections with `Vary: Accept`.
- **ICC Color Profile Management ([#4](https://github.com/TonPC64/vixel/issues/4))**: Integrated `moxcms` to convert Display P3 / AdobeRGB / wide-gamut buffers to sRGB and honor `strip_metadata = false`.
- **Image Watermark Overlays ([#6](https://github.com/TonPC64/vixel/issues/6))**: Added `Operation::WatermarkImage` with L1-cached overlays and pixel/percentage offsets.

---

## v0.4.0 — Engine & Security Hardening

**Released:** `v0.4.0` ([GitHub Release](https://github.com/TonPC64/vixel/releases/tag/v0.4.0))

- Added `OutputFormat::Auto` cache-key separation, `dhat` live-heap profiling tests, SSRF DNS connect-time IP filtering, and `vixel` / `vixel-server` multi-arch Debian Distroless + Alpine containers.
