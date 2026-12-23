//! 重命名 / 移动文件或目录时自动重写工程内的路径引用。
//!
//! 只改写 XML 中"像路径"的值（精确等于旧相对路径、目录前缀、或路径类属性里的文件名），
//! 避免误伤同名文本；改写后的剩余文本提及单独返回给界面提示。

use crate::{normalize_rel, RefHit, WsError, Workspace};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RefRewrite {
    pub file: String,
    pub line: u32,
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RenameResult {
    /// 移动后的新相对路径。
    pub moved_to: String,
    /// 已自动重写的引用。
    pub rewritten: Vec<RefRewrite>,
    /// 自动改写后仍在纯文本里提到的旧名称（注释等，需人工确认）。
    pub remaining_refs: Vec<RefHit>,
}

fn dirname(rel: &str) -> &str {
    match rel.rfind('/') {
        Some(i) => &rel[..i],
        None => "",
    }
}

fn basename(rel: &str) -> &str {
    rel.rsplit('/').next().unwrap_or(rel)
}

fn is_path_attr(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "missionfilepath"
            | "filepath"
            | "filename"
            | "destfilename"
            | "sourcefilename"
            | "targetfilename"
            | "sourcefilepath"
            | "destfilepath"
    )
}

fn is_path_leaf_tag(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "startingmission" | "startingactions"
    )
}

struct PathRewriteContext {
    old_path: String,
    new_path: String,
    /// 目录重命名时的前缀映射 `old_path/` → `new_path/`。
    dir_prefix: Option<(String, String)>,
    old_base: String,
    new_base: String,
    /// 仅对路径类属性/元素允许裸文件名改写。
    allow_bare: bool,
}

impl PathRewriteContext {
    fn map_value(&self, raw: &str, pathish: bool) -> Option<String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        let slash = trimmed.replace('\\', "/");
        let compare = slash.strip_prefix("./").unwrap_or(&slash);
        if compare.eq_ignore_ascii_case(&self.old_path) {
            return Some(self.new_path.clone());
        }
        if let Some((old_prefix, new_prefix)) = &self.dir_prefix {
            if compare.len() > old_prefix.len()
                && compare[..old_prefix.len()].eq_ignore_ascii_case(old_prefix)
            {
                let rest = &compare[old_prefix.len()..];
                return Some(format!("{new_prefix}{rest}"));
            }
        }
        if pathish
            && self.allow_bare
            && !self.old_base.is_empty()
            && !compare.contains('/')
            && compare.eq_ignore_ascii_case(&self.old_base)
        {
            return Some(self.new_base.clone());
        }
        None
    }
}

fn line_of(text: &str, byte: usize) -> u32 {
    text[..byte.min(text.len())].matches('\n').count() as u32 + 1
}

/// 对一个 XML 文件应用路径引用改写，返回 (新文本, 改写列表)。
fn rewrite_xml_file(
    rel: &str,
    text: &str,
    ctx: &PathRewriteContext,
) -> (String, Vec<RefRewrite>) {
    let cst = hnx_xml::parse(text);
    let mut edits: Vec<(u32, u32, String, String)> = Vec::new(); // start, end, replacement, from
    for el in &cst.elements {
        for a in &el.attrs {
            let Some(range) = a.value_range else { continue };
            let raw = &text[range.start as usize..range.end as usize];
            let pathish = is_path_attr(&a.name);
            if let Some(next) = ctx.map_value(raw, pathish) {
                if next != raw {
                    edits.push((range.start, range.end, next, raw.to_string()));
                }
            }
        }
        // 叶子元素文本：如 <StartingMission>Missions/Mission-Start.xml</StartingMission>
        if el.children.is_empty() && !el.self_closing {
            let inner = el.inner(text);
            let trimmed = inner.trim();
            if !trimmed.is_empty() {
                let pathish = is_path_leaf_tag(&el.name);
                if let Some(next) = ctx.map_value(trimmed, pathish) {
                    if next != trimmed {
                        let lead = inner.len() - inner.trim_start().len();
                        let start = el.open_end + lead as u32;
                        let end = start + trimmed.len() as u32;
                        edits.push((start, end, next, trimmed.to_string()));
                    }
                }
            }
        }
    }
    if edits.is_empty() {
        return (text.to_string(), Vec::new());
    }
    // 按位置倒序应用，保持偏移有效。
    edits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    let mut out = text.to_string();
    let mut rewrites = Vec::new();
    for (start, end, next, from) in edits {
        let line = line_of(&out, start as usize);
        out.replace_range(start as usize..end as usize, &next);
        rewrites.push(RefRewrite {
            file: rel.to_string(),
            line,
            from,
            to: next,
        });
    }
    rewrites.reverse();
    (out, rewrites)
}

/// 移动后扫描文本文件，统计仍然字面提到的旧路径（如注释/文档）。
fn remaining_text_refs(self_root: &Path, needle: &str, self_rel: Option<&str>) -> Vec<RefHit> {
    let mut out = Vec::new();
    if needle.is_empty() {
        return out;
    }
    fn walk(
        dir: &Path,
        rel: &str,
        needle: &str,
        self_rel: Option<&str>,
        out: &mut Vec<RefHit>,
        depth: usize,
    ) {
        if depth > 8 {
            return;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let path = e.path();
            let child_rel = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            if path.is_dir() {
                if matches!(
                    name.to_ascii_lowercase().as_str(),
                    ".git" | ".hnx" | "target" | "node_modules" | "_audit" | "snapshots" | "dist"
                ) {
                    continue;
                }
                walk(&path, &child_rel, needle, self_rel, out, depth + 1);
            } else {
                let ext = path
                    .extension()
                    .map(|e| e.to_string_lossy().to_ascii_lowercase())
                    .unwrap_or_default();
                if !matches!(ext.as_str(), "xml" | "txt" | "md" | "json" | "hs" | "html" | "css" | "js")
                {
                    continue;
                }
                if self_rel == Some(child_rel.as_str()) {
                    continue;
                }
                let Ok(text) = fs::read_to_string(&path) else {
                    continue;
                };
                let Some((idx, _)) = find_literal(&text, needle) else {
                    continue;
                };
                let before = &text[..idx];
                let line = before.matches('\n').count() as u32 + 1;
                let col = before
                    .rsplit('\n')
                    .next()
                    .map(|s| s.chars().count())
                    .unwrap_or(0) as u32
                    + 1;
                out.push(RefHit {
                    file: child_rel,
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
        }
    }
    walk(self_root, "", needle, self_rel, &mut out, 0);
    out
}

fn find_literal(text: &str, needle: &str) -> Option<(usize, usize)> {
    let lower = text.to_lowercase();
    let needle_lower = needle.to_lowercase();
    // 非 ASCII 小写化可能改变字节长度；这里中文/英文路径通常长度一致。
    if let Some(idx) = lower.find(&needle_lower) {
        if text.is_char_boundary(idx) {
            return Some((idx, idx + needle.len()));
        }
    }
    find_literal_unicode(text, &needle.chars().collect::<Vec<_>>())
}

fn find_literal_unicode(text: &str, needle: &[char]) -> Option<(usize, usize)> {
    if needle.is_empty() {
        return None;
    }
    for (byte, _) in text.char_indices() {
        let mut it = text[byte..].char_indices();
        let mut matched = 0usize;
        let mut end = byte;
        while matched < needle.len() {
            let Some((off, ch)) = it.next() else { break };
            if !ch.eq_ignore_ascii_case(&needle[matched]) {
                break;
            }
            matched += 1;
            end = byte + off + ch.len_utf8();
        }
        if matched == needle.len() {
            return Some((byte, end));
        }
    }
    None
}

/// 符号重命名结果的单文件全文。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEdit {
    pub file: String,
    pub text: String,
}

/// 一处符号替换。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SymbolEdit {
    pub file: String,
    pub line: u32,
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SymbolRenameResult {
    /// node_id | mission_id | flag
    pub kind: String,
    pub old: String,
    pub new: String,
    /// 改动后的文件全文（前端据此更新已打开的标签页 / 写回磁盘）。
    pub files: Vec<FileEdit>,
    pub changes: Vec<SymbolEdit>,
    /// 自动改写后仍在纯文本里出现的旧名字（注释/文档，需人工确认）。
    pub remaining_refs: Vec<RefHit>,
}

fn is_node_ref_attr(elem_name: &str, attr: &str, elem_type: &str) -> bool {
    // goal@target 在 type=hasflag 时是 flag 名，不是节点引用。
    if elem_name.eq_ignore_ascii_case("goal") && elem_type.eq_ignore_ascii_case("hasflag") {
        return false;
    }
    matches!(
        attr,
        "target" | "TargetComp" | "DelayHost" | "comp" | "Computer" | "SourceComp" | "Source" | "Owner" | "Target"
    )
}

/// 在逗号分隔列表里把等于 `old` 的项换成 `new`（保留其余空白与分隔符）。
fn replace_in_comma_list(raw: &str, old: &str, new: &str) -> Option<String> {
    let mut changed = false;
    let parts: Vec<&str> = raw.split(',').collect();
    let replaced: Vec<String> = parts
        .iter()
        .map(|piece| {
            let trim = piece.trim();
            if trim == old {
                changed = true;
                let lead = piece.len() - piece.trim_start().len();
                let trail = piece.len() - piece.trim_end().len();
                format!("{}{}{}", &piece[..lead], new, &piece[piece.len() - trail..])
            } else {
                piece.to_string()
            }
        })
        .collect();
    changed.then(|| replaced.join(","))
}

fn line_of_byte(text: &str, byte: usize) -> u32 {
    text[..byte.min(text.len())].matches('\n').count() as u32 + 1
}

/// 对单个文件做符号级替换，返回新的全文与替换记录。
fn rewrite_symbol_file(
    rel: &str,
    text: &str,
    kind: &str,
    old: &str,
    new: &str,
) -> (String, Vec<SymbolEdit>) {
    let cst = hnx_xml::parse(text);
    let mut edits: Vec<(u32, u32, String, String)> = Vec::new();
    let mut push = |start: u32, end: u32, old_val: &str, new_val: &str| {
        edits.push((start, end, new_val.to_string(), old_val.to_string()));
    };

    for el in &cst.elements {
        let elem_type = el.attr_value("type", text).unwrap_or_default();
        match kind {
            "node_id" => {
                if el.name.eq_ignore_ascii_case("Computer") {
                    if let Some(a) = el.attr("id") {
                        if a.raw_value(text).trim() == old {
                            if let Some(r) = a.value_range {
                                if a.raw_value(text).trim() != new {
                                    push(r.start, r.end, old, new);
                                }
                            }
                        }
                    }
                }
                for a in &el.attrs {
                    if !is_node_ref_attr(&el.name, &a.name, &elem_type) {
                        continue;
                    }
                    if a.raw_value(text).trim() == old {
                        if let Some(r) = a.value_range {
                            push(r.start, r.end, old, new);
                        }
                    }
                }
                // ExtensionInfo 的 <StartingVisibleNodes>id1,id2</StartingVisibleNodes>
                if el.children.is_empty()
                    && !el.self_closing
                    && el.name.eq_ignore_ascii_case("StartingVisibleNodes")
                {
                    let inner = el.inner(text);
                    if let Some(next) = replace_in_comma_list(inner, old, new) {
                        if next != inner {
                            push(el.open_end, el.open_end + inner.len() as u32, inner, &next);
                        }
                    }
                }
            }
            "flag" => {
                // goal type=hasflag 的 flag 名写在 target 属性里
                if el.name.eq_ignore_ascii_case("goal")
                    && elem_type.eq_ignore_ascii_case("hasflag")
                {
                    if let Some(a) = el.attr("target") {
                        if a.raw_value(text).trim() == old {
                            if let Some(r) = a.value_range {
                                push(r.start, r.end, old, new);
                            }
                        }
                    }
                }
                for a in &el.attrs {
                    match a.name.as_str() {
                        // RunFunction FunctionName="addFlags:x,y" / "removeFlags:x"
                        "FunctionName" => {
                            let raw = a.raw_value(text);
                            for prefix in ["addFlags:", "removeFlags:"] {
                                if let Some(rest) = raw.strip_prefix(prefix) {
                                    if let Some(next_rest) = replace_in_comma_list(rest, old, new) {
                                        let full = format!("{prefix}{next_rest}");
                                        if let Some(r) = a.value_range {
                                            push(r.start, r.end, raw, &full);
                                        }
                                    }
                                }
                            }
                        }
                        // HasFlags / OnConnect 的 requiredFlags="a,b"
                        "requiredFlags" => {
                            let raw = a.raw_value(text);
                            if let Some(next) = replace_in_comma_list(raw, old, new) {
                                if let Some(r) = a.value_range {
                                    push(r.start, r.end, raw, &next);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                // missionStart / missionEnd 文本里的 addFlags: / removeFlags:
                if el.children.is_empty()
                    && !el.self_closing
                    && matches!(el.name.as_str(), "missionStart" | "missionEnd")
                {
                    let inner = el.inner(text);
                    let mut replaced = inner.to_string();
                    let mut changed = false;
                    for prefix in ["addFlags:", "removeFlags:"] {
                        let needle = format!("{prefix}{old}");
                        if replaced.contains(&needle) {
                            replaced = replaced.replace(&needle, &format!("{prefix}{new}"));
                            changed = true;
                        }
                    }
                    if changed && replaced != inner {
                        push(el.open_end, el.open_end + inner.len() as u32, inner, &replaced);
                    }
                }
            }
            "mission_id" => {
                if el.name.eq_ignore_ascii_case("mission") {
                    if let Some(a) = el.attr("id") {
                        if a.raw_value(text).trim() == old {
                            if let Some(r) = a.value_range {
                                push(r.start, r.end, old, new);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    if edits.is_empty() {
        return (text.to_string(), Vec::new());
    }
    edits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    let mut out = text.to_string();
    let mut changes = Vec::new();
    let mut last_start = u32::MAX;
    for (start, end, next, from) in edits {
        if start == last_start {
            continue;
        }
        last_start = start;
        let line = line_of_byte(&out, start as usize);
        out.replace_range(start as usize..end as usize, &next);
        changes.push(SymbolEdit {
            file: rel.to_string(),
            line,
            from,
            to: next,
        });
    }
    changes.reverse();
    (out, changes)
}

impl Workspace {
    /// 符号级重命名：
    /// - `node_id`：节点 `idName` 及所有引用它的 target / TargetComp / DelayHost / comp 等；
    /// - `mission_id`：任务的 `id` 属性；
    /// - `flag`：`addFlags:` / `removeFlags:` / `requiredFlags` / `hasflag` 目标。
    pub fn rename_symbol(
        &self,
        kind: &str,
        old: &str,
        new: &str,
        overlay: &BTreeMap<String, String>,
    ) -> Result<SymbolRenameResult, WsError> {
        self.ensure_writable()?;
        let old = old.trim();
        let new = new.trim();
        if old.is_empty() || new.is_empty() {
            return Err(WsError::InvalidPath("旧名和新名都不能为空".into()));
        }
        if old == new {
            return Err(WsError::InvalidPath("旧名与新名相同".into()));
        }
        if !matches!(kind, "node_id" | "mission_id" | "flag") {
            return Err(WsError::InvalidPath(format!("未知的符号类型：{kind}")));
        }
        if kind != "flag" && !new.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.') {
            return Err(WsError::InvalidPath(
                "节点/任务 id 只能包含字母、数字、下划线、连字符和点".into(),
            ));
        }

        let mut files = Vec::new();
        let mut all_changes: Vec<SymbolEdit> = Vec::new();
        let mut candidates: Vec<String> = Vec::new();
        self.collect_text_files(&self.root, "", &mut candidates, 0)?;
        for rel in overlay.keys() {
            if !candidates.iter().any(|c| c == rel) {
                candidates.push(rel.clone());
            }
        }
        candidates.sort();
        candidates.dedup();

        for rel in &candidates {
            if !rel.to_ascii_lowercase().ends_with(".xml") {
                continue;
            }
            let text = match overlay.get(rel) {
                Some(t) => t.clone(),
                None => match fs::read_to_string(self.root.join(rel)) {
                    Ok(t) => t,
                    Err(_) => continue,
                },
            };
            let (next, changes) = rewrite_symbol_file(rel, &text, kind, old, new);
            if changes.is_empty() || next == text {
                continue;
            }
            // 写回磁盘（同时把新全文返回给前端以刷新未保存缓冲区）。
            fs::write(self.root.join(rel), &next)?;
            files.push(FileEdit {
                file: rel.clone(),
                text: next,
            });
            all_changes.extend(changes);
        }

        let remaining_refs = remaining_text_refs(&self.root, old, None);
        Ok(SymbolRenameResult {
            kind: kind.to_string(),
            old: old.to_string(),
            new: new.to_string(),
            files,
            changes: all_changes,
            remaining_refs,
        })
    }
}

impl Workspace {
    /// 重命名/移动，并自动改写 XML 中的路径引用。
    pub fn rename_path_with_refs(&self, from: &str, to: &str) -> Result<RenameResult, WsError> {
        self.ensure_writable()?;
        let from_rel = normalize_rel(from);
        let to_rel = normalize_rel(to);
        let from_path = self.resolve(&from_rel)?;
        if !from_path.exists() {
            return Err(WsError::NotFound(from.to_string()));
        }
        let to_path = self.resolve(&to_rel)?;
        if to_path.exists() {
            return Err(WsError::InvalidPath(format!("{to} 已存在")));
        }
        if from_path.is_dir() && to_path.starts_with(&from_path) {
            return Err(WsError::InvalidPath("不能把目录移动到自身内部".into()));
        }
        let is_dir = from_path.is_dir();
        let old_base = basename(&from_rel).to_string();
        let new_base = basename(&to_rel).to_string();
        let old_parent = dirname(&from_rel).to_string();
        let new_parent = dirname(&to_rel).to_string();
        if let Some(parent) = to_path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::rename(&from_path, &to_path)?;

        let ctx = PathRewriteContext {
            old_path: from_rel.clone(),
            new_path: to_rel.clone(),
            dir_prefix: if is_dir {
                Some((format!("{from_rel}/"), format!("{to_rel}/")))
            } else {
                None
            },
            old_base: old_base.clone(),
            new_base: new_base.clone(),
            allow_bare: !is_dir,
        };

        // 扫描工程内 XML 文件并应用引用改写（被移动文件本身若改名不处理内部？一并扫描无妨）
        let mut files = Vec::new();
        self.collect_text_files(&self.root, "", &mut files, 0)?;
        files.sort();
        let mut rewritten = Vec::new();
        let mut paths_to_write: BTreeMap<String, String> = BTreeMap::new();
        for rel in &files {
            if !rel.to_ascii_lowercase().ends_with(".xml") {
                continue;
            }
            if !is_dir && rel == &to_rel {
                continue;
            }
            let path = self.resolve(rel)?;
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let (next, edits) = rewrite_xml_file(rel, &text, &ctx);
            if !edits.is_empty() && next != text {
                paths_to_write.insert(rel.clone(), next);
                rewritten.extend(edits);
            }
        }
        for (rel, text) in paths_to_write {
            let path = self.resolve(&rel)?;
            fs::write(&path, text)?;
        }

        // 自动改写后仍字面提到的旧名字（注释/纯文本）。
        let needle = if is_dir {
            format!("{from_rel}/")
        } else if old_base.eq_ignore_ascii_case(&new_base) {
            if old_parent != new_parent {
                from_rel.clone()
            } else {
                String::new()
            }
        } else {
            old_base.clone()
        };
        let remaining_refs = remaining_text_refs(
            &self.root,
            &needle,
            if is_dir { None } else { Some(to_rel.as_str()) },
        );

        Ok(RenameResult {
            moved_to: to_rel,
            rewritten,
            remaining_refs,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(p, text).unwrap();
    }

    #[test]
    fn rename_file_rewrites_path_references() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "ExtensionInfo.xml", "<HacknetExtension><StartingMission>Missions/Start.xml</StartingMission></HacknetExtension>");
        write(root, "Actions/A.xml", r#"<ConditionalActions><Instantly><AddMissionToHubServer MissionFilepath="Missions/Start.xml" /></Instantly></ConditionalActions>"#);
        write(root, "Missions/Start.xml", "<mission id=\"m\"><body>Missions/Start.xml</body></mission>");
        write(root, "Docs/readme.md", "see Missions/Start.xml for details");
        let ws = Workspace::open(root).unwrap().with_trust(hnx_git::TrustLevel::Trusted);
        let res = ws.rename_path_with_refs("Missions/Start.xml", "Missions/Begin.xml").unwrap();
        assert_eq!(res.moved_to, "Missions/Begin.xml");
        assert_eq!(res.rewritten.len(), 2, "{:?}", res.rewritten);
        let info = fs::read_to_string(root.join("ExtensionInfo.xml")).unwrap();
        assert!(info.contains("<StartingMission>Missions/Begin.xml</StartingMission>"));
        let actions = fs::read_to_string(root.join("Actions/A.xml")).unwrap();
        assert!(actions.contains("MissionFilepath=\"Missions/Begin.xml\""));
        // 非路径类文本不自动改，作为剩余提及提示
        assert!(res.remaining_refs.iter().any(|r| r.file == "Docs/readme.md"));
        assert!(root.join("Missions/Begin.xml").is_file());
    }

    #[test]
    fn rename_directory_rewrites_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "ExtensionInfo.xml", "<HacknetExtension><StartingMission>Missions/Start.xml</StartingMission><StartingActions>Actions/A.xml</StartingActions></HacknetExtension>");
        write(root, "Missions/Start.xml", "<mission id=\"m\" />");
        write(root, "Actions/A.xml", "<ConditionalActions />");
        let ws = Workspace::open(root).unwrap().with_trust(hnx_git::TrustLevel::Trusted);
        let res = ws.rename_path_with_refs("Missions", "Quests").unwrap();
        assert_eq!(res.moved_to, "Quests");
        let info = fs::read_to_string(root.join("ExtensionInfo.xml")).unwrap();
        assert!(info.contains("<StartingMission>Quests/Start.xml</StartingMission>"));
        assert!(info.contains("<StartingActions>Actions/A.xml</StartingActions>"));
        assert!(root.join("Quests/Start.xml").is_file());
    }

    #[test]
    fn move_file_updates_parent_path_but_not_siblings() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "ExtensionInfo.xml", "<HacknetExtension><StartingMission>Missions/Start.xml</StartingMission></HacknetExtension>");
        write(root, "Actions/A.xml", r#"<ConditionalActions><Instantly><AddMissionToHubServer MissionFilepath="Missions/Other.xml" /></Instantly></ConditionalActions>"#);
        write(root, "Missions/Start.xml", "<mission id=\"m\" />");
        write(root, "Missions/Other.xml", "<mission id=\"o\" />");
        let ws = Workspace::open(root).unwrap().with_trust(hnx_git::TrustLevel::Trusted);
        ws.rename_path_with_refs("Missions/Start.xml", "Missions/Sub/Start.xml").unwrap();
        let info = fs::read_to_string(root.join("ExtensionInfo.xml")).unwrap();
        assert!(info.contains("Missions/Sub/Start.xml"));
        let actions = fs::read_to_string(root.join("Actions/A.xml")).unwrap();
        assert!(actions.contains("Missions/Other.xml"));
    }

    #[test]
    fn rename_node_id_rewrites_all_reference_forms() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            root,
            "ExtensionInfo.xml",
            r#"<HacknetExtension><StartingVisibleNodes>nodeA,nodeB</StartingVisibleNodes></HacknetExtension>"#,
        );
        write(root, "Nodes/A.xml", r#"<Computer id="nodeA"><link target="nodeB" /></Computer>"#);
        write(root, "Nodes/B.xml", r#"<Computer id="nodeB" />"#);
        write(
            root,
            "Actions/Act.xml",
            r#"<ConditionalActions><OnConnect TargetComp="nodeA" /><Instantly><AddAsset TargetComp="nodeA" FileName="x" /></Instantly></ConditionalActions>"#,
        );
        write(
            root,
            "Missions/M.xml",
            r#"<mission id="m"><goals><goal type="getadmin" target="nodeA" /><goal type="hasflag" target="nodeA" /></goals><nextMission>NONE</nextMission></mission>"#,
        );
        let ws = Workspace::open(root)
            .unwrap()
            .with_trust(hnx_git::TrustLevel::Trusted);
        let res = ws
            .rename_symbol("node_id", "nodeA", "nodeX", &BTreeMap::new())
            .unwrap();
        assert_eq!(res.files.len(), 4, "{:?}", res.files);
        let info = fs::read_to_string(root.join("ExtensionInfo.xml")).unwrap();
        assert!(info.contains("nodeX,nodeB"));
        let actions = fs::read_to_string(root.join("Actions/Act.xml")).unwrap();
        assert_eq!(actions.matches("nodeX").count(), 2);
        let mission = fs::read_to_string(root.join("Missions/M.xml")).unwrap();
        // getadmin 的 target 被改；hasflag 的 target 是 flag 名，不应被改
        assert!(mission.contains(r#"<goal type="getadmin" target="nodeX" />"#));
        assert!(mission.contains(r#"<goal type="hasflag" target="nodeA" />"#));
        let extra = fs::read_to_string(root.join("Nodes/A.xml")).unwrap();
        assert!(extra.contains(r#"id="nodeX""#));
        assert!(extra.contains(r#"target="nodeB""#));
    }

    #[test]
    fn rename_flag_rewrites_writer_and_reader() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "ExtensionInfo.xml", r#"<HacknetExtension><Name>F</Name></HacknetExtension>"#);
        write(
            root,
            "Actions/Act.xml",
            r#"<ConditionalActions><HasFlags requiredFlags="flag_a,flag_b"><Actions><RunFunction FunctionName="addFlags:flag_a" /></Actions></HasFlags></ConditionalActions>"#,
        );
        write(
            root,
            "Missions/M.xml",
            r#"<mission id="m"><goals /><missionEnd val="1">addFlags:flag_a</missionEnd><nextMission>NONE</nextMission></mission>"#,
        );
        let ws = Workspace::open(root)
            .unwrap()
            .with_trust(hnx_git::TrustLevel::Trusted);
        let res = ws
            .rename_symbol("flag", "flag_a", "flag_z", &BTreeMap::new())
            .unwrap();
        assert_eq!(res.files.len(), 2, "{:?}", res.files);
        let actions = fs::read_to_string(root.join("Actions/Act.xml")).unwrap();
        assert!(actions.contains(r#"requiredFlags="flag_z,flag_b""#));
        assert!(actions.contains(r#"addFlags:flag_z"#));
        let mission = fs::read_to_string(root.join("Missions/M.xml")).unwrap();
        assert!(mission.contains("addFlags:flag_z"));
    }
}
