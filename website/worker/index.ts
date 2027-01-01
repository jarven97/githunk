export interface ReleaseAsset {
  url: string;
  sha256: string;
  size: number;
}

export interface ReleaseManifest {
  version: string;
  notes: string;
  pub_date: string;
  assets: Record<string, ReleaseAsset>;
}

export interface Env {
  ASSETS: Fetcher;
  PLAYGROUND?: Fetcher;
  RELEASES?: R2Bucket;
  RELEASES_MANIFEST_URL?: string;
  RELEASES_GITHUB_REPO?: string;
}

import {
  VALID_ASSET_KEY,
  decodeDownloadKey,
  extractAtomReleaseTags,
  extractExpandedManifestUrl,
  isSafeRedirectUrl,
  parseGithubRepo,
  resolveR2ReleaseKey,
  resolveReleasesPageUrl,
  rewritePlaygroundPath,
  sanitizeDownloadFilename,
  selectNewestReleaseManifestUrl,
} from "./routing.ts";

export { rewritePlaygroundPath };

async function fetchJson<T>(url: string, headers: Record<string, string> = {}): Promise<T | null> {
  if (!isSafeRedirectUrl(url)) return null;
  try {
    const resp = await fetch(url, {
      cf: { cacheTtl: 300, cacheEverything: true },
      headers: {
        Accept: "application/json",
        "User-Agent": "githunk-website",
        ...headers,
      },
    });
    if (resp.ok) {
      return (await resp.json()) as T;
    }
  } catch {
    return null;
  }
  return null;
}

async function resolveGithubManifestUrl(repo: string): Promise<string | null> {
  const apiUrl = `https://api.github.com/repos/${repo}/releases?per_page=20`;
  const entries = await fetchJson<unknown[]>(apiUrl, {
    Accept: "application/vnd.github+json",
  });
  const fromApi = selectNewestReleaseManifestUrl(entries);
  if (fromApi) return fromApi;

  // Fallback to Atom feed + expanded_assets when GitHub API is rate-limited.
  try {
    const feedResp = await fetch(`https://github.com/${repo}/releases.atom`, {
      cf: { cacheTtl: 300, cacheEverything: true },
      headers: { "User-Agent": "githunk-website" },
    });
    if (!feedResp.ok) return null;
    const tags = extractAtomReleaseTags(await feedResp.text(), repo).slice(0, 6);
    for (const tag of tags) {
      const assetsResp = await fetch(
        `https://github.com/${repo}/releases/expanded_assets/${encodeURIComponent(tag)}`,
        {
          cf: { cacheTtl: 300, cacheEverything: true },
          headers: { "User-Agent": "githunk-website" },
        },
      );
      if (!assetsResp.ok) continue;
      const manifestUrl = extractExpandedManifestUrl(await assetsResp.text(), tag);
      if (manifestUrl) return manifestUrl;
    }
  } catch {
    return null;
  }
  return null;
}

async function readManifest(env: Env): Promise<ReleaseManifest | null> {
  if (env.RELEASES) {
    try {
      const obj = await env.RELEASES.get("releases/latest.json");
      if (obj) {
        return (await obj.json()) as ReleaseManifest;
      }
    } catch {
      return null;
    }
  }

  const manifestUrl = env.RELEASES_MANIFEST_URL?.trim();
  if (manifestUrl) {
    const manifest = await fetchJson<ReleaseManifest>(manifestUrl);
    if (manifest) return manifest;
  }

  const repo = parseGithubRepo(env.RELEASES_GITHUB_REPO);
  if (repo) {
    const resolvedUrl = await resolveGithubManifestUrl(repo);
    if (resolvedUrl) {
      return await fetchJson<ReleaseManifest>(resolvedUrl);
    }
  }

  return null;
}

function jsonResponse(body: unknown, status = 200, maxAge = 60): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: {
      "Content-Type": "application/json; charset=utf-8",
      "Cache-Control": `public, max-age=${maxAge}`,
      "X-Content-Type-Options": "nosniff",
    },
  });
}

function downloadFallback(env: Env, error: string, status = 404, maxAge = 30): Response {
  const releasesUrl = resolveReleasesPageUrl(env.RELEASES_GITHUB_REPO);
  if (releasesUrl) {
    return Response.redirect(releasesUrl, 302);
  }
  return jsonResponse({ error }, status, maxAge);
}

async function handleDownload(
  key: string,
  env: Env,
): Promise<Response> {
  if (!VALID_ASSET_KEY.test(key)) {
    return jsonResponse({ error: "Invalid platform key" }, 400, 0);
  }

  const manifest = await readManifest(env);
  if (!manifest) {
    return downloadFallback(env, "Release manifest not configured yet");
  }

  const asset = manifest.assets?.[key];
  if (!asset?.url) {
    return downloadFallback(env, `Asset '${key}' is not available in ${manifest.version}`);
  }

  // If the manifest points to an R2 object path (`r2://releases/...`), stream directly from R2.
  if (asset.url.startsWith("r2://")) {
    if (!env.RELEASES) {
      return downloadFallback(env, "R2 release bucket is not configured");
    }
    const r2Key = resolveR2ReleaseKey(asset.url);
    if (!r2Key) {
      return jsonResponse({ error: "Invalid R2 release asset path" }, 400, 0);
    }
    const obj = await env.RELEASES.get(r2Key);
    if (!obj) {
      return downloadFallback(env, "Installer artifact missing from R2");
    }
    const filename = sanitizeDownloadFilename(
      r2Key.split("/").pop() || "",
      `GitHunk-${key}`,
    );
    const headers = new Headers();
    obj.writeHttpMetadata(headers);
    headers.set("ETag", obj.httpEtag);
    headers.set("Content-Disposition", `attachment; filename="${filename}"`);
    headers.set("X-Content-Type-Options", "nosniff");
    headers.set("Cache-Control", "public, max-age=86400");
    return new Response(obj.body, { headers });
  }

  if (!isSafeRedirectUrl(asset.url)) {
    return downloadFallback(env, "Invalid release download URL", 502, 0);
  }
  return Response.redirect(asset.url.trim(), 302);
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);

    // 1. Locale-aware Playground routing (`/playground/` and `/zh/playground/`)
    const playgroundRoute = rewritePlaygroundPath(url.pathname);
    if (playgroundRoute) {
      if ("redirect" in playgroundRoute) {
        return Response.redirect(`${url.origin}${playgroundRoute.redirect}${url.search}`, 301);
      }
      if (!env.PLAYGROUND) {
        return new Response(
          "GitHunk Playground service binding (`PLAYGROUND`) is not configured yet.",
          {
            status: 503,
            headers: {
              "Content-Type": "text/plain; charset=utf-8",
              "X-Content-Type-Options": "nosniff",
            },
          },
        );
      }
      const upstreamUrl = new URL(request.url);
      upstreamUrl.pathname = playgroundRoute.upstreamPath;
      const upstreamHeaders = new Headers(request.headers);
      upstreamHeaders.set("X-GitHunk-Locale", playgroundRoute.locale);
      const upstreamReq = new Request(upstreamUrl.toString(), {
        method: request.method,
        headers: upstreamHeaders,
        body: request.method === "GET" || request.method === "HEAD" ? undefined : request.body,
        redirect: "manual",
      });
      return env.PLAYGROUND.fetch(upstreamReq);
    }

    // 2. Release manifest API (`/api/latest`)
    if (url.pathname === "/api/latest") {
      const manifest = await readManifest(env);
      if (!manifest) {
        return jsonResponse(
          {
            available: false,
            version: null,
            notes: "",
            pub_date: null,
            assets: {},
          },
          200,
          60,
        );
      }
      return jsonResponse({ available: true, ...manifest }, 200, 300);
    }

    // 3. Direct desktop installer download (`/download/<platform-key>`)
    if (url.pathname.startsWith("/download/")) {
      const key = decodeDownloadKey(url.pathname);
      if (key === null) {
        return jsonResponse({ error: "Malformed download path" }, 400, 0);
      }
      return handleDownload(key, env);
    }

    // 4. VitePress static site assets
    return env.ASSETS.fetch(request);
  },
};
