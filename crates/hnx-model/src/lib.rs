//! Semantic layer: scans an extension folder, parses every known resource with
//! `hnx-xml`, and exposes indices that mirror the game's own resolution rules
//! (`Programs.getComputer`, `ExtensionInfo.ReadExtensionInfo`, etc.).

use hnx_schema::{Effect, Schema};
use serde::{Deserialize, Serialize};
use hnx_text::{FileId, LineIndex, Span, TextRange};
use hnx_xml::{Cst, Element};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DocKind {
    ExtensionInfo,
    Node,
    Mission,
    ConditionalActions,
    Faction,
    Theme,
    People,
    WebPage,
    HackerScript,
    Text,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct Document {
    pub id: FileId,
    pub rel_path: String,
    pub kind: DocKind,
    pub text: String,
    pub line_index: LineIndex,
    pub cst: Cst,
}

impl Document {
    pub fn span(&self, range: TextRange) -> Span {
        self.line_index.span(self.id, &self.text, range)
    }

    pub fn root(&self) -> Option<&Element> {
        self.cst.root_element()
    }

    pub fn elements_named(&self, name: &str) -> Vec<&Element> {
        self.cst.elements_named(name)
    }
}

/// Mirrors the fields read by `ExtensionInfo.ReadExtensionInfo`.
#[derive(Debug, Clone)]
pub struct ExtensionInfoData {
    pub name: Option<String>,
    pub language: String,
    pub allow_saves: bool,
    pub starting_visible_nodes: Vec<String>,
    /// `None` when absent or when the raw value is `NONE`.
    pub starting_mission: Option<String>,
    pub starting_mission_raw: Option<String>,
    pub starting_actions: Option<String>,
    pub starting_actions_raw: Option<String>,
    pub description: Option<String>,
    pub factions: Vec<String>,
    pub starts_with_tutorial: bool,
    pub has_intro_startup: bool,
    pub starting_theme: String,
    pub intro_startup_song: Option<String>,
    pub workshop_visibility: i64,
    pub workshop_publish_id: Option<String>,
}

impl Default for ExtensionInfoData {
    fn default() -> Self {
        Self {
            name: None,
            language: "en-us".into(),
            allow_saves: true,
            starting_visible_nodes: vec![],
            starting_mission: None,
            starting_mission_raw: None,
            starting_actions: None,
            starting_actions_raw: None,
            description: None,
            factions: vec![],
            starts_with_tutorial: false,
            has_intro_startup: true,
            starting_theme: "HacknetBlue".into(),
            intro_startup_song: None,
            workshop_visibility: 2,
            workshop_publish_id: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchField {
    Ip,
    IdName,
    Name,
}

#[derive(Debug, Clone)]
pub struct Resolution {
    pub node: Option<usize>,
    pub matched_by: Option<MatchField>,
    /// Other nodes that also match `q` (shadowed by the first hit, because
    /// `Programs.getComputer` returns on the first match).
    pub duplicates: Vec<usize>,
}

#[derive(Debug, Clone)]
pub struct NodeRef {
    /// `link`, `dlink` or `position_near` (schema effect `rel`).
    pub rel: String,
    pub phase: String,
    pub attr: String,
    pub raw: String,
    pub elem: usize,
    pub target_range: TextRange,
}

#[derive(Debug, Clone)]
pub struct ExternalCounterpartRecord {
    pub elem: usize,
    pub id_attr: Option<String>,
    pub name_attr: Option<String>,
    pub range: TextRange,
}

#[derive(Debug, Clone)]
pub struct NodeRecord {
    pub doc: FileId,
    pub elem: usize,
    pub id_name: String,
    pub name: String,
    /// `None` means the game generates a random IP at load time.
    pub ip: Option<String>,
    pub security: i64,
    pub comp_type: String,
    pub daemons: Vec<String>,
    pub ports_raw: Option<String>,
    /// Values produced by schema `set` effects, e.g. `portsNeededForCrack`.
    pub effects: BTreeMap<String, i64>,
    pub refs: Vec<NodeRef>,
    pub externals: Vec<ExternalCounterpartRecord>,
}

impl NodeRecord {
    pub fn has_daemon(&self, tag: &str) -> bool {
        self.daemons.iter().any(|d| d == tag)
    }

    pub fn id_lower(&self) -> String {
        self.id_name.to_ascii_lowercase()
    }

    pub fn ports_needed_for_crack(&self) -> Option<i64> {
        self.effects.get("portsNeededForCrack").copied()
    }
}

#[derive(Debug, Clone)]
pub struct GoalRecord {
    pub goal_type: String,
    pub target: Option<String>,
    pub file: Option<String>,
    pub path: Option<String>,
    pub elem: usize,
}

#[derive(Debug, Clone)]
pub struct MissionRecord {
    pub doc: FileId,
    pub elem: usize,
    pub id_attr: Option<String>,
    pub goals_elem: Option<usize>,
    pub goals: Vec<GoalRecord>,
    pub next_mission_elem: Option<usize>,
    pub next_mission: Option<String>,
    pub mission_end_elem: Option<usize>,
    pub mission_end: Option<String>,
    pub mission_start_elem: Option<usize>,
    pub mission_start: Option<String>,
    pub attachments_elem: Option<usize>,
    /// Official `TestExtensionMission` requires the literal `</attachments>`.
    pub has_attachments_close_text: bool,
}

#[derive(Debug, Clone)]
pub struct LoadError {
    pub path: String,
    pub message: String,
}

#[derive(Debug, Clone, Default)]
pub struct FlagUsage {
    pub writers: BTreeMap<String, Vec<Span>>,
    pub readers: BTreeMap<String, Vec<Span>>,
}

pub struct Project {
    pub root: PathBuf,
    /// 内置 schema 或合并了工作区 `.hnx/schema.json` 覆盖层后的完整 schema。
    pub schema: Schema,
    pub docs: Vec<Document>,
    pub extension_info_doc: Option<FileId>,
    pub info: ExtensionInfoData,
    pub nodes: Vec<NodeRecord>,
    pub missions: Vec<MissionRecord>,
    pub load_errors: Vec<LoadError>,
    /// 扩展 `Plugins` 目录下 DLL 模组的静态分析结果（按文件指纹缓存）
    pub mods: hnx_mod::ModAnalysis,
}

impl Project {
    /// Scan `root` and build the semantic model. Never fails: filesystem / parse
    /// problems are recorded in `load_errors` (and surfaced by diagnostics).
    pub fn load(root: impl AsRef<Path>, schema: &Schema) -> Self {
        Self::load_impl(root.as_ref(), schema, None)
    }

    /// Load with in-memory overrides keyed by forward-slash relative path.
    /// The desktop editor uses this to analyze unsaved buffers without touching
    /// the files on disk.
    pub fn load_with_overlay(
        root: impl AsRef<Path>,
        schema: &Schema,
        overlay: &BTreeMap<String, String>,
    ) -> Self {
        Self::load_impl(root.as_ref(), schema, Some(overlay))
    }

    fn load_impl(
        root: &Path,
        schema: &Schema,
        overlay: Option<&BTreeMap<String, String>>,
    ) -> Self {
        let schema = schema.clone();
        let root = root.to_path_buf();
        let mut load_errors = Vec::new();
        let mut docs = Vec::new();

        if !root.is_dir() {
            load_errors.push(LoadError {
                path: root.display().to_string(),
                message: "extension directory does not exist".into(),
            });
            return Self {
                root,
                schema,
                docs,
                extension_info_doc: None,
                info: ExtensionInfoData::default(),
                nodes: vec![],
                missions: vec![],
                load_errors,
                mods: hnx_mod::ModAnalysis::default(),
            };
        }

        let mut files = Vec::new();
        collect_xml_files(&root, &root, &mut files, &mut load_errors);
        files.sort();

        for (rel_path, abs_path) in files {
            let Some(kind) = classify(&rel_path) else {
                continue;
            };
            let text = match overlay.and_then(|o| o.get(&rel_path)) {
                Some(t) => t.clone(),
                None => match std::fs::read_to_string(&abs_path) {
                    Ok(t) => t,
                    Err(e) => {
                        load_errors.push(LoadError {
                            path: rel_path.clone(),
                            message: format!("cannot read file: {e}"),
                        });
                        continue;
                    }
                },
            };
            let line_index = LineIndex::new(&text);
            let cst = hnx_xml::parse(&text);
            let id = FileId(docs.len() as u32);
            docs.push(Document {
                id,
                rel_path,
                kind,
                text,
                line_index,
                cst,
            });
        }

        // Deterministic order: ExtensionInfo first, then alphabetical path.
        docs.sort_by(|a, b| {
            let ka = (a.kind != DocKind::ExtensionInfo, &a.rel_path);
            let kb = (b.kind != DocKind::ExtensionInfo, &b.rel_path);
            ka.cmp(&kb)
        });
        for (idx, doc) in docs.iter_mut().enumerate() {
            doc.id = FileId(idx as u32);
        }

        let extension_info_doc = docs
            .iter()
            .find(|d| d.kind == DocKind::ExtensionInfo)
            .map(|d| d.id);
        let info = extension_info_doc
            .map(|id| parse_extension_info(&docs[id.0 as usize]))
            .unwrap_or_default();

        let mut nodes = Vec::new();
        let mut missions = Vec::new();
        for doc in &docs {
            if doc.kind == DocKind::Node {
                if let Some(root_elem) = doc.root() {
                    if root_elem.name == schema.node.root_tag {
                        nodes.push(build_node(doc, root_elem, &schema));
                    }
                }
            } else if doc.kind == DocKind::Mission {
                if let Some(root_elem) = doc.root() {
                    if root_elem.name == schema.mission.root_tag {
                        missions.push(build_mission(doc, root_elem));
                    }
                }
            }
        }

        let mods = hnx_mod::scan_root(&root);
        Self {
            root,
            schema,
            docs,
            extension_info_doc,
            info,
            nodes,
            missions,
            load_errors,
            mods,
        }
    }

    pub fn doc(&self, id: FileId) -> &Document {
        &self.docs[id.0 as usize]
    }

    pub fn doc_opt(&self, id: FileId) -> Option<&Document> {
        self.docs.get(id.0 as usize)
    }

    pub fn find_doc_by_rel(&self, rel: &str) -> Option<&Document> {
        let normalized = rel.replace('\\', "/");
        let trimmed = normalized.trim_start_matches("./").trim_start_matches('/');
        self.docs.iter().find(|d| d.rel_path == trimmed)
    }

    /// Faithful replica of `Programs.getComputer(os, q)`:
    /// iterate `netMap.nodes` in load order; the first node whose `ip`, `idName`
    /// or `name` equals `q` wins.
    pub fn resolve_computer(&self, q: &str) -> Resolution {
        if q.is_empty() {
            return Resolution {
                node: None,
                matched_by: None,
                duplicates: vec![],
            };
        }
        for (idx, node) in self.nodes.iter().enumerate() {
            let by_ip = node.ip.as_deref() == Some(q);
            let by_id = node.id_name == q;
            let by_name = node.name == q;
            if by_ip || by_id || by_name {
                let matched_by = if by_ip {
                    MatchField::Ip
                } else if by_id {
                    MatchField::IdName
                } else {
                    MatchField::Name
                };
                let duplicates = self
                    .nodes
                    .iter()
                    .enumerate()
                    .filter(|(j, n)| {
                        *j != idx
                            && (n.ip.as_deref() == Some(q) || n.id_name == q || n.name == q)
                    })
                    .map(|(j, _)| j)
                    .collect();
                return Resolution {
                    node: Some(idx),
                    matched_by: Some(matched_by),
                    duplicates,
                };
            }
        }
        Resolution {
            node: None,
            matched_by: None,
            duplicates: vec![],
        }
    }

    /// Collect flag writers (`addFlags:a,b` via RunFunction or missionStart/End)
    /// and readers (`HasFlags` / `OnConnect` `requiredFlags`).
    pub fn flag_usage(&self) -> FlagUsage {
        let mut usage = FlagUsage::default();
        for doc in &self.docs {
            for elem in &doc.cst.elements {
                match elem.name.as_str() {
                    "RunFunction" => {
                        if let Some(fn_name) = elem.attr_value("FunctionName", &doc.text) {
                            add_flag_list(&mut usage.writers, doc, elem, fn_name.trim());
                        }
                    }
                    "missionEnd" | "missionStart" => {
                        let text = elem.text(&doc.text);
                        add_flag_list(&mut usage.writers, doc, elem, text.trim());
                    }
                    "HasFlags" => {
                        if let Some(flags) = elem.attr_value("requiredFlags", &doc.text) {
                            add_flag_reads(&mut usage.readers, doc, elem, &flags);
                        }
                    }
                    "OnConnect" => {
                        if let Some(flags) = elem.attr_value("requiredFlags", &doc.text) {
                            add_flag_reads(&mut usage.readers, doc, elem, &flags);
                        }
                    }
                    _ => {}
                }
            }
        }
        usage
    }
}

fn add_flag_list(map: &mut BTreeMap<String, Vec<Span>>, doc: &Document, elem: &Element, text: &str) {
    if let Some(rest) = text.strip_prefix("addFlags:") {
        let range = elem
            .attr_value_range("FunctionName")
            .unwrap_or(elem.name_range);
        for flag in rest.split(',').map(str::trim).filter(|f| !f.is_empty()) {
            map.entry(flag.to_string())
                .or_default()
                .push(doc.span(range));
        }
    }
}

fn add_flag_reads(map: &mut BTreeMap<String, Vec<Span>>, doc: &Document, elem: &Element, flags: &str) {
    let range = elem
        .attr_value_range("requiredFlags")
        .unwrap_or(elem.name_range);
    for flag in flags.split(',').map(str::trim).filter(|f| !f.is_empty()) {
        map.entry(flag.to_string())
            .or_default()
            .push(doc.span(range));
    }
}

fn collect_xml_files(
    root: &Path,
    dir: &Path,
    out: &mut Vec<(String, PathBuf)>,
    errors: &mut Vec<LoadError>,
) {
    if !dir.is_dir() {
        return;
    }
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) => {
            errors.push(LoadError {
                path: dir.display().to_string(),
                message: format!("cannot read directory: {e}"),
            });
            return;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            if matches!(
                name.to_ascii_lowercase().as_str(),
                ".git" | ".hnx" | "target" | "node_modules" | "_audit" | "snapshots" | "dist" | ".vs" | ".idea"
            ) {
                continue;
            }
            collect_xml_files(root, &path, out, errors);
        } else if path
            .extension()
            .map(|e| e.eq_ignore_ascii_case("xml"))
            .unwrap_or(false)
        {
            if let Ok(rel) = path.strip_prefix(root) {
                let rel = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/");
                out.push((rel, path));
            }
        }
    }
}

fn classify(rel_path: &str) -> Option<DocKind> {
    if rel_path.eq_ignore_ascii_case("ExtensionInfo.xml") {
        return Some(DocKind::ExtensionInfo);
    }
    let first = rel_path.split('/').next().unwrap_or("").to_ascii_lowercase();
    match first.as_str() {
        "nodes" => Some(DocKind::Node),
        "missions" => Some(DocKind::Mission),
        "actions" => Some(DocKind::ConditionalActions),
        "factions" => Some(DocKind::Faction),
        "themes" => Some(DocKind::Theme),
        "people" => Some(DocKind::People),
        "web" => Some(DocKind::WebPage),
        "hackerscripts" => Some(DocKind::HackerScript),
        "docs" => Some(DocKind::Text),
        _ => None,
    }
}

fn parse_bool(text: &str) -> bool {
    text.trim().to_ascii_lowercase() == "true"
}

fn parse_extension_info(doc: &Document) -> ExtensionInfoData {
    let mut data = ExtensionInfoData::default();
    let text = &doc.text;
    let first_text = |tag: &str| -> Option<String> {
        doc.cst.elements_named(tag).first().map(|e| e.text(text))
    };

    data.name = first_text("Name");
    if let Some(v) = first_text("Language") {
        if !v.trim().is_empty() {
            data.language = v.trim().to_string();
        }
    }
    if let Some(v) = first_text("AllowSaves") {
        data.allow_saves = parse_bool(&v);
    }
    if let Some(v) = first_text("StartingVisibleNodes") {
        data.starting_visible_nodes = v
            .split([',', ' ', '\t', '\n', '\r', '/'])
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .collect();
    }
    data.starting_mission_raw = first_text("StartingMission").map(|v| v.trim().to_string());
    data.starting_mission = match data.starting_mission_raw.as_deref() {
        None | Some("") | Some("NONE") => None,
        Some(v) => Some(v.to_string()),
    };
    data.starting_actions_raw = first_text("StartingActions").map(|v| v.trim().to_string());
    data.starting_actions = match data.starting_actions_raw.as_deref() {
        None | Some("") | Some("NONE") => None,
        Some(v) => Some(v.to_string()),
    };
    data.description = first_text("Description");
    data.factions = doc
        .cst
        .elements_named("Faction")
        .into_iter()
        .map(|e| e.text(text).trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if let Some(v) = first_text("StartsWithTutorial") {
        data.starts_with_tutorial = parse_bool(&v);
    }
    if let Some(v) = first_text("HasIntroStartup") {
        data.has_intro_startup = parse_bool(&v);
    }
    if let Some(v) = first_text("StartingTheme") {
        let v = v.trim().to_ascii_lowercase();
        if !v.is_empty() {
            data.starting_theme = v;
        }
    }
    data.intro_startup_song = first_text("IntroStartupSong")
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    if let Some(v) = first_text("WorkshopVisibility") {
        if let Ok(n) = v.trim().parse::<i64>() {
            data.workshop_visibility = n;
        }
    }
    data.workshop_publish_id = first_text("WorkshopPublishID").map(|v| v.trim().to_string());
    data
}

fn attr_or_default(elem: &Element, name: &str, src: &str, default: &str) -> String {
    elem.attr_value(name, src)
        .unwrap_or_else(|| default.to_string())
}

fn parse_int_attr(elem: &Element, name: &str, src: &str, default: i64) -> i64 {
    elem.attr_value(name, src)
        .and_then(|v| v.trim().parse::<i64>().ok())
        .unwrap_or(default)
}

fn json_to_i64(v: &serde_json::Value) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_f64().map(|f| f as i64))
        .or_else(|| v.as_bool().map(|b| b as i64))
}

fn build_node(doc: &Document, root: &Element, schema: &Schema) -> NodeRecord {
    let src = &doc.text;
    let id_name = attr_or_default(root, "id", src, "UNKNOWN");
    let name = attr_or_default(root, "name", src, "UNKNOWN");
    let ip = root
        .attr_value("ip", src)
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    let security = parse_int_attr(root, "security", src, 0);
    let comp_type = attr_or_default(root, "type", src, "1");

    let mut daemons = Vec::new();
    let mut effects = BTreeMap::new();
    let mut refs = Vec::new();
    let mut externals = Vec::new();
    let mut ports_raw = None;

    for &child_id in &root.children {
        let child = doc.cst.element(child_id);
        if schema.node.daemons.contains_key(&child.name)
            || schema
                .delayable_daemon_tags
                .iter()
                .any(|d| d == &child.name)
        {
            daemons.push(child.name.clone());
        }
        if child.name == "ExternalCounterpart" {
            externals.push(ExternalCounterpartRecord {
                elem: child.id,
                id_attr: child.attr_value("id", src),
                name_attr: child.attr_value("name", src),
                range: child.name_range,
            });
        }
        if child.name == "ports" {
            ports_raw = Some(child.text(src));
        }
        let Some(spec) = schema.node.tags.get(&child.name) else {
            continue;
        };
        for effect in &spec.effects {
            match effect {
                Effect::Set {
                    field,
                    expr,
                    guard,
                } => {
                    let get = |attr_name: &str| -> Option<i64> {
                        if let Some(attr) = child.attr(attr_name) {
                            let v = attr.value(src);
                            let t = v.trim();
                            return t
                                .parse::<i64>()
                                .ok()
                                .or_else(|| t.parse::<f64>().ok().map(|f| f as i64));
                        }
                        spec.attrs
                            .get(attr_name)
                            .and_then(|a| a.default.as_ref())
                            .and_then(json_to_i64)
                    };
                    let pass = guard
                        .as_ref()
                        .map(|g| g.eval_bool(&get))
                        .unwrap_or(true);
                    if pass {
                        if let Some(value) = expr.eval(&get) {
                            effects.insert(field.clone(), value);
                        }
                    }
                }
                Effect::ResolveRef {
                    attr,
                    rel,
                    phase,
                    ..
                } => {
                    let raw = child
                        .attr_value(attr, src)
                        .unwrap_or_default()
                        .trim()
                        .to_string();
                    let range = child.attr_value_range(attr).unwrap_or(child.name_range);
                    refs.push(NodeRef {
                        rel: rel.clone(),
                        phase: phase.clone(),
                        attr: attr.clone(),
                        raw,
                        elem: child.id,
                        target_range: range,
                    });
                }
                _ => {}
            }
        }
    }

    NodeRecord {
        doc: doc.id,
        elem: root.id,
        id_name,
        name,
        ip,
        security,
        comp_type,
        daemons,
        ports_raw,
        effects,
        refs,
        externals,
    }
}

fn build_mission(doc: &Document, root: &Element) -> MissionRecord {
    let src = &doc.text;
    let first_named = |name: &str| -> Option<&Element> {
        doc.cst.elements_named(name).into_iter().next()
    };
    let goals_elem = first_named("goals");
    let mut goals = Vec::new();
    if let Some(goals_el) = goals_elem {
        for goal in doc.cst.children_named(goals_el.id, "goal") {
            goals.push(GoalRecord {
                goal_type: goal
                    .attr_value("type", src)
                    .unwrap_or_default()
                    .trim()
                    .to_string(),
                target: goal
                    .attr_value("target", src)
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty()),
                file: goal
                    .attr_value("file", src)
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty()),
                path: goal
                    .attr_value("path", src)
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty()),
                elem: goal.id,
            });
        }
    }
    let mission_end_elem = first_named("missionEnd");
    let mission_start_elem = first_named("missionStart");
    let next_mission_elem = first_named("nextMission");
    MissionRecord {
        doc: doc.id,
        elem: root.id,
        id_attr: root
            .attr_value("id", src)
            .map(|v| v.trim().to_string()),
        goals_elem: goals_elem.map(|e| e.id),
        goals,
        next_mission_elem: next_mission_elem.map(|e| e.id),
        next_mission: next_mission_elem.map(|e| e.text(src).trim().to_string()),
        mission_end_elem: mission_end_elem.map(|e| e.id),
        mission_end: mission_end_elem.map(|e| e.text(src).trim().to_string()),
        mission_start_elem: mission_start_elem.map(|e| e.id),
        mission_start: mission_start_elem.map(|e| e.text(src).trim().to_string()),
        attachments_elem: first_named("attachments").map(|e| e.id),
        has_attachments_close_text: src.contains("</attachments>"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(root: &Path, rel: &str, content: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }

    #[test]
    fn resolve_computer_matches_first_node_and_reports_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "ExtensionInfo.xml", "<HacknetExtension><Name>t</Name></HacknetExtension>");
        write(
            dir.path(),
            "Nodes/A.xml",
            r#"<Computer id="dup" name="first" ip="1.1.1.1"><portsForCrack val="101"/></Computer>"#,
        );
        write(
            dir.path(),
            "Nodes/B.xml",
            r#"<Computer id="other" name="dup" type="empty"/>"#,
        );
        let project = Project::load(dir.path(), Schema::embedded());
        assert_eq!(project.nodes.len(), 2);

        let r = project.resolve_computer("dup");
        assert_eq!(r.node, Some(0));
        assert_eq!(r.matched_by, Some(MatchField::IdName));
        assert_eq!(r.duplicates, vec![1]);

        let r_ip = project.resolve_computer("1.1.1.1");
        assert_eq!(r_ip.node, Some(0));
        assert_eq!(r_ip.matched_by, Some(MatchField::Ip));

        assert_eq!(project.resolve_computer("other").node, Some(1));
        assert_eq!(project.resolve_computer("missing").node, None);

        // schema effect: portsForCrack val=101 -> portsNeededForCrack = 100
        assert_eq!(project.nodes[0].ports_needed_for_crack(), Some(100));
        assert_eq!(project.nodes[1].ports_needed_for_crack(), None);
    }

    #[test]
    fn parses_extension_info_defaults_and_none_sentinels() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "ExtensionInfo.xml",
            "<HacknetExtension><Name>Demo</Name><StartingMission>NONE</StartingMission>\
             <StartingActions>Actions/Start.xml</StartingActions>\
             <StartingVisibleNodes>playerComp, ispComp</StartingVisibleNodes>\
             <Faction>Factions/A.xml</Faction><Faction>Factions/B.xml</Faction></HacknetExtension>",
        );
        let project = Project::load(dir.path(), Schema::embedded());
        assert_eq!(project.info.name.as_deref(), Some("Demo"));
        assert_eq!(project.info.starting_mission, None);
        assert_eq!(project.info.starting_mission_raw.as_deref(), Some("NONE"));
        assert_eq!(project.info.starting_actions.as_deref(), Some("Actions/Start.xml"));
        assert_eq!(project.info.starting_visible_nodes, vec!["playerComp", "ispComp"]);
        assert_eq!(project.info.factions.len(), 2);
        assert!(project.info.allow_saves);
        assert!(project.info.has_intro_startup);
        assert_eq!(project.info.starting_theme, "HacknetBlue");
        assert!(project.docs.iter().any(|d| d.kind == DocKind::ExtensionInfo));
    }

    #[test]
    fn collects_flag_writers_and_readers() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "ExtensionInfo.xml", "<HacknetExtension><Name>t</Name></HacknetExtension>");
        write(
            dir.path(),
            "Actions/Start.xml",
            r#"<ConditionalActions>
                <Instantly>
                    <RunFunction FunctionName="addFlags:met_mail, other" FunctionValue="0" />
                </Instantly>
                <HasFlags requiredFlags="met_mail, never_set">
                    <RunFunction FunctionName="addRank" />
                </HasFlags>
            </ConditionalActions>"#,
        );
        let project = Project::load(dir.path(), Schema::embedded());
        let usage = project.flag_usage();
        assert!(usage.writers.contains_key("met_mail"));
        assert!(usage.writers.contains_key("other"));
        assert!(usage.readers.contains_key("met_mail"));
        assert!(usage.readers.contains_key("never_set"));
        assert!(!usage.writers.contains_key("never_set"));
    }

    #[test]
    fn mission_records_capture_order_sensitive_fields() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "ExtensionInfo.xml", "<HacknetExtension><Name>t</Name></HacknetExtension>");
        write(
            dir.path(),
            "Missions/M.xml",
            r#"<mission id="m1"><goals><goal type="getstring" target="f"/></goals>
               <nextMission IsSilent="false">NONE</nextMission>
               <missionEnd val="1">addFlags:done</missionEnd>
               <email><sender>s</sender><subject>x</subject><body>b</body><attachments></attachments></email>
               </mission>"#,
        );
        let project = Project::load(dir.path(), Schema::embedded());
        assert_eq!(project.missions.len(), 1);
        let m = &project.missions[0];
        assert_eq!(m.goals.len(), 1);
        assert_eq!(m.goals[0].goal_type, "getstring");
        assert_eq!(m.next_mission.as_deref(), Some("NONE"));
        assert_eq!(m.mission_end.as_deref(), Some("addFlags:done"));
        assert!(m.has_attachments_close_text);
        let usage = project.flag_usage();
        assert!(usage.writers.contains_key("done"));
    }
}
