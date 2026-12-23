//! MCP（Model Context Protocol）客户端：让内置 AI 助手可以调用用户自行配置的 MCP 服务器工具。
//!
//! 支持两种传输：
//! - `stdio`：用启动命令拉起本地子进程（如 `npx -y @modelcontextprotocol/server-everything`），
//!   通过标准输入/输出交换按行分隔的 JSON-RPC 2.0 消息；每次探测/调用结束后结束子进程。
//! - `http`：Streamable HTTP 端点（POST JSON-RPC；响应可为 `application/json` 或 `text/event-stream`；
//!   记住服务端返回的 `Mcp-Session-Id`）。HTTP 请求复用系统 `curl`，与 `ai.rs` / `update.rs` 一致。
//!
//! 安全说明：stdio 命令会以当前用户权限在本机执行；本模块只负责协议通信，是否允许调用由前端让用户逐次批准。

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PROTOCOL_VERSION: &str = "2025-06-18";
const RPC_TIMEOUT: Duration = Duration::from_secs(45);
const MAX_TOOL_PAGES: usize = 8;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct McpServerConfig {
    pub id: String,
    pub name: String,
    /// `stdio`（默认）或 `http`
    #[serde(default = "default_transport")]
    pub transport: String,
    /// stdio：完整启动命令（由 cmd /C 或 sh -c 执行）
    #[serde(default)]
    pub command: String,
    /// stdio：环境变量，每行 `KEY=VALUE`
    #[serde(default)]
    pub env: String,
    /// http：Streamable HTTP 端点地址
    #[serde(default)]
    pub url: String,
    /// http：附加请求头，每行 `Key: Value`（如 Authorization）
    #[serde(default)]
    pub headers: String,
}

fn default_transport() -> String {
    "stdio".to_string()
}

#[derive(Debug, Clone, Serialize)]
pub struct McpTool {
    pub server_id: String,
    pub server_name: String,
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct McpCallResult {
    pub content: String,
    pub is_error: bool,
}

fn hidden_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

/// 解析 `KEY=VALUE` 或 `Key: Value` 形式的多行配置（忽略空行与 # 注释）。
fn parse_kv_lines(text: &str, sep: char) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once(sep) {
            let key = k.trim();
            if !key.is_empty() {
                out.push((key.to_string(), v.trim().to_string()));
            }
        }
    }
    out
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let cut: String = text.chars().take(max).collect();
        format!("{cut}\n…（内容过长，已截断）")
    }
}

fn format_call_result(result: &Value) -> McpCallResult {
    let is_error = result.get("isError").and_then(|v| v.as_bool()).unwrap_or(false);
    let mut parts: Vec<String> = Vec::new();
    if let Some(arr) = result.get("content").and_then(|v| v.as_array()) {
        for block in arr {
            match block.get("type").and_then(|v| v.as_str()) {
                Some("text") => {
                    if let Some(t) = block.get("text").and_then(|v| v.as_str()) {
                        parts.push(t.to_string());
                    }
                }
                Some("image") => parts.push("[图片内容，已省略]".to_string()),
                Some("audio") => parts.push("[音频内容，已省略]".to_string()),
                Some("resource") => {
                    if let Some(t) = block.pointer("/resource/text").and_then(|v| v.as_str()) {
                        parts.push(t.to_string());
                    } else {
                        parts.push("[资源内容，已省略]".to_string());
                    }
                }
                _ => {
                    if let Some(t) = block.get("text").and_then(|v| v.as_str()) {
                        parts.push(t.to_string());
                    }
                }
            }
        }
    }
    if parts.is_empty() {
        if let Some(sc) = result.get("structuredContent") {
            parts.push(serde_json::to_string_pretty(sc).unwrap_or_default());
        } else if result.is_null() {
            parts.push("(无返回内容)".to_string());
        } else {
            parts.push(result.to_string());
        }
    }
    McpCallResult {
        content: truncate_chars(&parts.join("\n"), 20_000),
        is_error,
    }
}

fn parse_tools(server: &McpServerConfig, result: &Value) -> (Vec<McpTool>, Option<String>) {
    let mut tools = Vec::new();
    if let Some(arr) = result.get("tools").and_then(|v| v.as_array()) {
        for t in arr {
            let name = t.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if name.is_empty() {
                continue;
            }
            let description = t
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let input_schema = t
                .get("inputSchema")
                .cloned()
                .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
            tools.push(McpTool {
                server_id: server.id.clone(),
                server_name: server.name.clone(),
                name,
                description,
                input_schema,
            });
        }
    }
    let next = result
        .get("nextCursor")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    (tools, next)
}

// ---------------------------------------------------------------------------
// stdio 传输
// ---------------------------------------------------------------------------

struct StdioSession {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<Value>,
    stderr_buf: Arc<Mutex<String>>,
    next_id: u64,
}

impl StdioSession {
    fn spawn(server: &McpServerConfig) -> Result<Self, String> {
        let command = server.command.trim();
        if command.is_empty() {
            return Err(format!("MCP 服务器「{}」未填写启动命令", server.name));
        }
        #[cfg(windows)]
        let mut cmd = {
            use std::os::windows::process::CommandExt;
            let mut c = Command::new("cmd");
            c.creation_flags(0x0800_0000);
            c.arg("/C");
            // raw_arg 原样拼接命令，避免 Rust 对带空格/引号的整条命令再次转义
            c.raw_arg(command);
            c
        };
        #[cfg(not(windows))]
        let mut cmd = {
            let mut c = Command::new("sh");
            c.args(["-c", command]);
            c
        };
        for (k, v) in parse_kv_lines(&server.env, '=') {
            cmd.env(k, v);
        }
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("无法启动 MCP 服务器「{}」：{e}", server.name))?;
        let stdin = child.stdin.take().ok_or("无法连接 MCP 服务器标准输入")?;
        let stdout = child.stdout.take().ok_or("无法连接 MCP 服务器标准输出")?;
        let stderr_buf = Arc::new(Mutex::new(String::new()));
        if let Some(stderr) = child.stderr.take() {
            let buf = stderr_buf.clone();
            std::thread::spawn(move || {
                let reader = BufReader::new(stderr);
                for line in reader.lines().map_while(Result::ok) {
                    if let Ok(mut guard) = buf.lock() {
                        if guard.len() < 4000 {
                            guard.push_str(&line);
                            guard.push('\n');
                        }
                    }
                }
            });
        }
        let (tx, rx) = mpsc::channel::<Value>();
        std::thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines().map_while(Result::ok) {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
                    if tx.send(value).is_err() {
                        break;
                    }
                }
            }
        });
        Ok(StdioSession {
            child,
            stdin,
            rx,
            stderr_buf,
            next_id: 1,
        })
    }

    fn stderr_tail(&self) -> String {
        self.stderr_buf
            .lock()
            .map(|g| {
                let text = g.trim();
                let tail: String = text.chars().rev().take(400).collect::<String>().chars().rev().collect();
                tail.replace('\n', " ")
            })
            .unwrap_or_default()
    }

    fn send_raw(&mut self, value: &Value) -> Result<(), String> {
        let mut text = serde_json::to_string(value).map_err(|e| e.to_string())?;
        text.push('\n');
        self.stdin
            .write_all(text.as_bytes())
            .map_err(|e| format!("写入 MCP 服务器失败：{e}"))?;
        self.stdin.flush().map_err(|e| format!("刷新 MCP 输入失败：{e}"))
    }

    fn notify(&mut self, method: &str, params: Value) -> Result<(), String> {
        self.send_raw(&json!({ "jsonrpc": "2.0", "method": method, "params": params }))
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        self.send_raw(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        let deadline = Instant::now() + RPC_TIMEOUT;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(format!("MCP 请求超时（{method}）"));
            }
            let msg = match self.rx.recv_timeout(remaining) {
                Ok(v) => v,
                Err(mpsc::RecvTimeoutError::Timeout) => return Err(format!("MCP 请求超时（{method}）")),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    let tail = self.stderr_tail();
                    return Err(if tail.is_empty() {
                        format!("MCP 服务器已退出（{method}）")
                    } else {
                        format!("MCP 服务器已退出（{method}）：{tail}")
                    });
                }
            };
            if msg.get("id").and_then(|v| v.as_u64()) != Some(id) {
                // 通知 / 其他请求的响应，跳过
                continue;
            }
            if let Some(err) = msg.get("error") {
                let text = err
                    .get("message")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| err.to_string());
                return Err(format!("MCP 错误：{text}"));
            }
            return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    fn initialize(&mut self, server: &McpServerConfig) -> Result<(), String> {
        self.request(
            "initialize",
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": { "name": "hnx-studio", "version": env!("CARGO_PKG_VERSION") }
            }),
        )
        .map_err(|e| format!("连接 MCP 服务器「{}」失败：{e}", server.name))?;
        self.notify("notifications/initialized", json!({}))?;
        Ok(())
    }

    fn list_tools(&mut self, server: &McpServerConfig) -> Result<Vec<McpTool>, String> {
        let mut all = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..MAX_TOOL_PAGES {
            let params = match &cursor {
                Some(c) => json!({ "cursor": c }),
                None => json!({}),
            };
            let result = self.request("tools/list", params)?;
            let (tools, next) = parse_tools(server, &result);
            all.extend(tools);
            if next.is_none() {
                break;
            }
            cursor = next;
        }
        Ok(all)
    }

    fn call_tool(&mut self, name: &str, arguments: Value) -> Result<McpCallResult, String> {
        let result = self.request("tools/call", json!({ "name": name, "arguments": arguments }))?;
        Ok(format_call_result(&result))
    }
}

impl Drop for StdioSession {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// ---------------------------------------------------------------------------
// Streamable HTTP 传输（curl）
// ---------------------------------------------------------------------------

struct HttpResp {
    status: u32,
    headers: Vec<(String, String)>,
    body: String,
}

impl HttpResp {
    fn header(&self, name: &str) -> Option<&str> {
        let lower = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|(k, _)| *k == lower)
            .map(|(_, v)| v.as_str())
    }
}

fn parse_http_output(raw: &str) -> Result<HttpResp, String> {
    let mut rest = raw;
    loop {
        let pos = rest
            .find("\r\n\r\n")
            .ok_or_else(|| "MCP HTTP 响应格式异常（缺少响应头）".to_string())?;
        let head = &rest[..pos];
        let body = &rest[pos + 4..];
        let mut lines = head.split("\r\n");
        let status_line = lines.next().unwrap_or("");
        let status = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0);
        if (100..200).contains(&status) {
            rest = body;
            continue;
        }
        let mut headers = Vec::new();
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
            }
        }
        return Ok(HttpResp {
            status,
            headers,
            body: body.to_string(),
        });
    }
}

fn rpc_from_response(resp: &HttpResp, id: u64) -> Result<Value, String> {
    let content_type = resp.header("content-type").unwrap_or("").to_ascii_lowercase();
    let value: Option<Value> = if content_type.contains("text/event-stream") {
        let mut found = None;
        for line in resp.body.lines() {
            let line = line.trim_end_matches('\r');
            if let Some(rest) = line.strip_prefix("data:") {
                let data = rest.trim();
                if data.is_empty() || data == "[DONE]" {
                    continue;
                }
                if let Ok(v) = serde_json::from_str::<Value>(data) {
                    if v.get("id").and_then(|x| x.as_u64()) == Some(id) {
                        found = Some(v);
                        break;
                    }
                }
            }
        }
        found
    } else {
        let trimmed = resp.body.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(serde_json::from_str::<Value>(trimmed).map_err(|e| {
                format!(
                    "MCP 响应无法解析：{e}（前 160 字符：{}）",
                    trimmed.chars().take(160).collect::<String>()
                )
            })?)
        }
    };
    let value = value.ok_or_else(|| "MCP 响应中没有找到对应的 JSON-RPC 结果".to_string())?;
    if let Some(err) = value.get("error") {
        let text = err
            .get("message")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| err.to_string());
        return Err(format!("MCP 错误：{text}"));
    }
    Ok(value.get("result").cloned().unwrap_or(Value::Null))
}

fn http_post(
    server: &McpServerConfig,
    session_id: &mut Option<String>,
    payload: &Value,
    expect_body: bool,
) -> Result<Option<HttpResp>, String> {
    let url = server.url.trim();
    if url.is_empty() {
        return Err(format!("MCP 服务器「{}」未填写地址（URL）", server.name));
    }
    let body_text = serde_json::to_string(payload).map_err(|e| e.to_string())?;
    let mut cmd = hidden_command("curl");
    cmd.args([
        "-sS",
        "--max-time",
        "60",
        "--connect-timeout",
        "10",
        "-i",
        "-X",
        "POST",
        "-H",
        "Content-Type: application/json",
        "-H",
        "Accept: application/json, text/event-stream",
    ]);
    for (k, v) in parse_kv_lines(&server.headers, ':') {
        cmd.args(["-H", &format!("{k}: {v}")]);
    }
    if let Some(sid) = session_id.as_ref() {
        cmd.args(["-H", &format!("Mcp-Session-Id: {sid}")]);
    }
    cmd.args(["--data-binary", "@-", url]);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("无法调用系统 curl：{e}（请确认系统已安装 curl）"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(body_text.as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        let detail: String = String::from_utf8_lossy(&out.stderr)
            .trim()
            .chars()
            .take(300)
            .collect();
        return Err(format!("连接 MCP 服务器「{}」失败：{detail}", server.name));
    }
    let raw = String::from_utf8_lossy(&out.stdout).to_string();
    if raw.trim().is_empty() {
        if expect_body {
            return Err(format!("MCP 服务器「{}」返回空响应", server.name));
        }
        return Ok(None);
    }
    let resp = parse_http_output(&raw).map_err(|e| format!("MCP 服务器「{}」{e}", server.name))?;
    if resp.status >= 400 {
        let snippet: String = resp.body.trim().chars().take(240).collect();
        return Err(format!(
            "MCP 服务器「{}」返回 HTTP {}：{}",
            server.name, resp.status, snippet
        ));
    }
    if let Some(sid) = resp.header("mcp-session-id") {
        if !sid.is_empty() {
            *session_id = Some(sid.to_string());
        }
    }
    Ok(Some(resp))
}

fn http_initialize(server: &McpServerConfig, session: &mut Option<String>) -> Result<(), String> {
    let init = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": { "name": "hnx-studio", "version": env!("CARGO_PKG_VERSION") }
        }
    });
    let resp = http_post(server, session, &init, true)?
        .ok_or_else(|| format!("MCP 服务器「{}」返回空响应", server.name))?;
    rpc_from_response(&resp, 1).map_err(|e| format!("连接 MCP 服务器「{}」失败：{e}", server.name))?;
    let note = json!({ "jsonrpc": "2.0", "method": "notifications/initialized", "params": {} });
    http_post(server, session, &note, false).map_err(|e| format!("MCP 初始化失败：{e}"))?;
    Ok(())
}

fn http_request(
    server: &McpServerConfig,
    session: &mut Option<String>,
    id: u64,
    method: &str,
    params: Value,
) -> Result<Value, String> {
    let payload = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
    let resp = http_post(server, session, &payload, true)?
        .ok_or_else(|| format!("MCP 服务器「{}」返回空响应", server.name))?;
    rpc_from_response(&resp, id)
}

fn http_probe(server: &McpServerConfig) -> Result<Vec<McpTool>, String> {
    let mut session: Option<String> = None;
    http_initialize(server, &mut session)?;
    let mut all = Vec::new();
    let mut cursor: Option<String> = None;
    for page in 0..MAX_TOOL_PAGES {
        let params = match &cursor {
            Some(c) => json!({ "cursor": c }),
            None => json!({}),
        };
        let result = http_request(server, &mut session, 2 + page as u64, "tools/list", params)?;
        let (tools, next) = parse_tools(server, &result);
        all.extend(tools);
        if next.is_none() {
            break;
        }
        cursor = next;
    }
    Ok(all)
}

fn http_call(
    server: &McpServerConfig,
    tool: &str,
    arguments: Value,
) -> Result<McpCallResult, String> {
    let mut session: Option<String> = None;
    http_initialize(server, &mut session)?;
    let result = http_request(
        server,
        &mut session,
        2,
        "tools/call",
        json!({ "name": tool, "arguments": arguments }),
    )?;
    Ok(format_call_result(&result))
}

// ---------------------------------------------------------------------------
// 对外入口
// ---------------------------------------------------------------------------

/// 连接 MCP 服务器并列出它提供的工具（stdio 会拉起子进程后关闭）。
pub fn probe(server: &McpServerConfig) -> Result<Vec<McpTool>, String> {
    match server.transport.as_str() {
        "http" => http_probe(server),
        _ => {
            let mut session = StdioSession::spawn(server)?;
            session.initialize(server)?;
            session.list_tools(server)
        }
    }
}

/// 调用 MCP 服务器上的某个工具。
pub fn call(server: &McpServerConfig, tool: &str, arguments: Value) -> Result<McpCallResult, String> {
    if tool.trim().is_empty() {
        return Err("缺少要调用的 MCP 工具名".into());
    }
    let arguments = if arguments.is_null() {
        json!({})
    } else {
        arguments
    };
    match server.transport.as_str() {
        "http" => http_call(server, tool, arguments),
        _ => {
            let mut session = StdioSession::spawn(server)?;
            session.initialize(server)?;
            session.call_tool(tool, arguments)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn stdio_server(command: String) -> McpServerConfig {
        McpServerConfig {
            id: "mock".into(),
            name: "Mock".into(),
            transport: "stdio".into(),
            command,
            env: String::new(),
            url: String::new(),
            headers: String::new(),
        }
    }

    #[test]
    fn parses_env_and_headers_lines() {
        let env = parse_kv_lines("# comment\nFOO=bar\nTOKEN = abc=def \n\nINVALID\n", '=');
        assert_eq!(env.len(), 2);
        assert_eq!(env[0], ("FOO".into(), "bar".into()));
        assert_eq!(env[1], ("TOKEN".into(), "abc=def".into()));
        let headers = parse_kv_lines("Authorization: Bearer x\nX-Test : 1", ':');
        assert_eq!(headers[0], ("Authorization".into(), "Bearer x".into()));
        assert_eq!(headers[1], ("X-Test".into(), "1".into()));
    }

    #[test]
    fn formats_tool_call_result_blocks() {
        let res = json!({
            "content": [
                { "type": "text", "text": "第一行" },
                { "type": "image", "data": "..." },
                { "type": "text", "text": "第二行" }
            ],
            "isError": false
        });
        let out = format_call_result(&res);
        assert!(!out.is_error);
        assert!(out.content.contains("第一行"));
        assert!(out.content.contains("[图片内容，已省略]"));
        assert!(out.content.contains("第二行"));
        let err = format_call_result(&json!({ "content": [{ "type": "text", "text": "boom" }], "isError": true }));
        assert!(err.is_error);
        assert_eq!(err.content, "boom");
    }

    #[test]
    fn stdio_probe_and_call_through_mock_node_server() {
        let script = r#"
const readline = require('readline');
const rl = readline.createInterface({ input: process.stdin });
rl.on('line', (line) => {
  if (!line.trim()) return;
  let msg;
  try { msg = JSON.parse(line); } catch { return; }
  if (msg.method === 'initialize') {
    console.log(JSON.stringify({ jsonrpc: '2.0', id: msg.id, result: { protocolVersion: '2025-06-18', capabilities: { tools: {} }, serverInfo: { name: 'mock', version: '1.0' } } }));
  } else if (msg.method === 'tools/list') {
    console.log(JSON.stringify({ jsonrpc: '2.0', id: msg.id, result: { tools: [ { name: 'echo', description: 'echo text', inputSchema: { type: 'object', properties: { text: { type: 'string' } }, required: ['text'] } } ] } }));
  } else if (msg.method === 'tools/call') {
    const text = (msg.params.arguments && msg.params.arguments.text) || '';
    console.log('not-json-log-line');
    console.log(JSON.stringify({ jsonrpc: '2.0', id: msg.id, result: { content: [ { type: 'text', text: 'echo:' + text } ], isError: false } }));
  }
});
"#;
        let path = std::env::temp_dir().join(format!("hnx_mcp_mock_{}.js", std::process::id()));
        std::fs::write(&path, script).unwrap();
        let server = stdio_server(format!("node \"{}\"", path.display()));
        let tools = probe(&server).expect("probe mock mcp server");
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].name, "echo");
        assert_eq!(tools[0].input_schema["properties"]["text"]["type"], "string");
        let res = call(&server, "echo", json!({ "text": "hi" })).expect("call echo tool");
        assert!(!res.is_error);
        assert_eq!(res.content, "echo:hi");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn http_probe_and_call_through_mock_server() {
        use std::net::TcpListener;
        use std::sync::atomic::{AtomicBool, Ordering};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let seen_session = Arc::new(AtomicBool::new(false));
        let seen_flag = seen_session.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut raw: Vec<u8> = Vec::new();
                let mut need: Option<usize> = None;
                let mut body_start = 0usize;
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
                                .find_map(|l| {
                                    l.strip_prefix("content-length:")
                                        .and_then(|v| v.trim().parse::<usize>().ok())
                                })
                                .unwrap_or(0);
                            body_start = pos + 4;
                            need = Some(body_start + cl);
                        }
                    }
                    if let Some(n) = need {
                        if raw.len() >= n {
                            break;
                        }
                    }
                }
                let head = String::from_utf8_lossy(&raw[..body_start.min(raw.len())]).to_ascii_lowercase();
                if head.contains("mcp-session-id: sess-123") {
                    seen_flag.store(true, Ordering::SeqCst);
                }
                let body = String::from_utf8_lossy(&raw[body_start.min(raw.len())..]).to_string();
                let msg: Value = serde_json::from_str(body.trim()).unwrap_or(Value::Null);
                let method = msg.get("method").and_then(|v| v.as_str()).unwrap_or("");
                let id = msg.get("id").cloned().unwrap_or(Value::Null);
                let (status, extra_headers, reply): (&str, &str, Option<Value>) = match method {
                    "initialize" => (
                        "200 OK",
                        "Mcp-Session-Id: sess-123\r\n",
                        Some(json!({ "jsonrpc": "2.0", "id": id, "result": { "protocolVersion": "2025-06-18", "capabilities": { "tools": {} } } })),
                    ),
                    "notifications/initialized" => ("202 Accepted", "", None),
                    "tools/list" => (
                        "200 OK",
                        "",
                        Some(json!({ "jsonrpc": "2.0", "id": id, "result": { "tools": [
                            { "name": "add", "description": "a plus b", "inputSchema": { "type": "object", "properties": { "a": { "type": "number" }, "b": { "type": "number" } }, "required": ["a", "b"] } }
                        ] } })),
                    ),
                    "tools/call" => {
                        let a = msg.pointer("/params/arguments/a").and_then(|v| v.as_f64()).unwrap_or(0.0);
                        let b = msg.pointer("/params/arguments/b").and_then(|v| v.as_f64()).unwrap_or(0.0);
                        let sum = a + b;
                        let text = if sum.fract() == 0.0 { format!("sum:{}", sum as i64) } else { format!("sum:{sum}") };
                        (
                            "200 OK",
                            "",
                            Some(json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [ { "type": "text", "text": text } ], "isError": false } })),
                        )
                    }
                    _ => ("200 OK", "", Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "method not found" } }))),
                };
                let reply_text = reply.map(|v| serde_json::to_string(&v).unwrap()).unwrap_or_default();
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{extra_headers}Content-Length: {}\r\nConnection: close\r\n\r\n{reply_text}",
                    reply_text.len()
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let server = McpServerConfig {
            id: "http-mock".into(),
            name: "HttpMock".into(),
            transport: "http".into(),
            command: String::new(),
            env: String::new(),
            url: format!("http://{addr}/mcp"),
            headers: "X-Test: 1".into(),
        };
        let tools = probe(&server).expect("http probe");
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].name, "add");
        assert_eq!(tools[0].input_schema["required"][0], "a");
        let res = call(&server, "add", json!({ "a": 2, "b": 3 })).expect("http call");
        assert_eq!(res.content, "sum:5");
        assert!(seen_session.load(Ordering::SeqCst), "后续请求应携带 Mcp-Session-Id");
    }
}
