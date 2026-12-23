import { useEffect, useRef, useState } from "react";
import type { CSSProperties } from "react";
import type { FileNode } from "../types";

/** 每级缩进（px）；CSS 里的对齐线也用同一个步长。 */
const INDENT = 12;

/** 行样式：左内边距 + `--tree-depth`（供缩进对齐线定位）。 */
function rowStyle(depth: number): CSSProperties {
  return {
    paddingLeft: 8 + depth * INDENT,
    "--tree-depth": depth,
  } as CSSProperties;
}

/** 每一级缩进一条竖向对齐线（VS Code 式缩进参考线）。 */
function IndentGuides({ depth }: { depth: number }) {
  if (depth <= 0) return null;
  return (
    <span className="tree-indents" aria-hidden>
      {Array.from({ length: depth }, (_, i) => (
        <span key={i} className="tree-indent" />
      ))}
    </span>
  );
}

const KIND_GLYPH: Record<string, string> = {
  extension_info: "◈",
  node: "◉",
  mission: "◆",
  actions: "⚡",
  faction: "⬢",
  theme: "◐",
  people: "☺",
  web: "⌘",
  hackerscript: "⌥",
  mod_dll: "⚙",
  docs: "▤",
  audio: "♪",
  dir: "▸",
};

export type NewDocKind =
  | "node"
  | "node_full"
  | "mission"
  | "actions"
  | "faction"
  | "theme"
  | "people"
  | "hackerscript"
  | "text";

export interface FileTreeActions {
  trusted: boolean;
  onCreate: (dir: string, kind: NewDocKind) => void;
  /** VS Code 式「新建文件」：在目标目录建文件后自动进入行内重命名。 */
  onCreateFile: (dir: string) => void;
  onCreateFolder: (dir: string) => void;
  /** 从右键菜单发起行内重命名。 */
  onRename: (path: string) => void;
  onDelete: (path: string) => void;
  onRefs: (path: string) => void;
}

interface Props {
  tree: FileNode | null;
  activePath: string | null;
  dirtyPaths: Set<string>;
  /** 正在行内重命名的节点路径（新建后自动进入或右键「重命名」）。 */
  renamingPath: string | null;
  /** 面包屑点击目录后要定位/展开的路径。 */
  revealPath?: string | null;
  revealNonce?: number;
  onRenameCommit: (path: string, newName: string) => void;
  onRenameCancel: () => void;
  onOpen: (path: string) => void;
  actions: FileTreeActions;
}

const ROOT_NODE: FileNode = {
  name: "工程根目录",
  path: "",
  is_dir: true,
  kind: "dir",
  children: [],
};

function parentDir(path: string): string {
  const idx = path.lastIndexOf("/");
  return idx < 0 ? "" : path.slice(0, idx);
}

const CREATE_ITEMS: { kind: NewDocKind; label: string }[] = [
  { kind: "node", label: "节点（Computer）" },
  { kind: "node_full", label: "节点（完整示例）" },
  { kind: "mission", label: "任务（Mission）" },
  { kind: "actions", label: "条件动作集" },
  { kind: "faction", label: "阵营（Faction）" },
  { kind: "theme", label: "主题（Theme）" },
  { kind: "people", label: "人物（Person）" },
  { kind: "hackerscript", label: "HackerScript 脚本" },
  { kind: "text", label: "文本文件" },
];

/** 目录 → 只能新建哪些类型；与后端 `DocKind::for_dir` 保持一致。 */
const DIR_KINDS: Record<string, NewDocKind[]> = {
  nodes: ["node", "node_full"],
  missions: ["mission"],
  actions: ["actions"],
  factions: ["faction"],
  themes: ["theme"],
  people: ["people"],
  hackerscripts: ["hackerscript"],
  docs: ["text"],
  web: ["text"],
};

export function createItemsForDir(dir: string): { kind: NewDocKind; label: string }[] {
  const first = dir.replace(/\\/g, "/").split("/").filter(Boolean)[0]?.toLowerCase() ?? "";
  const kinds = DIR_KINDS[first];
  if (!kinds) return CREATE_ITEMS;
  return CREATE_ITEMS.filter((it) => kinds.includes(it.kind));
}

/** 行内重命名输入框：Enter/失焦提交，Esc 取消；文件默认只选中主文件名。 */
function RenameInput({
  initial,
  isDir,
  onCommit,
  onCancel,
}: {
  initial: string;
  isDir: boolean;
  onCommit: (value: string) => void;
  onCancel: () => void;
}) {
  const [value, setValue] = useState(initial);
  const doneRef = useRef(false);

  const commit = () => {
    if (doneRef.current) return;
    doneRef.current = true;
    onCommit(value);
  };
  const cancel = () => {
    if (doneRef.current) return;
    doneRef.current = true;
    onCancel();
  };

  return (
    <input
      className="tree-rename-input"
      autoFocus
      spellCheck={false}
      value={value}
      ref={(el) => {
        if (!el) return;
        const dot = !isDir ? initial.lastIndexOf(".") : -1;
        // 只在首次挂载时聚焦/选中，避免打字过程中被重置
        if (document.activeElement !== el) {
          el.focus();
          el.setSelectionRange(0, dot > 0 ? dot : initial.length);
        }
      }}
      onChange={(e) => setValue(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === "Enter") {
          e.preventDefault();
          commit();
        } else if (e.key === "Escape") {
          e.preventDefault();
          cancel();
        }
      }}
      onClick={(e) => e.stopPropagation()}
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
      }}
    />
  );
}

function NodeRow({
  node,
  depth,
  activePath,
  dirtyPaths,
  onOpen,
  onMenu,
  renamingPath,
  onRenameCommit,
  onRenameCancel,
  revealPath,
  flashPath,
}: {
  node: FileNode;
  depth: number;
  activePath: string | null;
  dirtyPaths: Set<string>;
  onOpen: (path: string) => void;
  onMenu: (node: FileNode, x: number, y: number) => void;
  renamingPath: string | null;
  onRenameCommit: (path: string, newName: string) => void;
  onRenameCancel: () => void;
  revealPath?: string | null;
  flashPath?: string | null;
}) {
  const [open, setOpen] = useState(
    depth < 1 || node.kind === "node" || node.kind === "mission" || node.kind === "actions",
  );
  const isRenaming = renamingPath === node.path;

  // 新建/重命名的节点在折叠的目录里时，自动展开所有祖先目录。
  const containsRenaming =
    !!renamingPath &&
    (node.is_dir ? renamingPath.startsWith(`${node.path}/`) : false);
  useEffect(() => {
    if (containsRenaming) setOpen(true);
  }, [containsRenaming]);

  // 面包屑定位：自动展开包含目标路径的目录。
  const containsReveal =
    !!revealPath &&
    node.is_dir &&
    (revealPath === node.path || revealPath.startsWith(`${node.path}/`));
  useEffect(() => {
    if (containsReveal) setOpen(true);
  }, [containsReveal]);

  if (node.is_dir) {
    const count = node.children.length;
    return (
      <div className="tree-group">
        {isRenaming ? (
          <div className="tree-row tree-dir tree-renaming" style={rowStyle(depth)}>
            <IndentGuides depth={depth} />
            <span className={`chev ${open ? "open" : ""}`}>▸</span>
            <RenameInput
              initial={node.name}
              isDir
              onCommit={(v) => onRenameCommit(node.path, v)}
              onCancel={onRenameCancel}
            />
          </div>
        ) : (
          <button
            className={`tree-row tree-dir ${flashPath === node.path ? "flash" : ""}`}
            style={rowStyle(depth)}
            data-path={node.path}
            onClick={() => setOpen(!open)}
            onContextMenu={(e) => {
              e.preventDefault();
              e.stopPropagation();
              onMenu(node, e.clientX, e.clientY);
            }}
            title={`${node.path || "工程根目录"} · 右键新建`}
          >
            <IndentGuides depth={depth} />
            <span className={`chev ${open ? "open" : ""}`}>▸</span>
            <span className="tree-name">{node.name}</span>
            <span className="tree-count">{count}</span>
          </button>
        )}
        {open && (
          <div>
            {node.children.map((c) => (
              <NodeRow
                key={c.path}
                node={c}
                depth={depth + 1}
                activePath={activePath}
                dirtyPaths={dirtyPaths}
                onOpen={onOpen}
                onMenu={onMenu}
                renamingPath={renamingPath}
                onRenameCommit={onRenameCommit}
                onRenameCancel={onRenameCancel}
                revealPath={revealPath}
                flashPath={flashPath}
              />
            ))}
          </div>
        )}
      </div>
    );
  }
  const glyph = KIND_GLYPH[node.kind] ?? "·";
  const isDirty = dirtyPaths.has(node.path);
  const cls = `tree-row tree-file kind-${node.kind} ${activePath === node.path ? "active" : ""}`;

  if (isRenaming) {
    return (
      <div className={`${cls} tree-renaming`} style={rowStyle(depth)}>
        <IndentGuides depth={depth} />
        <span className="tree-glyph">{glyph}</span>
        <RenameInput
          initial={node.name}
          isDir={false}
          onCommit={(v) => onRenameCommit(node.path, v)}
          onCancel={onRenameCancel}
        />
        {isDirty && <span className="dirty-dot" title="未保存" />}
      </div>
    );
  }

  return (
    <button
      className={`${cls} ${flashPath === node.path ? "flash" : ""}`}
      style={rowStyle(depth)}
      data-path={node.path}
      onClick={() => onOpen(node.path)}
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
        onMenu(node, e.clientX, e.clientY);
      }}
      title={node.path}
    >
      <IndentGuides depth={depth} />
      <span className="tree-glyph">{glyph}</span>
      <span className="tree-name">{node.name}</span>
      {isDirty && <span className="dirty-dot" title="未保存" />}
    </button>
  );
}

export function FileTree({
  tree,
  activePath,
  dirtyPaths,
  renamingPath,
  revealPath,
  revealNonce,
  onRenameCommit,
  onRenameCancel,
  onOpen,
  actions,
}: Props) {
  const [menu, setMenu] = useState<{ node: FileNode; x: number; y: number } | null>(null);
  const [flashPath, setFlashPath] = useState<string | null>(null);
  const treeRef = useRef<HTMLDivElement | null>(null);

  // 面包屑定位：展开祖先后滚动到目标行并闪一下。
  useEffect(() => {
    if (!revealPath) return;
    const timer = window.setTimeout(() => {
      const el = treeRef.current?.querySelector<HTMLElement>(
        `[data-path="${revealPath.replace(/["\\]/g, "\\$&")}"]`,
      );
      if (el) {
        el.scrollIntoView({ block: "nearest", behavior: "smooth" });
        setFlashPath(revealPath);
        window.setTimeout(() => setFlashPath(null), 1200);
      }
    }, 30);
    return () => window.clearTimeout(timer);
  }, [revealPath, revealNonce]);

  useEffect(() => {
    if (!menu) return;
    const close = () => setMenu(null);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setMenu(null);
    };
    window.addEventListener("mousedown", close);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("mousedown", close);
      window.removeEventListener("keydown", onKey);
    };
  }, [menu]);

  const targetDir = (node: FileNode) => (node.is_dir ? node.path : parentDir(node.path));
  const disabled = !actions.trusted;

  const menuNode = menu?.node ?? ROOT_NODE;
  const menuDir = targetDir(menuNode);
  const menuDirLabel = menuDir || "工程根目录";
  const menuItems = createItemsForDir(menuDir);

  return (
    <div
      className="tree"
      ref={treeRef}
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
        const target = e.target as HTMLElement;
        if (target.closest(".tree-row") || target.closest(".tree-menu")) return;
        setMenu({ node: ROOT_NODE, x: e.clientX, y: e.clientY });
      }}
    >
      {!tree && <div className="empty-hint">未打开工程</div>}
      {tree && tree.children.map((c) => (
        <NodeRow
          key={c.path}
          node={c}
          depth={0}
          activePath={activePath}
          dirtyPaths={dirtyPaths}
          onOpen={onOpen}
          onMenu={(n, x, y) => setMenu({ node: n, x, y })}
          renamingPath={renamingPath}
          onRenameCommit={onRenameCommit}
          onRenameCancel={onRenameCancel}
          revealPath={revealPath}
          flashPath={flashPath}
        />
      ))}
      {tree && (
        <div className="tree-footer">
          <button
            className="ghost-btn small"
            disabled={disabled}
            title={disabled ? "工作区为 Restricted（只读），先切换为 Trusted" : "在工程根目录新建节点"}
            onClick={() => actions.onCreate("", "node")}
          >
            + 新建节点
          </button>
          <button
            className="ghost-btn small"
            disabled={disabled}
            title={disabled ? "工作区为 Restricted（只读），先切换为 Trusted" : "在工程根目录新建任务"}
            onClick={() => actions.onCreate("", "mission")}
          >
            + 新建任务
          </button>
        </div>
      )}
      {menu && (
        <div
          className="tree-menu"
          style={{
            left: Math.max(8, Math.min(menu.x, window.innerWidth - 236)),
            top: Math.max(8, Math.min(menu.y, window.innerHeight - 430)),
          }}
          onMouseDown={(e) => e.stopPropagation()}
          onClick={(e) => e.stopPropagation()}
          onContextMenu={(e) => e.preventDefault()}
        >
          <div className="tree-menu-head" title={`新建位置：${menuDirLabel}`}>
            {menuDirLabel}
            <span className="tree-menu-hint">
              {menuNode.is_dir ? "新建到此目录" : `右键文件 · 新建到所在目录`}
            </span>
          </div>
          <button
            className="tree-menu-item"
            disabled={disabled}
            onClick={() => {
              actions.onCreateFile(menuDir);
              setMenu(null);
            }}
          >
            新建文件…
          </button>
          <button
            className="tree-menu-item"
            disabled={disabled}
            onClick={() => {
              actions.onCreateFolder(menuDir);
              setMenu(null);
            }}
          >
            新建文件夹…
          </button>
          <div className="tree-menu-sep" />
          {menuItems.map((it) => (
            <button
              key={it.kind}
              className="tree-menu-item"
              disabled={disabled}
              onClick={() => {
                actions.onCreate(menuDir, it.kind);
                setMenu(null);
              }}
            >
              从模板新建 {it.label}
            </button>
          ))}
          <div className="tree-menu-sep" />
          <button
            className="tree-menu-item"
            disabled={!menuNode.path}
            onClick={() => {
              actions.onRefs(menuNode.path);
              setMenu(null);
            }}
          >
            查找引用
          </button>
          <button
            className="tree-menu-item"
            disabled={disabled || !menuNode.path}
            onClick={() => {
              actions.onRename(menuNode.path);
              setMenu(null);
            }}
          >
            重命名
          </button>
          <button
            className="tree-menu-item danger"
            disabled={disabled || !menuNode.path}
            onClick={() => {
              actions.onDelete(menuNode.path);
              setMenu(null);
            }}
          >
            删除（移入 .hnx/trash）
          </button>
        </div>
      )}
    </div>
  );
}

export function flattenTree(node: FileNode | null): FileNode[] {
  if (!node) return [];
  const out: FileNode[] = [];
  const walk = (n: FileNode) => {
    if (!n.is_dir) out.push(n);
    n.children.forEach(walk);
  };
  walk(node);
  return out;
}

