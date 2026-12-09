# ZNet Sink Mobile v2 按文件 / 页面拆分的落地优化清单

> 配套文档：《ZNet Sink Mobile v2 视觉设计规范（Design Tokens）》（同目录 `ZNET-SINK-MOBILE-V2-DESIGN-TOKENS.md`，下称「规范」）。
> 代码基线：`biubiu996/znet-sink` 分支 `feat/mobile-ui-v2`，commit `cf8de40`。文件路径均相对 `src/lib/components/`，除非另写。行号是该 commit 下的大致位置，执行时以搜索为准。
> 边界：只改页面和样式，不改内核、不改业务流程与信息架构；不碰 4 个受保护文件；不新增字体文件。
> 优先级：**P0** 明显影响质感或可读性；**P1** 一致性统一；**P2** 锦上添花。
> 执行顺序：先做「0. 全局」（改变量和共享组件，一次影响全应用），再按页面逐条做。每条做完按「验收」自查，最后跑 `svelte-check` 和现有单测、Playwright 端到端测试。

---

## 0. 全局 / 共享组件（先做）

| ID | 优先级 | 图号 | 元素 | 现状 | 目标（Token / 值） | 文件 | 验收 |
|---|---|---|---|---|---|---|---|
| G-01 | P0 | 全部 | 新增和修改变量 | 缺文字档语义色、禁用色、圆角、间距变量 | 按规范 §8 粘贴到 `:root` 和 4 个主题块，并在 `@theme` 加 `--color-m-*` 别名 | `src/app.css` | `svelte-check` 0 错；5 套主题切换无报错；`bg-m-disabled-bg`、`text-m-red-text` 等类可用 |
| G-02 | P0 | 06–12、22、28、13 | 禁用按钮 | `disabled:opacity-45 / -35` 得到浅蓝白字 1.98:1、粉底白字 2.01:1 | 删除禁用态的 opacity；`disabled:bg-m-disabled-bg disabled:text-m-disabled-fg`；顶栏文字按钮 `disabled:text-m-disabled-fg` | `profiles/ProfileAddSheet.svelte`（约 1008 行）、`profiles/ProfileDetailView.svelte`（约 322、772 行）、`connections/ConnectionDetailView.svelte`（约 110 行）、`connections/ConnectionsView.svelte`（约 56 行）、`settings/AdvancedSettingsView.svelte`（MTU「应用」）、`settings/MixedPortView.svelte` / `UrlTestView.svelte` / `DnsView.svelte` 的 `saveBtn` | 禁用按钮是灰底灰字，和可用的浅蓝次级按钮（23「重新检测」）一眼能分清；禁用字与底 ≥3:1 |
| G-03 | P0 | 04、05、30、32、26、02 | 语义色文字 | 小字直接用 `text-m-green / -red / -blue / -amber` | 文字改 `text-m-*-text`；圆点、图标、图表、开关保持图形色 | 全局搜索 `text-m-green`、`text-m-red`、`text-m-amber`，以及 <18px 的 `text-m-blue` | 30「直连」≥4.5:1（`#1F7A3A`，5.38）；04「超时」用 `#D70015`（5.38）；顶栏「保存」用 `#0066D6`（5.42） |
| G-04 | P0 | 06–10、12、17、19 | 输入占位符 | `placeholder:text-m-muted/65` ≈ `#C7C7CC`，1.68:1 | `placeholder:text-m-placeholder`（浅色 `#8E8E93`，3.26:1） | `ui/input`、`ui/textarea`、`profiles/ProfileAddSheet.svelte`（约 527、593 行）、`settings/StaticExitProxyView.svelte` | 占位符在白卡上 ≥3:1，看得清又明显弱于已输入文字 |
| G-05 | P0 | 全部标题 | 安卓 700 字重 | `m-android:font-bold` 共 33 处；`RegionBadge` 用 `font-bold` | 全部删掉，统一 `font-semibold`（600）；`RegionBadge` base 改 `font-semibold` | `shared/MobileSubHeader.svelte`、`settings/SettingsView.svelte`、`nodes/NodesView.svelte`、`home/HomeView.svelte`、`profiles/*`（ImportHub/ImportLink/ProfileAddSheet/ImportQr/QrScanSheet/ProfileDeleteSheet/ImportClipboard/ImportFile/ProfileDetailView）、`connections/CloseAllConnectionsSheet.svelte`、`connections/ConnectionsView.svelte`、`AppSegmentedControl/Item.svelte`、`shared/RegionBadge.svelte` | `rg "font-bold" src/lib/components/mobile-v2 src/lib/components/AppSegmentedControl` 无结果 |
| G-06 | P0 | 14–16、20、23、28 等 | 卡片主圆角 | 三种：`card.svelte` 22、`NodesView` 18、Sheet 内 16 | 页面卡 `rounded-[var(--m-r-card)]`（20）；节点主卡、空状态卡也改 20；Sheet 内表单卡保持 16（`--m-r-card-sheet`） | `ui/card/card.svelte`（mobile 变体）、`nodes/NodesView.svelte`（约 290、323、655 行） | 14 与 04 卡角半径一致；拟合圆角 ≈20 |
| G-07 | P1 | 16–32 | 二级页顶栏高度 | `MobileSubHeader` `min-h-[52px] pt-2 pb-2.5` → 实测 ≈62 | 内容高度固定 `h-[48px]`，去掉上下 padding；安全区仍用 `env(safe-area-inset-top)` | `shared/MobileSubHeader.svelte` | 16–32 首卡顶到状态栏底 = 48 + 首个间距（8 或 12）；一、二级页标题基线同高 |
| G-08 | P1 | 16–32 | 返回按钮 | 36px 白色圆形浮钮 + 阴影，`ChevronLeft 20 / 2.2` | 去掉白圆底和阴影，用裸 `ChevronLeft 22 / 2`，颜色 `--m-blue`，保留 44×44 点击区。白圆浮钮是典型模板感来源 | `shared/MobileSubHeader.svelte` | 顶栏左侧只有一个蓝色箭头；点击区仍 ≥44 |
| G-09 | P1 | 14、15、16、28、23、24 | 卡内分割线缩进 | 写在行的 `border-b-[0.5px]` 上，从卡左缘贯通 | 改用伪元素，`left` 取 `--m-divider-inset-icon`（58，带图标行）/ `--m-divider-inset-text`（16，纯文字行），右侧贯通 | `settings/SettingsView.svelte`、`home/TunDetailView.svelte`、`settings/LeakCheckView.svelte`、`connections/ConnectionDetailView.svelte` 等全部 `border-b-[0.5px] border-m-line ... last:border-b-0` 的行 | 14：分割线起点 x = 卡左缘 + 58，对齐标题文字首字 |
| G-10 | P1 | 14、15、16、20、22、23、24、27、30、32 | 分组标题对齐与间距 | `px-7`（28），卡底到标题 ≈20.7，标题到卡 ≈11 | `px-8`（32，=`--m-section-title-x`）；上 24（`--m-section-gap`）下 8（`--m-section-title-gap`）；字重 400 | 各页 `text-[13px] ... font-medium ... text-m-sub` 的分组标题 div；建议抽成 `shared/SectionTitle.svelte`（新文件） | 分组标题首字与卡内行首（无图标行）x 一致；所有分组标题上下间距一致 |
| G-11 | P1 | 全部 | Lucide 线宽 / 尺寸 | 12 种 strokeWidth、15 种 size | ≥18px 用 1.75；≤16px 用 2；尺寸只用 24/22/20/18/16/14 | 全部 `mobile-v2/**` | `rg -o "strokeWidth=\{[0-9.]+\}"` 只剩 1.75 和 2 |
| G-12 | P1 | 01、04、13、14 | 底栏图标 | 22 / 1.85；「节点」是实心 `NodesNetIcon` | 24 / 1.75；「节点」换 Lucide 线性图标（`Waypoints` 或 `Network`），或把路径重画成描边版 | `shared/FloatingBottomNav.svelte`、`shared/NodesNetIcon.svelte` | 四个图标灰度、粗细一致 |
| G-13 | P1 | 06、20、21、23、24、29 | 分段控件选中字重 | 选中 600，安卓 700 | 选中 500 + `--m-blue-text`；未选 400 + `--m-body` | `AppSegmentedControl/Item.svelte` | 选中态靠白色滑块和蓝字区分，不靠加粗 |
| G-14 | P1 | 13、25、30 | 筛选胶囊 | 13/30 高 32；25 被全局 `min-height:44px` 撑到 46 | 统一 32 高、`px-3`、14/20、全圆角；按钮加 `data-mobile-compact`，用 `after:-inset-y-1.5` 扩到 44 点击区 | `settings/LogsView.svelte`（约 81 行）、`rules/RulesView.svelte`（约 46 行）、`connections/ConnectionsView.svelte` | 三页胶囊等高（32） |
| G-15 | P1 | 14–16、22 | 图标底颜色变量化 | `bg-[#007AFF]` 等硬编码 | `bg-m-tile-*`；内图标 18 / 1.75（现 16） | `settings/SettingsView.svelte`、`home/TunDetailView.svelte`、`settings/AdvancedSettingsView.svelte` | 深色主题下图标底变成系统深色版本；`rg "bg-\[#" mobile-v2/settings/SettingsView.svelte` 无结果 |
| G-16 | P1 | 01、02 | 首页卡片间距 | `mb-2.5`（10） | `mb-3`（12，`--m-card-gap`） | `home/HomeView.svelte`（约 140、226、257 行等） | 首页各卡间距 12 |
| G-17 | P1 | 06–10、03、11 | Sheet 标题 | 20px / 600（安卓 700） | 17 / 22 / 600 | `profiles/ProfileAddSheet.svelte`（约 464 行）、`profiles/ProfileDeleteSheet.svelte`、`connections/CloseAllConnectionsSheet.svelte`、`home/ErrorSheet.svelte`（19px）、`profiles/QrScanSheet.svelte`、`home/ProfileSwitchSheet.svelte` | Sheet 标题与顶栏标题同级 |
| G-18 | P1 | 15 | 顶栏滚动分界 | 内容滚到顶栏下方时直接被裁切，没有分界 | 滚动位移 >0 时给顶栏加 `box-shadow: 0 0.5px 0 var(--m-line)`；不用毛玻璃 | 一级页 header（`SettingsView`、`NodesView`、`ConnectionsView`）、`shared/MobileSubHeader.svelte` | 静止时无线；滚动后出现 0.5px 细线 |
| G-19 | P1 | 28、16、23 | 右侧值文字颜色 | 28 用 `--m-muted`（3.26:1），16 用 `--m-sub` | 所有「值」统一 `text-m-sub` 15/20 | `connections/ConnectionDetailView.svelte`、`rules/RuleDetailView.svelte`、`settings/LeakCheckView.svelte` | 键值行右侧颜色全应用一致 |
| G-20 | P1 | 06、09、10、12、20、22 | 折叠项「高级选项」字重 | 06/09/10 为 600（安卓 700），12/20 为 400 | 统一 16 / 22 / 400 | `profiles/ProfileAddSheet.svelte`（约 711、767 行）、`profiles/ProfileDetailView.svelte`、`settings/DnsView.svelte` | 各页「高级选项」字重一致 |
| G-21 | P2 | 01、02、13 | 滚动条 | 01/02 右缘有 WebView 灰色滚动条 | 首页滚动容器加 `[&::-webkit-scrollbar]:hidden [scrollbar-width:none]`（其他页已有） | `home/HomeView.svelte`、`MobileAppShell.svelte` | 首页无可见滚动条 |
| G-22 | P2 | 全部 | 按主题写的页面覆盖 | `m-orange:shadow-(--m-card-shadow)` 等散落在组件里 | 收进变量（例如新增 `--m-chip-shadow`，每个主题各定义一次） | `shared/MobileSubHeader.svelte`、`nodes/NodesView.svelte` 顶栏胶囊等 | 组件里 `m-orange:` / `m-pink:` / `m-lavender:` 出现次数下降 |
| G-23 | P2 | 全部 | 文字样式重复 | `text-[16px] leading-[22px] font-normal tracking-normal text-m-text` 等长串在每行重复 | 抽 `shared/ListRow.svelte`（图标、标题、副标题、值、箭头 / 开关）。同一套间距、分割线缩进、字重只写一次（新文件，属页面层重构，不改流程） | `settings/SettingsView.svelte`（574 行）等 | 设置页行组件化后视觉无变化，代码行数下降 |

---

## 1. 首页（Home）

文件：`home/HomeView.svelte`、`shared/PowerOrb.svelte`、`home/ProfileSwitchSheet.svelte`、`home/TrafficStatsView.svelte`、`rules/RulesView.svelte`

| ID | 优先级 | 图号 | 元素 | 当前问题 | 目标 / 改法 | 验收 |
|---|---|---|---|---|---|---|
| H-01 | P1 | 02、03 | 模式分段选中字 | 已连接时选中「规则」变绿 `#198539`，未连接时灰 `#636366`，和别处分段（蓝）不一致 | `modeSegActiveTextClass` 固定为 `data-[state=on]:text-m-blue-text`；连接状态只由电源球和状态点表达 | 01/02 选中字同为蓝 |
| H-02 | P1 | 01、02 | 卡片间距 | 10 | 12（G-16） | — |
| H-03 | P2 | 01、02 | TUN 行 | 一行里同时有箭头、竖分隔线和开关，两个操作挤在一起 | 保留结构；竖线改 `--m-line` 0.5px、高 24；箭头 16 / 2 `--m-dim`；开关与竖线间距 12 | 箭头、竖线、开关间距一致 |
| H-04 | P2 | 01 | 空流量图 | 无流量时蓝线和绿线在基线重叠，颜色发脏 | 全 0 时只画一条 `--m-line` 基线 | 01 图表只有一条灰线 |
| H-05 | P2 | 01、02 | KPI 数字 | 24 / 500 | 28 / 32 / 500，`tabular-nums`；单位 13 `--m-sub` | 数字变化时宽度不跳 |
| H-06 | P2 | 01、02 | 节点行延迟 | 未测为「—」，已连接为「超时」灰字 | 「超时」用 `--m-red-text` 13 / 400；「—」保持 `--m-muted` | — |
| H-07 | P1 | 03 | 切换配置 Sheet | 标题 20 粗；两行行高 ≈64，选中勾 `Check 20 / 2.4` | 标题 17 / 600（G-17）；行高 60；勾 20 / 2 `--m-blue` | — |
| H-08 | P2 | 03 | 底部双按钮 | 「管理配置」白底黑字 / 「+ 导入」蓝底 | 保留；「管理配置」文字 `--m-blue-text` 500，避免出现黑色按钮观感 | 无黑字按钮 |
| H-09 | P1 | 29 | 流量统计 | 两组分段控件上下叠放，第二组（按节点 / 按应用）像页面级切换 | 第二组改 `mobile-compact` 尺寸（28 高），放在卡片标题行右侧 | 页面只有一个主分段 |
| H-10 | P2 | 29 | KPI 文字 | 24 / 600，单位与说明紧贴 | 28 / 500；单位 13 `--m-sub`；「本次累计」12 `--m-muted` 上方间距 4 | — |
| H-11 | P0 | 30 | 规则策略文字 | 「直连」`#34C759` 2.22:1 | `--m-green-text`（5.38）；「自动选择」`--m-blue-text` | ≥4.5:1 |
| H-12 | P2 | 30 | 规则行层级 | 「RULE-SET」灰色眉题在标题上方，行高 66 | 类型放到标题下方作为副标题（13 `--m-sub`），行高 60 | 与其他两行行结构一致 |

## 2. 节点（Nodes）

文件：`nodes/NodesView.svelte`、`nodes/NodeSearchView.svelte`、`shared/RegionBadge.svelte`、`shared/ProfileAvatar.svelte`

| ID | 优先级 | 图号 | 元素 | 当前问题 | 目标 / 改法 | 验收 |
|---|---|---|---|---|---|---|
| N-01 | P0 | 04 | 节点灰槽 | 节点放在 `mx-2.5 rounded-[12px] bg-m-bg p-1` 灰槽里，和 DESIGN.md「节点直接放白卡、不套灰底」冲突；圆角不同心（外 18、内缩 10、槽 12、行 10） | 删灰槽。节点行直接放在白卡里，左缩进 24 表达层级；选中行 `bg-m-fill`、`rounded-[12px]`、左右内缩 8（20−8=12，同心） | 04 卡内只有白底和一条选中浅灰块 |
| N-02 | P0 | 04 | 「查看全部 6 个」 | `pickPreviewMembers(limit = 5)`，6 个节点也会折叠 | `limit = 6`：≤6 全部显示；>6 才出现「查看全部 N 个」 | 6 节点组不出现「查看全部」 |
| N-03 | P1 | 04 | 策略组计数徽章 | 只有「6」「5」「8」，没有含义 | 改「6 个节点」，或者去掉徽章，在副标题写「自动测速 · 6 个节点 · 当前 香港 01」 | 数字带单位。已完成（见 DESIGN.md「策略组详情」） |
| N-04 | P1 | 04 | 当前配置卡强调 | 蓝描边 1.25px + 浅蓝头部 + 「当前」胶囊三重强调 | 删描边（规范 §2.3）；保留头部 `bg-m-blue-soft/35` 和胶囊。已被 A1 取代（以 DESIGN.md「选中订阅卡（当前卡 A1）」为准） | 当前卡只靠头部底色和胶囊区分 |
| N-05 | P1 | 04 | 卡头内边距 | `px-3.5`（14）、`pt-3` | `px-4`（16）、`pt-3`（12） | 卡头左缘与其他卡一致 |
| N-06 | P1 | 04 | 折叠配置卡（CloudEdge-Backup） | 名称后有 ⌄ 箭头，右侧还有 ⋮ | 按 DESIGN.md 只保留 ⋯：删名称后的 `ChevronDown`；`EllipsisVertical` 换 `Ellipsis`（横向 ⋯），20 / 1.75 `--m-sub` | 折叠卡右侧只有一个 ⋯ |
| N-07 | P0 | 04、05 | 「超时」 | 红色 `#FF3B30`，一屏 8 次 | `--m-red-text` 13 / 400；未测速显示「—」`--m-muted` | 对比度 ≥4.5；视觉噪点下降 |
| N-08 | P1 | 04 | 选中节点名 | 选中「香港 01」字重变粗 | 节点名统一 500；选中靠左侧蓝勾 16 / 2 和浅灰底 | 选中与未选字重相同 |
| N-09 | P2 | 04 | 顶栏胶囊（测速 / 排序 / 搜索 / 添加） | 图标 16 / 1.85 ×3、17 / 2 ×1，胶囊高 32，白底带阴影 | 图标统一 20 / 1.75（规范 §3.1 顶栏操作档）；胶囊阴影改用变量（G-22）。四个操作保留（这是用户确认过的方案 C） | — |
| N-10 | P2 | 04 | 配置头像底 | 当前配置蓝色盾牌底、备用配置绿色云朵底，两套色 | `ProfileAvatar` 用 `--m-blue-soft` 底 + `--m-blue` 图标（当前）和 `--m-fill` 底 + `--m-sub`（非当前） | 非当前卡不抢色 |
| N-11 | P1 | 04、05 | 地区徽章字重 | 700 | 600（G-05） | — |
| N-12 | P2 | 05 | 搜索结果行 | 无分割线；选中行灰底 | 行间加 0.5px 分割线，左缩进 `--m-divider-inset-badge`（62）；选中行同 N-01 | 与节点页行样式一致 |
| N-13 | P2 | 05 | 搜索框 | 柔蓝环和 06 相同 | 改用新 `--m-card-active-ring`（规范 §2.3） | — |
| N-14 | — | 04、05 | 规则确认 | 节点行**无** ⓘ、**无**地址/端口、**无**私有标签 | 保持。改动时不得加 ⓘ 或节点详情入口 | 复核通过 |

## 3. 配置（Profiles）：添加 / 扫码 / 详情

文件：`profiles/ProfileAddSheet.svelte`（06–10）、`profiles/QrScanSheet.svelte`（11）、`profiles/ProfileDetailView.svelte`（12）、`ui/sheet/sheet-content.svelte`

| ID | 优先级 | 图号 | 元素 | 当前问题 | 目标 / 改法 | 验收 |
|---|---|---|---|---|---|---|
| P-01 | P0 | 06–09 | 「添加」禁用态 | 浅蓝 `#85BCFB` + 白字 1.98:1 | G-02 | — |
| P-02 | P1 | 06–09 | 激活环 | 单层 3px 18%，在灰底上发虚 | `--m-card-active-ring` 新值：1px 45% + 4px 12% | 环边界清楚；环外缘圆角 = 16 + 4 |
| P-03 | P1 | 10 | 本地入口组 | 入口列表也套了激活环 | 去掉（入口不是输入项） | 10 首卡无蓝环 |
| P-04 | P0 | 06–10 | 占位符 | ≈1.68:1 | G-04 | — |
| P-05 | P1 | 08 | 展开后箭头 | 「自动更新」展开后箭头仍朝下，颜色很浅 | 展开时旋转 180°；颜色 `--m-dim`（新值 `#AEAEB2`） | — |
| P-06 | P1 | 08、09 | 底部主按钮区 | 滚动内容在按钮上方被硬切（08「使用代理拉取订阅」卡只露一半） | 按钮容器上方加 16 高 `linear-gradient(to bottom, transparent, var(--m-sheet))` 渐隐 | 08 内容消失处平滑 |
| P-07 | P1 | 06、09、10 | 「高级选项」 | 600 / 700 | 400（G-20） | — |
| P-08 | P1 | 06 | 剪贴板 / 扫码图标 | `ClipboardPaste 19 / 1.75`、`QrCode 19 / 1.8`（约 537、551 行） | 20 / 1.75，`--m-blue`，间距 16 | — |
| P-09 | P2 | 07 | 字数统计「0 / 32」 | 12 `--m-muted` | 保留，`tabular-nums` | — |
| P-10 | P2 | 06、11 | 格式说明文字 | 「支持订阅链接、Clash YAML、sing-box、Surge…」 | 这是格式名，不是品牌，不必改；如需更中性可写「Clash 格式」。最低优先级 | — |
| P-11 | P1 | 11 | 扫码 Sheet 标题与按钮 | 标题 20 / 700；「返回粘贴链接或配置」主按钮 700 | 标题 17 / 600；按钮 16 / 600 | — |
| P-12 | P2 | 11 | 说明文字 | 直接写「缺少 BarcodeDetector」 | 用户文案改为「当前系统不支持本地识别二维码」，技术原因放到小字或日志里 | — |
| P-13 | P1 | 12 | 重复的「保存」 | 顶栏右侧「保存」和页内大「保存」同时存在，且都是浅蓝禁用态 | 保留顶栏「保存」（与 18/19/20 一致），删页内大按钮；或反过来，二选一 | 页面只有一个保存入口 |
| P-14 | P1 | 12 | 自定义顶栏 | 没有用 `MobileSubHeader`，结构和其他二级页不同 | 改用 `MobileSubHeader`，`right={saveBtn}` | 12 顶栏与 18 一致 |
| P-15 | P1 | 12 | 「删除配置」 | 白卡 + 粉色描边 `#F2D5D7` | 去描边，白卡 + `--m-red-text` 16 / 400，居中 | 与 28 危险按钮同一样式 |
| P-16 | P2 | 12 | 元数据卡 | 「6 个节点」中数字加粗 | 值统一 15 / 400 `--m-sub`，`tabular-nums` | — |

## 4. 连接（Connections）

文件：`connections/ConnectionsView.svelte`（13）、`connections/ConnectionDetailView.svelte`（28）

| ID | 优先级 | 图号 | 元素 | 当前问题 | 目标 / 改法 | 验收 |
|---|---|---|---|---|---|---|
| C-01 | P0 | 13 | 「批量关闭」禁用态 | 红字 35% 透明，在灰底上 1.80:1 | `disabled:text-m-disabled-fg`；可用时 `--m-red-text` | — |
| C-02 | P1 | 13 | 「暂不支持手动断开连接」 | 占顶栏下方一整行，把列表往下推 | 移到列表卡下方作为脚注（12 `--m-muted`，上距 8） | 首条连接上移约 22 |
| C-03 | P1 | 13 | 出站节点显示 | `🇭🇰 香港 02`：原始节点名带国旗 emoji，与节点页字母徽章不一致 | `conn.outboundNode` 先过节点页同一个显示名清洗（去 emoji 旗帜）；可选在名前加 16px 迷你字母徽章 | 13 不出现国旗 emoji（除非用户在设置里切到「国旗」） |
| C-04 | P1 | 13 | 副标题「TCP · direct · 直连」 | 分组名 `direct` 是内核原始值，和「直连」重复 | `outboundGroup` 为 `direct` 时只显示「直连」；内核原始英文值做中文映射 | — |
| C-05 | P2 | 13 | 端口 | `:443` 13 `--m-muted` | 保留（访问目标的端口不属于节点地址）；颜色 `--m-muted` 新值 | — |
| C-06 | P2 | 13 | 右侧流量 / 时长 | 14 `--m-body` / 13 `--m-muted` | 保留，`tabular-nums` | — |
| C-07 | P0 | 28 | 「断开此连接」禁用态 | 粉底 `#F89F9D` + 白字 2.01:1 | 可用：白卡 + `--m-red-text`（同 P-15）；禁用：`--m-disabled-bg / -fg` | — |
| C-08 | P1 | 28 | 值文字 | `--m-muted` 3.26:1 | `--m-sub`（G-19） | — |
| C-09 | P1 | 28 | 原始英文值 | 「命中规则 route」「出站分组 direct」 | 映射成中文（「路由规则」「直连」）；无法映射的保留原文 | — |
| C-10 | P1 | 28 | 分割线 | 贯通 | 左缩进 16（G-09） | — |

## 5. 设置主页（14 / 15）

文件：`settings/SettingsView.svelte`

| ID | 优先级 | 图号 | 元素 | 当前问题 | 目标 / 改法 | 验收 |
|---|---|---|---|---|---|---|
| S-01 | P1 | 14、15 | 行高 | 62 | 60：`min-h-[60px] py-2.5`，标题 16/22、副标题 13/18、两者间距 0 | 行高 60 |
| S-02 | P1 | 14、15 | 分割线 | 贯通 | 缩进 58（G-09） | — |
| S-03 | P1 | 14、15 | 分组标题 | x=28，字重 500 | x=32，400，上 24 下 8（G-10） | — |
| S-04 | P1 | 14、15 | 图标底内图标 | 16 / 1.75，占比 53% | 18 / 1.75（G-15） | — |
| S-05 | P1 | 14、15 | 灰色图标底 | 高级设置、日志 `#636366`，关于我们 `#8E8E93` | 统一 `--m-tile-gray` | — |
| S-06 | P1 | 15 | 「启动后自动连接」图标 | `Zap`，与测速图标同形 | 换 `PlayCircle`（或 `Power`），靛蓝保留 | — |
| S-07 | P1 | 15 vs 26 | 主题名称 | 副标题写「柔粉、薰衣草」，主题页叫「樱粉、雾紫」 | 统一为「樱粉、雾紫」（约 497 行） | 两处一致 |
| S-08 | P2 | 15 | 「电池优化 → 去设置」 | 右值蓝字 | 用 `--m-blue-text` | — |
| S-09 | P2 | 15 | 「节点图标」行内紧凑分段 | 选中字 600 | 500（G-13） | — |
| S-10 | P2 | 14 | 值文字 | 「1 条」「569 KB」等用 `--m-sub`，「7890」用 `--m-body` | 统一 `--m-sub` | — |

## 6. 设置二级页

| ID | 优先级 | 图号 | 文件 | 元素 | 当前问题 | 目标 / 改法 | 验收 |
|---|---|---|---|---|---|---|---|
| T-01 | P1 | 16 | `home/TunDetailView.svelte` | 「分应用代理」图标底 | 橙 `#FF9500`，设置页为粉红 | `--m-tile-pink` | 与 14 同色 |
| T-02 | P1 | 16 | 同上 | IPv6 图标 | `Globe`（与 DNS 同形）紫底 | 换 `Binary` 或 `Network`，紫保留 | — |
| T-03 | P1 | 16 | 同上 | 「系统代理」 | 「当前平台不支持」，但行和开关都是正常态 | 整行 `opacity` 不用；标题 `--m-muted`，开关 `disabled`，副标题写「暂未开放」（DESIGN.md 规则） | 一眼看出不可用 |
| T-04 | P1 | 16 | 同上 | 「系统代理」图标 | 与 14「静态出口代理」同一分叉图形 | 换 `Monitor` 或 `MonitorSmartphone` | — |
| T-05 | P0 | 17 | `settings/StaticExitProxyView.svelte`、`src/lib/features/mobile-v2/static-exit-draft.svelte.ts` | 示例预设与备注 | 预设按钮「美国住宅」、链路节点「🇺🇸 美国住宅 SOCKS5」、占位符「如 🇺🇸 美国住宅 SOCKS5」出现**私有标签「住宅」**和国旗 | 预设改为中性名（例如「示例落地 A / 示例落地 B」）；占位符改「如 落地节点 A」；不用国旗 emoji。**需用户确认后再改**（见文末「规则冲突」） | 17 不出现「住宅」 |
| T-06 | P0 | 17 | 同上 | 服务器地址 / 端口 | 页面显示落地节点的服务器地址 `198.51.100.24` 和端口 `1080`（虽然是 RFC 5737 示例值） | 这是落地节点的录入表单，必须有输入框。建议：保存后默认掩码显示（`198.51.•••.••`，点「编辑」才展开），链路预览只写节点名不写地址。**需用户确认**（见文末） | 非编辑态不显示完整地址和端口 |
| T-07 | P1 | 17 | 同上 | 原型提示条 | 琥珀条 + 烧瓶图标；21 是琥珀条 + 「提示」标签：两种提示条 | 统一一种：`--m-note-bg` 底、`--m-note-fg` 字、16px 图标、`--m-r-inner` 圆角，不放小标签 | 17 与 21 提示条同构 |
| T-08 | P1 | 17 | 同上 | 链路预览芯片 | 灰底 + 蓝底芯片，圆角 10（约 217、232 行） | 芯片圆角 8（芯片高 32）；落地芯片 `--m-blue-soft` + `--m-blue-text` | — |
| T-09 | P1 | 17 | 同上 | 表单输入框 | 输入框 `h-9`（36）、圆角 10、`bg-m-fill/75` | 圆角保持 10（`--m-r-field`）；高度 36 → 40；底色 `bg-m-fill` 不透明 | — |
| T-10 | P2 | 18 | `settings/MixedPortView.svelte` | 底部说明 | 「当前使用配置文件中的值。」含义不清（19 同样） | 改为「当前值来自配置文件，修改后在本机覆盖」；12 `--m-muted` | — |
| T-11 | P2 | 18、19、20 | 三个页面 | 顶栏「保存」 | 蓝字 `#007AFF`，4.02:1 | `--m-blue-text`；无改动时禁用（G-02） | — |
| T-12 | P2 | 19 | `settings/UrlTestView.svelte` | 「50 ms」 | 数字与单位颜色、间距不一 | 数字 `--m-text` 16，单位 13 `--m-sub`，间距 4，`tabular-nums` | — |
| T-13 | P1 | 20 | `settings/DnsView.svelte` | 下拉值 | 「Cloudflare / 跟随默认 / IPv4 优先」用蓝字 + 浅箭头 | 值 `--m-blue-text`；箭头 16 / 2 `--m-dim`（新值） | 20 箭头可见 |
| T-14 | P2 | 20 | 同上 | 「恢复推荐配置」 | 单独一张卡，蓝字左对齐 | 文字居中，`--m-blue-text` 16 / 400 | — |
| T-15 | P1 | 21 | `settings/AppBypassView.svelte` | 提示条 | 见 T-07 | 同 T-07 | — |
| T-16 | P2 | 21 | 同上 | 空状态卡 | 标题 17、说明 13 | 标题 16 / 500，说明 13 `--m-muted`，卡内上下 32 | — |
| T-17 | P1 | 22 | `settings/AdvancedSettingsView.svelte` | 分组标题重复 | 分组「流量嗅探」与首行「流量嗅探」同名 | 分组标题改「嗅探」，或去掉分组标题 | — |
| T-18 | P1 | 22 | 同上 | MTU「应用」 | 浅蓝底 + 浅蓝字（禁用），和浅蓝次级按钮同形 | 可用：`--m-blue-soft` + `--m-blue-text`；禁用：`--m-disabled-*`（G-02） | — |
| T-19 | P2 | 22 | 同上 | 页面说明 | 「进阶网络参数…」放在顶栏下方 | 保留；12 `--m-muted`，x=32 | — |
| T-20 | P1 | 23、24 | `settings/LeakCheckView.svelte` | 「重新检测 / 开始检测」 | 全宽浅蓝块，和禁用主按钮同形 | 改为主按钮（`--m-accent-solid`、白字、50 高、`--m-r-cta`），因为这是本页唯一主操作 | 与 06 可用态「添加」一致 |
| T-21 | P1 | 23 | 同上 | 「example.com / baidu.com」 | 粗体 600 | 16 / 500 | — |
| T-22 | P2 | 23 | 同上 | IP / Fake-IP 小标签 | 圆角 8，混用灰底和浅蓝底 | `--m-r-tag`（6）；IP 用 `--m-fill` + `--m-body`，「Fake-IP 接管」用 `--m-blue-soft` + `--m-blue-text` | — |
| T-23 | P1 | 24 | 同上 | 外链行图标 | 浅蓝底图标，和设置页实心底不同 | 按规范 §3.2：结果 / 外链卡用浅色底，保留，但同卡内统一 | — |
| T-24 | P2 | 24 | 同上 | 外链行副标题 | 「（browserleaks.com/…」被截断 | 副标题只写「在系统浏览器中打开」；域名放标题右侧，12 `--m-muted` | — |
| T-25 | P1 | 25 | `settings/LogsView.svelte` | 筛选胶囊 | 高 46 | 32（G-14） | — |
| T-26 | P2 | 25 | 同上 | 日志条目 | 级别圆点 8（已按级别着色）；技术正文与时间戳都是灰色，层级接近 | 正文 13 / 18 `--m-body`；「信息 · 14 分钟前」12 `--m-muted`；筛选胶囊文字 13 → 14，与 13/30 一致 | — |
| T-27 | P1 | 26 | `settings/ThemeSettingsView.svelte` | 2+3 主题卡 | 上行 2 张卡和下行 3 张卡宽高比、间距不同 | 保留 2+3；卡片统一 4:3（或同高 96），行间距 12、列间距 12 | 两行卡片高度一致 |
| T-28 | P2 | 26 | 同上 | 选中态 | 2px 蓝描边 + 右上蓝勾 | 保留；描边改 `--m-blue` 2px，圆角 = 卡圆角（同心） | — |
| T-29 | P2 | 26 | 同上 | 预览卡「38 ms」 | `#34C759` 2.22:1 | `--m-green-text` | — |
| T-30 | P2 | 27 | `settings/AboutView.svelte` | 开源行图标底 | 「支持」琥珀浅底、「项目源码」灰底、「内核源码」浅蓝底、「开源许可」灰底，四种 | 统一 `--m-fill` 底 + `--m-body` 图标；仅「支持」星标可保留琥珀 | — |
| T-31 | P2 | 27、32 | `AboutView`、`ClientUpdateView` | 品牌名字号 | 27 为 24 / 600，32 为 17 / 600 | 统一 22 / 28 / 600 | — |
| T-32 | P2 | 27 | `AboutView` | 黑色圆形标志 | 是品牌标志，不是按钮，不违反「无黑色按钮」 | 保持；深色主题下加 `--m-edge` 1px 外圈 | — |
| T-33 | P1 | 31 | `settings/BatteryView.svelte` | 「未忽略」标签 | 硬编码 `#FFE8BC` | `bg-m-note-chip`，`--m-r-tag` | — |
| T-34 | P2 | 31 | 同上 | 步骤序号 | 蓝色实心圆 24 + 白字 | 保留；数字 13 / 600 `tabular-nums` | — |
| T-35 | P1 | 32 | `settings/ClientUpdateView.svelte` | 「Version 0.0.3-dev…」 | 英文，27 用「版本号」 | 改「版本 0.0.3-dev…」（约 558 行） | — |
| T-36 | P0 | 32 | 同上 | 错误文字 | 「获取失败」「内核版本检查失败…」`#FF3B30`，灰底 3.18:1 | `--m-red-text`（灰底 4.83） | ≥4.5:1 |
| T-37 | P2 | 32 | 同上 | 「检查更新」操作卡 | 单行蓝字 + 刷新图标，左对齐 | 保留；图标 20 / 1.75 | — |

---

## 7. 逐图索引（01–32 → 条目）

| 图号 | 页面 | 条目 |
|---|---|---|
| 01 | 首页 · 未连接 | G-16、G-21、H-02、H-03、H-04、H-05、H-06 |
| 02 | 首页 · 已连接 | H-01、H-02、H-05、H-06、G-21 |
| 03 | 切换配置 Sheet | G-17、H-01、H-07、H-08 |
| 04 | 节点主屏 | N-01 至 N-11、N-14、G-05、G-06、G-12 |
| 05 | 节点搜索 | N-07、N-11、N-12、N-13、N-14 |
| 06 | 添加 · 远程（首卡聚焦） | P-01、P-02、P-04、P-07、P-08、P-10、G-17 |
| 07 | 添加 · 名称聚焦 | P-01、P-02、P-04、P-09 |
| 08 | 添加 · 自动更新展开 | P-01、P-02、P-05、P-06 |
| 09 | 添加 · 高级选项 | P-01、P-02、P-04、P-06、P-07 |
| 10 | 添加 · 本地 | P-03、P-04、P-07 |
| 11 | 扫码 Sheet | P-10、P-11、P-12 |
| 12 | 配置详情 | P-13、P-14、P-15、P-16、G-02 |
| 13 | 连接主屏 | C-01 至 C-06、G-14 |
| 14 | 设置 · 上 | S-01 至 S-05、S-10 |
| 15 | 设置 · 下 | S-01 至 S-09、G-18 |
| 16 | 代理设置 | T-01 至 T-04、G-09 |
| 17 | 静态出口代理 | T-05 至 T-09 |
| 18 | 混合端口 | T-10、T-11 |
| 19 | 测速设置 | T-10、T-11、T-12 |
| 20 | DNS | T-11、T-13、T-14、G-20 |
| 21 | 分应用代理 | T-15、T-16 |
| 22 | 高级设置 | T-17、T-18、T-19 |
| 23 | DNS 泄漏 | T-20、T-21、T-22 |
| 24 | 代理泄漏 | T-20、T-23、T-24 |
| 25 | 日志 | T-25、T-26 |
| 26 | 主题设置 | T-27、T-28、T-29、S-07 |
| 27 | 关于我们 | T-30、T-31、T-32 |
| 28 | 连接详情 | C-07 至 C-10 |
| 29 | 流量统计 | H-09、H-10 |
| 30 | 规则 | H-11、H-12、G-14 |
| 31 | 电池优化 | T-33、T-34 |
| 32 | 检查更新 | T-31、T-35、T-36、T-37 |

---

## 8. 与现有规则的冲突（需用户确认后再动）

| 图号 | 内容 | 涉及规则 | 建议 |
|---|---|---|---|
| 17 | 预设与示例名「美国住宅」「🇺🇸 美国住宅 SOCKS5」 | 不显示私有标签「住宅」；默认字母不用国旗 | T-05：换中性示例名 |
| 17 | 落地节点表单显示服务器地址 `198.51.100.24` 和端口 `1080` | 页面不显示节点地址和端口 | T-06：录入必须有输入框，建议保存后掩码显示 |
| 13 | 出站节点带 🇭🇰 国旗 emoji | 节点图标默认字母徽章 | C-03 |
| 04 | 灰槽、「查看全部 6 个」、计数无单位、折叠卡有 ⌄ | DESIGN.md 节点页规则 | N-01、N-02、N-03、N-06 |
| 全部 | 安卓 700 字重 | 不用 700 及以上字重 | G-05 |
| 14 等 | 卡片圆角 22（DESIGN.md 为 16） | 圆角规范 | G-06 统一为 20（折中）；如用户坚持 16，只需改 `--m-r-card` 一个值 |
| 06、11 | 「Clash YAML」 | 只是订阅格式名，不算品牌露出 | P-10，最低优先级 |

已复核、**没有冲突**的项：没有黑色开关和黑色按钮（开关开启 `#007AFF`；27 黑色圆形是品牌标志）；节点行没有 ⓘ；节点页、首页不显示节点地址和端口；混合端口 7890 只在设置里；连接页显示的是访问目标域名和端口（允许）；mobile-v2 内没有 `backdrop-filter`。

---

## 9. 说明

- 本清单基于只读源码，没有修改任何仓库文件。
- 行号以 `cf8de40` 为准，后续提交可能偏移。
- 深色、暖橙、樱粉、雾紫的新增变量值是提案（截图只有浅色），落地后需要在每套主题下复核 §5 的对比度。
