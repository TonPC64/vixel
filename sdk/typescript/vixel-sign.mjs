import { createHmac } from "node:crypto";

/**
 * Compute the unpadded URL-safe Base64 HMAC-SHA256 signature for `<options>/<source>`.
 */
export function signPayload(secret, payload) {
  const trimmed = payload.replace(/^\/+/, "");
  return createHmac("sha256", secret).update(trimmed, "utf8").digest("base64url");
}

/**
 * Build a signed Vixel proxy path `/px/<sig>/<options>/<source>`.
 */
export function signProxyPath(secret, options, source) {
  const cleanOptions = options.replace(/^\/+/, "").replace(/\/+$/, "");
  const cleanSource = source.replace(/^\/+/, "");
  const payload = `${cleanOptions}/${cleanSource}`;
  const sig = signPayload(secret, payload);
  return `/px/${sig}/${payload}`;
}

/**
 * Build a full signed Vixel proxy URL from a base origin (e.g. `https://img.example.com`).
 */
export function signProxyUrl(baseUrl, secret, options, source) {
  const base = baseUrl.replace(/\/+$/, "");
  return `${base}${signProxyPath(secret, options, source)}`;
}
