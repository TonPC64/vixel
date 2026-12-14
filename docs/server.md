# Serve images over HTTP with Vixel

Run Vixel as an HTTP server to transform images, return source metadata, or serve signed image URLs. Clients can upload images or refer to sources the server can access.

## Start the server

Run the published container on Linux amd64 or arm64. The `latest` tag uses Alpine 3.24.

```sh
docker run --rm --name vixel -p 127.0.0.1:8080:8080 ghcr.io/tonpc64/vixel:latest
```

If you installed a native release, start `vixel-server` directly. The native archive and installers include both Vixel binaries. [Native installation](cli.md#install-the-cli)

```sh
vixel-server serve --host 127.0.0.1 --port 8080
```

For a source installation, run `cargo install --path . --locked --bin vixel-server` from your Vixel checkout. Use the stable Rust toolchain and install NASM on x86_64.

In a second terminal, check that the server responds. The JSON response includes worker, memory, and SIMD information.

```sh
curl -fsS http://localhost:8080/health
```

## Resize an image

Get a remote photo and write the response to `pug.webp`. `nocrop=true` fits the photo inside the requested dimensions.

```sh
curl -fsSG http://localhost:8080/resize \
  --data-urlencode 'url=https://picsum.photos/id/1025/1600/1200.jpg' \
  --data 'width=400&height=300&nocrop=true&type=webp' \
  -o pug.webp
```

To send a local file, put its raw bytes in the POST body. You can also upload a multipart image with `-F 'file=@photo.jpg'`.

```sh
curl -fsS --data-binary @photo.jpg \
  'http://localhost:8080/resize?width=400&height=300&nocrop=true&type=webp' \
  -o photo-small.webp
```

Action endpoints also accept `file=` for a path under `VIXEL_FS_ROOT` and `s3=` for an object in configured S3 storage. If `VIXEL_API_KEYS` is set, include `X-API-Key` or `Authorization: Bearer` with your key.

## Inspect image metadata

Use `/info` with a source query or uploaded image. The server reads image metadata without decoding pixels.

```sh
curl -fsSG http://localhost:8080/info \
  --data-urlencode 'url=https://picsum.photos/id/1015/1920/1080.jpg'

curl -fsS --data-binary @photo.jpg http://localhost:8080/info
```

The JSON includes `width`, `height`, `type`, `space`, `hasAlpha`, `channels`, and EXIF `orientation` (pass `?blurhash=true` to also compute and include `"blurhash"`). The dimensions describe the source before EXIF rotation. Supported `"type"` values include `jpeg`, `png`, `webp`, `gif`, `tiff`, `heic`, `heif`, `avif`, `jxl`, and `svg`. For WebP, GIF, and TIFF, `space`, `hasAlpha`, and `channels` use format defaults. Sandboxed `.svg` and `.svgz` inputs report `"type": "svg"` with their intrinsic `viewBox` dimensions (`VIXEL_SVG_FONTS_DIR` / `svg_fonts_dir` optionally loads `.ttf`/`.otf` fonts for `<text>` nodes).

## Next-gen & animated formats (`v0.7.0+`)

- **AVIF & JPEG XL (`.avif`, `.jxl`)**: Decoded natively in pure Rust (`rav1d` + `avif-parse` for 8/10/12-bit AVIF; `jxl-oxide` + `moxcms` for `.jxl` bare codestreams and containers) and transcoded to JPEG, PNG, WebP, AVIF, GIF, TIFF, or BlurHash.
- **Large non-interlaced PNGs**: When `resize` is the first geometric operation and the source exceeds 2.5 MP, Vixel streams scanlines row-by-row via `png::Reader::next_row()` instead of buffering the full uncompressed frame.
- **Animated GIF & Animated WebP**: Multi-frame GIFs and Animated WebPs resize frame-by-frame in O(single-frame) memory (`max_animation_frames`, `max_animation_pixels`, and `animation_timeout_ms` guardrails). With `type=auto`, Vixel preserves animation—preferring Animated WebP when `Accept: image/webp` is negotiated and falling back to Animated GIF.

## Convert HEIC and HEIF photos

Vixel v0.3.0 and newer accept HEIC and HEIF still photos as input. For these files, `/info` reports the displayed dimensions after container transforms, with `orientation` set to `1`.

```sh
curl -fsS --data-binary @IMG_1234.HEIC http://localhost:8080/info
curl -fsS --data-binary @IMG_1234.HEIC \
  'http://localhost:8080/fit?width=800&height=600&type=webp' -o thumbnail.webp
```

With `type=auto`, Vixel uses the negotiated output format or falls back to JPEG for HEIC and HEIF inputs.

## Chain transforms in one request

Send an ordered JSON array as the `operations` parameter to `/pipeline`. Vixel decodes the source once and encodes the final image once. The following request crops the photo, sharpens it, and adds a text watermark before writing WebP.

```sh
curl -fsSG http://localhost:8080/pipeline \
  --data-urlencode 'url=https://picsum.photos/id/237/1200/800.jpg' \
  --data-urlencode 'operations=[
    {"operation":"smartcrop","params":{"width":600,"height":600}},
    {"operation":"sharpen","params":{"sigma":1.0}},
    {"operation":"watermark","params":{"text":"Vixel","opacity":0.7}},
    {"operation":"convert","params":{"type":"webp"}}
  ]' -o final.webp
```

The transform endpoints are `/resize`, `/fit`, `/enlarge`, `/crop`, `/smartcrop`, `/extract`, `/thumbnail`, `/rotate`, `/autorotate`, `/flip`, `/flop`, `/blur`, `/sharpen`, `/grayscale`, `/watermark`, `/watermarkimage`, `/blurhash`, `/thumbhash`, and `/convert`. Use `/health` for detailed runtime telemetry, `/healthz` and `/readyz` for Kubernetes liveness and readiness probes, and `/metrics` for Prometheus metrics.

## Serve a mounted image directory

Create an `images` directory and put `banner.jpg` in it. Start the container with the directory mounted read-only. Stop the previous server first if it uses port 8080.

```sh
docker run --rm --name vixel -p 127.0.0.1:8080:8080 \
  -v "$PWD/images:/images:ro" -e VIXEL_FS_ROOT=/images \
  ghcr.io/tonpc64/vixel:latest
```

Request a path relative to the configured root.

```sh
curl -fsS 'http://localhost:8080/fit?file=banner.jpg&width=600&height=400&type=jpeg' \
  -o banner-small.jpg
```

## Sign a proxy URL

Set `VIXEL_HMAC_KEYS` when starting the server and use one of those keys to sign each proxy path. The following Docker setup also restricts remote hosts and caps container resources. If the earlier container is still running, stop it with `docker stop vixel`.

```sh
export VIXEL_SIGN_KEY="$(openssl rand -hex 32)"
docker run -d --name vixel -p 127.0.0.1:8080:8080 \
  --cpus=2 --memory=512m --restart unless-stopped \
  -e "VIXEL_HMAC_KEYS=$VIXEL_SIGN_KEY" \
  -e VIXEL_ALLOWED_HOSTS='picsum.photos,*.picsum.photos' \
  -e VIXEL_AUTO_WEBP=true \
  ghcr.io/tonpc64/vixel:latest

signed_path=$(docker run --rm -e VIXEL_SIGN_KEY ghcr.io/tonpc64/vixel:latest \
  sign '400x300,smart,q85/https://picsum.photos/id/1025/1600/1200.jpg')
curl -fsS "http://localhost:8080${signed_path}" -o signed-image.jpg
```

With a native install, run `vixel-server sign` with the same payload and `VIXEL_SIGN_KEY` environment variable, or pass the key with `--key`. Append the resulting `/px/...` path to your server's URL for use in an `<img>` tag.

Use comma-separated options before the source URL.

- Dimensions can be `300x200`, `300x` for width, `x200` for height, `300` for a square, or `0.5x` for a scale factor.
- Fit options include `cover`, `contain`, `pad` (or `letterbox`, paired with `bg:<RRGGBB|RRGGBBAA>`), `smart` (Sobel edge + Shannon entropy + skin/chroma scoring), `exact`, and `enlarge`. Use `trim` or `trim:<0..255>` to strip uniform margins before resizing. The default fit is `cover`; use `center`, `top`, `bottom`, a compass direction, a corner such as `northeast`, or a normalized focal point `fp:<0..1>:<0..1>` (e.g. `fp:0.8:0.2`) to position the crop.
- Use `q80` for quality, `mb:<bytes>` for `max_bytes` bounded-quality convergence, `lossless` for lossless WebP (VP8L), `keepmeta` to preserve EXIF/ICC metadata, `lqip` for a compact 32×32 `q40` placeholder image, `r90`, `r180`, or `r270` to rotate, and `fh` or `fv` to flip. Filters and overlays include `blur:2.5`, `sharpen:1.2`, `grayscale`, and `wm:<preset>` (or `wm:<preset>:<opacity>:<pos>:<dx>:<dy>:<scale>` for text or image overlays).
- Output formats include `jpeg`, `png`, `webp`, `avif`, `gif`, `tiff`, `blurhash` (or `blurhash:<1..9>x<1..9>`), and `thumbhash` (returned as `text/plain; charset=utf-8`; `/info?thumbhash=true` also includes `"thumbhash"` in JSON). Use `auto` to negotiate WebP or AVIF via RFC 9110 `Accept` quality-factor (`q=`) weights when enabled in the server configuration (`Vary: Accept` is attached automatically).
- Wide-gamut inputs (Display P3, AdobeRGB, Rec.2020) are automatically converted to sRGB during decode and reported in `/info` (`"space"`).
- Sources can be HTTP URLs, paths such as `fs:///banner.jpg` under the configured filesystem root, S3 URLs (`s3://bucket/key.jpg`), Google Cloud Storage URLs (`gs://bucket/key.jpg`, configured via `[gcs]` / `VIXEL_GCS_*`), or Azure Blob Storage URLs (`azblob://container/key.jpg`, configured via `[azblob]` / `VIXEL_AZBLOB_*`).
- Named proxy presets can be defined under `[presets]` (e.g. `avatar = "128x128,smart,webp,q80"`) or via `VIXEL_PRESETS` (`avatar=128x128,smart,webp,q80;hero=1600x900,cover,avif,q75` or JSON) and referenced as `preset:avatar` (optionally combined with extra tokens). Set `presets_only = true` (`VIXEL_PRESETS_ONLY=true`) to reject arbitrary non-preset transforms with `403 Forbidden`.
- Configure `fallback_image` (`VIXEL_FALLBACK_IMAGE`) and `fallback_cache_ttl_secs` (`VIXEL_FALLBACK_CACHE_TTL_SECS`) to serve a placeholder image with `X-Vixel-Fallback: 1` and a short-TTL `Cache-Control` header instead of `404`/`502` on missing or failed upstream fetches.

Setting `VIXEL_HMAC_KEYS` disables unsigned proxy paths by default. On trusted internal networks, set `VIXEL_ALLOW_UNSIGNED=true` to allow `/px/unsafe/{options}/{source}`.

### Security Modes (`dev` vs `public`)

Vixel supports an explicit `security_mode` setting (`VIXEL_SECURITY_MODE`):

- **`dev` (default):** Keeps local development convenient—unsigned `/px/unsafe/...` requests and unauthenticated REST calls are accepted when `hmac_keys` / `api_keys` are empty, and `vixel-server` logs startup warnings for any unauthenticated public-facing routes.
- **`public`:** Fail-closed mode for internet-facing deployments. `vixel-server` refuses to start unless `allow_unsigned = false`, `hmac_keys` (`VIXEL_HMAC_KEYS`) has at least one key, and `api_keys` (`VIXEL_API_KEYS`) has at least one key. The Helm chart (`charts/vixel/values.yaml`) defaults `VIXEL_SECURITY_MODE="public"` so it cannot silently run as an open proxy.

When migrating an existing deployment to `security_mode = "public"`:
1. Generate and configure `VIXEL_HMAC_KEYS` (replacing any `/px/unsafe/...` URLs with signed `/px/<sig>/...` URLs).
2. Generate and configure `VIXEL_API_KEYS` and pass `X-API-Key: <key>` or `Authorization: Bearer <key>` on REST requests (`/resize`, `/pipeline`, `/info`, etc.).
3. Set `VIXEL_ALLOWED_HOSTS` to restrict remote HTTP fetch targets.
4. Restrict `/health`, `/metrics`, and `/openapi.json` at your reverse proxy, Ingress, or network policy—probes and metrics endpoints stay exempt from `api_keys` so orchestrators and Prometheus can reach them.

### Request Rate & Concurrency Controls

Configure per-client rate and concurrency limits to protect public deployments from abuse and upstream fetch spikes:

- `rate_limit_rps` (`VIXEL_RATE_LIMIT_RPS`): sustained requests per second per client identity (token bucket). Unset/`0` disables rate limiting.
- `rate_limit_burst` (`VIXEL_RATE_LIMIT_BURST`, default `20`): token-bucket burst capacity.
- `max_concurrent_per_client` (`VIXEL_MAX_CONCURRENT_PER_CLIENT`): maximum simultaneous in-flight `/px` and REST transform requests per client identity.
- `trust_proxy_headers` (`VIXEL_TRUST_PROXY_HEADERS`, default `false`): keeps `X-Forwarded-For` and `X-Real-IP` untrusted by default so clients cannot spoof their IP. Enable only when `vixel-server` sits behind a trusted ingress/proxy that overwrites forwarding headers.

**Client identity:** If an API key header (`X-API-Key`, `API-Key`, or `Authorization: Bearer`) is present, quotas are keyed by a `blake3` hash of that key; otherwise they are keyed by the trusted forwarded IP (if `trust_proxy_headers = true`) or the TCP peer IP.

**Retry policy & exemptions:** Exceeded limits return `429 Too Many Requests` with `Retry-After: <seconds>` and `Cache-Control: no-store`. Clients should honor `Retry-After` (or exponential backoff with jitter). `/health`, `/healthz`, `/readyz`, `/metrics`, `/openapi.json`, and `/` are exempt from user quotas.

**Recommended public starting values:** `VIXEL_RATE_LIMIT_RPS=20`, `VIXEL_RATE_LIMIT_BURST=40`, `VIXEL_MAX_CONCURRENT_PER_CLIENT=8` (tune up or down based on `workers` and CDN cache hit ratio).

## Configure and inspect the server

Use `--config` or `-C` to load a custom TOML file. [Example configuration](../config.example.toml)

```sh
vixel-server --config config.toml config validate
vixel-server --config config.toml serve --port 8080
vixel-server doctor
```

To enable distributed tracing over OTLP/HTTP, set `VIXEL_OTLP_ENDPOINT` (or `OTEL_EXPORTER_OTLP_ENDPOINT`) to your collector endpoint (e.g., `http://localhost:4318/v1/traces`); when unset, OTLP export stays inactive with zero overhead.
```

Use `bench` to measure HTTP throughput and latency against a running server. This example uses a signed proxy path from the previous section.

```sh
vixel-server bench --url "http://localhost:8080${signed_path}" -c 64 -d 10
```

## Choose a container image

All published variants support Linux amd64 and arm64. Use a full version tag to pin a release.

| Runtime | Tags |
| --- | --- |
| Alpine 3.24 | `latest`, `alpine`, `alpine3.24`, `0.10.0-alpine`, `0.10.0-alpine3.24` |
| Other Alpine versions | `alpine3.23`, `alpine3.22`, `alpine3.21`, and versioned tags such as `0.10.0-alpine3.23` |
| Debian Distroless | `debian`, `bookworm`, and versioned tags such as `0.10.0` and `0.10.0-bookworm` |

Run these commands from the Vixel checkout to build the images locally or start the Compose stack. The `full` Compose profile adds Redis and MinIO.

```sh
docker build -f Dockerfile -t vixel:bookworm .
docker build -f Dockerfile.alpine --build-arg ALPINE_VERSION=3.24 -t vixel:alpine .
docker compose up -d
```

## Deploy to a cloud platform

Vixel reads the platform's `PORT` variable. Confirm that the GHCR package is public if your platform pulls the published image without registry credentials.

| Platform | Deploy | Configuration |
| --- | --- | --- |
| Render | [![Deploy to Render](https://render.com/images/deploy-to-render-button.svg)](https://render.com/deploy?repo=https://github.com/TonPC64/vixel) | [render.yaml](../render.yaml) |
| Google Cloud Run | [![Run on Google Cloud](https://deploy.cloud.run/button.svg)](https://deploy.cloud.run/?git_repo=https://github.com/TonPC64/vixel) | [Deployment script](../scripts/deploy-gcp.sh) |
| Railway | [![Deploy on Railway](https://railway.com/button.svg)](https://railway.com/new/template?template=https://github.com/TonPC64/vixel) | [railway.json](../railway.json) |
| DigitalOcean | [![Deploy to DO](https://www.deploytodo.com/do-btn-blue.svg)](https://cloud.digitalocean.com/apps/new?repo=https://github.com/TonPC64/vixel/tree/main) | [Deployment template](../.do/deploy.template.yaml) |

On Google Cloud Run, deploy through Artifact Registry with the supplied script or build directly from the checkout.

```sh
./scripts/deploy-gcp.sh YOUR_PROJECT_ID asia-southeast1
```

```sh
gcloud run deploy vixel \
  --source . \
  --project YOUR_PROJECT_ID \
  --region asia-southeast1 \
  --execution-environment gen2 \
  --memory 512Mi \
  --allow-unauthenticated
```

On Fly.io, use the supplied `fly.toml`, which configures idle machines to stop.

```sh
fly launch --copy-config --yes
```
