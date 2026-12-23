//! 在线版本检查与安装包下载。
//!
//! 接口：
//! - `GET https://apicheckupdate.ctxcode.cn/HNX-Studio` → `{"Version":"26.12.17","notes":"..."}`
//! - `GET https://apicheckupdate.ctxcode.cn/HNX-Studio/exedownload` → 安装包二进制
//!
//! 网络请求复用系统 `curl`（与 `game.rs` 下载 Pathfinder 的做法一致），不新增依赖。

use serde::Serialize;
use std::cmp::Ordering;
use std::path::PathBuf;
use std::process::Command;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const VERSION_URL: &str = "https://apicheckupdate.ctxcode.cn/HNX-Studio";
const DOWNLOAD_URL: &str = "https://apicheckupdate.ctxcode.cn/HNX-Studio/exedownload";
const INSTALLER_NAME: &str = "HNX-Studio-installer.exe";

#[derive(Debug, Clone, Serialize)]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    pub notes: String,
    pub available: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateDownload {
    pub path: String,
    pub size: u64,
    pub version: String,
}

fn version_parts(s: &str) -> Vec<u64> {
    s.trim()
        .trim_start_matches(|c: char| c == 'v' || c == 'V')
        .split(['.', '-', '+'])
        .map(|seg| {
            let digits: String = seg.chars().take_while(|c| c.is_ascii_digit()).collect();
            digits.parse::<u64>().unwrap_or(0)
        })
        .collect()
}

/// 按点分数字比较版本（`26.12.17`）；缺位补 0。
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    let pa = version_parts(a);
    let pb = version_parts(b);
    let len = pa.len().max(pb.len());
    for i in 0..len {
        let x = pa.get(i).copied().unwrap_or(0);
        let y = pb.get(i).copied().unwrap_or(0);
        match x.cmp(&y) {
            Ordering::Equal => continue,
            other => return other,
        }
    }
    Ordering::Equal
}

fn user_agent() -> String {
    format!("HNX-Studio/{}", APP_VERSION)
}

/// 调用后台辅助程序（Windows 下隐藏控制台窗口，避免 GUI 进程里闪窗）。
fn hidden_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

pub fn check() -> Result<UpdateInfo, String> {
    let ua = user_agent();
    let out = hidden_command("curl")
        .args([
            "-sS",
            "--fail",
            "--max-time",
            "15",
            "-H",
            "Accept: application/json",
            "-A",
            ua.as_str(),
            VERSION_URL,
        ])
        .output()
        .map_err(|e| format!("无法调用 curl：{e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("检查更新失败：{}", err.trim()));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let text = text.trim_start_matches('\u{feff}').trim();
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("版本接口返回无法解析：{e}"))?;
    let latest = value
        .get("Version")
        .or_else(|| value.get("version"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "版本接口缺少 Version 字段".to_string())?;
    let notes = value
        .get("notes")
        .or_else(|| value.get("Notes"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let available = compare_versions(&latest, APP_VERSION) == Ordering::Greater;
    Ok(UpdateInfo {
        current: APP_VERSION.to_string(),
        latest,
        notes,
        available,
    })
}

fn updates_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("hnx-ide").join("updates")
}

fn safe_version(version: &str) -> Result<String, String> {
    let trimmed = version.trim();
    let ok = !trimmed.is_empty()
        && trimmed.len() <= 32
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    if !ok {
        return Err("版本号不合法".into());
    }
    Ok(trimmed.to_string())
}

pub fn download(version: &str) -> Result<UpdateDownload, String> {
    let version = safe_version(version)?;
    let dir = updates_dir().join(&version);
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建下载目录失败：{e}"))?;
    let dest = dir.join(INSTALLER_NAME);
    if dest.exists() {
        std::fs::remove_file(&dest).ok();
    }
    let ua = user_agent();
    let dest_arg = dest.display().to_string();
    let out = hidden_command("curl")
        .args([
            "-L",
            "--fail",
            "-sS",
            "--max-time",
            "900",
            "-H",
            "Accept: application/octet-stream",
            "-A",
            ua.as_str(),
            "-o",
            dest_arg.as_str(),
            DOWNLOAD_URL,
        ])
        .output()
        .map_err(|e| format!("无法调用 curl：{e}"))?;
    if !out.status.success() || !dest.is_file() {
        let err = String::from_utf8_lossy(&out.stderr);
        std::fs::remove_file(&dest).ok();
        return Err(format!("下载安装包失败：{}", err.trim()));
    }
    let size = std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
    Ok(UpdateDownload {
        path: dest.display().to_string(),
        size,
        version,
    })
}

fn ensure_in_updates(path: &str) -> Result<PathBuf, String> {
    let file = std::fs::canonicalize(path).map_err(|e| format!("安装包不存在：{e}"))?;
    let root = std::fs::canonicalize(updates_dir()).map_err(|e| format!("更新目录不存在：{e}"))?;
    if !file.starts_with(&root) {
        return Err("只能操作已下载到更新目录的安装包".into());
    }
    Ok(file)
}

pub fn reveal(path: &str) -> Result<(), String> {
    let file = ensure_in_updates(path)?;
    Command::new("explorer")
        .arg("/select,")
        .arg(&file)
        .spawn()
        .map_err(|e| format!("无法打开资源管理器：{e}"))?;
    Ok(())
}

pub fn run_installer(path: &str) -> Result<(), String> {
    let file = ensure_in_updates(path)?;
    Command::new(&file)
        .spawn()
        .map_err(|e| format!("无法启动安装包：{e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_dotted_versions() {
        assert_eq!(compare_versions("26.12.17", "26.12.17"), Ordering::Equal);
        assert_eq!(compare_versions("26.12.18", "26.12.17"), Ordering::Greater);
        assert_eq!(compare_versions("26.12.9", "26.12.17"), Ordering::Less);
        assert_eq!(compare_versions("27.1.0", "26.12.17"), Ordering::Greater);
        assert_eq!(compare_versions("26.12.17.1", "26.12.17"), Ordering::Greater);
        assert_eq!(compare_versions("v26.12.17", "26.12.17"), Ordering::Equal);
    }

    #[test]
    fn rejects_unsafe_version_segments() {
        assert!(safe_version("26.12.17").is_ok());
        assert!(safe_version("../x").is_err());
        assert!(safe_version("").is_err());
    }
}
