const form = document.querySelector("#settings");
const fields = form.querySelector("fieldset");
const picker = form.querySelector("#file");
const dropzone = document.querySelector("#dropzone");
const resizeButton = form.querySelector("#resize");
const {
  resizeMode,
  width,
  height,
  scale,
  gravity,
  focalX,
  focalY,
  enlarge,
  extractEnabled,
  extractLeft,
  extractTop,
  extractWidth,
  extractHeight,
  autoOrient,
  rotate,
  flipH,
  flipV,
  grayscale,
  blur,
  sharpen,
  watermarkText,
  watermarkGravity,
  watermarkColor,
  watermarkOpacity,
  watermarkScale,
  format,
  quality,
} = form.elements;

const boxDimensions = document.querySelector("#box-dimensions");
const scaleControl = document.querySelector("#scale-control");
const gravityControl = document.querySelector("#gravity-control");
const focalControl = document.querySelector("#focal-control");
const enlargeControl = document.querySelector("#enlarge-control");
const qualityControl = document.querySelector("#quality-control");
const formatNote = document.querySelector("#format-note");
const qualityVal = document.querySelector("#quality-val");
const blurVal = document.querySelector("#blur-val");
const sharpenVal = document.querySelector("#sharpen-val");

const extractBadge = document.querySelector("#extract-badge");
const geometryBadge = document.querySelector("#geometry-badge");
const filtersBadge = document.querySelector("#filters-badge");
const watermarkBadge = document.querySelector("#watermark-badge");
const extractCenterBtn = document.querySelector("#extract-center-btn");

const status = document.querySelector("#status");
const original = document.querySelector("#original");
const originalDetails = document.querySelector("#original-details");
const result = document.querySelector("#result");
const resultDetails = document.querySelector("#result-details");
const inspectorCard = document.querySelector("#inspector-card");
const inspectorPills = document.querySelector("#inspector-pills");
const outputInfo = document.querySelector("#output-info");
const outputFormat = document.querySelector("#output-format");
const outputDims = document.querySelector("#output-dims");
const sizeChange = document.querySelector("#size-change");
const outputBlurhash = document.querySelector("#output-blurhash");
const outputThumbhash = document.querySelector("#output-thumbhash");
const opsSummary = document.querySelector("#ops-summary");
const elapsed = document.querySelector("#elapsed");
const download = document.querySelector("#download");

const presetButtons = [...document.querySelectorAll("[data-preset]")];
const tabButtons = [...document.querySelectorAll("[data-tab]")];
const recipeCode = document.querySelector("#recipe-code");
const copyRecipeBtn = document.querySelector("#copy-recipe");

const worker = new Worker(new URL("./resize-worker.js", import.meta.url), { type: "module" });

let source;
let sourceName = "sample.jpg";
let sourceInfo;
let sourceRevision = 0;
let activeJobId = 0;
let activeTab = "cli";
let downloadObjectUrl;

const ORIENTATION_LABELS = {
  1: "1 (Normal)",
  2: "2 (Mirror H)",
  3: "3 (180°)",
  4: "4 (Mirror V)",
  5: "5 (Mirror H + 270° CW)",
  6: "6 (90° CW)",
  7: "7 (Mirror H + 90° CW)",
  8: "8 (270° CW)",
};

const ROTATION_ENUM = {
  0: null,
  90: "Deg90",
  180: "Deg180",
  270: "Deg270",
};

function formatBytes(bytes) {
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(2)} MiB`;
  return `${(bytes / 1024).toFixed(1)} KiB`;
}

function hexToRgb(hex) {
  const clean = (hex || "#ffffff").replace("#", "");
  if (clean.length !== 6) return [255, 255, 255];
  return [
    Number.parseInt(clean.slice(0, 2), 16) || 0,
    Number.parseInt(clean.slice(2, 4), 16) || 0,
    Number.parseInt(clean.slice(4, 6), 16) || 0,
  ];
}

function setPreviewImage(image, details, blob, { label, onError } = {}) {
  if (image.hasAttribute("src")) URL.revokeObjectURL(image.src);
  image.onload = null;
  image.onerror = null;
  image.removeAttribute("src");
  image.hidden = !blob;
  details.textContent = label ?? "";
  if (!blob) return;

  image.onerror = () => {
    image.hidden = true;
    details.textContent = onError ? "Preparing preview…" : "Preview unavailable";
    onError?.();
  };
  image.onload = () => {
    details.textContent = label ?? `${image.naturalWidth} × ${image.naturalHeight} · ${formatBytes(blob.size)}`;
  };
  image.src = URL.createObjectURL(blob);
}

function renderInspector(info) {
  sourceInfo = info;
  inspectorPills.replaceChildren();
  if (!info || !source) {
    inspectorCard.hidden = true;
    return;
  }

  const pills = [];
  if (info.type) pills.push(`Format: ${info.type.toUpperCase()}`);
  if (info.width && info.height) {
    const raw = `${info.width} × ${info.height}`;
    const oriented = info.orientedWidth && info.orientedHeight &&
      (info.orientedWidth !== info.width || info.orientedHeight !== info.height)
      ? ` → ${info.orientedWidth} × ${info.orientedHeight} oriented`
      : "";
    pills.push(`Dimensions: ${raw}${oriented}`);
  }
  if (info.space) pills.push(`Color: ${info.space.toUpperCase()}`);
  if (info.channels) {
    pills.push(`Channels: ${info.channels} (${info.hasAlpha ? "Alpha" : "Opaque"})`);
  }
  if (info.orientation) {
    pills.push(`EXIF: ${ORIENTATION_LABELS[info.orientation] ?? info.orientation}`);
  }
  pills.push(`File: ${formatBytes(source.size)}`);

  for (const text of pills) {
    const span = document.createElement("span");
    span.className = "pill";
    span.textContent = text;
    inspectorPills.append(span);
  }
  inspectorCard.hidden = false;

  if (info.orientedWidth && info.orientedHeight && !original.hidden) {
    originalDetails.textContent = `${info.orientedWidth} × ${info.orientedHeight} · ${formatBytes(source.size)}`;
  }
}

function clearOutput() {
  setPreviewImage(result, resultDetails);
  outputInfo.hidden = true;
  if (downloadObjectUrl) {
    URL.revokeObjectURL(downloadObjectUrl);
    downloadObjectUrl = undefined;
  }
  download.removeAttribute("href");
  download.hidden = true;
}

function syncControlsUI() {
  const mode = resizeMode.value;
  boxDimensions.hidden = !["contain", "pad", "smart", "cover", "exact"].includes(mode);
  scaleControl.hidden = mode !== "scale";
  gravityControl.hidden = mode !== "cover" && mode !== "pad";
  focalControl.hidden = (mode !== "cover" && mode !== "pad") || gravity.value !== "focal";
  enlargeControl.hidden = mode === "none";

  const hasLossyQuality = format.value === "webp-lossy" || format.value === "jpeg";
  qualityControl.hidden = !hasLossyQuality;
  quality.disabled = !hasLossyQuality;
  formatNote.hidden = format.value !== "webp" && format.value !== "png";
  qualityVal.textContent = String(quality.valueAsNumber || 80);

  const blurSigma = Number.parseFloat(blur.value) || 0;
  const sharpenSigma = Number.parseFloat(sharpen.value) || 0;
  blurVal.textContent = blurSigma > 0 ? blurSigma.toFixed(1) : "off";
  sharpenVal.textContent = sharpenSigma > 0 ? sharpenSigma.toFixed(1) : "off";

  extractBadge.hidden = !extractEnabled.checked;
  geometryBadge.hidden = autoOrient.checked && rotate.value === "0" && !flipH.checked && !flipV.checked;
  filtersBadge.hidden = !grayscale.checked && blurSigma <= 0 && sharpenSigma <= 0;
  watermarkBadge.hidden = watermarkText.value.trim().length === 0;

  updateRecipeDisplay();
}

function buildPipelineModel() {
  const ops = [];
  const labels = [];

  if (extractEnabled.checked) {
    const left = Math.max(0, Math.trunc(extractLeft.valueAsNumber || 0));
    const top = Math.max(0, Math.trunc(extractTop.valueAsNumber || 0));
    const w = Math.max(1, Math.trunc(extractWidth.valueAsNumber || 1));
    const h = Math.max(1, Math.trunc(extractHeight.valueAsNumber || 1));
    ops.push({ op: "extract", left, top, width: w, height: h });
    labels.push(`extract ${w}×${h}+${left}+${top}`);
  }

  const mode = resizeMode.value;
  if (mode === "scale") {
    const s = Math.min(8, Math.max(0.05, Number.parseFloat(scale.value) || 0.5));
    ops.push({
      op: "resize",
      width: null,
      height: null,
      scale: s,
      fit: "contain",
      gravity: "center",
      enlarge: enlarge.checked,
    });
    labels.push(`scale ${s}×`);
  } else if (mode !== "none") {
    const w = Math.max(1, Math.min(8192, Math.trunc(width.valueAsNumber || 600)));
    const h = Math.max(1, Math.min(8192, Math.trunc(height.valueAsNumber || 400)));
    const fx = Math.min(1, Math.max(0, Number.parseFloat(focalX.value) || 0.5));
    const fy = Math.min(1, Math.max(0, Number.parseFloat(focalY.value) || 0.35));
    const grav = mode === "cover"
      ? (gravity.value === "focal" ? `fp:${fx}:${fy}` : gravity.value)
      : "center";
    ops.push({
      op: "resize",
      width: w,
      height: h,
      scale: null,
      fit: mode,
      gravity: grav,
      enlarge: enlarge.checked,
    });
    labels.push(`${mode} ${w}×${h}${mode === "cover" && grav !== "center" ? ` (${grav})` : ""}`);
  }

  const deg = Number.parseInt(rotate.value, 10) || 0;
  if (ROTATION_ENUM[deg]) {
    ops.push({ op: "rotate", angle: ROTATION_ENUM[deg] });
    labels.push(`rotate ${deg}°`);
  }
  if (flipH.checked) {
    ops.push({ op: "fliphorizontal" });
    labels.push("flop");
  }
  if (flipV.checked) {
    ops.push({ op: "flipvertical" });
    labels.push("flip");
  }
  if (grayscale.checked) {
    ops.push({ op: "grayscale" });
    labels.push("grayscale");
  }

  const blurSigma = Number.parseFloat(blur.value) || 0;
  if (blurSigma > 0) {
    ops.push({ op: "blur", sigma: blurSigma });
    labels.push(`blur σ=${blurSigma}`);
  }

  const sharpenSigma = Number.parseFloat(sharpen.value) || 0;
  if (sharpenSigma > 0) {
    ops.push({ op: "sharpen", sigma: sharpenSigma });
    labels.push(`sharpen σ=${sharpenSigma}`);
  }

  const wmText = watermarkText.value.trim();
  if (wmText) {
    const opacity = Math.min(1, Math.max(0.05, Number.parseFloat(watermarkOpacity.value) || 0.7));
    const wmScale = Math.min(0.25, Math.max(0.02, Number.parseFloat(watermarkScale.value) || 0.06));
    const color = hexToRgb(watermarkColor.value);
    ops.push({
      op: "watermarktext",
      text: wmText,
      opacity,
      gravity: watermarkGravity.value,
      scale: wmScale,
      color,
    });
    labels.push(`watermark "${wmText}"`);
  }

  const outFmt = format.value;
  const codec = outFmt === "webp-lossy" ? "webp" : outFmt;
  const q = Math.min(100, Math.max(1, Math.trunc(quality.valueAsNumber || 80)));
  const hasQuality = outFmt === "webp-lossy" || outFmt === "jpeg";

  const request = {
    ops,
    output_format: codec,
    quality: hasQuality ? q : null,
    lossless: outFmt === "webp",
    strip_metadata: true,
    auto_orient: autoOrient.checked,
  };

  return { request, ops, labels, outFmt, codec, quality: q, hasQuality };
}

function generateRecipe(tab) {
  const { request, ops, outFmt, codec, quality: q, hasQuality } = buildPipelineModel();
  const ext = codec === "jpeg" ? "jpg" : codec;
  const inFile = sourceName.replace(/[^a-zA-Z0-9._-]/g, "_") || "photo.jpg";
  const outFile = `output.${ext}`;

  if (tab === "cli") {
    const args = [`vixel img process ${inFile} -o ${outFile}`];
    const notes = [];
    if (resizeMode.value !== "none" && resizeMode.value !== "scale") {
      const resizeOp = ops.find((o) => o.op === "resize");
      const gravFlag = resizeOp && resizeOp.gravity !== "center" ? ` --gravity ${resizeOp.gravity}` : "";
      const enlargeFlag = enlarge.checked ? " --enlarge" : "";
      args.push(`--width ${Math.trunc(width.valueAsNumber || 600)} --height ${Math.trunc(height.valueAsNumber || 400)} --fit ${resizeMode.value}${gravFlag}${enlargeFlag}`);
    } else if (resizeMode.value === "scale") {
      notes.push("# Scale-factor resize runs via HTTP server or WASM transform()");
    }
    const deg = Number.parseInt(rotate.value, 10) || 0;
    if (deg > 0) args.push(`--rotate ${deg}`);
    const blurSigma = Number.parseFloat(blur.value) || 0;
    if (blurSigma > 0) args.push(`--blur ${blurSigma}`);
    const sharpenSigma = Number.parseFloat(sharpen.value) || 0;
    if (sharpenSigma > 0) args.push(`--sharpen ${sharpenSigma}`);
    if (grayscale.checked) args.push("--grayscale");
    const wm = watermarkText.value.trim();
    if (wm) args.push(`--watermark ${JSON.stringify(wm)}`);
    if (hasQuality) args.push(`-q ${q}`);
    if (extractEnabled.checked || flipH.checked || flipV.checked) {
      notes.push("# Note: extract & flip/flop steps are available via Server /pipeline and WASM transform()");
    }
    return [
      `# Inspect header metadata (zero pixel decode)`,
      `vixel img info ${inFile}`,
      ``,
      `# Run transform pipeline`,
      args.join(" \\\n  "),
      ...notes,
    ].join("\n");
  }

  if (tab === "proxy") {
    const tokens = [];
    if (resizeMode.value === "scale") {
      const s = Number.parseFloat(scale.value) || 0.5;
      tokens.push(`${s.toFixed(2).replace(/0$/, "")}x`);
    } else if (resizeMode.value !== "none") {
      tokens.push(`${Math.trunc(width.valueAsNumber || 600)}x${Math.trunc(height.valueAsNumber || 400)}`);
      tokens.push(resizeMode.value);
      const resizeOp = ops.find((o) => o.op === "resize");
      if (resizeMode.value === "cover" && resizeOp && resizeOp.gravity !== "center") {
        tokens.push(resizeOp.gravity);
      }
    }
    if (enlarge.checked && resizeMode.value !== "none") tokens.push("enlarge");
    if (hasQuality) tokens.push(`q${q}`);
    const deg = Number.parseInt(rotate.value, 10) || 0;
    if (deg > 0) tokens.push(`r${deg}`);
    if (flipH.checked) tokens.push("fh");
    if (flipV.checked) tokens.push("fv");
    const blurSigma = Number.parseFloat(blur.value) || 0;
    if (blurSigma > 0) tokens.push(`blur:${blurSigma}`);
    const sharpenSigma = Number.parseFloat(sharpen.value) || 0;
    if (sharpenSigma > 0) tokens.push(`sharpen:${sharpenSigma}`);
    if (grayscale.checked) tokens.push("grayscale");
    if (watermarkText.value.trim()) tokens.push("wm:brand");
    tokens.push(codec);

    const optPath = tokens.length ? tokens.join(",") : "-";
    const lines = [
      `# Unsigned dev mode (VIXEL_ALLOW_UNSIGNED=true); replace 'unsafe' with HMAC-SHA256 signature in production`,
      `curl -fsSL "http://localhost:8080/px/unsafe/${optPath}/https://example.com/${inFile}" -o ${outFile}`,
    ];
    if (extractEnabled.checked) {
      lines.push(`# For pre-crop region extract or custom inline watermark text, use the Server REST /pipeline tab.`);
    }
    return lines.join("\n");
  }

  if (tab === "rest") {
    const steps = [];
    for (const op of ops) {
      if (op.op === "extract") {
        steps.push({ operation: "extract", params: { left: op.left, top: op.top, areawidth: op.width, areaheight: op.height } });
      } else if (op.op === "resize") {
        const action = op.fit === "smart" ? "smartcrop" : op.fit === "contain" ? "fit" : "resize";
        const params = {};
        if (op.width) params.width = op.width;
        if (op.height) params.height = op.height;
        if (op.scale) params.scale = op.scale;
        if (op.fit === "exact") params.force = true;
        if (op.gravity && op.gravity !== "center") params.gravity = op.gravity;
        if (op.enlarge) params.enlarge = true;
        steps.push({ operation: action, params });
      } else if (op.op === "rotate") {
        steps.push({ operation: "rotate", params: { rotate: Number.parseInt(rotate.value, 10) } });
      } else if (op.op === "fliphorizontal") {
        steps.push({ operation: "flop", params: {} });
      } else if (op.op === "flipvertical") {
        steps.push({ operation: "flip", params: {} });
      } else if (op.op === "grayscale") {
        steps.push({ operation: "grayscale", params: {} });
      } else if (op.op === "blur") {
        steps.push({ operation: "blur", params: { sigma: op.sigma } });
      } else if (op.op === "sharpen") {
        steps.push({ operation: "sharpen", params: { sigma: op.sigma } });
      } else if (op.op === "watermarktext") {
        steps.push({
          operation: "watermark",
          params: {
            text: op.text,
            opacity: op.opacity,
            gravity: op.gravity,
            rgb: op.color.join(","),
          },
        });
      }
    }
    if (steps.length === 0) {
      steps.push({ operation: "convert", params: { type: codec } });
    }
    const query = new URLSearchParams({
      type: codec,
      ...(hasQuality ? { quality: String(q) } : {}),
      operations: JSON.stringify(steps),
    });
    return [
      `# POST local file to /pipeline (or pass ?url=https://... on GET)`,
      `curl -fsSL --data-binary @${inFile} \\`,
      `  "http://localhost:8080/pipeline?${query.toString()}" \\`,
      `  -o ${outFile}`,
    ].join("\n");
  }

  // WASM JS tab
  const prettyReq = JSON.stringify(request, null, 2);
  return [
    `import init, { blurhash, image_info, transform } from "@tonpc64/vixel-wasm";`,
    ``,
    `await init();`,
    `const info = JSON.parse(image_info(inputBytes));`,
    `const placeholder = blurhash(inputBytes);`,
    `const outputBytes = transform(inputBytes, JSON.stringify(${prettyReq}));`,
  ].join("\n");
}

function updateRecipeDisplay() {
  recipeCode.textContent = generateRecipe(activeTab);
}

const PRESETS = {
  thumbnail: () => {
    resetControls();
  },
  "smart-square": () => {
    resetControls();
    resizeMode.value = "smart";
    width.value = "400";
    height.value = "400";
    format.value = "webp-lossy";
    quality.value = "82";
  },
  "banner-cover": () => {
    resetControls();
    resizeMode.value = "cover";
    width.value = "900";
    height.value = "320";
    gravity.value = "focal";
    focalX.value = "0.5";
    focalY.value = "0.35";
    format.value = "jpeg";
    quality.value = "85";
  },
  lqip: () => {
    resetControls();
    resizeMode.value = "contain";
    width.value = "32";
    height.value = "32";
    format.value = "webp-lossy";
    quality.value = "40";
  },
  "crisp-sharpen": () => {
    resetControls();
    resizeMode.value = "contain";
    width.value = "800";
    height.value = "600";
    sharpen.value = "1.2";
    document.querySelector("#filters-panel").open = true;
    format.value = "webp-lossy";
    quality.value = "85";
  },
  "bw-watermark": () => {
    resetControls();
    resizeMode.value = "contain";
    width.value = "800";
    height.value = "600";
    grayscale.checked = true;
    watermarkText.value = "© VIXEL 2026";
    watermarkGravity.value = "southeast";
    watermarkOpacity.value = "0.8";
    watermarkScale.value = "0.06";
    document.querySelector("#filters-panel").open = true;
    document.querySelector("#watermark-panel").open = true;
    format.value = "jpeg";
    quality.value = "85";
  },
  "privacy-blur": () => {
    resetControls();
    resizeMode.value = "contain";
    width.value = "600";
    height.value = "400";
    blur.value = "6";
    document.querySelector("#filters-panel").open = true;
    format.value = "webp-lossy";
    quality.value = "80";
  },
  reset: () => {
    resetControls();
  },
};

function resetControls() {
  resizeMode.value = "contain";
  width.value = "600";
  height.value = "400";
  scale.value = "0.5";
  gravity.value = "center";
  focalX.value = "0.5";
  focalY.value = "0.35";
  enlarge.checked = false;
  extractEnabled.checked = false;
  extractLeft.value = "0";
  extractTop.value = "0";
  extractWidth.value = "800";
  extractHeight.value = "600";
  autoOrient.checked = true;
  rotate.value = "0";
  flipH.checked = false;
  flipV.checked = false;
  grayscale.checked = false;
  blur.value = "0";
  sharpen.value = "0";
  watermarkText.value = "";
  watermarkGravity.value = "southeast";
  watermarkColor.value = "#ffffff";
  watermarkOpacity.value = "0.7";
  watermarkScale.value = "0.06";
  format.value = "webp-lossy";
  quality.value = "80";
}

function setActivePresetChip(name) {
  for (const btn of presetButtons) {
    btn.classList.toggle("active", btn.dataset.preset === name && name !== "reset");
  }
}

function selectImage(file, nameOverride) {
  const tooLarge = file.size > 32 * 1024 * 1024;
  source = file;
  sourceName = nameOverride || file.name || "sample.jpg";
  sourceInfo = undefined;
  const rev = ++sourceRevision;

  clearOutput();
  inspectorCard.hidden = true;
  resizeButton.disabled = tooLarge;

  if (tooLarge) {
    setPreviewImage(original, originalDetails);
    status.textContent = "Choose an image no larger than 32 MiB.";
    updateRecipeDisplay();
    return;
  }

  // Ask worker for zero-decode header metadata immediately.
  worker.postMessage({ source: file, inspectId: rev });

  // Render native browser preview if supported, else fall back to Vixel worker decode (e.g. HEIC/TIFF).
  setPreviewImage(original, originalDetails, file, {
    onError: () => worker.postMessage({ source: file, previewId: rev }),
  });

  status.textContent = "Configure your pipeline and click Run pipeline.";
  updateRecipeDisplay();
}

picker.addEventListener("change", () => {
  if (picker.files[0]) {
    selectImage(picker.files[0]);
    form.requestSubmit();
  }
});

for (const evt of ["dragenter", "dragover"]) {
  dropzone.addEventListener(evt, (event) => {
    event.preventDefault();
    dropzone.classList.add("drag-over");
  });
}
for (const evt of ["dragleave", "drop"]) {
  dropzone.addEventListener(evt, (event) => {
    event.preventDefault();
    dropzone.classList.remove("drag-over");
  });
}
dropzone.addEventListener("drop", (event) => {
  const file = event.dataTransfer?.files?.[0];
  if (file) {
    selectImage(file);
    if (!resizeButton.disabled) form.requestSubmit();
  }
});

form.addEventListener("input", () => {
  setActivePresetChip(null);
  syncControlsUI();
});
form.addEventListener("change", () => {
  syncControlsUI();
});

format.addEventListener("change", () => {
  if (format.value === "jpeg" && quality.value === "80") quality.value = "82";
  if (format.value === "webp-lossy" && quality.value === "82") quality.value = "80";
  syncControlsUI();
});

extractCenterBtn.addEventListener("click", () => {
  const w = sourceInfo?.orientedWidth || original.naturalWidth || 1200;
  const h = sourceInfo?.orientedHeight || original.naturalHeight || 800;
  extractLeft.value = String(Math.round(w * 0.25));
  extractTop.value = String(Math.round(h * 0.25));
  extractWidth.value = String(Math.max(1, Math.round(w * 0.5)));
  extractHeight.value = String(Math.max(1, Math.round(h * 0.5)));
  extractEnabled.checked = true;
  setActivePresetChip(null);
  syncControlsUI();
  if (source && !resizeButton.disabled) form.requestSubmit();
});

for (const btn of presetButtons) {
  btn.addEventListener("click", () => {
    const key = btn.dataset.preset;
    PRESETS[key]?.();
    setActivePresetChip(key === "reset" ? "thumbnail" : key);
    syncControlsUI();
    if (source && !resizeButton.disabled) form.requestSubmit();
  });
}

for (const tabBtn of tabButtons) {
  tabBtn.addEventListener("click", () => {
    activeTab = tabBtn.dataset.tab;
    for (const b of tabButtons) {
      const selected = b === tabBtn;
      b.classList.toggle("active", selected);
      b.setAttribute("aria-selected", String(selected));
    }
    updateRecipeDisplay();
  });
}

copyRecipeBtn.addEventListener("click", async () => {
  try {
    await navigator.clipboard.writeText(recipeCode.textContent);
    copyRecipeBtn.textContent = "Copied!";
    setTimeout(() => {
      copyRecipeBtn.textContent = "Copy";
    }, 1400);
  } catch {
    copyRecipeBtn.textContent = "Failed";
  }
});

form.addEventListener("submit", (event) => {
  event.preventDefault();
  if (!source) return;
  const { request, outFmt, quality: q } = buildPipelineModel();
  const jobId = ++activeJobId;
  fields.disabled = true;
  clearOutput();
  status.textContent = "Running Vixel WASM pipeline…";
  worker.postMessage({
    jobId,
    source,
    request,
    format: outFmt,
    quality: q,
  });
});

worker.addEventListener("message", ({ data }) => {
  if (data.inspectId !== undefined) {
    if (data.inspectId !== sourceRevision) return;
    if (data.info) renderInspector(data.info);
    updateRecipeDisplay();
    return;
  }

  if (data.previewId !== undefined) {
    if (data.previewId !== sourceRevision) return;
    if (data.info) renderInspector(data.info);
    const size = formatBytes(source.size);
    const dims = data.dimensions ? `${data.dimensions.join(" × ")} · ${size}` : `${size} original`;
    if (data.error) {
      originalDetails.textContent = `${dims} · Preview unavailable`;
    } else {
      setPreviewImage(original, originalDetails, data.blob, { label: dims });
    }
    return;
  }

  if (data.jobId !== undefined && data.jobId !== activeJobId) return;

  fields.disabled = false;
  syncControlsUI();

  if (data.info && !sourceInfo) renderInspector(data.info);

  if (data.error) {
    status.textContent = data.error;
    return;
  }

  const [outW, outH] = data.outputDimensions ?? [];
  const outSizeLabel = outW && outH
    ? `${outW} × ${outH} · ${formatBytes(data.blob.size)}`
    : formatBytes(data.blob.size);

  // Use lossless PNG previewBlob when output is TIFF so Chrome/Firefox display the output image faithfully.
  const displayBlob = data.previewBlob ?? data.blob;
  setPreviewImage(result, resultDetails, displayBlob, { label: outSizeLabel });

  const { labels, hasQuality, quality: q } = buildPipelineModel();
  const qualitySuffix = hasQuality ? ` · q=${q}` : "";
  outputFormat.textContent = `${format.selectedOptions[0].textContent}${qualitySuffix}`;
  outputDims.textContent = outW && outH ? `${outW} × ${outH} px` : "—";

  const change = ((data.blob.size - source.size) / source.size) * 100;
  sizeChange.textContent = Math.abs(change) < 0.05
    ? "Same size"
    : `${Math.abs(change).toFixed(1)}% ${change < 0 ? "smaller" : "larger"}`;
  outputBlurhash.textContent = data.blurhash ?? "—";
  outputThumbhash.textContent = data.thumbhash ?? "—";
  opsSummary.textContent = labels.length ? labels.join(" → ") : "Format encode only";
  elapsed.textContent = `${data.elapsed.toFixed(1)} ms`;
  outputInfo.hidden = false;

  downloadObjectUrl = URL.createObjectURL(data.blob);
  const ext = data.codec === "jpeg" ? "jpg" : data.codec;
  download.href = downloadObjectUrl;
  download.download = `vixel-output.${ext}`;
  download.hidden = false;
  status.textContent = "Pipeline complete — output ready to download.";
});

worker.addEventListener("error", () => {
  fields.disabled = false;
  status.textContent = "The image worker stopped unexpectedly. Reload the page to try again.";
});

syncControlsUI();

try {
  const sample = await fetch(`${import.meta.env.BASE_URL}sample.jpg`);
  if (!sample.ok) throw new Error("Sample unavailable");
  selectImage(await sample.blob(), "sample.jpg");
  fields.disabled = false;
  syncControlsUI();
  form.requestSubmit();
} catch {
  fields.disabled = false;
  syncControlsUI();
  status.textContent = "Choose or drop an image to get started.";
}
