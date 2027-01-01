const PLAYGROUND_PREFIXES = ["/zh/playground", "/playground"] as const;

export type PlaygroundRoute =
  | { redirect: string }
  | { upstreamPath: string; locale: "en" | "zh" };

export interface ParsedSemver {
  major: number;
  minor: number;
  patch: number;
  prerelease: string[] | null;
}

interface GithubReleaseAssetLike {
  name?: unknown;
  browser_download_url?: unknown;
}

interface GithubReleaseEntryLike {
  tag_name?: unknown;
  draft?: unknown;
  assets?: unknown;
}

/**
 * Strips a locale-aware playground prefix (`/playground` or `/zh/playground`)
 * and returns either a trailing-slash redirect or the upstream path + locale
 * for the independently deployed Playground Worker.
 */
export function rewritePlaygroundPath(pathname: string): PlaygroundRoute | null {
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
export function decodeDownloadKey(pathname: string): string | null {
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
export function resolveR2ReleaseKey(assetUrl: unknown): string | null {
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
export function sanitizeDownloadFilename(filename: string, fallback: string): string {
  const cleaned = String(filename || "")
    .replace(/[\r\n"\\\/]/g, "")
    .trim();
  return cleaned || fallback;
}

/**
 * Validates that an external release redirect uses an explicit `https:` URL
 * without whitespace or control characters.
 */
export function isSafeRedirectUrl(rawUrl: unknown): rawUrl is string {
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

const VALID_REPO_SEGMENT = /^[A-Za-z0-9_.-]+$/;

/**
 * Validates and normalizes a GitHub `owner/repo` slug.
 */
export function parseGithubRepo(raw: string | undefined): string | null {
  if (typeof raw !== "string") return null;
  const cleaned = raw.trim().replace(/\/+$/, "").replace(/\.git$/, "");
  const parts = cleaned.split("/");
  if (parts.length !== 2) return null;
  const [owner, repo] = parts;
  if (
    !owner ||
    !repo ||
    owner === "." ||
    owner === ".." ||
    repo === "." ||
    repo === ".." ||
    !VALID_REPO_SEGMENT.test(owner) ||
    !VALID_REPO_SEGMENT.test(repo)
  ) {
    return null;
  }
  return `${owner}/${repo}`;
}

/**
 * Builds the GitHub Releases page URL used as a fallback redirect when
 * `latest.json` or a requested platform asset cannot be resolved.
 */
export function resolveReleasesPageUrl(rawRepo: string | undefined): string | null {
  const repo = parseGithubRepo(rawRepo);
  return repo ? `https://github.com/${repo}/releases` : null;
}

/**
 * Parses a SemVer tag (with optional leading `v` and prerelease suffix).
 */
export function parseSemver(raw: unknown): ParsedSemver | null {
  if (typeof raw !== "string") return null;
  const trimmed = raw.trim().replace(/^v/, "").split("+", 1)[0];
  if (!trimmed) return null;
  const dashIdx = trimmed.indexOf("-");
  const core = dashIdx === -1 ? trimmed : trimmed.slice(0, dashIdx);
  const preRaw = dashIdx === -1 ? null : trimmed.slice(dashIdx + 1);
  const coreParts = core.split(".");
  if (coreParts.length !== 3) return null;
  const nums = coreParts.map((part) => (/^\d+$/.test(part) ? Number(part) : NaN));
  if (nums.some((n) => !Number.isSafeInteger(n))) return null;
  let prerelease: string[] | null = null;
  if (preRaw !== null) {
    if (!preRaw) return null;
    const idents = preRaw.split(".");
    if (idents.some((id) => !id || !/^[0-9A-Za-z-]+$/.test(id))) return null;
    prerelease = idents;
  }
  return { major: nums[0], minor: nums[1], patch: nums[2], prerelease };
}

/**
 * Compares two parsed SemVer objects (`< 0`, `0`, `> 0`), supporting prereleases.
 */
export function compareSemver(a: ParsedSemver, b: ParsedSemver): number {
  if (a.major !== b.major) return a.major - b.major;
  if (a.minor !== b.minor) return a.minor - b.minor;
  if (a.patch !== b.patch) return a.patch - b.patch;
  if (a.prerelease === null && b.prerelease === null) return 0;
  if (a.prerelease === null) return 1;
  if (b.prerelease === null) return -1;
  const len = Math.max(a.prerelease.length, b.prerelease.length);
  for (let i = 0; i < len; i++) {
    const la = a.prerelease[i];
    const lb = b.prerelease[i];
    if (la === undefined) return -1;
    if (lb === undefined) return 1;
    const aNum = /^\d+$/.test(la);
    const bNum = /^\d+$/.test(lb);
    if (aNum && bNum) {
      const diff = Number(la) - Number(lb);
      if (diff !== 0) return diff;
    } else if (aNum !== bNum) {
      return aNum ? -1 : 1;
    } else if (la !== lb) {
      return la < lb ? -1 : 1;
    }
  }
  return 0;
}

/**
 * Selects the newest non-draft GitHub release (including beta/prereleases)
 * that attaches a `latest.json` asset, returning its download URL.
 */
export function selectNewestReleaseManifestUrl(entries: unknown): string | null {
  if (!Array.isArray(entries)) return null;
  let best: { version: ParsedSemver; url: string } | null = null;
  for (const rawEntry of entries) {
    if (!rawEntry || typeof rawEntry !== "object") continue;
    const entry = rawEntry as GithubReleaseEntryLike;
    if (entry.draft) continue;
    const version = parseSemver(entry.tag_name);
    if (!version) continue;
    const asset = Array.isArray(entry.assets)
      ? (entry.assets.find(
          (item): item is GithubReleaseAssetLike =>
            Boolean(item) && typeof item === "object" && (item as GithubReleaseAssetLike).name === "latest.json",
        ) ?? null)
      : null;
    if (!asset || !isSafeRedirectUrl(asset.browser_download_url)) continue;
    if (!best || compareSemver(version, best.version) > 0) {
      best = { version, url: asset.browser_download_url.trim() };
    }
  }
  return best ? best.url : null;
}

/**
 * Extracts unique SemVer release tags from a GitHub `releases.atom` feed,
 * sorted from newest to oldest (including prereleases).
 */
export function extractAtomReleaseTags(feed: string, repo: string): string[] {
  if (typeof feed !== "string" || !repo) return [];
  const needle = `/${repo}/releases/tag/`;
  const tags: string[] = [];
  const seen = new Set<string>();
  let offset = 0;
  while (true) {
    const idx = feed.indexOf(needle, offset);
    if (idx === -1) break;
    const start = idx + needle.length;
    const endQuote = feed.indexOf('"', start);
    const endApos = feed.indexOf("'", start);
    const end =
      endQuote === -1
        ? endApos
        : endApos === -1
          ? endQuote
          : Math.min(endQuote, endApos);
    if (end === -1) break;
    const tag = feed.slice(start, end);
    offset = end;
    if (!seen.has(tag) && parseSemver(tag)) {
      seen.add(tag);
      tags.push(tag);
    }
  }
  tags.sort((left, right) => {
    const lv = parseSemver(left);
    const rv = parseSemver(right);
    return lv && rv ? compareSemver(rv, lv) : 0;
  });
  return tags;
}

/**
 * Extracts the `latest.json` download URL for `tag` from GitHub's
 * `releases/expanded_assets/<tag>` HTML fragment.
 */
export function extractExpandedManifestUrl(html: string, tag: string): string | null {
  if (typeof html !== "string" || !tag) return null;
  const needle = `/releases/download/${tag}/latest.json`;
  const idx = html.indexOf(needle);
  if (idx === -1) return null;
  const before = html.slice(0, idx);
  const start = Math.max(before.lastIndexOf('"'), before.lastIndexOf("'")) + 1;
  const raw = html.slice(start, idx + needle.length);
  if (raw.startsWith("/")) {
    return `https://github.com${raw}`;
  }
  if (raw.startsWith("https://github.com/")) {
    return raw;
  }
  return null;
}
