import { useEffect, useMemo, useState, type CSSProperties } from "react";
import { api } from "../api";
import { ThemeStage } from "./ThemeStage";
import {
  LAYOUTS,
  SCENES,
  THEME_ORDER,
  SceneKey,
  css,
  lerpFromBlack,
  lerpFromTransparent,
  parseColor,
  parseFields,
  themeAccess,
} from "./themeModel";

interface BgState {
  status: "none" | "loading" | "ok" | "missing";
  url?: string;
  resolved?: string;
  tried: string[];
}

/**
 * 按游戏 `ThemeManager.loadCustomThemeBackground` 的查找顺序找背景图：
 * 扩展根目录 → `Content/` →（容错）主题文件所在目录。
 */
function useBackgroundImage(rel: string, rawPath: string): BgState {
  const [state, setState] = useState<BgState>({ status: "none", tried: [] });

  useEffect(() => {
    const trimmed = rawPath.trim();
    if (!trimmed) {
      setState({ status: "none", tried: [] });
      return;
    }
    const norm = trimmed.replace(/\\/g, "/").replace(/^\.\//, "").replace(/^\/+/, "");
    const relNorm = rel.replace(/\\/g, "/");
    const relDir = relNorm.includes("/") ? relNorm.slice(0, relNorm.lastIndexOf("/")) : "";
    const candidates = Array.from(
      new Set([norm, `Content/${norm}`, relDir ? `${relDir}/${norm}` : ""].filter(Boolean)),
    );

    let cancelled = false;
    let objectUrl: string | null = null;
    setState({ status: "loading", tried: candidates });

    (async () => {
      for (const p of candidates) {
        try {
          const asset = await api.fileReadAsset(p);
          if (cancelled) return;
          const bin = atob(asset.data);
          const bytes = new Uint8Array(bin.length);
          for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
          const blob = new Blob([bytes.buffer], { type: asset.mime || "image/png" });
          objectUrl = URL.createObjectURL(blob);
          setState({ status: "ok", url: objectUrl, resolved: p, tried: candidates });
          return;
        } catch {
          // 尝试下一个候选路径
        }
      }
      if (!cancelled) setState({ status: "missing", tried: candidates });
    })();

    return () => {
      cancelled = true;
      if (objectUrl) URL.revokeObjectURL(objectUrl);
    };
  }, [rel, rawPath]);

  return state;
}

export function ThemePreview({ rel, text }: { rel: string; text: string }) {
  const { fields, root } = useMemo(() => parseFields(text), [text]);
  const a = useMemo(() => themeAccess(fields), [fields]);
  const [scene, setScene] = useState<SceneKey>("connected");
  const [boost, setBoost] = useState(false);

  const layoutName = fields.get("themeLayoutName")?.trim() ?? "";
  const layoutResolved = layoutName
    ? LAYOUTS[layoutName.toLowerCase()] ?? "HacknetPurple"
    : "HacknetBlue";
  const layoutNote = layoutName
    ? LAYOUTS[layoutName.toLowerCase()]
      ? `themeLayoutName="${layoutName}" → ${layoutResolved}`
      : `themeLayoutName="${layoutName}" 不认识 → 游戏回退 ${layoutResolved}`
    : "未写 themeLayoutName → 默认 HacknetBlue";

  const bgPath = fields.get("backgroundImagePath")?.trim() ?? "";
  const bgState = useBackgroundImage(rel, bgPath);
  const preserveScaling =
    (fields.get("UseAspectPreserveBackgroundScaling") ?? "false").trim().toLowerCase() === "true";
  const hasImage = bgState.status === "ok" && !!bgState.url;

  // 背景 fallback 与 ThemeManager.drawBackgroundImage 的 Custom 分支一致：
  // Lerp(Black, moduleColorBacking, 0.33) + Lerp(Transparent, moduleColorStrong, 0.2) 网格
  const backing = a.col("moduleColorBacking");
  const strong = a.col("moduleColorStrong");
  const fillFallback = css(lerpFromBlack(backing, 0.33));
  const gridColor = css(lerpFromTransparent(strong, 0.2));

  const stageStyle: CSSProperties = hasImage
    ? {
        backgroundColor: preserveScaling ? a.colorCss("BackgroundImageFillColor") : "#000",
        backgroundImage: `url("${bgState.url}")`,
        backgroundSize: preserveScaling ? "contain" : "100% 100%",
        backgroundPosition: "center",
        backgroundRepeat: "no-repeat",
      }
    : { backgroundColor: fillFallback };

  const scan = a.col("scanlinesColor");
  const scanStyle: CSSProperties = scan
    ? {
        backgroundImage: `repeating-linear-gradient(to bottom, ${css(scan)} 0px, ${css(scan)} 1px, transparent 1px, transparent 3px)`,
      }
    : {};

  let bgNote: string;
  if (!bgPath) {
    bgNote = "未设置 backgroundImagePath → 使用纯色 + 六边形网格背景";
  } else if (bgState.status === "loading") {
    bgNote = `正在加载背景图 ${bgPath}…`;
  } else if (bgState.status === "ok") {
    const normalized = bgPath.replace(/\\/g, "/").replace(/^\.\//, "").replace(/^\/+/, "");
    const gameExpected =
      bgState.resolved === normalized || bgState.resolved?.startsWith("Content/");
    bgNote = gameExpected
      ? `背景图已加载（${bgState.resolved}）· ${preserveScaling ? "保持比例（contain + 填充色）" : "拉伸铺满"}`
      : `背景图从 ${bgState.resolved} 找到（游戏不会在这个位置找，建议改为相对扩展根的路径）`;
  } else {
    bgNote = `背景图未找到（${bgPath}）→ 游戏里会回落为纯色 + 网格；尝试过：${bgState.tried.join(" / ")}`;
  }

  const present = THEME_ORDER.filter((k) => fields.has(k));
  const extra = [...fields.keys()].filter((k) => !THEME_ORDER.includes(k));
  const currentScene = SCENES.find((s) => s.key === scene) ?? SCENES[0];
  const usedFields = new Set(currentScene.used);

  return (
    <div className="theme-preview">
      <div className="theme-preview-head">
        <div>
          <div className="theme-preview-title">主题预览</div>
          <div className="dim theme-preview-sub">
            {rel} · {layoutNote} · 已写 {present.length} 个配色字段
            {extra.length > 0 && ` · ${extra.length} 个非标准字段`}
          </div>
        </div>
        <div className="dim theme-preview-note">
          框架按 Hacknet 真实绘制逻辑（Module.drawFrame / NetworkMap / DisplayModule）。
          颜色第 4 位是 0–255 alpha；色板中高亮的是当前场景用到的字段。
        </div>
      </div>

      <div className="theme-scene-tabs">
        <div className="theme-scene-buttons">
          {SCENES.map((s) => (
            <button
              key={s.key}
              className={`theme-scene-tab${s.key === scene ? " active" : ""}`}
              onClick={() => setScene(s.key)}
            >
              {s.label}
            </button>
          ))}
        </div>
        <label className="theme-boost-toggle" title="把 alpha 过低的文字抬到可读，仅预览用，不会写回文件">
          <input type="checkbox" checked={boost} onChange={(e) => setBoost(e.target.checked)} />
          增强半透明文字
        </label>
      </div>
      <div className="dim theme-scene-hint">
        当前场景字段：{currentScene.used.join(" · ")}
      </div>

      <div
        className={`theme-bg-note${bgState.status === "missing" || (bgState.status === "ok" && !hasImage) ? " warn" : ""}`}
      >
        {bgNote}
      </div>

      <div className="theme-stage" style={stageStyle}>
        {!hasImage && (
          <div
            className="theme-hexgrid"
            style={{
              backgroundImage: `linear-gradient(${gridColor} 1px, transparent 1px), linear-gradient(90deg, ${gridColor} 1px, transparent 1px)`,
            }}
          />
        )}
        {root && root !== "CustomTheme" && (
          <div className="theme-root-warn">
            根元素是 &lt;{root}&gt;，游戏按字段名反序列化，根名不影响配色但建议用 &lt;CustomTheme&gt;。
          </div>
        )}

        <ThemeStage a={a} scene={scene} boost={boost} />

        <div className="theme-scanlines" style={scanStyle} />
      </div>

      <div className="theme-palette">
        {THEME_ORDER.map((key) => {
          const value = a.raw(key);
          const parsed = parseColor(value);
          const used = usedFields.has(key);
          const badge = (
            <>
              {!fields.has(key) && <span className="theme-swatch-badge">默认</span>}
              {used && <span className="theme-swatch-badge scene">场景</span>}
            </>
          );
          if (!parsed) {
            return (
              <div key={key} className={`theme-swatch text-only${used ? " in-scene" : ""}`}>
                <div className="theme-swatch-name">{key}</div>
                <div className="theme-swatch-value">
                  {value || "—"}
                  {badge}
                </div>
              </div>
            );
          }
          return (
            <div
              key={key}
              className={`theme-swatch${used ? " in-scene" : ""}`}
              title={`${key} = ${value}`}
            >
              <span className="theme-swatch-chip" style={{ background: css(parsed) }} />
              <div className="theme-swatch-body">
                <div className="theme-swatch-name">{key}</div>
                <div className="theme-swatch-value">
                  {value}
                  {badge}
                </div>
              </div>
            </div>
          );
        })}
        {extra.map((key) => (
          <div key={key} className="theme-swatch" title={`${key} = ${fields.get(key)}`}>
            <span
              className="theme-swatch-chip"
              style={{ background: css(parseColor(fields.get(key))) }}
            />
            <div className="theme-swatch-body">
              <div className="theme-swatch-name">{key}</div>
              <div className="theme-swatch-value">{fields.get(key)}</div>
            </div>
          </div>
        ))}
      </div>
    </div>
  );
}
