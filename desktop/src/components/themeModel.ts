/**
 * Hacknet `CustomTheme` 的字段、默认值与颜色解析。
 * 默认值/语义来自反编译源码 `Hacknet/CustomTheme.cs` 与 `ThemeManager.cs`。
 */

export const THEME_ORDER = [
  "themeLayoutName",
  "backgroundImagePath",
  "BackgroundImageFillColor",
  "UseAspectPreserveBackgroundScaling",
  "moduleColorSolidDefault",
  "moduleColorStrong",
  "moduleColorBacking",
  "exeModuleTopBar",
  "exeModuleTitleText",
  "outlineColor",
  "darkBackgroundColor",
  "indentBackgroundColor",
  "netmapToolTipColor",
  "netmapToolTipBackground",
  "thisComputerNode",
  "connectedNodeHighlight",
  "unlockedColor",
  "lockedColor",
  "brightLockedColor",
  "brightUnlockedColor",
  "scanlinesColor",
  "terminalTextColor",
  "defaultHighlightColor",
  "defaultTopBarColor",
  "subtleTextColor",
  "lightGray",
  "semiTransText",
  "superLightWhite",
  "topBarTextColor",
  "topBarIconsColor",
  "warningColor",
  "shellColor",
  "shellButtonColor",
  "AFX_KeyboardMiddle",
  "AFX_KeyboardOuter",
  "AFX_WordLogo",
  "AFX_Other",
];

export const DEFAULTS: Record<string, string> = {
  BackgroundImageFillColor: "0,0,0",
  moduleColorSolidDefault: "50,59,90,255",
  moduleColorStrong: "14,28,40,80",
  moduleColorBacking: "5,6,7,10",
  exeModuleTopBar: "130,65,27,80",
  exeModuleTitleText: "155,85,37,0",
  outlineColor: "68,68,68",
  darkBackgroundColor: "8,8,8",
  indentBackgroundColor: "12,12,12",
  netmapToolTipColor: "213,245,255,0",
  netmapToolTipBackground: "0,0,0,70",
  thisComputerNode: "95,220,83",
  connectedNodeHighlight: "222,0,0,195",
  unlockedColor: "39,65,36",
  lockedColor: "65,16,16,200",
  brightLockedColor: "160,0,0",
  brightUnlockedColor: "0,160,0",
  scanlinesColor: "255,255,255,15",
  terminalTextColor: "213,245,255",
  defaultHighlightColor: "0,139,199,255",
  defaultTopBarColor: "130,65,27,255",
  subtleTextColor: "90,90,90",
  lightGray: "180,180,180",
  semiTransText: "120,120,120,0",
  superLightWhite: "2,2,2,30",
  topBarTextColor: "126,126,126,100",
  topBarIconsColor: "255,255,255",
  warningColor: "255,0,0",
  shellColor: "222,201,24",
  shellButtonColor: "105,167,188",
  AFX_KeyboardMiddle: "0,120,255",
  AFX_KeyboardOuter: "255,150,0",
  AFX_WordLogo: "0,120,255",
  AFX_Other: "0,100,255",
};

/** `CustomTheme.GetThemeForLayout()` 的映射。 */
export const LAYOUTS: Record<string, string> = {
  blue: "HacknetBlue",
  green: "HackerGreen",
  greencompact: "GreenCompact",
  white: "HacknetWhite",
  csec: "HacknetWhite",
  mint: "HacknetMint",
  teal: "HacknetMint",
  colamaeleon: "Colamaeleon",
  cola: "Colamaeleon",
  riptide: "Riptide",
  riptide2: "Riptide2",
};

export interface Rgba {
  r: number;
  g: number;
  /** 0–255 */
  b: number;
  a: number;
}

export type ThemeFields = Map<string, string>;

export function parseFields(text: string): { fields: ThemeFields; root: string | null } {
  const fields: ThemeFields = new Map();
  const rootMatch = text.match(/<\s*([A-Za-z_][\w.:-]*)/);
  const root = rootMatch ? rootMatch[1] : null;
  const re = /<([A-Za-z_][\w.:-]*)(?:\s[^>]*)?>([^<]*)<\/\1\s*>/g;
  for (const m of text.matchAll(re)) {
    const key = m[1];
    const value = m[2].trim();
    if (key === root) continue;
    if (!fields.has(key)) fields.set(key, value);
  }
  return { fields, root };
}

function clampByte(n: number): number {
  if (!Number.isFinite(n)) return 0;
  return Math.max(0, Math.min(255, Math.round(n)));
}

/** 游戏写法 `R,G,B` / `R,G,B,A`（0–255），兼容 `#RRGGBB[AA]`。 */
export function parseColor(raw: string | undefined | null): Rgba | null {
  if (!raw) return null;
  const s = raw.trim();
  if (s.startsWith("#")) {
    const hex = s.slice(1);
    const hx = (h: string) => parseInt(h, 16);
    if (hex.length === 3 || hex.length === 4) {
      const [r, g, b, a] = hex.split("").map(hx);
      return { r: r * 17, g: g * 17, b: b * 17, a: a != null ? a * 17 : 255 };
    }
    if (hex.length === 6 || hex.length === 8) {
      return {
        r: hx(hex.slice(0, 2)),
        g: hx(hex.slice(2, 4)),
        b: hx(hex.slice(4, 6)),
        a: hex.length === 8 ? hx(hex.slice(6, 8)) : 255,
      };
    }
    return null;
  }
  const parts = s
    .split(/[\s,;/]+/)
    .filter((p) => p.length > 0)
    .map(Number);
  if (parts.length < 3 || parts.slice(0, 4).some((n) => !Number.isFinite(n))) return null;
  return {
    r: clampByte(parts[0]),
    g: clampByte(parts[1]),
    b: clampByte(parts[2]),
    a: parts.length > 3 ? clampByte(parts[3]) : 255,
  };
}

export function css(c: Rgba | null, minAlpha = 0): string {
  if (!c) return "transparent";
  const a = Math.max(c.a / 255, minAlpha);
  return `rgba(${c.r}, ${c.g}, ${c.b}, ${a.toFixed(3)})`;
}

/** XNA `Color * f`（RGB 与 alpha 同时缩放）。 */
export function scaleColor(c: Rgba, f: number): Rgba {
  return {
    r: clampByte(c.r * f),
    g: clampByte(c.g * f),
    b: clampByte(c.b * f),
    a: clampByte(c.a * f),
  };
}

export function mixColor(a: Rgba, b: Rgba, t: number): Rgba {
  return {
    r: clampByte(a.r + (b.r - a.r) * t),
    g: clampByte(a.g + (b.g - a.g) * t),
    b: clampByte(a.b + (b.b - a.b) * t),
    a: clampByte(a.a + (b.a - a.a) * t),
  };
}

export const BLACK: Rgba = { r: 0, g: 0, b: 0, a: 255 };
export const WHITE: Rgba = { r: 255, g: 255, b: 255, a: 255 };
export const RED: Rgba = { r: 255, g: 0, b: 0, a: 255 };

/** 近似 XNA `Color.Lerp(Color.Black, c, t)`（最终画在黑底上，只取 RGB）。 */
export function lerpFromBlack(c: Rgba, t: number): Rgba {
  return { r: c.r * t, g: c.g * t, b: c.b * t, a: 255 };
}

/** 近似 XNA `Color.Lerp(Color.Transparent, c, t)`。 */
export function lerpFromTransparent(c: Rgba, t: number): Rgba {
  return { r: c.r * t, g: c.g * t, b: c.b * t, a: c.a * t };
}

export interface ThemeAccess {
  raw: (key: string) => string;
  col: (key: string) => Rgba;
  colorCss: (key: string, minAlpha?: number) => string;
  /** 文字颜色：`boost` 打开时把过低 alpha 抬到可读。 */
  text: (key: string, boost: boolean) => string;
}

export function themeAccess(fields: ThemeFields): ThemeAccess {
  const raw = (key: string) => fields.get(key) ?? DEFAULTS[key] ?? "";
  const col = (key: string): Rgba => parseColor(raw(key)) ?? { r: 0, g: 0, b: 0, a: 0 };
  return {
    raw,
    col,
    colorCss: (key, minAlpha = 0) => css(col(key), minAlpha),
    text: (key, boost) => css(col(key), boost ? 0.55 : 0),
  };
}

export type SceneKey = "connected" | "probe" | "cracking" | "denied";

export interface SceneSpec {
  key: SceneKey;
  label: string;
  /** 这个场景用到的主题字段（用于高亮色板）。 */
  used: string[];
  terminal: string[];
}

export const SCENES: SceneSpec[] = [
  {
    key: "connected",
    label: "已连接主机",
    used: [
      "defaultHighlightColor",
      "subtleTextColor",
      "lockedColor",
      "moduleColorBacking",
      "moduleColorStrong",
      "moduleColorSolidDefault",
      "outlineColor",
    ],
    terminal: ["~ > connect 45.219.128.242", "Connected to 终端服务器"],
  },
  {
    key: "probe",
    label: "探测 · 端口",
    used: [
      "unlockedColor",
      "lockedColor",
      "topBarColor",
      "shellColor",
      "defaultHighlightColor",
      "moduleColorSolidDefault",
    ],
    terminal: ["~ > probe", "Open ports listed in Display"],
  },
  {
    key: "cracking",
    label: "破解 · 追踪",
    used: [
      "exeModuleTopBar",
      "exeModuleTitleText",
      "lockedColor",
      "brightLockedColor",
      "brightUnlockedColor",
      "unlockedColor",
      "warningColor",
      "subtleTextColor",
      "defaultHighlightColor",
    ],
    terminal: ["~ > sshcrack", "Tracing connection... run tracekill!"],
  },
  {
    key: "denied",
    label: "被拒绝 · 失败",
    used: [
      "lockedColor",
      "brightLockedColor",
      "brightUnlockedColor",
      "subtleTextColor",
      "indentBackgroundColor",
      "terminalTextColor",
    ],
    terminal: ["~ > login", "ACCESS DENIED", "~ >"],
  },
];
