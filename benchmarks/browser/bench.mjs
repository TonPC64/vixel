import { createHash } from "node:crypto";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { loadavg, platform, release, cpus } from "node:os";
import { fileURLToPath } from "node:url";
import { chromium, firefox, webkit } from "playwright-core";
import { build, preview } from "vite";

const fixtures = [
  { id: "photo_1080p", width: 1920, height: 1080, url: "https://picsum.photos/id/1025/1920/1080.jpg" },
  { id: "photo_12mp", width: 4000, height: 3000, url: "https://picsum.photos/id/1015/4000/3000.jpg" },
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
  firefox: () => firefox.launch(),
  webkit: () => webkit.launch(),
};
const selected = process.argv.slice(2);
const engines = selected.length ? selected : Object.keys(browsers);
for (const engine of engines) {
  if (!Object.hasOwn(browsers, engine)) throw new Error(`Unknown browser ${engine}. Use chrome, firefox, or webkit.`);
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
      fixtures: fixtures.map((fixture) => {
        const input = inputs.get(fixture.id);
        return { ...fixture, bytes: input.length, sha256: createHash("sha256").update(input).digest("hex") };
      }),
      rounds, warmups, profileRounds, samples, profiles,
    };
    await mkdir(resultsDir, { recursive: true });
    const path = new URL(`browser-${engine}.json`, resultsDir);
    await writeFile(path, `${JSON.stringify(result, null, 2)}\n`);
    console.log(`Validated ${samples.length} measured outputs. Results: ${fileURLToPath(path)}`);
    for (const { id, format } of workloads) {
      console.log(`\n${id} → ${format}`);
      for (const method of methods) {
        const runs = samples.filter((row) => row.id === id && row.format === format && row.method === method);
        const times = runs.map((row) => row.elapsed).sort((a, b) => a - b);
        const stats = runs.length
          ? `${times[rounds >> 1].toFixed(1)} ms (${times[0].toFixed(1)}–${times.at(-1).toFixed(1)})  ${runs[0].bytes} B`
          : "Native WebP encoding unavailable";
        console.log(`${method.padEnd(12)} ${stats}`);
      }
    }
  } finally {
    await browser.close();
  }
}
