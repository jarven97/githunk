#!/usr/bin/env bash
# Build and ad-hoc sign GitHunk.app without changing `cargo run -p githunk`.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "$ROOT/scripts/release-common.sh"
cd "$ROOT"

usage() {
  cat <<'EOF'
Usage: scripts/bundle-macos.sh [--bin PATH] [--out DIR] [--release] [--target TRIPLE]
                               [--version] [--bundle-version]

  --bin PATH        Use an existing githunk executable (default: existing debug, release, or cargo build).
  --out DIR         Parent of GitHunk.app (default: target/macos).
  --release         Build or prefer the release profile.
  --target TRIPLE   aarch64-apple-darwin or x86_64-apple-darwin (builds release with --locked).
  --version         Print the version inherited from [workspace.package].
  --bundle-version  Print the numeric three-part CFBundleVersion.
EOF
}

BIN=""
OUT_DIR="$ROOT/target/macos"
BUILD_RELEASE=0
TARGET=""
PRINT_VERSION=0
PRINT_BUNDLE_VERSION=0
while [[ $# -gt 0 ]]; do
  case "$1" in
    --bin) BIN="${2:?--bin requires a path}"; shift 2 ;;
    --out) OUT_DIR="${2:?--out requires a directory}"; shift 2 ;;
    --release) BUILD_RELEASE=1; shift ;;
    --target) TARGET="${2:?--target requires a value}"; shift 2 ;;
    --version) PRINT_VERSION=1; shift ;;
    --bundle-version) PRINT_BUNDLE_VERSION=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "unknown argument: $1" >&2; usage >&2; exit 1 ;;
  esac
done

VERSION="$(workspace_version)"
if [[ "$PRINT_VERSION" -eq 1 ]]; then
  printf '%s\n' "$VERSION"
  exit 0
fi
BUNDLE_VERSION="$(bundle_build_version "$VERSION")"
if [[ "$PRINT_BUNDLE_VERSION" -eq 1 ]]; then
  printf '%s\n' "$BUNDLE_VERSION"
  exit 0
fi
if [[ "$(uname -s)" != Darwin ]]; then
  echo "scripts/bundle-macos.sh requires macOS" >&2
  exit 1
fi
case "$TARGET" in
  "") ;;
  aarch64-apple-darwin|x86_64-apple-darwin) ;;
  *) echo "unsupported macOS target: $TARGET" >&2; exit 1 ;;
esac

if [[ -z "$BIN" ]]; then
  TARGET_DIR="$(cargo_target_dir)"
  if [[ -n "$TARGET" ]]; then
    cargo build --release --locked -p githunk --target "$TARGET"
    BIN="$TARGET_DIR/$TARGET/release/githunk"
  elif [[ "$BUILD_RELEASE" -eq 1 ]]; then
    if [[ ! -x "$TARGET_DIR/release/githunk" ]]; then
      cargo build --release --locked -p githunk
    fi
    BIN="$TARGET_DIR/release/githunk"
  elif [[ -x "$TARGET_DIR/debug/githunk" ]]; then
    BIN="$TARGET_DIR/debug/githunk"
  elif [[ -x "$TARGET_DIR/release/githunk" ]]; then
    BIN="$TARGET_DIR/release/githunk"
  else
    cargo build --locked -p githunk
    BIN="$TARGET_DIR/debug/githunk"
  fi
fi
if [[ ! -x "$BIN" ]]; then
  echo "not an executable binary: $BIN" >&2
  exit 1
fi
BIN="$(cd "$(dirname "$BIN")" && pwd)/$(basename "$BIN")"
ICON="$ROOT/assets/githunk.icns"
if [[ ! -s "$ICON" ]]; then
  python3 "$ROOT/scripts/generate-icons.py"
fi
if [[ -n "$TARGET" ]] && command -v lipo >/dev/null 2>&1; then
  case "$TARGET" in
    aarch64-apple-darwin) EXPECTED_ARCH="arm64" ;;
    x86_64-apple-darwin) EXPECTED_ARCH="x86_64" ;;
    *) EXPECTED_ARCH="${TARGET%%-*}" ;;
  esac
  case " $(lipo -archs "$BIN") " in
    *" $EXPECTED_ARCH "*) ;;
    *) echo "binary $BIN does not contain $EXPECTED_ARCH (found: $(lipo -archs "$BIN"))" >&2; exit 1 ;;
  esac
fi

mkdir -p "$OUT_DIR"
OUT_DIR="$(cd "$OUT_DIR" && pwd)"
APP="$OUT_DIR/GitHunk.app"
WORK="$(mktemp -d "$OUT_DIR/.GitHunk-build.XXXXXX")"
TEMP_APP="$WORK/GitHunk.app"
PREVIOUS=""
cleanup() {
  local status=$?
  if [[ -n "$PREVIOUS" && ! -e "$APP" && ! -L "$APP" ]]; then
    if ! mv "$PREVIOUS" "$APP"; then
      echo "could not restore $APP; previous bundle preserved in $PREVIOUS" >&2
    fi
  fi
  if [[ -z "$PREVIOUS" || ! -e "$PREVIOUS" ]]; then
    rm -rf "$WORK" || true
  else
    echo "previous bundle and build directory preserved: $WORK" >&2
  fi
  exit "$status"
}
trap cleanup EXIT

mkdir -p "$TEMP_APP/Contents/MacOS" "$TEMP_APP/Contents/Resources"
cat > "$TEMP_APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleDisplayName</key><string>GitHunk</string>
  <key>CFBundleExecutable</key><string>GitHunk</string>
  <key>CFBundleIconFile</key><string>githunk</string>
  <key>CFBundleIdentifier</key><string>dev.GitHunk.GitHunk</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>GitHunk</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$BUNDLE_VERSION</string>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeName</key><string>Folder</string>
      <key>CFBundleTypeRole</key><string>Viewer</string>
      <key>LSHandlerRank</key><string>Alternate</string>
      <key>LSItemContentTypes</key>
      <array>
        <string>public.folder</string>
        <string>public.item</string>
      </array>
    </dict>
  </array>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSPrincipalClass</key><string>NSApplication</string>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
EOF
printf 'APPL????' > "$TEMP_APP/Contents/PkgInfo"
cp "$BIN" "$TEMP_APP/Contents/MacOS/GitHunk"
chmod +x "$TEMP_APP/Contents/MacOS/GitHunk"
cp "$ICON" "$TEMP_APP/Contents/Resources/githunk.icns"
mkdir -p "$TEMP_APP/Contents/Resources/themes"
cp -R "$ROOT/crates/theme/builtin/color" "$TEMP_APP/Contents/Resources/themes/color"
cp -R "$ROOT/crates/theme/builtin/icons" "$TEMP_APP/Contents/Resources/themes/icons"
codesign --sign - --force --deep "$TEMP_APP"
codesign --verify --deep --strict --verbose=2 "$TEMP_APP"
plutil -lint "$TEMP_APP/Contents/Info.plist"

if [[ -e "$APP" || -L "$APP" ]]; then
  PREVIOUS="$WORK/GitHunk.previous.app"
  mv "$APP" "$PREVIOUS"
fi
if ! mv "$TEMP_APP" "$APP"; then
  echo "could not publish $APP" >&2
  exit 1
fi
PREVIOUS=""
echo "bundled $APP"
echo "binary  $BIN"
echo "sign    ad-hoc; rebuilding requires re-granting macOS privacy permissions"
