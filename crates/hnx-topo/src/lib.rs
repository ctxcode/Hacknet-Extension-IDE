//! Topology + three-layer chain (`Mission -> Condition/Action -> Target node`).
//!
//! Structural edges come strictly from `hnx-model` semantic records, which in
//! turn follow the real game resolution rules:
//! - `<link target>`        -> immediate, `Programs.getComputer` first match
//! - `<dlink target>`       -> `postAllLoadedActions` phase, same matching
//! - `<positionNear target>`-> layout-only (not a connection)
//! - `<ExternalCounterpart>` -> external endpoint, not a netMap node
//! Unresolved references are reported separately (the game silently ignores
//! them), so the UI can draw dashed placeholders and jump to the XML line.

use hnx_diag::{analyze, Severity};
use hnx_model::{
    DocKind, Document, MissionRecord, NodeRecord, Project, Resolution, MatchField,
};
use hnx_schema::Schema;
use hnx_text::{FileId, Span, TextRange};
use hnx_xml::Element;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Debug, thiserror::Error)]
pub enum TopoError {
    #[error("mission not found: {0}")]
    MissionNotFound(String),
    #[error("node not found: {0}")]
    NodeNotFound(String),
}

// ---------------------------------------------------------------------------
// Topology types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Topology {
    pub nodes: Vec<TopoNode>,
    pub edges: Vec<TopoEdge>,
    pub externals: Vec<ExternalEndpoint>,
    pub unresolved: Vec<UnresolvedRef>,
    pub summary: TopoSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopoSummary {
    pub node_count: usize,
    pub edge_count: usize,
    pub link_count: usize,
    pub dlink_count: usize,
    pub position_near_count: usize,
    pub external_count: usize,
    pub unresolved_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    PlayerComp,
    IspComp,
    MailServer,
    Empty,
    Computer,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopoNode {
    pub index: usize,
    pub key: String,
    pub id_name: String,
    pub name: String,
    /// Explicit `ip` attribute. `None` means the game generates a random IP.
    pub ip: Option<String>,
    pub doc: String,
    pub span: Span,
    pub kind: NodeKind,
    pub daemons: Vec<String>,
    pub ports_needed_for_crack: Option<i64>,
    /// Missions whose goal/action scope references this node (heuristic, see README).
    pub missions: Vec<String>,
    pub factions: Vec<String>,
    pub out_degree: usize,
    pub in_degree: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeKind {
    Link,
    #[serde(rename = "dlink")]
    DLink,
    PositionNear,
    External,
}

impl EdgeKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            EdgeKind::Link => "link",
            EdgeKind::DLink => "dlink",
            EdgeKind::PositionNear => "position_near",
            EdgeKind::External => "external",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolvePhase {
    Immediate,
    PostAllLoaded,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopoEdge {
    pub id: usize,
    pub from: usize,
    pub to: usize,
    pub kind: EdgeKind,
    pub raw: String,
    pub doc: String,
    pub span: Span,
    pub phase: ResolvePhase,
    pub matched_by: MatchField,
    /// Other nodes that also match `raw` but are shadowed by the first hit.
    pub shadowed: Vec<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalEndpoint {
    pub owner: usize,
    pub owner_key: String,
    /// `id` attribute: external server name (input of getIPForServerName).
    pub server: Option<String>,
    /// `name` attribute: endpoint idName.
    pub endpoint_name: Option<String>,
    pub doc: String,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnresolvedRef {
    pub from: usize,
    pub from_key: String,
    pub kind: EdgeKind,
    pub attr: String,
    pub raw: String,
    pub phase: ResolvePhase,
    pub is_layout: bool,
    pub doc: String,
    pub span: Span,
    pub reason: String,
    /// Other nodes that share the same ip/id/name (ambiguity), if any.
    pub duplicates: Vec<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopoQuery {
    /// "forward" | "reverse" | "both"
    pub view: String,
    /// Node key (ip / idName / name) to focus on.
    pub focus: Option<String>,
    /// Mission id or path; limits nodes to those attributed to the mission.
    pub mission: Option<String>,
    /// Faction id; limits nodes to missions whose logic calls setFaction:<id>.
    pub faction: Option<String>,
    /// Hop limit from focus; 0 = unlimited.
    pub depth: usize,
    pub include_position_near: bool,
    pub hide_isolated: bool,
}

impl Default for TopoQuery {
    fn default() -> Self {
        Self {
            view: "both".into(),
            focus: None,
            mission: None,
            faction: None,
            depth: 0,
            include_position_near: true,
            hide_isolated: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopoView {
    pub direction: String,
    pub focus: Option<usize>,
    pub focused_key: Option<String>,
    pub nodes: Vec<TopoNode>,
    pub edges: Vec<TopoEdge>,
    pub externals: Vec<ExternalEndpoint>,
    pub unresolved: Vec<UnresolvedRef>,
    pub warnings: Vec<String>,
    pub note: String,
}

#[derive(Debug, Clone, Default)]
pub struct MissionScope {
    pub mission_index: usize,
    pub key: String,
    pub nodes: BTreeSet<usize>,
    pub factions: BTreeSet<String>,
    pub logic_docs: Vec<FileId>,
}

// ---------------------------------------------------------------------------
// Build
// ---------------------------------------------------------------------------

pub fn build_topology(project: &Project) -> Topology {
    let scopes = mission_scopes(project);
    let mut node_missions: Vec<BTreeSet<String>> = vec![BTreeSet::new(); project.nodes.len()];
    let mut node_factions: Vec<BTreeSet<String>> = vec![BTreeSet::new(); project.nodes.len()];
    for scope in &scopes {
        for &n in &scope.nodes {
            if let Some(set) = node_missions.get_mut(n) {
                set.insert(scope.key.clone());
                for f in &scope.factions {
                    node_factions[n].insert(f.clone());
                }
            }
        }
    }

    let nodes: Vec<TopoNode> = project
        .nodes
        .iter()
        .enumerate()
        .map(|(idx, n)| {
            let doc = project.doc(n.doc);
            let root = doc.cst.element(n.elem);
            TopoNode {
                index: idx,
                key: format!("{}#{}", n.id_name, idx),
                id_name: n.id_name.clone(),
                name: n.name.clone(),
                ip: n.ip.clone(),
                doc: doc.rel_path.clone(),
                span: doc.span(root.name_range),
                kind: node_kind(n),
                daemons: n.daemons.clone(),
                ports_needed_for_crack: n.ports_needed_for_crack(),
                missions: node_missions[idx].iter().cloned().collect(),
                factions: node_factions[idx].iter().cloned().collect(),
                out_degree: 0,
                in_degree: 0,
            }
        })
        .collect();

    let mut edges = Vec::new();
    let mut unresolved = Vec::new();
    let mut externals = Vec::new();

    for (idx, n) in project.nodes.iter().enumerate() {
        let doc = project.doc(n.doc);
        for r in &n.refs {
            let kind = match r.rel.as_str() {
                "link" => EdgeKind::Link,
                "dlink" => EdgeKind::DLink,
                "position_near" => EdgeKind::PositionNear,
                _ => continue,
            };
            let phase = if r.phase == "immediate" {
                ResolvePhase::Immediate
            } else {
                ResolvePhase::PostAllLoaded
            };
            let span = doc.span(r.target_range);
            let resolution = if r.raw.is_empty() {
                Resolution {
                    node: None,
                    matched_by: None,
                    duplicates: vec![],
                }
            } else {
                project.resolve_computer(&r.raw)
            };
            match resolution.node {
                Some(to) => edges.push(TopoEdge {
                    id: edges.len(),
                    from: idx,
                    to,
                    kind,
                    raw: r.raw.clone(),
                    doc: doc.rel_path.clone(),
                    span,
                    phase,
                    matched_by: resolution.matched_by.unwrap_or(MatchField::IdName),
                    shadowed: resolution.duplicates,
                }),
                None => {
                    let reason = if r.raw.is_empty() {
                        "target 属性缺失或为空".to_string()
                    } else if !resolution.duplicates.is_empty() {
                        format!("未命中任何节点（存在同名/IP 的其他节点但无法匹配）")
                    } else {
                        "工程内没有 ip / idName / name 匹配的节点".to_string()
                    };
                    unresolved.push(UnresolvedRef {
                        from: idx,
                        from_key: nodes[idx].key.clone(),
                        kind,
                        attr: r.attr.clone(),
                        raw: r.raw.clone(),
                        phase,
                        is_layout: kind == EdgeKind::PositionNear,
                        doc: doc.rel_path.clone(),
                        span,
                        reason,
                        duplicates: resolution.duplicates,
                    });
                }
            }
        }
        for ext in &n.externals {
            externals.push(ExternalEndpoint {
                owner: idx,
                owner_key: nodes[idx].key.clone(),
                server: ext.id_attr.clone().filter(|v| !v.trim().is_empty()),
                endpoint_name: ext.name_attr.clone().filter(|v| !v.trim().is_empty()),
                doc: doc.rel_path.clone(),
                span: doc.span(ext.range),
            });
        }
    }

    let link_count = edges.iter().filter(|e| e.kind == EdgeKind::Link).count();
    let dlink_count = edges.iter().filter(|e| e.kind == EdgeKind::DLink).count();
    let position_near_count = edges
        .iter()
        .filter(|e| e.kind == EdgeKind::PositionNear)
        .count();

    Topology {
        summary: TopoSummary {
            node_count: nodes.len(),
            edge_count: edges.len(),
            link_count,
            dlink_count,
            position_near_count,
            external_count: externals.len(),
            unresolved_count: unresolved.len(),
        },
        nodes,
        edges,
        externals,
        unresolved,
    }
}

fn node_kind(n: &NodeRecord) -> NodeKind {
    match n.id_lower().as_str() {
        "playercomp" => NodeKind::PlayerComp,
        "ispcomp" => NodeKind::IspComp,
        _ if n.has_daemon("mailServer") || n.id_lower() == "jmail" => NodeKind::MailServer,
        _ if n.comp_type.trim().eq_ignore_ascii_case("empty") || n.comp_type.trim() == "4" => {
            NodeKind::Empty
        }
        _ => NodeKind::Computer,
    }
}

// ---------------------------------------------------------------------------
// Query (forward / reverse views, filters)
// ---------------------------------------------------------------------------

pub fn query_topology(project: &Project, topo: &Topology, q: &TopoQuery) -> TopoView {
    let mut warnings = Vec::new();
    let mut allowed: BTreeSet<usize> = (0..topo.nodes.len()).collect();

    // Mission / faction filters (heuristic attribution, see MissionScope).
    let scopes = mission_scopes(project);
    if let Some(mq) = &q.mission {
        match find_mission_index(project, mq) {
            Some(mi) => {
                if let Some(scope) = scopes.iter().find(|s| s.mission_index == mi) {
                    allowed = scope.nodes.clone();
                } else {
                    allowed.clear();
                }
            }
            None => {
                warnings.push(format!("未找到任务 `{mq}`；过滤结果为空"));
                allowed.clear();
            }
        }
    }
    if let Some(fq) = &q.faction {
        let f_lower = fq.to_ascii_lowercase();
        let mut faction_nodes = BTreeSet::new();
        let mut matched_any = false;
        for scope in &scopes {
            if scope
                .factions
                .iter()
                .any(|f| f.to_ascii_lowercase() == f_lower)
            {
                matched_any = true;
                faction_nodes.extend(scope.nodes.iter().copied());
            }
        }
        allowed = allowed.intersection(&faction_nodes).copied().collect();
        if !matched_any {
            warnings.push(format!(
                "没有任何任务逻辑调用 setFaction:/addRankFaction:{fq}；Faction 归属按任务逻辑推断，可能为空"
            ));
        }
    }

    let kind_allowed = |kind: EdgeKind| q.include_position_near || kind != EdgeKind::PositionNear;
    let edge_ok = |e: &TopoEdge| {
        kind_allowed(e.kind) && allowed.contains(&e.from) && allowed.contains(&e.to)
    };

    let focus_idx = q.focus.as_ref().and_then(|f| {
        let r = project.resolve_computer(f);
        if r.node.is_none() {
            warnings.push(format!("focus 节点 `{f}` 未找到"));
        }
        r.node.filter(|n| allowed.contains(n))
    });

    let direction = q.view.to_ascii_lowercase();
    let mut visited: BTreeSet<usize> = match direction.as_str() {
        "forward" | "reverse" if focus_idx.is_some() => {
            let start = focus_idx.unwrap();
            let mut seen = BTreeSet::new();
            let mut queue = VecDeque::new();
            seen.insert(start);
            queue.push_back((start, 0usize));
            while let Some((cur, dist)) = queue.pop_front() {
                if q.depth > 0 && dist >= q.depth {
                    continue;
                }
                let nexts: Vec<usize> = topo
                    .edges
                    .iter()
                    .filter(|e| edge_ok(e))
                    .filter_map(|e| {
                        if direction == "forward" && e.from == cur {
                            Some(e.to)
                        } else if direction == "reverse" && e.to == cur {
                            Some(e.from)
                        } else {
                            None
                        }
                    })
                    .collect();
                for nxt in nexts {
                    if seen.insert(nxt) {
                        queue.push_back((nxt, dist + 1));
                    }
                }
            }
            seen
        }
        _ => allowed.clone(),
    };

    let mut edges: Vec<TopoEdge> = topo
        .edges
        .iter()
        .filter(|e| edge_ok(e))
        .filter(|e| {
            if focus_idx.is_some() && matches!(direction.as_str(), "forward" | "reverse") {
                visited.contains(&e.from) && visited.contains(&e.to)
            } else {
                true
            }
        })
        .cloned()
        .collect();

    if q.hide_isolated || focus_idx.is_some() {
        // Drop nodes without any edge inside this view (except an explicit focus).
        let mut connected: BTreeSet<usize> = BTreeSet::new();
        for e in &edges {
            connected.insert(e.from);
            connected.insert(e.to);
        }
        visited.retain(|n| connected.contains(n) || Some(*n) == focus_idx);
        // For focus views, remove edges whose endpoints disappeared (none by construction),
        // but recompute to keep consistency.
        edges.retain(|e| visited.contains(&e.from) && visited.contains(&e.to));
    }

    let mut nodes: Vec<TopoNode> = visited
        .iter()
        .filter_map(|&idx| topo.nodes.get(idx).cloned())
        .map(|mut n| {
            n.out_degree = edges.iter().filter(|e| e.from == n.index).count();
            n.in_degree = edges.iter().filter(|e| e.to == n.index).count();
            n
        })
        .collect();
    nodes.sort_by_key(|n| n.index);

    let node_set: BTreeSet<usize> = nodes.iter().map(|n| n.index).collect();
    let unresolved: Vec<UnresolvedRef> = topo
        .unresolved
        .iter()
        .filter(|u| node_set.contains(&u.from))
        .filter(|u| q.include_position_near || !u.is_layout)
        .cloned()
        .collect();
    let externals: Vec<ExternalEndpoint> = topo
        .externals
        .iter()
        .filter(|e| node_set.contains(&e.owner))
        .cloned()
        .collect();

    let direction_label = match direction.as_str() {
        "forward" => "forward",
        "reverse" => "reverse",
        _ => "both",
    }
    .to_string();

    TopoView {
        direction: direction_label,
        focus: focus_idx,
        focused_key: focus_idx.and_then(|i| Some(topo.nodes.get(i)?.key.clone())),
        nodes,
        edges,
        externals,
        unresolved,
        warnings,
        note: "Edges are resolved with Programs.getComputer (first ip/idName/name hit). dlink/positionNear are deferred to postAllLoadedActions; positionNear is layout only and unresolved targets are silently ignored by the game.".into(),
    }
}

// ---------------------------------------------------------------------------
// Mission attribution (heuristic scope for filters)
// ---------------------------------------------------------------------------

pub fn mission_key(project: &Project, m: &MissionRecord) -> String {
    m.id_attr
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| project.doc(m.doc).rel_path.clone())
}

pub fn find_mission_index(project: &Project, query: &str) -> Option<usize> {
    let q = query.trim().replace('\\', "/");
    let q_trim = q.trim_start_matches("./");
    project.missions.iter().position(|m| {
        let rel = &project.doc(m.doc).rel_path;
        let base = rel.rsplit('/').next().unwrap_or(rel);
        m.id_attr.as_deref() == Some(q_trim)
            || rel.eq_ignore_ascii_case(q_trim)
            || base.eq_ignore_ascii_case(q_trim)
            || rel.eq_ignore_ascii_case(&format!("Missions/{q_trim}"))
            || q_trim
                .strip_prefix("Missions/")
                .map(|rest| rel.eq_ignore_ascii_case(rest))
                .unwrap_or(false)
    })
}

pub fn resolve_doc_by_rel(project: &Project, raw: &str) -> Option<FileId> {
    let trimmed = raw.trim().replace('\\', "/");
    let trimmed = trimmed.trim_start_matches("./").trim_start_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let basename = lower.rsplit('/').next().unwrap_or(&lower);
    project
        .docs
        .iter()
        .find(|d| d.rel_path.eq_ignore_ascii_case(&lower))
        .or_else(|| {
            project.docs.iter().find(|d| {
                d.rel_path
                    .to_ascii_lowercase()
                    .ends_with(&format!("/{lower}"))
            })
        })
        .or_else(|| {
            project.docs.iter().find(|d| {
                matches!(d.kind, DocKind::ConditionalActions | DocKind::Mission)
                    && d.rel_path
                        .rsplit('/')
                        .next()
                        .map(|b| b.eq_ignore_ascii_case(basename))
                        .unwrap_or(false)
            })
        })
        .map(|d| d.id)
}

/// Discover all ConditionalActions files reachable from a mission:
/// StartingActions, `loadConditionalActions:<path>` commands in missionStart /
/// missionEnd, and `AddConditionalActions Filepath=` actions (transitively).
pub fn mission_logic_docs(project: &Project, m: &MissionRecord) -> (Vec<FileId>, BTreeSet<String>) {
    let mut files: Vec<FileId> = Vec::new();
    let mut factions: BTreeSet<String> = BTreeSet::new();
    let mut queue: VecDeque<FileId> = VecDeque::new();
    let mut seen: BTreeSet<u32> = BTreeSet::new();

    let push_file = |fid: Option<FileId>,
                         queue: &mut VecDeque<FileId>,
                         seen: &mut BTreeSet<u32>,
                         files: &mut Vec<FileId>| {
        if let Some(fid) = fid {
            if seen.insert(fid.0) {
                files.push(fid);
                queue.push_back(fid);
            }
        }
    };

    if let Some(start_actions) = project.info.starting_actions.as_deref() {
        push_file(
            resolve_doc_by_rel(project, start_actions),
            &mut queue,
            &mut seen,
            &mut files,
        );
    }

    let doc = project.doc(m.doc);
    for elem_id in [m.mission_start_elem, m.mission_end_elem].into_iter().flatten() {
        let elem = doc.cst.element(elem_id);
        let text = elem.text(&doc.text);
        let text = text.trim();
        if let Some(path) = text.strip_prefix("loadConditionalActions:") {
            push_file(
                resolve_doc_by_rel(project, path),
                &mut queue,
                &mut seen,
                &mut files,
            );
        }
        if let Some(f) = faction_command(text) {
            factions.insert(f);
        }
    }

    let schema = &project.schema;
    while let Some(fid) = queue.pop_front() {
        let fdoc = project.doc(fid);
        for elem in &fdoc.cst.elements {
            if elem.name == "RunFunction" {
                if let Some(fname) = elem.attr_value("FunctionName", &fdoc.text) {
                    if let Some(f) = faction_command(fname.trim()) {
                        factions.insert(f);
                    }
                }
            }
            if !schema.actions.contains_key(&elem.name) {
                continue;
            }
            if elem.name == "AddConditionalActions" {
                if let Some(path) = elem.attr_value("Filepath", &fdoc.text) {
                    push_file(
                        resolve_doc_by_rel(project, &path),
                        &mut queue,
                        &mut seen,
                        &mut files,
                    );
                }
            }
        }
    }
    (files, factions)
}

fn faction_command(cmd: &str) -> Option<String> {
    for prefix in ["setFaction:", "addRankFaction:"] {
        if let Some(rest) = cmd.strip_prefix(prefix) {
            let f = rest.trim();
            if !f.is_empty() {
                return Some(f.to_string());
            }
        }
    }
    None
}

/// Attributes that may reference a Computer node in actions.
pub const ACTION_NODE_ATTRS: &[&str] = &[
    "TargetComp",
    "Target",
    "DelayHost",
    "SourceComp",
    "DestComp",
];

pub fn mission_scopes(project: &Project) -> Vec<MissionScope> {
    project
        .missions
        .iter()
        .enumerate()
        .map(|(idx, m)| {
            let mut nodes: BTreeSet<usize> = BTreeSet::new();
            let (logic_docs, factions) = mission_logic_docs(project, m);

            for goal in &m.goals {
                if let Some(target) = &goal.target {
                    if let Some(n) = project.resolve_computer(target).node {
                        nodes.insert(n);
                    }
                }
            }
            let schema = &project.schema;
            for fid in &logic_docs {
                let doc = project.doc(*fid);
                for elem in &doc.cst.elements {
                    if !schema.actions.contains_key(&elem.name) {
                        continue;
                    }
                    for attr in ACTION_NODE_ATTRS {
                        if let Some(raw) = elem.attr_value(attr, &doc.text) {
                            let raw = raw.trim();
                            if !raw.is_empty() {
                                if let Some(n) = project.resolve_computer(raw).node {
                                    nodes.insert(n);
                                }
                            }
                        }
                    }
                }
            }
            MissionScope {
                mission_index: idx,
                key: mission_key(project, m),
                nodes,
                factions,
                logic_docs,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Three-layer chain: Mission -> Condition/Action -> Target node
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChainView {
    pub mission: String,
    pub mission_file: String,
    pub layers: ChainLayers,
    pub links: Vec<ChainLink>,
    pub risk_marks: Vec<RiskMark>,
    pub warnings: Vec<String>,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChainLayers {
    pub missions: Vec<ChainItem>,
    pub logic: Vec<ChainItem>,
    pub targets: Vec<ChainItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChainItem {
    pub id: String,
    pub layer: String,
    pub kind: String,
    pub label: String,
    pub doc: String,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChainLink {
    pub from: String,
    pub to: String,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RiskMark {
    pub item_id: String,
    pub code: String,
    pub severity: String,
    pub confidence: String,
    pub message: String,
    pub span: Span,
}

struct ChainBuilder<'a> {
    project: &'a Project,
    layers: ChainLayers,
    links: Vec<ChainLink>,
    warnings: Vec<String>,
    /// item id -> (doc, full byte range) for diagnostic attachment
    item_ranges: BTreeMap<String, (FileId, u32, u32)>,
    target_items: BTreeMap<usize, String>,
    visited_docs: BTreeSet<(FileId, String)>,
}

impl<'a> ChainBuilder<'a> {
    fn new(project: &'a Project) -> Self {
        Self {
            project,
            layers: ChainLayers {
                missions: vec![],
                logic: vec![],
                targets: vec![],
            },
            links: vec![],
            warnings: vec![],
            item_ranges: BTreeMap::new(),
            target_items: BTreeMap::new(),
            visited_docs: BTreeSet::new(),
        }
    }

    fn add_item(&mut self, layer: &str, id: String, kind: &str, label: String, doc: &Document, head: TextRange, full: TextRange) -> String {
        let item = ChainItem {
            id: id.clone(),
            layer: layer.to_string(),
            kind: kind.to_string(),
            label,
            doc: doc.rel_path.clone(),
            span: doc.span(head),
        };
        match layer {
            "mission" => self.layers.missions.push(item),
            "logic" => self.layers.logic.push(item),
            _ => self.layers.targets.push(item),
        }
        self.item_ranges.insert(id.clone(), (doc.id, full.start, full.end));
        id
    }

    fn add_link(&mut self, from: &str, to: &str, kind: &str) {
        if from == to {
            return;
        }
        if self
            .links
            .iter()
            .any(|l| l.from == from && l.to == to && l.kind == kind)
        {
            return;
        }
        self.links.push(ChainLink {
            from: from.to_string(),
            to: to.to_string(),
            kind: kind.to_string(),
        });
    }

    fn target_node_item(&mut self, node_idx: usize) -> String {
        if let Some(id) = self.target_items.get(&node_idx) {
            return id.clone();
        }
        let node = &self.project.nodes[node_idx];
        let doc = self.project.doc(node.doc);
        let root = doc.cst.element(node.elem);
        let id = format!("node:{node_idx}");
        let ip = node.ip.as_deref().unwrap_or("(random ip)");
        let label = format!("{}  [{} · {}]", node.id_name, node.name, ip);
        let full = root.full_range();
        let item_id = self.add_item("target", id, "node", label, doc, root.name_range, full);
        self.target_items.insert(node_idx, item_id.clone());
        item_id
    }

    fn add_logic_file(
        &mut self,
        doc_id: FileId,
        parent_item: &str,
        link_kind: &str,
        depth: usize,
    ) {
        if depth > 8 {
            self.warnings
                .push("AddConditionalActions 嵌套超过 8 层，已停止展开".into());
            return;
        }
        let key = (doc_id, parent_item.to_string());
        if !self.visited_docs.insert(key) {
            return;
        }
        let project = self.project;
        let doc = project.doc(doc_id);
        let schema: &Schema = &project.schema;
        let root = match doc.root() {
            Some(r) => r,
            None => {
                self.warnings
                    .push(format!("{} 没有根元素，无法展开条件动作", doc.rel_path));
                return;
            }
        };
        let mut child_sets = Vec::new();
        for &cid in &root.children {
            let cond = doc.cst.element(cid);
            if schema.is_registered_condition(&cond.name)
                || schema.is_unregistered_condition(&cond.name)
                || schema.conditions.contains_key(&cond.name)
            {
                child_sets.push(cid);
            }
        }
        let mut action_targets: Vec<(String, Vec<usize>, Vec<String>)> = Vec::new();
        for cond_id in child_sets {
            let cond = doc.cst.element(cond_id);
            let cond_item = format!("cond:{}:{}", doc_id.0, cond.id);
            let cond_label = condition_label(cond, &doc.text);
            let full = cond.full_range();
            let cond_item = self.add_item(
                "logic",
                cond_item,
                "condition",
                cond_label,
                doc,
                cond.name_range,
                full,
            );
            self.add_link(parent_item, &cond_item, link_kind);

            for &aid in &cond.children {
                let act = doc.cst.element(aid);
                if !schema.actions.contains_key(&act.name) {
                    continue;
                }
                let act_item = format!("act:{}:{}", doc_id.0, act.id);
                let label = action_label(act, &doc.text);
                let afull = act.full_range();
                let act_item = self.add_item(
                    "logic",
                    act_item,
                    "action",
                    label,
                    doc,
                    act.name_range,
                    afull,
                );
                self.add_link(&cond_item, &act_item, "condition_action");

                let mut targets = Vec::new();
                for attr in ACTION_NODE_ATTRS {
                    if let Some(raw) = act.attr_value(attr, &doc.text) {
                        let raw = raw.trim();
                        if raw.is_empty() {
                            continue;
                        }
                        if let Some(n) = project.resolve_computer(raw).node {
                            targets.push(n);
                        }
                    }
                }
                let mut nested_files: Vec<(FileId, String)> = Vec::new();
                if act.name == "AddConditionalActions" {
                    if let Some(path) = act.attr_value("Filepath", &doc.text) {
                        match resolve_doc_by_rel(project, &path) {
                            Some(fid) => nested_files.push((fid, "action_loads_file".to_string())),
                            None => self.warnings.push(format!(
                                "AddConditionalActions Filepath=`{}` 在工程中找不到对应文件",
                                path.trim()
                            )),
                        }
                    }
                }
                action_targets.push((act_item.clone(), targets, vec![]));
                for (fid, kind) in nested_files {
                    self.add_logic_file(fid, &act_item, &kind, depth + 1);
                }
            }
        }
        // Link actions to target nodes (after mutable borrows above are done).
        for (act_item, targets, _) in action_targets {
            for n in targets {
                let target_item = self.target_node_item(n);
                self.add_link(&act_item, &target_item, "action_target");
            }
        }
    }
}

fn condition_label(cond: &Element, src: &str) -> String {
    let mut attrs: Vec<String> = Vec::new();
    for attr in &cond.attrs {
        attrs.push(format!("{}={}", attr.name, attr.value(src).trim()));
    }
    if attrs.is_empty() {
        format!("cond {}{{}}", cond.name)
    } else {
        format!("cond {}({})", cond.name, attrs.join(", "))
    }
}

fn action_label(act: &Element, src: &str) -> String {
    let key = match act.name.as_str() {
        "RunFunction" => act.attr_value("FunctionName", src).map(|v| format!("({})", v.trim())),
        "AddConditionalActions" => act
            .attr_value("Filepath", src)
            .map(|v| format!("({})", v.trim())),
        "SwitchToTheme" => act
            .attr_value("ThemePathOrName", src)
            .map(|v| format!("({})", v.trim())),
        "KillExe" => act.attr_value("ExeName", src).map(|v| format!("({})", v.trim())),
        "DeleteFile" => act
            .attr_value("FileName", src)
            .map(|v| format!("({})", v.trim())),
        _ => None,
    };
    match key {
        Some(k) => format!("action {}{}", act.name, k),
        None => format!("action {}", act.name),
    }
}

fn command_label(elem: &Element, src: &str) -> String {
    let val = elem.attr_value("val", src).unwrap_or_else(|| "1".into());
    format!("{} (val={}) {}", elem.name, val.trim(), elem.text(src).trim())
}

/// Build the three-layer chain for one mission (id, path or basename).
pub fn chain_for_mission(project: &Project, mission_query: &str) -> Result<ChainView, TopoError> {
    let m_idx = find_mission_index(project, mission_query)
        .ok_or_else(|| TopoError::MissionNotFound(mission_query.to_string()))?;
    let m = &project.missions[m_idx];
    let mdoc = project.doc(m.doc);
    let mroot = mdoc.cst.element(m.elem);
    let mut b = ChainBuilder::new(project);

    let mission_item = b.add_item(
        "mission",
        "mission".to_string(),
        "mission",
        format!(
            "mission {} ({})",
            m.id_attr.as_deref().unwrap_or("(no id)"),
            mdoc.rel_path
        ),
        mdoc,
        mroot.name_range,
        mroot.full_range(),
    );

    // Goals -> target nodes.
    for goal in &m.goals {
        let ge = mdoc.cst.element(goal.elem);
        let label = format!(
            "goal {}{}{}",
            goal.goal_type,
            goal.target
                .as_deref()
                .map(|t| format!(" target={t}"))
                .unwrap_or_default(),
            goal.file
                .as_deref()
                .map(|t| format!(" file={t}"))
                .unwrap_or_default()
        );
        let gid = format!("goal:{}", goal.elem);
        let gid = b.add_item("logic", gid, "goal", label, mdoc, ge.name_range, ge.full_range());
        b.add_link(&mission_item, &gid, "mission_goal");
        if let Some(target) = &goal.target {
            if let Some(n) = project.resolve_computer(target.trim()).node {
                let target_item = b.target_node_item(n);
                b.add_link(&gid, &target_item, "goal_target");
            }
        }
    }

    // missionStart / missionEnd commands.
    for (_kind, elem_opt) in [
        ("mission_start", m.mission_start_elem),
        ("mission_end", m.mission_end_elem),
    ] {
        let Some(eid) = elem_opt else { continue };
        let ce = mdoc.cst.element(eid);
        let label = command_label(ce, &mdoc.text);
        let cid = format!("cmd:{}", ce.id);
        let cid = b.add_item("logic", cid, "command", label, mdoc, ce.name_range, ce.full_range());
        b.add_link(&mission_item, &cid, "mission_command");
        let text = ce.text(&mdoc.text);
        if let Some(path) = text.trim().strip_prefix("loadConditionalActions:") {
            match resolve_doc_by_rel(project, path) {
                Some(fid) => b.add_logic_file(fid, &cid, "mission_logic", 0),
                None => b.warnings.push(format!(
                    "loadConditionalActions 路径 `{}` 找不到对应文件",
                    path.trim()
                )),
            }
        }
    }

    // StartingActions (session start, shared by all missions).
    if let Some(start_actions) = project.info.starting_actions.as_deref() {
        match resolve_doc_by_rel(project, start_actions) {
            Some(fid) => {
                let doc = project.doc(fid);
                if let Some(root) = doc.root() {
                    let label = format!("StartingActions: {}", doc.rel_path);
                    let gid = format!("group:start:{}", fid.0);
                    let gid = b.add_item(
                        "logic",
                        gid,
                        "group",
                        label,
                        doc,
                        root.name_range,
                        root.full_range(),
                    );
                    b.add_link(&mission_item, &gid, "session_start");
                    b.add_logic_file(fid, &gid, "group_actions", 0);
                }
            }
            None => b.warnings.push(format!(
                "StartingActions 文件 `{start_actions}` 找不到"
            )),
        }
    }

    // Attach diagnostics to the deepest chain item that contains their span.
    let report = analyze(project);
    let mut risks: Vec<RiskMark> = Vec::new();
    for d in &report.diagnostics {
        if d.primary.file == hnx_diag::PROJECT_FILE {
            continue;
        }
        let mut best: Option<(&str, u32)> = None;
        for (item_id, (doc, start, end)) in &b.item_ranges {
            if *doc == d.primary.file
                && d.primary.byte_start >= *start
                && d.primary.byte_end <= *end
            {
                let size = end - start;
                if best.map(|(_, s)| size < s).unwrap_or(true) {
                    best = Some((item_id.as_str(), size));
                }
            }
        }
        if let Some((item_id, _)) = best {
            risks.push(RiskMark {
                item_id: item_id.to_string(),
                code: d.code.clone(),
                severity: severity_label(d.severity).to_string(),
                confidence: d.confidence.clone(),
                message: d.message.clone(),
                span: d.primary,
            });
        }
    }
    Ok(ChainView {
        mission: mission_key(project, m),
        mission_file: mdoc.rel_path.clone(),
        layers: b.layers,
        links: b.links,
        risk_marks: risks,
        warnings: b.warnings,
        note: "Logic layer includes StartingActions and files reachable through loadConditionalActions:/AddConditionalActions. Risk marks come from hnx-diag (same engine as `hnx check`).".into(),
    })
}

fn severity_label(s: Severity) -> &'static str {
    match s {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Info => "info",
        Severity::Hint => "hint",
    }
}

// ---------------------------------------------------------------------------
// Text renderers for CLI
// ---------------------------------------------------------------------------

pub fn render_topology_text(project: &Project, view: &TopoView) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "topology view={} focus={} nodes={} edges={} unresolved={}\n",
        view.direction,
        view.focused_key
            .as_deref()
            .or(view.focus.map(|i| project.nodes[i].id_name.as_str()))
            .unwrap_or("-"),
        view.nodes.len(),
        view.edges.len(),
        view.unresolved.len()
    ));
    for w in &view.warnings {
        out.push_str(&format!("warning: {w}\n"));
    }
    out.push_str("nodes:\n");
    for n in &view.nodes {
        out.push_str(&format!(
            "  [{}] {} name={} ip={} kind={:?} out={} in={} missions={:?} factions={:?}\n",
            n.index,
            n.id_name,
            n.name,
            n.ip.as_deref().unwrap_or("(random)"),
            n.kind,
            n.out_degree,
            n.in_degree,
            n.missions,
            n.factions
        ));
    }
    out.push_str("edges:\n");
    for e in &view.edges {
        out.push_str(&format!(
            "  {} -> {} [{}] raw={} phase={:?} at {}:{}:{}\n",
            project.nodes[e.from].id_name,
            project.nodes[e.to].id_name,
            e.kind.as_str(),
            e.raw,
            e.phase,
            e.doc,
            e.span.line_start,
            e.span.col_start_utf16
        ));
    }
    if !view.unresolved.is_empty() {
        out.push_str("unresolved:\n");
        for u in &view.unresolved {
            out.push_str(&format!(
                "  {} -{}-> `{}` ({}) at {}:{}:{} — {}\n",
                project.nodes[u.from].id_name,
                u.kind.as_str(),
                u.raw,
                if u.is_layout { "layout only" } else { "silent no-op" },
                u.doc,
                u.span.line_start,
                u.span.col_start_utf16,
                u.reason
            ));
        }
    }
    if !view.externals.is_empty() {
        out.push_str("externals:\n");
        for e in &view.externals {
            out.push_str(&format!(
                "  {} -> ext name={} server={} at {}:{}:{}\n",
                project.nodes[e.owner].id_name,
                e.endpoint_name.as_deref().unwrap_or("(missing)"),
                e.server.as_deref().unwrap_or("(missing)"),
                e.doc,
                e.span.line_start,
                e.span.col_start_utf16
            ));
        }
    }
    out
}

pub fn render_topology_mermaid(view: &TopoView) -> String {
    let mut s = String::from("flowchart LR\n");
    for n in &view.nodes {
        let label = format!("{}<br/>{}{}", n.id_name, n.name, if n.kind == NodeKind::PlayerComp { " (player)" } else { "" })
            .replace('"', "'");
        s.push_str(&format!("  n{}[\"{}\"]\n", n.index, label));
    }
    for e in &view.edges {
        let arrow = match e.kind {
            EdgeKind::Link => "-->",
            EdgeKind::DLink => "-.->",
            EdgeKind::PositionNear => "---",
            EdgeKind::External => "-.->",
        };
        s.push_str(&format!(
            "  n{} {}|{}| n{}\n",
            e.from,
            arrow,
            e.kind.as_str(),
            e.to
        ));
    }
    for (i, u) in view.unresolved.iter().enumerate() {
        let ghost = format!("ghost_{i}");
        let label = format!("missing: {}", if u.raw.is_empty() { "(empty target)" } else { &u.raw }).replace('"', "'");
        s.push_str(&format!("  {ghost}[\"⚠ {label}\"]\n"));
        s.push_str(&format!("  n{} -.->|{} unresolved| {ghost}\n", u.from, u.kind.as_str()));
    }
    for (i, ext) in view.externals.iter().enumerate() {
        let xid = format!("ext_{i}");
        let label = format!(
            "ext: {} / {}",
            ext.endpoint_name.as_deref().unwrap_or("?"),
            ext.server.as_deref().unwrap_or("?")
        )
        .replace('"', "'");
        s.push_str(&format!("  {xid}[\"{label}\"]\n"));
        s.push_str(&format!("  n{} -.->|ExternalCounterpart| {xid}\n", ext.owner));
    }
    s
}

pub fn render_topology_dot(view: &TopoView) -> String {
    let mut s = String::from("digraph hacknet {\n  rankdir=LR;\n  node [shape=box];\n");
    for n in &view.nodes {
        let label = format!("{}\\n{}", n.id_name, n.name).replace('"', "\\\"");
        s.push_str(&format!("  n{} [label=\"{}\"];\n", n.index, label));
    }
    for e in &view.edges {
        let style = match e.kind {
            EdgeKind::Link => "style=solid",
            EdgeKind::DLink => "style=dashed",
            EdgeKind::PositionNear => "style=dotted,color=gray",
            EdgeKind::External => "style=dashed,color=orange",
        };
        s.push_str(&format!(
            "  n{} -> n{} [label=\"{}\",{}];\n",
            e.from,
            e.to,
            e.kind.as_str(),
            style
        ));
    }
    for (i, u) in view.unresolved.iter().enumerate() {
        let ghost = format!("ghost_{i}");
        let label = format!("missing: {}", u.raw).replace('"', "\\\"");
        s.push_str(&format!("  {ghost} [label=\"{}\",style=dashed,color=red];\n", label));
        s.push_str(&format!(
            "  n{} -> {ghost} [label=\"{} unresolved\",style=dashed,color=red];\n",
            u.from,
            u.kind.as_str()
        ));
    }
    s.push_str("}\n");
    s
}

pub fn render_chain_text(chain: &ChainView) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "chain for mission {} ({}): mission items={} logic items={} target items={} links={} risk marks={}\n",
        chain.mission,
        chain.mission_file,
        chain.layers.missions.len(),
        chain.layers.logic.len(),
        chain.layers.targets.len(),
        chain.links.len(),
        chain.risk_marks.len()
    ));
    for w in &chain.warnings {
        s.push_str(&format!("warning: {w}\n"));
    }
    s.push_str("\n[layer 0: mission]\n");
    for i in &chain.layers.missions {
        s.push_str(&format!("  {}  {}\n", i.id, i.label));
    }
    s.push_str("[layer 1: condition / action / command]\n");
    for i in &chain.layers.logic {
        s.push_str(&format!("  {}  [{}] {}\n", i.id, i.kind, i.label));
    }
    s.push_str("[layer 2: target nodes]\n");
    for i in &chain.layers.targets {
        s.push_str(&format!("  {}  {}\n", i.id, i.label));
    }
    s.push_str("\nlinks:\n");
    for l in &chain.links {
        s.push_str(&format!("  {} --{}--> {}\n", l.from, l.kind, l.to));
    }
    if !chain.risk_marks.is_empty() {
        s.push_str("\nrisk marks (red = error):\n");
        for r in &chain.risk_marks {
            s.push_str(&format!(
                "  [{}] {} {} on {} — {}\n",
                r.severity.to_uppercase(),
                r.code,
                r.item_id,
                r.span.line_start,
                r.message
            ));
        }
    }
    s
}

pub fn render_chain_mermaid(chain: &ChainView) -> String {
    fn mermaid_id(id: &str) -> String {
        let mut out = String::new();
        for c in id.chars() {
            if c.is_ascii_alphanumeric() {
                out.push(c);
            } else {
                out.push('_');
            }
        }
        if out.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(true) {
            out.insert_str(0, "n_");
        }
        out
    }
    let escape = |s: &str| s.replace('"', "'").replace('\n', " ").replace('\r', " ");
    let mut risk_by_item: BTreeMap<&str, Vec<&RiskMark>> = BTreeMap::new();
    for r in &chain.risk_marks {
        risk_by_item.entry(r.item_id.as_str()).or_default().push(r);
    }
    let label_for = |item: &ChainItem| -> String {
        let mut label = item.label.clone();
        if let Some(risks) = risk_by_item.get(item.id.as_str()) {
            let tags: Vec<String> = risks
                .iter()
                .map(|r| {
                    let mark = match r.severity.as_str() {
                        "error" => "✖",
                        "warning" => "⚠",
                        _ => "ℹ",
                    };
                    format!("{mark} {}", r.code)
                })
                .collect();
            label.push_str(" [");
            label.push_str(&tags.join(", "));
            label.push(']');
        }
        escape(&label)
    };

    let mut out = String::from("flowchart LR\n");
    out.push_str("  subgraph layer0[\"Mission\"]\n");
    for i in &chain.layers.missions {
        out.push_str(&format!("    {}[\"{}\"]\n", mermaid_id(&i.id), label_for(i)));
    }
    out.push_str("  end\n  subgraph layer1[\"Condition / Action\"]\n");
    for i in &chain.layers.logic {
        out.push_str(&format!("    {}[\"{}\"]\n", mermaid_id(&i.id), label_for(i)));
    }
    out.push_str("  end\n  subgraph layer2[\"Target nodes\"]\n");
    for i in &chain.layers.targets {
        out.push_str(&format!("    {}([\"{}\"])\n", mermaid_id(&i.id), label_for(i)));
    }
    out.push_str("  end\n");
    for l in &chain.links {
        out.push_str(&format!(
            "  {} -->|{}| {}\n",
            mermaid_id(&l.from),
            l.kind,
            mermaid_id(&l.to)
        ));
    }
    out.push_str("  classDef err fill:#3b0d0d,stroke:#ff4d4f,color:#ffd7d7;\n");
    out.push_str("  classDef warn fill:#3b2e0d,stroke:#faad14,color:#ffe8b0;\n");
    for (item_id, risks) in &risk_by_item {
        if let Some(r) = risks.first() {
            let cls = if r.severity == "error" { "err" } else { "warn" };
            out.push_str(&format!("  class {} {cls};\n", mermaid_id(item_id)));
        }
    }
    out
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

    fn fixture() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "ExtensionInfo.xml",
            "<HacknetExtension><Name>Topo Demo</Name><StartingVisibleNodes>playerComp</StartingVisibleNodes>\
             <StartingActions>Actions/Start.xml</StartingActions></HacknetExtension>",
        );
        write(
            dir.path(),
            "Nodes/Player.xml",
            r#"<Computer id="playerComp" name="Workstation" type="empty"><link target="router"/><dlink target="late"/><portsForCrack val="101"/></Computer>"#,
        );
        write(
            dir.path(),
            "Nodes/Router.xml",
            r#"<Computer id="router" name="Router" ip="10.0.0.1"><link target="jmail"/><dlink target="ghostTarget"/><positionNear target="playerComp" position="1" total="2"/></Computer>"#,
        );
        write(
            dir.path(),
            "Nodes/Late.xml",
            r#"<Computer id="late" name="Late Node" ip="10.0.0.9"><link target="10.0.0.1"/></Computer>"#,
        );
        write(
            dir.path(),
            "Nodes/Mail.xml",
            r#"<Computer id="jmail" name="jmail" ip="146.175.59.98" type="1"><mailServer name="jmail"/></Computer>"#,
        );
        write(
            dir.path(),
            "Nodes/Pulse.xml",
            r#"<Computer id="pulseComp" name="Pulse" ip="10.0.0.50"/>"#,
        );
        write(
            dir.path(),
            "Nodes/Ext.xml",
            r#"<Computer id="extComp" name="Ext"><ExternalCounterpart id="avconServer" name="avcon1"/></Computer>"#,
        );
        write(
            dir.path(),
            "Actions/Start.xml",
            r#"<ConditionalActions>
                 <Instantly><RunFunction FunctionName="setFaction:PULSE" FunctionValue="0"/></Instantly>
                 <HasFlags requiredFlags="go">
                   <RunFunction FunctionName="addRank" FunctionValue="1"/>
                 </HasFlags>
               </ConditionalActions>"#,
        );
        write(
            dir.path(),
            "Missions/M1.xml",
            r#"<mission id="m1"><goals><goal type="getstring" target="router"/></goals>
               <missionEnd val="1">addFlags:done</missionEnd><nextMission>NONE</nextMission>
               <email><attachments></attachments></email></mission>"#,
        );
        dir
    }

    #[test]
    fn builds_structural_edges_and_unresolved_refs() {
        let dir = fixture();
        let project = Project::load(dir.path(), Schema::embedded());
        let topo = build_topology(&project);
        assert_eq!(topo.summary.node_count, 6);
        assert_eq!(topo.summary.link_count, 3);
        assert_eq!(topo.summary.dlink_count, 1); // player->late resolved; router->ghost is unresolved
        assert_eq!(topo.summary.position_near_count, 1);
        assert_eq!(topo.summary.unresolved_count, 1); // ghostTarget dlink
        // edges carry matched_by info from Programs.getComputer
        let late_to_router = topo
            .edges
            .iter()
            .find(|e| {
                project.nodes[e.from].id_name == "late" && project.nodes[e.to].id_name == "router"
            })
            .expect("ip-based link edge");
        assert_eq!(late_to_router.kind, EdgeKind::Link);
        assert_eq!(late_to_router.matched_by, MatchField::Ip);

        let player_dlink = topo
            .edges
            .iter()
            .find(|e| project.nodes[e.from].id_name == "playerComp" && e.kind == EdgeKind::DLink)
            .expect("deferred dlink to later node");
        assert_eq!(project.nodes[player_dlink.to].id_name, "late");
        assert_eq!(player_dlink.phase, ResolvePhase::PostAllLoaded);

        let pos = topo
            .edges
            .iter()
            .find(|e| e.kind == EdgeKind::PositionNear)
            .expect("positionNear is a layout edge");
        assert_eq!(project.nodes[pos.from].id_name, "router");

        let ghost = topo
            .unresolved
            .iter()
            .find(|u| u.raw == "ghostTarget")
            .expect("unresolved dlink recorded");
        assert_eq!(ghost.kind, EdgeKind::DLink);
        assert!(!ghost.is_layout);
        assert!(ghost.reason.contains("没有"));
        assert_eq!(topo.summary.unresolved_count, topo.unresolved.len());

        let ext = &topo.externals[0];
        assert_eq!(ext.server.as_deref(), Some("avconServer"));
        assert_eq!(ext.endpoint_name.as_deref(), Some("avcon1"));
    }

    #[test]
    fn forward_and_reverse_views_are_derived_from_one_graph() {
        let dir = fixture();
        let project = Project::load(dir.path(), Schema::embedded());
        let topo = build_topology(&project);

        // Forward from router: router -> jmail (link), router -> ghost placeholder.
        let fwd = query_topology(
            &project,
            &topo,
            &TopoQuery {
                view: "forward".into(),
                focus: Some("router".into()),
                depth: 1,
                include_position_near: false,
                ..Default::default()
            },
        );
        let keys: Vec<&str> = fwd
            .nodes
            .iter()
            .map(|n| project.nodes[n.index].id_name.as_str())
            .collect();
        assert!(keys.contains(&"router"));
        assert!(keys.contains(&"jmail"));
        assert!(!keys.contains(&"playerComp"), "reverse predecessor must not appear in forward view");
        assert!(fwd.unresolved.iter().any(|u| u.raw == "ghostTarget"));

        // Reverse from jmail: who links here? router (and via router, playerComp with depth 2)
        let rev = query_topology(
            &project,
            &topo,
            &TopoQuery {
                view: "reverse".into(),
                focus: Some("jmail".into()),
                depth: 1,
                include_position_near: false,
                ..Default::default()
            },
        );
        let keys: Vec<&str> = rev
            .nodes
            .iter()
            .map(|n| project.nodes[n.index].id_name.as_str())
            .collect();
        assert!(keys.contains(&"jmail"));
        assert!(keys.contains(&"router"));
        assert!(!keys.contains(&"playerComp"));
        let edge = &rev.edges[0];
        assert_eq!(project.nodes[edge.from].id_name, "router");
        assert_eq!(project.nodes[edge.to].id_name, "jmail");
    }

    #[test]
    fn mission_and_faction_filters_use_heuristic_attribution() {
        let dir = fixture();
        let project = Project::load(dir.path(), Schema::embedded());
        let topo = build_topology(&project);

        let by_mission = query_topology(
            &project,
            &topo,
            &TopoQuery {
                mission: Some("m1".into()),
                ..Default::default()
            },
        );
        let keys: Vec<&str> = by_mission
            .nodes
            .iter()
            .map(|n| project.nodes[n.index].id_name.as_str())
            .collect();
        // goal target router; actions in StartingActions have no node refs for setFaction
        assert!(keys.contains(&"router"));
        assert!(!keys.contains(&"jmail"));

        let by_faction = query_topology(
            &project,
            &topo,
            &TopoQuery {
                faction: Some("PULSE".into()),
                ..Default::default()
            },
        );
        assert!(by_faction.nodes.iter().any(|n| project.nodes[n.index].id_name == "router"));

        let missing = query_topology(
            &project,
            &topo,
            &TopoQuery {
                mission: Some("nope".into()),
                ..Default::default()
            },
        );
        assert!(missing.nodes.is_empty());
        assert!(!missing.warnings.is_empty());
    }

    #[test]
    fn chain_marks_add_rank_crash_and_links_nodes() {
        let dir = fixture();
        let project = Project::load(dir.path(), Schema::embedded());
        let chain = chain_for_mission(&project, "m1").unwrap();
        assert_eq!(chain.mission, "m1");
        assert!(chain.layers.logic.iter().any(|i| i.label.contains("SetFaction") || i.label.contains("setFaction")) || chain.links.iter().any(|l| l.kind == "condition_action"));
        // goal m1 -> router node
        assert!(chain
            .layers
            .targets
            .iter()
            .any(|t| t.label.contains("router")));
        // HN409 risk must be attached to an action item (addRank) in StartingActions
        let risk = chain
            .risk_marks
            .iter()
            .find(|r| r.code == "HN409")
            .expect("HN409 must be attached");
        // setFaction exists in StartingActions, so HN409 is a heuristic warning here.
        assert_eq!(risk.severity, "warning");
        assert!(risk.item_id.starts_with("act:"));
        assert!(chain
            .layers
            .logic
            .iter()
            .any(|i| i.id == risk.item_id && i.label.contains("addRank")));
        // linking structure sanity: every link endpoint exists
        let ids: BTreeSet<&str> = chain
            .layers
            .missions
            .iter()
            .chain(chain.layers.logic.iter())
            .chain(chain.layers.targets.iter())
            .map(|i| i.id.as_str())
            .collect();
        for l in &chain.links {
            assert!(ids.contains(l.from.as_str()), "missing from {}", l.from);
            assert!(ids.contains(l.to.as_str()), "missing to {}", l.to);
        }
        assert!(matches!(
            chain_for_mission(&project, "does-not-exist"),
            Err(TopoError::MissionNotFound(_))
        ));
    }
}
