# Download GitHunk

<DownloadSection />

## Packaging & Release Verification

Every desktop release publishes a signed checksum file (`SHA256SUMS.txt`) alongside `latest.json` so both manual downloads and the built-in auto-updater (`githunk-updater`) verify integrity before installation.

### macOS

1. Download the `.dmg` matching your Mac architecture (`aarch64` for Apple Silicon, `x86_64` for Intel).
2. Drag **GitHunk.app** into `/Applications`.
3. Launch GitHunk and open any local repository or workspace folder.

### Windows

1. Download the NSIS installer (`-setup.exe`) for `x86_64` or `aarch64`.
2. Run the installer to register GitHunk and its CLI helper.

### Linux

1. Download the desktop archive (`GitHunk-<version>-linux-x86_64.tar.gz` or `linux-aarch64.tar.gz`).
2. Extract it and run `./install.sh` (installs the binary to `~/.local/bin/githunk`, along with the `.desktop` entry and application icon; set `PREFIX=/usr/local` for a system-wide install).
3. Supports both Wayland and X11, StatusNotifierItem (`ksni`) system tray, and Freedesktop Secret Service (`secret-tool`) credential storage.

## Prefer Zero Install?

Launch the standalone [WebAssembly Playground](/playground/){target="_blank" rel="noopener noreferrer"} directly in your browser to explore the full `AppShell` with an in-memory demo repository.
