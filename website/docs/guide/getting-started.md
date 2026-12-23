# Getting Started

GitHunk runs on **macOS**, **Windows**, and directly in the browser via **WebAssembly**, sharing the same Rust `AppShell` across every target.

## Try Instantly in Your Browser

Open the [GitHunk Playground](/playground/){target="_self" rel="external"} to test the commit graph, diff review, hunk staging, embedded demo terminal, and command palette without installing anything.

## Desktop Quick Start

1. Grab the latest installer from the [Download](/download) page.
2. Open a single Git repository — or pick a parent folder containing multiple repositories to open them together as a **Workspace**.
3. Press `Cmd/Ctrl + K` to open the Command Palette for fast repository, branch, and action navigation.

## Building from Source

GitHunk pins its toolchain in `rust-toolchain.toml` (`Rust 1.100.0`, Edition `2024`, workspace-wide `unsafe_code = "forbid"`):

```bash
# Run the native desktop app
cargo run --locked -p githunk

# Run the WebAssembly frontend against a local repository
cargo web -- --root /path/to/repo
```
