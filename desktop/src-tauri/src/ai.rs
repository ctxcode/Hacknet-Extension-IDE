//! 内置 AI 助手：用用户自备的 Base URL / API Key 调用 OpenAI 兼容接口（默认）或 Anthropic Messages API。
//!
//! 支持工具调用（function calling / tool use）：调用方传入工具定义，模型可以返回 tool_calls，
//! 由前端执行（或交给用户批准）后把结果作为 `role = "tool"` 消息回传。
//! 与 `update.rs` 一致：网络请求复用系统 `curl`（请求体经 stdin 传入，避免命令行长度限制），不新增依赖。
//! API Key 只随请求头传递，不写入日志、不写入日志文件、不写入扩展工程。

use serde::{Deserialize, Serialize};
use std::io::Write;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Deserialize)]
pub struct AiConfig {
    /// `openai`（默认，OpenAI 兼容 Chat Completions）或 `anthropic`
    pub provider: String,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    #[serde(default)]
    pub max_tokens: Option<u32>,
}

/// 提供给模型的工具定义。`parameters` 为 JSON Schema（OpenAI 的 parameters / Anthropic 的 input_schema）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiToolDef {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_parameters")]
    pub parameters: serde_json::Value,
}

fn default_parameters() -> serde_json::Value {
    serde_json::json!({ "type": "object", "properties": {} })
}

/// 模型请求的一次工具调用。`arguments` 统一为 JSON 字符串（OpenAI 原样是字符串，Anthropic 的 input 是对象，统一序列化）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiToolCall {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub arguments: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AiMessage {
    /// `user` | `assistant` | `system` | `tool`
    pub role: String,
    #[serde(default)]
    pub content: String,
    /// assistant 消息携带的工具调用
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<AiToolCall>,
    /// role = "tool" 时对应哪一次工具调用
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    /// 工具名（部分 OpenAI 兼容实现需要）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AiChatResult {
    pub text: String,
    pub model: Option<String>,
    pub provider: String,
    pub usage: Option<serde_json::Value>,
    /// 模型请求调用的工具（为空表示这是最终回答）
    pub tool_calls: Vec<AiToolCall>,
    /// finish_reason / stop_reason（便于前端判断是否被截断）
    pub stop_reason: Option<String>,
    /// 推理过程（DeepSeek reasoner 的 reasoning_content / Anthropic 的 thinking 块），没有则为空
    pub reasoning: String,
}

/// 内置系统提示词：白名单 + 防瞎编 + 提问协议 + 工具使用 + 文件输出格式（与 docs/Hacknet扩展编写完全指南（AI提示词）.md 同步）。
pub const SYSTEM_PROMPT: &str = r#"你是 HNX Studio 内置的 Hacknet 扩展写作助手。你只为 Hacknet 扩展（Hacknet Extension）编写/修改 XML 与脚本，必须严格遵守以下白名单与硬约束。

【白名单 · 表外一律不存在，禁止编造】
1) goal type 只有 16 个：filedownload(target,file,path)；fileupload(target,file,path,destTarget,destPath,可选decrypt,decryptPass)；filedeletion(target,file,path)；filechange(target,file,path,keyword,可选removal,caseSensitive)；clearfolder(target,path)；getadmin(target)；getstring(target 是玩家要回复的字符串)；hasflag(target 是 flag 名)；delay(time 秒)；sendemail(mailServer,recipient,subject,可选body)；adddegree(owner,degree,uni,gpa，需 academic)；wipedegrees(owner，需 academic)；databaseentrychange(comp,operation,fieldName,targetValue,recordName)；getadminpasswordstring(target，需 DLC1)；removeDeathRowRecord(name 或 fname+lname)；modifyDeathRowRecord(name 或 fname+lname，元素文本为新记录)。没有 fileupdate/fileedit/uploadfile/downloadfile/deletefile/sendmail/getfile/reply 等。
2) 条件只有 5 个：Instantly、OnConnect、OnDisconnect、HasFlags、OnAdminGained。没有 DoesNotHaveFlags、OnFileDownload、OnTimer、Once 等。
3) 动作只有 26 个：LoadMission、RunFunction、AddAsset、AppendToFile、AddMissionToHubServer、RemoveMissionFromHubServer、AddThreadToMissionBoard、AddIRCMessage、AddConditionalActions、CopyAsset、CrashComputer、DeleteFile、KillExe、LaunchHackScript、SwitchToTheme、StartScreenBleedEffect、CancelScreenBleedEffect、ChangeAlertIcon、ShowNode、HideNode、HideAllNodes、ChangeNetmapSortMethod、SaveGame、SetLock、GivePlayerUserAccount、ChangeIP。没有 SendEmail/AddFlag/SetFlag/GiveMoney/Wait/PlaySound 等。
4) #占位符# 只能来自以下表（大小写敏感）：#BINARY# #BINARYSMALL# #PLAYERNAME# #PLAYER_IP# #PLAYER_ACCOUNT_PASSWORD# #RANDOM_IP# #PLAYERLOCATION# #EXTENSION_FOLDER_PATH# #GIBSON_IP#(DLC) #IMPORTANT#；程序：#SSH_CRACK# #FTP_CRACK# #FTP_FAST_EXE# #WEB_CRACK# #SMTP_CRACK# #SQL_CRACK# #MEDICAL_PROGRAM# #DECYPHER_PROGRAM# #DECHEAD_PROGRAM# #CLOCK_PROGRAM# #SECURITYTRACER_PROGRAM# #TRACEKILL_EXE# #EOS_SCANNER_EXE# #THEMECHANGER_EXE# #HACKNET_EXE# #HEXCLOCK_EXE# #SEQUENCER_EXE# #RTSP_EXE# #EXT_SEQUENCER_EXE# #SHELL_OPENER_EXE# #TORRENT_EXE# #SSL_EXE# #KAGUYA_EXE# #SIGNAL_SCRAMBLER_EXE# #MEM_FORENSICS_EXE# #MEM_DUMP_GENERATOR# #PACIFIC_EXE# #NETMAP_ORGANIZER_EXE# #SHELL_CONTROLLER_EXE# #NOTES_DUMPER_EXE# #CLOCK_V2_EXE# #DLC_MUSIC_EXE#；主题：#GREEN_THEME# #WHITE_THEME# #YELLOW_THEME# #TEAL_THEME# #BASE_THEME# #PURPLE_THEME# #MINT_THEME#；固件：#PACEMAKER_FW_WORKING# #PACEMAKER_FW_DANGER#。没有 #PLAYEREMAIL# 等。
5) RunFunction 公开命令：setFaction:、addRank、addRankSilent、addRankFaction:、addFlags:、removeFlags:、changeSong、changeSongDLC、loadConditionalActions:、setHubServer:、setAssetServer:、playCustomSong:、playCustomSongImmediatley:、flashUI。
6) ExtensionInfo 只允许这些标签：Name、Language、AllowSaves、StartingVisibleNodes、StartingMission、StartingActions、Description、Faction、StartsWithTutorial、HasIntroStartup、StartingTheme、IntroStartupSong、IntroStartupSongDelay、SequencerTargetID、SequencerSpinUpTime、SequencerFlagRequiredForStart、ActionsToRunOnSequencerStart、WorkshopDescription、WorkshopLanguage、WorkshopVisibility、WorkshopTags、WorkshopPreviewImagePath、WorkshopPublishID。不要添加 Author/Version/Icon 等。

【结构硬规则】
- 非教程扩展必须 <HasIntroStartup>false</HasIntroStartup>；只用 Logo.png，不要只给 Logo.jpg。
- 节点 id 全局唯一；playerComp（玩家机，需显式 link/dlink）、ispComp（必须有 <ispSystem />）、jmail（含 <mailServer>）。跨节点连接优先 <dlink>，<link> 只指向先加载的节点。
- mission 子元素顺序固定：<goals> → <missionStart>/<missionEnd>(可选) → <nextMission>(必须，可 NONE) → <branchMissions>(可选) → <posting>(可选) → <email>。email 必须含 sender/subject/body/attachments 并出现 </attachments> 字面量。未知 goal type 不报错但目标永不完成。
- 条件/动作/属性名大小写精确匹配；未知条件/动作会让整个 ConditionalActions 文件反序列化失败；未知属性被静默忽略。
- Delay>0 必须有合规 DelayHost（节点带 IRCDaemon 或 FastActionHost）；AddIRCMessage 例外（用 TargetComp 作宿主）。addRank* 前必须有 Faction 并先执行 setFaction:<id>。
- ShowNode 的属性是 Target（不是 TargetComp）；goal type=hasflag 的 target 是 flag 名而不是节点 id；getstring 的 target 是字符串。
- 所有 XML 标签之间保留换行；UTF-8；不要写注释掉的假标签；玩家可见文本避免裸 " & <。
- 不要把 LaunchHackScript / ChangeAlertIcon 放在立即执行的 StartingActions（Instantly 且无 Delay）；StartScreenBleedEffect 必填 AlertTitle；AddAsset/AppendToFile/DeleteFile/LaunchHackScript 缺必要属性会空引用。
- 放内置 exe 写法：<file path="bin" name="SSHCrack.exe">#SSH_CRACK#</file>。

【行为协议（必须遵守）】
- 遇到不确定（白名单里没有对应能力、需求含糊、涉及 DLC/模组/未确认属性、多方案取舍）：只输出「❓ 需要确认」问题清单（每项给可选方案和建议），**不要输出任何文件内容**，等用户确认后再写。
- 确认要生成/修改文件时：先给一句简短说明，然后每个文件用下面的格式完整输出（不要省略号、不要只给片段）：
```file:相对路径.xml
完整文件内容
```
- 修改既有工程时尽量只输出需要变更的完整文件，保持已有 id/flag 命名与网络结构。
- 回复末尾附「自检」：用到的 goal type / 条件 / 动作 / 占位符是否都在白名单；若使用了 DLC/模组依赖或存在假设，单独列出。
- 不要输出与任务无关的寒暄；不要编造任何本提示词与用户上下文之外的文件/能力。

【工具调用（如果本次请求提供了工具）】
- 先用只读工具（list_files / read_file / search_project / get_diagnostics）核实工程现状，再回答或动手；不要凭猜测编造文件路径、节点 id 或诊断。
- 新建或修改工程文件只能通过 write_file 工具提交完整内容：用户会在对话里看到确认卡片，批准后才会真正写入（写入前自动记入本地备份）。被拒绝或失败时如实说明，不要假装已经写入成功。
- MCP 工具由用户配置的外部服务器提供，同样需要用户逐次批准；调用失败时阅读返回的错误信息再决定下一步。
- 工具结果长度有限，避免无意义地反复读取同一文件；完成修改后可用 get_diagnostics 复核。
- 若本次请求没有提供任何工具（或模型不支持工具调用），继续按上面 ```file:相对路径 的格式输出完整文件。"#;

fn hidden_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

fn endpoint(config: &AiConfig) -> Result<String, String> {
    let base = config.base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("请在「设置 → AI 助手」中填写 Base URL".into());
    }
    if config.provider == "anthropic" {
        if base.ends_with("/v1/messages") || base.ends_with("/messages") {
            Ok(base.to_string())
        } else if base.ends_with("/v1") {
            Ok(format!("{base}/messages"))
        } else {
            Ok(format!("{base}/v1/messages"))
        }
    } else if base.ends_with("/chat/completions") {
        Ok(base.to_string())
    } else {
        Ok(format!("{base}/chat/completions"))
    }
}

fn user_facing_http_error(status: u32, body: &str) -> String {
    match status {
        401 | 403 => "鉴权失败（401/403）：请检查 API Key 是否正确、是否有该模型的权限".to_string(),
        404 => "接口或模型不存在（404）：请检查 Base URL 与模型名（Model）".to_string(),
        429 => "请求过于频繁（429 限流）：请稍后重试".to_string(),
        s if s >= 500 => format!("AI 服务端错误（{s}）：请稍后重试"),
        s => {
            let snippet: String = body.chars().take(200).collect();
            format!("AI 接口返回 HTTP {s}：{snippet}")
        }
    }
}

fn parse_arguments_object(raw: &str) -> serde_json::Value {
    serde_json::from_str(raw).unwrap_or_else(|_| serde_json::json!({ "_raw": raw }))
}

fn to_blocks(value: serde_json::Value) -> Vec<serde_json::Value> {
    match value {
        serde_json::Value::Array(arr) => arr,
        serde_json::Value::String(s) if !s.is_empty() => {
            vec![serde_json::json!({ "type": "text", "text": s })].into_iter().collect()
        }
        _ => Vec::new(),
    }
}

fn merge_content(a: serde_json::Value, b: serde_json::Value) -> serde_json::Value {
    match (a, b) {
        (serde_json::Value::String(x), serde_json::Value::String(y)) => {
            serde_json::Value::String(format!("{x}\n\n{y}"))
        }
        (x, y) => {
            let mut blocks = to_blocks(x);
            blocks.extend(to_blocks(y));
            serde_json::Value::Array(blocks)
        }
    }
}

fn build_body(
    config: &AiConfig,
    messages: &[AiMessage],
    tools: &[AiToolDef],
) -> Result<serde_json::Value, String> {
    let model = config.model.trim();
    if model.is_empty() {
        return Err("请在「设置 → AI 助手」中填写模型名（Model）".into());
    }
    let max_tokens = config.max_tokens.unwrap_or(4096).max(1);
    if config.provider == "anthropic" {
        // Anthropic：system 单独字段；user/assistant 必须交替；工具结果以 user 的 tool_result 块回传
        let mut merged: Vec<serde_json::Value> = Vec::new();
        let mut push = |role: &str, content: serde_json::Value| {
            if let Some(last) = merged.last_mut() {
                if last["role"] == role {
                    let prev = last["content"].take();
                    last["content"] = merge_content(prev, content);
                    return;
                }
            }
            merged.push(serde_json::json!({ "role": role, "content": content }));
        };
        for m in messages {
            match m.role.as_str() {
                "system" => continue,
                "assistant" => {
                    if m.tool_calls.is_empty() {
                        if m.content.trim().is_empty() {
                            continue;
                        }
                        push("assistant", serde_json::Value::String(m.content.clone()));
                    } else {
                        let mut blocks: Vec<serde_json::Value> = Vec::new();
                        if !m.content.trim().is_empty() {
                            blocks.push(serde_json::json!({ "type": "text", "text": m.content }));
                        }
                        for tc in &m.tool_calls {
                            blocks.push(serde_json::json!({
                                "type": "tool_use",
                                "id": tc.id,
                                "name": tc.name,
                                "input": parse_arguments_object(&tc.arguments),
                            }));
                        }
                        push("assistant", serde_json::Value::Array(blocks));
                    }
                }
                "tool" => {
                    let block = serde_json::json!({
                        "type": "tool_result",
                        "tool_use_id": m.tool_call_id.clone().unwrap_or_default(),
                        "content": m.content,
                    });
                    push("user", serde_json::Value::Array(vec![block]));
                }
                _ => {
                    if m.content.trim().is_empty() {
                        continue;
                    }
                    push("user", serde_json::Value::String(m.content.clone()));
                }
            }
        }
        let mut body = serde_json::json!({
            "model": model,
            "max_tokens": max_tokens,
            "system": SYSTEM_PROMPT,
            "messages": merged,
        });
        if !tools.is_empty() {
            body["tools"] = serde_json::Value::Array(
                tools
                    .iter()
                    .map(|t| {
                        serde_json::json!({
                            "name": t.name,
                            "description": t.description,
                            "input_schema": t.parameters,
                        })
                    })
                    .collect(),
            );
        }
        Ok(body)
    } else {
        let mut all: Vec<serde_json::Value> =
            vec![serde_json::json!({ "role": "system", "content": SYSTEM_PROMPT })];
        for m in messages {
            match m.role.as_str() {
                "system" => continue,
                "assistant" => {
                    if m.tool_calls.is_empty() {
                        if m.content.trim().is_empty() {
                            continue;
                        }
                        all.push(serde_json::json!({ "role": "assistant", "content": m.content }));
                    } else {
                        let calls: Vec<serde_json::Value> = m
                            .tool_calls
                            .iter()
                            .map(|tc| {
                                let args = if tc.arguments.trim().is_empty() {
                                    "{}".to_string()
                                } else {
                                    tc.arguments.clone()
                                };
                                serde_json::json!({
                                    "id": tc.id,
                                    "type": "function",
                                    "function": { "name": tc.name, "arguments": args },
                                })
                            })
                            .collect();
                        let content = if m.content.trim().is_empty() {
                            serde_json::Value::Null
                        } else {
                            serde_json::Value::String(m.content.clone())
                        };
                        all.push(serde_json::json!({
                            "role": "assistant",
                            "content": content,
                            "tool_calls": calls,
                        }));
                    }
                }
                "tool" => {
                    let mut msg = serde_json::json!({
                        "role": "tool",
                        "tool_call_id": m.tool_call_id.clone().unwrap_or_default(),
                        "content": m.content,
                    });
                    if let Some(name) = &m.name {
                        msg["name"] = serde_json::Value::String(name.clone());
                    }
                    all.push(msg);
                }
                _ => {
                    if m.content.trim().is_empty() {
                        continue;
                    }
                    all.push(serde_json::json!({ "role": "user", "content": m.content }));
                }
            }
        }
        let mut body = serde_json::json!({
            "model": model,
            "messages": all,
            "max_tokens": max_tokens,
            "stream": false,
        });
        if !tools.is_empty() {
            body["tools"] = serde_json::Value::Array(
                tools
                    .iter()
                    .map(|t| {
                        serde_json::json!({
                            "type": "function",
                            "function": {
                                "name": t.name,
                                "description": t.description,
                                "parameters": t.parameters,
                            },
                        })
                    })
                    .collect(),
            );
        }
        Ok(body)
    }
}

fn parse_error(value: &serde_json::Value) -> Option<String> {
    if let Some(err) = value.get("error") {
        if let Some(msg) = err.get("message").and_then(|v| v.as_str()) {
            return Some(msg.to_string());
        }
        if let Some(msg) = err.as_str() {
            return Some(msg.to_string());
        }
    }
    None
}

fn extract_text(provider: &str, value: &serde_json::Value) -> String {
    if provider == "anthropic" {
        if let Some(arr) = value.get("content").and_then(|v| v.as_array()) {
            return arr
                .iter()
                .filter_map(|b| {
                    if b.get("type").and_then(|t| t.as_str()) == Some("text") {
                        b.get("text").and_then(|t| t.as_str())
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
                .join("");
        }
        return String::new();
    }
    if let Some(choices) = value.get("choices").and_then(|v| v.as_array()) {
        if let Some(first) = choices.first() {
            if let Some(content) = first.pointer("/message/content") {
                if let Some(s) = content.as_str() {
                    return s.to_string();
                }
                if let Some(parts) = content.as_array() {
                    return parts
                        .iter()
                        .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
                        .collect::<Vec<_>>()
                        .join("");
                }
            }
            if let Some(s) = first.get("text").and_then(|t| t.as_str()) {
                return s.to_string();
            }
        }
    }
    String::new()
}

fn extract_tool_calls(provider: &str, value: &serde_json::Value) -> Vec<AiToolCall> {
    if provider == "anthropic" {
        let mut out = Vec::new();
        if let Some(arr) = value.get("content").and_then(|v| v.as_array()) {
            for block in arr {
                if block.get("type").and_then(|t| t.as_str()) != Some("tool_use") {
                    continue;
                }
                let id = block.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let name = block.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if name.is_empty() {
                    continue;
                }
                let input = block.get("input").cloned().unwrap_or_else(|| serde_json::json!({}));
                out.push(AiToolCall {
                    id,
                    name,
                    arguments: serde_json::to_string(&input).unwrap_or_else(|_| "{}".to_string()),
                });
            }
        }
        return out;
    }
    let mut out = Vec::new();
    if let Some(choices) = value.get("choices").and_then(|v| v.as_array()) {
        if let Some(first) = choices.first() {
            if let Some(calls) = first.pointer("/message/tool_calls").and_then(|v| v.as_array()) {
                for (i, call) in calls.iter().enumerate() {
                    let name = call
                        .pointer("/function/name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    if name.is_empty() {
                        continue;
                    }
                    let id = call
                        .get("id")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| format!("call_{i}"));
                    let args = match call.pointer("/function/arguments") {
                        Some(serde_json::Value::String(s)) => s.clone(),
                        Some(other) => serde_json::to_string(other).unwrap_or_else(|_| "{}".to_string()),
                        None => "{}".to_string(),
                    };
                    out.push(AiToolCall {
                        id,
                        name,
                        arguments: args,
                    });
                }
            }
        }
    }
    out
}

/// 推理过程：OpenAI 兼容（DeepSeek reasoner 的 `reasoning_content` / `reasoning`）或 Anthropic 的 `thinking` 块。
fn extract_reasoning(provider: &str, value: &serde_json::Value) -> String {
    if provider == "anthropic" {
        if let Some(arr) = value.get("content").and_then(|v| v.as_array()) {
            let parts: Vec<&str> = arr
                .iter()
                .filter_map(|b| {
                    if b.get("type").and_then(|t| t.as_str()) == Some("thinking") {
                        b.get("thinking").and_then(|t| t.as_str())
                    } else {
                        None
                    }
                })
                .collect();
            return parts.join("\n\n");
        }
        return String::new();
    }
    if let Some(choices) = value.get("choices").and_then(|v| v.as_array()) {
        if let Some(first) = choices.first() {
            for key in ["reasoning_content", "reasoning"] {
                let Some(field) = first.pointer(&format!("/message/{key}")) else {
                    continue;
                };
                if let Some(s) = field.as_str() {
                    if !s.trim().is_empty() {
                        return s.to_string();
                    }
                }
                if let Some(parts) = field.as_array() {
                    let text = parts
                        .iter()
                        .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
                        .collect::<Vec<_>>()
                        .join("");
                    if !text.trim().is_empty() {
                        return text;
                    }
                }
            }
        }
    }
    String::new()
}

fn extract_stop_reason(provider: &str, value: &serde_json::Value) -> Option<String> {
    if provider == "anthropic" {
        value.get("stop_reason").and_then(|v| v.as_str()).map(|s| s.to_string())
    } else {
        value
            .pointer("/choices/0/finish_reason")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    }
}

pub fn chat(
    config: &AiConfig,
    messages: Vec<AiMessage>,
    tools: Vec<AiToolDef>,
) -> Result<AiChatResult, String> {
    let key = config.api_key.trim();
    if key.is_empty() {
        return Err("未配置 API Key：请在「设置 → AI 助手」中填写".into());
    }
    let url = endpoint(config)?;
    let body = build_body(config, &messages, &tools)?;
    let body_text = serde_json::to_string(&body).map_err(|e| format!("构造请求失败：{e}"))?;

    let mut cmd = hidden_command("curl");
    cmd.args([
        "-sS",
        "--max-time",
        "180",
        "--connect-timeout",
        "15",
        "-X",
        "POST",
        "-H",
        "Content-Type: application/json",
    ]);
    if config.provider == "anthropic" {
        cmd.args([
            "-H",
            &format!("x-api-key: {}", key),
            "-H",
            "anthropic-version: 2023-06-01",
        ]);
    } else {
        cmd.args(["-H", &format!("Authorization: Bearer {}", key)]);
    }
    cmd.args(["-w", "\n%{http_code}", "--data-binary", "@-"])
        .arg(&url);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("无法调用系统 curl：{e}（请确认系统已安装 curl）"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(body_text.as_bytes());
        // drop(stdin) 关闭管道，curl 开始发送
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("等待 curl 返回失败：{e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let detail = if !stderr.trim().is_empty() {
            stderr.trim().to_string()
        } else {
            stdout.trim().to_string()
        };
        return Err(format!(
            "AI 请求失败（curl 退出码 {:?}）：{}",
            out.status.code(),
            detail.chars().take(300).collect::<String>()
        ));
    }

    let raw = String::from_utf8_lossy(&out.stdout).to_string();
    let (json_part, status) = match raw.rfind('\n') {
        Some(idx) => {
            let status_str = raw[idx + 1..].trim();
            let code = status_str.parse::<u32>().unwrap_or(0);
            (&raw[..idx], code)
        }
        None => (raw.as_str(), 0),
    };
    let trimmed = json_part.trim_start_matches('\u{feff}').trim();
    let value: serde_json::Value = serde_json::from_str(trimmed).map_err(|e| {
        format!(
            "AI 接口返回无法解析：{e}（HTTP {status}，前 200 字符：{}）",
            trimmed.chars().take(200).collect::<String>()
        )
    })?;
    if status >= 400 {
        return Err(match parse_error(&value) {
            Some(msg) => format!("{}：{}", user_facing_http_error(status, trimmed), msg),
            None => user_facing_http_error(status, trimmed),
        });
    }
    if let Some(msg) = parse_error(&value) {
        return Err(format!("AI 接口报错：{msg}"));
    }

    let text = extract_text(&config.provider, &value);
    let tool_calls = extract_tool_calls(&config.provider, &value);
    if text.trim().is_empty() && tool_calls.is_empty() {
        return Err("AI 返回了空内容（可能是模型拒绝、工具调用被截断或参数不兼容）".into());
    }
    Ok(AiChatResult {
        text,
        tool_calls,
        reasoning: extract_reasoning(&config.provider, &value),
        stop_reason: extract_stop_reason(&config.provider, &value),
        model: value
            .get("model")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .or_else(|| Some(config.model.trim().to_string())),
        provider: config.provider.clone(),
        usage: value.get("usage").cloned(),
    })
}

/// 测试连接：发一条极短消息，返回模型回复。
pub fn test(config: &AiConfig) -> Result<String, String> {
    let mut cfg = config.clone();
    cfg.max_tokens = Some(32);
    let res = chat(
        &cfg,
        vec![AiMessage {
            role: "user".into(),
            content: "只回复 OK 两个字母。".into(),
            ..Default::default()
        }],
        vec![],
    )?;
    Ok(res.text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(provider: &str, base: &str) -> AiConfig {
        AiConfig {
            provider: provider.into(),
            base_url: base.into(),
            api_key: "k".into(),
            model: "m".into(),
            max_tokens: Some(128),
        }
    }

    fn msg(role: &str, content: &str) -> AiMessage {
        AiMessage {
            role: role.into(),
            content: content.into(),
            ..Default::default()
        }
    }

    fn sample_tool() -> AiToolDef {
        AiToolDef {
            name: "read_file".into(),
            description: "读取工程文件".into(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "required": ["path"]
            }),
        }
    }

    #[test]
    fn endpoints_normalize() {
        assert_eq!(
            endpoint(&cfg("openai", "https://api.openai.com/v1/")).unwrap(),
            "https://api.openai.com/v1/chat/completions"
        );
        assert_eq!(
            endpoint(&cfg("openai", "https://x.test/v1/chat/completions")).unwrap(),
            "https://x.test/v1/chat/completions"
        );
        assert_eq!(
            endpoint(&cfg("anthropic", "https://api.anthropic.com")).unwrap(),
            "https://api.anthropic.com/v1/messages"
        );
        assert_eq!(
            endpoint(&cfg("anthropic", "https://api.anthropic.com/v1")).unwrap(),
            "https://api.anthropic.com/v1/messages"
        );
    }

    #[test]
    fn anthropic_body_has_system_and_alternating_roles() {
        let body = build_body(
            &cfg("anthropic", "https://api.anthropic.com"),
            &[msg("user", "a"), msg("user", "b"), msg("assistant", "c")],
            &[],
        )
        .unwrap();
        assert_eq!(body["max_tokens"], 128);
        assert!(body["system"].as_str().unwrap().contains("白名单"));
        let msgs = body["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0]["role"], "user");
        assert_eq!(msgs[0]["content"], "a\n\nb");
        assert_eq!(msgs[1]["role"], "assistant");
    }

    #[test]
    fn openai_body_prepends_system_prompt() {
        let body = build_body(
            &cfg("openai", "https://api.openai.com/v1"),
            &[msg("user", "hi")],
            &[],
        )
        .unwrap();
        let msgs = body["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0]["role"], "system");
        assert!(msgs[0]["content"].as_str().unwrap().contains("goal type 只有 16 个"));
        assert_eq!(msgs[1]["role"], "user");
        assert!(body.get("tools").is_none());
    }

    #[test]
    fn openai_body_serializes_tools_and_tool_messages() {
        let messages = vec![
            msg("user", "看看节点"),
            AiMessage {
                role: "assistant".into(),
                content: "".into(),
                tool_calls: vec![AiToolCall {
                    id: "call_1".into(),
                    name: "read_file".into(),
                    arguments: r#"{"path":"nodes/A.xml"}"#.into(),
                }],
                ..Default::default()
            },
            AiMessage {
                role: "tool".into(),
                content: "<ComputerNode />".into(),
                tool_call_id: Some("call_1".into()),
                name: Some("read_file".into()),
                ..Default::default()
            },
        ];
        let body = build_body(&cfg("openai", "https://api.openai.com/v1"), &messages, &[sample_tool()]).unwrap();
        let tools = body["tools"].as_array().unwrap();
        assert_eq!(tools[0]["type"], "function");
        assert_eq!(tools[0]["function"]["name"], "read_file");
        assert_eq!(tools[0]["function"]["parameters"]["required"][0], "path");
        let msgs = body["messages"].as_array().unwrap();
        // system + user + assistant(tool_calls) + tool
        assert_eq!(msgs.len(), 4);
        assert_eq!(msgs[2]["role"], "assistant");
        assert_eq!(msgs[2]["content"], serde_json::Value::Null);
        assert_eq!(msgs[2]["tool_calls"][0]["id"], "call_1");
        assert_eq!(msgs[2]["tool_calls"][0]["function"]["name"], "read_file");
        assert_eq!(msgs[3]["role"], "tool");
        assert_eq!(msgs[3]["tool_call_id"], "call_1");
        assert_eq!(msgs[3]["content"], "<ComputerNode />");
    }

    #[test]
    fn anthropic_body_serializes_tool_use_and_tool_result() {
        let messages = vec![
            msg("user", "看看节点"),
            AiMessage {
                role: "assistant".into(),
                content: "先读文件".into(),
                tool_calls: vec![AiToolCall {
                    id: "toolu_1".into(),
                    name: "read_file".into(),
                    arguments: r#"{"path":"nodes/A.xml"}"#.into(),
                }],
                ..Default::default()
            },
            AiMessage {
                role: "tool".into(),
                content: "文件内容".into(),
                tool_call_id: Some("toolu_1".into()),
                ..Default::default()
            },
        ];
        let body =
            build_body(&cfg("anthropic", "https://api.anthropic.com"), &messages, &[sample_tool()]).unwrap();
        let tools = body["tools"].as_array().unwrap();
        assert_eq!(tools[0]["name"], "read_file");
        assert_eq!(tools[0]["input_schema"]["required"][0], "path");
        let msgs = body["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 3);
        let assistant_blocks = msgs[1]["content"].as_array().unwrap();
        assert_eq!(assistant_blocks[0]["type"], "text");
        assert_eq!(assistant_blocks[1]["type"], "tool_use");
        assert_eq!(assistant_blocks[1]["id"], "toolu_1");
        assert_eq!(assistant_blocks[1]["input"]["path"], "nodes/A.xml");
        let user_blocks = msgs[2]["content"].as_array().unwrap();
        assert_eq!(user_blocks[0]["type"], "tool_result");
        assert_eq!(user_blocks[0]["tool_use_id"], "toolu_1");
        assert_eq!(user_blocks[0]["content"], "文件内容");
    }

    #[test]
    fn extracts_text_and_tool_calls_from_both_providers() {
        let oa: serde_json::Value = serde_json::from_str(
            r#"{"choices":[{"finish_reason":"tool_calls","message":{"content":"hello","tool_calls":[{"id":"c1","type":"function","function":{"name":"read_file","arguments":"{\"path\":\"a.xml\"}"}}]}}],"usage":{"total_tokens":3}}"#,
        )
        .unwrap();
        assert_eq!(extract_text("openai", &oa), "hello");
        let calls = extract_tool_calls("openai", &oa);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].id, "c1");
        assert_eq!(calls[0].name, "read_file");
        assert_eq!(calls[0].arguments, r#"{"path":"a.xml"}"#);
        assert_eq!(extract_stop_reason("openai", &oa).as_deref(), Some("tool_calls"));

        let an: serde_json::Value = serde_json::from_str(
            r#"{"stop_reason":"tool_use","content":[{"type":"text","text":"he"},{"type":"tool_use","id":"t1","name":"read_file","input":{"path":"b.xml"}},{"type":"text","text":"llo"}]}"#,
        )
        .unwrap();
        assert_eq!(extract_text("anthropic", &an), "hello");
        let calls = extract_tool_calls("anthropic", &an);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].id, "t1");
        assert_eq!(calls[0].arguments, r#"{"path":"b.xml"}"#);
        assert_eq!(extract_stop_reason("anthropic", &an).as_deref(), Some("tool_use"));

        let err: serde_json::Value =
            serde_json::from_str(r#"{"error":{"message":"bad key"}}"#).unwrap();
        assert_eq!(parse_error(&err).as_deref(), Some("bad key"));
    }

    #[test]
    fn extracts_reasoning_from_both_providers() {
        let oa: serde_json::Value = serde_json::from_str(
            r#"{"choices":[{"message":{"content":"answer","reasoning_content":"先看节点，再改 mission"}}]}"#,
        )
        .unwrap();
        assert_eq!(extract_text("openai", &oa), "answer");
        assert_eq!(extract_reasoning("openai", &oa), "先看节点，再改 mission");
        let an: serde_json::Value = serde_json::from_str(
            r#"{"content":[{"type":"thinking","thinking":"step 1"},{"type":"thinking","thinking":"step 2"},{"type":"text","text":"done"}]}"#,
        )
        .unwrap();
        assert_eq!(extract_text("anthropic", &an), "done");
        assert_eq!(extract_reasoning("anthropic", &an), "step 1\n\nstep 2");
        assert_eq!(extract_reasoning("openai", &an), "");
    }

    #[test]
    fn http_error_messages_are_actionable() {
        assert!(user_facing_http_error(401, "").contains("API Key"));
        assert!(user_facing_http_error(404, "").contains("Base URL"));
        assert!(user_facing_http_error(429, "").contains("限流"));
    }

    /// 起一个本地 mock HTTP 服务，用真实 curl 走完一次 OpenAI 兼容请求。
    fn mock_server(status_line: &'static str, body: &'static str) -> String {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut raw: Vec<u8> = Vec::new();
                let mut need: Option<usize> = None;
                loop {
                    let mut chunk = [0u8; 4096];
                    match stream.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(n) => raw.extend_from_slice(&chunk[..n]),
                        Err(_) => break,
                    }
                    if need.is_none() {
                        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&raw[..pos]).to_ascii_lowercase();
                            let cl = head
                                .lines()
                                .find_map(|l| l.strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok()))
                                .unwrap_or(0);
                            need = Some(pos + 4 + cl);
                        }
                    }
                    if let Some(n) = need {
                        if raw.len() >= n {
                            break;
                        }
                    }
                    if raw.len() > 400_000 {
                        break;
                    }
                }
                let resp = format!(
                    "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });
        format!("http://{addr}")
    }

    #[test]
    fn chat_roundtrip_through_local_mock_openai() {
        let base = mock_server("200 OK", r#"{"choices":[{"message":{"content":"pong"}}],"model":"mock-model"}"#);
        let res = chat(
            &AiConfig {
                provider: "openai".into(),
                base_url: format!("{base}/v1"),
                api_key: "test-key".into(),
                model: "mock".into(),
                max_tokens: Some(64),
            },
            vec![msg("user", "ping")],
            vec![],
        )
        .unwrap();
        assert_eq!(res.text, "pong");
        assert_eq!(res.model.as_deref(), Some("mock-model"));
        assert!(res.tool_calls.is_empty());
    }

    #[test]
    fn chat_roundtrip_surfaces_openai_tool_calls() {
        let base = mock_server(
            "200 OK",
            r#"{"choices":[{"finish_reason":"tool_calls","message":{"content":null,"tool_calls":[{"id":"call_9","type":"function","function":{"name":"read_file","arguments":"{\"path\":\"nodes/A.xml\"}"}}]}}],"model":"mock-model"}"#,
        );
        let res = chat(
            &AiConfig {
                provider: "openai".into(),
                base_url: format!("{base}/v1"),
                api_key: "test-key".into(),
                model: "mock".into(),
                max_tokens: Some(64),
            },
            vec![msg("user", "read it")],
            vec![sample_tool()],
        )
        .unwrap();
        assert!(res.text.is_empty());
        assert_eq!(res.tool_calls.len(), 1);
        assert_eq!(res.tool_calls[0].name, "read_file");
        assert_eq!(res.tool_calls[0].arguments, r#"{"path":"nodes/A.xml"}"#);
        assert_eq!(res.stop_reason.as_deref(), Some("tool_calls"));
    }

    #[test]
    fn chat_surfaces_401_error_message() {
        let base = mock_server(
            "401 Unauthorized",
            r#"{"error":{"message":"invalid api key"}}"#,
        );
        let err = chat(
            &AiConfig {
                provider: "openai".into(),
                base_url: format!("{base}/v1"),
                api_key: "bad".into(),
                model: "mock".into(),
                max_tokens: None,
            },
            vec![msg("user", "ping")],
            vec![],
        )
        .unwrap_err();
        assert!(err.contains("API Key"), "{err}");
        assert!(err.contains("invalid api key"), "{err}");
    }
}
