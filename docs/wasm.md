# Process images in the browser with WebAssembly

Use Vixel's WebAssembly module to resize and convert local images in a modern browser. The browser reads the file and runs the transformation locally.

## Install with npm

Add the published package to your frontend project.

```sh
npm install @tonpc64/vixel-wasm
```

In your browser code, initialize the module before calling `resize`. See the example below for reading a file and downloading the result.

```js
import init, { resize } from "@tonpc64/vixel-wasm";

await init();
const output = resize(input, 800, 600, "webp");
```

The Vite example builds Vixel from source and runs it in a Web Worker. It previews the original and processed images, computes BlurHash placeholders, supports iPhone HEIC and HEIF files, and encodes both lossy VP8 and lossless VP8L WebP natively in pure Rust. [Live demo](https://tonpc64.github.io/vixel/) · [Run the example locally](https://github.com/TonPC64/vixel/tree/main/examples/wasm-web/)

## Get the browser bundle

Download and extract `vixel-web.tar.gz`. The `vixel-web/` directory contains the JavaScript module, the `.wasm` binary, and TypeScript declarations. [Download the browser bundle](https://github.com/TonPC64/vixel/releases/latest/download/vixel-web.tar.gz)

```sh
tar -xzf vixel-web.tar.gz
```

To build the same bundle from source, run the following commands from your Vixel checkout.

```sh
rustup target add wasm32-unknown-unknown
cargo install --locked wasm-bindgen-cli --version "$(cargo pkgid --locked wasm-bindgen | sed 's/.*@//')"
make wasm
```

The build writes the bundle to `target/vixel-web/`. Copy that directory alongside your web page. This build requires WebAssembly SIMD support.

## Resize a file in the browser

Save this page as `index.html` next to the `vixel-web/` directory.

```html
<!doctype html>
<html lang="en">
<meta charset="utf-8">
<title>Vixel thumbnail</title>
<label>Choose an image <input id="image" type="file" accept="image/*" disabled></label>
<p id="status" role="status">Loading Vixel…</p>
<a id="download" download="thumbnail.webp" hidden>Download thumbnail</a>

<script type="module">
  import init, { resize } from "./vixel-web/vixel.js";

  const picker = document.querySelector("#image");
  const status = document.querySelector("#status");
  const download = document.querySelector("#download");

  try {
    await init();
    picker.disabled = false;
    status.textContent = "Choose an image to resize.";
  } catch (error) {
    status.textContent = error.message;
  }

  picker.addEventListener("change", async () => {
    const file = picker.files[0];
    if (!file) return;

    picker.disabled = true;
    download.hidden = true;
    if (download.hasAttribute("href")) {
      URL.revokeObjectURL(download.href);
      download.removeAttribute("href");
    }

    try {
      const input = new Uint8Array(await file.arrayBuffer());
      const output = resize(input, 800, 600, "webp");
      download.href = URL.createObjectURL(new Blob([output], { type: "image/webp" }));
      download.hidden = false;
      status.textContent = "Thumbnail ready.";
    } catch (error) {
      status.textContent = error.message;
    } finally {
      picker.disabled = false;
    }
  });
</script>
</html>
```

Serve the directory over HTTP so the browser can load the JavaScript and WebAssembly files together.

```sh
python3 -m http.server --bind 127.0.0.1 8000
```

Open `http://127.0.0.1:8000`, choose a supported image, and download `thumbnail.webp`. Vixel applies EXIF orientation and fits the image within 800×600 while preserving its aspect ratio. It leaves smaller images at their original size.

## Use `resize` in your own page

After calling `await init()` once, pass a `Uint8Array` to `resize(input, maxWidth, maxHeight, format, quality?)`. It returns a new `Uint8Array` with the encoded image. Each bound must be an integer from 1 to 8192. For JPEG and WebP, the optional quality argument is an integer from 1 to 100 and defaults to 82.

The module reads JPEG, PNG, WebP, GIF, TIFF, BMP, and ICO. It writes JPEG, PNG, lossy WebP (VP8, or lossless VP8L via `transform` with `lossless: true`), GIF, and TIFF. Animated inputs produce a still image. Input limits are 32 MiB, 24 megapixels, and 8192 pixels per side. Run `resize` in a Web Worker to keep the page responsive while processing large files.

Version 0.3.0 and newer also accept HEIC and HEIF still-photo bytes directly. Read the selected file with `new Uint8Array(await file.arrayBuffer())` and pass it to `resize` as shown above. For larger images such as 48-megapixel iPhone photos, use the CLI, the server, or the live demo's fallback decoder.

## Resize pixels for another encoder

Version 0.4.0 and newer export `resize_rgba(input, maxWidth, maxHeight)` with the same fit, orientation, and input limits as `resize`. Use it to pass resized pixels directly to another encoder, as the demo does for lossy WebP. Read the dimensions before calling `into_data()`, which consumes the result and returns a `Uint8Array` of row-major RGBA pixels with straight alpha.

```js
import init, { resize_rgba } from "./vixel-web/vixel.js";

await init();
const resized = resize_rgba(input, 800, 600);
const { width, height } = resized;
const data = resized.into_data();
const image = new ImageData(new Uint8ClampedArray(data.buffer, data.byteOffset, data.byteLength), width, height);
```

Call `resized.free()` if you discard the result before consuming it. [Worker source](https://github.com/TonPC64/vixel/blob/main/examples/wasm-web/resize-worker.js)

## Read source dimensions

Version 0.3.0 and newer export `image_dimensions(input)`. It reads the header and returns a `Uint32Array` containing the displayed width and height, including image orientation. It accepts the same input formats and 32 MiB file limit as `resize` and can inspect larger resolutions because it does not decode pixels.

```js
import init, { image_dimensions } from "./vixel-web/vixel.js";

await init();
const input = new Uint8Array(await file.arrayBuffer());
const [width, height] = image_dimensions(input);
```

For additional source metadata, use `vixel img info` or call the server's `/info` endpoint. [CLI metadata](https://github.com/TonPC64/vixel/blob/main/docs/cli.md#inspect-an-image) · [Server metadata](https://github.com/TonPC64/vixel/blob/main/docs/server.md#inspect-image-metadata)

## Inspect header metadata & BlurHash

Version 0.4.0 and newer export `image_info(input)` for zero-pixel-decode metadata inspection, returning a JSON string with the detected type, dimensions, color space, channel layout, alpha status, and EXIF orientation. Version 0.6.0 and newer also export `blurhash(input, componentsX?, componentsY?)` (default `4×3`), using 1/8 scaled JPEG IDCT shrink-on-decode to generate compact BlurHash strings in under a millisecond. Version 0.7.0 adds row-by-row streaming scanline decode + resize for large non-interlaced PNGs (keeping peak WASM linear memory under 4 MiB even on 24 MP PNGs).

```js
import init, { blurhash, image_info } from "./vixel-web/vixel.js";

await init();
const info = JSON.parse(image_info(input));
const placeholder = blurhash(input, 4, 3);
```

## Apply a transform pipeline

`transform(input, requestJson)` encodes the result and `transform_rgba(input, requestJson)` returns a `RgbaImage` for encoders that consume pixels directly. The request is JSON with every field required. Use the serialized operation tags and enum values below.

```js
const request = JSON.stringify({
  ops: [
    { op: "resize", width: 600, height: 400, scale: null, fit: "contain", gravity: "center", enlarge: false },
    { op: "rotate", angle: "Deg90" },
  ],
  output_format: "png",
  quality: null,
  strip_metadata: true,
  auto_orient: true,
});

const output = transform(input, request);
```

Supported operation tags are `resize`, `extract`, `trim`, `extend`, `rotate`, `fliphorizontal`, `flipvertical`, `grayscale`, `blur`, `sharpen`, `watermarktext`, and `watermarkimage` (with `data:...;base64,...` URI sources). Rotation angles are `"Deg90"`, `"Deg180"`, and `"Deg270"`; fit modes are `contain`, `cover`, `pad`, `smart`, `exact`, and `scale`; gravity values are lowercase names such as `center`, `northwest`, and `southeast`, or normalized focal points `"fp:0.8:0.2"`. Optional request fields include `lossless` (`false` by default; `true` selects lossless WebP VP8L), `png_quantize` (`true` for 8-bit indexed `PLTE` + `tRNS` PNG), `max_bytes`, `auto_quality`, and `blurhash_components` (`[4, 3]` when `output_format` is `"blurhash"`). Standalone `thumbhash(input)` and `output_format: "thumbhash"` compute base64 ThumbHash placeholders.

Watermark text uses the built-in 5×7 bitmap font, with uppercase ASCII only. The color is an RGB array and opacity is from `0.05` through `1`.

## Publish the npm package

For the first version, run `make wasm-npm` with the build tools listed above. The command prints the npm tarball filename and uses the Cargo package version. Sign in with `npm login` and publish the tarball. For version `0.8.0`, run the following command.

```sh
npm publish ./target/tonpc64-vixel-wasm-0.8.0.tgz --access public
```

In the npm package settings, add a GitHub Actions trusted publisher for owner `TonPC64`, repository `vixel`, and workflow `release.yml`. Allow `npm publish` and leave the environment field empty. Subsequent GitHub releases publish the matching version to npm. [npm trusted publishing](https://docs.npmjs.com/trusted-publishers/)
