import init, { image_dimensions, resize } from "@tonpc64/vixel-wasm";

const inputEl = document.querySelector<HTMLInputElement>("#file")!;
const statusEl = document.querySelector<HTMLParagraphElement>("#status")!;
const previewEl = document.querySelector<HTMLImageElement>("#preview")!;

await init();

inputEl.addEventListener("change", async () => {
  const file = inputEl.files?.[0];
  if (!file) return;

  const bytes = new Uint8Array(await file.arrayBuffer());
  const [srcW, srcH] = image_dimensions(bytes);
  const webp = resize(bytes, 600, 400, "webp", 82);

  const blob = new Blob([webp], { type: "image/webp" });
  previewEl.src = URL.createObjectURL(blob);
  statusEl.textContent = `Resized ${srcW}×${srcH} (${bytes.length} B) → WebP (${webp.length} B)`;
});
