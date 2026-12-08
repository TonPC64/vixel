import assert from "node:assert/strict";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import MarkdownIt from "markdown-it";

const guides = { cli: "CLI", server: "Server", wasm: "WASM", releases: "Releases" };
const repository = "https://github.com/TonPC64/vixel";
const markdown = new MarkdownIt();

markdown.renderer.rules.heading_open = (tokens, index, options, { anchors }, renderer) => {
  const id = tokens[index + 1].content.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
  assert(id && !anchors.has(id), `Invalid or duplicate heading ID: ${id}`);
  anchors.add(id);
  tokens[index].attrSet("id", id);
  return renderer.renderToken(tokens, index, options);
};

markdown.renderer.rules.link_open = (tokens, index, options, env, renderer) => {
  const token = tokens[index];
  const href = token.attrGet("href");
  const guide = href.replace(`${repository}/blob/main/docs/`, "");
  if (/^(cli|server|wasm|releases)\.md(?:#|$)/.test(guide)) {
    token.attrSet("href", guide.replace(".md", ".html"));
  } else if (href.startsWith("../")) {
    const path = href.slice(3);
    token.attrSet("href", `${repository}/${path.endsWith("/") ? "tree" : "blob"}/main/${path}`);
  }
  return renderer.renderToken(tokens, index, options);
};

const output = new URL("./docs/", import.meta.url);
await mkdir(output, { recursive: true });

for (const [mode, label] of Object.entries(guides)) {
  const source = await readFile(new URL(`../../docs/${mode}.md`, import.meta.url), "utf8");
  const navigation = Object.entries(guides).map(([name, text]) =>
    `<a href="${name}.html"${name === mode ? ' aria-current="page"' : ""}>${text}</a>`,
  ).join("\n          ");

  await writeFile(new URL(`${mode}.html`, output), `<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <title>Vixel ${label} guide</title>
    <link rel="stylesheet" href="../style.css">
  </head>
  <body>
    <header class="site-header">
      <div class="container header-content">
        <a class="brand" href="../">vixel</a>
        <nav class="guide-nav" aria-label="Documentation">
          <a href="../">Demo</a>
          ${navigation}
        </nav>
      </div>
    </header>
    <main class="container guide">
${markdown.render(source, { anchors: new Set() })}
    </main>
  </body>
</html>
`);
}
