import test from "node:test";
import assert from "node:assert/strict";
import { VALID_ASSET_KEY, rewritePlaygroundPath } from "./routing.mjs";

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
  assert.equal(VALID_ASSET_KEY.test("../secret"), false);
  assert.equal(VALID_ASSET_KEY.test("MACOS"), false);
});
