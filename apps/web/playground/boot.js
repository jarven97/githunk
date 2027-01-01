const bootEl = document.getElementById("githunk-boot-screen");
const statusEl = document.getElementById("githunk-boot-status");

async function loadWasmChunks(chunks, totalBytes) {
  const knownTotal = typeof totalBytes === "number" && totalBytes > 0 ? totalBytes : 0;
  let loadedBytes = 0;

  const updateProgress = () => {
    if (!statusEl) return;
    if (knownTotal > 0) {
      const pct = Math.min(100, Math.round((loadedBytes / knownTotal) * 100));
      statusEl.textContent = `Loading WebAssembly… ${pct}%`;
    } else {
      const mb = (loadedBytes / (1024 * 1024)).toFixed(1);
      statusEl.textContent = `Loading WebAssembly… ${mb} MB`;
    }
  };

  updateProgress();

  const buffers = await Promise.all(
    chunks.map(async (url) => {
      const res = await fetch(url);
      if (!res.ok) {
        throw new Error(`Failed to fetch Wasm chunk ${url}: ${res.status} ${res.statusText}`);
      }
      if (res.body && typeof res.body.getReader === "function") {
        const reader = res.body.getReader();
        const parts = [];
        let partLen = 0;
        for (;;) {
          const { done, value } = await reader.read();
          if (done) break;
          if (value && value.byteLength > 0) {
            parts.push(value);
            partLen += value.byteLength;
            loadedBytes += value.byteLength;
            updateProgress();
          }
        }
        const merged = new Uint8Array(partLen);
        let offset = 0;
        for (const part of parts) {
          merged.set(part, offset);
          offset += part.byteLength;
        }
        return merged;
      }
      const buf = new Uint8Array(await res.arrayBuffer());
      loadedBytes += buf.byteLength;
      updateProgress();
      return buf;
    })
  );

  const finalLen = buffers.reduce((sum, buf) => sum + buf.byteLength, 0);
  const combined = new Uint8Array(finalLen);
  let offset = 0;
  for (const buf of buffers) {
    combined.set(buf, offset);
    offset += buf.byteLength;
  }
  return combined;
}

let wasmBooted = false;

async function boot() {
  try {
    const assets = window.__PLAYGROUND_ASSETS__;
    if (assets && Array.isArray(assets.wasmChunks) && assets.wasmChunks.length > 0) {
      const [mod, wasmBytes] = await Promise.all([
        import(assets.js),
        loadWasmChunks(assets.wasmChunks, assets.wasmTotalBytes),
      ]);
      if (statusEl) {
        statusEl.textContent = "Initializing GitHunk workbench…";
      }
      await mod.default({ module_or_path: wasmBytes });
      mod.start_demo();
    } else {
      const mod = await import("./pkg/githunk_web.js");
      await mod.default();
      mod.start_demo();
    }
    wasmBooted = true;
    if (bootEl) bootEl.remove();
  } catch (err) {
    console.error("Failed to boot GitHunk Playground:", err);
    if (statusEl) {
      statusEl.textContent = "Failed to load WebAssembly runtime. Check browser console.";
    }
  }
}

// Intercept common browser shortcuts so GPUI receives the keystroke and
// dispatches GitHunk actions identically to Desktop (leaving Cmd/Ctrl+R intact).
window.addEventListener(
  "keydown",
  (event) => {
    if (!wasmBooted || !(event.metaKey || event.ctrlKey)) return;
    const key = (event.key || "").toLowerCase();
    const intercepted =
      key === "s" ||
      key === "f" ||
      key === "k" ||
      key === "p" ||
      key === "o" ||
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

// Prevent browser native context menu on the GPUI canvas so right-clicks are
// handled directly inside GitHunk.
window.addEventListener(
  "contextmenu",
  (event) => {
    if (event.target && event.target.tagName === "CANVAS") {
      event.preventDefault();
    }
  },
  true
);

boot();
