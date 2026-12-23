import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "../api";
import type { UpdateDownload, UpdateInfo } from "../types";

interface Props {
  initial: UpdateInfo | null;
  onClose: () => void;
  onToast: (msg: string, kind?: "info" | "error" | "ok") => void;
}

function formatSize(bytes: number): string {
  if (bytes >= 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(2)} MB`;
  if (bytes >= 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${bytes} B`;
}

/**
 * 版本更新对话框：启动时自动检测到新版本会弹出，也可以从顶栏手动检查。
 * - `initial` 为空表示手动打开，需要自行请求接口；
 * - 下载后可直接运行安装包或在资源管理器中定位。
 */
export function UpdateModal({ initial, onClose, onToast }: Props) {
  const [info, setInfo] = useState<UpdateInfo | null>(initial);
  const [checking, setChecking] = useState(!initial);
  const [error, setError] = useState("");
  const [downloading, setDownloading] = useState(false);
  const [downloaded, setDownloaded] = useState<UpdateDownload | null>(null);
  const [downloadError, setDownloadError] = useState("");
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const runCheck = useCallback(async () => {
    setChecking(true);
    setError("");
    try {
      const res = await api.updateCheck();
      if (mounted.current) setInfo(res);
    } catch (e) {
      if (mounted.current) setError(String(e));
    } finally {
      if (mounted.current) setChecking(false);
    }
  }, []);

  useEffect(() => {
    if (!initial) void runCheck();
  }, [initial, runCheck]);

  const download = async () => {
    if (!info) return;
    setDownloading(true);
    setDownloadError("");
    setDownloaded(null);
    try {
      const res = await api.updateDownload(info.latest);
      if (!mounted.current) return;
      setDownloaded(res);
      onToast(`安装包已下载（${formatSize(res.size)}）`, "ok");
    } catch (e) {
      if (mounted.current) setDownloadError(String(e));
    } finally {
      if (mounted.current) setDownloading(false);
    }
  };

  const reveal = async (path: string) => {
    try {
      await api.updateReveal(path);
    } catch (e) {
      setDownloadError(String(e));
    }
  };

  const runInstaller = async (path: string) => {
    try {
      await api.updateRunInstaller(path);
      onToast("安装程序已启动，请按向导完成安装", "ok");
    } catch (e) {
      setDownloadError(String(e));
    }
  };

  return (
    <div
      className="modal-backdrop"
      onClick={() => {
        if (!downloading) onClose();
      }}
    >
      <div className="update-modal" onClick={(e) => e.stopPropagation()}>
        <h2>软件更新</h2>

        {checking && <div className="update-status">正在检查更新…</div>}

        {!checking && error && (
          <>
            <div className="update-error">{error}</div>
            <div className="update-actions">
              <button className="ghost-btn" onClick={() => void runCheck()}>
                重试
              </button>
              <button className="ghost-btn" onClick={onClose}>
                关闭
              </button>
            </div>
          </>
        )}

        {!checking && !error && info && !info.available && (
          <>
            <div className="update-status">当前已是最新版本（{info.current}）。</div>
            <div className="update-actions">
              <button className="ghost-btn" onClick={() => void runCheck()}>
                重新检查
              </button>
              <button className="primary-btn" onClick={onClose}>
                好的
              </button>
            </div>
          </>
        )}

        {!checking && !error && info && info.available && (
          <>
            <div className="update-status">
              发现新版本 <b>{info.latest}</b>（当前版本 {info.current}），是否下载更新？
            </div>
            <div className="update-notes-title">更新内容</div>
            <pre className="update-notes">{info.notes.trim() || "（本次更新未提供说明）"}</pre>

            {downloadError && <div className="update-error">{downloadError}</div>}

            {downloaded ? (
              <>
                <div className="update-done">
                  安装包已下载到：<code>{downloaded.path}</code>
                  <div className="dim">
                    大小 {formatSize(downloaded.size)}。安装前建议保存当前工程并关闭本软件（安装程序会覆盖程序文件）。
                  </div>
                </div>
                <div className="update-actions">
                  <button
                    className="primary-btn"
                    onClick={() => void runInstaller(downloaded.path)}
                  >
                    运行安装包
                  </button>
                  <button
                    className="ghost-btn"
                    onClick={() => void reveal(downloaded.path)}
                  >
                    打开所在文件夹
                  </button>
                  <button className="ghost-btn" onClick={onClose}>
                    关闭
                  </button>
                </div>
              </>
            ) : (
              <div className="update-actions">
                <button
                  className="primary-btn"
                  disabled={downloading}
                  onClick={() => void download()}
                >
                  {downloading ? "正在下载安装包…" : "下载更新"}
                </button>
                <button
                  className="ghost-btn"
                  disabled={downloading}
                  onClick={onClose}
                >
                  暂不更新
                </button>
              </div>
            )}
          </>
        )}
      </div>
    </div>
  );
}
