# Vixel Release Notes

Detailed release history for **`TonPC64/vixel`**, covering pure-Rust codec additions, API changes, memory/throughput improvements, and container releases. For step-by-step release instructions, see the [Publish & Release Guide](https://github.com/TonPC64/vixel/blob/main/docs/release.md).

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
