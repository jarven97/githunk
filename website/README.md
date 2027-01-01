# GitHunk Official Website (`website/`)

Bilingual (English + Simplified Chinese) official website built with **VitePress** and deployed on **Cloudflare Workers Static Assets** (`githunk.jarven.workers.dev`).

## Architecture

- **Root directory**: `website/` (isolated from Cargo workspace `members = ["apps/*"]`)
- **Bilingual routes**:
  - English (default): `/`, `/guide/*`, `/download`, and `/playground/`
  - Simplified Chinese: `/zh/`, `/zh/guide/*`, `/zh/download`, and `/zh/playground/`
- **Independent Playground deployment**: `worker/index.ts` forwards both `/playground/*` and `/zh/playground/*` to the independently deployed `githunk-playground` Worker via Cloudflare **Service Binding** (`PLAYGROUND`). `apps/web` reads `window.location.pathname` so `/zh/playground/` boots in Simplified Chinese and `/playground/` boots in English — with only one Playground deployment needed.
- **Desktop downloads**: `worker/index.ts` exposes `/api/latest` and `/download/<platform-key>`, reading `releases/latest.json` from either a Cloudflare **R2 bucket** (`RELEASES`) or a public manifest URL (`RELEASES_MANIFEST_URL`).

## Local Development

```bash
cd website
npm install
npm run dev
```

## Deploying to Cloudflare Workers (Builds)

1. In Cloudflare Dashboard → **Workers & Pages** → Create Worker from Git (supports private and public GitHub repos).
2. Configure:
   - **Root directory**: `website`
   - **Build command**: `npm ci && npm run build`
   - **Deploy command**: `npx wrangler deploy`
   - **Watch paths**: `website/**` (so Rust commits do not trigger website rebuilds)
   - **Build environment variables**: `NODE_VERSION=24` (also pinned in `website/.node-version`)
3. Deploy the Playground separately as Worker `githunk-playground` (so the `PLAYGROUND` Service Binding resolves).
4. Desktop downloads resolve the latest GitHub Release (including beta prereleases) from `RELEASES_GITHUB_REPO` in `wrangler.jsonc`; optionally enable the `RELEASES` R2 bucket binding (or set `RELEASES_MANIFEST_URL`) to host installers directly on Cloudflare.
