# Architecture Overview

GitHunk is a modular Rust workspace composed of **46 crates** across `apps/`, `crates/`, and `plugins/`, designed around strict layering, zero-port remote execution, and a shared cross-platform `AppShell` that compiles to both native desktop and `wasm32-unknown-unknown`.

## Layered Crate Topology

<CrateTopologyDiagram />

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
| Automated enforcement | `cargo run --locked -p githunk-xtask -- dep-audit` verifies 15 boundary rules across all 46 crates. |

## Composition Roots (`apps/`)

| Path | Crate | Target | Responsibilities |
| --- | --- | --- | --- |
| `apps/desktop` | `githunk` | macOS / Windows / Linux | Window lifecycle, tray/Dock (Linux `ksni`), autostart, global hotkeys, Secret Service, CLI/IPC, pet floating window, `DesktopAppHost`, local/SSH routing |
| `apps/web` | `githunk-web` | `wasm32-unknown-unknown` | `start_web` / `start_demo`, URL locale detection (`?lang=`, `/zh/`, `/en/`, `/playground`), token auth dialog, in-memory demo repo |
| `apps/server` | `githunk-server` | Linux / macOS / Windows | `daemon` (UDS server), `proxy` (SSH stdio-to-UDS bridge), and `web` (`axum` HTTP/WebSocket server) |
