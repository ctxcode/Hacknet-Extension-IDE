import { useMemo, useState } from "react";
import type { ActionGraph, GraphNode } from "../types";

interface Props {
  graph: ActionGraph;
  /** 点击节点 → 跳到当前文件源码 (line 1 起始, col 1 起始)。 */
  onOpenSource: (line: number, col: number) => void;
  /** 点击文件引用 / 外部 flag 来源 → 打开对应文件。 */
  onOpenExternal?: (file: string, line: number, col: number) => void;
}

interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

interface Pt {
  x: number;
  y: number;
}

const PAD = 18;
const CARD_W = 240;
const COL_GAP = 84;
const ACT_GAP = 26;
const HEAD_H = 26;
const DETAIL_H = 17;
const CHIPS_H = 22;

const FLAG_COLORS = [
  "var(--cyan)",
  "var(--blue)",
  "var(--amber)",
  "var(--purple)",
  "var(--red)",
];

function flagPaletteIndex(flag: string): number {
  let h = 0;
  for (let i = 0; i < flag.length; i++) h = (h * 31 + flag.charCodeAt(i)) >>> 0;
  return h % FLAG_COLORS.length;
}

function nodeHasChips(n: GraphNode, externalCount: number): boolean {
  return (
    n.flags_required.length + n.flags_added.length + n.flags_removed.length + n.file_refs.length + externalCount >
    0
  );
}

function cardHeight(n: GraphNode, externalCount: number): number {
  // 上内边距 6 + 标题行 + 细节行 + 徽章行 + 下内边距 6
  let h = 12 + HEAD_H;
  if (n.detail) h += DETAIL_H;
  if (nodeHasChips(n, externalCount)) h += CHIPS_H;
  return h;
}

function basename(path: string): string {
  const parts = path.replace(/\\/g, "/").split("/");
  return parts[parts.length - 1] || path;
}

export function ActionGraphView({ graph, onOpenSource, onOpenExternal }: Props) {
  const [highlight, setHighlight] = useState("");
  const [focus, setFocus] = useState("");

  const flagFlow = useMemo(() => {
    const m = new Map<string, ActionGraph["flags"][number]>();
    for (const f of graph.flags) m.set(f.flag, f);
    return m;
  }, [graph]);

  /** 需要从本文件跳出去的外部 flag 写入点数量（展示在条件卡片上）。 */
  const externalForNode = useMemo(() => {
    const m = new Map<string, { flag: string; file: string; line: number; col: number }[]>();
    for (const flow of graph.flags) {
      if (flow.setters.length > 0 || flow.external_setters.length === 0) continue;
      for (const id of flow.readers) {
        const list = m.get(id) ?? [];
        const first = flow.external_setters[0];
        list.push({ flag: flow.flag, file: first.file, line: first.line, col: first.col });
        m.set(id, list);
      }
    }
    return m;
  }, [graph]);

  const layout = useMemo(() => {
    const boxes = new Map<string, Box>();
    const columns: GraphNode[][] = [];
    for (const n of graph.nodes) {
      if (n.kind === "condition") columns.push([n]);
      else if (columns.length > 0) columns[columns.length - 1].push(n);
    }
    let maxBottom = 0;
    columns.forEach((col, ci) => {
      const x = PAD + ci * (CARD_W + COL_GAP);
      let y = PAD;
      for (const n of col) {
        const h = cardHeight(n, (externalForNode.get(n.id) ?? []).length);
        boxes.set(n.id, { x, y, w: CARD_W, h });
        y += h + ACT_GAP;
      }
      maxBottom = Math.max(maxBottom, y - ACT_GAP);
    });
    const width = Math.max(560, PAD * 2 + Math.max(0, columns.length - 1) * (CARD_W + COL_GAP) + CARD_W);
    const height = Math.max(300, maxBottom + PAD + 8);
    return { boxes, width, height };
  }, [graph, externalForNode]);

  const { boxes, width, height } = layout;
  const uid = useMemo(() => `actg${Math.random().toString(36).slice(2, 8)}`, []);

  const toggleFlag = (flag: string) => setHighlight((cur) => (cur === flag ? "" : flag));

  if (graph.nodes.length === 0) {
    return (
      <div className="empty-hint">
        这个条件动作文件没有可绘制的节点（还缺少条件/动作，或根元素不是 &lt;ConditionalActions&gt;）。
      </div>
    );
  }

  const dimmedByFlag = (n: GraphNode): boolean => {
    if (!highlight) return false;
    return !(
      n.flags_required.includes(highlight) ||
      n.flags_added.includes(highlight) ||
      n.flags_removed.includes(highlight)
    );
  };

  const renderEdges = () =>
    graph.edges.map((e, i) => {
      const from = boxes.get(e.from);
      const to = boxes.get(e.to);
      if (!from || !to) return null;
      const isFlag = e.kind === "flag" || e.kind === "flag_remove";
      const active = !highlight || (isFlag && e.label === highlight);
      const focused = focus !== "" && (e.from === focus || e.to === focus);
      const cls = `actg-edge ${e.kind} ${active ? "" : "muted"} ${focused ? "focus" : ""}`;
      if (!isFlag) {
        const x = from.x + from.w / 2;
        const y1 = from.y + from.h;
        const y2 = to.y;
        return (
          <line
            key={`e${i}`}
            className={cls}
            x1={x}
            y1={y1}
            x2={x}
            y2={y2 - 2}
            markerEnd={`url(#${uid}-seq)`}
          />
        );
      }
      const p0: Pt = { x: from.x + from.w, y: from.y + from.h / 2 };
      const p3: Pt = { x: to.x, y: to.y + to.h / 2 };
      const span = Math.abs(p3.x - p0.x);
      const dx = Math.max(46, span * 0.45 + 16);
      const c1: Pt = { x: p0.x + dx, y: p0.y };
      const c2: Pt = { x: p3.x - dx, y: p3.y };
      const d = `M ${p0.x} ${p0.y} C ${c1.x} ${c1.y}, ${c2.x} ${c2.y}, ${p3.x - 2} ${p3.y}`;
      // 三次贝塞尔 t=0.5 处作为标签位置
      const lx = (p0.x + 3 * c1.x + 3 * c2.x + p3.x) / 8;
      const ly = (p0.y + 3 * c1.y + 3 * c2.y + p3.y) / 8;
      const pal = flagPaletteIndex(e.label);
      const duplicate = graph.edges
        .slice(0, i)
        .filter((x) => x.kind === e.kind && x.label === e.label && x.from === e.from && x.to === e.to)
        .length;
      const lyOff = ly - 5 + duplicate * 13;
      return (
        <g key={`e${i}`}>
          <path
            className={cls}
            d={d}
            fill="none"
            stroke={FLAG_COLORS[pal]}
            markerEnd={`url(#${uid}-p${pal})`}
            onClick={() => toggleFlag(e.label)}
          />
          <text
            className={`actg-edge-label ${active ? "" : "muted"}`}
            x={lx}
            y={lyOff}
            textAnchor="middle"
            onClick={() => toggleFlag(e.label)}
          >
            {e.kind === "flag_remove" ? `−${e.label}` : `+${e.label}`}
          </text>
        </g>
      );
    });

  return (
    <div className="actg-root">
      {graph.flags.length > 0 && (
        <div className="actg-legend">
          <span className="dim small">Flag 流转：</span>
          {graph.flags.map((f) => (
            <button
              key={f.flag}
              className={`actg-flagpill ${highlight === f.flag ? "active" : ""} ${
                f.never_set ? "never" : ""
              }`}
              style={{ borderColor: FLAG_COLORS[flagPaletteIndex(f.flag)] }}
              title={
                f.never_set
                  ? `flag ${f.flag} 被条件读取，但全工程找不到任何写入点`
                  : `本文件写入 ${f.setters.length} 处 / 移除 ${f.removers.length} 处 / 读取 ${f.readers.length} 处` +
                    (f.external_setters.length
                      ? `；外部写入 ${f.external_setters.length} 处`
                      : "")
              }
              onClick={() => toggleFlag(f.flag)}
            >
              <span
                className="actg-flagdot"
                style={{ background: FLAG_COLORS[flagPaletteIndex(f.flag)] }}
              />
              {f.flag}
              <span className="actg-flagcount">
                {f.setters.length > 0 && `写${f.setters.length}`}
                {f.readers.length > 0 && ` 读${f.readers.length}`}
                {f.external_setters.length > 0 && ` 外${f.external_setters.length}`}
                {f.never_set && " 未设置"}
              </span>
            </button>
          ))}
          {highlight && (
            <button className="mini-btn" onClick={() => setHighlight("")}>
              取消高亮
            </button>
          )}
        </div>
      )}
      <div className="actg-scroll">
        <div className="actg-canvas" style={{ width, height }}>
          <svg className="actg-svg" width={width} height={height}>
            <defs>
              <marker
                id={`${uid}-seq`}
                viewBox="0 0 10 10"
                refX="9"
                refY="5"
                markerWidth="6"
                markerHeight="6"
                orient="auto"
              >
                <path d="M 0 0 L 10 5 L 0 10 z" className="actg-arrow seq" />
              </marker>
              {FLAG_COLORS.map((_, i) => (
                <marker
                  key={i}
                  id={`${uid}-p${i}`}
                  viewBox="0 0 10 10"
                  refX="9"
                  refY="5"
                  markerWidth="6"
                  markerHeight="6"
                  orient="auto"
                >
                  <path d="M 0 0 L 10 5 L 0 10 z" className={`actg-arrow p${i}`} />
                </marker>
              ))}
            </defs>
            {renderEdges()}
          </svg>

          {graph.nodes.map((n) => {
            const box = boxes.get(n.id);
            if (!box) return null;
            const ext = externalForNode.get(n.id) ?? [];
            const chips = n.flags_required.length + n.flags_added.length + n.flags_removed.length + n.file_refs.length + ext.length;
            const cls = `actg-node ${n.kind} ${dimmedByFlag(n) ? "muted" : ""} ${
              focus === n.id ? "focus" : ""
            } ${n.known ? "" : "unknown"}`;
            return (
              <div
                key={n.id}
                className={cls}
                style={{ left: box.x, top: box.y, width: box.w, height: box.h }}
                title={`${n.tag} · 第 ${n.line} 行（点击跳到源码）`}
                onClick={() => onOpenSource(n.line, n.col + 1)}
                onMouseEnter={() => setFocus(n.id)}
                onMouseLeave={() => setFocus("")}
              >
                <div className="actg-node-head">
                  <span className={`actg-kind ${n.kind}`}>{n.kind === "condition" ? "IF" : "▶"}</span>
                  <span className="actg-tag">{n.tag}</span>
                  {n.delay && (
                    <span className="actg-delay" title="延迟执行（Delay）">
                      ⏱{n.delay}
                    </span>
                  )}
                  <span className="actg-line">L{n.line}</span>
                </div>
                {n.detail && (
                  <div className="actg-detail" title={n.detail}>
                    {n.detail}
                  </div>
                )}
                {chips > 0 && (
                  <div className="actg-chips">
                    {n.flags_required.map((f) => {
                      const flow = flagFlow.get(f);
                      const never = flow?.never_set ?? false;
                      return (
                        <button
                          key={`req-${f}`}
                          className={`actg-chip req ${never ? "never" : ""} ${
                            highlight === f ? "active" : ""
                          }`}
                          style={{ borderColor: FLAG_COLORS[flagPaletteIndex(f)] }}
                          title={
                            never
                              ? `需要 flag ${f}，但全工程找不到写入点`
                              : `需要 flag ${f}（点击高亮相关读写）`
                          }
                          onClick={(e) => {
                            e.stopPropagation();
                            toggleFlag(f);
                          }}
                        >
                          need {f}
                        </button>
                      );
                    })}
                    {n.flags_added.map((f) => (
                      <button
                        key={`add-${f}`}
                        className={`actg-chip add ${highlight === f ? "active" : ""}`}
                        style={{ borderColor: FLAG_COLORS[flagPaletteIndex(f)] }}
                        title={`写入 flag ${f}（点击高亮相关读写）`}
                        onClick={(e) => {
                          e.stopPropagation();
                          toggleFlag(f);
                        }}
                      >
                        +{f}
                      </button>
                    ))}
                    {n.flags_removed.map((f) => (
                      <button
                        key={`rem-${f}`}
                        className={`actg-chip rem ${highlight === f ? "active" : ""}`}
                        style={{ borderColor: FLAG_COLORS[flagPaletteIndex(f)] }}
                        title={`移除 flag ${f}（点击高亮相关读写）`}
                        onClick={(e) => {
                          e.stopPropagation();
                          toggleFlag(f);
                        }}
                      >
                        −{f}
                      </button>
                    ))}
                    {n.file_refs.map((ref, ri) => (
                      <button
                        key={`file-${ri}`}
                        className={`actg-chip file ${ref.exists ? "" : "missing"}`}
                        title={
                          ref.exists
                            ? `引用 ${ref.resolved ?? ref.path}（点击打开）`
                            : `引用 ${ref.path}，但工程里找不到该文件`
                        }
                        onClick={(e) => {
                          e.stopPropagation();
                          const target = ref.resolved ?? ref.path;
                          if (onOpenExternal && ref.exists) onOpenExternal(target, 1, 1);
                        }}
                      >
                        ↗ {basename(ref.path)}
                      </button>
                    ))}
                    {ext.map((x) => (
                      <button
                        key={`ext-${x.flag}`}
                        className="actg-chip ext"
                        title={`flag ${x.flag} 由 ${x.file}:${x.line} 写入（点击打开）`}
                        onClick={(e) => {
                          e.stopPropagation();
                          if (onOpenExternal) onOpenExternal(x.file, x.line, x.col);
                        }}
                      >
                        {x.flag} ← {basename(x.file)}:{x.line}
                      </button>
                    ))}
                  </div>
                )}
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}
