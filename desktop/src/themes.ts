/**
 * 界面主题：只覆盖 CSS 变量，编辑器与所有面板随之换色。
 * 主题 id 存在 localStorage（`hnx.uiTheme`），与工程无关。
 *
 * 设计原则：低饱和、去发光、靠层级和留白区分信息；每个主题只换一套克制的配色。
 */

export interface UiTheme {
  id: string;
  name: string;
  hint: string;
  /** 仅用于设置面板里的小圆点色块（不受当前主题影响）。 */
  swatch: string;
  vars: Record<string, string>;
}

/** 被主题接管的 CSS 变量（切换时先清空，避免上一套残留）。 */
export const MANAGED_VARS = [
  "--bg-0",
  "--bg-1",
  "--bg-2",
  "--bg-3",
  "--bg-editor",
  "--bg-panel",
  "--bg-input",
  "--bg-overlay",
  "--line",
  "--line-strong",
  "--text",
  "--text-strong",
  "--text-soft",
  "--text-dim",
  "--text-faint",
  "--accent",
  "--accent-hover",
  "--accent-soft",
  "--accent-softer",
  "--accent-line",
  "--accent-text",
  "--on-accent",
  "--cyan",
  "--amber",
  "--amber-soft",
  "--amber-text",
  "--red",
  "--red-soft",
  "--red-text",
  "--purple",
  "--selection",
  "--scroll-thumb",
  "--scroll-thumb-hover",
  "--syn-tag",
  "--syn-attr",
  "--syn-string",
  "--syn-comment",
  "--syn-punct",
  "--syn-text",
  "--syn-invalid",
  "--lens-text",
  "--lens-tag",
] as const;

export const UI_THEMES: UiTheme[] = [
  {
    id: "graphite",
    name: "石墨（默认）",
    hint: "中性灰 + 青灰蓝",
    swatch: "#6ea8c9",
    vars: {},
  },
  {
    id: "teal",
    name: "墨青",
    hint: "深青低调版",
    swatch: "#5ba899",
    vars: {
      "--bg-0": "#0f1416",
      "--bg-1": "#131a1c",
      "--bg-2": "#182124",
      "--bg-3": "#202a2e",
      "--bg-editor": "#101618",
      "--bg-panel": "#121a1c",
      "--bg-input": "#0d1214",
      "--bg-overlay": "rgba(14, 21, 23, 0.96)",
      "--line": "rgba(148, 200, 190, 0.11)",
      "--line-strong": "rgba(148, 200, 190, 0.24)",
      "--text": "#d3dedb",
      "--text-strong": "#edf4f2",
      "--text-soft": "#b7c7c3",
      "--text-dim": "#859898",
      "--text-faint": "#5c6f72",
      "--accent": "#5ba899",
      "--accent-hover": "#71baab",
      "--accent-soft": "rgba(91, 168, 153, 0.14)",
      "--accent-softer": "rgba(91, 168, 153, 0.07)",
      "--accent-line": "rgba(91, 168, 153, 0.38)",
      "--accent-text": "#9fd2c6",
      "--on-accent": "#071613",
      "--cyan": "#84c0b2",
      "--amber": "#d6a345",
      "--amber-soft": "rgba(214, 163, 69, 0.12)",
      "--amber-text": "#e6c684",
      "--red": "#dd7070",
      "--red-soft": "rgba(221, 112, 112, 0.12)",
      "--red-text": "#eda6a6",
      "--purple": "#9c90c6",
      "--selection": "rgba(91, 168, 153, 0.28)",
      "--scroll-thumb": "rgba(180, 220, 212, 0.13)",
      "--scroll-thumb-hover": "rgba(180, 220, 212, 0.24)",
      "--syn-tag": "#7fbdb2",
      "--syn-attr": "#c9a86a",
      "--syn-string": "#9fbb85",
      "--syn-comment": "#5f7377",
      "--syn-punct": "#7a8f92",
      "--syn-text": "#bccdc9",
      "--syn-invalid": "#e08a8a",
      "--lens-text": "#6d8285",
      "--lens-tag": "#819a9d",
    },
  },
  {
    id: "warm",
    name: "暖灰",
    hint: "暖褐灰 + 黄铜色",
    swatch: "#c0925a",
    vars: {
      "--bg-0": "#14120f",
      "--bg-1": "#1a1713",
      "--bg-2": "#211d18",
      "--bg-3": "#2a251e",
      "--bg-editor": "#161310",
      "--bg-panel": "#181511",
      "--bg-input": "#100e0b",
      "--bg-overlay": "rgba(20, 18, 15, 0.96)",
      "--line": "rgba(230, 215, 195, 0.10)",
      "--line-strong": "rgba(230, 215, 195, 0.21)",
      "--text": "#ddd5ca",
      "--text-strong": "#f3eee6",
      "--text-soft": "#c4bbaf",
      "--text-dim": "#948b7e",
      "--text-faint": "#6a6257",
      "--accent": "#c0925a",
      "--accent-hover": "#d2a56d",
      "--accent-soft": "rgba(192, 146, 90, 0.15)",
      "--accent-softer": "rgba(192, 146, 90, 0.07)",
      "--accent-line": "rgba(192, 146, 90, 0.38)",
      "--accent-text": "#e3c294",
      "--on-accent": "#1a1208",
      "--cyan": "#cfa367",
      "--amber": "#d6a345",
      "--amber-soft": "rgba(214, 163, 69, 0.12)",
      "--amber-text": "#e6c684",
      "--red": "#dd7070",
      "--red-soft": "rgba(221, 112, 112, 0.12)",
      "--red-text": "#eda6a6",
      "--purple": "#a895b8",
      "--selection": "rgba(192, 146, 90, 0.28)",
      "--scroll-thumb": "rgba(230, 215, 195, 0.14)",
      "--scroll-thumb-hover": "rgba(230, 215, 195, 0.25)",
      "--syn-tag": "#c99a63",
      "--syn-attr": "#8fa6c4",
      "--syn-string": "#9db380",
      "--syn-comment": "#6e6558",
      "--syn-punct": "#8a8073",
      "--syn-text": "#c9c1b5",
      "--syn-invalid": "#e08a8a",
      "--lens-text": "#7a7165",
      "--lens-tag": "#93897a",
    },
  },
];

export function getUiTheme(id: string | null | undefined): UiTheme {
  return UI_THEMES.find((t) => t.id === id) ?? UI_THEMES[0];
}

/** 应用主题：把变量写到 `<html>` 上（默认主题即清除覆盖）。 */
export function applyUiTheme(id: string | null | undefined): void {
  const theme = getUiTheme(id);
  const root = document.documentElement;
  for (const key of MANAGED_VARS) root.style.removeProperty(key);
  for (const [key, value] of Object.entries(theme.vars)) {
    root.style.setProperty(key, value);
  }
}
