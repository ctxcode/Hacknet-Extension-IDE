import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, isTauri } from "../api";
import type { BackupDiff, BackupInfo, RestoreResult } from "../types";

interface Props {
  /** 变化时刷新快照列表（例如保存、恢复、切换工程后）。 */
  refreshNonce?: number;
  onRestored: (result: RestoreResult) => void;
  onToast: (msg: string, kind?: "info" | "ok" | "error") => void;
  onError: (msg: string) => void;
}

const KIND_LABEL: Record<string, string> = {
  save: "保存前",
  delete: "删除前",
  rename: "重命名前",
  manual: "手动备份",
  pre_restore: "恢复前保护",
};

function fmtTime(ms: number): string {
  try {
    return new Date(ms).toLocaleString("zh-CN", { hour12: false });
  } catch {
    return String(ms);
  }
}

function fmtSize(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(2)} MB`;
}

export function BackupPanel({ refreshNonce = 0, onRestored, onToast, onError }: Props) {
  const [snapshots, setSnapshots] = useState<BackupInfo[] | null>(null);
  const [dir, setDir] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [fileFilter, setFileFilter] = useState("");
  const [diff, setDiff] = useState<BackupDiff | null>(null);
  const [diffRel, setDiffRel] = useState<string | null>(null);
  const [diffLoading, setDiffLoading] = useState(false);
  const [onlyChanges, setOnlyChanges] = useState(true);
  const [busy, setBusy] = useState(false);
  const [creating, setCreating] = useState(false);
  const [label, setLabel] = useState("");
  const [filesOpen, setFilesOpen] = useState(true);

  const onErrorRef = useRef(onError);
  onErrorRef.current = onError;

  const load = useCallback(async () => {
    try {
      const list = await api.backupList();
      setSnapshots(list);
      setSelectedId((prev) => {
        if (prev && list.some((s) => s.id === prev)) return prev;
        return list[0]?.id ?? null;
      });
    } catch (e) {
      setSnapshots([]);
      onErrorRef.current(String(e));
    }
  }, []);

  useEffect(() => {
    if (!isTauri) return;
    void load();
    api
      .backupDir()
      .then(setDir)
      .catch(() => {
        /* 仅展示用 */
      });
  }, [load, refreshNonce]);

  const selected = useMemo(
    () => snapshots?.find((s) => s.id === selectedId) ?? snapshots?.[0] ?? null,
    [snapshots, selectedId],
  );

  // 切换快照时清空当前 diff。
  useEffect(() => {
    setDiff(null);
    setDiffRel(null);
    setFileFilter("");
  }, [selected?.id]);

  const shownFiles = useMemo(() => {
    if (!selected) return [];
    const needle = fileFilter.trim().toLowerCase();
    const files = needle
      ? selected.files.filter((f) => f.rel.toLowerCase().includes(needle))
      : selected.files;
    return files;
  }, [selected, fileFilter]);

  const openDiff = async (rel: string) => {
    if (!selected) return;
    setDiffRel(rel);
    setDiffLoading(true);
    setDiff(null);
    try {
      const d = await api.backupDiff(selected.id, rel);
      setDiff(d);
    } catch (e) {
      onError(String(e));
    } finally {
      setDiffLoading(false);
    }
  };

  const createBackup = async () => {
    if (busy || creating) return;
    setCreating(true);
    try {
      const info = await api.backupCreate(label.trim() || null);
      setLabel("");
      if (info) {
        setSelectedId(info.id);
        onToast(`已创建整工程备份（${info.files.length} 个文件）`, "ok");
      }
      await load();
    } catch (e) {
      onError(String(e));
    } finally {
      setCreating(false);
    }
  };

  const restoreFiles = async (paths: string[] | null) => {
    if (!selected || busy) return;
    const target = paths ? paths.join("\n") : `整个快照（${selected.files.length} 个文件）`;
    if (
      !window.confirm(
        `确定恢复到备份「${fmtTime(selected.created_at)}」？\n\n恢复目标：\n${target}\n\n当前磁盘内容会先自动创建保护快照，可再次恢复撤销；已打开标签页的未保存修改会被磁盘内容覆盖。`,
      )
    ) {
      return;
    }
    setBusy(true);
    try {
      const res = await api.backupRestore(selected.id, paths);
      onRestored(res);
      const parts = [
        res.restored.length ? `恢复 ${res.restored.length} 个文件` : "",
        res.removed.length ? `删除 ${res.removed.length} 个新建文件` : "",
        res.safety_snapshot ? `保护快照 ${res.safety_snapshot}` : "",
      ].filter(Boolean);
      onToast(parts.join(" · ") || "恢复完成", "ok");
      await load();
      // 刷新当前 diff 以反映恢复后的磁盘内容。
      if (diffRel && selected.files.some((f) => f.rel === diffRel)) {
        try {
          setDiff(await api.backupDiff(selected.id, diffRel));
        } catch {
          setDiff(null);
        }
      }
    } catch (e) {
      onError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const removeSnapshot = async () => {
    if (!selected || busy) return;
    if (!window.confirm(`删除备份「${fmtTime(selected.created_at)}」？此操作只删除备份，不影响工程文件。`)) {
      return;
    }
    setBusy(true);
    try {
      await api.backupDelete(selected.id);
      setSelectedId(null);
      onToast("备份记录已删除", "ok");
      await load();
    } catch (e) {
      onError(String(e));
    } finally {
      setBusy(false);
    }
  };

  if (!isTauri) {
    return <div className="empty-hint">备份与恢复需要 Tauri 桌面端。</div>;
  }

  const lines = diff
    ? onlyChanges
      ? diff.lines.filter((l) => l.kind !== "same")
      : diff.lines
    : [];

  return (
    <div className="backup-panel">
      <div className="backup-head">
        <div className="backup-create">
          <input
            value={label}
            spellCheck={false}
            placeholder="备份备注（可选）"
            onChange={(e) => setLabel(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void createBackup();
            }}
          />
          <button className="primary-btn small" disabled={creating} onClick={() => void createBackup()}>
            {creating ? "备份中…" : "立即备份整个工程"}
          </button>
        </div>
        <div className="backup-meta dim" title={dir}>
          每次保存 / 删除 / 重命名前会自动备份旧内容；快照保存在扩展目录之外。
          {dir && <code className="backup-dir">{dir}</code>}
        </div>
      </div>

      {snapshots === null && <div className="empty-hint">正在读取备份…</div>}
      {snapshots !== null && snapshots.length === 0 && (
        <div className="empty-hint">还没有备份记录。保存文件时会自动生成快照，也可以点击上方按钮手动备份。</div>
      )}

      {snapshots !== null && snapshots.length > 0 && (
        <div className="backup-body">
          <div className="backup-snaps">
            {snapshots.map((s) => {
              const active = selected?.id === s.id;
              return (
                <button
                  key={s.id}
                  className={`backup-snap ${active ? "active" : ""} kind-${s.kind}`}
                  onClick={() => setSelectedId(s.id)}
                >
                  <span className={`backup-kind kind-${s.kind}`}>{KIND_LABEL[s.kind] ?? s.kind}</span>
                  <span className="backup-snap-time">{fmtTime(s.created_at)}</span>
                  <span className="backup-snap-label">{s.label}</span>
                  <span className="dim backup-snap-count">{s.files.length} 个文件</span>
                </button>
              );
            })}
          </div>

          {selected && (
            <div className="backup-detail">
              <div className="backup-detail-head">
                <span className={`backup-kind kind-${selected.kind}`}>
                  {KIND_LABEL[selected.kind] ?? selected.kind}
                </span>
                <b>{fmtTime(selected.created_at)}</b>
                <span className="dim">{selected.label}</span>
                <span className="backup-detail-actions">
                  <button
                    className="mini-btn"
                    disabled={busy}
                    title="把整个快照中的文件恢复为备份时的内容"
                    onClick={() => void restoreFiles(null)}
                  >
                    恢复整个快照
                  </button>
                  <button className="mini-btn danger" disabled={busy} onClick={() => void removeSnapshot()}>
                    删除记录
                  </button>
                </span>
              </div>

              <div className="backup-files-bar">
                <button className="mini-btn" onClick={() => setFilesOpen((v) => !v)}>
                  {filesOpen ? "▾" : "▸"} 文件 ({selected.files.length})
                </button>
                <input
                  value={fileFilter}
                  spellCheck={false}
                  placeholder="筛选文件路径…"
                  onChange={(e) => setFileFilter(e.target.value)}
                />
                <span className="dim">点击文件查看与当前内容的 diff</span>
              </div>

              {filesOpen && (
                <div className="backup-files">
                  {shownFiles.length === 0 && <div className="dim backup-files-empty">没有匹配的文件</div>}
                  {shownFiles.slice(0, 400).map((f) => (
                    <div
                      key={f.rel}
                      className={`backup-file ${diffRel === f.rel ? "active" : ""}`}
                    >
                      <button className="backup-file-main" onClick={() => void openDiff(f.rel)} title={f.rel}>
                        <span className="backup-file-rel">{f.rel}</span>
                        <span className="dim">
                          {f.existed ? fmtSize(f.size) : "此前不存在（恢复时删除）"}
                        </span>
                      </button>
                      {diffRel === f.rel && (
                        <button
                          className="mini-btn"
                          disabled={busy}
                          onClick={() => void restoreFiles([f.rel])}
                          title="仅恢复此文件"
                        >
                          恢复此文件
                        </button>
                      )}
                    </div>
                  ))}
                  {shownFiles.length > 400 && (
                    <div className="dim backup-files-empty">
                      匹配 {shownFiles.length} 个文件，仅显示前 400 个，请用筛选缩小范围。
                    </div>
                  )}
                </div>
              )}

              <div className="backup-diff">
                {!diffRel && <div className="empty-hint">选择上方文件查看纯文本 diff；二进制文件只显示状态。</div>}
                {diffRel && diffLoading && <div className="empty-hint">正在计算 diff…</div>}
                {diff && !diffLoading && (
                  <>
                    <div className="backup-diff-head">
                      <b>{diff.rel}</b>
                      {diff.binary ? (
                        <span className="chip">二进制文件</span>
                      ) : (
                        <>
                          <span className="diff-stat add">+{diff.added}</span>
                          <span className="diff-stat del">-{diff.removed}</span>
                          <label className="backup-checkbox">
                            <input
                              type="checkbox"
                              checked={onlyChanges}
                              onChange={(e) => setOnlyChanges(e.target.checked)}
                            />
                            只看改动
                          </label>
                        </>
                      )}
                      {!diff.backup_exists && <span className="chip chip-info">备份中不存在</span>}
                      {!diff.current_exists && <span className="chip chip-warn">当前磁盘已无此文件</span>}
                      {diff.truncated && <span className="chip chip-warn">行数过多，仅比较前 2000 行</span>}
                    </div>
                    {diff.binary ? (
                      <div className="empty-hint">二进制内容不做行级对比，可直接用「恢复此文件」还原。</div>
                    ) : lines.length === 0 ? (
                      <div className="empty-hint">
                        {onlyChanges ? "与备份内容一致，没有差异。" : "文件为空。"}
                      </div>
                    ) : (
                      <div className="backup-diff-lines">
                        {lines.map((l, i) => (
                          <div key={i} className={`diff-line diff-${l.kind}`}>
                            <span className="diff-no">{l.old_no ?? ""}</span>
                            <span className="diff-no">{l.new_no ?? ""}</span>
                            <span className="diff-sign">
                              {l.kind === "add" ? "+" : l.kind === "del" ? "-" : " "}
                            </span>
                            <span className="diff-text">{l.text}</span>
                          </div>
                        ))}
                      </div>
                    )}
                  </>
                )}
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
