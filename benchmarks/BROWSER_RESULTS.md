# Browser image-processing benchmark

## GitHub Actions results

On a four-vCPU Intel Xeon Platinum 8573C runner, Vixel had 25–38% lower median latency than native Canvas across all 12 comparisons. The optimized build and published Vixel 0.4.0 produced byte-identical outputs. Their median times differed by at most 2.5%, with overlapping ranges in every comparison. [GitHub Actions run](https://github.com/TonPC64/vixel/actions/runs/46824384633) · [Raw timings and output sizes](https://github.com/TonPC64/vixel/actions/runs/46824384633/artifacts/15577826452)

Each cell is the median of 15 warmed samples in milliseconds. Canvas and Vixel use different resize filters and encode different output bytes. Linux WebKit supported lossy WebP in this run.

| Browser | Input and output | Optimized Vixel | Vixel 0.4.0 | Canvas |
| --- | --- | ---: | ---: | ---: |
| Chromium | 1080p → JPEG | 21.1 | 20.9 | 28.5 |
| Chromium | 1080p → lossy WebP | 31.9 | 32.1 | 50.7 |
| Chromium | 12 MP → JPEG | 100.7 | 101.1 | 146.5 |
| Chromium | 12 MP → lossy WebP | 110.9 | 112.0 | 168.1 |
| Firefox | 1080p → JPEG | 22.8 | 22.4 | 30.2 |
| Firefox | 1080p → lossy WebP | 35.6 | 36.3 | 51.7 |
| Firefox | 12 MP → JPEG | 109.2 | 110.7 | 159.1 |
| Firefox | 12 MP → lossy WebP | 122.8 | 125.1 | 180.1 |
| WebKit | 1080p → JPEG | 21.5 | 22.1 | 29.2 |
| WebKit | 1080p → lossy WebP | 34.1 | 33.6 | 50.1 |
| WebKit | 12 MP → JPEG | 102.5 | 103.6 | 155.3 |
| WebKit | 12 MP → lossy WebP | 115.5 | 115.8 | 187.1 |

In the 12 MP lossy WebP workload, decoding and resizing to RGBA took 98–105 ms across the three browsers. Encoding took 14–16 ms.

## macOS release benchmark

In the Vixel 0.4.0 release benchmark on an Apple M3 Pro, Vixel had 3–46% lower median latency than native Canvas across all 10 supported comparisons. The benchmark resizes two JPEG photos, 1080p and 12 MP, to fit 600 × 400 and encodes them to JPEG or lossy WebP. The tested WebKit build lacked native lossy WebP encoding.

Firefox at 1080p → JPEG was the closest comparison at 13.62 ms for Vixel and 14.04 ms for Canvas. The observed ranges overlapped in that case. In the other nine cases, every measured Vixel sample was faster than the fastest Canvas sample.

Against published Vixel 0.3.0, the 0.4.0 build reduced median latency by 25–62% across the 12 browser and workload combinations.

## Results

The tables show median latency in milliseconds, observed minimum–maximum, and output bytes. The runner validated 840 timed outputs across the five pipelines.

### Chrome 158.0.8127.89

| Input and output | Vixel | Canvas | Vixel 0.3.0 | Pica | jSquash |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1080p → JPEG | 11.9 (11.8–12.0), 50,827 B | 14.1 (13.9–14.4), 47,493 B | 25.0 (24.8–26.2), 51,039 B | 25.4 (25.0–26.6), 52,165 B | 83.7 (83.5–85.9), 45,640 B |
| 1080p → lossy WebP | 20.0 (19.7–21.2), 39,924 B | 27.5 (27.2–28.4), 36,204 B | 50.6 (50.4–53.1), 38,766 B | 39.7 (39.1–42.0), 41,372 B | 71.9 (71.7–76.4), 38,754 B |
| 12 MP → JPEG | 56.4 (56.1–57.2), 53,936 B | 67.0 (66.7–70.1), 50,615 B | 75.7 (75.4–77.9), 54,772 B | 107.5 (106.9–110.5), 56,140 B | 302.7 (301.8–313.9), 51,352 B |
| 12 MP → lossy WebP | 64.8 (64.5–65.5), 43,960 B | 80.4 (80.0–82.7), 40,258 B | 103.5 (101.9–105.7), 43,922 B | 121.8 (120.9–123.8), 46,898 B | 287.3 (286.3–300.2), 43,736 B |

### Playwright Firefox 159.0

| Input and output | Vixel | Canvas | Vixel 0.3.0 | Pica | jSquash |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1080p → JPEG | 13.6 (13.5–14.5), 50,827 B | 14.0 (13.8–15.3), 50,216 B | 27.9 (27.7–29.5), 51,039 B | 23.8 (23.1–25.5), 52,340 B | 104.5 (103.6–115.9), 45,640 B |
| 1080p → lossy WebP | 22.9 (22.7–24.7), 39,924 B | 27.9 (27.7–31.2), 38,752 B | 56.6 (55.9–63.0), 38,766 B | 37.6 (37.3–39.9), 40,954 B | 89.0 (88.4–99.3), 38,754 B |
| 12 MP → JPEG | 64.7 (64.2–69.5), 53,936 B | 76.1 (75.8–80.0), 54,041 B | 86.8 (86.5–100.1), 54,772 B | 102.7 (101.5–112.2), 56,150 B | 396.4 (392.4–435.6), 51,352 B |
| 12 MP → lossy WebP | 74.2 (73.8–78.6), 43,960 B | 90.3 (89.5–93.2), 44,082 B | 117.1 (115.6–123.0), 43,922 B | 117.5 (115.6–119.5), 46,430 B | 374.4 (373.0–381.7), 43,736 B |

### Playwright WebKit 27.2

| Input and output | Vixel | Canvas | Vixel 0.3.0 | Pica | jSquash |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1080p → JPEG | 11.7 (11.6–13.0), 50,827 B | 18.3 (17.8–21.1), 91,174 B | 24.4 (23.5–26.9), 51,039 B | 35.3 (32.8–84.6), 87,837 B | 79.8 (79.0–90.8), 45,640 B |
| 1080p → lossy WebP | 19.5 (19.3–21.9), 39,924 B | Unavailable | 51.2 (50.5–56.5), 38,766 B | Unavailable | 66.8 (66.4–79.8), 38,754 B |
| 12 MP → JPEG | 56.4 (54.9–61.9), 53,936 B | 104.3 (98.9–120.3), 104,873 B | 74.8 (73.3–83.2), 54,772 B | 226.3 (213.3–268.2), 93,364 B | 281.5 (277.8–312.0), 51,352 B |
| 12 MP → lossy WebP | 64.4 (63.1–72.8), 43,960 B | Unavailable | 103.6 (101.5–118.6), 43,922 B | Unavailable | 263.9 (261.5–304.0), 43,736 B |

## Stage timings

Each number is the median of five separate profiling samples in milliseconds. The paired values show decode and resize followed by encode. The runner times Vixel's JPEG call end to end.

| Browser | Input and output | Vixel | Canvas |
| --- | --- | ---: | ---: |
| Chrome | 1080p → JPEG | 12.33 total | 13.55 / 1.07 |
| Chrome | 1080p → lossy WebP | 10.72 / 9.32 | 13.07 / 14.38 |
| Chrome | 12 MP → JPEG | 56.55 total | 66.38 / 1.13 |
| Chrome | 12 MP → lossy WebP | 55.37 / 9.69 | 65.95 / 14.36 |
| Playwright Firefox | 1080p → JPEG | 13.44 total | 13.54 / 0.52 |
| Playwright Firefox | 1080p → lossy WebP | 12.12 / 10.82 | 13.38 / 14.50 |
| Playwright Firefox | 12 MP → JPEG | 64.56 total | 75.30 / 0.58 |
| Playwright Firefox | 12 MP → lossy WebP | 63.26 / 11.32 | 75.56 / 14.76 |
| Playwright WebKit | 1080p → JPEG | 12.36 total | 15.74 / 4.82 |
| Playwright WebKit | 1080p → lossy WebP | 10.72 / 9.54 | Unavailable |
| Playwright WebKit | 12 MP → JPEG | 60.22 total | 103.76 / 14.50 |
| Playwright WebKit | 12 MP → lossy WebP | 56.96 / 10.22 | Unavailable |

## Scaled JPEG decoding

Vixel uses the source dimensions after orientation to plan the thumbnail, then selects a scaled decode large enough to cover both output axes before the Lanczos3 resize. It can decode progressive JPEGs at 3/8 scale in addition to 1/2, 1/4, and 1/8. Before encoding, the resized RGB pixels measured 45.75 dB PSNR on the 1080p photo and 45.60 dB on the 12 MP photo against the prior Vixel pipeline.

## WebP encoder settings

Using jSquash encoder method 2 in place of method 4 saved 10–14 ms of median latency across the two photos and three browsers. Each pair had five warmups and 21 interleaved measurements. Times are median and observed minimum–maximum in milliseconds.

| Browser and input | Method 4 | Method 2 |
| --- | ---: | ---: |
| Chrome, 1080p | 38.0 (37.6–39.1) | 27.4 (26.8–30.4) |
| Chrome, 12 MP | 88.0 (87.0–89.7) | 77.4 (76.9–79.1) |
| Firefox, 1080p | 42 (40–51) | 29 (28–31) |
| Firefox, 12 MP | 100 (96–115) | 86 (85–93) |
| WebKit, 1080p | 36 (36–37) | 26 (25–27) |
| WebKit, 12 MP | 86 (83–94) | 75 (73–82) |

At quality 80, method 2 increased output size by 3.1% on the 1080p photo and 2.0% on the 12 MP photo. RGB PSNR against Vixel's resized pixels fell by 0.30 dB and 0.20 dB, respectively. JPEG outputs were byte-identical across the paired builds.

Before the scaled JPEG decode change, five Chrome profile samples for the 12 MP photo put median WebP encode time at 20.3 ms with method 4 and 10.0 ms with method 2. Decode and resize, including the WASM RGBA handoff, took 68.3 and 68.5 ms, respectively.

## Pipelines in the release benchmark

- **Vixel** builds the current source with WASM SIMD. It uses scaled JPEG decoding followed by Lanczos3. It uses Vixel's JPEG encoder for JPEG and passes resized RGBA directly to jSquash WebP with encoder method 2 for lossy WebP. [WASM API](../docs/wasm.md#resize-pixels-for-another-encoder)
- **Vixel 0.3.0** uses the published npm bundle. Its lossy WebP pipeline encodes an intermediate PNG, reads its pixels through Canvas, and calls jSquash WebP with encoder method 4, the setting used by the original demo. [npm package](https://www.npmjs.com/package/@tonpc64/vixel-wasm)
- **Canvas** uses `createImageBitmap` with high-quality resizing, transfers the bitmap to an offscreen canvas, and encodes with `convertToBlob`. The runner falls back to high-quality `drawImage` on engines that lack bitmap resizing. All three tested builds used bitmap resizing. [createImageBitmap](https://developer.mozilla.org/en-US/docs/Web/API/Window/createImageBitmap)
- **Pica 10.0.3** uses each browser's JPEG decoder and Canvas encoder, with Pica's default MKS2013 resize filter. [Pica](https://github.com/nodeca/pica)
- **jSquash** uses `@jsquash/jpeg` 1.6.0 for decode and MozJPEG encode, `@jsquash/resize` 2.1.1 for Lanczos3 in sRGB, and `@jsquash/webp` 1.5.0 for WebP encode. [jSquash](https://github.com/jamsinclair/jSquash)

## Method and reproduction

Tests ran headless on an Apple M3 Pro with 11 logical cores, macOS 26.7.3, and Node.js 24.12.0. Playwright 1.65.1 supplied Firefox and WebKit. The runner serves the benchmark with cross-origin isolation for higher-resolution timers. Each pipeline fits the image within 600 × 400 with JPEG quality 82 or lossy WebP quality 80. Resize filters, encoder quality scales, and output sizes differ. The timer starts with the compressed source already in memory and stops once the encoded output is ready. Memory, HEIC, cold startup, and worker messaging are outside the timing scope.

Each combination gets three warmups, 15 timed samples with rotated method and workload order, then five separate stage-profile samples. After each sample the runner checks the output codec and decodes it to verify the dimensions. It probes native lossy WebP support before timing and skips unsupported Canvas and Pica combinations. The runner records system load alongside raw timings.

From the repository root, with Node.js 24 and Google Chrome installed, build the bundle and install the benchmark dependencies. [WASM build prerequisites](../docs/wasm.md#get-the-browser-bundle)

```sh
make wasm
npm ci --prefix benchmarks/browser
node benchmarks/browser/node_modules/playwright-core/cli.js install firefox webkit
npm run --prefix benchmarks/browser bench
```

To run a single engine, append `-- chrome`, `-- firefox`, or `-- webkit` to the final command. The runner caches the two public JPEGs in `benchmarks/fixtures/` and writes individual timings, stage timings, and input hashes to `benchmarks/results/browser-<engine>.json`.

The current runner uses published Vixel 0.4.0 as its baseline. Both Vixel builds use the same JPEG quality and lossy WebP pipeline. The runner reports whether their outputs match byte for byte. The [WASM Browser Benchmark workflow](../.github/workflows/wasm-startup.yml) runs this comparison on GitHub-hosted Linux with Playwright Chromium, Firefox, and WebKit. It uploads the per-engine timings as `wasm-processing-results`.

| Input | Bytes | SHA-256 |
| --- | ---: | --- |
| [1920 × 1080 JPEG](https://picsum.photos/id/1025/1920/1080.jpg) | 291,266 | `717c665889a6b3dffc0c1fc5ed2e49d9920d08ec6a5b31fcd9a96d3d06898b1a` |
| [4000 × 3000 JPEG](https://picsum.photos/id/1015/4000/3000.jpg) | 1,690,868 | `1c7daf6a66122a625d0a038db3f253039c30da5c6aee22c7993c2bdac5a77fcc` |

## WASM cold startup

The same workflow compares cold startup with `@tonpc64/vixel-wasm@0.4.0` on the same runner. It times JavaScript module import through WASM initialization in a fresh browser context, with gzip over loopback and with transfer paced at 20 Mbps. The run summary reports median and range for each browser and transfer condition. The `wasm-startup-results` artifact contains all samples and bundle sizes.
