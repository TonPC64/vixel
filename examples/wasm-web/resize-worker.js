import init, {
  image_dimensions,
  image_info,
  resize,
  resize_rgba,
  transform,
  transform_rgba,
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

    // Full Vixel pipeline execution.
    const lossyWebp = format === "webp-lossy";
    const codec = lossyWebp ? "webp" : format;
    const reqJson = JSON.stringify({
      ...request,
      output_format: lossyWebp ? "png" : codec,
      quality: codec === "jpeg" ? quality : request.quality ?? null,
    });

    let encodedBytes;
    let outWidth;
    let outHeight;
    let previewBlob;

    if (lossyWebp) {
      const rgba = await decodeWithHeifFallback(input, (bytes) => transform_rgba(bytes, reqJson));
      outWidth = rgba.width;
      outHeight = rgba.height;
      const { encodeLossyWebp } = await import("./lossy-webp.js");
      encodedBytes = await encodeLossyWebp(
        { width: outWidth, height: outHeight, data: rgba.into_data() },
        quality,
      );
    } else {
      encodedBytes = await decodeWithHeifFallback(input, (bytes) => transform(bytes, reqJson));
      const [w, h] = image_dimensions(encodedBytes);
      outWidth = w;
      outHeight = h;

      // Most browsers other than Safari cannot render image/tiff inside <img>; supply a lossless PNG preview blob.
      if (codec === "tiff") {
        const pngPreviewReq = JSON.stringify({ ...request, output_format: "png", quality: null });
        const pngBytes = await decodeWithHeifFallback(input, (bytes) =>
          transform(bytes, pngPreviewReq),
        );
        previewBlob = new Blob([pngBytes], { type: "image/png" });
      }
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
