# GitHunk GitHub 风格多维度活跃度统计与本地 Code Review 复盘设计文档

> 文档版本：v1.1  
> 基准日期：2026-12-06  
> 适用范围：`githunk-git-core`、`githunk-review-ledger`（新增纯 Rust crate）、`githunk-activity`（新增 feature crate）、`githunk`（主应用）  
> 规范依据：`AGENTS.md`、`.agents/skills/gpui-kit/references/coding-guides.md`、`.agents/skills/gpui-kit-design-guides/references/design-guides.md`

---

## 一、目标与已确认的产品决策

### 1.1 目标

在 GitHunk 桌面端内构建一体化的 **代码活跃度洞察 + 本地 Code Review 审阅流 + 月度人员复盘报表** 体系：

1. **多维度 GitHub 风格活跃度统计**：完整覆盖 **当前应用的所有仓库**、**单仓库**、**作者** 三个核心维度及其正交交叉筛选，支持提交数与代码增删行数（`+/-`）全量统计与离线持久化增量缓存。
2. **高频本地 Code Review 提效**：面向「本地拉分支、看提交做 Review」的日常工作流，在仓库工作区提供增量审阅书签、Diff 原生行级批注、一键复制 Markdown 审阅意见与本地审阅台账持久化。
3. **月底人员产出与 Review 统计闭环**：在 `Activity` 内融合「月度报表」视角，基于同一套作者身份归一化规则，一键汇总当月每位成员的产出与 Review 情况并导出 Markdown / CSV 月报。

### 1.2 核心架构原则：「执行分离，统计融合」

- **写（Review 执行流）独立落在仓库工作区**：审阅动作（看 Commit Graph、选 `A→B` 对比、标已读、行级批注、记结论、推进分支书签）紧贴代码 Diff，不侵入只读的 `Activity` 标签页。
- **读（月底产出 + Review 统计）融入 `Activity`**：共用多仓库 `common_dir` 去重、代码行数缓存与 4 层作者邮箱别名归一化底座，避免两套人员口径对不上账。
- **远程平台 Review 同步仅留架构占位**：通过统一数据源接口 `ReviewRecordSource` 与 `ReviewSource::Remote` 预留 GitHub / GitLab 等扩展缝隙，本期不实现远程网络请求与远端配置界面。

### 1.3 已确认的关键产品决策

| 决策项 | 最终方案 | 说明 |
| --- | --- | --- |
| **默认分支统计范围** | **全部本地分支 + `HEAD`** | 涵盖未合并的本地 feature 分支；口径菜单支持随时切换为 `仅当前 HEAD` 或 `全部分支（含远程）`，单仓库模式额外支持指定单个本地分支 |
| **Merge 提交口径** | **默认排除 Merge 提交** | 扫描阶段保留 `is_merge` 标记，在内存中 0ms 切换包含/排除；包含 Merge 时不重复累计合并分支的代码行数 |
| **代码增删行数（`+/-`）** | **全量支持** | 采用「Phase A 头扫 + Phase B `--numstat` 增量扫描 + 按 Commit OID 持久化本地二进制缓存」，冷启动首屏不阻塞、热启动秒开 |
| **作者身份合并体系** | **4 层叠加 + 设置页自定义邮箱别名分组** | Git `.mailmap` 自动规范化 + 设置页「自定义邮箱别名分组」+ 自动聚合全局/各仓库本地 `git config user.email` 为「我」+ 作者列表临时多选合并；同时作用于产出统计与 Review 统计 |
| **Code Review 数据源** | **本地审阅台账（完整实现）+ 远程平台（预留占位）** | 围绕本地拉分支/看提交的 Review 场景持久化审阅记录；通过 `ReviewRecordSource` trait 预留远程 PR/MR 同步接口，本期不实现远程功能 |
| **月底人员统计与导出** | **融合为 `Activity` 的「月度报表」视角** | 按自然月（`< 上月` / `下月 >`）汇总每人产出 + 被审/审阅情况，支持大提交预警（默认 `>500` 行）及一键导出 Markdown / UTF-8 BOM CSV |

### 1.4 仓库硬性约束

- **Workspace 依赖方向**：
  - `githunk -> githunk-activity -> { githunk-git-core, githunk-review-ledger, githunk-logger }`
  - `githunk -> githunk-review-ledger`
  - `githunk-git-core -> { githunk-review-model, githunk-logger }`
  - 禁止把任何 GPUI 类型放入 `githunk-git-core`、`githunk-review-model`、`githunk-review-ledger`、`githunk-logger`。
- **单一 UI 依赖**：仅通过 `gpui-kit`（workspace 锁定 `=0.12.0`）使用 GPUI 与组件，不新增直接 `gpui` 依赖，禁止 `unsafe` 代码。
- **主题与缩放**：应用 UI 禁止硬编码 hex / `rgb` / `hsla`，全部使用 `cx.theme()` 语义 token 与 `rem` 尺寸体系；自定义测量缓存必须将 `window.rem_size()` 纳入失效键。
- **Worktree 与仓库隔离**：以 `RepoContext::common_dir` 唯一标识仓库，Linked Worktree 绝不重复统计；所有后台扫描均带 generation 代次校验，防止过期异步结果覆写新状态。
- **平台路径**：设置、缓存与审阅台账遵循 macOS `~/Library/Application Support/dev.GitHunk.GitHunk`、Windows `%APPDATA%/GitHunk`（Linux 暂不支持）。
- **国际化**：全部用户可见文案使用 `t!`，并保持 `crates/app/locales/en.yml` 与 `crates/app/locales/zh-CN.yml` key 完全一致。

---

## 二、产品入口与窗口壳层集成

### 2.1 统计中心承载形态：应用级工具标签页 `AppTabId::Activity`

复用 `crates/app/src/app/types.rs` 与 `crates/app/src/app/tabs.rs` 中已有的工具标签页模型（与 `AppTabId::Welcome`、`AppTabId::Settings` 一致）：

- 在 `AppTabId` 新增 `Activity` 变体（`key() = u64::MAX - 2`），不计入 `RecentRepositories` 持久化。
- 通过 `open_tool_tab(AppTabId::Activity, cx)` 打开或激活，自动记录 `tool_return_tabs`，关闭标签页时直接返回来源仓库标签页。
- **不改动现有三列仓库工作区**：不侵入 `WorkspaceDock`（Sidebar / Commit Graph / Inspector），不引入额外的 Changes/History 模式切换。
- 底部日志/终端面板（`BottomPanelState`）在 Activity 标签页下保持与其他工具页一致的兼容展示行为。

### 2.2 全应用上下文感知入口矩阵

| 场景类别 | 入口位置 | 控件与快捷键 | 触发行为 |
| --- | --- | --- | --- |
| **统计洞察** | **顶部 `TitleBar` 右侧**（`crates/app/src/app/render.rs`，设置按钮左侧） | `IconName::Activity` 按钮，`Cmd+Shift+A` / `Ctrl+Shift+A` | 首次打开：若当前在仓库标签页，默认进入 `Repository(common_dir)`，否则进入 `AllRepositories`；同会话内恢复上次视角 |
| **统计洞察** | **提交图谱右键菜单 / 提交详情** | `PopupMenuItem`：「查看此作者活跃度」 | 打开 `Activity` 的 `Author` 维度并预选该提交作者（命中别名组则选中该组） |
| **统计洞察** | **欢迎页**（`crates/app/src/ui/welcome.rs`） | 「最近仓库」标题行右侧次级按钮（最近仓库 ≥ 1 时显示） | 打开 `Activity` 的 `AllRepositories` 维度 |
| **本地审阅** | **Sidebar 本地/远程分支右键菜单** | 「增量审阅（自上次已审起）」/「相对基准分支审阅…」 | 计算 `last_reviewed_oid → branch_tip`（或 `merge-base → branch_tip`）并打开 `A→B` Comparison 视图进入审阅 |
| **本地审阅** | **Commit Detail / Comparison Inspector** | 顶部审阅状态条 + 底部审阅结论与导出栏 | 在单提交或 `A→B` 双提交对比中记录已看文件、汇总批注、一键复制 Markdown 意见并保存至本地审阅台账 |
| **本地审阅** | **Diff Viewer 代码行** | 复用 GPUI Kit `Diff::on_add_annotation` 悬浮 `+` 按钮 | 点击单行或拖选多行后在代码行下方内联添加/编辑审阅批注 |

---

## 三、信息架构与交互规范（活跃度总览）

### 3.1 `AppTabId::Activity` 页面总体布局

遵循 `crates/app/src/ui/settings.rs` 的「左侧上下文导航栏 + 右侧主内容画布」架构（Design Guides *sidebar workspace*），左侧顶部分为「活跃度洞察（3 维度）」与「团队复盘（月度报表）」两组：

```text
┌────────────────────────────────────────────────────────────────────────────────────────┐
│ TitleBar: [githunk] [gpui-kit] [活跃度 ×]                                [+] | [📈] [⚙] │
├──────────────────────┬─────────────────────────────────────────────────────────────────┤
│ 左侧导航与对象栏      │ 右侧主画布 (flex_1, min_w_0, overflow_y_scrollbar)              │
│ w(rems(15.5))        │ 内容区居中 max_w(rems(74.0)), px_6, py_5, gap_5                  │
│ bg(colors.sidebar)   │                                                                 │
│ border_r_1           │ ┌─ Band 1: 范围标题 & 筛选控制栏 ─────────────────────────────┐ │
│                      │ │ 全部仓库 · 12 个仓库   [最近12个月 ▾] [交叉筛选 ▾] [⚙] [↻]  │ │
│ 活跃度洞察            │ └─────────────────────────────────────────────────────────────┘ │
│  [ 所有仓库 ]        │                                                                 │
│  [ 仓库     ]        │ ┌─ Band 2: 核心指标条 (KPI Strip，细竖线分隔，无嵌套卡片) ────┐ │
│  [ 作者     ]        │ │ 提交 1,284 | 代码 +48.2k/-19.1k | 活跃 214天 | 连续 12天 | 最长 31天 │ │
│ 团队复盘              │ └─────────────────────────────────────────────────────────────┘ │
│  [ 月度报表 ]        │                                                                 │
│ ──────────────────── │ ┌─ Band 3: GitHub 风格 53×7 贡献热力图 ───────────────────────┐ │
│ 上下文对象面板        │ │ 最近 12 个月 · 1,284 次提交  [提交数|代码行]   少 □□□□□ 多  │ │
│                      │ │     12月  1月  2月  3月  4月  5月  6月  7月  8月  9月 ...   │ │
│ • 所有仓库模式:      │ │ 一  ■ □ ■ ■ ■ □ ■ ■ ■ ■ □ ■ ...                             │ │
│   [全部(12)|已开(3)] │ │ 三  □ ■ ■ □ ■ ■ ■ □ ■ ■ ■ ■ ...  (单浮层无闪烁悬停提示，     │ │
│   🔍 筛选仓库…       │ │ 五  ■ ■ □ ■ ■ ■ □ ■ □ ■ ■ □ ...   点击锁定当日，方向键导航)  │ │
│   ☑ githunk     412  │ └─────────────────────────────────────────────────────────────┘ │
│   ☑ gpui-kit    320  │                                                                 │
│   ⚠ old-repo   缺失  │ ┌─ Band 4: 多维下钻 (宽屏左右双列，窄屏单列堆叠) ─────────────┐ │
│                      │ │ [左侧: 维度排行列表]          │ [右侧: 趋势与节奏图]        │ │
│ • 仓库模式:          │ │ 排序: [提交数 ▾]              │ [月度 | 星期 | 时段]        │ │
│   🔍 搜索仓库…       │ │ githunk  ████ 412  +18k/-6k  │  GPUI Kit AreaChart /       │ │
│   已打开 / 最近仓库  │ │ gpui-kit ███  320  +12k/-4k  │  BarChart (原生十字线+提示) │ │
│                      │ │ api-srv  ██   188   +6k/-3k  │                             │ │
│ • 作者模式:          │ └───────────────────────────────┴─────────────────────────────┘ │
│   [✦ 我 (3 个邮箱)]  │                                                                 │
│   🔍 搜索作者…       │ ┌─ Band 5: 单日提交明细 (点击热力图格子展开/联动) ────────────┐ │
│   ☑ Jarven      820  │ │ 2026-12-06 · 9 次提交 · +420 / -135 行          [清除日期]  │ │
│   [合并为别名分组…]  │ │ ▸ githunk (5)                                               │ │
│                      │ │   a1b2c3d  feat: add heatmap   Jarven  +180/-24  16:42  →   │ │
│ • 月度报表模式:      │ │   (点击行直接打开仓库标签页并在 Commit Graph 中定位该提交)  │ │
│   月份快速切换列表   │ └─────────────────────────────────────────────────────────────┘ │
│   + 仓库勾选过滤     │   *(切换到「月度报表」时右侧切换为第七章的团队月度矩阵视图)*      │
└──────────────────────┴─────────────────────────────────────────────────────────────────┘
```

#### 窗口尺寸自适应策略（最小尺寸 `960×640`）
- **左侧导航栏**：默认 `rems(15.5)`，最小 `rems(13.5)`，保持列表项标题截断 + Tooltip 完整路径。
- **热力图格子**：根据容器实测可用宽度在 `[rem_px(0.625), rem_px(0.875)]`（16px 基准下约 `10px ~ 14px`）弹性计算 cell 边长；当容器窄于 53 列最小宽度时，仅热力图区域内部启用水平滚动，避免挤压或撑破整页布局。
- **Band 4 双列断点**：主画布内容宽度 `>= rems(56.0)` 时左右双列（左 52% 排行表 / 右 48% 图表）；低于断点时平滑折行为上下单列。

---

### 3.2 四大视图与正交交叉筛选矩阵

| 一级视图 | 左侧上下文面板 | Band 1 顶栏交叉筛选 | 主内容与下钻行为 |
| --- | --- | --- | --- |
| **所有仓库 (`AllRepositories`)** | 分段切换：`全部已知仓库 (N)` / `仅已打开 (M)`；搜索框；可勾选仓库清单（缺失仓库弱化标注） | 时间范围 + 作者多选 `Combobox`（含一键「我」） | 全应用热力图 + **仓库活跃度排行**（单击下钻至该仓库维度；右键打开标签页/复制路径）+ 趋势/节奏图 + 单日明细 |
| **仓库 (`Repository`)** | 搜索框；分组仓库列表（「已打开标签页」置顶，「最近仓库」在后） | 时间范围 + 分支范围 `Select` + 作者多选 `Combobox` + `在标签页中打开` 按钮 | 单仓库热力图 + **仓库作者排行**（单击在当前仓库交叉筛选该作者；双击/右键跳作者全局维度或在图谱筛选）+ 趋势/节奏图 + 单日明细 |
| **作者 (`Author`)** | 置顶「我」快捷按钮；搜索框；多选作者列表；选中 ≥2 项时底部显示 `合并为别名分组…` | 时间范围 + 仓库多选 `Combobox`（默认全部仓库） | 作者跨仓库热力图 + **参与仓库分布**（单击交叉筛选该作者×该仓库；双击/右键跳仓库维度）+ 趋势/节奏图 + 单日明细 |
| **月度报表 (`MonthlyReport`)** | 最近 12 个自然月快速列表 + 可勾选仓库范围 | `< 上月` / `2026 年 11 月` / `下月 >` + 仓库范围 + `导出…` (`Markdown` / `CSV`) | 团队月度 KPI 总览 + **人员产出与 Review 矩阵表** + 点击单人展开产出/被审/审阅 3-Tab 明细（详见第七章） |

---

### 3.3 活跃度总览五段式内容区细则

#### Band 1：标题与筛选控制栏
- **左侧**：当前主体标题（如 `全部仓库` / `githunk` / `Jarven`）+ 精简副信息（如 `12 个仓库`、`本地分支 + HEAD`、`合并 3 个邮箱`）。
- **右侧控制组**（统一 `Size::Small` 紧凑密度，共享同一水平中心线）：
  1. **时间范围 `Select`**：
     - `最近 12 个月`（默认，滚动 365 天）
     - `本月 (YYYY-MM)` / `上月 (YYYY-MM)`（快捷自然月，与月度报表对齐）
     - 动态自然年：`2026`、`2025`、`2024`…（根据最早提交年份自动生成）
     - 短周期：`近 90 天`、`近 30 天`
  2. **正交交叉筛选 `Combobox`**（复用 `crates/app/src/ui/commit_graph/author_filter.rs` 的 `ComboboxState<SearchableVec<...>>` 多选模式，含页脚 `清除筛选`）。
  3. **统计口径 `Popover`**（`IconName::SlidersHorizontal`，打开态保持 `selected(true)`）：
     - 分支范围：`全部本地分支 + HEAD`（默认） / `仅当前 HEAD` / `全部分支（含远程）`
     - `Switch`：包含 Merge 提交（默认 `false`）
     - `Switch`：使用 `.mailmap` 规范化作者（默认 `true`）
     - 时间基准：`作者时间`（默认） / `提交者时间`
     - 周起始日：`周日`（默认） / `周一`
     - 底部入口：`作者邮箱别名分组…`（跳至设置页「活跃度」分区）
  4. **刷新按钮**（`IconName::RefreshCw`）：失效当前范围 `refs_fingerprint` 并后台重扫，扫描期间保留旧画面不闪烁。

#### Band 2：核心指标条（KPI Strip）
单一水平带，内部用 1px `colors.border` 竖线分隔 6 个指标单元（不嵌套卡片），数值使用等宽字体：

1. **总提交数**：主数值（如 `1,284`）+ 辅注（`日均 3.5`）。
2. **代码变更**：`+48,210`（`colors.success`）/ `-19,140`（`colors.danger`），悬停显示净增行与涉及文件数；Phase B 行数扫描未完成时显示轻量 `Skeleton` + 完成比例（如 `8/12`）。
3. **活跃天数**：`214 天` + 占比（`58.6%`，基于周期内已过去天数）。
4. **当前连续**：`12 天` + 状态（`今日活跃` / `待今日延续`）。
5. **最长连续**：`31 天`（悬停 Tooltip 显示精确起止日期）。
6. **峰值单日**：`28 次` + 日期（`2026-12-06`），`Button::ghost()`，点击直接选中该日并定位 Band 5 明细。

#### Band 3：GitHub 风格贡献热力图（详见第四章）
- 左侧摘要：`最近 12 个月 · 1,284 次提交`（或代码行模式显示 `+48,210 / -19,140 行`）；锁定单日时显示可关闭胶囊 `2026-12-06 ×`。
- 右侧控制：`TabBar::segmented().small()` 切换 `提交数` / `代码行` + 图例 `少 [L0][L1][L2][L3][L4] 多`（悬停展示各档阈值）。

#### Band 4：多维下钻（排行表 + 趋势节奏图）
- **左侧维度排行列表**：排序 `Select`（`按提交数` / `按新增行` / `按变更总行` / `按活跃天数`）；固定对齐列道（名称 | 占比条 | 提交数 | `+增 / -删` | 活跃天数）；超 10 条使用 `v_virtual_list`；稳定领域 `ElementId`。
- **右侧趋势与节奏图**：`TabBar::segmented().small()` 切换：
  1. **月度趋势**：`gpui_kit::component::chart::AreaChart`（提交数单曲线 / 代码行 `+增`/`-删` 双曲线；短于 4 个月周期自动按周/按日分桶）。
  2. **星期分布**：`gpui_kit::component::chart::BarChart`（周一 ~ 周日 7 柱）。
  3. **时段分布**：`gpui_kit::component::chart::BarChart`（`00` ~ `23` 共 24 柱）。

#### Band 5：单日提交明细与 Commit Graph 双向联动
- 未选日期时显示轻量引导 + `查看最近活跃日` 快捷按钮；选中日期后显示 `YYYY-MM-DD · N 次提交 · +add / -del 行` 与按仓库分组的提交列表（条目 > 30 用 `v_virtual_list`）。
- **单击提交行**：调用 `ActivityHost::on_reveal_commit(repo_work_dir, oid)`，自动打开/激活仓库标签页并复用 `reveal_sidebar_commit` / `pending_reveal` 在 Commit Graph 中精准定位该提交。
- **右键提交行**：`在提交图谱中定位` / `复制完整 SHA` / `查看此作者活跃度`。

### 3.4 键盘导航、无障碍与全状态矩阵

- **键盘路径**：全局 `Cmd+Shift+A` / `Ctrl+Shift+A` 打开 Activity；`Cmd+R` 刷新；热力图在 `key_context("ActivityHeatmap")` 下支持 `ArrowLeft/Right`（±7 天）、`ArrowUp/Down`（±1 天）、`Home/End`、`Enter/Space` 选日、`Escape` 清除日期；`Tab` 按视觉顺序流转。
- **全状态表现**：
  - 首次冷扫描：Phase A 完成后立即绘制热力图与提交 KPI，Phase B 期间仅代码量列/KPI 显示局部加载态；
  - 缓存命中 / 切换筛选：内存 `<5ms` 即时渲染，无骨架屏闪烁；
  - 无仓库：`Empty` + `打开仓库` 引导按钮；
  - 筛选 0 结果：热力图保留空格网格防止跳动，明细区展示 `Empty` + `重置筛选`；
  - 空仓库（无 HEAD / 0 提交）：正常计 0，不报错；
  - 磁盘缺失或权限异常仓库：左侧置灰并标状态，跳过汇总，顶部非阻断弱提示。

---

## 四、GitHub 风格贡献热力图实现规范

### 4.1 自定义 GPUI `Element` 设计

参照 `crates/app/src/ui/commit_graph/paint.rs`，以单个自定义 GPUI `Element`（`ActivityHeatmap`）替代 371 个独立 `div()`：
- 单帧 `paint` 批量绘制 ~371 个物理像素对齐圆角矩形（`paint_quad`）+ 月份/星期标签（`ShapedLine`），渲染耗时 `<0.2ms`。
- 内部维护 `hovered_cell: Option<NaiveDate>`，通过单一 `deferred` 浮层原位更新位置与内容，消除相邻格子移动时的闪烁。
- 所有度量与文本缓存绑定 `window.rem_size()`，应用缩放时自动重算。

### 4.2 日历网格与边界规则

- 全部时间戳经 `chrono::Local.timestamp_opt(ts, 0)` 转本地 `NaiveDate` 与本地小时 `0..23`；日历步进一律用 `NaiveDate::succ_opt()` / `pred_opt()`（杜绝 `+86400s` DST 错位）。
- 网格对齐：
  - `最近 12 个月`：`end = today`，`start = today - 364 days`，`grid_start` 退至最近周起始日，形成 52–53 列；范围外标为 `OutOfRange` 不绘制。
  - `自然年 (YYYY)`：`YYYY-01-01 ..= YYYY-12-31`，当年晚于 `today` 的格子标为 `Future` 淡化占位，不计入活跃率分母。
  - `自然月` / `近 30/90 天`：生成对应周数网格，格子边长在 `[min_cell, max_cell]` 内弹性适配。
- 月份标签防碰撞：仅在每月 1 日所在列顶部绘制，首列距下一月标签 `< 3` 列时跳过首列残周标签。

### 4.3 自适应 5 级分档与语义主题配色

- **5 级分档**：
  - `value == 0` → `L0`；
  - 提交数模式下非零最大日 `<= 4` → 线性映射 `1..=4`；
  - 其余场景（高频提交数或代码增删行数）→ 按非零样本四分位数 `P25 / P50 / P75` 划档 `L1..L4`，避免单日大导入压扁正常活跃日。
- **语义主题配色（零硬编码色值，适配全量 30+ 内置主题）**：
  - `L0`：`colors.muted`（暗色主题下若与背景过近则用 `colors.background.blend(colors.foreground.opacity(0.07))`）+ `colors.border.opacity(0.45)` 1px 描边；
  - `L1..L4`：以 `colors.success` 按明暗模式感知透明度混入 `colors.background`（浅色 `0.24 / 0.48 / 0.72 / 1.00`，深色 `0.22 / 0.44 / 0.70 / 0.96`）；
  - 悬停态描边 `colors.foreground.opacity(0.65)`，选中与键盘焦点外框 `2px` `colors.ring`。

---

## 五、作者身份归一化与「自定义邮箱别名分组」设计

### 5.1 四层身份解析管线（产出与 Review 共享同一标准）

```mermaid
flowchart TD
  A["原始身份 (name, email)<br/>来自 Git 提交 / 本地审阅记录 / 未来远程 PR"] --> B["Layer 1: Git --use-mailmap 规范化 (默认开启)"]
  B --> C["Layer 2: 基础归一化 Key<br/>email:{trim+lower} 或 name:{trim+lower}"]
  C --> D{"Layer 3: 命中 AppSettings.activity.author_alias_groups?"}
  D -- 是 --> E["归并至 alias:{group.id}<br/>展示名 = group.display_name"]
  D -- 否 --> F["保留原 raw_identity<br/>展示名 = 最近/最高频非空名"]
  E --> G["Layer 4: 「我」自动集合 & 运行时多选合并"]
  F --> G
```

关键规则：
1. **「我 (Me)」自动聚合**：读取全局 `git config user.email` + 所有已扫描仓库本地 `.git/config` 的 `user.email` 组成 `self_emails`；若其中任一邮箱归属某自定义别名分组，则整组自动归入「我」。
2. **冲突优先规则**：同一邮箱出现在多个别名分组时，**先定义者生效**；后续分组中重复出现的邮箱在设置页内联显示 `colors.warning` 提示（`Role::Alert`）。
3. **运行时多选固化**：在 Activity 作者列表勾选 `>= 2` 个身份时，底部出现 `合并为别名分组…` 按钮，确认后直接写入 `settings.json` 并立即生效（0ms 内存重算）。
4. **审阅数据同口径归并**：`ReviewRecord` 中的 `reviewer`、`reviewees` 与 `ReviewComment.target_author` 全部经同一管线映射为 `CanonicalAuthorId`，保证月底统计时每个成员的代码产出、被审阅情况、审阅他人次数严格对齐到同一行。

### 5.2 设置页「活跃度」分区（`crates/app/src/ui/settings.rs`）

在设置页左侧导航栏新增第二项 **`活跃度`**（与现有 `通用` 并列）：
1. **默认统计口径**：分支范围、包含 Merge、使用 `.mailmap`、周起始日、时间基准、大提交行数预警阈值（默认 `500` 行）。
2. **作者邮箱别名分组**：动态行表单（样式对齐现有 `BranchGroupingRule` / `CustomCommand`）：
   - `显示名称` `Input`
   - `关联邮箱` `Input`（支持逗号/分号/空白分隔，下方实时以 `Tag` 预览已解析邮箱；右侧提供「从已知作者添加」`DropdownMenu` 避免手打长 noreply 邮箱）
   - 内联重复/格式校验告警 + `删除分组` 按钮
   - 底部 `添加别名分组` 按钮。
3. **本地缓存与台账管理**：显示行数缓存大小与提交数、本地审阅记录条数；提供 `清除活跃度缓存` 按钮（仅清可重建的 OID 行数缓存，**绝不误删本地审阅台账**）。

---

## 六、本地 Code Review 工作流与审阅台账设计（含远程扩展占位）

本章节针对 **「本地拉分支、看提交做 Review」** 的高频工作流设计，完全落在现有仓库工作区中，与 `Activity` 统计通过统一的 `ReviewRecord` 模型解耦衔接。

### 6.1 三种高频本地审阅入口

#### 入口 1：分支「增量审阅书签」（高频拉分支 CR 核心提效）
在 Sidebar 的 `Local` 与 `Remote` 分支右键菜单（`crates/app/src/ui/sidebar/menu.rs`）新增两项命令：
- **`增量审阅`（针对已追踪或未追踪分支）**：
  - **已存在该分支的审阅书签 (`last_reviewed_oid`)**：
    1. 校验 `last_reviewed_oid` 是否仍为 `branch_tip` 的祖先（`git merge-base --is-ancestor`）；
    2. 若已是祖先且两者相同 → 提示「该分支自上次审阅后暂无新提交」（仍允许点击重新审阅相对基准分支）；
    3. 若已是祖先且有新提交 → **自动打开 `Comparison::Commits(last_reviewed_oid → branch_tip)` 对比视图**，仅审阅新增改动！
    4. **Rebase / Force-Push 容错**：若分支历史已重写导致 `last_reviewed_oid` 不再是祖先或对象已不存在，自动降级为 `merge-base(default_base, branch_tip) → branch_tip`，并在 Comparison 顶部显示轻量提示「分支历史已重写，已回退为完整范围对比」。
  - **首次审阅该分支（无书签）**：
    - 自动探测基准分支（优先仓库默认分支 `main` / `master` / `develop` 或上次为该仓库选定的基准分支），执行 `git merge-base <base> <branch_tip>`，打开 `merge_base → branch_tip` 的 `A→B` 对比视图，还原完整 PR Diff 体验。
- **`设为审阅基准分支`** / **`清除分支审阅书签`**：便于多主干仓库灵活指定基准分支。
- **轻量未审标记**：仅对**曾经审阅过（存在书签）**的分支，若 `branch_tip != last_reviewed_oid`，在 Sidebar 该分支行右侧显示极克制的未审计数小标（如 `+3`），未追踪分支保持零噪音。

#### 入口 2：双提交 `A→B` 对比审阅（Comparison Inspector）
复用 `crates/app/src/ui/commit_detail/comparison.rs` 既有的双提交对比能力：用户手动在 Commit Graph 选中任意 `A → B` 后，右侧 Comparison 面板顶部直接具备「开始/继续审阅此范围」状态条，可添加批注、记录结论并保存台账。

#### 入口 3：单提交审阅（Commit Detail Inspector）
在 Commit Graph 选中单个提交时，右侧 Commit Detail 面板顶部显示该提交的审阅状态（`未审` / `审阅中` / `已通过` / `需修改`），可直接对单次提交进行批注与记录结论。

---

### 6.2 沉浸式 Diff 行级批注（复用 GPUI Kit `0.12.0` 原生能力）

`gpui_kit::component::diff::Diff` 已内置完整的 Code Review 扩展点，直接在 `crates/app/src/ui/diff_viewer.rs` 接入，无需自行造轮子：

| GPUI Kit `Diff` 原生 API | 在 GitHunk 本地审阅中的用途 |
| --- | --- |
| `Diff::on_add_annotation(handler)` | 悬停代码行或拖选多行时自动出现 `+` 触发器，回调接收 `&DiffLineRange`（含文件路径、Original/Modified 侧、起止行号），在对应行下打开内联批注编辑器 |
| `Diff::annotations(...)` + `Diff::render_annotation(...)` | 通过 `DiffAnnotation::line(id, position)` 在目标代码行下方渲染**内联批注编辑器**与**已保存审阅意见卡片**（支持编辑、删除、标记已解决、切换归属作者）；支持 `DiffAnnotation::file(id, path)` 挂载文件级总评 |
| `Diff::decorations(...)` | 使用 `DiffDecoration::new(range).with_background(...)` 对多行批注覆盖的代码区间渲染淡色语义高亮背景（阻断用 `colors.danger.opacity(0.12)`，一般用 `colors.warning.opacity(0.12)`，建议用 `colors.info.opacity(0.10)`） |
| `Diff::gutter_markers(...)` + `Diff::render_gutter_marker(...)` | 在行号槽旁为有批注的代码行显示紧凑语义标记按钮，点击快速展开/折叠或聚焦对应批注 |

#### 批注编辑器交互原则（1 秒记录，不打断阅读流）
- **严重级（必选，默认 `Suggestion`）**：
  - `Blocker`（阻断 — 必须修改）
  - `Major`（一般 — 缺陷或明显风险）
  - `Suggestion`（建议 — 可读性/结构优化）
  - `Note`（备注 — 疑问或正向反馈，不计入问题扣分项）
- **问题分类（单选芯片，默认 `General`）**：`Bug`、`Security`、`Performance`、`Design`、`Style`、`Test`、`General`。
- **代码快照**：保存批注时自动从当前 `DiffState` 提取所选行（最多 6 行）作为 `code_excerpt`，保证后续导出 Markdown 意见与月末在 Activity 回看时上下文完整。
- **快捷键**：`Cmd+Enter` / `Ctrl+Enter` 保存批注；`Escape` 取消编辑并恢复焦点到 Diff。

#### 文件已读进度持久化
将 `crates/review_model/src/session.rs` 中原有的内存态 `ReviewSession`（按 `(PathBuf, ContentHash)` 记录已审文件）与当前审阅草稿绑定并持久化：在 Commit Detail / Comparison 文件树顶部展示 `已审 6/8 文件`，切换标签页或重启应用后审阅进度不丢失。

---

### 6.3 审阅结论栏、作者归属与一键复制 Markdown 意见

在 Commit Detail 与 Comparison Inspector 底部（仅当处于单提交或 `A→B` 对比态，不影响工作区暂存提交面板）提供紧凑的 **审阅结论栏**：

```text
┌───────────────────────────────────────────────┐
│ 审阅进度: 已看 6/8 文件 · 3 条意见 (1阻断 2建议) │
│ 被审作者: [张三 (7 commits)] [李四 (1 commit)] │
│ 结论: [通过] [有意见通过] [需修改]             │
│ 总结备注 (可选): [________________________]   │
│ ☑ 推进分支 feat-pay 审阅书签至 b8f12c9        │
│ [ 复制 Markdown 意见 ]            [ 保存审阅 ] │
└───────────────────────────────────────────────┘
```

#### 多作者 `A→B` 范围的精准归属规则
1. **审阅记录级 (`reviewees`)**：开启 `A→B` 审阅时，自动扫描 `A..B` 范围内全部非 Merge 提交，提取作者列表按提交数降序展示为可勾选胶囊（默认全选，审阅人可取消勾掉无关的顺手提交作者）。
2. **批注问题级 (`ReviewComment.target_author`)**：
   - 单提交审阅：默认归属该提交作者；
   - `A→B` 范围审阅：若该批注文件在 `A..B` 中仅被一位作者修改，自动归属该作者；若多人修改同一文件，默认归属该范围提交最多的主作者，并在批注卡片提供下拉允许一键改指归属人。
3. **审阅人 (`reviewer`)**：默认读取当前仓库/全局 `git config user.email`（即「我」）。

#### 一键复制 Markdown 审阅意见（即时工作红利）
点击 `复制 Markdown 意见`（无需先保存也可随时复制），输出可直接发给同事的结构化 Markdown：

```markdown
### Code Review 意见 — `githunk` (`feat-pay`: `a1b2c3d..b8f12c9`)
- 结论：**需修改**（阻断 1 · 一般 0 · 建议 2）

#### `crates/pay/src/checkout.rs`
1. **[阻断][Bug] L42–L48**（@张三）
   > 扣款重试路径未做幂等键校验，网络超时可能触发重复扣款。
   ```rust
   let res = client.charge(order.id, amount).await?;
   ```
2. **[建议][Design] L91**（@张三）
   > 建议把金额换算抽成独立纯函数，方便单测覆盖边界币种。
```

---

### 6.4 审阅台账数据模型与远程平台扩展占位（`crates/review_ledger`）

新增纯 Rust crate `crates/review_ledger`（`githunk-review-ledger`，零 GPUI 依赖），统一承载数据模型、本地持久化、Markdown 格式化与未来远程平台扩展接口：

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewVerdict {
    Approved,          // 通过
    Commented,         // 有意见通过
    ChangesRequested,  // 需修改
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewSeverity {
    Blocker,
    Major,
    Suggestion,
    Note,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewCategory {
    Bug,
    Security,
    Performance,
    Design,
    Style,
    Test,
    General,
}

/// 统一数据来源标记：本期实现 Local，Remote 仅保留模型与序列化占位
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteReviewPlatform {
    GitHub,
    GitLab,
    Gitea,
    Bitbucket,
    Custom,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReviewSource {
    Local,
    Remote {
        provider: RemoteReviewPlatform,
        external_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        web_url: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReviewTarget {
    Commit { oid: String },
    CommitRange { base_oid: String, target_oid: String, branch_name: Option<String> },
    /// 预留：远程 PR / MR 目标
    PullRequest { number: u64, title: String, head_oid: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewAuthorRef {
    pub name: String,
    pub email: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewComment {
    pub id: String,
    pub path: String,
    pub side: Option<String>, // "original" | "modified"
    pub start_line: Option<u32>,
    pub end_line: Option<u32>,
    pub severity: ReviewSeverity,
    pub category: ReviewCategory,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_excerpt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_author: Option<ReviewAuthorRef>,
    pub resolved: bool,
    pub created_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewRecord {
    pub id: String,
    pub source: ReviewSource,
    pub repo_common_dir: PathBuf,
    pub repo_name: String,
    pub target: ReviewTarget,
    pub reviewer: ReviewAuthorRef,
    pub reviewees: Vec<ReviewAuthorRef>,
    pub verdict: ReviewVerdict,
    pub summary: String,
    pub comments: Vec<ReviewComment>,
    pub reviewed_files: u32,
    pub total_files: u32,
    pub covered_commits: u32,
    pub covered_insertions: u64,
    pub covered_deletions: u64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchReviewBookmark {
    pub repo_common_dir: PathBuf,
    pub branch_ref: String,        // 如 "refs/heads/feat-pay" 或 "refs/remotes/origin/feat-pay"
    pub last_reviewed_oid: String,
    pub base_branch: Option<String>,
    pub last_review_id: String,
    pub updated_at: i64,
}
```

#### 本地存储结构（跨平台原子落盘，零数据库依赖）
- 根目录：macOS `~/Library/Application Support/dev.GitHunk.GitHunk/reviews/`，Windows `%APPDATA%/GitHunk/reviews/`（Linux 暂不支持）：
  - `records-YYYY-MM.json`：按自然月分片存储已保存的 `ReviewRecord`（按月读取月报极快，单月仅几十到几百 KB，且文本可读易于手动备份/同步）。
  - `drafts.json`：尚未提交结论的进行中审阅草稿（含已读文件列表与未发出的批注，重启恢复现场）。
  - `bookmarks.json`：各仓库各分支的 `BranchReviewBookmark`（增量审阅书签）。
- 所有写入均使用临时文件 `sync_all` + 原子重命名替换，防止崩溃损坏。

#### 远程同步扩展接口占位（本期不实现网络逻辑与远程 UI）
```rust
#[derive(Clone, Debug, Default)]
pub struct ReviewQuery {
    pub since_ts: Option<i64>,
    pub until_ts: Option<i64>,
    pub repo_common_dirs: Option<HashSet<PathBuf>>,
}

/// 统一只读审阅数据源：Activity 月度报表仅依赖此抽象
pub trait ReviewRecordSource: Send + Sync {
    fn source_id(&self) -> &'static str;
    fn query_records(&self, query: &ReviewQuery) -> Result<Vec<ReviewRecord>, ReviewLedgerError>;
}
```
- 本期仅注册实现 `LocalReviewSource`（读取 macOS `~/Library/Application Support/dev.GitHunk.GitHunk/reviews/records-YYYY-MM.json`）。
- 未来若需接入 GitHub / GitLab PR Review 数据，只需新增实现了 `ReviewRecordSource` 的远程缓存适配器（将远端拉取结果转换为 `ReviewSource::Remote` 的 `ReviewRecord`），月度报表、作者归并、导出模块无需任何结构改造。

---

## 七、月度人员产出与 Review 报表设计（融合进 `Activity`）

在 `AppTabId::Activity` 左侧导航中点击 **「月度报表」**，面向月底统计复盘场景提供「一屏总览 + 单人下钻 + 一键导出」。

### 7.1 页面结构与交互

```text
┌───────────────────────────────────────────────────────────────────────────────┐
│ 月度人员报表    [<] [ 2026 年 11 月 ▾ ] [>]   [全部仓库(12) ▾] [⚙] [导出… ▾]  │
├───────────────────────────────────────────────────────────────────────────────┤
│ 参与 6 人 | 总提交 284 | 代码 +34.2k / -11.8k | 完成审阅 38 次 | 问题 4阻断/15一般/29建议 | 一次通过 82% │
├───────────────────────────────────────────────────────────────────────────────┤
│ 人员       │ 提交数 │ 代码变更 (+/-)    │ 活跃天 │ 大提交 │ 被审次数 │ 通过率 │ 问题(阻/般/建) │ 审阅他人 │
│────────────┼────────┼───────────────────┼────────┼────────┼──────────┼────────┼────────────────┼──────────│
│ ▸ 张三 (2) │     64 │ +8,420 / -2,110   │   21   │   2    │    12    │  83%   │   1 / 4 / 7    │    9     │
│ ▸ 李四     │     41 │ +5,190 / -1,840   │   18   │   0    │     8    │ 100%   │   0 / 2 / 5    │   14     │
│ ▸ 王五     │     35 │ +4,080 / -1,200   │   15   │   1    │     7    │  71%   │   2 / 3 / 4    │    2     │
├───────────────────────────────────────────────────────────────────────────────┤
│ [展开明细: 张三 · 2026 年 11 月]     [ 产出明细 ] [ 被审阅记录 (12) ] [ 审阅他人 (9) ] │
│ • 2026-12-06  githunk  feat-pay (a1b2..b8f1)  [需修改]  1阻断 2建议   [定位 Diff →] │
│     [阻断][Bug] checkout.rs:42  扣款重试路径未做幂等键校验                       │
└───────────────────────────────────────────────────────────────────────────────┘
```

### 7.2 指标定义与统计口径

| 列名 | 统计来源 | 口径说明 |
| --- | --- | --- |
| **人员** | 4 层作者归一化 | 展示规范化后的名称；若合并了多个邮箱，弱化角标显示邮箱数，悬停列出全部邮箱 |
| **提交数** | Git 活跃度底座 | 当月所选仓库内满足分支口径与 Merge 开关的提交数 |
| **代码变更 (`+/-`)** | OID 行数缓存 | 当月累计 `+insertions / -deletions`，悬停展示净增行与涉及文件数 |
| **活跃天数** | Git 活跃度底座 | 当月至少有 1 次提交的去重本地日期数 |
| **大提交** | OID 行数缓存 | 当月单次提交 `insertions + deletions > threshold`（默认 `500` 行，可在设置调整）的次数，辅助提醒拆分提交 |
| **被审次数** | `ReviewRecordSource` | 当月 `ReviewRecord.reviewees` 归并后包含该人员的审阅记录数 |
| **一次通过率** | `ReviewRecordSource` | `verdict == Approved` 占被审总次数的百分比（无被审记录时显示 `—`） |
| **发现问题 (`阻/般/建`)** | `ReviewRecordSource` | 当月归属该人员的所有 `ReviewComment` 按 `Blocker / Major / Suggestion` 计数（`Note` 不计入问题数；仅 `Blocker > 0` 使用 `colors.danger` 强调） |
| **审阅他人** | `ReviewRecordSource` | 当月 `reviewer` 归并后为该人员的审阅次数，悬停显示其累计审阅文件数与代码行数 |

- **排序与搜索**：表头支持按任意数值列升序/降序切换，支持按姓名/邮箱快速过滤；若某人本月只有 Review 记录（如纯架构师/Reviewer 角色）或只有代码提交，均正常入表不遗漏。
- **点击单人行展开 3-Tab 明细**：
  1. **产出明细**：该人员当月各仓库提交与 `+/-` 分布、当月每日迷你活跃条、大提交列表（点击直达 Commit Graph）。
  2. **被审阅记录**：按时间倒序列出全部被审记录及问题条目，点击条目直接打开对应仓库并跳转至该 Commit 或 `A→B` Comparison 的 Diff 位置。
  3. **审阅他人**：列出该人员作为 Reviewer 审阅过的仓库、分支范围、结论与提出问题数。

### 7.3 一键导出月报（Markdown + CSV）

顶栏 `导出…` `DropdownButton` 提供 3 项动作：
1. **`复制 Markdown 月报`**：生成含标题、统计口径（仓库范围、分支口径、是否含 Merge）、人员总览 Markdown 表格，以及「当月阻断/一般问题摘录」区块，直接写入剪贴板供粘贴到飞书/企微/Wiki/周报。
2. **`保存为 Markdown 文件…`**：弹出原生保存对话框，默认文件名 `githunk-report-2026-11.md`。
3. **`保存为 CSV 文件…`**：写入 **UTF-8 with BOM (`\u{FEFF}`)** 编码的 CSV（确保 Windows Excel 直接双击打开中文不乱码），默认文件名 `githunk-report-2026-11.csv`。

---

## 八、技术架构与 Workspace 实现设计

### 8.1 Crate 依赖拓扑与职责边界

```mermaid
flowchart LR
  app["crates/app (githunk)"] --> act["crates/activity (githunk-activity)"]
  app --> rl["crates/review_ledger (githunk-review-ledger)"]
  app --> core["crates/git_core (githunk-git-core)"]
  app --> ft["crates/file_tree (githunk-file-tree)"]
  act --> core
  act --> rl
  act --> log["crates/logger (githunk-logger)"]
  act --> gpui["gpui-kit (=0.12.0)"]
  core --> rm["crates/review_model (githunk-review-model)"]
  core --> log
```

新增两个独立、无循环依赖的 Workspace Crate：
1. **`crates/review_ledger` (`githunk-review-ledger`)**：纯 Rust（零 GPUI 依赖），负责审阅记录/批注/书签模型、按月分片本地存储、Markdown 审阅意见导出与 `ReviewRecordSource` 统一数据源接口（含远程占位类型）。
2. **`crates/activity` (`githunk-activity`)**：UI + 聚合 feature crate，负责活跃度模型、定长二进制 OID 行数缓存、有界并发扫描调度、53×7 自定义热力图、原生趋势图表、月度人员报表与 Markdown/CSV 月报导出。

### 8.2 `crates/git_core/src/activity.rs`（纯 Git 数据层）

1. **仓库规范化与 `common_dir` 去重**：`resolve_activity_repositories(paths: &[PathBuf])`，经 `RepoContext::open` 按规范化 `common_dir` 去重（优先保留主 worktree），缺失/非法路径标记局部状态不中断整批。
2. **轻量 Refs 指纹与分支元数据**：`compute_activity_refs_fingerprint`，用 `gix` 直接哈希对应范围 refs OID（~1–3ms）；同时提供 `merge_base(base, tip)` 与 `is_ancestor(ancestor, descendant)` 供本地分支增量审阅书签使用。
3. **当前用户邮箱收集（「我」）**：`read_configured_user_emails(repo_dirs)`，用 `gix` 配置快照读取全局 + 各仓库本地 `user.email`。
4. **两阶段流式 Git 日志扫描**：
   - **Phase A（纯提交头扫描）**：
     ```text
     git log --no-color --no-show-signature [--use-mailmap]
       [--exclude=refs/stash --exclude=refs/ugit-stash/*]
       <scope_args>
       --format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%ct%x1e
     ```
     - `LocalBranchesAndHead`：检查 `has_head` / `has_local_branches`；空仓直接返回空；否则传 `--exclude=refs/stash --exclude=refs/ugit-stash/* --branches [HEAD]`。
     - `HeadOnly`：无 `HEAD` 返回空，否则传 `HEAD`。
     - `AllRefs`：传 `--exclude=refs/stash --exclude=refs/ugit-stash/* --all`。
     - `SingleRef(name)`：校验非 `-` 开头后传合法 ref。
     - 通过 `GitCli::stream_stdout` 增量解析并仓库内驻留作者字符串，每条记录约 40 字节（10 万提交仅 ~4 MB）。
   - **Phase B（代码增删行数增量扫描）**：
     - 仅针对磁盘/内存 OID 缓存未命中的提交运行 `--numstat`：
       - 缺失 `<= 256` 条：按每批 `<= 128` OIDs 执行 `git log --no-walk --no-color --no-show-signature --numstat --format=%x1e%H <oids...>`（规避 Windows 命令行长度限制）。
       - 首次冷启动大批量缺失：优先传 `--since=<window_start_ts>` 补齐当前页面范围，切早年再按需补扫落盘。
     - 行数解析口径：普通行 `<add>\t<del>\t<path>` 累加；二进制 `-\t-\t<path>` 行数记 `0` 且 `files_changed += 1`；Merge 提交不传 `-m` 自然记 `0` 行避免重复计；根提交正常计入；保留默认重命名检测避免纯改名虚增；累加全程 `saturating_add`。
5. **Tier 2 单日明细 & `A..B` 范围作者提取**：
   - `load_commits_summary`：按选中日 OIDs（每批 ≤ 128）拉取提交摘要；
   - `load_range_author_summary(base_oid, target_oid)`：在开启 `A→B` 本地审阅时快速提取区间内提交数、改动行数、涉及作者与按文件归属作者映射。

### 8.3 持久化本地行数缓存与并发代次保护

- **磁盘缓存路径**：macOS 为 `~/Library/Application Support/dev.GitHunk.GitHunk/cache/activity/<common_dir_sha256_prefix16>.bin`（Windows 为 `%APPDATA%/GitHunk/cache/activity/...`）。
- **定长二进制格式（零新增依赖）**：16 字节文件头（Magic `"GHACT001"` + `u64` 记录数）+ 每条 32 字节定长记录（`oid: [u8; 20]` + `insertions: u32` + `deletions: u32` + `files_changed: u32`），原子临时文件替换写盘；10 万条仅 3.2 MB，读取 `<15ms`，损坏自动静默重建。
- **有界并发与精准失效**：
  - GPUI `background_executor()` 上有界并发 `min(cpu_cores, 4)` 扫描，节流 ~80ms 增量回传 UI；
  - `scan_generation: u64` 与 `day_detail_generation: u64` 双代次守卫，严防旧任务覆写；
  - 主应用仓库刷新 / commit / pull / reset / rewrite 后按 `common_dir` 局部失效对应内存缓存；
  - 保存新的本地 `ReviewRecord` 后直接向 `ActivityView` 推送事件，月度报表立即无感刷新。

### 8.4 `crates/app` 最小侵入接入清单

1. `Cargo.toml` / `crates/app/Cargo.toml`：注册并依赖 `githunk-review-ledger` 与 `githunk-activity`。
2. `crates/app/src/actions.rs`：新增 `OpenActivity` 与快捷键。
3. `crates/app/src/app/{types,tabs,mod,render}.rs`：新增 `AppTabId::Activity`、惰性 `Entity<ActivityView>`、`ActivityHost` 回调（打开仓库、跳转 Commit Graph、跳至 `A→B` 对比并定位批注行、打开设置别名分组、保存新别名分组）。
4. `crates/app/src/settings/mod.rs`、`app/settings_panels.rs`、`ui/settings.rs`：新增 `ActivitySettings`、`AuthorAliasGroup` 表单与设置页「活跃度」分区。
5. `crates/app/src/ui/{diff_viewer.rs,commit_detail/,sidebar/menu.rs,commit_menu/mod.rs,welcome.rs}`：接入 `Diff::on_add_annotation` / `annotations` / `gutter_markers` / `decorations`、审阅结论栏、分支增量审阅右键菜单、查看作者活跃度入口。
6. `crates/app/locales/{en,zh-CN}.yml`：同步新增双语 key。

---

## 九、国际化（i18n）Key 规划（摘要）

严格遵循 Design Guides 文案规范（英文 sentence case、短控件标签无句号、打开弹窗/跳转设置用单字符省略号 `…`、不拼接翻译片段）：

| Key | 简体中文 (`zh-CN.yml`) | English (`en.yml`) |
| --- | --- | --- |
| `activity.tab` | `活跃度` | `Activity` |
| `activity.section.insights` | `活跃度洞察` | `Insights` |
| `activity.section.review_reports` | `团队复盘` | `Team review` |
| `activity.dimension.all_repos` | `所有仓库` | `All repositories` |
| `activity.dimension.repository` | `仓库` | `Repository` |
| `activity.dimension.author` | `作者` | `Author` |
| `activity.dimension.monthly_report` | `月度报表` | `Monthly report` |
| `activity.range.last_12_months` | `最近 12 个月` | `Last 12 months` |
| `activity.range.this_month` | `本月` | `This month` |
| `activity.range.last_month` | `上月` | `Last month` |
| `activity.metric.commits` | `提交数` | `Commits` |
| `activity.metric.lines` | `代码行` | `Lines` |
| `activity.kpi.total_commits` | `总提交` | `Total commits` |
| `activity.kpi.code_changes` | `代码变更` | `Code changes` |
| `activity.kpi.active_days` | `活跃天数` | `Active days` |
| `activity.kpi.current_streak` | `当前连续` | `Current streak` |
| `activity.kpi.longest_streak` | `最长连续` | `Longest streak` |
| `activity.kpi.peak_day` | `峰值单日` | `Busiest day` |
| `activity.me` | `我` | `Me` |
| `activity.merge_as_alias` | `合并为别名分组…` | `Merge into alias group…` |
| `activity.report.col_member` | `人员` | `Member` |
| `activity.report.col_large_commits` | `大提交` | `Large commits` |
| `activity.report.col_reviewed_count` | `被审次数` | `Reviewed` |
| `activity.report.col_approval_rate` | `一次通过率` | `Approval rate` |
| `activity.report.col_issues` | `发现问题` | `Issues` |
| `activity.report.col_reviews_given` | `审阅他人` | `Reviews given` |
| `activity.report.export` | `导出…` | `Export…` |
| `activity.report.export_copy_md` | `复制 Markdown 月报` | `Copy Markdown report` |
| `activity.report.export_save_md` | `保存 Markdown 文件…` | `Save Markdown file…` |
| `activity.report.export_save_csv` | `保存 CSV 文件…` | `Save CSV file…` |
| `review.menu.incremental` | `增量审阅（自上次已审起）` | `Incremental review (since last reviewed)` |
| `review.menu.compare_base` | `相对基准分支审阅…` | `Review against base branch…` |
| `review.verdict.approved` | `通过` | `Approved` |
| `review.verdict.commented` | `有意见通过` | `Commented` |
| `review.verdict.changes_requested` | `需修改` | `Changes requested` |
| `review.severity.blocker` | `阻断` | `Blocker` |
| `review.severity.major` | `一般` | `Major` |
| `review.severity.suggestion` | `建议` | `Suggestion` |
| `review.severity.note` | `备注` | `Note` |
| `review.action.save` | `保存审阅` | `Save review` |
| `review.action.copy_markdown` | `复制 Markdown 意见` | `Copy Markdown feedback` |
| `review.bookmark.rebased_fallback` | `分支历史已重写，已回退为基于 %{base} 的完整范围对比` | `Branch history was rewritten; showing full diff against %{base}` |
| `settings.activity.title` | `活跃度` | `Activity` |
| `settings.activity.alias_groups.title` | `作者邮箱别名分组` | `Author email alias groups` |
| `settings.activity.large_commit_threshold` | `大提交行数预警阈值` | `Large commit line threshold` |
| `settings.activity.cache.clear` | `清除活跃度缓存` | `Clear activity cache` |

---

## 十、关键边界与防坑清单

| # | 风险 / 边界场景 | 防护方案 |
| --- | --- | --- |
| 1 | **Linked Worktree 重复计数** | 经 `RepoContext::open` 按规范化 `common_dir` 去重；审阅台账与书签同样以 `common_dir` 为主键 |
| 2 | **Stash 提交污染活跃度** | `--all` / `--branches` 前必须加 `--exclude=refs/stash --exclude=refs/ugit-stash/*` |
| 3 | **Merge 提交重复计算代码行** | `git log --numstat` 不加 `-m`，Merge 增删行记 0，避免重复计入子分支代码量 |
| 4 | **Windows 命令行长度上限** | `--no-walk <oids...>` 严格按每批 ≤ 128 OIDs 分片执行 |
| 5 | **夏令时（DST）与闰年错位** | 全程使用 `chrono::NaiveDate` 日历步进与 `Local.timestamp_opt`，禁止 `+86400s` |
| 6 | **二进制文件 / 根提交 / 极大提交** | `--numstat` 解析 `-\t-\t` 为 0 行+1 文件；包含根提交；累加全程 `saturating_add` |
| 7 | **大仓冷启动卡顿** | Phase A 轻量头扫优先出图；Phase B 行数扫描优先当前窗口 + 有界并发（≤4）+ OID 定长二进制落盘缓存 |
| 8 | **分支 Rebase / Amend 后书签失效** | 发起增量审阅前执行 `is_ancestor` 检查，非祖先或对象缺失时自动回退至 `merge-base` 并给出清晰提示 |
| 9 | **多作者 `A→B` 范围审阅归属不清** | 自动按文件改动作者推导批注归属、按区间提交推导 `reviewees`，保存前允许人工勾选微调，统一走 4 层别名归并 |
| 10 | **清除缓存误删审阅台账** | 行数缓存存平台数据目录下的 `cache/activity/`，审阅台账存同目录 `reviews/`，物理目录严格分离 |
| 11 | **Windows Excel 打开 CSV 中文乱码** | 导出 CSV 固定写入 UTF-8 BOM（`\u{FEFF}`）并按 RFC 4180 转义引号与换行 |
| 12 | **远程平台未来扩展兼容性** | `ReviewRecord` 携带带标签的 `ReviewSource` 与 `ReviewTarget` 枚举，反序列化兼容未知字段升级 |

---

## 十一、分阶段实施计划与测试验收标准

### 11.1 递进实施路线图（每阶段独立可交付、可验证）

- **Phase 1：Git 扫描底座、领域模型与 OID 行数缓存**
  - 实现 `crates/git_core/src/activity.rs`（`common_dir` 去重、refs 指纹、两阶段流式扫描、Tier 2 明细、用户邮箱提取、`merge-base` / `is_ancestor`）。
  - 创建 `crates/activity`，实现 `model.rs`（网格/Streak/四分位/4 层作者归一化/多维聚合）、`cache.rs`（内存 + 定长二进制磁盘缓存）、`scanner.rs`（有界并发调度）。
- **Phase 2：设置页「活跃度」分区 + 贡献热力图 + 三维度视图**
  - 实现 `ActivitySettings`、`AuthorAliasGroup` 持久化与设置页「活跃度」分区 UI。
  - 实现 `ActivityHeatmap` 自定义 `Element`、左侧导航与三维度视图、Band 1/2/3 与 `AppTabId::Activity` 接入、中英 i18n。
- **Phase 3：趋势节奏图表、单日明细联动 & 月度产出表（含导出）**
  - 实现 Band 4 排行表与 GPUI Kit `AreaChart` / `BarChart`，Band 5 单日明细与 Commit Graph 双向定位。
  - 实现「月度报表」页面框架（月份切换、人员产出矩阵、Markdown & UTF-8 BOM CSV 导出）——**至此月底产出统计已可投入实战使用**。
- **Phase 4：本地 Code Review 工作流与审阅台账 (`crates/review_ledger`)**
  - 创建 `crates/review_ledger`（数据模型、按月分片存储、书签、Markdown 意见格式化、`ReviewRecordSource` 抽象与 `ReviewSource::Remote` 占位）。
  - 在仓库工作区接入 `Diff::on_add_annotation` / `annotations` / `gutter_markers` / `decorations`、持久化已读进度、Inspector 审阅结论栏与 Sidebar 分支「增量审阅书签」。
- **Phase 5：月度报表 Review 合流、集成测试与真实窗口验收**
  - 将 `LocalReviewSource` 接入 `Activity` 月度报表（补齐被审次数、一次通过率、各级别问题数、审阅他人次数及 3-Tab 下钻跳转 Diff）。
  - 完成全量 `#[gpui_kit::test]` UI 集成测试与真实窗口验收。

### 11.2 验收门禁清单

- [ ] **Git 层测试**（`crates/git_core`，系统临时目录独立仓库，结束清理）：worktree `common_dir` 去重、`refs/stash` 排除、3 种分支范围与空仓/孤儿分支、Merge 行数不重复计、根提交/二进制/重命名 `--numstat`、`.mailmap` 与多仓库 `user.email` 提取、`merge-base` / `is_ancestor`。
- [ ] **审阅台账测试**（`crates/review_ledger` 纯 `#[test]`）：按月分片读写原子性、草稿恢复、书签更新与 rebase 降级逻辑、Markdown 意见格式化、`ReviewSource::Local` 与 `ReviewSource::Remote` 序列化往返兼容。
- [ ] **聚合与缓存测试**（`crates/activity` 纯 `#[test]`）：滚动 12 个月/自然年/自然月/近 30·90 天网格与周起始日/闰年、Streak 边界、5 级自适应分档、4 层作者归一化（含冲突优先级与「我」吸收别名组）、产出与 Review 同口径人员月报汇总、Markdown/CSV(BOM) 导出、二进制缓存损坏重建。
- [ ] **UI 集成测试**（`#[gpui_kit::test]`）：三维度与月度报表切换、热力图选日与方向键/`Enter`/`Escape` 导航、点击明细跳转 Commit Graph、Diff 行级添加/编辑/删除批注与保存审阅、分支增量审阅、设置页别名分组实时联动。
- [ ] **全仓质量门禁**：
  - `cargo fmt --all -- --check`
  - `cargo test --locked --workspace`
  - `cargo clippy --locked --workspace --all-targets -- -D warnings`
  - 中英文 `en.yml` / `zh-CN.yml` key 100% 一致性核验；
  - 启动 `cargo run --locked -p githunk` 在浅色/深色/彩色预设主题、不同缩放字号与 `960×640` 最小窗口下完成真实界面验收。
