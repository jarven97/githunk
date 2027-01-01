#!/usr/bin/env bash
# Build GitHunk Playground (WebAssembly demo) with content hashing and 8 MiB
# Wasm chunking for Cloudflare Workers Static Assets (`playground/dist`).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

export PATH="$HOME/.cargo/bin:$PATH"

RUST_CHANNEL="$(python3 -c 'import tomllib; print(tomllib.load(open("rust-toolchain.toml", "rb"))["toolchain"]["channel"])')"

if ! command -v rustup >/dev/null 2>&1; then
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
    | sh -s -- -y --default-toolchain "$RUST_CHANNEL" --profile minimal
fi

rustup toolchain install "$RUST_CHANNEL" --profile minimal --target wasm32-unknown-unknown
rustup default "$RUST_CHANNEL"

read_wasm_bindgen_version() {
  python3 - "$ROOT/Cargo.lock" <<'PY'
import sys
in_pkg = False
with open(sys.argv[1], "r", encoding="utf-8") as stream:
    for raw in stream:
        line = raw.strip()
        if line == "[[package]]":
            in_pkg = False
        elif line == 'name = "wasm-bindgen"':
            in_pkg = True
        elif in_pkg and line.startswith("version = "):
            ver = line.split("=", 1)[1].strip().strip('"')
            if ver:
                print(ver)
                raise SystemExit(0)
raise SystemExit("error: wasm-bindgen not found in Cargo.lock")
PY
}

WASM_BINDGEN_VERSION="$(read_wasm_bindgen_version)"
INSTALLED_VERSION=""
if command -v wasm-bindgen >/dev/null 2>&1; then
  INSTALLED_VERSION="$(wasm-bindgen --version | awk '{print $2}' || true)"
fi

if [[ "$INSTALLED_VERSION" != "$WASM_BINDGEN_VERSION" ]]; then
  if [[ "$(uname -s)" == "Linux" && "$(uname -m)" == "x86_64" ]]; then
    TMP_DIR="$(mktemp -d)"
    URL="https://github.com/wasm-bindgen/wasm-bindgen/releases/download/${WASM_BINDGEN_VERSION}/wasm-bindgen-${WASM_BINDGEN_VERSION}-x86_64-unknown-linux-musl.tar.gz"
    if curl -fsSL "$URL" | tar -xz -C "$TMP_DIR"; then
      mkdir -p "$HOME/.cargo/bin"
      install -m 755 \
        "$TMP_DIR/wasm-bindgen-${WASM_BINDGEN_VERSION}-x86_64-unknown-linux-musl/wasm-bindgen" \
        "$HOME/.cargo/bin/wasm-bindgen"
    else
      cargo install --locked wasm-bindgen-cli --version "$WASM_BINDGEN_VERSION"
    fi
    rm -rf "$TMP_DIR"
  else
    cargo install --locked wasm-bindgen-cli --version "$WASM_BINDGEN_VERSION"
  fi
fi

echo "== Building githunk-web (release, wasm32-unknown-unknown) =="
cargo build --locked --target wasm32-unknown-unknown -p githunk-web --release

STAGE="$(mktemp -d "${TMPDIR:-/tmp}/githunk-playground-stage.XXXXXX")"
trap 'rm -rf "$STAGE"' EXIT

echo "== Running wasm-bindgen =="
wasm-bindgen --target web --out-dir "$STAGE/pkg" "$ROOT/target/wasm32-unknown-unknown/release/githunk_web.wasm"

echo "== Hashing assets and splitting Wasm into 8 MiB chunks =="
python3 "$ROOT/scripts/bundle-playground.py" \
  --source-dir "$ROOT/apps/web/playground" \
  --wasm-out-dir "$STAGE/pkg" \
  --dist-dir "$ROOT/playground/dist"
