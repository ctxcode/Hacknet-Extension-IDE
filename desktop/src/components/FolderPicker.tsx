import { useEffect, useState } from "react";
import { api } from "../api";
import type { FolderListing } from "../types";

interface Props {
  open: boolean;
  title?: string;
  /** 打开时优先定位到的目录（不存在时自动回退到盘符列表）。 */
  initialPath?: string;
  /** true = 只能选择含 ExtensionInfo.xml 的扩展目录；false = 任意文件夹。 */
  requireExtension?: boolean;
  onPick: (path: string, name: string) => void;
  onClose: () => void;
}

function baseName(p: string): string {
  const cleaned = p.replace(/[\\/]+$/, "");
  const segs = cleaned.split(/[\\/]/);
  return segs[segs.length - 1] ?? "";
}

function isDriveRoot(p: string): boolean {
  return /^[A-Za-z]:\\?$/.test(p);
}

/** 通用文件夹选择弹窗：列出子目录、可翻上级 / 盘符，识别 Hacknet 扩展目录。 */
export function FolderPicker({
  open,
  title = "选择文件夹",
  initialPath,
  requireExtension = false,
  onPick,
  onClose,
}: Props) {
  const [browse, setBrowse] = useState<FolderListing | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");

  const load = async (path: string) => {
    setBusy(true);
    setErr("");
    try {
      setBrowse(await api.gameBrowseFolders(path));
    } catch (e) {
      setErr(String(e));
    } finally {
      setBusy(false);
    }
  };

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    setBrowse(null);
    setErr("");
    setBusy(true);
    const tries = Array.from(new Set([(initialPath ?? "").trim(), ""]));
    (async () => {
      let lastErr = "";
      for (const p of tries) {
        try {
          const res = await api.gameBrowseFolders(p);
          if (cancelled) return;
          setBrowse(res);
          setErr("");
          setBusy(false);
          return;
        } catch (e) {
          lastErr = String(e);
        }
      }
      if (!cancelled) {
        setErr(lastErr);
        setBusy(false);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [open, initialPath]);

  if (!open) return null;

  const canPickCurrent =
    !!browse?.path &&
    !isDriveRoot(browse.path) &&
    (!requireExtension || browse.is_extension) &&
    !busy;

  const pick = (path: string, name?: string) => {
    const clean = path.replace(/[\\/]+$/, "");
    if (!clean || isDriveRoot(path)) return;
    onPick(clean, name ?? baseName(clean));
  };

  return (
    <div
      className="folder-backdrop"
      onClick={(e) => {
        e.stopPropagation();
        onClose();
      }}
    >
      <div className="folder-modal" onClick={(e) => e.stopPropagation()}>
        <div className="drawer-head">
          <div>
            <b>{title}</b>
            <span className="tag-local">
              {requireExtension ? "含 ExtensionInfo.xml 的目录" : "任意文件夹"}
            </span>
          </div>
          <button className="icon-btn" onClick={onClose}>✕</button>
        </div>
        <div className="folder-bar">
          <button
            className="mini-btn"
            disabled={!browse || browse.parent === null || busy}
            onClick={() => void load(browse?.parent ?? "")}
          >
            « 返回上级
          </button>
          <code className="folder-path" title={browse?.path || "盘符列表"}>
            {browse?.path || "盘符列表"}
          </code>
          <button className="mini-btn" disabled={!browse || busy} onClick={() => void load(browse?.path ?? "")}>
            刷新
          </button>
          {initialPath?.trim() && (
            <button
              className="mini-btn"
              disabled={busy}
              title="回到初始目录"
              onClick={() => void load(initialPath.trim())}
            >
              初始目录
            </button>
          )}
        </div>
        {browse?.is_extension && (
          <div className="folder-self">
            当前文件夹是扩展：<b>{browse.extension_name || baseName(browse.path)}</b>
          </div>
        )}
        {err && <div className="panel-error">{err}</div>}
        <div className="folder-list">
          {busy && !browse && <div className="dim small">读取目录…</div>}
          {browse && browse.folders.length === 0 && (
            <div className="dim small">这个目录下没有子文件夹。</div>
          )}
          {browse?.folders.map((f) => {
            const selectable = !requireExtension || f.is_extension;
            return (
              <div
                key={f.path}
                className={`folder-row${f.is_extension ? " is-ext" : ""}`}
                onClick={() => void load(f.path)}
                onDoubleClick={() => {
                  if (selectable) pick(f.path, f.name);
                }}
                title={f.path}
              >
                <span className="folder-glyph">▸</span>
                <span className="folder-name">{f.name}</span>
                {f.is_extension && (
                  <span className="badge-code">
                    扩展{f.extension_name ? `：${f.extension_name}` : ""}
                  </span>
                )}
                <span className="spacer" />
                {selectable && (
                  <button
                    className="mini-btn"
                    onClick={(e) => {
                      e.stopPropagation();
                      pick(f.path, f.name);
                    }}
                  >
                    {f.is_extension ? "选择此扩展" : "选择"}
                  </button>
                )}
              </div>
            );
          })}
        </div>
        <div className="folder-foot">
          <span className="dim small">
            {browse?.path
              ? requireExtension
                ? browse.is_extension
                  ? `将选择扩展「${baseName(browse.path)}」`
                  : "当前文件夹不是扩展（缺少 ExtensionInfo.xml）"
                : `将选择文件夹「${baseName(browse.path)}」`
              : "点击硬盘进入，找到目标文件夹后双击或点右侧「选择」"}
          </span>
          <span className="spacer" />
          <button className="ghost-btn" onClick={onClose}>取消</button>
          <button
            className="primary-btn"
            disabled={!canPickCurrent}
            onClick={() => browse && pick(browse.path)}
          >
            选择当前文件夹
          </button>
        </div>
      </div>
    </div>
  );
}
