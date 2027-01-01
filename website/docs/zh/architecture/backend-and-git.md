# 后端契约与 Git 引擎

GitHunk 将 **Git 操作的语义契约** 与 **执行位置及实现方式** 彻底分离，使同一套 `AppShell` 能够透明地对接本地磁盘、SSH 远端主机、浏览器 WebSocket、GitHub/GitLab API 以及纯内存演示仓库。

## 纯契约层（`githunk-backend`）

`githunk-backend` **不包含任何具体仓库实现**，且对 `githunk-platform` **零依赖**：

- 定义 `RepoBackend`、异步读/写/高级/监听 trait、`BackendError`、`BackendRouter`、`AppServices` 与 `snapshot_builder`。
- 从 `githunk-executor` 再导出 `BoxFuture` 与 `AsyncDeliveryRunner`，避免下游 crate 与运行时实现细节耦合。
- 完整兼容 `wasm32-unknown-unknown`。

## 四个对称后端实现

| Crate | Origin | 目标平台 | 职责 |
| --- | --- | --- | --- |
| `githunk-local-backend` | `RepoOrigin::Local` | 原生 | 将 `githunk-git-core` 适配为 `githunk-backend`（`LocalRepoBackend`、`LocalAsyncGitService`、`LocalAsyncActivityBackend`、`LocalFileAsyncPersistenceStore`）。 |
| `githunk-demo-backend` | `RepoOrigin::Demo` | WASM 与测试 | 纯内存演示仓库后端（`DemoRepoBackend`、`DemoAsyncGitService`、`fixtures`），仅允许被 `githunk-web` 与 `[dev-dependencies]` 引入。 |
| `githunk-remote-client` | `RepoOrigin::RemoteSsh` / `RemoteWeb` | 原生与 WASM | 通过 UDS、SSH stdio、桌面 WS 或浏览器 WebSocket RPC 驱动的 `RemoteClient` / `RemoteAsyncGitService`。 |
| `githunk-plugin-forge-vfs` | Forge VFS | 无头 | 基于 GitHub / GitLab API 的免克隆虚拟仓库后端。 |

## 纯 Git 引擎（`githunk-git-core`）

`githunk-git-core` 对 `githunk-backend` **零依赖**，修改上层后端契约不会触发 `gix` 与 `GitCli` 的重编：

- **进程内 `gix`（`=0.91.0`）读取**：提交历史 `rev_walk`、仓库发现、状态与 blob diff 直接在进程内完成，避免滚动或刷新时频繁启动子进程。
- **统一子进程入口（`GitCli`）**：清理可能污染仓库上下文的环境变量、检查退出码并保留 stderr；业务层禁止拼接 shell 命令绕过 `GitCli`。
- **受限模式（`GitCli::restricted()`）**：服务端与不受信任仓库上下文默认启用，禁用 `core.fsmonitor`、`core.hooksPath`、`diff.external`、`uploadpack.packObjectsHook`、`filter.*`、`protocol.ext.allow=never` 以及仓库本地 `.git/config` 中的 `core.sshCommand`、`credential.helper`、`remote.*.uploadpack|receivepack`、`submodule.*.update`。
- **事件驱动文件监听**：基于 `notify` 派发带作用域的事件（`WORKTREE_FILES`、`REFS_OR_HEAD`），UI 线程零轮询。

## 异步调度（`githunk-executor`）

- 提供隔离的 `GithunkExecutor` 线程池（`Interactive`、`RepoLoad`、`BackgroundHistory`、`BackgroundFetch`、`DiffAndMetadata` 与 `Compute`），确保大历史遍历、后台 fetch 以及 CPU 密集型任务（语法高亮、Diff 解析/合并、Blame 高亮、Diff 搜索、Markdown 渲染与文件树构建）不阻塞暂存与界面渲染。
- `spawn_oneshot` 将耗时计算分发至 `GithunkExecutorPool::Compute`，完成后异步回传给 GPUI 前台调度器。
- `LatestTaskSlot` 合并高频刷新请求，丢弃过期任务结果。
- `MutationGate` 按 `common_dir` 串行化写操作，避免并发索引锁冲突。
- `CancellationToken` 在切换或关闭标签时安全取消后台任务。
- 异步结果写回前均校验标签页身份、活动 worktree 与 `generation`。
