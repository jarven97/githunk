# GitHunk 活跃度驱动桌面宠物伴侣系统设计文档

> 文档版本：v3.0（含 v1.0 基线、v2.0 深度互动与 v3.0 工作流联动扩展）  
> 基准日期：2026-12-09  
> 更新日期：2026-12-11  
> 适用范围：`githunk-pet`（独立宠物伴侣 crate：纯逻辑成长/心情/成就 + 运行时状态机 + GPUI Canvas 渲染与卡片组件）、`githunk-activity`（活动汇总桥接 + 活跃度页卡片嵌入）、`githunk-terminal`（终端完成信号桥接，经由 `githunk` 应用层转发）、`githunk-review-ledger`（审阅事件桥接，经由 `githunk` 应用层转发，保持 `githunk-pet` 零反向依赖边界）、`githunk`（StatusBar 停靠、全窗口漫游浮层、工作区态势同步、Command Palette 与设置页集成）  
> 规范依据：`AGENTS.md`、`docs/activity-statistics-design.md`、`.agents/skills/gpui-kit/references/coding-guides.md`、`.agents/skills/gpui-kit-design-guides/references/design-guides.md`

---

## 一、设计目标与核心原则

### 1.1 目标

将现有的「顶部标题栏进度条宠物」重构升级为一套**与真实 Git 活跃度深度联动的桌面宠物伴侣系统**：

1. **移除 Titlebar 顶部进度条，由宠物动作直观表达应用状态**：仓库加载、分支切换、拉取/推送、手动刷新等耗时操作不再绘制顶部细线进度条，而是直接驱动宠物进入对应的忙碌动画（奔跑、刨土/加速、庆祝、受惊等），同时保留关闭宠物时的极简加载指示兜底。
2. **双模式栖息：StatusBar 常驻停靠 + 全窗口自由脱离漫游**：默认安静停靠在底部 StatusBar，零侵入代码与提交图谱；支持一键或直接拖拽脱离到整个 App 窗口内任意放置，并允许宠物按性格与心情自主随机跑到窗口内安全位置，拖回底部自动吸附归位。
3. **活跃度驱动成长、心情与解锁**：直接复用 `githunk-activity` 现有统计底座（本人的多仓库去重提交与连续活跃天数），驱动宠物的进化阶段、实时心情、好动程度与配饰/物种解锁。
4. **纯动物萌宠体系（移除火箭）**：移除原有 `Rocket` 样式，统一聚焦于小猫（Cat）、小狗（Dog）及后续可扩展的动物物种（小狐狸、柴犬、像素恐龙等），保持视觉风格一致、动作表达自然。

### 1.2 核心设计原则

- **真实驱动、防刷防内卷**：只统计当前用户（「我」，沿用 `activity` 的 4 层作者归一化与 `common_dir` 去重）的有效非 Merge 提交；按提交次数与活跃天数成长，不按代码行数堆砌。
- **正向反馈、绝不惩罚**：长时间未提交只会让宠物进入「打盹」或「休眠」，**绝不掉级、绝不扣 XP、绝不死亡**；内置工作日连击保护（周末宽容），贴合真实开发作息。
- **不挡代码、零空闲功耗**：浮层除宠物自身包围盒外完全鼠标穿透；自主漫游主动避开鼠标指针与弹窗区域；待机态采用低频刷新（`350–500ms`），仅在忙碌/移动/拖拽/庆祝时切入流畅帧率。

---

## 二、物种、动作与状态机设计

### 2.1 物种规划（移除火箭）

| 物种枚举 | 中文 / 英文名 | 开放方式 | 核心性格与动作特色 |
| --- | --- | --- | --- |
| `Cat`（默认） | 小猫 / Cat | 默认内置 | 轻盈小跑、摇尾巴、舔爪、蜷成一团打盹、被拎起时耷拉耳朵 |
| `Dog` | 小狗 / Dog | 默认内置 | 欢快奔跑、快速摇尾巴、吐舌头、趴卧打盹、被拎起时四脚悬空晃荡 |
| `Fox`（Phase 3） | 小狐狸 / Fox | 里程碑解锁 | 大尾巴摆动、轻跃式跑动 |
| `Shiba`（Phase 3） | 柴犬 / Shiba | 里程碑解锁 | 卷尾小跑、经典歪头杀 |
| `Dino`（Phase 3） | 像素恐龙 / Dino | 里程碑解锁 | 复古像素风迈步、小短手挥舞 |
| `None` | 关闭宠物 / Off | 默认内置 | 不渲染宠物；StatusBar 槽位在忙碌时降级显示极简 `12px` 旋转加载点 |

### 2.2 运行时动作状态机（`PetMotion`）

移除 `crates/app/src/app/render.rs` 中的 `render_titlebar_nprogress_bar`，将 `RepoTab::shows_titlebar_progress()` 的忙碌信号（含 `busy`、手动刷新、`loading`、`working_tree_loading`、`local_refs_loading`、`remote_refs_loading`、`history_loading`、`repo_files_loading`）统一接入宠物动作状态机。

动作优先级从高到低如下：

| 优先级 | 状态 (`PetMotion`) | 触发条件 | 视觉与动画表现 |
| --- | --- | --- | --- |
| 1 | `PickedUp` | 用户按住宠物拖拽中 | 悬空被拎起姿势 + 轻微左右摆动 + 底部投射淡阴影 |
| 2 | `Busy` | 当前激活标签页 `shows_titlebar_progress() == true` | 原地加速奔跑（带爪印/尘土小粒子）；悬停气泡直接展示当前操作文案（如 `切换分支…`、`拉取中…`、`加载提交历史…`） |
| 3 | `Celebrate` | `Commit` / `Push` / `Pull` / `Merge` 成功（持续 `1.2s`） | 原地欢快跳跃 + 星光/爱心粒子；若处于休眠/打盹态则先播放唤醒跳动 |
| 4 | `Stumble` | Git 操作失败报错（持续 `1.2s`） | 轻微后仰/歪头 + 小汗滴气泡，与错误提示呼应 |
| 5 | `Petted` | 用户单击摸头互动（持续 `1.0s`） | 眯眼开心 + 头顶冒爱心 + 极简状态气泡（如 `今日已提交 4 次`） |
| 6 | `Walk` | 仅限自由漫游模式，正朝目标点移动 | 朝目标方向水平镜像翻转（面朝左/右），按柔和匀速迈步移动 |
| 7 | `Sleep` | 空闲且心情为 `Sleepy` 或 `Hibernate` | 趴卧/蜷缩 + 慢速浮动 `Zzz` 气泡，基本不主动漫游 |
| 8 | `Idle` | 空闲且心情为 `OnFire` 或 `Chill` | 轻快呼吸、偶尔眨眼与摇尾；`OnFire` 时伴随微弱星光点缀 |

```mermaid
stateDiagram-v2
  [*] --> Idle
  Idle --> Sleep: 心情转为 Sleepy / Hibernate
  Sleep --> Idle: 今日产生新提交或点击唤醒
  Idle --> Walk: 漫游计时到达 (仅 FreeRoam)
  Walk --> Idle: 到达目标点
  Idle --> Busy: shows_titlebar_progress() == true
  Sleep --> Busy: shows_titlebar_progress() == true
  Walk --> Busy: shows_titlebar_progress() == true
  Busy --> Celebrate: Git 操作成功
  Busy --> Stumble: Git 操作失败
  Busy --> Idle: 仅加载/刷新完成
  Celebrate --> Idle: 1.2s 后恢复
  Stumble --> Idle: 1.2s 后恢复
  Idle --> PickedUp: 鼠标按住拖拽
  Walk --> PickedUp: 鼠标按住拖拽
  Sleep --> PickedUp: 鼠标按住拖拽
  PickedUp --> Idle: 松手落地或吸附归位
```

---

## 三、双模式栖息与全窗口漫游交互规范

### 3.1 默认模式：StatusBar 停靠（`PetHabitat::Docked`）

- **布局位置**：位于底部 StatusBar 右侧区域（面板开关/日志按钮与缩放控件之间，或最右侧独立槽位），固定槽宽约 `32px`、高度贴合 StatusBar（`22–24px`），不增加 StatusBar 高度，不挤占主工作区。
- **交互手势**：
  - **悬停（Hover）**：弹出轻量 Tooltip，展示 `昵称 · Lv.X`、当前心情、今日提交数；若处于 `Busy` 则置顶显示当前 Git 操作描述。
  - **单击（Click）**：触发 `Petted` 摸头互动动画与一句极简状态气泡。
  - **向上拖出（Drag Out）**：鼠标按下并拖动离开 StatusBar 超过阈值（`16px`）后，自动脱离 StatusBar，平滑过渡为 `FreeRoam` 模式的 `PickedUp` 状态，跟随光标移动。
  - **右键菜单（Context Menu）**：
    - `出来放风`（脱离到窗口自由活动）
    - `查看成长卡片`（跳转到 `AppTabId::Activity` 并定位宠物卡片）
    - `宠物设置…`（打开设置页宠物分区）
    - `隐藏宠物`（切换为 `PetSpecies::None`）

### 3.2 脱离模式：全 App 窗口自由漫游（`PetHabitat::FreeRoam`）

```text
┌─────────────────────────────────────────────────────────────────────────┐
│ TitleBar (不再绘制顶部进度条，保持清爽无遮挡)                            │
├───────────────┬─────────────────────────────────────────┬───────────────┤
│ Sidebar       │ Commit Graph / Diff Viewer              │ Inspector     │
│               │                                         │               │
│               │                                         │               │
│               │          [绝不拦截非宠物区域点击]         │               │
│               │                                         │               │
│               │                              🐾 (漫游中) │               │
├───────────────┴─────────────────────────────────────────┴───────────────┤
│ StatusBar: [日志] [终端] ...          [ 虚线吸附槽 (拖近高亮) ]  [100%] │
└─────────────────────────────────────────────────────────────────────────┘
```

#### 坐标与窗口缩放自适应
- 宠物位置以**窗口安全活动区内的归一化坐标 `(norm_x, norm_y) ∈ [0.0, 1.0]²`** 持久化；渲染时按当前窗口尺寸映射回像素坐标并限制在安全边距内（避开 TitleBar 高度与左右 `12px` 边距）。
- 窗口缩小或切换显示器 DPI 时，宠物自动平滑 clamp 在可视区内，不会丢失或卡在标题栏按钮上。

#### 任意拖拽与底部吸附归位
- 按住宠物可拖动到窗口内任意位置；拖拽期间切换为 `PickedUp` 姿势。
- **StatusBar 吸附区**：当拖拽光标进入窗口底部 `36px` 范围内时，StatusBar 原本的宠物槽位显示虚线高光框与「松手回到状态栏」弱提示；松手后自动切换回 `PetHabitat::Docked`。
- 若在窗口其它位置松手，则原地落下并更新持久化坐标 `(norm_x, norm_y)`，同时重置下一次自主漫游计时器（避免刚放好立刻又自己跑开）。

#### 自主随机漫游与防干扰策略
- **触发周期**：在 `FreeRoam` 模式且开启「允许自主漫游（`allow_wander = true`）」时：
  - `OnFire` 心情：每 `15–28s` 随机挑选一个新目标点；
  - `Chill` 心情：每 `25–45s` 随机挑选一个新目标点；
  - `Sleepy` / `Hibernate` 心情：默认不主动漫游，原地打盹/休眠。
- **移动速度**：约 `42–58 px/s` 的柔和匀速（随 `window.rem_size()` 缩放），移动距离限制在单次 `120–380 px` 之间，保证动作自然不突兀。
- **两种漫游范围偏好（可在设置/右键切换）**：
  1. **边缘与角落优先（默认）**：75% 概率选择窗口底边上方、侧边栏底部或四角安全区，25% 概率穿越窗口中下部，既活泼又尽量不挡代码正文。
  2. **全窗口自由**：在扣除 TitleBar 与 StatusBar 后的整个窗口安全区内均匀随机选点。
- **防误触与避让机制**：
  - 浮层容器本身不消费指针事件，**仅宠物自身 `36×28px` 命中框**响应悬停、点击、拖拽与右键；
  - 选点时主动避开当前鼠标指针 `80px` 半径区域；
  - 若当前存在打开的模态对话框、命令面板或右键菜单，暂停发起新的自主漫游；
  - 在漫游模式下右键宠物提供：`回到状态栏`、`暂停/开启自主漫游`、`查看成长卡片`、`宠物设置…`。

---

## 四、活跃度联动成长、心情与解锁规则

完全复用 `githunk-activity` 已扫描的跨仓库活跃度数据（以「我」在所有已知仓库的去重非 Merge 提交为默认口径，用户也可在设置中切换为「仅当前仓库」）。

### 4.1 经验值（XP）与进化阶段

- **XP 计算公式**（纯函数，随时可由历史日历无损重算）：
  - 单日提交经验：`min(day_commits * 10, 100)`（单日封顶 `100 XP`，防止靠无意义拆分提交刷级）；
  - 活跃日奖励：当日有 `>= 1` 次有效提交，额外 `+15 XP`；
  - 连续活跃加成：达成连续活跃天数 `streak` 时，当日经验乘以平滑倍率 `1.0 + min(streak, 10) * 0.05`（最高 `1.5x`）。
- **4 个进化阶段（`PetStage`）**：

| 阶段 | 等级范围 | 累计 XP 阈值 | 外观与动作进化 |
| --- | --- | --- | --- |
| `Baby`（幼年期） | Lv.1 | `0 – 149` | 基础迷你身形，圆润大眼，纯色动作 |
| `Junior`（成长期） | Lv.2 | `150 – 599` | 身形略微舒展，奔跑与漫游时出现淡色爪印/脚步尾迹 |
| `Adult`（成熟期） | Lv.3 | `600 – 1,999` | 解锁佩戴配饰槽（围巾、护目镜、星星帽、咖啡杯等） |
| `Legend`（传说形态） | Lv.4 | `2,000+` | 专属高光描边、欢快星轨尾迹与金色皇冠配饰资格 |

### 4.2 近 7 天节奏与实时心情（`PetMood`）

- **工作日连击保护（`weekend_streak_freeze`，默认开启）**：周六、周日若无提交，不中断 `current_streak`，也不计入「连续未提交天数」的惩罚计数；若周末有提交则正常计入 XP 与连续天数。

| 心情 (`PetMood`) | 判定条件 | 表现与行为影响 |
| --- | --- | --- |
| `OnFire`（火力全开） | 今日已有提交，或 `current_streak >= 3` | 表情最精神，动作带微弱星光/爱心粒子，漫游较活跃 |
| `Chill`（平稳巡航） | 近 3 个有效工作日内有提交，今日暂未提交 | 平静呼吸、眨眼、正常节奏漫游 |
| `Sleepy`（犯困打盹） | 连续 3–7 个有效工作日无提交 | 趴下打盹冒 `Zzz`，不主动漫游；Git 忙碌或点击时醒来 |
| `Hibernate`（安静休眠） | 超过 7 个有效工作日无提交 | 蜷缩休眠，不掉级、不扣分；下次 Commit 立刻唤醒并播放欢迎跳动 |

### 4.3 轻成就与配饰/物种解锁（纯本地、永久保留）

解锁状态采用「**由活跃度实时计算 + 持久化最高已解锁集合**」策略：一旦解锁即写入本地配置，不会因为切换仓库或滚动时间窗超出 12 个月而收回。

| 成就 ID | 名称 | 解锁条件 | 解锁奖励 |
| --- | --- | --- | --- |
| `first_commit` | 初次见面 | 累计有效提交 `>= 1` | 解锁基础互动气泡 |
| `early_bird` | 早起鸟 | 06:00–08:30 累计提交 `>= 10` 次 | 配饰：**咖啡杯**（`CoffeeCup`） |
| `night_owl` | 夜猫子 | 23:00–03:00 累计提交 `>= 10` 次 | 配饰：**星星帽**（`StarHat`） |
| `streak_7` | 七日连击 | 历史最长连续活跃 `>= 7` 天 | 配饰：**红围巾**（`Scarf`） |
| `streak_30` | 月度恒星 | 历史最长连续活跃 `>= 30` 天 | 配饰：**小披风**（`Cape`）+ 物种：**小狐狸** |
| `multi_repo` | 多仓游侠 | 单周在 `>= 3` 个仓库有提交 | 配饰：**护目镜**（`Goggles`） |
| `code_cleaner` | 代码瘦身师 | 单日净删代码 `deletions > insertions` 且删行 `>= 200` | 配饰：**极简光环**（`Halo`） |
| `legend_rank` | 传说伙伴 | 宠物达到 `Lv.4` 传说形态 | 配饰：**小皇冠**（`Crown`）+ 物种：**柴犬** |

---

## 五、页面集成设计

### 5.1 活跃度页（`AppTabId::Activity`）：宠物成长卡片

在 `Activity` 页面主画布顶部（Band 1 标题栏下方或 Band 2 KPI 条右侧/上方）增加一张紧凑的横向**宠物成长卡片**（高度约 `72–80px`，遵循现有 `border` + `bg(colors.card)` 极简风格，可折叠隐藏）：

```text
┌──────────────────────────────────────────────────────────────────────────────┐
│  [ 🐾 宠物放大动画 ]   团子 · Lv.3 成熟期   [火力全开]          [ 出来放风 ] │
│    (点击可摸头互动)    XP ███████████░░░░░  1,120 / 2,000                    │
│                        连续活跃 9 天 · 今日 4 次提交 · 距传说形态还差 880 XP  │
└──────────────────────────────────────────────────────────────────────────────┘
```

- 卡片内宠物使用同一套 GPUI Canvas 渲染器放大呈现（约 `48×38px`），实时展示当前物种、进化阶段、佩戴配饰与心情动画；
- 点击卡片里的宠物可触发摸头互动；右侧快捷按钮支持一键切换 `出来放风` / `回到状态栏` 与打开 `配饰/图鉴`。

### 5.2 设置页（`crates/app/src/ui/settings.rs`）

改造现有「宠物」设置区块（移除 `Rocket` 选项）：
1. **宠物选择**：`小猫`、`小狗`、（已解锁物种）、`关闭`（保留下方常驻预览卡片，切换即实时看到清晰放大动画与动作预览）。
2. **自定义昵称**：短文本输入框（如默认 `小橘` / `旺财` / 用户自定义，最长 16 字符）。
3. **配饰装扮**：横向芯片组展示已解锁配饰（未解锁项弱化显示解锁条件 Tooltip），支持「无配饰」或单选佩戴。
4. **行为与活跃度偏好**：
   - `Switch`：默认允许在自由漫游时自主随机走动（`allow_wander`）
   - `Select`：漫游区域偏好（`边缘与角落优先` / `全窗口自由`）
   - `Select`：活跃度统计口径（`所有仓库汇总` / `仅当前仓库`）
   - `Switch`：工作日连击保护（周末不提交不断连击，默认开启）

---

## 六、技术架构与数据模型

### 6.1 模块拆分与依赖方向

采用独立工作区 crate `crates/pet`（`githunk-pet`），严格保持单向无环依赖（`githunk -> githunk-activity -> githunk-pet`、`githunk -> githunk-pet`），`githunk-pet` 仅依赖 `gpui-kit`、`serde`、`chrono`，不依赖 `githunk-git-core` 或 `githunk-activity`：

```text
crates/pet/src/
  ├── lib.rs                  # 统一公开导出
  ├── model.rs                # 物种、阶段、心情、配饰、成就、PetSettings、PetActivitySummary、PetLabels
  ├── growth.rs               # 纯函数成长引擎：活跃度摘要 -> XP / 等级 / 心情 / 成就解锁
  ├── runtime.rs              # 运行时交互状态机：Docked/FreeRoam、拖拽、吸附、随机漫游物理步进
  ├── sprites.rs              # GPUI Canvas 矢量绘制：Cat/Dog/Fox/Shiba/Dino、多姿态、左右镜像、配饰、粒子
  ├── status_bar.rs           # StatusBar 停靠槽位 + 拖拽吸附高亮 + 关闭宠物时的极简加载兜底
  ├── overlay.rs              # 全窗口自由漫游浮层（指针穿透 + 命中框 + 气泡 + 右键菜单）
  ├── card.rs                 # Activity 宠物成长卡片 + Settings 放大预览卡片
  └── tests.rs                # 纯逻辑成长、迁移、坐标 clamp、吸附、漫游避让与动作优先级单测

crates/activity/src/
  └── view.rs                 # 从已聚合的个人提交生成 PetActivitySummary 并嵌入 PetGrowthCard

crates/app/src/
  ├── settings/mod.rs         # 持有 githunk_pet::PetSettings 持久化配置
  ├── app/render.rs           # 挂载 StatusBar 宠物槽位与全窗口漫游浮层，移除 Titlebar 进度条
  └── ui/settings.rs          # 桌面宠物设置分区（物种/昵称/配饰/漫游与活跃度偏好）
```

同时清理移除：
- `crates/app/src/app/render.rs` 中的 `render_titlebar_nprogress_bar` 及标题栏进度条绘制逻辑；
- 保留 `RepoTab::shows_titlebar_progress()`（或重命名为 `is_operation_busy()`）作为统一的忙碌态真源。

### 6.2 核心 Rust 数据结构

#### 纯逻辑层（`crates/activity/src/pet.rs`）

```rust
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetSpecies {
    #[default]
    Cat,
    Dog,
    Fox,
    Shiba,
    Dino,
    None,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetStage {
    #[default]
    Baby,   // Lv.1: 0..150 XP
    Junior, // Lv.2: 150..600 XP
    Adult,  // Lv.3: 600..2000 XP
    Legend, // Lv.4: 2000+ XP
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetMood {
    OnFire,
    #[default]
    Chill,
    Sleepy,
    Hibernate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetAccessory {
    CoffeeCup,
    StarHat,
    Scarf,
    Cape,
    Goggles,
    Halo,
    Crown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PetGrowthSnapshot {
    pub total_xp: u64,
    pub level: u8,
    pub stage: PetStage,
    pub stage_xp: u64,
    pub next_stage_xp: Option<u64>,
    pub mood: PetMood,
    pub current_streak: u32,
    pub longest_streak: u32,
    pub today_commits: u32,
    pub unlocked_accessories: Vec<PetAccessory>,
    pub unlocked_species: Vec<PetSpecies>,
}
```

#### 持久化配置（`crates/app/src/settings/mod.rs`）

```rust
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PetHabitatMode {
    #[default]
    Docked,
    FreeRoam,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PetWanderZone {
    #[default]
    EdgesPreferred,
    FullWindow,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PetActivityScope {
    #[default]
    AllRepositories,
    CurrentRepository,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct PetSettings {
    #[serde(default)]
    pub(crate) species: PetSpecies,
    #[serde(default)]
    pub(crate) nickname: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) accessory: Option<PetAccessory>,
    #[serde(default)]
    pub(crate) habitat: PetHabitatMode,
    /// 自由漫游态的归一化窗口坐标 [0.0, 1.0]
    #[serde(default = "default_roam_pos")]
    pub(crate) roam_pos: (f32, f32),
    #[serde(default = "default_true")]
    pub(crate) allow_wander: bool,
    #[serde(default)]
    pub(crate) wander_zone: PetWanderZone,
    #[serde(default)]
    pub(crate) activity_scope: PetActivityScope,
    #[serde(default = "default_true")]
    pub(crate) weekend_streak_freeze: bool,
    /// 永久保留的已解锁配饰与物种，不因切换仓库而丢失
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) unlocked_accessories: Vec<PetAccessory>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) unlocked_species: Vec<PetSpecies>,
}
```

#### 运行时状态机（`crates/app/src/state/pet.rs`）

```rust
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PetFacing {
    Left,
    #[default]
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PetMotion {
    #[default]
    Idle,
    Sleep,
    Walk,
    Busy,
    PickedUp,
    Celebrate,
    Stumble,
    Petted,
}

#[derive(Clone, Debug)]
pub(crate) struct PetRuntimeState {
    pub(crate) habitat: PetHabitatMode,
    pub(crate) motion: PetMotion,
    pub(crate) facing: PetFacing,
    pub(crate) pos_norm: (f32, f32),
    pub(crate) target_norm: Option<(f32, f32)>,
    pub(crate) dragging: bool,
    pub(crate) drag_origin_px: Option<(f32, f32)>,
    pub(crate) hovering_dock_zone: bool,
    pub(crate) transient_until: Option<std::time::Instant>,
    pub(crate) next_wander_at: Option<std::time::Instant>,
    pub(crate) speech_bubble: Option<(String, std::time::Instant)>,
    pub(crate) anim_phase: f32,
}
```

### 6.3 渲染与性能策略（GPUI）

- **按需自适应帧率**：
  - `Idle` / `Sleep`：每 `350–500ms` 调度一次轻量重绘（呼吸、眨眼、`Zzz` 漂浮），空闲 CPU 占用趋近 0%。
  - `Busy` / `Walk` / `PickedUp` / `Celebrate` / `Stumble` / `Petted`：切入 `~33ms`（30fps）或 `request_animation_frame` 流畅步进，动作结束自动回落低频。
  - 选为 `PetSpecies::None` 且当前空闲时，**完全不启动任何定时器**。
- **缩放与像素对齐**：绘制尺寸全部基于 `window.rem_size()` 按比例缩放，确保在 `75% – 200%` 应用缩放下线条清晰不模糊。
- **主题适配**：宠物主体保留鲜明的卡通配色，而气泡背景、吸附槽高亮框、状态文字严格使用 `cx.theme()` 语义 token（`colors.popover`、`colors.border`、`colors.primary`、`colors.muted_foreground`），兼容全部 30+ 浅色/深色主题。

---

## 七、国际化（i18n）Key 规划（摘要）

同步维护 `crates/app/locales/zh-CN.yml` 与 `crates/app/locales/en.yml`：

| Key | 简体中文 (`zh-CN.yml`) | English (`en.yml`) |
| --- | --- | --- |
| `pet.species.cat` | `小猫` | `Cat` |
| `pet.species.dog` | `小狗` | `Dog` |
| `pet.species.none` | `关闭` | `Off` |
| `pet.stage.baby` | `幼年期` | `Baby` |
| `pet.stage.junior` | `成长期` | `Junior` |
| `pet.stage.adult` | `成熟期` | `Adult` |
| `pet.stage.legend` | `传说形态` | `Legend` |
| `pet.mood.on_fire` | `火力全开` | `On fire` |
| `pet.mood.chill` | `平稳巡航` | `Chill` |
| `pet.mood.sleepy` | `犯困打盹` | `Sleepy` |
| `pet.mood.hibernate` | `安静休眠` | `Hibernating` |
| `pet.action.undock` | `出来放风` | `Let out to roam` |
| `pet.action.dock` | `回到状态栏` | `Return to status bar` |
| `pet.action.toggle_wander` | `允许自主漫游` | `Allow autonomous wandering` |
| `pet.action.open_card` | `查看成长卡片` | `View growth card` |
| `pet.dock_hint` | `松手回到状态栏` | `Drop to dock in status bar` |
| `settings.pet.title` | `桌面宠物` | `Desktop pet` |
| `settings.pet.nickname` | `宠物昵称` | `Pet nickname` |
| `settings.pet.wander_zone` | `漫游区域偏好` | `Roaming area preference` |
| `settings.pet.weekend_freeze` | `工作日连击保护` | `Weekend streak freeze` |

---

## 八、关键边界与防坑清单

| # | 边界场景 | 处理策略 |
| --- | --- | --- |
| 1 | **窗口缩小到最小尺寸 (`960×640`)** | 归一化坐标按当前窗口尺寸实时 clamp，保证宠物始终位于安全活动区内 |
| 3 | **拖拽时鼠标移出窗口松手** | 监听窗口级 `MouseUp` 与失焦事件，强制结束 `PickedUp` 状态防止卡住 |
| 4 | **浮层遮挡底层代码/按钮点击** | 浮层容器不拦截鼠标事件，仅宠物 `36×28px` 包围盒可交互；拖拽即可挪走 |
| 5 | **弹窗 / 右键菜单打开时漫游** | 检测活跃浮层/模态框时暂停发起新漫游，避免宠物在菜单前乱晃 |
| 6 | **文件监听后台静默刷新** | 沿用 `refresh_tab_scoped` 不触发 `shows_titlebar_progress()` 的规则，不打断宠物待机/打盹 |
| 7 | **用户关闭宠物 (`None`)** | 彻底停掉动画定时器，StatusBar 忙碌时降级为极简加载指示点 |

---

## 九、分阶段实施路线图与验收标准

### Phase 1：移除 Titlebar 进度条 + StatusBar 停靠 + 全窗口脱离漫游
- 移除 `render_titlebar_nprogress_bar` 与 `ProgressPet::Rocket`，迁移至 `PetSettings` 与 `PetSpecies`（`Cat` / `Dog` / `None`）。
- 抽离 `crates/app/src/ui/pet/sprites.rs`，实现小猫、小狗的 `Idle / Sleep / Walk / Busy / PickedUp / Petted` 多姿态与左右镜像绘制。
- 实现 `crates/app/src/state/pet.rs`：StatusBar 停靠槽位、拖出脱离、全窗口任意拖拽、底部吸附归位、自主随机漫游与鼠标避让、关闭宠物时的极简加载指示兜底。
- 更新设置页宠物分区（去掉火箭、新增漫游开关与偏好）。

### Phase 2：活跃度联动成长、心情与 Activity 成长卡片
- 实现 `crates/activity/src/pet.rs`：XP/等级/阶段/心情计算与工作日连击保护。
- 在 `AppTabId::Activity` 页面集成紧凑的宠物成长卡片（点击互动、一键放风/归位）。
- 接入 `Commit / Push / Pull / Merge` 成功 `Celebrate` 与失败 `Stumble` 瞬间动效。

### Phase 3：成就、配饰与扩展物种
- 实现轻成就计算与永久解锁持久化（咖啡杯、星星帽、红围巾、护目镜、小披风、光环、皇冠）。
- 绘制配饰叠加层与 Lv.2–Lv.4 尾迹粒子。
- 扩展新动物物种（小狐狸、柴犬、像素恐龙）与自定义昵称。

### 验收门禁
- [ ] **纯逻辑单测**（`crates/activity`）：XP 封顶防刷、连续活跃倍率、周末宽容连击、4 阶段升级边界、4 种心情转换、成就解锁不回退。
- [ ] **运行时交互单测**（`crates/app`）：StatusBar 拖出阈值脱离、底部 `<36px` 吸附归位、归一化坐标缩放 clamp、自主漫游避开指针、忙碌态优先级覆盖待机/漫游、关闭宠物零定时与加载点兜底。
- [ ] **全仓检查**：`cargo check --workspace --tests`（0 警告）、`cargo test --workspace` 全绿、中英 `en.yml` / `zh-CN.yml` key 一致性核验。

---

## v2.0 深度互动扩展方案

为进一步增强桌宠的可爱度、灵动感与长期可玩性，在现有状态栏停靠 + 全窗口自由漫游骨架上扩展 6 项立体互动与 2 项 Git 事件反馈：

1. **投喂小零食（`PetMotion::Eating` / `PetMotion::TummyFull`）**
   - 入口：右键菜单「喂小零食」、成长卡片及预览舞台快捷按钮。
   - 物种专属矢量零食：小猫（金黄小鱼干）、小狗/柴犬（奶白骨头饼干）、小狐狸（森林红浆果）、小恐龙（脆嫩绿树叶果）。
   - 动效与彩蛋：`PetTreat` 驱动 2.4s 投喂→掉落→啃食（带咀嚼点头脉冲与飞溅面包屑）；25 秒内连续投喂 3 次触发「吃撑满足态 `TummyFull`」（圆鼓鼓腹部微摆 + 眯眼满足）。

2. **双击/点按「表演才艺」（`PetMotion::Trick`）**
   - 入口：双击状态栏/漫游宠物/预览舞台，或右键菜单、成长卡片、预览舞台「表演才艺」按钮。
   - 五物种专属动作：`Cat` 360° 后空翻、`Dog` 立正敬礼跳、`Fox` 腾空蓬松尾旋风、`Shiba` 连续招牌歪头杀、`Dino` 吸气后仰并喷出迷你橘金小火苗。

3. **部位感知分区抚摸（`PetTouchZone::{Head, Belly, Tail}`）**
   - 根据点击归一化坐标 `(rel_x, rel_y)` 与当前朝向区分部位：
     - 头顶（`rel_y < 0.44`）：温柔摸头 `Petted`，连续 3 次触发 `ComboDelight`。
     - 肚皮（中部偏前）：痒痒打滚笑 `BellyTickle`，双脚轻蹬 + 音符爱心粒子。
     - 尾巴（中下部靠后）：吓一跳回头 `TailPoke`，瞬间转身面向点击方向并弹出惊叹气泡。

4. **激光红点「追光标玩耍」（`cursor_chase`）**
   - 右键菜单可切换勾选状态；开启后光标处渲染非阻塞脉动小红点，宠物全程注视并轻快冲刺追赶，保持 `>= 48px` 安全停驻距离不抢鼠标点击；超过 30 秒、进入 Git 忙碌态、开始拖拽或打开弹窗时自动结束。

5. **滚轮轻挠交互（`trigger_scroll_tickle`）**
   - 在漫游宠物、状态栏宠物与预览舞台响应垂直滚轮（调用 `cx.stop_propagation()` 防止误滚动底层列表），按滚轮方向给出轻盈点头/小跳弹性反馈并唤醒打盹状态。

6. **轻抛惯性滑行（`toss_vx_px`）**
   - 漫游模式下快速横拖并松手释放时，估算平滑释放速度并赋予指数衰减的水平滑行惯性，严格限制在窗口安全活动区内并随动朝向移动方向。

7. **新增 Git 事件反馈**
   - 接入 `PetGitEvent::StashSaved`（Stashing 变更成功）与 `PetGitEvent::TagCreated`（创建标签成功），触发对应的欢呼动画与本地化气泡。

---

## v3.0 深度交互与工作流联动扩展方案

在 v1.0 成长/漫游骨架与 v2.0 立体互动之上，v3.0 聚焦**仓库态势感知、Git/审阅/提交/终端全链路工作流联动、专注陪跑与独立羁绊体系、桌面级统一命令入口与轻量图鉴**，让桌宠真正成为 GitHunk 原生工作伴侣。

---

### 1. 设计原则与架构边界

1. **不打扰核心工作流**：绝不抢占编辑器/提交框/终端焦点，绝不拦截 `Esc` 或快捷键，绝不弹出阻断式模态框；所有主动气泡与提醒均受冷却节流（cooldown）与免打扰开关（`Quiet Mode`）约束。
2. **严格单向无环依赖**：`githunk-pet` 继续保持对 `githunk-git-core`、`githunk-review-ledger`、`githunk-terminal` 的零依赖；所有仓库态势、审阅进度、打字脉冲与终端提醒均由 `githunk` 应用层转换为纯值类型（`PetWorkspaceContext`、`PetGitEvent`）单向注入 `PetController`。
3. **零主窗口重绘与零空闲功耗**：延续 `PetFloatingWindowManager` 独立透明浮窗隔离，新增工作区同步通过 `PetRuntimeSyncKey` 脏检查与 `cx.defer` 投递，确保宠物动画不触发主窗口 `Scene::replay`；在支持 `Reduced Motion` 时自动降级粒子与弹跳幅度。
4. **Git 成长纯净与羁绊职责分离**：Git 经验值（XP）、等级与心情依然 100% 由真实非 Merge 提交决定；抚摸、喂食、番茄钟、共同解冲突等日常互动记入独立的**羁绊体系（Bond）**，互不掺水。
5. **100% 本地离线**：所有时段问候、天气权重与今日小记完全基于本地时间与应用内事件计算，零联网请求。

---

### 2. 模块 A：仓库态势与全链路工作流联动

#### 2.1 实时仓库态势感知（`PetWorkspaceContext`）

`crates/app/src/app/pet.rs` 在 `sync_pet_runtime` 中除同步 `is_busy` 外，从当前激活 `RepoTab` 的 `RepoSnapshot` 与审阅状态抽取轻量化 `PetWorkspaceContext` 同步给 `PetController`：

| 仓库态势 | 触发信号（来源 `RepoSnapshot` / `Review`） | 宠物视觉与交互联动 |
| --- | --- | --- |
| **合并 / 变基冲突中** | `merge_head.is_some()` 或 `conflict_count > 0` | 进入「戒备协助态」（`PetRepoAlertState::Conflict`）：头顶临时显示安全帽/专注汗滴徽记；Tooltip 展示剩余冲突文件数；全部冲突解决保存后触发 `PetGitEvent::ConflictResolved` 专属欢呼 |
| **交互式 Rebase 中** | `rebase_in_progress == true` | 进入「整理积木」专注微姿态（`PetRepoAlertState::Rebasing`）；Rebase 完成触发 `RebaseSuccess`，中止触发耸肩 `OperationAborted` |
| **Git Bisect 排障中** | `bisect_in_progress == true` | 宠物手持临时**侦探放大镜**微姿态（`PetRepoAlertState::Bisecting`）；每次标记 Good/Bad 触发 `BisectMarked` 轻点头记笔记，定位 culprit 提交后触发 `BisectFound` 破案庆祝 |
| **工作区变更积压轻提醒** | `dirty_count >= 15` 且距上次提醒 `>= 30 min`（同仓库冷却） | 在非 `Quiet Mode`、非忙碌、非睡眠态下弹出轻量气泡，温和提醒「改动已攒较多，要不要拆分提交？」；当 `dirty_count` 归零时触发「工作区清清爽爽！」彩蛋 |

#### 2.2 扩展 Git 与仓库生命周期事件（`PetGitEvent`）

在 `crates/app/src/app/git_ops.rs`、`crates/app/src/drag_drop.rs`、`crates/app/src/app/review.rs` 补全事件反馈：

- **冲突与改写历史**：`ConflictResolved`（冲突解决保存，欢呼跳跃）、`RebaseSuccess`（Rebase 完成，欢呼）、`OperationAborted`（中止 Rebase/Merge，耸肩安抚气泡）、`CherryPickSuccess`（像摘樱桃一样轻跳）、`RevertSuccess`（稳妥回退点头）。
- **排障与危险操作**：`BisectMarked`（轻点头记录）、`BisectFound`（破案撒花）、`HardResetCompleted`（捂眼睛受惊一下的幽默反应）。
- **工作区与导航**：`StashPopped`（掏口袋惊喜气泡）、`WorktreeSwitched` / `SubmoduleEntered`（切换工作树或进入子模块时探头打招呼）、`RepoOpened`（打开或拖入新仓库时挥爪迎接）。

#### 2.3 Code Review（审阅台账）联动

接入 `crates/app/src/app/review.rs`：

- **文件审阅进度**：在 `Diff` / `CommitDetail` 勾选文件「已审阅」时触发轻量点头微反馈；当次审阅的全部文件均标记已审阅（`reviewed == total && total > 0`）时，触发 `PetGitEvent::ReviewAllViewed` 撒花欢呼并记录今日审阅数。
- **审阅结论表达**：提交或切换审阅结论（`ReviewVerdict`）时触发 `PetGitEvent::ReviewSubmitted(verdict)` 差异化气泡与动作：
  - `Approved`：举起 `LGTM` 小印章欢呼跳跃；
  - `ChangesRequested`：认真歪头记笔记；
  - `Commented`：发出一张轻便签气泡。

#### 2.4 Commit Box 打字伴奏与内嵌终端完成提醒

- **Commit Box 打字伴奏**：在 `crates/app/src/ui/commit_box.rs` 编辑提交摘要或正文时，经 `250ms` 节流调用 `PetController::notify_typing_pulse()`；在开启 `typing_accompaniment` 且非忙碌/非睡眠态时进入 `PetMotion::Typing`（双爪在前轻快交替拍打），停止输入 `1.5s` 后平滑回落 `Idle`。
  - **Conventional Commit 定制提交台词**：提交成功时解析首行前缀（`feat:` / `fix:` / `refactor:` / `docs:` / `chore:`），匹配对应彩蛋台词（如 `fix:` →「又消灭一只 Bug！」、`docs:` →「文档也是好代码！」）。
- **内嵌终端长命令完成提醒**：接入 `crates/terminal/src/lib.rs` 的终端响铃（`Bell`）或会话退出信号；仅在底部终端面板折叠或当前未聚焦终端时，由 `githunk` 触发 `PetGitEvent::TerminalCommandFinished`（宠物竖耳轻跳 + `PetMotion::Alert` 提醒气泡「终端好像执行完了」）。点击该气泡可直接展开并聚焦终端面板。

---

### 3. 模块 B：陪伴玩法、专注陪跑与物理交互升级

#### 3.1 专注陪跑 / 番茄钟（`PetFocusState`）

- **入口**：宠物右键菜单、Command Palette（`Cmd+K`）、Activity 成长卡片快捷按钮，支持 `25 分钟` / `50 分钟` 快捷开启、暂停/继续与提前结束。
- **运行时联动**：
  - 专注进行中（`PetFocusStatus::Running`）：宠物切入 `PetMotion::Focusing` 静默陪跑态（暂停自主乱跑，自动佩戴专注圆框眼镜或趴卧守候）；悬停 Tooltip 实时展示剩余倒计时（如 `专注中 18:42`）；停靠在底部 StatusBar 时，宠物槽位底边渲染 `2px` 语义 `colors.primary` 微进度条。
  - 专注自然完成：播放伸懒腰 + 欢呼动效，弹出休息提示气泡（默认非阻断），提供快捷切换至 5 分钟休息氛围（喝茶/晒太阳），并累加今日专注分钟数与羁绊值。

#### 3.2 独立羁绊体系（`PetBondState`）

将当前仅存内存的 `session_interactions` 升级为可持久化且可无损演进的 `PetBondState`：

- **羁绊来源与防刷**：抚摸、揉毛、喂零食、丢玩具/连击、完成番茄钟、协同解决冲突、完成审阅均温和增加 `bond_points`；设置**每日羁绊获取上限（如每日 `120 pt`）**，避免机械刷分。
- **4 个亲密阶段（`PetBondTier`）**：
  1. `Acquaintance`（初识，`0 – 99`）
  2. `Familiar`（熟络，`100 – 349`）
  3. `Synced`（默契，`350 – 899`）
  4. `Soulmate`（灵魂搭档，`900+`）
- **正向解锁与回馈**：
  - 羁绊升级解锁更丰富的个性化问候台词与亲昵微动作（如主动小跑靠近停驻光标、翻肚皮撒娇）；
  - 新增 **3 枚陪伴/工作流配饰** 与 **4 项新成就**（同样写入永久已解锁集合，不回收）：

| 新增成就 ID | 名称 | 解锁条件 | 解锁奖励 |
| --- | --- | --- | --- |
| `focus_companion` | 专注伴侣 | 累计完成专注陪跑 `>= 3` 次 | 配饰：**圆框眼镜**（`Glasses`） |
| `bond_synced` | 默契拍档 | 羁绊达到 `Synced`（默契） | 配饰：**小领结**（`Bowtie`） |
| `conflict_solver` | 冲突清道夫 | 累计解决合并/变基冲突 `>= 5` 次 | 配饰：**安全帽**（`HardHat`） |
| `review_mentor` | 审阅达人 | 累计完成全部文件审阅或提交审阅结论 `>= 5` 次 | 解锁审阅专属印章气泡彩蛋 |

#### 3.3 物理手感与控制增强

- **窗边扒边探头（`PetMotion::EdgePerch`）**：在 `FreeRoam` 模式下，当宠物被拖拽并松手于窗口最左或最右安全边距（距左右安全边界 `<= 8px`）且不在底部吸附区时，自动切换为「贴边扒窗探头看代码」姿态，几乎不遮挡中心代码与提交图谱。
- **玩具连击拍球（Toy Rally）**：`throw_toy` 抛出玩具后，在玩具飞行或刚被接住的窗口期内再次点击玩具或宠物可将球回击弹飞，记录 2 / 3 / 5 连击并在 3 连击以上触发高光欢呼。
- **一键免打扰 / 演示模式（`Quiet Mode`）**：开会、录屏或共享屏幕时，一键启用 `quiet_mode = true`：静音非关键主动气泡、暂停自主漫游与天气粒子、隐藏提醒徽记，宠物保持安静待命而不必彻底关闭。

---

### 4. 模块 C：桌面级统一入口与界面演进（遵循 GPUI Kit Design Guides）

#### 4.1 Command Palette 接入（`Cmd+K`）

在 `crates/app/src/actions.rs` 与 `crates/app/src/app/command_palette.rs` 注册 `Pet` 命令组，保证全部核心操作键盘可达：
- 宠物可用时：`喂小零食`、`表演才艺`、`丢玩具`、`追光标玩耍（开关）`、`放风漫游 / 回到状态栏`、`开启 / 结束专注陪跑 (25m)`、`切换免打扰模式`、`打开宠物成长卡片`；
- 宠物隐藏（`PetSpecies::None`）时：仅保留`唤醒桌面宠物`入口，避免命令面板出现无效项。

#### 4.2 右键菜单瘦身（4 组清晰层级）

避免新增功能后右键菜单过长，保持 4 组结构（遵循 `ContextMenu` 语义与分组隔离）：
1. **高频互动**：`喂小零食`、`表演才艺`、`丢玩具`、`追光标玩耍`（勾选态）、`专注陪跑` 子菜单（25 分钟 / 50 分钟 / 暂停 / 结束）
2. **氛围**：`场景` 子菜单（去溜达、海滩晒太阳、熄灯睡觉、调皮捣蛋）、`天气` 子菜单（自动、晴天、雨天、雷雨、雪天）
3. **栖息与专注**：`放风漫游 / 回到状态栏`、`允许自主漫游`（勾选态）、`免打扰模式`（勾选态）
4. **成长与设置**：`查看成长卡片与图鉴`、`宠物设置…`（隐藏时移至底部隔离区）

#### 4.3 Activity 成长卡片与成就图鉴（`crates/pet/src/card.rs`）

- **成长卡片扩展**：在现有横向卡片内同时呈现 **Git 等级进度 + 羁绊亲密等级**，并在次级行展示 **今日并肩小记（`PetDailyJournal`）**（如 `今日：4 次提交 · 审阅 6 文件 · 专注 25m`）。
- **成就图鉴抽屉 / 折叠面板**：点击卡片上的「成就图鉴」按钮，以轻量 `Sheet` 或可折叠区域展示全部成就的**实时进度条**（如 `早起鸟 7/10`、`七日连击 5/7`、`专注伴侣 2/3`）及对应配饰/物种解锁条件预览，未解锁项明确展示达成路径。

#### 4.4 设置页补充（`crates/app/src/ui/settings.rs`）

在桌面宠物设置分区增加 3 个即时生效的 `Switch`（均使用 `cx.theme()` 语义 token 与 `t!` 文案）：
1. **打字伴奏（`typing_accompaniment`）**：在提交框输入信息时宠物同步敲爪伴奏；
2. **工作区态势联动（`workspace_awareness`）**：响应冲突、Rebase、Bisect、审阅与终端完成提醒；
3. **减弱动效（`reduced_motion`）**：降低粒子数量、关闭闪电闪烁与剧烈弹跳，保留状态清晰表达。

---

### 5. 模块 D：本地时段节律与状态感知智能天气

- **本地时段节律问候**：基于本地时钟划分时段（早安 `06:00–09:30`、午后 `13:30–14:30`、深夜护眼 `23:30–03:00`），每日每个时段最多触发 1 次轻量气泡问候（遵守 `Quiet Mode`）。
- **`Auto` 天气智能权重**：
  - `OnFire` 心情或刚完成 `PushSuccess` / `ReviewAllViewed` 时提高晴天权重，并有小概率出现短时**彩虹彩蛋**；
  - 处于 `Conflict` 或连续 `OperationFailed` 时短暂飘来小乌云或小雨，并在冲突解决/操作成功后转为放晴；
  - 冬季月份（12–2 月）适当提升飘雪权重。

---

### 6. 核心数据结构与涉及文件映射

#### 6.1 纯模型与状态机扩展草案（`crates/pet/src/model.rs` / `runtime.rs`）

```rust
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetRepoAlertState {
    #[default]
    Normal,
    Conflict,
    Rebasing,
    Bisecting,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PetWorkspaceContext {
    pub repo_name: String,
    pub alert_state: PetRepoAlertState,
    pub conflict_count: usize,
    pub dirty_count: usize,
    pub review_viewed: u32,
    pub review_total: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PetReviewVerdict {
    Approved,
    ChangesRequested,
    Commented,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PetGitEvent {
    // v1.0 / v2.0 既有事件
    CommitSuccess,
    PushSuccess,
    PullUpdated,
    MergeSuccess,
    BranchSwitched,
    StashSaved,
    TagCreated,
    MergeConflict,
    OperationFailed,
    LevelUpOrUnlock,
    // v3.0 新增工作流事件
    ConflictResolved,
    RebaseSuccess,
    OperationAborted,
    CherryPickSuccess,
    RevertSuccess,
    BisectMarked,
    BisectFound,
    StashPopped,
    WorktreeSwitched,
    SubmoduleEntered,
    HardResetCompleted,
    RepoOpened,
    ReviewAllViewed,
    ReviewSubmitted(PetReviewVerdict),
    TerminalCommandFinished,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetBondTier {
    #[default]
    Acquaintance, // 0..100
    Familiar,     // 100..350
    Synced,       // 350..900
    Soulmate,     // 900+
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PetBondState {
    #[serde(default)]
    pub total_points: u64,
    #[serde(default)]
    pub today_date: String,
    #[serde(default)]
    pub today_points: u16,
    #[serde(default)]
    pub focus_sessions_completed: u32,
    #[serde(default)]
    pub conflicts_resolved: u32,
    #[serde(default)]
    pub reviews_completed: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PetDailyJournal {
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub commits: u32,
    #[serde(default)]
    pub files_reviewed: u32,
    #[serde(default)]
    pub focus_minutes: u32,
    #[serde(default)]
    pub interactions: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PetFocusStatus {
    Idle,
    Running,
    Paused,
    Completed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PetFocusState {
    pub status: PetFocusStatus,
    pub total_secs: u32,
    pub remaining_secs: f32,
}
```

同时向后兼容扩展既有枚举与 `PetSettings`（全部新增字段带 `#[serde(default)]`）：
- `PetAccessory` 新增：`Glasses`、`Bowtie`、`HardHat`。
- `PetAchievement` 新增：`FocusCompanion`、`BondSynced`、`ConflictSolver`、`ReviewMentor`。
- `PetMotion` 新增：`Typing`、`Focusing`、`EdgePerch`、`Alert`。
- `PetSettings` 新增：`quiet_mode`、`typing_accompaniment`、`workspace_awareness`、`reduced_motion`、`bond: PetBondState`、`journal: PetDailyJournal`。

#### 6.2 涉及文件映射

| 层级 | 文件路径 | 核心职责 |
| --- | --- | --- |
| 模型与成长 | `crates/pet/src/model.rs`, `crates/pet/src/growth.rs` | `PetWorkspaceContext`、扩展 `PetGitEvent` / `PetAccessory` / `PetAchievement`、`PetBondState` / `PetDailyJournal` 计算与成就进度明细 |
| 运行时与物理 | `crates/pet/src/runtime.rs`, `crates/pet/src/physics.rs`, `crates/pet/src/rig.rs`, `crates/pet/src/controller.rs` | `Typing` / `Focusing` / `EdgePerch` / `Alert` 状态机、番茄钟步进、玩具连击、打字脉冲节流、智能天气权重、`Quiet Mode` / `Reduced Motion` |
| 绘制与特效 | `crates/pet/src/painter/accessories.rs`, `crates/pet/src/painter/fx.rs`, `crates/pet/src/painter/species.rs` | `Glasses` / `Bowtie` / `HardHat`、放大镜/安全帽临时态势道具、LGTM 印章、彩虹彩蛋、`EdgePerch` 贴边姿态 |
| UI 组件 | `crates/pet/src/overlay.rs`, `crates/pet/src/status_bar.rs`, `crates/pet/src/card.rs` | 瘦身右键菜单、状态栏专注 2px 进度线、Activity 卡片今日小记与成就图鉴面板 |
| 应用层桥接 | `crates/app/src/app/pet.rs`, `git_ops.rs`, `review.rs`, `command_palette.rs`, `drag_drop.rs`, `actions.rs`, `ui/commit_box.rs`, `ui/settings.rs`, `crates/terminal/src/lib.rs`, `crates/app/locales/{en,zh-CN}.yml` | 同步 `PetWorkspaceContext`、补齐 Git/Review/Typing/Terminal/DragDrop 事件钩子、注册 Command Palette 命令与中英本地化文案 |

---

### 7. 国际化 Key 规划摘要与边界防坑表

#### 7.1 国际化 Key 规划摘要（`zh-CN.yml` / `en.yml` 保持完全一致）

| Key | 简体中文 (`zh-CN.yml`) | English (`en.yml`) |
| --- | --- | --- |
| `pet.action.focus_25` | `专注陪跑 (25 分钟)` | `Focus session (25m)` |
| `pet.action.focus_50` | `专注陪跑 (50 分钟)` | `Focus session (50m)` |
| `pet.action.focus_stop` | `结束专注陪跑` | `End focus session` |
| `pet.action.quiet_mode` | `免打扰模式` | `Quiet mode` |
| `pet.action.open_atlas` | `成就图鉴` | `Achievement atlas` |
| `pet.accessory.glasses` | `圆框眼镜` | `Round Glasses` |
| `pet.accessory.bowtie` | `小领结` | `Bowtie` |
| `pet.accessory.hard_hat` | `安全帽` | `Hard Hat` |
| `pet.bond.acquaintance` | `初识` | `Acquaintance` |
| `pet.bond.familiar` | `熟络` | `Familiar` |
| `pet.bond.synced` | `默契` | `Synced` |
| `pet.bond.soulmate` | `灵魂搭档` | `Soulmate` |
| `pet.event.conflict_resolved` | `冲突全部解决啦！` | `All conflicts resolved!` |
| `pet.event.review_all_viewed` | `本轮文件全部审阅完成！` | `All files reviewed!` |
| `pet.event.terminal_done` | `终端好像执行完了` | `Terminal command finished` |
| `pet.focus.done` | `专注完成，活动一下吧` | `Focus complete — take a short break` |
| `settings.pet.typing_accompaniment` | `提交框打字伴奏` | `Typing accompaniment in commit box` |
| `settings.pet.workspace_awareness` | `工作区态势联动` | `Workspace awareness` |
| `settings.pet.reduced_motion` | `减弱动效` | `Reduced motion` |

#### 7.2 关键边界与防坑策略

| # | 边界场景 | 处理策略 |
| --- | --- | --- |
| 1 | **旧版配置文件反序列化** | `PetSettings` 新增字段全部标注 `#[serde(default)]`，保证从 v1/v2 配置无缝迁移 |
| 2 | **打字伴奏与主线程渲染性能** | `CommitBox` 输入脉冲先做 `250ms` 节流再发往 `PetController`；`Typing` 状态仅在 `PetStatusBarView` 或独立 `PetFloatingWindowView` 内重绘，不回流主窗口 |
| 3 | **高频态势同步触发多余通知** | `PetWorkspaceContext` 纳入 `PetRuntimeSyncKey` 脏检查并通过 `cx.defer` 更新，避免父视图 render 路径直接变更实体 |
| 4 | **免打扰与模态弹窗/Esc 冲突** | `Quiet Mode` 下抑制所有主动气泡与提醒；宠物气泡与浮窗绝不注册焦点抢占，始终遵守 `Esc` 优先关闭顶层对话框/菜单 |
| 5 | **终端提示误触发** | 仅当终端面板折叠或当前未聚焦时转发 `TerminalCommandFinished`，且设置至少 `15s` 冷却防刷屏 |
| 6 | **减弱动效（Reduced Motion）** | 开启后停止闪电闪光、跳过高频粒子与大跨度弹跳，以温和位移/图标切换替代，符合无障碍规范 |

---

### 8. 分阶段实施路线图与验收门禁

#### Phase 1：工作流核心联动 + 桌面命令入口
- 扩展 `PetWorkspaceContext`、`PetGitEvent` 与 `PetMotion::{Typing, Alert}`；在 `app/pet.rs`、`git_ops.rs`、`review.rs`、`drag_drop.rs`、`commit_box.rs`、`terminal` 接入态势同步与事件联动。
- 注册 Command Palette (`Cmd+K`) 宠物命令组，新增 `Quiet Mode` 与 `Reduced Motion` 及设置页对应开关，同步维护 `zh-CN.yml` / `en.yml`。

#### Phase 2：专注陪跑、羁绊体系与手感交互升级
- 实现 `PetFocusState`（25m/50m 倒计时、状态栏 2px 微进度、休息提示）与持久化 `PetBondState`（4 阶亲密度 + 每日上限）。
- 绘制新配饰（`Glasses`、`Bowtie`、`HardHat`）与态势小道具（放大镜、LGTM 印章），实现 `EdgePerch` 贴边探头与玩具连击拍球。

#### Phase 3：图鉴记忆、右键瘦身与环境节律
- 重构右键菜单为 4 组层级；在 `card.rs` 集成今日并肩小记（`PetDailyJournal`）与全成就进度图鉴面板。
- 落地本地时段问候与 `Auto` 天气智能权重（含彩虹/小乌云放晴彩蛋）。

#### 验收门禁
- **纯逻辑单测（`crates/pet`）**：`PetBondState` 每日上限与阶段跃迁、`PetFocusState` 倒计时与暂停/完成、`PetWorkspaceContext` 冷却节流、`EdgePerch` 贴边判定、旧版 `PetSettings` JSON 反序列化兼容。
- **应用层单测（`crates/app`）**：Command Palette 宠物命令过滤与执行、Git/Review/Terminal 信号节流与不抢焦点验证。
- **全仓检查**：
  - `cargo fmt --all -- --check`
  - `cargo test --locked --workspace`
  - `cargo clippy --locked --workspace --all-targets -- -D warnings`
  - 中英 `crates/app/locales/en.yml` 与 `crates/app/locales/zh-CN.yml` key 完全一致，并在真实桌面窗口中验证主路径、主题适配、缩放与无障碍焦点。
