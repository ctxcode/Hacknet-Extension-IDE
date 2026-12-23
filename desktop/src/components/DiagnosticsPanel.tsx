import { useMemo, useState } from "react";
import type { Diagnostic, DocRef, Span } from "../types";

interface Props {
  diagnostics: Diagnostic[];
  docs: DocRef[];
  /** 点击诊断卡片：打开文件并跳转（App 会先按当前缓冲区校正位置）。 */
  onOpen: (diagnostic: Diagnostic, doc: string) => void;
  /** 对某条诊断执行一键修复（后端返回新全文，放进未保存缓冲区）。 */
  onFix?: (diagnostic: Diagnostic, doc: string) => void;
  /** 一键修复全部可自动修复的诊断。 */
  onFixAll?: () => void;
  /** 被 `.hnxignore` / 设置规则忽略的数量。 */
  ignoredCount?: number;
  /** 把诊断代码追加到本机忽略规则。 */
  onIgnoreCode?: (code: string) => void;
}

const SEV_LABEL: Record<string, string> = {
  error: "错误",
  warning: "警告",
  info: "提示",
  hint: "建议",
};

export function docForSpan(docs: DocRef[], span: Span | null | undefined): string | null {
  if (!span) return null;
  if (span.file === 4294967295) return null;
  return docs.find((d) => d.file === span.file)?.rel_path ?? null;
}

export function DiagnosticsPanel({
  diagnostics,
  docs,
  onOpen,
  onFix,
  onFixAll,
  ignoredCount,
  onIgnoreCode,
}: Props) {
  const [filter, setFilter] = useState<string>("all");
  const [collapsed, setCollapsed] = useState<Record<string, boolean>>({});
  // 列表窗口化：诊断上千条时只渲染前 N 条，避免滚动/首次展开卡顿。
  const [limit, setLimit] = useState(120);
  const fixableCount = useMemo(
    () =>
      diagnostics.filter(
        (d) => d.code !== "HN003" && d.fixes.length > 0 && docForSpan(docs, d.primary) != null,
      ).length,
    [diagnostics, docs],
  );
  const counts = useMemo(() => {
    const c = { error: 0, warning: 0, info: 0, hint: 0 };
    for (const d of diagnostics) c[d.severity] = (c[d.severity] ?? 0) + 1;
    return c;
  }, [diagnostics]);
  const shown = diagnostics.filter((d) => {
    if (filter === "all") return true;
    if (filter === "error") return d.severity === "error";
    if (filter === "warning") return d.severity === "warning";
    return d.severity === "info" || d.severity === "hint";
  });
  return (
    <div className="diag-panel">
      <div className="chip-row">
        {[
          ["all", `全部 ${diagnostics.length}`, "chip"],
          ["error", `错误 ${counts.error}`, "chip chip-error"],
          ["warning", `警告 ${counts.warning}`, "chip chip-warn"],
          ["other", `提示 ${counts.info + counts.hint}`, "chip chip-info"],
        ].map(([key, label, cls]) => (
          <button
            key={key}
            className={`${cls} ${filter === key ? "active" : ""}`}
            onClick={() => setFilter(key)}
          >
            {label}
          </button>
        ))}
      </div>
      {diagnostics.length === 0 && <div className="empty-hint">静态体检通过：没有发现问题。</div>}
      {!!ignoredCount && (
        <div className="diag-ignored-hint">
          已按忽略规则（.hnxignore / 设置）隐藏 {ignoredCount} 条诊断
        </div>
      )}
      {onFixAll && fixableCount > 0 && (
        <div className="diag-bulk-row">
          <button className="mini-btn fix-btn" onClick={onFixAll}>
            一键修复全部可自动项 ({fixableCount})
          </button>
          <span className="dim small">按文件倒序应用，改动先进入未保存缓冲区</span>
        </div>
      )}
      <div className="diag-list">
        {shown.slice(0, limit).map((d, i) => {
          const doc = docForSpan(docs, d.primary);
          const key = `${d.code}-${doc ?? "project"}-${d.primary.line_start}-${i}`;
          const closed = collapsed[key];
          return (
            <div key={key} className={`diag-card sev-${d.severity} ${closed ? "collapsed" : ""}`}>
              <button
                className="diag-head"
                onClick={() => {
                  if (doc) {
                    onOpen(d, doc);
                  } else {
                    setCollapsed({ ...collapsed, [key]: !closed });
                  }
                }}
                title={doc ? "跳转到源码位置" : "工程级问题（无文件位置）"}
              >
                <span className="badge-code">{d.code}</span>
                <span className={`badge-sev sev-${d.severity}`}>{SEV_LABEL[d.severity] ?? d.severity}</span>
                <span className="diag-title">{d.title}</span>
                <span className="diag-loc">
                  {doc ? `${doc}:${d.primary.line_start}` : "project"}
                </span>
              </button>
              {!closed && (
                <div className="diag-body">
                  <div className="diag-msg">{d.message}</div>
                  {d.explain && <div className="diag-explain">{d.explain}</div>}
                  <div className="diag-meta">
                    <span className={`conf conf-${d.confidence}`}>置信度 {d.confidence}</span>
                    {d.sources.slice(0, 3).map((s) => (
                      <code key={s} className="src-ref">{s}</code>
                    ))}
                    {onIgnoreCode && (
                      <button
                        className="mini-btn"
                        title={`把 ${d.code} 追加到本机忽略规则（设置里可查看/移除）`}
                        onClick={() => onIgnoreCode(d.code)}
                      >
                        忽略此代码
                      </button>
                    )}
                  </div>
                  {onFix && doc && d.fixes.length > 0 && (
                    <div className="diag-fix-row">
                      {d.fixes.map((f) => (
                        <button
                          key={f.title}
                          className="mini-btn fix-btn"
                          title={`${f.title}（改动进入未保存缓冲区，确认后 ${"Ctrl+S"} 写盘）`}
                          onClick={() => onFix(d, doc)}
                        >
                          修复：{f.title}
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              )}
            </div>
          );
        })}
        {shown.length > limit && (
          <button className="mini-btn diag-more-btn" onClick={() => setLimit((n) => n + 200)}>
            显示更多（还有 {shown.length - limit} 条）
          </button>
        )}
      </div>
    </div>
  );
}
