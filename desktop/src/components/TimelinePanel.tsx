import type { Span, Timeline } from "../types";

interface Props {
  timeline: Timeline | null;
  onOpen: (doc: string, span: Span | null) => void;
}

function fmtMs(ms: number): string {
  if (ms >= 1000) {
    const s = ms / 1000;
    return `${Number.isInteger(s) ? s : s.toFixed(1)}s`;
  }
  return `${ms}ms`;
}

export function TimelinePanel({ timeline, onOpen }: Props) {
  if (!timeline) {
    return <div className="empty-hint">尚未构建时间轴（工程解析失败或不含条件动作）。</div>;
  }
  const maxMs = Math.max(1000, ...timeline.events.map((e) => e.at_ms));
  const ticks = Array.from({ length: 7 }, (_, i) => Math.round((maxMs / 6) * i));
  const step = Math.max(1, maxMs / 6);

  return (
    <div className="timeline-panel">
      <div className="timeline-head">
        <div>
          <span className="section-label">锚点</span> <code>{timeline.anchor}</code>
          {timeline.anchor_mission && <span className="dim"> · mission {timeline.anchor_mission}</span>}
        </div>
        <div className="dim">{timeline.events.length} 个延迟事件 · {timeline.tracks.length} 条轨道</div>
      </div>
      <div className="gantt">
        <div className="gantt-axis">
          <div className="gantt-track-label dim">轨道 / 宿主</div>
          <div className="gantt-axis-track">
            {ticks.map((t, i) => (
              <span key={i} className="tick-label" style={{ left: `${(i / 6) * 100}%` }}>
                {fmtMs(t)}
              </span>
            ))}
          </div>
        </div>
        {timeline.tracks.map((tr) => {
          const evs = timeline.events.filter((e) => e.track === tr.id);
          return (
            <div className="gantt-row" key={tr.id}>
              <div className="gantt-track-label">
                <div className="track-name">{tr.label}</div>
                <div className="track-host">
                  {tr.host ? <code>{tr.host}</code> : <span className="warn-text">无有效宿主</span>}
                  {tr.host && !tr.supports_delay && <span className="warn-text"> · 不可延迟</span>}
                </div>
              </div>
              <div className="gantt-track">
                {ticks.map((_, i) => (
                  <div key={i} className="gantt-gridline" style={{ left: `${(i / 6) * 100}%` }} />
                ))}
                {evs.map((e) => {
                  const left = (e.at_ms / maxMs) * 100;
                  const pct = Math.max(2.2, (e.delay_ms / step) * (100 / 6));
                  const cls = e.certainty === "deterministic" ? "det" : "cond";
                  return (
                    <button
                      key={e.id}
                      className={`gantt-bar ${cls}`}
                      style={{ left: `${Math.min(97, left)}%`, width: `${Math.min(40, pct)}%` }}
                      onClick={() => onOpen(e.doc, e.span)}
                      title={`${e.label}\n触发时刻：${fmtMs(e.at_ms)}（Delay=${fmtMs(e.delay_ms)}）\n条件：${e.condition}\n确定性：${e.certainty === "deterministic" ? "确定（Instantly）" : "条件（最早可能）"}\n动作：${e.action}\n${e.doc}:${e.span.line_start}`}
                    >
                      <span>{e.action}</span>
                      <em>{fmtMs(e.at_ms)}</em>
                    </button>
                  );
                })}
              </div>
            </div>
          );
        })}
      </div>
      <div className="gantt-legend">
        <span><i className="lg det" /> 确定（Instantly，首轮即触发）</span>
        <span><i className="lg cond" /> 条件（HasFlags / OnConnect 等，显示最早可能时刻）</span>
      </div>
      {timeline.events.length === 0 && (
        <div className="empty-hint small">没有 Delay &gt; 0 的动作；立即执行的动作不会进入时间轴。</div>
      )}
      {timeline.issues.length > 0 && (
        <div className="timeline-issues">
          <div className="section-label">时间轴问题</div>
          {timeline.issues.map((iss, i) => (
            <button key={i} className="issue-row" onClick={() => onOpen(iss.doc, iss.span)}>
              <span className="badge-code warn">{iss.kind}</span>
              <span>{iss.message}</span>
              <span className="dim">{iss.doc}:{iss.span.line_start}</span>
            </button>
          ))}
        </div>
      )}
      <div className="note-line">{timeline.note}</div>
    </div>
  );
}
