//! Application-facing workspace service used by the desktop shell (Tauri) and
//! tests. It stays free of any GUI/Tauri dependency so it can be exercised from
//! plain Rust.
//!
//! Responsibilities:
//! - safe file access confined to the extension root;
//! - project creation/opening and file tree;
//! - cached analysis snapshots built strictly from the real game rules
//!   (`hnx-model` / `hnx-diag` / `hnx-topo` / `hnx-timeline` / `hnx-sim`);
//! - editor intelligence (completion / hover / forms) in the `editor` module;
//! - controlled git operations delegated to `hnx-git`.

pub mod actions;
pub mod backup;
/// 内置 exe / `#...#` 占位符真值表现在住在 `hnx-schema`（诊断层也要用），这里保留旧路径。
pub use hnx_schema::builtins;
pub mod documents;
pub mod editor;
pub mod fixes;
pub mod flow;
pub mod format;
pub mod preview;
pub mod forms;
pub mod graph;
pub mod history;
pub mod lenses;
pub mod refactor;
pub mod search;
pub mod topo_edit;

pub use actions::{
    catalog as action_catalog, catalog_with as action_catalog_with, ActionAttr, ActionCatalog,
    ActionItem, ActionModel, ActionOp, ActionUpdate, AttrCatalog, ConditionItem, TagCatalogItem,
};
pub use backup::{BackupDiff, BackupFile, BackupInfo, BackupStore, RestoreResult};
pub use documents::{skeleton, DocKind};
pub use fixes::{apply_fix, FixApplied};
pub use flow::{
    build_project_flow, FlowEdge, FlowEntry, FlowIssue, FlowLane, FlowLayout, FlowNode, FlowPos,
    FlowSummary, ProjectFlow,
};
pub use format::format_xml;
pub use preview::{
    PreviewCommandResult, PreviewCondition, PreviewError, PreviewEvent, PreviewGoal, PreviewMission,
    PreviewNode, PreviewPending, PreviewSession, PreviewSnapshot,
};
pub use graph::{ActionGraph, FlagFlow, GraphEdge, GraphFileRef, GraphNode};
pub use history::HistoryEntry;
pub use lenses::{hints_for, hints_for_with, LineHint};
pub use refactor::{FileEdit, RefRewrite, RenameResult, SymbolEdit, SymbolRenameResult};
pub use search::{SearchHit, SearchResult, ReplaceResult};
pub use editor::{
    complete, hover, extension_form, update_extension_form_field, CompletionItem, CompletionList,
    FormField, FormGroup, FormModel, FormUpdate, HoverInfo,
};
pub use forms::{
    doc_form, doc_form_with, has_form, update_doc_form_field, update_doc_form_field_with,
};

pub use hnx_assets::{export_extension_zip, import_extension, ExportSummary};
use hnx_assets::write_basic_template;
use hnx_diag::{analyze_with_ignore, DiagReport};
use hnx_git::{GitError, GitService, GitStatus, TrustLevel};
use hnx_model::Project;
use hnx_schema::{Schema, SchemaOverlay};
use hnx_text::{apply_edits, byte_to_utf16, utf16_to_byte, LineIndex, Span, TextEdit};
use hnx_timeline::{build_timeline, Timeline};
use hnx_topo::{build_topology, Topology};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum WsError {
    #[error("invalid path: {0}")]
    InvalidPath(String),
    #[error("path escapes the workspace: {0}")]
    PathEscape(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("not an extension project (ExtensionInfo.xml missing): {0}")]
    NotExtension(String),
    #[error("template error: {0}")]
    Template(#[from] hnx_assets::TemplateError),
    #[error("git error: {0}")]
    Git(#[from] GitError),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("workspace is not trusted (read-only): {0}")]
    Untrusted(String),
    #[error("form update failed: {0}")]
    Form(String),
    #[error("text edit error: {0}")]
    Edit(String),
}

/// IDE 内预览资源（音乐、图片）的单文件上限。
pub const MAX_ASSET_BYTES: u64 = 48 * 1024 * 1024;

/// 可试听的音频扩展名（Hacknet 扩展里的音乐一般是 .ogg）。
pub fn is_audio_rel(rel: &str) -> bool {
    matches!(
        ext_of(rel).as_str(),
        "ogg" | "mp3" | "wav" | "flac" | "m4a" | "aac"
    )
}

pub fn mime_for_rel(rel: &str) -> &'static str {
    match ext_of(rel).as_str() {
        "ogg" | "oga" => "audio/ogg",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "m4a" | "aac" => "audio/mp4",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => "application/octet-stream",
    }
}

fn ext_of(rel: &str) -> String {
    Path::new(rel)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileNode {
    pub name: String,
    /// Forward-slash relative path. Empty for the root.
    pub path: String,
    pub is_dir: bool,
    /// `extension_info` | `node` | `mission` | `actions` | `faction` | `theme` | `people` | `web` | `hackerscript` | `text` | `other`
    pub kind: String,
    pub children: Vec<FileNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RefHit {
    /// 命中文件（工作区相对路径，正斜杠）。
    pub file: String,
    /// 1 起始行号。
    pub line: u32,
    /// 1 起始列号（按字符计）。
    pub col: u32,
    /// 命中行的原文（已去除首尾空白）。
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceInfo {
    pub root: String,
    pub name: String,
    pub extension_name: Option<String>,
    pub is_extension: bool,
    pub trust: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MissionLite {
    pub key: String,
    pub id: String,
    pub doc: String,
    pub line_start: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocRef {
    pub file: u32,
    pub rel_path: String,
    pub kind: String,
}

/// 自定义 schema（`.hnx/schema.json`）的加载状态。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SchemaStatus {
    /// 覆盖层已生效。
    pub custom: bool,
    /// 解析/读取失败时的错误信息（此时回退到内置 schema）。
    pub error: Option<String>,
    /// 覆盖层声明的标签/属性条目数。
    pub entries: usize,
    /// 已自动启用的内置模组 schema（KernelExtensions 等）。
    #[serde(default)]
    pub presets: Vec<hnx_schema::presets::ActivePreset>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalysisSnapshot {
    pub root: String,
    pub extension_name: Option<String>,
    pub diag: DiagReport,
    pub topo: Topology,
    pub timeline: Option<Timeline>,
    pub missions: Vec<MissionLite>,
    /// FileId -> relative path mapping so the UI can turn `Span.file` into a clickable document.
    pub docs: Vec<DocRef>,
    pub load_errors: Vec<String>,
    /// 扩展 `Plugins` 目录下 DLL 模组的分析结果
    pub mods: hnx_mod::ModAnalysis,
    /// `.hnx/schema.json` 覆盖层状态
    #[serde(default)]
    pub schema_status: SchemaStatus,
    /// 发布前体检清单（对照官方 ExtensionTests + 静默失败专项）。
    #[serde(default)]
    pub checklist: hnx_diag::ChecklistReport,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateResult {
    pub root: String,
    pub created_files: Vec<String>,
    pub skipped_existing: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Workspace {
    root: PathBuf,
    trust: TrustLevel,
}

const SKIP_DIRS: &[&str] = &[
    ".git",
    ".hnx",
    "target",
    "node_modules",
    "_audit",
    "snapshots",
    "dist",
    ".vs",
    ".idea",
];

impl Workspace {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, WsError> {
        let root = root.as_ref();
        if !root.is_dir() {
            return Err(WsError::NotFound(root.display().to_string()));
        }
        let root = fs::canonicalize(root)?;
        Ok(Self {
            root,
            trust: TrustLevel::Restricted,
        })
    }

    pub fn with_trust(mut self, trust: TrustLevel) -> Self {
        self.trust = trust;
        self
    }

    pub fn set_trust(&mut self, trust: TrustLevel) {
        self.trust = trust;
    }

    pub fn trust(&self) -> TrustLevel {
        self.trust
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Create a new extension scaffold. Git initialization is deliberately NOT
    /// automatic: the caller must run `git_init(confirm=true)` after the user
    /// explicitly chooses it (and after the initial health check is clean).
    pub fn create(
        root: impl AsRef<Path>,
        name: Option<&str>,
        overwrite: bool,
    ) -> Result<CreateResult, WsError> {
        let root = root.as_ref();
        let written = write_basic_template(root, name, overwrite)?;
        let root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        Ok(CreateResult {
            root: clean_path(&root),
            created_files: written.created,
            skipped_existing: written.skipped_existing,
        })
    }

    pub fn info(&self) -> WorkspaceInfo {
        let info_doc = self.root.join("ExtensionInfo.xml");
        let is_extension = info_doc.is_file();
        let extension_name = if is_extension {
            fs::read_to_string(&info_doc).ok().and_then(|text| {
                let cst = hnx_xml::parse(&text);
                cst.elements_named("Name")
                    .first()
                    .map(|e| e.text(&text).trim().to_string())
                    .filter(|s| !s.is_empty())
            })
        } else {
            None
        };
        WorkspaceInfo {
            root: clean_path(&self.root),
            name: self
                .root
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| clean_path(&self.root)),
            extension_name,
            is_extension,
            trust: match self.trust {
                TrustLevel::Restricted => "restricted".into(),
                TrustLevel::Trusted => "trusted".into(),
            },
        }
    }

    /// Resolve a workspace-relative path, refusing absolute paths, parent
    /// traversal and symlink escapes.
    pub fn resolve(&self, rel: &str) -> Result<PathBuf, WsError> {
        let raw = rel.replace('\\', "/");
        if raw.is_empty() {
            return Err(WsError::InvalidPath("empty path".into()));
        }
        // Refuse absolute paths (POSIX `/...` and Windows drive / UNC) before
        // any normalization so `/etc/passwd` can never become `etc/passwd`.
        let bytes = raw.as_bytes();
        if raw.starts_with('/')
            || raw.starts_with("//")
            || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        {
            return Err(WsError::PathEscape(rel.to_string()));
        }
        let rel = raw.trim_start_matches("./");
        if rel.is_empty() {
            return Err(WsError::InvalidPath("empty path".into()));
        }
        let candidate = Path::new(rel);
        if candidate.is_absolute() {
            return Err(WsError::PathEscape(rel.to_string()));
        }
        for comp in candidate.components() {
            match comp {
                Component::Normal(_) => {}
                Component::CurDir => {}
                _ => return Err(WsError::PathEscape(rel.to_string())),
            }
        }
        let joined = self.root.join(candidate);
        // When the path exists, canonicalize and verify containment (protects
        // against symlinks pointing outside the workspace).
        if joined.exists() {
            let canon = fs::canonicalize(&joined)?;
            if !canon.starts_with(&self.root) {
                return Err(WsError::PathEscape(rel.to_string()));
            }
            return Ok(canon);
        }
        Ok(joined)
    }

    pub fn rel_of(&self, path: &Path) -> Option<String> {
        let rel = path.strip_prefix(&self.root).ok()?;
        Some(rel.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect::<Vec<_>>().join("/"))
    }

    pub fn tree(&self) -> Result<FileNode, WsError> {
        let mut root = FileNode {
            name: self
                .root
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| clean_path(&self.root)),
            path: String::new(),
            is_dir: true,
            kind: "root".into(),
            children: Vec::new(),
        };
        self.read_dir_into(&self.root, "", &mut root.children, 0)?;
        Ok(root)
    }

    fn read_dir_into(
        &self,
        dir: &Path,
        rel: &str,
        out: &mut Vec<FileNode>,
        depth: usize,
    ) -> Result<(), WsError> {
        if depth > 8 {
            return Ok(());
        }
        let mut entries: Vec<fs::DirEntry> = fs::read_dir(dir)?.flatten().collect();
        entries.sort_by(|a, b| {
            let ad = a.path().is_dir();
            let bd = b.path().is_dir();
            bd.cmp(&ad).then_with(|| {
                a.file_name()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .cmp(&b.file_name().to_string_lossy().to_ascii_lowercase())
            })
        });
        for entry in entries {
            let name = entry.file_name().to_string_lossy().to_string();
            let path = entry.path();
            if path.is_dir() {
                if SKIP_DIRS.contains(&name.to_ascii_lowercase().as_str()) {
                    continue;
                }
                let child_rel = join_rel(rel, &name);
                let mut node = FileNode {
                    name,
                    path: child_rel.clone(),
                    is_dir: true,
                    kind: "dir".into(),
                    children: Vec::new(),
                };
                self.read_dir_into(&path, &child_rel, &mut node.children, depth + 1)?;
                out.push(node);
            } else {
                let child_rel = join_rel(rel, &name);
                out.push(FileNode {
                    name,
                    kind: classify_rel(&child_rel).to_string(),
                    path: child_rel,
                    is_dir: false,
                    children: Vec::new(),
                });
            }
        }
        Ok(())
    }

    pub fn read_file(&self, rel: &str) -> Result<String, WsError> {
        let path = self.resolve(rel)?;
        if !path.is_file() {
            return Err(WsError::NotFound(rel.to_string()));
        }
        Ok(fs::read_to_string(&path)?)
    }

    /// 读取二进制资源（音乐、图片等）供 IDE 内预览/试听。
    ///
    /// 只读操作：不受 Restricted 限制，但限制单文件大小，避免把几十兆的
    /// 音频一次性读进内存再经 IPC 传给前端。
    pub fn read_asset(&self, rel: &str) -> Result<Vec<u8>, WsError> {
        let path = self.resolve(rel)?;
        if !path.is_file() {
            return Err(WsError::NotFound(rel.to_string()));
        }
        let len = fs::metadata(&path)?.len();
        if len > MAX_ASSET_BYTES {
            return Err(WsError::InvalidPath(format!(
                "{rel} 有 {} MB，超过 {} MB 的预览上限",
                len / (1024 * 1024),
                MAX_ASSET_BYTES / (1024 * 1024)
            )));
        }
        Ok(fs::read(&path)?)
    }

    /// 写操作统一门槛：Restricted 工作区只读，必须由用户显式切换到 Trusted。
    fn ensure_writable(&self) -> Result<(), WsError> {
        match self.trust {
            TrustLevel::Trusted => Ok(()),
            TrustLevel::Restricted => Err(WsError::Untrusted(
                "工作区当前为 Restricted（只读）；请切换为 Trusted 后再写入".into(),
            )),
        }
    }

    /// Write a text file. Only extensions / .txt / .md / .gitignore / .json are
    /// accepted from the editor path; binaries are never overwritten by the UI.
    pub fn write_file(&self, rel: &str, text: &str) -> Result<(), WsError> {
        self.ensure_writable()?;
        let path = self.resolve(rel)?;
        if path.is_dir() {
            return Err(WsError::InvalidPath(format!("{rel} is a directory")));
        }
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let file_name = path
            .file_name()
            .map(|e| e.to_string_lossy().to_string())
            .unwrap_or_default();
        let ok = matches!(
            ext.as_str(),
            "xml" | "txt" | "md" | "json" | "yml" | "yaml" | "csv" | "js" | "css" | "html" | "hs"
        ) || file_name.starts_with('.');
        if !ok {
            return Err(WsError::InvalidPath(format!(
                "refusing to write non-text file {rel} from the editor; use dedicated asset actions"
            )));
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        // 先记录旧内容到本地历史，再原子写入（临时文件 + rename），避免写一半崩溃留下损坏的 XML。
        if let Ok(old) = fs::read_to_string(&path) {
            self.record_history(rel, &old);
        }
        let file_name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".into());
        let tmp = path.with_file_name(format!(".{file_name}.hnx-tmp"));
        fs::write(&tmp, text)?;
        if let Err(e) = fs::rename(&tmp, &path) {
            let _ = fs::remove_file(&tmp);
            return Err(e.into());
        }
        Ok(())
    }

    pub fn create_folder(&self, rel: &str) -> Result<(), WsError> {
        self.ensure_writable()?;
        let path = self.resolve(rel)?;
        fs::create_dir_all(path)?;
        Ok(())
    }

    /// 按类型新建一个文档骨架，返回相对路径。`dir` 为空时使用类型默认目录。
    pub fn create_document(
        &self,
        dir: &str,
        kind: DocKind,
        id: &str,
        name: &str,
    ) -> Result<String, WsError> {
        self.ensure_writable()?;
        kind.validate_id(id).map_err(WsError::InvalidPath)?;
        let file_name = format!("{}.{}", id.trim(), kind.extension());
        documents::validate_file_name(&file_name).map_err(WsError::InvalidPath)?;
        let dir = if dir.trim().is_empty() {
            kind.default_dir().to_string()
        } else {
            normalize_rel(dir)
        };
        let rel = join_rel(&dir, &file_name);
        let path = self.resolve(&rel)?;
        if path.exists() {
            return Err(WsError::InvalidPath(format!("{rel} 已存在")));
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, skeleton(kind, id.trim(), name.trim()))?;
        Ok(rel)
    }

    /// VS Code 式「新建文件」：只建空文件，不限扩展名（写内容仍受 write_file 约束）。
    pub fn create_plain_file(&self, dir: &str, name: &str) -> Result<String, WsError> {
        self.ensure_writable()?;
        let name = name.trim();
        documents::validate_file_name(name).map_err(WsError::InvalidPath)?;
        if !name.contains('.') {
            return Err(WsError::InvalidPath(
                "文件名需要包含扩展名（例如 notes.xml）".into(),
            ));
        }
        let rel = join_rel(&normalize_rel(dir), name);
        let path = self.resolve(&rel)?;
        if path.exists() {
            return Err(WsError::InvalidPath(format!("{rel} 已存在")));
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, String::new())?;
        Ok(rel)
    }

    /// 重命名/移动文件或目录，返回**旧路径**在工程中的引用位置（供 UI 提示手动修复）。
    pub fn rename_path(&self, from: &str, to: &str) -> Result<Vec<RefHit>, WsError> {
        self.ensure_writable()?;
        let from_path = self.resolve(from)?;
        if !from_path.exists() {
            return Err(WsError::NotFound(from.to_string()));
        }
        let to_path = self.resolve(to)?;
        if to_path.exists() {
            return Err(WsError::InvalidPath(format!("{to} 已存在")));
        }
        if from_path.is_dir() && to_path.starts_with(&from_path) {
            return Err(WsError::InvalidPath("不能把目录移动到自身内部".into()));
        }
        if let Some(parent) = to_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let refs = self.find_references(from).unwrap_or_default();
        fs::rename(&from_path, &to_path)?;
        Ok(refs)
    }

    /// 删除文件或目录：移入 `.hnx/trash/<时间戳>/`，不直接销毁，返回回收站相对路径。
    pub fn delete_path(&self, rel: &str) -> Result<String, WsError> {
        self.ensure_writable()?;
        let path = self.resolve(rel)?;
        if !path.exists() {
            return Err(WsError::NotFound(rel.to_string()));
        }
        if path == self.root {
            return Err(WsError::InvalidPath("不能删除工作区根目录".into()));
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos().to_string())
            .unwrap_or_else(|_| "0".into());
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "item".into());
        let trash = self.root.join(".hnx").join("trash").join(&stamp);
        fs::create_dir_all(&trash)?;
        fs::rename(&path, trash.join(name))?;
        Ok(format!(".hnx/trash/{stamp}"))
    }

    /// 在工程内查找某个相对路径（文件/目录）的文本引用，命中返回文件与行列。
    pub fn find_references(&self, rel: &str) -> Result<Vec<RefHit>, WsError> {
        let normalized = normalize_rel(rel);
        if normalized.is_empty() {
            return Ok(Vec::new());
        }
        let base = normalized
            .rsplit('/')
            .next()
            .unwrap_or(normalized.as_str())
            .to_string();
        let mut files = Vec::new();
        self.collect_text_files(&self.root, "", &mut files, 0)?;
        let mut hits = Vec::new();
        let needle_rel = normalized.to_lowercase();
        let needle_base = base.to_lowercase();
        for file in files {
            let path = self.root.join(&file);
            let text = match fs::read_to_string(&path) {
                Ok(t) => t,
                Err(_) => continue,
            };
            // Windows 的路径大小写不敏感，引用匹配同样忽略大小写。
            let lowered = text.to_lowercase();
            let Some(byte_idx) = lowered
                .find(&needle_rel)
                .or_else(|| lowered.find(&needle_base))
            else {
                continue;
            };
            let mut cut = byte_idx.min(text.len());
            while cut > 0 && !text.is_char_boundary(cut) {
                cut -= 1;
            }
            let before = &text[..cut];
            let line = before.matches('\n').count() as u32 + 1;
            let col = before.rsplit('\n').next().map(|s| s.chars().count()).unwrap_or(0) as u32 + 1;
            hits.push(RefHit {
                file: file.clone(),
                line,
                col,
                text: text
                    .lines()
                    .nth(line as usize - 1)
                    .unwrap_or_default()
                    .trim()
                    .to_string(),
            });
        }
        Ok(hits)
    }

    fn collect_text_files(
        &self,
        dir: &Path,
        rel: &str,
        out: &mut Vec<String>,
        depth: usize,
    ) -> Result<(), WsError> {
        if depth > 8 {
            return Ok(());
        }
        for entry in fs::read_dir(dir)?.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let path = entry.path();
            if path.is_dir() {
                if SKIP_DIRS.contains(&name.to_ascii_lowercase().as_str()) {
                    continue;
                }
                self.collect_text_files(&path, &join_rel(rel, &name), out, depth + 1)?;
            } else {
                let ext = path
                    .extension()
                    .map(|e| e.to_string_lossy().to_ascii_lowercase())
                    .unwrap_or_default();
                if matches!(ext.as_str(), "xml" | "txt" | "md" | "json" | "hs" | "html" | "css" | "js") {
                    out.push(join_rel(rel, &name));
                }
            }
        }
        Ok(())
    }

    /// 解析工作区 schema：读取 `.hnx/schema.json` 并合并进内置 schema。
    /// 出错时回退到内置 schema，并通过 `SchemaStatus.error` 向界面报告。
    pub fn resolve_schema(&self) -> (Schema, SchemaStatus) {
        let active = hnx_schema::presets::detect(&self.root);
        let mut schema = hnx_schema::presets::merge_presets(&Schema::embedded(), &active);
        let mut status = SchemaStatus {
            custom: false,
            error: None,
            entries: 0,
            presets: active,
        };
        match SchemaOverlay::load_for_workspace(&self.root) {
            Ok(Some(overlay)) => {
                schema = schema.with_overlay(&overlay);
                status.custom = true;
                status.entries = overlay.entry_count();
                (schema, status)
            }
            Ok(None) => (schema, status),
            Err(e) => {
                status.error = Some(e.to_string());
                (schema, status)
            }
        }
    }

    pub fn current_schema(&self) -> Schema {
        self.resolve_schema().0
    }

    /// 在 `.hnx/schema.json` 写入一份空的可编辑覆盖层（已存在则保留）。
    pub fn scaffold_custom_schema(&self) -> Result<String, WsError> {
        self.ensure_writable()?;
        let rel = hnx_schema::OVERLAY_REL_PATH;
        let path = self.resolve(rel)?;
        if path.exists() {
            return Ok(rel.to_string());
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, SchemaOverlay::scaffold_json())?;
        Ok(rel.to_string())
    }

    /// Build the semantic project using in-memory buffers for unsaved docs.
    pub fn project_with(
        &self,
        current: Option<(&str, &str)>,
        overlay: &BTreeMap<String, String>,
    ) -> Project {
        let (schema, _) = self.resolve_schema();
        self.project_with_schema(&schema, current, overlay)
    }

    fn project_with_schema(
        &self,
        schema: &Schema,
        current: Option<(&str, &str)>,
        overlay: &BTreeMap<String, String>,
    ) -> Project {
        let mut merged = overlay.clone();
        if let Some((rel, text)) = current {
            merged.insert(normalize_rel(rel), text.to_string());
        }
        if merged.is_empty() {
            Project::load(&self.root, schema)
        } else {
            Project::load_with_overlay(&self.root, schema, &merged)
        }
    }

    pub fn analyze_with(
        &self,
        current: Option<(&str, &str)>,
        overlay: &BTreeMap<String, String>,
    ) -> AnalysisSnapshot {
        self.analyze_with_ignore(current, overlay, "")
    }

    /// 与 `analyze_with` 相同，并叠加本机忽略规则（IDE 设置里填写的多行文本）。
    pub fn analyze_with_ignore(
        &self,
        current: Option<(&str, &str)>,
        overlay: &BTreeMap<String, String>,
        extra_ignore: &str,
    ) -> AnalysisSnapshot {
        let (schema, schema_status) = self.resolve_schema();
        let project = self.project_with_schema(&schema, current, overlay);
        self.analyze_project_inner(&project, schema_status, extra_ignore)
    }

    pub fn analyze_project(&self, project: &Project) -> AnalysisSnapshot {
        let (_, status) = self.resolve_schema();
        self.analyze_project_inner(project, status, "")
    }

    fn analyze_project_inner(
        &self,
        project: &Project,
        schema_status: SchemaStatus,
        extra_ignore: &str,
    ) -> AnalysisSnapshot {
        let mut diag = analyze_with_ignore(project, extra_ignore);
        // 给可机械修复的诊断挂上按钮文案（实际编辑由 `fixes::apply_fix` 完成）。
        for d in &mut diag.diagnostics {
            if let Some(title) = fixes::title_for(&d.code) {
                d.fixes.push(hnx_diag::Fix {
                    title: title.to_string(),
                    requires_confirm: false,
                });
            } else if d.code == "HN003" {
                // XML 结构错误按具体错误类型判断能否机械修复（补 `>`、补闭合标签等）。
                let doc = project.docs.iter().find(|doc| doc.id == d.primary.file);
                let err = doc.and_then(|doc| {
                    doc.cst
                        .errors
                        .iter()
                        .find(|e| {
                            e.range.start == d.primary.byte_start
                                && e.range.end == d.primary.byte_end
                        })
                        .zip(Some(doc.text.as_str()))
                });
                if let Some((err, text)) = err {
                    if let Some(title) = fixes::xml_fix_title(err, text) {
                        d.fixes.push(hnx_diag::Fix {
                            title,
                            requires_confirm: false,
                        });
                    }
                }
            }
        }
        let checklist = hnx_diag::build_checklist(project, &diag);
        let topo = build_topology(project);
        let timeline = build_timeline(project, None).ok();
        let missions = project
            .missions
            .iter()
            .map(|m| {
                let doc = project.doc(m.doc);
                let key = hnx_topo::mission_key(project, m);
                let name_range = doc.cst.elements[m.elem].name_range;
                MissionLite {
                    key: key.clone(),
                    id: m.id_attr.clone().unwrap_or_else(|| key.clone()),
                    doc: doc.rel_path.clone(),
                    line_start: doc.span(name_range).line_start,
                }
            })
            .collect();
        let load_errors = project
            .load_errors
            .iter()
            .map(|e| format!("{}: {}", e.path, e.message))
            .collect();
        let docs = project
            .docs
            .iter()
            .map(|d| DocRef {
                file: d.id.0,
                rel_path: d.rel_path.clone(),
                kind: classify_rel(&d.rel_path).to_string(),
            })
            .collect();
        AnalysisSnapshot {
            root: clean_path(&self.root),
            extension_name: project.info.name.clone(),
            diag,
            topo,
            timeline,
            missions,
            docs,
            load_errors,
            mods: project.mods.clone(),
            schema_status,
            checklist,
        }
    }

    /// Read only the extension info and build form fields for the given text
    /// (falls back to the file on disk when `text` is None).
    pub fn form_for(&self, text: Option<&str>) -> Result<FormModel, WsError> {
        let expanded;
        let text: &str = match text {
            Some(t) => t,
            None => {
                expanded = self.read_file("ExtensionInfo.xml")?;
                &expanded
            }
        };
        Ok(extension_form(text))
    }

    /// Apply a form field change to the given ExtensionInfo XML text.
    pub fn apply_form_field(
        &self,
        text: &str,
        field: &str,
        value: &str,
    ) -> Result<FormUpdate, WsError> {
        update_extension_form_field(text, field, value)
    }

    // ------------------------------------------------------------------
    // Git (local only; all writes gated by trust + explicit confirmation)
    // ------------------------------------------------------------------

    fn git_service(&self) -> GitService {
        let audit = std::env::var_os("HNX_GIT_AUDIT_LOG")
            .map(PathBuf::from)
            .unwrap_or_else(|| self.root.join(".hnx").join("git-audit.jsonl"));
        GitService::new(&self.root, self.trust, Some(audit))
    }

    pub fn git_status(&self) -> GitStatus {
        self.git_service().status().unwrap_or_else(|_e| GitStatus {
            is_repo: false,
            project_root: clean_path(&self.root),
            repo_root: None,
            is_own_root: false,
            branch: None,
            detached: false,
            unborn: false,
            head: None,
            last_commit: None,
            clean: true,
            staged: 0,
            unstaged: 0,
            untracked: 0,
            conflicts: 0,
            entries: Vec::new(),
            // A status failure (e.g. git missing) is surfaced as no repository.
            // The UI offers an explicit refresh / diagnostic action in that case.
        })
    }

    pub fn git_log(&self, limit: usize) -> Result<Vec<hnx_git::CommitInfo>, WsError> {
        Ok(self.git_service().log(limit)?)
    }

    pub fn git_diff(&self, path: Option<&str>, staged: bool) -> Result<String, WsError> {
        Ok(self.git_service().diff(path, staged)?)
    }

    pub fn git_branches(&self) -> Result<Vec<hnx_git::BranchInfo>, WsError> {
        Ok(self.git_service().branches()?)
    }

    pub fn git_stage(&self, paths: &[String]) -> Result<(), WsError> {
        Ok(self.git_service().stage(paths)?)
    }

    pub fn git_stage_all(&self) -> Result<(), WsError> {
        Ok(self.git_service().stage_all()?)
    }

    pub fn git_unstage(&self, paths: &[String]) -> Result<(), WsError> {
        Ok(self.git_service().unstage(paths)?)
    }

    pub fn git_unstage_all(&self) -> Result<(), WsError> {
        Ok(self.git_service().unstage_all()?)
    }

    pub fn git_init(&self, confirm: bool) -> Result<hnx_git::GitInitResult, WsError> {
        Ok(self.git_service().init(confirm)?)
    }

    pub fn git_ensure_gitignore(&self) -> Result<hnx_git::GitignoreResult, WsError> {
        Ok(self.git_service().ensure_gitignore()?)
    }

    /// 读取全局 git 提交身份（只读）。
    pub fn git_identity(&self) -> Result<hnx_git::GitIdentity, WsError> {
        Ok(self.git_service().identity_status()?)
    }

    /// 把用户填写的姓名/邮箱写入全局 git 配置。
    pub fn git_set_identity(&self, name: &str, email: &str) -> Result<hnx_git::GitIdentity, WsError> {
        Ok(self.git_service().set_identity(name, email)?)
    }

    pub fn git_commit(&self, message: &str, confirm: bool) -> Result<hnx_git::CommitInfo, WsError> {
        Ok(self.git_service().commit(message, confirm)?)
    }

    pub fn git_create_branch(&self, name: &str, confirm: bool) -> Result<(), WsError> {
        Ok(self.git_service().create_branch(name, confirm)?)
    }

    pub fn git_switch_branch(&self, name: &str, confirm: bool) -> Result<(), WsError> {
        Ok(self.git_service().switch_branch(name, confirm)?)
    }

    pub fn git_rollback(&self, commit: &str, confirm: bool) -> Result<hnx_git::RollbackResult, WsError> {
        Ok(self.git_service().rollback_to(commit, confirm)?)
    }
}

pub fn join_rel(base: &str, name: &str) -> String {
    if base.is_empty() {
        name.to_string()
    } else {
        format!("{base}/{name}")
    }
}

pub fn normalize_rel(rel: &str) -> String {
    rel.replace('\\', "/")
        .trim_start_matches("./")
        .trim_start_matches('/')
        .to_string()
}

pub fn clean_path(path: &Path) -> String {
    hnx_git::clean_path_display(path)
}

pub fn classify_rel(rel: &str) -> &'static str {
    let lower = rel.replace('\\', "/").to_ascii_lowercase();
    if lower == "extensioninfo.xml" {
        return "extension_info";
    }
    let first = lower.split('/').next().unwrap_or("");
    if first == "plugins" {
        return if lower.ends_with(".dll") {
            "mod_dll"
        } else if lower.ends_with(".xml") {
            "xml"
        } else {
            "other"
        };
    }
    match first {
        "nodes" => "node",
        "missions" => "mission",
        "actions" => "actions",
        "factions" => "faction",
        "themes" => "theme",
        "people" => "people",
        "web" => "web",
        "hackerscripts" => "hackerscript",
        "docs" => "docs",
        _ => {
            if is_audio_rel(&lower) {
                "audio"
            } else if lower.ends_with(".xml") {
                "xml"
            } else {
                "other"
            }
        }
    }
}

/// Convenience used by the Tauri layer: convert a UTF-16 offset (CodeMirror)
/// into a byte offset inside `text`.
pub fn offset_to_byte(text: &str, offset_utf16: u32) -> u32 {
    utf16_to_byte(text, offset_utf16).unwrap_or(text.len() as u32)
}

/// Produce a frontend-friendly edit range from byte range in `text`.
pub fn edit_from_bytes(text: &str, start: u32, end: u32, new_text: &str) -> Option<TextEdit> {
    let s = byte_to_utf16(text, start)?;
    let e = byte_to_utf16(text, end)?;
    Some(TextEdit::new(s, e, new_text))
}

/// Helper for tests/CLI: apply a form update's frontend edits to the text.
pub fn apply_utf16_edits(text: &str, edits: &[TextEdit]) -> Result<String, WsError> {
    apply_edits(text, edits).map_err(|e| WsError::Edit(e.to_string()))
}

/// Compute a span for diagnostics/navigation from byte range inside a text.
pub fn span_of_text(file: hnx_text::FileId, text: &str, start: u32, end: u32) -> Span {
    let index = LineIndex::new(text);
    index.span(file, text, hnx_text::TextRange::new(start, end))
}

#[cfg(test)]
mod tests;
