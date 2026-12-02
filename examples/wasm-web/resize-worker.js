import init, { resize } from "../../target/vixel-web/vixel.js";
import wasmUrl from "../../target/vixel-web/vixel_bg.wasm?url";

let ready;

function isHeif(input) {
  const header = new TextDecoder().decode(input.subarray(4, 12));
  return /^ftyp(?:hei[cmsx]|hev[cmsx]|mif[12]|msf1)$/.test(header);
}

self.addEventListener("message", async ({ data: { source, width, height, format, quality, needsPreview } }) => {
  try {
    const start = performance.now();
    await (ready ??= init({ module_or_path: wasmUrl }));
    const input = new Uint8Array(await source.arrayBuffer());
    const heif = isHeif(input);
    const lossy = format === "webp-lossy";
    const resizeFormat = lossy ? "png" : format;
    let sourcePreview;
    let output;
    try {
      output = resize(input, width, height, resizeFormat);
    } catch (error) {
      if (!heif || !/max_src_dimension|max_src_pixels|unsupported image format/.test(error.message)) throw error;
      const { prepareHeif } = await import("./heif.js");
      sourcePreview = await prepareHeif(input);
      output = resize(new Uint8Array(await sourcePreview.arrayBuffer()), width, height, resizeFormat);
    }

    if (heif && needsPreview && !sourcePreview) {
      sourcePreview = new Blob([resize(input, 1024, 1024, "jpeg")], { type: "image/jpeg" });
    }
    if (lossy) {
      const { encodeLossyWebp } = await import("./lossy-webp.js");
      output = await encodeLossyWebp(output, quality);
    }

    const codec = lossy ? "webp" : format;
    const blob = new Blob([output], { type: `image/${codec}` });
    const elapsed = performance.now() - start;
    self.postMessage({ blob, elapsed, codec, sourcePreview: needsPreview ? sourcePreview : undefined });
  } catch (error) {
    self.postMessage({ error: error.message || String(error) });
  }
});
