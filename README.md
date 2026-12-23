<div align="center">
  <img src="docs/assets/banner.svg" alt="HNX Studio banner" width="100%" />

  <h1>HNX Studio</h1>

  <p><strong>面向 Hacknet 扩展开发的 AI 驱动 IDE</strong><br />
  写 XML、查规则、看流程、跑任务、装 Pathfinder、部署进游戏、查日志，全部收进一个窗口。</p>

  <p>
    <img src="https://img.shields.io/badge/license-MIT-3da639?style=flat-square" alt="MIT License" />
    <img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078D6?style=flat-square" alt="Windows 10 | 11" />
    <img src="https://img.shields.io/badge/Rust-2021-dea584?style=flat-square&logo=rust&logoColor=white" alt="Rust" />
    <img src="https://img.shields.io/badge/Tauri-2-24C8DB?style=flat-square&logo=tauri&logoColor=white" alt="Tauri 2" />
    <img src="https://img.shields.io/badge/React-18-61DAFB?style=flat-square&logo=react&logoColor=black" alt="React 18" />
    <img src="https://img.shields.io/badge/AI-OpenAI%20%7C%20Anthropic-8b5cf6?style=flat-square" alt="AI compatible" />
  </p>

  <p>
    <a href="#快速开始">快速开始</a> ·
    <a href="#核心功能">核心功能</a> ·
    <a href="#内置游戏预览器-20">游戏预览器</a> ·
    <a href="#项目流程图">项目流程图</a> ·
    <a href="#ai-助手">AI 助手</a> ·
    <a href="#从源码构建">源码构建</a> ·
    <a href="https://github.com/ctxcode/Hacknet-Extension-IDE/releases">Releases</a>
  </p>
</div>

---

## 这是什么？

**HNX Studio** 是专门为 [Hacknet](https://hacknet-os.com/) 扩展开发设计的桌面 IDE。它不只是“能编辑 XML 的记事本”，而是把扩展作者真正需要的整条工作流搬进同一个窗口：

- 写 XML 时有**无损编辑、表单、动作/条件编辑器、代码跳转、重命名、搜索替换**；
- 写完立刻有**基于真实游戏规则的诊断、修复建议、发布前体检**；
- 想看整体结构？有**项目级流程图**，从开局任务一路看到条件动作、脚本和 flag 流转；
- 想测试任务却不想反复开关游戏？有**内置游戏预览器 2.0**：虚拟终端、任务、节点、flag、条件追踪、延迟队列，在 IDE 里直接调试；
- 还能直接用 **AI 助手**生成、修改、解释、修复扩展，并让 AI 结合当前诊断、流程和预览状态给出修改建议；
- 最后通过 **Pathfinder 一键安装/部署/启动真游戏/高亮日志**完成验收。

> 目标很简单：**让扩展作者少在“改一行 -> 关游戏 -> 重开 -> 再试”之间来回折腾。**

---

## 为什么选择 HNX Studio？

| | 你能得到什么 |
|---|---|
| **AI 原生工作流** | 自然语言生成/修改扩展，工具调用、三档权限、`@` 引用文件、上下文压缩、多会话、重新生成、停止、MCP 扩展。 |
| **内置游戏预览器 2.0** | 不启动真实 Hacknet、不占端口，直接在 IDE 里跑任务链、终端命令、节点、flag、条件动作和延迟触发。 |
| **项目级流程图** | 自动构建 `ExtensionInfo -> Mission -> Actions -> Script` 全项目流程，标出缺失引用、不可达文件、循环、未写入 flag；支持拖拽布局、Mermaid 导出、AI 解读与修复。 |
| **可信规则诊断** | 纯 Rust 规则引擎，内置 172 条反编译源码引用与 25+ 诊断码，覆盖 XML 结构、flag、路径、节点、动作、任务链、发布前体检。 |
| **开箱即用的环境** | Steam 自动扫描、Pathfinder 内置/下载安装、启动器分类、一键部署扩展、启动游戏、日志高亮。 |
| **安全与可控** | 工作区信任模型（未信任只读）、AI 写入/命令分级确认、安全加固的 Git 服务、本地历史、回收站、备份快照。 |
| **无 GPL 依赖** | Rust + Tauri + React 技术栈；纯 Rust 解析 .NET 元数据，不依赖 Mono.Cecil / csc，也不引入 FFmpeg/Qt 的 GPL 风险。 |
| **中文优先，主题所见即所得** | 完整中文界面；主题编辑器直接预览配色、场景、图片和音频。 |

---

## 核心功能

### 内置游戏预览器 2.0

这是 HNX Studio 的“调试主场”。它用规则引擎在 IDE 内模拟游戏运行时，**不需要启动真实 Hacknet，也不会占用游戏进程**。

- **交互式虚拟终端**：支持 `help`、`status`、`nodes`、`scan`、`discover`、`probe`、`connect`、`disconnect`、`missions`、`goals`、`goal`、`complete`、`flags`、`flag`、`unflag`、`pending`、`tick`、`cmd`、`goto`、`conditions`、`events`、`errors` 等命令。
- **任务调试**：任务列表、当前目标、`nextMission` / `LoadMission` 推进；可以**从任意任务直接开始预览**（任务列表点 `▶ 从这开始`），终端也可以用 `goto` 在任务间切换。
- **节点与 Daemon 状态**：已发现节点、可见性、`probe`、连接/断开、`ShowNode / HideNode / CrashComputer` 等效果都能在预览里体现。
- **条件追踪**：新增「条件」页签，直接告诉你某条条件为什么没触发，例如：
  - `等待 flag: never_set`
  - `等待连接节点：advComp`
  - `已连接，但仍等待 flag：...`
  - `可触发（等待下一次检查）`
  
  缺失的 flag 会标红，点击条件直接跳到对应 XML 行。
- **延迟动作队列 + 虚拟时钟**：查看还有多久触发，支持单步推进、自动运行、`tick` 加速。
- **源码联动**：错误和事件都带文件/行号，点击直接定位；修改源码后提示“源码已修改”，一键「重载预览」。
- **AI 分析与修复**：把当前任务、目标、flag、节点、延迟队列、待触发条件、错误和最近事件整理给 AI；报错旁可直接点「让 AI 修复」。

常用终端命令示例：

```text
help
missions
goal 1
complete
flags
conditions
tick 5s
goto #2
errors
```

### 项目流程图

把整个扩展的“主线”画出来，适合排查“这个任务为什么没接上”“这个动作文件为什么没被加载”“这个 flag 到底谁写的”：

- 自动读取 `ExtensionInfo` 的入口、`StartingMission`、任务 `nextMission`、`LoadMission`、条件动作 `loadConditionalActions` / `AddConditionalActions`、`LaunchHackScript`。
- 统计 flag 的写入、移除、读取，并生成跨节点关联。
- 自动检测：缺失引用、不可达任务/动作文件、`nextMission` 循环、读取但从未写入的 flag、缺少 `nextMission` 等流程问题。
- 支持滚轮缩放、拖拽平移、拖拽节点并持久化布局到 `.hnx/flow-layout.json`、适应画布、恢复自动布局、搜索高亮。
- 点击问题或节点可定位源码；支持一键「AI 解读」、节点右键/详情「问 AI」、复制 Mermaid 源码。

### AI 助手

- 兼容 OpenAI / Anthropic 格式接口，可配置 Base URL、API Key、模型。
- 支持工具调用与三档权限：只读 / 确认后写入 / 自动批准写入；终端命令工具默认关闭，逐次批准。
- `@` 引用文件/目录带入上下文，支持上下文压缩、多会话历史、重新生成、停止生成、复制回复、深度思考、Token 统计。
- 支持 MCP。
- 深度联动诊断、流程、预览：错误和流程问题可以直接生成修复提示词交给 AI，AI 修改后再用预览器验证。

### 无损 XML 编辑与扩展编写

- 基于 CST 的无损 XML 解析，编辑只产生最小文本差异，未编辑部分保持字节不变。
- XML 大纲、表单双向同步、动作/条件编辑器、可视化动作图。
- 补全、悬停、诊断、快速修复、重命名符号、全局搜索/替换、格式化、文件新建/骨架生成/重命名/删除。
- 拓扑视图、三层链路、时间轴、事件模拟、双模式差异、模组面板、发布前体检。
- 代码片段库、模板库、命令面板、多页签停靠布局、面板找回菜单。
- 主题所见即所得预览：配色、场景、图片、音频。

### Pathfinder 与真机验证

- 自动扫描 Steam 安装位置和常见启动器候选。
- 支持内置或下载安装 Pathfinder，一键部署扩展到游戏目录。
- 一键启动真实 Hacknet，实时查看并按级别高亮日志。
- 保留最终真机验收入口：日常用内置预览器快速迭代，关键时刻再进真游戏确认。

### 安全、备份与 Git

- 工作区信任模型：未信任项目强制只读。
- 本地历史、回收站、备份快照与差异恢复。
- 安全加固的 Git 服务：控制参数、限制工作区、信任级别控制，避免任意命令执行。
- AI 写入/终端命令均需授权；预览器和静态分析默认不执行扩展代码。

---

## 快速开始

### 下载安装

1. 打开 [Releases](https://github.com/ctxcode/Hacknet-Extension-IDE/releases) 下载最新 Windows 安装包或便携版。
2. 运行安装程序，或解压便携版后启动 `HNX Studio.exe`。
3. 在 IDE 中打开你的 Hacknet 扩展目录（包含 `ExtensionInfo.xml`）。
4. 首次打开会提示信任工作区；未信任时只能查看，不能写入。

> 系统要求：Windows 10/11 x64，WebView2 Runtime（Windows 11 通常已自带）。

### 30 秒上手

1. 打开扩展后，在底部工具页签打开 **流程**，先看整个扩展的任务和动作链路。
2. 打开 **预览**，输入 `missions` 或 `help`，用 `complete` / `goto` / `tick` 调试任务。
3. 在右侧 **AI 助手** 中配置你的模型接口，直接让它解释或修复诊断/流程/预览里的问题。
4. 需要真机验证时，打开 **游戏** 页签，安装/定位 Pathfinder，部署并启动 Hacknet 查看日志。

---

## 从源码构建

前置依赖：

- Rust stable（2021 edition）
- Node.js 18+
- Windows WebView2 Runtime
- 可选：NSIS（仅制作安装包需要）

```powershell
git clone https://github.com/ctxcode/Hacknet-Extension-IDE.git
cd Hacknet-Extension-IDE

# 1. 运行 Rust 核心单元测试
cargo test --workspace --lib

# 2. 构建前端
cd desktop
npm install
npm run build

# 3. 构建桌面端可执行文件（不打包安装器）
npm run tauri build -- --no-bundle
```

产物位于 `desktop/src-tauri/target/release/`（包括 `HNX Studio.exe`）。

开发模式：

```powershell
cd desktop
npm run tauri dev
```

---

## 项目结构

```text
.
├─ crates/
│  ├─ hnx-text/       无损文本、行列索引、最小编辑
│  ├─ hnx-xml/        无损 XML CST 解析
│  ├─ hnx-schema/     内置 schema、覆盖层、模组预设、内置 exe 真值表
│  ├─ hnx-model/      扩展工程模型与 flag 使用统计
│  ├─ hnx-diag/       规则诊断、体检清单、忽略规则
│  ├─ hnx-topo/       拓扑分析
│  ├─ hnx-timeline/   事件时间轴
│  ├─ hnx-sim/        事件模拟引擎
│  ├─ hnx-mod/        纯 Rust .NET 元数据解析（不依赖 Mono.Cecil/csc）
│  ├─ hnx-git/        安全加固 Git 服务
│  ├─ hnx-assets/     模板、导入导出 zip
│  ├─ hnx-workspace/  工作区服务、编辑/补全/修复/流程/预览等核心能力
│  └─ hnx-cli/        命令行工具
├─ desktop/
│  ├─ src/            React + TypeScript 界面、预览器、流程图、AI 助手等
│  └─ src-tauri/      Tauri 后端命令、AI、游戏启动、MCP、更新器
├─ rules/             诊断规则与 schema
└─ docs/              设计与使用文档
```

---

## 常见问题

**Q：用预览器还需要先安装 Hacknet 或 Pathfinder 吗？**  
不需要。内置预览器使用规则引擎在 IDE 内模拟任务、节点、flag、条件与延迟队列；只有真机部署、启动游戏和日志查看才需要本机游戏与 Pathfinder。

**Q：预览器和真实游戏完全一致吗？**  
它覆盖扩展开发中最常调试的任务链、条件动作、flag、节点可见性、阵营/rank、延迟触发等规则，适合快速迭代和定位问题；最终发布前仍建议用真机启动做一次验收。

**Q：会改动我的扩展文件吗？**  
只有在你明确编辑并保存时才会写入，且使用最小文本差异；未信任的工作区强制只读。另有本地历史、回收站和备份快照可恢复。

**Q：AI 会自动改我的代码吗？**  
取决于权限档位：默认需要确认；可以设置为自动批准写入，也可以完全只读。AI 终端命令工具默认关闭、逐次批准。

**Q：支持哪些 AI 服务？**  
任何兼容 OpenAI / Anthropic Chat Completions 格式的服务，只需在设置中填写 Base URL、API Key 和模型名。

**Q：为什么不直接把真实 Hacknet 嵌进 IDE？**  
真游戏依赖外部安装、窗口捕获和不稳定进程，反而不适合高频调试。HNX Studio 选择内置规则预览器 + 真机一键启动的组合，兼顾速度与最终验收。

---

## Roadmap

- [x] 项目级流程图（自动布局、问题检测、布局持久化、Mermaid 导出、AI 解读与修复）
- [x] 内置游戏预览器 2.0（虚拟终端、任务/节点/flag/条件追踪、延迟队列、任意任务开始、AI 分析）
- [x] 无损 XML 编辑、诊断、快速修复、发布前体检
- [x] AI 助手（工具调用、权限分级、上下文压缩、多会话、MCP）
- [x] Pathfinder 扫描/安装/部署/启动/日志高亮
- [ ] 发布向导（暂存副本 → 复扫 → 排除/未检查清单 → 确认发布）
- [ ] 外部文件变更监听与冲突合并、崩溃恢复副本
- [ ] 真机任务级中途测试与状态回传
- [ ] 预览器继续扩展：文件系统、Daemon 交互、邮件/任务面板
- [ ] 更完整的英文界面与文档

---

## 参与贡献

欢迎提交 Issue、功能建议和 Pull Request：

- 遇到 Bug 请尽量附上：Windows 版本、HNX Studio 版本、复现步骤、相关 XML 片段或错误信息。
- 新功能建议请说明使用场景，而不只是“加个按钮”。
- 提交代码前请至少运行：

```powershell
cargo test --workspace --lib
cd desktop
npm run build
```

如果 HNX Studio 对你有帮助，欢迎点一个 Star，让更多 Hacknet 扩展作者看到它。

---

## English Overview

**HNX Studio** is an AI-powered desktop IDE for building, debugging and testing Hacknet extensions on Windows.

Highlights:

- **AI Assistant**: OpenAI/Anthropic-compatible endpoints, tool calling, permission tiers, `@` file context, context compression, multi-session chats and MCP support.
- **Built-in Game Preview 2.0**: an interactive rule-based runtime with a virtual terminal, missions, nodes, flags, condition tracing, delayed actions and a virtual clock — debug without launching the real game.
- **Project Flow Canvas**: full-project flow from `ExtensionInfo` to missions, conditional actions and scripts, with issue detection, draggable persisted layout, Mermaid export and AI explanation/fix prompts.
- **Trusted diagnostics**: pure-Rust rules with source references, quick fixes and a preflight checklist.
- **One-click environment**: Steam/Pathfinder detection, install, deploy, launch the real game and highlighted logs.
- **Safety first**: workspace trust levels, read-only untrusted mode, AI write/command approvals, hardened Git service, local history, trash and backups.
- **No GPL dependencies**: Rust + Tauri + React, with a pure-Rust .NET metadata parser.

Quick build:

```powershell
git clone https://github.com/ctxcode/Hacknet-Extension-IDE.git
cd Hacknet-Extension-IDE
cargo test --workspace --lib
cd desktop
npm install
npm run build
npm run tauri build -- --no-bundle
```

---

## License

[MIT](LICENSE) © HNX Studio contributors.

> HNX Studio is an independent community project and is **not affiliated with Team Fractal Alligator**. Hacknet is a trademark of its respective owner. Third-party components remain under their own licenses (see `desktop/packaging/vendor/` for bundled Pathfinder license information).
