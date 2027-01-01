#!/usr/bin/env bash
# Stage a Linux desktop bundle and archive GitHunk-<version>-linux-<arch>.tar.gz.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "$ROOT/scripts/release-common.sh"
cd "$ROOT"

usage() {
  cat <<'EOF'
Usage: scripts/bundle-linux.sh [--bin PATH] [--out DIR] [--archive-out DIR]
                                [--release|--debug] [--target TRIPLE]
                                [--version]

Default stage:   dist/linux/GitHunk/bin/githunk
Default archive: dist/GitHunk-<version>-linux-<arch>.tar.gz
Supported targets: x86_64-unknown-linux-gnu, aarch64-unknown-linux-gnu.
EOF
}

BIN=""
OUT_DIR="$ROOT/dist/linux"
ARCHIVE_OUT="$ROOT/dist"
BUILD_RELEASE=1
TARGET=""
TARGET_EXPLICIT=0
PRINT_VERSION=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --bin) BIN="${2:?--bin requires a path}"; shift 2 ;;
    --out) OUT_DIR="${2:?--out requires a directory}"; shift 2 ;;
    --archive-out) ARCHIVE_OUT="${2:?--archive-out requires a directory}"; shift 2 ;;
    --release) BUILD_RELEASE=1; shift ;;
    --debug) BUILD_RELEASE=0; shift ;;
    --target) TARGET="${2:?--target requires a value}"; TARGET_EXPLICIT=1; shift 2 ;;
    --version) PRINT_VERSION=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "unknown argument: $1" >&2; usage >&2; exit 1 ;;
  esac
done

VERSION="$(workspace_version)"
if [[ "$PRINT_VERSION" -eq 1 ]]; then
  printf '%s\n' "$VERSION"
  exit 0
fi

case "$TARGET" in
  "") ;;
  x86_64-unknown-linux-gnu|aarch64-unknown-linux-gnu) ;;
  *) echo "unsupported Linux target: $TARGET" >&2; exit 1 ;;
esac

is_linux_host() { [[ "$(uname -s 2>/dev/null || true)" == Linux ]]; }
host_triple() { rustc -vV 2>/dev/null | python3 -c 'import sys; print(next((l[6:].strip() for l in sys.stdin if l.startswith("host:")), ""))'; }
is_host_target() { [[ -n "$TARGET" && "$TARGET" == "$(host_triple)" ]]; }
profile_dir() { if [[ "$BUILD_RELEASE" -eq 1 ]]; then echo release; else echo debug; fi; }

default_bin_path() {
  local target_dir
  target_dir="$(cargo_target_dir)"
  if is_host_target; then
    echo "$target_dir/$(profile_dir)/githunk"
  else
    echo "$target_dir/$TARGET/$(profile_dir)/githunk"
  fi
}

elf_target() {
  python3 - "$1" <<'PY'
import struct, sys
with open(sys.argv[1], "rb") as executable:
    header = executable.read(20)
    if len(header) < 20 or header[:4] != b"\x7fELF":
        raise SystemExit(1)
    endian = "<" if header[5] == 1 else ">" if header[5] == 2 else None
    if endian is None:
        raise SystemExit(1)
    machine = struct.unpack_from(f"{endian}H", header, 18)[0]
    triple = {62: "x86_64-unknown-linux-gnu", 183: "aarch64-unknown-linux-gnu"}.get(machine, "")
    if not triple:
        raise SystemExit(1)
    print(triple)
PY
}

if [[ -z "$TARGET" ]]; then
  if is_linux_host; then
    TARGET="$(host_triple)"
  fi
  TARGET="${TARGET:-x86_64-unknown-linux-gnu}"
fi

if [[ -z "$BIN" ]]; then
  candidate="$(default_bin_path)"
  if [[ -f "$candidate" ]]; then
    BIN="$candidate"
  elif is_linux_host && is_host_target; then
    extra=()
    if [[ "$BUILD_RELEASE" -eq 1 ]]; then extra+=(--release); fi
    cargo build --locked -p githunk "${extra[@]}"
    BIN="$(default_bin_path)"
  else
    echo "skip: Linux bundle ($TARGET): requires a Linux host or --bin PATH" >&2
    exit 0
  fi
fi

[[ -f "$BIN" ]] || { echo "not a Linux executable: $BIN" >&2; exit 1; }
ELF_TARGET="$(elf_target "$BIN")" || { echo "not a supported Linux ELF executable: $BIN" >&2; exit 1; }
if [[ "$TARGET_EXPLICIT" -eq 1 && "$ELF_TARGET" != "$TARGET" ]]; then
  echo "binary architecture $ELF_TARGET does not match requested target $TARGET" >&2
  exit 1
fi
TARGET="$ELF_TARGET"
BIN="$(cd "$(dirname "$BIN")" && pwd)/$(basename "$BIN")"
KEY="linux-${TARGET%%-*}"

ICON="$ROOT/assets/githunk-icon.png"
LICENSE="$ROOT/LICENSE"
[[ -s "$ICON" && -s "$LICENSE" ]] || { echo "missing githunk-icon.png or LICENSE" >&2; exit 1; }

mkdir -p "$OUT_DIR" "$ARCHIVE_OUT"
OUT_DIR="$(cd "$OUT_DIR" && pwd)"
ARCHIVE_OUT="$(cd "$ARCHIVE_OUT" && pwd)"
STAGE="$OUT_DIR/GitHunk"
STAGE_WORK="$(mktemp -d "$OUT_DIR/.GitHunk-stage.XXXXXX")"
TEMP_STAGE="$STAGE_WORK/GitHunk"
ARCHIVE="$ARCHIVE_OUT/GitHunk-$VERSION-$KEY.tar.gz"
ARCHIVE_WORK="$(mktemp -d "$ARCHIVE_OUT/.GitHunk-tar.XXXXXX")"
TEMP_ARCHIVE="$ARCHIVE_WORK/$(basename "$ARCHIVE")"
PREVIOUS=""

cleanup() {
  local status=$?
  if [[ -n "$PREVIOUS" && ! -e "$STAGE" && ! -L "$STAGE" ]]; then
    if ! mv "$PREVIOUS" "$STAGE"; then echo "could not restore $STAGE" >&2; fi
  fi
  if [[ -z "$PREVIOUS" || ! -e "$PREVIOUS" ]]; then
    rm -rf "$STAGE_WORK" || true
  else
    echo "previous stage preserved in $STAGE_WORK" >&2
  fi
  rm -rf "$ARCHIVE_WORK" || true
  exit "$status"
}
trap cleanup EXIT

mkdir -p \
  "$TEMP_STAGE/bin" \
  "$TEMP_STAGE/share/applications" \
  "$TEMP_STAGE/share/icons/hicolor/512x512/apps" \
  "$TEMP_STAGE/share/githunk/themes"

cp "$BIN" "$TEMP_STAGE/bin/githunk"
chmod 0755 "$TEMP_STAGE/bin/githunk"
cp "$ICON" "$TEMP_STAGE/share/icons/hicolor/512x512/apps/githunk.png"
cp "$LICENSE" "$TEMP_STAGE/LICENSE"
cp -R "$ROOT/crates/theme/builtin/color" "$TEMP_STAGE/share/githunk/themes/color"
cp -R "$ROOT/crates/theme/builtin/icons" "$TEMP_STAGE/share/githunk/themes/icons"

cat > "$TEMP_STAGE/share/applications/dev.githunk.GitHunk.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=GitHunk
Comment=Fast, native Git client
Exec=githunk %F
Icon=githunk
Terminal=false
Categories=Development;RevisionControl;
StartupWMClass=GitHunk
EOF

cat > "$TEMP_STAGE/install.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail

SRC="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PREFIX="${PREFIX:-$HOME/.local}"
BIN_DIR="$PREFIX/bin"
APP_DIR="$PREFIX/share/applications"
ICON_DIR="$PREFIX/share/icons/hicolor/512x512/apps"
DATA_DIR="$PREFIX/share/githunk"

mkdir -p "$BIN_DIR" "$APP_DIR" "$ICON_DIR" "$DATA_DIR"
install -m 0755 "$SRC/bin/githunk" "$BIN_DIR/githunk"
install -m 0644 "$SRC/share/icons/hicolor/512x512/apps/githunk.png" "$ICON_DIR/githunk.png"
rm -rf "$DATA_DIR/themes"
cp -R "$SRC/share/githunk/themes" "$DATA_DIR/themes"
sed "s|^Exec=githunk |Exec=$BIN_DIR/githunk |" \
  "$SRC/share/applications/dev.githunk.GitHunk.desktop" \
  > "$APP_DIR/dev.githunk.GitHunk.desktop"

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
fi

echo "Installed GitHunk to $BIN_DIR/githunk"
EOF
chmod 0755 "$TEMP_STAGE/install.sh"

cat > "$TEMP_STAGE/uninstall.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail

PREFIX="${PREFIX:-$HOME/.local}"
rm -f \
  "$PREFIX/bin/githunk" \
  "$PREFIX/share/applications/dev.githunk.GitHunk.desktop" \
  "$PREFIX/share/icons/hicolor/512x512/apps/githunk.png"
rm -rf "$PREFIX/share/githunk"

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$PREFIX/share/applications" >/dev/null 2>&1 || true
fi

echo "Uninstalled GitHunk from $PREFIX"
EOF
chmod 0755 "$TEMP_STAGE/uninstall.sh"

if [[ -e "$STAGE" || -L "$STAGE" ]]; then
  PREVIOUS="$STAGE_WORK/GitHunk.previous"
  mv "$STAGE" "$PREVIOUS"
fi
mv "$TEMP_STAGE" "$STAGE" || { echo "could not publish $STAGE" >&2; exit 1; }
PREVIOUS=""
echo "bundled  $STAGE/bin/githunk"

tar -czf "$TEMP_ARCHIVE" -C "$OUT_DIR" GitHunk
[[ -s "$TEMP_ARCHIVE" ]] || { echo "tar did not produce a non-empty archive" >&2; exit 1; }
mv -f "$TEMP_ARCHIVE" "$ARCHIVE"
echo "archive  $ARCHIVE"
