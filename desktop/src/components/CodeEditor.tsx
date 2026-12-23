import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Compartment, EditorState, StateEffect, StateField } from "@codemirror/state";
import {
  EditorView,
  keymap,
  lineNumbers,
  highlightActiveLine,
  highlightActiveLineGutter,
  highlightSpecialChars,
  drawSelection,
  dropCursor,
  rectangularSelection,
  crosshairCursor,
  hoverTooltip,
  Tooltip,
  Decoration,
  DecorationSet,
  WidgetType,
  ViewPlugin,
  ViewUpdate,
  MatchDecorator,
} from "@codemirror/view";
import {
  defaultKeymap,
  history,
  historyKeymap,
  indentWithTab,
  copyLineDown,
  copyLineUp,
  moveLineUp,
  moveLineDown,
  deleteLine,
} from "@codemirror/commands";
import {
  autocompletion,
  closeBrackets,
  closeBracketsKeymap,
  snippet,
  startCompletion,
  CompletionContext,
  CompletionResult,
} from "@codemirror/autocomplete";
import { xml } from "@codemirror/lang-xml";
import {
  bracketMatching,
  foldAll,
  foldGutter,
  foldKeymap,
  indentOnInput,
  syntaxHighlighting,
  unfoldAll,
  HighlightStyle,
} from "@codemirror/language";
import { setDiagnostics, lintGutter, Diagnostic as CmDiagnostic } from "@codemirror/lint";
import { highlightSelectionMatches, searchKeymap, selectNextOccurrence, selectSelectionMatches } from "@codemirror/search";
import { tags as t } from "@lezer/highlight";
import { api } from "../api";
import { buildOutline } from "../xmlOutline";
import { ColorPicker, Rgba } from "./ColorPicker";

export interface CmDiagSpec {
  from: number;
  to: number;
  severity: "error" | "warning" | "info" | "hint";
  message: string;
}

export interface JumpTarget {
  path: string;
  line: number;
  col: number;
  nonce: number;
}

/** 行级说明（CodeLens）条目，行号 1 起始。 */
export interface LensItem {
  line: number;
  label: string;
  text: string;
  sources?: string[];
}

interface Props {
  path: string;
  value: string;
  diagnostics: CmDiagSpec[];
  externalNonce: number;
  jump: JumpTarget | null;
  /** 行级说明：空数组表示不显示。 */
  lenses: LensItem[];
  /** 是否显示右侧 XML 大纲面板。 */
  outlineOpen?: boolean;
  /** Ctrl/Cmd+点击某个 token（节点 id、文件路径）时触发。 */
  onJumpToken?: (token: string) => void;
  /** 设置项：输入时是否自动弹出补全列表。 */
  autocompleteOnType: boolean;
  /** 设置项：Ctrl/Cmd+Enter 的行为。 */
  ctrlEnter: "completion" | "newline";
  /** 从模板库插入片段到当前光标/选区。 */
  insertRequest?: { text: string; nonce: number } | null;
  onChange: (text: string, cursor: number) => void;
  onCursor: (line: number, col: number) => void;
  onContextInfo?: (info: { context: string; note: string | null } | null) => void;
  onError?: (message: string) => void;
}

// ---------------------------------------------------------------------------
// 行首说明（CodeLens）
// ---------------------------------------------------------------------------

class LensWidget extends WidgetType {
  constructor(
    readonly label: string,
    readonly text: string,
    readonly title: string,
  ) {
    super();
  }

  eq(other: LensWidget) {
    return other.label === this.label && other.text === this.text;
  }

  toDOM() {
    const dom = document.createElement("span");
    dom.className = "cm-lens";
    dom.title = this.title;
    const tag = document.createElement("span");
    tag.className = "cm-lens-tag";
    tag.textContent = this.label;
    const body = document.createElement("span");
    body.className = "cm-lens-text";
    body.textContent = this.text;
    dom.append(tag, body);
    return dom;
  }

  ignoreEvent() {
    return true;
  }
}

const setLensEffect = StateEffect.define<LensItem[]>();

// ---------------------------------------------------------------------------
// HackerScript（HackerScripts/*.txt）高亮：命令 / 占位符 / $#%#$ 分隔符
// ---------------------------------------------------------------------------

const HS_COMMANDS =
  "config|delay|connect|openPort|delete|reboot|forkbomb|disconnect|systakeover|clearTerminal|" +
  "write_silent|write|writel_silent|writel|hideNetMap|hideRam|hideDisplay|hideTerminal|" +
  "showNetMap|showRam|showDisplay|showTerminal|stopMusic|startMusic|trackseq|instanttrace|" +
  "flash|openCDTray|closeCDTray|setAdminPass|makeFile";

const hsMarkCmd = Decoration.mark({ class: "cm-hs-cmd" });
const hsMarkVar = Decoration.mark({ class: "cm-hs-var" });
const hsMarkSep = Decoration.mark({ class: "cm-hs-sep" });

const hsMatcher = new MatchDecorator({
  regexp: new RegExp(`\\b(?:${HS_COMMANDS})\\b|\\[(?:SOURCE|TARGET)_COMP\\]|\\$#%#\\$`, "g"),
  decoration: (m) =>
    m[0].startsWith("$") ? hsMarkSep : m[0].startsWith("[") ? hsMarkVar : hsMarkCmd,
});

const hackerScriptHighlight = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;
    constructor(view: EditorView) {
      this.decorations = hsMatcher.createDeco(view);
    }
    update(update: ViewUpdate) {
      this.decorations = hsMatcher.updateDeco(update, this.decorations);
    }
  },
  { decorations: (v) => v.decorations },
);

export function isHackerScriptPath(path: string): boolean {
  return /^hackerscripts\//i.test(path.replace(/\\/g, "/"));
}

// ---------------------------------------------------------------------------
// 游戏内置 `#...#` 替换占位符高亮（#SSH_CRACK# / #PLAYERNAME# / #GREEN_THEME# …）
// 与 crates/hnx-workspace/src/builtins.rs 的 REPLACE_TOKENS 保持一致。
// ---------------------------------------------------------------------------

const REPLACE_TOKENS = [
  "#BINARY#", "#BINARYSMALL#", "#PLAYERNAME#", "#PLAYER_IP#",
  "#PLAYER_ACCOUNT_PASSWORD#", "#RANDOM_IP#", "#PLAYERLOCATION#",
  "#EXTENSION_FOLDER_PATH#",
  "#SSH_CRACK#", "#FTP_CRACK#", "#WEB_CRACK#", "#DECYPHER_PROGRAM#",
  "#DECHEAD_PROGRAM#", "#CLOCK_PROGRAM#", "#MEDICAL_PROGRAM#", "#SMTP_CRACK#",
  "#SQL_CRACK#", "#SECURITYTRACER_PROGRAM#", "#HACKNET_EXE#", "#HEXCLOCK_EXE#",
  "#SEQUENCER_EXE#", "#THEMECHANGER_EXE#", "#EOS_SCANNER_EXE#", "#TRACEKILL_EXE#",
  "#RTSP_EXE#", "#EXT_SEQUENCER_EXE#", "#SHELL_OPENER_EXE#", "#FTP_FAST_EXE#",
  "#TORRENT_EXE#", "#SSL_EXE#", "#KAGUYA_EXE#", "#SIGNAL_SCRAMBLER_EXE#",
  "#MEM_FORENSICS_EXE#", "#MEM_DUMP_GENERATOR#", "#PACIFIC_EXE#",
  "#NETMAP_ORGANIZER_EXE#", "#SHELL_CONTROLLER_EXE#", "#NOTES_DUMPER_EXE#",
  "#CLOCK_V2_EXE#", "#DLC_MUSIC_EXE#",
  "#GREEN_THEME#", "#WHITE_THEME#", "#YELLOW_THEME#", "#TEAL_THEME#",
  "#BASE_THEME#", "#PURPLE_THEME#", "#MINT_THEME#",
  "#PACEMAKER_FW_WORKING#", "#PACEMAKER_FW_DANGER#",
  "#GIBSON_IP#", "#IMPORTANT#",
];

const replMark = Decoration.mark({ class: "cm-repl-token" });

const replMatcher = new MatchDecorator({
  // 用完整的占位符表做交替匹配，避免把 `#RRGGBB` 颜色误判成占位符。
  regexp: new RegExp(REPLACE_TOKENS.join("|"), "g"),
  decoration: () => replMark,
});

const replaceTokenHighlight = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;
    constructor(view: EditorView) {
      this.decorations = replMatcher.createDeco(view);
    }
    update(update: ViewUpdate) {
      this.decorations = replMatcher.updateDeco(update, this.decorations);
    }
  },
  { decorations: (v) => v.decorations },
);

/**
 * Ctrl+/ 注释切换（XML：`<!-- ... -->`，按行处理；已注释的行再去掉注释）。
 * HackerScript 没有注释语法，由快捷键上层决定是否调用。
 */
function toggleLineComment(view: EditorView): boolean {
  const { state } = view;
  const changes: { from: number; to: number; insert: string }[] = [];
  const lines = new Set<number>();
  for (const r of state.selection.ranges) {
    const first = state.doc.lineAt(r.from).number;
    const last = state.doc.lineAt(r.to).number;
    for (let n = first; n <= last; n++) lines.add(n);
  }
  for (const n of lines) {
    const line = state.doc.line(n);
    const text = line.text;
    if (!text.trim()) continue;
    const indentLen = (text.match(/^[ \t]*/) ?? [""])[0].length;
    const body = text.slice(indentLen);
    const start = line.from + indentLen;
    if (body.startsWith("<!--") && body.trimEnd().endsWith("-->")) {
      const trimmed = body.trimEnd();
      const closeAt = line.from + indentLen + trimmed.length - 3;
      // 先删后面的，避免同一次 dispatch 里偏移重叠
      changes.push({ from: closeAt, to: closeAt + 3, insert: "" });
      const openTrim = body.startsWith("<!-- ") ? 5 : 4;
      changes.push({ from: start, to: start + openTrim, insert: "" });
    } else {
      changes.push({ from: line.to, to: line.to, insert: " -->" });
      changes.push({ from: start, to: start, insert: "<!-- " });
    }
  }
  if (!changes.length) return false;
  changes.sort((a, b) => a.from - b.from);
  view.dispatch({ changes });
  return true;
}

/** 把后端候选类型映射到 CodeMirror 自带的图标类型（更接近 VS Code 的观感）。 */function cmCompletionType(kind: string): string {
  switch (kind) {
    case "command":
      return "function";
    case "node":
    case "file":
    case "theme":
    case "flag":
      return "class";
    case "tag":
    case "attr":
      return "property";
    case "value":
      return "constant";
    default:
      return "text";
  }
}
function buildLensDeco(state: EditorState, items: LensItem[]): DecorationSet {
  const ranges = [];
  const seen = new Set<number>();
  for (const it of items) {
    if (seen.has(it.line)) continue;
    if (it.line < 1 || it.line > state.doc.lines) continue;
    seen.add(it.line);
    const line = state.doc.line(it.line);
    const title = [it.label, it.text, ...(it.sources ?? []).slice(0, 2)].filter(Boolean).join("\n");
    // 行尾内联，不再单独占一行：避免说明把可视行推下去，导致诊断跳转/下划线看起来错位。
    ranges.push(
      Decoration.widget({
        widget: new LensWidget(it.label, it.text, title),
        side: 1,
      }).range(line.to),
    );
  }
  return Decoration.set(ranges, true);
}

const lensField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(value, tr) {
    let next = value.map(tr.changes);
    for (const e of tr.effects) {
      if (e.is(setLensEffect)) next = buildLensDeco(tr.state, e.value);
    }
    return next;
  },
  provide: (f) => EditorView.decorations.from(f),
});

// ---------------------------------------------------------------------------
// 颜色值旁的色块（主题/节点配色）
// ---------------------------------------------------------------------------

const COLOR_VALUE_RE =
  /^\s*(?:#([0-9a-fA-F]{3}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})|(\d{1,3})\s*,\s*(\d{1,3})\s*,\s*(\d{1,3})(?:\s*,\s*(\d{1,3}))?)\s*$/;

export interface ParsedColorValue {
  r: number;
  g: number;
  b: number;
  a: number;
  /** 原值是不是 4 段（带 alpha）。 */
  hasAlpha: boolean;
  /** 原值是不是 `#RRGGBB` 风格。 */
  hex: boolean;
}

function parseColorValue(raw: string): ParsedColorValue | null {
  const m = raw.match(COLOR_VALUE_RE);
  if (!m) return null;
  if (m[1]) {
    const hex = m[1];
    if (hex.length === 3) {
      const [r, g, b] = hex.split("").map((h) => parseInt(h, 16) * 17);
      return { r, g, b, a: 255, hasAlpha: false, hex: true };
    }
    if (hex.length === 6) {
      return {
        r: parseInt(hex.slice(0, 2), 16),
        g: parseInt(hex.slice(2, 4), 16),
        b: parseInt(hex.slice(4, 6), 16),
        a: 255,
        hasAlpha: false,
        hex: true,
      };
    }
    return {
      r: parseInt(hex.slice(0, 2), 16),
      g: parseInt(hex.slice(2, 4), 16),
      b: parseInt(hex.slice(4, 6), 16),
      a: parseInt(hex.slice(6, 8), 16),
      hasAlpha: true,
      hex: true,
    };
  }
  const to = (v: string) => Math.max(0, Math.min(255, Math.round(Number(v))));
  const r = to(m[2]);
  const g = to(m[3]);
  const b = to(m[4]);
  const hasAlpha = m[5] != null;
  return { r, g, b, a: hasAlpha ? to(m[5]) : 255, hasAlpha, hex: false };
}

function colorCss(c: ParsedColorValue): string {
  if (c.a === 255) return `rgb(${c.r},${c.g},${c.b})`;
  return `rgba(${c.r},${c.g},${c.b},${(c.a / 255).toFixed(2)})`;
}

function formatColorValue(c: ParsedColorValue): string {
  const hex2 = (n: number) =>
    Math.max(0, Math.min(255, Math.round(n))).toString(16).padStart(2, "0");
  if (c.hex) {
    const base = `#${hex2(c.r)}${hex2(c.g)}${hex2(c.b)}`;
    return c.hasAlpha ? base + hex2(c.a) : base;
  }
  const base = `${c.r},${c.g},${c.b}`;
  return c.hasAlpha ? `${base},${c.a}` : base;
}

interface ColorPickTarget {
  anchor: { x: number; y: number };
  from: number;
  to: number;
  value: ParsedColorValue;
}

class SwatchWidget extends WidgetType {
  constructor(
    readonly spec: ParsedColorValue,
    readonly raw: string,
    readonly from: number,
    readonly to: number,
    readonly onPick: (target: ColorPickTarget) => void,
  ) {
    super();
  }

  eq(other: SwatchWidget) {
    return other.raw === this.raw && other.from === this.from && other.to === this.to;
  }

  toDOM() {
    const el = document.createElement("span");
    el.className = "cm-color-swatch";
    if (this.spec.hasAlpha && this.spec.a < 255) el.classList.add("is-alpha");
    el.style.background = colorCss(this.spec);
    el.title = `${this.raw} · 点击编辑颜色`;
    el.addEventListener("mousedown", (e) => {
      e.preventDefault();
      e.stopPropagation();
      const rect = el.getBoundingClientRect();
      this.onPick({
        anchor: { x: rect.left, y: rect.bottom },
        from: this.from,
        to: this.to,
        value: this.spec,
      });
    });
    return el;
  }

  ignoreEvent() {
    return true;
  }
}

function tagNameBefore(text: string, index: number): string {
  const open = text.lastIndexOf("<", index);
  if (open < 0) return "";
  const m = /^<\s*([A-Za-z_][\w.:-]*)/.exec(text.slice(open, index));
  return m ? m[1].toLowerCase() : "";
}

function makeColorPlugin(isThemeFile: () => boolean, onPick: (target: ColorPickTarget) => void) {
  return ViewPlugin.fromClass(
    class {
      decorations: DecorationSet;

      constructor(view: EditorView) {
        this.decorations = this.build(view);
      }

      update(u: ViewUpdate) {
        if (u.docChanged || u.viewportChanged) this.decorations = this.build(u.view);
      }

      build(view: EditorView): DecorationSet {
        const text = view.state.doc.toString();
        const ranges = [];
        const re = />([^<>\n]{1,48})</g;
        let m: RegExpExecArray | null;
        while ((m = re.exec(text))) {
          const raw = m[1];
          const spec = parseColorValue(raw);
          if (!spec) continue;
          const tag = tagNameBefore(text, m.index);
          const allow = isThemeFile() || tag.endsWith("color");
          if (!allow) continue;
          const lead = raw.length - raw.trimStart().length;
          const trail = raw.length - raw.trimEnd().length;
          const from = m.index + 1 + lead;
          const to = m.index + 1 + raw.length - trail;
          const pos = m.index + 1 + raw.length;
          ranges.push(
            Decoration.widget({
              widget: new SwatchWidget(spec, raw.trim(), from, to, onPick),
              side: 1,
            }).range(pos),
          );
        }
        return Decoration.set(ranges, true);
      }
    },
    { decorations: (v) => v.decorations },
  );
}

const hnxHighlight = HighlightStyle.define([
  { tag: [t.tagName, t.angleBracket], color: "var(--syn-tag)" },
  { tag: [t.attributeName], color: "var(--syn-attr)" },
  { tag: [t.string, t.attributeValue], color: "var(--syn-string)" },
  { tag: [t.comment], color: "var(--syn-comment)", fontStyle: "italic" },
  { tag: [t.processingInstruction], color: "var(--syn-punct)" },
  { tag: [t.content], color: "var(--syn-text)" },
  { tag: [t.invalid], color: "var(--syn-invalid)", textDecoration: "underline wavy" },
]);

const editorTheme = EditorView.theme(
  {
    "&": {
      color: "var(--text)",
      backgroundColor: "transparent",
      height: "100%",
      fontSize: "13.5px",
    },
    ".cm-scroller": {
      fontFamily: "'JetBrains Mono', 'Cascadia Code', Consolas, monospace",
      lineHeight: "1.65",
      overflow: "auto",
    },
    ".cm-content": { caretColor: "var(--accent)", padding: "10px 0 80px 0" },
    ".cm-cursor, .cm-dropCursor": { borderLeftColor: "var(--accent)", borderLeftWidth: "2px" },
    "&.cm-focused .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection": {
      backgroundColor: "var(--accent-soft)",
    },
    ".cm-activeLine": { backgroundColor: "var(--accent-soft)" },
    ".cm-activeLineGutter": { backgroundColor: "var(--accent-soft)", color: "var(--accent)" },
    ".cm-gutters": {
      backgroundColor: "transparent",
      color: "var(--text-faint)",
      border: "none",
      borderRight: "1px solid var(--line)",
    },
    ".cm-foldGutter span": { color: "var(--text-faint)" },
    ".cm-tooltip": {
      backgroundColor: "var(--bg-1)",
      border: "1px solid var(--line-strong)",
      borderRadius: "6px",
      color: "var(--text)",
      boxShadow: "0 12px 40px rgba(0,0,0,0.55)",
      maxWidth: "620px",
    },
    ".cm-tooltip-autocomplete ul li[aria-selected]": {
      backgroundColor: "var(--accent-soft)",
      color: "var(--text)",
    },
    ".cm-tooltip-autocomplete ul li": { padding: "3px 8px" },
    ".cm-completionDetail": { color: "var(--text-dim)", fontStyle: "normal", marginLeft: "12px" },
    ".cm-completionLabel": { color: "var(--text)" },
    ".cm-hs-cmd": { color: "var(--cyan)", fontWeight: "600" },
    ".cm-hs-var": { color: "var(--purple)" },
    ".cm-hs-sep": { color: "var(--text-faint)", opacity: "0.85" },
    ".cm-repl-token": {
      color: "var(--amber)",
      fontWeight: "600",
      backgroundColor: "rgba(255, 190, 90, 0.10)",
      borderRadius: "2px",
    },
    ".cm-diagnostic": { padding: "6px 10px", borderLeft: "3px solid" },
    ".cm-diagnostic-error": { borderLeftColor: "var(--red)" },
    ".cm-diagnostic-warning": { borderLeftColor: "var(--amber)" },
    ".cm-diagnostic-info, .cm-diagnostic-hint": { borderLeftColor: "var(--accent)" },
    ".cm-lens": {
      display: "inline-flex",
      alignItems: "baseline",
      gap: "8px",
      marginLeft: "18px",
      fontFamily: "'JetBrains Mono', Consolas, monospace",
      fontSize: "11px",
      lineHeight: "1.4",
      color: "var(--lens-text)",
      whiteSpace: "nowrap",
      overflow: "hidden",
      textOverflow: "ellipsis",
      maxWidth: "52ch",
      verticalAlign: "baseline",
      pointerEvents: "auto",
      userSelect: "none",
    },
    ".cm-lens-tag": {
      color: "var(--lens-tag)",
      opacity: "0.9",
      flex: "none",
    },
    ".cm-lens-text": {
      overflow: "hidden",
      textOverflow: "ellipsis",
      color: "var(--lens-text)",
    },
    ".cm-color-swatch": {
      display: "inline-block",
      width: "11px",
      height: "11px",
      marginLeft: "5px",
      borderRadius: "2px",
      border: "1px solid var(--line-strong)",
      verticalAlign: "middle",
      cursor: "pointer",
      boxSizing: "border-box",
    },
    ".cm-color-swatch:hover": {
      borderColor: "var(--accent)",
    },
  },
  { dark: true },
);

function diagView(d: CmDiagSpec, docLen: number): CmDiagnostic {
  let from = Math.max(0, Math.min(d.from, docLen));
  let to = Math.max(from, Math.min(d.to, docLen));
  if (from === to && to < docLen) to = to + 1;
  return { from, to, severity: d.severity, message: d.message, source: "hnx" };
}

export function CodeEditor(props: Props) {
  const hostRef = useRef<HTMLDivElement | null>(null);
  const viewRef = useRef<EditorView | null>(null);
  const propsRef = useRef(props);
  propsRef.current = props;
  /** 补全配置放在 Compartment 里，设置切换时无需重建编辑器。 */
  const completionConf = useRef(new Compartment());
  /** 当前打开的颜色选择器；范围随写回实时更新。 */
  const [colorPick, setColorPick] = useState<ColorPickTarget | null>(null);
  const colorPickRef = useRef<ColorPickTarget | null>(colorPick);
  colorPickRef.current = colorPick;

  const openColorPick = useCallback((target: ColorPickTarget) => {
    colorPickRef.current = target;
    setColorPick(target);
  }, []);

  const closeColorPick = useCallback(() => {
    colorPickRef.current = null;
    setColorPick(null);
  }, []);

  const applyColorPick = useCallback((next: Rgba) => {
    const cur = colorPickRef.current;
    const view = viewRef.current;
    if (!cur || !view) return;
    const spec: ParsedColorValue = {
      ...cur.value,
      r: next.r,
      g: next.g,
      b: next.b,
      a: cur.value.hasAlpha ? next.a : 255,
    };
    const text = formatColorValue(spec);
    const max = view.state.doc.length;
    const from = Math.min(cur.from, max);
    const to = Math.min(cur.to, max);
    if (text !== view.state.sliceDoc(from, to)) {
      view.dispatch({ changes: { from, to, insert: text }, userEvent: "input.type" });
    }
    const updated: ColorPickTarget = { ...cur, from, to: from + text.length, value: spec };
    colorPickRef.current = updated;
    setColorPick(updated);
  }, []);

  const completionSource = useCallback(
    async (ctx: CompletionContext): Promise<CompletionResult | null> => {
      const p = propsRef.current;
      const text = ctx.state.doc.toString();
      try {
        const res = await api.completeAt(p.path, text, ctx.pos);
        p.onContextInfo?.({ context: res.context, note: res.note });
        if (!res.items.length) return null;
        return {
          from: res.replace_from,
          to: res.replace_to,
          filter: true,
          options: res.items.map((it) => ({
            label: it.label,
            detail: it.risk ? `⚠ ${it.detail}` : it.detail,
            type: cmCompletionType(it.kind),
            sortText: it.sort_text,
            // 后端给了完整骨架（含属性/闭合标签/占位符）时按 snippet 插入，
            // 否则退回「只插入 label」。
            apply: it.insert ? snippet(it.insert) : undefined,
            info: () => {
              const pre = document.createElement("pre");
              pre.className = "cm-info-pre";
              const parts: string[] = [];
              if (it.risk) parts.push(`⚠ ${it.risk}`, "");
              if (it.documentation) parts.push(it.documentation);
              if (it.sources?.length) {
                parts.push("", "源码依据：", ...it.sources.map((s) => `· ${s}`));
              }
              pre.textContent = parts.join("\n");
              return pre;
            },
          })),
        };
      } catch (e) {
        p.onError?.(String(e));
        return null;
      }
    },
    [],
  );

  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;

    const state = EditorState.create({
      doc: propsRef.current.value,
      extensions: [
        lineNumbers(),
        highlightActiveLineGutter(),
        highlightSpecialChars(),
        history(),
        foldGutter(),
        drawSelection(),
        dropCursor(),
        EditorState.allowMultipleSelections.of(true),
        indentOnInput(),
        bracketMatching(),
        closeBrackets(),
        rectangularSelection(),
        crosshairCursor(),
        highlightActiveLine(),
        highlightSelectionMatches(),
        isHackerScriptPath(propsRef.current.path) ? hackerScriptHighlight : xml({ autoCloseTags: true }),
        replaceTokenHighlight,
        lensField,
        makeColorPlugin(
          () => /^themes\//i.test(propsRef.current.path.replace(/\\/g, "/")),
          openColorPick,
        ),
        syntaxHighlighting(hnxHighlight),
        lintGutter(),
        completionConf.current.of(
          autocompletion({
            override: [completionSource],
            activateOnTyping: propsRef.current.autocompleteOnType,
            maxRenderedOptions: 60,
            icons: true,
          }),
        ),
        hoverTooltip(async (view, pos): Promise<Tooltip | null> => {
          const p = propsRef.current;
          try {
            const h = await api.hoverAt(p.path, view.state.doc.toString(), pos);
            if (!h) return null;
            return {
              pos,
              end: Math.min(pos + 1, view.state.doc.length),
              above: true,
              create() {
                const dom = document.createElement("div");
                dom.className = "hnx-hover";
                dom.textContent = h.markdown;
                return { dom };
              },
            };
          } catch {
            return null;
          }
        }),
        keymap.of([
          // 放在最前面：设置里若选「换行」，返回 false 后落到 defaultKeymap。
          {
            key: "Mod-Enter",
            run: (view) => {
              if (propsRef.current.ctrlEnter === "newline") return false;
              startCompletion(view);
              return true;
            },
          },
          ...closeBracketsKeymap,
          // VS Code 风格的行操作
          { key: "Mod-/", run: (v) => (isHackerScriptPath(propsRef.current.path) ? false : toggleLineComment(v)) },
          { key: "Shift-Alt-ArrowDown", run: copyLineDown },
          { key: "Shift-Alt-ArrowUp", run: copyLineUp },
          { key: "Alt-ArrowDown", run: moveLineDown },
          { key: "Alt-ArrowUp", run: moveLineUp },
          { key: "Mod-Shift-k", run: deleteLine },
          { key: "Mod-d", run: selectNextOccurrence },
          // 选中当前选区全部相同项（VS Code 的 Ctrl+Shift+L）
          { key: "Mod-Shift-l", run: selectSelectionMatches },
          // 折叠全部 / 展开全部（VS Code 风格）
          { key: "Mod-Shift-[", run: foldAll },
          { key: "Mod-Shift-]", run: unfoldAll },
          ...defaultKeymap,
          ...searchKeymap,
          ...historyKeymap,
          ...foldKeymap,
          indentWithTab,
        ]),
        // Ctrl/Cmd+点击：把光标下的 token 交给外面解析（节点 id / 文件路径）。
        EditorView.domEventHandlers({
          mousedown: (event, view) => {
            if (!(event.ctrlKey || event.metaKey) || event.button !== 0) return false;
            const pos = view.posAtCoords({ x: event.clientX, y: event.clientY });
            if (pos == null) return false;
            const line = view.state.doc.lineAt(pos);
            const rel = pos - line.from;
            const re = /[A-Za-z0-9_@.\-:/\\]+/g;
            let m: RegExpExecArray | null;
            while ((m = re.exec(line.text))) {
              if (m.index <= rel && rel <= m.index + m[0].length) {
                const token = m[0].replace(/^[.:/\\]+|[.:]+$/g, "");
                if (!token) return false;
                event.preventDefault();
                propsRef.current.onJumpToken?.(token);
                return true;
              }
            }
            return false;
          },
        }),
        EditorView.updateListener.of((u) => {
          if (u.docChanged) {
            const p = propsRef.current;
            const cursor = u.state.selection.main.head;
            p.onChange(u.state.doc.toString(), cursor);
            const userTyped = u.transactions.some((tr) => tr.isUserEvent("input.type"));
            if (userTyped) {
              const ch = u.state.sliceDoc(Math.max(0, cursor - 1), cursor);
              if (ch === "<" || ch === "/" || ch === " " || ch === "=" || ch === '"') {
                window.setTimeout(() => {
                  if (viewRef.current) startCompletion(viewRef.current);
                }, 0);
              }
            }
          }
          if (u.selectionSet || u.docChanged) {
            const head = u.state.selection.main.head;
            const line = u.state.doc.lineAt(head);
            propsRef.current.onCursor(line.number, head - line.from + 1);
          }
        }),
        EditorView.lineWrapping,
        // Alt+点击加一个光标（VS Code 多光标习惯）
        EditorView.clickAddsSelectionRange.of((e) => e.altKey),
        editorTheme,
      ],
    });
    const view = new EditorView({ state, parent: host });
    viewRef.current = view;
    const jump = propsRef.current.jump;
    if (jump) {
      // handled by effect below
    }
    return () => {
      view.destroy();
      viewRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [props.path]);

  // 设置项变化时热更新补全行为（不重建编辑器，保留撤销栈与光标）。
  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    view.dispatch({
      effects: completionConf.current.reconfigure(
        autocompletion({
          override: [completionSource],
          activateOnTyping: props.autocompleteOnType,
          maxRenderedOptions: 60,
          icons: false,
        }),
      ),
    });
  }, [props.autocompleteOnType, completionSource]);

  // 切换文件或外部整篇替换时，关掉仍开着的取色板。
  useEffect(() => {
    closeColorPick();
  }, [props.path, props.externalNonce, closeColorPick]);

  // External replacement (e.g. a form field edit applied as one TextEdit):
  // replace the entire doc but keep undo history.
  useEffect(() => {
    const view = viewRef.current;
    if (!view || props.externalNonce === 0) return;
    const current = view.state.doc.toString();
    if (current !== props.value) {
      view.dispatch({
        changes: { from: 0, to: current.length, insert: props.value },
        userEvent: "input.external",
      });
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [props.externalNonce]);

  // 模板库插入：在光标/选区处插入片段，保留撤销栈。
  const lastInsertNonce = useRef(0);
  useEffect(() => {
    const view = viewRef.current;
    const req = props.insertRequest;
    if (!view || !req || req.nonce === lastInsertNonce.current) return;
    lastInsertNonce.current = req.nonce;
    const sel = view.state.selection.main;
    view.dispatch({
      changes: { from: sel.from, to: sel.to, insert: req.text },
      selection: { anchor: sel.from + req.text.length },
      userEvent: "input.external",
      scrollIntoView: true,
    });
    view.focus();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [props.insertRequest?.nonce]);

  // 行级说明：由 App 拉取后推入，不重建编辑器。
  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    view.dispatch({ effects: setLensEffect.of(props.lenses) });
  }, [props.lenses]);

  // Diagnostics pushed from the Rust analysis snapshot.
  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    const docLen = view.state.doc.length;
    const specs = props.diagnostics.map((d) => diagView(d, docLen));
    view.dispatch(setDiagnostics(view.state, specs));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [props.diagnostics]);

  // Jump to a line/col (diagnostic click, quick jump, topology source jump).
  useEffect(() => {
    const view = viewRef.current;
    const jump = props.jump;
    if (!view || !jump || jump.path !== propsRef.current.path) return;
    const lineCount = view.state.doc.lines;
    const lineNo = Math.max(1, Math.min(jump.line, lineCount));
    const line = view.state.doc.line(lineNo);
    const pos = Math.min(line.from + Math.max(0, jump.col - 1), line.to);
    view.dispatch({
      selection: { anchor: pos, head: pos },
      effects: EditorView.scrollIntoView(pos, { y: "center" }),
    });
    view.focus();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [props.jump?.nonce]);

  const showOutline = !!props.outlineOpen && !isHackerScriptPath(props.path);
  const outlineItems = useMemo(
    () => (showOutline ? buildOutline(props.value) : []),
    [showOutline, props.value],
  );
  const jumpToOutline = useCallback((offset: number) => {
    const view = viewRef.current;
    if (!view) return;
    const pos = Math.min(Math.max(0, offset), view.state.doc.length);
    view.dispatch({
      selection: { anchor: pos },
      effects: EditorView.scrollIntoView(pos, { y: "center" }),
    });
    view.focus();
  }, []);

  return (
    <>
      <div className="editor-host" ref={hostRef} />
      {showOutline && (
        <div className="outline-panel">
          <div className="outline-head">
            <span>大纲</span>
            <span className="dim small">{outlineItems.length} 项</span>
          </div>
          <div className="outline-list">
            {outlineItems.length === 0 && <div className="empty-hint small">没有可显示的元素</div>}
            {outlineItems.map((it, idx) => (
              <button
                key={`${it.offset}-${idx}`}
                className="outline-row"
                style={{ paddingLeft: 10 + Math.min(it.depth, 12) * 12 }}
                title={`第 ${it.line} 行 · ${it.label}`}
                onClick={() => jumpToOutline(it.offset)}
              >
                <span className="outline-line">{it.line}</span>
                <span className="outline-label">{it.label}</span>
              </button>
            ))}
          </div>
        </div>
      )}
      {colorPick && (
        <ColorPicker
          key={colorPick.from}
          anchor={colorPick.anchor}
          value={colorPick.value}
          hasAlpha={colorPick.value.hasAlpha}
          hex={colorPick.value.hex}
          onChange={applyColorPick}
          onClose={closeColorPick}
        />
      )}
    </>
  );
}

export function setEditorTextByRef() {
  /* placeholder kept for API stability */
}
