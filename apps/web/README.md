# GitHunk Web (`apps/web`)

WebAssembly frontend shell powered by `gpui-kit` and `githunk-workbench`, communicating with `githunk-server web` over binary `postcard` WebSocket frames (`/ws`).

## Check compilation

```bash
cargo check --target wasm32-unknown-unknown -p githunk-web
```

## Build & serve locally

```bash
# 1. Build the wasm package into apps/web/pkg
cargo build --release --target wasm32-unknown-unknown -p githunk-web
wasm-bindgen --target web --out-dir apps/web/pkg \
  target/wasm32-unknown-unknown/release/githunk_web.wasm

# 2. Serve static files (with COOP/COEP headers) + /ws RPC endpoint
cargo run -p githunk-server -- web \
  --listen 127.0.0.1:4173 \
  --root /path/to/your/repos \
  --static-dir apps/web
```

Then open the configured `--listen` address in a browser supporting WebAssembly.
