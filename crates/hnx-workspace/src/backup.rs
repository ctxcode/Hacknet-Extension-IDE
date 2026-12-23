//! 自动备份与恢复：在扩展目录之外保存快照，支持行级 diff 与按文件/整快照恢复。
//!
//! 存储布局（每个工程独立）：
//! `<base>/<工程名>-<根路径哈希>/<snapshot_id>/meta.json`
//! `<base>/<工程名>-<根路径哈希>/<snapshot_id>/files/<相对路径>`
//!
//! 写入/删除/重命名前由 Tauri 层调用 `snapshot` 生成单文件快照；手动备份保存整个工程。

use crate::WsError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const AUTO_KEEP: usize = 80;
const MAX_DIFF_LINES: usize = 2000;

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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupFile {
    pub rel: String,
    pub size: u64,
    /// 备份时该路径是否存在；`false` 表示“此前不存在”，恢复时会删除该文件。
    pub existed: bool,
    pub hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupInfo {
    pub id: String,
    pub created_at: u64,
    /// `save` | `delete` | `rename` | `manual` | `pre_restore`
    pub kind: String,
    pub label: String,
    pub files: Vec<BackupFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffLine {
    /// `same` | `add` | `del`
    pub kind: String,
    pub old_no: Option<u32>,
    pub new_no: Option<u32>,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupDiff {
    pub id: String,
    pub rel: String,
    pub backup_exists: bool,
    pub current_exists: bool,
    pub binary: bool,
    pub truncated: bool,
    pub added: usize,
    pub removed: usize,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestoreResult {
    pub restored: Vec<String>,
    pub removed: Vec<String>,
    pub safety_snapshot: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Meta {
    id: String,
    created_at: u64,
    kind: String,
    label: String,
    files: Vec<BackupFile>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn hash_bytes(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

fn safe_rel(rel: &str) -> Result<String, WsError> {
    let raw = rel.replace('\\', "/");
    let trimmed = raw.trim_start_matches("./").trim();
    if trimmed.is_empty() {
        return Err(WsError::InvalidPath("empty path".into()));
    }
    let bytes = trimmed.as_bytes();
    if trimmed.starts_with('/') || (bytes.len() >= 2 && bytes[1] == b':') {
        return Err(WsError::PathEscape(rel.to_string()));
    }
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(_) => {}
            _ => return Err(WsError::PathEscape(rel.to_string())),
        }
    }
    Ok(trimmed.to_string())
}

fn safe_id(id: &str) -> Result<(), WsError> {
    if id.is_empty()
        || id.len() > 64
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(WsError::InvalidPath(format!("非法快照 ID: {id}")));
    }
    Ok(())
}

fn default_base_dir() -> PathBuf {
    if let Some(v) = std::env::var_os("HNX_BACKUP_DIR") {
        if !v.is_empty() {
            return PathBuf::from(v);
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            if !local.is_empty() {
                return PathBuf::from(local).join("HNX Studio").join("backups");
            }
        }
    }
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("hnx-studio").join("backups");
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        if !home.is_empty() {
            return PathBuf::from(home).join(".local/share/hnx-studio/backups");
        }
    }
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        if !profile.is_empty() {
            return PathBuf::from(profile).join(".hnx-studio").join("backups");
        }
    }
    std::env::temp_dir().join("hnx-studio-backups")
}

fn project_key(root: &Path) -> String {
    let canon = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let name = canon
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "project".into());
    let clean: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(48)
        .collect();
    let hash = hash_bytes(canon.to_string_lossy().as_bytes());
    format!("{clean}-{}", &hash[..12])
}

pub struct BackupStore {
    root: PathBuf,
    dir: PathBuf,
}

impl BackupStore {
    /// 以默认位置（系统本地数据目录，可用环境变量 `HNX_BACKUP_DIR` 覆盖）保存某工程的快照。
    pub fn for_workspace(root: &Path) -> Self {
        let base = default_base_dir();
        let dir = base.join(project_key(root));
        Self {
            root: root.to_path_buf(),
            dir,
        }
    }

    /// 指定快照根目录（测试或自定义位置）。
    pub fn with_dir(root: &Path, dir: impl Into<PathBuf>) -> Self {
        Self {
            root: root.to_path_buf(),
            dir: dir.into(),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn snap_dir(&self, id: &str) -> Result<PathBuf, WsError> {
        safe_id(id)?;
        Ok(self.dir.join(id))
    }

    fn next_id(&self) -> String {
        let millis = now_ms();
        let base = format!("{millis:013}");
        let mut id = base.clone();
        let mut n = 1;
        while self.dir.join(&id).exists() {
            id = format!("{base}-{n}");
            n += 1;
        }
        id
    }

    pub fn list(&self) -> Vec<BackupInfo> {
        let mut out = Vec::new();
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return out;
        };
        for e in entries.flatten() {
            let meta_path = e.path().join("meta.json");
            let Ok(text) = fs::read_to_string(&meta_path) else {
                continue;
            };
            let Ok(meta) = serde_json::from_str::<Meta>(&text) else {
                continue;
            };
            out.push(BackupInfo {
                id: meta.id,
                created_at: meta.created_at,
                kind: meta.kind,
                label: meta.label,
                files: meta.files,
            });
        }
        out.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)));
        out
    }

    fn read_meta(&self, id: &str) -> Result<Meta, WsError> {
        let dir = self.snap_dir(id)?;
        let text = fs::read_to_string(dir.join("meta.json"))
            .map_err(|_| WsError::NotFound(format!("快照 {id} 不存在")))?;
        serde_json::from_str(&text).map_err(|e| WsError::Form(format!("快照元数据损坏: {e}")))
    }

    fn collect_files(&self, rel: &str, out: &mut BTreeSet<String>, depth: usize) -> Result<(), WsError> {
        let path = self.root.join(rel);
        if path.is_file() {
            out.insert(rel.to_string());
            return Ok(());
        }
        if !path.is_dir() || depth > 12 {
            return Ok(());
        }
        for e in fs::read_dir(&path)?.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let child = format!("{rel}/{name}");
            let ft = match e.file_type() {
                Ok(ft) => ft,
                Err(_) => continue,
            };
            if ft.is_dir() {
                if SKIP_DIRS.contains(&name.to_ascii_lowercase().as_str()) {
                    continue;
                }
                self.collect_files(&child, out, depth + 1)?;
            } else if ft.is_file() {
                out.insert(child);
            }
        }
        Ok(())
    }

    /// 收集整个工程（排除 .git / .hnx 等）的相对文件路径。
    pub fn collect_project_rels(&self) -> Result<Vec<String>, WsError> {
        let mut out: BTreeSet<String> = BTreeSet::new();
        let entries = fs::read_dir(&self.root)?;
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let ft = match e.file_type() {
                Ok(ft) => ft,
                Err(_) => continue,
            };
            if ft.is_dir() {
                if SKIP_DIRS.contains(&name.to_ascii_lowercase().as_str()) {
                    continue;
                }
                self.collect_files(&name, &mut out, 1)?;
            } else if ft.is_file() {
                out.insert(name);
            }
        }
        Ok(out.into_iter().collect())
    }

    /// 为指定相对路径生成快照（单个文件或目录）。`dedupe` 为真时，
    /// 若最新快照内容完全相同则跳过并返回 `None`。
    pub fn snapshot(
        &self,
        kind: &str,
        label: &str,
        rels: &[String],
        dedupe: bool,
    ) -> Result<Option<BackupInfo>, WsError> {
        // 展开目录并规范化路径，去重排序。
        let mut expanded: BTreeSet<String> = BTreeSet::new();
        for rel in rels {
            let norm = safe_rel(rel)?;
            let before = expanded.len();
            self.collect_files(&norm, &mut expanded, 0)?;
            if expanded.len() == before && !self.root.join(&norm).exists() {
                // 路径不存在：记录 existed=false，供恢复时删除新建文件。
                expanded.insert(norm);
            }
        }
        if expanded.is_empty() {
            return Ok(None);
        }
        let rels: Vec<String> = expanded.into_iter().collect();

        // 先读取内容并计算条目。
        let mut records: Vec<(BackupFile, Option<Vec<u8>>)> = Vec::new();
        for rel in &rels {
            let path = self.root.join(rel);
            if path.is_file() {
                let bytes = fs::read(&path)?;
                let rec = BackupFile {
                    rel: rel.clone(),
                    size: bytes.len() as u64,
                    existed: true,
                    hash: hash_bytes(&bytes),
                };
                records.push((rec, Some(bytes)));
            } else {
                records.push((
                    BackupFile {
                        rel: rel.clone(),
                        size: 0,
                        existed: false,
                        hash: String::new(),
                    },
                    None,
                ));
            }
        }

        if dedupe {
            if let Some(latest) = self.list().into_iter().next() {
                if latest.files.len() == records.len()
                    && latest.files.iter().all(|old| {
                        records
                            .iter()
                            .any(|(new, _)| new.rel == old.rel && new.existed == old.existed && new.hash == old.hash)
                    })
                {
                    return Ok(None);
                }
            }
        }

        if let Err(e) = fs::create_dir_all(&self.dir) {
            return Err(e.into());
        }
        let id = self.next_id();
        let snap_dir = self.dir.join(&id);
        let files_dir = snap_dir.join("files");
        if let Err(e) = fs::create_dir_all(&files_dir) {
            return Err(e.into());
        }
        for (rec, bytes) in &records {
            if let Some(bytes) = bytes {
                let target = files_dir.join(&rec.rel);
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&target, bytes)?;
            }
        }
        let files: Vec<BackupFile> = records.into_iter().map(|(r, _)| r).collect();
        let meta = Meta {
            id: id.clone(),
            created_at: now_ms(),
            kind: kind.to_string(),
            label: label.to_string(),
            files: files.clone(),
        };
        let meta_text = serde_json::to_string_pretty(&meta)
            .map_err(|e| WsError::Form(format!("序列化快照失败: {e}")))?;
        fs::write(snap_dir.join("meta.json"), meta_text)?;
        if kind != "manual" {
            self.prune_auto(AUTO_KEEP);
        }
        Ok(Some(BackupInfo {
            id,
            created_at: meta.created_at,
            kind: meta.kind,
            label: meta.label,
            files,
        }))
    }

    /// 手动备份整个工程。
    pub fn snapshot_all(&self, label: &str) -> Result<Option<BackupInfo>, WsError> {
        let rels = self.collect_project_rels()?;
        if rels.is_empty() {
            return Err(WsError::NotFound("工程中没有可备份的文件".into()));
        }
        self.snapshot("manual", label, &rels, false)
    }

    fn prune_auto(&self, keep: usize) {
        let list = self.list();
        let mut auto_seen = 0usize;
        for info in list {
            if info.kind == "manual" {
                continue;
            }
            auto_seen += 1;
            if auto_seen > keep {
                let _ = fs::remove_dir_all(self.dir.join(&info.id));
            }
        }
    }

    pub fn delete(&self, id: &str) -> Result<bool, WsError> {
        let dir = self.snap_dir(id)?;
        if !dir.exists() {
            return Ok(false);
        }
        fs::remove_dir_all(&dir)?;
        Ok(true)
    }

    /// 计算快照中某文件与当前磁盘内容的行级 diff。
    pub fn diff(&self, id: &str, rel: &str) -> Result<BackupDiff, WsError> {
        let meta = self.read_meta(id)?;
        let rel = safe_rel(rel)?;
        let entry = meta
            .files
            .iter()
            .find(|f| f.rel == rel)
            .ok_or_else(|| WsError::NotFound(format!("快照 {id} 不包含 {rel}")))?;
        let snap_path = self.snap_dir(id)?.join("files").join(&rel);
        let cur_path = self.root.join(&rel);
        let backup_bytes = if entry.existed && snap_path.is_file() {
            Some(fs::read(&snap_path)?)
        } else {
            None
        };
        let current_bytes = if cur_path.is_file() {
            Some(fs::read(&cur_path)?)
        } else {
            None
        };
        let binary = backup_bytes
            .as_deref()
            .map(looks_binary)
            .unwrap_or(false)
            || current_bytes
                .as_deref()
                .map(looks_binary)
                .unwrap_or(false);
        let mut diff = BackupDiff {
            id: id.to_string(),
            rel: rel.clone(),
            backup_exists: backup_bytes.is_some(),
            current_exists: current_bytes.is_some(),
            binary,
            truncated: false,
            added: 0,
            removed: 0,
            lines: Vec::new(),
        };
        if binary {
            return Ok(diff);
        }
        let old_text = backup_bytes
            .as_deref()
            .map(|b| String::from_utf8_lossy(b).to_string())
            .unwrap_or_default();
        let new_text = current_bytes
            .as_deref()
            .map(|b| String::from_utf8_lossy(b).to_string())
            .unwrap_or_default();
        let (lines, added, removed, truncated) = line_diff(&old_text, &new_text);
        diff.lines = lines;
        diff.added = added;
        diff.removed = removed;
        diff.truncated = truncated;
        Ok(diff)
    }

    /// 恢复快照中的文件（`paths=None` 恢复整个快照）。恢复前自动对受影响的
    /// 当前文件做一次保护快照，确保恢复本身可撤销。
    pub fn restore(&self, id: &str, paths: Option<&[String]>) -> Result<RestoreResult, WsError> {
        let meta = self.read_meta(id)?;
        let selected: Vec<BackupFile> = match paths {
            None => meta.files.clone(),
            Some(list) => {
                let mut wanted: BTreeSet<String> = BTreeSet::new();
                for p in list {
                    wanted.insert(safe_rel(p)?);
                }
                meta.files
                    .iter()
                    .filter(|f| wanted.contains(&f.rel))
                    .cloned()
                    .collect()
            }
        };
        if selected.is_empty() {
            return Err(WsError::NotFound("没有匹配到可恢复的文件".into()));
        }
        let affected: Vec<String> = selected.iter().map(|f| f.rel.clone()).collect();
        let safety = self
            .snapshot(
                "pre_restore",
                &format!("恢复快照 {id} 前的自动备份"),
                &affected,
                false,
            )
            .ok()
            .flatten()
            .map(|b| b.id);
        let files_dir = self.snap_dir(id)?.join("files");
        let mut restored = Vec::new();
        let mut removed = Vec::new();
        for f in &selected {
            let target = self.root.join(&f.rel);
            if f.existed {
                let src = files_dir.join(&f.rel);
                if !src.is_file() {
                    return Err(WsError::NotFound(format!("快照文件丢失: {}", f.rel)));
                }
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::copy(&src, &target)?;
                restored.push(f.rel.clone());
            } else if target.is_file() {
                fs::remove_file(&target)?;
                removed.push(f.rel.clone());
            }
        }
        Ok(RestoreResult {
            restored,
            removed,
            safety_snapshot: safety,
        })
    }
}

fn looks_binary(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(8192)];
    head.contains(&0)
}

fn line_diff(old_text: &str, new_text: &str) -> (Vec<DiffLine>, usize, usize, bool) {
    let old_all: Vec<&str> = old_text.lines().collect();
    let new_all: Vec<&str> = new_text.lines().collect();
    let (old, new, truncated) = if old_all.len() > MAX_DIFF_LINES || new_all.len() > MAX_DIFF_LINES {
        (
            &old_all[..old_all.len().min(MAX_DIFF_LINES)],
            &new_all[..new_all.len().min(MAX_DIFF_LINES)],
            true,
        )
    } else {
        (&old_all[..], &new_all[..], false)
    };
    let n = old.len();
    let m = new.len();
    // 先裁掉公共前后缀，减少 LCS 表规模。
    let mut prefix = 0usize;
    while prefix < n && prefix < m && old[prefix] == new[prefix] {
        prefix += 1;
    }
    let mut suffix = 0usize;
    while suffix < n - prefix && suffix < m - prefix && old[n - 1 - suffix] == new[m - 1 - suffix] {
        suffix += 1;
    }
    let old_mid = &old[prefix..n - suffix];
    let new_mid = &new[prefix..m - suffix];

    let mut lines: Vec<DiffLine> = Vec::new();
    let mut added = 0usize;
    let mut removed = 0usize;
    for (i, text) in old[..prefix].iter().enumerate() {
        lines.push(DiffLine {
            kind: "same".into(),
            old_no: Some(i as u32 + 1),
            new_no: Some(i as u32 + 1),
            text: text.to_string(),
        });
    }

    let a = old_mid.len();
    let b = new_mid.len();
    if a.saturating_mul(b) > 4_000_000 {
        for (i, text) in old_mid.iter().enumerate() {
            lines.push(DiffLine {
                kind: "del".into(),
                old_no: Some((prefix + i) as u32 + 1),
                new_no: None,
                text: text.to_string(),
            });
            removed += 1;
        }
        for (j, text) in new_mid.iter().enumerate() {
            lines.push(DiffLine {
                kind: "add".into(),
                old_no: None,
                new_no: Some((prefix + j) as u32 + 1),
                text: text.to_string(),
            });
            added += 1;
        }
    } else {
        let w = b + 1;
        let mut dp = vec![0u32; (a + 1) * w];
        for i in (0..a).rev() {
            for j in (0..b).rev() {
                dp[i * w + j] = if old_mid[i] == new_mid[j] {
                    dp[(i + 1) * w + j + 1] + 1
                } else {
                    dp[(i + 1) * w + j].max(dp[i * w + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0usize, 0usize);
        while i < a && j < b {
            if old_mid[i] == new_mid[j] {
                lines.push(DiffLine {
                    kind: "same".into(),
                    old_no: Some((prefix + i) as u32 + 1),
                    new_no: Some((prefix + j) as u32 + 1),
                    text: old_mid[i].to_string(),
                });
                i += 1;
                j += 1;
            } else if dp[(i + 1) * w + j] >= dp[i * w + j + 1] {
                lines.push(DiffLine {
                    kind: "del".into(),
                    old_no: Some((prefix + i) as u32 + 1),
                    new_no: None,
                    text: old_mid[i].to_string(),
                });
                removed += 1;
                i += 1;
            } else {
                lines.push(DiffLine {
                    kind: "add".into(),
                    old_no: None,
                    new_no: Some((prefix + j) as u32 + 1),
                    text: new_mid[j].to_string(),
                });
                added += 1;
                j += 1;
            }
        }
        while i < a {
            lines.push(DiffLine {
                kind: "del".into(),
                old_no: Some((prefix + i) as u32 + 1),
                new_no: None,
                text: old_mid[i].to_string(),
            });
            removed += 1;
            i += 1;
        }
        while j < b {
            lines.push(DiffLine {
                kind: "add".into(),
                old_no: None,
                new_no: Some((prefix + j) as u32 + 1),
                text: new_mid[j].to_string(),
            });
            added += 1;
            j += 1;
        }
    }

    let old_base = n - suffix;
    let new_base = m - suffix;
    for k in 0..suffix {
        lines.push(DiffLine {
            kind: "same".into(),
            old_no: Some((old_base + k) as u32 + 1),
            new_no: Some((new_base + k) as u32 + 1),
            text: old[n - suffix + k].to_string(),
        });
    }
    (lines, added, removed, truncated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_diff_restore_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Ext");
        fs::create_dir_all(root.join("Actions")).unwrap();
        let start = root.join("Actions/Start.xml");
        fs::write(&start, "<ConditionalActions>\n  <Instantly />\n</ConditionalActions>\n").unwrap();
        let store = BackupStore::with_dir(&root, tmp.path().join("backups"));

        let snap = store
            .snapshot("save", "保存前", &["Actions/Start.xml".into()], true)
            .unwrap()
            .unwrap();
        assert_eq!(store.list().len(), 1);
        // 内容未变化时去重跳过
        assert!(store
            .snapshot("save", "保存前", &["Actions/Start.xml".into()], true)
            .unwrap()
            .is_none());

        fs::write(
            &start,
            "<ConditionalActions>\n  <Instantly>\n    <SaveGame />\n  </Instantly>\n</ConditionalActions>\n",
        )
        .unwrap();
        let diff = store.diff(&snap.id, "Actions/Start.xml").unwrap();
        assert!(diff.added >= 1);
        assert!(diff.lines.iter().any(|l| l.kind == "del"));
        assert!(diff.lines.iter().any(|l| l.kind == "add"));

        let res = store.restore(&snap.id, None).unwrap();
        assert_eq!(res.restored, vec!["Actions/Start.xml"]);
        let safety = res.safety_snapshot.expect("pre-restore snapshot");
        let restored = fs::read_to_string(&start).unwrap();
        assert!(!restored.contains("SaveGame"));
        // 恢复操作本身可撤销
        store.restore(&safety, None).unwrap();
        assert!(fs::read_to_string(&start).unwrap().contains("SaveGame"));

        let manual = store.snapshot_all("手动备份").unwrap().unwrap();
        assert_eq!(manual.kind, "manual");
        assert!(manual.files.iter().any(|f| f.rel == "Actions/Start.xml"));

        // 备份时不存在的新建文件：恢复时应被删除
        let absent = store
            .snapshot("save", "新建前", &["Actions/New.xml".into()], false)
            .unwrap()
            .unwrap();
        fs::write(root.join("Actions/New.xml"), "abc").unwrap();
        let res = store.restore(&absent.id, Some(&["Actions/New.xml".into()])).unwrap();
        assert_eq!(res.removed, vec!["Actions/New.xml"]);
        assert!(!root.join("Actions/New.xml").exists());

        assert!(store.delete(&snap.id).unwrap());
        assert!(!store.delete(&snap.id).unwrap());
        // 路径逃逸被拒绝
        assert!(store.diff(&snap.id, "../secret").is_err());
        assert!(store.restore("..\\evil", None).is_err());
    }

    #[test]
    fn binary_diff_is_marked() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Ext");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("Logo.png"), [0x89, 0x50, 0x4e, 0x47, 0x00]).unwrap();
        let store = BackupStore::with_dir(&root, tmp.path().join("backups"));
        let snap = store
            .snapshot("save", "x", &["Logo.png".into()], false)
            .unwrap()
            .unwrap();
        fs::write(root.join("Logo.png"), [0x89, 0x50, 0x4e, 0x47, 0x01]).unwrap();
        let diff = store.diff(&snap.id, "Logo.png").unwrap();
        assert!(diff.binary);
        assert!(diff.lines.is_empty());
    }
}
