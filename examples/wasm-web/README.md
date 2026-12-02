# Vixel image resizer

Resize and convert images in your browser. The app processes your files on your device in a Web Worker. [Published npm package](https://www.npmjs.com/package/@tonpc64/vixel-wasm)

[Open the live demo](https://tonpc64.github.io/vixel/)

## Install and run locally

Install Node.js 22.12 or newer with npm, then run these commands in a Vixel checkout. [Vixel repository](https://github.com/TonPC64/vixel)

```sh
cd examples/wasm-web
npm ci
npm run dev
```

Open the local URL printed by Vite. You only need Node.js and a modern browser to run this example.

## Resize an image

1. Open the demo to see the sample resized to 600 × 400 and encoded as lossy WebP at quality 80.
2. Choose a JPEG, PNG, WebP, GIF, HEIC, or HEIF file under **Image**. The demo accepts iPhone High Efficiency photos and PNG screenshots.
3. Enter your maximum width and height, choose an output format, and click **Resize image**. Try WebP quality 50 and 90 to compare the results. Vixel preserves the aspect ratio and leaves smaller images at their original dimensions.
4. Compare the output dimensions, file size, format, size change, and processing time, then click **Download image**. The size change compares the download with the original file.

Width and height bounds range from 1 to 8192 pixels. The file limit is 32 MiB. Vixel accepts up to 24 megapixels and 8192 pixels per side. Processing time includes the work in the browser worker, including any codec loaded on first use. Animated inputs produce a still image.

The demo decodes HEVC-based HEIC and HEIF photos locally, applies their orientation, and prepares a high-quality JPEG within 4800 × 4800 pixels for Vixel. HEIC and HEIF output resolution is capped by that intermediate image. For an Apple ProRAW `.dng` or a Live Photo video, export a still JPEG from Photos first.

## Build and deploy

```sh
npm run build
npm run preview
```

The production build is in `dist/`. Serve that directory over HTTP or HTTPS with `application/wasm` for `.wasm` files. The build uses relative asset URLs, so it also works under a repository subpath. GitHub Actions deploys updates to the example on `main`. [GitHub Pages](https://tonpc64.github.io/vixel/)

## Use Vixel in another app

The example initializes the published package and calls `resize` inside a worker. Vite resolves the WASM file via a `?url` import. [Worker source](resize-worker.js) · [WASM API guide](../../docs/wasm.md)

The demo uses jSquash for lossy WebP encoding after resizing with Vixel. It uses `heic-converter` to open HEIC and HEIF files before passing them to Vixel. Both codecs load on demand. [jSquash source and license](https://github.com/jamsinclair/jSquash) · [HEIC decoder source and instructions](https://github.com/keeratita/heic-converter/tree/v0.6.2)

The HEIC decoder includes libheif 1.23.7 and libde265 1.1.3 under the LGPL. To replace the decoder, rebuild `heic-converter` from source, install the rebuilt package in this example, and run `npm run build`. [Decoder build and source versions](https://github.com/keeratita/heic-converter/blob/v0.6.2/WASM_DEPENDENCIES.md) · [Codec licenses](public/codec-licenses.txt)

The example code is MIT-licensed. [Repository license](../../LICENSE)

Alexey Topolyanskiy took the sample photo. [Photo](https://unsplash.com/photos/-oWyJoSqBRM) · [Unsplash License](https://unsplash.com/license)
