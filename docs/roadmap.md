# Vixel Roadmap: Closing Key Feature Gaps vs. `libvips` & `imgproxy`

This document outlines the prioritized feature roadmap for **`TonPC64/vixel`** (from **`v0.4.0`** through **`v0.10.0`**) to close high-value functional gaps compared to `libvips` and `imgproxy`, while preserving Vixel's core strengths: **100% pure-Rust image codecs (zero C/C++ codec dependencies)**, a **~15 MB multi-arch container footprint**, and **strict, predictable memory usage**.

---

## 1. `v0.4.0` Baseline vs. `libvips` / `imgproxy`

| Area | Vixel (`v0.4.0` Baseline) | `libvips` / `imgproxy` | Gap Assessment |
| :--- | :--- | :--- | :--- |
| **Web/Mobile Photo Throughput & RAM** | **Wins** (34.5 req/s cold 12 MP, 275.9 MiB peak RAM, 0 OOMs in 128 MiB burst) | Higher RAM footprint (512.7 MiB peak) and larger container size | Vixel leads for standard web/CDN workloads. |
| **WebP Encoding** | **Lossless VP8L only** (`image::codecs::webp`, ignores `quality`) | Lossy VP8 + Lossless VP8L (`libwebp`) | **Resolved in `v0.5.0`** via `webp-lossy`. |
| **Content Negotiation (`auto`)** | `OutputFormat::Auto` + `Vary: Accept` (`substring` match) | Full RFC 9110 `Accept` quality-factor (`q=`) negotiation | **Resolved in `v0.5.0`**. |
| **Wide-Gamut Color (Display P3)** | 8-bit `L8` / `La8` / `Rgb8` / `Rgba8` pipeline; ICC ignored | Full `lcms2` ICC color profile management | **Resolved in `v0.5.0`** via `moxcms`. |
| **Watermarking & Overlays** | Text watermarks (`Operation::WatermarkText`, `wm:<preset>`) | Full multi-layer image & logo compositing | **Resolved in `v0.5.0`** (`Operation::WatermarkImage`). |
| **Content-Aware Cropping** | `FitMode::Smart` (Sobel + chroma + skin-tone + integral image) | `vips_smartcrop` (entropy + edges + skin tones + focal points) | **Resolved in `v0.6.0`** (Shannon entropy + `fp:x:y` anchors). |
| **AVIF & Next-Gen Formats** | JPEG, PNG, WebP, GIF, TIFF, HEIC/HEIF, SVG, AVIF, JXL decode | AVIF, SVG (`librsvg`), JPEG XL (`.jxl`), PDF | **Resolved in `v0.7.0`** (`rav1d` + `avif-parse`, `jxl-oxide`). |
| **Animated Media (GIF / WebP)** | Streaming O(single-frame) animated GIF & WebP resize | Frame-by-frame animated GIF/WebP resizing | **Resolved in `v0.7.0`** (`gif` + `image-webp`). |
| **Large Uncompressed PNG** | Row-by-row streaming scanline decode + resize (`>= 2.5 MP`) | Demand-driven scanline/tile streaming | **Resolved in `v0.7.0`** (`png::Reader::next_row()`). |

---

## 2. Prioritized Roadmap Items

### Priority 1: High-Impact CDN Core & Color Accuracy (`v0.5.0` — Shipped)

#### 1. Pure-Rust Lossy WebP Encoding (`webp-lossy`)
* **Previous `v0.4.0` state:** `src/engine/encode.rs` used `image::codecs::webp::WebPEncoder::new_lossless(out)` and ignored `quality`, producing multi-megabyte WebP files for photographs.
* **Why it matters:** Lossy VP8 encoding is essential for `OutputFormat::Auto` and `fmt=webp` to deliver smaller payloads than JPEG at `q=75..85`.
* **Pure-Rust Implementation:**
  * Integrated **`webp-lossy`** (`#![forbid(unsafe_code)]`, `MIT OR Apache-2.0`, SIMD-accelerated + VP8L compressed alpha, zero `libwebp` C dependency; chosen over AGPL-licensed `zenwebp` to preserve Vixel's `MIT` license and `rust-version = 1.88`).
  * Uses lossy VP8 encoding scaled by `quality` (`1..=100`) by default, and lossless VP8L when `lossless` is requested.

#### 2. RFC 9110 `Accept` Header `q=` Negotiation (`OutputFormat::Auto`)
* **Previous `v0.4.0` state:** `OutputFormat::Auto`, cache-key separation, and `Vary: Accept` shipped in `src/engine/ops.rs` and `src/server/negotiate.rs`, but `negotiate_auto_format()` checked `accept.contains("image/avif")` without parsing quality weights.
* **Why it matters:** Clients sending `image/avif;q=0` or `image/webp;q=1.0, image/avif;q=0.5` must have their weights and explicit rejections respected.
* **Pure-Rust Implementation:**
  * Upgraded `negotiate_auto_format()` in `src/server/negotiate.rs` with zero-allocation RFC 9110 media-range + `q=` weight parsing (`image/avif`, `image/webp`, `image/*`, `*/*`), breaking ties by server preference (`AVIF > WebP > origin`).

#### 3. ICC Color Profile Conversion (Display P3 / AdobeRGB $\to$ sRGB) & Metadata Toggle
* **Previous `v0.4.0` state:** `src/engine/decode.rs` hardcoded `"srgb"` for RGB images and ignored embedded ICC profiles; `TransformRequest::strip_metadata = false` was not wired into encoders.
* **Why it matters:** Modern iPhone/Android photos (JPEG, PNG, WebP, HEIC) frequently use **Display P3**. Stripping ICC chunks without converting gamut washes out colors on web displays.
* **Pure-Rust Implementation:**
  * Integrated **`moxcms`** (pure-Rust, SIMD-accelerated color management).
  * Extracts embedded ICC profiles during decode (JPEG APP2, PNG `iCCP`, WebP `ICCP`, HEIF `colr` `prof`/`rICC`), transforms wide-gamut buffers to sRGB in-place before resize/encode, surfaces real color space in `/info`, and honors `strip_metadata = false` when requested.

#### 4. Image Watermark & Overlay Compositing (`Operation::WatermarkImage`)
* **Previous `v0.4.0` state:** `Operation::WatermarkText` (`src/engine/watermark.rs`) rendered anti-aliased TTF/bitmap text watermarks in-place, but image/logo overlays were not supported.
* **Why it matters:** E-commerce marketplaces, publishers, and media CDNs stamp brand logos, badges, and play icons dynamically onto cached images.
* **Pure-Rust Implementation:**
  * Added `Operation::WatermarkImage` and extended `WatermarkPreset` (`src/config.rs`) to support local paths or allowlisted remote/S3 sources cached in Vixel's `moka` L1 cache.
  * Supports alpha blending across `L8` / `La8` / `Rgb8` / `Rgba8`, proportional scaling relative to the target canvas, and `Gravity` + pixel/percentage `x`/`y` offsets, accounted for in `planner.rs`.

---

### Priority 2: Smart Cropping v2, Vector Media & Frontend Ergonomics (`v0.6.0` — Shipped)

#### 5. Smart Crop v2: Shannon Entropy & Focal-Point Anchors (`fp:x:y`)
* **Current state:** `FitMode::Smart` (`src/engine/smartcrop.rs`) already computes Sobel edge + saturation + skin-tone energy over a $\le 96\text{px}$ grid via a 2D integral image.
* **Why it matters:** Adding local Shannon entropy improves crops on textured subjects without sharp Sobel edges (foliage, fabric, hair), while `fp:x:y` focal points give CMS editors deterministic subject control.
* **Pure-Rust Implementation:**
  * Add local entropy scoring to `find_smart_crop()` and add `Gravity::FocalPoint { x: f32, y: f32 }` (`fp:0.5:0.3` proxy option) while preserving sub-millisecond execution on scaled IDCT buffers.

#### 6. Sandboxed SVG Rasterization (`resvg` + `tiny-skia`)
* **Why it matters:** Design systems store brand logos and icons as `.svg` in S3/HTTP origins and request rasterized WebP/AVIF/PNG variants at arbitrary dimensions (`?w=256&fmt=webp`).
* **Pure-Rust Implementation:**
  * Integrate **`resvg` + `tiny-skia`** behind a Cargo `svg` feature (default-enabled on server/CLI, optional for minimal/WASM builds).
  * Enforce strict XML/node limits, disable external file/network references, rasterize directly to target dimensions, and account for working RGBA bytes in `planner.rs`.
  * Keep system fonts opt-in (mounted font directory) so the ~15 MB container size is unaffected.

#### 7. BlurHash & Tiny LQIP Generation
* **Why it matters:** Modern web frameworks (Next.js, Nuxt, Astro) request compact BlurHash strings or tiny inline LQIP placeholders directly from their image proxy.
* **Pure-Rust Implementation:**
  * Integrate **`blurhash`** over Vixel's 1/8 scaled IDCT decode buffer (completing in $< 1\text{ ms}$ with $< 256\text{ KiB}$ scratch RAM), exposed via proxy/REST option (`blurhash` / `fmt=blurhash`) and cached in L1/L2.

---

### Priority 3: Next-Gen Decoders, Streaming PNG & Animated Media (`v0.7.0` — Shipped)

#### 8. Pure-Rust AVIF Input Decoding
* **Current state:** Vixel encodes AVIF (`ravif`) and decodes HEIC (`heifer`), but cannot decode `.avif` source images (`image`'s `avif-native` pulls in C `dav1d`).
* **Why it matters:** User uploads and upstream CDNs increasingly store originals as `.avif` that still require resizing or fallback transcoding to WebP/JPEG for legacy clients.
* **Pure-Rust Implementation:**
  * Integrate a pure-Rust AVIF decoder (e.g., `rav1d-safe`-based crate, verifying `MIT`/`Apache-2.0` license compatibility) with header dimension sniffing (`sniff_header`) and strict `memory_semaphore` pixel-budget enforcement.

#### 9. Row-by-Row Streaming Decode & Resize for Large PNGs
* **Why it matters:** JPEGs shrink-on-decode via scaled IDCT (~1.82 MiB peak heap for 12 MP), whereas large uncompressed PNG screenshots currently allocate a full `width * height * bpp` buffer in RAM.
* **Pure-Rust Implementation:**
  * Use the **`png`** crate's `Reader::next_row()` scanline API feeding a streaming ring-buffer resizer when `Resize` is the first geometric operation and the PNG is non-interlaced (checking the IHDR interlace byte in `planner.rs` before applying the lower streaming memory estimate).

#### 10. Pure-Rust JPEG XL (`.jxl`) Input Decoding (`jxl-oxide`)
* **Why it matters:** JPEG XL is a flagship next-generation format supported by `libvips`/`imgproxy` for high-fidelity archival and photography origins.
* **Pure-Rust Implementation:**
  * Integrate **`jxl-oxide`** behind a Cargo `jxl` feature (default-enabled on server/CLI) to sniff headers, handle XYB/ICC $\to$ sRGB conversion, and transcode `.jxl` inputs into AVIF, WebP, PNG, or JPEG.

#### 11. Streaming Animated GIF & Animated WebP Resizing
* **Why it matters:** Social platforms and messaging apps need on-the-fly resizing and GIF $\to$ Animated WebP transcoding without OOM spikes.
* **Pure-Rust Implementation:**
  * Combine the **`gif`** crate and a permissive (`MIT`/`Apache-2.0`) WebP animation demux/mux implementation with `fast_image_resize` to composite, resize, and encode frames sequentially.
  * Enforce `max_animation_frames`, a total-pixel-across-frames cap (`width * height * frames`), and encode timeouts alongside the memory semaphore.

---

### Priority 4: Perceptual Optimization & E-Commerce Transforms (`v0.8.0`)

#### 12. Lossy Palette PNG Quantization (`quantette`)
* **Why it matters:** Transparent UI graphics, logos, and product cutouts exported as 32-bit RGBA PNGs are often 3–4× larger than needed when WebP/AVIF isn't requested.
* **Pure-Rust Implementation:**
  * Integrate **`quantette`** (pure-Rust, SIMD-friendly, `MIT OR Apache-2.0`) to quantize RGBA8 buffers into 8-bit indexed PNGs (`palette` + `tRNS`) when `quality < 100` or `png_quantize=true` is set.
  * Account for quantization scratch buffers in `planner.rs` and keep lossless 32-bit PNG as the default when `lossless=true`.

#### 13. Auto-Quality & Strict `max_bytes` Budgets
* **Why it matters:** Publishers and marketplaces often need guaranteed payload ceilings (e.g., $< 80\text{ KiB}$ for hero cards or OG images) without manually tuning `quality` per image.
* **Pure-Rust Implementation:**
  * Add `max_bytes: Option<usize>` to `TransformRequest` with a bounded binary search (max 4–5 encode passes, strictly gated by request deadline/timeout) over encoder quality (`min_quality..=max_quality`).
  * Optionally add perceptual auto-quality targeting (e.g., via pure-Rust `ssimulacra2` or lightweight structural similarity) behind an opt-in Cargo feature so default binary size stays minimal.

#### 14. E-Commerce Geometry: Auto-Trim, Pad/Extend & Alpha Flattening
* **Why it matters:** Product catalogs frequently contain uneven white/transparent margins or require uniform aspect-ratio canvases without cropping the item itself.
* **Pure-Rust Implementation:**
  * Add `Operation::Trim { threshold, color }` to strip uniform border rows/columns before resize.
  * Add `Operation::Extend` / `FitMode::Pad` and `background: Option<[u8; 4]>` to flatten transparent inputs cleanly onto solid brand colors (e.g., transparent PNG $\to$ JPEG).

#### 15. ThumbHash Placeholder Output
* **Why it matters:** Unlike BlurHash, ThumbHash preserves aspect ratio and alpha transparency in ~25 bytes, making it the preferred LQIP format for modern React/Vue/Astro frontends.
* **Pure-Rust Implementation:**
  * Integrate **`thumbhash`** alongside `blurhash`, running over the $\le 100\text{px}$ scaled IDCT buffer in $< 1\text{ ms}$ and exposing `fmt=thumbhash` / `/info?thumbhash=1`.

---

### Priority 5: HTTP/CDN Protocol Polish & Multi-Cloud Ops (`v0.9.0` — Shipped)

#### 16. Conditional Requests (`ETag` / `304`) & Fallback Images
* **Why it matters:** Reduces origin bandwidth and CPU re-encoding when CDNs revalidate cached assets, and prevents broken `<img>` tags on upstream `404`/timeout.
* **Pure-Rust Implementation:**
  * Derive deterministic `ETag` headers from `(origin_etag_or_hash, canonical_transform_key, vixel_cache_version)` and return `304 Not Modified` on `If-None-Match` matches.
  * Support a configured local/cached fallback image (and optional `fallback=1` URL flag) returned with short `Cache-Control` TTLs on upstream fetch failures.

#### 17. Named Presets & "Presets-Only" Security Mode
* **Why it matters:** Teams that don't want to manage HMAC URL signing on every frontend still need protection against arbitrary-dimension cache-busting attacks.
* **Pure-Rust Implementation:**
  * Support named transform aliases in `AppConfig` (e.g., `preset:avatar`, `preset:product_card`) that expand into validated `Vec<Operation>` pipelines.
  * Add a `presets_only: bool` server flag that rejects any ad-hoc transform parameters not defined in config.

#### 18. Production Observability & Graceful Lifecycle
* **Why it matters:** Teams running `vixel-server` in Kubernetes or Nomad need visibility into memory-semaphore backpressure and cache efficiency before scaling out.
* **Pure-Rust Implementation:**
  * Expose a Prometheus `/metrics` endpoint (L1/L2 hit ratio, singleflight coalesced count, pixel-semaphore wait duration, per-stage decode/resize/encode histograms, upstream error counts) plus optional OpenTelemetry (`otlp`) tracing behind a Cargo feature.
  * Add dedicated `/healthz` (liveness), `/readyz` (readiness, checking L2/origin connectivity), `vixel config validate` for CI, and graceful `SIGTERM` connection draining.

#### 19. Multi-Cloud Origins (GCS & Azure Blob)
* **Why it matters:** OpenDAL already powers Vixel's L2 cache, so exposing GCS and Azure Blob as first-class source origins unlocks GCP/Azure teams with minimal code.
* **Pure-Rust Implementation:**
  * Wire OpenDAL's `gcs` and `azblob` services behind Cargo features with workload-identity / ambient credential support alongside S3 and local jailed roots.

---

### Priority 6: Hardening, Fuzzing & Ecosystem DX (`v0.10.0` — Pre-1.0 Runway)

#### 20. Continuous Decoder & Sniffer Fuzzing (`cargo-fuzz`)
* **Why it matters:** Before stabilizing `v1.0.0`, continuous fuzzing across every untrusted input parser validates Vixel's "default-safe, zero-C-dependency" security claim.
* **Pure-Rust Implementation:**
  * Add `fuzz/` targets for `sniff_header`, URL/option parsers, SVG sanitizer, ICC extraction, and all pure-Rust decoders (HEIC, AVIF, JXL, PNG, JPEG, WebP, GIF) run nightly in GitHub Actions (or OSS-Fuzz).

#### 21. Official URL-Signing SDKs & Migration Docs
* **Why it matters:** Lowers adoption friction for non-Rust backend teams replacing `imgproxy` or `Thumbor`.
* **Deliverables:**
  * Publish tiny, zero-dependency HMAC-SHA256 URL-signing packages (or copy-paste reference modules) for **TypeScript/Node.js**, **Go**, and **Python**.
  * Document an `imgproxy` $\to$ `vixel` option mapping guide and benchmark-backed sizing guide for 128 MiB / 256 MiB / 512 MiB containers.

#### 22. Distribution & Edge Runtime Templates
* **Why it matters:** Makes installing and deploying Vixel a one-liner across dev laptops, Kubernetes clusters, and edge runtimes.
* **Deliverables:**
  * Homebrew tap (`brew install TonPC64/tap/vixel`), official Kubernetes Helm chart with cgroup-aware defaults, and starter templates for `@tonpc64/vixel-wasm` on Cloudflare Workers / Deno / Vite.

---

## 3. Release & Milestone Plan

| Target Milestone | Theme | Tracking Issues / Scope | Pure-Rust Crates / Tooling |
| :--- | :--- | :--- | :--- |
| **[`v0.5.0`](https://github.com/TonPC64/vixel/milestone/1)** *(Shipped)* | **CDN Core & Color Accuracy** | [#2](https://github.com/TonPC64/vixel/issues/2) Lossy WebP encode, [#3](https://github.com/TonPC64/vixel/issues/3) RFC 9110 `Accept` `q=` negotiation, [#4](https://github.com/TonPC64/vixel/issues/4) ICC (Display P3 $\to$ sRGB) + `strip_metadata`, [#6](https://github.com/TonPC64/vixel/issues/6) `Operation::WatermarkImage` | `webp-lossy`, `moxcms` |
| **[`v0.6.0`](https://github.com/TonPC64/vixel/milestone/2)** *(Shipped)* | **Smart Media, Vector & LQIP** | [#5](https://github.com/TonPC64/vixel/issues/5) SmartCrop v2 (Shannon entropy + `fp:x:y`), [#7](https://github.com/TonPC64/vixel/issues/7) SVG rasterization, [#8](https://github.com/TonPC64/vixel/issues/8) BlurHash / LQIP output | `resvg`, `tiny-skia`, `blurhash` |
| **[`v0.7.0`](https://github.com/TonPC64/vixel/milestone/3)** *(Shipped)* | **Next-Gen & Streaming Formats** | [#9](https://github.com/TonPC64/vixel/issues/9) Pure-Rust AVIF decode, [#10](https://github.com/TonPC64/vixel/issues/10) Streaming PNG decode, [#11](https://github.com/TonPC64/vixel/issues/11) JPEG XL decode, [#12](https://github.com/TonPC64/vixel/issues/12) Animated GIF/WebP | `rav1d`, `avif-parse`, `png`, `jxl-oxide`, `gif`, `image-webp` |
| **[`v0.8.0`](https://github.com/TonPC64/vixel/milestone/4)** *(Shipped)* | **Perceptual Opt & E-Commerce** | [#18](https://github.com/TonPC64/vixel/issues/18) Lossy PNG quantization, [#19](https://github.com/TonPC64/vixel/issues/19) `max_bytes` / auto-quality, [#20](https://github.com/TonPC64/vixel/issues/20) Auto-trim/pad/flatten, [#21](https://github.com/TonPC64/vixel/issues/21) ThumbHash | `quantette`, `thumbhash`, `ssimulacra2` (opt-in) |
| **[`v0.9.0`](https://github.com/TonPC64/vixel/milestone/5)** *(Shipped)* | **CDN Protocol & Multi-Cloud Ops** | [#22](https://github.com/TonPC64/vixel/issues/22) `ETag`/`304` & fallback images, [#23](https://github.com/TonPC64/vixel/issues/23) Named presets & `presets_only`, [#24](https://github.com/TonPC64/vixel/issues/24) Prometheus/OTLP & probes, [#25](https://github.com/TonPC64/vixel/issues/25) GCS/Azure origins | `metrics` / `prometheus`, OpenDAL (`gcs`, `azblob`) |
| **[`v0.10.0`](https://github.com/TonPC64/vixel/milestone/6)** *(Shipped)* | **Hardening & Ecosystem DX** | [#26](https://github.com/TonPC64/vixel/issues/26) `cargo-fuzz` suite, [#27](https://github.com/TonPC64/vixel/issues/27) TS/Go/Python signing SDKs & migration docs, [#28](https://github.com/TonPC64/vixel/issues/28) Homebrew, Helm chart & Edge WASM templates | `cargo-fuzz`, Helm, Homebrew |

---

## 4. Intentional Non-Goals (Keeping Vixel Lean)

To protect Vixel's **~15 MB container size**, **fast cold-start**, and **zero C/C++ codec security surface** (note: native builds link `mimalloc` solely as the global allocator, while 100% of media parsers/codecs remain safe Rust), the following `libvips` features are intentionally excluded:
* Scientific & medical formats (FITS, OpenSlide whole-slide microscopy, Radiance HDR)
* Prepress CMYK-to-CMYK print separation and 32-bit float pipelines
* Deep-Zoom multi-thousand-tile pyramid generation (`dzsave`)
* PDF rendering (requires heavy C/C++ engines like Poppler/PDFium)
