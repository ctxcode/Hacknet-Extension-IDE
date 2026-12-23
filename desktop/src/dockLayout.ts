import type { BoxBase, LayoutBase, PanelBase, TabBase } from "rc-dock";

/**
 * 停靠布局在本机的持久化键（与 hnx.settings.v1 分开存）。
 * v3：默认布局改为「左资源树｜中上编辑器 + 下工具页签｜右 AI 助手通高」，旧存档自动回退到新默认。
 * v4：工具页签新增「流程」（全项目流程图），让旧布局也默认带上新页签。
 * v5：工具页签新增「预览」（内置游戏预览器）。
 */
export const DOCK_STORAGE_KEY = "hnx.dock.v5";

export type DockPresetId = "standard" | "writing" | "debug";

export interface DockPresetMeta {
  id: DockPresetId;
  label: string;
  hint: string;
}

export const DOCK_PRESETS: DockPresetMeta[] = [
  {
    id: "standard",
    label: "标准布局",
    hint: "左资源树 · 中上编辑器 + 下工具页签（诊断/体检/拓扑…） · 右侧 AI 助手通高",
  },
  {
    id: "writing",
    label: "写作模式",
    hint: "右侧 AI 助手通高，底部只保留诊断 / 模拟",
  },
  {
    id: "debug",
    label: "调试模式",
    hint: "底部放大诊断 / 模拟，右侧上工具页签、下 AI 助手",
  },
];

/** 必须始终在布局里的页签：旧存档或被改坏的数据缺了它们就回退默认布局（AI 助手不会丢）。 */
const REQUIRED_TAB_IDS = ["tree", "editor", "ai"];

const TOOL_TAB_IDS = ["preflight", "topo", "chain", "flow", "preview", "timeline", "mods", "backup"] as const;

const toolTabs = (): TabBase[] => TOOL_TAB_IDS.map((id) => ({ id }));

// 说明：rc-dock 运行时支持面板/分区的 minWidth / minHeight，但 PanelBase / BoxBase
// 的类型声明里没写，因此下面用不显式标注返回类型的工厂函数构造，最后统一断言成 LayoutBase。

function treePanel() {
  return {
    id: "panel-tree",
    group: "tree",
    tabs: [{ id: "tree" }],
    size: 228,
    minWidth: 170,
    minHeight: 160,
  };
}

function editorPanel(size = 560) {
  return {
    id: "panel-editor",
    group: "editor",
    tabs: [{ id: "editor" }],
    size,
    minWidth: 340,
    minHeight: 200,
  };
}

function aiPanel(size: number) {
  return {
    id: "panel-ai",
    group: "tool",
    tabs: [{ id: "ai" }],
    size,
    minWidth: 300,
    minHeight: 220,
  };
}

function toolsPanel(size: number) {
  return {
    id: "panel-tools",
    group: "tool",
    tabs: toolTabs(),
    activeId: "preflight",
    size,
    minWidth: 260,
    minHeight: 120,
  };
}

/** 底部工具区：诊断 / 模拟 / 体检 / 拓扑 / 链路 / 时间轴 / 模组 / 备份。 */
function bottomToolsPanel(size: number, activeId = "diag") {
  return {
    id: "panel-bottom",
    group: "tool",
    tabs: [
      { id: "diag" },
      { id: "sim" },
      { id: "preflight" },
      { id: "topo" },
      { id: "chain" },
      { id: "flow" },
      { id: "preview" },
      { id: "timeline" },
      { id: "mods" },
      { id: "backup" },
    ],
    activeId,
    size,
    minWidth: 320,
    minHeight: 150,
  };
}

/** 默认（标准）布局：左资源树；中间上编辑器、下工具页签；右侧 AI 助手通高。 */
function standardLayout() {
  return {
    dockbox: {
      mode: "horizontal" as const,
      children: [
        treePanel(),
        {
          id: "box-center",
          mode: "vertical" as const,
          size: 640,
          minWidth: 340,
          children: [editorPanel(560), bottomToolsPanel(290, "diag")],
        },
        aiPanel(440),
      ],
    },
  };
}

/** 写作模式：AI 助手在右侧通高，底部只保留诊断 / 模拟，界面更清爽。 */
function writingLayout() {
  return {
    dockbox: {
      mode: "horizontal" as const,
      children: [
        treePanel(),
        {
          id: "box-center",
          mode: "vertical" as const,
          size: 620,
          minWidth: 340,
          children: [
            editorPanel(620),
            {
              id: "panel-bottom",
              group: "tool",
              tabs: [{ id: "diag" }, { id: "sim" }],
              activeId: "diag",
              size: 230,
              minWidth: 320,
              minHeight: 130,
            },
          ],
        },
        aiPanel(480),
      ],
    },
  };
}

/** 调试模式：底部放大的诊断 / 模拟页签；右侧上工具页签、下 AI 助手。 */
function debugLayout() {
  return {
    dockbox: {
      mode: "horizontal" as const,
      children: [
        treePanel(),
        {
          id: "box-center",
          mode: "vertical" as const,
          size: 620,
          minWidth: 340,
          children: [
            editorPanel(480),
            {
              id: "panel-bottom",
              group: "tool",
              tabs: [{ id: "diag" }, { id: "sim" }],
              activeId: "diag",
              size: 340,
              minWidth: 320,
              minHeight: 180,
            },
          ],
        },
        {
          id: "box-right",
          mode: "vertical" as const,
          size: 460,
          minWidth: 290,
          children: [toolsPanel(300), aiPanel(340)],
        },
      ],
    },
  };
}

export function buildDockLayout(preset: DockPresetId): LayoutBase {
  switch (preset) {
    case "writing":
      return writingLayout() as unknown as LayoutBase;
    case "debug":
      return debugLayout() as unknown as LayoutBase;
    default:
      return standardLayout() as unknown as LayoutBase;
  }
}

function collectTabIds(node: unknown, out: Set<string>): void {
  if (!node || typeof node !== "object") return;
  const n = node as { tabs?: unknown; children?: unknown };
  if (Array.isArray(n.tabs)) {
    for (const tab of n.tabs) {
      const id = (tab as { id?: unknown } | null)?.id;
      if (typeof id === "string") out.add(id);
    }
  }
  if (Array.isArray(n.children)) {
    for (const child of n.children) collectTabIds(child, out);
  }
}

/** 布局里出现过的全部页签 id（含浮动 / 最大化层）。 */
export function layoutTabIds(layout: LayoutBase): Set<string> {
  const out = new Set<string>();
  collectTabIds(layout.dockbox, out);
  collectTabIds(layout.floatbox, out);
  collectTabIds(layout.windowbox, out);
  collectTabIds(layout.maxbox, out);
  return out;
}

/** 读取本机保存的停靠布局；缺页签、结构损坏或解析失败时返回 null（回退默认布局）。 */
export function loadSavedDockLayout(): LayoutBase | null {
  try {
    const raw = localStorage.getItem(DOCK_STORAGE_KEY);
    if (!raw) return null;
    const data = JSON.parse(raw) as LayoutBase;
    if (!data || typeof data !== "object" || !data.dockbox || !Array.isArray(data.dockbox.children)) {
      return null;
    }
    const ids = layoutTabIds(data);
    if (!REQUIRED_TAB_IDS.every((id) => ids.has(id))) return null;
    return data;
  } catch {
    return null;
  }
}

export function saveDockLayout(layout: LayoutBase): void {
  try {
    localStorage.setItem(DOCK_STORAGE_KEY, JSON.stringify(layout));
  } catch {
    /* 存储不可用时只在本次会话生效 */
  }
}

/**
 * 在停靠树里按分组找第一个面板（用于把被关闭的页签重新加回同组面板）。
 * `ignoreSoleTabId`：跳过只包含该页签的面板（例如只有 AI 助手的右侧面板，不把工具页签塞进 AI 面板）。
 */
export function findPanelByGroup(
  root: BoxBase | PanelBase | undefined,
  group: string,
  excludeTabId?: string,
  ignoreSoleTabId?: string,
): { id?: string } | null {
  if (!root) return null;
  if ("tabs" in root) {
    const hasOther = root.tabs.some((t) => t.id !== excludeTabId);
    const soleIgnored =
      ignoreSoleTabId != null && root.tabs.every((t) => t.id === ignoreSoleTabId || t.id === excludeTabId);
    if (root.group === group && hasOther && !soleIgnored) {
      return root;
    }
    return null;
  }
  for (const child of root.children) {
    const hit = findPanelByGroup(child, group, excludeTabId, ignoreSoleTabId);
    if (hit) return hit;
  }
  return null;
}
