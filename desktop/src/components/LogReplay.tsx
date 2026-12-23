import { useEffect, useMemo, useRef, useState } from "react";

interface Props {
  name: string;
  content: string;
  /** 日志里出现 `路径:行号` 时，点击可直接跳到编辑器对应位置。 */
  onOpenLocation?: (rel: string, line: number) => void;
}

const ERROR_RE = /error|exception|failed|fatal|unhandled/i;
/** 匹配 `Nodes/X.xml:12`、`Scripts/a.txt:3` 这类位置引用。 */
const LOC_RE = /([A-Za-z0-9_.\-/\\]+\.(?:xml|txt|hs|cs)):(\d+)/;

interface LineInfo {
  no: number;
  text: string;
  isError: boolean;
}

/** 启动日志回放：逐处跳到疑似错误行，支持过滤、自动播放与跳转源码位置。 */
export function LogReplay({ name, content, onOpenLocation }: Props) {
  const lines = useMemo<LineInfo[]>(() => {
    const raw = content.replace(/\r\n/g, "\n").split("\n");
    if (raw.length && raw[raw.length - 1] === "") raw.pop();
    return raw.map((text, i) => ({ no: i + 1, text, isError: ERROR_RE.test(text) }));
  }, [content]);
  const errorIdx = useMemo(
    () => lines.map((l, i) => (l.isError ? i : -1)).filter((i) => i >= 0),
    [lines],
  );
  const nav = useMemo(
    () => (errorIdx.length > 0 ? errorIdx : lines.map((_, i) => i)),
    [errorIdx, lines],
  );
  const [onlyErrors, setOnlyErrors] = useState(errorIdx.length > 0);
  const [query, setQuery] = useState("");
  const [cur, setCur] = useState<number | null>(null);
  const [playing, setPlaying] = useState(false);
  const rowRefs = useRef<Record<number, HTMLDivElement | null>>({});

  // 切换日志文件时重置回放状态
  useEffect(() => {
    setCur(null);
    setPlaying(false);
    setQuery("");
    setOnlyErrors(errorIdx.length > 0);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [name]);

  useEffect(() => {
    if (!playing) return;
    const pos = cur === null ? -1 : nav.indexOf(cur);
    if (pos + 1 >= nav.length) {
      setPlaying(false);
      return;
    }
    const timer = window.setTimeout(() => setCur(nav[pos + 1]), 650);
    return () => window.clearTimeout(timer);
  }, [playing, cur, nav]);

  useEffect(() => {
    if (cur === null) return;
    rowRefs.current[cur]?.scrollIntoView({ block: "nearest" });
  }, [cur]);

  const pos = cur === null ? -1 : nav.indexOf(cur);
  const step = (dir: 1 | -1) => {
    if (!nav.length) return;
    const base = cur === null ? (dir > 0 ? -1 : 0) : pos;
    const next = Math.max(0, Math.min(nav.length - 1, base + dir));
    setCur(nav[next]);
  };
  const q = query.trim().toLowerCase();
  const visible = lines.filter((l) => {
    if (onlyErrors && !l.isError && l.no - 1 !== cur) return false;
    if (q && !l.text.toLowerCase().includes(q)) return false;
    return true;
  });
  const curLine = cur !== null ? lines[cur] : null;
  const curLoc = curLine ? curLine.text.match(LOC_RE) : null;

  return (
    <div className="log-replay">
      <div className="log-replay-bar">
        <b>{name}</b>
        <span className="dim small">
          共 {lines.length} 行 · 疑似错误 {errorIdx.length} 处
        </span>
        <span className="spacer" />
        <button
          className="mini-btn"
          onClick={() => void navigator.clipboard?.writeText(content)}
        >
          复制全部
        </button>
      </div>
      <div className="log-replay-bar">
        <label className="check">
          <input
            type="checkbox"
            checked={onlyErrors}
            onChange={(e) => setOnlyErrors(e.target.checked)}
          />
          只看错误行
        </label>
        <input
          className="inline-input log-search"
          spellCheck={false}
          placeholder="过滤日志内容…"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <button className="mini-btn" disabled={!nav.length} onClick={() => setCur(nav[0])}>⏮</button>
        <button className="mini-btn" disabled={!nav.length} onClick={() => step(-1)}>◀ 上一处</button>
        <button className="mini-btn" disabled={!nav.length} onClick={() => step(1)}>下一处 ▶</button>
        <button
          className="mini-btn"
          disabled={!nav.length}
          onClick={() => {
            if (playing) {
              setPlaying(false);
              return;
            }
            if (cur === null || pos + 1 >= nav.length) setCur(nav[0]);
            setPlaying(true);
          }}
        >
          {playing ? "⏸ 暂停" : "▶ 自动回放"}
        </button>
        <span className="dim small">
          {nav.length
            ? pos >= 0
              ? `第 ${pos + 1} / ${nav.length} 处`
              : `共 ${nav.length} 处可回放`
            : "没有可回放的行"}
        </span>
      </div>
      {curLine && (
        <div className={`log-current${curLine.isError ? " is-error" : ""}`}>
          <div className="log-current-head">
            <span>第 {curLine.no} 行</span>
            {curLine.isError && <span className="badge-code err">疑似错误</span>}
            {curLoc && onOpenLocation && (
              <button
                className="mini-btn"
                onClick={() => onOpenLocation(curLoc[1].replace(/\\/g, "/"), Number(curLoc[2]))}
              >
                打开 {curLoc[1]}:{curLoc[2]}
              </button>
            )}
          </div>
          <pre>{curLine.text || "（空行）"}</pre>
        </div>
      )}
      <div className="log-lines">
        {visible.length === 0 && <div className="dim small">没有匹配的日志行</div>}
        {visible.map((l) => {
          const idx = l.no - 1;
          const m = l.text.match(LOC_RE);
          return (
            <div
              key={l.no}
              ref={(el) => {
                rowRefs.current[idx] = el;
              }}
              className={`log-line${l.isError ? " is-error" : ""}${cur === idx ? " current" : ""}`}
            >
              <span className="log-no">{l.no}</span>
              <span className="log-text">{l.text || " "}</span>
              {m && onOpenLocation && (
                <button
                  className="mini-btn log-loc"
                  title="在编辑器中打开这个位置"
                  onClick={() => onOpenLocation(m[1].replace(/\\/g, "/"), Number(m[2]))}
                >
                  {m[1].split(/[\\/]/).pop()}:{m[2]}
                </button>
              )}
            </div>
          );
        })}
      </div>
    </div>
  );
}
