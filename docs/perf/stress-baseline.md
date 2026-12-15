# GitHunk Release 性能压测基线报告

> 采集时间：2026-12-16（macOS Apple Silicon, Rust `1.100.0`, `--release` 模式）  
> 复现命令：`./scripts/run-stress-bench.sh` 或  
> `cargo test --release --locked -p githunk-git-core --test stress_bench -- --ignored --nocapture --test-threads=1`

## 1. 压测夹具规格

- **单一大仓库夹具 (`stress_mega_repo_slo_and_memory`)**
  - 提交历史：20,040+ commits（含每 50 提交一次多分支创建与 Merge 提交）
  - 跟踪文件：3,001+ 文件
  - 本地分支：206 个分支（`main` + `feature-000`..`feature-204`）
  - 关联 Worktree：5 个外部 Linked Worktree（共 6 个工作树）
  - 工作区大文件变更：`src/big_5000.rs`（5,000 行，100 个分散变更 Hunk）
- **多仓库工作区夹具 (`stress_multi_repo_sliding_window_and_timeout`)**
  - 10 个独立本地仓库与本地 Bare Remote
  - `repo-00` 注入自定义慢速 `remote.origin.uploadpack`（休眠 15s），验证 3 并发滑动窗口不阻塞其余 9 个快速仓库，且超时后干净杀死子进程树返回 `CliError::TimedOut`

## 2. Release 实测指标与红线对比

| 指标项 | 目标红线 (SLO) | Release 实测 | 结果 |
| --- | --- | --- | --- |
| 大仓库快速首屏快照 (`load_snapshot_fast`) | — | 6.92 ms | 达标 |
| 大仓库首页提交图 (`load_history_first_page`, 200 commits) | — | 5.02 ms | 达标 |
| **大仓库打开到可交互合计** | **< 800 ms** | **11.94 ms** | **通过（67x 余量）** |
| 大仓库全量快照（并行 `refs` + `status` + `worktrees` + `stashes`） | < 800 ms | 198.87 ms | 通过 |
| **5,000 行 Diff + Hunk 解析 + 局部 Patch 构造（100 Hunks）** | **< 150 ms** | **1.68 ms** | **通过（89x 余量）** |
| 10 仓库滑动窗口并发上限（含 1 个 15s 慢源，2s 超时） | 并发 <= 3，9 快 1 超时 | `peak=3`, `9 ok / 1 timeout`, `2.03 s` | **通过** |
| 3 轮 Park/Unpark + `evict_cached_repo` 峰值内存 (`peak memory footprint`) | 无持续泄漏 | 111.0 MiB（测试进程峰值） | **通过** |

## 3. 热点分布与架构结论

在 `load_snapshot_with_parents_with_timings` 的全量扫描拆分中，Top 3 耗时阶段如下：

1. **`worktrees`（193 ms）**：对 5 个关联 Linked Worktree（每个含 3,000+ 文件）执行状态扫描；已在 `std::thread::scope` 中与主工作区 `status` 并发执行，避免了串行叠加。
2. **`status`（125 ms）**：主工作区 3,001+ 跟踪文件的 `list_changes_smart` 扫描，完全隐藏在 `worktrees` 并行窗口内。
3. **`refs`（5 ms）**：206 个分支引用读取与缓存，开销极低。

> 说明：打开仓库的交互首屏路径采用两阶段加载（`load_snapshot_fast` + `load_history_first_page_fast`），耗时仅 **11.94 ms**；全量工作树与 Linked Worktree 扫描在后台并行完成（198.87 ms），不阻塞首帧渲染与提交图交互。
