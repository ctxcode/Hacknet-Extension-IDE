/** 最近打开的扩展工程（本机 localStorage 记录，最多 10 条）。 */

export interface RecentProject {
  path: string;
  name: string;
  extensionName: string | null;
  openedAt: number;
}

const KEY = "hnx.recent.v1";
const MAX = 10;

const norm = (p: string) => p.replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase();

export function loadRecent(): RecentProject[] {
  try {
    const raw = localStorage.getItem(KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw) as RecentProject[];
    if (!Array.isArray(parsed)) return [];
    return parsed.filter((r) => r && typeof r.path === "string" && r.path.length > 0);
  } catch {
    return [];
  }
}

export function saveRecent(list: RecentProject[]) {
  try {
    localStorage.setItem(KEY, JSON.stringify(list));
  } catch {
    /* 隐私模式下写入失败不影响功能 */
  }
}

/** 把新打开的工程插到最前，去重并截断。 */
export function pushRecent(list: RecentProject[], entry: RecentProject): RecentProject[] {
  const rest = list.filter((r) => norm(r.path) !== norm(entry.path));
  return [entry, ...rest].slice(0, MAX);
}
