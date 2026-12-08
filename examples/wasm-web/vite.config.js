export default {
  server: { fs: { allow: [".", "../../target/vixel-web"] } },
  build: {
    rolldownOptions: {
      input: ["index.html", "docs/cli.html", "docs/server.html", "docs/wasm.html", "docs/api.html", "docs/releases.html"],
    },
  },
  worker: { format: "es" },
};
