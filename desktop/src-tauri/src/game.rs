//! 真游戏启动：定位 Hacknet、识别启动器、部署扩展、安装/卸载 Pathfinder、捕获启动日志。
//!
//! 依据：
//! - `_audit/decompiled/hacknet/Hacknet/Program.cs`：`-extstart` / `-enabledebug` 等参数；
//! - Pathfinder 官方安装器的 Python 源码（`PathfinderInstaller.py`）：
//!   解压 `Pathfinder.Release.zip` → 运行 `PathfinderPatcher.exe` → 删除 patcher 与
//!   `Mono.Cecil.dll` → `Hacknet.exe` 改名 `HacknetOld.exe`、`HacknetPathfinder.exe` 改名
//!   `Hacknet.exe`。
//!
//! 因此**装完后不存在 `HacknetPathfinder.exe`**，判断依据只能是 `HacknetOld.exe` 与
//! `BepInEx/plugins/PathfinderAPI.dll`，不能靠文件名。

use serde::Serialize;
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// 创建一个后台辅助进程命令（Windows 下隐藏控制台窗口，避免 GUI 进程里闪窗）。
fn hidden_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct LauncherCandidate {
    pub path: String,
    pub file_name: String,
    /// `original` | `pathfinder` | `unknown`
    pub kind: String,
    /// 判定依据，展示给用户
    pub evidence: String,
    pub size: u64,
    pub modified_ms: u64,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct GameInstall {
    pub exe: Option<String>,
    pub install_dir: Option<String>,
    pub extensions_dir: Option<String>,
    /// 推荐启动器：有 Pathfinder 版时优先它。
    pub launcher: Option<String>,
    /// 装过 Pathfinder 的痕迹（可能是被改名后的任意 exe）。
    pub pathfinder_launcher: Option<String>,
    /// `normal` | `half` | `broken` | `none`
    pub pathfinder_state: String,
    pub launchers: Vec<LauncherCandidate>,
    /// `saved` | `steam-registry` | `steam-library` | `common-path` | `none`
    pub source: String,
    /// 游戏目录下是否存在 `Content/DLC/DLCFaction.xml`（DLC1 安装标记）。
    pub dlc_installed: bool,
}

/// 一个可勾选的启动参数。
#[derive(Debug, Clone, Serialize)]
pub struct LaunchArgSpec {
    pub flag: String,
    pub label: String,
    pub detail: String,
    /// `safe` | `test` | `debug`
    pub risk: String,
}

pub fn launch_args() -> Vec<LaunchArgSpec> {
    vec![
        LaunchArgSpec {
            flag: "-altmonitor".into(),
            label: "副屏启动".into(),
            detail: "在第二块显示器打开游戏窗口，多屏调试方便，无副作用。".into(),
            risk: "safe".into(),
        },
        LaunchArgSpec {
            flag: "-enablefc".into(),
            label: "Force Complete".into(),
            detail: "强制完成任务判定（跳过任务卡点），只用于快速测试剧情；会改变真实流程表现。"
                .into(),
            risk: "test".into(),
        },
        LaunchArgSpec {
            flag: "-enabledebug".into(),
            label: "调试终端命令".into(),
            detail:
                "启用游戏内调试命令（_fh_ / _dscan / _ra_ / _reloadtext_ / _printflags）；不加则这些命令全部无效。"
                    .into(),
            risk: "debug".into(),
        },
    ]
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct LaunchReport {
    pub pid: u32,
    pub command: String,
    /// `-extstart` 进入的扩展；直接进主菜单时为 None。
    pub extension: Option<String>,
    pub deployed: bool,
    pub deployed_to: Option<String>,
    pub log_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GameStatus {
    pub running: bool,
    pub pid: Option<u32>,
    pub extension: Option<String>,
    pub log_path: Option<String>,
    pub error_lines: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct LogEntry {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub modified_ms: u64,
    pub error_lines: usize,
}

#[derive(Debug, Default)]
pub struct GameProc {
    pub child: Option<Child>,
    pub extension: Option<String>,
    pub log_path: Option<String>,
    pub errors: Arc<AtomicUsize>,
}

// ---------------------------------------------------------------------------
// 安装定位
// ---------------------------------------------------------------------------

fn looks_like_hacknet(dir: &Path) -> Option<PathBuf> {
    let exe = dir.join("Hacknet.exe");
    exe.is_file().then_some(exe)
}

fn steam_root_from_registry() -> Option<PathBuf> {
    let out = hidden_command("reg")
        .args(["query", "HKCU\\Software\\Valve\\Steam", "/v", "SteamPath"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().find(|l| l.contains("SteamPath"))?;
    let idx = line.find("REG_SZ")?;
    let raw = line[idx + "REG_SZ".len()..].trim().trim_matches('"');
    if raw.is_empty() {
        return None;
    }
    let path = PathBuf::from(raw.replace('/', "\\"));
    path.is_dir().then_some(path)
}

fn steam_libraries(steam_root: &Path) -> Vec<PathBuf> {
    let mut out = vec![steam_root.to_path_buf()];
    let vdf = steam_root.join("steamapps").join("libraryfolders.vdf");
    let Ok(text) = std::fs::read_to_string(&vdf) else {
        return out;
    };
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("\"path\"") {
            continue;
        }
        let raw = trimmed
            .split('"')
            .filter(|part| !part.trim().is_empty() && *part != "path")
            .next_back()
            .unwrap_or("");
        if raw.is_empty() {
            continue;
        }
        let path = PathBuf::from(raw.replace("\\\\", "\\"));
        if path.is_dir() {
            out.push(path);
        }
    }
    out
}

fn candidate_dirs(steam_root: Option<PathBuf>) -> Vec<(PathBuf, &'static str)> {
    let mut dirs: Vec<(PathBuf, &'static str)> = Vec::new();
    if let Some(root) = steam_root {
        for lib in steam_libraries(&root) {
            dirs.push((lib.join("steamapps").join("common").join("Hacknet"), "steam-library"));
        }
    }
    for drive in ["C", "D", "E", "F"] {
        for base in ["Program Files (x86)", "Program Files", "SteamLibrary", "Games", "Steam"] {
            dirs.push((
                PathBuf::from(format!("{drive}:\\{base}\\Steam\\steamapps\\common\\Hacknet")),
                "common-path",
            ));
            dirs.push((
                PathBuf::from(format!("{drive}:\\{base}\\steamapps\\common\\Hacknet")),
                "common-path",
            ));
            dirs.push((PathBuf::from(format!("{drive}:\\{base}\\Hacknet")), "common-path"));
        }
    }
    for drive in ["C", "D", "E"] {
        dirs.push((PathBuf::from(format!("{drive}:\\GOG Games\\Hacknet")), "common-path"));
        dirs.push((
            PathBuf::from(format!("{drive}:\\Program Files (x86)\\GOG Galaxy\\Games\\Hacknet")),
            "common-path",
        ));
    }
    dirs
}

fn bep_in_ex(install_dir: &Path) -> bool {
    install_dir.join("BepInEx").is_dir()
}

/// Pathfinder 安装状态：BepInEx 与 `HacknetOld.exe` 两个证据交叉判断。
pub fn pathfinder_state(install_dir: &Path) -> &'static str {
    let api = install_dir
        .join("BepInEx")
        .join("plugins")
        .join("PathfinderAPI.dll")
        .is_file()
        || bep_in_ex(install_dir);
    let old = install_dir.join("HacknetOld.exe").is_file();
    match (api, old) {
        (true, true) => "normal",
        (true, false) => "half",
        (false, true) => "broken",
        (false, false) => "none",
    }
}

/// 扫描游戏目录顶层的可执行文件并归类，**不依赖固定文件名**。
///
/// 归类优先级（官方安装器有两种落地形态，必须分开处理）：
/// 1. 有 `HacknetOld.exe`：它是原版，`Hacknet.exe` 是被改名顶替的 Pathfinder 版；
/// 2. 没有 `HacknetOld.exe` 但有 `HacknetPathfinder.exe`：后者是 Pathfinder 版，
///    `Hacknet.exe` 仍是原版（未被替换）；
/// 3. 只有 `Hacknet.exe` + BepInEx：无法判断它是否被 patcher 处理过，标为未知让用户选；
/// 4. 其余不含 hacknet 的可执行文件（cefprocess、wow_helper 等）不作为启动器候选。
pub fn scan_launchers(install_dir: &Path) -> Vec<LauncherCandidate> {
    let has_old = install_dir.join("HacknetOld.exe").is_file();
    let has_bep = bep_in_ex(install_dir);
    let has_pf_exe = install_dir.join("HacknetPathfinder.exe").is_file();
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(install_dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(ext) = path.extension() else { continue };
        if !ext.to_string_lossy().eq_ignore_ascii_case("exe") {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let lower = name.to_ascii_lowercase();
        if lower == "pathfinderpatcher.exe" || lower.starts_with("pathfinderinstaller") {
            continue;
        }
        let Some((kind, evidence)) = classify_launcher(&lower, has_old, has_bep, has_pf_exe) else {
            continue;
        };
        let meta = entry.metadata().ok();
        let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let modified_ms = meta
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        out.push(LauncherCandidate {
            path: path.display().to_string(),
            file_name: name,
            kind: kind.into(),
            evidence: evidence.into(),
            size,
            modified_ms,
        });
    }
    out.sort_by_key(|c| match c.kind.as_str() {
        "original" => 0,
        "pathfinder" => 1,
        _ => 2,
    });
    out
}

fn classify_launcher(
    lower: &str,
    has_old: bool,
    has_bep: bool,
    has_pf_exe: bool,
) -> Option<(&'static str, &'static str)> {
    if lower == "hacknetold.exe" {
        return has_old.then_some(("original", "官方安装器保留的原版备份"));
    }
    if lower == "hacknetpathfinder.exe" {
        return Some(("pathfinder", "官方发布包里的 Pathfinder 启动器"));
    }
    if lower == "hacknet.exe" {
        if has_old {
            return Some(("pathfinder", "官方安装器把 Pathfinder 版改名成了它"));
        }
        if has_pf_exe {
            return Some(("original", "未改名的原版（Pathfinder 版是独立的 exe）"));
        }
        if has_bep {
            return Some((
                "unknown",
                "BepInEx 已安装，但无法确认这个 exe 是否被 patcher 处理过",
            ));
        }
        return Some(("original", "原版主程序"));
    }
    // 用户可能把 patched exe 改成别的名字：只认带 hacknet 的，其余当作非启动器
    if lower.contains("hacknet") {
        if has_old {
            return Some(("unknown", "带 hacknet 名字，但已被改名，无法确定版本"));
        }
        if has_bep {
            return Some(("unknown", "带 hacknet 名字且 BepInEx 存在，无法确定它是否被 patcher 处理过"));
        }
        return Some(("unknown", "带 hacknet 名字的可执行文件"));
    }
    None
}

fn install_from_exe(exe: &Path, source: &str) -> GameInstall {
    let dir = exe.parent().map(|p| p.to_path_buf());
    let extensions = dir.as_ref().map(|d| d.join("Extensions"));
    let launchers = dir.as_deref().map(scan_launchers).unwrap_or_default();
    let pathfinder_launcher = launchers
        .iter()
        .find(|c| c.kind == "pathfinder")
        .map(|c| c.path.clone());
    let original_launcher = launchers
        .iter()
        .find(|c| c.kind == "original")
        .map(|c| c.path.clone());
    let state = dir.as_deref().map(pathfinder_state).unwrap_or("none").to_string();
    let dlc_installed = dir
        .as_ref()
        .map(|d| d.join("Content").join("DLC").join("DLCFaction.xml").is_file())
        .unwrap_or(false);
    GameInstall {
        exe: Some(exe.display().to_string()),
        install_dir: dir.as_ref().map(|d| d.display().to_string()),
        extensions_dir: extensions.map(|d| d.display().to_string()),
        launcher: pathfinder_launcher
            .clone()
            .or_else(|| original_launcher.clone())
            .or_else(|| Some(exe.display().to_string())),
        pathfinder_launcher,
        pathfinder_state: state,
        launchers,
        source: source.to_string(),
        dlc_installed,
    }
}

/// 定位游戏：优先用户保存的路径，其次 Steam 注册表 / 库目录 / 常见路径。
pub fn detect(saved_exe: Option<&str>) -> GameInstall {
    if let Some(saved) = saved_exe.map(str::trim).filter(|s| !s.is_empty()) {
        let path = PathBuf::from(saved);
        let exe = if path.is_dir() {
            looks_like_hacknet(&path)
        } else {
            path.is_file().then_some(path)
        };
        if let Some(exe) = exe {
            return install_from_exe(&exe, "saved");
        }
    }
    let steam_root = steam_root_from_registry();
    if let Some(root) = steam_root.clone() {
        let direct = root.join("steamapps").join("common").join("Hacknet");
        if let Some(exe) = looks_like_hacknet(&direct) {
            return install_from_exe(&exe, "steam-registry");
        }
    }
    for (dir, source) in candidate_dirs(steam_root) {
        if let Some(exe) = looks_like_hacknet(&dir) {
            return install_from_exe(&exe, source);
        }
    }
    GameInstall {
        source: "none".into(),
        pathfinder_state: "none".into(),
        ..Default::default()
    }
}

/// 列出 `Extensions/` 下已有的扩展目录名。
pub fn list_extensions(extensions_dir: &str) -> Vec<String> {
    let dir = Path::new(extensions_dir);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<String> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter(|e| e.path().join("ExtensionInfo.xml").is_file())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    out.sort();
    out
}

// ---------------------------------------------------------------------------
// 扩展部署
// ---------------------------------------------------------------------------

const SKIP_DIRS: &[&str] = &[".git", ".hnx", "target", "node_modules", "dist"];

fn copy_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if SKIP_DIRS.contains(&name_str.as_ref()) {
            continue;
        }
        let from = entry.path();
        let to = dst.join(&name);
        if entry.file_type()?.is_dir() {
            copy_dir(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

fn same_path(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

pub fn deploy(project_dir: &Path, extensions_dir: &Path, name: &str) -> Result<(String, bool), String> {
    let target = extensions_dir.join(name);
    if same_path(project_dir, &target) {
        return Ok((target.display().to_string(), false));
    }
    if !project_dir.is_dir() {
        return Err(format!("工程目录不存在：{}", project_dir.display()));
    }
    std::fs::create_dir_all(extensions_dir).map_err(|e| format!("创建 Extensions 目录失败：{e}"))?;
    if target.exists() {
        std::fs::remove_dir_all(&target).map_err(|e| format!("清理旧的部署目录失败：{e}"))?;
    }
    copy_dir(project_dir, &target).map_err(|e| format!("复制扩展文件失败：{e}"))?;
    Ok((target.display().to_string(), true))
}

/// 只把扩展部署（复制）到游戏 `Extensions/<name>`，不启动游戏。
#[derive(Debug, Clone, serde::Serialize)]
pub struct DeployReport {
    pub target: String,
    pub copied: bool,
}

// ---------------------------------------------------------------------------
// 文件夹浏览（用于在面板里直接选扩展目录）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, serde::Serialize)]
pub struct FolderItem {
    pub name: String,
    pub path: String,
    /// 该目录下是否有 ExtensionInfo.xml（即一个 Hacknet 扩展）。
    pub is_extension: bool,
    /// 扩展在 ExtensionInfo.xml 里声明的显示名。
    pub extension_name: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct FolderListing {
    /// 当前所在目录；空串表示 Windows 盘符列表。
    pub path: String,
    /// 上级目录；`Some("")` 表示回到盘符列表；None 表示无法再上。
    pub parent: Option<String>,
    pub is_extension: bool,
    pub extension_name: Option<String>,
    pub folders: Vec<FolderItem>,
}

fn read_extension_display_name(info_xml: &Path) -> Option<String> {
    let text = std::fs::read_to_string(info_xml).ok()?;
    let start = text.find("<Name>")? + "<Name>".len();
    let rest = &text[start..];
    let end = rest.find("</Name>")?;
    let name = rest[..end].trim();
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

/// 列出某个目录下的子文件夹（用于扩展目录选择器）。`path` 为空时列出 Windows 盘符。
pub fn list_folders(path: &str) -> Result<FolderListing, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        let mut folders = Vec::new();
        for c in b'A'..=b'Z' {
            let root = format!("{}:\\", c as char);
            if Path::new(&root).is_dir() {
                folders.push(FolderItem {
                    name: root.clone(),
                    path: root,
                    is_extension: false,
                    extension_name: None,
                });
            }
        }
        return Ok(FolderListing {
            path: String::new(),
            parent: None,
            is_extension: false,
            extension_name: None,
            folders,
        });
    }
    let current = PathBuf::from(trimmed);
    if !current.is_dir() {
        return Err(format!("目录不存在：{trimmed}"));
    }
    let mut folders: Vec<FolderItem> = Vec::new();
    let entries = std::fs::read_dir(&current).map_err(|e| format!("读取目录失败：{e}"))?;
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        if !ft.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        // 注意：不要跳过 `.` 开头的目录——很多 Hacknet 扩展就叫 `.Echo测试` / `.HackCore`
        let p = entry.path();
        let info = p.join("ExtensionInfo.xml");
        let is_extension = info.is_file();
        let extension_name = if is_extension {
            read_extension_display_name(&info)
        } else {
            None
        };
        folders.push(FolderItem {
            name,
            path: p.display().to_string(),
            is_extension,
            extension_name,
        });
    }
    // 扩展排前面，其次按名称不区分大小写排序
    folders.sort_by(|a, b| {
        b.is_extension
            .cmp(&a.is_extension)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    let self_info = current.join("ExtensionInfo.xml");
    let is_extension = self_info.is_file();
    let extension_name = if is_extension {
        read_extension_display_name(&self_info)
    } else {
        None
    };
    let parent = match current.parent() {
        Some(p) => Some(p.display().to_string()),
        // 盘符根目录再往上是盘符列表
        None => Some(String::new()),
    };
    Ok(FolderListing {
        path: current.display().to_string(),
        parent,
        is_extension,
        extension_name,
        folders,
    })
}

pub fn install_extension(
    project_dir: &Path,
    extensions_dir: &Path,
    name: &str,
) -> Result<DeployReport, String> {
    let clean = name.trim().trim_matches('/').replace('\\', "/");
    if clean.is_empty() {
        return Err("扩展目录名不能为空".into());
    }
    if clean.contains("..") || clean.contains('/') {
        return Err("扩展目录名不能包含路径分隔符或 `..`".into());
    }
    if extensions_dir.as_os_str().is_empty() {
        return Err("没有配置 Extensions 目录：请先填写或检测游戏路径".into());
    }
    if !project_dir.join("ExtensionInfo.xml").is_file() {
        return Err(format!(
            "{} 不是有效的扩展目录（缺少 ExtensionInfo.xml）",
            project_dir.display()
        ));
    }
    let (target, copied) = deploy(project_dir, extensions_dir, &clean)?;
    Ok(DeployReport { target, copied })
}

// ---------------------------------------------------------------------------
// 启动 + 日志
// ---------------------------------------------------------------------------

pub fn default_log_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("hnx-ide")
        .join("logs")
}

fn is_error_line(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    ["error", "exception", "failed", "fatal", "unhandled"]
        .iter()
        .any(|k| lower.contains(k))
}

fn spawn_log_thread<R: Read + Send + 'static>(
    reader: R,
    sink: Arc<Mutex<BufWriter<std::fs::File>>>,
    errors: Arc<AtomicUsize>,
) {
    std::thread::spawn(move || {
        for line in BufReader::new(reader).lines() {
            let Ok(line) = line else { continue };
            if is_error_line(&line) {
                errors.fetch_add(1, Ordering::Relaxed);
            }
            if let Ok(mut w) = sink.lock() {
                let _ = writeln!(w, "{line}");
                let _ = w.flush();
            }
        }
    });
}

/// 启动游戏。`extension` 为 `Some` 时用 `-extstart` 直接进扩展，`None` 则进主菜单。
/// 返回（子进程, 命令行, 日志路径, 错误行计数）。stdout/stderr 会被写入日志文件。
pub fn launch(
    exe: &Path,
    extension: Option<&str>,
    extra_args: &[String],
    log_dir: &Path,
) -> Result<(Child, String, Option<String>, Arc<AtomicUsize>), String> {
    if !exe.is_file() {
        return Err(format!("找不到启动器：{}", exe.display()));
    }
    let work_dir = exe.parent().unwrap_or(Path::new("."));
    let known: Vec<String> = launch_args().into_iter().map(|a| a.flag).collect();
    let mut args: Vec<String> = Vec::new();
    if let Some(name) = extension {
        args.push("-extstart".into());
        args.push(name.to_string());
    }
    for raw in extra_args {
        let arg = raw.trim();
        if arg.is_empty() {
            continue;
        }
        if !arg.starts_with('-') {
            return Err(format!("启动参数必须以 `-` 开头：{arg}"));
        }
        if !known.iter().any(|k| k == arg) {
            return Err(format!("未知的启动参数：{arg}"));
        }
        if !args.iter().any(|a| a == arg) {
            args.push(arg.to_string());
        }
    }
    let mut cmd = Command::new(exe);
    cmd.current_dir(work_dir)
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let command_text = format!(
        "{}{}",
        exe.display(),
        if args.is_empty() {
            String::new()
        } else {
            format!(
                " {}",
                args.iter()
                    .map(|a| if a.contains(' ') { format!("\"{a}\"") } else { a.clone() })
                    .collect::<Vec<_>>()
                    .join(" ")
            )
        }
    );
    std::fs::create_dir_all(log_dir).ok();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let tag = extension.unwrap_or("menu").replace(['/', '\\'], "_");
    let log_path = log_dir.join(format!("{stamp}-{tag}.log"));
    let file = std::fs::File::create(&log_path).ok();
    let errors = Arc::new(AtomicUsize::new(0));
    let mut child = cmd.spawn().map_err(|e| format!("启动失败：{e}"))?;
    if let Some(file) = file {
        let sink = Arc::new(Mutex::new(BufWriter::new(file)));
        if let Some(out) = child.stdout.take() {
            spawn_log_thread(out, sink.clone(), errors.clone());
        }
        if let Some(err) = child.stderr.take() {
            spawn_log_thread(err, sink, errors.clone());
        }
    }
    Ok((child, command_text, Some(log_path.display().to_string()), errors))
}

impl GameProc {
    pub fn status(&mut self) -> GameStatus {
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(Some(_)) => {
                    self.child = None;
                }
                Ok(None) => {
                    return GameStatus {
                        running: true,
                        pid: Some(child.id()),
                        extension: self.extension.clone(),
                        log_path: self.log_path.clone(),
                        error_lines: self.errors.load(Ordering::Relaxed),
                    }
                }
                Err(_) => {
                    self.child = None;
                }
            }
        }
        GameStatus {
            running: false,
            pid: None,
            extension: self.extension.clone(),
            log_path: self.log_path.clone(),
            error_lines: self.errors.load(Ordering::Relaxed),
        }
    }

    pub fn stop(&mut self) -> bool {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
            true
        } else {
            false
        }
    }
}

pub fn list_logs(dir: &Path) -> Vec<LogEntry> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<LogEntry> = entries
        .flatten()
        .filter(|e| e.path().is_file())
        .filter(|e| e.path().extension().map(|x| x == "log").unwrap_or(false))
        .map(|e| {
            let path = e.path();
            let meta = e.metadata().ok();
            let error_lines = std::fs::read_to_string(&path)
                .map(|t| t.lines().filter(|l| is_error_line(l)).count())
                .unwrap_or(0);
            LogEntry {
                name: e.file_name().to_string_lossy().to_string(),
                path: path.display().to_string(),
                size: meta.as_ref().map(|m| m.len()).unwrap_or(0),
                modified_ms: meta
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0),
                error_lines,
            }
        })
        .collect();
    out.sort_by_key(|e| std::cmp::Reverse(e.modified_ms));
    out.truncate(50);
    out
}

pub fn read_log(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("读取日志失败：{e}"))?;
    if meta.len() > 2 * 1024 * 1024 {
        return Err("日志超过 2MB，请在文件管理器里打开".into());
    }
    std::fs::read_to_string(path).map_err(|e| format!("读取日志失败：{e}"))
}

// ---------------------------------------------------------------------------
// Pathfinder 安装 / 卸载
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct PathfinderStatus {
    pub installed: bool,
    /// `normal` | `half` | `broken` | `none`
    pub state: String,
    pub bep_in_ex: Option<String>,
    pub api_dll: Option<String>,
    pub original_exe: Option<String>,
    pub launcher: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PathfinderInstallReport {
    pub copied: usize,
    pub backed_up: usize,
    pub backup_dir: Option<String>,
    pub patched: bool,
    pub launcher: Option<String>,
}

/// 随程序分发的 Pathfinder 离线包（`vendor/Pathfinder.Release.zip`）。
#[derive(Debug, Clone, Serialize)]
pub struct BundledPathfinder {
    /// 固定版本号，升级时与 vendor/README.txt 一起改。
    pub version: &'static str,
    pub path: String,
    pub size: u64,
    pub sha256: Option<String>,
}

pub const BUNDLED_PATHFINDER_VERSION: &str = "5.3.4";
const BUNDLED_ZIP_REL: &str = "vendor/Pathfinder.Release.zip";

/// 候选位置：exe 同级的 `vendor\`（安装包/便携包）、Tauri 资源目录、开发时的
/// `desktop/packaging/vendor/`。
fn bundled_candidates() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            out.push(dir.join(BUNDLED_ZIP_REL));
            out.push(dir.join("resources").join(BUNDLED_ZIP_REL));
            // 安装包把 vendor 放在 exe 上一级（可选组件）时的兜底
            if let Some(up) = dir.parent() {
                out.push(up.join(BUNDLED_ZIP_REL));
            }
        }
    }
    out.push(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("packaging")
            .join(BUNDLED_ZIP_REL),
    );
    out
}

/// 找到内置离线包（存在且是 zip：首字节 `PK`）。
pub fn bundled_pathfinder() -> Option<BundledPathfinder> {
    for path in bundled_candidates() {
        let Ok(meta) = std::fs::metadata(&path) else { continue };
        if !meta.is_file() || meta.len() < 4096 {
            continue;
        }
        let Ok(mut f) = std::fs::File::open(&path) else { continue };
        let mut magic = [0u8; 2];
        if f.read_exact(&mut magic).is_err() || &magic != b"PK" {
            continue;
        }
        return Some(BundledPathfinder {
            version: BUNDLED_PATHFINDER_VERSION,
            path: path.display().to_string(),
            size: meta.len(),
            sha256: None,
        });
    }
    None
}

/// 用内置离线包安装 Pathfinder（无需联网、无需用户自备 zip）。
pub fn install_pathfinder_bundled(install_dir: &Path) -> Result<PathfinderInstallReport, String> {
    let bundled = bundled_pathfinder().ok_or_else(|| {
        format!(
            "没有找到内置的 Pathfinder 离线包（应在程序目录的 {BUNDLED_ZIP_REL}）。请重新安装 HNX Studio，或改用「从本地 zip 安装」。"
        )
    })?;
    install_pathfinder(Path::new(&bundled.path), install_dir)
}

fn exists_str(p: &Path) -> Option<String> {
    p.is_file().then(|| p.display().to_string())
}

pub fn pathfinder_status(install_dir: &Path) -> PathfinderStatus {
    let bep = install_dir.join("BepInEx");
    let api = bep.join("plugins").join("PathfinderAPI.dll");
    let old = install_dir.join("HacknetOld.exe");
    let state = pathfinder_state(install_dir).to_string();
    let launcher = scan_launchers(install_dir)
        .into_iter()
        .find(|c| c.kind == "pathfinder")
        .map(|c| c.path);
    PathfinderStatus {
        installed: state == "normal" || state == "half",
        state,
        bep_in_ex: bep.is_dir().then(|| bep.display().to_string()),
        api_dll: exists_str(&api),
        original_exe: exists_str(&old),
        launcher,
    }
}

fn unique_temp(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "hnx-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ))
}

fn extract_zip(zip: &Path, dest: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dest).map_err(|e| format!("创建临时目录失败：{e}"))?;
    let out = hidden_command("tar")
        .args(["-xf", &zip.display().to_string(), "-C", &dest.display().to_string()])
        .output()
        .map_err(|e| format!("无法调用 tar：{e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let ps = hidden_command("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &format!(
                "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
                zip.display(),
                dest.display()
            ),
        ])
        .output()
        .map_err(|e| format!("无法调用 PowerShell：{e}"))?;
    if ps.status.success() {
        Ok(())
    } else {
        Err(format!("解压失败：{}", String::from_utf8_lossy(&ps.stderr).trim()))
    }
}

fn content_root(dir: &Path) -> PathBuf {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return dir.to_path_buf();
    };
    let items: Vec<_> = entries.flatten().collect();
    if items.len() == 1 && items[0].path().is_dir() {
        return items[0].path();
    }
    dir.to_path_buf()
}

fn copy_with_backup(
    src: &Path,
    dst: &Path,
    backup_root: &Path,
    rel: &Path,
    copied: &mut usize,
    backed_up: &mut usize,
) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| format!("创建目录失败：{}：{e}", dst.display()))?;
    for entry in std::fs::read_dir(src).map_err(|e| format!("读取失败：{}：{e}", src.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        let from = entry.path();
        let to = dst.join(&name);
        let child_rel = rel.join(&name);
        if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            copy_with_backup(&from, &to, backup_root, &child_rel, copied, backed_up)?;
            continue;
        }
        if to.is_file() {
            let keep = backup_root.join(&child_rel);
            if let Some(parent) = keep.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::copy(&to, &keep).map_err(|e| format!("备份失败：{}：{e}", to.display()))?;
            *backed_up += 1;
        }
        std::fs::copy(&from, &to).map_err(|e| format!("复制失败：{}：{e}", to.display()))?;
        *copied += 1;
    }
    Ok(())
}

/// 按官方安装器流程安装：解压 → 运行 patcher → 删中间文件 → 改名互换。
pub fn install_pathfinder(
    zip: &Path,
    install_dir: &Path,
) -> Result<PathfinderInstallReport, String> {
    if !zip.is_file() {
        return Err(format!("找不到安装包：{}", zip.display()));
    }
    if !install_dir.is_dir() {
        return Err(format!("游戏目录不存在：{}", install_dir.display()));
    }
    let tmp = unique_temp("pf");
    extract_zip(zip, &tmp)?;
    let root = content_root(&tmp);
    let patcher_src = root.join("PathfinderPatcher.exe");
    if !patcher_src.is_file() {
        std::fs::remove_dir_all(&tmp).ok();
        return Err("安装包里没有 PathfinderPatcher.exe，无法完成安装（请确认是 Pathfinder.Release.zip）".into());
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let backup_dir = install_dir.join("_hnx_backup").join(format!("pathfinder-{stamp}"));
    let mut copied = 0usize;
    let mut backed_up = 0usize;
    let copied_ok = copy_with_backup(&root, install_dir, &backup_dir, Path::new(""), &mut copied, &mut backed_up);
    std::fs::remove_dir_all(&tmp).ok();
    copied_ok?;

    let patcher = install_dir.join("PathfinderPatcher.exe");
    let run = Command::new(&patcher)
        .current_dir(install_dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("无法运行 PathfinderPatcher.exe：{e}"))?;

    // 无论成败都清理中间文件
    std::fs::remove_file(&patcher).ok();
    std::fs::remove_file(install_dir.join("Mono.Cecil.dll")).ok();
    std::fs::remove_file(install_dir.join("intercept.so")).ok();
    std::fs::remove_file(install_dir.join("StartPathfinder.sh")).ok();

    if !run.success() {
        return Err(format!(
            "PathfinderPatcher.exe 执行失败（退出码 {:?}）；已保留备份：{}",
            run.code(),
            backup_dir.display()
        ));
    }

    // 改名互换：原版备份为 HacknetOld.exe，Pathfinder 版顶替 Hacknet.exe
    let hacknet = install_dir.join("Hacknet.exe");
    let old = install_dir.join("HacknetOld.exe");
    let patched = install_dir.join("HacknetPathfinder.exe");
    if patched.is_file() {
        if old.is_file() {
            std::fs::remove_file(&hacknet).ok();
        } else if hacknet.is_file() {
            std::fs::rename(&hacknet, &old).map_err(|e| format!("备份原版 exe 失败：{e}"))?;
        }
        std::fs::rename(&patched, &hacknet).map_err(|e| format!("替换启动器失败：{e}"))?;
    } else if !hacknet.is_file() {
        return Err("patcher 没有生成 HacknetPathfinder.exe，安装未完成".into());
    }

    let status = pathfinder_status(install_dir);
    Ok(PathfinderInstallReport {
        copied,
        backed_up,
        backup_dir: Some(backup_dir.display().to_string()),
        patched: status.state == "normal",
        launcher: status.launcher,
    })
}

/// 卸载：恢复 `HacknetOld.exe`、删除 BepInEx 与残留文件。
pub fn uninstall_pathfinder(install_dir: &Path) -> Result<bool, String> {
    let hacknet = install_dir.join("Hacknet.exe");
    let old = install_dir.join("HacknetOld.exe");
    if !old.is_file() {
        return Err(
            "没有找到 HacknetOld.exe，无法恢复原版启动器（多为半装状态）。请先重新安装 Pathfinder，再执行卸载。"
                .into(),
        );
    }
    std::fs::remove_file(&hacknet).map_err(|e| format!("删除启动器失败（游戏是否在运行？）：{e}"))?;
    std::fs::rename(&old, &hacknet).map_err(|e| format!("恢复原版启动器失败：{e}"))?;
    std::fs::remove_dir_all(install_dir.join("BepInEx")).ok();
    for leftover in ["intercept.so", "StartPathfinder.sh", "Mono.Cecil.dll", "PathfinderPatcher.exe"] {
        std::fs::remove_file(install_dir.join(leftover)).ok();
    }
    Ok(true)
}

/// 从 GitHub 最新 release 下载 `Pathfinder.Release.zip`。
pub fn download_pathfinder() -> Result<PathBuf, String> {
    const API: &str = "https://api.github.com/repos/Arkhist/Hacknet-Pathfinder/releases";
    let out = hidden_command("curl")
        .args(["-L", "-s", "-H", "User-Agent: hnx-ide", API])
        .output()
        .map_err(|e| format!("无法调用 curl：{e}"))?;
    if !out.status.success() {
        return Err(format!(
            "查询版本失败（需要能访问 GitHub）：{}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let json = String::from_utf8_lossy(&out.stdout);
    let mut url = None;
    for part in json.split("\"browser_download_url\"").skip(1) {
        let Some(start) = part.find('"') else { continue };
        let rest = &part[start + 1..];
        let Some(end) = rest.find('"') else { continue };
        let candidate = &rest[..end];
        if candidate.contains("Pathfinder.Release") && candidate.to_ascii_lowercase().ends_with(".zip") {
            url = Some(candidate.to_string());
            break;
        }
    }
    let url = url.ok_or_else(|| "最新 release 里找不到 Pathfinder.Release.zip".to_string())?;
    let dest = unique_temp("pf-download").with_extension("zip");
    let out = hidden_command("curl")
        .args([
            "-L",
            "--fail",
            "-s",
            "-o",
            &dest.display().to_string(),
            "-H",
            "User-Agent: hnx-ide",
            &url,
        ])
        .output()
        .map_err(|e| format!("下载失败：{e}"))?;
    if !out.status.success() || !dest.is_file() {
        return Err(format!(
            "下载失败（{url}）：{}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "hnx-game-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn library_folders_parse_and_detect() {
        let root = tmp("steam");
        let lib = root.join("lib2");
        let game = lib.join("steamapps").join("common").join("Hacknet");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("Hacknet.exe"), b"MZ").unwrap();
        std::fs::create_dir_all(root.join("steamapps")).unwrap();
        std::fs::write(
            root.join("steamapps").join("libraryfolders.vdf"),
            format!(
                "\"libraryfolders\"\n{{\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}\n",
                lib.display().to_string().replace('\\', "\\\\")
            ),
        )
        .unwrap();

        let libs = steam_libraries(&root);
        assert!(libs.iter().any(|p| p == &lib), "解析库目录失败: {libs:?}");
        assert_eq!(
            looks_like_hacknet(&game).unwrap().file_name().unwrap(),
            "Hacknet.exe"
        );
        let install = install_from_exe(&game.join("Hacknet.exe"), "steam-library");
        assert!(install.extensions_dir.unwrap().ends_with("Hacknet\\Extensions"));
        assert_eq!(install.pathfinder_state, "none");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn launcher_scan_recognizes_renamed_pathfinder() {
        let game = tmp("lscan");
        std::fs::write(game.join("Hacknet.exe"), b"patched").unwrap();
        std::fs::write(game.join("HacknetOld.exe"), b"original").unwrap();
        std::fs::create_dir_all(game.join("BepInEx").join("plugins")).unwrap();
        std::fs::write(game.join("BepInEx").join("plugins").join("PathfinderAPI.dll"), b"dll").unwrap();
        std::fs::write(game.join("cefprocess.exe"), b"noise").unwrap();

        let scan = scan_launchers(&game);
        let kinds: Vec<_> = scan.iter().map(|c| (c.file_name.as_str(), c.kind.as_str())).collect();
        assert!(kinds.contains(&("Hacknet.exe", "pathfinder")), "{kinds:?}");
        assert!(kinds.contains(&("HacknetOld.exe", "original")), "{kinds:?}");
        assert_eq!(pathfinder_state(&game), "normal");
        // 不是 Hacknet 主程序的 exe 不应混进启动器列表
        assert!(!kinds.iter().any(|(n, _)| *n == "cefprocess.exe"), "{kinds:?}");

        // 用户把 patched exe 改成别的名字：不能乱认，交给人工标记
        std::fs::rename(game.join("Hacknet.exe"), game.join("HacknetPF.exe")).unwrap();
        let scan2 = scan_launchers(&game);
        assert!(
            scan2.iter().any(|c| c.file_name == "HacknetPF.exe" && c.kind == "unknown"),
            "{scan2:?}"
        );
        std::fs::remove_dir_all(&game).ok();
    }

    #[test]
    fn launcher_scan_keeps_original_when_unrenamed_pathfinder_exists() {
        // 官方包直接解压的形态：Hacknet.exe 原版 + HacknetPathfinder.exe 并存
        let game = tmp("lscan2");
        std::fs::write(game.join("Hacknet.exe"), b"original").unwrap();
        std::fs::write(game.join("HacknetPathfinder.exe"), b"patched").unwrap();
        std::fs::create_dir_all(game.join("BepInEx").join("plugins")).unwrap();
        std::fs::write(game.join("BepInEx").join("plugins").join("PathfinderAPI.dll"), b"dll").unwrap();

        let scan = scan_launchers(&game);
        let pf = scan.iter().find(|c| c.file_name == "HacknetPathfinder.exe").unwrap();
        let orig = scan.iter().find(|c| c.file_name == "Hacknet.exe").unwrap();
        assert_eq!(pf.kind, "pathfinder");
        assert_eq!(orig.kind, "original", "原版 exe 不能被标成 Pathfinder");
        std::fs::remove_dir_all(&game).ok();
    }

    #[test]
    fn pathfinder_state_matrix() {
        let game = tmp("pfstate");
        assert_eq!(pathfinder_state(&game), "none");
        std::fs::create_dir_all(game.join("BepInEx")).unwrap();
        assert_eq!(pathfinder_state(&game), "half");
        std::fs::write(game.join("HacknetOld.exe"), b"old").unwrap();
        assert_eq!(pathfinder_state(&game), "normal");
        std::fs::remove_dir_all(game.join("BepInEx")).unwrap();
        assert_eq!(pathfinder_state(&game), "broken");
        std::fs::remove_dir_all(&game).ok();
    }

    #[test]
    fn deploy_copies_project_and_skips_internal_dirs() {
        let project = tmp("project");
        let ext_root = tmp("ext");
        std::fs::write(project.join("ExtensionInfo.xml"), b"<ExtensionInfo />").unwrap();
        std::fs::create_dir_all(project.join("Missions")).unwrap();
        std::fs::write(project.join("Missions").join("M1.xml"), b"<mission />").unwrap();
        std::fs::create_dir_all(project.join(".git")).unwrap();
        std::fs::write(project.join(".git").join("HEAD"), b"ref").unwrap();

        let (to, copied) = deploy(&project, &ext_root, "MyExt").unwrap();
        assert!(copied);
        let target = PathBuf::from(&to);
        assert!(target.join("Missions").join("M1.xml").is_file());
        assert!(!target.join(".git").exists(), "内部目录不应被部署");
        assert_eq!(list_extensions(&ext_root.display().to_string()), vec!["MyExt".to_string()]);

        std::fs::write(target.join("stale.txt"), b"x").unwrap();
        let (_to2, copied2) = deploy(&project, &ext_root, "MyExt").unwrap();
        assert!(copied2);
        assert!(!target.join("stale.txt").exists());

        let (_to3, copied3) = deploy(&target, &ext_root, "MyExt").unwrap();
        assert!(!copied3);

        std::fs::remove_dir_all(&project).ok();
        std::fs::remove_dir_all(&ext_root).ok();
    }

    #[test]
    fn list_folders_includes_dot_prefixed_extension_dirs() {
        let root = tmp("folders");
        let ext = root.join(".Echo测试");
        std::fs::create_dir_all(&ext).unwrap();
        std::fs::write(
            ext.join("ExtensionInfo.xml"),
            "<HacknetExtension><Name>Echo</Name></HacknetExtension>",
        )
        .unwrap();
        std::fs::create_dir_all(root.join("Plain")).unwrap();

        let listing = list_folders(&root.display().to_string()).unwrap();
        let echo = listing
            .folders
            .iter()
            .find(|f| f.name == ".Echo测试")
            .expect(".Echo测试 这类点号开头的扩展目录不应被过滤");
        assert!(echo.is_extension);
        assert_eq!(echo.extension_name.as_deref(), Some("Echo"));
        assert_eq!(listing.folders[0].name, ".Echo测试", "扩展目录应排在最前");
        assert!(!listing.is_extension);

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn pathfinder_status_content_root_and_backup() {
        let game = tmp("pf-game");
        std::fs::create_dir_all(game.join("BepInEx").join("plugins")).unwrap();
        std::fs::write(game.join("BepInEx").join("plugins").join("PathfinderAPI.dll"), b"dll").unwrap();
        let before = pathfinder_status(&game);
        assert!(before.installed);
        assert_eq!(before.state, "half");

        let wrap = tmp("pf-wrap");
        let inner = wrap.join("Pathfinder-2.0");
        std::fs::create_dir_all(&inner).unwrap();
        assert_eq!(content_root(&wrap), inner);

        let src = tmp("pf-src");
        std::fs::write(src.join("PathfinderAPI.dll"), b"new").unwrap();
        std::fs::write(game.join("PathfinderAPI.dll"), b"old").unwrap();
        let backup = tmp("pf-backup");
        let mut copied = 0usize;
        let mut backed_up = 0usize;
        copy_with_backup(&src, &game, &backup, Path::new(""), &mut copied, &mut backed_up).unwrap();
        assert_eq!((copied, backed_up), (1, 1));
        assert_eq!(
            std::fs::read_to_string(game.join("PathfinderAPI.dll")).unwrap(),
            "new"
        );
        assert_eq!(
            std::fs::read_to_string(backup.join("PathfinderAPI.dll")).unwrap(),
            "old"
        );

        std::fs::remove_dir_all(&game).ok();
        std::fs::remove_dir_all(&wrap).ok();
        std::fs::remove_dir_all(&src).ok();
        std::fs::remove_dir_all(&backup).ok();
    }

    #[test]
    fn logs_are_listed_with_error_counts() {
        let dir = tmp("logs");
        std::fs::write(dir.join("1-alpha.log"), "boot ok\nException: boom\nok\n").unwrap();
        std::fs::write(dir.join("2-beta.log"), "all fine\n").unwrap();
        let logs = list_logs(&dir);
        assert_eq!(logs.len(), 2);
        let alpha = logs.iter().find(|l| l.name == "1-alpha.log").unwrap();
        assert_eq!(alpha.error_lines, 1);
        std::fs::remove_dir_all(&dir).ok();
    }
}
