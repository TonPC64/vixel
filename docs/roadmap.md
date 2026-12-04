# Vixel Feature Roadmap (`v0.5.0` – `v0.7.0`)

This document tracks the prioritized roadmap for **`TonPC64/vixel`** (building on **`v0.4.0`**) to close high-value functional gaps vs. `libvips` and `imgproxy` while preserving Vixel's architectural invariants: **100% pure-Rust image codecs**, a **~15 MB multi-arch container footprint**, and **deterministic byte-weighted memory admission control**.

---

## 1. `v0.4.0` Baseline vs. `libvips` / `imgproxy`

| Area | Vixel (`v0.4.0` Current) | `libvips` / `imgproxy` | Gap Assessment |
| :--- | :--- | :--- | :--- |
| **Web/Mobile Photo Throughput & RAM** | **Wins** (34.5 req/s cold 12 MP, 275.9 MiB peak RAM, 0 OOMs in 128 MiB burst) | Higher RAM footprint (512.7 MiB peak) and larger container size | Vixel leads for standard web/CDN workloads. |
| **WebP Encoding** | **Lossless VP8L only** (`image::codecs::webp`, ignores `quality`) | Lossy VP8 + Lossless VP8L (`libwebp`) | **Critical CDN gap** (`format=auto` WebP photos are oversized without lossy VP8). |
| **Content Negotiation (`auto`)** | `OutputFormat::Auto` + `Vary: Accept` implemented (`substring` match) | Full RFC 9110 `Accept` quality-factor (`q=`) negotiation | **High-priority polish** (`q=` weight & `q=0` exclusion parsing). |
| **Wide-Gamut Color (Display P3)** | 8-bit `L8` / `La8` / `Rgb8` / `Rgba8` pipeline; ICC ignored | Full `lcms2` ICC color profile management | **High-priority mobile gap** (iPhone Display P3 HEIC/JPEG photos). |
| **Watermarking & Overlays** | Text watermarks (`Operation::WatermarkText`, `wm:<preset>`) | Full multi-layer image & logo compositing | **High-priority CDN gap** for e-commerce & media sites. |
| **Content-Aware Cropping** | `FitMode::Smart` (Sobel + chroma + skin-tone + integral image) | `vips_smartcrop` (entropy + edges + skin tones + focal points) | **Medium-priority enhancement** (Shannon entropy + `fp:x:y` anchors). |
| **AVIF & Next-Gen Formats** | JPEG, PNG, WebP, GIF, TIFF, HEIC/HEIF decode; AVIF encode only | AVIF decode, SVG (`librsvg`), JPEG XL (`.jxl`), PDF | **Medium-priority gap** (AVIF decode, SVG, and JXL most relevant). |
| **Animated Media (GIF / WebP)** | Still images only (flattens to first frame) | Frame-by-frame animated GIF/WebP resizing | **Medium-priority gap** for social & UGC apps. |
| **Large Uncompressed PNG** | Full frame buffer allocation in RAM | Demand-driven scanline/tile streaming | **Architectural trade-off**; mitigated via row-by-row PNG decode. |

---

## 2. Prioritized Roadmap Items

### Priority 1: High-Impact CDN Core & Color Accuracy (`v0.5.0`)

#### 1. Pure-Rust Lossy WebP Encoding (`webp-lossy`)
* **Current `v0.4.0` state:** `src/engine/encode.rs` uses `image::codecs::webp::WebPEncoder::new_lossless(out)` and ignores `quality`, producing multi-megabyte WebP files for photographs.
* **Why it matters:** Lossy VP8 encoding is essential for `OutputFormat::Auto` and `fmt=webp` to deliver smaller payloads than JPEG at `q=75..85`.
* **Pure-Rust Implementation:**
  * Integrate **`webp-lossy`** (`#![forbid(unsafe_code)]`, `MIT OR Apache-2.0`, SIMD-accelerated + VP8L compressed alpha, zero `libwebp` C dependency; chosen over AGPL-licensed `zenwebp` to preserve Vixel's `MIT` license and `rust-version = 1.88`).
  * Use lossy VP8 encoding scaled by `quality` (`1..=100`) by default, and lossless VP8L when `lossless` is requested.

#### 2. RFC 9110 `Accept` Header `q=` Negotiation (`OutputFormat::Auto`)
* **Current `v0.4.0` state:** `OutputFormat::Auto`, cache-key separation, and `Vary: Accept` already ship in `src/engine/ops.rs` and `src/server/negotiate.rs`, but `negotiate_auto_format()` checks `accept.contains("image/avif")` without parsing quality weights.
* **Why it matters:** Clients sending `image/avif;q=0` or `image/webp;q=1.0, image/avif;q=0.5` must have their weights and explicit rejections respected.
* **Pure-Rust Implementation:**
  * Upgrade `negotiate_auto_format()` in `src/server/negotiate.rs` with zero-allocation RFC 9110 media-range + `q=` weight parsing (`image/avif`, `image/webp`, `image/*`, `*/*`), breaking ties by server preference (`AVIF > WebP > origin`).

#### 3. ICC Color Profile Conversion (Display P3 / AdobeRGB $\to$ sRGB) & Metadata Toggle
* **Current `v0.4.0` state:** `src/engine/decode.rs` hardcodes `"srgb"` for RGB images and ignores embedded ICC profiles; `TransformRequest::strip_metadata = false` is currently not wired into encoders.
* **Why it matters:** Modern iPhone/Android photos (JPEG, PNG, WebP, HEIC) frequently use **Display P3**. Stripping ICC chunks without converting gamut washes out colors on web displays.
* **Pure-Rust Implementation:**
  * Integrate **`moxcms`** (pure-Rust, SIMD-accelerated color management).
  * Extract embedded ICC profiles during decode (JPEG APP2, PNG `iCCP`, WebP `ICCP`, HEIF `colr` `prof`/`rICC`), transform wide-gamut buffers to sRGB in-place before resize/encode, surface real color space in `/info`, and honor `strip_metadata = false` when requested.

#### 4. Image Watermark & Overlay Compositing (`Operation::WatermarkImage`)
* **Current `v0.4.0` state:** `Operation::WatermarkText` (`src/engine/watermark.rs`) renders anti-aliased TTF/bitmap text watermarks in-place, but image/logo overlays are not supported.
* **Why it matters:** E-commerce marketplaces, publishers, and media CDNs stamp brand logos, badges, and play icons dynamically onto cached images.
* **Pure-Rust Implementation:**
  * Add `Operation::WatermarkImage` and extend `WatermarkPreset` (`src/config.rs`) to support local paths or allowlisted remote/S3 sources cached in Vixel's `moka` L1 cache.
  * Support alpha blending across `L8` / `La8` / `Rgb8` / `Rgba8`, proportional scaling relative to the target canvas, and `Gravity` + pixel/percentage `x`/`y` offsets, accounted for in `planner.rs`.

---

### Priority 2: Smart Cropping v2, Vector Media & Frontend Ergonomics (`v0.6.0`)

#### 5. Smart Crop v2: Shannon Entropy & Focal-Point Anchors (`fp:x:y`)
* **Current `v0.4.0` state:** `FitMode::Smart` (`src/engine/smartcrop.rs`) already computes Sobel edge + saturation + skin-tone energy over a $\le 96\text{px}$ grid via a 2D integral image.
* **Why it matters:** Adding local Shannon entropy improves crops on textured subjects without sharp Sobel edges (foliage, fabric, hair), while `fp:x:y` focal points give CMS editors deterministic subject control.
* **Pure-Rust Implementation:**
  * Add local entropy scoring to `find_smart_crop()` and add `Gravity::FocalPoint { x: f32, y: f32 }` (`fp:0.5:0.3` proxy option) while preserving sub-millisecond execution on scaled IDCT buffers.

#### 6. Sandboxed SVG Rasterization (`resvg` + `tiny-skia`)
* **Why it matters:** Design systems store brand logos and icons as `.svg` in S3/HTTP origins and request rasterized WebP/AVIF/PNG variants at arbitrary dimensions (`?w=256&fmt=webp`).
* **Pure-Rust Implementation:**
  * Integrate **`resvg` + `tiny-skia`** behind a Cargo `svg` feature (default-enabled on server/CLI, optional for minimal/WASM builds).
  * Enforce strict XML/node limits, disable external file/network references, rasterize directly to target dimensions, and account for working RGBA bytes in `planner.rs`.

#### 7. BlurHash & Tiny LQIP Generation
* **Why it matters:** Modern web frameworks (Next.js, Nuxt, Astro) request compact BlurHash strings or tiny inline LQIP placeholders directly from their image proxy.
* **Pure-Rust Implementation:**
  * Integrate **`blurhash`** over Vixel's 1/8 scaled IDCT decode buffer (completing in $< 1\text{ ms}$ with $< 256\text{ KiB}$ scratch RAM), exposed via proxy/REST option (`blurhash` / `fmt=blurhash`) and cached in L1/L2.

---

### Priority 3: Next-Gen Decoders, Streaming PNG & Animated Media (`v0.7.0`)

#### 8. Pure-Rust AVIF Input Decoding (`zenavif`)
* **Current `v0.4.0` state:** Vixel encodes AVIF (`ravif`) and decodes HEIC (`heifer`), but cannot decode `.avif` source images (`image`'s `avif-native` pulls in C `dav1d`).
* **Why it matters:** User uploads and upstream CDNs increasingly store originals as `.avif` that still require resizing or fallback transcoding to WebP/JPEG for legacy clients.
* **Pure-Rust Implementation:**
  * Integrate **`zenavif`** (built on pure-Rust `rav1d-safe`, zero C/ASM `dav1d` dependency) with header dimension sniffing (`sniff_header`) and strict `memory_semaphore` pixel-budget enforcement.

#### 9. Row-by-Row Streaming Decode & Resize for Large PNGs
* **Why it matters:** JPEGs shrink-on-decode via scaled IDCT (~1.82 MiB peak heap for 12 MP), whereas large uncompressed PNG screenshots currently allocate a full `width * height * bpp` buffer in RAM.
* **Pure-Rust Implementation:**
  * Use the **`png`** crate's `Reader::next_row()` scanline API feeding a streaming ring-buffer resizer when `Resize` is the first geometric operation, updating `planner.rs` `estimated_peak_bytes` accordingly.

#### 10. Pure-Rust JPEG XL (`.jxl`) Input Decoding (`jxl-oxide`)
* **Why it matters:** JPEG XL is a flagship next-generation format supported by `libvips`/`imgproxy` for high-fidelity archival and photography origins.
* **Pure-Rust Implementation:**
  * Integrate **`jxl-oxide`** behind a Cargo `jxl` feature (default-enabled on server/CLI) to sniff headers, handle XYB/ICC $\to$ sRGB conversion, and transcode `.jxl` inputs into AVIF, WebP, PNG, or JPEG.

#### 11. Streaming Animated GIF & Animated WebP Resizing
* **Why it matters:** Social platforms and messaging apps need on-the-fly resizing and GIF $\to$ Animated WebP transcoding without OOM spikes.
* **Pure-Rust Implementation:**
  * Combine the **`gif`** crate and **`zenwebp`** animation demux/mux APIs with `fast_image_resize` to composite, resize, and encode frames sequentially under `max_animation_frames` and memory-semaphore caps.

---

## 3. Release & Milestone Plan

| Target Milestone | Theme | Tracking Issues | Pure-Rust Crates |
| :--- | :--- | :--- | :--- |
| **[`v0.5.0`](https://github.com/TonPC64/vixel/milestone/1)** | **CDN Core & Color Accuracy** | [#2](https://github.com/TonPC64/vixel/issues/2) Lossy WebP encode, [#3](https://github.com/TonPC64/vixel/issues/3) RFC 9110 `Accept` `q=` negotiation, [#4](https://github.com/TonPC64/vixel/issues/4) ICC (Display P3 $\to$ sRGB) + `strip_metadata`, [#6](https://github.com/TonPC64/vixel/issues/6) `Operation::WatermarkImage` | `zenwebp`, `moxcms` |
| **[`v0.6.0`](https://github.com/TonPC64/vixel/milestone/2)** | **Smart Media, Vector & LQIP** | [#5](https://github.com/TonPC64/vixel/issues/5) SmartCrop v2 (Shannon entropy + `fp:x:y`), [#7](https://github.com/TonPC64/vixel/issues/7) SVG rasterization, [#8](https://github.com/TonPC64/vixel/issues/8) BlurHash / LQIP output | `resvg`, `tiny-skia`, `blurhash` |
| **[`v0.7.0`](https://github.com/TonPC64/vixel/milestone/3)** | **Next-Gen & Streaming Formats** | [#9](https://github.com/TonPC64/vixel/issues/9) Pure-Rust AVIF decode, [#10](https://github.com/TonPC64/vixel/issues/10) Streaming PNG decode, [#11](https://github.com/TonPC64/vixel/issues/11) JPEG XL decode, [#12](https://github.com/TonPC64/vixel/issues/12) Animated GIF/WebP | `zenavif`, `png`, `jxl-oxide`, `gif` |

---

## 4. Intentional Non-Goals (Keeping Vixel Lean)
To protect Vixel's **~15 MB container size**, **fast cold-start**, and **zero C/C++ codec security surface** (note: native builds link `mimalloc` solely as the global allocator, while 100% of media parsers/codecs remain safe Rust), the following `libvips` features are intentionally excluded:
* Scientific & medical formats (FITS, OpenSlide whole-slide microscopy, Radiance HDR)
* Prepress CMYK-to-CMYK print separation and 32-bit float pipelines
* Deep-Zoom multi-thousand-tile pyramid generation (`dzsave`)
* PDF rendering (requires heavy C/C++ engines like Poppler/PDFium)
