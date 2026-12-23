import { useState } from "react";
import { api } from "../api";
import { AI_DEFAULT_BASE, AppSettings, DEFAULT_SETTINGS, McpServerConfig } from "../settings";
import type { SchemaStatus } from "../types";
import { UI_THEMES } from "../themes";

interface Props {
  open: boolean;
  onClose: () => void;
  settings: AppSettings;
  onChange: (next: AppSettings) => void;
  /** 工作区是否为 Trusted；Restricted 下自动保存不可用。 */
  trusted: boolean;
  dirtyCount: number;
  /** 当前工作区 `.hnx/schema.json` 覆盖层状态。 */
  schemaStatus?: SchemaStatus | null;
  /** 生成空的自定义 schema 脚手架（需要 Trusted）。 */
  onScaffoldSchema?: () => void;
  /** 当前界面主题 id（见 `src/themes.ts`）。 */
  uiTheme?: string;
  onUiTheme?: (id: string) => void;
}

export function SettingsPanel({
  open,
  onClose,
  settings,
  onChange,
  trusted,
  dirtyCount,
  schemaStatus,
  onScaffoldSchema,
  uiTheme,
  onUiTheme,
}: Props) {
  const [aiTest, setAiTest] = useState<{ busy: boolean; ok: boolean; msg: string } | null>(null);
  const [mcpTest, setMcpTest] = useState<Record<string, { busy: boolean; ok: boolean; msg: string }>>({});
  if (!open) return null;
  const set = <K extends keyof AppSettings>(key: K, value: AppSettings[K]) =>
    onChange({ ...settings, [key]: value });

  const aiConfig = {
    provider: settings.aiProvider,
    base_url: settings.aiBaseUrl.trim(),
    api_key: settings.aiApiKey.trim(),
    model: settings.aiModel.trim(),
    max_tokens: settings.aiMaxTokens,
  };
  const runAiTest = async () => {
    if (!aiConfig.api_key) {
      setAiTest({ busy: false, ok: false, msg: "请先填写 API Key" });
      return;
    }
    if (!aiConfig.model) {
      setAiTest({ busy: false, ok: false, msg: "请先填写模型名（Model）" });
      return;
    }
    setAiTest({ busy: true, ok: false, msg: "正在连接…" });
    try {
      const reply = await api.aiTest(aiConfig);
      setAiTest({ busy: false, ok: true, msg: `连接成功，模型回复：${reply.trim().slice(0, 60)}` });
    } catch (e) {
      setAiTest({ busy: false, ok: false, msg: String(e) });
    }
  };
  const updateMcp = (id: string, patch: Partial<McpServerConfig>) =>
    onChange({
      ...settings,
      mcpServers: settings.mcpServers.map((s) => (s.id === id ? { ...s, ...patch } : s)),
    });
  const addMcpServer = () => {
    const id = `mcp_${Date.now().toString(36)}_${Math.floor(Math.random() * 1000)}`;
    onChange({
      ...settings,
      mcpServers: [
        ...settings.mcpServers,
        {
          id,
          name: "新 MCP 服务器",
          transport: "stdio",
          command: "",
          env: "",
          url: "",
          headers: "",
          enabled: true,
        },
      ],
    });
  };
  const removeMcpServer = (id: string) =>
    onChange({ ...settings, mcpServers: settings.mcpServers.filter((s) => s.id !== id) });
  const runMcpTest = async (srv: McpServerConfig) => {
    setMcpTest((prev) => ({ ...prev, [srv.id]: { busy: true, ok: false, msg: "正在连接…" } }));
    try {
      const tools = await api.mcpProbe(srv);
      const names = tools.slice(0, 6).map((t) => t.name).join("、");
      setMcpTest((prev) => ({
        ...prev,
        [srv.id]: {
          busy: false,
          ok: true,
          msg: tools.length ? `已连接，${tools.length} 个工具：${names}${tools.length > 6 ? " …" : ""}` : "已连接，但服务器没有提供工具",
        },
      }));
    } catch (e) {
      setMcpTest((prev) => ({ ...prev, [srv.id]: { busy: false, ok: false, msg: String(e) } }));
    }
  };

  return (
    <div className="drawer-backdrop" onClick={onClose}>
      <div className="git-drawer settings-drawer" onClick={(e) => e.stopPropagation()}>
        <div className="drawer-head">
          <div>
            <b>设置</b>
            <span className="tag-local">本机</span>
          </div>
          <button className="icon-btn" onClick={onClose}>✕</button>
        </div>

        <section className="git-section">
          <div className="section-label">外观</div>
          <div className="theme-grid">
            {UI_THEMES.map((t) => (
              <button
                key={t.id}
                className={`theme-chip${uiTheme === t.id ? " active" : ""}`}
                onClick={() => onUiTheme?.(t.id)}
                title={t.hint}
              >
                <span className="theme-dot" style={{ background: t.swatch }} />
                <span className="theme-name">{t.name}</span>
                <span className="theme-hint">{t.hint}</span>
              </button>
            ))}
          </div>
          <label className="settings-row">
            <span>界面动效</span>
            <select
              value={settings.motion}
              onChange={(e) => set("motion", e.target.value as AppSettings["motion"])}
            >
              <option value="full">标准（平滑过渡）</option>
              <option value="reduced">精简（更短更快）</option>
              <option value="off">关闭</option>
            </select>
          </label>
          <label className="settings-row">
            <span>界面密度</span>
            <select
              value={settings.density}
              onChange={(e) => set("density", e.target.value as AppSettings["density"])}
            >
              <option value="comfortable">舒适</option>
              <option value="compact">紧凑</option>
            </select>
          </label>
          <p className="dim small">
            主题只改配色，不影响工程内容；动效与密度同样只作用于界面，选择会记住在本机，下次启动沿用。
          </p>
        </section>

        <section className="git-section">
          <div className="section-label">编辑</div>
          <label className="check">
            <input
              type="checkbox"
              checked={settings.autocompleteOnType}
              onChange={(e) => set("autocompleteOnType", e.target.checked)}
            />
            输入时自动弹出补全列表
          </label>
          <p className="dim small">
            关闭后不会在打字时自动弹列表，但仍可用 <kbd>Ctrl</kbd>+<kbd>Enter</kbd> 手动调出；
            <kbd>&lt;</kbd>、<kbd>/</kbd>、空格等触发字符也会失效。
          </p>
          <label className="settings-row">
            <span>Ctrl+Enter 行为</span>
            <select
              value={settings.ctrlEnter}
              onChange={(e) => set("ctrlEnter", e.target.value as AppSettings["ctrlEnter"])}
            >
              <option value="completion">打开补全列表（默认）</option>
              <option value="newline">插入空行（CodeMirror 默认）</option>
            </select>
          </label>
          <label className="check">
            <input
              type="checkbox"
              checked={settings.lineLenses}
              onChange={(e) => set("lineLenses", e.target.checked)}
            />
            在 XML 行首显示标签/属性说明
          </label>
          <p className="dim small">
            说明来自 <code>rules/SCHEMA.json</code> 的 docs（与诊断、悬停同源）；同一行只显示一条，悬停可看完整依据。
          </p>
          <label className="check">
            <input
              type="checkbox"
              checked={settings.formatOnSave}
              onChange={(e) => set("formatOnSave", e.target.checked)}
            />
            保存 XML 时自动格式化
          </label>
          <p className="dim small">
            统一缩进与属性间距；只改排版，不改内容。XML 有结构错误时保持原样保存。也可以随时用
            <kbd>Shift</kbd>+<kbd>Alt</kbd>+<kbd>F</kbd> 手动格式化。
          </p>
        </section>

        <section className="git-section">
          <div className="section-label">保存</div>
          <label className="check">
            <input
              type="checkbox"
              checked={settings.autosave}
              disabled={!trusted}
              onChange={(e) => set("autosave", e.target.checked)}
            />
            自动保存修改过的文件
          </label>
          <label className="settings-row">
            <span>防抖间隔</span>
            <span className="settings-inline">
              <input
                className="tiny-input"
                type="number"
                min={200}
                step={100}
                value={settings.autosaveDelayMs}
                disabled={!settings.autosave || !trusted}
                onChange={(e) =>
                  set("autosaveDelayMs", Math.max(200, Number(e.target.value) || DEFAULT_SETTINGS.autosaveDelayMs))
                }
              />
              <span className="dim small">ms</span>
            </span>
          </label>
          <p className="dim small">
            {trusted
              ? `停止输入 ${settings.autosaveDelayMs}ms 后写入磁盘${dirtyCount ? `（当前 ${dirtyCount} 个文件待保存）` : ""}。仅写当前打开且有修改的标签页。`
              : "当前工作区为 Restricted（只读）：自动保存已暂停，点击顶栏 RESTRICTED 切换为 Trusted 后生效。"}
          </p>
        </section>

        <section className="git-section">
          <div className="section-label">AI 助手（用户自备密钥）</div>
          <label className="settings-row">
            <span>接口协议</span>
            <select
              value={settings.aiProvider}
              onChange={(e) => {
                const p = e.target.value as "openai" | "anthropic";
                const cur = settings.aiBaseUrl.trim();
                const base =
                  !cur || cur === AI_DEFAULT_BASE[settings.aiProvider]
                    ? AI_DEFAULT_BASE[p]
                    : settings.aiBaseUrl;
                onChange({ ...settings, aiProvider: p, aiBaseUrl: base });
              }}
            >
              <option value="openai">OpenAI 兼容（默认）</option>
              <option value="anthropic">Anthropic Messages</option>
            </select>
          </label>
          <label className="settings-row">
            <span>Base URL</span>
            <input
              className="settings-input"
              value={settings.aiBaseUrl}
              placeholder={AI_DEFAULT_BASE[settings.aiProvider]}
              spellCheck={false}
              onChange={(e) => set("aiBaseUrl", e.target.value)}
            />
          </label>
          <label className="settings-row">
            <span>API Key</span>
            <input
              className="settings-input"
              type="password"
              value={settings.aiApiKey}
              placeholder="sk-…"
              autoComplete="off"
              spellCheck={false}
              onChange={(e) => set("aiApiKey", e.target.value)}
            />
          </label>
          <label className="settings-row">
            <span>模型 Model</span>
            <input
              className="settings-input"
              value={settings.aiModel}
              placeholder={settings.aiProvider === "anthropic" ? "claude-sonnet-4-5" : "gpt-4o-mini"}
              spellCheck={false}
              onChange={(e) => set("aiModel", e.target.value)}
            />
          </label>
          <label className="settings-row">
            <span>最大输出 Token</span>
            <input
              className="tiny-input"
              type="number"
              min={32}
              step={128}
              value={settings.aiMaxTokens}
              onChange={(e) =>
                set("aiMaxTokens", Math.max(32, Number(e.target.value) || DEFAULT_SETTINGS.aiMaxTokens))
              }
            />
          </label>
          <div className="schema-status-row">
            <button className="mini-btn" disabled={aiTest?.busy} onClick={() => void runAiTest()}>
              {aiTest?.busy ? "测试中…" : "测试连接"}
            </button>
            {aiTest && (
              <span className={aiTest.ok ? "schema-ok" : "schema-bad"} title={aiTest.msg}>
                {aiTest.msg}
              </span>
            )}
          </div>
          <p className="dim small">
            OpenAI 兼容格式（<code>/chat/completions</code>）可填 DeepSeek、OpenRouter、Ollama 等任意兼容地址；
            Anthropic 使用 <code>/v1/messages</code>（<code>x-api-key</code>）。API Key 只保存在本机设置中，
            不会写入扩展工程，也不会出现在日志里。
          </p>
        </section>

        <section className="git-section">
          <div className="section-label">AI 权限与信任</div>
          <div className="ai-perm-list">
            <label className="check small">
              <input
                type="radio"
                name="aiPermission"
                checked={settings.aiPermission === "readonly"}
                onChange={() => set("aiPermission", "readonly")}
              />
              只读：只允许读取 / 搜索 / 诊断，不改文件、不执行命令、不调用 MCP
            </label>
            <label className="check small">
              <input
                type="radio"
                name="aiPermission"
                checked={settings.aiPermission === "manual"}
                onChange={() => set("aiPermission", "manual")}
              />
              手动批准（默认）：写文件、终端命令与 MCP 工具每次在对话里弹卡片确认
            </label>
            <label className="check small">
              <input
                type="radio"
                name="aiPermission"
                checked={settings.aiPermission === "full"}
                onChange={() => set("aiPermission", "full")}
              />
              全信任：写文件、终端命令与 MCP 全部自动执行，不再逐次确认（仅 Trusted 工作区可写 / 可执行）
            </label>
            <label className="check small">
              <input
                type="checkbox"
                checked={settings.aiAutoCompress}
                onChange={(e) => set("aiAutoCompress", e.target.checked)}
              />
              上下文过长时自动压缩（保留摘要 + 最近消息，也可在 AI 面板里手动压缩）
            </label>
          </div>
          <p className="dim small">
            当前工作区：{trusted ? "Trusted（可写 / 可执行）" : "Restricted（只读，需在顶栏切换为 Trusted）"}。
            只读工具（读文件 / 搜索 / 诊断）始终自动放行；终端命令固定在工作区根目录执行（30 秒超时），
            手动批准模式下可在卡片上选「本会话始终允许」。也可以直接在 AI 面板顶部的权限菜单里切换。
          </p>
        </section>

        <section className="git-section">
          <div className="section-label">MCP 服务器（工具扩展，可选）</div>
          {settings.mcpServers.length === 0 && (
            <p className="dim small">
              还没有配置 MCP 服务器。可接入本地 stdio（如用 <code>npx -y @modelcontextprotocol/server-everything</code> 启动）
              或远程 Streamable HTTP；启用后 AI 对话会多出对应的外部工具，每次调用前都会先请你批准。
            </p>
          )}
          {settings.mcpServers.map((srv) => (
            <div className="mcp-card" key={srv.id}>
              <div className="mcp-card-head">
                <label className="check small" title="取消勾选后 AI 不会连接此服务器">
                  <input
                    type="checkbox"
                    checked={srv.enabled}
                    onChange={(e) => updateMcp(srv.id, { enabled: e.target.checked })}
                  />
                  启用
                </label>
                <input
                  className="settings-input mcp-name"
                  value={srv.name}
                  placeholder="服务器名称（如 文件系统）"
                  spellCheck={false}
                  onChange={(e) => updateMcp(srv.id, { name: e.target.value })}
                />
                <button className="mini-btn" onClick={() => removeMcpServer(srv.id)}>删除</button>
              </div>
              <label className="settings-row">
                <span>传输方式</span>
                <select
                  value={srv.transport}
                  onChange={(e) => updateMcp(srv.id, { transport: e.target.value as "stdio" | "http" })}
                >
                  <option value="stdio">stdio（本地启动进程）</option>
                  <option value="http">Streamable HTTP（远程 / 本地端口）</option>
                </select>
              </label>
              {srv.transport === "http" ? (
                <>
                  <label className="settings-row">
                    <span>地址 URL</span>
                    <input
                      className="settings-input"
                      value={srv.url}
                      placeholder="http://127.0.0.1:3000/mcp"
                      spellCheck={false}
                      onChange={(e) => updateMcp(srv.id, { url: e.target.value })}
                    />
                  </label>
                  <label className="settings-row">
                    <span>请求头</span>
                    <textarea
                      className="settings-input mcp-textarea"
                      rows={2}
                      value={srv.headers}
                      placeholder="Authorization: Bearer …（每行一条，可留空）"
                      spellCheck={false}
                      onChange={(e) => updateMcp(srv.id, { headers: e.target.value })}
                    />
                  </label>
                </>
              ) : (
                <>
                  <label className="settings-row">
                    <span>启动命令</span>
                    <input
                      className="settings-input"
                      value={srv.command}
                      placeholder="npx -y @modelcontextprotocol/server-everything"
                      spellCheck={false}
                      onChange={(e) => updateMcp(srv.id, { command: e.target.value })}
                    />
                  </label>
                  <label className="settings-row">
                    <span>环境变量</span>
                    <textarea
                      className="settings-input mcp-textarea"
                      rows={2}
                      value={srv.env}
                      placeholder="KEY=VALUE（每行一条，可留空）"
                      spellCheck={false}
                      onChange={(e) => updateMcp(srv.id, { env: e.target.value })}
                    />
                  </label>
                </>
              )}
              <div className="schema-status-row">
                <button className="mini-btn" disabled={mcpTest[srv.id]?.busy} onClick={() => void runMcpTest(srv)}>
                  {mcpTest[srv.id]?.busy ? "连接中…" : "测试连接"}
                </button>
                {mcpTest[srv.id] && (
                  <span className={mcpTest[srv.id].ok ? "schema-ok" : "schema-bad"} title={mcpTest[srv.id].msg}>
                    {mcpTest[srv.id].msg}
                  </span>
                )}
              </div>
            </div>
          ))}
          <div className="schema-status-row">
            <button className="mini-btn" onClick={addMcpServer}>＋ 添加 MCP 服务器</button>
          </div>
          <p className="dim small">
            stdio 启动命令会以你的用户权限在本机执行（改完先点「测试连接」确认可用）；HTTP 走 Streamable HTTP
            （复用系统 curl，兼容 JSON 与 SSE 响应）。MCP 配置与 API Key 一样只保存在本机。
          </p>
        </section>

        <section className="git-section">
          <div className="section-label">诊断忽略与自定义 Schema</div>
          <div className="schema-status-row">
            <span className="dim small">自定义 Schema</span>
            {schemaStatus?.error ? (
              <span className="schema-bad" title={schemaStatus.error}>
                .hnx/schema.json 解析失败（已回退内置），详见下方
              </span>
            ) : schemaStatus?.custom ? (
              <span className="schema-ok">
                已生效 · {schemaStatus.entries} 个标签/属性
              </span>
            ) : (
              <span className="dim small">未启用（使用内置 rules/SCHEMA.json）</span>
            )}
            {onScaffoldSchema && (
              <button
                className="mini-btn"
                disabled={!trusted}
                title={
                  trusted
                    ? "在工程内创建 .hnx/schema.json 覆盖层（已存在则保留）"
                    : "Restricted 工作区只读，先切换为 Trusted"
                }
                onClick={onScaffoldSchema}
              >
                生成示例
              </button>
            )}
          </div>
          {schemaStatus?.error && (
            <pre className="schema-error">{schemaStatus.error}</pre>
          )}
          <div className="schema-status-row">
            <span className="dim small">内置模组 Schema</span>
            {schemaStatus?.presets?.length ? (
              <span className="schema-ok" title={schemaStatus.presets.map((p) => `${p.name} ← ${p.reason}`).join("\n")}>
                {schemaStatus.presets.map((p) => p.name).join("、")} 已自动启用
              </span>
            ) : (
              <span className="dim small">
                未检测到 KernelExtensions / Stuxnet / ZeroDayToolKit
              </span>
            )}
          </div>
          <p className="dim small">
            <code>.hnx/schema.json</code> 用于声明模组/扩展自定义的标签与属性，合并进内置
            schema 后对诊断、补全、悬停、表单和动作编辑器统一生效；示例结构：
            <code>{"{ \"node\": { \"tags\": {...} }, \"conditions\": {...}, \"actions\": {...} }"}</code>。
          </p>

          <label className="settings-row">
            <span>忽略诊断规则（本机）</span>
          </label>
          <textarea
            className="settings-textarea"
            rows={5}
            spellCheck={false}
            placeholder={"# 每行一条\nHN101          # 忽略某个代码\ncode HN2*      # 代码通配\npath Nodes/*.xml  # 忽略路径/文件"}
            value={settings.ignoreRules}
            onChange={(e) => set("ignoreRules", e.target.value)}
          />
          <p className="dim small">
            与工程根目录的 <code>.hnxignore</code> 叠加生效；诊断面板里也可以直接点「忽略此代码」。
            被忽略的诊断不参与错误/警告计数，右上角仍会显示已忽略数量。
          </p>
        </section>

        <section className="git-section">
          <div className="section-label">快捷键</div>
          <div className="settings-keys">
            <div><kbd>Ctrl</kbd>+<kbd>S</kbd><span className="dim">保存当前文件</span></div>
            <div><kbd>Ctrl</kbd>+<kbd>Enter</kbd><span className="dim">{settings.ctrlEnter === "completion" ? "打开补全列表" : "插入空行"}</span></div>
            <div><kbd>Ctrl</kbd>+<kbd>P</kbd><span className="dim">快速跳转文件 / 节点 / 任务</span></div>
            <div><kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F5</kbd><span className="dim">运行离线模拟器</span></div>
            <div><kbd>F5</kbd><span className="dim">部署并启动真游戏</span></div>
          </div>
        </section>

        <div className="dim small">
          设置保存在本机浏览器存储中，按机器生效，不写入扩展工程。
        </div>
      </div>
    </div>
  );
}
