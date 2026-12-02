import initPublished, { resize as publishedResize } from "@tonpc64/vixel-wasm";
import initVixel, { image_dimensions, resize, resize_rgba } from "../../target/vixel-web/vixel.js";
import vixelUrl from "../../target/vixel-web/vixel_bg.wasm?url";
import decodeJpeg, { init as initJpegDecoder } from "@jsquash/jpeg/decode.js";
import encodeJpeg, { init as initJpegEncoder } from "@jsquash/jpeg/encode.js";
import jpegDecoderUrl from "@jsquash/jpeg/codec/dec/mozjpeg_dec.wasm?url";
import jpegEncoderUrl from "@jsquash/jpeg/codec/enc/mozjpeg_enc.wasm?url";
import resizePixels from "@jsquash/resize";
import encodeWebp from "@jsquash/webp/encode.js";
import { Pica } from "pica";
import { encodeLossyWebp } from "../../examples/wasm-web/lossy-webp.js";

const pica = new Pica();
const sources = new Map();
const quality = { jpeg: 82, webp: 80 };
let bitmapResize;

const methods = {
  async Vixel(input, format, stage) {
    if (format === "jpeg") {
      return resize(new Uint8Array(input), 600, 400, "jpeg", quality.jpeg);
    }
    const pixels = resize_rgba(new Uint8Array(input), 600, 400);
    const { width, height } = pixels;
    const data = pixels.into_data();
    stage("Decode and resize to RGBA");
    return encodeLossyWebp({ width, height, data }, quality.webp);
  },
  async "Vixel 0.3.0"(input, format, stage) {
    if (format === "jpeg") {
      return publishedResize(new Uint8Array(input), 600, 400, "jpeg", quality.jpeg);
    }
    const png = publishedResize(new Uint8Array(input), 600, 400, "png");
    stage("Decode, resize, encode PNG");
    const bitmap = await createImageBitmap(new Blob([png], { type: "image/png" }));
    try {
      const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
      const context = canvas.getContext("2d");
      context.drawImage(bitmap, 0, 0);
      return await encodeLossyWebp(context.getImageData(0, 0, bitmap.width, bitmap.height), quality.webp, 4);
    } finally {
      bitmap.close();
    }
  },
  async jSquash(input, format, stage, { width, height }) {
    const pixels = await decodeJpeg(input);
    stage("Decode JPEG");
    const resized = await resizePixels(pixels, { width, height, method: "lanczos3", linearRGB: false });
    stage("Resize");
    const encode = format === "jpeg" ? encodeJpeg : encodeWebp;
    return encode(resized, { quality: quality[format] });
  },
  async Pica(input, format, stage, { width, height }) {
    const bitmap = await createImageBitmap(new Blob([input], { type: "image/jpeg" }));
    stage("Decode JPEG");
    const canvas = new OffscreenCanvas(width, height);
    try {
      await pica.resize(bitmap, canvas);
    } finally {
      bitmap.close();
    }
    stage("Resize");
    return canvas.convertToBlob({ type: `image/${format}`, quality: quality[format] / 100 });
  },
  async Canvas(input, format, stage, { width, height }) {
    const source = new Blob([input], { type: "image/jpeg" });
    const canvas = new OffscreenCanvas(width, height);
    if (bitmapResize) {
      const bitmap = await createImageBitmap(source, { resizeWidth: width, resizeHeight: height, resizeQuality: "high" });
      canvas.getContext("bitmaprenderer").transferFromImageBitmap(bitmap);
    } else {
      const bitmap = await createImageBitmap(source);
      try {
        const context = canvas.getContext("2d");
        context.imageSmoothingQuality = "high";
        context.drawImage(bitmap, 0, 0, width, height);
      } finally {
        bitmap.close();
      }
    }
    stage("Decode and resize");
    return canvas.convertToBlob({ type: `image/${format}`, quality: quality[format] / 100 });
  },
};

window.prepare = async (fixtures) => {
  await Promise.all([
    initVixel({ module_or_path: vixelUrl }),
    initPublished(),
    initJpegDecoder({ locateFile: () => jpegDecoderUrl }),
    initJpegEncoder({ locateFile: () => jpegEncoderUrl }),
  ]);
  for (const { id, width, height } of fixtures) {
    const response = await fetch(`/fixtures/${id}.jpg`);
    if (!response.ok) throw new Error(`Fixture ${id} returned ${response.status}`);
    const input = await response.arrayBuffer();
    const [actualWidth, actualHeight] = image_dimensions(new Uint8Array(input));
    if (actualWidth !== width || actualHeight !== height) throw new Error(`Unexpected dimensions for ${id}`);
    const scale = Math.min(600 / width, 400 / height);
    sources.set(id, { input, width: Math.round(width * scale), height: Math.round(height * scale) });
  }
  const canvas = new OffscreenCanvas(2, 2);
  canvas.getContext("2d").fillRect(0, 0, 2, 2);
  const bitmap = await createImageBitmap(canvas, { resizeWidth: 1, resizeHeight: 1, resizeQuality: "high" });
  bitmapResize = bitmap.width === 1 && bitmap.height === 1 &&
    !!new OffscreenCanvas(1, 1).getContext("bitmaprenderer");
  bitmap.close();
  const webp = await canvas.convertToBlob({ type: "image/webp", quality: 0.8 });
  return {
    methods: Object.keys(methods),
    canvasResize: bitmapResize ? "createImageBitmap" : "drawImage",
    canvasWebp: isLossyWebp(await webp.arrayBuffer()),
  };
};

function isLossyWebp(buffer) {
  const view = new DataView(buffer);
  if (view.byteLength < 20 || view.getUint32(0) !== 0x52494646 || view.getUint32(8) !== 0x57454250) {
    return false;
  }
  for (let offset = 12; offset + 8 <= view.byteLength;) {
    const size = view.getUint32(offset + 4, true);
    const end = offset + 8 + size;
    if (end > view.byteLength) return false;
    if (view.getUint32(offset) === 0x56503820) return size > 0;
    offset = end + (size % 2);
  }
  return false;
}

window.measure = async ({ method, id, format, profile = false }) => {
  const { input, width, height } = sources.get(id);
  const stages = {};
  const start = performance.now();
  let previous = start;
  const stage = profile ? (name) => {
    const now = performance.now();
    stages[name] = now - previous;
    previous = now;
  } : () => {};
  const output = await methods[method](input, format, stage, { width, height });
  const elapsed = performance.now() - start;
  stage(method.startsWith("Vixel") && format === "jpeg" ? "Decode, resize, encode JPEG" : "Encode output");

  const blob = output instanceof Blob ? output : new Blob([output], { type: `image/${format}` });
  const valid = format === "jpeg"
    ? new DataView(await blob.slice(0, 2).arrayBuffer()).getUint16(0) === 0xffd8
    : isLossyWebp(await blob.arrayBuffer());
  if (!valid) throw new Error(`Wrong output format for ${method} ${id} ${format}`);
  const decoded = await createImageBitmap(blob);
  try {
    if (decoded.width !== width || decoded.height !== height) {
      throw new Error(`Wrong size for ${method} ${id} ${format}: ${decoded.width} × ${decoded.height}`);
    }
  } finally {
    decoded.close();
  }
  return { elapsed, bytes: blob.size, stages };
};
