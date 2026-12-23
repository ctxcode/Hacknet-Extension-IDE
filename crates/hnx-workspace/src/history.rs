//! 本地历史（Local History）：每次保存前把旧内容快照到
//! `.hnx/history/<相对路径>.hnxhist/<时间戳>.txt`，可选浏览/恢复，不依赖 Git。

use crate::{normalize_rel, WsError, Workspace};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

const MAX_ENTRIES: usize = 30;
const MAX_SNAPSHOT_BYTES: u64 = 512 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: String,
    pub size: u64,
    pub saved_at_ms: u64,
    /// 内容开头的一行预览。
    pub preview: String,
}

fn history_dir(root: &std::path::Path, rel: &str) -> PathBuf {
    root.join(".hnx")
        .join("history")
        .join(format!("{rel}.hnxhist"))
}

fn now_nanos() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.chars().all(|c| c.is_ascii_digit())
}

impl Workspace {
    /// 保存前记录旧内容（内部使用；失败不阻塞保存）。
    pub(crate) fn record_history(&self, rel: &str, old_text: &str) {
        let rel = normalize_rel(rel);
        if rel.is_empty() || old_text.is_empty() || old_text.len() as u64 > MAX_SNAPSHOT_BYTES {
            return;
        }
        let dir = history_dir(&self.root, &rel);
        if fs::create_dir_all(&dir).is_err() {
            return;
        }
        let _ = fs::write(dir.join(format!("{:020}.txt", now_nanos())), old_text);
        // 只保留最近 MAX_ENTRIES 份
        if let Ok(entries) = fs::read_dir(&dir) {
            let mut names: Vec<String> = entries
                .flatten()
                .filter_map(|e| e.file_name().to_string_lossy().into_owned().strip_suffix(".txt").map(|s| s.to_string()))
                .collect();
            if names.len() > MAX_ENTRIES {
                names.sort();
                for old in &names[..names.len() - MAX_ENTRIES] {
                    let _ = fs::remove_file(dir.join(format!("{old}.txt")));
                }
            }
        }
    }

    pub fn history_list(&self, rel: &str) -> Result<Vec<HistoryEntry>, WsError> {
        let rel = normalize_rel(rel);
        let dir = history_dir(&self.root, &rel);
        if !dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for entry in fs::read_dir(&dir)?.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let Some(id) = name.strip_suffix(".txt") else { continue };
            if !valid_id(id) {
                continue;
            }
            let path = entry.path();
            let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            let saved_at_ms = id.parse::<u128>().unwrap_or(0) / 1_000_000;
            let preview = fs::read_to_string(&path)
                .map(|t| {
                    let first = t.lines().next().unwrap_or("").trim().to_string();
                    if first.len() > 120 {
                        format!("{}…", &first[..first.char_indices().nth(120).map(|(i, _)| i).unwrap_or(first.len())])
                    } else {
                        first
                    }
                })
                .unwrap_or_default();
            out.push(HistoryEntry {
                id: id.to_string(),
                size,
                saved_at_ms: saved_at_ms as u64,
                preview,
            });
        }
        out.sort_by(|a, b| b.id.cmp(&a.id));
        Ok(out)
    }

    pub fn history_read(&self, rel: &str, id: &str) -> Result<String, WsError> {
        if !valid_id(id) {
            return Err(WsError::InvalidPath(format!("非法的历史版本 id：{id}")));
        }
        let rel = normalize_rel(rel);
        let path = history_dir(&self.root, &rel).join(format!("{id}.txt"));
        if !path.is_file() {
            return Err(WsError::NotFound(format!("{rel}@{id}")));
        }
        Ok(fs::read_to_string(path)?)
    }

    /// 把历史版本写回磁盘（当前内容会先进入历史，可通过「全部保存」或编辑器撤销恢复）。
    pub fn history_restore(&self, rel: &str, id: &str) -> Result<String, WsError> {
        let text = self.history_read(rel, id)?;
        self.write_file(rel, &text)?;
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_creates_history_and_restore_works() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("note.xml"), "<a>v1</a>").unwrap();
        let ws = Workspace::open(root)
            .unwrap()
            .with_trust(hnx_git::TrustLevel::Trusted);
        ws.write_file("note.xml", "<a>v2</a>").unwrap();
        let list = ws.history_list("note.xml").unwrap();
        assert_eq!(list.len(), 1, "{:?}", list);
        assert!(list[0].preview.contains("v1"));
        assert_eq!(ws.history_read("note.xml", &list[0].id).unwrap(), "<a>v1</a>");
        ws.history_restore("note.xml", &list[0].id).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("note.xml")).unwrap(), "<a>v1</a>");
        // 恢复前的内容也应进入历史
        let list2 = ws.history_list("note.xml").unwrap();
        assert!(list2.len() >= 2, "{:?}", list2);
    }
}
