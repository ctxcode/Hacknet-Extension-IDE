import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { PointerEvent as ReactPointerEvent } from "react";
import { api, DirtyDoc } from "../api";
import type { FlowEdge, FlowNode, FlowPos, ProjectFlow } from "../types";

interface Props {
  dirty: DirtyDoc[];
  refreshNonce: number;
  /** 定位到源码文件（1 起始行列）。 */
  onOpen: (doc: string, line: number, col: number) => void;
  /** 把整理好的流程说明交给右侧 AI 助手。 */
  onAskAi?: (prompt: string) => void;
  onToast?: (msg: string, kind?: "info" | "error" | "ok") => void;
}

interface ViewState {
  k: number;
  tx: number;
  ty: number;
}

const KIND_LABEL: Record<string, string> = {
  entry: "入口",
  mission: "任务",
  actions: "条件动作",
  script: "脚本",
  missing: "缺失",
};

function routeEdge(a: FlowNode, b: FlowNode): { d: string; lx: number; ly: number } {
  const acx = a.x + a.w / 2;
  const acy = a.y + a.h / 2;
  const bcx = b.x + b.w / 2;
  const bcy = b.y + b.h / 2;
  if (Math.abs(acx - bcx) < Math.min(a.w, b.w) * 0.6) {
    if (b.y >= a.y + a.h - 4) {
      const sx = acx;
      const sy = a.y + a.h;
      const tx = bcx;
      const ty = b.y;
      const off = Math.max(22, (ty - sy) * 0.45);
      return {
        d: `M ${sx} ${sy} C ${sx} ${sy + off}, ${tx} ${ty - off}, ${tx} ${ty}`,
        lx: (sx + tx) / 2 + 8,
        ly: (sy + ty) / 2,
      };
    }
    const sx = acx;
    const sy = a.y;
    const tx = bcx;
    const ty = b.y + b.h;
    const off = Math.max(22, (sy - ty) * 0.45);
    return {
      d: `M ${sx} ${sy} C ${sx} ${sy - off}, ${tx} ${ty + off}, ${tx} ${ty}`,
      lx: (sx + tx) / 2 + 8,
      ly: (sy + ty) / 2,
    };
  }
  if (b.x >= a.x + a.w - 4) {
    const sx = a.x + a.w;
    const sy = acy;
    const tx = b.x;
    const ty = bcy;
    const dx = Math.max(26, (tx - sx) * 0.45);
    return {
      d: `M ${sx} ${sy} C ${sx + dx} ${sy}, ${tx - dx} ${ty}, ${tx} ${ty}`,
      lx: (sx + tx) / 2,
      ly: (sy + ty) / 2 - 6,
    };
  }
  if (a.x >= b.x + b.w - 4) {
    const sx = acx;
    const sy = a.y + a.h;
    const tx = bcx;
    const ty = b.y + b.h;
    const dip = Math.max(sy, ty) + 52;
    return {
      d: `M ${sx} ${sy} C ${sx} ${dip}, ${tx} ${dip}, ${tx} ${ty}`,
      lx: (sx + tx) / 2,
      ly: dip - 8,
    };
  }
  const sx = acx;
  const sy = a.y + a.h;
  const tx = bcx;
  const ty = b.y;
  const off = Math.max(24, (ty - sy) * 0.4);
  return {
    d: `M ${sx} ${sy} C ${sx} ${sy + off}, ${tx} ${ty - off}, ${tx} ${ty}`,
    lx: (sx + tx) / 2,
    ly: (sy + ty) / 2,
  };
}

function buildMermaid(flow: ProjectFlow): string {
  const esc = (s: string) => s.replace(/"/g, "'").replace(/\r?\n/g, " ").trim();
  const idOf = (id: string) => "n" + id.replace(/[^a-zA-Z0-9]/g, "_");
  const lines = ["flowchart LR"];
  for (const n of flow.nodes) {
    const title = esc(n.kind === "missing" ? `缺失: ${n.title}` : n.title);
    const shape =
      n.kind === "mission"
        ? `["${title}"]`
        : n.kind === "actions"
          ? `{{"${title}"}}`
          : n.kind === "missing"
            ? `[["${title}"]]`
            : n.kind === "script"
              ? `[/"${title}"/]`
              : `("${title}")`;
    lines.push(`  ${idOf(n.id)}${shape}`);
  }
  for (const e of flow.edges) {
    const label = esc(e.label || e.kind);
    const arrow = e.heuristic ? "-.->" : "-->";
    lines.push(`  ${idOf(e.from)} ${arrow}|${label}| ${idOf(e.to)}`);
  }
  return lines.join("\n");
}

function buildAiPrompt(flow: ProjectFlow): string {
  const s = flow.summary;
  const lines: string[] = [
    "请基于下面由 HNX Studio 生成的「项目流程图」，审查这个 Hacknet 扩展的任务与条件动作编排：找出可能断链、不可达任务、flag 不匹配、循环与缺失引用，并给出具体修改建议。",
    `扩展：${flow.entry.extension_name ?? "(未命名)"}`,
    `入口：StartingMission=${flow.entry.starting_mission || "—"}；StartingActions=${flow.entry.starting_actions || "—"}`,
    `统计：任务 ${s.reachable_missions}/${s.missions} 可达；条件动作文件 ${s.reachable_actions}/${s.actions} 可达；脚本 ${s.scripts}；边 ${s.edges}；问题 ${s.issues}`,
    "节点：",
  ];
  for (const n of flow.nodes.slice(0, 90)) {
    const flags = [
      n.required_flags.length ? `需要flag:${n.required_flags.join(",")}` : "",
      n.added_flags.length ? `写入flag:${n.added_flags.join(",")}` : "",
    ]
      .filter(Boolean)
      .join(" ");
    lines.push(
      `- [${n.kind}] ${n.title} (${n.subtitle})${n.reachable ? "" : " [不可达]"}${flags ? " " + flags : ""}`,
    );
  }
  if (flow.issues.length) {
    lines.push("流程问题：");
    for (const it of flow.issues.slice(0, 40)) {
      lines.push(`- [${it.severity}] ${it.message} @ ${it.doc ?? "-"}:${it.line}`);
    }
  }
  lines.push("请按严重度排序输出：1) 最关键的 3-5 个问题；2) 每个问题涉及的文件与修复方法；3) 可选的流程优化。");
  return lines.join("\n");
}

export function FlowPanel({ dirty, refreshNonce, onOpen, onAskAi, onToast }: Props) {
  const [data, setData] = useState<ProjectFlow | null>(null);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(false);
  const [positions, setPositions] = useState<Record<string, FlowPos>>({});
  const [selected, setSelected] = useState("");
  const [hoverNode, setHoverNode] = useState("");
  const [query, setQuery] = useState("");
  const [showIssues, setShowIssues] = useState(false);
  const [view, setView] = useState<ViewState>({ k: 1, tx: 0, ty: 0 });
  const [dragging, setDragging] = useState("");
  const [panning, setPanning] = useState(false);

  const viewportRef = useRef<HTMLDivElement | null>(null);
  const positionsRef = useRef<Record<string, FlowPos>>(positions);
  positionsRef.current = positions;
  const dragRef = useRef<{ id: string; sx: number; sy: number; ox: number; oy: number; moved: boolean } | null>(
    null,
  );
  const panRef = useRef<{ sx: number; sy: number; tx: number; ty: number } | null>(null);
  const didFitRef = useRef(false);
  const pendingFitRef = useRef(false);

  const dirtyKey = useMemo(() => dirty.map((d) => d.rel + d.text.length).join("|"), [dirty]);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    const timer = window.setTimeout(() => {
      Promise.all([
        api.flowView(dirty),
        api
          .flowLayoutGet()
          .catch(() => ({ positions: {} as Record<string, FlowPos> })),
      ])
        .then(([flow, layout]) => {
          if (cancelled) return;
          setError("");
          setData(flow);
          setPositions(layout.positions ?? {});
          setSelected((cur) => (flow.nodes.some((n) => n.id === cur) ? cur : ""));
        })
        .catch((e) => {
          if (!cancelled) setError(String(e));
        })
        .finally(() => {
          if (!cancelled) setLoading(false);
        });
    }, 260);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [dirtyKey, refreshNonce]);

  const renderedNodes = useMemo<FlowNode[]>(() => {
    if (!data) return [];
    return data.nodes.map((n) => {
      const p = positions[n.id];
      return p ? { ...n, x: p.x, y: p.y } : n;
    });
  }, [data, positions]);

  const nodeMap = useMemo(() => new Map(renderedNodes.map((n) => [n.id, n])), [renderedNodes]);

  const bounds = useMemo(() => {
    let minX = Infinity;
    let minY = Infinity;
    let maxX = -Infinity;
    let maxY = -Infinity;
    for (const n of renderedNodes) {
      minX = Math.min(minX, n.x);
      minY = Math.min(minY, n.y);
      maxX = Math.max(maxX, n.x + n.w);
      maxY = Math.max(maxY, n.y + n.h);
    }
    for (const l of data?.lanes ?? []) {
      minX = Math.min(minX, l.x);
      minY = Math.min(minY, l.y);
      maxX = Math.max(maxX, l.x + l.w);
      maxY = Math.max(maxY, l.y + l.h);
    }
    if (!Number.isFinite(minX) || !Number.isFinite(minY)) {
      return { minX: 0, minY: 0, maxX: 900, maxY: 520 };
    }
    return { minX, minY, maxX: Math.max(maxX, minX + 200), maxY: Math.max(maxY, minY + 200) };
  }, [renderedNodes, data]);

  const worldW = Math.max(700, bounds.maxX + 180);
  const worldH = Math.max(420, bounds.maxY + 180);

  const fitView = useCallback(() => {
    const el = viewportRef.current;
    if (!el) return;
    const cw = el.clientWidth;
    const ch = el.clientHeight;
    if (cw < 40 || ch < 40) return;
    const bw = Math.max(1, bounds.maxX - bounds.minX);
    const bh = Math.max(1, bounds.maxY - bounds.minY);
    const pad = 34;
    const k = Math.min(1.12, Math.max(0.22, Math.min((cw - pad * 2) / bw, (ch - pad * 2) / bh)));
    setView({
      k,
      tx: (cw - bw * k) / 2 - bounds.minX * k,
      ty: (ch - bh * k) / 2 - bounds.minY * k,
    });
  }, [bounds]);

  // 首次载入数据（或工作区切换导致重挂载）时自动适应画布。
  useEffect(() => {
    if (!data) return;
    if (!didFitRef.current) {
      didFitRef.current = true;
      pendingFitRef.current = true;
    }
    if (!pendingFitRef.current) return;
    pendingFitRef.current = false;
    const id = requestAnimationFrame(() => fitView());
    return () => cancelAnimationFrame(id);
  }, [data, positions, fitView]);

  // 滚轮缩放（以鼠标为中心）；issues 抽屉内保留原生滚动。
  useEffect(() => {
    const el = viewportRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      if ((e.target as Element | null)?.closest?.(".flow-issues")) return;
      e.preventDefault();
      const rect = el.getBoundingClientRect();
      const mx = e.clientX - rect.left;
      const my = e.clientY - rect.top;
      setView((v) => {
        const factor = Math.exp(-e.deltaY * 0.0012);
        const k = Math.min(2.4, Math.max(0.22, v.k * factor));
        const ratio = k / v.k;
        return {
          k,
          tx: mx - (mx - v.tx) * ratio,
          ty: my - (my - v.ty) * ratio,
        };
      });
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, []);

  const matches = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q || !data) return null;
    const out = new Set<string>();
    for (const n of data.nodes) {
      const hay = [n.title, n.subtitle, n.id, ...n.summary, ...n.required_flags, ...n.added_flags, ...n.tags]
        .join("\n")
        .toLowerCase();
      if (hay.includes(q)) out.add(n.id);
    }
    return out;
  }, [query, data]);

  const activeNode = hoverNode || selected;
  const connectedNodes = useMemo(() => {
    const out = new Set<string>();
    if (!activeNode || !data) return out;
    out.add(activeNode);
    for (const e of data.edges) {
      if (e.from === activeNode) out.add(e.to);
      if (e.to === activeNode) out.add(e.from);
    }
    return out;
  }, [activeNode, data]);

  const edgePaths = useMemo(() => {
    const out: { edge: FlowEdge; d: string; lx: number; ly: number }[] = [];
    if (!data) return out;
    for (const e of data.edges) {
      const a = nodeMap.get(e.from);
      const b = nodeMap.get(e.to);
      if (!a || !b) continue;
      out.push({ edge: e, ...routeEdge(a, b) });
    }
    return out;
  }, [data, nodeMap]);

  const uid = useMemo(() => "fl" + Math.random().toString(36).slice(2, 8), []);

  // ---- 交互：背景平移 / 节点拖拽 -----------------------------------------

  const onBgPointerDown = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    const target = e.target as Element | null;
    if (target?.closest?.(".flow-node, .flow-issues, .flow-detail")) return;
    panRef.current = { sx: e.clientX, sy: e.clientY, tx: view.tx, ty: view.ty };
    setPanning(true);
    e.currentTarget.setPointerCapture(e.pointerId);
  };

  const onBgPointerMove = (e: ReactPointerEvent<HTMLDivElement>) => {
    const p = panRef.current;
    if (!p) return;
    setView((v) => ({ ...v, tx: p.tx + (e.clientX - p.sx), ty: p.ty + (e.clientY - p.sy) }));
  };

  const endPan = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (!panRef.current) return;
    panRef.current = null;
    setPanning(false);
    try {
      e.currentTarget.releasePointerCapture(e.pointerId);
    } catch {
      /* ignore */
    }
  };

  const onNodePointerDown = (e: ReactPointerEvent<HTMLDivElement>, n: FlowNode) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    dragRef.current = { id: n.id, sx: e.clientX, sy: e.clientY, ox: n.x, oy: n.y, moved: false };
    e.currentTarget.setPointerCapture(e.pointerId);
  };

  const onNodePointerMove = (e: ReactPointerEvent<HTMLDivElement>) => {
    const d = dragRef.current;
    if (!d) return;
    if (!d.moved && Math.hypot(e.clientX - d.sx, e.clientY - d.sy) > 4) d.moved = true;
    if (!d.moved) return;
    if (dragging !== d.id) setDragging(d.id);
    const dx = (e.clientX - d.sx) / view.k;
    const dy = (e.clientY - d.sy) / view.k;
    setPositions((prev) => ({ ...prev, [d.id]: { x: Math.max(6, d.ox + dx), y: Math.max(6, d.oy + dy) } }));
  };

  const onNodePointerUp = (e: ReactPointerEvent<HTMLDivElement>) => {
    const d = dragRef.current;
    dragRef.current = null;
    if (!d) return;
    try {
      e.currentTarget.releasePointerCapture(e.pointerId);
    } catch {
      /* ignore */
    }
    if (!d.moved) {
      setSelected(d.id);
      return;
    }
    setDragging("");
    const dx = (e.clientX - d.sx) / view.k;
    const dy = (e.clientY - d.sy) / view.k;
    const finalPos = { x: Math.max(6, d.ox + dx), y: Math.max(6, d.oy + dy) };
    const next = { ...positionsRef.current, [d.id]: finalPos };
    positionsRef.current = next;
    setPositions(next);
    void api
      .flowLayoutSave({ positions: next })
      .catch((err) => onToast?.(`流程布局保存失败：${String(err)}`, "error"));
  };

  const resetLayout = () => {
    positionsRef.current = {};
    setPositions({});
    setSelected("");
    pendingFitRef.current = true;
    void api
      .flowLayoutSave({ positions: {} })
      .then(() => onToast?.("已恢复自动布局", "ok"))
      .catch((err) => onToast?.(String(err), "error"));
  };

  const copyMermaid = async () => {
    if (!data) return;
    const text = buildMermaid(data);
    try {
      await navigator.clipboard.writeText(text);
      onToast?.("已复制 Mermaid 流程图源码到剪贴板", "ok");
    } catch {
      try {
        const ta = document.createElement("textarea");
        ta.value = text;
        ta.style.position = "fixed";
        ta.style.opacity = "0";
        document.body.appendChild(ta);
        ta.select();
        document.execCommand("copy");
        ta.remove();
        onToast?.("已复制 Mermaid 流程图源码到剪贴板", "ok");
      } catch {
        onToast?.("复制失败：当前环境不支持剪贴板", "error");
      }
    }
  };

  const askAi = () => {
    if (!data || !onAskAi) return;
    onAskAi(buildAiPrompt(data));
  };

  const askFix = () => {
    if (!data || !onAskAi || data.issues.length === 0) return;
    const issueLines = data.issues
      .slice(0, 40)
      .map((it) => `- [${it.severity}] ${it.message}${it.doc ? ` @${it.doc}:${it.line}:${it.col}` : ""}`)
      .join("\n");
    onAskAi(
      "请直接检查并修复 HNX Studio 项目流程图检查出的下列问题。可以读取和修改工程里的 XML 文件；修复后请说明改了哪些文件、改了什么，以及为什么能解决问题；不要改动无关内容。\n" +
        `扩展：${data.entry.extension_name ?? "(未命名)"}\n` +
        `入口：StartingMission=${data.entry.starting_mission || "—"}；StartingActions=${data.entry.starting_actions || "—"}\n` +
        `流程问题：\n${issueLines}\n` +
        "请优先修复缺失引用、不可达任务/动作文件、未写入 flag 与 nextMission 问题。",
    );
  };

  const askAboutNode = (n: FlowNode) => {
    if (!onAskAi) return;
    onAskAi(
      `请解释流程图节点「${n.title}」（${n.subtitle}）的作用、它与前后节点的关系，以及可能的风险或改进建议。\n` +
        `节点摘要：${n.summary.join("；") || "—"}\n` +
        `可达：${n.reachable ? "是" : "否"}` +
        (n.required_flags.length ? `\n需要 flag：${n.required_flags.join(", ")}` : "") +
        (n.added_flags.length ? `\n写入 flag：${n.added_flags.join(", ")}` : "") +
        (n.issues.length ? `\n已知问题：${n.issues.join("；")}` : ""),
    );
  };

  const selectedNode = selected ? nodeMap.get(selected) ?? null : null;
  const summary = data?.summary;
  const hasLayoutOverride = Object.keys(positions).length > 0;

  return (
    <div className="flow-panel">
      <div className="flow-toolbar">
        <div className="flow-stats" title="任务 / 条件动作文件的可达数量（从入口沿真实引用边计算）">
          {summary ? (
            <>
              <span>
                任务 <b>{summary.reachable_missions}/{summary.missions}</b>
              </span>
              <span>
                动作 <b>{summary.reachable_actions}/{summary.actions}</b>
              </span>
              <span>
                脚本 <b>{summary.scripts}</b>
              </span>
              {loading && <span className="flow-updating">更新中…</span>}
            </>
          ) : (
            <span>{loading ? "正在构建项目流程…" : "项目流程"}</span>
          )}
        </div>
        <input
          className="flow-search"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="搜索任务 / 动作文件 / flag…"
          title="匹配的节点高亮，其余节点变暗"
        />
        <div className="flow-actions">
          <button className="chip-btn" onClick={() => fitView()} title="缩放并平移，让整张流程图适应窗口">
            适应画布
          </button>
          <button
            className="chip-btn"
            onClick={() => setView({ k: 1, tx: 20, ty: 20 })}
            title="恢复 100% 缩放"
          >
            100%
          </button>
          {hasLayoutOverride && (
            <button className="chip-btn" onClick={resetLayout} title="清除手工拖拽位置，恢复自动布局">
              ↺ 自动布局
            </button>
          )}
          <button
            className={`chip-btn ${showIssues ? "active" : ""} ${data?.issues.length ? "flow-issue-btn" : ""}`}
            onClick={() => setShowIssues((v) => !v)}
            title="查看流程层面的问题（缺失引用 / 不可达 / 循环 / 未写入 flag）"
          >
            {data?.issues.length ? `⚠ 问题 ${data.issues.length}` : "问题 0"}
          </button>
          <button className="chip-btn" onClick={() => void copyMermaid()} disabled={!data} title="复制为 Mermaid flowchart 源码">
            复制 Mermaid
          </button>
          {onAskAi && (
            <button className="chip-btn flow-ai-btn" onClick={askAi} disabled={!data} title="把整张流程图与问题交给 AI 助手审查">
              ✦ AI 解读
            </button>
          )}
        </div>
      </div>

      <div className="flow-stage">
        <div
          className={`flow-viewport ${panning ? "panning" : ""}`}
          ref={viewportRef}
          onPointerDown={onBgPointerDown}
          onPointerMove={onBgPointerMove}
          onPointerUp={endPan}
          onPointerCancel={endPan}
        >
          {error && <div className="flow-error">流程加载失败：{error}</div>}
          {!error && !data && (
            <div className="flow-empty">
              {loading ? "正在构建项目流程…" : "打开一个扩展工程后，这里会显示从入口到任务与条件动作的全项目流程。"}
            </div>
          )}
          {data && (
            <div
              className="flow-world"
              style={{
                width: worldW,
                height: worldH,
                transform: `translate(${view.tx}px, ${view.ty}px) scale(${view.k})`,
              }}
            >
              <svg className="flow-edges" width={worldW} height={worldH} aria-hidden="true">
                <defs>
                  <marker
                    id={`${uid}-arrow`}
                    viewBox="0 0 10 10"
                    refX="8.5"
                    refY="5"
                    markerWidth="7"
                    markerHeight="7"
                    orient="auto-start-reverse"
                  >
                    <path d="M 0 0 L 10 5 L 0 10 z" fill="var(--text-dim)" />
                  </marker>
                  <marker
                    id={`${uid}-arrow-hot`}
                    viewBox="0 0 10 10"
                    refX="8.5"
                    refY="5"
                    markerWidth="7"
                    markerHeight="7"
                    orient="auto-start-reverse"
                  >
                    <path d="M 0 0 L 10 5 L 0 10 z" fill="var(--accent)" />
                  </marker>
                  <marker
                    id={`${uid}-arrow-flag`}
                    viewBox="0 0 10 10"
                    refX="8.5"
                    refY="5"
                    markerWidth="7"
                    markerHeight="7"
                    orient="auto-start-reverse"
                  >
                    <path d="M 0 0 L 10 5 L 0 10 z" fill="var(--amber)" />
                  </marker>
                  <marker
                    id={`${uid}-arrow-red`}
                    viewBox="0 0 10 10"
                    refX="8.5"
                    refY="5"
                    markerWidth="7"
                    markerHeight="7"
                    orient="auto-start-reverse"
                  >
                    <path d="M 0 0 L 10 5 L 0 10 z" fill="var(--red)" />
                  </marker>
                </defs>
                {edgePaths.map(({ edge, d, lx, ly }, i) => {
                  const hot = activeNode != null && (edge.from === activeNode || edge.to === activeNode);
                  const target = nodeMap.get(edge.to);
                  const missing = target?.kind === "missing";
                  const marker = missing
                    ? `${uid}-arrow-red`
                    : edge.heuristic
                      ? `${uid}-arrow-flag`
                      : hot
                        ? `${uid}-arrow-hot`
                        : `${uid}-arrow`;
                  const showLabel = Boolean(edge.label) && (edge.heuristic || hot);
                  return (
                    <g key={`${edge.from}->${edge.to}:${edge.kind}:${edge.label}:${i}`}>
                      <path
                        className={`flow-edge kind-${edge.kind} ${edge.heuristic ? "heuristic" : ""} ${
                          hot ? "hot" : ""
                        } ${missing ? "to-missing" : ""}`}
                        d={d}
                        markerEnd={`url(#${marker})`}
                      />
                      {showLabel && (
                        <text
                          className={`flow-edge-label ${edge.heuristic ? "flag" : ""}`}
                          x={lx}
                          y={ly}
                          textAnchor="middle"
                        >
                          {edge.label}
                        </text>
                      )}
                    </g>
                  );
                })}
              </svg>

              {data.lanes.map((lane) => (
                <div
                  key={lane.id}
                  className={`flow-lane kind-${lane.kind}`}
                  style={{ left: lane.x, top: lane.y, width: lane.w, height: lane.h }}
                >
                  <span className="flow-lane-title">{lane.label}</span>
                </div>
              ))}

              {renderedNodes.map((n) => {
                const dimmed = matches != null && !matches.has(n.id);
                const related = activeNode != null && connectedNodes.has(n.id);
                const cls = [
                  "flow-node",
                  `kind-${n.kind}`,
                  n.reachable ? "" : "unreachable",
                  n.issues.length ? "has-issue" : "",
                  selected === n.id ? "selected" : "",
                  related && selected !== n.id ? "related" : "",
                  dimmed ? "dimmed" : "",
                  dragging === n.id ? "dragging" : "",
                ]
                  .filter(Boolean)
                  .join(" ");
                return (
                  <div
                    key={n.id}
                    className={cls}
                    style={{ left: n.x, top: n.y, width: n.w, height: n.h }}
                    title={`${n.subtitle}\n单击选中 · 双击定位源码 · 拖拽可调整位置`}
                    onPointerDown={(e) => onNodePointerDown(e, n)}
                    onPointerMove={onNodePointerMove}
                    onPointerUp={onNodePointerUp}
                    onPointerCancel={onNodePointerUp}
                    onDoubleClick={(e) => {
                      e.stopPropagation();
                      if (n.doc) onOpen(n.doc, n.line || 1, n.col || 1);
                    }}
                    onMouseEnter={() => setHoverNode(n.id)}
                    onMouseLeave={() => setHoverNode((cur) => (cur === n.id ? "" : cur))}
                  >
                    <div className="flow-node-head">
                      <span className="flow-node-glyph">{n.glyph}</span>
                      <span className="flow-node-title">{n.title}</span>
                      {n.issues.length > 0 && (
                        <span className="flow-node-warn" title={n.issues.join("\n")}>
                          ⚠
                        </span>
                      )}
                    </div>
                    <div className="flow-node-sub">{n.subtitle}</div>
                    <div className="flow-node-lines">
                      {n.summary.slice(0, 2).map((line, i) => (
                        <div key={i} className="flow-node-line" title={line}>
                          {line}
                        </div>
                      ))}
                    </div>
                  </div>
                );
              })}
            </div>
          )}

          {data && data.nodes.length <= 1 && summary && summary.missions === 0 && summary.actions === 0 && (
            <div className="flow-empty-hint">
              未发现任务或条件动作文件：在 Missions/、Actions/ 中新建后，这里会自动生成全项目流程总览。
            </div>
          )}

          {selectedNode && (
            <div className="flow-detail">
              <div className="flow-detail-main">
                <span className="kind-chip">{KIND_LABEL[selectedNode.kind] ?? selectedNode.kind}</span>
                <b>{selectedNode.title}</b>
                <span className="dim">{selectedNode.subtitle}</span>
                {selectedNode.tags.map((t) => (
                  <span key={t} className="flow-tag">
                    {t}
                  </span>
                ))}
                {selectedNode.doc && (
                  <button
                    className="chip-btn"
                    onClick={() => onOpen(selectedNode.doc!, selectedNode.line || 1, selectedNode.col || 1)}
                  >
                    定位源码 {selectedNode.line}:{selectedNode.col}
                  </button>
                )}
                {onAskAi && (
                  <button className="chip-btn" onClick={() => askAboutNode(selectedNode)}>
                    ✦ 问 AI
                  </button>
                )}
                <button className="flow-detail-close" onClick={() => setSelected("")} title="关闭详情">
                  ✕
                </button>
              </div>
              {(selectedNode.required_flags.length > 0 || selectedNode.added_flags.length > 0) && (
                <div className="flow-detail-meta">
                  {selectedNode.required_flags.length > 0 && (
                    <span>需要 flag：{selectedNode.required_flags.join(", ")}</span>
                  )}
                  {selectedNode.added_flags.length > 0 && (
                    <span>写入 flag：{selectedNode.added_flags.join(", ")}</span>
                  )}
                </div>
              )}
              {selectedNode.issues.length > 0 && (
                <div className="flow-detail-issues">
                  {selectedNode.issues.map((msg, i) => (
                    <div key={i}>⚠ {msg}</div>
                  ))}
                </div>
              )}
            </div>
          )}

          {showIssues && data && (
            <div className="flow-issues">
              <div className="flow-issues-head">
                <span>流程问题</span>
                <span className="count">{data.issues.length}</span>
                <button className="flow-detail-close" onClick={() => setShowIssues(false)} title="关闭问题列表">
                  ✕
                </button>
              </div>
              {data.issues.length === 0 && <div className="empty-hint small">没有发现流程层面的问题。</div>}
              {data.issues.map((it, i) => (
                <button
                  key={`${it.message}:${it.line}:${i}`}
                  className={`flow-issue sev-${it.severity}`}
                  onClick={() => {
                    if (it.node) setSelected(it.node);
                    if (it.doc) onOpen(it.doc, it.line || 1, it.col || 1);
                  }}
                  title={
                    it.doc
                      ? `${it.message}\n${it.doc}:${it.line}:${it.col}（点击定位源码）`
                      : it.message
                  }
                >
                  <span className="flow-issue-icon">
                    {it.severity === "error" ? "✖" : it.severity === "warning" ? "⚠" : "ℹ"}
                  </span>
                  <span className="flow-issue-body">
                    <span className="flow-issue-msg">{it.message}</span>
                    {it.doc && (
                      <span className="flow-issue-loc">
                        {it.doc}:{it.line}
                      </span>
                    )}
                  </span>
                </button>
              ))}
              {onAskAi && data.issues.length > 0 && (
                <button className="chip-btn flow-ai-btn flow-fix-btn" onClick={askFix}>
                  ✦ 让 AI 修复流程问题
                </button>
              )}
              <div className="flow-issues-note">{data.note}</div>
            </div>
          )}

          {data && summary && (
            <div className="flow-legend" title="图例">
              <span><i className="lg-dot entry" />入口</span>
              <span><i className="lg-dot mission" />任务</span>
              <span><i className="lg-dot actions" />条件动作</span>
              <span><i className="lg-line solid" />引用</span>
              <span><i className="lg-line dashed" />flag 关联</span>
              {loading && <span className="flow-updating">更新中…</span>}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
