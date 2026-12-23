# Hacknet 扩展规则手册（rules/RULES.md）

本文件描述 `rules/SCHEMA.json` 与 `hnx-diag` 中规则的来源、结构与诊断码。
所有规则以反编译源码 `_audit/decompiled/hacknet/` 为准；审计报告编号（`G-xx`）见
`../Hacknet扩展机制与HacknetExtensionHelper逆向审计报告.md`。

`hnx schema verify --decompiled ../_audit/decompiled/hacknet` 会逐条校验
`SCHEMA.json` 中的 `sources`（当前 172 条引用）：文件必须存在、行号在范围内、行内容非空、
`path::Symbol` 必须在文件中出现。**来源校验失败即视为构建失败。**

---

## 1. 规则数据模型（`SCHEMA.json`）

顶层分区：

| 分区 | 内容 |
|---|---|
| `extension_info.tags` | `HacknetExtension` 下 23 个字段（`Name`、`StartingMission`、`WorkshopVisibility` 等）的类型、默认值、必填性与来源 |
| `node.root_attrs` | `<Computer>` 根属性：`id`、`name`、`security`、`type`、`ip`、`icon`、`allowsDefaultBootModule` |
| `node.tags` | 节点子标签：`ports`、`portsForCrack`、`link`、`dlink`、`positionNear`、`ExternalCounterpart`、`file`、各 Daemon 等 |
| `node.daemons` | `ispSystem`、`mailServer`（`CheckAndAssignCoreServer` 依赖的 Daemon） |
| `mission` | `<mission>` 根属性、`goals`/`goal`/`missionStart`/`missionEnd`/`nextMission`/`email`/`attachments` 等、14 种合法 `goal type` |
| `conditions` | 已注册的 5 个条件：`OnAdminGained`、`OnConnect`、`HasFlags`、`Instantly`、`OnDisconnect` |
| `unregistered_conditions` | `DoesNotHaveFlags`：类存在但**未注册**，写入即无法反序列化 |
| `actions` | 已注册的 26 个动作（标签名与 `SerializableAction.Deserialize` 字典逐项一致） |
| `delayable_daemon_tags` | `IRCDaemon`、`FastActionHost`（`DelayableActionSystem.FindDelayableActionSystemOnComputer` 可识别的 XML 可添加 Daemon） |

每个标签条目：

```json
{
  "attrs": { "val": { "ty": "int", "required": true, "default": -1 } },
  "registered": true,
  "effects": [
    { "op": "set", "field": "portsNeededForCrack",
      "expr": {"sub":[{"attr":"val"},1]}, "guard": {"ne":[{"attr":"val"},-1]} },
    { "op": "resolve_ref", "attr": "target", "rel": "dlink",
      "phase": "post_all_loaded", "on_missing": "ignore" }
  ],
  "docs": "……",
  "sources": ["Hacknet/ComputerLoader.cs:299-310", "Hacknet/SerializableAction.cs:62"]
}
```

- `effects` 是声明式数据（不做脚本执行）：`set` 由 `hnx-model` 求值并写入语义字段；
  `resolve_ref` 生成拓扑/引用边。`portsForCrack` 的 `val - 1` 换算因此同时被诊断、
  拓扑与未来的模拟器复用，避免各模块各算一套。
- 关键属性大小写**精确匹配**（游戏使用 `XmlReader.MoveToAttribute("精确名")`）。
  写错大小写会被游戏静默忽略；`hnx-diag` 会给出“是否应为 `XXX`?”的 Warning。
- 未知标签/属性不会被认为是合法写法；未收录到 `SCHEMA.json` 的标签在
  `hnx check` 中是 Warning（节点）或 Error（条件动作反序列化器）。

### 已核实的核心游戏事实（摘自源码）

| 事实 | 来源 |
|---|---|
| `portsForCrack`：`val` 缺省 `-1`；仅当 `val != -1` 时 `portsNeededForCrack = val - 1` | `Hacknet/ComputerLoader.cs:299-310` |
| `link` 加载时立即解析；`dlink` 挂到 `postAllLoadedActions`；找不到目标都静默忽略 | `Hacknet/ComputerLoader.cs:344`、`:357` |
| `positionNear` 只计算 `location`（不是连接），同样延迟到 `postAllLoadedActions` | `Hacknet/ComputerLoader.cs:244-281` |
| `Programs.getComputer` 按 `netMap` 顺序逐节点比较 `ip \|\| idName \|\| name`，首个命中即返回 | `Hacknet/Programs.cs:1570-1580` |
| `ExternalCounterpart`：`name` → 端点 `idName`；`id` 经 `ExternalCounterpart.getIPForServerName` 派生 IP | `Hacknet/ComputerLoader.cs:447-460` |
| `ReadExtensionInfo` 把 `StartingMission`/`StartingActions` 的 `NONE` 转 null；`VerifyExtensionInfo` 仍用 `FolderPath + "/" + StartingMissionPath` 检查文件存在，因此对 `NONE` 误报 | `Hacknet.Extensions/ExtensionInfo.cs:107-123`、`:256-258` |
| `Logo.jpg` 分支把路径改成 `.png` 再 `File.OpenRead` → 只有 jpg 时整个信息读取失败 | `Hacknet.Extensions/ExtensionInfo.cs:220-234` |
| `CheckAndAssignCoreServer`：`ispComp` 必须有 `ISPDaemon`（`<ispSystem/>`），否则抛 `InvalidOperationException`；重复 `ispComp` 的旧节点被改名为 `ispOriginalComp` 并随机换 IP | `Hacknet.Extensions/ExtensionLoader.cs:187-214` |
| 条件反序列化字典只有 5 项，`DoesNotHaveFlags` 不在其中 | `Hacknet/SerializableCondition.cs:40-47` |
| 动作反序列化字典 26 项 | `Hacknet/SerializableAction.cs:59-87` |
| `addRank` / `addRankSilent`：`!OS.TestingPassOnly \|\| os.currentFaction != null` 才执行 `currentFaction.addValue` → 正常模式无 Faction 必崩，`VerificationTests` 模式会跳过 | `Hacknet/MissionFunctions.cs:27-31`、`:51-56` |
| 延迟动作（带 `Delay` 属性的动作）：`Delay > 0` 需 `DelayHost` 节点，且该节点要有 `IRCDaemon`/`DLCHubServer`/`FastActionHost`，否则运行期抛异常 | `Hacknet/SAAddConditionalActions.cs:13-31`、`Hacknet/DelayableActionSystem.cs:129-144` |
| `KillExe ExeName="*"` 被改写为空串，`Contains("")` 命中所有进程 | `Hacknet/SAKillExe.cs:17-31` |
| `AddIRCMessage` 没有 `DelayHost` 属性；`Delay > 0` 时复用 `TargetComp` 所指节点作延迟宿主（消息正文为元素文本） | `Hacknet/SAAddIRCMessage.cs:21-56` |
| `SCInstantly(needsMissionComplete=true)` 直接解引用 `currentMission` | `Hacknet/SCInstantly.cs:9-16` |
| `readMission` 缺 `<goals>` 或缺 `<nextMission>` 抛 `FormatException`；`clearfolder` / `getadminpasswordstring` 对 `findComp(target)` 直接取 `.ip` | `Hacknet/ComputerLoader.cs:1288-1298`、`:1716-1731`、`:1361-1395` |
| 官方 `TestExtensionMission` 用纯文本 `Contains("</attachments>")` 检查附件闭合 | `Hacknet.Misc/ExtensionTests.cs:173-177` |

---

## 2. 诊断码表

字段约定：`confidence = confirmed`（源码直接可证）/ `official_test`（仅官方校验器行为）/
`heuristic`（静态启发式，需人工确认）。默认只有 `Error` 会阻断打包与 `--fail-on error`。

### 2.1 工程与元数据

| 码 | 级别 | 置信度 | 含义 | 来源 |
|---|---|---|---|---|
| `HN001` | Error | confirmed | 根目录缺少 `ExtensionInfo.xml` | `ExtensionInfo.cs:24,204` |
| `HN002` | Error | confirmed | 工程文件无法读取 | `ExtensionLoader.cs:19` |
| `HN003` | Error/Warn | confirmed | XML 结构问题（未闭合/错配/重复属性/未加引号；`DOCTYPE` 为 Warn） | `ComputerLoader.cs:42`、`ExtensionInfo.cs:78` |
| `HN101` | Error | confirmed | 缺少 `<Name>` → `Extension must have a Name` | `ExtensionInfo.cs:86,246` |
| `HN102` | Error | confirmed | `Name` 经 `GetFoldersafeName` 处理后为空 | `ExtensionInfo.cs:252,283` |
| `HN103` | Error | confirmed | 有 `Logo.jpg` 而无 `Logo.png`，读取扩展信息必抛 `FileNotFoundException` | `ExtensionInfo.cs:220-234`（审计 G-34） |
| `HN104` | Error | confirmed | `StartingMission` 文件不存在 | `ExtensionInfo.cs:256-258`、`ExtensionLoader.cs:170` |
| `HN105` | Info | official_test | `StartingMission=NONE` 会被官方校验误报，运行期正常 | `ExtensionInfo.cs:107-114,256-258`（审计 G-35） |
| `HN106` | Error | confirmed | `StartingActions` 文件不存在 | `ExtensionLoader.cs:120-123`、`RunnableConditionalActions.cs:80` |
| `HN107` | Warning | confirmed | `StartingVisibleNodes` 含不存在节点（静默跳过） | `ExtensionLoader.cs:67-76` |
| `HN108` | Error | confirmed | `<Faction>` 文件不存在 | `ExtensionLoader.cs:83-98` |
| `HN109` | Warning | heuristic | `StartingTheme` 既非已知内置主题也没有同名文件 | `ExtensionLoader.cs:97-118` |

### 2.2 节点

| 码 | 级别 | 置信度 | 含义 | 来源 |
|---|---|---|---|---|
| `HN201` | Error | confirmed | 节点文件根标签不是 `<Computer>` | `ComputerLoader.cs:45-52` |
| `HN202` | Error | confirmed | `ispComp` 缺少 `<ispSystem/>` | `ExtensionLoader.cs:194-200` |
| `HN203` | Warning | confirmed | 多个 `ispComp`：旧节点会被改名 `ispOriginalComp` 并换随机 IP | `ExtensionLoader.cs:201-208` |
| `HN204` | Warning | confirmed | 重复的显式节点 `id`（首命中，后写节点不可被名字解析） | `Programs.cs:1570-1580` |
| `HN205` | Warning | confirmed | 重复的显式节点 `ip` | 同上 |
| `HN206` | Warning | confirmed | 未知节点标签（`loadComputer` 跳过） | `ComputerLoader.cs:236` |
| `HN207` | Warning | confirmed | 未知或大小写错误的 `Computer` 根属性 | `ComputerLoader.cs:54-86` |
| `HN208` | Warning | confirmed | `portsForCrack` 缺 `val` 或其值不是整数（说明 `val-1` 换算） | `ComputerLoader.cs:299-310` |
| `HN209` | Warning | confirmed | `link` / `dlink` / `positionNear` 的 `target` 缺失或解析不到（静默忽略/位置不变） | `ComputerLoader.cs:244,344,357` |
| `HN210` | Warning | confirmed | `ExternalCounterpart` 缺 `id` 或 `name` | `ComputerLoader.cs:447-460` |
| `HN211` | Warning | confirmed | `id="jmail"` 但无 `<mailServer>`（不会绑定为邮件服务器） | `ExtensionLoader.cs:57-66,189-192` |

### 2.3 任务

| 码 | 级别 | 置信度 | 含义 | 来源 |
|---|---|---|---|---|
| `HN301` | Error | confirmed | 任务文件根标签不是 `<mission>` | `ComputerLoader.cs:1274-1281` |
| `HN302` | Error | confirmed | 缺少 `<goals>`（或顺序错误） | `ComputerLoader.cs:1288-1298` |
| `HN303` | Error | confirmed | 缺少 `<nextMission>` | `ComputerLoader.cs:1716-1731` |
| `HN304` | Warning | confirmed | 未知 `goal type`（不添加目标、不报错） | `ComputerLoader.cs:1327-1650` |
| `HN305` | Error | confirmed | `clearfolder` / `getadminpasswordstring` 的 `target` 解析不到 → 读取 `.ip` 空引用 | `ComputerLoader.cs:1361-1395` |
| `HN307` | Warning | official_test | 文件不含字面量 `</attachments>` | `ExtensionTests.cs:173-177` |
| `HN308` | Warning | heuristic | `nextMission` 指向的任务文件在工程中找不到 | `ComputerLoader.cs:1723-1745` |

### 2.4 条件 / 动作（`Actions/*.xml` 与全局 `RunFunction`）

| 码 | 级别 | 置信度 | 含义 | 来源 |
|---|---|---|---|---|
| `HN401` | Error | confirmed | ConditionalActions 根标签不是 `<ConditionalActions>` | `RunnableConditionalActions.cs:47-74` |
| `HN402` | Error | confirmed | 未注册条件标签（含 `DoesNotHaveFlags`） | `SerializableCondition.cs:40-47` |
| `HN403` | Error | confirmed | 未注册动作标签（大小写敏感，给出近似建议） | `SerializableAction.cs:59-87` |
| `HN404` | Error | confirmed | 条件/动作缺少必需属性（`RunFunction.FunctionName`、`AddConditionalActions.Filepath`） | `SerializableAction.cs:59-87` |
| `HN405` | Warning | confirmed | 条件/动作上的未知或大小写错误属性 | 同上 |
| `HN406` | Error | confirmed | `Delay > 0` 但延迟宿主字段缺失或找不到节点 → 运行期 NRE（宿主字段通常是 `DelayHost`，`AddIRCMessage` 例外，用 `TargetComp`） | `SAAddConditionalActions.cs:13-31`、`SAAddIRCMessage.cs:21-56` |
| `HN407` | Error | confirmed | 延迟宿主节点缺少 `IRCDaemon` / `FastActionHost` → `InvalidOperationException` | `DelayableActionSystem.cs:129-144` |
| `HN408` | Warning | confirmed | `KillExe ExeName="*"` 结束所有进程 | `SAKillExe.cs:17-31` |
| `HN409` | Error/Warning | confirmed/heuristic | `addRank` / `addRankSilent`（`RunFunction` 或 `missionStart`/`missionEnd`）但工程未声明 `<Faction>`；完全无 `setFaction:` 时为 Error，存在 `setFaction:` 时为 Warning | `MissionFunctions.cs:27-31,51-56`、`ExtensionLoader.cs:83-98`（审计 G-20） |
| `HN410` | Warning | confirmed | `Instantly needsMissionComplete="true"` 在 `currentMission` 为空时 NRE | `SCInstantly.cs:9-16`、`ExtensionLoader.cs:120-128` |
| `HN411` | Error | confirmed | `Delay` 属性不是数字 | `SerializableAction.cs:62-87` |

### 2.5 任务链路 / 断头路（启发式）

| 码 | 级别 | 置信度 | 含义 |
|---|---|---|---|
| `HN601` | Warning | heuristic | `HasFlags` / `OnConnect requiredFlags` 读取的 flag 在全工程没有写入点（`addFlags:`） |
| `HN602` | Info | heuristic | flag 被写入但从未被读取（可能的断头路/未接上的分支） |

> 已知可改进项：`RunFunction` 的命令名（如 `addRank`、`setFaction:`）目前只做固定集合与
> 前缀识别，尚未完整建模 `MissionFunctions.runCommand` 的全部分支；将在模拟器里程碑补全。

---

## 3. 官方校验器 vs 本工具

| 官方 `Run Verification Tests` 行为 | 本工具处理 |
|---|---|
| 纯文本 `Contains("<tag>")` / `Contains("</tag>")` 检查（注释中出现也能骗过） | 使用 CST 解析，检查真实元素与结构；`HN307` 单独保留官方 `</attachments>` 文本检查语义并标注 `official_test` |
| `StartingMission=NONE` 被误报（`File.Exists(folder + "/" + null)`） | `HN105` 仅给 Info 解释，不当作错误 |
| `OS.TestingPassOnly` 改变若干代码路径（如 `addRank` 跳过、`HackerScriptExecuter` 行为、异常聚合） | `HN409` 在消息中明确说明“官方测试通过 ≠ 正常模式运行通过”；模拟器里程碑将提供 Normal/VerificationTests 双模式差异报告 |
| 不校验 Actions/Factions/Themes 语法、不查重复 id/ip、不查路径 | 本工具补齐：`HN4xx`、`HN204/205`、`HN108/109/211` 等 |

---

## 4. 模板（`templates/extension-basic`）

由 `hnx new <dir> --name <name>` 生成，相对旧 VSIX 模板的修正：

- `Missions/Mission-Start.xml` 的 `missionStart`/`missionEnd` 不再调用无 Faction 的 `addRank`
  （改用 `addFlags:extension_started` / `addFlags:extension_complete`），模板通过
  `hnx check` 为 **0 Error / 0 Warning**（仅有 2 条 `HN602` Info）。
- `Nodes/ISP.xml` 带 `<ispSystem/>`（否则 `HN202`）。
- `Nodes/MailServer.xml` 的 `jmail` 带 `<mailServer>`（否则 `HN211`）。
- 提供合法 `Logo.png`（不生成 `Logo.jpg`，避免 `HN103`）。
- 生成后若加 `--git`：初始化仓库（trusted + 显式确认）并写入 `.gitignore`；
  `--initial-commit` 仅在健康检查 0 Error 时提交 `Initial extension scaffold`。

---

## 5. 验证

```bash
cargo test                                # 全部 crate + CLI 集成测试
cargo run -p hnx-cli -- schema verify --decompiled ../_audit/decompiled/hacknet
cargo run -p hnx-cli -- new ../my-ext --name "My Extension"
cargo run -p hnx-cli -- check ../my-ext --format json
cargo run -p hnx-cli -- check fixtures/broken-extension
```

拓扑/链路/时间轴命令：

```bash
cargo run -p hnx-cli -- topo fixtures/topo-demo [--view forward|reverse|both] [--focus <node>]
                                                  [--mission <id>] [--faction <id>] [--depth N]
                                                  [--no-position-near] [--format text|json|mermaid|dot]
cargo run -p hnx-cli -- chain fixtures/topo-demo --mission mainMission [--format text|json|mermaid]
cargo run -p hnx-cli -- timeline fixtures/topo-demo [--mission mainMission] [--format text|json]
```

`fixtures/broken-extension` 是故意的病态样例，覆盖 `HN103/107/202/203/204/205/206/207/209/210/211/302/304/305/307/402/403/404/406/407/408/409/410/601/602`。


---

## 6. 模拟器与双模式差异（`hnx-sim`，M3）

`hnx-sim` 用同一套 `SCHEMA` / `hnx-model` 语义离线运行扩展，事件日志字段：
`seq / at_ms / phase / kind / status / rule / message / doc / span / subject`。
`rule` 复用本手册诊断码（如 `HN409`、`HN406`、`HN407`、`HN202`、`HN402`），模拟器特有代码：

| 代码 | 含义 |
|---|---|
| `SIM_LIMIT` | 事件数/步数触顶（疑似条件动作无限循环） |
| `SIM_FACTION_NOT_FOUND` | `TestingPassOnly=true` 时 `setFaction:` 找不到阵营 → 官方测试路径抛 `NullReferenceException`（正常模式静默返回） |

双模式差异类别（`hnx sim --diff`）：
- `TestPassRuntimeFail`：`VerificationTests` 模式 0 错误、`Normal` 模式有错误（如 `HN409`：`addRank` 无 Faction 在测试模式被 `!OS.TestingPassOnly || currentFaction != null` 跳过，正常模式空引用）；
- `TestFailRuntimeOk`：`VerificationTests` 报错、`Normal` 运行正常（如 `HN105`：`StartingMission=NONE` 被官方 `VerifyExtensionInfo` 误报）。

模拟器不声称能覆盖游戏全部行为，建模边界见 `README.md`；未建模动作记录为 `action_skipped`。
