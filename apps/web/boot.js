const loadingEl = document.getElementById("githunk-loading");
const overlayEl = document.getElementById("githunk-auth-overlay");
const formEl = document.getElementById("githunk-auth-form");
const inputEl = document.getElementById("githunk-token-input");
const submitEl = document.getElementById("githunk-auth-submit");
const demoBtnEl = document.getElementById("githunk-demo-btn");
const errorEl = document.getElementById("githunk-auth-error");

let serverVersion = null;
let wasmModulePromise = null;

function loadWasmModule() {
  if (!wasmModulePromise) {
    const suffix = serverVersion ? `?v=${encodeURIComponent(serverVersion)}` : "";
    wasmModulePromise = import(`./pkg/githunk_web.js${suffix}`);
  }
  return wasmModulePromise;
}

async function bootWasm(demoMode) {
  if (overlayEl) overlayEl.style.display = "none";
  if (loadingEl) {
    loadingEl.style.display = "flex";
    loadingEl.textContent = "Loading GitHunk WebAssembly workbench…";
  }
  try {
    const mod = await loadWasmModule();
    const wasmUrl = serverVersion
      ? new URL(
          `./pkg/githunk_web_bg.wasm?v=${encodeURIComponent(serverVersion)}`,
          window.location.href
        )
      : undefined;
    await (wasmUrl ? mod.default({ module_or_path: wasmUrl }) : mod.default());
    if (demoMode) {
      mod.start_demo();
    } else {
      mod.start_web();
    }
    if (loadingEl) loadingEl.remove();
  } catch (err) {
    console.error("Failed to initialize GitHunk Web:", err);
    if (loadingEl) {
      loadingEl.textContent = "Failed to load GitHunk WebAssembly module.";
    }
  }
}

async function checkAuthAndBoot() {
  try {
    const url = new URL(window.location.href);
    const queryToken = url.searchParams.get("token");
    if (queryToken) {
      url.searchParams.delete("token");
      window.history.replaceState(null, "", `${url.pathname}${url.search}${url.hash}`);
      await fetch("/api/auth", {
        method: "POST",
        credentials: "same-origin",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ token: queryToken.trim() }),
      });
    }
    const resp = await fetch("/api/health", { credentials: "same-origin" });
    if (resp.ok) {
      const health = await resp.json();
      if (typeof health.server_version === "string" && health.server_version.trim()) {
        serverVersion = health.server_version.trim();
      }
      if (health.auth_required && !health.authenticated) {
        if (loadingEl) loadingEl.style.display = "none";
        if (overlayEl) overlayEl.style.display = "flex";
        if (inputEl) inputEl.focus();
        return;
      }
    }
  } catch (err) {
    console.warn("Health pre-check failed; proceeding to boot:", err);
  }
  await bootWasm(false);
}

if (demoBtnEl) {
  demoBtnEl.addEventListener("click", () => {
    bootWasm(true);
  });
}

if (formEl) {
  formEl.addEventListener("submit", async (event) => {
    event.preventDefault();
    const token = (inputEl?.value || "").trim();
    if (!token) return;
    if (submitEl) submitEl.disabled = true;
    if (errorEl) errorEl.textContent = "";
    try {
      const resp = await fetch("/api/auth", {
        method: "POST",
        credentials: "same-origin",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ token }),
      });
      if (resp.ok) {
        if (inputEl) inputEl.value = "";
        await bootWasm(false);
        return;
      }
      const text = await resp.text();
      if (errorEl) {
        errorEl.textContent = text || `Authentication failed (${resp.status})`;
      }
    } catch (err) {
      if (errorEl) {
        errorEl.textContent = "Network error while authenticating.";
      }
    } finally {
      if (submitEl) submitEl.disabled = false;
    }
  });
}

// Prevent browser default shortcuts (reload, find, print, open, save,
// zoom, settings, DevTools toggle, etc.) so GPUI receives the keystroke
// and dispatches GitHunk actions identically to Desktop.
// Note: browser-locked keys like Cmd/Ctrl+W/T/N/Q cannot be intercepted
// in a standard tab.
window.addEventListener(
  "keydown",
  (event) => {
    const authOverlay = document.getElementById("githunk-auth-overlay");
    if (authOverlay && window.getComputedStyle(authOverlay).display !== "none") {
      return;
    }
    if (!(event.metaKey || event.ctrlKey)) return;
    const key = (event.key || "").toLowerCase();
    const intercepted =
      key === "r" ||
      key === "f" ||
      key === "k" ||
      key === "p" ||
      key === "o" ||
      key === "s" ||
      key === "g" ||
      key === "d" ||
      key === "=" ||
      key === "+" ||
      key === "-" ||
      key === "0" ||
      key === "," ||
      key === "[" ||
      key === "]" ||
      key === "enter" ||
      (event.shiftKey && key === "a") ||
      (event.altKey && key === "i");
    if (intercepted) {
      event.preventDefault();
    }
  },
  true
);

checkAuthAndBoot();
