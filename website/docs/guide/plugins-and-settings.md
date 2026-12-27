# Plugins, Settings & Shortcuts

GitHunk uses a unified plugin entry point (`githunk-plugin-api`) so built-in panels, remote transports, Forge integrations, and optional companions share the same registration lifecycle.

## Built-in Modules & Plugins

| Plugin / Module | Crate | Role | WebAssembly |
| --- | --- | --- | --- |
| Activity | `githunk-plugin-activity` | Cross-repo commit scanning, binary cache, heatmaps, charts, monthly reports, and Activity settings page | Yes |
| Terminal | `githunk-plugin-terminal` + `githunk-plugin-terminal-pty` | Embedded multi-tab terminal UI (`alacritty_terminal` OS PTY on desktop, command executor on Web) | UI yes; PTY desktop only |
| Log Panel | `githunk-plugin-log-panel` | Bottom console panel hosting Repo Log, App Log, Reflog, and terminal tab bridging | Yes |
| Code Review | `githunk-plugin-review-*` | Persistent `review_ledger`, inline diff review cards, inspector section, monthly report merge, and Markdown export | Yes |
| Remote SSH / WS | `githunk-plugin-remote-*` | Zero-port SSH stdio-to-UDS tunnel, WebSocket RPC client, and remote connection dialog | Client yes; SSH native only |
| Forge (GitHub / GitLab) | `githunk-plugin-forge-*` | OAuth PKCE / PAT auth, PR/MR & Issue inspection, `#123` / `!45` autolinks, and clone-free VFS backend | Headless API/VFS |
| Desktop Pet | `githunk-plugin-pet` | Optional free-roam or status-bar companion reacting to commits and focus sessions | Yes |

## Per-Plugin Settings Isolation

Each plugin owns its schema and defaults via `SettingsStore`. Global `AppSettings` persists plugin payloads under `plugins["<id>"]` in `settings.json`, avoiding tight coupling between `githunk-ui` and plugin internals.

When enabling or disabling a plugin in **Settings → Plugins**, GitHunk updates runtime visibility, command registrations, and navigation tabs dynamically without restarting the workbench.

## Information Architecture & Daily Navigation

GitHunk follows a continuous three-column resizable layout:

- **Left Sidebar**: Independent collapsible groups for **Local**, **Remote**, **Tags**, **Stashes**, **Worktrees**, and **Submodules**.
- **Center Canvas**: Displays the commit graph by default. Selecting a file switches to the native variable-height **Diff Viewer**, read-only **File Preview**, or three-mode **Conflict Editor**.
- **Right Inspector**: Displays changed file trees and the commit composer, or commit metadata and **A → B** comparison details when inspecting commits.
- **Hub Tab**: Pinned entry hosting **Workspaces** and embedded **Activity**.

## Command Palette & Keyboard Shortcuts

- Press `Cmd/Ctrl + K` to open the Command Palette (`githunk-command-palette`), supporting MRU sorting, lazy async file sources, and fuzzy matching.
- Commit search matches, highlights, and scrolls inside the full commit graph in real time without filtering or reordering the graph topology.
- Shortcuts are customizable under **Settings → Shortcuts** and stored in `keymap.json` inside the platform config directory.
