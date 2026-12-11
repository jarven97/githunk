# 大仓库并发调度与资源治理演进方案

## 1. 背景与现状

### 1.1 本次修复的问题（macOS GCD `SIGCHLD` 阻塞）

- **现象**：在 macOS 上通过 `cargo run` 启动 GitHunk 并执行 Pull 时，`git pull` → `git fetch` → `git-remote-https` → `git-credential-manager get` 在运行完 `git version` 后永久挂起，直到 60s 静默超时被强杀。
- **根因**：`gpui-kit`（`gpui-fast-apple`）的 `cx.background_executor().spawn(...)` 底层使用 macOS GCD 全局队列（`dispatch_get_global_queue`）。GCD 工作线程默认阻塞 `SIGCHLD`（实测 `pthread_sigmask = 0xfbfee027`，`SIGCHLD` 位 `0x00080000` 为 1）。子进程通过 `posix_spawnp` 继承了该信号掩码，导致 GCM（.NET 10）在 `Process.WaitForExit()` 中永远收不到 `git version` 的 `SIGCHLD` 退出通知。
- **当前修复**：在 `main()` 主线程（信号掩码 `0x00000000`）调用 `githunk_git_core::init_process_spawner()` 启动专用派发线程 `githunk-process-spawner`，并将 `GitCli` 与 `capture_login_shell_environment` 的所有 `Command::spawn()` 路由到该线程执行（零 `unsafe`，满足工作区 `unsafe_code = "forbid"`）。

### 1.2 多开大仓库场景下仍存在的架构瓶颈

当前方案已彻底解决 GCM 卡死问题，但当同时打开大量超大仓库时，把重 IO/CPU 的 Git/gix 任务直接放在 GPUI `background_executor` 上仍会面临以下问题：

1. **与 UI 后台任务争抢 GCD 队列**：大仓库的 `load_snapshot`、历史遍历、大文件 diff 等同步阻塞任务会挤占 GPUI 的后台异步执行器（影响语法高亮、文件树构建、定时器回调响应）。
2. **缺少并发上限与优先级隔离**：多标签恢复、watcher 触发刷新或快速切换 commit 时，后台扫描任务可能与用户主动发起的 Pull/Push/Commit 争抢磁盘与 CPU。
3. **缺少同槽位去重覆盖**：连续点击不同 commit 或文件查看 diff 时，排队中尚未执行的旧请求仍会消耗 worker 算力。
4. **多开大仓库的资源驻留**：长期打开十余个大仓库时，每个标签的快照缓存、FSEvents watcher 和文件描述符（FD）不会自动回收，容易导致内存上涨或触及 `RLIMIT_NOFILE`。

---

## 2. 后续分阶段演进路线

参考 GitComet 的 `gitcomet-state` 分层架构，按大仓库体感收益从高到低拆分为三个阶段落地。

### P0：自建分池 `GitExecutor` + `LatestTaskSlot`（最高优先级）

**目标**：将所有 Git CLI / `gix` 同步重任务从 GPUI `background_executor` 迁出，彻底隔离 UI 调度与 Git IO，并为高频切换提供队列级覆盖合并。

- **设计要点**：
  1. 在 `crates/git_core`（或独立轻量模块）中提供 `GitExecutor`，在 `main()` 主线程初始化，所有 worker 均由 `std::thread::Builder` 从主线程派生（天然拥有干净信号掩码，后续任意子进程均安全，也可逐步取代单独的 `githunk-process-spawner`）。
  2. **分池与并发上限**：
     - `interactive` 池（1–2 线程）：用户主动触发的 Pull / Push / Commit / Stage / Checkout / Rebase，保证低延迟优先响应。
     - `repo_load` 池（1–2 线程）：仓库打开、全量快照刷新、提交历史加载，防止多开大仓库把磁盘 IO 打满。
     - `diff_and_metadata` 池（2–4 线程，按 CPU 核数 `clamp(2, 4)`）：单文件 diff、commit 文件列表、blame、远端探测。
  3. **Worker 容错**：每个 worker 循环使用 `std::panic::catch_unwind` 保护，避免单个异常任务导致线程池永久缩容。
  4. **同槽位覆盖合并（`LatestTaskSlot` / `spawn_latest`）**：
     - 为「当前选中文件 diff」「当前选中 commit 文件列表」「工作区刷新」维护独立的 `LatestTaskSlot`。
     - 新请求到达时，若槽位中已有尚未执行的旧任务，直接替换闭包，不占用新的 worker 调度。
  5. **异步桥接**：对外暴露返回 `futures::channel::oneshot::Receiver<T>` 的提交方法，使 `crates/app` 现有的 `cx.spawn(async move { ... }.await)` 结构几乎零改动即可接入。
- **验收标准**：
  - `crates/app/src/app/{git_ops,snapshot,history,diff_trees}.rs` 中所有 `git` / `gix` 调用均不再直接运行在 `cx.background_executor()` 上。
  - 连续快速切换 50 次 commit/文件时，仅执行最后一次有效 diff，UI 滚动和点击无明显掉帧。
  - 单元测试覆盖：`LatestTaskSlot` 覆盖行为、worker panic 恢复、主线程初始化后子进程信号掩码干净。

### P1：非活跃大仓库资源预算（MRU `park`）与 FD 提额

**目标**：支持同时保留大量大仓库标签页，而不造成内存无限增长或文件描述符耗尽。

- **设计要点**：
  1. **启动时提额 `RLIMIT_NOFILE`**：参考 GitComet `ensure_file_descriptor_headroom`，在启动阶段将进程软限制提升至合理上限（避免大仓库多开或 `gix` packfile 映射时触发 `EMFILE`）。
  2. **MRU 活跃仓库预算**：
     - 保留「当前活跃标签 + 最近使用的 N（建议 2–3）个非活跃标签」的完整内存快照、diff 缓存和文件系统 watcher。
     - 超出预算且当前无在途操作（`busy.is_none()`、无未提交编辑会话）的标签自动进入 `parked` 状态：停止 watcher、释放大体积 `CommitHistory` / `diff_states` 缓存，仅保留标签元信息。
     - 用户切回该标签时再通过 `repo_load` 池按需恢复。
- **验收标准**：
  - 打开 15+ 个大仓库并来回切换后，常驻 RSS 内存与打开 FD 数量稳定在常数级（与活跃 + 温热仓库数成正比，而非总标签数）。

### P2：仓库级写门控与统一取消令牌

**目标**：消除同仓库并发锁冲突，并让长耗时操作在切换仓库或关闭标签时可立即中止。

- **设计要点**：
  1. **按 `common_dir` 的仓库读写门控（`MutationGate`）**：
     - 同一物理仓库（含 linked worktree）通过 canonicalized `common_dir` 共享一把 `RwLock`。
     - 写操作（stage / commit / checkout / pull / stash / rebase）持写锁，只读扫描持读锁，降低 `.git/index.lock` 竞争失败率。
  2. **统一 `CancellationToken`**：
     - 贯穿 `GitCli::output_unchecked` 与长耗时 `gix` 遍历；当标签关闭、工作区切换或新刷新覆盖旧刷新时触发取消，立即终止对应子进程树并释放 worker 线程。
- **验收标准**：
  - 高频自动刷新 + 连续 stage/commit 压测下无 `.git/index.lock` 竞态报错。
  - 切换或关闭正在执行大历史扫描/网络拉取的标签时，后台进程在 500ms 内退出并释放资源。
