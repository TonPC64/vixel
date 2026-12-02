import init, { resize } from "@tonpc64/vixel-wasm";
import wasmUrl from "@tonpc64/vixel-wasm/vixel_bg.wasm?url";

let ready;

self.addEventListener("message", async ({ data: { source, width, height, format } }) => {
  try {
    await (ready ??= init({ module_or_path: wasmUrl }));
    const input = new Uint8Array(await source.arrayBuffer());
    const start = performance.now();
    const output = resize(input, width, height, format);
    const elapsed = performance.now() - start;
    const blob = new Blob([output], { type: `image/${format}` });
    self.postMessage({ blob, elapsed, format });
  } catch (error) {
    self.postMessage({ error: error.message || String(error) });
  }
});
