/** 编辑器/工作区设置：localStorage 持久化，按机器（而非工程）保存。 */

/** 界面动效：标准（平滑过渡）/ 精简（更短）/ 关闭。 */
export type MotionLevel = "full" | "reduced" | "off";
/** 界面密度：舒适 / 紧凑。 */
export type UiDensity = "comfortable" | "compact";

export interface AppSettings {
  /** 界面动效强度。 */
  motion: MotionLevel;
  /** 界面密度。 */
  density: UiDensity;
  /** 保存 XML 前自动格式化（美化缩进与属性间距）。 */
  formatOnSave: boolean;
  /** 自动保存：把脏标签页按防抖写入磁盘（Restricted 工作区自动禁用）。 */
  autosave: boolean;
  /** 自动保存防抖间隔（毫秒）。 */
  autosaveDelayMs: number;
  /** 输入时是否自动弹出补全列表；关闭后仍可用 Ctrl+Enter 手动调出。 */
  autocompleteOnType: boolean;
  /** Ctrl/Cmd+Enter 的行为：打开补全列表，或插入新行。 */
  ctrlEnter: "completion" | "newline";
  /** 在 XML 元素行首显示标签/属性用途说明（CodeLens 风格）。 */
  lineLenses: boolean;
  /** Hacknet.exe 路径（空 = 每次自动检测）。 */
  gameExe: string;
  /** 游戏 Extensions 目录（空 = 用检测到的 `<安装目录>/Extensions`）。 */
  gameExtensionsDir: string;
  /** 启动前把当前工程复制到 Extensions/<name>。 */
  gameDeploy: boolean;
  /** 启动后直接用 `-extstart` 进入扩展；关闭则停在游戏主菜单。 */
  gameEnterExtension: boolean;
  /** 勾选的启动参数（如 -altmonitor / -enablefc / -enabledebug）。 */
  gameArgs: string[];
  /** 指定的启动器路径；空 = 自动（有 Pathfinder 时优先它）。 */
  gameLauncher: string;
  /** 原版启动器（可手动指定，改名也能用）。 */
  launcherOriginal: string;
  /** Pathfinder 版启动器（用户可指定任意被 patcher 处理过的 exe）。 */
  launcherPathfinder: string;
  /** 诊断忽略规则（每行一条：HN101 / code HN1* / path Nodes/*.xml），与工程内 .hnxignore 叠加。 */
  ignoreRules: string;
  /** 内置 AI 助手协议：openai（默认，OpenAI 兼容）/ anthropic。 */
  aiProvider: "openai" | "anthropic";
  /** AI 接口 Base URL（如 https://api.openai.com/v1）。 */
  aiBaseUrl: string;
  /** AI API Key（只保存本机，不写入工程/日志）。 */
  aiApiKey: string;
  /** 模型名。 */
  aiModel: string;
  /** 单次回复最大 token。 */
  aiMaxTokens: number;
  /** 用户配置的 MCP 服务器（stdio / Streamable HTTP）。工具调用前仍会在对话中逐次请求批准。 */
  mcpServers: McpServerConfig[];
  /** 上下文过长时自动压缩较早的历史消息为摘要（也可在面板里手动点「压缩上下文」）。 */
  aiAutoCompress: boolean;
  /**
   * AI 权限模式：
   * - `readonly`：只读（只允许读文件 / 搜索 / 诊断，禁止写文件、终端命令与 MCP）
   * - `manual`（默认）：手动批准（写文件、终端命令与 MCP 工具每次弹确认卡片）
   * - `full`：全信任（写文件、终端命令与 MCP 全部自动执行，不再逐次确认；仅 Trusted 工作区可写）
   */
  aiPermission: "readonly" | "manual" | "full";
}

/** 一个 MCP 服务器配置。 */
export interface McpServerConfig {
  id: string;
  name: string;
  /** `stdio`：本地启动命令；`http`：Streamable HTTP 端点 */
  transport: "stdio" | "http";
  /** stdio 启动命令（如 `npx -y @modelcontextprotocol/server-everything`） */
  command: string;
  /** stdio 环境变量，每行 `KEY=VALUE` */
  env: string;
  /** http 端点地址 */
  url: string;
  /** http 附加请求头，每行 `Key: Value` */
  headers: string;
  enabled: boolean;
}

export const DEFAULT_SETTINGS: AppSettings = {
  motion: "full",
  density: "comfortable",
  formatOnSave: false,
  autosave: false,
  autosaveDelayMs: 1000,
  autocompleteOnType: true,
  ctrlEnter: "completion",
  lineLenses: true,
  gameExe: "",
  gameExtensionsDir: "",
  gameDeploy: true,
  gameEnterExtension: false,
  gameArgs: [],
  gameLauncher: "",
  launcherOriginal: "",
  launcherPathfinder: "",
  ignoreRules: "",
  aiProvider: "openai",
  aiBaseUrl: "https://api.openai.com/v1",
  aiApiKey: "",
  aiModel: "",
  aiMaxTokens: 4096,
  mcpServers: [],
  aiAutoCompress: true,
  aiPermission: "manual",
};

/** AI 协议默认 Base URL（切换协议时用于填充默认值）。 */
export const AI_DEFAULT_BASE: Record<"openai" | "anthropic", string> = {
  openai: "https://api.openai.com/v1",
  anthropic: "https://api.anthropic.com",
};

const STORAGE_KEY = "hnx.settings.v1";

export function loadSettings(): AppSettings {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return DEFAULT_SETTINGS;
    const parsed = JSON.parse(raw) as Partial<AppSettings> & {
      aiAutoApproveWrite?: boolean;
      aiAllowCommands?: boolean;
    };
    const merged = { ...DEFAULT_SETTINGS, ...parsed } as AppSettings;
    // 旧版本是「自动写入 + 允许命令」两个开关：迁移为权限模式
    if (!parsed.aiPermission) {
      merged.aiPermission = parsed.aiAutoApproveWrite && parsed.aiAllowCommands ? "full" : "manual";
    }
    return merged;
  } catch {
    return DEFAULT_SETTINGS;
  }
}

export function saveSettings(settings: AppSettings) {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(settings));
  } catch {
    /* 隐私模式等场景下写入失败不影响功能 */
  }
}
