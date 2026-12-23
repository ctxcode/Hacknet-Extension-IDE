//! 内置游戏预览运行时（交互式虚拟游戏）。
//!
//! 不启动真实 Hacknet：直接在 HNX Studio 内用真实扩展 XML 驱动一个可交互的
//! 虚拟终端 / 任务 / 节点 / 条件动作运行时，方便在不关游戏的情况下调试
//! 任务链、flag、条件动作与延迟触发。它复用 `Project` 与 `ActionModel` 的解析
//! 结果，但状态（flags、任务进度、已加载条件、延迟队列、虚拟时钟）是可逐步推进的。

use crate::actions::{build_model_with, ConditionItem};
use crate::flow::{basename, find_actions_rel, find_mission_by_raw};
use hnx_model::{DocKind, Project};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const MAX_EVENTS: usize = 600;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewGoal {
    pub kind: String,
    pub target: String,
    pub file: Option<String>,
    pub path: Option<String>,
    pub done: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewMission {
    pub index: usize,
    pub id: String,
    pub file: String,
    pub line: u32,
    pub col: u32,
    /// `pending` | `active` | `completed`
    pub state: String,
    pub goals: Vec<PreviewGoal>,
    pub next: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewNode {
    pub index: usize,
    pub id: String,
    pub name: String,
    pub ip: String,
    pub visible: bool,
    pub discovered: bool,
    pub connected: bool,
    pub crashed: bool,
    pub security: i64,
    pub ports_needed: i64,
    pub daemons: Vec<String>,
    pub links: Vec<String>,
    pub doc: Option<String>,
    pub line: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewPending {
    pub due_ms: u64,
    pub in_ms: u64,
    pub label: String,
    pub doc: Option<String>,
    pub line: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewEvent {
    pub seq: u64,
    pub time_ms: u64,
    /// `boot` | `mission` | `condition` | `action` | `flag` | `node` | `command` | `error` | `system`
    pub kind: String,
    /// `info` | `ok` | `warn` | `error`
    pub level: String,
    pub message: String,
    pub doc: Option<String>,
    pub line: u32,
    pub col: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewCondition {
    pub tag: String,
    pub label: String,
    pub file: String,
    pub line: u32,
    pub col: u32,
    pub required_flags: Vec<String>,
    pub missing_flags: Vec<String>,
    pub target_node: Option<String>,
    pub needs_mission_complete: bool,
    pub action_count: usize,
    pub has_delay: bool,
    pub matches: bool,
    /// 当前为何还没触发（可直接显示在条件追踪面板）。
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewError {
    pub message: String,
    pub doc: Option<String>,
    pub line: u32,
    pub col: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewSnapshot {
    pub extension_name: Option<String>,
    pub root: String,
    pub seed: u64,
    pub time_ms: u64,
    pub flags: Vec<String>,
    pub current_faction: Option<String>,
    pub current_faction_name: Option<String>,
    pub rank: Option<i64>,
    pub faction_value: Option<i64>,
    pub connected_node: Option<usize>,
    pub current_mission: Option<usize>,
    pub mission_complete: bool,
    pub missions: Vec<PreviewMission>,
    pub nodes: Vec<PreviewNode>,
    pub pending: Vec<PreviewPending>,
    pub conditions: Vec<PreviewCondition>,
    pub active_conditions: usize,
    pub log: Vec<PreviewEvent>,
    pub errors: Vec<PreviewError>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewCommandResult {
    pub output: Vec<String>,
    pub snapshot: PreviewSnapshot,
}

#[derive(Debug, Clone)]
struct FactionState {
    name: String,
    needed: i64,
    player_value: i64,
}

#[derive(Debug, Clone)]
struct NodeState {
    visible: bool,
    discovered: bool,
    crashed: bool,
}

#[derive(Debug, Clone)]
struct MissionRuntime {
    snap: PreviewMission,
    start_cmd: Option<String>,
    end_cmd: Option<String>,
    start_loc: Option<(String, u32, u32)>,
    end_loc: Option<(String, u32, u32)>,
    next_loc: Option<(String, u32, u32)>,
}

#[derive(Debug, Clone)]
struct CondAction {
    doc: String,
    tag: String,
    attrs: Vec<(String, String)>,
    line: u32,
    col: u32,
    label: String,
}

impl CondAction {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn loc(&self) -> Option<(String, u32, u32)> {
        Some((self.doc.clone(), self.line, self.col))
    }
}

#[derive(Debug, Clone)]
struct ActiveCond {
    doc: String,
    cond_index: usize,
    tag: String,
    required_flags: Vec<String>,
    needs_mission_complete: bool,
    on_connect_target: Option<usize>,
    actions: Vec<CondAction>,
    line: u32,
    col: u32,
    label: String,
}

#[derive(Debug, Clone)]
struct PendingAct {
    due_ms: u64,
    order: u64,
    act: CondAction,
}

fn strip_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    if text.len() >= prefix.len() && text[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(&text[prefix.len()..])
    } else {
        None
    }
}

fn split_flags(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect()
}

fn compute_rank(player_value: i64, needed_value: i64) -> i64 {
    let needed = needed_value.max(1) as f32;
    let num = (player_value as f32).min(needed);
    let max_rank = 5.0f32;
    ((1.0 - num / needed) * max_rank).abs() as i64
}

fn action_label(tag: &str, attrs: &[(String, String)]) -> String {
    let get = |name: &str| {
        attrs
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.trim())
            .unwrap_or("")
    };
    match tag {
        "RunFunction" => format!("RunFunction({})", get("FunctionName")),
        "AddConditionalActions" => format!("AddConditionalActions({})", get("Filepath")),
        "LoadMission" => format!("LoadMission({})", get("MissionName")),
        "LaunchHackScript" => format!("LaunchHackScript({})", get("Filepath")),
        "ShowNode" => format!("ShowNode({})", get("Target")),
        "HideNode" => format!("HideNode({})", get("TargetComp")),
        "CrashComputer" => format!("CrashComputer({})", get("TargetComp")),
        other => other.to_string(),
    }
}

fn cond_label(cond: &ConditionItem, required_flags: &[String]) -> String {
    match cond.tag.as_str() {
        "HasFlags" => format!("HasFlags({})", required_flags.join(",")),
        other => other.to_string(),
    }
}

pub struct PreviewSession {
    project: Project,
    seed: u64,
    time_ms: u64,
    flags: BTreeSet<String>,
    factions: BTreeMap<String, FactionState>,
    current_faction: Option<String>,
    nodes: Vec<NodeState>,
    links: Vec<Vec<usize>>,
    connected_node: Option<usize>,
    missions: Vec<MissionRuntime>,
    current_mission: Option<usize>,
    mission_complete: bool,
    conds: Vec<ActiveCond>,
    pending: Vec<PendingAct>,
    events: Vec<PreviewEvent>,
    errors: Vec<PreviewError>,
    notes: Vec<String>,
    seq: u64,
    order: u64,
    advancing: bool,
    advance_depth: u32,
}

impl PreviewSession {
    pub fn start(project: Project, seed: u64) -> Self {
        Self::start_at(project, seed, None)
    }

    /// `start_mission` 指定时，跳过 StartingMission 直接从该任务开始（用于定位到任意任务调试）。
    pub fn start_at(project: Project, seed: u64, start_mission: Option<usize>) -> Self {
        let node_count = project.nodes.len();
        let mut session = Self {
            project,
            seed,
            time_ms: 0,
            flags: BTreeSet::new(),
            factions: BTreeMap::new(),
            current_faction: None,
            nodes: (0..node_count)
                .map(|_| NodeState {
                    visible: false,
                    discovered: false,
                    crashed: false,
                })
                .collect(),
            links: Vec::new(),
            connected_node: None,
            missions: Vec::new(),
            current_mission: None,
            mission_complete: false,
            conds: Vec::new(),
            pending: Vec::new(),
            events: Vec::new(),
            errors: Vec::new(),
            notes: Vec::new(),
            seq: 0,
            order: 0,
            advancing: false,
            advance_depth: 0,
        };
        session.boot(start_mission);
        session
    }

    fn boot(&mut self, start_mission: Option<usize>) {
        self.build_links();
        self.build_missions();
        self.build_factions();
        self.apply_initial_visibility();

        // ExtensionInfo 引用缺失：预览里给出明确错误，而不是空白状态。
        if self.project.extension_info_doc.is_none() {
            self.push_error("缺少 ExtensionInfo.xml：没有扩展入口信息", None);
        }
        if let Some(start_actions) = self.project.info.starting_actions.clone() {
            match find_actions_rel(&self.project, &start_actions) {
                Some(rel) => self.load_condition_doc(&rel),
                None => self.push_error(
                    format!("StartingActions 指向的文件不存在：{start_actions}"),
                    self.info_loc(),
                ),
            }
        }
        if let Some(idx) = start_mission.filter(|&i| i < self.missions.len()) {
            let id = self.missions[idx].snap.id.clone();
            self.log(
                "system",
                "info",
                format!("从指定任务开始预览：{id}（跳过 StartingMission 与前置任务）"),
                Some((
                    self.missions[idx].snap.file.clone(),
                    self.missions[idx].snap.line,
                    self.missions[idx].snap.col,
                )),
            );
            self.start_mission(idx);
        } else {
            if let Some(idx) = start_mission {
                self.push_error(format!("指定的起始任务序号不存在：{idx}"), self.info_loc());
            }
            let starting = self.project.info.starting_mission.clone();
            match starting {
                Some(raw) => match find_mission_by_raw(&self.project, &raw) {
                    Some(idx) => self.start_mission(idx),
                    None => {
                        self.push_error(format!("StartingMission 指向的任务不存在：{raw}"), self.info_loc())
                    }
                },
                None => self.log("system", "warn", "未配置 StartingMission：预览将以无任务状态启动", None),
            }
        }
        self.settle();
        self.sync_goals();
        self.log(
            "boot",
            "ok",
            format!(
                "预览启动完成：节点 {} 个，任务 {} 个，已加载条件 {} 条",
                self.project.nodes.len(),
                self.project.missions.len(),
                self.conds.len()
            ),
            None,
        );
    }

    fn info_loc(&self) -> Option<(String, u32, u32)> {
        self.project
            .extension_info_doc
            .and_then(|id| self.project.doc_opt(id))
            .map(|d| (d.rel_path.clone(), 1, 1))
    }

    fn apply_initial_visibility(&mut self) {
        let mut any_visible = false;
        for raw in self.project.info.starting_visible_nodes.clone() {
            if let Some(idx) = self.project.resolve_computer(&raw).node {
                self.nodes[idx].visible = true;
                self.nodes[idx].discovered = true;
                any_visible = true;
                let id = self.project.nodes[idx].id_name.clone();
                self.log("boot", "info", format!("发现节点：{raw} → {id}"), None);
            } else {
                self.log(
                    "boot",
                    "warn",
                    format!("StartingVisibleNodes `{raw}` 未匹配到节点，已跳过"),
                    None,
                );
            }
        }
        // playerComp 在真游戏中始终可见。
        if let Some(idx) = self.project.resolve_computer("playerComp").node {
            self.nodes[idx].visible = true;
            self.nodes[idx].discovered = true;
            any_visible = true;
        }
        if !any_visible {
            self.notes.push(
                "StartingVisibleNodes 为空：用 `nodes` 查看全部节点，`discover <节点>` 可在预览中手动发现隐藏节点。"
                    .into(),
            );
        }
    }

    fn build_links(&mut self) {
        let mut links: Vec<Vec<usize>> = vec![Vec::new(); self.project.nodes.len()];
        for (idx, node) in self.project.nodes.iter().enumerate() {
            for r in &node.refs {
                if !matches!(r.rel.as_str(), "link" | "dlink") {
                    continue;
                }
                if let Some(t) = self.project.resolve_computer(r.raw.trim()).node {
                    if t != idx && !links[idx].contains(&t) {
                        links[idx].push(t);
                    }
                }
            }
        }
        self.links = links;
    }

    fn build_missions(&mut self) {
        let mut out = Vec::new();
        for (idx, m) in self.project.missions.iter().enumerate() {
            let doc = self.project.doc(m.doc);
            let root = doc.cst.element(m.elem);
            let sp = doc.span(root.name_range);
            let id = m
                .id_attr
                .clone()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    let base = basename(&doc.rel_path);
                    base.strip_suffix(".xml").unwrap_or(base).to_string()
                });
            let goals = m
                .goals
                .iter()
                .map(|g| PreviewGoal {
                    kind: g.goal_type.clone(),
                    target: g.target.clone().unwrap_or_default(),
                    file: g.file.clone(),
                    path: g.path.clone(),
                    done: false,
                })
                .collect();
            let loc_of = |eid: Option<usize>| -> Option<(String, u32, u32)> {
                eid.map(|e| {
                    let el = doc.cst.element(e);
                    let sp = doc.span(el.name_range);
                    (doc.rel_path.clone(), sp.line_start, sp.col_start_utf16)
                })
            };
            out.push(MissionRuntime {
                snap: PreviewMission {
                    index: idx,
                    id,
                    file: doc.rel_path.clone(),
                    line: sp.line_start,
                    col: sp.col_start_utf16,
                    state: "pending".into(),
                    goals,
                    next: m.next_mission.clone().map(|s| s.trim().to_string()),
                },
                start_cmd: m.mission_start.clone().map(|s| s.trim().to_string()),
                end_cmd: m.mission_end.clone().map(|s| s.trim().to_string()),
                start_loc: loc_of(m.mission_start_elem),
                end_loc: loc_of(m.mission_end_elem),
                next_loc: loc_of(m.next_mission_elem),
            });
        }
        self.missions = out;
    }

    fn build_factions(&mut self) {
        for doc in &self.project.docs {
            if doc.kind != DocKind::Faction {
                continue;
            }
            let elem = doc
                .cst
                .elements
                .iter()
                .find(|e| e.name.ends_with("Faction"))
                .or_else(|| doc.root());
            let Some(e) = elem else { continue };
            let id = e
                .attr_value("id", &doc.text)
                .map(|v| v.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    let base = basename(&doc.rel_path);
                    base.strip_suffix(".xml").unwrap_or(base).to_string()
                });
            let name = e
                .attr_value("name", &doc.text)
                .map(|v| v.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| id.clone());
            let needed = e
                .attr_value("neededVal", &doc.text)
                .and_then(|v| v.trim().parse::<i64>().ok())
                .unwrap_or(1000);
            self.factions.insert(
                id.to_ascii_lowercase(),
                FactionState {
                    name,
                    needed,
                    player_value: 0,
                },
            );
        }
    }

    // ---- logging / errors -------------------------------------------------

    fn log(
        &mut self,
        kind: &str,
        level: &str,
        message: impl Into<String>,
        loc: Option<(String, u32, u32)>,
    ) {
        self.seq += 1;
        let (doc, line, col) = match loc {
            Some((d, l, c)) => (Some(d), l, c),
            None => (None, 0, 0),
        };
        self.events.push(PreviewEvent {
            seq: self.seq,
            time_ms: self.time_ms,
            kind: kind.to_string(),
            level: level.to_string(),
            message: message.into(),
            doc,
            line,
            col,
        });
        if self.events.len() > MAX_EVENTS {
            let overflow = self.events.len() - MAX_EVENTS + 100;
            self.events.drain(0..overflow.min(self.events.len()));
        }
    }

    fn push_error(&mut self, message: impl Into<String>, loc: Option<(String, u32, u32)>) {
        let message = message.into();
        let (doc, line, col) = match loc.clone() {
            Some((d, l, c)) => (Some(d), l, c),
            None => (None, 0, 0),
        };
        if !self.errors.iter().any(|e| e.message == message && e.line == line) {
            self.errors.push(PreviewError {
                message: message.clone(),
                doc,
                line,
                col,
            });
        }
        self.log("error", "error", message, loc);
    }

    // ---- conditional actions ---------------------------------------------

    fn doc_index_by_actions_rel(&self, rel: &str) -> Option<String> {
        find_actions_rel(&self.project, rel)
    }

    fn load_condition_doc(&mut self, rel: &str) {
        let Some(actual) = self.doc_index_by_actions_rel(rel) else {
            self.push_error(format!("条件动作文件不存在：{rel}"), None);
            return;
        };
        let doc = match self.project.docs.iter().find(|d| d.rel_path == actual) {
            Some(d) => d,
            None => return,
        };
        let model = build_model_with(
            &self.project.schema,
            &doc.rel_path,
            &doc.text,
            Some(&self.project.mods),
        );
        let mut added = 0usize;
        for (ci, cond) in model.conditions.iter().enumerate() {
            if self
                .conds
                .iter()
                .any(|c| c.doc == actual && c.cond_index == ci)
            {
                continue;
            }
            let required_flags = cond
                .attrs
                .iter()
                .filter(|a| a.present)
                .filter(|a| {
                    matches!(
                        a.name.to_ascii_lowercase().as_str(),
                        "requiredflags" | "flags" | "flag" | "requiredflag"
                    )
                })
                .flat_map(|a| split_flags(&a.value))
                .collect::<Vec<_>>();
            let needs_mission_complete = cond
                .attrs
                .iter()
                .find(|a| a.present && a.name.eq_ignore_ascii_case("needsMissionComplete"))
                .map(|a| a.value.trim().eq_ignore_ascii_case("true"))
                .unwrap_or(false);
            let on_connect_target = cond
                .attrs
                .iter()
                .find(|a| a.present && a.name.eq_ignore_ascii_case("target"))
                .and_then(|a| self.project.resolve_computer(a.value.trim()).node);
            let actions = cond
                .actions
                .iter()
                .map(|act| {
                    let attrs: Vec<(String, String)> = act
                        .attrs
                        .iter()
                        .filter(|a| a.present)
                        .map(|a| (a.name.clone(), a.value.clone()))
                        .collect();
                    let label = action_label(&act.tag, &attrs);
                    CondAction {
                        doc: actual.clone(),
                        tag: act.tag.clone(),
                        attrs,
                        line: act.span.line_start,
                        col: act.span.col_start_utf16,
                        label,
                    }
                })
                .collect();
            let label = cond_label(cond, &required_flags);
            self.conds.push(ActiveCond {
                doc: actual.clone(),
                cond_index: ci,
                tag: cond.tag.clone(),
                required_flags,
                needs_mission_complete,
                on_connect_target,
                actions,
                line: cond.span.line_start,
                col: cond.span.col_start_utf16,
                label,
            });
            added += 1;
        }
        self.log(
            "condition",
            "info",
            format!("加载条件动作文件：{actual}（{added} 条条件）"),
            Some((actual.clone(), 1, 1)),
        );
    }

    fn missing_flags_of(&self, c: &ActiveCond) -> Vec<String> {
        c.required_flags
            .iter()
            .filter(|f| !self.flags.contains(*f))
            .cloned()
            .collect()
    }

    fn cond_reason(&self, c: &ActiveCond, missing: &[String]) -> String {
        match c.tag.as_str() {
            "Instantly" => {
                if c.needs_mission_complete && !self.mission_complete {
                    "等待当前任务完成".into()
                } else {
                    "可立即触发（等待下一次条件检查）".into()
                }
            }
            "HasFlags" => {
                if !missing.is_empty() {
                    format!("等待 flag：{}", missing.join(", "))
                } else if c.needs_mission_complete && !self.mission_complete {
                    "flag 已满足，但等待当前任务完成".into()
                } else {
                    "flag 已满足（等待下一次检查）".into()
                }
            }
            "OnConnect" => match c.on_connect_target {
                None => "OnConnect 的 target 未解析到节点".into(),
                Some(t) => {
                    if self.connected_node != Some(t) {
                        format!("等待连接节点：{}", self.project.nodes[t].id_name)
                    } else if !missing.is_empty() {
                        format!("已连接，但仍等待 flag：{}", missing.join(", "))
                    } else if c.needs_mission_complete && !self.mission_complete {
                        "已连接，但等待当前任务完成".into()
                    } else {
                        "已连接，可触发（等待下一次检查）".into()
                    }
                }
            },
            other => format!("预览暂不支持该条件类型：{other}"),
        }
    }

    fn cond_matches(&self, c: &ActiveCond) -> bool {
        match c.tag.as_str() {
            "Instantly" => {
                if c.needs_mission_complete {
                    self.mission_complete
                } else {
                    true
                }
            }
            "HasFlags" => c
                .required_flags
                .iter()
                .all(|f| self.flags.contains(f)),
            "OnConnect" => {
                let Some(target) = c.on_connect_target else {
                    return false;
                };
                if self.connected_node != Some(target) {
                    return false;
                }
                c.required_flags.iter().all(|f| self.flags.contains(f))
                    && (!c.needs_mission_complete || self.mission_complete)
            }
            _ => false,
        }
    }

    /// 反复匹配并触发条件，直到不再有可触发条件（与游戏 RunnableConditionalActions.Update 一致）。
    fn settle(&mut self) {
        let mut guard = 0u32;
        loop {
            guard += 1;
            if guard > 500 {
                self.push_error("条件动作触发超过 500 次，可能存在死循环", None);
                break;
            }
            let mut hit: Option<usize> = None;
            for (i, c) in self.conds.iter().enumerate() {
                if self.cond_matches(c) {
                    hit = Some(i);
                    break;
                }
            }
            let Some(i) = hit else { break };
            let cond = self.conds.remove(i);
            self.log(
                "condition",
                "ok",
                format!("条件匹配：{}（{}）", cond.label, cond.doc),
                Some((cond.doc.clone(), cond.line, cond.col)),
            );
            for act in cond.actions {
                self.execute_action(act, false);
            }
            self.update_flag_goals();
        }
    }

    fn execute_action(&mut self, act: CondAction, delayed: bool) {
        if !delayed {
            if let Some(delay_raw) = act.attr("Delay") {
                if let Ok(delay) = delay_raw.trim().parse::<f64>() {
                    if delay > 0.0 {
                        let due = self.time_ms + (delay * 1000.0).round().max(1.0) as u64;
                        self.order += 1;
                        let label = act.label.clone();
                        let loc = (act.doc.clone(), act.line, act.col);
                        self.log(
                            "action",
                            "info",
                            format!("延迟调度 {label}：{:.1}s 后触发（+{}ms）", delay, due - self.time_ms),
                            Some(loc),
                        );
                        self.pending.push(PendingAct {
                            due_ms: due,
                            order: self.order,
                            act,
                        });
                        return;
                    }
                }
            }
        }
        let loc = act.loc();
        self.log(
            "action",
            "info",
            format!("执行动作：{}", act.label),
            loc.clone(),
        );
        match act.tag.as_str() {
            "RunFunction" => {
                let fname = act.attr("FunctionName").unwrap_or("").trim().to_string();
                let value = act
                    .attr("FunctionValue")
                    .and_then(|v| v.trim().parse::<i64>().ok())
                    .unwrap_or(0);
                if fname.is_empty() {
                    self.push_error("RunFunction: FunctionName 为空", loc);
                } else {
                    self.exec_command_text(&fname, value, loc);
                }
            }
            "AddConditionalActions" => {
                let path = act.attr("Filepath").unwrap_or("").trim().to_string();
                if path.is_empty() {
                    self.push_error("AddConditionalActions: Filepath 为空", loc);
                } else {
                    self.load_condition_doc(&path);
                }
            }
            "LoadMission" => {
                let name = act.attr("MissionName").unwrap_or("").trim().to_string();
                match find_mission_by_raw(&self.project, &name) {
                    Some(idx) => {
                        if let Some(prev) = self.current_mission {
                            if prev != idx && self.missions[prev].snap.state == "active" {
                                self.missions[prev].snap.state = "completed".into();
                            }
                        }
                        self.start_mission(idx);
                    }
                    None => self.push_error(
                        format!("LoadMission 指向不存在的任务：{name}"),
                        loc,
                    ),
                }
            }
            "ShowNode" | "HideNode" => {
                let is_show = act.tag == "ShowNode";
                let attr = if is_show { "Target" } else { "TargetComp" };
                let raw = act.attr(attr).unwrap_or("").trim().to_string();
                match self.resolve_node(&raw) {
                    Some(idx) => {
                        self.nodes[idx].visible = is_show;
                        if is_show {
                            self.nodes[idx].discovered = true;
                        }
                        let id = self.project.nodes[idx].id_name.clone();
                        self.log(
                            "node",
                            "ok",
                            format!("{}：{} 可见 = {}", act.tag, id, is_show),
                            loc,
                        );
                    }
                    None => self.push_error(
                        format!("{}：目标节点不存在 `{raw}`", act.tag),
                        loc,
                    ),
                }
            }
            "CrashComputer" => {
                let raw = act.attr("TargetComp").unwrap_or("").trim().to_string();
                match self.resolve_node(&raw) {
                    Some(idx) => {
                        self.nodes[idx].crashed = true;
                        let id = self.project.nodes[idx].id_name.clone();
                        self.log("node", "warn", format!("CrashComputer：{id} 已崩溃（模拟）"), loc);
                    }
                    None => self.push_error(
                        format!("CrashComputer：目标节点不存在 `{raw}`"),
                        loc,
                    ),
                }
            }
            "LaunchHackScript" => {
                let path = act.attr("Filepath").unwrap_or("").trim().to_string();
                self.log(
                    "action",
                    "info",
                    format!("LaunchHackScript({path})：预览不执行后台线程，仅记录"),
                    loc,
                );
            }
            "SwitchToTheme" => {
                let theme = act.attr("ThemePathOrName").unwrap_or("").trim().to_string();
                self.log("action", "info", format!("SwitchToTheme：{theme}（预览忽略主题切换）"), loc);
            }
            "SaveGame" => {
                self.log("action", "info", "SaveGame：预览中视为成功", loc);
            }
            "AddIRCMessage" => {
                let target = act.attr("TargetComp").unwrap_or("").trim().to_string();
                self.log("action", "info", format!("AddIRCMessage → {target}（预览记录消息）"), loc);
            }
            other => {
                self.log(
                    "action",
                    "info",
                    format!("{other}：预览未建模，已跳过"),
                    loc,
                );
            }
        }
    }

    fn exec_command_text(
        &mut self,
        text: &str,
        value: i64,
        loc: Option<(String, u32, u32)>,
    ) {
        let name = text.trim();
        if name.is_empty() {
            return;
        }
        if let Some(rest) = strip_prefix_ci(name, "addFlags:") {
            let flags = split_flags(rest);
            for f in &flags {
                self.flags.insert(f.clone());
            }
            self.log(
                "flag",
                "ok",
                format!("addFlags: {}", flags.join(", ")),
                loc,
            );
            return;
        }
        if let Some(rest) = strip_prefix_ci(name, "removeFlags:") {
            let flags = split_flags(rest);
            for f in &flags {
                self.flags.remove(f.as_str());
            }
            self.log(
                "flag",
                "ok",
                format!("removeFlags: {}", flags.join(", ")),
                loc,
            );
            return;
        }
        if let Some(rest) = strip_prefix_ci(name, "setFaction:") {
            let key = rest.trim().to_ascii_lowercase();
            if self.factions.contains_key(&key) {
                self.current_faction = Some(key);
                self.log(
                    "system",
                    "ok",
                    format!("setFaction: {}（当前阵营）", rest.trim()),
                    loc,
                );
            } else {
                let level = "warn";
                self.log(
                    "system",
                    level,
                    format!("setFaction: 未找到阵营 `{}`", rest.trim()),
                    loc,
                );
            }
            return;
        }
        if name == "addRank" || name == "addRankSilent" {
            if let Some(fid) = self.current_faction.clone() {
                if let Some(f) = self.factions.get_mut(&fid) {
                    f.player_value += value;
                    let new_val = f.player_value;
                    let rank = compute_rank(new_val, f.needed);
                    let fname = f.name.clone();
                    self.log(
                        "system",
                        "ok",
                        format!("{name}({value}): 阵营 {fname} 贡献={new_val} 等级={rank}"),
                        loc,
                    );
                }
            } else {
                self.push_error(
                    format!("{name}：currentFaction 为空（先使用 setFaction:<阵营>）"),
                    loc,
                );
            }
            return;
        }
        if let Some(rest) = strip_prefix_ci(name, "addRankFaction:") {
            let key = rest.trim().to_ascii_lowercase();
            if let Some(f) = self.factions.get_mut(&key) {
                f.player_value += value;
                let new_val = f.player_value;
                let fname = f.name.clone();
                self.log(
                    "system",
                    "ok",
                    format!("addRankFaction:{}({value}) → {fname} 贡献={new_val}", rest.trim()),
                    loc,
                );
            } else {
                self.log(
                    "system",
                    "warn",
                    format!("addRankFaction: 未找到阵营 `{}`", rest.trim()),
                    loc,
                );
            }
            return;
        }
        if let Some(rest) = strip_prefix_ci(name, "loadConditionalActions:") {
            let path = rest.trim().to_string();
            if path.is_empty() {
                self.push_error("loadConditionalActions: 路径为空", loc);
            } else {
                self.load_condition_doc(&path);
            }
            return;
        }
        self.log(
            "action",
            "info",
            format!("RunFunction `{name}`：预览未建模，已跳过"),
            loc,
        );
    }

    // ---- missions ---------------------------------------------------------

    fn start_mission(&mut self, idx: usize) {
        if idx >= self.missions.len() {
            return;
        }
        self.current_mission = Some(idx);
        self.mission_complete = false;
        self.missions[idx].snap.state = "active".into();
        let (id, file, line, col) = {
            let m = &self.missions[idx].snap;
            (m.id.clone(), m.file.clone(), m.line, m.col)
        };
        self.log(
            "mission",
            "ok",
            format!("加载任务：{id}（{file}）"),
            Some((file.clone(), line, col)),
        );
        let start_cmd = self.missions[idx].start_cmd.clone();
        let start_loc = self.missions[idx].start_loc.clone();
        if let Some(cmd) = start_cmd {
            if !cmd.is_empty() {
                self.log(
                    "mission",
                    "info",
                    format!("missionStart：{cmd}"),
                    start_loc.clone().or(Some((file, line, col))),
                );
                self.exec_command_text(&cmd, 1, start_loc);
            }
        }
    }

    fn update_flag_goals(&mut self) {
        let Some(mi) = self.current_mission else { return };
        let flags = &self.flags;
        for goal in &mut self.missions[mi].snap.goals {
            if goal.kind.eq_ignore_ascii_case("flag") && !goal.target.is_empty() {
                goal.done = flags.contains(&goal.target);
            }
        }
    }

    fn goals_ready(&self, mi: usize) -> bool {
        let goals = &self.missions[mi].snap.goals;
        !goals.is_empty() && goals.iter().all(|g| g.done)
    }

    fn sync_goals(&mut self) {
        if self.advancing {
            return;
        }
        self.update_flag_goals();
        if let Some(mi) = self.current_mission {
            if self.missions[mi].snap.state == "active" && self.goals_ready(mi) {
                self.finish_mission(false);
            }
        }
    }

    fn finish_mission(&mut self, forced: bool) {
        if self.advancing {
            return;
        }
        let Some(mi) = self.current_mission else {
            return;
        };
        if !forced && !self.goals_ready(mi) {
            return;
        }
        if self.advance_depth >= 60 {
            let loc = self.missions[mi].next_loc.clone().or(Some((
                self.missions[mi].snap.file.clone(),
                self.missions[mi].snap.line,
                self.missions[mi].snap.col,
            )));
            self.push_error("任务自动推进超过 60 次，可能存在 nextMission / LoadMission 循环", loc);
            return;
        }
        self.advancing = true;
        self.advance_depth += 1;
        let (id, file, line, col, end_cmd, end_loc, next_raw, next_loc) = {
            let m = &self.missions[mi];
            (
                m.snap.id.clone(),
                m.snap.file.clone(),
                m.snap.line,
                m.snap.col,
                m.end_cmd.clone(),
                m.end_loc.clone(),
                m.snap.next.clone(),
                m.next_loc.clone(),
            )
        };
        self.missions[mi].snap.state = "completed".into();
        self.mission_complete = true;
        self.log(
            "mission",
            "ok",
            format!("任务完成：{id}"),
            Some((file.clone(), line, col)),
        );
        if let Some(cmd) = end_cmd {
            if !cmd.trim().is_empty() {
                self.log(
                    "mission",
                    "info",
                    format!("missionEnd：{}", cmd.trim()),
                    end_loc.clone().or(Some((file.clone(), line, col))),
                );
                self.exec_command_text(&cmd, 1, end_loc);
            }
        }
        // 允许 needsMissionComplete 的条件在当前任务完成后触发。
        self.settle();
        let mut next_idx: Option<usize> = None;
        if let Some(raw) = next_raw.as_deref() {
            let raw = raw.trim();
            if !raw.is_empty() && !raw.eq_ignore_ascii_case("NONE") {
                match find_mission_by_raw(&self.project, raw) {
                    Some(n) => next_idx = Some(n),
                    None => self.push_error(
                        format!("nextMission 指向不存在的任务：{raw}"),
                        next_loc.or(Some((file.clone(), line, col))),
                    ),
                }
            }
        }
        self.mission_complete = false;
        match next_idx {
            Some(n) => {
                self.current_mission = None;
                self.start_mission(n);
                self.settle();
            }
            None => {
                self.current_mission = None;
                self.log(
                    "mission",
                    "ok",
                    format!("主线结束：{id} 没有后续任务"),
                    Some((file, line, col)),
                );
            }
        }
        self.advancing = false;
        self.sync_goals();
        self.advance_depth -= 1;
    }

    // ---- time / pending ---------------------------------------------------

    fn advance_time(&mut self, ms: u64) -> usize {
        let target = self.time_ms.saturating_add(ms);
        let mut fired = 0usize;
        loop {
            let Some(next_due) = self.pending.iter().map(|p| p.due_ms).min() else {
                break;
            };
            if next_due > target {
                break;
            }
            self.time_ms = next_due;
            let mut due: Vec<PendingAct> = Vec::new();
            let mut rest: Vec<PendingAct> = Vec::new();
            for p in self.pending.drain(..) {
                if p.due_ms <= self.time_ms {
                    due.push(p);
                } else {
                    rest.push(p);
                }
            }
            self.pending = rest;
            due.sort_by_key(|p| (p.due_ms, p.order));
            for p in due {
                fired += 1;
                let loc = p.act.loc();
                self.log(
                    "condition",
                    "ok",
                    format!("延迟动作到期：{}", p.act.label),
                    loc.clone(),
                );
                self.execute_action(p.act, true);
            }
            self.settle();
            self.sync_goals();
        }
        self.time_ms = target;
        fired
    }

    // ---- node helpers -----------------------------------------------------

    fn resolve_node(&self, q: &str) -> Option<usize> {
        let q = q.trim();
        if q.is_empty() {
            return None;
        }
        if let Some(idx) = self.project.resolve_computer(q).node {
            return Some(idx);
        }
        let lower = q.to_ascii_lowercase();
        self.project
            .nodes
            .iter()
            .position(|n| {
                n.id_name.eq_ignore_ascii_case(q)
                    || n.name.eq_ignore_ascii_case(q)
                    || n.id_name.to_ascii_lowercase().contains(&lower)
                    || n.name.to_ascii_lowercase().contains(&lower)
            })
    }

    fn node_display(&self, idx: usize) -> String {
        let n = &self.project.nodes[idx];
        let ip = n.ip.clone().unwrap_or_else(|| "（随机）".into());
        format!("{} [{}] {}", n.id_name, ip, n.name)
    }

    // ---- commands ---------------------------------------------------------

    pub fn command(&mut self, input: &str) -> PreviewCommandResult {
        let output = self.dispatch(input);
        PreviewCommandResult {
            output,
            snapshot: self.snapshot(),
        }
    }

    fn dispatch(&mut self, input: &str) -> Vec<String> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let cmd = parts.next().unwrap_or("").to_ascii_lowercase();
        let arg = parts.next().unwrap_or("").trim().to_string();
        match cmd.as_str() {
            "help" | "?" => vec![
                "可用命令：".into(),
                "  help                     显示本帮助".into(),
                "  status                   当前预览状态摘要".into(),
                "  nodes                    列出所有节点（隐藏节点带 * 标记）".into(),
                "  scan                     从当前可见节点沿连线发现一层节点".into(),
                "  discover <node>          强制发现一个节点（调试用）".into(),
                "  probe <node>             查看节点详情（id / 名称 / IP）".into(),
                "  connect <node>           连接节点（触发 OnConnect 条件）".into(),
                "  disconnect               断开当前节点".into(),
                "  missions                 列出所有任务及状态".into(),
                "  goals                    当前任务目标".into(),
                "  goal <n>                 切换第 n 个目标完成状态".into(),
                "  complete                 强制完成当前任务并推进 nextMission".into(),
                "  conditions               查看待触发条件及未满足原因".into(),
                "  goto <序号|任务id|文件>  切换当前任务（调试用，不重置状态）".into(),
                "  flags                    列出 flags".into(),
                "  flag <name>              添加 flag（触发 HasFlags 条件）".into(),
                "  unflag <name>            移除 flag".into(),
                "  pending                  查看延迟队列".into(),
                "  tick [ms|Ns]             推进虚拟时间（默认 1000ms）".into(),
                "  cmd <text>               直接执行 MissionFunctions 命令（如 addFlags:x）".into(),
                "  events [n]               查看最近 n 条事件（默认 15）".into(),
                "  errors                   查看预览错误".into(),
            ],
            "status" | "state" => self.cmd_status(),
            "nodes" => self.cmd_nodes(),
            "scan" => self.cmd_scan(),
            "discover" => self.cmd_discover(&arg),
            "probe" => self.cmd_probe(&arg),
            "connect" => self.cmd_connect(&arg),
            "disconnect" => {
                self.connected_node = None;
                self.log("node", "info", "已断开连接", None);
                vec!["已断开连接".into()]
            }
            "missions" => self.cmd_missions(),
            "goals" | "mission" => self.cmd_goals(),
            "goal" => self.cmd_goal(&arg),
            "complete" | "next" => self.cmd_complete(),
            "flags" => {
                if self.flags.is_empty() {
                    vec!["(没有 flag)".into()]
                } else {
                    self.flags.iter().cloned().collect()
                }
            }
            "flag" | "addflag" => {
                if arg.is_empty() {
                    vec!["用法：flag <name>".into()]
                } else {
                    self.flags.insert(arg.clone());
                    self.log("flag", "ok", format!("手动添加 flag：{arg}"), None);
                    self.settle();
                    self.sync_goals();
                    vec![format!("已添加 flag：{arg}（当前 {} 个）", self.flags.len())]
                }
            }
            "unflag" | "rmflag" => {
                if arg.is_empty() {
                    vec!["用法：unflag <name>".into()]
                } else {
                    let removed = self.flags.remove(&arg);
                    self.log("flag", "info", format!("手动移除 flag：{arg}"), None);
                    self.update_flag_goals();
                    self.sync_goals();
                    vec![format!("{}", if removed { format!("已移除 flag：{arg}") } else { format!("flag 不存在：{arg}") })]
                }
            }
            "conditions" | "conds" => self.cmd_conditions(),
            "goto" | "start" => self.cmd_goto(&arg),
            "pending" => self.cmd_pending(),
            "tick" | "advance" => self.cmd_tick(&arg),
            "cmd" | "run" => {
                if arg.is_empty() {
                    vec!["用法：cmd <MissionFunctions 命令>".into()]
                } else {
                    self.exec_command_text(&arg, 0, None);
                    self.settle();
                    self.sync_goals();
                    vec![format!("已执行命令：{arg}")]
                }
            }
            "events" | "log" => self.cmd_events(&arg),
            "errors" => self.cmd_errors(),
            other => vec![format!("未知命令：{other}（输入 help 查看可用命令）")],
        }
    }

    fn cmd_status(&self) -> Vec<String> {
        let flags: Vec<String> = self.flags.iter().cloned().collect();
        let current = match self.current_mission {
            Some(i) => {
                let m = &self.missions[i].snap;
                let done = m.goals.iter().filter(|g| g.done).count();
                format!("{}（{}）[{}/{} 目标]", m.id, m.file, done, m.goals.len())
            }
            None => "（无）".into(),
        };
        let connected = self
            .connected_node
            .map(|i| self.node_display(i))
            .unwrap_or_else(|| "（未连接）".into());
        let faction = self
            .current_faction
            .as_ref()
            .and_then(|fid| self.factions.get(fid))
            .map(|f| {
                format!(
                    "{} (贡献 {} / {}, 等级 {})",
                    f.name,
                    f.player_value,
                    f.needed,
                    compute_rank(f.player_value, f.needed)
                )
            })
            .unwrap_or_else(|| "（无）".into());
        vec![
            format!("扩展：{}", self.project.info.name.clone().unwrap_or_else(|| "（未命名）".into())),
            format!("虚拟时间：{:.1}s", self.time_ms as f64 / 1000.0),
            format!("当前任务：{current}"),
            format!("当前节点：{connected}"),
            format!("当前阵营：{faction}"),
            format!("flags（{}）：{}", flags.len(), if flags.is_empty() { "—".into() } else { flags.join(", ") }),
            format!("已加载条件：{} 条；延迟队列：{} 条；事件：{} 条；错误：{} 条", self.conds.len(), self.pending.len(), self.events.len(), self.errors.len()),
        ]
    }

    fn cmd_nodes(&self) -> Vec<String> {
        let mut out = vec!["节点列表（* 隐藏 / 未发现；> 当前连接）：".to_string()];
        for (idx, node) in self.project.nodes.iter().enumerate() {
            let st = &self.nodes[idx];
            let mark = if self.connected_node == Some(idx) {
                ">"
            } else if !st.visible {
                "*"
            } else {
                " "
            };
            let daemons = if node.daemons.is_empty() {
                "—".to_string()
            } else {
                node.daemons.join("/")
            };
            out.push(format!(
                "{mark} #{idx} {} [{}] {} · 安全 {} · {}",
                node.id_name,
                node.ip.clone().unwrap_or_else(|| "随机".into()),
                node.name,
                node.security,
                daemons
            ));
        }
        out
    }

    fn cmd_scan(&mut self) -> Vec<String> {
        let start_visible: Vec<usize> = self
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, s)| s.visible)
            .map(|(i, _)| i)
            .collect();
        let mut queue: VecDeque<usize> = start_visible.into_iter().collect();
        let mut seen: BTreeSet<usize> = queue.iter().copied().collect();
        let mut found: Vec<usize> = Vec::new();
        while let Some(cur) = queue.pop_front() {
            if let Some(links) = self.links.get(cur) {
                for &t in links {
                    if seen.insert(t) {
                        queue.push_back(t);
                        if !self.nodes[t].visible || !self.nodes[t].discovered {
                            self.nodes[t].visible = true;
                            self.nodes[t].discovered = true;
                            found.push(t);
                        }
                    }
                }
            }
        }
        let visible_total = self.nodes.iter().filter(|n| n.visible).count();
        self.log(
            "node",
            "ok",
            format!("scan：发现 {} 个新节点（共可见 {} 个）", found.len(), visible_total),
            None,
        );
        let mut out = Vec::new();
        if found.is_empty() {
            out.push("scan：没有新的可达节点".into());
        } else {
            out.push("scan 发现节点：".into());
            for idx in found {
                out.push(format!("  {}", self.node_display(idx)));
            }
        }
        out
    }

    fn cmd_discover(&mut self, arg: &str) -> Vec<String> {
        if arg.is_empty() {
            return vec!["用法：discover <节点 id / 名称 / IP>".into()];
        }
        match self.resolve_node(arg) {
            Some(idx) => {
                self.nodes[idx].visible = true;
                self.nodes[idx].discovered = true;
                let disp = self.node_display(idx);
                self.log("node", "ok", format!("discover：{disp}"), None);
                vec![format!("已发现节点：{disp}")]
            }
            None => vec![format!("找不到节点：{arg}")],
        }
    }

    fn cmd_probe(&mut self, arg: &str) -> Vec<String> {
        if arg.is_empty() {
            return vec!["用法：probe <节点 id / 名称 / IP>".into()];
        }
        let Some(idx) = self.resolve_node(arg) else {
            return vec![format!("找不到节点：{arg}")];
        };
        let st = &self.nodes[idx];
        if !st.visible {
            return vec![format!(
                "节点 {} 尚未发现（隐藏）：先 scan 或使用 discover {}",
                self.project.nodes[idx].id_name,
                self.project.nodes[idx].id_name
            )];
        }
        if !self.nodes[idx].discovered {
            self.nodes[idx].discovered = true;
        }
        let node = &self.project.nodes[idx];
        let links: Vec<String> = self
            .links
            .get(idx)
            .map(|ls| {
                ls.iter()
                    .map(|&t| self.project.nodes[t].id_name.clone())
                    .collect()
            })
            .unwrap_or_default();
        let mut out = vec![
            format!("{} ({})", node.id_name, node.name),
            format!("  IP: {}", node.ip.clone().unwrap_or_else(|| "随机生成".into())),
            format!("  安全等级: {}", node.security),
            format!("  需要端口: {}", node.ports_needed_for_crack().unwrap_or(0)),
            format!("  Daemon: {}", if node.daemons.is_empty() { "—".into() } else { node.daemons.join(", ") }),
            format!("  连线: {}", if links.is_empty() { "—".into() } else { links.join(", ") }),
        ];
        if self.nodes[idx].crashed {
            out.push("  状态: 已崩溃（模拟）".into());
        }
        self.log("node", "info", format!("probe：{}", node.id_name), None);
        out
    }

    fn cmd_connect(&mut self, arg: &str) -> Vec<String> {
        if arg.is_empty() {
            return vec!["用法：connect <节点 id / 名称 / IP>".into()];
        }
        let Some(idx) = self.resolve_node(arg) else {
            return vec![format!("找不到节点：{arg}")];
        };
        if !self.nodes[idx].visible {
            return vec![format!(
                "节点 {} 尚未发现，无法连接（可先 scan / discover）",
                self.project.nodes[idx].id_name
            )];
        }
        self.nodes[idx].discovered = true;
        self.connected_node = Some(idx);
        let disp = self.node_display(idx);
        self.log("node", "ok", format!("connect：{disp}"), None);
        // OnConnect 条件可能依赖连接状态。
        self.settle();
        self.sync_goals();
        vec![format!("已连接：{disp}")]
    }

    fn cmd_missions(&self) -> Vec<String> {
        let mut out = vec!["任务列表：".to_string()];
        for m in &self.missions {
            let mark = if self.current_mission == Some(m.snap.index) {
                ">"
            } else {
                " "
            };
            let done = m.snap.goals.iter().filter(|g| g.done).count();
            out.push(format!(
                "{mark} #{idx} {state} · {id}（{file}）目标 {done}/{total} · next {next}",
                idx = m.snap.index,
                state = m.snap.state,
                id = m.snap.id,
                file = m.snap.file,
                done = done,
                total = m.snap.goals.len(),
                next = m.snap.next.clone().unwrap_or_else(|| "—".into()),
            ));
        }
        out
    }

    fn cmd_goals(&self) -> Vec<String> {
        let Some(mi) = self.current_mission else {
            return vec!["当前没有进行中的任务".into()];
        };
        let m = &self.missions[mi].snap;
        let mut out = vec![format!("当前任务：{}（{}）", m.id, m.file)];
        if m.goals.is_empty() {
            out.push("  （没有目标；可用 complete 强制完成）".into());
        }
        for (i, g) in m.goals.iter().enumerate() {
            let extra = [
                (!g.target.is_empty()).then(|| format!("target={}", g.target)),
                g.file.as_ref().map(|f| format!("file={f}")),
                g.path.as_ref().map(|p| format!("path={p}")),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
            out.push(format!(
                "  [{}] #{} {}{}",
                if g.done { "x" } else { " " },
                i + 1,
                g.kind,
                if extra.is_empty() { String::new() } else { format!(" · {extra}") }
            ));
        }
        out
    }

    fn cmd_goal(&mut self, arg: &str) -> Vec<String> {
        let Some(mi) = self.current_mission else {
            return vec!["当前没有进行中的任务".into()];
        };
        let Ok(n) = arg.trim().parse::<usize>() else {
            return vec!["用法：goal <目标序号>（从 1 开始）".into()];
        };
        let total = self.missions[mi].snap.goals.len();
        if n == 0 || n > total {
            return vec![format!("目标序号超出范围：1..={total}")];
        }
        let now = !self.missions[mi].snap.goals[n - 1].done;
        self.missions[mi].snap.goals[n - 1].done = now;
        self.log(
            "mission",
            "info",
            format!("目标 #{n} {}：{}", if now { "完成" } else { "取消完成" }, self.missions[mi].snap.id),
            Some((self.missions[mi].snap.file.clone(), self.missions[mi].snap.line, self.missions[mi].snap.col)),
        );
        let goal_kind = self.missions[mi].snap.goals[n - 1].kind.clone();
        let mut out = vec![format!("目标 #{n}（{goal_kind}）已{}", if now { "标记完成" } else { "取消完成" })];
        if now {
            self.update_flag_goals();
            if self.goals_ready(mi) {
                self.finish_mission(false);
                if let Some(cur) = self.current_mission {
                    out.push(format!("任务目标全部完成 → 已推进到：{}", self.missions[cur].snap.id));
                } else {
                    out.push("任务目标全部完成 → 主线已结束".into());
                }
            }
        }
        out
    }

    fn cmd_complete(&mut self) -> Vec<String> {
        let Some(mi) = self.current_mission else {
            return vec!["当前没有进行中的任务".into()];
        };
        for g in &mut self.missions[mi].snap.goals {
            g.done = true;
        }
        let id = self.missions[mi].snap.id.clone();
        self.log("command", "info", format!("强制完成任务：{id}"), None);
        self.finish_mission(true);
        match self.current_mission {
            Some(cur) => vec![format!("已强制完成 {id} → 当前任务：{}", self.missions[cur].snap.id)],
            None => vec![format!("已强制完成 {id} → 主线结束（没有后续任务）")],
        }
    }

    fn cmd_conditions(&self) -> Vec<String> {
        if self.conds.is_empty() {
            return vec!["当前没有待触发的条件（已全部触发或尚未加载条件动作文件）".into()];
        }
        let mut out = vec![format!("待触发条件（{} 条）：", self.conds.len())];
        for (i, c) in self.conds.iter().enumerate() {
            let missing = self.missing_flags_of(c);
            out.push(format!(
                "  #{} [{}] {} · {} 个动作 · {} @{}:{}",
                i,
                c.tag,
                c.label,
                c.actions.len(),
                self.cond_reason(c, &missing),
                c.doc,
                c.line
            ));
        }
        out
    }

    fn cmd_goto(&mut self, arg: &str) -> Vec<String> {
        let q = arg.trim();
        if q.is_empty() {
            return vec!["用法：goto <任务序号（#0 起）/ 任务 id / 文件路径>".into()];
        }
        let numeric = q.trim_start_matches('#').parse::<usize>().ok();
        let idx_opt: Option<usize> = if let Some(n) = numeric {
            if n < self.missions.len() {
                Some(n)
            } else {
                None
            }
        } else {
            self.missions
                .iter()
                .find(|m| {
                    m.snap.id.eq_ignore_ascii_case(q)
                        || m.snap.file.eq_ignore_ascii_case(q)
                        || basename(&m.snap.file).eq_ignore_ascii_case(q)
                })
                .map(|m| m.snap.index)
                .or_else(|| find_mission_by_raw(&self.project, q))
        };
        let Some(idx) = idx_opt else {
            return vec![format!("找不到任务：{q}（可用 missions 查看任务序号）")];
        };
        let target_id = self.missions[idx].snap.id.clone();
        let target_file = self.missions[idx].snap.file.clone();
        let target_line = self.missions[idx].snap.line;
        let target_col = self.missions[idx].snap.col;
        if self.current_mission == Some(idx) {
            return vec![format!("已经处于任务：{target_id}")];
        }
        if let Some(prev) = self.current_mission {
            if self.missions[prev].snap.state == "active" {
                self.missions[prev].snap.state = "pending".into();
            }
        }
        self.log(
            "command",
            "info",
            format!("goto：切换当前任务到 {target_id}"),
            Some((target_file, target_line, target_col)),
        );
        self.start_mission(idx);
        self.settle();
        self.sync_goals();
        let cur = self
            .current_mission
            .map(|i| self.missions[i].snap.id.clone())
            .unwrap_or_else(|| "无".into());
        vec![format!("已切换任务：{target_id}（当前任务：{cur}）")]
    }

    fn cmd_pending(&self) -> Vec<String> {
        if self.pending.is_empty() {
            return vec!["延迟队列为空".into()];
        }
        let mut out = vec!["延迟队列：".to_string()];
        let mut sorted: Vec<&PendingAct> = self.pending.iter().collect();
        sorted.sort_by_key(|p| (p.due_ms, p.order));
        for p in sorted {
            let in_ms = p.due_ms.saturating_sub(self.time_ms);
            out.push(format!(
                "  +{in_ms}ms（{}）{}  [{}:{}]",
                p.act.label,
                p.act.doc,
                p.act.line,
                p.act.col
            ));
        }
        out
    }

    fn parse_duration_ms(arg: &str) -> Option<u64> {
        let s = arg.trim();
        if s.is_empty() {
            return Some(1000);
        }
        if let Some(rest) = s.strip_suffix("ms") {
            return rest.trim().parse::<u64>().ok();
        }
        if let Some(rest) = s.strip_suffix('s') {
            let secs = rest.trim().parse::<f64>().ok()?;
            return Some((secs * 1000.0).round() as u64);
        }
        s.parse::<u64>().ok()
    }

    fn cmd_tick(&mut self, arg: &str) -> Vec<String> {
        let Some(ms) = Self::parse_duration_ms(arg) else {
            return vec!["用法：tick [ms|Ns]（如 tick 1000、tick 2s）".into()];
        };
        let before = self.time_ms;
        let fired = self.advance_time(ms);
        self.sync_goals();
        if fired == 0 {
            vec![format!(
                "时间推进 {ms}ms → {:.1}s（没有到期动作；延迟队列 {} 条）",
                self.time_ms as f64 / 1000.0,
                self.pending.len()
            )]
        } else {
            let now_s = self.time_ms as f64 / 1000.0;
            vec![format!(
                "时间推进 {}ms → {now_s:.1}s，触发 {fired} 个延迟动作（当前 {now_s:.1}s）",
                self.time_ms - before
            )]
        }
    }

    fn cmd_events(&self, arg: &str) -> Vec<String> {
        let n = arg.trim().parse::<usize>().unwrap_or(15).clamp(1, 100);
        let start = self.events.len().saturating_sub(n);
        self.events[start..]
            .iter()
            .map(|e| {
                let loc = if let Some(d) = &e.doc {
                    format!("  @{d}:{}:{}", e.line, e.col)
                } else {
                    String::new()
                };
                format!(
                    "[{:>7.2}s] {} {}{}",
                    e.time_ms as f64 / 1000.0,
                    e.level,
                    e.message,
                    loc
                )
            })
            .collect()
    }

    fn cmd_errors(&self) -> Vec<String> {
        if self.errors.is_empty() {
            return vec!["没有预览错误".into()];
        }
        self.errors
            .iter()
            .map(|e| {
                if let Some(d) = &e.doc {
                    format!("错误：{}  @{d}:{}:{}", e.message, e.line, e.col)
                } else {
                    format!("错误：{}", e.message)
                }
            })
            .collect()
    }

    // ---- snapshot ---------------------------------------------------------

    pub fn snapshot(&self) -> PreviewSnapshot {
        let nodes = self
            .project
            .nodes
            .iter()
            .enumerate()
            .map(|(idx, n)| {
                let st = &self.nodes[idx];
                let links = self
                    .links
                    .get(idx)
                    .map(|ls| ls.iter().map(|&t| self.project.nodes[t].id_name.clone()).collect())
                    .unwrap_or_default();
                let doc = self.project.doc_opt(n.doc).map(|d| d.rel_path.clone());
                let line = self
                    .project
                    .doc_opt(n.doc)
                    .map(|d| {
                        let el = d.cst.element(n.elem);
                        d.span(el.name_range).line_start
                    })
                    .unwrap_or(1);
                PreviewNode {
                    index: idx,
                    id: n.id_name.clone(),
                    name: n.name.clone(),
                    ip: n.ip.clone().unwrap_or_else(|| "随机".into()),
                    visible: st.visible,
                    discovered: st.discovered,
                    connected: self.connected_node == Some(idx),
                    crashed: st.crashed,
                    security: n.security,
                    ports_needed: n.ports_needed_for_crack().unwrap_or(0),
                    daemons: n.daemons.clone(),
                    links,
                    doc,
                    line,
                }
            })
            .collect();
        let mut pending: Vec<PreviewPending> = self
            .pending
            .iter()
            .map(|p| PreviewPending {
                due_ms: p.due_ms,
                in_ms: p.due_ms.saturating_sub(self.time_ms),
                label: p.act.label.clone(),
                doc: Some(p.act.doc.clone()),
                line: p.act.line,
            })
            .collect();
        pending.sort_by_key(|p| (p.due_ms, p.label.clone()));
        let (faction_name, rank, faction_value) = self
            .current_faction
            .as_ref()
            .and_then(|fid| self.factions.get(fid))
            .map(|f| {
                (
                    Some(f.name.clone()),
                    Some(compute_rank(f.player_value, f.needed)),
                    Some(f.player_value),
                )
            })
            .unwrap_or((None, None, None));
        let conditions: Vec<PreviewCondition> = self
            .conds
            .iter()
            .map(|c| {
                let missing_flags = self.missing_flags_of(c);
                let target_node = c.on_connect_target.map(|t| self.project.nodes[t].id_name.clone());
                let has_delay = c.actions.iter().any(|a| {
                    a.attr("Delay")
                        .and_then(|v| v.trim().parse::<f64>().ok())
                        .map(|d| d > 0.0)
                        .unwrap_or(false)
                });
                PreviewCondition {
                    tag: c.tag.clone(),
                    label: c.label.clone(),
                    file: c.doc.clone(),
                    line: c.line,
                    col: c.col,
                    required_flags: c.required_flags.clone(),
                    missing_flags,
                    target_node,
                    needs_mission_complete: c.needs_mission_complete,
                    action_count: c.actions.len(),
                    has_delay,
                    matches: self.cond_matches(c),
                    reason: {
                        let missing = self.missing_flags_of(c);
                        self.cond_reason(c, &missing)
                    },
                }
            })
            .collect();
        PreviewSnapshot {
            extension_name: self.project.info.name.clone(),
            root: self.project.root.display().to_string(),
            seed: self.seed,
            time_ms: self.time_ms,
            flags: self.flags.iter().cloned().collect(),
            current_faction: self.current_faction.clone(),
            current_faction_name: faction_name,
            rank,
            faction_value,
            connected_node: self.connected_node,
            current_mission: self.current_mission,
            mission_complete: self.mission_complete,
            missions: self.missions.iter().map(|m| m.snap.clone()).collect(),
            nodes,
            pending,
            conditions,
            active_conditions: self.conds.len(),
            log: self.events.clone(),
            errors: self.errors.clone(),
            notes: self.notes.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hnx_schema::Schema;
    use std::fs;
    use std::path::Path;

    fn write(root: &Path, rel: &str, content: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }

    fn demo_project() -> (tempfile::TempDir, Project) {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "ExtensionInfo.xml",
            r#"<HacknetExtension>
  <Name>PreviewDemo</Name>
  <StartingVisibleNodes>playerComp, advComp</StartingVisibleNodes>
  <StartingMission>Missions/m1.xml</StartingMission>
  <StartingActions>Actions/start.xml</StartingActions>
  <Factions><Faction>Factions/demo.xml</Faction></Factions>
</HacknetExtension>"#,
        );
        write(
            dir.path(),
            "Nodes/player.xml",
            r#"<Computer id="playerComp" name="player" ip="10.0.0.1" security="1" type="1">
  <portsNeededForCrack>0</portsNeededForCrack>
  <link target="advComp"/>
  <Admin>true</Admin>
</Computer>"#,
        );
        write(
            dir.path(),
            "Nodes/adv.xml",
            r#"<Computer id="advComp" name="adv" ip="10.0.0.2" security="2" type="1">
  <portsNeededForCrack>1</portsNeededForCrack>
  <PortHack>true</PortHack>
  <link target="playerComp"/>
</Computer>"#,
        );
        write(
            dir.path(),
            "Factions/demo.xml",
            r#"<Faction id="demo" name="Demo Faction" neededVal="100"/>"#,
        );
        write(
            dir.path(),
            "Missions/m1.xml",
            r#"<mission id="m1">
  <goals><goal type="flag" target="done"/></goals>
  <nextMission>m2</nextMission>
  <missionStart val="1">addFlags:started</missionStart>
  <missionEnd val="1">addFlags:ended</missionEnd>
</mission>"#,
        );
        write(
            dir.path(),
            "Missions/m2.xml",
            r#"<mission id="m2">
  <goals><goal type="getstring" target="needle"/></goals>
  <nextMission>NONE</nextMission>
</mission>"#,
        );
        write(
            dir.path(),
            "Actions/start.xml",
            r#"<ConditionalActions>
  <Instantly>
    <RunFunction FunctionName="addFlags:booted" FunctionValue="0" />
    <RunFunction FunctionName="addFlags:later" FunctionValue="0" Delay="1" DelayHost="playerComp" />
  </Instantly>
  <HasFlags requiredFlags="booted">
    <RunFunction FunctionName="addFlags:done" FunctionValue="0" />
  </HasFlags>
  <OnConnect target="advComp">
    <RunFunction FunctionName="setFaction:demo" FunctionValue="0" />
    <RunFunction FunctionName="addRank" FunctionValue="20" />
    <RunFunction FunctionName="addFlags:connected_adv" FunctionValue="0" />
  </OnConnect>
  <HasFlags requiredFlags="never_set">
    <RunFunction FunctionName="addFlags:never_fired" FunctionValue="0" />
  </HasFlags>
</ConditionalActions>"#,
        );
        let project = Project::load(dir.path(), Schema::embedded());
        (dir, project)
    }

    #[test]
    fn boot_runs_conditions_and_auto_advances_flag_goal() {
        let (_dir, project) = demo_project();
        let s = PreviewSession::start(project, 1);
        let snap = s.snapshot();
        assert!(snap.flags.contains(&"booted".to_string()));
        assert!(snap.flags.contains(&"done".to_string()));
        assert!(snap.flags.contains(&"started".to_string()));
        assert!(snap.flags.contains(&"ended".to_string()));
        // m1 goal(flag done) became true -> auto finished m1 -> m2 active
        assert_eq!(snap.missions[0].state, "completed");
        assert_eq!(snap.missions[1].state, "active");
        assert_eq!(snap.current_mission, Some(1));
        assert!(snap.nodes[0].visible);
        assert!(snap.nodes[1].visible);
        // one delayed action pending at +1000ms
        assert_eq!(snap.pending.len(), 1);
        assert_eq!(snap.pending[0].in_ms, 1000);
        assert!(snap.log.iter().any(|e| e.kind == "condition"));
    }

    #[test]
    fn tick_fires_delayed_actions_and_connect_triggers_onconnect() {
        let (_dir, project) = demo_project();
        let mut s = PreviewSession::start(project, 1);
        let out = s.command("tick 1000");
        assert!(out.output.iter().any(|l| l.contains("触发 1 个延迟动作")));
        let snap = s.snapshot();
        assert!(snap.flags.contains(&"later".to_string()));
        assert_eq!(snap.time_ms, 1000);
        assert!(snap.pending.is_empty());

        let out = s.command("connect advComp");
        assert!(out.output.iter().any(|l| l.contains("已连接")));
        let snap = out.snapshot;
        assert!(snap.flags.contains(&"connected_adv".to_string()));
        assert_eq!(snap.current_faction.as_deref(), Some("demo"));
        assert_eq!(snap.faction_value, Some(20));
        assert_eq!(snap.rank, Some(4));
        let adv_idx = snap
            .nodes
            .iter()
            .find(|n| n.id == "advComp")
            .map(|n| n.index)
            .unwrap();
        assert_eq!(snap.connected_node, Some(adv_idx));
    }

    #[test]
    fn manual_goal_and_complete_advance_missions() {
        let (_dir, project) = demo_project();
        let mut s = PreviewSession::start(project, 1);
        let r = s.command("goals");
        assert!(r.output.iter().any(|l| l.contains("getstring")));
        let r = s.command("goal 1");
        assert!(r.output.iter().any(|l| l.contains("主线已结束")) || r.output.iter().any(|l| l.contains("已推进")));
        let snap = r.snapshot;
        assert_eq!(snap.missions[1].state, "completed");
        assert_eq!(snap.current_mission, None);
    }

    #[test]
    fn commands_scan_probe_flags_and_errors() {
        let (_dir, project) = demo_project();
        let mut s = PreviewSession::start(project, 1);
        let r = s.command("nodes");
        assert!(r.output.len() >= 3);
        let r = s.command("probe advComp");
        assert!(r.output.iter().any(|l| l.contains("10.0.0.2")));
        let r = s.command("flag manual_flag");
        assert!(r.output.iter().any(|l| l.contains("manual_flag")));
        let r = s.command("unflag manual_flag");
        assert!(r.output.iter().any(|l| l.contains("已移除")));
        let r = s.command("cmd addFlags:raw_flag");
        assert!(r.snapshot.flags.contains(&"raw_flag".to_string()));
        let r = s.command("tick 2s");
        assert!(r.snapshot.time_ms >= 2000);
        let r = s.command("help");
        assert!(r.output.len() > 8);
        let r = s.command("does_not_exist");
        assert!(r.output[0].contains("未知命令"));
    }

    #[test]
    fn start_at_mission_skips_starting_mission_and_reports_conditions() {
        let (_dir, project) = demo_project();
        let mut s = PreviewSession::start_at(project, 1, Some(1));
        let snap = s.snapshot();
        assert_eq!(snap.current_mission, Some(1));
        assert_eq!(snap.missions[1].state, "active");
        assert_eq!(snap.missions[0].state, "pending");
        // m1 的 missionStart/missionEnd 没有执行
        assert!(!snap.flags.contains(&"started".to_string()));
        assert!(!snap.flags.contains(&"ended".to_string()));
        // StartingActions 仍然加载并触发
        assert!(snap.flags.contains(&"booted".to_string()));
        assert!(snap.flags.contains(&"done".to_string()));
        assert!(!snap.flags.contains(&"never_fired".to_string()));
        // 待触发条件：OnConnect(advComp) + HasFlags(never_set)
        assert_eq!(snap.conditions.len(), 2);
        let hf = snap
            .conditions
            .iter()
            .find(|c| c.tag == "HasFlags")
            .unwrap();
        assert_eq!(hf.missing_flags, vec!["never_set".to_string()]);
        assert!(hf.reason.contains("等待 flag"));
        let oc = snap
            .conditions
            .iter()
            .find(|c| c.tag == "OnConnect")
            .unwrap();
        assert_eq!(oc.target_node.as_deref(), Some("advComp"));
        assert!(oc.reason.contains("等待连接节点"));
        assert!(!oc.matches);
        // 命令也能输出条件及原因
        let r = s.command("conditions");
        assert!(r.output.iter().any(|l| l.contains("never_set")));
        assert!(r.output.iter().any(|l| l.contains("等待连接节点")));
        // 连上节点后 OnConnect 条件被消耗
        let r = s.command("connect advComp");
        assert_eq!(r.snapshot.conditions.len(), 1);
        assert!(r.snapshot.flags.contains(&"connected_adv".to_string()));
    }

    #[test]
    fn goto_command_switches_or_reports_missing() {
        let (_dir, project) = demo_project();
        let mut s = PreviewSession::start(project, 1);
        let r = s.command("goto nope");
        assert!(r.output[0].contains("找不到任务"));
        let r = s.command("goto 1");
        assert!(r.output[0].contains("已经处于任务"));
        let r = s.command("goto m2");
        assert!(r.output[0].contains("已经处于任务"));
        // 强制切回 m1：标志 done 已在 flag 中，m1 的 flag 目标立即完成并推进回 m2
        let r = s.command("goto 0");
        assert!(r.output[0].contains("已切换任务"));
        assert_eq!(r.snapshot.current_mission, Some(1));
        assert_eq!(r.snapshot.missions[0].state, "completed");
    }

    #[test]
    fn missing_starting_targets_are_reported_as_errors() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "ExtensionInfo.xml",
            r#"<HacknetExtension><Name>Broken</Name><StartingMission>Missions/nope.xml</StartingMission><StartingActions>Actions/nope.xml</StartingActions></HacknetExtension>"#,
        );
        let project = Project::load(dir.path(), Schema::embedded());
        let mut s = PreviewSession::start(project, 1);
        let snap = s.snapshot();
        assert!(snap.errors.iter().any(|e| e.message.contains("StartingMission")));
        assert!(snap.errors.iter().any(|e| e.message.contains("StartingActions")));
        assert_eq!(s.command("errors").output.len(), 2);
    }

    #[test]
    fn workspace_preview_roundtrip_uses_unsaved_overlay() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "ExtensionInfo.xml",
            r#"<HacknetExtension><Name>WsPrev</Name></HacknetExtension>"#,
        );
        let ws = crate::Workspace::open(dir.path()).unwrap();
        let project = ws.project_with(None, &BTreeMap::new());
        let s = PreviewSession::start(project, 1);
        let snap = s.snapshot();
        assert_eq!(snap.extension_name.as_deref(), Some("WsPrev"));
        assert!(snap.log.iter().any(|e| e.message.contains("未配置 StartingMission")));
    }
}
