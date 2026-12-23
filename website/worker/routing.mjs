const PLAYGROUND_PREFIXES = ["/zh/playground", "/playground"];

/**
 * Strips a locale-aware playground prefix (`/playground` or `/zh/playground`)
 * and returns either a trailing-slash redirect or the upstream path + locale
 * for the independently deployed Playground Worker.
 */
export function rewritePlaygroundPath(pathname) {
  for (const prefix of PLAYGROUND_PREFIXES) {
    if (pathname === prefix) {
      return { redirect: `${prefix}/` };
    }
    if (pathname.startsWith(`${prefix}/`)) {
      const rest = pathname.slice(prefix.length);
      return {
        upstreamPath: rest || "/",
        locale: prefix.startsWith("/zh/") ? "zh" : "en",
      };
    }
  }
  return null;
}

export const VALID_ASSET_KEY = /^[a-z0-9_-]+$/;

/**
 * Safely decodes a `/download/<key>` path segment, returning null on malformed
 * percent-encoding instead of throwing URIError.
 */
export function decodeDownloadKey(pathname) {
  if (!pathname.startsWith("/download/")) {
    return null;
  }
  try {
    return decodeURIComponent(pathname.slice("/download/".length)).replace(/\/+$/, "");
  } catch {
    return null;
  }
}

/**
 * Validates and extracts an R2 object key from an `r2://` asset URL.
 * Only objects under `releases/` without traversal segments or backslashes
 * are permitted.
 */
export function resolveR2ReleaseKey(assetUrl) {
  if (typeof assetUrl !== "string" || !assetUrl.startsWith("r2://")) {
    return null;
  }
  const key = assetUrl.slice("r2://".length);
  if (!key.startsWith("releases/") || key.includes("\\") || key.includes("\0")) {
    return null;
  }
  const segments = key.split("/");
  if (segments.some((seg) => !seg || seg === "." || seg === "..")) {
    return null;
  }
  return key;
}

/**
 * Sanitizes a filename before placing it inside a `Content-Disposition` header.
 */
export function sanitizeDownloadFilename(filename, fallback) {
  const cleaned = String(filename || "")
    .replace(/[\r\n"\\\/]/g, "")
    .trim();
  return cleaned || fallback;
}

/**
 * Validates that an external release redirect uses an explicit `https:` URL
 * without whitespace or control characters.
 */
export function isSafeRedirectUrl(rawUrl) {
  if (typeof rawUrl !== "string") {
    return false;
  }
  const trimmed = rawUrl.trim();
  if (!trimmed || /[\s\u0000-\u001f\u007f]/.test(trimmed)) {
    return false;
  }
  try {
    const parsed = new URL(trimmed);
    return parsed.protocol === "https:" && Boolean(parsed.hostname);
  } catch {
    return false;
  }
}
