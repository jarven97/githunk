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

import { VALID_ASSET_KEY, rewritePlaygroundPath } from "./routing.mjs";

export { rewritePlaygroundPath };

async function readManifest(env: Env): Promise<ReleaseManifest | null> {
  if (env.RELEASES) {
    const obj = await env.RELEASES.get("releases/latest.json");
    if (obj) {
      return (await obj.json()) as ReleaseManifest;
    }
  }

  const manifestUrl = env.RELEASES_MANIFEST_URL?.trim();
  if (manifestUrl) {
    const resp = await fetch(manifestUrl, {
      cf: { cacheTtl: 300, cacheEverything: true },
      headers: { Accept: "application/json" },
    });
    if (resp.ok) {
      return (await resp.json()) as ReleaseManifest;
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
  if (asset.url.startsWith("r2://") && env.RELEASES) {
    const r2Key = asset.url.slice("r2://".length);
    const obj = await env.RELEASES.get(r2Key);
    if (!obj) {
      return jsonResponse({ error: "Installer artifact missing from R2" }, 404, 30);
    }
    const filename = r2Key.split("/").pop() || `GitHunk-${key}`;
    const headers = new Headers();
    obj.writeHttpMetadata(headers);
    headers.set("ETag", obj.httpEtag);
    headers.set("Content-Disposition", `attachment; filename="${filename}"`);
    headers.set("Cache-Control", "public, max-age=86400");
    return new Response(obj.body, { headers });
  }

  return Response.redirect(asset.url, 302);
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
          { status: 503, headers: { "Content-Type": "text/plain; charset=utf-8" } },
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
      const key = decodeURIComponent(url.pathname.slice("/download/".length)).replace(/\/+$/, "");
      return handleDownload(key, env);
    }

    // 4. VitePress static site assets
    return env.ASSETS.fetch(request);
  },
};
