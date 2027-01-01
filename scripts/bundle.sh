#!/usr/bin/env bash
# Dispatch to the native platform bundler. `all` does not forward arguments.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
usage() {
  cat <<'EOF'
Usage: scripts/bundle.sh macos|windows|linux|web|all [bundler-args...]

  macos     Assemble target/macos/GitHunk.app (ad-hoc signed).
  windows   Stage dist/windows/GitHunk and build an NSIS setup when available.
  linux     Stage dist/linux/GitHunk and archive dist/GitHunk-<version>-linux-<arch>.tar.gz.
  web       Build and package dist/GitHunk-<version>-web.tar.gz.
  all       Run macOS, Windows, Linux, then Web without forwarding arguments.

Unavailable cross-compilation toolchains and NSIS skip with exit 0.
EOF
}
cmd="${1:-}"
if [[ $# -gt 0 ]]; then shift; fi
case "$cmd" in
  macos)
    if [[ "$(uname -s)" != Darwin ]]; then echo "skip: macOS bundler requires macOS"; exit 0; fi
    bash "$ROOT/scripts/bundle-macos.sh" "$@"
    ;;
  windows) bash "$ROOT/scripts/bundle-windows.sh" "$@" ;;
  linux) bash "$ROOT/scripts/bundle-linux.sh" "$@" ;;
  web) bash "$ROOT/scripts/bundle-web.sh" "$@" ;;
  all)
    echo "== macOS =="
    if [[ "$(uname -s)" == Darwin ]]; then bash "$ROOT/scripts/bundle-macos.sh"; else echo "skip: macOS bundler requires macOS"; fi
    echo "== Windows =="
    bash "$ROOT/scripts/bundle-windows.sh"
    echo "== Linux =="
    if [[ "$(uname -s)" == Linux ]]; then bash "$ROOT/scripts/bundle-linux.sh"; else echo "skip: Linux bundler requires Linux"; fi
    echo "== Web =="
    bash "$ROOT/scripts/bundle-web.sh"
    ;;
  -h|--help) usage ;;
  "") usage; exit 1 ;;
  *) echo "unknown platform: $cmd" >&2; usage >&2; exit 1 ;;
esac
