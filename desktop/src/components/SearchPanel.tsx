import { useEffect, useRef, useState } from "react";
import { api } from "../api";
import type { ReplaceResult, SearchResult } from "../types";

interface Props {
  open: boolean;
  onClose: () => void;
  trusted: boolean;
  /** 当前未保存标签页数量，用于替换前提醒。 */
  dirtyCount: number;
  onOpenHit: (file: string, line: number, col: number) => void;
  onReplaced: (res: ReplaceResult) => void;
  onToast: (message: string, kind?: "info" | "ok" | "error") => void;
}

function Highlighted({ hit }: { hit: { text: string; col: number; col_end: number } }) {
  const chars = Array.from(hit.text);
  const start = Math.max(0, Math.min(chars.length, hit.col - 1));
  const end = Math.max(start, Math.min(chars.length, hit.col_end - 1));
  return (
    <>
      {chars.slice(0, start).join("")}
      <mark>{chars.slice(start, end).join("")}</mark>
      {chars.slice(end).join("")}
    </>
  );
}

export function SearchPanel({ open, onClose, trusted, dirtyCount, onOpenHit, onReplaced, onToast }: Props) {
  const [query, setQuery] = useState("");
  const [replacement, setReplacement] = useState("");
  const [caseSensitive, setCaseSensitive] = useState(false);
  const [showReplace, setShowReplace] = useState(false);
  const [result, setResult] = useState<SearchResult | null>(null);
  const [loading, setLoading] = useState(false);
  const [replacing, setReplacing] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);
  const reqId = useRef(0);

  useEffect(() => {
    if (open) {
      const t = window.setTimeout(() => inputRef.current?.focus(), 30);
      return () => window.clearTimeout(t);
    }
  }, [open]);

  // 打开面板或条件变化时，如果已有查询词则自动刷新结果。
  useEffect(() => {
    if (!open) return;
    if (!query.trim()) {
      setResult(null);
      return;
    }
    const id = ++reqId.current;
    const timer = window.setTimeout(async () => {
      setLoading(true);
      try {
        const res = await api.textSearch(query, caseSensitive, 500);
        if (id === reqId.current) setResult(res);
      } catch (e) {
        if (id === reqId.current) {
          setResult(null);
          onToast(String(e), "error");
        }
      } finally {
        if (id === reqId.current) setLoading(false);
      }
    }, 180);
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, query, caseSensitive]);

  if (!open) return null;

  const runSearchNow = async () => {
    if (!query.trim()) return;
    const id = ++reqId.current;
    setLoading(true);
    try {
      const res = await api.textSearch(query, caseSensitive, 500);
      if (id === reqId.current) setResult(res);
    } catch (e) {
      onToast(String(e), "error");
    } finally {
      if (id === reqId.current) setLoading(false);
    }
  };

  const replaceAll = async () => {
    if (!query.trim() || !result) return;
    if (!trusted) {
      onToast("工作区为 Restricted（只读），请先切换为 Trusted 再替换", "info");
      return;
    }
    const dirtyNote =
      dirtyCount > 0
        ? `\n注意：当前有 ${dirtyCount} 个未保存标签页，替换后将按磁盘内容刷新这些文件。`
        : "";
    const ok = window.confirm(
      `确认把全工程中的「${query}」替换为「${replacement}」？\n共 ${result.total} 处命中（写盘前会自动备份命中文件）${dirtyNote}`,
    );
    if (!ok) return;
    setReplacing(true);
    try {
      const res = await api.textReplace(query, replacement, caseSensitive);
      onToast(`已替换 ${res.replacements} 处，涉及 ${res.files_changed.length} 个文件`, "ok");
      onReplaced(res);
      const next = await api.textSearch(query, caseSensitive, 500);
      setResult(next);
    } catch (e) {
      onToast(String(e), "error");
    } finally {
      setReplacing(false);
    }
  };

  const filesCount = result ? new Set(result.hits.map((h) => h.file)).size : 0;

  return (
    <div className="drawer-backdrop" onClick={onClose}>
      <div className="git-drawer search-drawer" onClick={(e) => e.stopPropagation()}>
        <div className="drawer-head">
          <div>
            <b>全项目搜索</b>
            <span className="tag-local">Ctrl+Shift+F</span>
          </div>
          <button className="icon-btn" onClick={onClose}>✕</button>
        </div>

        <div className="search-toolbar">
          <div className="search-row">
            <input
              ref={inputRef}
              className="search-input"
              placeholder="搜索工程内所有文本文件…"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  if (e.altKey) setShowReplace((v) => !v);
                  else void runSearchNow();
                } else if (e.key === "Escape") {
                  onClose();
                }
              }}
            />
            <button className="mini-btn" onClick={() => void runSearchNow()} disabled={loading}>
              {loading ? "搜索中…" : "搜索"}
            </button>
          </div>
          {showReplace && (
            <div className="search-row">
              <input
                className="search-input"
                placeholder="替换为…"
                value={replacement}
                onChange={(e) => setReplacement(e.target.value)}
              />
              <button
                className="mini-btn danger"
                disabled={!trusted || replacing || !result || result.total === 0}
                title={trusted ? "替换全工程匹配项（先备份）" : "Restricted 工作区只读"}
                onClick={() => void replaceAll()}
              >
                {replacing ? "替换中…" : "全部替换"}
              </button>
            </div>
          )}
          <div className="search-opts">
            <label className="check">
              <input
                type="checkbox"
                checked={caseSensitive}
                onChange={(e) => setCaseSensitive(e.target.checked)}
              />
              区分大小写
            </label>
            <button
              className="link-btn"
              onClick={() => setShowReplace((v) => !v)}
            >
              {showReplace ? "收起替换" : "展开替换（Alt+Enter）"}
            </button>
          </div>
          {result && (
            <div className="search-summary dim small">
              {result.total === 0
                ? `未找到「${query}」（已扫描 ${result.files_scanned} 个文本文件）`
                : `共 ${result.total} 处 · ${filesCount} 个文件${result.truncated ? "（仅显示前 500 处）" : ""}`}
            </div>
          )}
        </div>

        <div className="search-results">
          {result?.hits.map((h, i) => (
            <button
              key={`${h.file}:${h.line}:${h.col}:${i}`}
              className="search-hit"
              title={`${h.file}:${h.line}:${h.col}`}
              onClick={() => onOpenHit(h.file, h.line, h.col)}
            >
              <div className="search-hit-file">
                <span>{h.file}</span>
                <span className="dim">:{h.line}:{h.col}</span>
              </div>
              <div className="search-hit-text">
                <Highlighted hit={h} />
              </div>
            </button>
          ))}
          {result && result.total > 0 && !result.hits.length && (
            <div className="empty-hint">没有结果。</div>
          )}
          {!result && !loading && (
            <div className="empty-hint">
              输入关键字开始搜索；点击结果可跳到对应位置。
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
