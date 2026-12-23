import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { ReactElement } from "react";
import DockLayout from "rc-dock";
import type { DockContext, LayoutBase, PanelData, TabBase, TabDefinitions, TabGroup } from "rc-dock";
import { api, DirtyDoc, isTauri } from "./api";
import type {
  AnalysisSnapshot,
  Diagnostic,
  FileEdit,
  FileNode,
  GameStatus,
  GitStatus,
  LineHint,
  ReplaceResult,
  RestoreResult,
  Span,
  SymbolRenameResult,
  UpdateInfo,
  WorkspaceInfo,
} from "./types";
import { CodeEditor, CmDiagSpec, JumpTarget } from "./components/CodeEditor";
import { FileTree, flattenTree, NewDocKind } from "./components/FileTree";
import { DiagnosticsPanel, docForSpan } from "./components/DiagnosticsPanel";
import { TopoGraph } from "./components/TopoGraph";
import { ChainPanel } from "./components/ChainPanel";
import { TimelinePanel } from "./components/TimelinePanel";
import { FlowPanel } from "./components/FlowPanel";
import { PreviewPanel } from "./components/PreviewPanel";
import { SimPanel } from "./components/SimPanel";
import { ModsPanel } from "./components/ModsPanel";
import { FormPanel } from "./components/FormPanel";
import { ActionEditor } from "./components/ActionEditor";
import { BackupPanel } from "./components/BackupPanel";
import { AudioPlayer } from "./components/AudioPlayer";
import { ThemePreview } from "./components/ThemePreview";
import { GitPanel } from "./components/GitPanel";
import { GitOnboarding } from "./components/GitOnboarding";
import { QuickJump, JumpItem } from "./components/QuickJump";
import { CommandPalette, PaletteCommand } from "./components/CommandPalette";
import { PreflightPanel } from "./components/PreflightPanel";
import { RenameSymbolModal } from "./components/RenameSymbolModal";
import { LocalHistoryModal } from "./components/LocalHistoryModal";
import { SettingsPanel } from "./components/SettingsPanel";
import { AiPanel } from "./components/AiPanel";
import { GamePanel } from "./components/GamePanel";
import { useAiChat } from "./useAiChat";
import {
  buildDockLayout,
  DOCK_PRESETS,
  findPanelByGroup,
  loadSavedDockLayout,
  saveDockLayout,
} from "./dockLayout";
import type { DockPresetId } from "./dockLayout";
import { WelcomeScreen, WorkspaceModal } from "./components/Welcome";
import { SearchPanel } from "./components/SearchPanel";
import { SnippetLibrary } from "./components/SnippetLibrary";
import { applyUiTheme } from "./themes";
import { UpdateModal } from "./components/UpdateModal";
import { loadSettings, saveSettings } from "./settings";
import { loadRecent, pushRecent, saveRecent, RecentProject } from "./recent";

interface TabState {
  path: string;
  text: string;
  savedText: string;
  externalNonce: number;
  /** `theme` 是主题文件的配色预览，`audio` 是音乐试听。 */
  mode: "code" | "form" | "theme" | "audio";
}

const AUDIO_RE = /\.(ogg|oga|mp3|wav|flac|m4a|aac)$/i;

function isAudioPath(path: string): boolean {
  return AUDIO_RE.test(path);
}

type ToastKind = "info" | "error" | "ok";

/** 与后端 `classify_rel` 对齐：哪些文件有表单视图。 */
function formKindFor(path: string): string | null {
  const lower = path.replace(/\\/g, "/").toLowerCase();
  if (lower === "extensioninfo.xml") return "extension_info";
  const first = lower.split("/")[0];
  if (!lower.endsWith(".xml")) return null;
  if (first === "nodes") return "node";
  if (first === "missions") return "mission";
  if (first === "themes") return "theme";
  if (first === "people") return "people";
  if (first === "actions") return "actions";
  return null;
}

/** 树里所有路径（含目录），用于生成不重名的默认文件名/目录名。 */
function collectTreePaths(node: FileNode | null): Set<string> {
  const out = new Set<string>();
  if (!node) return out;
  const walk = (n: FileNode) => {
    if (n.path) out.add(n.path.toLowerCase());
    n.children.forEach(walk);
  };
  walk(node);
  return out;
}

/** 不同目录下「新建文件…」的默认文件名。 */
function defaultNewFileName(dir: string): string {
  const first = dir.replace(/\\/g, "/").split("/").filter(Boolean)[0]?.toLowerCase() ?? "";
  switch (first) {
    case "nodes":
      return "newNode.xml";
    case "missions":
      return "newMission.xml";
    case "actions":
      return "newAction.xml";
    case "factions":
      return "newFaction.xml";
    case "themes":
      return "newTheme.xml";
    case "people":
      return "newPerson.xml";
    case "hackerscripts":
      return "newScript.txt";
    default:
      return "new-file.txt";
  }
}

function posAt(text: string, line: number, colUtf16: number): number {
  let idx = 0;
  let cur = 1;
  while (cur < line) {
    const nl = text.indexOf("\n", idx);
    if (nl < 0) return text.length;
    idx = nl + 1;
    cur++;
  }
  const nl = text.indexOf("\n", idx);
  const lineEnd = nl < 0 ? text.length : nl;
  return Math.max(idx, Math.min(lineEnd, idx + Math.max(0, colUtf16 - 1)));
}

/** 光标所在位置的 XML 标签链（用于面包屑的符号段）。 */
function xmlTagChainAt(text: string, offset: number): { name: string; offset: number }[] {
  const head = text.slice(0, Math.max(0, Math.min(offset, text.length)));
  const re = /<(\/?)([A-Za-z_][\w.:-]*)([^>]*?)(\/?)>/g;
  const stack: { name: string; offset: number }[] = [];
  let m: RegExpExecArray | null;
  while ((m = re.exec(head))) {
    const closing = m[1] === "/";
    const name = m[2];
    const selfClosing = m[4] === "/";
    if (closing) {
      const idx = stack.map((s) => s.name).lastIndexOf(name);
      if (idx >= 0) stack.length = idx;
    } else if (!selfClosing) {
      stack.push({ name, offset: m.index });
    }
  }
  return stack;
}

/** 顶栏「面板」菜单里的条目：已关闭的面板可从这里重新打开 / 聚焦。 */
const PANEL_MENU_ITEMS: { id: string; label: string }[] = [
  { id: "ai", label: "AI 助手" },
  { id: "diag", label: "诊断" },
  { id: "sim", label: "模拟" },
  { id: "preflight", label: "发布前体检" },
  { id: "topo", label: "拓扑" },
  { id: "chain", label: "链路" },
  { id: "timeline", label: "时间轴" },
  { id: "flow", label: "流程" },
  { id: "preview", label: "预览" },
  { id: "mods", label: "模组" },
  { id: "backup", label: "备份" },
];

/** 工具面板右上角的明确按钮：最大化 / 还原当前面板（再点一次还原）。 */
function ToolPanelExtra(panel: PanelData, context: DockContext) {
  const isMax = panel.parent?.mode === "maximize";
  return (
    <button
      className="dock-hdr-btn"
      title={isMax ? "还原面板大小" : "最大化此面板（再点一次还原）"}
      onClick={(e) => {
        e.stopPropagation();
        context.dockMove(panel, null, "maximize");
      }}
    >
      {isMax ? "⤡ 还原" : "⤢ 最大化"}
    </button>
  );
}

export default function App() {
  const [ws, setWs] = useState<WorkspaceInfo | null>(null);
  const [tree, setTree] = useState<FileNode | null>(null);
  const [tabs, setTabs] = useState<TabState[]>([]);
  const tabsRef = useRef<TabState[]>(tabs);
  tabsRef.current = tabs;
  const [activePath, setActivePath] = useState<string | null>(null);
  const activePathRef = useRef<string | null>(activePath);
  activePathRef.current = activePath;
  /** 最近关闭的标签页（Ctrl+Shift+T 重开）。 */
  const closedTabsRef = useRef<string[]>([]);
  /** 界面主题 id（见 src/themes.ts），只存本机。 */
  const [uiTheme, setUiTheme] = useState<string>(
    () => localStorage.getItem("hnx.uiTheme") ?? "graphite",
  );
  useEffect(() => {
    applyUiTheme(uiTheme);
    localStorage.setItem("hnx.uiTheme", uiTheme);
  }, [uiTheme]);
  /** 编辑区切换文件/视图时的淡入过渡（仅重播 CSS 动画，不重建编辑器，避免丢失撤销记录）。 */
  const centerPaneRef = useRef<HTMLElement | null>(null);
  /** 界面缩放（Ctrl+= / Ctrl+- / Ctrl+0）。 */  const [zoom, setZoom] = useState<number>(() => {
    const raw = Number(localStorage.getItem("hnx.zoom"));
    return Number.isFinite(raw) && raw >= 0.7 && raw <= 1.6 ? raw : 1;
  });
  useEffect(() => {
    document.body.style.zoom = String(zoom);
    localStorage.setItem("hnx.zoom", String(zoom));
  }, [zoom]);
  const [snapshot, setSnapshot] = useState<AnalysisSnapshot | null>(null);
  const [analyzing, setAnalyzing] = useState(false);
  const [analyzedAt, setAnalyzedAt] = useState<string>("");
  const [analysisError, setAnalysisError] = useState("");
  const [selectedModPath, setSelectedModPath] = useState<string | null>(null);
  const [git, setGit] = useState<GitStatus | null>(null);
  const [gitOpen, setGitOpen] = useState(false);
  const [wsModal, setWsModal] = useState(false);
  const [quickJumpOpen, setQuickJumpOpen] = useState(false);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [renameSpec, setRenameSpec] = useState<{ kind: "node_id" | "mission_id" | "flag"; old: string } | null>(null);
  const [historyFor, setHistoryFor] = useState<string | null>(null);
  const [reveal, setReveal] = useState<{ path: string; nonce: number } | null>(null);
  const [onboarding, setOnboarding] = useState<{ kind: "create" | "import" } | null>(null);
  const [snoozeBanner, setSnoozeBanner] = useState(false);
  const [jump, setJump] = useState<JumpTarget | null>(null);
  const [cursor, setCursor] = useState({ line: 1, col: 1 });
  const [toast, setToast] = useState<{ msg: string; kind: ToastKind; id: number } | null>(null);
  const [contextInfo, setContextInfo] = useState<{ context: string; note: string | null } | null>(null);
  /** 编辑器右侧的 XML 大纲面板。 */
  const [outlineOpen, setOutlineOpen] = useState(false);
  const [lenses, setLenses] = useState<LineHint[]>([]);
  const [simSignal, setSimSignal] = useState<{ nonce: number; mode: "normal" | "verification" | "diff" } | null>(null);
  const [treeNonce, setTreeNonce] = useState(0);
  const [backupNonce, setBackupNonce] = useState(0);
  const [booting, setBooting] = useState(true);
  const [settings, setSettings] = useState(loadSettings);
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  useEffect(() => {
    document.documentElement.dataset.motion = settings.motion;
    document.documentElement.dataset.density = settings.density;
  }, [settings.motion, settings.density]);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [recent, setRecent] = useState<RecentProject[]>(loadRecent);
  const [gameOpen, setGameOpen] = useState(false);
  const [renamingPath, setRenamingPath] = useState<string | null>(null);
  const [searchOpen, setSearchOpen] = useState(false);
  const [snippetOpen, setSnippetOpen] = useState(false);
  const [panelMenuOpen, setPanelMenuOpen] = useState(false);
  const [insertRequest, setInsertRequest] = useState<{ text: string; nonce: number } | null>(null);
  /** 停靠布局：初始布局只在挂载时读一次（之后由 rc-dock 自己维护并写回 localStorage）。 */
  const dockRef = useRef<DockLayout | null>(null);
  const dockInitialLayout = useMemo<LayoutBase>(
    () => loadSavedDockLayout() ?? buildDockLayout("standard"),
    // 工作区切换 / 重新打开时重新读取最近保存的布局
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [ws?.root],
  );
  const dockSaveTimer = useRef<number | null>(null);
  const handleDockLayoutChange = useCallback((newLayout: LayoutBase, currentTabId?: string, direction?: string) => {
    if (dockSaveTimer.current != null) window.clearTimeout(dockSaveTimer.current);
    dockSaveTimer.current = window.setTimeout(() => {
      dockSaveTimer.current = null;
      saveDockLayout(newLayout);
    }, 240);
    // 页签被关掉后提示可以从哪里重新打开（顶栏「面板」菜单 / 命令面板）
    if (direction === "remove" && currentTabId) {
      const label = PANEL_MENU_ITEMS.find((p) => p.id === currentTabId)?.label;
      if (label) {
        setToast({
          msg: `已关闭「${label}」：可从顶栏「面板」菜单随时重新打开`,
          kind: "info",
          id: Date.now(),
        });
      }
    }
  }, []);
  /**
   * 拖动期间冻结传给 rc-dock 的 tabs 引用：
   * rc-dock 在 tabs 引用变化时会克隆面板/页签对象；若此时正在拖动页签，
   * 拖放结束时会拿着旧对象找不到来源面板，导致页签变成“复制”而不是移动。
   * 监听 body.dock-dragging 类（rc-dock 自己在拖动时加上），拖动结束后再补一次渲染刷新内容。
   */
  const dockDragRef = useRef(false);
  const dockTabsRef = useRef<TabDefinitions | null>(null);
  const [, setDockEpoch] = useState(0);
  useEffect(() => {
    let was = false;
    const sync = () => {
      const now = document.body.classList.contains("dock-dragging");
      if (now === was) return;
      was = now;
      dockDragRef.current = now;
      if (!now) setDockEpoch((n) => n + 1);
    };
    sync();
    const obs = new MutationObserver(sync);
    obs.observe(document.body, { attributes: true, attributeFilter: ["class"] });
    return () => obs.disconnect();
  }, []);
  /** 聚焦停靠页签；若页签已被关闭（只有工具页签可关闭），重新并回工具面板。 */
  const revealDockTab = useCallback((id: string) => {
    const dock = dockRef.current;
    if (!dock) return;
    if (dock.find(id)) {
      dock.updateTab(id, null, true);
      return;
    }
    const layout = dock.getLayout();
    // 1) 底部工具面板还在：并进去
    const bottom = dock.find("panel-bottom");
    if (bottom && "tabs" in bottom) {
      dock.dockMove({ id } as TabBase, "panel-bottom", "middle");
      return;
    }
    // 2) 其他工具页签面板（跳过只有 AI 助手的右侧面板）
    const toolPanel =
      findPanelByGroup(layout.dockbox, "tool", id, "ai") ?? findPanelByGroup(layout.floatbox, "tool", id, "ai");
    if (toolPanel?.id) {
      dock.dockMove({ id } as TabBase, toolPanel.id, "middle");
      return;
    }
    // 3) 工具面板整个被关掉了：在编辑器下方重新开一个
    if (dock.find("panel-editor")) {
      dock.dockMove({ id } as TabBase, "panel-editor", "bottom");
      return;
    }
    // 4) 兜底：浮动窗口
    dock.dockMove({ id } as TabBase, null, "float");
  }, []);
  const [updateInfo, setUpdateInfo] = useState<UpdateInfo | null>(null);
  const [updateOpen, setUpdateOpen] = useState(false);
  const updateCheckedRef = useRef(false);
  const [gameStatus, setGameStatus] = useState<GameStatus>({
    running: false,
    pid: null,
    extension: null,
    log_path: null,
    error_lines: 0,
  });

  useEffect(() => {
    saveSettings(settings);
  }, [settings]);

  // 启动时静默检查更新；有新版本则弹窗询问，失败不打扰用户。
  useEffect(() => {
    if (!isTauri || updateCheckedRef.current) return;
    updateCheckedRef.current = true;
    let cancelled = false;
    api
      .updateCheck()
      .then((info) => {
        if (cancelled) return;
        if (info.available) {
          setUpdateInfo(info);
          setUpdateOpen(true);
        }
      })
      .catch(() => {
        /* 离线 / 接口异常时忽略 */
      });
    return () => {
      cancelled = true;
    };
  }, []);

  // 记录最近打开的工程（与 VS Code 的「最近」一致，按本机保存）。
  useEffect(() => {
    if (!ws) return;
    setRecent((prev) => {
      const next = pushRecent(prev, {
        path: ws.root,
        name: ws.name,
        extensionName: ws.extension_name,
        openedAt: Date.now(),
      });
      saveRecent(next);
      return next;
    });
  }, [ws?.root]);

  const removeRecent = useCallback((path: string) => {
    setRecent((prev) => {
      const next = prev.filter((r) => r.path !== path);
      saveRecent(next);
      return next;
    });
  }, []);

  const openRecent = useCallback(async (path: string) => {
    try {
      await api.workspaceOpen(path);
      window.dispatchEvent(new CustomEvent("hnx://workspace-changed"));
    } catch (e) {
      if (
        window.confirm(
          `未找到任务路径或无法打开：\n${path}\n\n${String(e)}\n\n是否从「最近打开」列表中删除？`,
        )
      ) {
        removeRecent(path);
      }
    }
  }, [removeRecent]);

  const showToast = useCallback((msg: string, kind: ToastKind = "info") => {
    setToast({ msg, kind, id: Date.now() });
  }, []);

  /** 切换停靠布局预设（标准 / 写作 / 调试），并立刻写回本机。 */
  const applyDockPreset = useCallback(
    (preset: DockPresetId) => {
      if (dockSaveTimer.current != null) {
        window.clearTimeout(dockSaveTimer.current);
        dockSaveTimer.current = null;
      }
      const layout = buildDockLayout(preset);
      dockRef.current?.loadLayout(layout);
      saveDockLayout(layout);
      const meta = DOCK_PRESETS.find((p) => p.id === preset);
      showToast(`已切换布局：${meta?.label ?? preset}`, "ok");
    },
    [showToast],
  );

  useEffect(() => {
    if (!toast) return;
    const t = window.setTimeout(() => setToast(null), 4200);
    return () => window.clearTimeout(t);
  }, [toast]);

  const activeTab = tabs.find((t) => t.path === activePath) ?? null;
  const activeTabRef = useRef<TabState | null>(activeTab);
  useEffect(() => {
    const el = centerPaneRef.current;
    if (!el) return;
    el.classList.remove("view-enter");
    // 读取布局以强制回流，让同一切换动作也能重新播放动画
    void el.offsetWidth;
    el.classList.add("view-enter");
  }, [activePath, activeTab?.mode]);
  activeTabRef.current = activeTab;

  const refreshGit = useCallback(async () => {
    try {
      const st = await api.gitStatus();
      setGit(st);
      return st;
    } catch {
      return null;
    }
  }, []);

  const openFile = useCallback(async (path: string, preferCode = false) => {
    // 模组 DLL 不是文本文件：点击时切到「模组」停靠面板并定位到该 DLL 的分析报告。
    if (/\.dll$/i.test(path)) {
      setSelectedModPath(path);
      revealDockTab("mods");
      return;
    }
    const existing = tabsRef.current.find((t) => t.path === path);
    if (existing) {
      if (preferCode && existing.mode !== "code") {
        setTabs((prev) => prev.map((t) => (t.path === path ? { ...t, mode: "code" } : t)));
      }
      setActivePath(path);
      return;
    }
    try {
      if (isAudioPath(path)) {
        setTabs((prev) => [
          ...prev,
          { path, text: "", savedText: "", externalNonce: 0, mode: "audio" },
        ]);
        setActivePath(path);
        return;
      }
      const text = await api.fileRead(path);
      const mode: TabState["mode"] = !preferCode && path === "ExtensionInfo.xml" ? "form" : "code";
      setTabs((prev) => [...prev, { path, text, savedText: text, externalNonce: 0, mode }]);
      setActivePath(path);
    } catch (e) {
      showToast(String(e), "error");
    }
  }, [revealDockTab, showToast]);

  const openAt = useCallback(
    async (path: string, span?: Span | null, line?: number, col?: number) => {
      const targetLine = line ?? span?.line_start ?? 1;
      const targetCol = col ?? (span ? span.col_start_utf16 : 1);
      await openFile(path, span != null || line != null);
      setJump({ path, line: targetLine, col: targetCol, nonce: Date.now() });
    },
    [openFile],
  );

  // Ctrl/Cmd+点击：节点 id / 节点名 / IP → 源码；相对路径 → 目标文件。
  const jumpToken = useCallback(
    async (token: string) => {
      const norm = token.replace(/\\/g, "/");
      const node = snapshot?.topo.nodes.find(
        (n) => n.id_name === token || n.name === token || (n.ip != null && n.ip === token),
      );
      if (node) {
        await openAt(node.doc, node.span);
        return;
      }
      const files = tree ? flattenTree(tree) : [];
      const cur = activePathRef.current ?? "";
      const dir = cur.includes("/") ? cur.slice(0, cur.lastIndexOf("/")) : "";
      const candidates = [norm, norm.replace(/^\.\//, ""), dir ? `${dir}/${norm}` : ""]
        .filter(Boolean)
        .map((c) => c.toLowerCase());
      const hit = files.find((f) => candidates.includes(f.path.toLowerCase()));
      if (hit) {
        await openAt(hit.path);
        return;
      }
      showToast(`没法跳转：工程里找不到节点或文件 ${token}`, "info");
    },
    [openAt, showToast, snapshot, tree],
  );

  // 行级说明（CodeLens）：与诊断同源，只对 XML 打开。
  useEffect(() => {
    const tab = activeTab;
    if (!tab || !settings.lineLenses || tab.mode !== "code" || isAudioPath(tab.path)) {
      setLenses((prev) => (prev.length ? [] : prev));
      return;
    }
    let cancelled = false;
    const timer = window.setTimeout(async () => {
      try {
        const hints = await api.xmlHints(tab.path, tab.text);
        if (!cancelled) setLenses(hints);
      } catch {
        if (!cancelled) setLenses([]);
      }
    }, 220);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeTab?.path, activeTab?.text, activeTab?.mode, settings.lineLenses]);

  /** 用当前缓冲区立刻重跑一次分析：修复/跳转前必须拿最新偏移，否则会改坏文件。 */
  const freshSnapshot = useCallback(async () => {
    const dirty = tabsRef.current
      .filter((t) => t.text !== t.savedText)
      .map((t) => ({ rel: t.path, text: t.text }));
    const snap = await api.analyze(dirty, settings.ignoreRules);
    setSnapshot(snap);
    return snap;
  }, [settings.ignoreRules]);

  // 一键修复：新全文进入缓冲区（未保存），用户 Ctrl+S 才写盘。
  const applyQuickFix = useCallback(
    async (code: string, doc: string, byteStart: number, byteEnd: number) => {
      try {
        const existing = tabsRef.current.find((t) => t.path === doc);
        const text = existing ? existing.text : await api.fileRead(doc);
        // 诊断可能来自上一次分析（编辑后偏移已变）：先重算，再按 code + 文件 +
        // 最近的偏移定位，找不到说明问题已消失，直接放弃修复而不是照旧偏移乱改。
        let start = byteStart;
        let end = byteEnd;
        try {
          const fresh = await freshSnapshot();
          const pool = fresh.diag.diagnostics.filter(
            (d) => d.code === code && docForSpan(fresh.docs, d.primary) === doc,
          );
          if (pool.length === 0) {
            showToast("这条诊断已经不存在（可能已修复或文件已改动），已刷新诊断", "info");
            return;
          }
          pool.sort(
            (a, b) =>
              Math.abs(a.primary.byte_start - byteStart) - Math.abs(b.primary.byte_start - byteStart),
          );
          start = pool[0].primary.byte_start;
          end = pool[0].primary.byte_end;
        } catch {
          /* 重新分析失败时退回旧偏移（旧行为） */
        }
        const res = await api.quickFix(code, text, start, end);
        if (existing) {
          setTabs((prev) =>
            prev.map((t) =>
              t.path === doc ? { ...t, text: res.text, externalNonce: t.externalNonce + 1 } : t,
            ),
          );
        } else {
          setTabs((prev) => [
            ...prev,
            { path: doc, text: res.text, savedText: text, externalNonce: 0, mode: "code" },
          ]);
        }
        setActivePath(doc);
        showToast(`${res.title}（未保存，Ctrl+S 写盘）`, "ok");
      } catch (e) {
        showToast(String(e), "error");
      }
    },
    [freshSnapshot, showToast],
  );

  /** 一键修复全部可自动修复项：先按当前缓冲区重算，再按文件倒序应用以保持偏移。 */
  const applyQuickFixAll = useCallback(async () => {
    if (!snapshot) return;
    let fresh = snapshot;
    try {
      fresh = await freshSnapshot();
    } catch {
      /* 重算失败时退回当前快照 */
    }
    // XML 结构错误的修复会产生级联偏移变化，只能逐条点按钮修，不参与批量修复。
    const fixable = fresh.diag.diagnostics.filter(
      (d) => d.code !== "HN003" && d.fixes.length > 0 && docForSpan(fresh.docs, d.primary) != null,
    );
    if (!fixable.length) {
      showToast("当前没有可自动修复的诊断", "info");
      return;
    }
    const byDoc = new Map<string, typeof fixable>();
    for (const d of fixable) {
      const doc = docForSpan(fresh.docs, d.primary);
      if (!doc) continue;
      const list = byDoc.get(doc) ?? [];
      list.push(d);
      byDoc.set(doc, list);
    }
    let totalFixed = 0;
    let filesTouched = 0;
    for (const [doc, items] of byDoc) {
      const existing = tabsRef.current.find((t) => t.path === doc);
      let text: string;
      let savedText: string;
      try {
        text = existing ? existing.text : await api.fileRead(doc);
        savedText = existing ? existing.savedText : text;
      } catch {
        continue;
      }
      const sorted = [...items].sort(
        (a, b) =>
          b.primary.byte_start - a.primary.byte_start ||
          b.primary.byte_end - a.primary.byte_end,
      );
      let applied = 0;
      for (const d of sorted) {
        try {
          const res = await api.quickFix(d.code, text, d.primary.byte_start, d.primary.byte_end);
          if (res.text !== text) {
            text = res.text;
            applied += 1;
          }
        } catch {
          /* 单条修复失败不影响其它诊断 */
        }
      }
      if (applied > 0) {
        totalFixed += applied;
        filesTouched += 1;
        if (existing) {
          setTabs((prev) =>
            prev.map((t) =>
              t.path === doc ? { ...t, text, externalNonce: t.externalNonce + 1 } : t,
            ),
          );
        } else {
          setTabs((prev) => [
            ...prev,
            { path: doc, text, savedText, externalNonce: 1, mode: "code" },
          ]);
        }
      }
    }
    if (totalFixed === 0) {
      showToast("没有成功应用任何修复，请检查诊断详情", "info");
    } else {
      showToast(
        `已自动修复 ${totalFixed} 处（${filesTouched} 个文件，改动在未保存缓冲区，Ctrl+S 写盘）`,
        "ok",
      );
    }
  }, [freshSnapshot, showToast, snapshot]);

  const bootstrap = useCallback(
    async (created: boolean) => {
      try {
        let info = await api.workspaceCurrent();
        if (!info) {
          setWs(null);
          setTabs([]);
          setTree(null);
          setSnapshot(null);
          return;
        }
        // 打开工作区时先确认信任等级：记住上次的选择，第一次打开则直接询问。
        if (info.trust !== "trusted") {
          const key = `hnx.trust.${info.root}`;
          const saved = localStorage.getItem(key);
          let want: boolean;
          if (saved === "trusted") {
            want = true;
          } else if (saved === "restricted") {
            want = false;
          } else {
            want = window.confirm(
              `是否信任该工作区？\n\n${info.root}\n\n` +
                `信任（Trusted）：可以保存文件、自动备份、部署到游戏、执行 Git 写操作。\n` +
                `不信任（Restricted）：只读模式，只能浏览与分析。\n\n` +
                `该选择会被记住，之后可随时点顶栏的 RESTRICTED / TRUSTED 切换。`,
            );
            localStorage.setItem(key, want ? "trusted" : "restricted");
          }
          if (want) {
            try {
              info = await api.setTrust(true);
              showToast("工作区已设为 Trusted（受信）", "ok");
            } catch (e) {
              showToast(String(e), "error");
            }
          }
        }
        setWs(info);
        setTabs([]);
        setActivePath(null);
        setSnapshot(null);
        setContextInfo(null);
        const t = await api.workspaceTree();
        setTree(t);
        setTreeNonce((n) => n + 1);
        const st = await refreshGit();
        const files = flattenTree(t);
        const first =
          files.find((f) => f.path === "ExtensionInfo.xml") ??
          files.find((f) => f.path.endsWith(".xml")) ??
          files[0];
        if (first) await openFile(first.path);
        if (st && !st.is_repo) {
          if (created) {
            const snap0 = await api.analyze([]);
            if (snap0.diag.summary.errors === 0) {
              setOnboarding({ kind: "create" });
            } else {
              showToast("工程仍有错误，修复后再启用 Git 版本管理", "info");
            }
          } else if (!sessionStorage.getItem(`hnx.git.dismissed.${info.root}`)) {
            setOnboarding({ kind: "import" });
          }
        } else {
          setOnboarding(null);
        }
        setSnoozeBanner(localStorage.getItem(`hnx.git.snooze.${info.root}`) === "1");
      } catch (e) {
        showToast(String(e), "error");
      } finally {
        setBooting(false);
      }
    },
    [openFile, refreshGit, showToast],
  );

  useEffect(() => {
    if (!isTauri) {
      setBooting(false);
      return;
    }
    void bootstrap(false);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    const handler = (ev: Event) => {
      const detail = (ev as CustomEvent).detail as { created?: boolean } | undefined;
      void bootstrap(!!detail?.created);
    };
    window.addEventListener("hnx://workspace-changed", handler);
    return () => window.removeEventListener("hnx://workspace-changed", handler);
  }, [bootstrap]);

  const dirtyDocs: DirtyDoc[] = useMemo(
    () => tabs.filter((t) => t.text !== t.savedText).map((t) => ({ rel: t.path, text: t.text })),
    [tabs],
  );
  const dirtyKey = useMemo(
    () => dirtyDocs.map((d) => `${d.rel}\u0000${d.text}`).join("\u0001"),
    [dirtyDocs],
  );
  const dirtyPaths = useMemo(() => new Set(dirtyDocs.map((d) => d.rel)), [dirtyDocs]);

  // Debounced analysis on every buffer change (unsaved buffers are passed as
  // an overlay; files on disk are never touched by analysis).
  useEffect(() => {
    if (!ws) return;
    let cancelled = false;
    setAnalyzing(true);
    setAnalysisError("");
    const timer = window.setTimeout(async () => {
      try {
        const snap = await api.analyze(dirtyDocs, settings.ignoreRules);
        if (cancelled) return;
        setSnapshot(snap);
        setAnalyzedAt(new Date().toLocaleTimeString("zh-CN", { hour12: false }));
      } catch (e) {
        if (!cancelled) setAnalysisError(String(e));
      } finally {
        if (!cancelled) setAnalyzing(false);
      }
    }, 360);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [dirtyKey, ws?.root, treeNonce, settings.ignoreRules]);

  const activeFileDiagnostics: CmDiagSpec[] = useMemo(() => {
    if (!snapshot || !activeTab) return [];
    const out: CmDiagSpec[] = [];
    for (const d of snapshot.diag.diagnostics) {
      if (docForSpan(snapshot.docs, d.primary) !== activeTab.path) continue;
      const from = posAt(activeTab.text, d.primary.line_start, d.primary.col_start_utf16);
      let to = posAt(activeTab.text, d.primary.line_end, d.primary.col_end_utf16);
      if (to < from) to = from;
      else if (to === from) to = Math.min(activeTab.text.length, from + 1);
      out.push({
        from,
        to,
        severity: d.severity,
        message: `${d.code} ${d.title}\n${d.message}`,
      });
    }
    return out;
  }, [snapshot, activeTab]);

  const saveActive = useCallback(async () => {
    const tab = activeTabRef.current;
    if (!tab) return;
    if (tab.mode === "audio") return;
    if (ws?.trust !== "trusted") {
      showToast("工作区为 Restricted（只读）：请先点击顶栏 RESTRICTED 切换为 Trusted 再保存", "info");
      return;
    }
    try {
      let text = tab.text;
      if (settings.formatOnSave && /\.xml$/i.test(tab.path)) {
        try {
          text = await api.formatXml(text);
        } catch {
          /* 结构有错误时保持原样保存 */
        }
      }
      await api.fileWrite(tab.path, text);
      setTabs((prev) =>
        prev.map((t) =>
          t.path === tab.path
            ? {
                ...t,
                text,
                savedText: text,
                externalNonce: t.externalNonce + (text !== t.text ? 1 : 0),
              }
            : t,
        ),
      );
      setBackupNonce((n) => n + 1);
      showToast(text !== tab.text ? `已格式化并保存 ${tab.path}` : `已保存 ${tab.path}`, "ok");
      void refreshGit();
    } catch (e) {
      showToast(String(e), "error");
    }
  }, [refreshGit, settings.formatOnSave, showToast, ws]);

  /** 保存所有有改动的标签页（Ctrl+Alt+S / 顶栏「全部保存」）。 */
  const saveAll = useCallback(async () => {
    if (ws?.trust !== "trusted") {
      showToast("工作区为 Restricted（只读）：请先切换为 Trusted 再保存", "info");
      return;
    }
    const dirty = tabsRef.current.filter(
      (t) => t.mode !== "audio" && t.text !== t.savedText,
    );
    if (!dirty.length) {
      showToast("没有未保存的修改", "info");
      return;
    }
    let saved = 0;
    for (const tab of dirty) {
      try {
        let text = tab.text;
        if (settings.formatOnSave && /\.xml$/i.test(tab.path)) {
          try {
            text = await api.formatXml(text);
          } catch {
            /* 结构有错误时保持原样保存 */
          }
        }
        await api.fileWrite(tab.path, text);
        setTabs((prev) =>
          prev.map((t) =>
            t.path === tab.path && t.text === tab.text
              ? {
                  ...t,
                  text,
                  savedText: text,
                  externalNonce: t.externalNonce + (text !== t.text ? 1 : 0),
                }
              : t,
          ),
        );
        saved += 1;
      } catch (e) {
        showToast(`保存失败（${tab.path}）：${e}`, "error");
        break;
      }
    }
    if (saved > 0) {
      setBackupNonce((n) => n + 1);
      void refreshGit();
      showToast(`已保存 ${saved} 个文件`, "ok");
    }
  }, [refreshGit, settings.formatOnSave, showToast, ws]);

  // 自动保存：把有修改的标签页防抖写盘；Restricted 不生效，单个文件失败即停。
  const autosaveDirty = useCallback(async () => {
    const dirty = tabsRef.current.filter((t) => t.text !== t.savedText);
    for (const tab of dirty) {
      try {
        let text = tab.text;
        if (settingsRef.current.formatOnSave && /\.xml$/i.test(tab.path)) {
          try {
            text = await api.formatXml(text);
          } catch {
            /* 结构有错误时保持原样保存 */
          }
        }
        await api.fileWrite(tab.path, text);
        setTabs((prev) =>
          prev.map((t) =>
            t.path === tab.path && t.text === tab.text
              ? {
                  ...t,
                  text,
                  savedText: text,
                  externalNonce: t.externalNonce + (text !== t.text ? 1 : 0),
                }
              : t,
          ),
        );
      } catch (e) {
        showToast(`自动保存失败（${tab.path}）：${e}`, "error");
        return;
      }
    }
    if (dirty.length) {
      setBackupNonce((n) => n + 1);
      void refreshGit();
    }
  }, [refreshGit, showToast]);

  /** 格式化当前 XML 文件（改动进入未保存缓冲区，Ctrl+S 才写盘）。 */
  const formatActive = useCallback(async () => {
    const tab = activeTabRef.current;
    if (!tab) return;
    if (!/\.xml$/i.test(tab.path)) {
      showToast("只有 XML 文件支持格式化", "info");
      return;
    }
    if (tab.mode !== "code") {
      showToast("请先切到「源码」视图再格式化", "info");
      return;
    }
    try {
      const res = await api.formatXml(tab.text);
      if (res === tab.text) {
        showToast("已经是格式化后的样子", "info");
        return;
      }
      setTabs((prev) =>
        prev.map((t) =>
          t.path === tab.path
            ? { ...t, text: res, externalNonce: t.externalNonce + 1 }
            : t,
        ),
      );
      showToast("已格式化（未保存，Ctrl+S 写盘）", "ok");
    } catch (e) {
      showToast(String(e), "error");
    }
  }, [showToast]);

  useEffect(() => {
    if (!settings.autosave || ws?.trust !== "trusted" || dirtyDocs.length === 0) return;
    const timer = window.setTimeout(() => void autosaveDirty(), settings.autosaveDelayMs);
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [settings.autosave, settings.autosaveDelayMs, dirtyKey, ws?.trust]);

  const closeTab = useCallback((path: string) => {
    const tab = tabsRef.current.find((t) => t.path === path);
    if (tab && tab.text !== tab.savedText) {
      if (!window.confirm(`${path} 有未保存修改，确认关闭并丢弃？`)) return;
    }
    closedTabsRef.current.push(path);
    if (closedTabsRef.current.length > 20) closedTabsRef.current.shift();
    setTabs((prev) => prev.filter((t) => t.path !== path));
    if (activePathRef.current === path) {
      const remaining = tabsRef.current.filter((t) => t.path !== path);
      setActivePath(remaining.length ? remaining[remaining.length - 1].path : null);
    }
  }, []);

  const triggerSim = useCallback(() => {
    revealDockTab("sim");
    setSimSignal({ nonce: Date.now(), mode: "normal" });
  }, [revealDockTab]);

  const refreshTree = useCallback(async () => {
    try {
      const t = await api.workspaceTree();
      setTree(t);
      setTreeNonce((n) => n + 1);
    } catch (e) {
      showToast(String(e), "error");
    }
  }, [showToast]);

  const requireTrusted = useCallback(() => {
    if (ws?.trust === "trusted") return true;
    showToast("工作区为 Restricted（只读）：请先点击顶栏 RESTRICTED 切换为 Trusted", "info");
    return false;
  }, [showToast, ws]);

  const ignoreDiagnosticCode = useCallback(
    (code: string) => {
      const lines = settings.ignoreRules
        .split(/\r?\n/)
        .map((l) => l.trim())
        .filter(Boolean);
      const lower = code.toLowerCase();
      if (
        lines.some(
          (l) => l.toLowerCase() === lower || l.toLowerCase() === `code ${lower}`,
        )
      ) {
        showToast(`${code} 已在忽略规则中`, "info");
        return;
      }
      setSettings({ ...settings, ignoreRules: [...lines, code].join("\n") });
      showToast(`已忽略 ${code}（可在 设置 → 忽略诊断规则 中移除）`, "ok");
    },
    [settings, showToast],
  );

  const scaffoldCustomSchema = useCallback(async () => {
    if (!requireTrusted()) return;
    try {
      const rel = await api.customSchemaScaffold();
      showToast(`已准备好 ${rel}：编辑保存后分析会自动加载`, "ok");
      setTreeNonce((n) => n + 1);
    } catch (e) {
      showToast(String(e), "error");
    }
  }, [requireTrusted, showToast]);

  const describeRefs = (hits: { file: string; line: number }[], limit = 3) => {
    const head = hits.slice(0, limit).map((h) => `${h.file}:${h.line}`).join("、");
    return hits.length > limit ? `${head} 等 ${hits.length} 处` : head;
  };

  const createDoc = useCallback(
    async (dir: string, kind: NewDocKind) => {
      if (!requireTrusted()) return;
      const defaults: Record<NewDocKind, string> = {
        node: "advPC",
        node_full: "fullPC",
        mission: "mission2",
        actions: "laterActions",
        faction: "myFaction",
        theme: "myTheme",
        people: "person1",
        hackerscript: "script1",
        text: "notes",
      };
      const ext = kind === "text" || kind === "hackerscript" ? ".txt" : ".xml";
      const existing = collectTreePaths(tree);
      const prefix = dir ? `${dir}/` : "";
      const base = defaults[kind];
      const digitMatch = base.match(/(\d+)$/);
      const stem = digitMatch ? base.slice(0, -digitMatch[1].length) : base;
      const start = digitMatch ? parseInt(digitMatch[1], 10) : 1;
      let id = base;
      if (existing.has(`${prefix}${base}${ext}`.toLowerCase())) {
        for (let i = 1; i < 200; i++) {
          const cand = `${stem}${start + i}`;
          if (!existing.has(`${prefix}${cand}${ext}`.toLowerCase())) {
            id = cand;
            break;
          }
        }
      }
      try {
        const rel = await api.fileCreate(dir, kind, id, id);
        await refreshTree();
        await openFile(rel);
        // 与 VS Code 一样：创建后直接进入行内重命名，可直接改名或按 Esc 保留默认名。
        setRenamingPath(rel);
      } catch (e) {
        showToast(String(e), "error");
      }
    },
    [openFile, refreshTree, requireTrusted, showToast, tree],
  );

  const createPlainFile = useCallback(
    async (dir: string) => {
      if (!requireTrusted()) return;
      const existing = collectTreePaths(tree);
      const prefix = dir ? `${dir}/` : "";
      const base = defaultNewFileName(dir);
      const dot = base.lastIndexOf(".");
      const stem = dot > 0 ? base.slice(0, dot) : base;
      const ext = dot > 0 ? base.slice(dot) : "";
      let name = base;
      if (existing.has(`${prefix}${base}`.toLowerCase())) {
        for (let i = 2; i < 200; i++) {
          const cand = `${stem} (${i})${ext}`;
          if (!existing.has(`${prefix}${cand}`.toLowerCase())) {
            name = cand;
            break;
          }
        }
      }
      try {
        const rel = await api.fileCreatePlain(dir, name);
        await refreshTree();
        await openFile(rel);
        setRenamingPath(rel);
      } catch (e) {
        showToast(String(e), "error");
      }
    },
    [openFile, refreshTree, requireTrusted, showToast, tree],
  );

  const createFolder = useCallback(
    async (dir: string) => {
      if (!requireTrusted()) return;
      const existing = collectTreePaths(tree);
      const prefix = dir ? `${dir}/` : "";
      let name = "新建文件夹";
      if (existing.has(`${prefix}${name}`.toLowerCase())) {
        for (let i = 2; i < 200; i++) {
          const cand = `新建文件夹 ${i}`;
          if (!existing.has(`${prefix}${cand}`.toLowerCase())) {
            name = cand;
            break;
          }
        }
      }
      const rel = prefix + name;
      try {
        await api.folderCreate(rel);
        await refreshTree();
        setRenamingPath(rel);
      } catch (e) {
        showToast(String(e), "error");
      }
    },
    [refreshTree, requireTrusted, showToast, tree],
  );

  /** 行内重命名提交：只接受文件名，不允许带路径分隔符。 */
  const commitRename = useCallback(
    async (path: string, rawName: string) => {
      const name = rawName.trim();
      const idx = path.lastIndexOf("/");
      const dir = idx < 0 ? "" : path.slice(0, idx);
      const current = idx < 0 ? path : path.slice(idx + 1);
      if (!name || name === current) {
        setRenamingPath(null);
        return;
      }
      if (name.includes("/") || name.includes("\\")) {
        showToast("名称不能包含 / 或 \\", "error");
        setRenamingPath(null);
        return;
      }
      if (!requireTrusted()) {
        setRenamingPath(null);
        return;
      }
      const nextRel = dir ? `${dir}/${name}` : name;
      try {
        const res = await api.fileRename(path, nextRel);
        const mapPath = (p: string) =>
          p === path ? nextRel : p.startsWith(`${path}/`) ? `${nextRel}${p.slice(path.length)}` : p;
        // 文件名变更后重新读取已打开且无未保存改动的标签页，使自动重写的引用立即显示。
        const nextTabs: TabState[] = [];
        for (const t of tabsRef.current) {
          const mapped = mapPath(t.path);
          if (t.mode === "audio" || t.text !== t.savedText) {
            nextTabs.push(mapped === t.path ? t : { ...t, path: mapped });
            continue;
          }
          try {
            const disk = await api.fileRead(mapped);
            nextTabs.push(
              disk === t.text
                ? mapped === t.path
                  ? t
                  : { ...t, path: mapped }
                : { ...t, path: mapped, text: disk, savedText: disk, externalNonce: t.externalNonce + 1 },
            );
          } catch {
            nextTabs.push(mapped === t.path ? t : { ...t, path: mapped });
          }
        }
        setTabs(nextTabs);
        const activeNow = activePathRef.current;
        if (activeNow) setActivePath(mapPath(activeNow));
        await refreshTree();
        setBackupNonce((n) => n + 1);
        setRenamingPath(null);
        const rewritten = res.rewritten.length;
        const remaining = res.remaining_refs;
        if (rewritten > 0 || remaining.length > 0) {
          const parts = [`已重命名为 ${res.moved_to}`];
          if (rewritten > 0) parts.push(`自动重写 ${rewritten} 处引用`);
          if (remaining.length > 0) {
            parts.push(`仍有 ${remaining.length} 处文本提及旧路径需人工确认：${describeRefs(remaining)}`);
          }
          showToast(parts.join("；"), remaining.length > 0 ? "info" : "ok");
        } else {
          showToast(`已重命名为 ${res.moved_to}`, "ok");
        }
      } catch (e) {
        setRenamingPath(null);
        showToast(String(e), "error");
      }
    },
    [refreshTree, requireTrusted, showToast],
  );

  const deletePath = useCallback(
    async (path: string) => {
      if (!requireTrusted()) return;
      if (!window.confirm(`删除 ${path}？\n\n删除会移入 .hnx/trash（可手动恢复），不会直接销毁。`)) return;
      try {
        const trash = await api.fileDelete(path);
        const findNode = (n: FileNode | null, p: string): FileNode | null => {
          if (!n) return null;
          if (n.path === p) return n;
          for (const c of n.children) {
            const hit = findNode(c, p);
            if (hit) return hit;
          }
          return null;
        };
        const isDir = findNode(tree, path)?.is_dir ?? false;
        setTabs((prev) =>
          prev.filter((t) => (isDir ? !t.path.startsWith(`${path}/`) : t.path !== path)),
        );
        if (activePathRef.current && (activePathRef.current === path || (isDir && activePathRef.current.startsWith(`${path}/`)))) {
          const remaining = tabsRef.current.filter((t) => t.path !== path);
          setActivePath(remaining.length ? remaining[remaining.length - 1].path : null);
        }
        await refreshTree();
        setBackupNonce((n) => n + 1);
        showToast(`已删除 ${path}（回收站 ${trash}）`, "ok");
      } catch (e) {
        showToast(String(e), "error");
      }
    },
    [refreshTree, requireTrusted, showToast, tree],
  );

  /** 备份恢复后：刷新资源树，并把受影响的已打开标签页同步为磁盘内容。 */
  const onBackupRestored = useCallback(
    async (res: RestoreResult) => {
      const restoredSet = new Set(res.restored);
      const removedSet = new Set(res.removed);
      for (const tab of tabsRef.current) {
        if (tab.mode === "audio") continue;
        if (removedSet.has(tab.path)) continue;
        if (!restoredSet.has(tab.path)) continue;
        try {
          const text = await api.fileRead(tab.path);
          setTabs((prev) =>
            prev.map((t) =>
              t.path === tab.path
                ? { ...t, text, savedText: text, externalNonce: t.externalNonce + 1 }
                : t,
            ),
          );
        } catch {
          /* 恢复后文件可能被外部删除，忽略单文件读取失败 */
        }
      }
      if (removedSet.size > 0) {
        const remaining = tabsRef.current.filter((t) => !removedSet.has(t.path));
        setTabs((prev) => prev.filter((t) => !removedSet.has(t.path)));
        if (activePathRef.current && removedSet.has(activePathRef.current)) {
          setActivePath(remaining.length ? remaining[remaining.length - 1].path : null);
        }
      }
      await refreshTree();
      setBackupNonce((n) => n + 1);
      void refreshGit();
    },
    [refreshGit, refreshTree],
  );

  /** 全局替换后：把受影响的已打开标签页同步为磁盘内容并刷新资源树/Git。 */
  const onSearchReplaced = useCallback(
    async (res: ReplaceResult) => {
      const changed = new Set(res.files_changed);
      for (const tab of tabsRef.current) {
        if (!changed.has(tab.path) || tab.mode === "audio") continue;
        try {
          const text = await api.fileRead(tab.path);
          setTabs((prev) =>
            prev.map((t) =>
              t.path === tab.path
                ? { ...t, text, savedText: text, externalNonce: t.externalNonce + 1 }
                : t,
            ),
          );
        } catch {
          /* 文件可能已被外部清理，忽略 */
        }
      }
      await refreshTree();
      setBackupNonce((n) => n + 1);
      void refreshGit();
    },
    [refreshGit, refreshTree],
  );

  /** 模板库插入：把片段请求交给 CodeEditor 在当前光标/选区插入。 */
  const insertSnippet = useCallback(
    (body: string) => {
      const tab = activeTabRef.current;
      if (!tab || tab.mode !== "code") {
        showToast("请先打开一个文本文件（源码视图）再插入模板", "info");
        return;
      }
      if (ws?.trust !== "trusted") {
        showToast("工作区为 Restricted（只读）：请先切换为 Trusted 再修改文件", "info");
        return;
      }
      setInsertRequest({ text: body, nonce: Date.now() });
      showToast("已插入模板（未保存，Ctrl+Z 可撤销）", "ok");
    },
    [showToast, ws],
  );

  const showRefs = useCallback(
    async (path: string) => {
      if (!path) {
        showToast("工程根目录没有可查找的引用", "info");
        return;
      }
      try {
        const hits = await api.fileRefs(path);
        if (!hits.length) {
          showToast(`${path} 没有被任何文本引用`, "ok");
        } else {
          showToast(`${path} 被 ${hits.length} 处引用：${describeRefs(hits)}`, "info");
        }
      } catch (e) {
        showToast(String(e), "error");
      }
    },
    [showToast],
  );

  const refreshGameStatus = useCallback(async () => {
    try {
      setGameStatus(await api.gameStatus());
    } catch {
      /* 浏览器预览 / 后端未就绪时忽略 */
    }
  }, []);

  /** 符号重命名完成：把后端写盘后的新全文同步回已打开的标签页，并刷新分析。 */
  const onSymbolRenamed = useCallback(
    (res: SymbolRenameResult) => {
      setTabs((prev) =>
        prev.map((t) => {
          const f = res.files.find((x) => x.file === t.path);
          return f ? { ...t, text: f.text, savedText: f.text, externalNonce: t.externalNonce + 1 } : t;
        }),
      );
      setTreeNonce((n) => n + 1);
      const label = res.kind === "node_id" ? "节点 id" : res.kind === "mission_id" ? "任务 id" : "flag";
      const remaining = res.remaining_refs.filter((r) => !res.files.some((f) => f.file === r.file)).length;
      showToast(
        `已重命名${label} ${res.old} → ${res.new}：${res.files.length} 个文件、${res.changes.length} 处${remaining ? `（另有 ${remaining} 处纯文本提及未改）` : ""}`,
        "ok",
      );
    },
    [showToast],
  );

  /** 拓扑图编辑：后端改节点 XML 并写盘，这里同步标签页并刷新分析。 */
  const onTopoLinkEdit = useCallback(
    async (doc: string, target: string, kind: "link" | "dlink", add: boolean) => {
      try {
        const edit = await api.topoLinkEdit(doc, target, kind, add);
        setTabs((prev) =>
          prev.map((t) =>
            t.path === edit.file
              ? { ...t, text: edit.text, savedText: edit.text, externalNonce: t.externalNonce + 1 }
              : t,
          ),
        );
        setTreeNonce((n) => n + 1);
        showToast(`${add ? "已添加" : "已删除"} ${kind}：${doc} → ${target}`, "ok");
      } catch (e) {
        showToast(String(e), "error");
      }
    },
    [showToast],
  );

  /** 本地历史恢复：后端已写回磁盘，这里同步缓冲区。 */
  const onHistoryRestored = useCallback(
    (rel: string, text: string) => {
      setTabs((prev) =>
        prev.map((t) =>
          t.path === rel ? { ...t, text, savedText: text, externalNonce: t.externalNonce + 1 } : t,
        ),
      );
      setTreeNonce((n) => n + 1);
      showToast(`已把 ${rel} 恢复到历史版本（当前内容已记入历史）`, "ok");
    },
    [showToast],
  );

  useEffect(() => {
    if (!isTauri) return;
    void refreshGameStatus();
    const timer = window.setInterval(() => void refreshGameStatus(), 3000);
    return () => window.clearInterval(timer);
  }, [refreshGameStatus]);

  const projectName = useMemo(
    () => (ws?.root ?? "").split(/[\\/]/).filter(Boolean).pop() || "MyExtension",
    [ws?.root],
  );

  /** 内置 AI 助手的工程上下文摘要：节点 / 任务 / 诊断 / 当前文件（截断以控制 token）。 */
  const aiContext = useMemo(() => {
    const lines: string[] = [];
    lines.push(`工程：${projectName}（根目录 ${ws?.root ?? ""}）`);
    if (snapshot) {
      lines.push(
        `统计：节点 ${snapshot.topo.nodes.length} 个、连接 ${snapshot.topo.edges.length} 条、任务文件 ${snapshot.missions.length} 个、诊断 ${snapshot.diag.diagnostics.length} 条。`,
      );
      if (snapshot.topo.nodes.length) {
        lines.push("节点（id | name | ip | 类型 | 端口需求 | Daemon | 文件）：");
        for (const n of snapshot.topo.nodes.slice(0, 60)) {
          lines.push(
            `- ${n.id_name} | ${n.name} | ${n.ip ?? "随机"} | ${n.kind} | ${n.ports_needed_for_crack ?? "—"} | ${n.daemons.join(",") || "无"} | ${n.doc}`,
          );
        }
        if (snapshot.topo.nodes.length > 60) lines.push(`- …其余 ${snapshot.topo.nodes.length - 60} 个节点省略`);
      }
      if (snapshot.missions.length) {
        lines.push("任务文件：");
        for (const m of snapshot.missions.slice(0, 40)) {
          lines.push(`- id=${m.id || "(无)"} | ${m.doc}:${m.line_start}`);
        }
      }
      const diags = snapshot.diag.diagnostics;
      if (diags.length) {
        lines.push("当前诊断：");
        for (const d of diags.slice(0, 25)) {
          const doc = docForSpan(snapshot.docs, d.primary);
          lines.push(`- [${d.severity}] ${d.code} ${d.title} @ ${doc ?? "project"}:${d.primary.line_start}`);
        }
        if (diags.length > 25) lines.push(`- …其余 ${diags.length - 25} 条诊断省略`);
      }
    }
    if (activeTab && activeTab.mode === "code") {
      const limit = 8000;
      const body =
        activeTab.text.length > limit
          ? `${activeTab.text.slice(0, limit)}\n…（已截断，原文件共 ${activeTab.text.length} 字符）`
          : activeTab.text;
      lines.push(`当前打开文件：${activeTab.path}`);
      lines.push("```xml", body, "```");
    }
    return lines.join("\n");
  }, [snapshot, activeTab, projectName, ws?.root]);

  /** 应用 AI 产出的文件：写盘 + 同步标签页并触发重新分析（写盘前已有本地历史）。 */
  const applyAiFiles = useCallback(
    async (files: FileEdit[]): Promise<boolean> => {
      if (ws?.trust !== "trusted") {
        showToast("工作区为 Restricted（只读）：请先点击顶栏 RESTRICTED 切换为 Trusted 再应用", "error");
        return false;
      }
      try {
        for (const f of files) {
          const rel = f.file.replace(/\\/g, "/");
          if (!rel || rel.startsWith("/") || rel.split("/").some((seg) => seg === "..")) {
            throw new Error(`拒绝写入非法路径：${f.file}`);
          }
          await api.fileWrite(rel, f.text);
        }
        setTabs((prev) => {
          const next = [...prev];
          for (const f of files) {
            const rel = f.file.replace(/\\/g, "/");
            const idx = next.findIndex((t) => t.path === rel);
            if (idx >= 0) {
              next[idx] = {
                ...next[idx],
                text: f.text,
                savedText: f.text,
                externalNonce: next[idx].externalNonce + 1,
              };
            } else {
              next.push({ path: rel, text: f.text, savedText: f.text, externalNonce: 0, mode: "code" });
            }
          }
          return next;
        });
        setActivePath(files[0].file.replace(/\\/g, "/"));
        setTreeNonce((n) => n + 1);
        setBackupNonce((n) => n + 1);
        showToast(`AI 已写入 ${files.length} 个文件，正在重新分析…`, "ok");
        return true;
      } catch (e) {
        showToast(String(e), "error");
        return false;
      }
    },
    [ws?.trust, showToast],
  );

  /** AI 内置工具 read_file：优先读未保存的标签页缓冲区，其次读盘。 */
  const readAiFile = useCallback(async (rel: string) => {
    const tab = tabsRef.current.find((t) => t.path.toLowerCase() === rel.toLowerCase());
    if (tab) return tab.text;
    return api.fileRead(rel);
  }, []);

  /** AI 内置工具 get_diagnostics：按当前缓冲区重新分析，返回诊断 / 体检摘要文本。 */
  const aiDiagnostics = useCallback(async () => {
    const snap = await freshSnapshot();
    const lines: string[] = [];
    if (snap.load_errors.length) {
      lines.push(`加载错误（${snap.load_errors.length}）：`);
      for (const err of snap.load_errors.slice(0, 20)) lines.push(`- ${err}`);
    }
    const sum = snap.diag.summary;
    lines.push(`诊断：错误 ${sum.errors} / 警告 ${sum.warnings} / 提示 ${sum.infos + sum.hints}`);
    for (const d of snap.diag.diagnostics.slice(0, 60)) {
      const doc = docForSpan(snap.docs, d.primary);
      const msg = d.message.replace(/\s+/g, " ").slice(0, 180);
      lines.push(
        `- [${d.severity}] ${d.code} ${d.title} @ ${doc ?? "project"}:${d.primary.line_start}${msg ? ` — ${msg}` : ""}`,
      );
    }
    if (snap.diag.diagnostics.length > 60) {
      lines.push(`- …其余 ${snap.diag.diagnostics.length - 60} 条诊断省略`);
    }
    lines.push(
      `发布前体检：健康分 ${snap.checklist.score}（通过 ${snap.checklist.pass} / 警告 ${snap.checklist.warn} / 失败 ${snap.checklist.fail}）`,
    );
    const topo = snap.topo.summary;
    lines.push(`拓扑：节点 ${topo.node_count}、连接 ${topo.edge_count}、未解析引用 ${topo.unresolved_count}`);
    return lines.join("\n");
  }, [freshSnapshot]);

  /** 内置 AI 助手状态提升到 App 层：停靠面板被拖动 / 合并 / 切换布局时对话不丢。 */
  const aiChat = useAiChat({
    settings,
    trusted: ws?.trust === "trusted",
    contextText: aiContext,
    workspaceTree: tree,
    readFile: readAiFile,
    getDiagnostics: aiDiagnostics,
    onApplyFiles: applyAiFiles,
    onToast: (msg, kind) => showToast(msg, kind ?? "info"),
  });

  /** F5 / 面板按钮共用：确认路径 → 部署 → 启动，失败就打开面板说明原因。 */
  const launchGame = useCallback(async () => {
    if (!ws) return;
    try {
      const detected = await api.gameDetect(settings.gameExe.trim() || null);
      const exe =
        settings.gameLauncher.trim() ||
        settings.launcherPathfinder.trim() ||
        detected.launcher ||
        settings.launcherOriginal.trim() ||
        detected.exe ||
        settings.gameExe.trim();
      if (!exe) {
        setGameOpen(true);
        showToast("没有找到 Hacknet.exe：在真游戏面板里点「重新检测」或直接粘贴路径", "error");
        return;
      }
      const dir = settings.gameExtensionsDir.trim() || detected.extensions_dir || "";
      if (settings.gameDeploy && !dir) {
        setGameOpen(true);
        showToast("部署需要 Extensions 目录，请在真游戏面板里填写", "error");
        return;
      }
      const rep = await api.gameLaunch({
        exe,
        extensionsDir: dir,
        extension: projectName,
        deployFrom: settings.gameDeploy ? ws.root : null,
        enterExtension: settings.gameEnterExtension,
        extraArgs: settings.gameArgs,
      });
      const target = rep.extension ? `已进入扩展 ${rep.extension}` : "已启动到游戏主菜单";
      showToast(
        rep.deployed ? `${target}（已部署到 ${rep.deployed_to}，pid ${rep.pid}）` : `${target}（pid ${rep.pid}）`,
        "ok",
      );
      await refreshGameStatus();
    } catch (e) {
      setGameOpen(true);
      showToast(String(e), "error");
    }
  }, [projectName, refreshGameStatus, settings, showToast, ws]);

  const launchGameRef = useRef(launchGame);
  launchGameRef.current = launchGame;

  const saveActiveRef = useRef(saveActive);
  saveActiveRef.current = saveActive;
  const closeTabRef = useRef(closeTab);
  closeTabRef.current = closeTab;
  const openFileRef = useRef(openFile);
  openFileRef.current = openFile;
  const saveAllRef = useRef(saveAll);
  saveAllRef.current = saveAll;
  const triggerSimRef = useRef(triggerSim);
  triggerSimRef.current = triggerSim;
  const formatActiveRef = useRef(formatActive);
  formatActiveRef.current = formatActive;

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const mod = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();
      if (mod && key === "s" && e.altKey) {
        e.preventDefault();
        void saveAllRef.current();
      } else if (mod && key === "s") {
        e.preventDefault();
        void saveActiveRef.current();
      } else if (mod && e.shiftKey && key === "f") {
        e.preventDefault();
        setSearchOpen(true);
      } else if (e.altKey && e.shiftKey && key === "f") {
        // Shift+Alt+F：格式化当前 XML
        e.preventDefault();
        void formatActiveRef.current();
      } else if (mod && e.shiftKey && e.key === "F5") {
        e.preventDefault();
        triggerSimRef.current();
      } else if (e.key === "F5") {
        e.preventDefault();
        void launchGameRef.current();
      } else if (mod && e.shiftKey && key === "p") {
        // Ctrl+Shift+P：命令面板
        e.preventDefault();
        setPaletteOpen(true);
      } else if (mod && key === "p") {
        e.preventDefault();
        setQuickJumpOpen(true);
      } else if (mod && e.key === "Tab") {
        // Ctrl+Tab / Ctrl+Shift+Tab 在标签页之间循环
        e.preventDefault();
        const list = tabsRef.current;
        if (list.length > 1) {
          const i = list.findIndex((t) => t.path === activePathRef.current);
          const step = e.shiftKey ? -1 : 1;
          const next = list[(i + step + list.length) % list.length];
          if (next) setActivePath(next.path);
        }
      } else if (mod && !e.shiftKey && key === "w") {
        // Ctrl+W 关闭当前标签页
        const path = activePathRef.current;
        if (path) {
          e.preventDefault();
          closeTabRef.current(path);
        }
      } else if (mod && e.shiftKey && key === "t") {
        // Ctrl+Shift+T 重开最近关闭的标签页
        e.preventDefault();
        const last = closedTabsRef.current.pop();
        if (last) void openFileRef.current(last);
      } else if (mod && /^[1-9]$/.test(e.key)) {
        // Ctrl+1..9 跳到第 N 个标签页
        const list = tabsRef.current;
        const idx = Number(e.key) - 1;
        if (idx < list.length) {
          e.preventDefault();
          setActivePath(list[idx].path);
        }
      } else if (mod && (key === "=" || key === "+")) {
        e.preventDefault();
        setZoom((z) => Math.min(1.6, Math.round((z + 0.1) * 10) / 10));
      } else if (mod && key === "-") {
        e.preventDefault();
        setZoom((z) => Math.max(0.7, Math.round((z - 0.1) * 10) / 10));
      } else if (mod && key === "0") {
        e.preventDefault();
        setZoom(1);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const openDiagnostic = useCallback(
    async (d: Diagnostic, doc: string) => {
      let span = d.primary;
      // 有未保存改动时诊断的行号可能已过时：重算后用最近的同名诊断定位。
      if (tabsRef.current.some((t) => t.text !== t.savedText)) {
        try {
          const fresh = await freshSnapshot();
          const pool = fresh.diag.diagnostics.filter(
            (x) => x.code === d.code && docForSpan(fresh.docs, x.primary) === doc,
          );
          pool.sort(
            (a, b) =>
              Math.abs(a.primary.byte_start - d.primary.byte_start) -
              Math.abs(b.primary.byte_start - d.primary.byte_start),
          );
          if (pool[0]) span = pool[0].primary;
        } catch {
          /* 重算失败就用原位置 */
        }
      }
      await openAt(doc, span);
    },
    [freshSnapshot, openAt],
  );

  const jumpItems: JumpItem[] = useMemo(() => {
    const items: JumpItem[] = [];
    for (const f of flattenTree(tree)) {
      if (!f.path.endsWith(".xml") && !f.path.endsWith(".txt") && !f.path.endsWith(".md")) continue;
      items.push({ kind: f.kind === "other" ? "file" : f.kind, label: f.name, sub: f.path, path: f.path, line: 1, col: 1 });
    }
    if (snapshot) {
      for (const n of snapshot.topo.nodes) {
        items.push({
          kind: "node",
          label: n.id_name,
          sub: `${n.name} · ${n.ip ?? "随机 IP"} · ${n.doc}:${n.span.line_start}`,
          path: n.doc,
          line: n.span.line_start,
          col: n.span.col_start_utf16,
        });
      }
      for (const m of snapshot.missions) {
        items.push({ kind: "mission", label: m.id, sub: `${m.doc}:${m.line_start}`, path: m.doc, line: m.line_start, col: 1 });
      }
    }
    return items;
  }, [tree, snapshot]);

  /** 当前光标所在的 XML 标签链（面包屑符号段）。 */
  const tagChain = useMemo(() => {
    if (!activeTab || activeTab.mode !== "code" || !/\.xml$/i.test(activeTab.path)) return [];
    const off = posAt(activeTab.text, cursor.line, cursor.col);
    return xmlTagChainAt(activeTab.text, off);
  }, [activeTab, cursor]);

  /** 命令面板（Ctrl+Shift+P）的全部命令。 */
  const paletteCommands: PaletteCommand[] = [
    { id: "save", group: "文件", label: "保存当前文件", keybinding: "Ctrl+S", run: () => void saveActive() },
    { id: "save-all", group: "文件", label: "全部保存", keybinding: "Ctrl+Alt+S", run: () => void saveAll() },
    { id: "format", group: "文件", label: "格式化当前 XML", keybinding: "Shift+Alt+F", run: () => void formatActive() },
    { id: "jump", group: "导航", label: "快速跳转文件 / 节点 / 任务", keybinding: "Ctrl+P", run: () => setQuickJumpOpen(true) },
    { id: "search", group: "导航", label: "全项目搜索与替换", keybinding: "Ctrl+Shift+F", run: () => setSearchOpen(true) },
    { id: "snippet", group: "编辑", label: "打开模板库", run: () => setSnippetOpen(true) },
    { id: "ai-assistant", group: "AI", label: "聚焦 AI 助手（生成 / 修改扩展）", run: () => revealDockTab("ai") },
    { id: "rename-symbol", group: "编辑", label: "引用重命名…（节点 id / 任务 id / flag）", run: () => setRenameSpec({ kind: "node_id", old: "" }) },
    { id: "local-history", group: "文件", label: "查看当前文件的本地历史", run: () => { if (activeTabRef.current) setHistoryFor(activeTabRef.current.path); } },
    { id: "view-code", group: "视图", label: "切换为源码视图", run: () => { const p = activePathRef.current; if (p) setTabs((prev) => prev.map((t) => (t.path === p ? { ...t, mode: "code" } : t))); } },
    { id: "view-form", group: "视图", label: "切换为表单视图", run: () => { const p = activePathRef.current; if (p) setTabs((prev) => prev.map((t) => (t.path === p ? { ...t, mode: "form" } : t))); } },
    { id: "outline", group: "视图", label: "显示 / 隐藏文档大纲", run: () => setOutlineOpen((v) => !v) },
    { id: "tab-diag", group: "面板", label: "打开诊断面板", run: () => revealDockTab("diag") },
    { id: "tab-preflight", group: "面板", label: "打开发布前体检", run: () => revealDockTab("preflight") },
    { id: "tab-topo", group: "面板", label: "打开拓扑面板", run: () => revealDockTab("topo") },
    { id: "tab-chain", group: "面板", label: "打开链路面板", run: () => revealDockTab("chain") },
    { id: "tab-timeline", group: "面板", label: "打开时间轴面板", run: () => revealDockTab("timeline") },
    { id: "tab-flow", group: "面板", label: "打开项目流程面板", run: () => revealDockTab("flow") },
    { id: "tab-preview", group: "面板", label: "打开游戏预览面板", run: () => revealDockTab("preview") },
    { id: "tab-sim", group: "面板", label: "打开模拟面板", run: () => revealDockTab("sim") },
    { id: "tab-mods", group: "面板", label: "打开模组面板", run: () => revealDockTab("mods") },
    { id: "tab-backup", group: "面板", label: "打开备份面板", run: () => revealDockTab("backup") },
    { id: "layout-standard", group: "布局", label: "重置面板布局（标准：资源树 / 编辑器 / 工具 / AI 右下）", run: () => applyDockPreset("standard") },
    { id: "layout-writing", group: "布局", label: "布局：写作模式（AI 助手右侧通高）", run: () => applyDockPreset("writing") },
    { id: "layout-debug", group: "布局", label: "布局：调试模式（工具通高，诊断 / 模拟 / AI 在底部）", run: () => applyDockPreset("debug") },
    { id: "sim", group: "运行", label: "离线模拟当前扩展", keybinding: "Ctrl+Shift+F5", run: () => triggerSim() },
    { id: "game", group: "运行", label: "启动真游戏（部署并进入扩展）", keybinding: "F5", run: () => void launchGame() },
    { id: "game-panel", group: "运行", label: "打开真游戏面板", run: () => setGameOpen(true) },
    { id: "git", group: "协作", label: "打开 Git 版本管理", run: () => setGitOpen(true) },
    { id: "workspace", group: "协作", label: "打开 / 新建工作区", run: () => setWsModal(true) },
    { id: "settings", group: "应用", label: "打开设置", run: () => setSettingsOpen(true) },
    { id: "update", group: "应用", label: "检查更新", run: () => { setUpdateInfo(null); setUpdateOpen(true); } },
  ];

  const toggleTrust = async () => {
    if (!ws) return;
    const next = ws.trust !== "trusted";
    if (next) {
      const ok = window.confirm(
        "将当前工作区标记为 Trusted（受信）？\n\n受信后允许保存文件、执行 Git 写操作与后续热重载；初始化/提交/切换分支/回滚仍需逐次确认。",
      );
      if (!ok) return;
    }
    try {
      const info = await api.setTrust(next);
      setWs(info);
      // 记住这次选择，下次打开同一工作区不再重复询问。
      localStorage.setItem(`hnx.trust.${info.root}`, next ? "trusted" : "restricted");
      showToast(next ? "工作区已切换为 Trusted" : "工作区已切换为 Restricted", "ok");
      void refreshGit();
    } catch (e) {
      showToast(String(e), "error");
    }
  };

  const onboardingDone = (enabled: boolean, snooze: boolean) => {
    const root = ws?.root ?? "";
    const kind = onboarding?.kind;
    setOnboarding(null);
    if (snooze) {
      if (root) {
        localStorage.setItem(`hnx.git.snooze.${root}`, "1");
        setSnoozeBanner(true);
      }
      return;
    }
    if (!enabled && root) {
      sessionStorage.setItem(`hnx.git.dismissed.${root}`, "1");
      localStorage.removeItem(`hnx.git.snooze.${root}`);
      setSnoozeBanner(false);
    }
    if (enabled && root) {
      localStorage.removeItem(`hnx.git.snooze.${root}`);
      setSnoozeBanner(false);
    }
    if (kind) {
      void (async () => {
        try {
          const info = await api.workspaceCurrent();
          if (info) setWs(info);
        } catch {
          /* ignore */
        }
        await refreshGit();
      })();
    }
  };

  if (!isTauri) {
    return (
      <div className="welcome">
        <div className="welcome-card">
          <div className="welcome-brand">
            <div className="brand-mark">H</div>
            <div>
              <h1>HNX <span>//</span> Studio</h1>
              <p className="dim">桌面壳基于 Tauri v2。当前页面运行在普通浏览器中，IPC 命令不可用。</p>
            </div>
          </div>
          <p>请使用 <code>npm run tauri dev</code> 启动桌面应用，或先运行 <code>cargo run -p hnx-cli -- check &lt;dir&gt;</code> 使用核心 CLI。</p>
        </div>
      </div>
    );
  }

  if (booting) {
    return <div className="booting">HNX Studio // 初始化…</div>;
  }

  if (!ws) {
    return (
      <>
        <WelcomeScreen
          onToast={showToast}
          recent={recent}
          onOpenRecent={(p) => void openRecent(p)}
          onRemoveRecent={removeRecent}
        />
        {updateOpen && (
          <UpdateModal
            initial={updateInfo}
            onClose={() => setUpdateOpen(false)}
            onToast={showToast}
          />
        )}
        {toast && <div className={`toast toast-${toast.kind}`}>{toast.msg}</div>}
      </>
    );
  }

  const summary = snapshot?.diag.summary;

  /** 停靠页签标题：名称 + 数量 / 错误徽标。 */
  const dockTitle = (label: string, badge?: number | null, tone: "err" | "warn" | "info" = "info") => (
    <span className="dock-tab-title">
      {label}
      {badge != null && badge > 0 && <span className={"dock-tab-badge " + tone}>{badge}</span>}
    </span>
  );

  /** 尚未完成分析时工具页签的占位（备份面板不依赖分析结果，不走这里）。 */
  const snapshotGate = (render: () => ReactElement): ReactElement =>
    snapshot ? (
      render()
    ) : (
      <div className="empty-hint">
        {analysisError ? "分析失败：" + analysisError : analyzing ? "正在分析工程…" : "等待分析"}
      </div>
    );

  /** 停靠区页签注册表：内容每次渲染重建，rc-dock 按 id 更新标题与内容。 */
  const freshDockTabs: TabDefinitions = {
    tree: {
      group: "tree",
      title: dockTitle("资源"),
      closable: false,
      content: (
        <aside className="left-pane">
          <FileTree
            tree={tree}
            activePath={activePath}
            dirtyPaths={dirtyPaths}
            renamingPath={renamingPath}
            revealPath={reveal?.path ?? null}
            revealNonce={reveal?.nonce}
            onRenameCommit={(path, name) => void commitRename(path, name)}
            onRenameCancel={() => setRenamingPath(null)}
            onOpen={(p) => void openFile(p)}
            actions={{
              trusted: ws?.trust === "trusted",
              onCreate: (dir, kind) => void createDoc(dir, kind),
              onCreateFile: (dir) => void createPlainFile(dir),
              onCreateFolder: (dir) => void createFolder(dir),
              onRename: (path) => {
                if (requireTrusted()) setRenamingPath(path);
              },
              onDelete: (path) => void deletePath(path),
              onRefs: (path) => void showRefs(path),
            }}
          />
          {snapshot && (
            <div className="pane-side-info">
              <div className="section-label">扩展概览</div>
              <div className="kv"><span>节点</span><b>{snapshot.topo.summary.node_count}</b></div>
              <div className="kv"><span>连接</span><b>{snapshot.topo.summary.edge_count}</b></div>
              <div className="kv"><span>任务</span><b>{snapshot.missions.length}</b></div>
              <div className="kv"><span>未解析引用</span><b className={snapshot.topo.summary.unresolved_count ? "warn-text" : ""}>{snapshot.topo.summary.unresolved_count}</b></div>
            </div>
          )}
        </aside>
      ),
    },
    editor: {
      group: "editor",
      title: dockTitle("编辑器"),
      closable: false,
      content: (
        <section className="center-pane" ref={centerPaneRef}>
          <div className="tabbar">
            {tabs.map((t) => (
              <div
                key={t.path}
                className={`file-tab ${t.path === activePath ? "active" : ""}`}
                onClick={() => setActivePath(t.path)}
              >
                <span className="tab-name">{t.path.split("/").pop()}</span>
                {t.text !== t.savedText && <span className="dirty-dot" />}
                <button
                  className="tab-close"
                  onClick={(e) => {
                    e.stopPropagation();
                    closeTab(t.path);
                  }}
                >
                  ✕
                </button>
              </div>
            ))}
            {tabs.length === 0 && <span className="dim tab-empty">左侧选择文件开始编辑</span>}
          </div>
          {activeTab ? (
            <>
              <div className="editor-toolbar">
                <div className="crumb" title={activeTab.path}>
                  {activeTab.path.split("/").map((seg, i, arr) => {
                    const segPath = arr.slice(0, i + 1).join("/");
                    const isDir = i < arr.length - 1;
                    return (
                      <span key={segPath} className="crumb-item">
                        {i > 0 && <span className="crumb-sep">›</span>}
                        <button
                          className={`crumb-seg ${isDir ? "" : "crumb-file"}`}
                          title={isDir ? "在资源树中定位此目录" : activeTab.path}
                          onClick={() => {
                            if (isDir) setReveal({ path: segPath, nonce: Date.now() });
                          }}
                        >
                          {seg}
                        </button>
                      </span>
                    );
                  })}
                  {tagChain.map((t, i) => (
                    <span key={`tag-${t.offset}-${i}`} className="crumb-item">
                      <span className="crumb-sep">›</span>
                      <button
                        className="crumb-seg crumb-tag"
                        title={`跳转到 <${t.name}> 标签`}
                        onClick={() => {
                          const head = activeTab.text.slice(0, t.offset);
                          const line = head.split("\n").length;
                          const col = head.length - head.lastIndexOf("\n");
                          setJump({ path: activeTab.path, line, col, nonce: Date.now() });
                        }}
                      >
                        &lt;{t.name}&gt;
                      </button>
                    </span>
                  ))}
                  {activeTab.text !== activeTab.savedText && <span className="unsaved-chip">未保存</span>}
              </div>
                <div className="view-toggle">
                  {activeTab.mode !== "audio" && (
                    <button
                      className={activeTab.mode === "code" ? "active" : ""}
                      onClick={() => setTabs((prev) => prev.map((t) => (t.path === activeTab.path ? { ...t, mode: "code" } : t)))}
                    >
                      源码
                    </button>
                  )}
                  {activeTab.mode !== "audio" && (
                    <button
                      className={activeTab.mode === "form" ? "active" : ""}
                      disabled={!formKindFor(activeTab.path)}
                      title={
                        formKindFor(activeTab.path) === "actions"
                          ? "可视化编辑条件与动作，与源码双向同步"
                          : formKindFor(activeTab.path)
                            ? "表单与源码双向同步"
                            : "该文件类型没有表单视图（支持 ExtensionInfo / Actions / 节点 / 任务 / 主题 / 人物）"
                      }
                      onClick={() => setTabs((prev) => prev.map((t) => (t.path === activeTab.path ? { ...t, mode: "form" } : t)))}
                    >
                      {formKindFor(activeTab.path) === "actions" ? "动作" : "表单"}
                    </button>
                  )}
                  {formKindFor(activeTab.path) === "theme" && (
                    <button
                      className={activeTab.mode === "theme" ? "active" : ""}
                      title="按 CustomTheme 的真实字段渲染配色预览（未写字段用游戏默认值）"
                      onClick={() => setTabs((prev) => prev.map((t) => (t.path === activeTab.path ? { ...t, mode: "theme" } : t)))}
                    >
                      预览
                    </button>
                  )}
                </div>
                {contextInfo && activeTab.mode === "code" && (
                  <span className="ctx-chip" title={contextInfo.note ?? ""}>
                    补全上下文: {contextInfo.context}
                  </span>
                )}
                {activeTab.mode === "code" && (
                  <>
                    <button
                      className="ghost-btn small"
                      disabled={!/\.xml$/i.test(activeTab.path)}
                      title="格式化 XML（Shift+Alt+F），改动进入未保存缓冲区"
                      onClick={() => void formatActive()}
                    >
                      格式化
                    </button>
                    <button
                      className={`ghost-btn small${outlineOpen ? " settings-on" : ""}`}
                      title="显示 / 隐藏文档大纲"
                      onClick={() => setOutlineOpen((v) => !v)}
                    >
                      大纲
                    </button>
                    <button
                      className="ghost-btn small"
                      title="查看当前文件的本地历史（每次保存前的旧内容）"
                      onClick={() => setHistoryFor(activeTab.path)}
                    >
                      历史
                    </button>
                  </>
                )}
                <button
                  className="ghost-btn small snippet-open-btn"
                  title="聚焦右侧 AI 助手面板（可拖动 / 合并 / 浮动）"
                  onClick={() => revealDockTab("ai")}
                >
                  ✦ AI 助手
                </button>
                <button
                  className="ghost-btn small snippet-open-btn"
                  title="打开模板库，插入节点/任务/动作等 XML 片段"
                  onClick={() => setSnippetOpen(true)}
                >
                  ❖ 模板库
                </button>
              </div>
              <div className="editor-area">
                {activeTab.mode === "audio" ? (
                  <AudioPlayer rel={activeTab.path} />
                ) : activeTab.mode === "theme" ? (
                  <ThemePreview rel={activeTab.path} text={activeTab.text} />
                ) : activeTab.mode === "code" ? (
                  <CodeEditor
                    key={activeTab.path}
                    path={activeTab.path}
                    value={activeTab.text}
                    diagnostics={activeFileDiagnostics}
                    externalNonce={activeTab.externalNonce}
                    jump={jump}
                    lenses={settings.lineLenses ? lenses : []}
                    outlineOpen={outlineOpen}
                    onJumpToken={(token) => void jumpToken(token)}
                    autocompleteOnType={settings.autocompleteOnType}
                    ctrlEnter={settings.ctrlEnter}
                    insertRequest={insertRequest}
                    onChange={(text) =>
                      setTabs((prev) => prev.map((t) => (t.path === activeTab.path ? { ...t, text } : t)))
                    }
                    onCursor={(line, col) => setCursor({ line, col })}
                    onContextInfo={setContextInfo}
                    onError={(m) => showToast(m, "error")}
                  />
                ) : formKindFor(activeTab.path) === "actions" ? (
                  <ActionEditor
                    key={activeTab.path}
                    rel={activeTab.path}
                    text={activeTab.text}
                    onApply={(newText) =>
                      setTabs((prev) =>
                        prev.map((t) =>
                          t.path === activeTab.path
                            ? { ...t, text: newText, externalNonce: t.externalNonce + 1 }
                            : t,
                        ),
                      )
                    }
                    onOpenSource={(line, col) => {
                      const tab = activeTabRef.current;
                      if (!tab) return;
                      setTabs((prev) => prev.map((t) => (t.path === tab.path ? { ...t, mode: "code" } : t)));
                      setJump({ path: tab.path, line, col, nonce: Date.now() });
                    }}
                    onOpenExternal={(file, line, col) => void openAt(file, null, line, col)}
                    onError={(m) => showToast(m, "error")}
                  />
                ) : (
                  <FormPanel
                    rel={activeTab.path}
                    text={activeTab.text}
                    onApply={(newText, _edits) =>
                      setTabs((prev) =>
                        prev.map((t) =>
                          t.path === activeTab.path
                            ? { ...t, text: newText, externalNonce: t.externalNonce + 1 }
                            : t,
                        ),
                      )
                    }
                    onOpenSource={(line, col) => {
                      const tab = activeTabRef.current;
                      if (!tab) return;
                      setTabs((prev) => prev.map((t) => (t.path === tab.path ? { ...t, mode: "code" } : t)));
                      setJump({ path: tab.path, line, col, nonce: Date.now() });
                    }}
                    onError={(m) => showToast(m, "error")}
                  />
                )}
              </div>
            </>
          ) : (
            <div className="no-file">
              <div>选择左侧文件，或按 <kbd>Ctrl</kbd>+<kbd>P</kbd> 快速跳转节点 / 任务 / 文件。</div>
              <div className="dim">
                <kbd>Ctrl</kbd>+<kbd>S</kbd> 保存 · <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>S</kbd> 全部保存 ·{" "}
                <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F</kbd> 全项目搜索 ·{" "}
                <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>P</kbd> 命令面板 ·{" "}
                <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F5</kbd> 离线模拟 · <kbd>F5</kbd> 启动真游戏
              </div>
            </div>
          )}
        </section>
      ),
    },
    diag: {
      group: "tool",
      title: dockTitle(
        "诊断",
        summary ? summary.errors + summary.warnings : null,
        summary && summary.errors > 0 ? "err" : "warn",
      ),
      closable: true,
      content: snapshotGate(() => (
        <DiagnosticsPanel
          diagnostics={snapshot!.diag.diagnostics}
          docs={snapshot!.docs}
          onOpen={(d, doc) => void openDiagnostic(d, doc)}
          onFix={(d, doc) => void applyQuickFix(d.code, doc, d.primary.byte_start, d.primary.byte_end)}
          onFixAll={() => void applyQuickFixAll()}
          ignoredCount={snapshot!.diag.ignored}
          onIgnoreCode={ignoreDiagnosticCode}
        />
      )),
    },
    sim: {
      group: "tool",
      title: dockTitle("模拟"),
      closable: true,
      content: snapshotGate(() => (
        <SimPanel
          dirty={dirtyDocs}
          refreshNonce={treeNonce}
          runSignal={simSignal}
          onOpen={(doc, span) => void openAt(doc, span)}
        />
      )),
    },
    preflight: {
      group: "tool",
      title: dockTitle("体检", snapshot?.checklist.fail ?? null, "err"),
      closable: true,
      content: snapshotGate(() => (
        <PreflightPanel
          checklist={snapshot!.checklist}
          diagnostics={snapshot!.diag.diagnostics}
          docs={snapshot!.docs}
          onOpen={(d, doc) => void openDiagnostic(d, doc)}
          onToast={showToast}
        />
      )),
    },
    topo: {
      group: "tool",
      title: dockTitle("拓扑"),
      closable: true,
      content: snapshotGate(() => (
        <TopoGraph
          snapshot={snapshot!}
          onOpen={(doc, span) => void openAt(doc, span)}
          editable={ws.trust === "trusted"}
          onLinkEdit={onTopoLinkEdit}
          onRenameSymbol={(kind, old) => setRenameSpec({ kind, old })}
        />
      )),
    },
    chain: {
      group: "tool",
      title: dockTitle("链路"),
      closable: true,
      content: snapshotGate(() => (
        <ChainPanel
          dirty={dirtyDocs}
          missions={snapshot!.missions}
          refreshNonce={treeNonce}
          onOpen={(doc, span) => void openAt(doc, span)}
        />
      )),
    },
    timeline: {
      group: "tool",
      title: dockTitle("时间轴"),
      closable: true,
      content: snapshotGate(() => (
        <TimelinePanel timeline={snapshot!.timeline} onOpen={(doc, span) => void openAt(doc, span)} />
      )),
    },
    flow: {
      group: "tool",
      title: dockTitle("流程"),
      closable: true,
      content: (
        <FlowPanel
          key={ws.root}
          dirty={dirtyDocs}
          refreshNonce={treeNonce}
          onOpen={(doc, line, col) => void openAt(doc, null, line, col)}
          onAskAi={(prompt) => {
            revealDockTab("ai");
            void aiChat.send(prompt);
          }}
          onToast={(msg, kind) => showToast(msg, kind ?? "info")}
        />
      ),
    },
    preview: {
      group: "tool",
      title: dockTitle("预览"),
      closable: true,
      content: (
        <PreviewPanel
          key={ws.root}
          dirty={dirtyDocs}
          onOpen={(doc, line, col) => void openAt(doc, null, line, col)}
          onAskAi={(prompt) => {
            revealDockTab("ai");
            void aiChat.send(prompt);
          }}
        />
      ),
    },
    mods: {
      group: "tool",
      title: dockTitle("模组", snapshot?.mods.mods.length ?? null, "info"),
      closable: true,
      content: snapshotGate(() => (
        <ModsPanel
          mods={snapshot!.mods}
          selectedPath={selectedModPath}
          onSelect={(p) => setSelectedModPath(p)}
        />
      )),
    },
    backup: {
      group: "tool",
      title: dockTitle("备份"),
      closable: true,
      content: (
        <BackupPanel
          key={ws.root}
          refreshNonce={backupNonce}
          onRestored={(res) => void onBackupRestored(res)}
          onToast={(msg, kind) => showToast(msg, kind ?? "info")}
          onError={(msg) => showToast(msg, "error")}
        />
      ),
    },
    ai: {
      group: "tool",
      title: dockTitle("AI 助手"),
      closable: false,
      content: (
        <AiPanel
          chat={aiChat}
          settings={settings}
          trusted={ws.trust === "trusted"}
          onOpenSettings={() => setSettingsOpen(true)}
          onChangeSettings={setSettings}
          tree={tree}
          activeFile={activePath}
        />
      ),
    },
  };
  // 拖动进行中沿用上一次的 tabs 引用，避免 rc-dock 在拖动中途克隆页签对象（见 dockDragRef 注释）。
  if (!dockDragRef.current || !dockTabsRef.current) {
    dockTabsRef.current = freshDockTabs;
  }
  const dockTabs = dockTabsRef.current;

  /** 分组：资源树 / 编辑器锁定在默认位置（仍可拖宽），工具页签与 AI 面板可自由拖动、合并、浮动、最大化。 */
  const dockGroups: Record<string, TabGroup> = {
    tree: { tabLocked: true, disableDock: true, floatable: false, maximizable: false },
    editor: { tabLocked: true, disableDock: true, floatable: false, maximizable: false },
    tool: {
      floatable: true,
      maximizable: true,
      /** 用写明「最大化 / 还原」的按钮替代 rc-dock 默认那个容易误认成关闭/勾选框的小方框。 */
      panelExtra: ToolPanelExtra,
      preferredFloatWidth: [340, 960],
      preferredFloatHeight: [240, 760],
    },
  };

  const gitLabel = git?.is_repo
    ? `${git.branch ?? "detached"}${git.clean ? "" : ` · ${git.staged + git.unstaged + git.untracked} 变`}`
    : "无仓库";

  return (
    <div className="app-shell">
      <header className="topbar">
        <div className="brand">
          <span className="brand-name">HNX</span>
          <span className="brand-sep">//</span>
          <span className="brand-sub">HACKNET EXTENSION STUDIO</span>
        </div>
        <div className="ws-name" title={ws.root}>
          {ws.extension_name ?? ws.name}
          <span className="ws-root">{ws.root}</span>
        </div>
        <div className="topbar-actions">
          <div className="mode-switch" title="当前工作模式">
            <button className="active" title="诊断、拓扑、时间轴、模拟器均基于离线模型">离线模拟器</button>
            <button
              className={gameStatus.running ? "active" : ""}
              onClick={() => setGameOpen(true)}
              title={
                gameStatus.running
                  ? `游戏运行中（pid ${gameStatus.pid}，扩展 ${gameStatus.extension ?? "—"}）；点击查看启动配置`
                  : "真游戏：自动检测安装、部署当前扩展并直接启动进扩展"
              }
            >
              ◈ 真游戏 · {gameStatus.running ? `运行中 #${gameStatus.pid}` : "未连接"}
            </button>
          </div>
          <button
            className={`pill git-pill ${git?.is_repo ? (git.clean ? "clean" : "dirty") : ""}`}
            onClick={() => setGitOpen(true)}
            title="打开 Git 版本管理（仅本地）"
          >
            ⎇ {gitLabel}
          </button>
          <button
            className={`pill trust-pill ${ws.trust === "trusted" ? "trusted" : "restricted"}`}
            onClick={() => void toggleTrust()}
            title="工作区信任等级：Restricted 只读 / Trusted 允许写操作"
          >
            {ws.trust === "trusted" ? "TRUSTED" : "RESTRICTED"}
          </button>
          <div className="topbar-btns">
            <button className="ghost-btn small" onClick={() => setWsModal(true)}>打开/新建</button>
            <button
              className="ghost-btn small"
              onClick={() => void saveActive()}
              disabled={!activeTab || activeTab.mode === "audio"}
              title={activeTab?.mode === "audio" ? "音频文件只读，无需保存" : "保存当前文件（Ctrl+S）"}
            >
              保存
            </button>
            <button
              className="ghost-btn small"
              onClick={() => void saveAll()}
              disabled={dirtyDocs.length === 0 || ws.trust !== "trusted"}
              title={
                dirtyDocs.length
                  ? `保存全部 ${dirtyDocs.length} 个未保存文件（Ctrl+Alt+S）`
                  : "没有未保存的修改"
              }
            >
              全部保存{dirtyDocs.length ? ` ${dirtyDocs.length}` : ""}
            </button>
            <button
              className="ghost-btn small"
              onClick={() => setSearchOpen(true)}
              title="全项目搜索与替换（Ctrl+Shift+F）"
            >
              搜索
            </button>
            <div className="panel-menu-wrap">
              <button
                className={`ghost-btn small ${panelMenuOpen ? "settings-on" : ""}`}
                onClick={() => setPanelMenuOpen((v) => !v)}
                title="打开或恢复已关闭的面板（AI 助手 / 诊断 / 体检 / 拓扑…）"
              >
                面板 ▾
              </button>
              {panelMenuOpen && (
                <>
                  <div className="panel-menu-backdrop" onClick={() => setPanelMenuOpen(false)} />
                  <div className="panel-menu">
                    <div className="panel-menu-head">面板（✓ 已打开 · ＋ 点击打开）</div>
                    {PANEL_MENU_ITEMS.map((item) => {
                      const open = Boolean(dockRef.current?.find(item.id));
                      return (
                        <button
                          key={item.id}
                          className={`panel-menu-item ${open ? "open" : ""}`}
                          onClick={() => {
                            revealDockTab(item.id);
                            setPanelMenuOpen(false);
                          }}
                        >
                          <span className="pm-check">{open ? "✓" : "＋"}</span>
                          <span className="pm-label">{item.label}</span>
                          <span className="pm-state">{open ? "聚焦" : "打开"}</span>
                        </button>
                      );
                    })}
                  </div>
                </>
              )}
            </div>
            <button className="primary-btn small" onClick={triggerSim} disabled={!ws}>模拟</button>
            <button
              className="icon-btn"
              title="检查更新"
              onClick={() => {
                setUpdateInfo(null);
                setUpdateOpen(true);
              }}
            >
              ↻
            </button>
            <button
              className={`icon-btn ${settings.autosave ? "settings-on" : ""}`}
              title={settings.autosave ? "设置（自动保存已开启）" : "设置"}
              onClick={() => setSettingsOpen(true)}
            >
              ⚙
            </button>
          </div>
        </div>
      </header>

      {snoozeBanner && git && !git.is_repo && (
        <div className="banner">
          <span>此扩展尚未启用 Git 版本管理（已选择稍后提醒）。</span>
          <button className="link-btn" onClick={() => setOnboarding({ kind: "import" })}>立即启用</button>
          <button
            className="link-btn"
            onClick={() => {
              if (ws) sessionStorage.setItem(`hnx.git.dismissed.${ws.root}`, "1");
              setSnoozeBanner(false);
            }}
          >
            本次会话不再提醒
          </button>
        </div>
      )}

      <div className="dock-shell">
        <DockLayout
          ref={dockRef}
          defaultLayout={dockInitialLayout}
          tabs={dockTabs}
          groups={dockGroups}
          style={{ width: "100%", height: "100%" }}
          onLayoutChange={handleDockLayoutChange}
        />
      </div>

      <footer className="statusbar">
        <span className={`status-item mode-pill ${analyzing ? "busy" : ""}`}>{analyzing ? "分析中…" : `已分析 ${analyzedAt || "—"}`}</span>
        {summary && (
          <>
            <span className="status-item err-text">✖ {summary.errors}</span>
            <span className="status-item warn-text">⚠ {summary.warnings}</span>
            <span className="status-item">ℹ {summary.infos + summary.hints}</span>
          </>
        )}
        {snapshot?.schema_status?.error && (
          <span
            className="status-item err-text"
            title={`${snapshot.schema_status.error}（已回退内置 schema）`}
          >
            自定义 Schema 解析失败
          </span>
        )}
        {snapshot?.schema_status?.custom && (
          <span
            className="status-item schema-ok"
            title=".hnx/schema.json 覆盖层已生效"
          >
            自定义 Schema · {snapshot.schema_status.entries}
          </span>
        )}
        <span className="status-item">Ln {cursor.line}, Col {cursor.col}</span>
        {dirtyDocs.length > 0 && <span className="status-item warn-text">{dirtyDocs.length} 个未保存文件</span>}
        <span className="status-spacer" />
        {snapshot && snapshot.load_errors.length > 0 && (
          <span className="status-item err-text" title={snapshot.load_errors.join("\n")}>加载错误 {snapshot.load_errors.length}</span>
        )}
        <span className="status-item">
          ⎇ {git?.is_repo ? `${git.branch ?? "detached"} ${git.clean ? "干净" : `脏 ${git.staged + git.unstaged + git.untracked}`}` : "未启用 Git"}
        </span>
        <span className="status-item">{ws.trust === "trusted" ? "Trusted" : "Restricted"}</span>
        <span className="status-item dim">离线模拟器</span>
      </footer>

      <GitPanel
        open={gitOpen}
        onClose={() => setGitOpen(false)}
        trusted={ws.trust === "trusted"}
        onChanged={() => void refreshGit()}
        onToast={showToast}
      />
      <GitOnboarding
        open={onboarding !== null}
        kind={onboarding?.kind ?? "import"}
        workspaceName={ws.extension_name ?? ws.name}
        onDone={onboardingDone}
        onToast={showToast}
      />
      <QuickJump
        open={quickJumpOpen}
        items={jumpItems}
        onPick={(it) => void openAt(it.path, null, it.line, it.col)}
        onClose={() => setQuickJumpOpen(false)}
      />
      <CommandPalette
        open={paletteOpen}
        commands={paletteCommands}
        onClose={() => setPaletteOpen(false)}
      />
      <RenameSymbolModal
        open={renameSpec !== null}
        initialKind={renameSpec?.kind}
        initialOld={renameSpec?.old}
        dirty={dirtyDocs}
        trusted={ws.trust === "trusted"}
        onClose={() => setRenameSpec(null)}
        onApplied={onSymbolRenamed}
        onError={(m) => showToast(m, "error")}
      />
      <LocalHistoryModal
        open={historyFor !== null}
        rel={historyFor}
        trusted={ws.trust === "trusted"}
        onClose={() => setHistoryFor(null)}
        onRestored={onHistoryRestored}
        onError={(m) => showToast(m, "error")}
      />
      <SearchPanel
        open={searchOpen}
        onClose={() => setSearchOpen(false)}
        trusted={ws.trust === "trusted"}
        dirtyCount={dirtyDocs.length}
        onOpenHit={(file, line, col) => {
          setSearchOpen(false);
          void openAt(file, null, line, col);
        }}
        onReplaced={(res) => void onSearchReplaced(res)}
        onToast={showToast}
      />
      <SnippetLibrary
        open={snippetOpen}
        onClose={() => setSnippetOpen(false)}
        canInsert={ws.trust === "trusted" && activeTab?.mode === "code"}
        onInsert={insertSnippet}
        onToast={showToast}
      />
      <SettingsPanel
        open={settingsOpen}
        onClose={() => setSettingsOpen(false)}
        settings={settings}
        onChange={setSettings}
        trusted={ws.trust === "trusted"}
        dirtyCount={dirtyDocs.length}
        schemaStatus={snapshot?.schema_status ?? null}
        onScaffoldSchema={() => void scaffoldCustomSchema()}
        uiTheme={uiTheme}
        onUiTheme={(id) => setUiTheme(id)}
      />
      <GamePanel
        open={gameOpen}
        onClose={() => setGameOpen(false)}
        settings={settings}
        onChange={setSettings}
        projectRoot={ws.root}
        defaultExtension={projectName}
        status={gameStatus}
        onLaunched={() => void refreshGameStatus()}
        onToast={showToast}
        onOpenLocation={(rel, line) => {
          setGameOpen(false);
          void openAt(rel, null, line, 1);
        }}
      />
      {wsModal && (
        <WorkspaceModal
          onClose={() => setWsModal(false)}
          onToast={(msg, kind) => showToast(msg, kind as ToastKind)}
        />
      )}
      {updateOpen && (
        <UpdateModal
          initial={updateInfo}
          onClose={() => setUpdateOpen(false)}
          onToast={showToast}
        />
      )}
      {toast && <div key={toast.id} className={`toast toast-${toast.kind}`}>{toast.msg}</div>}
    </div>
  );
}
