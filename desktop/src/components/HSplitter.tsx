import { useEffect, useRef } from "react";

interface Props {
  /** 上方面板当前高度（px）。 */
  value: number;
  min: number;
  /** 最大高度；传函数时在拖动瞬间求值（容器高度随窗口变化）。 */
  max: number | (() => number);
  onChange: (value: number) => void;
  /** 双击恢复默认高度。 */
  onReset?: () => void;
  title?: string;
}

/**
 * 上下两个面板之间的横向分隔条（VS Code 式：拖动改高度，双击复原）。
 * 只负责拖动计算，高度由调用方保存（便于持久化）。
 */
export function HSplitter({ value, min, max, onChange, onReset, title }: Props) {
  const dragRef = useRef<{ startY: number; start: number } | null>(null);
  const latest = useRef({ min, max, onChange });
  latest.current = { min, max, onChange };

  useEffect(() => {
    const onMove = (e: MouseEvent) => {
      const drag = dragRef.current;
      if (!drag) return;
      const { min: lo, max, onChange: set } = latest.current;
      const hi = typeof max === "function" ? max() : max;
      set(Math.max(lo, Math.min(hi, drag.start + e.clientY - drag.startY)));
    };
    const onUp = () => {
      if (!dragRef.current) return;
      dragRef.current = null;
      document.body.classList.remove("hsplit-resizing");
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
    return () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
  }, []);

  return (
    <div
      className="h-splitter"
      role="separator"
      aria-orientation="horizontal"
      title={title ?? "拖动调整上下两块区域的高度，双击恢复默认"}
      onMouseDown={(e) => {
        e.preventDefault();
        dragRef.current = { startY: e.clientY, start: value };
        document.body.classList.add("hsplit-resizing");
      }}
      onDoubleClick={onReset}
    />
  );
}
