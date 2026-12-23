//! 在工程根目录执行终端命令（供 AI 助手的 `run_command` 工具使用）。
//!
//! 安全边界：只有用户在前端「AI 权限」里开启命令执行、并在对话里逐次批准后才会调用；
//! 命令固定在工作区根目录运行，超时会结束整个进程树，stdout/stderr 会被截断后返回。

use serde::Serialize;
use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize)]
pub struct CommandResult {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
}

const MAX_OUTPUT: usize = 64_000;

fn truncate_output(text: &str) -> String {
    if text.chars().count() <= MAX_OUTPUT / 2 {
        text.to_string()
    } else {
        let cut: String = text.chars().take(MAX_OUTPUT / 3).collect();
        format!("{cut}\n…（输出过长，已截断）")
    }
}

#[cfg(windows)]
fn build_command(command: &str) -> Command {
    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new("cmd");
    cmd.creation_flags(0x0800_0000);
    cmd.arg("/C");
    // raw_arg 原样拼接命令，避免 Rust 对引号/空格二次转义
    cmd.raw_arg(command);
    cmd
}

#[cfg(not(windows))]
fn build_command(command: &str) -> Command {
    let mut cmd = Command::new("sh");
    cmd.args(["-c", command]);
    cmd
}

#[cfg(windows)]
fn kill_tree(child: &mut Child) {
    use std::os::windows::process::CommandExt;
    if let Ok(mut killer) = Command::new("taskkill")
        .args(["/F", "/T", "/PID", &child.id().to_string()])
        .creation_flags(0x0800_0000)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        let _ = killer.wait();
    }
    let _ = child.kill();
}

#[cfg(not(windows))]
fn kill_tree(child: &mut Child) {
    let _ = child.kill();
}

fn spawn_reader<R: Read + Send + 'static>(
    reader: Option<R>,
    buf: Arc<Mutex<String>>,
) -> Option<std::thread::JoinHandle<()>> {
    let mut reader = reader?;
    Some(std::thread::spawn(move || {
        let mut data: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if data.len() < MAX_OUTPUT * 2 {
                        data.extend_from_slice(&chunk[..n]);
                    }
                }
            }
        }
        if let Ok(mut guard) = buf.lock() {
            *guard = String::from_utf8_lossy(&data).to_string();
        }
    }))
}

/// 在 `dir` 下执行 `command`（经 cmd /C 或 sh -c），超时强制结束。
pub fn run_in(dir: &Path, command: &str, timeout_ms: Option<u64>) -> Result<CommandResult, String> {
    let command = command.trim();
    if command.is_empty() {
        return Err("命令为空".into());
    }
    if command.chars().count() > 4000 {
        return Err("命令过长（上限 4000 字符）".into());
    }
    let timeout = Duration::from_millis(timeout_ms.unwrap_or(30_000).clamp(500, 120_000));
    let mut cmd = build_command(command);
    cmd.current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("无法执行命令：{e}"))?;
    let out_buf = Arc::new(Mutex::new(String::new()));
    let err_buf = Arc::new(Mutex::new(String::new()));
    let out_handle = spawn_reader(child.stdout.take(), out_buf.clone());
    let err_handle = spawn_reader(child.stderr.take(), err_buf.clone());

    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let exit_code;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                exit_code = status.code();
                break;
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    kill_tree(&mut child);
                    let _ = child.wait();
                    exit_code = None;
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                kill_tree(&mut child);
                return Err(format!("等待命令结束失败：{e}"));
            }
        }
    }
    // 进程结束后管道会关闭，读取线程随即返回
    if let Some(h) = out_handle {
        let _ = h.join();
    }
    if let Some(h) = err_handle {
        let _ = h.join();
    }
    let stdout = out_buf.lock().map(|g| g.clone()).unwrap_or_default();
    let stderr = err_buf.lock().map(|g| g.clone()).unwrap_or_default();
    Ok(CommandResult {
        exit_code,
        stdout: truncate_output(&stdout),
        stderr: truncate_output(&stderr),
        timed_out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_command() {
        assert!(run_in(&std::env::temp_dir(), "   ", None).is_err());
    }

    #[test]
    fn runs_command_and_captures_output() {
        let res = run_in(&std::env::temp_dir(), "echo hnx-cmd-ok", Some(8000)).unwrap();
        assert!(!res.timed_out);
        assert_eq!(res.exit_code, Some(0));
        assert!(
            res.stdout.to_lowercase().contains("hnx-cmd-ok"),
            "stdout={}",
            res.stdout
        );
    }

    #[test]
    fn reports_nonzero_exit_code() {
        let res = run_in(&std::env::temp_dir(), "exit 7", Some(8000)).unwrap();
        assert!(!res.timed_out);
        assert_eq!(res.exit_code, Some(7));
    }

    #[test]
    fn kills_command_on_timeout() {
        let cmd = if cfg!(windows) {
            "ping -n 6 127.0.0.1 > nul"
        } else {
            "sleep 5"
        };
        let res = run_in(&std::env::temp_dir(), cmd, Some(400)).unwrap();
        assert!(res.timed_out);
        assert_eq!(res.exit_code, None);
    }
}
