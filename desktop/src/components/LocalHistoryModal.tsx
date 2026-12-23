import { useEffect, useState } from "react";
import { api } from "../api";
import type { HistoryEntry } from "../types";

interface Props {
  open: boolean;
  rel: string | null;
  trusted: boolean;
  onClose: () => void;
  onRestored: (rel: string, text: string) => void;
  onError: (msg: string) => void;
}

function formatTime(ms: number): string {
  if (!ms) return "—";
  const d = new Date(ms);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

/** 本地历史：浏览并恢复某个文件的旧保存版本（保存在 .hnx/history）。 */
export function LocalHistoryModal({ open, rel, trusted, onClose, onRestored, onError }: Props) {
  const [list, setList] = useState<HistoryEntry[]>([]);
  const [selected, setSelected] = useState<string>("");
  const [preview, setPreview] = useState<string>("");
  const [loading, setLoading] = useState(false);

  useEffect(() => {
    if (!open || !rel) return;
    setList([]);
    setSelected("");
    setPreview("");
    setLoading(true);
    api
      .localHistoryList(rel)
      .then((items) => {
        setList(items);
        if (items[0]) {
          setSelected(items[0].id);
          return api.localHistoryRead(rel, items[0].id).then(setPreview);
        }
      })
      .catch((e) => onError(String(e)))
      .finally(() => setLoading(false));
  }, [open, rel, onError]);

  if (!open) return null;

  const pick = async (id: string) => {
    if (!rel) return;
    setSelected(id);
    try {
      setPreview(await api.localHistoryRead(rel, id));
    } catch (e) {
      onError(String(e));
    }
  };

  const restore = async () => {
    if (!rel || !selected) return;
    try {
      const text = await api.localHistoryRestore(rel, selected);
      onRestored(rel, text);
      onClose();
    } catch (e) {
      onError(String(e));
    }
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-card history-modal" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <h3>本地历史 · <code>{rel}</code></h3>
          <button className="icon-btn" onClick={onClose} title="关闭">✕</button>
        </div>
        <div className="history-split">
          <div className="history-list">
            {loading && <div className="empty-hint small">读取历史…</div>}
            {!loading && list.length === 0 && (
              <div className="empty-hint small">还没有历史版本（每次保存时，旧内容会自动记录一份）。</div>
            )}
            {list.map((h) => (
              <button
                key={h.id}
                className={`history-row ${selected === h.id ? "active" : ""}`}
                onClick={() => void pick(h.id)}
              >
                <span className="history-time">{formatTime(h.saved_at_ms)}</span>
                <span className="history-preview">{h.preview || "（空文件）"}</span>
              </button>
            ))}
          </div>
          <div className="history-preview-pane">
            <pre className="history-content">{preview}</pre>
          </div>
        </div>
        <div className="modal-foot">
          <button className="ghost-btn" onClick={onClose}>关闭</button>
          <button
            className="primary-btn"
            disabled={!trusted || !selected}
            title={trusted ? "把这个版本写回磁盘（当前内容会先记入历史）" : "工作区为 Restricted（只读）"}
            onClick={() => void restore()}
          >
            恢复此版本
          </button>
        </div>
      </div>
    </div>
  );
}
