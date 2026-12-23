import { useEffect, useMemo, useRef, useState } from "react";
import { api, DirtyDoc } from "../api";
import type { ModeDiffReport, Simulation, Span } from "../types";

interface Props {
  dirty: DirtyDoc[];
  refreshNonce: number;
  runSignal?: { nonce: number; mode: "normal" | "verification" | "diff" } | null;
  onOpen: (doc: string, span: Span | null) => void;
}

const PHASE_LABEL: Record<string, string> = {
  boot: "启动",
  node_load: "节点加载",
  post_all_loaded: "延迟解析",
  core_bind: "核心节点绑定",
  starting_actions: "起始动作",
  starting_mission: "起始任务",
  update: "帧更新",
  verification: "官方校验",
  done: "完成",
};

export function SimPanel({ dirty, refreshNonce, runSignal, onOpen }: Props) {
  const [seed, setSeed] = useState(1);
  const [sim, setSim] = useState<Simulation | null>(null);
  const [diff, setDiff] = useState<ModeDiffReport | null>(null);
  const [error, setError] = useState<string>("");
  const [loading, setLoading] = useState(false);
  const [onlyProblems, setOnlyProblems] = useState(false);
  const [runNonce, setRunNonce] = useState(0);
  /** 阶段过滤与单步回放（null = 显示全部事件）。 */
  const [phaseFilter, setPhaseFilter] = useState<string>("all");
  const [stepIdx, setStepIdx] = useState<number | null>(null);

  useEffect(() => {
    // Clear stale results when the buffer changes; user re-runs explicitly or
    // in the fixed "autorefresh" mode? Keep results but mark stale.
  }, [refreshNonce]);

  const run = async (mode: "normal" | "verification" | "diff") => {
    setLoading(true);
    setError("");
    try {
      if (mode === "diff") {
        const res = await api.simDiff(dirty, seed);
        setDiff(res);
        setSim(null);
      } else {
        const res = await api.simRun(dirty, mode, seed, 5000, 10000);
        setSim(res);
        setDiff(null);
      }
      setStepIdx(null);
      setPhaseFilter("all");
      setRunNonce((n) => n + 1);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  };

  const runSignalRef = useRef<{ nonce: number; mode: "normal" | "verification" | "diff" } | null>(null);
  useEffect(() => {
    if (!runSignal || runSignalRef.current?.nonce === runSignal.nonce) return;
    runSignalRef.current = runSignal;
    void run(runSignal.mode);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [runSignal?.nonce]);

  const phaseOptions = useMemo(() => {
    if (!sim) return [] as string[];
    const seen = new Set<string>();
    const out: string[] = [];
    for (const e of sim.events) {
      if (!seen.has(e.phase)) {
        seen.add(e.phase);
        out.push(e.phase);
      }
    }
    return out;
  }, [sim]);
  const phaseEvents = sim
    ? phaseFilter === "all"
      ? sim.events
      : sim.events.filter((e) => e.phase === phaseFilter)
    : [];
  const events = onlyProblems
    ? phaseEvents.filter((e) => e.status === "error" || e.status === "warning" || e.rule)
    : phaseEvents;
  const safeIdx =
    stepIdx === null || events.length === 0
      ? null
      : Math.max(0, Math.min(stepIdx, events.length - 1));
  const visibleEvents = safeIdx !== null ? events.slice(0, safeIdx + 1) : events;
  // 事件列表窗口化：事件很多时只渲染前 N 条，避免一次性生成上千行 DOM 卡顿。
  const [eventLimit, setEventLimit] = useState(200);
  const shownLimit = safeIdx !== null ? Math.max(400, safeIdx + 1) : eventLimit;
  const renderedEvents = visibleEvents.slice(0, shownLimit);
  const currentEvent = safeIdx !== null ? events[safeIdx] : null;
  const upto = safeIdx !== null ? events.slice(0, safeIdx + 1) : [];
  const uptoErrors = upto.filter((e) => e.status === "error").length;
  const uptoWarnings = upto.filter((e) => e.status === "warning").length;

  useEffect(() => {
    if (safeIdx === null) return;
    document
      .querySelectorAll(".sim-current-row")
      .forEach((el) => el.scrollIntoView({ block: "nearest" }));
  }, [safeIdx]);

  return (
    <div className="sim-panel">
      <div className="toolbar">
        <span className="mode-pill offline">离线模拟器（假游戏）</span>
        <label>
          seed
          <input
            className="tiny-input"
            type="number"
            value={seed}
            min={1}
            onChange={(e) => setSeed(Math.max(1, Number(e.target.value) || 1))}
          />
        </label>
        <button className="primary-btn" disabled={loading} onClick={() => run("normal")}>▶ Normal</button>
        <button className="ghost-btn" disabled={loading} onClick={() => run("verification")}>◇ VerificationTests</button>
        <button className="warn-btn" disabled={loading} onClick={() => run("diff")}>⇄ 双模式差异</button>
        {sim && phaseOptions.length > 1 && (
          <label>
            阶段
            <select
              value={phaseFilter}
              onChange={(e) => {
                setPhaseFilter(e.target.value);
                setStepIdx(null);
              }}
            >
              <option value="all">全部（{sim.events.length}）</option>
              {phaseOptions.map((p) => (
                <option key={p} value={p}>
                  {PHASE_LABEL[p] ?? p}
                </option>
              ))}
            </select>
          </label>
        )}
        {loading && <span className="dim">运行中…</span>}
      </div>
      {error && <div className="panel-error">{error}</div>}
      {!sim && !diff && !error && (
        <div className="empty-hint">
          运行离线模拟器：按真实启动链（LoadNewExtensionSession）执行节点加载、dlink 延迟解析、条件动作一次性触发与延迟队列。
          <br />
          “双模式差异”对比 Normal 与官方 VerificationTests 语义，找出“测试通过但进游戏会崩”的配置。
        </div>
      )}
      {sim && (
        <div key={runNonce} className="sim-result">
          <div className="sim-summary">
            <span className={`status-pill status-${sim.status}`}>{sim.status}</span>
            <span>模式 <code>{String(sim.mode)}</code></span>
            <span>seed <code>{sim.seed}</code></span>
            <span>事件 <b>{sim.events.length}</b></span>
            <span className={sim.errors.length ? "err-text" : "ok-text"}>错误 <b>{sim.errors.length}</b></span>
            <label className="check">
              <input type="checkbox" checked={onlyProblems} onChange={(e) => setOnlyProblems(e.target.checked)} />
              只看问题事件
            </label>
          </div>
          <div className="state-chips">
            <div><span className="section-label">Flags</span>{sim.final_flags.length ? sim.final_flags.map((f) => <code key={f} className="chip-code">{f}</code>) : <span className="dim">（无）</span>}</div>
            <div><span className="section-label">Faction</span> {sim.final_faction ? <code className="chip-code">{sim.final_faction}</code> : <span className="dim">未设置</span>} {sim.final_rank !== null && <span className="dim">rank={sim.final_rank}</span>}</div>
            <div><span className="section-label">Missions</span> {sim.missions_started.length ? sim.missions_started.map((m) => <code key={m} className="chip-code">{m}</code>) : <span className="dim">（未启动任务）</span>}</div>
          </div>
          <div className="sim-step-bar">
            <span className="section-label">单步回放</span>
            <button className="mini-btn" disabled={!events.length} onClick={() => setStepIdx(0)} title="回到第一条">⏮</button>
            <button
              className="mini-btn"
              disabled={safeIdx === null || safeIdx <= 0}
              onClick={() => setStepIdx((i) => Math.max(0, (i ?? 0) - 1))}
            >
              ◀ 上一步
            </button>
            <button
              className="mini-btn"
              disabled={!events.length || (safeIdx !== null && safeIdx >= events.length - 1)}
              onClick={() => setStepIdx((i) => (i === null ? 0 : Math.min(events.length - 1, i + 1)))}
            >
              下一步 ▶
            </button>
            <button className="mini-btn" disabled={safeIdx === null} onClick={() => setStepIdx(null)}>
              显示全部
            </button>
            <input
              className="sim-step-range"
              type="range"
              min={0}
              max={Math.max(0, events.length - 1)}
              value={safeIdx ?? Math.max(0, events.length - 1)}
              disabled={!events.length}
              onChange={(e) => setStepIdx(Number(e.target.value))}
            />
            <span className="dim small">
              {safeIdx === null ? `共 ${events.length} 条事件` : `第 ${safeIdx + 1} / ${events.length} 条`}
            </span>
          </div>
          {currentEvent && (
            <div className={`sim-current ev-${currentEvent.status}`}>
              <div className="sim-current-head">
                <span className={`ev-status evs-${currentEvent.status}`}>{currentEvent.status}</span>
                <code>{currentEvent.kind}</code>
                <span>{PHASE_LABEL[currentEvent.phase] ?? currentEvent.phase}</span>
                <span className="dim small">t={currentEvent.at_ms}ms · #{currentEvent.seq}</span>
                {currentEvent.rule && <span className="badge-code">{currentEvent.rule}</span>}
              </div>
              <div className="sim-current-msg">{currentEvent.message}</div>
              <div className="sim-current-foot">
                {currentEvent.subject && <span className="dim small">对象：{currentEvent.subject}</span>}
                {currentEvent.doc && (
                  <button
                    className="mini-btn"
                    onClick={() => onOpen(currentEvent.doc!, currentEvent.span ?? null)}
                  >
                    {currentEvent.doc}:{currentEvent.span?.line_start ?? 1}
                  </button>
                )}
                <span className="dim small">
                  累计（前 {safeIdx! + 1} 条）：错误 {uptoErrors} · 警告 {uptoWarnings}
                </span>
              </div>
            </div>
          )}
          {sim.errors.length > 0 && (
            <div className="sim-errors">
              {sim.errors.map((e, i) => (
                <button key={i} className="sim-error-row" onClick={() => e.doc && onOpen(e.doc, e.span ?? null)}>
                  <span className="badge-code err">{e.code}</span>
                  <span className="dim">@{e.at_ms}ms</span>
                  <span>{e.message}</span>
                  {e.doc && <span className="dim loc">{e.doc}:{e.span?.line_start ?? 1}</span>}
                </button>
              ))}
            </div>
          )}
          <div className="event-table-wrap">
            <table className="event-table">
              <colgroup>
                <col className="c-seq" />
                <col className="c-time" />
                <col className="c-phase" />
                <col className="c-kind" />
                <col className="c-status" />
                <col className="c-rule" />
                <col className="c-msg" />
                <col className="c-loc" />
              </colgroup>
              <thead>
                <tr><th>#</th><th>t(ms)</th><th>阶段</th><th>类型</th><th>状态</th><th>规则</th><th>消息</th><th>位置</th></tr>
              </thead>
              <tbody>
                {renderedEvents.map((e) => (
                  <tr
                    key={e.seq}
                    className={`ev-${e.status} ${e.doc ? "clickable" : ""}${
                      currentEvent?.seq === e.seq ? " sim-current-row" : ""
                    }`}
                    onClick={() => e.doc && onOpen(e.doc, e.span ?? null)}
                  >
                    <td>{e.seq}</td>
                    <td>{e.at_ms}</td>
                    <td title={PHASE_LABEL[e.phase] ?? e.phase}>{PHASE_LABEL[e.phase] ?? e.phase}</td>
                    <td title={e.kind}><code>{e.kind}</code></td>
                    <td><span className={`ev-status evs-${e.status}`}>{e.status}</span></td>
                    <td title={e.rule ?? ""}>{e.rule ? <span className="badge-code">{e.rule}</span> : "—"}</td>
                    <td className="ev-msg" title={e.message}>{e.message}</td>
                    <td className="ev-loc dim" title={e.doc ?? ""}>{e.doc ? `${e.doc}:${e.span?.line_start ?? 1}` : ""}</td>
                  </tr>
                ))}
              </tbody>
            </table>
            <div className="event-cards">
              {renderedEvents.map((e) => (
                <div
                  key={e.seq}
                  className={`event-card ev-${e.status} ${e.doc ? "clickable" : ""}${
                    currentEvent?.seq === e.seq ? " sim-current-row" : ""
                  }`}
                  onClick={() => e.doc && onOpen(e.doc, e.span ?? null)}
                >
                  <div className="ec-head">
                    <span className="ec-seq">#{e.seq}</span>
                    <span className="ec-time">t={e.at_ms}ms</span>
                    <span>{PHASE_LABEL[e.phase] ?? e.phase}</span>
                    <span className={`ev-status evs-${e.status}`}>{e.status}</span>
                    {e.rule && <span className="badge-code">{e.rule}</span>}
                  </div>
                  <div className="ec-msg">{e.message}</div>
                  <div className="ec-foot">
                    <code>{e.kind}</code>
                    {e.doc && <span className="dim">{e.doc}:{e.span?.line_start ?? 1}</span>}
                  </div>
                </div>
              ))}
            </div>
            {visibleEvents.length > renderedEvents.length && (
              <button
                className="mini-btn diag-more-btn"
                onClick={() => setEventLimit(visibleEvents.length)}
              >
                显示全部事件（共 {visibleEvents.length} 条，已显示 {renderedEvents.length} 条）
              </button>
            )}
          </div>
          <div className="note-line">{sim.note}</div>
        </div>
      )}
      {diff && (
        <div key={`d${runNonce}`} className="diff-result">
          <div className="sim-summary">
            <span className={`status-pill ${diff.items.length ? "status-limit_reached" : "status-completed"}`}>
              {diff.items.length ? `${diff.items.length} 项差异` : "双模式一致"}
            </span>
            <span>VerificationTests 错误 <b>{diff.verification_errors}</b></span>
            <span>Normal 错误 <b>{diff.normal_errors}</b></span>
            <span>seed <code>{diff.seed}</code></span>
          </div>
          {diff.items.length === 0 && (
            <div className="empty-hint small">在本次 seed 下两种模式的结论一致；这不代表不存在仅在高延迟/特定输入下才触发的运行时问题。</div>
          )}
          {diff.items.map((it, i) => (
            <div key={i} className={`diff-card ${it.class === "TestPassRuntimeFail" ? "risk-error" : "risk-warning"}`}>
              <div className="diff-head">
                <span className={`badge-class ${it.class === "TestPassRuntimeFail" ? "err" : "warn"}`}>{it.class}</span>
                <span className="badge-code">{it.code}</span>
                <span className="diff-title">{it.title}</span>
              </div>
              <div className="diff-msg">{it.message}</div>
              <div className="diff-compare">
                <div><span className="section-label">VerificationTests（官方测试语义）</span><div>{it.verification}</div></div>
                <div><span className="section-label">Normal（实际进游戏）</span><div>{it.normal}</div></div>
              </div>
              <div className="diff-explain">{it.explanation}</div>
              <div className="diag-meta">
                {it.doc && (
                  <button className="mini-btn" onClick={() => onOpen(it.doc!, it.span ?? null)}>
                    {it.doc}:{it.span?.line_start ?? 1}
                  </button>
                )}
                {it.sources.map((s) => <code key={s} className="src-ref">{s}</code>)}
              </div>
            </div>
          ))}
          <div className="note-line">{diff.note}</div>
        </div>
      )}
    </div>
  );
}
