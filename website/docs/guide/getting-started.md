# Getting Started

GitHunk runs on **macOS**, **Windows**, **Linux** (Wayland & X11), and directly in the browser via **WebAssembly**, sharing the same Rust `AppShell` (`crates/workbench`) across every target.

## Try Instantly in Your Browser

Open the [GitHunk Playground](/playground/){target="_blank" rel="noopener noreferrer"} to explore the commit graph, native diff viewer, hunk staging, conflict editor, embedded demo terminal, and command palette without installing anything.

## Desktop Quick Start

1. Grab the latest installer from the [Download](/download) page (`macos-aarch64-dmg`, `macos-x86_64-dmg`, `windows-x86_64`, `windows-aarch64`, `linux-x86_64`, or `linux-aarch64`).
2. Open a single Git repository — or select a parent folder containing multiple repositories to open them together as a **Workspace**.
3. Press `Cmd/Ctrl + K` to open the Command Palette for fast repository, branch, file, and command navigation.

GitHunk identifies each repository tab by its `common_dir`. Switching `git worktree` checkouts updates the active context inside the same tab instead of creating duplicate tabs.

## Configuration & Storage Paths

| Platform | Configuration & State Directory |
| --- | --- |
| macOS | `~/Library/Application Support/dev.GitHunk.GitHunk` |
| Windows | `%APPDATA%/GitHunk` |
| Linux | `$XDG_CONFIG_HOME/githunk` (`~/.config/githunk`) and `$XDG_DATA_HOME/githunk` (`~/.local/share/githunk`) |

Per-plugin settings are stored inside `plugins["<plugin-id>"]` in `settings.json`, keeping core shell configuration isolated from optional plugins.

## Building from Source

GitHunk pins its toolchain in `rust-toolchain.toml` (`Rust 1.100.0`, Edition `2024`, workspace-wide `unsafe_code = "forbid"`):

```bash
# Run the native desktop app
cargo run --locked -p githunk

# Build and start the WebAssembly frontend against a local repository
cargo web --root /path/to/repo

# Build WASM assets only (outputs to apps/web/pkg)
cargo web-build

# Check WASM32 compilation compatibility
cargo check --locked --target wasm32-unknown-unknown -p githunk-web
```

## Verification & Quality Gates

The workspace enforces formatting, strict lints, and 15 automated architecture boundary rules:

```bash
cargo fmt --all -- --check
cargo run --locked -p githunk-xtask -- dep-audit
cargo run --locked -p githunk-xtask -- plugin-matrix --offline
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
```

For packaging scripts:

```bash
scripts/bundle.sh macos
scripts/bundle.sh windows
scripts/bundle.sh linux
scripts/bundle.sh web
```

Note that `wasm-bindgen-cli` must match the exact `wasm-bindgen` version locked in `Cargo.lock`.
