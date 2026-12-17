# GitHunk Web (`apps/web`)

WebAssembly frontend shell powered by `gpui-kit` and `githunk-workbench`, communicating with `githunk-server web` over binary `postcard` WebSocket frames (`/ws`).

## Quick Start (via Cargo aliases)

`cargo web`, `cargo web-build`, and `scripts/bundle-web.sh` automatically read the locked `wasm-bindgen` version from `Cargo.lock` and install/update `wasm-bindgen-cli` if missing or mismatched.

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
Sign in with the connection token printed by `githunk-server web` (stored as an `HttpOnly; SameSite=Strict` session cookie), or click **Create Demo Repository** to explore the full `AppShell` in memory without a server-side repository.
