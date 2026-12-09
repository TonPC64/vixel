import init, { resize } from "@tonpc64/vixel-wasm";

await init();

Deno.serve(async (request: Request) => {
  const url = new URL(request.url);
  const src = url.searchParams.get("url");
  if (!src) {
    return new Response("Usage: /?url=https://picsum.photos/id/1025/1200/800.jpg&w=400&h=300&f=webp", {
      status: 400,
    });
  }

  const width = Number(url.searchParams.get("w") ?? "400");
  const height = Number(url.searchParams.get("h") ?? "300");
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
});
