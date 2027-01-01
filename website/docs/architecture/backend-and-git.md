# Backend Contract & Git Engine

GitHunk isolates **what Git operations mean** from **where and how they run**. This separation lets the same `AppShell` talk seamlessly to local disks, SSH hosts, browser WebSockets, GitHub/GitLab APIs, and an in-memory demo repository.

## Pure Contract Layer (`githunk-backend`)

`githunk-backend` contains **zero concrete repository implementations** and **zero `githunk-platform` dependencies**:

- Defines `RepoBackend`, async read/write/advanced/watch traits, `BackendError`, `BackendRouter`, `AppServices`, and `snapshot_builder`.
- Re-exports `BoxFuture` and `AsyncDeliveryRunner` from `githunk-executor` so downstream crates stay decoupled from runtime specifics.
- Compiles cleanly on `wasm32-unknown-unknown`.

## Four Symmetric Backend Implementations

| Crate | Origin | Target | Role |
| --- | --- | --- | --- |
| `githunk-local-backend` | `RepoOrigin::Local` | Native | Adapts `githunk-git-core` to `githunk-backend` (`LocalRepoBackend`, `LocalAsyncGitService`, `LocalAsyncActivityBackend`, `LocalFileAsyncPersistenceStore`). |
| `githunk-demo-backend` | `RepoOrigin::Demo` | WASM & tests | Pure in-memory repository backend (`DemoRepoBackend`, `DemoAsyncGitService`, `fixtures`). Restricted to `githunk-web` and `[dev-dependencies]`. |
| `githunk-remote-client` | `RepoOrigin::RemoteSsh` / `RemoteWeb` | Native & WASM | `RemoteClient` and `RemoteAsyncGitService` over UDS, SSH stdio, desktop WS, or browser WebSocket RPC. |
| `githunk-plugin-forge-vfs` | Forge VFS | Headless | Clone-free virtual repository backend backed by GitHub / GitLab APIs. |

## Pure Git Engine (`githunk-git-core`)

`githunk-git-core` has **zero dependency on `githunk-backend`**, so changing backend traits never forces recompilation of `gix` and `GitCli`:

- **In-process reads via `gix` (`=0.91.0`)**: Commit history `rev_walk`, repository discovery, status, and blob diffs run in-process without spawning Git subprocesses on every scroll or refresh.
- **Unified subprocess runner (`GitCli`)**: Cleans repository-polluting environment variables, checks exit codes, and captures stderr. Application code never builds shell strings or bypasses `GitCli`.
- **Restricted mode (`GitCli::restricted()`)**: Used by default for server and untrusted repository contexts. Disables `core.fsmonitor`, `core.hooksPath`, `diff.external`, `uploadpack.packObjectsHook`, `filter.*`, `protocol.ext.allow=never`, and repo-local `.git/config` entries for `core.sshCommand`, `credential.helper`, `remote.*.uploadpack|receivepack`, and `submodule.*.update`.
- **Event-driven file watching**: Uses `notify` with scoped watch events (`WORKTREE_FILES`, `REFS_OR_HEAD`) so the UI never polls on a timer.

## Async Scheduling (`githunk-executor`)

- Provides dedicated `GithunkExecutor` worker pools (`Interactive`, `RepoLoad`, `BackgroundHistory`, `BackgroundFetch`, `DiffAndMetadata`, and `Compute`) so heavy history walks, background fetches, and CPU-bound work (syntax highlighting, diff parsing/merging, blame highlighting, diff search, Markdown rendering, and file-tree building) never block staging or UI frames.
- `spawn_oneshot` dispatches CPU-heavy closures onto `GithunkExecutorPool::Compute` with async completion back to the GPUI foreground executor.
- `LatestTaskSlot` coalesces rapid refresh requests so stale results are cancelled before hitting the UI.
- `MutationGate` serializes write operations per `common_dir` to prevent concurrent Git index lock races.
- `CancellationToken` allows background fetches and scans to abort cleanly when tabs close or switch.
- Async results check tab identity, active worktree, and `generation` before committing state updates.
