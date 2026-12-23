//! 项目级流程视图：把入口、任务链、条件动作文件、flag 关联与脚本调用
//! 汇总成一张可交互的流程图（纯数据 + 布局几何，不依赖 UI）。
//!
//! 数据全部来自既有的 `Project` 模型与 `ActionModel`（当前缓冲区），
//! 因此与诊断、链路、时间轴保持同一套解析规则。布局几何在 Rust 侧算好，
//! 前端只负责渲染、缩放/平移与把手工拖拽的位置写回 `.hnx/flow-layout.json`。

use crate::actions::{build_model_with, ActionAttr, ActionItem};
use crate::{normalize_rel, WsError, Workspace};
use hnx_model::{DocKind, Project};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::Path;

const NODE_W: f64 = 276.0;
const NODE_H: f64 = 100.0;
const LANE_PAD: f64 = 12.0;
const LANE_W: f64 = NODE_W + LANE_PAD * 2.0;
const LANE_HEADER: f64 = 32.0;
const PAD_X: f64 = 26.0;
const PAD_TOP: f64 = 20.0;
const COL_GAP: f64 = 42.0;
const COL_STEP: f64 = LANE_W + COL_GAP;
const ROW_GAP: f64 = 26.0;
const ROW_STEP: f64 = NODE_H + ROW_GAP;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowEntry {
    pub extension_name: Option<String>,
    pub doc: Option<String>,
    pub line: u32,
    pub col: u32,
    pub starting_mission: String,
    pub starting_actions: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowNode {
    pub id: String,
    /// `entry` | `mission` | `actions` | `script` | `missing`
    pub kind: String,
    pub title: String,
    pub subtitle: String,
    pub doc: Option<String>,
    pub line: u32,
    pub col: u32,
    pub column: i32,
    pub row: i32,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub glyph: String,
    pub summary: Vec<String>,
    pub required_flags: Vec<String>,
    pub added_flags: Vec<String>,
    pub tags: Vec<String>,
    pub issues: Vec<String>,
    pub reachable: bool,
    pub mission_index: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowEdge {
    pub from: String,
    pub to: String,
    /// `starting_mission` | `starting_actions` | `next_mission` | `mission_actions`
    /// | `add_actions` | `load_mission` | `mission_hub` | `launch_script` | `flag`
    pub kind: String,
    pub label: String,
    pub doc: Option<String>,
    pub line: u32,
    pub col: u32,
    /// flag 关联属于静态推断（虚线），不代表运行时必然触发。
    pub heuristic: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowLane {
    pub id: String,
    pub column: i32,
    pub label: String,
    /// `common` | `mission`
    pub kind: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub doc: Option<String>,
    pub line: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowIssue {
    /// `error` | `warning` | `info`
    pub severity: String,
    pub message: String,
    pub node: Option<String>,
    pub doc: Option<String>,
    pub line: u32,
    pub col: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowSummary {
    pub missions: usize,
    pub reachable_missions: usize,
    pub actions: usize,
    pub reachable_actions: usize,
    pub scripts: usize,
    pub edges: usize,
    pub issues: usize,
    pub columns: usize,
    pub nodes: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectFlow {
    pub entry: FlowEntry,
    pub nodes: Vec<FlowNode>,
    pub edges: Vec<FlowEdge>,
    pub lanes: Vec<FlowLane>,
    pub issues: Vec<FlowIssue>,
    pub summary: FlowSummary,
    pub note: String,
    pub fingerprint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowPos {
    pub x: f64,
    pub y: f64,
}

/// 手工拖拽后的节点位置（持久化在 `.hnx/flow-layout.json`）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FlowLayout {
    #[serde(default)]
    pub positions: BTreeMap<String, FlowPos>,
}

// ---------------------------------------------------------------------------
// Internal scan data
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct RefCall {
    raw: String,
    label: String,
    line: u32,
    col: u32,
}

#[derive(Debug, Clone)]
struct ActionsScan {
    rel: String,
    line: u32,
    col: u32,
    conditions: usize,
    action_count: usize,
    required_flags: Vec<(String, u32, u32)>,
    added_flags: Vec<(String, u32, u32)>,
    removed_flags: Vec<(String, u32, u32)>,
    add_actions: Vec<RefCall>,
    mission_refs: Vec<RefCall>,
    scripts: Vec<RefCall>,
}

#[derive(Debug, Clone)]
struct MissionInfo {
    rel: String,
    line: u32,
    col: u32,
    label: String,
    goal_count: usize,
    goal_types: Vec<String>,
    next_raw: Option<String>,
    has_next_tag: bool,
    next_loc: Option<(u32, u32)>,
    added_flags: Vec<(String, u32, u32)>,
    loaded_actions: Vec<(String, String, u32, u32)>,
}

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

fn attr_present<'a>(attrs: &'a [ActionAttr], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(name) && a.present)
        .map(|a| a.value.as_str())
}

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

fn strip_xml(name: &str) -> &str {
    if name.len() > 4 && name.as_bytes()[name.len() - 4..].eq_ignore_ascii_case(b".xml") {
        &name[..name.len() - 4]
    } else {
        name
    }
}

fn push_unique(list: &mut Vec<String>, value: String) {
    if !list.contains(&value) {
        list.push(value);
    }
}

fn push_unique_flag(list: &mut Vec<(String, u32, u32)>, flag: String, line: u32, col: u32) {
    if !list.iter().any(|(f, _, _)| f == &flag) {
        list.push((flag, line, col));
    }
}

fn fnv1a64(text: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in text.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

pub(crate) fn basename(rel: &str) -> &str {
    rel.rsplit('/').next().unwrap_or(rel)
}

pub(crate) fn find_actions_rel(project: &Project, raw: &str) -> Option<String> {
    let norm = normalize_rel(raw.trim());
    if norm.is_empty() {
        return None;
    }
    let lower = norm.to_ascii_lowercase();
    let base = basename(&lower);
    project
        .docs
        .iter()
        .filter(|d| d.kind == DocKind::ConditionalActions)
        .find_map(|d| {
            let rel_lower = d.rel_path.to_ascii_lowercase();
            let rel_base = basename(&rel_lower);
            if rel_lower == lower
                || rel_lower.ends_with(&format!("/{lower}"))
                || rel_base == base
            {
                Some(d.rel_path.clone())
            } else {
                None
            }
        })
}

pub(crate) fn find_mission_by_raw(project: &Project, raw: &str) -> Option<usize> {
    let raw = raw.trim();
    if raw.is_empty() || raw.eq_ignore_ascii_case("NONE") {
        return None;
    }
    let norm = normalize_rel(raw);
    let lower = norm.to_ascii_lowercase();
    let base = basename(&lower);
    let stem = strip_xml(base);
    project.missions.iter().position(|m| {
        let doc = project.doc(m.doc);
        let rel = doc.rel_path.as_str();
        let rel_lower = rel.to_ascii_lowercase();
        if rel_lower == lower || rel_lower.ends_with(&format!("/{lower}")) {
            return true;
        }
        let rel_base = basename(&rel_lower);
        if rel_base == base || strip_xml(rel_base) == stem {
            return true;
        }
        if let Some(id) = m.id_attr.as_deref() {
            if id.eq_ignore_ascii_case(raw)
                || id.eq_ignore_ascii_case(base)
                || id.eq_ignore_ascii_case(stem)
            {
                return true;
            }
        }
        false
    })
}

fn resolve_script_rel(root: &Path, raw: &str) -> Option<String> {
    let norm = normalize_rel(raw.trim());
    if norm.is_empty() {
        return None;
    }
    if root.join(&norm).is_file() {
        return Some(norm);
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
        let entries = fs::read_dir(&cur).ok()?;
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
    if cur.is_file() {
        Some(out.join("/"))
    } else {
        None
    }
}

fn parse_command(text: &str) -> (Vec<String>, Option<String>) {
    let trimmed = text.trim();
    let mut flags: Vec<String> = Vec::new();
    let mut actions: Option<String> = None;
    if let Some(rest) = strip_prefix_ci(trimmed, "addFlags:") {
        flags.extend(split_flags(rest));
    } else if let Some(rest) = strip_prefix_ci(trimmed, "loadConditionalActions:") {
        let path = rest.trim();
        if !path.is_empty() {
            actions = Some(path.to_string());
        }
    }
    (flags, actions)
}

// ---------------------------------------------------------------------------
// Scanning
// ---------------------------------------------------------------------------

fn scan_actions(project: &Project) -> Vec<ActionsScan> {
    let mut out = Vec::new();
    for doc in &project.docs {
        if doc.kind != DocKind::ConditionalActions {
            continue;
        }
        let model = build_model_with(
            &project.schema,
            &doc.rel_path,
            &doc.text,
            Some(&project.mods),
        );
        let root_span = doc
            .root()
            .map(|r| doc.span(r.name_range))
            .unwrap_or_else(|| doc.span(hnx_text::TextRange::new(0, 0)));
        let mut scan = ActionsScan {
            rel: doc.rel_path.clone(),
            line: root_span.line_start,
            col: root_span.col_start_utf16,
            conditions: model.conditions.len(),
            action_count: model.conditions.iter().map(|c| c.actions.len()).sum(),
            required_flags: Vec::new(),
            added_flags: Vec::new(),
            removed_flags: Vec::new(),
            add_actions: Vec::new(),
            mission_refs: Vec::new(),
            scripts: Vec::new(),
        };

        for cond in &model.conditions {
            for attr in &cond.attrs {
                if !attr.present {
                    continue;
                }
                let lower = attr.name.to_ascii_lowercase();
                if matches!(
                    lower.as_str(),
                    "requiredflags" | "flags" | "flag" | "requiredflag"
                ) {
                    for flag in split_flags(&attr.value) {
                        push_unique_flag(
                            &mut scan.required_flags,
                            flag,
                            cond.span.line_start,
                            cond.span.col_start_utf16,
                        );
                    }
                }
            }
            for act in &cond.actions {
                scan_action(act, &mut scan);
            }
        }
        out.push(scan);
    }
    out
}

fn push_flags(list: &mut Vec<(String, u32, u32)>, flags: Vec<String>, line: u32, col: u32) {
    for f in flags {
        push_unique_flag(list, f, line, col);
    }
}

fn scan_action(act: &ActionItem, scan: &mut ActionsScan) {
    let line = act.span.line_start;
    let col = act.span.col_start_utf16;
    match act.tag.as_str() {
        "RunFunction" => {
            if let Some(func) = attr_present(&act.attrs, "FunctionName") {
                let f = func.trim();
                if let Some(rest) = strip_prefix_ci(f, "addFlags:") {
                    push_flags(&mut scan.added_flags, split_flags(rest), line, col);
                } else if let Some(rest) = strip_prefix_ci(f, "removeFlags:") {
                    push_flags(&mut scan.removed_flags, split_flags(rest), line, col);
                } else if let Some(rest) = strip_prefix_ci(f, "loadConditionalActions:") {
                    let path = rest.trim();
                    if !path.is_empty() {
                        scan.add_actions.push(RefCall {
                            raw: path.to_string(),
                            label: "loadConditionalActions".into(),
                            line,
                            col,
                        });
                    }
                }
            }
        }
        "AddConditionalActions" => {
            if let Some(path) = attr_present(&act.attrs, "Filepath") {
                let p = path.trim();
                if !p.is_empty() {
                    scan.add_actions.push(RefCall {
                        raw: p.to_string(),
                        label: "AddConditionalActions".into(),
                        line,
                        col,
                    });
                }
            }
        }
        "LaunchHackScript" => {
            if let Some(path) = attr_present(&act.attrs, "Filepath") {
                let p = path.trim();
                if !p.is_empty() {
                    scan.scripts.push(RefCall {
                        raw: p.to_string(),
                        label: "LaunchHackScript".into(),
                        line,
                        col,
                    });
                }
            }
        }
        "LoadMission" => {
            if let Some(name) = attr_present(&act.attrs, "MissionName") {
                let n = name.trim();
                if !n.is_empty() {
                    scan.mission_refs.push(RefCall {
                        raw: n.to_string(),
                        label: "LoadMission".into(),
                        line,
                        col,
                    });
                }
            }
        }
        "AddMissionToHubServer" | "RemoveMissionFromHubServer" | "AddThreadToMissionBoard" => {
            if let Some(path) = attr_present(&act.attrs, "MissionFilepath") {
                let p = path.trim();
                if !p.is_empty() {
                    scan.mission_refs.push(RefCall {
                        raw: p.to_string(),
                        label: act.tag.clone(),
                        line,
                        col,
                    });
                }
            }
        }
        tag if tag.eq_ignore_ascii_case("AddFlags") || tag.eq_ignore_ascii_case("AddFlag") => {
            for name in ["flags", "requiredFlags", "flag"] {
                if let Some(v) = attr_present(&act.attrs, name) {
                    push_flags(&mut scan.added_flags, split_flags(v), line, col);
                }
            }
        }
        tag if tag.eq_ignore_ascii_case("RemoveFlags") || tag.eq_ignore_ascii_case("RemoveFlag") => {
            for name in ["flags", "requiredFlags", "flag"] {
                if let Some(v) = attr_present(&act.attrs, name) {
                    push_flags(&mut scan.removed_flags, split_flags(v), line, col);
                }
            }
        }
        _ => {}
    }
}

fn scan_missions(project: &Project) -> Vec<MissionInfo> {
    let mut out = Vec::new();
    for m in &project.missions {
        let doc = project.doc(m.doc);
        let root = doc.cst.element(m.elem);
        let sp = doc.span(root.name_range);
        let label = m
            .id_attr
            .clone()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                let base = basename(&doc.rel_path);
                strip_xml(base).to_string()
            });
        let mut goal_types: Vec<String> = Vec::new();
        for g in &m.goals {
            if !g.goal_type.is_empty() {
                push_unique(&mut goal_types, g.goal_type.clone());
            }
        }
        let next_raw = m
            .next_mission
            .clone()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let next_loc = m.next_mission_elem.map(|eid| {
            let el = doc.cst.element(eid);
            let sp = doc.span(el.name_range);
            (sp.line_start, sp.col_start_utf16)
        });
        let mut added_flags: Vec<(String, u32, u32)> = Vec::new();
        let mut loaded_actions: Vec<(String, String, u32, u32)> = Vec::new();
        for (which, elem_id) in [
            ("missionStart", m.mission_start_elem),
            ("missionEnd", m.mission_end_elem),
        ] {
            let Some(eid) = elem_id else { continue };
            let el = doc.cst.element(eid);
            let esp = doc.span(el.name_range);
            let text = el.text(&doc.text);
            let (flags, actions) = parse_command(&text);
            for flag in flags {
                push_unique_flag(&mut added_flags, flag, esp.line_start, esp.col_start_utf16);
            }
            if let Some(path) = actions {
                loaded_actions.push((
                    path,
                    which.to_string(),
                    esp.line_start,
                    esp.col_start_utf16,
                ));
            }
        }
        out.push(MissionInfo {
            rel: doc.rel_path.clone(),
            line: sp.line_start,
            col: sp.col_start_utf16,
            label,
            goal_count: m.goals.len(),
            goal_types,
            next_raw,
            has_next_tag: m.next_mission_elem.is_some(),
            next_loc,
            added_flags,
            loaded_actions,
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Node / edge / issue builders
// ---------------------------------------------------------------------------

fn ensure_missing(nodes: &mut Vec<FlowNode>, kind_label: &str, raw: &str, context: &str) -> String {
    let norm = raw.trim().to_ascii_lowercase();
    let id = format!("missing:{kind_label}:{}", fnv1a64(&norm));
    if nodes.iter().any(|n| n.id == id) {
        return id;
    }
    nodes.push(FlowNode {
        id: id.clone(),
        kind: "missing".into(),
        title: raw.trim().to_string(),
        subtitle: format!("未找到{context}"),
        doc: None,
        line: 0,
        col: 0,
        column: 0,
        row: 0,
        x: 0.0,
        y: 0.0,
        w: NODE_W,
        h: NODE_H,
        glyph: "!".into(),
        summary: vec![format!("缺失{context}")],
        required_flags: Vec::new(),
        added_flags: Vec::new(),
        tags: vec!["缺失".into()],
        issues: Vec::new(),
        reachable: false,
        mission_index: None,
    });
    id
}

fn ensure_script_node(nodes: &mut Vec<FlowNode>, rel: &str) -> String {
    let id = format!("script:{rel}");
    if nodes.iter().any(|n| n.id == id) {
        return id;
    }
    nodes.push(FlowNode {
        id: id.clone(),
        kind: "script".into(),
        title: basename(rel).to_string(),
        subtitle: rel.to_string(),
        doc: Some(rel.to_string()),
        line: 1,
        col: 1,
        column: 0,
        row: 0,
        x: 0.0,
        y: 0.0,
        w: NODE_W,
        h: NODE_H,
        glyph: "≡".into(),
        summary: vec!["HackScript 脚本".into()],
        required_flags: Vec::new(),
        added_flags: Vec::new(),
        tags: vec!["脚本".into()],
        issues: Vec::new(),
        reachable: false,
        mission_index: None,
    });
    id
}

fn push_edge(edges: &mut Vec<FlowEdge>, edge: FlowEdge) {
    if edges.iter().any(|e| {
        e.from == edge.from && e.to == edge.to && e.kind == edge.kind && e.label == edge.label
    }) {
        return;
    }
    edges.push(edge);
}

fn add_issue(
    issues: &mut Vec<FlowIssue>,
    nodes: &mut [FlowNode],
    severity: &str,
    message: impl Into<String>,
    node: Option<&str>,
    doc: Option<&str>,
    line: u32,
    col: u32,
) {
    let message = message.into();
    if let Some(nid) = node {
        if let Some(n) = nodes.iter_mut().find(|n| n.id == nid) {
            if !n.issues.iter().any(|m| m == &message) {
                n.issues.push(message.clone());
            }
        }
    }
    let duplicate = issues
        .iter()
        .any(|i| i.message == message && i.node.as_deref() == node);
    if !duplicate {
        issues.push(FlowIssue {
            severity: severity.to_string(),
            message,
            node: node.map(|s| s.to_string()),
            doc: doc.map(|s| s.to_string()),
            line,
            col,
        });
    }
}

// ---------------------------------------------------------------------------
// Public builder
// ---------------------------------------------------------------------------

pub fn build_project_flow(project: &Project) -> ProjectFlow {
    let scans = scan_actions(project);
    let missions = scan_missions(project);
    let mut nodes: Vec<FlowNode> = Vec::new();
    let mut edges: Vec<FlowEdge> = Vec::new();
    let mut issues: Vec<FlowIssue> = Vec::new();

    let info_doc = project.extension_info_doc.and_then(|id| project.doc_opt(id));
    let info_doc_rel = info_doc.map(|d| d.rel_path.clone());
    let root_span = info_doc
        .and_then(|d| {
            d.root().map(|r| {
                let sp = d.span(r.name_range);
                (sp.line_start, sp.col_start_utf16)
            })
        })
        .unwrap_or((1, 1));
    let elem_loc = |tag: &str| -> Option<(String, u32, u32)> {
        let doc = info_doc?;
        let el = doc.cst.elements_named(tag).into_iter().next()?;
        let sp = doc.span(el.name_range);
        Some((doc.rel_path.clone(), sp.line_start, sp.col_start_utf16))
    };
    let sm_loc = elem_loc("StartingMission");
    let sa_loc = elem_loc("StartingActions");

    let starting_mission_idx = project
        .info
        .starting_mission
        .as_deref()
        .and_then(|raw| find_mission_by_raw(project, raw));
    let starting_actions_rel = project
        .info
        .starting_actions
        .as_deref()
        .and_then(|raw| find_actions_rel(project, raw));

    // ---- entry node -------------------------------------------------------
    let mut entry_summary: Vec<String> = Vec::new();
    if let Some(raw) = project.info.starting_mission_raw.as_deref() {
        entry_summary.push(format!(
            "StartingMission: {}",
            if raw.trim().is_empty() { "—" } else { raw.trim() }
        ));
    }
    if let Some(raw) = project.info.starting_actions.as_deref() {
        entry_summary.push(format!("StartingActions: {}", raw.trim()));
    }
    if entry_summary.is_empty() {
        entry_summary.push("未配置 StartingMission / StartingActions".into());
    }
    nodes.push(FlowNode {
        id: "entry".into(),
        kind: "entry".into(),
        title: project
            .info
            .name
            .clone()
            .unwrap_or_else(|| "ExtensionInfo".into()),
        subtitle: info_doc_rel
            .clone()
            .unwrap_or_else(|| "缺少 ExtensionInfo.xml".into()),
        doc: info_doc_rel.clone(),
        line: root_span.0,
        col: root_span.1,
        column: 0,
        row: 0,
        x: 0.0,
        y: 0.0,
        w: NODE_W,
        h: NODE_H,
        glyph: "▶".into(),
        summary: entry_summary,
        required_flags: Vec::new(),
        added_flags: Vec::new(),
        tags: vec!["入口".into()],
        issues: Vec::new(),
        reachable: true,
        mission_index: None,
    });

    // ---- mission nodes ----------------------------------------------------
    for (idx, mi) in missions.iter().enumerate() {
        let mut summary: Vec<String> = Vec::new();
        let types = if mi.goal_types.is_empty() {
            String::new()
        } else if mi.goal_types.len() <= 3 {
            format!(" · {}", mi.goal_types.join("/"))
        } else {
            format!(" · {}/…", mi.goal_types[..3].join("/"))
        };
        summary.push(format!("{} 个目标{}", mi.goal_count, types));
        let flags = mi
            .added_flags
            .iter()
            .map(|(f, _, _)| f.clone())
            .collect::<Vec<_>>();
        if !flags.is_empty() {
            summary.push(format!("写入 flag: {}", flags.join(", ")));
        }
        let mut tags: Vec<String> = Vec::new();
        if starting_mission_idx == Some(idx) {
            tags.push("起始任务".into());
        }
        if mi
            .next_raw
            .as_deref()
            .map(|s| s.eq_ignore_ascii_case("NONE"))
            .unwrap_or(false)
        {
            tags.push("终点".into());
        }
        nodes.push(FlowNode {
            id: format!("mission:{idx}"),
            kind: "mission".into(),
            title: mi.label.clone(),
            subtitle: mi.rel.clone(),
            doc: Some(mi.rel.clone()),
            line: mi.line,
            col: mi.col,
            column: 0,
            row: 0,
            x: 0.0,
            y: 0.0,
            w: NODE_W,
            h: NODE_H,
            glyph: "◆".into(),
            summary,
            required_flags: Vec::new(),
            added_flags: flags,
            tags,
            issues: Vec::new(),
            reachable: false,
            mission_index: Some(idx),
        });
    }

    // ---- actions nodes ----------------------------------------------------
    for scan in &scans {
        let req: Vec<String> = scan
            .required_flags
            .iter()
            .map(|(f, _, _)| f.clone())
            .collect();
        let added: Vec<String> = scan
            .added_flags
            .iter()
            .map(|(f, _, _)| f.clone())
            .collect();
        let mut summary = vec![format!(
            "条件 {} · 动作 {}",
            scan.conditions, scan.action_count
        )];
        let mut flag_bits: Vec<String> = Vec::new();
        if !req.is_empty() {
            flag_bits.push(format!("需要 {}", req.join(", ")));
        }
        if !added.is_empty() {
            flag_bits.push(format!("写入 {}", added.join(", ")));
        }
        if scan.conditions == 0 {
            summary.push("没有任何条件块".into());
        } else if !flag_bits.is_empty() {
            summary.push(flag_bits.join(" · "));
        }
        let mut tags: Vec<String> = Vec::new();
        if starting_actions_rel.as_deref() == Some(scan.rel.as_str()) {
            tags.push("StartingActions".into());
        }
        nodes.push(FlowNode {
            id: format!("actions:{}", scan.rel),
            kind: "actions".into(),
            title: basename(&scan.rel).to_string(),
            subtitle: scan.rel.clone(),
            doc: Some(scan.rel.clone()),
            line: scan.line,
            col: scan.col,
            column: 0,
            row: 0,
            x: 0.0,
            y: 0.0,
            w: NODE_W,
            h: NODE_H,
            glyph: "☰".into(),
            summary,
            required_flags: req,
            added_flags: added,
            tags,
            issues: Vec::new(),
            reachable: false,
            mission_index: None,
        });
    }

    // ---- writers / readers maps for flag edges ----------------------------
    let mut writers: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut readers: BTreeMap<String, Vec<(String, String, u32, u32)>> = BTreeMap::new();

    for (idx, mi) in missions.iter().enumerate() {
        let node_id = format!("mission:{idx}");
        for (flag, _, _) in &mi.added_flags {
            let list = writers.entry(flag.clone()).or_default();
            if !list.contains(&node_id) {
                list.push(node_id.clone());
            }
        }
    }
    for scan in &scans {
        let node_id = format!("actions:{}", scan.rel);
        for (flag, _, _) in &scan.added_flags {
            let list = writers.entry(flag.clone()).or_default();
            if !list.contains(&node_id) {
                list.push(node_id.clone());
            }
        }
        let mut seen_req: BTreeSet<String> = BTreeSet::new();
        for (flag, line, col) in &scan.required_flags {
            if seen_req.insert(flag.clone()) {
                readers.entry(flag.clone()).or_default().push((
                    node_id.clone(),
                    scan.rel.clone(),
                    *line,
                    *col,
                ));
            }
        }
    }

    // ---- entry edges ------------------------------------------------------
    if project.extension_info_doc.is_none() {
        add_issue(
            &mut issues,
            &mut nodes,
            "error",
            "缺少 ExtensionInfo.xml：流程没有入口".to_string(),
            Some("entry"),
            None,
            1,
            1,
        );
    }
    if let Some(raw) = project
        .info
        .starting_mission
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("NONE"))
    {
        let (doc, line, col) = sm_loc
            .clone()
            .unwrap_or((info_doc_rel.clone().unwrap_or_default(), 1, 1));
        let doc_opt = if doc.is_empty() { None } else { Some(doc) };
        match starting_mission_idx {
            Some(idx) => push_edge(
                &mut edges,
                FlowEdge {
                    from: "entry".into(),
                    to: format!("mission:{idx}"),
                    kind: "starting_mission".into(),
                    label: "StartingMission".into(),
                    doc: doc_opt,
                    line,
                    col,
                    heuristic: false,
                },
            ),
            None => {
                let mid = ensure_missing(&mut nodes, "任务", raw, "StartingMission 任务");
                push_edge(
                    &mut edges,
                    FlowEdge {
                        from: "entry".into(),
                        to: mid,
                        kind: "starting_mission".into(),
                        label: "StartingMission".into(),
                        doc: doc_opt.clone(),
                        line,
                        col,
                        heuristic: false,
                    },
                );
                add_issue(
                    &mut issues,
                    &mut nodes,
                    "error",
                    format!("StartingMission 指向的任务不存在：{raw}"),
                    Some("entry"),
                    doc_opt.as_deref(),
                    line,
                    col,
                );
            }
        }
    }
    if let Some(raw) = project
        .info
        .starting_actions
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("NONE"))
    {
        let (doc, line, col) = sa_loc
            .clone()
            .unwrap_or((info_doc_rel.clone().unwrap_or_default(), 1, 1));
        let doc_opt = if doc.is_empty() { None } else { Some(doc) };
        match starting_actions_rel.clone() {
            Some(rel) => push_edge(
                &mut edges,
                FlowEdge {
                    from: "entry".into(),
                    to: format!("actions:{rel}"),
                    kind: "starting_actions".into(),
                    label: "StartingActions".into(),
                    doc: doc_opt,
                    line,
                    col,
                    heuristic: false,
                },
            ),
            None => {
                let mid = ensure_missing(&mut nodes, "动作文件", raw, "StartingActions 文件");
                push_edge(
                    &mut edges,
                    FlowEdge {
                        from: "entry".into(),
                        to: mid,
                        kind: "starting_actions".into(),
                        label: "StartingActions".into(),
                        doc: doc_opt.clone(),
                        line,
                        col,
                        heuristic: false,
                    },
                );
                add_issue(
                    &mut issues,
                    &mut nodes,
                    "error",
                    format!("StartingActions 指向的文件不存在：{raw}"),
                    Some("entry"),
                    doc_opt.as_deref(),
                    line,
                    col,
                );
            }
        }
    }

    // ---- mission edges ----------------------------------------------------
    let mut next_map: BTreeMap<usize, usize> = BTreeMap::new();
    let mut mission_attached: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for (idx, mi) in missions.iter().enumerate() {
        let node_id = format!("mission:{idx}");
        if !mi.has_next_tag {
            add_issue(
                &mut issues,
                &mut nodes,
                "warning",
                format!("任务 {} 缺少 <nextMission> 标签", mi.label),
                Some(&node_id),
                Some(&mi.rel),
                mi.line,
                mi.col,
            );
        } else if let Some(raw) = mi.next_raw.as_deref() {
            if raw.eq_ignore_ascii_case("NONE") {
                // 任务链终点
            } else {
                let (line, col) = mi.next_loc.unwrap_or((mi.line, mi.col));
                match find_mission_by_raw(project, raw) {
                    Some(tidx) => {
                        next_map.insert(idx, tidx);
                        if tidx == idx {
                            add_issue(
                                &mut issues,
                                &mut nodes,
                                "warning",
                                format!("nextMission 指向自身：{}（{raw}）", mi.label),
                                Some(&node_id),
                                Some(&mi.rel),
                                line,
                                col,
                            );
                        } else {
                            push_edge(
                                &mut edges,
                                FlowEdge {
                                    from: node_id.clone(),
                                    to: format!("mission:{tidx}"),
                                    kind: "next_mission".into(),
                                    label: "nextMission".into(),
                                    doc: Some(mi.rel.clone()),
                                    line,
                                    col,
                                    heuristic: false,
                                },
                            );
                        }
                    }
                    None => {
                        let mid = ensure_missing(&mut nodes, "任务", raw, "nextMission 任务");
                        push_edge(
                            &mut edges,
                            FlowEdge {
                                from: node_id.clone(),
                                to: mid,
                                kind: "next_mission".into(),
                                label: "nextMission".into(),
                                doc: Some(mi.rel.clone()),
                                line,
                                col,
                                heuristic: false,
                            },
                        );
                        add_issue(
                            &mut issues,
                            &mut nodes,
                            "warning",
                            format!("nextMission 指向不存在的任务：{raw}"),
                            Some(&node_id),
                            Some(&mi.rel),
                            line,
                            col,
                        );
                    }
                }
            }
        } else {
            let (line, col) = mi.next_loc.unwrap_or((mi.line, mi.col));
            add_issue(
                &mut issues,
                &mut nodes,
                "warning",
                format!("任务 {} 的 nextMission 为空", mi.label),
                Some(&node_id),
                Some(&mi.rel),
                line,
                col,
            );
        }

        for (raw, which, line, col) in &mi.loaded_actions {
            match find_actions_rel(project, raw) {
                Some(rel) => {
                    let entry = mission_attached.entry(idx).or_default();
                    if !entry.contains(&rel) {
                        entry.push(rel.clone());
                    }
                    push_edge(
                        &mut edges,
                        FlowEdge {
                            from: node_id.clone(),
                            to: format!("actions:{rel}"),
                            kind: "mission_actions".into(),
                            label: which.clone(),
                            doc: Some(mi.rel.clone()),
                            line: *line,
                            col: *col,
                            heuristic: false,
                        },
                    );
                }
                None => {
                    let mid = ensure_missing(&mut nodes, "动作文件", raw, "条件动作文件");
                    push_edge(
                        &mut edges,
                        FlowEdge {
                            from: node_id.clone(),
                            to: mid,
                            kind: "mission_actions".into(),
                            label: which.clone(),
                            doc: Some(mi.rel.clone()),
                            line: *line,
                            col: *col,
                            heuristic: false,
                        },
                    );
                    add_issue(
                        &mut issues,
                        &mut nodes,
                        "warning",
                        format!("{which} 的 loadConditionalActions 文件不存在：{raw}"),
                        Some(&node_id),
                        Some(&mi.rel),
                        *line,
                        *col,
                    );
                }
            }
        }
    }

    // ---- actions file refs (edges) ----------------------------------------
    let mut add_adj: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for scan in &scans {
        let node_id = format!("actions:{}", scan.rel);
        for call in &scan.add_actions {
            match find_actions_rel(project, &call.raw) {
                Some(rel) => {
                    let adj = add_adj.entry(scan.rel.clone()).or_default();
                    if !adj.contains(&rel) {
                        adj.push(rel.clone());
                    }
                    push_edge(
                        &mut edges,
                        FlowEdge {
                            from: node_id.clone(),
                            to: format!("actions:{rel}"),
                            kind: "add_actions".into(),
                            label: call.label.clone(),
                            doc: Some(scan.rel.clone()),
                            line: call.line,
                            col: call.col,
                            heuristic: false,
                        },
                    );
                }
                None => {
                    let mid = ensure_missing(&mut nodes, "动作文件", &call.raw, "条件动作文件");
                    push_edge(
                        &mut edges,
                        FlowEdge {
                            from: node_id.clone(),
                            to: mid,
                            kind: "add_actions".into(),
                            label: call.label.clone(),
                            doc: Some(scan.rel.clone()),
                            line: call.line,
                            col: call.col,
                            heuristic: false,
                        },
                    );
                    add_issue(
                        &mut issues,
                        &mut nodes,
                        "warning",
                        format!("{} 指向的条件动作文件不存在：{}", call.label, call.raw),
                        Some(&node_id),
                        Some(&scan.rel),
                        call.line,
                        call.col,
                    );
                }
            }
        }
        for call in &scan.mission_refs {
            match find_mission_by_raw(project, &call.raw) {
                Some(tidx) => push_edge(
                    &mut edges,
                    FlowEdge {
                        from: node_id.clone(),
                        to: format!("mission:{tidx}"),
                        kind: if call.label == "LoadMission" {
                            "load_mission".into()
                        } else {
                            "mission_hub".into()
                        },
                        label: call.label.clone(),
                        doc: Some(scan.rel.clone()),
                        line: call.line,
                        col: call.col,
                        heuristic: false,
                    },
                ),
                None => {
                    let mid = ensure_missing(&mut nodes, "任务", &call.raw, "任务");
                    push_edge(
                        &mut edges,
                        FlowEdge {
                            from: node_id.clone(),
                            to: mid,
                            kind: if call.label == "LoadMission" {
                                "load_mission".into()
                            } else {
                                "mission_hub".into()
                            },
                            label: call.label.clone(),
                            doc: Some(scan.rel.clone()),
                            line: call.line,
                            col: call.col,
                            heuristic: false,
                        },
                    );
                    add_issue(
                        &mut issues,
                        &mut nodes,
                        "warning",
                        format!("{} 指向的任务不存在：{}", call.label, call.raw),
                        Some(&node_id),
                        Some(&scan.rel),
                        call.line,
                        call.col,
                    );
                }
            }
        }
        for call in &scan.scripts {
            match resolve_script_rel(&project.root, &call.raw) {
                Some(rel) => {
                    let sid = ensure_script_node(&mut nodes, &rel);
                    push_edge(
                        &mut edges,
                        FlowEdge {
                            from: node_id.clone(),
                            to: sid,
                            kind: "launch_script".into(),
                            label: call.label.clone(),
                            doc: Some(scan.rel.clone()),
                            line: call.line,
                            col: call.col,
                            heuristic: false,
                        },
                    );
                }
                None => {
                    let mid = ensure_missing(&mut nodes, "脚本", &call.raw, "HackScript 脚本");
                    push_edge(
                        &mut edges,
                        FlowEdge {
                            from: node_id.clone(),
                            to: mid,
                            kind: "launch_script".into(),
                            label: call.label.clone(),
                            doc: Some(scan.rel.clone()),
                            line: call.line,
                            col: call.col,
                            heuristic: false,
                        },
                    );
                    add_issue(
                        &mut issues,
                        &mut nodes,
                        "warning",
                        format!("LaunchHackScript 指向的脚本不存在：{}", call.raw),
                        Some(&node_id),
                        Some(&scan.rel),
                        call.line,
                        call.col,
                    );
                }
            }
        }
    }

    // ---- flag heuristic edges / never-written flags -----------------------
    for (flag, reader_list) in &readers {
        let writer_list = writers.get(flag);
        match writer_list {
            None => {
                for (rnode, rrel, line, col) in reader_list {
                    add_issue(
                        &mut issues,
                        &mut nodes,
                        "warning",
                        format!("flag「{flag}」被读取，但工程内没有任何写入点（addFlags）"),
                        Some(rnode),
                        Some(rrel),
                        *line,
                        *col,
                    );
                }
            }
            Some(ws) => {
                for wnode in ws {
                    for (rnode, rrel, line, col) in reader_list {
                        if wnode == rnode {
                            continue;
                        }
                        push_edge(
                            &mut edges,
                            FlowEdge {
                                from: wnode.clone(),
                                to: rnode.clone(),
                                kind: "flag".into(),
                                label: flag.clone(),
                                doc: Some(rrel.clone()),
                                line: *line,
                                col: *col,
                                heuristic: true,
                            },
                        );
                    }
                }
            }
        }
    }

    // ---- reachability -----------------------------------------------------
    let mut adj: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for e in &edges {
        if e.kind == "flag" {
            continue;
        }
        adj.entry(e.from.clone()).or_default().push(e.to.clone());
    }
    let mut reach: BTreeSet<String> = BTreeSet::new();
    let mut queue: VecDeque<String> = VecDeque::new();
    reach.insert("entry".to_string());
    queue.push_back("entry".to_string());
    while let Some(u) = queue.pop_front() {
        if let Some(vs) = adj.get(&u) {
            for v in vs {
                if reach.insert(v.clone()) {
                    queue.push_back(v.clone());
                }
            }
        }
    }
    for n in &mut nodes {
        n.reachable = reach.contains(&n.id);
    }
    let unreachable: Vec<(String, String, String, u32, u32)> = nodes
        .iter()
        .filter(|n| !n.reachable && matches!(n.kind.as_str(), "mission" | "actions"))
        .map(|n| {
            let msg = if n.kind == "mission" {
                format!("任务未从入口到达：{}（{}）", n.title, n.subtitle)
            } else {
                format!("条件动作文件未被任何任务或入口引用：{}", n.subtitle)
            };
            (
                n.id.clone(),
                n.doc.clone().unwrap_or_default(),
                msg,
                n.line,
                n.col,
            )
        })
        .collect();
    for (id, doc, msg, line, col) in unreachable {
        add_issue(
            &mut issues,
            &mut nodes,
            "warning",
            msg,
            Some(&id),
            if doc.is_empty() { None } else { Some(&doc) },
            line,
            col,
        );
    }

    // ---- nextMission cycle detection --------------------------------------
    let mut state: Vec<u8> = vec![0; missions.len()];
    for i in 0..missions.len() {
        if state[i] != 0 {
            continue;
        }
        let mut path: Vec<usize> = Vec::new();
        let mut cur = i;
        loop {
            if state[cur] == 2 {
                break;
            }
            if state[cur] == 1 {
                if let Some(pos) = path.iter().position(|&x| x == cur) {
                    let cycle_nodes = &path[pos..];
                    let mut names: Vec<String> =
                        cycle_nodes.iter().map(|&x| missions[x].label.clone()).collect();
                    names.push(missions[cur].label.clone());
                    let first = cycle_nodes[0];
                    let mi = &missions[first];
                    add_issue(
                        &mut issues,
                        &mut nodes,
                        "warning",
                        format!("nextMission 形成循环：{}", names.join(" → ")),
                        Some(&format!("mission:{first}")),
                        Some(&mi.rel),
                        mi.line,
                        mi.col,
                    );
                }
                break;
            }
            state[cur] = 1;
            path.push(cur);
            match next_map.get(&cur) {
                Some(&nx) => cur = nx,
                None => break,
            }
        }
        for p in path {
            state[p] = 2;
        }
    }

    // ---- layout: mission / actions columns --------------------------------
    let mut order: Vec<usize> = Vec::new();
    let mut used: BTreeSet<usize> = BTreeSet::new();
    let mut start = starting_mission_idx;
    if start.is_none() {
        let incoming: BTreeSet<usize> = next_map.values().copied().collect();
        start = (0..missions.len()).find(|i| !incoming.contains(i));
        if start.is_none() && !missions.is_empty() {
            start = Some(0);
        }
    }
    if let Some(s) = start {
        let mut cur = Some(s);
        while let Some(c) = cur {
            if !used.insert(c) {
                break;
            }
            order.push(c);
            cur = next_map.get(&c).copied();
        }
    }
    for i in 0..missions.len() {
        if used.insert(i) {
            order.push(i);
        }
    }
    let mission_col: BTreeMap<usize, i32> = order
        .iter()
        .enumerate()
        .map(|(pos, &i)| (i, pos as i32 + 1))
        .collect();

    let mut actions_col: BTreeMap<String, i32> = BTreeMap::new();
    let mut col_queue: VecDeque<(String, i32)> = VecDeque::new();
    if let Some(rel) = &starting_actions_rel {
        actions_col.insert(rel.clone(), 0);
        col_queue.push_back((rel.clone(), 0));
    }
    for &midx in &order {
        let col = *mission_col.get(&midx).unwrap_or(&1);
        if let Some(list) = mission_attached.get(&midx) {
            for rel in list {
                if !actions_col.contains_key(rel) {
                    actions_col.insert(rel.clone(), col);
                    col_queue.push_back((rel.clone(), col));
                }
            }
        }
    }
    while let Some((rel, col)) = col_queue.pop_front() {
        if let Some(targets) = add_adj.get(&rel) {
            for t in targets {
                if !actions_col.contains_key(t) {
                    actions_col.insert(t.clone(), col);
                    col_queue.push_back((t.clone(), col));
                }
            }
        }
    }
    for scan in &scans {
        actions_col.entry(scan.rel.clone()).or_insert(0);
    }

    let mut node_col: BTreeMap<String, i32> = BTreeMap::new();
    node_col.insert("entry".into(), 0);
    for i in 0..missions.len() {
        node_col.insert(
            format!("mission:{i}"),
            *mission_col.get(&i).unwrap_or(&1),
        );
    }
    for scan in &scans {
        node_col.insert(
            format!("actions:{}", scan.rel),
            *actions_col.get(&scan.rel).unwrap_or(&0),
        );
    }
    for e in &edges {
        if e.kind == "launch_script" {
            if let Some(sc) = node_col.get(&e.from).copied() {
                node_col
                    .entry(e.to.clone())
                    .and_modify(|c| *c = (*c).min(sc))
                    .or_insert(sc);
            }
        }
    }
    for e in &edges {
        if e.to.starts_with("missing:") {
            if let Some(sc) = node_col.get(&e.from).copied() {
                node_col
                    .entry(e.to.clone())
                    .and_modify(|c| *c = (*c).min(sc))
                    .or_insert(sc);
            }
        }
    }
    for n in &nodes {
        node_col.entry(n.id.clone()).or_insert(0);
    }

    // Assign rows per column (entry → mission → actions → script → missing).
    let mut cols: BTreeMap<i32, Vec<usize>> = BTreeMap::new();
    for (idx, n) in nodes.iter().enumerate() {
        let c = *node_col.get(&n.id).unwrap_or(&0);
        cols.entry(c).or_default().push(idx);
    }
    let kind_prio = |kind: &str| -> u8 {
        match kind {
            "entry" => 0,
            "mission" => 1,
            "actions" => 2,
            "script" => 3,
            _ => 4,
        }
    };
    for (col, mut idxs) in cols {
        idxs.sort_by(|&a, &b| {
            let na = &nodes[a];
            let nb = &nodes[b];
            kind_prio(&na.kind)
                .cmp(&kind_prio(&nb.kind))
                .then_with(|| na.id.cmp(&nb.id))
        });
        for (row, idx) in idxs.into_iter().enumerate() {
            let n = &mut nodes[idx];
            n.column = col;
            n.row = row as i32;
            n.x = PAD_X + col as f64 * COL_STEP + LANE_PAD;
            n.y = PAD_TOP + LANE_HEADER + row as f64 * ROW_STEP;
        }
    }

    // ---- lanes (column backgrounds / headers) -----------------------------
    let mut col_bounds: BTreeMap<i32, (f64, f64)> = BTreeMap::new();
    for n in &nodes {
        let e = col_bounds
            .entry(n.column)
            .or_insert((n.y, n.y + n.h));
        e.0 = e.0.min(n.y);
        e.1 = e.1.max(n.y + n.h);
    }
    let mut lanes: Vec<FlowLane> = Vec::new();
    for (col, (min_y, max_y)) in col_bounds {
        let lane_y = min_y - LANE_HEADER;
        let lane_x = PAD_X + col as f64 * COL_STEP;
        let lane_h = (max_y - lane_y) + LANE_PAD;
        let (label, kind, doc, line) = if col == 0 {
            ("入口 / 公共逻辑".to_string(), "common".to_string(), None, 0)
        } else {
            let mission_idx = mission_col
                .iter()
                .find(|(_, &c)| c == col)
                .map(|(i, _)| *i);
            match mission_idx {
                Some(mi) => {
                    let info = &missions[mi];
                    (
                        format!("任务 · {}", info.label),
                        "mission".to_string(),
                        Some(info.rel.clone()),
                        info.line,
                    )
                }
                None => (format!("列 {col}"), "common".to_string(), None, 0),
            }
        };
        lanes.push(FlowLane {
            id: format!("lane:{col}"),
            column: col,
            label,
            kind,
            x: lane_x,
            y: lane_y,
            w: LANE_W,
            h: lane_h,
            doc,
            line,
        });
    }

    // ---- summary / fingerprint -------------------------------------------
    let reachable_missions = nodes
        .iter()
        .filter(|n| n.kind == "mission" && n.reachable)
        .count();
    let reachable_actions = nodes
        .iter()
        .filter(|n| n.kind == "actions" && n.reachable)
        .count();
    let scripts = nodes.iter().filter(|n| n.kind == "script").count();
    let summary = FlowSummary {
        missions: missions.len(),
        reachable_missions,
        actions: scans.len(),
        reachable_actions,
        scripts,
        edges: edges.len(),
        issues: issues.len(),
        columns: lanes.len(),
        nodes: nodes.len(),
    };
    let payload = serde_json::to_string(&(&nodes, &edges, &lanes, &issues)).unwrap_or_default();
    let fingerprint = fnv1a64(&payload);

    let entry = FlowEntry {
        extension_name: project.info.name.clone(),
        doc: info_doc_rel,
        line: root_span.0,
        col: root_span.1,
        starting_mission: project.info.starting_mission_raw.clone().unwrap_or_default(),
        starting_actions: project.info.starting_actions.clone().unwrap_or_default(),
    };

    ProjectFlow {
        entry,
        nodes,
        edges,
        lanes,
        issues,
        summary,
        note: "流程来自 ExtensionInfo 入口、任务 nextMission / LoadMission、条件动作文件 loadConditionalActions / AddConditionalActions 与 flag 读写推导；黄色虚线为 flag 关联（静态推断，不代表运行时必然触发）。".into(),
        fingerprint,
    }
}

// ---------------------------------------------------------------------------
// Workspace integration (flow view + persisted drag layout)
// ---------------------------------------------------------------------------

impl Workspace {
    /// 构建全项目流程图（使用未保存缓冲区）。
    pub fn flow_view(&self, overlay: &BTreeMap<String, String>) -> ProjectFlow {
        let project = self.project_with(None, overlay);
        build_project_flow(&project)
    }

    /// 读取 `.hnx/flow-layout.json`（不存在或损坏时返回空布局）。
    pub fn flow_layout(&self) -> Result<FlowLayout, WsError> {
        let path = self.root.join(".hnx").join("flow-layout.json");
        match fs::read_to_string(&path) {
            Ok(text) => Ok(serde_json::from_str(&text).unwrap_or_default()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(FlowLayout::default()),
            Err(e) => Err(WsError::from(e)),
        }
    }

    /// 写回手工拖拽后的节点位置（IDE 元数据，仅写 `.hnx/flow-layout.json`）。
    pub fn save_flow_layout(&self, layout: &FlowLayout) -> Result<(), WsError> {
        let dir = self.root.join(".hnx");
        fs::create_dir_all(&dir)?;
        let path = dir.join("flow-layout.json");
        let text = serde_json::to_string_pretty(layout)
            .map_err(|e| WsError::Form(format!("flow layout: {e}")))?;
        fs::write(path, text)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hnx_schema::Schema;
    use std::fs;

    fn write(root: &Path, rel: &str, content: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }

    fn sample_project() -> (tempfile::TempDir, Project) {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "ExtensionInfo.xml",
            r#"<HacknetExtension>
  <Name>FlowDemo</Name>
  <StartingMission>Missions/m1.xml</StartingMission>
  <StartingActions>Actions/start.xml</StartingActions>
</HacknetExtension>"#,
        );
        write(
            dir.path(),
            "Missions/m1.xml",
            r#"<mission id="m1">
  <goals><goal type="getstring" target="playerComp"/></goals>
  <nextMission>m2</nextMission>
  <missionStart val="1">loadConditionalActions:Actions/cond.xml</missionStart>
  <missionEnd val="1">addFlags:done</missionEnd>
  <email><sender>s</sender><subject>x</subject><body>b</body><attachments></attachments></email>
</mission>"#,
        );
        write(
            dir.path(),
            "Missions/m2.xml",
            r#"<mission id="m2">
  <goals><goal type="flag" target="done"/></goals>
  <nextMission>NONE</nextMission>
  <email><sender>s</sender><subject>x</subject><body>b</body><attachments></attachments></email>
</mission>"#,
        );
        write(
            dir.path(),
            "Missions/orphan.xml",
            r#"<mission id="orphan">
  <goals/>
  <nextMission>NONE</nextMission>
  <email><sender>s</sender><subject>x</subject><body>b</body><attachments></attachments></email>
</mission>"#,
        );
        write(
            dir.path(),
            "Actions/start.xml",
            r#"<ConditionalActions>
  <Instantly>
    <LoadMission MissionName="Missions/m2.xml" />
    <LaunchHackScript Filepath="HackerScripts/intro.txt" />
  </Instantly>
</ConditionalActions>"#,
        );
        write(
            dir.path(),
            "Actions/cond.xml",
            r#"<ConditionalActions>
  <HasFlags requiredFlags="boot">
    <RunFunction FunctionName="addFlags:done" FunctionValue="0" />
    <AddConditionalActions Filepath="Actions/extra.xml" />
    <AddConditionalActions Filepath="Actions/missing.xml" />
  </HasFlags>
  <HasFlags requiredFlags="never_set">
    <RunFunction FunctionName="addFlags:boot" FunctionValue="0" />
  </HasFlags>
</ConditionalActions>"#,
        );
        write(
            dir.path(),
            "Actions/extra.xml",
            r#"<ConditionalActions>
  <Instantly>
    <RunFunction FunctionName="addFlags:never_read" FunctionValue="0" />
  </Instantly>
</ConditionalActions>"#,
        );
        write(dir.path(), "HackerScripts/intro.txt", "flash");
        let project = Project::load(dir.path(), Schema::embedded());
        (dir, project)
    }

    #[test]
    fn flow_links_entry_missions_actions_flags_and_scripts() {
        let (_dir, project) = sample_project();
        let flow = build_project_flow(&project);

        assert!(flow.nodes.iter().any(|n| n.id == "entry"));
        assert!(flow.nodes.iter().any(|n| n.id == "mission:0"));
        assert!(flow.nodes.iter().any(|n| n.id == "mission:1"));
        assert!(flow
            .nodes
            .iter()
            .any(|n| n.id == "actions:Actions/cond.xml"));
        assert!(flow
            .nodes
            .iter()
            .any(|n| n.id == "script:HackerScripts/intro.txt"));

        let has_edge = |from: &str, to: &str, kind: &str| {
            flow.edges
                .iter()
                .any(|e| e.from == from && e.to == to && e.kind == kind)
        };
        assert!(has_edge("entry", "mission:0", "starting_mission"));
        assert!(has_edge("entry", "actions:Actions/start.xml", "starting_actions"));
        assert!(has_edge("mission:0", "mission:1", "next_mission"));
        assert!(has_edge("mission:0", "actions:Actions/cond.xml", "mission_actions"));
        assert!(has_edge(
            "actions:Actions/start.xml",
            "mission:1",
            "load_mission"
        ));
        assert!(has_edge(
            "actions:Actions/start.xml",
            "script:HackerScripts/intro.txt",
            "launch_script"
        ));
        assert!(has_edge(
            "actions:Actions/cond.xml",
            "actions:Actions/extra.xml",
            "add_actions"
        ));
        let missing = flow
            .nodes
            .iter()
            .find(|n| n.kind == "missing" && n.title == "Actions/missing.xml");
        assert!(missing.is_some());
        let missing_id = missing.unwrap().id.clone();
        assert!(flow
            .edges
            .iter()
            .any(|e| e.from == "actions:Actions/cond.xml" && e.to == missing_id));
        assert!(flow
            .issues
            .iter()
            .any(|i| i.message.contains("Actions/missing.xml")));
        // orphan mission unreachable
        let orphan = flow
            .nodes
            .iter()
            .find(|n| n.id == "mission:2")
            .unwrap();
        assert!(!orphan.reachable);
        assert!(flow
            .issues
            .iter()
            .any(|i| i.message.contains("任务未从入口到达") && i.message.contains("orphan")));
        // unreachable / missing flag issue
        assert!(flow
            .issues
            .iter()
            .any(|i| i.message.contains("never_set") && i.message.contains("没有任何写入点")));
    }

    #[test]
    fn flow_layout_separates_mission_columns_and_is_deterministic() {
        let (_dir, project) = sample_project();
        let a = build_project_flow(&project);
        let b = build_project_flow(&project);
        assert_eq!(a.fingerprint, b.fingerprint);
        let m1 = a.nodes.iter().find(|n| n.id == "mission:0").unwrap();
        let m2 = a.nodes.iter().find(|n| n.id == "mission:1").unwrap();
        assert!(m2.column > m1.column);
        assert_eq!(m1.row, 0);
        // cond.xml attached to mission m1's column, below the mission node.
        let cond = a
            .nodes
            .iter()
            .find(|n| n.id == "actions:Actions/cond.xml")
            .unwrap();
        assert_eq!(cond.column, m1.column);
        assert!(cond.row > m1.row);
        assert!(a.lanes.iter().any(|l| l.kind == "mission"));
        // No overlapping node boxes.
        for (i, n1) in a.nodes.iter().enumerate() {
            for n2 in a.nodes.iter().skip(i + 1) {
                let overlap = n1.x < n2.x + n2.w
                    && n2.x < n1.x + n1.w
                    && n1.y < n2.y + n2.h
                    && n2.y < n1.y + n1.h;
                assert!(!overlap, "nodes overlap: {} vs {}", n1.id, n2.id);
            }
        }
        assert!(a.summary.reachable_missions >= 2);
        assert!(a.summary.reachable_actions >= 2);
    }

    #[test]
    fn flow_detects_missing_starting_target_and_cycles() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "ExtensionInfo.xml",
            r#"<HacknetExtension><Name>Bad</Name><StartingMission>Missions/nope.xml</StartingMission></HacknetExtension>"#,
        );
        write(
            dir.path(),
            "Missions/a.xml",
            r#"<mission id="a"><goals/><nextMission>b</nextMission></mission>"#,
        );
        write(
            dir.path(),
            "Missions/b.xml",
            r#"<mission id="b"><goals/><nextMission>a</nextMission></mission>"#,
        );
        let project = Project::load(dir.path(), Schema::embedded());
        let flow = build_project_flow(&project);
        assert!(flow
            .issues
            .iter()
            .any(|i| i.severity == "error" && i.message.contains("StartingMission")));
        assert!(flow.nodes.iter().any(|n| n.kind == "missing"));
        assert!(flow
            .issues
            .iter()
            .any(|i| i.message.contains("nextMission 形成循环")));
    }

    #[test]
    fn flag_edges_connect_mission_writer_to_actions_reader() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "ExtensionInfo.xml",
            r#"<HacknetExtension><Name>FlagDemo</Name><StartingMission>Missions/m1.xml</StartingMission></HacknetExtension>"#,
        );
        write(
            dir.path(),
            "Missions/m1.xml",
            r#"<mission id="m1"><goals/><nextMission>NONE</nextMission><missionEnd val="1">addFlags:boot</missionEnd></mission>"#,
        );
        write(
            dir.path(),
            "Actions/a.xml",
            r#"<ConditionalActions><HasFlags requiredFlags="boot"><RunFunction FunctionName="addFlags:done" FunctionValue="0"/></HasFlags></ConditionalActions>"#,
        );
        let project = Project::load(dir.path(), Schema::embedded());
        let flow = build_project_flow(&project);
        assert!(flow.edges.iter().any(|e| {
            e.kind == "flag"
                && e.label == "boot"
                && e.from == "mission:0"
                && e.to == "actions:Actions/a.xml"
                && e.heuristic
        }));
        // a.xml is unreachable by loading edges but still flagged.
        let a = flow
            .nodes
            .iter()
            .find(|n| n.id == "actions:Actions/a.xml")
            .unwrap();
        assert!(!a.reachable);
    }

    #[test]
    fn flow_layout_roundtrip_in_workspace_metadata() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "ExtensionInfo.xml",
            r#"<HacknetExtension><Name>Layout</Name></HacknetExtension>"#,
        );
        let ws = Workspace::open(dir.path()).unwrap();
        let mut layout = FlowLayout::default();
        layout.positions.insert(
            "entry".into(),
            FlowPos {
                x: 42.0,
                y: 84.0,
            },
        );
        ws.save_flow_layout(&layout).unwrap();
        let loaded = ws.flow_layout().unwrap();
        assert_eq!(loaded.positions.get("entry").unwrap().x, 42.0);
        let flow = ws.flow_view(&BTreeMap::new());
        assert!(flow.nodes.iter().any(|n| n.id == "entry"));
    }
}
