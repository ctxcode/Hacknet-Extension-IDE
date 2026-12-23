import { useEffect, useLayoutEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";

/** 0–255 的 RGBA；`a === 255` 时等价于不透明。 */
export interface Rgba {
  r: number;
  g: number;
  b: number;
  a: number;
}

interface Hsv {
  h: number;
  s: number;
  v: number;
}

export function rgbToHsv(r: number, g: number, b: number): Hsv {
  const rn = r / 255;
  const gn = g / 255;
  const bn = b / 255;
  const max = Math.max(rn, gn, bn);
  const min = Math.min(rn, gn, bn);
  const d = max - min;
  let h = 0;
  if (d !== 0) {
    if (max === rn) h = ((gn - bn) / d) % 6;
    else if (max === gn) h = (bn - rn) / d + 2;
    else h = (rn - gn) / d + 4;
    h *= 60;
    if (h < 0) h += 360;
  }
  return { h, s: max === 0 ? 0 : d / max, v: max };
}

export function hsvToRgb(h: number, s: number, v: number): { r: number; g: number; b: number } {
  const c = v * s;
  const hh = (((h % 360) + 360) % 360) / 60;
  const x = c * (1 - Math.abs((hh % 2) - 1));
  let rn = 0;
  let gn = 0;
  let bn = 0;
  if (hh < 1) [rn, gn, bn] = [c, x, 0];
  else if (hh < 2) [rn, gn, bn] = [x, c, 0];
  else if (hh < 3) [rn, gn, bn] = [0, c, x];
  else if (hh < 4) [rn, gn, bn] = [0, x, c];
  else if (hh < 5) [rn, gn, bn] = [x, 0, c];
  else [rn, gn, bn] = [c, 0, x];
  const m = v - c;
  const to = (n: number) => Math.max(0, Math.min(255, Math.round((n + m) * 255)));
  return { r: to(rn), g: to(gn), b: to(bn) };
}

function clampByte(n: number): number {
  if (!Number.isFinite(n)) return 0;
  return Math.max(0, Math.min(255, Math.round(n)));
}

function clamp01(n: number): number {
  return Math.max(0, Math.min(1, n));
}

function hex2(n: number): string {
  return clampByte(n).toString(16).padStart(2, "0");
}

function cssRgba(c: Rgba): string {
  return `rgba(${c.r}, ${c.g}, ${c.b}, ${(c.a / 255).toFixed(3)})`;
}

function formatValue(c: Rgba, hex: boolean, hasAlpha: boolean): string {
  if (hex) {
    const base = `#${hex2(c.r)}${hex2(c.g)}${hex2(c.b)}`;
    return hasAlpha ? base + hex2(c.a) : base;
  }
  const base = `${clampByte(c.r)},${clampByte(c.g)},${clampByte(c.b)}`;
  return hasAlpha ? `${base},${clampByte(c.a)}` : base;
}

interface Props {
  /** 色块在视口中的位置（left / bottom）。 */
  anchor: { x: number; y: number };
  value: Rgba;
  /** 原值是否为 4 段（带 alpha）：决定是否显示 A 输入。 */
  hasAlpha: boolean;
  /** 原值是否是 `#RRGGBB` 风格。 */
  hex: boolean;
  onChange: (next: Rgba) => void;
  onClose: () => void;
}

/**
 * VS Code 风格取色板：SV 方块 + 色相条 + RGBA 输入。
 * 每次调整都立刻回调 `onChange`，由编辑器实时写回源码文本。
 */
export function ColorPicker({ anchor, value, hasAlpha, hex, onChange, onClose }: Props) {
  const panelRef = useRef<HTMLDivElement | null>(null);
  const svRef = useRef<HTMLDivElement | null>(null);
  const hueRef = useRef<HTMLDivElement | null>(null);

  const [rgba, setRgba] = useState<Rgba>(() => ({
    r: clampByte(value.r),
    g: clampByte(value.g),
    b: clampByte(value.b),
    a: clampByte(value.a),
  }));
  const [hsv, setHsv] = useState<Hsv>(() => rgbToHsv(value.r, value.g, value.b));

  const latest = useRef({ rgba, hsv });
  latest.current = { rgba, hsv };

  const emit = (next: Rgba) => {
    const clean: Rgba = {
      r: clampByte(next.r),
      g: clampByte(next.g),
      b: clampByte(next.b),
      a: hasAlpha ? clampByte(next.a) : 255,
    };
    setRgba(clean);
    latest.current.rgba = clean;
    onChange(clean);
  };

  const setFromRgb = (rgb: { r: number; g: number; b: number }) => {
    const prev = latest.current;
    const nh = rgbToHsv(rgb.r, rgb.g, rgb.b);
    const nextHsv = { ...nh, h: nh.s === 0 ? prev.hsv.h : nh.h };
    setHsv(nextHsv);
    latest.current.hsv = nextHsv;
    emit({ ...prev.rgba, ...rgb });
  };

  const applySv = (clientX: number, clientY: number) => {
    const el = svRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const s = clamp01((clientX - rect.left) / rect.width);
    const v = 1 - clamp01((clientY - rect.top) / rect.height);
    const prev = latest.current;
    const nextHsv: Hsv = { h: prev.hsv.h, s, v };
    setHsv(nextHsv);
    latest.current.hsv = nextHsv;
    emit({ ...prev.rgba, ...hsvToRgb(nextHsv.h, s, v) });
  };

  const applyHue = (clientX: number) => {
    const el = hueRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const h = clamp01((clientX - rect.left) / rect.width) * 359.999;
    const prev = latest.current;
    const nextHsv: Hsv = { ...prev.hsv, h };
    setHsv(nextHsv);
    latest.current.hsv = nextHsv;
    emit({ ...prev.rgba, ...hsvToRgb(h, prev.hsv.s, prev.hsv.v) });
  };

  const beginDrag = (kind: "sv" | "hue", e: ReactPointerEvent) => {
    e.preventDefault();
    e.stopPropagation();
    const apply = (ev: { clientX: number; clientY: number }) => {
      if (kind === "sv") applySv(ev.clientX, ev.clientY);
      else applyHue(ev.clientX);
    };
    apply(e);
    const move = (ev: PointerEvent) => apply(ev);
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
  };

  // 点击面板外 / 按 Esc 关闭
  useEffect(() => {
    const onDown = (e: MouseEvent) => {
      if (panelRef.current && !panelRef.current.contains(e.target as Node)) onClose();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      }
    };
    document.addEventListener("mousedown", onDown, true);
    document.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("mousedown", onDown, true);
      document.removeEventListener("keydown", onKey, true);
    };
  }, [onClose]);

  // 定位：优先显示在色块下方，空间不够时翻到上方，并保证不出视口。
  const [pos, setPos] = useState<{ left: number; top: number }>(() => ({
    left: Math.max(8, Math.min(anchor.x, window.innerWidth - 260)),
    top: anchor.y + 6,
  }));
  useLayoutEffect(() => {
    const el = panelRef.current;
    if (!el) return;
    const w = el.offsetWidth;
    const h = el.offsetHeight;
    let left = anchor.x;
    let top = anchor.y + 6;
    if (left + w > window.innerWidth - 8) left = window.innerWidth - w - 8;
    left = Math.max(8, left);
    if (top + h > window.innerHeight - 8) top = Math.max(8, anchor.y - h - 28);
    setPos({ left, top });
  }, [anchor.x, anchor.y]);

  const origCss = cssRgba(value);
  const newCss = cssRgba(rgba);
  const previewText = formatValue(rgba, hex, hasAlpha);

  const setChannel = (ch: "r" | "g" | "b" | "a", raw: string) => {
    const n = clampByte(Number(raw));
    if (ch === "a") {
      emit({ ...latest.current.rgba, a: n });
    } else {
      setFromRgb({ ...latest.current.rgba, [ch]: n });
    }
  };

  return (
    <div
      className="color-picker"
      ref={panelRef}
      style={{ left: pos.left, top: pos.top }}
      onMouseDown={(e) => e.stopPropagation()}
    >
      <div className="cp-preview">
        <span className="cp-prev cp-prev-old" style={{ backgroundColor: origCss }} title="原颜色" />
        <span className="cp-prev cp-prev-new" style={{ backgroundColor: newCss }} title="新颜色" />
      </div>

      <div
        className="cp-sv"
        ref={svRef}
        style={{ backgroundColor: `hsl(${hsv.h.toFixed(1)}, 100%, 50%)` }}
        onPointerDown={(e) => beginDrag("sv", e)}
      >
        <div className="cp-sv-white" />
        <div className="cp-sv-black" />
        <div
          className="cp-sv-thumb"
          style={{ left: `${hsv.s * 100}%`, top: `${(1 - hsv.v) * 100}%`, backgroundColor: newCss }}
        />
      </div>

      <div className="cp-hue" ref={hueRef} onPointerDown={(e) => beginDrag("hue", e)}>
        <div className="cp-hue-thumb" style={{ left: `${(hsv.h / 360) * 100}%` }} />
      </div>

      <div className="cp-inputs">
        <label>
          <span>R</span>
          <input
            type="number"
            min={0}
            max={255}
            value={Math.round(rgba.r)}
            onChange={(e) => setChannel("r", e.target.value)}
          />
        </label>
        <label>
          <span>G</span>
          <input
            type="number"
            min={0}
            max={255}
            value={Math.round(rgba.g)}
            onChange={(e) => setChannel("g", e.target.value)}
          />
        </label>
        <label>
          <span>B</span>
          <input
            type="number"
            min={0}
            max={255}
            value={Math.round(rgba.b)}
            onChange={(e) => setChannel("b", e.target.value)}
          />
        </label>
        {hasAlpha && (
          <label>
            <span>A</span>
            <input
              type="number"
              min={0}
              max={255}
              value={Math.round(rgba.a)}
              onChange={(e) => setChannel("a", e.target.value)}
            />
          </label>
        )}
      </div>

      <div className="cp-foot">
        <span className="cp-format">{hex ? "HEX" : hasAlpha ? "R,G,B,A" : "R,G,B"} · 0–255</span>
        <code className="cp-value">{previewText}</code>
      </div>
    </div>
  );
}
