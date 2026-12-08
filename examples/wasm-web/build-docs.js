import assert from "node:assert/strict";
import { copyFile, mkdir, readFile, writeFile } from "node:fs/promises";
import MarkdownIt from "markdown-it";

const guides = { cli: "CLI", server: "Server", wasm: "WASM", api: "API", releases: "Releases" };
const navItems = [
  { id: "playground", label: "Playground", href: "" },
  ...Object.entries(guides).map(([id, label]) => ({ id, label, href: `docs/${id}.html` })),
];
const repository = "https://github.com/TonPC64/vixel";
const markdown = new MarkdownIt();

function renderHeader({ base, current }) {
  const homeHref = `${base}/`;
  const links = navItems
    .map(({ id, label, href }) => {
      const url = href ? `${base}/${href}` : homeHref;
      const aria = id === current ? ' aria-current="page"' : "";
      return `          <a href="${url}"${aria}>${label}</a>`;
    })
    .join("\n");

  return `<header class="site-header">
      <div class="container header-content">
        <a class="brand" href="${homeHref}" aria-label="Vixel">vixel</a>
        <nav class="guide-nav" aria-label="Documentation">
${links}
          <a class="github-nav-link" href="${repository}" target="_blank" rel="noopener" aria-label="Star TonPC64/vixel on GitHub">
            <svg viewBox="0 0 16 16" width="15" height="15" fill="currentColor" aria-hidden="true"><path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27s1.36.09 2 .27c1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.01 8.01 0 0 0 16 8c0-4.42-3.58-8-8-8Z"/></svg>
            <span>GitHub</span>
            <span class="star-tag">★ Star</span>
          </a>
        </nav>
      </div>
    </header>`;
}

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
const publicDir = new URL("./public/", import.meta.url);
await mkdir(publicDir, { recursive: true });
await copyFile(new URL("../../docs/openapi.json", import.meta.url), new URL("openapi.json", publicDir));

const indexPath = new URL("./index.html", import.meta.url);
const indexHtml = await readFile(indexPath, "utf8");
const headerPattern = /<header class="site-header">[\s\S]*?<\/header>/;
assert(headerPattern.test(indexHtml), "Missing <header class=\"site-header\"> in index.html");
await writeFile(
  indexPath,
  indexHtml.replace(headerPattern, renderHeader({ base: ".", current: "playground" })),
);

for (const [mode, label] of Object.entries(guides)) {
  const header = renderHeader({ base: "..", current: mode });

  if (mode === "api") {
    await writeFile(new URL("api.html", output), `<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <title>Vixel HTTP API Reference</title>
    <link rel="stylesheet" href="../style.css">
    <style>
      body.api-page { overflow-x: clip; }
      .api-shell {
        min-width: 0;
        margin: 18px auto 40px;
        border: 1px solid var(--glass-edge);
        border-radius: var(--radius-lg);
        background: rgba(255, 255, 255, 0.88);
        box-shadow: var(--specular), var(--shadow);
        overflow: clip;
      }
      .api-toolbar {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        justify-content: space-between;
        gap: 0.75rem;
        padding: 0.85rem 1.35rem;
        border-bottom: 1px solid var(--rule);
        background: rgba(255, 255, 255, 0.72);
      }
      .api-toolbar h1 {
        font-size: 1.05rem;
        font-weight: 700;
        letter-spacing: -0.02em;
      }
      .api-toolbar-links {
        display: flex;
        flex-wrap: wrap;
        gap: 0.5rem;
      }
      .api-chip {
        display: inline-flex;
        align-items: center;
        gap: 0.35rem;
        padding: 0.32rem 0.75rem;
        border: 1px solid rgba(47, 75, 255, 0.2);
        border-radius: 999px;
        background: rgba(255, 255, 255, 0.9);
        font-size: 0.8rem;
        font-weight: 600;
        text-decoration: none;
      }
      .api-chip:hover {
        background: #fff;
        border-color: var(--blue);
      }
      #scalar-root {
        width: 100%;
        max-width: 100%;
        min-width: 0;
        overflow-x: clip;
        min-height: 75vh;
        --scalar-header-height: 88px;
        --scalar-color-accent: #2f4bff;
        --scalar-background-1: transparent;
        --scalar-background-2: rgba(247, 249, 255, 0.75);
        --scalar-border-color: rgba(47, 75, 255, 0.14);
        --scalar-font: "Instrument Sans", system-ui, -apple-system, "Segoe UI", sans-serif;
      }
      #scalar-root .sidebar {
        background: rgba(247, 249, 255, 0.65);
      }
      @media (max-width: 860px) {
        .api-shell {
          width: calc(100% - 24px);
          border-radius: var(--radius-md);
          margin-top: 14px;
        }
      }
      @media (max-width: 540px) {
        .api-shell {
          width: calc(100% - 16px);
          margin: 10px auto 24px;
        }
        .api-toolbar {
          padding: 0.75rem 1rem;
        }
        #scalar-root {
          --scalar-header-height: 0px;
        }
      }
    </style>
  </head>
  <body class="api-page">
    ${header}
    <main class="container api-shell">
      <div class="api-toolbar">
        <h1>Vixel HTTP API Reference</h1>
        <div class="api-toolbar-links">
          <a class="api-chip" href="server.html">Server Guide</a>
          <a class="api-chip" href="../openapi.json" target="_blank" rel="noopener">OpenAPI 3.1 JSON ↗</a>
        </div>
      </div>
      <div id="scalar-root"></div>
    </main>
    <script src="https://cdn.jsdelivr.net/npm/@scalar/api-reference"></script>
    <script>
      Scalar.createApiReference("#scalar-root", {
        url: "../openapi.json",
        layout: "modern",
        theme: "default",
        darkMode: false,
        forceDarkModeState: "light",
        defaultOpenAllTags: false,
        showSidebar: true,
        withDefaultFonts: false
      });
    </script>
  </body>
</html>
`);
    continue;
  }

  const source = await readFile(new URL(`../../docs/${mode}.md`, import.meta.url), "utf8");

  await writeFile(new URL(`${mode}.html`, output), `<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <title>Vixel ${label} guide</title>
    <link rel="stylesheet" href="../style.css">
  </head>
  <body>
    ${header}
    <main class="container guide">
${markdown.render(source, { anchors: new Set() })}
    </main>
  </body>
</html>
`);
}
