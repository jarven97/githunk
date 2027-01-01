# UI, Native Diff & Performance

All UI crates consume GPUI exclusively through `gpui-kit 1.2.0` (`gpui-pre`, `component`, `assets`, `syntect`) and share semantic theme tokens, `rem` sizing, and `rust-i18n` localization keys (`en.yml` and `zh-CN.yml` kept in 1:1 parity across every crate).

## Reusable Pure-UI Building Blocks

| Crate | Purpose |
| --- | --- |
| `githunk-diff` | Variable-height virtualized Diff component (depends on `githunk-util`, `githunk-executor`, and `gpui-kit`): toolbar, overview ruler, search, viewport, Markdown diff, image diff, live editable dual-buffer Scratch Compare, three-mode conflict editor, and headless document/projection/selection engine. |
| `githunk-commit-graph` | Virtualized commit history graph with column reordering/dragging, author filtering, collapsible ref stacks, delayed hover tooltips, and search highlighting. |
| `githunk-file-tree` | Pure UI file tree and flat list widget with Tree ↔ List switching, zero-allocation natural sorting, search, and language icons. |
| `githunk-command-palette` | Generic action/file palette with `PaletteLazySource`, MRU ordering, VS Code-style fuzzy matching, and embedded/modal modes. |
| `githunk-comment-ui` | Shared code review and PR/MR comment cards and discussion threads. |
| `githunk-theme` | Built-in light/dark color themes, theme studio state, and external theme discovery. |
| `githunk-motion` | Shared animation curves, scrollbar motion, and transition primitives. |

## Core Diff & Commit Workflow

- **Native Diff Engine**: `githunk-core` computes structural diffs via `gix-imara-diff 0.3.4`; `githunk-diff` handles virtualized rendering, live dual-buffer editing, and selection independently of Git internals.
- **Zero-Flicker Unified Syntax Highlighting**: Both desktop and WebAssembly share pure-Rust **`syntect` + `two-face`** inside `githunk-diff` (`SyntaxHighlighter`). Small files highlight synchronously in `< 1ms`; large files color the visible 128-line chunk immediately via `LocalFallbackHighlighter` on Frame 1 while dispatching a deduplicated full-file parse to `GithunkExecutorPool::Compute`, refining silently without repainting if visible spans already match.
- **Smooth Single ↔ Multi-File Anchor Preservation**: Switching between single-file diff and multi-file diff captures and restores a `DiffViewportAnchor` (file path, side, line number, and pixel offset) so code blocks stay anchored in place.
- **Non-Destructive Graph Search**: Searching commits matches, highlights, and scrolls inside the full history graph instead of hiding or reordering commits.
- **Explicit A → B Comparison**: Comparing two commits always labels base and target direction, supports one-click swap, and shows both commits' metadata and changed file tree.

## Performance & Idle Resource Discipline

- **Zero Idle Polling**: No high-frequency main-thread timers. File refreshes are driven strictly by scoped filesystem watcher events.
- **Visibility-Gated Observers**: Subviews observing frequent state (`PetOverlayView`, `PetFloatingWindowView`, `PetStatusBarView`, `PetGrowthCardView`, `ActivityView`) skip `cx.notify()` when hidden and coalesce dirty updates until visible.
- **Bounded, Evictable Caches**:
  - `WARM_INACTIVE_REPO_BUDGET = 0` by default: switching tabs parks inactive repositories (unless holding unsaved drafts or active tasks) and releases snapshots, history, UI caches, and `gix` handles.
  - Hidden `ActivityView` marks repositories dirty instead of rescanning in the background, and releases memory after `ACTIVITY_VIEW_IDLE_TTL`.
  - Terminal PTY output coalesces notifications on a 16ms frame budget with `DEFAULT_SCROLLBACK_LINES = 3_000`.
- **Render Hot-Path Discipline**: Top-level `render` and sync helpers short-circuit on lightweight scalar/pointer keys to avoid redundant allocations when state is unchanged.
