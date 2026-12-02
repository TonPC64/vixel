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

1. Open the demo to see a resized sample photo.
2. Choose a JPEG, PNG, or WebP file under **Image**.
3. Enter the maximum width and height in pixels, choose an output format, and click **Resize image**. Vixel preserves the aspect ratio and leaves smaller images at their original dimensions.
4. Compare the dimensions and file sizes, then click **Download image**.

Width and height bounds range from 1 to 8192 pixels. Inputs are limited to 32 MiB, 24 megapixels, and 8192 pixels per side. Animated inputs produce a still image. The **Resized in** time measures the WASM resize and encode call. For a smaller file, try JPEG output or lower the dimensions.

## Build and deploy

```sh
npm run build
npm run preview
```

The production build is in `dist/`. Serve that directory over HTTP or HTTPS with `application/wasm` for `.wasm` files. The build uses relative asset URLs, so it also works under a repository subpath. GitHub Actions deploys updates to the example on `main`. [GitHub Pages](https://tonpc64.github.io/vixel/)

## Use Vixel in another app

The example initializes the published package and calls `resize` inside a worker. Vite resolves the WASM file via a `?url` import. [Worker source](resize-worker.js) · [WASM API guide](../../docs/wasm.md)

The example code is MIT-licensed. [Repository license](../../LICENSE)

Alexey Topolyanskiy took the sample photo. [Photo](https://unsplash.com/photos/-oWyJoSqBRM) · [Unsplash License](https://unsplash.com/license)
