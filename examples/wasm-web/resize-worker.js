import init, {
  blurhash,
  image_dimensions,
  image_info,
  resize,
  thumbhash,
  transform,
} from "../../target/vixel-web/vixel.js";
import wasmUrl from "../../target/vixel-web/vixel_bg.wasm?url";

let ready;

function isHeif(input) {
  const header = new TextDecoder().decode(input.subarray(4, 12));
  return /^ftyp(?:hei[cmsx]|hev[cmsx]|mif[12]|msf1)$/.test(header);
}

function readHeaderMetadata(input) {
  try {
    const info = JSON.parse(image_info(input));
    const [orientedWidth, orientedHeight] = image_dimensions(input);
    return { ...info, orientedWidth, orientedHeight };
  } catch {
    try {
      const [orientedWidth, orientedHeight] = image_dimensions(input);
      return { width: orientedWidth, height: orientedHeight, orientedWidth, orientedHeight };
    } catch {
      return undefined;
    }
  }
}

async function decodeWithHeifFallback(input, run) {
  try {
    return await run(input);
  } catch (error) {
    if (!isHeif(input) || !/max_src_dimension|max_src_pixels|pixel memory budget|unsupported image format/.test(error.message)) {
      throw error;
    }
    const { prepareHeif } = await import("./heif.js");
    const jpeg = await prepareHeif(input);
    return run(new Uint8Array(await jpeg.arrayBuffer()));
  }
}

self.addEventListener("message", async ({ data }) => {
  const { source, inspectId, previewId, jobId, request, format, quality } = data;
  let info;
  try {
    const start = performance.now();
    await (ready ??= init({ module_or_path: wasmUrl }));
    const input = new Uint8Array(await source.arrayBuffer());
    info = readHeaderMetadata(input);

    // Header-only inspection request (zero pixel decode).
    if (inspectId !== undefined) {
      self.postMessage({ inspectId, info });
      return;
    }

    // Fallback preview generation when browser <img> cannot render the raw source directly (e.g. HEIC/TIFF).
    if (previewId !== undefined) {
      const previewCodec = info?.hasAlpha ? "png" : "jpeg";
      const output = await decodeWithHeifFallback(input, (bytes) =>
        resize(bytes, 1024, 1024, previewCodec),
      );
      const blob = new Blob([output], { type: `image/${previewCodec}` });
      self.postMessage({
        previewId,
        blob,
        codec: previewCodec,
        info,
        dimensions: info ? [info.orientedWidth, info.orientedHeight] : undefined,
      });
      return;
    }

    // Full Vixel pipeline execution (both lossy VP8 and lossless VP8L WebP are native pure-Rust in v0.5.0+).
    const lossyWebp = format === "webp-lossy";
    const losslessWebp = format === "webp";
    const codec = lossyWebp ? "webp" : format;
    const reqJson = JSON.stringify({
      ...request,
      output_format: codec,
      quality: lossyWebp || codec === "jpeg" ? quality : request.quality ?? null,
      lossless: losslessWebp,
    });

    let previewBlob;
    const encodedBytes = await decodeWithHeifFallback(input, (bytes) => transform(bytes, reqJson));
    const [outWidth, outHeight] = image_dimensions(encodedBytes);
    let hash;
    try {
      hash = blurhash(encodedBytes);
    } catch {
      hash = undefined;
    }
    let thash;
    try {
      thash = thumbhash(encodedBytes);
    } catch {
      thash = undefined;
    }

    // Most browsers other than Safari cannot render image/tiff inside <img>; supply a lossless PNG preview blob.
    if (codec === "tiff") {
      const pngPreviewReq = JSON.stringify({ ...request, output_format: "png", quality: null });
      const pngBytes = await decodeWithHeifFallback(input, (bytes) =>
        transform(bytes, pngPreviewReq),
      );
      previewBlob = new Blob([pngBytes], { type: "image/png" });
    }

    const blob = new Blob([encodedBytes], { type: `image/${codec}` });
    const elapsed = performance.now() - start;
    self.postMessage({
      jobId,
      blob,
      previewBlob,
      elapsed,
      codec,
      outputDimensions: [outWidth, outHeight],
      blurhash: hash,
      thumbhash: thash,
      info,
    });
  } catch (error) {
    self.postMessage({
      error: error.message || String(error),
      inspectId,
      previewId,
      jobId,
      info,
      dimensions: info ? [info.orientedWidth, info.orientedHeight] : undefined,
    });
  }
});
