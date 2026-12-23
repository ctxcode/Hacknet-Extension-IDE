import type { AiMessage } from "./types";
import type { ChatItem } from "./useAiChat";

/** 一段已保存的 AI 对话（含界面消息与发给模型的上下文）。 */
export interface AiSession {
  id: string;
  title: string;
  createdAt: number;
  updatedAt: number;
  items: ChatItem[];
  apiMessages: AiMessage[];
}

export interface AiSessionSummary {
  id: string;
  title: string;
  updatedAt: number;
  /** 用户消息条数（用于对话记录列表展示） */
  messageCount: number;
}

export interface LoadedAiState {
  items: ChatItem[];
  apiMessages: AiMessage[];
  sessions: AiSession[];
  activeId: string;
}

const SESSIONS_KEY = "hnx.ai.sessions.v1";
const ACTIVE_KEY = "hnx.ai.active.v1";
const MAX_SESSIONS = 20;
const MAX_TOOL_CONTENT = 6000;

export function newSessionId(): string {
  return `s_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 7)}`;
}

export function titleFromItems(items: ChatItem[]): string {
  const first = items.find((i) => i.role === "user");
  const text = first?.text.replace(/\s+/g, " ").trim() ?? "";
  if (!text) return "新对话";
  return text.length > 22 ? `${text.slice(0, 22)}…` : text;
}

export function sessionSummary(s: AiSession): AiSessionSummary {
  return {
    id: s.id,
    title: s.title,
    updatedAt: s.updatedAt,
    messageCount: s.items.filter((i) => i.role === "user").length,
  };
}

function clampMessages(messages: AiMessage[]): AiMessage[] {
  return messages.map((m) => {
    if (m.role === "tool" && m.content.length > MAX_TOOL_CONTENT) {
      return { ...m, content: `${m.content.slice(0, MAX_TOOL_CONTENT)}\n…（已截断）` };
    }
    return m;
  });
}

export function clampItems(items: ChatItem[]): ChatItem[] {
  return items.map((it) => ({
    ...it,
    steps: it.steps?.map((s) =>
      s.result && s.result.length > MAX_TOOL_CONTENT
        ? { ...s, result: `${s.result.slice(0, MAX_TOOL_CONTENT)}\n…（已截断）` }
        : s,
    ),
  }));
}

/** 应用上次关闭时可能留下「等待批准 / 执行中」的步骤：标记为中断，避免恢复后卡死。 */
function settleInterrupted(items: ChatItem[]): ChatItem[] {
  return items.map((it) => ({
    ...it,
    pending: false,
    steps: it.steps?.map((s) =>
      s.status === "pending" || s.status === "running"
        ? { ...s, status: "error" as const, result: "（应用已重启，本次工具调用被中断）" }
        : s,
    ),
  }));
}

export function loadAiState(): LoadedAiState {
  let sessions: AiSession[] = [];
  let activeId = "";
  try {
    const raw = localStorage.getItem(SESSIONS_KEY);
    if (raw) {
      const parsed = JSON.parse(raw) as unknown;
      if (Array.isArray(parsed)) {
        sessions = (parsed as AiSession[])
          .filter((s) => s && typeof s.id === "string" && Array.isArray(s.items))
          .map((s) => ({
            ...s,
            title: typeof s.title === "string" && s.title ? s.title : titleFromItems(s.items),
            items: settleInterrupted(s.items),
            apiMessages: Array.isArray(s.apiMessages) ? s.apiMessages : [],
          }));
      }
    }
    activeId = localStorage.getItem(ACTIVE_KEY) ?? "";
  } catch {
    sessions = [];
    activeId = "";
  }
  if (!activeId || !sessions.some((s) => s.id === activeId)) {
    activeId = sessions[0]?.id ?? newSessionId();
  }
  const active = sessions.find((s) => s.id === activeId);
  return {
    items: active?.items ?? [],
    apiMessages: active?.apiMessages ?? [],
    sessions,
    activeId,
  };
}

export function persistAiState(sessions: AiSession[], activeId: string): void {
  try {
    const trimmed = [...sessions]
      .sort((a, b) => b.updatedAt - a.updatedAt)
      .slice(0, MAX_SESSIONS)
      .map((s) => ({
        ...s,
        items: clampItems(s.items),
        apiMessages: clampMessages(s.apiMessages),
      }));
    localStorage.setItem(SESSIONS_KEY, JSON.stringify(trimmed));
    localStorage.setItem(ACTIVE_KEY, activeId);
  } catch {
    /* 存储配额不足等场景下忽略，不影响当前对话 */
  }
}
