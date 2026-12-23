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
}

import {
  VALID_ASSET_KEY,
  decodeDownloadKey,
  isSafeRedirectUrl,
  resolveR2ReleaseKey,
  rewritePlaygroundPath,
  sanitizeDownloadFilename,
} from "./routing.mjs";

export { rewritePlaygroundPath };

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
  if (manifestUrl && isSafeRedirectUrl(manifestUrl)) {
    try {
      const resp = await fetch(manifestUrl, {
        cf: { cacheTtl: 300, cacheEverything: true },
        headers: { Accept: "application/json" },
      });
      if (resp.ok) {
        return (await resp.json()) as ReleaseManifest;
      }
    } catch {
      return null;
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

async function handleDownload(
  key: string,
  env: Env,
): Promise<Response> {
  if (!VALID_ASSET_KEY.test(key)) {
    return jsonResponse({ error: "Invalid platform key" }, 400, 0);
  }

  const manifest = await readManifest(env);
  if (!manifest) {
    return jsonResponse({ error: "Release manifest not configured yet" }, 404, 30);
  }

  const asset = manifest.assets?.[key];
  if (!asset?.url) {
    return jsonResponse({ error: `Asset '${key}' is not available in ${manifest.version}` }, 404, 30);
  }

  // If the manifest points to an R2 object path (`r2://releases/...`), stream directly from R2.
  if (asset.url.startsWith("r2://")) {
    if (!env.RELEASES) {
      return jsonResponse({ error: "R2 release bucket is not configured" }, 404, 30);
    }
    const r2Key = resolveR2ReleaseKey(asset.url);
    if (!r2Key) {
      return jsonResponse({ error: "Invalid R2 release asset path" }, 400, 0);
    }
    const obj = await env.RELEASES.get(r2Key);
    if (!obj) {
      return jsonResponse({ error: "Installer artifact missing from R2" }, 404, 30);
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
    return jsonResponse({ error: "Invalid release download URL" }, 502, 0);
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
