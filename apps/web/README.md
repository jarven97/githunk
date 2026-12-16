# GitHunk Web (`apps/web`)

WebAssembly frontend shell powered by `gpui-kit` and `githunk-workbench`, communicating with `githunk-server web` over binary `postcard` WebSocket frames (`/ws`).

## Prerequisites

Install `wasm-bindgen-cli` matching the workspace `wasm-bindgen` version in `Cargo.lock`:

```bash
cargo install wasm-bindgen-cli --version 0.2.130
```

## Quick Start (via Cargo aliases)

```bash
# Build wasm and start githunk-server web
cargo web -- --root /path/to/your/repos

# With read-only mode, auth token, or release build
cargo web -- --root /path/to/your/repos --listen 127.0.0.1:4173 --read-only --auth-token <tok> --release

# Build wasm bundle only (outputs to apps/web/pkg)
cargo web-build
cargo web-build -- --release

# Package GitHunk-<version>-web.tar.gz into dist/ for GitHub Releases
cargo web-bundle
```

Open the configured `--listen` address in a browser supporting WebAssembly.
Pass `?repo=/absolute/path/to/repo` (and `&token=<tok>` when `--auth-token` is enabled) to load a repository immediately.
