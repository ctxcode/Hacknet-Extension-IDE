import { useMemo, useRef, useState } from "react";
import type { AnalysisSnapshot, Span, TopoEdge, TopoNode, UnresolvedRef } from "../types";

interface Props {
  snapshot: AnalysisSnapshot;
  onOpen: (doc: string, span: Span | null) => void;
  /** 工作区可信时可编辑：在节点 XML 里增删 link / dlink。 */
  editable?: boolean;
  onLinkEdit?: (doc: string, target: string, kind: "link" | "dlink", add: boolean) => Promise<void> | void;
  /** 打开「重命名符号」对话框（节点 id）。 */
  onRenameSymbol?: (kind: "node_id", old: string) => void;
}

interface Pt {
  x: number;
  y: number;
}

interface Ghost {
  id: string;
  ref: UnresolvedRef;
  fromKey: string;
  x: number;
  y: number;
}

const W = 1000;
const H = 620;

const KIND_COLOR: Record<string, string> = {
  player_comp: "var(--accent)",
  isp_comp: "var(--blue)",
  mail_server: "var(--amber)",
  empty: "var(--text-dim)",
  computer: "var(--purple)",
};

const EDGE_COLOR: Record<string, string> = {
  link: "var(--accent)",
  dlink: "var(--amber)",
  position_near: "var(--text-faint)",
  external: "var(--purple)",
};

function hashKey(s: string): number {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return Math.abs(h);
}

function forceLayout(
  entries: { key: string; label: string }[],
  edges: [string, string][],
): Map<string, Pt> {
  const keys = entries.map((e) => e.key);
  const n = keys.length;
  const out = new Map<string, Pt>();
  if (n === 0) return out;
  if (n === 1) {
    out.set(keys[0], { x: W / 2, y: H / 2 });
    return out;
  }
  // 大图降级：节点超过 240 个时不再跑 O(n²) 力导向迭代，改用网格布局，避免界面卡顿。
  if (n > 240) {
    const cols = Math.max(1, Math.ceil(Math.sqrt(n * (W / H))));
    const rows = Math.max(1, Math.ceil(n / cols));
    entries.forEach((e, i) => {
      const col = i % cols;
      const row = Math.floor(i / cols);
      const x = cols === 1 ? W / 2 : 50 + ((W - 100) * col) / (cols - 1);
      const y = rows === 1 ? H / 2 : 45 + ((H - 90) * row) / (rows - 1);
      out.set(e.key, { x, y });
    });
    return out;
  }
  const idx = new Map<string, number>();
  keys.forEach((k, i) => idx.set(k, i));
  const pos: Pt[] = keys.map((k, i) => {
    const ang = (i / n) * Math.PI * 2 + (hashKey(k) % 100) / 400;
    const rad = 150 + (hashKey(k) % 120);
    return { x: W / 2 + Math.cos(ang) * rad * 1.35, y: H / 2 + Math.sin(ang) * rad * 0.8 };
  });
  const pairs: [number, number][] = [];
  for (const [a, b] of edges) {
    const ia = idx.get(a);
    const ib = idx.get(b);
    if (ia !== undefined && ib !== undefined && ia !== ib) pairs.push([ia, ib]);
  }
  const ideal = Math.max(90, Math.sqrt((W * H) / n) * 0.62);
  const iters = n > 90 ? 130 : 230;
  for (let it = 0; it < iters; it++) {
    const disp: Pt[] = Array.from({ length: n }, () => ({ x: 0, y: 0 }));
    const k2 = ideal * ideal;
    for (let i = 0; i < n; i++) {
      for (let j = i + 1; j < n; j++) {
        let dx = pos[i].x - pos[j].x;
        let dy = pos[i].y - pos[j].y;
        let d2 = dx * dx + dy * dy;
        if (d2 < 0.01) {
          dx = ((hashKey(keys[i] + keys[j]) % 7) - 3) * 0.1 || 0.1;
          dy = 0.1;
          d2 = dx * dx + dy * dy;
        }
        const f = k2 / d2;
        const d = Math.sqrt(d2);
        const fx = (dx / d) * f;
        const fy = (dy / d) * f;
        disp[i].x += fx;
        disp[i].y += fy;
        disp[j].x -= fx;
        disp[j].y -= fy;
      }
    }
    for (const [a, b] of pairs) {
      let dx = pos[a].x - pos[b].x;
      let dy = pos[a].y - pos[b].y;
      const d = Math.max(0.5, Math.sqrt(dx * dx + dy * dy));
      const f = (d * d) / ideal;
      const fx = (dx / d) * f;
      const fy = (dy / d) * f;
      disp[a].x -= fx;
      disp[a].y -= fy;
      disp[b].x += fx;
      disp[b].y += fy;
    }
    const temp = Math.max(2, 26 * (1 - it / iters));
    for (let i = 0; i < n; i++) {
      // gentle gravity toward the center
      disp[i].x += (W / 2 - pos[i].x) * 0.012;
      disp[i].y += (H / 2 - pos[i].y) * 0.012;
      const dl = Math.max(0.01, Math.sqrt(disp[i].x * disp[i].x + disp[i].y * disp[i].y));
      pos[i].x = Math.max(46, Math.min(W - 46, pos[i].x + (disp[i].x / dl) * Math.min(dl, temp)));
      pos[i].y = Math.max(40, Math.min(H - 46, pos[i].y + (disp[i].y / dl) * Math.min(dl, temp)));
    }
  }
  // 去重叠：把"节点圆 + 下方 id 标签"当作矩形，迭代推开。
  // dlink 密集时力导向会把节点挤成一团，这一步保证任何两个节点名都不会叠在一起。
  const halfW = entries.map((e) => Math.max(30, Math.min(112, e.label.length * 3.4 + 12)));
  const halfH = 36;
  for (let pass = 0; pass < 140; pass++) {
    let moved = false;
    for (let i = 0; i < n; i++) {
      for (let j = i + 1; j < n; j++) {
        const dx = pos[j].x - pos[i].x;
        const dy = pos[j].y - pos[i].y;
        const needX = halfW[i] + halfW[j] + 8;
        const needY = halfH * 2 + 10;
        const ox = needX - Math.abs(dx);
        const oy = needY - Math.abs(dy);
        if (ox <= 0 || oy <= 0) continue;
        moved = true;
        if (ox < oy) {
          const push = (ox / 2 + 0.5) * (dx >= 0 ? 1 : -1);
          pos[i].x -= push;
          pos[j].x += push;
        } else {
          const push = (oy / 2 + 0.5) * (dy >= 0 ? 1 : -1);
          pos[i].y -= push;
          pos[j].y += push;
        }
      }
    }
    for (let i = 0; i < n; i++) {
      pos[i].x = Math.max(46, Math.min(W - 46, pos[i].x));
      pos[i].y = Math.max(40, Math.min(H - 46, pos[i].y));
    }
    if (!moved) break;
  }

  keys.forEach((k, i) => out.set(k, pos[i]));
  return out;
}

function arrowPath(a: Pt, b: Pt, shrink = 22): { x1: number; y1: number; x2: number; y2: number } {
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  const len = Math.max(1, Math.sqrt(dx * dx + dy * dy));
  const ux = dx / len;
  const uy = dy / len;
  return {
    x1: a.x + ux * shrink,
    y1: a.y + uy * shrink,
    x2: b.x - ux * (shrink + 4),
    y2: b.y - uy * (shrink + 4),
  };
}

export function TopoGraph({ snapshot, onOpen, editable, onLinkEdit, onRenameSymbol }: Props) {
  const [view, setView] = useState<"all" | "forward" | "reverse">("all");
  const [focusKey, setFocusKey] = useState<string>("");
  const [depth, setDepth] = useState<number>(2);
  const [mission, setMission] = useState<string>("");
  const [faction, setFaction] = useState<string>("");
  const [showLayout, setShowLayout] = useState<boolean>(true);
  const [selected, setSelected] = useState<string>("");
  const [hoverGhost, setHoverGhost] = useState<string>("");
  const [zoom, setZoom] = useState(1);
  const [pan, setPan] = useState<Pt>({ x: 0, y: 0 });
  const [dragStart, setDragStart] = useState<{ x: number; y: number; tx: number; ty: number } | null>(null);
  const svgRef = useRef<SVGSVGElement | null>(null);
  // 拓扑编辑状态
  const [edgeSel, setEdgeSel] = useState<number | null>(null);
  const [newKind, setNewKind] = useState<"link" | "dlink">("link");
  const [newTarget, setNewTarget] = useState<string>("");
  const [busy, setBusy] = useState(false);

  const topo = snapshot.topo;
  const factions = useMemo(() => {
    const s = new Set<string>();
    topo.nodes.forEach((n) => n.factions.forEach((f) => s.add(f)));
    return Array.from(s).sort();
  }, [topo]);

  const filtered = useMemo(() => {
    const nodeByIndex = new Map<number, TopoNode>();
    topo.nodes.forEach((n) => nodeByIndex.set(n.index, n));
    let kept = new Set<number>(topo.nodes.map((n) => n.index));
    if (mission) {
      kept = new Set(
        topo.nodes.filter((n) => n.missions.includes(mission)).map((n) => n.index),
      );
    }
    if (faction) {
      kept = new Set(
        Array.from(kept).filter((i) => nodeByIndex.get(i)?.factions.includes(faction)),
      );
    }
    const edgesAll = topo.edges.filter((e) => {
      if (!showLayout && e.kind === "position_near") return false;
      return kept.has(e.from) && kept.has(e.to);
    });
    if (focusKey) {
      const start = topo.nodes.find((n) => n.key === focusKey);
      if (start) {
        const adj = new Map<number, number[]>();
        for (const e of edgesAll) {
          if (e.kind === "position_near") continue;
          if (view === "all" || view === "forward") {
            if (!adj.has(e.from)) adj.set(e.from, []);
            adj.get(e.from)!.push(e.to);
          }
          if (view === "all" || view === "reverse") {
            if (!adj.has(e.to)) adj.set(e.to, []);
            adj.get(e.to)!.push(e.from);
          }
        }
        const seen = new Set<number>([start.index]);
        const queue: [number, number][] = [[start.index, 0]];
        while (queue.length) {
          const [cur, d] = queue.shift()!;
          if (depth > 0 && d >= depth) continue;
          for (const nxt of adj.get(cur) ?? []) {
            if (!seen.has(nxt) && kept.has(nxt)) {
              seen.add(nxt);
              queue.push([nxt, d + 1]);
            }
          }
        }
        kept = seen;
      }
    }
    const nodes = topo.nodes.filter((n) => kept.has(n.index));
    const edges = edgesAll.filter((e) => kept.has(e.from) && kept.has(e.to));
    const unresolved = topo.unresolved.filter((u) => {
      if (!showLayout && u.is_layout) return false;
      return kept.has(u.from);
    });
    return { nodes, edges, unresolved, nodeByIndex };
  }, [topo, mission, faction, focusKey, view, depth, showLayout]);

  const layout = useMemo(() => {
    const entries = filtered.nodes.map((n) => ({ key: String(n.index), label: n.id_name }));
    const pairs = filtered.edges.map((e) => [String(e.from), String(e.to)] as [string, string]);
    return forceLayout(entries, pairs);
  }, [filtered]);

  const ghosts: Ghost[] = useMemo(() => {
    return filtered.unresolved.map((u, i) => {
      const base = layout.get(String(u.from)) ?? { x: W / 2, y: H / 2 };
      const ang = (i * 2.399) % (Math.PI * 2);
      const jitter = 62 + (i % 3) * 14;
      return {
        id: `ghost-${i}`,
        ref: u,
        fromKey: u.from_key,
        x: Math.max(30, Math.min(W - 30, base.x + Math.cos(ang) * jitter)),
        y: Math.max(30, Math.min(H - 30, base.y + Math.sin(ang) * jitter)),
      };
    });
  }, [filtered.unresolved, layout]);

  const edgeGhosts: { from: string; ghost: Ghost }[] = useMemo(() => {
    return ghosts
      .filter((g) => filtered.nodeByIndex.has(g.ref.from) && layout.has(String(g.ref.from)))
      .map((g) => ({ from: String(g.ref.from), ghost: g }));
  }, [ghosts, filtered.nodeByIndex, layout]);

  const selectedNode = filtered.nodes.find((n) => String(n.index) === selected) ?? null;
  const selectedGhost = ghosts.find((g) => g.id === hoverGhost) ?? null;

  const onWheel = (e: React.WheelEvent) => {
    e.preventDefault();
    const next = Math.max(0.45, Math.min(2.4, zoom * (e.deltaY > 0 ? 0.9 : 1.1)));
    setZoom(next);
  };

  return (
    <div className="topo-panel">
      <div className="toolbar">
        <label>
          视角
          <select value={view} onChange={(e) => setView(e.target.value as "all" | "forward" | "reverse")}>
            <option value="all">双向</option>
            <option value="forward">正向（dlink 指向谁）</option>
            <option value="reverse">反向（谁连过来）</option>
          </select>
        </label>
        <label>
          聚焦
          <select value={focusKey} onChange={(e) => setFocusKey(e.target.value)}>
            <option value="">全部节点</option>
            {filtered.nodes.map((n) => (
              <option key={n.key} value={n.key}>
                {n.id_name} ({n.name})
              </option>
            ))}
          </select>
        </label>
        <label>
          深度
          <select value={depth} onChange={(e) => setDepth(Number(e.target.value))}>
            <option value={1}>1 跳</option>
            <option value={2}>2 跳</option>
            <option value={3}>3 跳</option>
            <option value={0}>不限</option>
          </select>
        </label>
        <label>
          Mission
          <select value={mission} onChange={(e) => setMission(e.target.value)}>
            <option value="">不过滤</option>
            {snapshot.missions.map((m) => (
              <option key={m.key} value={m.key}>
                {m.id}
              </option>
            ))}
          </select>
        </label>
        <label>
          Faction
          <select value={faction} onChange={(e) => setFaction(e.target.value)}>
            <option value="">不过滤</option>
            {factions.map((f) => (
              <option key={f} value={f}>
                {f}
              </option>
            ))}
          </select>
        </label>
        <label className="check">
          <input type="checkbox" checked={showLayout} onChange={(e) => setShowLayout(e.target.checked)} />
          布局边
        </label>
        <span className="spacer" />
        <button className="mini-btn" onClick={() => { setZoom(1); setPan({ x: 0, y: 0 }); }}>复位</button>
        <button className="mini-btn" onClick={() => setZoom((z) => Math.min(2.4, z * 1.15))}>＋</button>
        <button className="mini-btn" onClick={() => setZoom((z) => Math.max(0.45, z / 1.15))}>－</button>
      </div>
      <div className="topo-stats">
        <span><b>{filtered.nodes.length}</b> 节点</span>
        <span><b>{filtered.edges.length}</b> 边</span>
        <span className={filtered.unresolved.length ? "stat-warn" : ""}><b>{filtered.unresolved.length}</b> 未解析</span>
        <span><b>{topo.externals.length}</b> 外部端点</span>
        {mission && <span className="note-chip">Mission 归属为启发式标注</span>}
      </div>
      <div className="topo-canvas">
        <svg
          ref={svgRef}
          viewBox={`0 0 ${W} ${H}`}
          onWheel={onWheel}
          onPointerDown={(e) => {
            if (e.target === svgRef.current || (e.target as Element).classList.contains("topo-bg")) {
              setDragStart({ x: e.clientX, y: e.clientY, tx: pan.x, ty: pan.y });
            }
          }}
          onPointerMove={(e) => {
            if (dragStart) {
              setPan({ x: dragStart.tx + (e.clientX - dragStart.x), y: dragStart.ty + (e.clientY - dragStart.y) });
            }
          }}
          onPointerUp={() => setDragStart(null)}
          onPointerLeave={() => setDragStart(null)}
        >
          <defs>
            {Object.entries(EDGE_COLOR).map(([kind, color]) => (
              <marker
                key={kind}
                id={`arrow-${kind}`}
                viewBox="0 0 10 10"
                refX="9"
                refY="5"
                markerWidth="7"
                markerHeight="7"
                orient="auto-start-reverse"
              >
                <path d="M 0 0 L 10 5 L 0 10 z" fill={color} />
              </marker>
            ))}
          </defs>
          <rect className="topo-bg" x={-4000} y={-4000} width={12000} height={12000} fill="transparent" />
          <g transform={`translate(${W / 2 + pan.x} ${H / 2 + pan.y}) scale(${zoom}) translate(${-W / 2} ${-H / 2})`}>
            {edgeGhosts.map(({ from, ghost }) => {
              const a = layout.get(from)!;
              const b = { x: ghost.x, y: ghost.y };
              const p = arrowPath(a, b, 20);
              const kind = ghost.ref.kind;
              return (
                <line
                  key={`ge-${ghost.id}`}
                  x1={p.x1}
                  y1={p.y1}
                  x2={p.x2}
                  y2={p.y2}
                  stroke={EDGE_COLOR[kind] ?? "#ff5c5c"}
                  strokeWidth={1.4}
                  strokeDasharray="3 5"
                  opacity={0.8}
                  markerEnd={`url(#arrow-${kind})`}
                />
              );
            })}
            {filtered.edges.map((e: TopoEdge) => {
              const a = layout.get(String(e.from));
              const b = layout.get(String(e.to));
              if (!a || !b) return null;
              if (e.kind === "position_near" && !showLayout) return null;
              const p = arrowPath(a, b, e.kind === "position_near" ? 20 : 24);
              const color = EDGE_COLOR[e.kind] ?? "#888";
              const dash = e.kind === "dlink" ? "6 4" : e.kind === "position_near" ? "2 5" : undefined;
              const active = selected && (String(e.from) === selected || String(e.to) === selected);
              const isEdgeSel = edgeSel === e.id;
              return (
                <line
                  key={`e-${e.id}`}
                  x1={p.x1}
                  y1={p.y1}
                  x2={p.x2}
                  y2={p.y2}
                  stroke={isEdgeSel ? "var(--text-strong)" : color}
                  strokeWidth={isEdgeSel ? 3 : active ? 2.2 : 1.3}
                  strokeDasharray={dash}
                  opacity={isEdgeSel ? 1 : active ? 0.95 : e.kind === "position_near" ? 0.35 : 0.55}
                  markerEnd={e.kind === "position_near" || !showLayout ? undefined : `url(#arrow-${e.kind})`}
                  style={{ cursor: "pointer" }}
                  onClick={(ev) => {
                    ev.stopPropagation();
                    setEdgeSel(isEdgeSel ? null : e.id);
                    setSelected("");
                  }}
                >
                  <title>
                    {`${e.kind} · ${e.raw}（${e.doc}:${e.span.line_start}，${e.phase === "immediate" ? "加载时解析" : "postAllLoadedActions"}）`}
                  </title>
                </line>
              );
            })}
            {edgeGhosts.map(({ ghost }) => (
              <g
                key={ghost.id}
                transform={`translate(${ghost.x} ${ghost.y})`}
                className="ghost-node"
                onClick={() => onOpen(ghost.ref.doc, ghost.ref.span)}
                onMouseEnter={() => setHoverGhost(ghost.id)}
                onMouseLeave={() => setHoverGhost("")}
              >
                <circle r={13} fill="rgba(255,92,92,0.08)" stroke="#ff5c5c" strokeWidth={1.3} strokeDasharray="3 3" />
                <text textAnchor="middle" dy="4" fill="#ff8f8f" fontSize={12}>?</text>
                <text textAnchor="middle" y={28} fill="#ff9c9c" fontSize={10.5}>
                  {ghost.ref.raw.length > 14 ? ghost.ref.raw.slice(0, 13) + "…" : ghost.ref.raw}
                </text>
              </g>
            ))}
            {filtered.nodes.map((n) => {
              const p = layout.get(String(n.index));
              if (!p) return null;
              const color = KIND_COLOR[n.kind] ?? "#8aa4b1";
              const isSel = selected === String(n.index);
              return (
                <g
                  key={n.index}
                  transform={`translate(${p.x} ${p.y})`}
                  className="topo-node"
                  onClick={() => {
                    setSelected(String(n.index));
                    setEdgeSel(null);
                  }}
                >
                  <circle
                    r={n.kind === "player_comp" ? 19 : 16}
                    fill="rgba(6,16,19,0.95)"
                    stroke={color}
                    strokeWidth={isSel ? 3 : 1.8}
                  />
                  {n.ports_needed_for_crack !== null && (
                    <circle r={5} cx={12} cy={-12} fill={n.ports_needed_for_crack > 0 ? "var(--amber)" : "var(--bg-3)"} />
                  )}
                  <text textAnchor="middle" dy="4" fill={color} fontSize={10} fontWeight={700}>
                    {(n.daemons?.length ?? 0) > 0 ? "⚙" : "◆"}
                  </text>
                  <text textAnchor="middle" y={33} fill="var(--text-soft)" fontSize={11}>
                    {n.id_name.length > 16 ? n.id_name.slice(0, 15) + "…" : n.id_name}
                  </text>
                  <title>{`${n.id_name} · ${n.name} · ${n.ip ?? "随机 IP"}`}</title>
                </g>
              );
            })}
          </g>
        </svg>
        {filtered.nodes.length === 0 && (
          <div className="canvas-empty">当前过滤条件下没有节点（Mission/Faction 归属为启发式，可能未命中）。</div>
        )}
        <div className="topo-legend">
          <span><i style={{ background: EDGE_COLOR.link }} /> link</span>
          <span><i className="dash" style={{ borderColor: EDGE_COLOR.dlink }} /> dlink（延迟解析）</span>
          <span><i className="dot" style={{ borderColor: EDGE_COLOR.position_near }} /> positionNear（布局）</span>
          <span><i className="ghost" /> 未解析占位</span>
        </div>
        {selectedGhost && (
          <div className="ghost-tip">
            <b>{selectedGhost.ref.kind}</b> → <code>{selectedGhost.ref.raw}</code>
            <div>{selectedGhost.ref.reason}</div>
            <div className="dim">{selectedGhost.ref.doc}:{selectedGhost.ref.span.line_start} · 点击占位跳转源码</div>
          </div>
        )}
      </div>
      {selectedNode && (
        <div className="node-detail">
          <div className="detail-title">
            <span className="dot-kind" style={{ background: KIND_COLOR[selectedNode.kind] ?? "#8aa4b1" }} />
            {selectedNode.id_name}
            <span className="dim"> / {selectedNode.name}</span>
            <button className="mini-btn" onClick={() => onOpen(selectedNode.doc, selectedNode.span)}>定位源码</button>
            {onRenameSymbol && (
              <button
                className="mini-btn"
                disabled={!editable}
                title={editable ? "同步改写全工程对这个节点 id 的引用" : "工作区为 Restricted（只读）"}
                onClick={() => onRenameSymbol("node_id", selectedNode.id_name)}
              >
                重命名 id…
              </button>
            )}
          </div>
          <div className="detail-grid">
            <span>IP</span><span>{selectedNode.ip ?? "（未写 ip，加载时随机生成）"}</span>
            <span>类型</span><span>{selectedNode.kind}</span>
            <span>端口需求</span><span>{selectedNode.ports_needed_for_crack === null ? "—" : `portsForCrack val=${selectedNode.ports_needed_for_crack + 1} → 需要 ${selectedNode.ports_needed_for_crack}`}</span>
            <span>Daemon</span><span>{selectedNode.daemons.length ? selectedNode.daemons.join(", ") : "无"}</span>
            <span>出入度</span><span>入 {selectedNode.in_degree} / 出 {selectedNode.out_degree}</span>
            <span>Missions</span><span>{selectedNode.missions.length ? selectedNode.missions.join(", ") : "—"}</span>
            <span>Factions</span><span>{selectedNode.factions.length ? selectedNode.factions.join(", ") : "—"}</span>
          </div>
          {onLinkEdit && (
            <div className="topo-edit-row">
              <span className="dim">新增连接</span>
              <select value={newKind} onChange={(e) => setNewKind(e.target.value as "link" | "dlink")} disabled={!editable || busy}>
                <option value="link">link</option>
                <option value="dlink">dlink</option>
              </select>
              <select value={newTarget} onChange={(e) => setNewTarget(e.target.value)} disabled={!editable || busy}>
                <option value="">选择目标节点…</option>
                {topo.nodes
                  .filter((n) => String(n.index) !== selected)
                  .map((n) => (
                    <option key={n.index} value={n.id_name}>
                      {n.id_name} ({n.name})
                    </option>
                  ))}
              </select>
              <button
                className="mini-btn"
                disabled={!editable || busy || !newTarget}
                title={editable ? `在 ${selectedNode.doc} 的 <Computer> 里写入一条 <${newKind} target="…" />` : "工作区为 Restricted（只读）"}
                onClick={() => {
                  if (!newTarget) return;
                  setBusy(true);
                  Promise.resolve(onLinkEdit(selectedNode.doc, newTarget, newKind, true)).finally(() => setBusy(false));
                }}
              >
                添加
              </button>
            </div>
          )}
        </div>
      )}
      {edgeSel !== null && (() => {
        const e = filtered.edges.find((x) => x.id === edgeSel);
        if (!e) return null;
        const from = filtered.nodeByIndex.get(e.from);
        const to = filtered.nodeByIndex.get(e.to);
        return (
          <div className="node-detail edge-detail">
            <div className="detail-title">
              <span className="badge-code">{e.kind}</span>
              <span>{from?.id_name ?? "?"}</span>
              <span>→</span>
              <span>{to?.id_name ?? e.raw}</span>
              <button className="mini-btn" onClick={() => onOpen(e.doc, e.span)}>定位源码</button>
              {onLinkEdit && e.kind !== "position_near" && (
                <button
                  className="mini-btn danger"
                  disabled={!editable || busy}
                  title={editable ? "从声明这条连接的节点 XML 中删掉它" : "工作区为 Restricted（只读）"}
                  onClick={() => {
                    const targetId = to?.id_name ?? e.raw.trim();
                    setBusy(true);
                    Promise.resolve(onLinkEdit(e.doc, targetId, e.kind as "link" | "dlink", false))
                      .finally(() => {
                        setBusy(false);
                        setEdgeSel(null);
                      });
                  }}
                >
                  删除连接
                </button>
              )}
            </div>
            <div className="dim small">
              声明位置：{e.doc}:{e.span.line_start} · {e.phase === "immediate" ? "加载时解析" : "postAllLoadedActions"}
            </div>
          </div>
        );
      })()}
      {filtered.unresolved.length > 0 && (
        <div className="unresolved-list">
          <div className="section-label">未解析引用（游戏会静默忽略；点击定位）</div>
          {filtered.unresolved.map((u, i) => (
            <button key={i} className="unresolved-row" onClick={() => onOpen(u.doc, u.span)}>
              <span className="badge-code">{u.kind}</span>
              <code>{u.raw}</code>
              <span className="dim">{u.doc}:{u.span.line_start}</span>
              <span className="unresolved-reason">{u.reason}</span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
