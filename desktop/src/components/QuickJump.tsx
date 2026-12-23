import { useEffect, useMemo, useRef, useState } from "react";

export interface JumpItem {
  kind: string;
  label: string;
  sub: string;
  path: string;
  line: number;
  col: number;
}

interface Props {
  open: boolean;
  items: JumpItem[];
  onPick: (item: JumpItem) => void;
  onClose: () => void;
}

export function QuickJump({ open, items, onPick, onClose }: Props) {
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    if (open) {
      setQuery("");
      setActive(0);
      window.setTimeout(() => inputRef.current?.focus(), 20);
    }
  }, [open]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return items.slice(0, 80);
    return items
      .filter((it) => `${it.label} ${it.sub} ${it.kind}`.toLowerCase().includes(q))
      .slice(0, 80);
  }, [items, query]);

  if (!open) return null;

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="quickjump" onClick={(e) => e.stopPropagation()}>
        <input
          ref={inputRef}
          className="quickjump-input"
          placeholder="跳转到文件 / 节点 / 任务 / flag…（Ctrl+P）"
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setActive(0);
          }}
          onKeyDown={(e) => {
            if (e.key === "Escape") onClose();
            else if (e.key === "ArrowDown") {
              e.preventDefault();
              setActive((a) => Math.min(filtered.length - 1, a + 1));
            } else if (e.key === "ArrowUp") {
              e.preventDefault();
              setActive((a) => Math.max(0, a - 1));
            } else if (e.key === "Enter") {
              e.preventDefault();
              const it = filtered[active];
              if (it) {
                onPick(it);
                onClose();
              }
            }
          }}
        />
        <div className="quickjump-list">
          {filtered.length === 0 && <div className="empty-hint small">没有匹配项</div>}
          {filtered.map((it, i) => (
            <button
              key={`${it.kind}-${it.path}-${it.line}-${it.label}-${i}`}
              className={`quickjump-row ${i === active ? "active" : ""}`}
              onMouseEnter={() => setActive(i)}
              onClick={() => {
                onPick(it);
                onClose();
              }}
            >
              <span className="qj-kind">{it.kind}</span>
              <span className="qj-label">{it.label}</span>
              <span className="qj-sub">{it.sub}</span>
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}
