import test from "node:test";
import assert from "node:assert/strict";
import {
  VALID_ASSET_KEY,
  compareSemver,
  decodeDownloadKey,
  extractAtomReleaseTags,
  extractExpandedManifestUrl,
  isSafeRedirectUrl,
  parseGithubRepo,
  parseSemver,
  resolveR2ReleaseKey,
  resolveReleasesPageUrl,
  rewritePlaygroundPath,
  sanitizeDownloadFilename,
  selectNewestReleaseManifestUrl,
} from "./routing.ts";

test("redirects bare playground paths to trailing slash", () => {
  assert.deepEqual(rewritePlaygroundPath("/playground"), {
    redirect: "/playground/",
  });
  assert.deepEqual(rewritePlaygroundPath("/zh/playground"), {
    redirect: "/zh/playground/",
  });
});

test("rewrites locale-aware playground paths for upstream worker", () => {
  assert.deepEqual(rewritePlaygroundPath("/playground/"), {
    upstreamPath: "/",
    locale: "en",
  });
  assert.deepEqual(rewritePlaygroundPath("/playground/pkg/githunk_web.js"), {
    upstreamPath: "/pkg/githunk_web.js",
    locale: "en",
  });
  assert.deepEqual(rewritePlaygroundPath("/zh/playground/"), {
    upstreamPath: "/",
    locale: "zh",
  });
  assert.deepEqual(rewritePlaygroundPath("/zh/playground/pkg/githunk_web_bg.wasm"), {
    upstreamPath: "/pkg/githunk_web_bg.wasm",
    locale: "zh",
  });
});

test("ignores non-playground paths", () => {
  assert.equal(rewritePlaygroundPath("/"), null);
  assert.equal(rewritePlaygroundPath("/zh/"), null);
  assert.equal(rewritePlaygroundPath("/zh/download"), null);
  assert.equal(rewritePlaygroundPath("/playground-docs"), null);
});

test("validates download platform keys safely", () => {
  assert.equal(VALID_ASSET_KEY.test("macos-aarch64-dmg"), true);
  assert.equal(VALID_ASSET_KEY.test("macos-x86_64-dmg"), true);
  assert.equal(VALID_ASSET_KEY.test("windows-x86_64"), true);
  assert.equal(VALID_ASSET_KEY.test("windows-aarch64"), true);
  assert.equal(VALID_ASSET_KEY.test("linux-x86_64"), true);
  assert.equal(VALID_ASSET_KEY.test("linux-aarch64"), true);
  assert.equal(VALID_ASSET_KEY.test("../secret"), false);
  assert.equal(VALID_ASSET_KEY.test("MACOS"), false);
});

test("decodeDownloadKey handles valid and malformed encodings", () => {
  assert.equal(decodeDownloadKey("/download/macos-aarch64-dmg/"), "macos-aarch64-dmg");
  assert.equal(decodeDownloadKey("/download/%E0%A4%A"), null);
  assert.equal(decodeDownloadKey("/other/macos"), null);
});

test("resolveR2ReleaseKey blocks traversal and non-release prefixes", () => {
  assert.equal(
    resolveR2ReleaseKey("r2://releases/v0.1.0/GitHunk.dmg"),
    "releases/v0.1.0/GitHunk.dmg",
  );
  assert.equal(resolveR2ReleaseKey("r2://releases/../secrets/key.json"), null);
  assert.equal(resolveR2ReleaseKey("r2://private/foo.dmg"), null);
  assert.equal(resolveR2ReleaseKey("r2://releases\\foo.dmg"), null);
  assert.equal(resolveR2ReleaseKey("https://example.invalid/foo.dmg"), null);
});

test("sanitizeDownloadFilename strips header-injection characters", () => {
  assert.equal(
    sanitizeDownloadFilename('GitHunk"\r\nX-Evil: 1.dmg', "fallback.dmg"),
    "GitHunkX-Evil: 1.dmg",
  );
  assert.equal(sanitizeDownloadFilename('""\r\n', "fallback.dmg"), "fallback.dmg");
});

test("isSafeRedirectUrl accepts only https URLs without control chars", () => {
  const httpsUrl = ["https", "://example.invalid/releases/v1/app.dmg"].join("");
  const httpUrl = ["http", "://example.invalid/app.dmg"].join("");
  const injectedUrl = ["https", "://example.invalid/a\nb"].join("");
  assert.equal(isSafeRedirectUrl(httpsUrl), true);
  assert.equal(isSafeRedirectUrl(httpUrl), false);
  assert.equal(isSafeRedirectUrl("javascript:alert(1)"), false);
  assert.equal(isSafeRedirectUrl(injectedUrl), false);
  assert.equal(isSafeRedirectUrl(""), false);
});

test("parseGithubRepo validates owner/repo slugs", () => {
  assert.equal(parseGithubRepo("jarven97/githunk"), "jarven97/githunk");
  assert.equal(parseGithubRepo("jarven97/githunk.git/"), "jarven97/githunk");
  assert.equal(parseGithubRepo("../evil"), null);
  assert.equal(parseGithubRepo("only-owner"), null);
});

test("resolveReleasesPageUrl builds fallback releases URL", () => {
  assert.equal(
    resolveReleasesPageUrl("jarven97/githunk")?.endsWith("/jarven97/githunk/releases"),
    true,
  );
  assert.equal(resolveReleasesPageUrl("../evil"), null);
});

test("selectNewestReleaseManifestUrl picks newest beta or stable release", () => {
  const base = ["https", "://example.invalid/releases/download"].join("");
  const entries = [
    {
      tag_name: "v9.0.0",
      draft: true,
      assets: [{ name: "latest.json", browser_download_url: `${base}/v9.0.0/latest.json` }],
    },
    {
      tag_name: "v0.0.1-beta.2",
      prerelease: true,
      assets: [{ name: "latest.json", browser_download_url: `${base}/v0.0.1-beta.2/latest.json` }],
    },
    {
      tag_name: "v0.0.1-beta.11",
      prerelease: true,
      assets: [{ name: "latest.json", browser_download_url: `${base}/v0.0.1-beta.11/latest.json` }],
    },
  ];
  assert.equal(selectNewestReleaseManifestUrl(entries), `${base}/v0.0.1-beta.11/latest.json`);
  const stable = parseSemver("v0.0.1");
  const beta = parseSemver("v0.0.1-beta.11");
  assert.ok(stable && beta && compareSemver(stable, beta) > 0);
});

test("extractAtomReleaseTags and extractExpandedManifestUrl handle beta tags", () => {
  const feed = `
    <link href="/jarven97/githunk/releases/tag/v0.0.1-beta.1"/>
    <link href="/jarven97/githunk/releases/tag/v0.0.1-beta.10"/>
    <link href="/jarven97/githunk/releases/tag/v0.0.1-beta.2"/>
  `;
  assert.deepEqual(extractAtomReleaseTags(feed, "jarven97/githunk"), [
    "v0.0.1-beta.10",
    "v0.0.1-beta.2",
    "v0.0.1-beta.1",
  ]);
  const html = `<a href="/jarven97/githunk/releases/download/v0.0.1-beta.10/latest.json">latest.json</a>`;
  assert.equal(
    extractExpandedManifestUrl(html, "v0.0.1-beta.10")?.endsWith(
      "/jarven97/githunk/releases/download/v0.0.1-beta.10/latest.json",
    ),
    true,
  );
});
