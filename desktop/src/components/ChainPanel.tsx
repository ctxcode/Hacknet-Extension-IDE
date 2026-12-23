import { useEffect, useMemo, useState } from "react";
import { api, DirtyDoc } from "../api";
import type { ChainItem, ChainView, MissionLite, RiskMark, Span } from "../types";
import { HSplitter } from "./HSplitter";

interface Props {
  dirty: DirtyDoc[];
  missions: MissionLite[];
  refreshNonce: number;
  onOpen: (doc: string, span: Span | null) => void;
}

function LayerColumn({
  title,
  items,
  marks,
  activeId,
  linked,
  onHover,
  onOpen,
}: {
  title: string;
  items: ChainItem[];
  marks: Map<string, RiskMark[]>;
  activeId: string;
  linked: Set<string>;
  onHover: (id: string) => void;
  onOpen: (doc: string, span: Span | null) => void;
}) {
  return (
    <div className="chain-col">
      <div className="chain-col-title">{title} <span className="count">{items.length}</span></div>
      {items.map((it) => {
        const risks = marks.get(it.id) ?? [];
        const worst = risks.some((r) => r.severity === "error")
          ? "error"
          : risks.length
            ? "warning"
            : "";
        const cls = `chain-card ${worst ? "risk-" + worst : ""} ${activeId === it.id ? "active" : ""} ${
          linked.has(it.id) && activeId !== it.id ? "linked" : ""
        }`;
        return (
          <div
            key={it.id}
            className={cls}
            onMouseEnter={() => onHover(it.id)}
            onMouseLeave={() => onHover("")}
            onClick={() => onOpen(it.doc, it.span)}
            title={`${it.doc}:${it.span.line_start}（点击定位源码）`}
          >
            <div className="chain-card-head">
              <span className="kind-chip">{it.kind}</span>
              <span className="chain-label">{it.label}</span>
            </div>
            <div className="chain-card-foot">
              <span className="dim">{it.doc}:{it.span.line_start}</span>
              {risks.map((r) => (
                <span key={r.code} className={`risk-badge sev-${r.severity}`}>
                  {r.severity === "error" ? "✖" : r.severity === "warning" ? "⚠" : "ℹ"} {r.code}
                </span>
              ))}
            </div>
            {risks.length > 0 && (
              <div className="chain-risk-msg">
                {risks.map((r) => <div key={r.code}>{r.message}</div>)}
              </div>
            )}
          </div>
        );
      })}
      {items.length === 0 && <div className="empty-hint small">此层没有条目</div>}
    </div>
  );
}

export function ChainPanel({ dirty, missions, refreshNonce, onOpen }: Props) {
  const [mission, setMission] = useState<string>("");
  const [data, setData] = useState<ChainView | string | null>(null);
  const [activeId, setActiveId] = useState<string>("");
  const [loading, setLoading] = useState(false);
  // 三层卡片 ↔ 底部链路列表之间的分隔条高度（持久化）。
  const [linksH, setLinksH] = useState(() => {
    try {
      const v = Number(localStorage.getItem("hnx.chain.linksH"));
      if (Number.isFinite(v) && v >= 80) return v;
    } catch {
      /* 读取失败用默认值 */
    }
    return 150;
  });
  const applyLinksH = (v: number) => {
    setLinksH(v);
    try {
      localStorage.setItem("hnx.chain.linksH", String(v));
    } catch {
      /* 存储不可用时只在本次会话生效 */
    }
  };
  const dirtyKey = useMemo(() => dirty.map((d) => d.rel + d.text.length).join("|"), [dirty]);

  useEffect(() => {
    if (!mission && missions.length) setMission(missions[0].key);
  }, [missions, mission]);

  useEffect(() => {
    if (!mission) return;
    let cancelled = false;
    setLoading(true);
    api
      .chainView(dirty, mission)
      .then((res) => {
        if (!cancelled) setData(res);
      })
      .catch((e) => {
        if (!cancelled) setData(String(e));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [mission, dirtyKey, refreshNonce]);

  const marks = useMemo(() => {
    const m = new Map<string, RiskMark[]>();
    if (data && typeof data !== "string") {
      for (const r of data.risk_marks) {
        if (!m.has(r.item_id)) m.set(r.item_id, []);
        m.get(r.item_id)!.push(r);
      }
    }
    return m;
  }, [data]);

  const linked = useMemo(() => {
    const s = new Set<string>();
    if (!activeId || !data || typeof data === "string") return s;
    for (const l of data.links) {
      if (l.from === activeId) s.add(l.to);
      if (l.to === activeId) s.add(l.from);
    }
    return s;
  }, [activeId, data]);

  if (typeof data === "string") {
    return <div className="panel-error">链路加载失败：{data}</div>;
  }
  return (
    <div className="chain-panel">
      <div className="toolbar">
        <label>
          Mission
          <select value={mission} onChange={(e) => setMission(e.target.value)}>
            {missions.map((m) => (
              <option key={m.key} value={m.key}>
                {m.id} — {m.doc}
              </option>
            ))}
          </select>
        </label>
        {loading && <span className="dim">计算中…</span>}
        {data && (
          <span className="dim">
            {data.mission} · {data.links.length} 条关系 · {data.risk_marks.length} 个风险标记
          </span>
        )}
      </div>
      {!data && !loading && <div className="empty-hint">选择任务查看 Mission → Condition/Action → 目标节点的三层链路。</div>}
      {data && (
        <>
          {data.warnings.length > 0 && (
            <div className="warn-strip">
              {data.warnings.map((w, i) => <div key={i}>⚠ {w}</div>)}
            </div>
          )}
          <div className="chain-grid">
            <LayerColumn
              title="① Mission"
              items={data.layers.missions}
              marks={marks}
              activeId={activeId}
              linked={linked}
              onHover={setActiveId}
              onOpen={onOpen}
            />
            <LayerColumn
              title="② Condition / Action"
              items={data.layers.logic}
              marks={marks}
              activeId={activeId}
              linked={linked}
              onHover={setActiveId}
              onOpen={onOpen}
            />
            <LayerColumn
              title="③ Target node"
              items={data.layers.targets}
              marks={marks}
              activeId={activeId}
              linked={linked}
              onHover={setActiveId}
              onOpen={onOpen}
            />
          </div>
          <HSplitter
            value={linksH}
            min={80}
            max={() => 480}
            onChange={applyLinksH}
            onReset={() => applyLinksH(150)}
            title="拖动调整底部链路列表高度，双击恢复默认"
          />
          <div className="chain-links" style={{ height: linksH }}>
            <div className="section-label">链路关系（悬停卡片高亮）</div>
            {data.links.map((l, i) => (
              <div key={i} className={`chain-link-row ${activeId && (l.from === activeId || l.to === activeId) ? "active" : ""}`}>
                <code>{l.from}</code>
                <span className="link-kind">—{l.kind}→</span>
                <code>{l.to}</code>
              </div>
            ))}
          </div>
        </>
      )}
    </div>
  );
}
