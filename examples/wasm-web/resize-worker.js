import init, { resize } from "@tonpc64/vixel-wasm";
import wasmUrl from "@tonpc64/vixel-wasm/vixel_bg.wasm?url";

let ready;

function isHeif(input) {
  const header = new TextDecoder().decode(input.subarray(4, 12));
  return /^ftyp(?:hei[cmsx]|hev[cmsx]|mif1|msf1)$/.test(header);
}

self.addEventListener("message", async ({ data: { source, width, height, format, quality } }) => {
  try {
    const start = performance.now();
    await (ready ??= init({ module_or_path: wasmUrl }));
    let input = new Uint8Array(await source.arrayBuffer());
    let sourcePreview;
    if (isHeif(input)) {
      const { prepareHeif } = await import("./heif.js");
      sourcePreview = await prepareHeif(input);
      input = new Uint8Array(await sourcePreview.arrayBuffer());
    }

    const lossy = format === "webp-lossy";
    let output = resize(input, width, height, lossy ? "png" : format);
    if (lossy) {
      const { encodeLossyWebp } = await import("./lossy-webp.js");
      output = await encodeLossyWebp(output, quality);
    }

    const codec = lossy ? "webp" : format;
    const blob = new Blob([output], { type: `image/${codec}` });
    const elapsed = performance.now() - start;
    self.postMessage({ blob, elapsed, codec, sourcePreview });
  } catch (error) {
    self.postMessage({ error: error.message || String(error) });
  }
});
