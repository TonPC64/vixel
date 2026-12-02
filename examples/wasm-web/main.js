const form = document.querySelector("#settings");
const fields = form.querySelector("fieldset");
const picker = form.querySelector("#file");
const resizeButton = form.querySelector("#resize");
const { width, height, format, quality } = form.elements;
const qualityControl = document.querySelector("#quality-control");
const status = document.querySelector("#status");
const original = document.querySelector("#original");
const originalDetails = document.querySelector("#original-details");
const result = document.querySelector("#result");
const resultDetails = document.querySelector("#result-details");
const outputInfo = document.querySelector("#output-info");
const outputFormat = document.querySelector("#output-format");
const sizeChange = document.querySelector("#size-change");
const elapsed = document.querySelector("#elapsed");
const download = document.querySelector("#download");
const worker = new Worker(new URL("./resize-worker.js", import.meta.url), { type: "module" });
let source;
let sourceRevision = 0;

function preview(image, details, blob, { sourceLabel, onError } = {}) {
  if (image.hasAttribute("src")) URL.revokeObjectURL(image.src);
  image.onload = null;
  image.onerror = null;
  image.removeAttribute("src");
  image.hidden = !blob;
  details.textContent = "";
  if (!blob) return;

  image.onerror = () => {
    image.hidden = true;
    details.textContent = onError ? "Preparing preview…" : "Preview unavailable";
    onError?.();
  };
  image.onload = () => {
    const size = (blob.size / 1024).toFixed(1);
    details.textContent = sourceLabel ?? `${image.naturalWidth} × ${image.naturalHeight} · ${size} KiB`;
  };
  image.src = URL.createObjectURL(blob);
}

function clearOutput() {
  preview(result, resultDetails);
  outputInfo.hidden = true;
  download.removeAttribute("href");
  download.hidden = true;
}

function selectImage(file) {
  const tooLarge = file.size > 32 * 1024 * 1024;
  source = file;
  const previewId = ++sourceRevision;
  preview(original, originalDetails, tooLarge ? undefined : file, {
    onError: () => worker.postMessage({ source: file, width: 1024, height: 1024, format: "jpeg", previewId }),
  });
  clearOutput();
  resizeButton.disabled = tooLarge;
  status.textContent = tooLarge ? "Choose an image no larger than 32 MiB." : "Set the bounds, then resize the image.";
}

picker.addEventListener("change", () => {
  if (picker.files[0]) selectImage(picker.files[0]);
});

format.addEventListener("change", () => {
  qualityControl.hidden = format.value !== "webp-lossy";
  quality.disabled = qualityControl.hidden;
});

form.addEventListener("submit", (event) => {
  event.preventDefault();
  fields.disabled = true;
  clearOutput();
  status.textContent = "Resizing…";
  worker.postMessage({
    source,
    width: width.valueAsNumber,
    height: height.valueAsNumber,
    format: format.value,
    quality: quality.valueAsNumber,
  });
});

worker.addEventListener("message", ({ data }) => {
  if (data.previewId !== undefined) {
    if (data.previewId !== sourceRevision) return;
    const size = (source.size / 1024).toFixed(1);
    const sourceLabel = data.dimensions ? `${data.dimensions.join(" × ")} · ${size} KiB` : `${size} KiB original`;
    if (data.error) {
      originalDetails.textContent = data.dimensions ? `${sourceLabel} · Preview unavailable` : "Preview unavailable";
    } else {
      preview(original, originalDetails, data.blob, { sourceLabel });
    }
    return;
  }

  fields.disabled = false;
  if (data.error) {
    status.textContent = data.error;
    return;
  }

  preview(result, resultDetails, data.blob);
  const qualityLabel = format.value === "webp-lossy" ? ` · Quality ${quality.valueAsNumber}` : "";
  outputFormat.textContent = `${format.selectedOptions[0].textContent}${qualityLabel}`;
  const change = (data.blob.size - source.size) / source.size * 100;
  sizeChange.textContent = Math.abs(change) < 0.05 ? "Same size" : `${Math.abs(change).toFixed(1)}% ${change < 0 ? "smaller" : "larger"}`;
  elapsed.textContent = `${data.elapsed.toFixed(1)} ms`;
  outputInfo.hidden = false;
  download.href = result.src;
  download.download = `vixel.${data.codec === "jpeg" ? "jpg" : data.codec}`;
  download.hidden = false;
  status.textContent = "Image ready to download.";
});

worker.addEventListener("error", () => {
  fields.disabled = false;
  status.textContent = "The resize worker stopped. Reload the page to try again.";
});

try {
  const sample = await fetch(`${import.meta.env.BASE_URL}sample.jpg`);
  if (!sample.ok) throw new Error("Sample unavailable");
  selectImage(await sample.blob());
  fields.disabled = false;
  form.requestSubmit();
} catch {
  fields.disabled = false;
  status.textContent = "The sample photo is unavailable. Choose an image to get started.";
}
