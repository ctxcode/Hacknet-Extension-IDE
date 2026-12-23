import { useEffect, useRef, useState } from "react";
import type { ReactElement } from "react";
import type { AppSettings } from "../settings";
import type { FileNode } from "../types";
import type { AiChatController, ChatItem, ContextRef, ToolStep } from "../useAiChat";

interface Props {
  chat: AiChatController;
  settings: AppSettings;
  /** 工作区是否可信（可信才能把 AI 输出写回磁盘 / 执行命令）。 */
  trusted: boolean;
  onOpenSettings: () => void;
  /** 切换 AI 权限模式（只读 / 手动批准 / 全信任） */
  onChangeSettings: (next: AppSettings) => void;
  /** 工程文件树（用于 @ 引用上下文） */
  tree: FileNode | null;
  /** 当前打开的文件（快捷引用） */
  activeFile: string | null;
}

const PERM_LABEL: Record<AppSettings["aiPermission"], string> = {
  readonly: "只读",
  manual: "手动批准",
  full: "全信任",
};

/** 引用上下文的文件树选择器（支持搜索；点击文件/文件夹加入或移除引用）。 */
function RefTree({
  tree,
  refs,
  query,
  expanded,
  setExpanded,
  onAdd,
  onRemove,
}: {
  tree: FileNode | null;
  refs: ContextRef[];
  query: string;
  expanded: Set<string>;
  setExpanded: (updater: (prev: Set<string>) => Set<string>) => void;
  onAdd: (kind: "file" | "folder", path: string) => void;
  onRemove: (id: string) => void;
}) {
  const has = (kind: "file" | "folder", path: string) => refs.some((r) => r.kind === kind && r.path === path);
  const toggle = (kind: "file" | "folder", path: string) => {
    if (has(kind, path)) onRemove(`${kind}:${path}`);
    else onAdd(kind, path);
  };
  if (!tree) return <div className="empty-hint small">尚未打开工程，无法引用文件</div>;
  const q = query.trim().toLowerCase();
  if (q) {
    const matches: FileNode[] = [];
    const walk = (n: FileNode) => {
      if (n.path && n.name.toLowerCase().includes(q)) matches.push(n);
      n.children.forEach(walk);
    };
    walk(tree);
    if (matches.length === 0) return <div className="empty-hint small">没有匹配的文件或文件夹</div>;
    return (
      <>
        {matches.slice(0, 80).map((n) => {
          const kind = n.is_dir ? "folder" : "file";
          const active = has(kind, n.path);
          return (
            <button
              key={n.path}
              className={`ai-ref-item ${active ? "on" : ""}`}
              title={n.path}
              onClick={() => toggle(kind, n.path)}
            >
              <span className="ai-ref-name">{n.is_dir ? `${n.path}/` : n.path}</span>
              <span className="ai-ref-mark">{active ? "✓" : "＋"}</span>
            </button>
          );
        })}
      </>
    );
  }
  const renderNode = (node: FileNode, depth: number): ReactElement => {
    if (!node.path) return <>{node.children.map((c) => renderNode(c, depth))}</>;
    if (node.is_dir) {
      const open = expanded.has(node.path);
      const active = has("folder", node.path);
      const flip = () =>
        setExpanded((prev) => {
          const next = new Set(prev);
          if (open) next.delete(node.path);
          else next.add(node.path);
          return next;
        });
      return (
        <div key={node.path} className="ai-ref-branch">
          <div className={`ai-ref-item ${active ? "on" : ""}`} style={{ paddingLeft: 6 + depth * 12 }}>
            <button className="ai-ref-toggle" title={open ? "折叠" : "展开"} onClick={flip}>
              {open ? "▾" : "▸"}
            </button>
            <span className="ai-ref-name" title={node.path} onClick={flip}>
              {node.name}/
            </span>
            <button
              className="ai-ref-mark-btn"
              title={active ? "移除文件夹引用" : "引用整个文件夹（附带文件列表）"}
              onClick={() => toggle("folder", node.path)}
            >
              {active ? "✓" : "＋"}
            </button>
          </div>
          {open && node.children.map((c) => renderNode(c, depth + 1))}
        </div>
      );
    }
    const active = has("file", node.path);
    return (
      <button
        key={node.path}
        className={`ai-ref-item ${active ? "on" : ""}`}
        style={{ paddingLeft: 6 + depth * 12 + 20 }}
        title={node.path}
        onClick={() => toggle("file", node.path)}
      >
        <span className="ai-ref-name">{node.name}</span>
        <span className="ai-ref-mark">{active ? "✓" : "＋"}</span>
      </button>
    );
  };
  return <>{tree.children.map((c) => renderNode(c, 0))}</>;
}

const STEP_STATE: Record<ToolStep["status"], string> = {
  pending: "等待你批准",
  running: "执行中…",
  done: "已完成",
  error: "失败",
  denied: "已拒绝",
};

function formatWhen(ms: number): string {
  try {
    return new Date(ms).toLocaleString("zh-CN", {
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
    });
  } catch {
    return "";
  }
}

function formatTokens(n: number): string {
  return n >= 1000 ? `${(n / 1000).toFixed(1)}k` : String(n);
}

/**
 * 停靠式 AI 助手面板：默认在右侧通高，可拖动 / 合并 / 浮动。
 * 对话、工具批准、上下文压缩与多会话记录由 App 的 useAiChat 持有，移动面板或切换布局都不会丢。
 */
export function AiPanel({
  chat,
  settings,
  trusted,
  onOpenSettings,
  onChangeSettings,
  tree,
  activeFile,
}: Props) {
  const { items, input, setInput, busy, compressing, useContext, setUseContext, send, applyItem } = chat;
  const listRef = useRef<HTMLDivElement | null>(null);
  const atBottomRef = useRef(true);
  const [atBottom, setAtBottom] = useState(true);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [permOpen, setPermOpen] = useState(false);
  const [refOpen, setRefOpen] = useState(false);
  const [refQuery, setRefQuery] = useState("");
  const [expanded, setExpanded] = useState<Set<string>>(() => new Set());
  const [copiedId, setCopiedId] = useState<number | null>(null);
  const lastAssistantId = [...items].reverse().find((it) => it.role === "assistant" || it.role === "error")?.id;

  const configured = Boolean(settings.aiApiKey.trim() && settings.aiModel.trim() && settings.aiBaseUrl.trim());
  const enabledMcp = settings.mcpServers.filter(
    (s) => s.enabled && (s.transport === "http" ? s.url.trim() : s.command.trim()),
  );
  const totalMcpTools = chat.mcpStatus.reduce((sum, s) => sum + (s.ok ? s.toolCount : 0), 0);

  const syncScrollState = () => {
    const el = listRef.current;
    if (!el) return;
    const near = el.scrollHeight - el.scrollTop - el.clientHeight < 32;
    if (near !== atBottomRef.current) {
      atBottomRef.current = near;
      setAtBottom(near);
    }
  };

  const scrollToBottom = (smooth = true) => {
    const el = listRef.current;
    if (!el) return;
    el.scrollTo({ top: el.scrollHeight, behavior: smooth ? "smooth" : "auto" });
    atBottomRef.current = true;
    setAtBottom(true);
  };

  useEffect(() => {
    const list = listRef.current;
    if (!list) return;
    // 有等待批准的工具卡片时优先把它滚进可视区
    const pending = list.querySelector<HTMLElement>(".ai-step-pending");
    if (pending) {
      pending.scrollIntoView({ block: "nearest" });
      syncScrollState();
      return;
    }
    const last = items[items.length - 1];
    if (last && last.role === "user") {
      scrollToBottom(true);
      return;
    }
    if (atBottomRef.current) {
      list.scrollTop = list.scrollHeight;
    } else {
      syncScrollState();
    }
  }, [items]);

  // 切换 / 新建对话时回到最新消息
  useEffect(() => {
    scrollToBottom(false);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chat.activeSessionId]);

  const copyMessage = async (it: ChatItem) => {
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(it.text);
      } else {
        throw new Error("no clipboard");
      }
    } catch {
      try {
        const ta = document.createElement("textarea");
        ta.value = it.text;
        ta.style.position = "fixed";
        ta.style.opacity = "0";
        document.body.appendChild(ta);
        ta.select();
        document.execCommand("copy");
        document.body.removeChild(ta);
      } catch {
        /* 复制失败时静默 */
      }
    }
    setCopiedId(it.id);
    window.setTimeout(() => setCopiedId((cur) => (cur === it.id ? null : cur)), 1500);
  };

  return (
    <div className="ai-panel">
      <div className="ai-panel-head">
        <div className="ai-panel-title">
          <span className="tag-local">
            {settings.aiProvider === "anthropic" ? "Anthropic" : "OpenAI 兼容"}
            {settings.aiModel.trim() ? ` · ${settings.aiModel.trim()}` : ""}
          </span>
          <div className="ai-head-wrap">
            <button
              className={`ai-perm-chip perm-${settings.aiPermission}`}
              title="切换 AI 权限：只读 / 手动批准 / 全信任（也可在 设置 → AI 权限与信任 中修改）。API Key、MCP 与对话记录只保存在本机。"
              onClick={() => setPermOpen((v) => !v)}
            >
              权限：{PERM_LABEL[settings.aiPermission]} ▾
            </button>
            {permOpen && (
              <>
                <div className="ai-history-backdrop" onClick={() => setPermOpen(false)} />
                <div className="ai-perm-menu">
                  {(["readonly", "manual", "full"] as const).map((m) => (
                    <button
                      key={m}
                      className={`ai-perm-item ${settings.aiPermission === m ? "active" : ""} ${m === "full" ? "danger" : ""}`}
                      onClick={() => {
                        onChangeSettings({ ...settings, aiPermission: m });
                        setPermOpen(false);
                      }}
                    >
                      <b>{PERM_LABEL[m]}</b>
                      <span>
                        {m === "readonly"
                          ? "只读：只允许读取 / 搜索 / 诊断，不改文件、不执行命令、不调用 MCP"
                          : m === "manual"
                            ? "手动批准：写文件、终端命令、MCP 每次弹卡片确认"
                            : "全信任：写文件、终端命令、MCP 全部自动执行（需 Trusted 工作区）"}
                      </span>
                    </button>
                  ))}
                </div>
              </>
            )}
          </div>
        </div>
        <div className="ai-head-actions">
          <button
            className="mini-btn"
            title="新建一段空白对话（当前对话会保存在「历史」里）"
            disabled={busy || compressing}
            onClick={() => chat.newSession()}
          >
            ＋ 新对话
          </button>
          <div className="ai-head-wrap">
            <button
              className="mini-btn"
              title="对话记录（保存在本机，可随时切换 / 删除）"
              onClick={() => setHistoryOpen((v) => !v)}
            >
              历史{chat.sessions.length ? ` ${chat.sessions.length}` : ""}
            </button>
            {historyOpen && (
              <>
                <div className="ai-history-backdrop" onClick={() => setHistoryOpen(false)} />
                <div className="ai-history-menu">
                  <div className="ai-history-head">
                    <span>对话记录（本机）</span>
                    <button
                      className="mini-btn"
                      disabled={busy || compressing}
                      onClick={() => {
                        chat.newSession();
                        setHistoryOpen(false);
                      }}
                    >
                      ＋ 新对话
                    </button>
                  </div>
                  <div className="ai-history-list">
                    {chat.sessions.length === 0 && <div className="empty-hint small">还没有历史对话</div>}
                    {chat.sessions.map((s) => (
                      <div
                        key={s.id}
                        className={`ai-session-row ${s.id === chat.activeSessionId ? "active" : ""}`}
                      >
                        <button
                          className="ai-session-main"
                          title={s.title}
                          disabled={busy || compressing}
                          onClick={() => {
                            chat.switchSession(s.id);
                            setHistoryOpen(false);
                          }}
                        >
                          <span className="ai-session-title">{s.title}</span>
                          <span className="ai-session-meta">
                            {s.messageCount} 问 · {formatWhen(s.updatedAt)}
                          </span>
                        </button>
                        <button
                          className="icon-btn ai-session-del"
                          title="删除这段对话"
                          disabled={busy || compressing}
                          onClick={(e) => {
                            e.stopPropagation();
                            chat.deleteSession(s.id);
                          }}
                        >
                          ✕
                        </button>
                      </div>
                    ))}
                  </div>
                  <div className="ai-history-foot">
                    <button
                      className="mini-btn"
                      title="清空当前对话（其他历史对话不受影响）"
                      disabled={busy || compressing || items.length === 0}
                      onClick={() => {
                        chat.clear();
                        setHistoryOpen(false);
                      }}
                    >
                      清空当前对话
                    </button>
                  </div>
                </div>
              </>
            )}
          </div>
          <button
            className="mini-btn"
            title="打开设置：AI 接口、模型、权限（信任 / 命令执行）与 MCP 服务器"
            onClick={onOpenSettings}
          >
            设置
          </button>
        </div>
      </div>

      {!configured && (
        <div className="ai-config-hint">
          <span>还没有配置 AI：请在设置中填写 Base URL、API Key 与模型名（默认 OpenAI 兼容格式，也可切换 Anthropic）。</span>
          <button className="mini-btn" onClick={onOpenSettings}>打开设置</button>
        </div>
      )}

      <div className="ai-quick-row">
        <button
          className="ghost-btn small"
          disabled={busy}
          onClick={() => setInput("请检查当前工程（节点/任务/诊断），列出存在的问题与修复建议，不要直接修改文件。")}
        >
          检查工程
        </button>
        <button
          className="ghost-btn small"
          disabled={busy}
          onClick={() => setInput("请读取当前打开的文件，解释它的结构与作用，并指出可能的问题。")}
        >
          解释当前文件
        </button>
        <button
          className="ghost-btn small"
          disabled={busy}
          onClick={() => setInput("请为当前工程新增一个任务（包含 goals、nextMission、email 与对应动作）。如不确定请先提问。")}
        >
          新建任务
        </button>
        {enabledMcp.length > 0 && (
          <button
            className="ghost-btn small"
            disabled={chat.mcpBusy}
            title="重新连接已启用的 MCP 服务器并刷新工具列表"
            onClick={() => void chat.refreshMcp()}
          >
            {chat.mcpBusy ? "MCP 连接中…" : `MCP ${totalMcpTools} 工具`}
          </button>
        )}
      </div>

      {chat.mcpStatus.length > 0 && chat.mcpStatus.some((s) => !s.ok) && (
        <div className="ai-mcp-row">
          {chat.mcpStatus.map((s) => (
            <span
              key={s.serverId}
              className={`ai-mcp-chip ${s.ok ? "ok" : "bad"}`}
              title={s.error ?? `已连接，${s.toolCount} 个工具`}
            >
              {s.ok ? `✓ ${s.name} · ${s.toolCount}` : `⚠ ${s.name} 连接失败`}
            </span>
          ))}
        </div>
      )}

      <div className="ai-messages-wrap">
        <div className="ai-messages" ref={listRef} onScroll={syncScrollState}>
          {items.length === 0 && (
            <div className="empty-hint small">
              描述你想做的扩展功能（创建节点 / 任务 / 动作 / 主题…）。AI 会先读取、搜索工程与诊断再动手；
              修改文件、执行终端命令与调用 MCP 工具前都会弹出确认卡片，由你逐次批准。对话会自动保存在「历史」里，
              上下文过长时会自动压缩成摘要（也可以手动点「压缩上下文」）。
            </div>
          )}
          {items.map((it) => {
            if (it.role === "notice") {
              return (
                <details key={it.id} className="ai-msg ai-msg-notice">
                  <summary>上下文已压缩（较早的 {it.compressedCount ?? 0} 条消息 → 摘要，点击展开）</summary>
                  <pre className="ai-msg-text">{it.text}</pre>
                </details>
              );
            }
            return (
              <div key={it.id} className={`ai-msg ai-msg-${it.role}`}>
                <div className="ai-msg-role">
                  {it.role === "user" ? "你" : it.role === "error" ? "错误" : `AI${it.model ? ` · ${it.model}` : ""}`}
                </div>
                {it.role === "user" && it.refs && it.refs.length > 0 && (
                  <div className="ai-user-refs">
                    {it.refs.map((r) => (
                      <span key={r.id} className="ai-user-ref" title={`${r.kind === "folder" ? "文件夹" : "文件"} ${r.path}`}>
                        @ {r.path}
                      </span>
                    ))}
                  </div>
                )}
                {it.reasoning && (
                  <details className="ai-reasoning">
                    <summary>深度思考过程</summary>
                    <pre>{it.reasoning}</pre>
                  </details>
                )}
                {it.steps && it.steps.length > 0 && (
                  <div className="ai-steps">
                    {it.steps.map((s) => (
                      <div key={s.callId} className={`ai-step ai-step-${s.status}`}>
                        <div className="ai-step-head">
                          <span className={`ai-step-src ${s.source}`}>{s.source === "mcp" ? "MCP" : "工具"}</span>
                          <code className="ai-step-name">
                            {s.source === "mcp" && s.serverName ? `${s.serverName} / ${s.displayName}` : s.displayName}
                          </code>
                          <span className="ai-step-state">{STEP_STATE[s.status]}</span>
                        </div>
                        <div className="ai-step-summary">{s.summary}</div>
                        {s.status === "pending" && (
                          <div className="ai-step-actions">
                            <button className="primary-btn small" onClick={() => chat.approveTool(s.callId, false)}>
                              允许
                            </button>
                            <button
                              className="ghost-btn small"
                              title="本次会话中同一工具不再询问"
                              onClick={() => chat.approveTool(s.callId, true)}
                            >
                              本会话始终允许
                            </button>
                            <button className="ghost-btn small" onClick={() => chat.denyTool(s.callId)}>
                              拒绝
                            </button>
                          </div>
                        )}
                        {s.result && s.status !== "pending" && s.status !== "running" && (
                          <details className="ai-step-result">
                            <summary>{s.status === "denied" ? "已拒绝" : "查看结果"}</summary>
                            <pre>{s.result.length > 4000 ? `${s.result.slice(0, 4000)}…` : s.result}</pre>
                          </details>
                        )}
                      </div>
                    ))}
                  </div>
                )}
                {it.pending && !it.text && !(it.steps && it.steps.length > 0) ? (
                  <div className="ai-msg-text dim">思考中…</div>
                ) : (
                  <>
                    {it.text && <pre className="ai-msg-text">{it.text}</pre>}
                    {it.role === "error" && it.id === lastAssistantId && !busy && (
                      <div className="ai-msg-foot">
                        <span />
                        <span className="ai-msg-actions">
                          <button
                            className="mini-btn ai-copy-btn"
                            title="用上一条提问重新尝试"
                            onClick={() => void chat.regenerate()}
                          >
                            重试
                          </button>
                        </span>
                      </div>
                    )}
                    {it.role === "assistant" &&
                      (it.text || (it.usage && it.usage.total > 0) || (it.id === lastAssistantId && !busy)) && (
                        <div className="ai-msg-foot">
                          <span className="dim small" title={it.usage ? `输入 ${it.usage.prompt} / 输出 ${it.usage.completion}` : ""}>
                            {it.usage && it.usage.total > 0 ? `tokens ${it.usage.total}` : ""}
                          </span>
                          <span className="ai-msg-actions">
                            {it.id === lastAssistantId && !busy && (
                              <button
                                className="mini-btn ai-copy-btn"
                                title="重新生成这条回答（保留你的原始输入与引用）"
                                onClick={() => void chat.regenerate()}
                              >
                                重新生成
                              </button>
                            )}
                            {it.text && (
                              <button
                                className="mini-btn ai-copy-btn"
                                title="复制这条回复"
                                onClick={() => void copyMessage(it)}
                              >
                                {copiedId === it.id ? "已复制" : "复制"}
                              </button>
                            )}
                          </span>
                        </div>
                      )}
                    {it.files && it.files.length > 0 && (
                      <div className="ai-files">
                        {it.files.map((f) => (
                          <div key={f.file} className="ai-file-row">
                            <code>{f.file}</code>
                            <span className="dim small">{Math.max(0, f.text.split("\n").length - 1)} 行</span>
                          </div>
                        ))}
                        <button
                          className="primary-btn small"
                          disabled={!trusted || busy || it.applied}
                          title={trusted ? "写入这些文件并重新分析（旧内容自动记入本地历史）" : "工作区为 Restricted（只读）"}
                          onClick={() => void applyItem(it)}
                        >
                          {it.applied ? "已应用到工程" : trusted ? `应用 ${it.files.length} 个文件` : "工作区只读，无法应用"}
                        </button>
                      </div>
                    )}
                  </>
                )}
              </div>
            );
          })}
        </div>
        {!atBottom && (
          <button
            className="ai-scroll-bottom"
            title="回到最新消息"
            aria-label="滚动到底部"
            onClick={() => scrollToBottom(true)}
          >
            ↓
          </button>
        )}
      </div>

      {(chat.contextStats.messages > 0 || items.length > 0) && (
        <div className="ai-ctx-row">
          <span
            className="ai-ctx-text"
            title="按当前发给模型的上下文估算（中文约 1 字≈1 token，其他约 4 字符≈1 token）；超过阈值会提示自动压缩"
          >
            上下文 {chat.contextStats.messages} 条 · 约 {formatTokens(chat.contextStats.tokens)} tokens
            {chat.contextStats.compressed ? " · 含历史摘要" : ""}
          </span>
          <button
            className="mini-btn"
            disabled={busy || compressing || chat.contextStats.messages < 4}
            title="把较早的对话压缩成摘要并保留最近几条原文，节省上下文；完整记录仍保留在「历史」里"
            onClick={() => void chat.compressContext()}
          >
            {compressing ? "压缩中…" : "压缩上下文"}
          </button>
        </div>
      )}

      <div className="ai-compose">
        {refOpen && (
          <>
            <div
              className="ai-history-backdrop"
              onClick={() => {
                setRefOpen(false);
                setRefQuery("");
              }}
            />
            <div className="ai-ref-menu">
              <div className="ai-ref-head">
                <span>引用上下文（@ 文件 / 文件夹）</span>
                {activeFile && (
                  <button
                    className="mini-btn"
                    title={`引用当前打开的文件：${activeFile}`}
                    onClick={() => chat.addRef("file", activeFile)}
                  >
                    ＋ 当前文件
                  </button>
                )}
              </div>
              <input
                className="ai-ref-search"
                placeholder="搜索文件或文件夹…"
                value={refQuery}
                spellCheck={false}
                onChange={(e) => setRefQuery(e.target.value)}
              />
              <div className="ai-ref-list">
                <RefTree
                  tree={tree}
                  refs={chat.refs}
                  query={refQuery}
                  expanded={expanded}
                  setExpanded={setExpanded}
                  onAdd={(kind, path) => chat.addRef(kind, path)}
                  onRemove={(id) => chat.removeRef(id)}
                />
              </div>
              <div className="ai-ref-foot">
                <span className="dim small">已引用 {chat.refs.length} 项，发送时一并带给 AI</span>
                <button
                  className="mini-btn"
                  onClick={() => {
                    setRefOpen(false);
                    setRefQuery("");
                  }}
                >
                  完成
                </button>
              </div>
            </div>
          </>
        )}
        <div className="ai-ref-toolbar">
          <button
            className={`mini-btn ${refOpen ? "settings-on" : ""}`}
            title="引用工程里的文件或文件夹作为上下文（也可以在输入框里输入 @ 打开）"
            onClick={() => setRefOpen((v) => !v)}
          >
            @ 引用上下文{chat.refs.length ? ` ${chat.refs.length}` : ""}
          </button>
          {chat.refs.length > 0 && (
            <div className="ai-ref-row">
              {chat.refs.map((r) => (
                <span key={r.id} className="ai-ref-chip" title={`${r.kind === "folder" ? "文件夹" : "文件"} ${r.path}`}>
                  @ {r.path}
                  <button
                    aria-label="移除引用"
                    title="移除引用"
                    onClick={() => chat.removeRef(r.id)}
                  >
                    ✕
                  </button>
                </span>
              ))}
            </div>
          )}
        </div>
        <textarea
          className="ai-input"
          rows={2}
          placeholder="描述需求，例如：给目标节点加一个 22 端口的 SSH 破解链；输入 @ 可引用文件；Ctrl+Enter 发送"
          value={input}
          spellCheck={false}
          onChange={(e) => {
            const v = e.target.value;
            // 在开头或空白后输入 @ 时打开引用选择器（模仿 Trae 的 @ 上下文）
            if (v.length > input.length && v.endsWith("@") && (v.length === 1 || /\s/.test(v[v.length - 2]))) {
              setInput(v.slice(0, -1));
              setRefOpen(true);
            } else {
              setInput(v);
            }
          }}
          onKeyDown={(e) => {
            if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
              e.preventDefault();
              void send();
            }
          }}
        />
        <div className="ai-compose-row">
          <label className="check small">
            <input
              type="checkbox"
              checked={useContext}
              onChange={(e) => setUseContext(e.target.checked)}
            />
            附带工程上下文（节点 / 任务 / 诊断 / 当前文件）
          </label>
          {busy ? (
            <button className="ghost-btn small" title="停止生成（在下一轮请求或等待批准处生效）" onClick={() => chat.stop()}>
              ■ 停止
            </button>
          ) : (
            <button
              className="primary-btn small"
              disabled={!input.trim() || compressing}
              onClick={() => void send()}
            >
              发送
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
