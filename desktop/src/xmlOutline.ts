/** 轻量 XML 大纲扫描：给编辑器右侧的大纲面板提供元素列表（容错，不依赖严格解析）。 */

export interface OutlineItem {
  name: string;
  label: string;
  depth: number;
  /** 1 起始的行号 */
  line: number;
  /** 开始标签 `<` 在文本中的偏移 */
  offset: number;
}

function summarizeTag(name: string, raw: string): string {
  const parts: string[] = [name];
  for (const key of ["id", "name", "target", "type"]) {
    const m =
      raw.match(new RegExp(`\\b${key}\\s*=\\s*"([^"]*)"`)) ??
      raw.match(new RegExp(`\\b${key}\\s*=\\s*'([^']*)'`));
    if (m && m[1]) parts.push(key === "id" ? `#${m[1]}` : `${key}=${m[1]}`);
  }
  const label = parts.join(" ");
  return label.length > 48 ? `${label.slice(0, 47)}…` : label;
}

export function buildOutline(text: string): OutlineItem[] {
  const items: OutlineItem[] = [];
  const len = text.length;
  let i = 0;
  let line = 1;
  let depth = 0;
  const advanceTo = (to: number) => {
    const end = Math.min(to, len);
    for (let k = i; k < end; k++) {
      if (text.charCodeAt(k) === 10) line += 1;
    }
    i = end;
  };
  while (i < len) {
    const lt = text.indexOf("<", i);
    if (lt < 0) break;
    advanceTo(lt);
    if (text.startsWith("<!--", i)) {
      const e = text.indexOf("-->", i + 4);
      advanceTo(e < 0 ? len : e + 3);
      continue;
    }
    if (text.startsWith("<![CDATA[", i)) {
      const e = text.indexOf("]]>", i + 9);
      advanceTo(e < 0 ? len : e + 3);
      continue;
    }
    if (text.startsWith("<?", i)) {
      const e = text.indexOf("?>", i + 2);
      advanceTo(e < 0 ? len : e + 2);
      continue;
    }
    if (text.startsWith("<!", i)) {
      const e = text.indexOf(">", i + 2);
      advanceTo(e < 0 ? len : e + 1);
      continue;
    }
    if (text.startsWith("</", i)) {
      depth = Math.max(0, depth - 1);
      const e = text.indexOf(">", i + 2);
      advanceTo(e < 0 ? len : e + 1);
      continue;
    }
    // 开始标签 / 自闭合标签：扫描到 `>`（忽略引号里的 `>`）
    let j = i + 1;
    const ns = j;
    while (j < len && !/[\s/>]/.test(text[j])) j += 1;
    const name = text.slice(ns, j);
    let quote: string | null = null;
    let selfClose = false;
    while (j < len) {
      const c = text[j];
      if (quote) {
        if (c === quote) quote = null;
        j += 1;
        continue;
      }
      if (c === '"' || c === "'") {
        quote = c;
        j += 1;
        continue;
      }
      if (c === "/" && text[j + 1] === ">") {
        selfClose = true;
        j += 2;
        break;
      }
      if (c === ">") {
        j += 1;
        break;
      }
      j += 1;
    }
    if (name) {
      const rawTag = text.slice(i, j);
      items.push({
        name,
        label: summarizeTag(name, rawTag),
        depth,
        line,
        offset: i,
      });
      if (!selfClose) depth += 1;
    }
    advanceTo(j);
  }
  return items;
}
