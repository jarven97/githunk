# Plugin System & Host Services

GitHunk keeps **one unified plugin entry point** rather than splitting Diff plugins from standard plugins. Built-in workbench panels communicate through a dedicated host-service contract crate so external and UI crates stay insulated from internal churn.

## Three-Crate Contract Separation

| Crate | Scope | Key Responsibilities |
| --- | --- | --- |
| `githunk-plugin-core` | Zero external deps | Headless `ServiceKey` and `ServiceRegistry` with `provide_protected` ownership protection across plugins. |
| `githunk-plugin-api` | Unified plugin API | `WorkbenchPlugin`, `PluginHost`, `PluginHandle`, command/CLI/view/settings/event/icon registries, plus Diff renderer and overlay extensions. |
| `githunk-shell-services` | Built-in host contracts | Runtime service traits shared strictly between `githunk-workbench` and built-in panels (`activity_host`, `activity_report`, `terminal`, `log_panel`, `inspector`, `panel_navigator`). |

Non-host crates (`githunk-ui`, `githunk-plugin-pet`, `githunk-plugin-forge-*`, `githunk-plugin-remote-*`) are forbidden from depending on `githunk-shell-services`.

## Avoiding Hardcoded Built-in Coupling

- `githunk-ui` and `githunk-workbench` use generic identifiers (`AppTabId::Plugin`, `BottomPanelTab::Plugin`, `CommitDetailProps::plugin_section`) rather than branching on concrete plugin structs.
- `githunk-plugin-activity` owns its own `ActivitySettings` and settings view, migrating legacy top-level `activity` keys from `settings.json` transparently.
- `githunk-plugin-review-ledger` depends on `githunk-executor` instead of `githunk-backend`, and `githunk-plugin-review-api` stays completely headless without `gpui-kit`.
- `githunk-plugin-terminal-pty` and `githunk-updater` are headless native crates; their GPUI host adapters live inside `apps/desktop/src/terminal_pty_host.rs` and `apps/desktop/src/updater_host.rs`.

## Automated Boundary Enforcement (`dep-audit`)

Run `cargo run --locked -p githunk-xtask -- dep-audit` to verify all 15 rules parsed directly from `cargo metadata --format-version 1 --no-deps`:

| Rule | Guarantee |
| --- | --- |
| `R1-desktop-isolation` | `apps/desktop` has zero direct dependency on `githunk-diff` or `alacritty_terminal`. |
| `R2-git-core-purity` | `githunk-git-core` never depends on `githunk-backend`. |
| `R3-backend-purity` | `githunk-backend` never depends on `githunk-platform`, `githunk-demo-backend`, or `githunk-local-backend`. |
| `R4-review-ledger-purity` | `githunk-plugin-review-ledger` never depends on `githunk-backend`. |
| `R5-plugin-api-isolation` | `githunk-plugin-api` never depends on `githunk-shell-services`, `githunk-ui`, `githunk-workbench`, or concrete plugins. |
| `R6-shell-services-scope` | `githunk-ui`, `githunk-plugin-pet`, `forge/*`, and `remote/*` never depend on `githunk-shell-services`. |
| `R7-demo-backend-scope` | `githunk-demo-backend` is a normal dependency only of `githunk-web` (dev-dependency elsewhere). |
| `R8-cross-plugin-family` | Cross-plugin-family dependencies are forbidden except the `review-remote` → `remote-{client,proto}` bridge. |
| `R9-web-wasm-purity` | `githunk-web` cannot transitively pull in `githunk-local-backend`, `githunk-plugin-terminal-pty`, `githunk-git-core`, or `alacritty_terminal`. |
| `R10-review-api-headless` | `githunk-plugin-review-api` has zero `gpui-kit`, `githunk-plugin-api`, or `githunk-shell-services` deps. |
| `R11-updater-headless` | `githunk-updater` has zero `gpui-kit` dependency. |
| `R12-ui-git-core-purity` | `githunk-ui` never depends on `githunk-git-core`. |
| `R13-workbench-tree-sitter-isolation` | `githunk-workbench` has zero direct `tree-sitter` dependency (syntax registration stays in `githunk-ui`). |
| `R14-terminal-pty-headless` | `githunk-plugin-terminal-pty` has zero `gpui-kit`, `githunk-plugin-terminal`, or `githunk-backend` deps. |
| `R15-workbench-no-plugin-deps` | `githunk-workbench` never depends on built-in plugin crates (including `dev-dependencies`). |

`cargo run --locked -p githunk-xtask -- plugin-matrix --offline` additionally verifies 16 minimal feature-flag combinations across both `githunk` (desktop) and `githunk-web` (WASM).
