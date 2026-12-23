import { useMemo, useState } from "react";
import { SNIPPETS, SnippetDef } from "../snippets";

interface Props {
  open: boolean;
  onClose: () => void;
  /** 当前有可插入的文本标签页（且工作区可写）。 */
  canInsert: boolean;
  onInsert: (body: string) => void;
  onToast: (message: string, kind?: "info" | "ok" | "error") => void;
}

const CATEGORIES = ["全部", "内置", "节点", "任务", "邮件", "动作与条件"] as const;

export function SnippetLibrary({ open, onClose, canInsert, onInsert, onToast }: Props) {
  const [query, setQuery] = useState("");
  const [cat, setCat] = useState<(typeof CATEGORIES)[number]>("全部");
  const [selectedId, setSelectedId] = useState(SNIPPETS[0].id);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return SNIPPETS.filter((s) => {
      if (cat !== "全部" && s.category !== cat) return false;
      if (!q) return true;
      return (
        s.title.toLowerCase().includes(q) ||
        s.description.toLowerCase().includes(q) ||
        s.id.includes(q) ||
        s.body.toLowerCase().includes(q)
      );
    });
  }, [query, cat]);

  const selected: SnippetDef | undefined = useMemo(
    () => filtered.find((s) => s.id === selectedId) ?? filtered[0],
    [filtered, selectedId],
  );

  if (!open) return null;

  const copy = async (s: SnippetDef) => {
    try {
      await navigator.clipboard.writeText(s.body);
      onToast(`已复制「${s.title}」`, "ok");
    } catch {
      onToast("复制失败：剪贴板不可用", "error");
    }
  };

  return (
    <div className="drawer-backdrop" onClick={onClose}>
      <div className="git-drawer snippet-drawer" onClick={(e) => e.stopPropagation()}>
        <div className="drawer-head">
          <div>
            <b>模板库</b>
            <span className="tag-local">片段</span>
          </div>
          <button className="icon-btn" onClick={onClose}>✕</button>
        </div>

        <div className="snippet-toolbar">
          <input
            className="search-input"
            placeholder="搜索模板（名称 / 描述 / 标签）…"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            autoFocus
          />
          <div className="snippet-cats">
            {CATEGORIES.map((c) => (
              <button
                key={c}
                className={`chip-btn${cat === c ? " active" : ""}`}
                onClick={() => setCat(c)}
              >
                {c}
              </button>
            ))}
          </div>
        </div>

        <div className="snippet-body">
          <div className="snippet-list">
            {filtered.length === 0 && <div className="empty-hint">没有匹配的模板。</div>}
            {filtered.map((s) => (
              <button
                key={s.id}
                className={`snippet-item${selected?.id === s.id ? " active" : ""}`}
                onClick={() => setSelectedId(s.id)}
              >
                <span className="snippet-cat">{s.category}</span>
                <span className="snippet-title">{s.title}</span>
                <span className="snippet-desc">{s.description}</span>
              </button>
            ))}
          </div>
          {selected && (
            <div className="snippet-preview">
              <div className="snippet-preview-head">
                <b>{selected.title}</b>
                <span className="dim small">{selected.description}</span>
              </div>
              <pre className="snippet-code">{selected.body}</pre>
              <div className="snippet-actions">
                <button
                  className="primary-btn"
                  disabled={!canInsert}
                  title={
                    canInsert
                      ? "在光标位置插入片段（未保存，可 Ctrl+Z 撤销）"
                      : "请先打开一个 XML/文本文件并确保工作区为 Trusted"
                  }
                  onClick={() => {
                    onInsert(selected.body);
                    onClose();
                  }}
                >
                  插入到光标
                </button>
                <button className="ghost-btn" onClick={() => void copy(selected)}>
                  复制
                </button>
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
