# GitHunk 活跃度驱动桌面宠物伴侣系统设计文档

> 文档版本：v1.0  
> 基准日期：2026-12-09  
> 适用范围：`githunk-pet`（独立宠物伴侣 crate：纯逻辑成长/心情/成就 + 运行时状态机 + GPUI Canvas 渲染与卡片组件）、`githunk-activity`（活动汇总桥接 + 活跃度页卡片嵌入）、`githunk`（StatusBar 停靠、全窗口漫游浮层、设置页集成）  
> 规范依据：`AGENTS.md`、`docs/activity-statistics-design.md`、`.agents/skills/gpui-kit/references/coding-guides.md`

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
