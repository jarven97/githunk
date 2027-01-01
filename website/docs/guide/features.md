# Core Features

## Multi-Repo Workspaces & Memory Efficiency

- **Unified Folder Opening**: Open either a single Git repository or a parent folder containing multiple sub-repositories as a Workspace.
- **Chrome-Style Tab Groups**: Organize active repositories into color-coded workspace groups with a pinned Hub tab.
- **Zero-Idle Cache Eviction**: Inactive repository packfile handles are released on tab switch and transparently re-hydrated on demand.

## Commit Graph & Branch Workflow

- High-speed commit graph powered in-process by `gix` (gitoxide).
- Dedicated sidebar sections for **Local**, **Remote**, **Tags**, **Stashes**, **Worktrees**, and **Submodules**.
- Real-time search, branch solo/filtering, arbitrary A→B commit diffing, file history, and blame.

## Code Review & Inline Conflict Resolution

- Unified pure-Rust **syntect** + **two-face** syntax highlighting across Desktop and WebAssembly, with zero-flicker viewport-local coloring and background `GithunkExecutor` compute-pool parsing.
- Smooth single-file ↔ multi-file diff switching with viewport anchor preservation, plus a live editable dual-buffer **Scratch Compare** window.
- Hunk-level and line-level staging/discarding with an inline merge conflict editor.
- Persistent **Review Ledger** (`review_ledger`) with code excerpts, comment resolution, and Markdown export.

## Microkernel Plugin Ecosystem

- **GitHub & GitLab Forge**: OAuth/PAT login, PR/MR & Issue inspection, review ledger push, and `#123` / `!45` autolinks.
- **Activity & Monthly Reports**: Cross-repo commit heatmaps, trend charts, author alias grouping, and binary disk caching.
- **Embedded Terminal & Command Palette**: Multi-tab, split-pane `alacritty_terminal` PTY sessions (with OSC 133 command marks, in-terminal search, and Remote-SSH streaming PTY) plus an MRU-sorted command palette.
- **Desktop Pet**: Optional free-roam or status-bar companion reacting to commits, focus sessions, and daily routines.
