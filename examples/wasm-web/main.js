const form = document.querySelector("#settings");
const fields = form.querySelector("fieldset");
const picker = form.querySelector("#file");
const resizeButton = form.querySelector("#resize");
const status = document.querySelector("#status");
const original = document.querySelector("#original");
const originalDetails = document.querySelector("#original-details");
const result = document.querySelector("#result");
const resultDetails = document.querySelector("#result-details");
const download = document.querySelector("#download");
const worker = new Worker(new URL("./resize-worker.js", import.meta.url), { type: "module" });
let source;

function preview(image, details, blob) {
  if (image.hasAttribute("src")) URL.revokeObjectURL(image.src);
  image.onload = null;
  image.removeAttribute("src");
  image.hidden = !blob;
  details.textContent = "";
  if (!blob) return;

  image.onload = () => {
    const size = (blob.size / 1024).toFixed(1);
    details.textContent = `${image.naturalWidth} × ${image.naturalHeight} · ${size} KiB`;
  };
  image.src = URL.createObjectURL(blob);
}

function selectImage(file) {
  const tooLarge = file.size > 32 * 1024 * 1024;
  source = file;
  preview(original, originalDetails, tooLarge ? undefined : file);
  preview(result, resultDetails);
  download.removeAttribute("href");
  download.hidden = true;
  resizeButton.disabled = tooLarge;
  status.textContent = tooLarge ? "Choose an image no larger than 32 MiB." : "Set the bounds, then resize the image.";
}

picker.addEventListener("change", () => {
  if (picker.files[0]) selectImage(picker.files[0]);
});

form.addEventListener("submit", (event) => {
  event.preventDefault();
  const { width, height, format } = form.elements;
  fields.disabled = true;
  download.hidden = true;
  status.textContent = "Resizing…";
  worker.postMessage({ source, width: width.valueAsNumber, height: height.valueAsNumber, format: format.value });
});

worker.addEventListener("message", ({ data }) => {
  fields.disabled = false;
  if (data.error) {
    preview(result, resultDetails);
    download.removeAttribute("href");
    status.textContent = data.error;
    return;
  }

  preview(result, resultDetails, data.blob);
  download.href = result.src;
  download.download = `vixel.${data.format === "jpeg" ? "jpg" : data.format}`;
  download.hidden = false;
  status.textContent = `Resized in ${data.elapsed.toFixed(1)} ms.`;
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
