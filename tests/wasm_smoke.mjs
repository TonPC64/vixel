import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import init, { image_dimensions, resize, resize_rgba } from "../target/vixel-web/vixel.js";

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
