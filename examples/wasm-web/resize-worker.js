import init, { image_dimensions, resize, resize_rgba } from "../../target/vixel-web/vixel.js";
import wasmUrl from "../../target/vixel-web/vixel_bg.wasm?url";

let ready;

function isHeif(input) {
  const header = new TextDecoder().decode(input.subarray(4, 12));
  return /^ftyp(?:hei[cmsx]|hev[cmsx]|mif[12]|msf1)$/.test(header);
}

self.addEventListener("message", async ({ data: { source, width, height, format, quality, previewId } }) => {
  let dimensions;
  try {
    const start = performance.now();
    await (ready ??= init({ module_or_path: wasmUrl }));
    const input = new Uint8Array(await source.arrayBuffer());
    if (previewId !== undefined) {
      try {
        dimensions = image_dimensions(input);
      } catch {
        // The fallback decoder can open some HEIF files the header reader cannot inspect.
      }
    }
    const lossy = format === "webp-lossy";
    const transform = (bytes) => lossy ? resize_rgba(bytes, width, height) : resize(bytes, width, height, format);
    let output;
    try {
      output = transform(input);
    } catch (error) {
      if (!isHeif(input) || !/max_src_dimension|max_src_pixels|unsupported image format/.test(error.message)) throw error;
      const { prepareHeif } = await import("./heif.js");
      const jpeg = await prepareHeif(input);
      output = transform(new Uint8Array(await jpeg.arrayBuffer()));
    }

    if (lossy) {
      const { encodeLossyWebp } = await import("./lossy-webp.js");
      const { width, height } = output;
      output = await encodeLossyWebp({ width, height, data: output.into_data() }, quality);
    }

    const codec = lossy ? "webp" : format;
    const blob = new Blob([output], { type: `image/${codec}` });
    const elapsed = performance.now() - start;
    self.postMessage({ blob, elapsed, codec, previewId, dimensions });
  } catch (error) {
    self.postMessage({ error: error.message || String(error), previewId, dimensions });
  }
});
