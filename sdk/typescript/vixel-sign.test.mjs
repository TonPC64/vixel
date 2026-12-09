import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { signPayload, signProxyPath, signProxyUrl } from "./vixel-sign.mjs";

const vectors = JSON.parse(
  readFileSync(new URL("../vectors.json", import.meta.url), "utf8"),
);

test("Node/TS SDK matches vixel-server sign golden vectors", () => {
  for (const v of vectors) {
    const cleanOpts = v.options.replace(/^\/+/, "").replace(/\/+$/, "");
    const cleanSrc = v.source.replace(/^\/+/, "");
    assert.equal(
      signPayload(v.key, `${cleanOpts}/${cleanSrc}`),
      v.signature,
      `signature mismatch for ${v.name}`,
    );
    assert.equal(
      signProxyPath(v.key, v.options, v.source),
      v.path,
      `path mismatch for ${v.name}`,
    );
    assert.equal(
      signProxyUrl("https://cdn.example.com/", v.key, v.options, v.source),
      `https://cdn.example.com${v.path}`,
      `url mismatch for ${v.name}`,
    );
  }
});
