import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { appendFile, mkdir, readFile, writeFile } from "node:fs/promises";
import { loadavg, platform, release, cpus } from "node:os";
import { fileURLToPath } from "node:url";
import { chromium, firefox, webkit } from "playwright-core";
import { build, preview } from "vite";

const fixtures = [
  { id: "photo_1080p", width: 1920, height: 1080, url: "https://picsum.photos/id/1025/1920/1080.jpg", sha256: "717c665889a6b3dffc0c1fc5ed2e49d9920d08ec6a5b31fcd9a96d3d06898b1a" },
  { id: "photo_12mp", width: 4000, height: 3000, url: "https://picsum.photos/id/1015/4000/3000.jpg", sha256: "1c7daf6a66122a625d0a038db3f253039c30da5c6aee22c7993c2bdac5a77fcc" },
];
const rounds = 15;
const warmups = 3;
const profileRounds = 5;
const formats = ["jpeg", "webp"];
const root = fileURLToPath(new URL("./", import.meta.url));
const fixtureDir = new URL("../fixtures/", import.meta.url);
const resultsDir = new URL("../results/", import.meta.url);
const config = { root, configFile: false, resolve: { dedupe: ["@jsquash/webp"] } };
const browsers = {
  chrome: () => chromium.launch({ channel: "chrome" }),
  chromium: () => chromium.launch({ channel: "chromium" }),
  firefox: () => firefox.launch(),
  webkit: () => webkit.launch(),
};
const selected = process.argv.slice(2);
const engines = selected.length ? selected : ["chrome", "firefox", "webkit"];
for (const engine of engines) {
  if (!Object.hasOwn(browsers, engine)) throw new Error(`Unknown browser ${engine}. Use ${Object.keys(browsers).join(", ")}.`);
}

await mkdir(fixtureDir, { recursive: true });
const inputs = new Map(await Promise.all(fixtures.map(async ({ id, url }) => {
  const path = new URL(`${id}.jpg`, fixtureDir);
  try {
    return [id, await readFile(path)];
  } catch (error) {
    if (error.code !== "ENOENT") throw error;
  }
  const response = await fetch(url, { signal: AbortSignal.timeout(30_000) });
  if (!response.ok) throw new Error(`${url} returned ${response.status}`);
  const bytes = Buffer.from(await response.arrayBuffer());
  await writeFile(path, bytes);
  return [id, bytes];
})));
for (const { id, sha256 } of fixtures) {
  assert.equal(createHash("sha256").update(inputs.get(id)).digest("hex"), sha256, `Unexpected fixture bytes for ${id}`);
}

await build(config);
const server = await preview({
  ...config,
  preview: {
    host: "127.0.0.1",
    headers: {
      "Cross-Origin-Opener-Policy": "same-origin",
      "Cross-Origin-Embedder-Policy": "require-corp",
    },
  },
});
try {
  for (const engine of engines) await benchmark(engine);
} finally {
  await new Promise((resolve, reject) => server.httpServer.close((error) => error ? reject(error) : resolve()));
}

async function benchmark(engine) {
  const browser = await browsers[engine]();
  try {
    const page = await browser.newPage();
    page.on("pageerror", (error) => console.error(error));
    await page.route("**/fixtures/*.jpg", (route) => {
      const name = new URL(route.request().url()).pathname.split("/").at(-1);
      return route.fulfill({ contentType: "image/jpeg", body: inputs.get(name.slice(0, -4)) });
    });
    const { port } = server.httpServer.address();
    await page.goto(`http://127.0.0.1:${port}/`);
    await page.waitForFunction(() => typeof window.prepare === "function");
    const { methods, canvasResize, canvasWebp } = await page.evaluate((fixtures) => window.prepare(fixtures), fixtures);
    const supported = (method, format) => canvasWebp || format !== "webp" || !["Canvas", "Pica"].includes(method);
    const workloads = fixtures.flatMap(({ id }) => formats.map((format) => ({
      id, format, candidates: methods.filter((method) => supported(method, format)),
    })));
    const samples = [];
    const profiles = [];
    const run = async (count, record, profile = false) => {
      for (let i = 0; i < count; i++) {
        for (let j = 0; j < workloads.length; j++) {
          const { candidates, ...workload } = workloads[(i + j) % workloads.length];
          for (let k = 0; k < candidates.length; k++) {
            const method = candidates[(i + j + k) % candidates.length];
            const options = { ...workload, method, profile };
            const result = await page.evaluate((options) => window.measure(options), options);
            record.push({ ...workload, method, ...result });
          }
        }
      }
    };
    await run(warmups, []);
    const initialLoad = loadavg();
    console.log(`Measuring ${rounds} interleaved rounds in ${engine} ${browser.version()} using Canvas ${canvasResize}`);
    await run(rounds, samples);
    const finalLoad = loadavg();
    await run(profileRounds, profiles, true);
    const result = {
      system: { platform: platform(), release: release(), cpu: cpus()[0].model, cores: cpus().length, initialLoad, finalLoad },
      browser: { engine, version: browser.version(), canvasResize, canvasWebp },
      fixtures: fixtures.map((fixture) => ({ ...fixture, bytes: inputs.get(fixture.id).length })),
      rounds, warmups, profileRounds, samples, profiles,
    };
    await mkdir(resultsDir, { recursive: true });
    const path = new URL(`browser-${engine}.json`, resultsDir);
    await writeFile(path, `${JSON.stringify(result, null, 2)}\n`);
    console.log(`Validated ${samples.length} measured outputs. Results: ${fileURLToPath(path)}`);
    const summary = [
      `### Warm image processing in ${engine} ${browser.version()}`,
      "",
      `Median (min–max) in milliseconds over ${rounds} samples per method, followed by output bytes.`,
      "",
      `| Input and output | ${methods.join(" | ")} | Vixel output parity |`,
      `| --- | ${methods.map(() => "---:").join(" | ")} | --- |`,
    ];
    for (const { id, format } of workloads) {
      const workload = samples.filter((row) => row.id === id && row.format === format);
      const stats = methods.map((method) => {
        const runs = workload.filter((row) => row.method === method);
        const times = runs.map((row) => row.elapsed).sort((a, b) => a - b);
        return runs.length
          ? `${times[rounds >> 1].toFixed(1)} (${times[0].toFixed(1)}–${times.at(-1).toFixed(1)}), ${runs[0].bytes} B`
          : "Unavailable";
      });
      const vixelDigests = new Set(workload.filter((row) => row.method.startsWith("Vixel")).map((row) => row.digest));
      summary.push(`| ${id} → ${format} | ${stats.join(" | ")} | ${vixelDigests.size === 1 ? "Byte-identical" : "Different bytes"} |`);
    }
    const report = `${summary.join("\n")}\n\n`;
    console.log(report);
    if (process.env.GITHUB_STEP_SUMMARY) await appendFile(process.env.GITHUB_STEP_SUMMARY, report);
  } finally {
    await browser.close();
  }
}
