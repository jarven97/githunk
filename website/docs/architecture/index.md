# Architecture Overview

GitHunk is a modular Rust workspace composed of **43 crates** across `apps/`, `crates/`, and `plugins/`, designed around strict layering, zero-port remote execution, and a shared cross-platform `AppShell` that compiles to both native desktop and `wasm32-unknown-unknown`.

## Layered Crate Topology

```text
Layer 0 (zero internal deps)
  githunk-util · githunk-logger · githunk-plugin-core · githunk-xtask

Layer 1 (domain models / async primitives / pure UI blocks)
  githunk-core · githunk-platform · githunk-executor
  githunk-diff · githunk-file-tree · githunk-command-palette
  githunk-comment-ui · githunk-plugin-forge-api

Layer 2 (pure contracts / native Git engine / standalone components)
  githunk-backend · githunk-git-core · githunk-commit-graph
  githunk-external-apps · githunk-updater
  githunk-remote-proto · githunk-plugin-forge-{github,gitlab}

Layer 3 (4 symmetric backends / unified plugin API / review ledger)
  githunk-local-backend · githunk-demo-backend
  githunk-remote-client · githunk-plugin-forge-vfs
  githunk-plugin-api · githunk-plugin-review-ledger · githunk-plugin-remote-api

Layer 4 (shared UI / built-in host contracts / plugin UIs / native PTY)
  githunk-shell-services · githunk-ui
  githunk-plugin-activity · githunk-plugin-terminal · githunk-plugin-terminal-pty
  githunk-plugin-pet · githunk-plugin-log-panel · githunk-plugin-remote-ui · githunk-plugin-forge-ui
  githunk-plugin-review-api · githunk-plugin-review-remote

Layer 5 (workbench / headless server / review UI)
  githunk-workbench · githunk-server · githunk-plugin-review-ui

Layer 6 (composition roots)
  githunk (apps/desktop) · githunk-web (apps/web)
```

## DeepWiki Documentation Map

- [Backend Contract & Git Engine](/architecture/backend-and-git) — How `githunk-backend`, `githunk-git-core`, and `githunk-executor` separate contracts, native Git, and concurrency.
- [Plugin System & Host Services](/architecture/plugins-and-shell) — How `githunk-plugin-api`, `githunk-shell-services`, and the 15 `dep-audit` rules enforce clean boundaries.
- [UI, Native Diff & Performance](/architecture/ui-and-diff) — How `githunk-diff`, `githunk-commit-graph`, visibility-gated observers, and bounded caches stay responsive.
- [Remote Protocol & Security](/architecture/remote-protocol-and-security) — Binary framing, SSH stdio-to-UDS tunneling, Web auth/CSWSH hardening, and path safety.

## Key Architectural Boundaries

| Boundary | Rule |
| --- | --- |
| GPUI-free crates | `githunk-util`, `githunk-logger`, `githunk-executor`, `githunk-external-apps`, `githunk-updater`, `githunk-plugin-terminal-pty`, `githunk-core`, `githunk-backend`, `githunk-local-backend`, `githunk-demo-backend`, `githunk-platform`, `githunk-plugin-core`, `githunk-plugin-forge-{api,github,gitlab,vfs}`, `githunk-plugin-remote-{api,proto,client}`, `githunk-plugin-review-{api,ledger,remote}`, `githunk-git-core`, `githunk-xtask`, and `githunk-server` never depend on `gpui-kit`. |
| GPUI encapsulation | UI crates only consume GPUI through `gpui-kit` (no direct `gpui` crate dependency). |
| Unsafe policy | Workspace lint enforces `unsafe_code = "forbid"`; only `apps/desktop` relaxes to `"deny"` for localized macOS/Windows platform FFI. |
| File modularity | Source files are kept under `1,000` lines using semantic submodule names. |
| Automated enforcement | `cargo run --locked -p githunk-xtask -- dep-audit` verifies 15 boundary rules across all 43 crates. |

## Composition Roots (`apps/`)

| Path | Crate | Target | Responsibilities |
| --- | --- | --- | --- |
| `apps/desktop` | `githunk` | macOS / Windows | Window lifecycle, tray/Dock, autostart, global hotkeys, CLI/IPC, pet floating window, `DesktopAppHost`, local/SSH routing |
| `apps/web` | `githunk-web` | `wasm32-unknown-unknown` | `start_web` / `start_demo`, URL locale detection (`?lang=`, `/zh/`, `/en/`, `/playground`), token auth dialog, in-memory demo repo |
| `apps/server` | `githunk-server` | Linux / macOS / Windows | `daemon` (UDS server), `proxy` (SSH stdio-to-UDS bridge), and `web` (`axum` HTTP/WebSocket server) |
