import { useEffect, useMemo, useRef, useState } from "react";

export interface PaletteCommand {
  id: string;
  label: string;
  group?: string;
  hint?: string;
  /** 快捷键提示，如 "Ctrl+S" */
  keybinding?: string;
  run: () => void;
}

interface Props {
  open: boolean;
  commands: PaletteCommand[];
  onClose: () => void;
}

/** 命令面板（Ctrl+Shift+P）：搜索并执行任意命令。 */
export function CommandPalette({ open, commands, onClose }: Props) {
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
    if (!q) return commands;
    const terms = q.split(/\s+/).filter(Boolean);
    return commands.filter((c) => {
      const hay = `${c.label} ${c.group ?? ""} ${c.hint ?? ""} ${c.keybinding ?? ""}`.toLowerCase();
      return terms.every((t) => hay.includes(t));
    });
  }, [commands, query]);

  if (!open) return null;

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="quickjump cp-palette" onClick={(e) => e.stopPropagation()}>
        <input
          ref={inputRef}
          className="quickjump-input"
          placeholder="输入命令名称…（Ctrl+Shift+P）"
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
              const c = filtered[active];
              if (c) {
                onClose();
                c.run();
              }
            }
          }}
        />
        <div className="quickjump-list">
          {filtered.length === 0 && <div className="empty-hint small">没有匹配的命令</div>}
          {filtered.map((c, i) => (
            <button
              key={c.id}
              className={`quickjump-row ${i === active ? "active" : ""}`}
              onMouseEnter={() => setActive(i)}
              onClick={() => {
                onClose();
                c.run();
              }}
            >
              <span className="qj-kind">{c.group ?? "命令"}</span>
              <span className="qj-label">{c.label}</span>
              <span className="qj-sub">{c.hint ?? ""}</span>
              {c.keybinding && <kbd className="cp-key">{c.keybinding}</kbd>}
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}
