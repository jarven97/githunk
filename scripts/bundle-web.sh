#!/usr/bin/env bash
# Build and package GitHunk Web (WebAssembly static bundle) for GitHub Releases.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/dist"
PROFILE="release"
PRINT_VERSION=0

usage() {
  cat <<'EOF'
Usage: scripts/bundle-web.sh [options]

Options:
  --out <dir>       Output directory for GitHunk-<version>-web.tar.gz (default: dist)
  --profile <p>     Cargo build profile: release or dev (default: release)
  --version         Print workspace package version from Cargo.toml and exit
  -h, --help        Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --out)
      OUT="${2:?missing value for $1}"
      shift 2
      ;;
    --profile)
      PROFILE="${2:?missing value for $1}"
      shift 2
      ;;
    --version)
      PRINT_VERSION=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "error: unknown argument: $1" >&2
      usage >&2
      exit 1
      ;;
  esac
done

read_version() {
  python3 - "$ROOT" <<'PY'
import json, subprocess, sys
root = sys.argv[1]
raw = subprocess.check_output(
    ["cargo", "metadata", "--no-deps", "--format-version", "1"],
    cwd=root,
    text=True,
)
packages = json.loads(raw).get("packages", [])
for pkg in packages:
    if pkg.get("name") == "githunk-web":
        print(pkg["version"])
        raise SystemExit(0)
for pkg in packages:
    if pkg.get("name") == "githunk":
        print(pkg["version"])
        raise SystemExit(0)
raise SystemExit("error: package githunk-web not found in cargo metadata")
PY
}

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

ensure_wasm_bindgen() {
  local required installed
  required="$(read_wasm_bindgen_version)"
  installed=""
  if command -v wasm-bindgen >/dev/null 2>&1; then
    installed="$(wasm-bindgen --version | awk '{print $2}' || true)"
  fi
  if [[ "$installed" == "$required" ]]; then
    return 0
  fi
  if [[ -n "$installed" ]]; then
    echo "== wasm-bindgen-cli mismatch (found $installed, Cargo.lock requires $required); installing $required =="
  else
    echo "== Installing wasm-bindgen-cli@$required from Cargo.lock =="
  fi
  cargo install wasm-bindgen-cli --version "$required" --locked
}

VERSION="$(read_version)"
if [[ "$PRINT_VERSION" -eq 1 ]]; then
  echo "$VERSION"
  exit 0
fi

if [[ "$PROFILE" != "release" && "$PROFILE" != "dev" ]]; then
  echo "error: --profile must be 'release' or 'dev', got '$PROFILE'" >&2
  exit 1
fi

ensure_wasm_bindgen

BUILD_ARGS=(build --locked --target wasm32-unknown-unknown -p githunk-web)
if [[ "$PROFILE" == "release" ]]; then
  BUILD_ARGS+=(--release)
  WASM_PATH="$ROOT/target/wasm32-unknown-unknown/release/githunk_web.wasm"
else
  WASM_PATH="$ROOT/target/wasm32-unknown-unknown/debug/githunk_web.wasm"
fi

echo "== Building githunk-web ($PROFILE) =="
(cd "$ROOT" && cargo "${BUILD_ARGS[@]}")

STAGE="$(mktemp -d "${TMPDIR:-/tmp}/githunk-web-stage.XXXXXX")"
trap 'rm -rf "$STAGE"' EXIT
mkdir -p "$STAGE/bundle/pkg" "$OUT"

echo "== Running wasm-bindgen =="
wasm-bindgen --target web --out-dir "$STAGE/bundle/pkg" "$WASM_PATH"

cp "$ROOT/apps/web/index.html" "$STAGE/bundle/index.html"
cp "$ROOT/apps/web/boot.js" "$STAGE/bundle/boot.js"
cp "$ROOT/apps/web/README.md" "$STAGE/bundle/README.md"
cp "$ROOT/LICENSE" "$STAGE/bundle/LICENSE"

ARCHIVE="$OUT/GitHunk-${VERSION}-web.tar.gz"
TMP_ARCHIVE="$STAGE/GitHunk-${VERSION}-web.tar.gz"
tar -czf "$TMP_ARCHIVE" -C "$STAGE/bundle" .
mv -f "$TMP_ARCHIVE" "$ARCHIVE"

echo "Packaged: $ARCHIVE"
