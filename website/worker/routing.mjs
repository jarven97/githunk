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
