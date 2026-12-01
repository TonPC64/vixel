# Process images in the browser with WebAssembly

Use Vixel's WebAssembly module to resize and convert local images in a modern browser. The browser reads the file and runs the transformation locally.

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

The build writes the bundle to `target/vixel-web/`. Copy that directory alongside your web page.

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

After calling `await init()` once, pass a `Uint8Array` to `resize(input, maxWidth, maxHeight, format, quality?)`. It returns a new `Uint8Array` with the encoded image. Each bound must be an integer from 1 to 8192. For JPEG, the optional quality argument is an integer from 1 to 100 and defaults to 82.

The module reads JPEG, PNG, WebP, GIF, TIFF, BMP, and ICO. It writes JPEG, PNG, lossless WebP, GIF, and TIFF. Animated inputs produce a still image. Input limits are 32 MiB, 24 megapixels, and 8192 pixels per side. Run `resize` in a Web Worker to keep the page responsive while processing large files.

To retrieve source metadata, use `vixel img info` or call the server's `/info` endpoint. [CLI metadata](cli.md#inspect-an-image) · [Server metadata](server.md#inspect-image-metadata)
