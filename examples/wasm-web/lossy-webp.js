import encode, { init } from "@jsquash/webp/encode.js";
import wasmUrl from "@jsquash/webp/codec/enc/webp_enc.wasm?url";
import simdUrl from "@jsquash/webp/codec/enc/webp_enc_simd.wasm?url";

let ready;

export async function encodeLossyWebp(pixels, quality, method = 2) {
  await (ready ??= init({ locateFile: (file) => file === "webp_enc_simd.wasm" ? simdUrl : wasmUrl }));
  return encode(pixels, { quality, method });
}
