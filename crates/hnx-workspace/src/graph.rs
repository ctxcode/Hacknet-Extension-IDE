//! 条件动作节点图：把 `Actions/*.xml` 的条件→动作链、flag 读写与文件引用画成可点击的图。
//!
//! 数据全部来自既有的 `ActionModel`（当前缓冲区）与 `Project::flag_usage()`（全工程），
//! 不引入新的解析规则，因此与诊断（HN flag 检查）、补全保持一致。

use crate::actions::{build_model_with, ActionAttr, ActionItem, ActionModel, ConditionItem};
use crate::{normalize_rel, RefHit, WsError, Workspace};
use hnx_model::Project;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphFileRef {
    /// `actions` | `script` | `mission`
    pub kind: String,
    /// 文件里写的原样路径
    pub path: String,
    /// 在工程里是否真实存在
    pub exists: bool,
    /// 大小写不敏感解析到的实际相对路径（存在时给出）
    pub resolved: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphNode {
    pub id: String,
    /// `condition` | `action`
    pub kind: String,
    pub tag: String,
    /// 属性摘要（不含 Delay / DelayHost），用于卡片副标题
    pub detail: String,
    /// 1 起始行号
    pub line: u32,
    /// 0 起始 UTF-16 列号
    pub col: u32,
    pub known: bool,
    pub delay: Option<String>,
    pub flags_added: Vec<String>,
    pub flags_removed: Vec<String>,
    pub flags_required: Vec<String>,
    pub file_refs: Vec<GraphFileRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphEdge {
    pub from: String,
    pub to: String,
    /// `sequence`（同条件内顺序）| `flag`（设置 flag → 读取）| `flag_remove`（移除 flag → 读取）
    pub kind: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlagFlow {
    pub flag: String,
    /// 本文件内写入该 flag 的动作节点 id
    pub setters: Vec<String>,
    /// 本文件内移除该 flag 的动作节点 id
    pub removers: Vec<String>,
    /// 本文件内要求该 flag 的条件节点 id
    pub readers: Vec<String>,
    /// 工程内其它文件写入该 flag 的位置
    pub external_setters: Vec<RefHit>,
    /// 条件读取了它，但本文件与其它文件都找不到写入点
    pub never_set: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionGraph {
    pub file: String,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub flags: Vec<FlagFlow>,
    pub notes: Vec<String>,
}

fn attr_present<'a>(attrs: &'a [ActionAttr], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(name) && a.present)
        .map(|a| a.value.as_str())
}

/// 按逗号拆分 flag 列表（去空白、去空项、去重保序）。
fn split_flags(value: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for f in value.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let owned = f.to_string();
        if !out.contains(&owned) {
            out.push(owned);
        }
    }
    out
}

fn strip_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    if text.len() >= prefix.len() && text[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(&text[prefix.len()..])
    } else {
        None
    }
}

/// 条件读取的 flag：`HasFlags` / `OnConnect` 的 requiredFlags，以及模组常见的 flags/flag。
fn condition_required_flags(cond: &ConditionItem) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for attr in &cond.attrs {
        if !attr.present {
            continue;
        }
        let lower = attr.name.to_ascii_lowercase();
        if matches!(lower.as_str(), "requiredflags" | "flags" | "flag" | "requiredflag") {
            for f in split_flags(&attr.value) {
                if !out.contains(&f) {
                    out.push(f);
                }
            }
        }
    }
    out
}

fn detail_of(attrs: &[ActionAttr]) -> String {
    let parts: Vec<String> = attrs
        .iter()
        .filter(|a| a.present && !a.value.is_empty())
        .filter(|a| !matches!(a.name.as_str(), "Delay" | "DelayHost"))
        .map(|a| format!("{}={}", a.name, a.value))
        .collect();
    let joined = parts.join("  ");
    if joined.chars().count() > 140 {
        format!("{}…", joined.chars().take(139).collect::<String>())
    } else {
        joined
    }
}

struct ActionUsage {
    added: Vec<String>,
    removed: Vec<String>,
    file_refs: Vec<(String, String)>,
}

fn action_usage(act: &ActionItem) -> ActionUsage {
    let mut added: Vec<String> = Vec::new();
    let mut removed: Vec<String> = Vec::new();
    let mut file_refs: Vec<(String, String)> = Vec::new();
    let push = |list: &mut Vec<String>, flags: Vec<String>| {
        for f in flags {
            if !list.contains(&f) {
                list.push(f);
            }
        }
    };
    let mut file_ref = |attrs: &[ActionAttr], attr: &str, kind: &str| {
        if let Some(path) = attr_present(attrs, attr) {
            let p = path.trim();
            if !p.is_empty() {
                file_refs.push((kind.to_string(), p.to_string()));
            }
        }
    };
    match act.tag.as_str() {
        "RunFunction" => {
            if let Some(func) = attr_present(&act.attrs, "FunctionName") {
                let f = func.trim();
                if let Some(rest) = strip_prefix_ci(f, "addFlags:") {
                    push(&mut added, split_flags(rest));
                } else if let Some(rest) = strip_prefix_ci(f, "removeFlags:") {
                    push(&mut removed, split_flags(rest));
                } else if let Some(rest) = strip_prefix_ci(f, "loadConditionalActions:") {
                    let p = rest.trim();
                    if !p.is_empty() {
                        file_refs.push(("actions".into(), p.into()));
                    }
                }
            }
        }
        "AddConditionalActions" => file_ref(&act.attrs, "Filepath", "actions"),
        "LaunchHackScript" => file_ref(&act.attrs, "Filepath", "script"),
        "LoadMission" => file_ref(&act.attrs, "MissionName", "mission"),
        "AddMissionToHubServer" | "RemoveMissionFromHubServer" | "AddThreadToMissionBoard" => {
            file_ref(&act.attrs, "MissionFilepath", "mission")
        }
        // 模组常见的显式 flag 动作（如 Stuxnet/0DTK 的 AddFlags / RemoveFlags）。
        tag if tag.eq_ignore_ascii_case("AddFlags") || tag.eq_ignore_ascii_case("AddFlag") => {
            for name in ["flags", "requiredFlags", "flag"] {
                if let Some(v) = attr_present(&act.attrs, name) {
                    push(&mut added, split_flags(v));
                }
            }
        }
        tag if tag.eq_ignore_ascii_case("RemoveFlags") || tag.eq_ignore_ascii_case("RemoveFlag") => {
            for name in ["flags", "requiredFlags", "flag"] {
                if let Some(v) = attr_present(&act.attrs, name) {
                    push(&mut removed, split_flags(v));
                }
            }
        }
        _ => {}
    }
    ActionUsage {
        added,
        removed,
        file_refs,
    }
}

/// 大小写不敏感地在工程内解析相对路径，返回真实的相对路径。
fn resolve_case_insensitive(root: &Path, rel: &str) -> Option<String> {
    let norm = normalize_rel(rel);
    if norm.is_empty() {
        return None;
    }
    let parts: Vec<&str> = norm.split('/').filter(|s| !s.is_empty()).collect();
    let mut cur = root.to_path_buf();
    let mut out: Vec<String> = Vec::new();
    for part in parts {
        let exact = cur.join(part);
        if exact.exists() {
            cur = exact;
            out.push(part.to_string());
            continue;
        }
        let entries = std::fs::read_dir(&cur).ok()?;
        let mut hit: Option<String> = None;
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.eq_ignore_ascii_case(part) {
                hit = Some(name);
                break;
            }
        }
        let hit = hit?;
        cur = cur.join(&hit);
        out.push(hit);
    }
    if cur.exists() {
        Some(out.join("/"))
    } else {
        None
    }
}

fn resolve_file_ref(project: Option<&Project>, root: &Path, raw: &str, kind: &str) -> GraphFileRef {
    let norm = normalize_rel(raw.trim());
    let resolved = if let Some(doc) = project.and_then(|p| {
        p.docs
            .iter()
            .find(|d| d.rel_path.eq_ignore_ascii_case(&norm))
    }) {
        Some(doc.rel_path.clone())
    } else {
        resolve_case_insensitive(root, &norm)
    };
    GraphFileRef {
        kind: kind.to_string(),
        path: raw.trim().to_string(),
        exists: resolved.is_some(),
        resolved,
    }
}

/// 从当前动作模型 + 全工程 flag 使用情况构建节点图。
pub fn build_graph(
    model: &ActionModel,
    current_rel: &str,
    project: Option<&Project>,
    root: Option<&Path>,
) -> ActionGraph {
    let current_norm = normalize_rel(current_rel);
    let mut nodes: Vec<GraphNode> = Vec::new();
    let mut edges: Vec<GraphEdge> = Vec::new();
    let mut setter_nodes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut remover_nodes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut reader_nodes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut all_flags: BTreeSet<String> = BTreeSet::new();

    let resolve_root = root
        .map(|p| p.to_path_buf())
        .or_else(|| project.map(|p| p.root.clone()))
        .unwrap_or_default();

    for (ci, cond) in model.conditions.iter().enumerate() {
        let cid = format!("c{ci}");
        let required = condition_required_flags(cond);
        for f in &required {
            all_flags.insert(f.clone());
            let entry = reader_nodes.entry(f.clone()).or_default();
            if !entry.contains(&cid) {
                entry.push(cid.clone());
            }
        }
        nodes.push(GraphNode {
            id: cid.clone(),
            kind: "condition".into(),
            tag: cond.tag.clone(),
            detail: detail_of(&cond.attrs),
            line: cond.span.line_start,
            col: cond.span.col_start_utf16,
            known: cond.known,
            delay: None,
            flags_added: Vec::new(),
            flags_removed: Vec::new(),
            flags_required: required,
            file_refs: Vec::new(),
        });

        let mut prev = cid;
        for (ai, act) in cond.actions.iter().enumerate() {
            let aid = format!("c{ci}a{ai}");
            let usage = action_usage(act);
            for f in &usage.added {
                all_flags.insert(f.clone());
                let entry = setter_nodes.entry(f.clone()).or_default();
                if !entry.contains(&aid) {
                    entry.push(aid.clone());
                }
            }
            for f in &usage.removed {
                all_flags.insert(f.clone());
                let entry = remover_nodes.entry(f.clone()).or_default();
                if !entry.contains(&aid) {
                    entry.push(aid.clone());
                }
            }
            let file_refs = usage
                .file_refs
                .iter()
                .map(|(kind, path)| resolve_file_ref(project, &resolve_root, path, kind))
                .collect();
            nodes.push(GraphNode {
                id: aid.clone(),
                kind: "action".into(),
                tag: act.tag.clone(),
                detail: detail_of(&act.attrs),
                line: act.span.line_start,
                col: act.span.col_start_utf16,
                known: act.known,
                delay: act.delay.clone().filter(|d| !d.trim().is_empty()),
                flags_added: usage.added,
                flags_removed: usage.removed,
                flags_required: Vec::new(),
                file_refs,
            });
            edges.push(GraphEdge {
                from: prev.clone(),
                to: aid.clone(),
                kind: "sequence".into(),
                label: String::new(),
            });
            prev = aid;
        }
    }

    // flag 边：本文件内 设置/移除 → 读取
    for flag in &all_flags {
        let setters = setter_nodes.get(flag).cloned().unwrap_or_default();
        let removers = remover_nodes.get(flag).cloned().unwrap_or_default();
        let readers = reader_nodes.get(flag).cloned().unwrap_or_default();
        for s in &setters {
            for r in &readers {
                if s == r {
                    continue;
                }
                edges.push(GraphEdge {
                    from: s.clone(),
                    to: r.clone(),
                    kind: "flag".into(),
                    label: flag.clone(),
                });
            }
        }
        for s in &removers {
            for r in &readers {
                if s == r {
                    continue;
                }
                edges.push(GraphEdge {
                    from: s.clone(),
                    to: r.clone(),
                    kind: "flag_remove".into(),
                    label: flag.clone(),
                });
            }
        }
    }

    // 全工程 flag 写入点（外部文件）
    let usage = project.map(|p| p.flag_usage());
    let mut flags: Vec<FlagFlow> = Vec::new();
    for flag in &all_flags {
        let setters = setter_nodes.get(flag).cloned().unwrap_or_default();
        let removers = remover_nodes.get(flag).cloned().unwrap_or_default();
        let readers = reader_nodes.get(flag).cloned().unwrap_or_default();
        let mut external_setters: Vec<RefHit> = Vec::new();
        if let (Some(usage), Some(project)) = (&usage, project) {
            if let Some(spans) = usage.writers.get(flag) {
                for span in spans {
                    let Some(doc) = project.doc_opt(span.file) else {
                        continue;
                    };
                    if normalize_rel(&doc.rel_path).eq_ignore_ascii_case(&current_norm) {
                        continue;
                    }
                    let text = doc
                        .text
                        .lines()
                        .nth(span.line_start.saturating_sub(1) as usize)
                        .map(|l| l.trim().to_string())
                        .unwrap_or_default();
                    let hit = RefHit {
                        file: doc.rel_path.clone(),
                        line: span.line_start,
                        col: span.col_start_utf16 + 1,
                        text,
                    };
                    if !external_setters
                        .iter()
                        .any(|h| h.file == hit.file && h.line == hit.line)
                    {
                        external_setters.push(hit);
                    }
                }
            }
        }
        let never_set = !readers.is_empty() && setters.is_empty() && external_setters.is_empty();
        flags.push(FlagFlow {
            flag: flag.clone(),
            setters,
            removers,
            readers,
            external_setters,
            never_set,
        });
    }

    let mut notes: Vec<String> = Vec::new();
    if !model.root_present {
        notes.push(format!(
            "根元素是 <{}>，游戏期望 <ConditionalActions>。",
            model.root_tag
        ));
    }
    ActionGraph {
        file: model.file.clone(),
        nodes,
        edges,
        flags,
        notes,
    }
}

impl Workspace {
    /// 为 `Actions/*.xml` 构建节点图：`text` 是当前缓冲区内容，其它文件从磁盘读取。
    pub fn action_graph(&self, rel: &str, text: &str) -> Result<ActionGraph, WsError> {
        let schema = self.current_schema();
        let mods = hnx_mod::scan_root(self.root());
        let model = build_model_with(&schema, rel, text, Some(&mods));
        let project = self.project_with(Some((rel, text)), &BTreeMap::new());
        Ok(build_graph(&model, rel, Some(&project), Some(self.root())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::build_model;

    #[test]
    fn graph_links_sequence_flags_and_files() {
        let text = r#"<ConditionalActions>
  <Instantly>
    <RunFunction FunctionName="addFlags:booted" FunctionValue="0"/>
    <AddConditionalActions Filepath="Actions/b.xml"/>
  </Instantly>
  <HasFlags requiredFlags="booted">
    <LaunchHackScript Filepath="HackerScripts/intro.txt"/>
  </HasFlags>
  <HasFlags requiredFlags="never">
    <RunFunction FunctionName="removeFlags:booted" FunctionValue="0"/>
  </HasFlags>
</ConditionalActions>
"#;
        let model = build_model("Actions/a.xml", text, None);
        let dir = std::env::temp_dir().join(format!("hnx-graph-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Actions")).unwrap();
        std::fs::create_dir_all(dir.join("HackerScripts")).unwrap();
        std::fs::write(dir.join("Actions").join("b.xml"), "<ConditionalActions/>").unwrap();
        std::fs::write(dir.join("HackerScripts").join("intro.txt"), "flash").unwrap();

        let graph = build_graph(&model, "Actions/a.xml", None, Some(&dir));
        assert_eq!(model.conditions.len(), 3);
        // 顺序边：c0→c0a0→c0a1；c1→c1a0；c2→c2a0
        assert!(graph
            .edges
            .iter()
            .any(|e| e.kind == "sequence" && e.from == "c0a0" && e.to == "c0a1"));
        assert!(graph
            .edges
            .iter()
            .any(|e| e.kind == "sequence" && e.from == "c1" && e.to == "c1a0"));
        // flag 边：addFlags 的 c0a0 → HasFlags 的 c1
        assert!(graph
            .edges
            .iter()
            .any(|e| e.kind == "flag" && e.label == "booted" && e.from == "c0a0" && e.to == "c1"));
        // 移除边：removeFlags 的 c2a0 → c1
        assert!(graph
            .edges
            .iter()
            .any(|e| e.kind == "flag_remove" && e.from == "c2a0" && e.to == "c1"));
        // 文件引用都能在临时工程中解析到
        let add = graph.nodes.iter().find(|n| n.id == "c0a1").unwrap();
        assert_eq!(add.file_refs.len(), 1);
        assert!(add.file_refs[0].exists);
        assert_eq!(add.file_refs[0].kind, "actions");
        assert_eq!(add.file_refs[0].resolved.as_deref(), Some("Actions/b.xml"));

        let launch = graph.nodes.iter().find(|n| n.id == "c1a0").unwrap();
        assert!(launch.file_refs[0].exists);
        assert_eq!(launch.file_refs[0].kind, "script");

        // never 没有任何写入点
        let never = graph.flags.iter().find(|f| f.flag == "never").unwrap();
        assert!(never.never_set);
        let booted = graph.flags.iter().find(|f| f.flag == "booted").unwrap();
        assert_eq!(booted.setters, vec!["c0a0".to_string()]);
        assert_eq!(booted.removers, vec!["c2a0".to_string()]);
        assert!(!booted.never_set);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn feature_graph_finds_external_flag_writers() {
        let dir = std::env::temp_dir().join(format!("hnx-graph-ext-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Actions")).unwrap();
        std::fs::create_dir_all(dir.join("Missions")).unwrap();
        std::fs::write(
            dir.join("Missions").join("m1.xml"),
            "<Mission>\n  <missionStart val=\"1\">addFlags:fromMission</missionStart>\n</Mission>",
        )
        .unwrap();
        std::fs::write(
            dir.join("Actions").join("a.xml"),
            r#"<ConditionalActions>
  <HasFlags requiredFlags="fromMission"/>
</ConditionalActions>"#,
        )
        .unwrap();
        let ws = Workspace::open(&dir).unwrap();
        let text = std::fs::read_to_string(dir.join("Actions").join("a.xml")).unwrap();
        let graph = ws.action_graph("Actions/a.xml", &text).unwrap();
        let flow = graph.flags.iter().find(|f| f.flag == "fromMission").unwrap();
        assert!(!flow.never_set);
        assert_eq!(flow.external_setters.len(), 1);
        assert_eq!(flow.external_setters[0].file, "Missions/m1.xml");
        assert_eq!(flow.external_setters[0].line, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
