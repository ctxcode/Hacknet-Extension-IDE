import { useEffect, useState } from "react";
import { api, DirtyDoc } from "../api";
import type { SymbolRenameResult } from "../types";

interface Props {
  open: boolean;
  initialKind?: "node_id" | "mission_id" | "flag";
  initialOld?: string;
  dirty: DirtyDoc[];
  trusted: boolean;
  onClose: () => void;
  onApplied: (res: SymbolRenameResult) => void;
  onError: (msg: string) => void;
}

const KIND_LABEL: Record<string, string> = {
  node_id: "节点 idName",
  mission_id: "任务 id",
  flag: "flag 名",
};

const KIND_HINT: Record<string, string> = {
  node_id: "会同步改写所有 target / TargetComp / DelayHost / comp / StartingVisibleNodes 里的引用。",
  mission_id: "只改写 <mission id=\"…\"> 属性。",
  flag: "会同步改写 addFlags: / removeFlags: / requiredFlags / goal(type=hasflag) 里的引用。",
};

/** 引用重命名对话框（节点 id / 任务 id / flag）。 */
export function RenameSymbolModal({
  open,
  initialKind,
  initialOld,
  dirty,
  trusted,
  onClose,
  onApplied,
  onError,
}: Props) {
  const [kind, setKind] = useState<string>("node_id");
  const [oldName, setOldName] = useState("");
  const [newName, setNewName] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (open) {
      setKind(initialKind ?? "node_id");
      setOldName(initialOld ?? "");
      setNewName("");
      setBusy(false);
    }
  }, [open, initialKind, initialOld]);

  if (!open) return null;

  const submit = async () => {
    if (!oldName.trim() || !newName.trim()) {
      onError("旧名和新名都不能为空");
      return;
    }
    if (oldName.trim() === newName.trim()) {
      onError("旧名与新名相同");
      return;
    }
    setBusy(true);
    try {
      const res = await api.renameSymbol(kind, oldName, newName, dirty);
      if (res.files.length === 0) {
        onError(`没有找到 ${KIND_LABEL[kind] ?? kind} \`${oldName.trim()}\` 的引用（可能拼写不一致）`);
        setBusy(false);
        return;
      }
      onApplied(res);
      onClose();
    } catch (e) {
      onError(String(e));
      setBusy(false);
    }
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-card rename-modal" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <h3>引用重命名</h3>
          <button className="icon-btn" onClick={onClose} title="关闭">✕</button>
        </div>
        <div className="modal-body">
          {!trusted && (
            <div className="panel-error">工作区为 Restricted（只读），请先切换为 Trusted。</div>
          )}
          <label className="form-row">
            <span>符号类型</span>
            <select value={kind} onChange={(e) => setKind(e.target.value)} disabled={!trusted}>
              <option value="node_id">节点 idName</option>
              <option value="mission_id">任务 id</option>
              <option value="flag">flag 名</option>
            </select>
          </label>
          <label className="form-row">
            <span>旧名称</span>
            <input
              value={oldName}
              onChange={(e) => setOldName(e.target.value)}
              placeholder="例如 startNode / my_flag"
              disabled={!trusted}
              spellCheck={false}
            />
          </label>
          <label className="form-row">
            <span>新名称</span>
            <input
              value={newName}
              onChange={(e) => setNewName(e.target.value)}
              placeholder="输入新名称"
              disabled={!trusted}
              spellCheck={false}
              onKeyDown={(e) => {
                if (e.key === "Enter") void submit();
              }}
            />
          </label>
          <div className="dim small">{KIND_HINT[kind]}</div>
          <div className="dim small">改造前会先记录本地历史（设置里可随时回滚单个文件）。</div>
        </div>
        <div className="modal-foot">
          <button className="ghost-btn" onClick={onClose} disabled={busy}>取消</button>
          <button
            className="primary-btn"
            onClick={() => void submit()}
            disabled={busy || !trusted || !oldName.trim() || !newName.trim()}
          >
            {busy ? "正在重命名…" : "重命名并写入磁盘"}
          </button>
        </div>
      </div>
    </div>
  );
}
