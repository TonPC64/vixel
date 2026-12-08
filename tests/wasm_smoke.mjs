import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import init, { blurhash, image_dimensions, image_info, resize, resize_rgba, thumbhash, transform, transform_rgba } from "../target/vixel-web/vixel.js";

const read = (path) => readFile(new URL(path, import.meta.url));
await init({ module_or_path: await read("../target/vixel-web/vixel_bg.wasm") });

const input = await read("../docs/assets/vixel-logo.jpg");
assert.deepEqual([...image_dimensions(input)], [2752, 1536]);
const webp = resize(input, 320, 240, "webp");
assert.equal(Buffer.from(webp.subarray(0, 4)).toString("ascii"), "RIFF");
assert.equal(Buffer.from(webp.subarray(8, 12)).toString("ascii"), "WEBP");

const png = Buffer.from(resize(webp, 800, 800, "png"));
assert.equal(png.subarray(0, 8).toString("hex"), "89504e470d0a1a0a");
assert.equal(png.readUInt32BE(16), 320);
assert.equal(png.readUInt32BE(20), 179);

const jpeg = Buffer.from(resize(png, 160, 160, "jpeg", 90));
assert.equal(jpeg.subarray(0, 2).toString("hex"), "ffd8");
assert.throws(() => resize(input, 0, 240, "webp"), /resize bounds/);
assert.throws(() => resize(input, 320, 240, "jpeg", 256), /quality/);
assert.throws(() => resize(input, 320, 240, "avif"), /choose jpeg/);
assert.throws(() => resize(new Uint8Array(), 320, 240, "webp"), /image header/);

const rgba = resize_rgba(input, 320, 240);
assert.deepEqual([rgba.width, rgba.height], [320, 179]);
const data = rgba.into_data();
assert.equal(data.length, 320 * 179 * 4);
assert.equal(data[3], 255);
const oddJpeg = resize(input, 601, 601, "jpeg");
assert.deepEqual([...image_dimensions(oddJpeg)], [601, 335]);
const oddThumbnail = resize_rgba(oddJpeg, 96, 96);
assert.deepEqual([oddThumbnail.width, oddThumbnail.height], [96, 54]);
oddThumbnail.free();

// A 1 × 1 unpremultiplied RGBA PNG.
const transparent = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGMQUNJoAAABewDbWmeGQgAAAABJRU5ErkJggg==", "base64");
assert.deepEqual([...resize_rgba(transparent, 1, 1).into_data()], [16, 34, 40, 128]);
assert.throws(() => resize_rgba(input, 0, 240), /resize bounds/);

const heic = await read("./fixtures/rotated-grid.heic");
assert.deepEqual([...image_dimensions(heic)], [192, 320]);
assert.throws(() => image_dimensions(new Uint8Array()), /image header/);
const portrait = Buffer.from(resize(heic, 200, 200, "png"));
assert.equal(portrait.subarray(0, 8).toString("hex"), "89504e470d0a1a0a");
assert.equal(portrait.readUInt32BE(16), 120);
assert.equal(portrait.readUInt32BE(20), 200);

// image_info mirrors `vixel img info` and `/info`.
const info = JSON.parse(image_info(input));
assert.deepEqual(Object.keys(info).sort(), ["channels", "hasAlpha", "height", "orientation", "space", "type", "width"]);
assert.equal(info.width, 2752);
assert.equal(info.height, 1536);
assert.equal(info.type, "jpeg");
assert.equal(typeof info.space, "string");
assert.equal(info.hasAlpha, false);
assert.equal(info.channels, 3);
assert.equal(info.orientation, 1);
assert.equal(JSON.parse(image_info(transparent)).hasAlpha, true);
assert.equal(JSON.parse(image_info(transparent)).type, "png");
assert.equal(JSON.parse(image_info(heic)).type, "heic");
assert.throws(() => image_info(new Uint8Array()), /image header/);

// transform: every field of TransformRequest is required.
const request = (ops, extra = {}) =>
  JSON.stringify({ ops, output_format: "png", quality: null, strip_metadata: true, auto_orient: true, ...extra });
const resizeOp = (fit, extra = {}) => ({
  op: "resize", width: 200, height: 100, scale: null, fit, gravity: "center", enlarge: false, ...extra,
});
const dims = (bytes) => [...image_dimensions(bytes)];
const base = resize(input, 400, 400, "jpeg", 90); // 400 x 223
assert.deepEqual(dims(base), [400, 223]);

assert.deepEqual(dims(transform(base, request([resizeOp("contain")]))), [179, 100]);
assert.deepEqual(dims(transform(base, request([resizeOp("cover")]))), [200, 100]);
assert.deepEqual(dims(transform(base, request([resizeOp("smart")]))), [200, 100]);
assert.deepEqual(dims(transform(base, request([resizeOp("exact")]))), [200, 100]);
assert.deepEqual(dims(transform(base, request([resizeOp("cover", { gravity: "northwest" })]))), [200, 100]);
assert.deepEqual(dims(transform(base, request([resizeOp("cover", { gravity: "fp:0.8:0.2" })]))), [200, 100]);
assert.throws(() => transform(base, request([resizeOp("cover", { gravity: "fp:1.5:0.2" })])), /focal point/);

// BlurHash helper and transform output_format: "blurhash".
const bhDefault = blurhash(input);
assert.equal(typeof bhDefault, "string");
assert.ok(bhDefault.length >= 20);
const bhCustom = blurhash(input, 5, 4);
assert.ok(bhCustom.length > bhDefault.length);
assert.throws(() => blurhash(input, 10, 3), /blurhash components/);
const bhViaTransform = Buffer.from(
  transform(base, request([], { output_format: "blurhash", blurhash_components: [4, 3] })),
).toString("utf8");
assert.equal(bhViaTransform.length, bhDefault.length);
assert.deepEqual(
  dims(transform(base, request([resizeOp("contain", { width: null, height: null, scale: 0.5 })]))),
  [200, 112],
);
assert.deepEqual(dims(transform(base, request([resizeOp("contain", { width: 800, height: 800 })]))), [400, 223]);
assert.deepEqual(
  dims(transform(base, request([resizeOp("contain", { width: 800, height: 800, enlarge: true })]))),
  [800, 446],
);
assert.deepEqual(dims(transform(base, request([{ op: "extract", left: 10, top: 20, width: 100, height: 50 }]))), [100, 50]);
assert.deepEqual(dims(transform(base, request([{ op: "extract", left: 350, top: 200, width: 100, height: 100 }]))), [50, 23]);
assert.deepEqual(dims(transform(base, request([{ op: "rotate", angle: "Deg90" }]))), [223, 400]);
assert.deepEqual(dims(transform(base, request([{ op: "rotate", angle: "Deg180" }]))), [400, 223]);
assert.deepEqual(dims(transform(base, request([{ op: "rotate", angle: "Deg270" }]))), [223, 400]);

// Pixel-level checks on a small RGBA result.
const pixels = (ops, extra) => {
  const out = transform_rgba(base, request(ops, extra));
  const result = { width: out.width, height: out.height, data: out.into_data() };
  return result;
};
const plain = pixels([]);
const flipH = pixels([{ op: "fliphorizontal" }]);
const flipV = pixels([{ op: "flipvertical" }]);
const px = (img, x, y) => [...img.data.subarray((y * img.width + x) * 4, (y * img.width + x) * 4 + 4)];
assert.deepEqual(px(flipH, 0, 5), px(plain, plain.width - 1, 5));
assert.deepEqual(px(flipV, 7, 0), px(plain, 7, plain.height - 1));
const gray = pixels([{ op: "grayscale" }]);
for (let i = 0; i < gray.data.length; i += 4) {
  assert.ok(Math.abs(gray.data[i] - gray.data[i + 1]) <= 1 && Math.abs(gray.data[i + 1] - gray.data[i + 2]) <= 1);
}
const differs = (a, b) => a.data.some((v, i) => v !== b.data[i]);
assert.ok(differs(pixels([{ op: "blur", sigma: 3 }]), plain));
assert.ok(differs(pixels([{ op: "sharpen", sigma: 2 }]), plain));
const mark = pixels([
  { op: "watermarktext", text: "VIXEL 2025", opacity: 1, gravity: "southeast", scale: 0.1, color: [255, 0, 0] },
]);
assert.deepEqual([mark.width, mark.height], [plain.width, plain.height]);
assert.ok(differs(mark, plain));

// Output formats.
const magic = (bytes) => Buffer.from(bytes.subarray(0, 12));
const formats = {
  jpeg: (b) => b.subarray(0, 2).toString("hex") === "ffd8",
  png: (b) => b.subarray(0, 8).toString("hex") === "89504e470d0a1a0a",
  webp: (b) => b.subarray(0, 4).toString("ascii") === "RIFF" && b.subarray(8, 12).toString("ascii") === "WEBP",
  gif: (b) => b.subarray(0, 3).toString("ascii") === "GIF",
  tiff: (b) => ["49492a00", "4d4d002a"].includes(b.subarray(0, 4).toString("hex")),
};
for (const [name, check] of Object.entries(formats)) {
  const out = transform(base, request([], { output_format: name, quality: name === "jpeg" ? 70 : null }));
  assert.ok(check(magic(out)), `${name} signature`);
  assert.deepEqual(dims(out), [400, 223]);
}
const lowQ = transform(base, request([], { output_format: "jpeg", quality: 10 }));
const highQ = transform(base, request([], { output_format: "jpeg", quality: 95 }));
assert.ok(lowQ.length < highQ.length);
const lowWebp = transform(base, request([], { output_format: "webp", quality: 25 }));
const highWebp = transform(base, request([], { output_format: "webp", quality: 92 }));
const losslessWebp = transform(base, request([], { output_format: "webp", quality: 80, lossless: true }));
assert.ok(lowWebp.length < highWebp.length);
assert.ok(highWebp.length < losslessWebp.length);

// transform_rgba returns the same geometry as transform.
const rgbaOut = transform_rgba(base, request([{ op: "rotate", angle: "Deg90" }]));
assert.deepEqual([rgbaOut.width, rgbaOut.height], [223, 400]);
assert.equal(rgbaOut.into_data().length, 223 * 400 * 4);

// Errors.
assert.throws(() => transform(base, "{not json"), /invalid transform request JSON/);
assert.throws(() => transform(base, JSON.stringify({ ops: [] })), /invalid transform request JSON/);
assert.throws(() => transform(base, request([{ op: "bogus" }])), /invalid transform request JSON/);
assert.throws(() => transform_rgba(base, "nope"), /invalid transform request JSON/);
assert.throws(() => transform(base, request([], { output_format: "avif" })), /choose jpeg/);
assert.throws(
  () => transform(base, request([{ op: "extract", left: 400, top: 0, width: 10, height: 10 }])),
  /extract offset/,
);
assert.throws(
  () => transform(base, request([{ op: "extract", left: 0, top: 0, width: 0, height: 10 }])),
  /extract width and height/,
);
assert.throws(() => transform(base, request(Array.from({ length: 17 }, () => ({ op: "grayscale" })))), /at most 16/);
assert.doesNotThrow(() => transform(base, request(Array.from({ length: 16 }, () => ({ op: "grayscale" })))));
assert.throws(() => transform(base, request([], { output_format: "jpeg", quality: 0 })), /quality/);
assert.throws(() => transform(base, request([], { output_format: "jpeg", quality: 101 })), /quality/);
assert.throws(() => transform(base, request([], { quality: 1.5 })), /invalid transform request JSON/);
assert.throws(() => transform(base, request([resizeOp("contain", { width: 9000 })])), /resize bounds/);
assert.throws(() => transform(base, request([resizeOp("contain", { scale: 9 })])), /scale/);
assert.throws(() => transform(base, request([{ op: "blur", sigma: 0 }])), /sigma/);
assert.throws(() => transform(new Uint8Array(), request([])), /image header/);

// v0.8.0: thumbhash, pad fit mode, png_quantize, and max_bytes.
const th = thumbhash(base);
assert.equal(typeof th, "string");
assert.ok(th.length > 0);
const padOut = transform(base, request([resizeOp("pad", { width: 100, height: 100 })], { output_format: "png", png_quantize: true }));
assert.ok(Buffer.from(padOut).includes(Buffer.from("PLTE")));
const maxBytesOut = transform(base, request([], { output_format: "jpeg", max_bytes: 8000 }));
assert.ok(maxBytesOut.length <= 8000);
