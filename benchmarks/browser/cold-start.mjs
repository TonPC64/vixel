import assert from 'node:assert/strict';
import { once } from 'node:events';
import { readFile, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { cpus, loadavg } from 'node:os';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { gzipSync } from 'node:zlib';
import { chromium, firefox, webkit } from 'playwright-core';

const warmups = 2;
const rounds = 12;
const rates = { loopback: 0, '20mbps': 2_500_000 };
const browsers = {
  chromium: () => chromium.launch({ channel: 'chromium' }),
  firefox: () => firefox.launch(),
  webkit: () => webkit.launch(),
};
const [before, after, output = 'target/wasm-startup.json'] = process.argv.slice(2);
assert.ok(before && after, 'Usage: node cold-start.mjs <baseline bundle> <candidate bundle> [results.json]');
const folders = { before, after };
const mimeTypes = { 'vixel.js': 'text/javascript', 'vixel_bg.wasm': 'application/wasm' };
const bundles = new Map();
for (const [variant, folder] of Object.entries(folders)) {
  for (const [file, type] of Object.entries(mimeTypes)) {
    const body = await readFile(join(folder, file));
    bundles.set(`${variant}/${file}`, { type, decodedBytes: body.length, compressed: gzipSync(body) });
  }
}

const server = createServer(async (request, response) => {
  if (request.url === '/') {
    response.writeHead(200, { 'Content-Type': 'text/html', 'Cache-Control': 'no-store' });
    response.end('<!doctype html><title>Vixel WASM cold start</title>');
    return;
  }
  const [, mode, variant, , file] = request.url.split('/');
  const asset = bundles.get(`${variant}/${file}`);
  if (!asset || !Object.hasOwn(rates, mode)) {
    response.writeHead(404).end();
    return;
  }
  const { compressed, type } = asset;
  response.writeHead(200, {
    'Content-Type': type,
    'Content-Encoding': 'gzip',
    'Content-Length': compressed.length,
    'Cache-Control': 'no-store',
  });
  const rate = rates[mode];
  if (rate === 0) {
    response.end(compressed);
    return;
  }
  const started = performance.now();
  const chunk = 32 * 1024;
  for (let offset = 0; offset < compressed.length; offset += chunk) {
    const end = Math.min(offset + chunk, compressed.length);
    const wait = (end * 1_000) / rate - (performance.now() - started);
    if (wait > 0) await delay(wait);
    response.write(compressed.subarray(offset, end));
  }
  response.end();
});
server.listen(0, '127.0.0.1');
await once(server, 'listening');
const origin = `http://127.0.0.1:${server.address().port}`;
const results = {
  cpu: cpus()[0].model, cores: cpus().length, initialLoad: loadavg(),
  warmups, rounds, rates, browsers: {},
  bundles: Object.fromEntries([...bundles].map(([file, asset]) => [file, {
    decodedBytes: asset.decodedBytes, gzipBytes: asset.compressed.length,
  }])),
  samples: [],
};
const rows = [];
try {
  for (const [engine, launch] of Object.entries(browsers)) {
    const browser = await launch();
    try {
      results.browsers[engine] = browser.version();
      for (const mode of Object.keys(rates)) {
        for (let round = -warmups; round < rounds; round++) {
          const order = round % 2 === 0 ? ['before', 'after'] : ['after', 'before'];
          for (const variant of order) {
            const context = await browser.newContext();
            let sample;
            try {
              const page = await context.newPage();
              await page.goto(origin);
              const path = `/${mode}/${variant}/${engine}-${round}/`;
              sample = await page.evaluate(async (path) => {
                const start = performance.now();
                const module = await import(`${path}vixel.js`);
                await module.default();
                const readyMs = performance.now() - start;
                const wasmUrl = new URL(`${path}vixel_bg.wasm`, location.href).href;
                const transfer = performance.getEntriesByName(wasmUrl).at(-1);
                const image = Uint8Array.from(atob('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGMQUNJoAAABewDbWmeGQgAAAABJRU5ErkJggg=='), c => c.charCodeAt(0));
                return {
                  readyMs, fetchMs: transfer?.duration,
                  gzipBytes: transfer?.encodedBodySize, decodedBytes: transfer?.decodedBodySize,
                  dimensions: [...module.image_dimensions(image)],
                };
              }, path);
            } finally {
              await context.close();
            }
            assert.deepEqual(sample.dimensions, [1, 1]);
            assert.equal(sample.gzipBytes, results.bundles[`${variant}/vixel_bg.wasm`].gzipBytes);
            assert.equal(sample.decodedBytes, results.bundles[`${variant}/vixel_bg.wasm`].decodedBytes);
            assert.ok(sample.readyMs > 0 && sample.fetchMs > 0);
            if (round >= 0) results.samples.push({ engine, mode, round, variant, ...sample });
          }
        }
        const samples = results.samples.filter(row => row.engine === engine && row.mode === mode);
        const show = (variant, key) => {
          const values = samples.filter(row => row.variant === variant).map(row => row[key]).sort((a, b) => a - b);
          const median = (values[rounds / 2 - 1] + values[rounds / 2]) / 2;
          return `${median.toFixed(1)} (${values[0].toFixed(1)}–${values.at(-1).toFixed(1)})`;
        };
        rows.push(`| ${engine} ${browser.version()} | ${mode} | ${show('before', 'readyMs')} | ${show('after', 'readyMs')} | ${show('before', 'fetchMs')} | ${show('after', 'fetchMs')} |`);
      }
    } finally {
      await browser.close();
    }
  }
} finally {
  server.close();
}
assert.equal(results.samples.length, Object.keys(browsers).length * Object.keys(rates).length * rounds * 2);
await writeFile(output, JSON.stringify({ ...results, finalLoad: loadavg() }, null, 2) + '\n');
const baseline = results.bundles['before/vixel_bg.wasm'];
const candidate = results.bundles['after/vixel_bg.wasm'];
console.log([
  '## WASM cold startup',
  '',
  `Runner: ${results.cpu}, ${results.cores} logical CPUs.`,
  `WASM size: ${baseline.decodedBytes} → ${candidate.decodedBytes} bytes raw, ${baseline.gzipBytes} → ${candidate.gzipBytes} bytes gzip.`,
  '',
  `Each cell shows median (min–max) in milliseconds for ${rounds} samples per build. Validated all ${results.samples.length} measured initializations.`,
  '',
  '| Browser | Transfer | Ready baseline | Ready candidate | WASM fetch baseline | WASM fetch candidate |',
  '| --- | --- | ---: | ---: | ---: | ---: |',
  ...rows,
].join('\n'));
