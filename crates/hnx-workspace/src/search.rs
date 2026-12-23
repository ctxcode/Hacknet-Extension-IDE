//! 全项目文本搜索与安全替换（供 IDE 的 Ctrl+Shift+F 面板使用）。

use crate::{normalize_rel, WsError, Workspace};
use serde::{Deserialize, Serialize};
use std::fs;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    /// 工作区相对路径（正斜杠）。
    pub file: String,
    /// 1 起始行号。
    pub line: u32,
    /// 1 起始列号（按字符计）。
    pub col: u32,
    /// 匹配所在行的原文（去除首尾空白）。
    pub text: String,
    /// 匹配文本在当前行内的字符起点 / 终点（0 起始），便于界面高亮。
    pub col_end: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    pub hits: Vec<SearchHit>,
    pub files_scanned: usize,
    /// 命中数量超过上限时为 true，界面应提示缩小搜索范围。
    pub truncated: bool,
    /// 命中总数（截断前）。
    pub total: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplaceResult {
    pub files_changed: Vec<String>,
    pub replacements: usize,
}

/// 在 `text` 中查找 `needle` 的所有不重叠匹配，返回 `(start_byte, end_byte)`。
pub fn find_matches(text: &str, needle: &str, case_sensitive: bool) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    if needle.is_empty() {
        return out;
    }
    let needle_chars: Vec<char> = needle.chars().collect();
    let mut byte = 0usize;
    while byte < text.len() {
        let rest = &text[byte..];
        let mut matched = 0usize;
        let mut it = rest.char_indices();
        let mut end_byte = byte;
        while matched < needle_chars.len() {
            let Some((off, ch)) = it.next() else {
                break;
            };
            let want = needle_chars[matched];
            let same = if case_sensitive {
                ch == want
            } else {
                ch.eq_ignore_ascii_case(&want) || ch == want
            };
            if !same {
                break;
            }
            matched += 1;
            end_byte = byte + off + ch.len_utf8();
        }
        if matched == needle_chars.len() {
            out.push((byte, end_byte));
            byte = end_byte.max(byte + 1);
        } else {
            // 前进一个字符
            let next = rest.chars().next().map(|c| c.len_utf8()).unwrap_or(1);
            byte += next;
        }
    }
    out
}

/// 大小写不敏感替换（只针对 ASCII 大小写，中文等 Unicode 原样精确匹配）。
pub fn replace_all_matches(
    text: &str,
    needle: &str,
    replacement: &str,
    case_sensitive: bool,
) -> (String, usize) {
    let matches = find_matches(text, needle, case_sensitive);
    if matches.is_empty() {
        return (text.to_string(), 0);
    }
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    for (start, end) in &matches {
        out.push_str(&text[last..*start]);
        out.push_str(replacement);
        last = *end;
    }
    out.push_str(&text[last..]);
    (out, matches.len())
}

impl Workspace {
    /// 在工程所有文本文件中搜索字面量（支持区分大小写开关）。
    pub fn search_text(
        &self,
        query: &str,
        case_sensitive: bool,
        max_hits: usize,
    ) -> Result<SearchResult, WsError> {
        if query.is_empty() {
            return Err(WsError::InvalidPath("搜索内容不能为空".into()));
        }
        let max_hits = max_hits.clamp(1, 5000);
        let mut files = Vec::new();
        self.collect_text_files(&self.root, "", &mut files, 0)?;
        files.sort();
        let mut hits = Vec::new();
        let mut total = 0usize;
        let mut files_scanned = 0usize;
        for rel in files {
            let path = self.root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            if text.len() > 4 * 1024 * 1024 {
                continue;
            }
            files_scanned += 1;
            for (line_idx, line) in text.lines().enumerate() {
                let matches = find_matches(line, query, case_sensitive);
                if matches.is_empty() {
                    continue;
                }
                let trimmed = line.trim();
                let trim_offset = line.len() - line.trim_start().len();
                for (start, end) in matches {
                    total += 1;
                    if hits.len() >= max_hits {
                        continue;
                    }
                    let col = line[..start].chars().count() as u32 + 1;
                    let col_end = line[..end].chars().count() as u32 + 1;
                    // 去掉行首缩进后，命中列也要同步左移
                    let indent_chars = line[..trim_offset].chars().count() as u32;
                    hits.push(SearchHit {
                        file: rel.clone(),
                        line: line_idx as u32 + 1,
                        col: col.saturating_sub(indent_chars),
                        col_end: col_end.saturating_sub(indent_chars),
                        text: trimmed.to_string(),
                    });
                }
            }
        }
        Ok(SearchResult {
            truncated: total > hits.len(),
            hits,
            files_scanned,
            total,
        })
    }

    /// 在所有文本文件中把字面量替换为 `replacement`。需要 Trusted。
    pub fn replace_text(
        &self,
        query: &str,
        replacement: &str,
        case_sensitive: bool,
    ) -> Result<ReplaceResult, WsError> {
        self.ensure_writable()?;
        if query.is_empty() {
            return Err(WsError::InvalidPath("替换内容不能为空".into()));
        }
        let mut files = Vec::new();
        self.collect_text_files(&self.root, "", &mut files, 0)?;
        files.sort();
        let mut files_changed = Vec::new();
        let mut replacements = 0usize;
        for rel in files {
            let rel_norm = normalize_rel(&rel);
            let path = self.resolve(&rel_norm)?;
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let (next, count) = replace_all_matches(&text, query, replacement, case_sensitive);
            if count == 0 || next == text {
                continue;
            }
            fs::write(&path, next)?;
            replacements += count;
            files_changed.push(rel_norm);
        }
        Ok(ReplaceResult {
            files_changed,
            replacements,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_and_replace_ascii_case_insensitive() {
        let hits = find_matches("Hello hello HELLO", "hello", false);
        assert_eq!(hits.len(), 3);
        assert_eq!(&"Hello hello HELLO"[hits[0].0..hits[0].1], "Hello");
        assert_eq!(&"Hello hello HELLO"[hits[2].0..hits[2].1], "HELLO");
        let only = find_matches("Hello hello HELLO", "hello", true);
        assert_eq!(only.len(), 1);
        let (out, n) = replace_all_matches("aXbXc", "x", "-", false);
        assert_eq!(out, "a-b-c");
        assert_eq!(n, 2);
    }

    #[test]
    fn unicode_matching_is_safe() {
        let text = "中文测试 English";
        let hits = find_matches(text, "中文", true);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, 0);
        let (out, n) = replace_all_matches(text, "测试", "检查", true);
        assert_eq!(out, "中文检查 English");
        assert_eq!(n, 1);
    }
}
