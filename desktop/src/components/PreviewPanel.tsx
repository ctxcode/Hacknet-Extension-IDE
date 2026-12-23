import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent } from "react";
import { api, DirtyDoc } from "../api";
import type { PreviewMission, PreviewNode, PreviewSnapshot } from "../types";

interface Props {
  dirty: DirtyDoc[];
  onOpen: (doc: string, line: number, col: number) => void;
  onAskAi?: (prompt: string) => void;
}

interface TermLine {
  id: number;
  kind: "in" | "out" | "err" | "sys";
  text: string;
}

type SideTab = "mission" | "conditions" | "nodes" | "events";

const LEVEL_ICON: Record<string, string> = {
  info: "·",
  ok: "✓",
  warn: "⚠",
  error: "✖",
};

function missionLine(s: PreviewSnapshot): string {
  if (s.current_mission == null) {
    const completed = s.missions.filter((m) => m.state === "completed").length;
    return completed > 0 ? `无（已完成 ${completed} 个任务）` : "无";
  }
  const m = s.missions.find((x) => x.index === s.current_mission);
  if (!m) return "无";
  const done = m.goals.filter((g) => g.done).length;
  return `${m.id}（目标 ${done}/${m.goals.length}）`;
}

function buildAiPrompt(s: PreviewSnapshot): string {
  const cur = s.current_mission != null ? s.missions.find((m) => m.index === s.current_mission) : null;
  const connected = s.connected_node != null ? s.nodes.find((n) => n.index === s.connected_node) : null;
  const lines: string[] = [
    "请帮我分析当前 HNX Studio 内置游戏预览器的状态，定位任务、flag、条件动作或节点配置中的问题，并给出具体修改建议。",
    `扩展：${s.extension_name ?? "(未命名)"}`,
    `虚拟时间：${(s.time_ms / 1000).toFixed(1)}s；已加载条件 ${s.active_conditions} 条；延迟队列 ${s.pending.length} 条`,
    `flags：${s.flags.join(", ") || "—"}`,
    `当前任务：${cur ? `${cur.id}（${cur.file}）状态=${cur.state}` : "无"}`,
    cur
      ? `当前任务目标：\n${cur.goals
          .map((g, i) => `  ${i + 1}. [${g.done ? "x" : " "}] ${g.kind} ${g.target}${g.file ? ` file=${g.file}` : ""}${g.path ? ` path=${g.path}` : ""}`)
          .join("\n")}`
      : "",
    `当前节点：${connected ? `${connected.id} [${connected.ip}] ${connected.name}${connected.visible ? "" : "（隐藏）"}` : "未连接"}`,
    `任务列表：\n${s.missions
      .map((m) => `  - #${m.index} ${m.state} ${m.id}（${m.file}）next=${m.next ?? "—"}`)
      .join("\n")}`,
    `节点列表：\n${s.nodes
      .map((n) => `  - ${n.id} [${n.ip}] 可见=${n.visible} 连接=${n.connected} 安全=${n.security} daemon=${n.daemons.join("/") || "—"}`)
      .join("\n")}`,
  ];
  if (s.pending.length) {
    lines.push(`延迟队列：\n${s.pending.map((p) => `  - +${p.in_ms}ms ${p.label}`).join("\n")}`);
  }
  if (s.conditions.length) {
    lines.push(
      `待触发条件：\n${s.conditions
        .map((c) => `  - [${c.tag}] ${c.label} @${c.file}:${c.line} · ${c.reason}${c.missing_flags.length ? `（缺 flag: ${c.missing_flags.join(", ")}）` : ""}`)
        .join("\n")}`,
    );
  }
  if (s.errors.length) {
    lines.push(`预览错误：\n${s.errors.map((e) => `  - ${e.message} @ ${e.doc ?? "-"}:${e.line}`).join("\n")}`);
  }
  const recent = s.log.slice(-25);
  if (recent.length) {
    lines.push(
      `最近事件：\n${recent
        .map((e) => `  [${(e.time_ms / 1000).toFixed(2)}s] ${e.level} ${e.message}${e.doc ? ` @${e.doc}:${e.line}` : ""}`)
        .join("\n")}`,
    );
  }
  lines.push("请按以下顺序输出：1) 当前卡点或异常；2) 涉及的文件和行号；3) 具体修复建议（改哪个 XML 标签/属性）。");
  return lines.filter(Boolean).join("\n");
}

function buildFixPrompt(s: PreviewSnapshot): string {
  const lines: string[] = [
    "请直接检查并修复 HNX Studio 内置预览器报告的这些问题。可以读取和修改工程里的 XML 文件；修复后请说明改了哪些文件、改了什么，以及为什么能解决问题。",
    `扩展：${s.extension_name ?? "(未命名)"}`,
    `当前任务：${missionLine(s)}`,
    `flags：${s.flags.join(", ") || "—"}`,
    "预览错误：",
    ...s.errors.map((e) => `- ${e.message}${e.doc ? ` @${e.doc}:${e.line}:${e.col}` : ""}`),
    "待触发条件：",
    ...s.conditions
      .filter((c) => c.missing_flags.length > 0 || c.reason.includes("未解析") || c.reason.includes("不支持"))
      .slice(0, 20)
      .map((c) => `- [${c.tag}] ${c.label} @${c.file}:${c.line} · ${c.reason}`),
    "最近错误/警告事件：",
    ...s.log
      .filter((e) => e.level === "error" || e.level === "warn")
      .slice(-20)
      .map((e) => `- ${e.message}${e.doc ? ` @${e.doc}:${e.line}` : ""}`),
  ];
  lines.push("请优先修复错误和缺失引用/flag，不要改动无关内容；改完告诉我需要重新点击「重载预览」验证。");
  return lines.join("\n");
}

function stateLabel(state: string): string {
  if (state === "active") return "进行中";
  if (state === "completed") return "已完成";
  return "待开始";
}

export function PreviewPanel({ dirty, onOpen, onAskAi }: Props) {
  const [snapshot, setSnapshot] = useState<PreviewSnapshot | null>(null);
  const [terminal, setTerminal] = useState<TermLine[]>([]);
  const [input, setInput] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [sideTab, setSideTab] = useState<SideTab>("mission");
  const [autoRun, setAutoRun] = useState(false);
  const [startedKey, setStartedKey] = useState("");

  const dirtyRef = useRef(dirty);
  dirtyRef.current = dirty;
  const dirtyKey = useMemo(() => dirty.map((d) => d.rel + d.text.length).join("|"), [dirty]);
  const dirtyKeyRef = useRef(dirtyKey);
  dirtyKeyRef.current = dirtyKey;

  const termIdRef = useRef(1);
  const termScrollRef = useRef<HTMLDivElement | null>(null);
  const historyRef = useRef<string[]>([]);
  const histIdxRef = useRef(-1);
  const busyRef = useRef(false);

  const appendLine = useCallback((kind: TermLine["kind"], text: string) => {
    setTerminal((prev) => {
      const next = [...prev, { id: termIdRef.current++, kind, text }];
      return next.length > 600 ? next.slice(next.length - 600) : next;
    });
  }, []);

  const runCommand = useCallback(
    async (raw: string, echo = true) => {
      const cmd = raw.trim();
      if (!cmd) return;
      if (busyRef.current) return;
      busyRef.current = true;
      setBusy(true);
      if (echo) appendLine("in", cmd);
      try {
        const res = await api.previewCommand(cmd);
        setSnapshot(res.snapshot);
        for (const line of res.output) {
          const isErr =
            line.startsWith("错误") ||
            line.startsWith("找不到") ||
            line.startsWith("未知命令") ||
            line.startsWith("用法") ||
            line.includes("尚未发现") ||
            line.includes("越界");
          appendLine(isErr ? "err" : "out", line);
        }
      } catch (e) {
        appendLine("err", String(e));
      } finally {
        busyRef.current = false;
        setBusy(false);
      }
    },
    [appendLine],
  );

  const startPreview = useCallback(async (startMission?: number | null) => {
    setError("");
    setBusy(true);
    busyRef.current = true;
    setAutoRun(false);
    try {
      const snap = await api.previewStart(dirtyRef.current, 1, startMission ?? null);
      setSnapshot(snap);
      setStartedKey(dirtyKeyRef.current);
      historyRef.current = [];
      histIdxRef.current = -1;
      const lines: { kind: TermLine["kind"]; text: string }[] = [
        { kind: "sys", text: "HNX 游戏预览器已启动（内置虚拟运行时，不会启动真实 Hacknet）。输入 help 查看命令。" },
        {
          kind: "out",
          text: `扩展：${snap.extension_name ?? "(未命名)"} · 任务 ${snap.missions.length} 个 · 节点 ${snap.nodes.length} 个 · 条件 ${snap.active_conditions} 条`,
        },
        { kind: "out", text: `当前任务：${missionLine(snap)} · 虚拟时间 ${(snap.time_ms / 1000).toFixed(1)}s` },
      ];
      if (snap.errors.length > 0) {
        lines.push({
          kind: "err",
          text: `发现 ${snap.errors.length} 个预览错误：${snap.errors[0].message}（输入 errors 查看全部）`,
        });
      }
      if (snap.notes.length > 0) {
        lines.push({ kind: "sys", text: snap.notes.join(" ") });
      }
      setTerminal(lines.map((l) => ({ id: termIdRef.current++, ...l })));
      if (startMission != null) {
        setTerminal((prev) => [
          ...prev,
          { id: termIdRef.current++, kind: "sys", text: `已从任务 #${startMission} 开始预览（前置任务跳过）。` },
        ]);
      }
    } catch (e) {
      setError(String(e));
      setTerminal([]);
    } finally {
      busyRef.current = false;
      setBusy(false);
    }
  }, []);

  useEffect(() => {
    void startPreview();
  }, [startPreview]);

  useEffect(() => {
    const el = termScrollRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [terminal]);

  // 自动推进虚拟时间：每 900ms 推进 1s，方便观察延迟动作与条件触发。
  useEffect(() => {
    if (!autoRun) return;
    const id = window.setInterval(() => {
      if (busyRef.current) return;
      busyRef.current = true;
      setBusy(true);
      api
        .previewCommand("tick 1000")
        .then((res) => {
          setSnapshot(res.snapshot);
          const fired = res.output.find((l) => l.includes("触发"));
          if (fired) appendLine("sys", `[自动] ${fired}`);
        })
        .catch((e) => appendLine("err", String(e)))
        .finally(() => {
          busyRef.current = false;
          setBusy(false);
        });
    }, 900);
    return () => window.clearInterval(id);
  }, [autoRun, appendLine]);

  const cur: PreviewMission | null = useMemo(() => {
    if (!snapshot || snapshot.current_mission == null) return null;
    return snapshot.missions.find((m) => m.index === snapshot.current_mission) ?? null;
  }, [snapshot]);

  const connected: PreviewNode | null = useMemo(() => {
    if (!snapshot || snapshot.connected_node == null) return null;
    return snapshot.nodes.find((n) => n.index === snapshot.connected_node) ?? null;
  }, [snapshot]);

  const eventsDesc = useMemo(() => {
    if (!snapshot) return [];
    return [...snapshot.log].reverse().slice(0, 150);
  }, [snapshot]);

  const stale = Boolean(startedKey) && dirtyKey !== startedKey;

  const submit = () => {
    const cmd = input;
    if (!cmd.trim()) return;
    historyRef.current.push(cmd.trim());
    histIdxRef.current = historyRef.current.length;
    setInput("");
    void runCommand(cmd);
  };

  const onInputKeyDown = (e: ReactKeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter") {
      e.preventDefault();
      submit();
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      const h = historyRef.current;
      if (!h.length) return;
      histIdxRef.current = histIdxRef.current < 0 ? h.length - 1 : Math.max(0, histIdxRef.current - 1);
      setInput(h[histIdxRef.current] ?? "");
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      const h = historyRef.current;
      if (!h.length || histIdxRef.current < 0) return;
      histIdxRef.current = histIdxRef.current + 1;
      if (histIdxRef.current >= h.length) {
        histIdxRef.current = -1;
        setInput("");
      } else {
        setInput(h[histIdxRef.current] ?? "");
      }
    }
  };

  const quick = [
    "help",
    "status",
    "missions",
    "goals",
    "conditions",
    "nodes",
    "scan",
    "flags",
    "pending",
    "tick 1s",
  ];

  return (
    <div className="preview-panel">
      <div className="preview-toolbar">
        <div className="preview-status-chips">
          {snapshot ? (
            <>
              <span className="pv-chip" title="虚拟时间">
                ⏱ {(snapshot.time_ms / 1000).toFixed(1)}s
              </span>
              <span className="pv-chip pv-chip-mission" title="当前任务">
                ◆ {missionLine(snapshot)}
              </span>
              <span className="pv-chip" title="已设置 flag 数量">
                flags {snapshot.flags.length}
              </span>
              <span className="pv-chip" title="延迟队列">
                延迟 {snapshot.pending.length}
              </span>
              <span className="pv-chip" title="待触发的条件动作数量">
                条件 {snapshot.active_conditions}
              </span>
              {snapshot.errors.length > 0 && (
                <span className="pv-chip pv-chip-error" title="预览错误">
                  ✖ {snapshot.errors.length}
                </span>
              )}
              {busy && <span className="pv-updating">…</span>}
            </>
          ) : (
            <span className="pv-chip">{error ? "预览启动失败" : "正在启动预览…"}</span>
          )}
        </div>
        <div className="preview-toolbar-actions">
          {stale && (
            <span className="pv-stale" title="源码缓冲区有未保存或被修改的内容，点击「重载预览」后会按当前源码重新构建预览状态">
              源码已修改
            </span>
          )}
          <button
            className={`chip-btn ${autoRun ? "active" : ""}`}
            onClick={() => setAutoRun((v) => !v)}
            disabled={!snapshot}
            title="每 900ms 自动推进 1 秒虚拟时间，观察延迟动作"
          >
            {autoRun ? "⏸ 暂停时间" : "▶ 自动时间"}
          </button>
          <button className="chip-btn" onClick={() => void runCommand("tick 1s")} disabled={!snapshot || busy} title="推进 1 秒虚拟时间">
            +1s
          </button>
          <button className="chip-btn" onClick={() => void runCommand("complete")} disabled={!snapshot || busy || !cur} title="强制完成当前任务并推进 nextMission">
            完成任务
          </button>
          <button className="chip-btn" onClick={() => void startPreview()} disabled={busy} title="按当前源码重新启动预览（重置运行时状态）">
            ↻ 重载预览
          </button>
          {onAskAi && (
            <button
              className="chip-btn preview-ai-btn"
              onClick={() => snapshot && onAskAi(buildAiPrompt(snapshot))}
              disabled={!snapshot}
              title="把当前预览状态、任务、flag 与最近事件交给右侧 AI 助手分析"
            >
              ✦ AI 分析
            </button>
          )}
        </div>
      </div>

      <div className="preview-quick">
        {quick.map((q) => (
          <button key={q} className="preview-quick-btn" onClick={() => void runCommand(q)} disabled={!snapshot || busy}>
            {q}
          </button>
        ))}
      </div>

      <div className="preview-body">
        <div className="preview-main">
          {error && <div className="preview-error">预览启动失败：{error}</div>}
          <div className="preview-terminal" ref={termScrollRef}>
            {terminal.map((l) => (
              <div key={l.id} className={`term-line kind-${l.kind}`}>
                {l.kind === "in" ? <span className="term-prompt">hx&gt; </span> : null}
                <span className="term-text">{l.text}</span>
              </div>
            ))}
            {busy && <div className="term-line kind-sys">…</div>}
          </div>
          <div className="preview-input-row">
            <span className="preview-prompt">hx&gt;</span>
            <input
              className="preview-input"
              value={input}
              onChange={(e) => setInput(e.target.value)}
              onKeyDown={onInputKeyDown}
              placeholder={snapshot ? "输入命令（help 查看全部；↑↓ 历史；Enter 执行）" : "等待预览启动…"}
              disabled={!snapshot}
              spellCheck={false}
              autoComplete="off"
            />
            <button className="chip-btn" onClick={submit} disabled={!snapshot || !input.trim()}>
              执行
            </button>
          </div>
          <div className="preview-hint">
            双击右侧节点可打开节点源码；点击任务/事件的文件位置可直接跳到 XML 对应行。预览完全在 HNX Studio 内运行，不占用真实游戏进程。
          </div>
        </div>

        <div className="preview-side">
          <div className="preview-side-tabs">
            <button className={sideTab === "mission" ? "active" : ""} onClick={() => setSideTab("mission")}>
              任务 {snapshot ? snapshot.missions.length : 0}
            </button>
            <button className={sideTab === "conditions" ? "active" : ""} onClick={() => setSideTab("conditions")}>
              条件 {snapshot ? snapshot.conditions.length : 0}
            </button>
            <button className={sideTab === "nodes" ? "active" : ""} onClick={() => setSideTab("nodes")}>
              节点 {snapshot ? snapshot.nodes.length : 0}
            </button>
            <button className={sideTab === "events" ? "active" : ""} onClick={() => setSideTab("events")}>
              事件 {snapshot ? snapshot.log.length : 0}
            </button>
          </div>

          {!snapshot && <div className="preview-side-empty">{error ? "请先解决启动错误或重载预览" : "等待预览启动…"}</div>}

          {snapshot && sideTab === "mission" && (
            <div className="preview-side-scroll">
              {cur ? (
                <div className="pv-section pv-current-mission">
                  <div className="pv-section-head">
                    <span>当前任务</span>
                    <span className="pv-state active">{stateLabel(cur.state)}</span>
                  </div>
                  <div className="pv-mission-title">
                    <b>{cur.id}</b>
                    {cur.file && (
                      <button
                        className="pv-link"
                        onClick={() => onOpen(cur.file, cur.line || 1, cur.col || 1)}
                        title="定位到任务源码"
                      >
                        {cur.file}:{cur.line}
                      </button>
                    )}
                  </div>
                  {cur.goals.length === 0 && <div className="pv-muted">该任务没有目标，可用「完成任务」强制推进。</div>}
                  {cur.goals.map((g, i) => (
                    <button
                      key={i}
                      className={`pv-goal ${g.done ? "done" : ""}`}
                      onClick={() => void runCommand(`goal ${i + 1}`)}
                      title="点击切换该目标完成状态"
                    >
                      <span className="pv-check">{g.done ? "☑" : "☐"}</span>
                      <span className="pv-goal-body">
                        <span className="pv-goal-kind">{g.kind}</span>
                        <span className="pv-goal-target">
                          {g.target || g.file || g.path || "—"}
                        </span>
                      </span>
                    </button>
                  ))}
                </div>
              ) : (
                <div className="pv-section">
                  <div className="pv-section-head">
                    <span>当前任务</span>
                  </div>
                  <div className="pv-muted">当前没有进行中的任务（已结束或未配置 StartingMission）。</div>
                </div>
              )}

              {snapshot.missions.length > 0 && (
                <div className="pv-section">
                  <div className="pv-section-head">
                    <span>全部任务</span>
                    <span className="pv-count">{snapshot.missions.length}</span>
                  </div>
                  {snapshot.missions.map((m) => (
                    <div key={m.index} className={`pv-mission-row state-${m.state}`}>
                      <span className={`pv-state ${m.state}`}>{stateLabel(m.state)}</span>
                      <span className="pv-mission-row-id" title={m.file}>
                        {m.id}
                      </span>
                      <button
                        className="pv-link"
                        onClick={() => onOpen(m.file, m.line || 1, m.col || 1)}
                        title={`打开 ${m.file}`}
                      >
                        {m.file}
                      </button>
                      <button
                        className="pv-mini-btn"
                        onClick={() => void startPreview(m.index)}
                        disabled={busy}
                        title="重置预览并直接从该任务开始（跳过前置任务）"
                      >
                        ▶ 从这开始
                      </button>
                    </div>
                  ))}
                </div>
              )}

              {snapshot.pending.length > 0 && (
                <div className="pv-section">
                  <div className="pv-section-head">
                    <span>延迟队列</span>
                    <span className="pv-count">{snapshot.pending.length}</span>
                  </div>
                  {snapshot.pending.map((p, i) => (
                    <div key={i} className="pv-pending-row">
                      <span className="pv-pending-in">+{p.in_ms}ms</span>
                      <span className="pv-pending-label">{p.label}</span>
                      {p.doc && (
                        <button className="pv-link" onClick={() => onOpen(p.doc!, p.line || 1, 1)}>
                          {p.line}
                        </button>
                      )}
                    </div>
                  ))}
                </div>
              )}

              <div className="pv-section">
                <div className="pv-section-head">
                  <span>Flags</span>
                  <span className="pv-count">{snapshot.flags.length}</span>
                </div>
                {snapshot.flags.length === 0 ? (
                  <div className="pv-muted">暂无 flag；可在终端输入 `flag name` 或执行任务/条件动作。</div>
                ) : (
                  <div className="pv-flags">
                    {snapshot.flags.map((f) => (
                      <button
                        key={f}
                        className="pv-flag"
                        title="点击移除该 flag（调试用）"
                        onClick={() => void runCommand(`unflag ${f}`)}
                      >
                        {f} <span className="pv-flag-x">×</span>
                      </button>
                    ))}
                  </div>
                )}
              </div>

              {snapshot.current_faction_name && (
                <div className="pv-section">
                  <div className="pv-section-head">
                    <span>阵营</span>
                  </div>
                  <div className="pv-muted">
                    {snapshot.current_faction_name} · 贡献 {snapshot.faction_value ?? 0} · 等级 {snapshot.rank ?? 0}
                  </div>
                </div>
              )}
            </div>
          )}

          {snapshot && sideTab === "conditions" && (
            <div className="preview-side-scroll">
              {snapshot.conditions.length === 0 && (
                <div className="pv-muted">没有待触发的条件：所有已加载条件都已触发，或尚未加载条件动作文件。</div>
              )}
              {snapshot.conditions.map((c, i) => (
                <button
                  key={`${c.file}:${c.line}:${c.tag}:${i}`}
                  className={`pv-cond-card ${c.matches ? "ready" : ""}`}
                  onClick={() => onOpen(c.file, c.line || 1, c.col || 1)}
                  title={`${c.label}\n${c.reason}\n点击定位 ${c.file}:${c.line}:${c.col}`}
                >
                  <div className="pv-cond-head">
                    <span className="pv-cond-tag">{c.tag}</span>
                    <span className="pv-cond-label">{c.label}</span>
                    {c.matches && <span className="pv-cond-ready">可触发</span>}
                  </div>
                  <div className="pv-cond-reason">{c.reason}</div>
                  {c.missing_flags.length > 0 && (
                    <div className="pv-cond-missing">缺少 flag：{c.missing_flags.join(", ")}</div>
                  )}
                  <div className="pv-cond-meta">
                    {c.action_count} 个动作
                    {c.has_delay ? " · 含延迟" : ""}
                    {c.needs_mission_complete ? " · 需任务完成" : ""}
                    {" · "}
                    {c.file}:{c.line}
                  </div>
                </button>
              ))}
            </div>
          )}

          {snapshot && sideTab === "nodes" && (
            <div className="preview-side-scroll">
              {snapshot.nodes.length === 0 && <div className="pv-muted">扩展里没有节点（Nodes/*.xml）。</div>}
              {snapshot.nodes.map((n) => (
                <div
                  key={n.index}
                  className={`pv-node-row ${n.visible ? "visible" : "hidden"} ${n.connected ? "connected" : ""}`}
                  onDoubleClick={() => {
                    if (n.doc) onOpen(n.doc, n.line || 1, 1);
                  }}
                  title={n.doc ? `双击打开 ${n.doc}` : n.id}
                >
                  <div className="pv-node-main">
                    <div className="pv-node-id">
                      {n.connected ? "> " : n.crashed ? "✖ " : n.visible ? "· " : "* "}
                      {n.id}
                      <span className="pv-node-ip">{n.ip}</span>
                    </div>
                    <div className="pv-node-sub">
                      {n.name} · 安全 {n.security} · 端口 {n.ports_needed}
                      {n.daemons.length > 0 ? ` · ${n.daemons.join("/")}` : ""}
                      {n.crashed ? " · 已崩溃" : ""}
                    </div>
                  </div>
                  <div className="pv-node-actions">
                    <button className="pv-mini-btn" onClick={() => void runCommand(`probe ${n.id}`)} title="查看节点详情">
                      probe
                    </button>
                    {n.visible ? (
                      <button
                        className="pv-mini-btn"
                        onClick={() => void runCommand(`connect ${n.id}`)}
                        disabled={n.connected}
                        title="连接节点并触发 OnConnect 条件"
                      >
                        {n.connected ? "已连" : "连接"}
                      </button>
                    ) : (
                      <button
                        className="pv-mini-btn"
                        onClick={() => void runCommand(`discover ${n.id}`)}
                        title="在预览中强制发现隐藏节点"
                      >
                        发现
                      </button>
                    )}
                  </div>
                </div>
              ))}
            </div>
          )}

          {snapshot && sideTab === "events" && (
            <div className="preview-side-scroll">
              {snapshot.errors.length > 0 && (
                <div className="pv-section">
                  <div className="pv-section-head">
                    <span className="pv-err-title">错误</span>
                    <span className="pv-count">{snapshot.errors.length}</span>
                    {onAskAi && (
                      <button
                        className="pv-ai-fix"
                        onClick={() => onAskAi(buildFixPrompt(snapshot))}
                        title="把错误与等待中的条件交给 AI 助手，直接检查并修复相关 XML"
                      >
                        ✦ 让 AI 修复
                      </button>
                    )}
                  </div>
                  {snapshot.errors.map((e, i) => (
                    <button
                      key={i}
                      className="pv-event-row level-error clickable"
                      onClick={() => e.doc && onOpen(e.doc, e.line || 1, e.col || 1)}
                      title={e.doc ? `点击定位 ${e.doc}:${e.line}:${e.col}` : e.message}
                    >
                      <span className="pv-event-icon">✖</span>
                      <span className="pv-event-body">
                        <span className="pv-event-msg">{e.message}</span>
                        {e.doc && (
                          <span className="pv-event-loc">
                            {e.doc}:{e.line}:{e.col}
                          </span>
                        )}
                      </span>
                    </button>
                  ))}
                </div>
              )}
              <div className="pv-section">
                <div className="pv-section-head">
                  <span>事件日志</span>
                  <span className="pv-count">{snapshot.log.length}</span>
                </div>
                {eventsDesc.length === 0 && <div className="pv-muted">暂无事件。</div>}
                {eventsDesc.map((e) => (
                  <button
                    key={e.seq}
                    className={`pv-event-row level-${e.level} ${e.doc ? "clickable" : ""}`}
                    onClick={() => e.doc && onOpen(e.doc, e.line || 1, e.col || 1)}
                    title={e.doc ? `${e.message}\n${e.doc}:${e.line}:${e.col}（点击定位源码）` : e.message}
                  >
                    <span className="pv-event-icon">{LEVEL_ICON[e.level] ?? "·"}</span>
                    <span className="pv-event-body">
                      <span className="pv-event-msg">{e.message}</span>
                      <span className="pv-event-meta">
                        {(e.time_ms / 1000).toFixed(2)}s · {e.kind}
                        {e.doc ? ` · ${e.doc}:${e.line}` : ""}
                      </span>
                    </span>
                  </button>
                ))}
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
