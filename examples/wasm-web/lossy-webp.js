import encode, { init } from "@jsquash/webp/encode.js";
import wasmUrl from "@jsquash/webp/codec/enc/webp_enc.wasm?url";
import simdUrl from "@jsquash/webp/codec/enc/webp_enc_simd.wasm?url";

let ready;

export async function encodeLossyWebp(png, quality) {
  await (ready ??= init({ locateFile: (file) => file === "webp_enc_simd.wasm" ? simdUrl : wasmUrl }));
  const bitmap = await createImageBitmap(new Blob([png], { type: "image/png" }));
  try {
    const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
    const context = canvas.getContext("2d");
    context.drawImage(bitmap, 0, 0);
    return await encode(context.getImageData(0, 0, bitmap.width, bitmap.height), { quality });
  } finally {
    bitmap.close();
  }
}
