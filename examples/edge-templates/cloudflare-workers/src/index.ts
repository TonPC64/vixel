import init, { resize } from "@tonpc64/vixel-wasm";
import wasmModule from "@tonpc64/vixel-wasm/vixel_bg.wasm";

let initialized = false;

export default {
  async fetch(request: Request): Promise<Response> {
    if (!initialized) {
      await init({ module_or_path: wasmModule });
      initialized = true;
    }

    const url = new URL(request.url);
    const src = url.searchParams.get("url");
    if (!src) {
      return new Response("Missing ?url= query parameter", { status: 400 });
    }

    const width = Number(url.searchParams.get("w") ?? "800");
    const height = Number(url.searchParams.get("h") ?? "600");
    const format = url.searchParams.get("f") ?? "webp";
    const quality = Number(url.searchParams.get("q") ?? "82");

    const upstream = await fetch(src);
    if (!upstream.ok) {
      return new Response("Upstream fetch failed", { status: 502 });
    }

    const input = new Uint8Array(await upstream.arrayBuffer());
    const output = resize(input, width, height, format, quality);

    return new Response(output, {
      headers: {
        "content-type": `image/${format === "jpg" ? "jpeg" : format}`,
        "cache-control": "public, max-age=31536000, immutable",
      },
    });
  },
};
