# Migrating from imgproxy to Vixel

Vixel is a drop-in, pure-Rust image proxy and transform server designed for small containers (**15 MB** Alpine), low memory ceilings (**128 MiB+**), and zero C/C++ codec dependencies (`libvips`-free).

## URL Structure

| Feature | imgproxy | Vixel |
| --- | --- | --- |
| Signed proxy path | `/{sig}/{options}/{encoded_url}` | `/px/{sig}/{options}/{source_url}` |
| Unsigned proxy path | `/insecure/{options}/{encoded_url}` | `/px/unsafe/{options}/{source_url}` |
| Signing algorithm | HMAC-SHA256 (`base64url` unpadded) | HMAC-SHA256 (`base64url` unpadded) |
| Named presets | `preset:avatar` (`IMGPROXY_PRESETS`) | `preset:avatar` (`[presets]` / `VIXEL_PRESETS`) |
| Strict preset-only mode | `IMGPROXY_ONLY_PRESETS=true` | `VIXEL_PRESETS_ONLY=true` |

> **Note:** Vixel signs `<options>/<source>` directly with UTF-8 secret strings (`VIXEL_HMAC_KEYS`), and accepts plain URLs or `s3://`, `gs://`, `azblob://`, `fs:///` targets without requiring Base64 URL encoding. See [`sdk/README.md`](../sdk/README.md) for zero-dependency TS/Node, Go, and Python signers.

## Transform Option Mapping

| Category | imgproxy | Vixel | Notes |
| --- | --- | --- | --- |
| Resize & fit | `rs:fit:300:200:0` | `300x200,contain` | Fits inside bounds |
| Cover crop | `rs:fill:300:200:0` | `300x200,cover` | Default fit in Vixel |
| Exact stretch | `rs:force:300:200` | `300x200,exact` | Ignores aspect ratio |
| Smart crop | `g:sm` | `smart` | Sobel edge + Shannon entropy + chroma |
| Gravity / focal point | `g:ce`, `g:noea`, `g:fp:0.8:0.2` | `center`, `northeast`, `fp:0.8:0.2` | Normalized `0..1` coordinates |
| Enlarge | `rs:fill:800:600:1` | `800x600,cover,enlarge` | Upscaling disabled by default |
| Trim borders | `tr:10` | `trim:10` | Threshold `0..=255` |
| Pad / letterbox | `bg:ffffff` + `pd:...` | `pad,bg:ffffff` | Supports `RRGGBB` or `RRGGBBAA` |
| Output format | `f:webp`, `f:avif`, `f:jpeg` | `webp`, `avif`, `jpeg`, `png`, `gif`, `tiff` | Use `auto` for RFC 9110 `Accept` negotiation |
| Placeholders | `f:blurhash` | `blurhash` or `thumbhash` | Returns `text/plain` |
| Quality | `q:82` | `q82` | `1..=100` |
| Max output bytes | `mb:50000` | `mb:50000` | Bounded quality convergence |
| Rotate / flip | `rot:90`, `fl:h` / `fl:v` | `r90`, `fh` / `fv` | EXIF auto-orient runs automatically |
| Filters | `bl:2.5`, `sh:1.2` | `blur:2.5`, `sharpen:1.2`, `grayscale` | Chained in deterministic order |
| Watermark | `wm:0.6:soea:8:8:0.05` | `wm:preset:0.6:southeast:8:8:0.05` | Named presets under `[watermarks.*]` |
| Keep EXIF / ICC | `sm:0` | `keepmeta` | Strips metadata & converts to sRGB by default |

## Environment Variable Mapping

| imgproxy | Vixel |
| --- | --- |
| `IMGPROXY_BIND` | `VIXEL_HOST` + `VIXEL_PORT` (or `PORT`) |
| `IMGPROXY_WORKERS` | `VIXEL_WORKERS` (auto-detected from cgroup v2 when `0`/unset) |
| `IMGPROXY_KEY` / `IMGPROXY_SALT` | `VIXEL_HMAC_KEYS` (comma-separated for zero-downtime rotation) |
| `IMGPROXY_ALLOW_ORIGIN` / hosts | `VIXEL_ALLOWED_HOSTS` (glob patterns, SSRF private-IP filter on by default) |
| `IMGPROXY_MAX_SRC_FILE_SIZE` | `VIXEL_MAX_SRC_MB` (default `32` MiB) |
| `IMGPROXY_MAX_SRC_RESOLUTION` | `VIXEL_MAX_SRC_PIXELS` (default `100_000_000`) & `VIXEL_MAX_SRC_DIMENSION` (`16384`) |
| `IMGPROXY_QUALITY` | `VIXEL_DEFAULT_QUALITY` (default `82`) |
| `IMGPROXY_ENABLE_WEBP_DETECTION` | `VIXEL_AUTO_WEBP` (default `true`) |
| `IMGPROXY_ENABLE_AVIF_DETECTION` | `VIXEL_AUTO_AVIF` (default `false`) |
| `IMGPROXY_PRESETS` | `VIXEL_PRESETS` (`name=spec;...` or JSON) |
| `IMGPROXY_ONLY_PRESETS` | `VIXEL_PRESETS_ONLY` (`true`/`false`) |
| `IMGPROXY_FALLBACK_IMAGE_URL` | `VIXEL_FALLBACK_IMAGE` + `VIXEL_FALLBACK_CACHE_TTL_SECS` |
| `IMGPROXY_USE_S3` / `GCS` / `ABS` | `VIXEL_S3_BUCKET`, `VIXEL_GCS_BUCKET`, `VIXEL_AZBLOB_CONTAINER` |
| `IMGPROXY_PROMETHEUS_BIND` | Built-in `GET /metrics` (+ `/healthz`, `/readyz`, `VIXEL_OTLP_ENDPOINT`) |

## Example Migration

**Before (`imgproxy`):**
```text
/signature/rs:fill:400:300:0/g:sm/q:82/f:webp/plain/https://picsum.photos/id/1025/1600/1200.jpg
```

**After (`vixel`):**
```text
/px/{sig}/400x300,smart,q82,webp/https://picsum.photos/id/1025/1600/1200.jpg
```
