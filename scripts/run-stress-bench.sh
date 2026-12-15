#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT_DIR"

echo "==> Running GitHunk Release stress benchmarks (mega-repo + 10-repo sliding window)..."
cargo test --release --locked -p githunk-git-core --test stress_bench -- --ignored --nocapture --test-threads=1

echo "==> Building Release GUI binary (githunk)..."
cargo build --release --locked -p githunk

BIN="$ROOT_DIR/target/release/githunk"
if [[ -x "$BIN" ]]; then
  echo "==> Release binary size: $(du -h "$BIN" | awk '{print $1}')"
fi
