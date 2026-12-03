# Vixel playground

Transform and inspect images in your browser with Vixel's Rust WebAssembly engine. The app runs in a Web Worker, and your files stay on this device. [Published npm package](https://www.npmjs.com/package/@tonpc64/vixel-wasm)

[Open the live demo](https://tonpc64.github.io/vixel/) · [CLI guide](https://tonpc64.github.io/vixel/docs/cli.html) · [Server guide](https://tonpc64.github.io/vixel/docs/server.html) · [WASM guide](https://tonpc64.github.io/vixel/docs/wasm.html)

## Install and run locally

Install Node.js 22.12 or newer with npm, Make, and the Rust and `wasm-bindgen` tools. Run `make wasm` from the root of your Vixel checkout to build the browser bundle. [WASM build prerequisites](../../docs/wasm.md#get-the-browser-bundle)

```sh
make wasm
cd examples/wasm-web
npm ci
npm run dev
```

Open the local URL printed by Vite. The demo and the three guides are available locally.

## Transform an image

1. Open the playground to see the sample transformed to 600 × 400 and encoded as lossy WebP at quality 80.
2. Choose a JPEG, PNG, WebP, GIF, TIFF, BMP, ICO, HEIC, or HEIF file. The preview shows the original dimensions, metadata, and file size after selection.
3. Configure resize or smart-crop mode, pre-crop extraction, rotation and flips, grayscale or blur, sharpening, and text watermark.
4. Choose JPEG, PNG, GIF, TIFF, or lossy/lossless WebP output and run the pipeline.
5. Compare the source and output, copy a CLI/REST/WASM equivalent, and download the result.

Width and height bounds range from 1 to 8192 pixels. The file limit is 32 MiB. Vixel accepts up to 24 megapixels and 8192 pixels per side. Processing time includes the work in the browser worker, including any codec loaded on first use. Animated inputs produce a still image.

Text watermarks use Vixel's built-in 5×7 bitmap font. They support uppercase ASCII text; lowercase characters are not available in this WASM font.

The demo decodes HEVC-based HEIC and HEIF photos locally and applies their orientation. For HEIC and HEIF images that exceed Vixel's dimension or pixel limits, the demo uses a fallback decoder that prepares a JPEG within 4800 × 4800 pixels. For an Apple ProRAW `.dng` or a Live Photo video, export a still JPEG from Photos first.

## Build and deploy

```sh
npm run build
npm run preview
```

The production build is in `dist/`. Serve that directory over HTTP or HTTPS with `application/wasm` for `.wasm` files. The build uses relative asset URLs, so it also works under a repository subpath. GitHub Actions builds the WASM bundle from `main` and publishes the demo and guides together. The guides are generated from the Markdown in `docs/` at the root of the repository. [GitHub Pages](https://tonpc64.github.io/vixel/)

## Use Vixel in another app

The example initializes the source-built bundle and calls `resize` inside a worker. Vite resolves the WASM file via a `?url` import. For your own app, you can install `@tonpc64/vixel-wasm` or build the bundle from source. [Worker source](resize-worker.js) · [WASM API guide](../../docs/wasm.md)

For lossy WebP, the demo calls `resize_rgba` and passes the resized pixels directly to jSquash, which it loads on demand. The encoder uses method 2 to reduce processing time. It loads `heic-converter` when a HEIC or HEIF photo needs the fallback decoder. [Browser benchmark](../../benchmarks/BROWSER_RESULTS.md) · [jSquash source and license](https://github.com/jamsinclair/jSquash) · [HEIC decoder source and instructions](https://github.com/keeratita/heic-converter/tree/v0.6.2)

The HEIC decoder includes libheif 1.23.7 and libde265 1.1.3 under the LGPL. To replace the decoder, rebuild `heic-converter` from source, install the rebuilt package in this example, and run `npm run build`. [Decoder build and source versions](https://github.com/keeratita/heic-converter/blob/v0.6.2/WASM_DEPENDENCIES.md) · [Codec licenses](public/codec-licenses.txt)

The example code is MIT-licensed. [Repository license](../../LICENSE)

Alexey Topolyanskiy took the sample photo. [Photo](https://unsplash.com/photos/-oWyJoSqBRM) · [Unsplash License](https://unsplash.com/license)
