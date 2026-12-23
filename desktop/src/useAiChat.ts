import { useEffect, useRef, useState } from "react";
import type { Dispatch, SetStateAction } from "react";
import { api } from "./api";
import { loadAiState, newSessionId, persistAiState, sessionSummary, titleFromItems } from "./aiSessions";
import type { AiSession, AiSessionSummary } from "./aiSessions";
import type { AiMessage, AiToolCall, AiToolDef, FileEdit, FileNode, McpTool } from "./types";
import type { AppSettings, McpServerConfig } from "./settings";

/** 一次工具调用在对话里的展示状态。 */
export interface ToolStep {
  callId: string;
  /** 暴露给模型的工具名（MCP 工具带 mcp__<server>__<tool> 前缀） */
  name: string;
  /** 给人看的名字 */
  displayName: string;
  source: "builtin" | "mcp";
  serverName?: string;
  argumentsText: string;
  /** 一行摘要（读取 xxx / 写入 xxx（N 行） / 执行命令… / MCP 参数摘要…） */
  summary: string;
  requiresApproval: boolean;
  status: "pending" | "running" | "done" | "error" | "denied";
  result?: string;
}

export interface ChatUsage {
  prompt: number;
  completion: number;
  total: number;
}

/** 用户在输入框里显式引用的上下文（@ 文件 / @ 文件夹）。 */
export interface ContextRef {
  /** `${kind}:${path}`，可直接用于去重与 key */
  id: string;
  kind: "file" | "folder";
  path: string;
}

export interface ChatItem {
  id: number;
  role: "user" | "assistant" | "error" | "notice";
  text: string;
  files?: FileEdit[];
  applied?: boolean;
  model?: string;
  pending?: boolean;
  /** 本轮回答中模型请求过的工具调用（按顺序展示，可批准 / 拒绝） */
  steps?: ToolStep[];
  /** 模型返回的推理过程（DeepSeek reasoner 的 reasoning_content / Anthropic thinking） */
  reasoning?: string;
  /** 本轮累计 token 用量（若接口返回 usage） */
  usage?: ChatUsage;
  /** role = "notice" 时：被压缩掉的旧消息条数 */
  compressedCount?: number;
  /** 用户消息里显式引用的上下文（用于界面展示与重新生成） */
  refs?: ContextRef[];
}

export interface McpServerStatus {
  serverId: string;
  name: string;
  ok: boolean;
  toolCount: number;
  error?: string;
}

export interface AiContextStats {
  /** 发给模型的上下文消息条数 */
  messages: number;
  /** 估算 token（中文按 1 字≈1 token、其他按 4 字符≈1 token） */
  tokens: number;
  /** 是否已包含历史摘要（发生过上下文压缩） */
  compressed: boolean;
}

export interface AiChatController {
  items: ChatItem[];
  input: string;
  setInput: Dispatch<SetStateAction<string>>;
  busy: boolean;
  useContext: boolean;
  setUseContext: Dispatch<SetStateAction<boolean>>;
  clear: () => void;
  send: (override?: string) => Promise<void>;
  applyItem: (item: ChatItem) => Promise<void>;
  /** 停止当前生成（在下一轮请求或等待批准处生效） */
  stop: () => void;
  /** 重新生成最近一次回答（保留用户原始输入与引用） */
  regenerate: () => Promise<void>;
  /** 输入框引用的上下文（@ 文件 / 文件夹） */
  refs: ContextRef[];
  addRef: (kind: "file" | "folder", path: string) => void;
  removeRef: (id: string) => void;
  clearRefs: () => void;
  /** 批准一次等待中的工具调用；remember = 本次会话内同一工具不再询问 */
  approveTool: (callId: string, remember: boolean) => void;
  denyTool: (callId: string) => void;
  /** 最近一次探测 MCP 服务器的结果（用于面板状态条） */
  mcpStatus: McpServerStatus[];
  mcpBusy: boolean;
  refreshMcp: () => Promise<void>;
  /** 上下文占用与手动压缩 */
  contextStats: AiContextStats;
  compressContext: () => Promise<void>;
  compressing: boolean;
  /** 对话记录（多会话持久化在本机） */
  sessions: AiSessionSummary[];
  activeSessionId: string;
  newSession: () => void;
  switchSession: (id: string) => void;
  deleteSession: (id: string) => void;
}

interface Options {
  settings: AppSettings;
  /** 工作区是否可信（可信才能把 AI 输出写回磁盘 / 自动批准写入）。 */
  trusted: boolean;
  /** 工程上下文摘要（节点 / 任务 / 诊断 / 当前文件），由 App 组装。 */
  contextText: string;
  workspaceTree: FileNode | null;
  /** 读工程内文件（优先取未保存缓冲区，其次读盘）。 */
  readFile: (rel: string) => Promise<string>;
  /** 重新分析并返回诊断 / 体检摘要文本。 */
  getDiagnostics: () => Promise<string>;
  onApplyFiles: (files: FileEdit[]) => Promise<boolean> | boolean;
  onToast: (msg: string, kind?: "info" | "error" | "ok") => void;
}

interface McpBinding {
  exposed: string;
  server: McpServerConfig;
  tool: McpTool;
}

interface BuiltinResult {
  text: string;
  isError: boolean;
}

const FILE_RE = /```file:([^\s`]+)\s*\r?\n([\s\S]*?)```/g;
const MAX_ROUNDS = 8;
const MAX_HISTORY = 60;
const READ_LIMIT = 20000;
const LIST_LIMIT = 400;
const AUTO_COMPRESS_CHARS = 26000;
const AUTO_COMPRESS_MESSAGES = 30;
const COMPRESS_KEEP = 6;
const SUMMARY_PREFIX = "【历史对话摘要";

/** 只读权限模式下允许的工具名（其余内置/ MCP 工具一律不提供给模型）。 */
const READONLY_TOOL_NAMES = new Set(["list_files", "read_file", "search_project", "get_diagnostics"]);

/** 内置只读工具 + write_file（终端命令 run_command 单独定义）。 */
const BUILTIN_TOOLS: AiToolDef[] = [
  {
    name: "list_files",
    description: "列出当前 Hacknet 扩展工程里的文件路径（可用 dir 前缀过滤，如 nodes 或 missions/）。",
    parameters: {
      type: "object",
      properties: {
        dir: { type: "string", description: "目录前缀，留空列出全部文件" },
      },
      required: [],
    },
  },
  {
    name: "read_file",
    description: "读取工程内某个文件的完整文本内容（相对路径，如 nodes/MyNode.xml 或 ExtensionInfo.xml）。",
    parameters: {
      type: "object",
      properties: {
        path: { type: "string", description: "工程内相对路径" },
      },
      required: ["path"],
    },
  },
  {
    name: "search_project",
    description: "在当前工程所有文本文件中搜索关键字，返回 文件:行号: 命中行。",
    parameters: {
      type: "object",
      properties: {
        query: { type: "string", description: "要搜索的文本（区分大小写可选）" },
        case_sensitive: { type: "boolean", description: "是否区分大小写，默认 false" },
      },
      required: ["query"],
    },
  },
  {
    name: "get_diagnostics",
    description: "重新分析当前工程，返回诊断（错误 / 警告 / 提示）、发布前体检结论与未解析引用。",
    parameters: { type: "object", properties: {}, required: [] },
  },
  {
    name: "write_file",
    description:
      "新建或覆盖工程内的一个文件（必须提交完整文件内容）。默认会请用户批准（可在 AI 权限设置里仅在 Trusted 工作区自动批准）；写入前自动把旧内容记入本地备份，写入后自动重新分析。",
    parameters: {
      type: "object",
      properties: {
        path: { type: "string", description: "工程内相对路径，如 missions/NewMission.xml" },
        content: { type: "string", description: "完整文件内容（UTF-8 文本）" },
      },
      required: ["path", "content"],
    },
  },
];

const RUN_COMMAND_TOOL: AiToolDef = {
  name: "run_command",
  description:
    "在当前扩展工程根目录执行一条终端命令（cmd /C 或 sh -c，30 秒超时），返回退出码与 stdout/stderr。仅在用户于设置中开启命令权限后可用，每次执行仍需用户批准。优先使用内置文件与诊断工具，不要执行危险或破坏性命令。",
  parameters: {
    type: "object",
    properties: {
      command: { type: "string", description: "完整命令行，在工程根目录执行" },
      reason: { type: "string", description: "为什么要执行这条命令（给用户看）" },
    },
    required: ["command"],
  },
};

/** 从 AI 回复中提取 ```file:相对路径 ... ``` 代码块（模型不支持工具调用时的回退格式）。 */
function parseFiles(text: string): FileEdit[] {
  const out: FileEdit[] = [];
  FILE_RE.lastIndex = 0;
  let m: RegExpExecArray | null;
  while ((m = FILE_RE.exec(text))) {
    const file = m[1].trim().replace(/\\/g, "/");
    let body = m[2].replace(/\r\n/g, "\n");
    if (!body.endsWith("\n")) body += "\n";
    if (!file || file.includes("..") || file.startsWith("/") || out.some((f) => f.file === file)) continue;
    out.push({ file, text: body });
  }
  return out;
}

function sanitizeName(raw: string): string {
  return raw.replace(/[^a-zA-Z0-9_-]/g, "_");
}

function normalizeRel(raw: string): string | null {
  const rel = raw.trim().replace(/\\/g, "/").replace(/^\.\//, "");
  if (!rel) return null;
  if (rel.startsWith("/") || rel.includes(":")) return null;
  if (rel.split("/").some((seg) => seg === "..")) return null;
  return rel;
}

function collectFiles(node: FileNode | null, out: string[]): void {
  if (!node) return;
  if (!node.is_dir && node.path) out.push(node.path);
  for (const child of node.children) collectFiles(child, out);
}

function trimHistory(messages: AiMessage[], max: number): AiMessage[] {
  if (messages.length <= max) return messages;
  let start = messages.length - max;
  // 从一条真正的 user 消息开始，避免把 assistant(tool_calls) 与其后的 tool 结果拆开
  while (start < messages.length && messages[start].role !== "user") start++;
  return start < messages.length ? messages.slice(start) : messages.slice(-max);
}

function argsBrief(args: Record<string, unknown>): string {
  const text = JSON.stringify(args);
  return text.length > 120 ? `${text.slice(0, 120)}…` : text;
}

function messageChars(m: AiMessage): number {
  let n = m.content.length;
  if (m.tool_calls) {
    for (const c of m.tool_calls) n += c.name.length + c.arguments.length + 20;
  }
  return n;
}

function estimateTokens(messages: AiMessage[]): number {
  let tokens = 0;
  for (const m of messages) {
    const text = m.content + (m.tool_calls?.map((c) => c.arguments).join(" ") ?? "");
    const cjk = (text.match(/[\u3000-\u303f\u3400-\u9fff\uf900-\ufaff\uff00-\uffef]/g) ?? []).length;
    tokens += cjk + Math.ceil(Math.max(0, text.length - cjk) / 4);
  }
  return tokens;
}

function shouldAutoCompress(messages: AiMessage[]): boolean {
  if (messages.length > AUTO_COMPRESS_MESSAGES) return true;
  return messages.reduce((n, m) => n + messageChars(m), 0) > AUTO_COMPRESS_CHARS;
}

/** 把历史切成「较早（待摘要）」与「保留（原文）」两段，保留段不会从 tool 结果开头。 */
function splitForCompression(
  messages: AiMessage[],
  keepTarget: number,
): { older: AiMessage[]; kept: AiMessage[] } | null {
  if (messages.length < 4) return null;
  // 短对话按一半切，长对话最多保留 keepTarget 条，保证总能压缩掉前面的部分
  const target = Math.min(keepTarget, Math.max(2, Math.floor(messages.length / 2)));
  let start = Math.max(1, messages.length - target);
  const lower = Math.max(1, messages.length - target * 2);
  for (let i = start; i >= lower; i -= 1) {
    if (messages[i].role === "user" && !messages[i].content.startsWith(SUMMARY_PREFIX)) {
      start = i;
      break;
    }
  }
  // 不能从孤立的 tool 结果开始（会破坏 tool_calls → tool 的配对）
  while (start > 1 && messages[start].role === "tool") {
    start -= 1;
    while (start > 1 && messages[start].role !== "user" && messages[start].role !== "assistant") start -= 1;
  }
  if (start <= 0) return null;
  return { older: messages.slice(0, start), kept: messages.slice(start) };
}

function transcriptOf(messages: AiMessage[]): string {
  const lines: string[] = [];
  for (const m of messages) {
    if (m.role === "user") {
      if (m.content.startsWith(SUMMARY_PREFIX)) {
        lines.push(`[已有历史摘要] ${m.content.slice(0, 1600)}`);
      } else {
        lines.push(`[用户] ${m.content.slice(0, 2600)}`);
      }
    } else if (m.role === "assistant") {
      const tools = m.tool_calls
        ?.map((c) => `${c.name}(${c.arguments.slice(0, 300)})`)
        .join("; ");
      if (tools) lines.push(`[AI 调用工具] ${tools}`);
      if (m.content.trim()) lines.push(`[AI] ${m.content.slice(0, 2600)}`);
    } else if (m.role === "tool") {
      lines.push(`[工具 ${m.name ?? ""} 结果] ${m.content.slice(0, 700)}`);
    }
  }
  return lines.join("\n").slice(0, 30000);
}

function compressionPrompt(transcript: string): string {
  return `请把下面这段 Hacknet 扩展开发对话压缩成结构化中文摘要，供后续继续对话使用。
要求：
- 保留用户已确认的需求与约束、已读取或修改的文件路径、关键节点 id / mission id / flag 名 / 执行过的命令、已完成的改动、尚未解决的问题与下一步计划；
- 工具调用只记录结论，不要粘贴大段文件内容；
- 不要编造对话里没有的信息，不要寒暄，控制在 600 字以内。
对话记录：
${transcript}`;
}

/** 内置 AI 助手状态（对话、工具批准、上下文压缩、多会话记录、MCP 工具缓存）。
 * 放在 App 层而不是面板内部：停靠面板被拖动 / 合并 / 切换布局时不会丢对话。 */
export function useAiChat({
  settings,
  trusted,
  contextText,
  workspaceTree,
  readFile,
  getDiagnostics,
  onApplyFiles,
  onToast,
}: Options): AiChatController {
  const bootRef = useRef<ReturnType<typeof loadAiState> | null>(null);
  if (!bootRef.current) bootRef.current = loadAiState();
  const boot = bootRef.current;

  const [items, setItems] = useState<ChatItem[]>(boot.items);
  const itemsRef = useRef(items);
  itemsRef.current = items;
  const [apiMessages, setApiMessages] = useState<AiMessage[]>(boot.apiMessages);
  const apiMessagesRef = useRef(apiMessages);
  apiMessagesRef.current = apiMessages;
  const [input, setInput] = useState("");
  const [refs, setRefs] = useState<ContextRef[]>([]);
  const [busy, setBusy] = useState(false);
  const [compressing, setCompressing] = useState(false);
  const [useContext, setUseContext] = useState(true);
  const nextIdRef = useRef(boot.items.reduce((m, it) => Math.max(m, it.id), 0) + 1);
  const nextId = () => nextIdRef.current++;

  const [sessions, setSessions] = useState<AiSession[]>(boot.sessions);
  const sessionsRef = useRef(sessions);
  sessionsRef.current = sessions;
  const [activeId, setActiveId] = useState<string>(boot.activeId);
  const activeIdRef = useRef(activeId);
  activeIdRef.current = activeId;

  const [mcpStatus, setMcpStatus] = useState<McpServerStatus[]>([]);
  const [mcpBusy, setMcpBusy] = useState(false);
  const mcpBindingsRef = useRef<McpBinding[]>([]);
  const mcpCacheKeyRef = useRef<string | null>(null);

  /** 等待用户批准的工具调用：callId → resolve */
  const pendingApprovalsRef = useRef(new Map<string, (approved: boolean) => void>());
  const pendingToolKeyRef = useRef(new Map<string, string>());
  /** 本次会话内已勾选「始终允许」的工具名 */
  const alwaysAllowRef = useRef(new Set<string>());
  const stopRef = useRef(false);

  const configured = Boolean(settings.aiApiKey.trim() && settings.aiModel.trim() && settings.aiBaseUrl.trim());

  const aiConfig = {
    provider: settings.aiProvider,
    base_url: settings.aiBaseUrl.trim(),
    api_key: settings.aiApiKey.trim(),
    model: settings.aiModel.trim(),
    max_tokens: settings.aiMaxTokens,
  };

  // ---- 对话记录持久化（防抖 250ms，写入失败静默忽略） ----
  useEffect(() => {
    const timer = window.setTimeout(() => {
      const id = activeIdRef.current;
      setSessions((prev) => {
        const others = prev.filter((s) => s.id !== id);
        if (items.length === 0) {
          persistAiState(others, id);
          return others;
        }
        const existing = prev.find((s) => s.id === id);
        const now = Date.now();
        const session: AiSession = {
          id,
          title: titleFromItems(items),
          createdAt: existing?.createdAt ?? now,
          updatedAt: now,
          items,
          apiMessages,
        };
        const next = [session, ...others].sort((a, b) => b.updatedAt - a.updatedAt);
        persistAiState(next, id);
        return next;
      });
    }, 250);
    return () => window.clearTimeout(timer);
  }, [items, apiMessages, activeId]);

  const resetRuntime = () => {
    pendingApprovalsRef.current.clear();
    pendingToolKeyRef.current.clear();
    alwaysAllowRef.current.clear();
    stopRef.current = false;
    setInput("");
    setRefs([]);
  };

  const addRef = (kind: "file" | "folder", path: string) => {
    const id = `${kind}:${path}`;
    setRefs((prev) => (prev.some((r) => r.id === id) ? prev : [...prev, { id, kind, path }]));
  };
  const removeRef = (id: string) => setRefs((prev) => prev.filter((r) => r.id !== id));
  const clearRefs = () => setRefs([]);

  const clear = () => {
    if (busy || compressing) return;
    resetRuntime();
    setItems([]);
    setApiMessages([]);
    apiMessagesRef.current = [];
    nextIdRef.current = 1;
  };

  const newSession = () => {
    if (busy || compressing) return;
    resetRuntime();
    const id = newSessionId();
    setActiveId(id);
    activeIdRef.current = id;
    setItems([]);
    setApiMessages([]);
    apiMessagesRef.current = [];
    nextIdRef.current = 1;
  };

  const switchSession = (id: string) => {
    if (busy || compressing || id === activeIdRef.current) return;
    const target = sessionsRef.current.find((s) => s.id === id);
    if (!target) return;
    resetRuntime();
    setActiveId(id);
    activeIdRef.current = id;
    setItems(target.items);
    setApiMessages(target.apiMessages);
    apiMessagesRef.current = target.apiMessages;
    nextIdRef.current = target.items.reduce((m, it) => Math.max(m, it.id), 0) + 1;
  };

  const deleteSession = (id: string) => {
    if (busy || compressing) return;
    const next = sessionsRef.current.filter((s) => s.id !== id);
    sessionsRef.current = next;
    setSessions(next);
    if (activeIdRef.current === id) {
      persistAiState(next, "");
      resetRuntime();
      const nid = newSessionId();
      setActiveId(nid);
      activeIdRef.current = nid;
      setItems([]);
      setApiMessages([]);
      apiMessagesRef.current = [];
      nextIdRef.current = 1;
    } else {
      persistAiState(next, activeIdRef.current);
    }
  };

  // ---- MCP 工具发现 ----
  const mcpConfigKey = JSON.stringify(
    settings.mcpServers
      .filter((s) => s.enabled)
      .map((s) => ({ id: s.id, transport: s.transport, command: s.command, url: s.url, env: s.env, headers: s.headers })),
  );

  const discoverMcp = async (force: boolean) => {
    if (!force && mcpCacheKeyRef.current === mcpConfigKey) return;
    mcpCacheKeyRef.current = mcpConfigKey;
    const servers = settings.mcpServers.filter(
      (s) => s.enabled && (s.transport === "http" ? s.url.trim() : s.command.trim()),
    );
    if (servers.length === 0) {
      mcpBindingsRef.current = [];
      setMcpStatus([]);
      return;
    }
    setMcpBusy(true);
    try {
      const probed = await Promise.all(
        servers.map(async (server) => {
          try {
            const tools = await api.mcpProbe(server);
            return { server, tools, error: undefined as string | undefined };
          } catch (e) {
            return { server, tools: [] as McpTool[], error: String(e) };
          }
        }),
      );
      const bindings: McpBinding[] = [];
      const statuses: McpServerStatus[] = [];
      const used = new Set<string>();
      for (const r of probed) {
        statuses.push({
          serverId: r.server.id,
          name: r.server.name,
          ok: !r.error,
          toolCount: r.tools.length,
          error: r.error,
        });
        for (const tool of r.tools) {
          let exposed = `mcp__${sanitizeName(r.server.id)}__${sanitizeName(tool.name)}`;
          if (exposed.length > 60) exposed = exposed.slice(0, 60);
          let n = 1;
          const base = exposed;
          while (used.has(exposed)) {
            exposed = `${base.slice(0, 56)}_${n}`;
            n += 1;
          }
          used.add(exposed);
          bindings.push({ exposed, server: r.server, tool });
        }
      }
      mcpBindingsRef.current = bindings;
      setMcpStatus(statuses);
      const failed = statuses.filter((s) => !s.ok);
      if (failed.length) {
        onToast(`MCP 服务器连接失败：${failed.map((s) => s.name).join("、")}（详见 AI 面板状态）`, "error");
      }
    } finally {
      setMcpBusy(false);
    }
  };

  const refreshMcp = async () => {
    await discoverMcp(true);
  };

  // ---- 工具批准 ----
  const approveTool = (callId: string, remember: boolean) => {
    if (remember) {
      const key = pendingToolKeyRef.current.get(callId);
      if (key) alwaysAllowRef.current.add(key);
    }
    const resolve = pendingApprovalsRef.current.get(callId);
    if (resolve) {
      pendingApprovalsRef.current.delete(callId);
      resolve(true);
    }
  };

  const denyTool = (callId: string) => {
    const resolve = pendingApprovalsRef.current.get(callId);
    if (resolve) {
      pendingApprovalsRef.current.delete(callId);
      resolve(false);
    }
  };

  const stop = () => {
    if (!busy) return;
    stopRef.current = true;
    for (const resolve of pendingApprovalsRef.current.values()) resolve(false);
    pendingApprovalsRef.current.clear();
  };

  const waitApproval = (callId: string) =>
    new Promise<boolean>((resolve) => {
      pendingApprovalsRef.current.set(callId, resolve);
    });

  // ---- 上下文压缩 ----
  const summarizeAndApply = async (baseMessages: AiMessage[], addNotice: boolean): Promise<boolean> => {
    const split = splitForCompression(baseMessages, COMPRESS_KEEP);
    if (!split) return false;
    const res = await api.aiChat(
      { ...aiConfig },
      [{ role: "user", content: compressionPrompt(transcriptOf(split.older)) }],
      [],
    );
    const summary = res.text.trim();
    if (!summary) throw new Error("模型没有返回摘要内容");
    const summaryMsg: AiMessage = {
      role: "user",
      content: `${SUMMARY_PREFIX}（较早的 ${split.older.length} 条消息已压缩）】\n${summary}`,
    };
    const nextHistory = [summaryMsg, ...split.kept];
    apiMessagesRef.current = nextHistory;
    setApiMessages(nextHistory);
    if (addNotice) {
      const notice: ChatItem = {
        id: nextId(),
        role: "notice",
        text: summary,
        compressedCount: split.older.length,
      };
      setItems((prev) => [...prev, notice]);
    }
    return true;
  };

  const compressContext = async () => {
    if (busy || compressing) return;
    const base = apiMessagesRef.current;
    if (base.length < 4) {
      onToast("当前对话还太短，不需要压缩上下文", "info");
      return;
    }
    setCompressing(true);
    try {
      const ok = await summarizeAndApply(base, true);
      if (ok) onToast("已压缩较早的对话：保留摘要 + 最近几条消息", "ok");
      else onToast("可压缩的历史不足（需要更早的消息）", "info");
    } catch (e) {
      onToast(`压缩上下文失败：${String(e)}`, "error");
    } finally {
      setCompressing(false);
    }
  };

  // ---- 内置工具执行 ----
  const executeBuiltin = async (name: string, args: Record<string, unknown>): Promise<BuiltinResult> => {
    switch (name) {
      case "list_files": {
        const files: string[] = [];
        collectFiles(workspaceTree, files);
        const dir = String(args.dir ?? "")
          .trim()
          .replace(/\\/g, "/")
          .replace(/^\/+|\/+$/g, "")
          .toLowerCase();
        const list = dir ? files.filter((f) => f.toLowerCase().startsWith(dir + "/") || f.toLowerCase() === dir) : files;
        if (list.length === 0) return { text: dir ? `目录 ${dir} 下没有文件。` : "工程里没有文件。", isError: false };
        const slice = list.slice(0, LIST_LIMIT);
        const more = list.length > LIST_LIMIT ? `\n…其余 ${list.length - LIST_LIMIT} 个文件省略` : "";
        return { text: `工程文件（${list.length} 个）：\n${slice.join("\n")}${more}`, isError: false };
      }
      case "read_file": {
        const rel = normalizeRel(String(args.path ?? ""));
        if (!rel) return { text: `非法路径：${String(args.path ?? "")}（必须使用工程内相对路径，且不能包含 ..）`, isError: true };
        const text = await readFile(rel);
        const truncated = text.length > READ_LIMIT;
        const body = truncated ? `${text.slice(0, READ_LIMIT)}\n…（已截断，原文件共 ${text.length} 字符）` : text;
        const lines = text.split("\n").length;
        return { text: `文件 ${rel}（${lines} 行）：\n${body}`, isError: false };
      }
      case "search_project": {
        const query = String(args.query ?? "").trim();
        if (!query) return { text: "缺少搜索关键字 query。", isError: true };
        const caseSensitive = Boolean(args.case_sensitive);
        const res = await api.textSearch(query, caseSensitive, 80);
        if (res.hits.length === 0) return { text: `没有找到「${query}」的匹配（扫描 ${res.files_scanned} 个文件）。`, isError: false };
        const lines = res.hits.map((h) => `${h.file}:${h.line}: ${h.text.trim()}`);
        const tail = res.truncated ? `\n…共 ${res.total} 处匹配，仅显示前 ${res.hits.length} 处` : "";
        return { text: lines.join("\n") + tail, isError: false };
      }
      case "get_diagnostics":
        return { text: await getDiagnostics(), isError: false };
      case "write_file": {
        if (settings.aiPermission === "readonly") {
          return {
            text: "当前 AI 权限为「只读」，已禁止写入文件。可在 AI 面板顶部的权限菜单或设置里切换为「手动批准 / 全信任」。",
            isError: true,
          };
        }
        const rel = normalizeRel(String(args.path ?? ""));
        if (!rel) return { text: `非法路径：${String(args.path ?? "")}（必须使用工程内相对路径，且不能包含 ..）`, isError: true };
        const content = typeof args.content === "string" ? args.content : null;
        if (content == null) return { text: "write_file 需要字符串类型的 content（完整文件内容）。", isError: true };
        const ok = await onApplyFiles([{ file: rel, text: content }]);
        if (!ok) {
          return { text: `写入 ${rel} 失败：工作区为 Restricted（只读）或写入被拒绝。`, isError: true };
        }
        return { text: `已写入 ${rel}（${content.split("\n").length} 行）并重新分析工程。`, isError: false };
      }
      case "run_command": {
        if (settings.aiPermission === "readonly") {
          return {
            text: "当前 AI 权限为「只读」，已禁止执行终端命令。可在 AI 面板顶部的权限菜单或设置里切换为「手动批准 / 全信任」。",
            isError: true,
          };
        }
        if (!trusted) {
          return {
            text: "工作区为 Restricted（只读）：请先点击顶栏 RESTRICTED 切换为 Trusted 再执行终端命令。",
            isError: true,
          };
        }
        const command = String(args.command ?? "").trim();
        if (!command) return { text: "缺少要执行的 command。", isError: true };
        const res = await api.workspaceRunCommand(command, 30000);
        const parts: string[] = [];
        parts.push(res.timed_out ? "命令超时（30 秒）已被终止。" : `退出码：${res.exit_code ?? "未知（可能被信号终止）"}`);
        if (res.stdout.trim()) parts.push(`stdout:\n${res.stdout.trim()}`);
        if (res.stderr.trim()) parts.push(`stderr:\n${res.stderr.trim()}`);
        if (!res.stdout.trim() && !res.stderr.trim()) parts.push("（没有输出）");
        return { text: parts.join("\n"), isError: res.timed_out || (res.exit_code ?? 1) !== 0 };
      }
      default:
        return {
          text: `未知工具：${name}。可用工具：${[...READONLY_TOOL_NAMES, "write_file", "run_command"].join(" / ")} 以及已列出的 MCP 工具（受当前 AI 权限限制）。`,
          isError: true,
        };
    }
  };

  // ---- 发送 / 代理循环 ----
  const send = async (
    override?: string,
    internal?: { refsForRun?: ContextRef[]; baseMessages?: AiMessage[] },
  ) => {
    const prompt = (override ?? input).trim();
    if (!prompt || busy || compressing) return;
    if (!configured) {
      setItems((prev) => [
        ...prev,
        {
          id: nextId(),
          role: "error",
          text: "尚未配置 AI：请在「设置 → AI 助手」中填写 Base URL、API Key 与模型名（默认 OpenAI 兼容，也可切 Anthropic）。",
        },
      ]);
      onToast("请先在设置中配置 AI 助手", "info");
      return;
    }
    if (!override) setInput("");
    if (!internal) setRefs([]);
    stopRef.current = false;
    setBusy(true);

    let draftSteps: ToolStep[] = [];
    let draftId = -1;
    const patchDraft = (patch: Partial<ChatItem>) => {
      setItems((prev) => prev.map((it) => (it.id === draftId ? { ...it, ...patch } : it)));
    };
    const patchSteps = (mut: (steps: ToolStep[]) => ToolStep[]) => {
      draftSteps = mut(draftSteps);
      setItems((prev) => prev.map((it) => (it.id === draftId ? { ...it, steps: draftSteps } : it)));
    };
    const updateStep = (callId: string, patch: Partial<ToolStep>) => {
      patchSteps((steps) => steps.map((s) => (s.callId === callId ? { ...s, ...patch } : s)));
    };

    try {
      // 自动上下文压缩：在追加本轮用户消息之前处理，保持历史结构完整（重新生成时不重复压缩）
      if (!internal && settings.aiAutoCompress && shouldAutoCompress(apiMessagesRef.current)) {
        setCompressing(true);
        try {
          const compressed = await summarizeAndApply(apiMessagesRef.current, true);
          if (compressed) onToast("上下文较长，已自动压缩较早的对话并保留摘要", "info");
        } catch {
          /* 压缩失败不影响正常对话 */
        } finally {
          setCompressing(false);
        }
      }

      const activeRefs = internal?.refsForRun ?? refs;
      const context = useContext ? contextText : "";
      let refBlock = "";
      if (activeRefs.length > 0) {
        const parts: string[] = [];
        for (const r of activeRefs) {
          if (r.kind === "file") {
            try {
              const text = await readFile(r.path);
              const limit = 8000;
              const body =
                text.length > limit ? `${text.slice(0, limit)}\n…（已截断，原文件共 ${text.length} 字符）` : text;
              parts.push(`### 文件 ${r.path}\n\`\`\`\n${body}\n\`\`\``);
            } catch (e) {
              parts.push(`### 文件 ${r.path}\n（读取失败：${String(e)}）`);
            }
          } else {
            const files: string[] = [];
            collectFiles(workspaceTree, files);
            const prefix = `${r.path.replace(/\/+$/, "")}/`;
            const list = files.filter((f) => f === r.path || f.startsWith(prefix));
            parts.push(
              `### 文件夹 ${r.path}（${list.length} 个文件；可用 read_file 读取）\n${list.slice(0, 200).join("\n")}`,
            );
          }
        }
        refBlock = `【用户引用的上下文】\n${parts.join("\n\n")}`;
      }
      const sections: string[] = [];
      if (context.trim()) sections.push(`【当前工程上下文】\n${context}`);
      if (refBlock) sections.push(refBlock);
      sections.push(`【用户需求】\n${prompt}`);
      const content = sections.length > 1 ? sections.join("\n\n") : prompt;
      const userItem: ChatItem = {
        id: nextId(),
        role: "user",
        text: prompt,
        refs: activeRefs.length ? activeRefs : undefined,
      };
      draftId = nextId();
      setItems((prev) => [...prev, userItem, { id: draftId, role: "assistant", text: "", pending: true, steps: [] }]);

      const permMode = settings.aiPermission ?? "manual";
      const readonlyMode = permMode === "readonly";
      const fullTrust = permMode === "full";
      if (!readonlyMode) await discoverMcp(false);
      const mcpDefs: AiToolDef[] = readonlyMode
        ? []
        : mcpBindingsRef.current.map((b) => ({
            name: b.exposed,
            description: `[MCP 服务器 ${b.server.name}] ${b.tool.description || b.tool.name}`,
            parameters:
              b.tool.input_schema && typeof b.tool.input_schema === "object"
                ? b.tool.input_schema
                : { type: "object", properties: {} },
          }));
      const builtinDefs: AiToolDef[] = readonlyMode
        ? BUILTIN_TOOLS.filter((t) => READONLY_TOOL_NAMES.has(t.name))
        : [...BUILTIN_TOOLS, RUN_COMMAND_TOOL];
      const toolDefs: AiToolDef[] = [...builtinDefs, ...mcpDefs];
      let toolsEnabled = toolDefs.length > 0;
      const allowedBuiltinNames = new Set(builtinDefs.map((t) => t.name));

      const userMsg: AiMessage = { role: "user", content };
      const baseHistory = internal?.baseMessages ?? apiMessagesRef.current;
      let history: AiMessage[] = trimHistory([...baseHistory, userMsg], MAX_HISTORY);

      let finalText = "";
      let draftReasoning = "";
      const usageTotal: ChatUsage = { prompt: 0, completion: 0, total: 0 };
      const addUsage = (usage: Record<string, unknown> | null | undefined) => {
        if (!usage) return;
        const p = Number(usage.prompt_tokens ?? usage.input_tokens ?? 0) || 0;
        const c = Number(usage.completion_tokens ?? usage.output_tokens ?? 0) || 0;
        const t = Number(usage.total_tokens ?? p + c) || 0;
        usageTotal.prompt += p;
        usageTotal.completion += c;
        usageTotal.total += t;
      };
      let usedTools = false;
      let sawAssistant = false;
      let stopped = false;
      const stopNote = () =>
        patchDraft({
          pending: false,
          text: `${finalText}${finalText ? "\n\n" : ""}（已手动停止生成）`,
          reasoning: draftReasoning || undefined,
          usage: usageTotal.total ? { ...usageTotal } : undefined,
        });

      for (let round = 1; round <= MAX_ROUNDS; round += 1) {
        if (stopRef.current) {
          stopped = true;
          stopNote();
          break;
        }
        let res;
        try {
          res = await api.aiChat(aiConfig, history, toolsEnabled ? toolDefs : []);
        } catch (e) {
          // 某些 OpenAI 兼容端点不支持 tools 参数：第一次就报错时回退为无工具模式
          const msg = String(e);
          if (toolsEnabled && !usedTools && round === 1 && /tool|function|工具|unsupported|not support|invalid/i.test(msg)) {
            toolsEnabled = false;
            res = await api.aiChat(aiConfig, history, []);
          } else {
            throw e;
          }
        }
        if (res.text.trim()) {
          finalText = finalText ? `${finalText}\n\n${res.text}` : res.text;
        }
        if (res.reasoning?.trim()) {
          draftReasoning = draftReasoning ? `${draftReasoning}\n\n${res.reasoning}` : res.reasoning;
        }
        addUsage(res.usage);
        patchDraft({
          text: finalText,
          reasoning: draftReasoning || undefined,
          usage: usageTotal.total ? { ...usageTotal } : undefined,
          model: res.model ?? undefined,
        });
        if (stopRef.current) {
          // 请求返回后已点停止：保留已有文本并把本轮补进历史
          if (res.text.trim()) {
            history = [...history, { role: "assistant", content: res.text }];
            setApiMessages(trimHistory(history, MAX_HISTORY));
          }
          stopped = true;
          stopNote();
          break;
        }
        const calls = res.tool_calls ?? [];
        if (calls.length === 0) {
          const files = parseFiles(finalText);
          const assistantMsg: AiMessage = { role: "assistant", content: res.text || finalText };
          history = [...history, assistantMsg];
          setApiMessages(trimHistory(history, MAX_HISTORY));
          patchDraft({
            text: finalText,
            reasoning: draftReasoning || undefined,
            usage: usageTotal.total ? { ...usageTotal } : undefined,
            files: files.length ? files : undefined,
            model: res.model ?? undefined,
            pending: false,
          });
          sawAssistant = true;
          break;
        }

        usedTools = true;
        history = [
          ...history,
          {
            role: "assistant",
            content: res.text || "",
            tool_calls: calls.map((c) => ({ id: c.id, name: c.name, arguments: c.arguments })),
          },
        ];

        for (const call of calls) {
          const binding = mcpBindingsRef.current.find((b) => b.exposed === call.name);
          const rawArgs = call.arguments || "{}";
          let argsObj: Record<string, unknown> = {};
          let argErr: string | null = null;
          try {
            const parsed = JSON.parse(rawArgs);
            if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
              argsObj = parsed as Record<string, unknown>;
            } else {
              argErr = "参数不是 JSON 对象";
            }
          } catch (e) {
            argErr = String(e);
          }

          const builtinApproval = call.name === "write_file" || call.name === "run_command";
          let summary: string;
          if (binding) {
            summary = `${binding.tool.name} · ${argsBrief(argsObj)}`;
          } else {
            switch (call.name) {
              case "list_files":
                summary = argsObj.dir ? `列出 ${String(argsObj.dir)} 下的文件` : "列出工程文件";
                break;
              case "read_file":
                summary = `读取 ${String(argsObj.path ?? "")}`;
                break;
              case "search_project":
                summary = `搜索「${String(argsObj.query ?? "")}」`;
                break;
              case "get_diagnostics":
                summary = "重新分析工程并读取诊断";
                break;
              case "write_file":
                summary = `写入 ${String(argsObj.path ?? "")}（${String(argsObj.content ?? "").split("\n").length} 行）`;
                break;
              case "run_command": {
                const cmd = String(argsObj.command ?? "").trim();
                const reason = String(argsObj.reason ?? "").trim();
                summary = `执行命令：${cmd.length > 200 ? `${cmd.slice(0, 200)}…` : cmd}${reason ? `（${reason.slice(0, 80)}）` : ""}`;
                break;
              }
              default:
                summary = "未知工具";
            }
          }
          if (argErr) summary = `参数解析失败：${argErr}`;

          const step: ToolStep = {
            callId: call.id,
            name: call.name,
            displayName: binding ? binding.tool.name : call.name,
            source: binding ? "mcp" : "builtin",
            serverName: binding?.server.name,
            argumentsText: rawArgs,
            summary,
            requiresApproval: Boolean(binding) || builtinApproval,
            status: "running",
          };
          patchSteps((steps) => [...steps, step]);

          let resultText: string;
          let isError = false;
          const builtinKnown = allowedBuiltinNames.has(call.name);
          const knownBuiltinAny =
            BUILTIN_TOOLS.some((t) => t.name === call.name) || call.name === "run_command";
          if (argErr) {
            resultText = `工具参数不是合法 JSON 对象（${argErr}）。原始参数：${rawArgs.slice(0, 400)}`;
            isError = true;
            updateStep(call.id, { status: "error", result: resultText });
          } else if (!binding && !builtinKnown) {
            resultText =
              knownBuiltinAny && readonlyMode
                ? `当前 AI 权限为「只读」，已禁止调用 ${call.name}。可在 AI 面板顶部的权限菜单（或 设置 → AI 权限与信任）切换为「手动批准」或「全信任」。`
                : `未知工具或当前权限不可用：${call.name}。可用工具：${builtinDefs.map((t) => t.name).join(" / ")}${mcpDefs.length ? " 以及已列出的 MCP 工具" : ""}。`;
            isError = true;
            updateStep(call.id, { status: "error", result: resultText });
          } else {
            const needApproval = step.requiresApproval && !fullTrust && !alwaysAllowRef.current.has(call.name);
            let approved = true;
            if (needApproval) {
              pendingToolKeyRef.current.set(call.id, call.name);
              updateStep(call.id, { status: "pending" });
              approved = await waitApproval(call.id);
              pendingToolKeyRef.current.delete(call.id);
            }
            if (stopRef.current) {
              updateStep(call.id, { status: "denied", result: "已手动停止生成。" });
              history = [
                ...history,
                { role: "tool", tool_call_id: call.id, name: call.name, content: "用户停止了生成。" },
              ];
              stopped = true;
              break;
            }
            if (!approved) {
              resultText = "用户拒绝了本次工具调用。";
              updateStep(call.id, { status: "denied", result: resultText });
              history = [
                ...history,
                {
                  role: "tool",
                  tool_call_id: call.id,
                  name: call.name,
                  content:
                    "用户拒绝了本次工具调用。请尊重用户决定：不要重复调用同一工具，改为向用户说明原因或给出替代方案。",
                },
              ];
              continue;
            }
            updateStep(call.id, { status: "running" });
            try {
              if (binding) {
                const res = await api.mcpCall(binding.server, binding.tool.name, argsObj);
                resultText = res.content;
                isError = res.is_error;
              } else {
                const res = await executeBuiltin(call.name, argsObj);
                resultText = res.text;
                isError = res.isError;
              }
              updateStep(call.id, { status: isError ? "error" : "done", result: resultText });
            } catch (e) {
              resultText = `工具执行失败：${String(e)}`;
              isError = true;
              updateStep(call.id, { status: "error", result: resultText });
            }
          }
          history = [...history, { role: "tool", tool_call_id: call.id, name: call.name, content: resultText }];
        }
        history = trimHistory(history, MAX_HISTORY);
        setApiMessages(history);
        if (stopped) {
          stopNote();
          break;
        }
        if (round === MAX_ROUNDS) {
          patchDraft({
            pending: false,
            text: `${finalText}${finalText ? "\n\n" : ""}（已达到最大工具调用轮数 ${MAX_ROUNDS}，已停止；请让用户确认下一步。）`,
            reasoning: draftReasoning || undefined,
            usage: usageTotal.total ? { ...usageTotal } : undefined,
          });
        }
      }

      if (!sawAssistant && !stopped && finalText.trim()) {
        patchDraft({ pending: false });
      }
    } catch (e) {
      const msg = String(e);
      if (draftId !== -1) {
        patchDraft({ role: "error", text: msg, pending: false });
      } else {
        setItems((prev) => [...prev, { id: nextId(), role: "error", text: msg }]);
      }
      onToast(msg, "error");
    } finally {
      pendingApprovalsRef.current.clear();
      pendingToolKeyRef.current.clear();
      stopRef.current = false;
      setBusy(false);
    }
  };

  /** 重新生成最近一次回答：把界面与模型历史都退回到最后一条用户消息之前，再重跑一遍。 */
  const regenerate = async () => {
    if (busy || compressing) return;
    const list = itemsRef.current;
    let lastUserIdx = -1;
    for (let i = list.length - 1; i >= 0; i -= 1) {
      if (list[i].role === "user") {
        lastUserIdx = i;
        break;
      }
    }
    if (lastUserIdx < 0) return;
    const userItem = list[lastUserIdx];
    // 截断界面消息到该用户消息之前
    setItems(list.slice(0, lastUserIdx));
    // 截断模型历史到该用户消息之前（跳过历史摘要开头的 user）
    const base = apiMessagesRef.current;
    let cut = base.length;
    for (let i = base.length - 1; i >= 1; i -= 1) {
      if (base[i].role === "user" && !base[i].content.startsWith(SUMMARY_PREFIX)) {
        cut = i;
        break;
      }
    }
    const trimmed = base.slice(0, cut);
    apiMessagesRef.current = trimmed;
    setApiMessages(trimmed);
    await send(userItem.text, { refsForRun: userItem.refs ?? [], baseMessages: trimmed });
  };

  const applyItem = async (item: ChatItem) => {
    if (!item.files || item.applied) return;
    const ok = await onApplyFiles(item.files);
    if (ok) {
      setItems((prev) => prev.map((it) => (it.id === item.id ? { ...it, applied: true } : it)));
    }
  };

  const contextStats: AiContextStats = {
    messages: apiMessages.length,
    tokens: estimateTokens(apiMessages),
    compressed: apiMessages.some((m) => m.role === "user" && m.content.startsWith(SUMMARY_PREFIX)),
  };

  return {
    items,
    input,
    setInput,
    busy,
    useContext,
    setUseContext,
    clear,
    send,
    applyItem,
    stop,
    regenerate,
    refs,
    addRef,
    removeRef,
    clearRefs,
    approveTool,
    denyTool,
    mcpStatus,
    mcpBusy,
    refreshMcp,
    contextStats,
    compressContext,
    compressing,
    sessions: sessions.map(sessionSummary),
    activeSessionId: activeId,
    newSession,
    switchSession,
    deleteSession,
  };
}
