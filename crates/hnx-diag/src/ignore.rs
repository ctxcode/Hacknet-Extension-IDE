//! 诊断忽略规则：`.hnxignore`（随工程走）+ 本机附加规则（IDE 设置里填写的文本）。
//!
//! 语法（每行一条，`#` 开头为注释）：
//! - `HN101` 或 `code HN1*`：忽略匹配的诊断代码（支持 `*` / `?` 通配）。
//! - `path Nodes/draft.xml` 或 `Nodes/*.xml`：忽略该路径相关的诊断
//!   （不含 `/` 的模式同时匹配文件名；`dir/` 前缀匹配整个目录）。
//!
//! 匹配不区分大小写，与 Windows 路径习惯一致。

use crate::{DiagReport, Severity};
use hnx_model::Project;
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct IgnoreRules {
    code_patterns: Vec<String>,
    path_patterns: Vec<String>,
}

impl IgnoreRules {
    /// 解析一段规则文本（`.hnxignore` 文件或设置里的多行文本）。
    pub fn parse(text: &str) -> Self {
        let mut rules = Self::default();
        rules.extend_from_text(text);
        rules
    }

    pub fn extend_from_text(&mut self, text: &str) {
        for raw in text.lines() {
            self.add_line(raw);
        }
    }

    pub fn add_line(&mut self, raw: &str) {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            return;
        }
        let lower = line.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("code:") {
            self.push_code(&line[line.len() - rest.len()..]);
        } else if let Some(rest) = lower.strip_prefix("code ") {
            self.push_code(&line[line.len() - rest.len()..]);
        } else if let Some(rest) = lower.strip_prefix("path:") {
            self.push_path(&line[line.len() - rest.len()..]);
        } else if let Some(rest) = lower.strip_prefix("path ") {
            self.push_path(&line[line.len() - rest.len()..]);
        } else if let Some(rest) = lower.strip_prefix("file:") {
            self.push_path(&line[line.len() - rest.len()..]);
        } else if let Some(rest) = lower.strip_prefix("file ") {
            self.push_path(&line[line.len() - rest.len()..]);
        } else if looks_like_code(line) {
            self.push_code(line);
        } else {
            self.push_path(line);
        }
    }

    fn push_code(&mut self, pat: &str) {
        let pat = pat.trim().to_ascii_lowercase();
        if !pat.is_empty() {
            self.code_patterns.push(pat);
        }
    }

    fn push_path(&mut self, pat: &str) {
        let pat = pat.trim().replace('\\', "/").to_ascii_lowercase();
        let pat = pat.trim_start_matches("./").to_string();
        if !pat.is_empty() {
            self.path_patterns.push(pat);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.code_patterns.is_empty() && self.path_patterns.is_empty()
    }

    pub fn code_patterns(&self) -> &[String] {
        &self.code_patterns
    }

    pub fn path_patterns(&self) -> &[String] {
        &self.path_patterns
    }

    /// `rel_path` 为 `None` 表示工程级诊断（没有具体文件）。
    pub fn is_ignored(&self, code: &str, rel_path: Option<&str>) -> bool {
        let code_lower = code.to_ascii_lowercase();
        if self
            .code_patterns
            .iter()
            .any(|p| glob_match(p, &code_lower))
        {
            return true;
        }
        let Some(rel) = rel_path else {
            return false;
        };
        let rel = rel.replace('\\', "/").to_ascii_lowercase();
        let base = rel.rsplit('/').next().unwrap_or(rel.as_str());
        self.path_patterns.iter().any(|p| {
            if let Some(dir) = p.strip_suffix('/') {
                return rel.starts_with(&format!("{dir}/")) || rel == dir;
            }
            if p.contains('/') {
                glob_match(p, &rel)
            } else {
                glob_match(p, &rel) || glob_match(p, base)
            }
        })
    }

    /// 读取工程根目录下的 `.hnxignore`（不存在则忽略）。
    pub fn from_workspace(root: &Path) -> Self {
        match std::fs::read_to_string(root.join(".hnxignore")) {
            Ok(text) => Self::parse(&text),
            Err(_) => Self::default(),
        }
    }
}

fn looks_like_code(token: &str) -> bool {
    let bytes = token.as_bytes();
    match bytes.first() {
        Some(b) if b.is_ascii_alphabetic() => {}
        _ => return false,
    }
    bytes.iter().all(|b| {
        b.is_ascii_alphanumeric() || matches!(*b, b'*' | b'?' | b'_' | b'-')
    })
}

/// 简单通配：`*` 匹配任意序列（跨 `/`），`?` 匹配单个字符。
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (None::<usize>, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            pi += 1;
            mark = ti;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// 与 `analyze` 相同，但按 `.hnxignore` + `extra_rules` 过滤结果。
pub fn analyze_with_ignore(project: &Project, extra_rules: &str) -> DiagReport {
    let mut report = crate::analyze(project);
    let mut rules = IgnoreRules::from_workspace(&project.root);
    rules.extend_from_text(extra_rules);
    if !rules.is_empty() {
        report.apply_ignore(&rules, project);
    }
    report
}

impl DiagReport {
    pub fn recount(&mut self) {
        self.summary = crate::DiagSummary {
            errors: self
                .diagnostics
                .iter()
                .filter(|d| d.severity == Severity::Error)
                .count(),
            warnings: self
                .diagnostics
                .iter()
                .filter(|d| d.severity == Severity::Warning)
                .count(),
            infos: self
                .diagnostics
                .iter()
                .filter(|d| d.severity == Severity::Info)
                .count(),
            hints: self
                .diagnostics
                .iter()
                .filter(|d| d.severity == Severity::Hint)
                .count(),
        };
    }

    /// 移除被忽略规则命中的诊断、累加 `ignored` 并重算汇总。
    pub fn apply_ignore(&mut self, rules: &IgnoreRules, project: &Project) {
        let mut kept = Vec::with_capacity(self.diagnostics.len());
        for d in self.diagnostics.drain(..) {
            let rel = project.doc_opt(d.primary.file).map(|doc| doc.rel_path.as_str());
            if rules.is_ignored(&d.code, rel) {
                self.ignored += 1;
            } else {
                kept.push(d);
            }
        }
        self.diagnostics = kept;
        self.recount();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_codes_paths_and_comments() {
        let rules = IgnoreRules::parse(
            "# 注释\n\nHN101\ncode HN2*\npath Nodes/*.xml\nNodes/mission.generated.xml\nfile:ExtensionInfo.xml\n",
        );
        assert_eq!(rules.code_patterns(), &["hn101", "hn2*"]);
        assert_eq!(
            rules.path_patterns(),
            &["nodes/*.xml", "nodes/mission.generated.xml", "extensioninfo.xml"]
        );
        assert!(rules.is_ignored("HN101", Some("ExtensionInfo.xml")));
        assert!(rules.is_ignored("HN234", Some("Nodes/a.xml")));
        assert!(rules.is_ignored("HN043", Some("Nodes/a.xml")));
        assert!(rules.is_ignored("HN043", Some("ExtensionInfo.xml")));
        assert!(!rules.is_ignored("HN043", Some("Missions/m.xml")));
        // 工程级诊断只按代码规则匹配，不会被 `path *` 误伤。
        let star_path = IgnoreRules::parse("path *");
        assert!(!star_path.is_ignored("HN001", None));
        assert!(star_path.is_ignored("HN001", Some("Nodes/a.xml")));
    }

    #[test]
    fn glob_matches_with_wildcards() {
        assert!(glob_match("hn1*", "hn101"));
        assert!(glob_match("nodes/*.xml", "nodes/a.xml"));
        assert!(glob_match("nodes/*", "nodes/sub/a.xml"));
        assert!(glob_match("a?c", "abc"));
        assert!(!glob_match("a?c", "ac"));
        assert!(!glob_match("hn1", "hn101"));
        assert!(glob_match("", ""));
        assert!(glob_match("*", ""));
    }
}
