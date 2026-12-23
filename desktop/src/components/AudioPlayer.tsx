import { useEffect, useState } from "react";
import { api } from "../api";

function base64ToBytes(b64: string): ArrayBuffer {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out.buffer;
}

function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(2)} MB`;
}

function formatTime(sec: number): string {
  if (!Number.isFinite(sec)) return "--:--";
  const m = Math.floor(sec / 60);
  const s = Math.floor(sec % 60);
  return `${m}:${s.toString().padStart(2, "0")}`;
}

/** 资源树里点开音乐文件时显示的播放器视图。 */
export function AudioPlayer({ rel }: { rel: string }) {
  const [url, setUrl] = useState<string | null>(null);
  const [size, setSize] = useState(0);
  const [mime, setMime] = useState("");
  const [duration, setDuration] = useState<number | null>(null);
  const [loop, setLoop] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    let cancelled = false;
    setUrl(null);
    setError("");
    setSize(0);
    setDuration(null);
    api
      .fileReadAsset(rel)
      .then((asset) => {
        if (cancelled) return;
        const blob = new Blob([base64ToBytes(asset.data)], { type: asset.mime });
        setMime(asset.mime);
        setSize(asset.size);
        setUrl(URL.createObjectURL(blob));
      })
      .catch((e) => {
        if (!cancelled) setError(String(e));
      });
    return () => {
      cancelled = true;
    };
  }, [rel]);

  useEffect(() => {
    if (!url) return;
    return () => URL.revokeObjectURL(url);
  }, [url]);

  const name = rel.split("/").pop() ?? rel;

  return (
    <div className="audio-view">
      <div className="audio-card">
        <div className="audio-head">
          <span className="audio-glyph">♪</span>
          <div className="audio-title">
            <div className="audio-name">{name}</div>
            <div className="audio-meta">
              {rel}
              {mime && ` · ${mime}`}
              {size > 0 && ` · ${formatBytes(size)}`}
              {duration != null && ` · ${formatTime(duration)}`}
            </div>
          </div>
        </div>
        {error ? (
          <div className="panel-error">加载失败：{error}</div>
        ) : url ? (
          <>
            <audio
              className="audio-el"
              src={url}
              controls
              loop={loop}
              onLoadedMetadata={(e) => setDuration(e.currentTarget.duration)}
            />
            <div className="audio-foot">
              <label className="audio-loop">
                <input
                  type="checkbox"
                  checked={loop}
                  onChange={(e) => setLoop(e.target.checked)}
                />
                循环试听
              </label>
              <span className="dim">
                音乐文件只读；音频不会占用源码编辑，切回源码标签即可看其它文件。
              </span>
            </div>
          </>
        ) : (
          <div className="dim audio-loading">正在加载音频…</div>
        )}
      </div>
    </div>
  );
}
