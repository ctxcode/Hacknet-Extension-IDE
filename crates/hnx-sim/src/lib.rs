//! Offline "fake game" simulator (M3).
//!
//! Models the parts of Hacknet that matter for extension logic:
//! - boot chain (`ExtensionLoader.LoadNewExtensionSession`, `CheckAndAssignCoreServer`)
//! - conditional action sets (`RunnableConditionalActions.Update`: in-order,
//!   one-shot, removed before triggering)
//! - actions with `Delay` / `DelayHost` (`DelayableActionSystem`)
//! - a subset of `MissionFunctions.runCommand` (`addRank`, `addRankSilent`,
//!   `setFaction:`, `addFlags:`, `removeFlags:`, `loadConditionalActions:`)
//!
//! Two runtime modes mirror `OS.TestingPassOnly`:
//! - `Normal`           : real gameplay (e.g. `addRank` without a faction crashes)
//! - `VerificationTests`: official Run Verification Tests semantics (addRank
//!   skips without a faction, plus the official `VerifyExtensionInfo` /
//!   `ExtensionTests` findings). Comparing the two produces the
//!   "test pass != runtime pass" report.

use hnx_diag::{analyze, Severity};
use hnx_model::{DocKind, Document, Project};
use hnx_text::{FileId, Span, TextRange};
use hnx_topo::{mission_key, resolve_doc_by_rel};
use hnx_xml::Element;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeMode {
    Normal,
    VerificationTests,
}

impl RuntimeMode {
    pub fn testing_pass_only(self) -> bool {
        self == RuntimeMode::VerificationTests
    }
    pub fn as_str(self) -> &'static str {
        match self {
            RuntimeMode::Normal => "normal",
            RuntimeMode::VerificationTests => "verification_tests",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimConfig {
    pub mode: RuntimeMode,
    pub seed: u64,
    pub max_events: usize,
    pub max_steps: usize,
}

impl Default for SimConfig {
    fn default() -> Self {
        Self {
            mode: RuntimeMode::Normal,
            seed: 1,
            max_events: 5000,
            max_steps: 10000,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SimStatus {
    Completed,
    FailedBoot,
    LimitReached,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Boot,
    NodeLoad,
    PostAllLoaded,
    CoreBind,
    StartingActions,
    StartingMission,
    Update,
    Verification,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventStatus {
    Ok,
    Skipped,
    Warning,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimEvent {
    pub seq: u64,
    pub at_ms: u64,
    pub phase: Phase,
    pub kind: String,
    pub status: EventStatus,
    /// Diagnostic-like code when the event maps to a known pitfall (e.g. HN409).
    pub rule: Option<String>,
    pub message: String,
    pub doc: Option<String>,
    pub span: Option<Span>,
    pub subject: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimError {
    pub seq: u64,
    pub at_ms: u64,
    pub code: String,
    pub message: String,
    pub doc: Option<String>,
    pub span: Option<Span>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Simulation {
    pub mode: RuntimeMode,
    pub seed: u64,
    pub status: SimStatus,
    pub events: Vec<SimEvent>,
    pub errors: Vec<SimError>,
    pub final_flags: Vec<String>,
    pub final_faction: Option<String>,
    pub final_rank: Option<i64>,
    pub missions_started: Vec<String>,
    pub visible_nodes: Vec<String>,
    pub note: String,
}

// World ---------------------------------------------------------------------

#[derive(Debug, Clone)]
struct SimNode {
    id_name: String,
    ip: String,
    ip_random: bool,
    visible: bool,
    crashed: bool,
    admin_ip: Option<String>,
    links: Vec<usize>,
}

#[derive(Debug, Clone)]
struct FactionState {
    name: String,
    player_value: i64,
    needed_value: i64,
}

#[derive(Debug, Clone)]
struct CondSetInstance {
    doc: FileId,
    cond_elem: usize,
    actions: Vec<(FileId, usize)>,
}

#[derive(Debug, Clone)]
struct PendingDelayed {
    due_ms: u64,
    order: u64,
    doc: FileId,
    elem: usize,
    host: usize,
    label: String,
}

struct World {
    time_ms: u64,
    nodes: Vec<SimNode>,
    this_computer: Option<usize>,
    mail_server: Option<usize>,
    academic_db: Option<usize>,
    isp_comp: Option<usize>,
    flags: BTreeSet<String>,
    factions: BTreeMap<String, FactionState>,
    current_faction: Option<String>,
    current_mission: Option<String>,
    mission_complete: bool,
    connected_node: Option<usize>,
    os_actions: Vec<CondSetInstance>,
    pending: Vec<PendingDelayed>,
    pending_order: u64,
    exes: Vec<String>,
}

struct Rng(u64);
impl Rng {
    fn new(seed: u64) -> Self {
        Rng(if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed })
    }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn ip(&mut self) -> String {
        let v = self.next();
        format!(
            "10.{}.{}.{}",
            (v >> 16) & 0xff,
            (v >> 8) & 0xff,
            ((v & 0xff) | 1) % 254 + 1
        )
    }
}

// Engine --------------------------------------------------------------------

struct Engine<'a> {
    project: &'a Project,
    config: SimConfig,
    world: World,
    events: Vec<SimEvent>,
    seq: u64,
    steps: usize,
    fatal: bool,
    limit_hit: bool,
    rng: Rng,
    missions_started: Vec<String>,
       pending_limit: bool,
}

impl<'a> Engine<'a> {
    fn new(project: &'a Project, config: SimConfig) -> Self {
        let rng = Rng::new(config.seed);
        Self {
            project,
            world: World {
                time_ms: 0,
                nodes: Vec::new(),
                this_computer: None,
                mail_server: None,
                academic_db: None,
                isp_comp: None,
                flags: BTreeSet::new(),
                factions: BTreeMap::new(),
                current_faction: None,
                current_mission: None,
                mission_complete: false,
                connected_node: None,
                os_actions: Vec::new(),
                pending: Vec::new(),
                pending_order: 0,
                exes: Vec::new(),
            },
            events: Vec::new(),
            seq: 0,
            steps: 0,
            fatal: false,
            limit_hit: false,
            rng,
            missions_started: Vec::new(),
            config,
            pending_limit: false,
        }
    }

    fn testing(&self) -> bool {
        self.config.mode.testing_pass_only()
    }

    fn emit(
        &mut self,
        phase: Phase,
        kind: &str,
        status: EventStatus,
        rule: Option<&str>,
        message: impl Into<String>,
        src: Option<(FileId, TextRange)>,
        subject: Option<String>,
    ) -> u64 {
        let project = self.project;
        let (doc, span) = match src {
            Some((fid, range)) => project
                .doc_opt(fid)
                .map(|d| (Some(d.rel_path.clone()), Some(d.span(range))))
                .unwrap_or((None, None)),
            None => (None, None),
        };
        self.seq += 1;
        let seq = self.seq;
        self.events.push(SimEvent {
            seq,
            at_ms: self.world.time_ms,
            phase,
            kind: kind.to_string(),
            status,
            rule: rule.map(|s| s.to_string()),
            message: message.into(),
            doc,
            span,
            subject,
        });
        seq
    }

    fn error(
        &mut self,
        phase: Phase,
        rule: Option<&str>,
        message: impl Into<String>,
        src: Option<(FileId, TextRange)>,
        subject: Option<String>,
    ) -> u64 {
        self.emit(phase, "error", EventStatus::Error, rule, message, src, subject)
    }

    // -- boot ---------------------------------------------------------------

    fn boot(&mut self) {
        let project = self.project;
        self.emit(
            Phase::Boot,
            "session_start",
            EventStatus::Ok,
            None,
            format!(
                "LoadNewExtensionSession(mode={}, seed={})",
                self.config.mode.as_str(),
                self.config.seed
            ),
            None,
            None,
        );

        // Nodes: loadComputer + CheckAndAssignCoreServer per node (in netMap order).
        let node_count = project.nodes.len();
        for idx in 0..node_count {
            if self.fatal {
                return;
            }
            let n = &project.nodes[idx];
            let doc = project.doc(n.doc);
            let root = doc.cst.element(n.elem);
            let (ip, ip_random) = match &n.ip {
                Some(ip) => (ip.clone(), false),
                None => (self.rng.ip(), true),
            };
            let sim_node = SimNode {
                id_name: n.id_name.clone(),
                ip,
                ip_random,
                visible: false,
                crashed: false,
                admin_ip: None,
                links: Vec::new(),
            };
            let ip_text = sim_node.ip.clone();
            self.world.nodes.push(sim_node);
            self.emit(
                Phase::NodeLoad,
                "node_loaded",
                EventStatus::Ok,
                None,
                format!(
                    "loadComputer: id={} name={} ip={}{}",
                    n.id_name,
                    n.name,
                    ip_text,
                    if ip_random { " (random)" } else { "" }
                ),
                Some((n.doc, root.name_range)),
                Some(n.id_name.clone()),
            );

            // Immediate links (ComputerLoader <link>).
            let links: Vec<usize> = n
                .refs
                .iter()
                .filter(|r| r.rel == "link")
                .filter_map(|r| self.resolve_and_log_link(idx, r, n.doc, Phase::NodeLoad))
                .collect();
            self.world.nodes[idx].links.extend(links);

            self.bind_core_server(idx);
        }
        if self.fatal {
            return;
        }

        // Deferred links (dlink / positionNear) after every node is loaded.
        for idx in 0..node_count {
            let n = &project.nodes[idx];
            let refs: Vec<(String, String, FileId, TextRange, usize)> = n
                .refs
                .iter()
                .filter(|r| r.rel == "dlink" || r.rel == "position_near")
                .map(|r| {
                    (
                        r.rel.clone(),
                        r.raw.clone(),
                        n.doc,
                        r.target_range,
                        r.elem,
                    )
                })
                .collect();
            for (rel, raw, doc_id, range, _elem) in refs {
                if rel == "dlink" {
                    let resolution = if raw.trim().is_empty() {
                        None
                    } else {
                        project.resolve_computer(raw.trim()).node
                    };
                    match resolution {
                        Some(to) => {
                            self.world.nodes[idx].links.push(to);
                            self.emit(
                                Phase::PostAllLoaded,
                                "link_resolved",
                                EventStatus::Ok,
                                None,
                                format!(
                                    "dlink {} -> {} (raw={})",
                                    project.nodes[idx].id_name,
                                    project.nodes[to].id_name,
                                    raw.trim()
                                ),
                                Some((doc_id, range)),
                                Some(format!("dlink:{}", raw.trim())),
                            );
                        }
                        None => {
                            self.emit(
                                Phase::PostAllLoaded,
                                "link_unresolved",
                                EventStatus::Skipped,
                                None,
                                format!(
                                    "dlink {} -> `{}` unresolved: game silently ignores it (no link added)",
                                    project.nodes[idx].id_name,
                                    raw.trim()
                                ),
                                Some((doc_id, range)),
                                Some(format!("dlink:{}", raw.trim())),
                            );
                        }
                    }
                } else {
                    // positionNear: layout only, never a link.
                    let resolution = if raw.trim().is_empty() {
                        None
                    } else {
                        project.resolve_computer(raw.trim()).node
                    };
                    let msg = match resolution {
                        Some(to) => format!(
                            "positionNear {} -> {} resolved (layout only; not a connection)",
                            project.nodes[idx].id_name,
                            project.nodes[to].id_name
                        ),
                        None => format!(
                            "positionNear {} -> `{}` unresolved: location unchanged (layout only)",
                            project.nodes[idx].id_name,
                            raw.trim()
                        ),
                    };
                    self.emit(
                        Phase::PostAllLoaded,
                        "layout_resolved",
                        if resolution.is_some() {
                            EventStatus::Ok
                        } else {
                            EventStatus::Skipped
                        },
                        None,
                        msg,
                        Some((doc_id, range)),
                        Some(format!("positionNear:{}", raw.trim())),
                    );
                }
            }
        }

        // jmail fallback: only created when no node resolves to "jmail".
        if project.resolve_computer("jmail").node.is_none() {
            self.emit(
                Phase::Boot,
                "jmail_fallback_created",
                EventStatus::Ok,
                None,
                "no node with id/name/ip `jmail`: session loader creates a fallback jmail node (modeled as note only)",
                None,
                Some("jmail".into()),
            );
        }

        // StartingVisibleNodes: unresolved entries are silently skipped.
        let visible = project.info.starting_visible_nodes.clone();
        for name in visible {
            match project.resolve_computer(&name).node {
                Some(idx) => {
                    self.world.nodes[idx].visible = true;
                    let id = project.nodes[idx].id_name.clone();
                    self.emit(
                        Phase::Boot,
                        "node_discovered",
                        EventStatus::Ok,
                        None,
                        format!("discoverNode({name}) -> {}", id),
                        None,
                        Some(id),
                    );
                }
                None => {
                    self.emit(
                        Phase::Boot,
                        "node_discover_skipped",
                        EventStatus::Skipped,
                        None,
                        format!("StartingVisibleNodes `{name}` unresolved: silently skipped"),
                        None,
                        Some(name.clone()),
                    );
                }
            }
        }

        // Factions.
        let faction_paths = project.info.factions.clone();
        for path in faction_paths {
            let Some(fid) = resolve_doc_by_rel(project, &path) else {
                self.error(
                    Phase::Boot,
                    Some("HN108"),
                    format!("Error loading Faction: {path} (file not found)"),
                    None,
                    Some(path.clone()),
                );
                self.fatal = true;
                return;
            };
            let (id, name, needed, range) = read_faction(project.doc(fid));
            let id = id.unwrap_or_else(|| {
                path.rsplit(['/', '\\'])
                    .next()
                    .unwrap_or("faction")
                    .trim_end_matches(".xml")
                    .to_string()
            });
            let name = name.unwrap_or_else(|| id.clone());
            self.world.factions.insert(
                id.to_ascii_lowercase(),
                FactionState {
                    name: name.clone(),
                    player_value: 0,
                    needed_value: needed.unwrap_or(100).max(1),
                },
            );
            self.emit(
                Phase::Boot,
                "faction_loaded",
                EventStatus::Ok,
                None,
                format!("Faction loaded: id={id} name={name}"),
                Some((fid, range)),
                Some(id),
            );
        }

        // Theme (built-in enum name or custom theme file).
        let theme = project.info.starting_theme.to_ascii_lowercase();
        const BUILTIN: &[&str] = &[
            "terminalonlyblack",
            "hacknetblue",
            "hacknetteal",
            "hacknetyellow",
            "hackergreen",
            "hacknetwhite",
            "hacknetpurple",
            "hacknetmint",
        ];
        let theme_ok = BUILTIN.contains(&theme.as_str()) || project.root.join(&theme).is_file();
        self.emit(
            Phase::Boot,
            "theme_applied",
            if theme_ok { EventStatus::Ok } else { EventStatus::Warning },
            None,
            if theme_ok {
                format!("theme `{theme}` applied")
            } else {
                format!("theme `{theme}` neither built-in nor an existing file: game keeps default theme silently")
            },
            None,
            Some(theme),
        );

        // StartingActions -> LoadIntoOS.
        if let Some(path) = project.info.starting_actions.clone() {
            match resolve_doc_by_rel(project, &path) {
                Some(fid) => {
                    if !self.load_conditional_doc(fid, Phase::StartingActions) {
                        return;
                    }
                    self.emit(
                        Phase::StartingActions,
                        "starting_actions_loaded",
                        EventStatus::Ok,
                        None,
                        format!("RunnableConditionalActions.LoadIntoOS({path}) -> {} set(s)", self.world.os_actions.len()),
                        Some((fid, TextRange::new(0, 0))),
                        None,
                    );
                }
                None => {
                    self.error(
                        Phase::StartingActions,
                        Some("HN106"),
                        format!("StartingActions file `{path}` not found: File.OpenRead throws FileNotFoundException"),
                        None,
                        Some(path),
                    );
                    self.fatal = true;
                    return;
                }
            }
        }

        // StartingMission: scheduled for next frame by SendStartingEmailForActiveExtensionNextFrame
        // only when StartingMissionPath != null && !StartsWithTutorial && !HasIntroStartup.
        if let Some(path) = project.info.starting_mission.clone() {
            let deferred = project.info.starts_with_tutorial || project.info.has_intro_startup;
            if deferred {
                self.emit(
                    Phase::StartingMission,
                    "starting_mission_deferred",
                    EventStatus::Skipped,
                    None,
                    "StartingMission is not auto-started because HasIntroStartup or StartsWithTutorial is true",
                    None,
                    Some(path),
                );
            } else {
                self.start_mission(&path);
            }
        }
    }

    fn resolve_and_log_link(
        &mut self,
        from: usize,
        r: &hnx_model::NodeRef,
        doc_id: FileId,
        phase: Phase,
    ) -> Option<usize> {
        let project = self.project;
        let from_id = project.nodes[from].id_name.clone();
        let raw = r.raw.trim();
        let resolution = if raw.is_empty() {
            None
        } else {
            project.resolve_computer(raw).node
        };
        match resolution {
            Some(to) => {
                self.emit(
                    phase,
                    "link_resolved",
                    EventStatus::Ok,
                    None,
                    format!("link {} -> {} (raw={})", from_id, project.nodes[to].id_name, raw),
                    Some((doc_id, r.target_range)),
                    Some(format!("link:{}", raw)),
                );
                Some(to)
            }
            None => {
                self.emit(
                    phase,
                    "link_unresolved",
                    EventStatus::Skipped,
                    None,
                    format!(
                        "link {} -> `{raw}` unresolved: game silently ignores it (no link added)", from_id
                    ),
                    Some((doc_id, r.target_range)),
                    Some(format!("link:{raw}")),
                );
                None
            }
        }
    }

    fn node_has_tag(&self, node_idx: usize, tag: &str) -> bool {
        let project = self.project;
        let n = &project.nodes[node_idx];
        if n.has_daemon(tag) {
            return true;
        }
        let doc = project.doc(n.doc);
        let root = doc.cst.element(n.elem);
        root.children.iter().any(|&cid| doc.cst.element(cid).name == tag)
    }

    /// Faithful replica of ExtensionLoader.CheckAndAssignCoreServer.
    fn bind_core_server(&mut self, idx: usize) {
        let project = self.project;
        let n = &project.nodes[idx];
        let doc_id = n.doc;
        let root_span = project.doc(doc_id).span(project.doc(doc_id).cst.element(n.elem).name_range);
        let id_lower = n.id_name.to_ascii_lowercase();

        if id_lower == "academic" && self.node_has_tag(idx, "academicDatabase") {
            self.world.academic_db = Some(idx);
            self.emit(
                Phase::CoreBind,
                "core_server_bound",
                EventStatus::Ok,
                None,
                "academic node bound as netMap.academicDatabase",
                Some((doc_id, root_span_range(&root_span))),
                Some(n.id_name.clone()),
            );
        }
        if id_lower == "jmail" && self.node_has_tag(idx, "mailServer") {
            self.world.mail_server = Some(idx);
            self.emit(
                Phase::CoreBind,
                "core_server_bound",
                EventStatus::Ok,
                None,
                "jmail node bound as netMap.mailServer",
                Some((doc_id, root_span_range(&root_span))),
                Some(n.id_name.clone()),
            );
        }
        if id_lower == "ispcomp" {
            if !self.node_has_tag(idx, "ispSystem") {
                self.error(
                    Phase::CoreBind,
                    Some("HN202"),
                    "ispComp Does not have an ISP Daemon on it! (InvalidOperationException in CheckAndAssignCoreServer)",
                    Some((doc_id, root_span_range(&root_span))),
                    Some(n.id_name.clone()),
                );
                self.fatal = true;
                return;
            }
            let dup: Option<usize> = (0..idx).find(|&j| self.world.nodes[j].id_name == "ispComp");
            if let Some(j) = dup {
                self.world.nodes[j].id_name = "ispOriginalComp".into();
                self.world.nodes[j].ip = self.rng.ip();
                self.world.nodes[j].ip_random = true;
                self.emit(
                    Phase::CoreBind,
                    "core_server_bound",
                    EventStatus::Warning,
                    None,
                    format!(
                        "duplicate ispComp: earlier node {} renamed to ispOriginalComp and assigned a random IP",
                        j
                    ),
                    Some((doc_id, root_span_range(&root_span))),
                    Some(n.id_name.clone()),
                );
            }
            self.world.isp_comp = Some(idx);
        }
        if id_lower == "playercomp" {
            self.world.this_computer = Some(idx);
            let ip = self.world.nodes[idx].ip.clone();
            self.world.nodes[idx].admin_ip = Some(ip.clone());
            self.world.nodes[idx].visible = true;
            self.emit(
                Phase::CoreBind,
                "core_server_bound",
                EventStatus::Ok,
                None,
                format!("playercomp becomes thisComputer (adminIP = ip = {ip}, visible)"),
                Some((doc_id, root_span_range(&root_span))),
                Some(n.id_name.clone()),
            );
        }
    }

    fn start_mission(&mut self, path: &str) {
        let project = self.project;
        let Some(fid) = resolve_doc_by_rel(project, path) else {
            self.error(
                Phase::StartingMission,
                Some("HN104"),
                format!("Starting Mission File does not exist! ({path}): FileNotFoundException in SendStartingEmailForActiveExtensionNextFrame"),
                None,
                Some(path.to_string()),
            );
            return;
        };
        let Some(m) = project.missions.iter().find(|m| m.doc == fid) else {
            self.error(
                Phase::StartingMission,
                Some("HN301"),
                format!("{path} is not a valid mission (missing <mission> root): readMission returns null / throws"),
                None,
                Some(path.to_string()),
            );
            return;
        };
        let key = mission_key(project, m);
        self.world.current_mission = Some(key.clone());
        self.missions_started.push(key.clone());
        let doc = project.doc(fid);
        let root = doc.cst.element(m.elem);
        self.emit(
            Phase::StartingMission,
            "mission_loaded",
            EventStatus::Ok,
            None,
            format!("currentMission = {key} ({path})"),
            Some((fid, root.name_range)),
            Some(key.clone()),
        );
        self.emit(
            Phase::StartingMission,
            "starting_email",
            EventStatus::Ok,
            None,
            "ActiveMission.sendEmail(os) -> email queued",
            Some((fid, root.name_range)),
            Some(key),
        );
        // ActivateSuppressedStartFunctionIfPresent -> missionStart command.
        if let Some(elem_id) = m.mission_start_elem {
            let elem = doc.cst.element(elem_id);
            let cmd = elem.text(&doc.text);
            let cmd = cmd.trim().to_string();
            if !cmd.is_empty() {
                let value = elem
                    .attr_value("val", &doc.text)
                    .and_then(|v| v.trim().parse::<i64>().ok())
                    .unwrap_or(1);
                self.emit(
                    Phase::StartingMission,
                    "mission_start_command",
                    EventStatus::Ok,
                    None,
                    format!("ActivateSuppressedStartFunctionIfPresent: runCommand({value}, \"{cmd}\")"),
                    Some((fid, elem.name_range)),
                    Some(format!("missionStart:{cmd}")),
                );
                self.run_command(value, &cmd, fid, elem.name_range, Phase::StartingMission);
            }
        }
    }

    // -- conditional action sets -------------------------------------------

    /// Parse a ConditionalActions file and append its sets to `os_actions`.
    fn load_conditional_doc(&mut self, doc_id: FileId, phase: Phase) -> bool {
        let project = self.project;
        let doc = project.doc(doc_id);
        let schema = &project.schema;
        let root = match doc.root() {
            Some(r) if r.name == schema.conditional_actions_root => r,
            other => {
                let range = other
                    .map(|e| e.name_range)
                    .unwrap_or(TextRange::new(0, 0));
                self.error(
                    phase,
                    Some("HN401"),
                    "Unexpected end of file trying to deserialize Runnable Conditional Actions!",
                    Some((doc_id, range)),
                    None,
                );
                self.fatal = true;
                return false;
            }
        };
        let mut sets: Vec<CondSetInstance> = Vec::new();
        for &cid in &root.children {
            let cond = doc.cst.element(cid);
            if schema.is_unregistered_condition(&cond.name) || !schema.conditions.contains_key(&cond.name) {
                self.error(
                    phase,
                    Some("HN402"),
                    format!(
                        "condition <{}> is not registered in SerializableCondition.Deserialize; loading throws 'Unexpected end of file!'",
                        cond.name
                    ),
                    Some((doc_id, cond.name_range)),
                    Some(cond.name.clone()),
                );
                self.fatal = true;
                return false;
            }
            let mut actions = Vec::new();
            for &aid in &cond.children {
                let act = doc.cst.element(aid);
                if !schema.actions.contains_key(&act.name) {
                    self.error(
                        phase,
                        Some("HN403"),
                        format!(
                            "action <{}> is not registered in SerializableAction.Deserialize; loading throws 'Unexpected end of file!'",
                            act.name
                        ),
                        Some((doc_id, act.name_range)),
                        Some(act.name.clone()),
                    );
                    self.fatal = true;
                    return false;
                }
                actions.push((doc_id, aid));
            }
            sets.push(CondSetInstance {
                doc: doc_id,
                cond_elem: cid,
                actions,
            });
        }
        self.world.os_actions.extend(sets);
        let _ = phase;
        true
    }

    fn eval_condition(&mut self, doc_id: FileId, cond_elem: usize, phase: Phase) -> bool {
        let project = self.project;
        let doc = project.doc(doc_id);
        let cond = doc.cst.element(cond_elem);
        let src = &doc.text;
        match cond.name.as_str() {
            "Instantly" => {
                let needs = cond
                    .attr_value("needsMissionComplete", src)
                    .map(|v| v.trim().eq_ignore_ascii_case("true"))
                    .unwrap_or(false);
                if needs {
                    if self.world.current_mission.is_none() {
                        self.error(
                            phase,
                            Some("HN410"),
                            "SCInstantly.Check: currentMission.isComplete() throws NullReferenceException (no currentMission)",
                            Some((doc_id, cond.name_range)),
                            Some("Instantly".into()),
                        );
                        return false;
                    }
                    self.world.mission_complete
                } else {
                    true
                }
            }
            "HasFlags" => {
                let required = cond.attr_value("requiredFlags", src).unwrap_or_default();
                required
                    .split(',')
                    .map(str::trim)
                    .filter(|f| !f.is_empty())
                    .all(|f| self.world.flags.contains(f))
            }
            "OnConnect" => {
                let target = cond.attr_value("target", src).unwrap_or_default();
                let resolved = project.resolve_computer(target.trim()).node;
                let needs = cond
                    .attr_value("needsMissionComplete", src)
                    .map(|v| v.trim().eq_ignore_ascii_case("true"))
                    .unwrap_or(false);
                resolved.is_some()
                    && self.world.connected_node == resolved
                    && (!needs || self.world.mission_complete)
            }
            "OnAdminGained" | "OnDisconnect" => false,
            _ => false,
        }
    }

    /// Replicates RunnableConditionalActions.Update: iterate in order; when a
    /// condition is true remove the set, then trigger its actions in order.
    fn os_update(&mut self, phase: Phase) -> bool {
        let mut i = 0usize;
        let mut triggered_any = false;
        while i < self.world.os_actions.len() {
            if self.limit_reached() {
                return triggered_any;
            }
            let (doc_id, cond_elem) = {
                let s = &self.world.os_actions[i];
                (s.doc, s.cond_elem)
            };
            let matched = self.eval_condition(doc_id, cond_elem, phase);
            if matched {
                let set = self.world.os_actions.remove(i);
                let project = self.project;
                let doc = project.doc(doc_id);
                let cond = doc.cst.element(cond_elem);
                let label = condition_label(cond, &doc.text);
                self.emit(
                    phase,
                    "condition_matched",
                    EventStatus::Ok,
                    None,
                    format!("condition matched: {label}"),
                    Some((doc_id, cond.name_range)),
                    Some(label),
                );
                for (adoc, aelem) in set.actions {
                    if self.limit_reached() {
                        return triggered_any;
                    }
                    self.trigger_action(adoc, aelem, false, phase);
                }
                triggered_any = true;
                // do not increment i: list shifted left
            } else {
                i += 1;
            }
        }
        triggered_any
    }

    fn limit_reached(&mut self) -> bool {
        if self.events.len() >= self.config.max_events || self.steps >= self.config.max_steps {
            if !self.limit_hit {
                self.limit_hit = true;
                self.error(
                    Phase::Update,
                    Some("SIM_LIMIT"),
                    format!(
                        "simulation limit reached (events={}, steps={}); possible infinite action/condition loop",
                        self.events.len(),
                        self.steps
                    ),
                    None,
                    None,
                );
                self.pending_limit = true;
            }
            true
        } else {
            false
        }
    }

    // -- actions ------------------------------------------------------------

    fn trigger_action(&mut self, doc_id: FileId, elem_id: usize, delayed: bool, phase: Phase) {
        let project = self.project;
        let schema = &project.schema;
        let doc = project.doc(doc_id);
        let act = doc.cst.element(elem_id);
        let src = &doc.text;
        let label = action_label(act, src);
        self.emit(
            phase,
            "action_triggered",
            EventStatus::Ok,
            None,
            format!("action {label}"),
            Some((doc_id, act.name_range)),
            Some(label.clone()),
        );

        // Generic Delay / DelayHost handling shared by every delayed action.
        if !delayed {
            if let Some(spec) = schema.actions.get(&act.name) {
                if spec.attrs.contains_key("Delay") {
                    if let Some(raw_delay) = act.attr_value("Delay", src) {
                        match raw_delay.trim().parse::<f64>() {
                            Err(_) => {
                                self.error(
                                    phase,
                                    Some("HN411"),
                                    format!("Delay=\"{}\" is not a number", raw_delay.trim()),
                                    Some((doc_id, act.attr_value_range("Delay").unwrap_or(act.name_range))),
                                    Some(label.clone()),
                                );
                                return;
                            }
                            Ok(d) if d > 0.0 => {
                                self.schedule_delayed_action(doc_id, elem_id, &label, d, phase);
                                return;
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        match act.name.as_str() {
            "RunFunction" => {
                let fname = act
                    .attr_value("FunctionName", src)
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                let value = act
                    .attr_value("FunctionValue", src)
                    .and_then(|v| v.trim().parse::<i64>().ok())
                    .unwrap_or(0);
                if fname.is_empty() {
                    self.error(
                        phase,
                        Some("HN404"),
                        "RunFunction: Invalid function name (FunctionName empty)",
                        Some((doc_id, act.name_range)),
                        Some(label),
                    );
                    return;
                }
                let span_src = act.attr_value_range("FunctionName").unwrap_or(act.name_range);
                self.run_command(value, &fname, doc_id, span_src, phase);
            }
            "AddConditionalActions" => {
                let path = act.attr_value("Filepath", src).unwrap_or_default().trim().to_string();
                match resolve_doc_by_rel(project, &path) {
                    Some(fid) => {
                        self.load_conditional_doc(fid, phase);
                    }
                    None => {
                        self.error(
                            phase,
                            None,
                            format!("AddConditionalActions: Filepath `{path}` not found (FileNotFoundException)"),
                            Some((doc_id, act.attr_value_range("Filepath").unwrap_or(act.name_range))),
                            Some(label),
                        );
                    }
                }
            }
            "HideNode" | "ShowNode" => {
                let attr = if act.name == "HideNode" { "TargetComp" } else { "Target" };
                let raw = act.attr_value(attr, src).unwrap_or_default().trim().to_string();
                match project.resolve_computer(&raw).node {
                    Some(idx) => {
                        let visible = act.name == "ShowNode";
                        self.world.nodes[idx].visible = visible;
                        let id = project.nodes[idx].id_name.clone();
                        self.emit(
                            phase,
                            "node_visibility_changed",
                            EventStatus::Ok,
                            None,
                            format!("{}: {} visible={}", act.name, id, visible),
                            Some((doc_id, act.attr_value_range(attr).unwrap_or(act.name_range))),
                            Some(id),
                        );
                    }
                    None => {
                        self.error(
                            phase,
                            None,
                            format!("{}: target `{raw}` not found (NullReferenceException)", act.name),
                            Some((doc_id, act.attr_value_range(attr).unwrap_or(act.name_range))),
                            Some(label),
                        );
                    }
                }
            }
            "CrashComputer" => {
                let raw = act.attr_value("TargetComp", src).unwrap_or_default().trim().to_string();
                match project.resolve_computer(&raw).node {
                    Some(idx) => {
                        self.world.nodes[idx].crashed = true;
                        let id = project.nodes[idx].id_name.clone();
                        self.emit(
                            phase,
                            "node_crashed",
                            EventStatus::Ok,
                            None,
                            format!("CrashComputer: {id}"),
                            Some((doc_id, act.attr_value_range("TargetComp").unwrap_or(act.name_range))),
                            Some(id),
                        );
                    }
                    None => {
                        self.error(
                            phase,
                            None,
                            format!("CrashComputer: target `{raw}` not found (NullReferenceException)"),
                            Some((doc_id, act.name_range)),
                            Some(label),
                        );
                    }
                }
            }
            "ChangeIP" => {
                let raw = act.attr_value("TargetComp", src).unwrap_or_default().trim().to_string();
                let new_ip = act.attr_value("NewIP", src).unwrap_or_default().trim().to_string();
                match project.resolve_computer(&raw).node {
                    Some(idx) if !new_ip.is_empty() => {
                        let old = self.world.nodes[idx].ip.clone();
                        self.world.nodes[idx].ip = new_ip.clone();
                        let id = project.nodes[idx].id_name.clone();
                        self.emit(
                            phase,
                            "ip_changed",
                            EventStatus::Ok,
                            None,
                            format!("ChangeIP: {id} {old} -> {new_ip}"),
                            Some((doc_id, act.attr_value_range("NewIP").unwrap_or(act.name_range))),
                            Some(id),
                        );
                    }
                    _ => {
                        self.error(
                            phase,
                            None,
                            format!("ChangeIP: target `{raw}` not found or NewIP empty"),
                            Some((doc_id, act.name_range)),
                            Some(label),
                        );
                    }
                }
            }
            "KillExe" => {
                let exe = act.attr_value("ExeName", src).unwrap_or_default().trim().to_string();
                if exe == "*" {
                    let count = self.world.exes.len();
                    self.world.exes.clear();
                    self.emit(
                        phase,
                        "action_skipped",
                        EventStatus::Warning,
                        Some("HN408"),
                        format!("KillExe(\"*\"): matches every exe (cleared {count} simulated exe(s))"),
                        Some((doc_id, act.name_range)),
                        Some(label),
                    );
                } else {
                    self.world.exes.retain(|e| !e.to_ascii_lowercase().contains(&exe.to_ascii_lowercase()));
                    self.emit(
                        phase,
                        "action_skipped",
                        EventStatus::Ok,
                        None,
                        format!("KillExe({exe}): modeled on simulated exe list"),
                        Some((doc_id, act.name_range)),
                        Some(label),
                    );
                }
            }
            "LaunchHackScript" => {
                self.emit(
                    phase,
                    "hack_script_launched",
                    EventStatus::Skipped,
                    None,
                    "LaunchHackScript: background thread with Thread.Sleep is not executed by the simulator (non-deterministic)",
                    Some((doc_id, act.name_range)),
                    Some(label),
                );
            }
            "SwitchToTheme" => {
                let theme = act.attr_value("ThemePathOrName", src).unwrap_or_default().trim().to_string();
                let lower = theme.to_ascii_lowercase();
                const BUILTIN: &[&str] = &[
                    "terminalonlyblack", "hacknetblue", "hacknetteal", "hacknetyellow",
                    "hackergreen", "hacknetwhite", "hacknetpurple", "hacknetmint",
                ];
                let ok = BUILTIN.contains(&lower.as_str()) || project.root.join(&lower).is_file();
                self.emit(
                    phase,
                    "theme_switched",
                    if ok { EventStatus::Ok } else { EventStatus::Warning },
                    None,
                    if ok {
                        format!("SwitchToTheme: {theme}")
                    } else {
                        format!("SwitchToTheme: `{theme}` not found; game writes xserver_error.txt")
                    },
                    Some((doc_id, act.name_range)),
                    Some(label),
                );
            }
            "SaveGame" => {
                self.emit(
                    phase,
                    "save_game",
                    EventStatus::Ok,
                    None,
                    "SaveGame: modeled as successful save",
                    Some((doc_id, act.name_range)),
                    Some(label),
                );
            }
            "AddIRCMessage" => {
                let raw = act.attr_value("TargetComp", src).unwrap_or_default().trim().to_string();
                match project.resolve_computer(&raw).node {
                    None => {
                        self.error(
                            phase,
                            None,
                            format!("SAAddIRCMessage: TargetComp `{raw}` not found (NullReferenceException)"),
                            Some((doc_id, act.name_range)),
                            Some(label),
                        );
                    }
                    Some(idx) => {
                        if self.node_has_tag(idx, "IRCDaemon") {
                            self.emit(
                                phase,
                                "irc_message",
                                EventStatus::Ok,
                                None,
                                format!("AddIRCMessage -> {}", project.nodes[idx].id_name),
                                Some((doc_id, act.name_range)),
                                Some(label),
                            );
                        } else {
                            self.error(
                                phase,
                                None,
                                format!(
                                    "SAAddIRCMessage: node `{raw}` does not contain an IRC server daemon (NullReferenceException)"
                                ),
                                Some((doc_id, act.name_range)),
                                Some(label),
                            );
                        }
                    }
                }
            }
            other => {
                self.emit(
                    phase,
                    "action_skipped",
                    EventStatus::Skipped,
                    None,
                    format!("{other}: not modeled in M3 simulator"),
                    Some((doc_id, act.name_range)),
                    Some(label),
                );
            }
        }
    }

    fn schedule_delayed_action(&mut self, doc_id: FileId, elem_id: usize, label: &str, delay_sec: f64, phase: Phase) {
        let project = self.project;
        let doc = project.doc(doc_id);
        let act = doc.cst.element(elem_id);
        let src = &doc.text;
        let host_attr = if act.name == "AddIRCMessage" { "TargetComp" } else { "DelayHost" };
        let host_raw = act.attr_value(host_attr, src).unwrap_or_default().trim().to_string();
        let host_span = act.attr_value_range(host_attr).unwrap_or(act.name_range);
        let resolution = if host_raw.is_empty() {
            None
        } else {
            project.resolve_computer(&host_raw).node
        };
        let host_idx = match resolution {
            None => {
                let rule = "HN406";
                let msg = if host_raw.is_empty() {
                    format!(
                        "<{}> has Delay={} but no {host_attr}: Programs.getComputer(..., null) returns null -> NullReferenceException",
                        act.name, delay_sec
                    )
                } else {
                    format!(
                        "<{}> {host_attr}=\"{host_raw}\" does not resolve to a node: NullReferenceException at Trigger",
                        act.name
                    )
                };
                self.error(phase, Some(rule), msg, Some((doc_id, host_span)), Some(label.to_string()));
                return;
            }
            Some(idx) => idx,
        };
        let supports = self.project.schema.delayable_daemon_tags.iter().any(|d| self.node_has_tag(host_idx, d));
        if !supports {
            let host_id = project.nodes[host_idx].id_name.clone();
            self.error(
                phase,
                Some("HN407"),
                format!(
                    "<{}> delay host `{host_raw}` ({host_id}) has no IRCDaemon/FastActionHost: InvalidOperationException(\"Target computer ... does not contain a Daemon that supports delayable actions\")",
                    act.name
                ),
                Some((doc_id, host_span)),
                Some(label.to_string()),
            );
            return;
        }
        let delay_ms = (delay_sec * 1000.0).round().max(0.0) as u64;
        let due_ms = self.world.time_ms.saturating_add(delay_ms);
        self.world.pending_order += 1;
        let order = self.world.pending_order;
        self.world.pending.push(PendingDelayed {
            due_ms,
            order,
            doc: doc_id,
            elem: elem_id,
            host: host_idx,
            label: label.to_string(),
        });
        let host_id = project.nodes[host_idx].id_name.clone();
        self.emit(
            phase,
            "delayed_scheduled",
            EventStatus::Ok,
            None,
            format!("{label} scheduled on {host_id}: fires at +{due_ms} ms (delay {delay_sec}s)"),
            Some((doc_id, act.name_range)),
            Some(label.to_string()),
        );
    }

    fn fire_due(&mut self, phase: Phase) -> usize {
        let now = self.world.time_ms;
        let mut due: Vec<PendingDelayed> = Vec::new();
        let mut rest: Vec<PendingDelayed> = Vec::new();
        for p in self.world.pending.drain(..) {
            if p.due_ms <= now {
                due.push(p);
            } else {
                rest.push(p);
            }
        }
        self.world.pending = rest;
        due.sort_by_key(|p| (p.due_ms, p.order));
        let count = due.len();
        for p in due {
            if self.limit_reached() {
                break;
            }
            self.events.push(SimEvent {
                seq: {
                    self.seq += 1;
                    self.seq
                },
                at_ms: p.due_ms,
                phase,
                kind: "delayed_fired".into(),
                status: EventStatus::Ok,
                rule: None,
                message: format!("{} fired (scheduled on node #{})", p.label, p.host),
                doc: None,
                span: None,
                subject: Some(p.label.clone()),
            });
            self.trigger_action(p.doc, p.elem, true, phase);
        }
        count
    }

    // -- MissionFunctions.runCommand subset ---------------------------------

    fn run_command(&mut self, value: i64, name: &str, doc_id: FileId, span: TextRange, phase: Phase) {
        let name = name.trim();
        if let Some(rest) = name.strip_prefix("addFlags:") {
            let flags: Vec<String> = rest
                .split(',')
                .map(str::trim)
                .filter(|f| !f.is_empty())
                .map(|f| f.to_string())
                .collect();
            for f in &flags {
                self.world.flags.insert(f.clone());
            }
            self.emit(
                phase,
                "flag_set",
                EventStatus::Ok,
                None,
                format!("addFlags: {}", flags.join(", ")),
                Some((doc_id, span)),
                Some(flags.join(",")),
            );
            return;
        }
        if let Some(rest) = name.strip_prefix("removeFlags:") {
            for f in rest.split(',').map(str::trim).filter(|f| !f.is_empty()) {
                self.world.flags.remove(f);
            }
            self.emit(
                phase,
                "flag_removed",
                EventStatus::Ok,
                None,
                format!("removeFlags: {}", rest.trim()),
                Some((doc_id, span)),
                Some(rest.trim().to_string()),
            );
            return;
        }
        if let Some(rest) = name.strip_prefix("setFaction:") {
            let key = rest.trim().to_ascii_lowercase();
            if self.world.factions.contains_key(&key) {
                self.world.current_faction = Some(key.clone());
                self.emit(
                    phase,
                    "faction_set",
                    EventStatus::Ok,
                    None,
                    format!("setFaction: {rest} (currentFaction = {rest})"),
                    Some((doc_id, span)),
                    Some(rest.trim().to_string()),
                );
            } else if self.testing() {
                self.error(
                    phase,
                    Some("SIM_FACTION_NOT_FOUND"),
                    format!("setFaction: NullReferenceException(\"Faction {} not found for setFaction action!\") in VerificationTests mode", rest.trim()),
                    Some((doc_id, span)),
                    Some(name.to_string()),
                );
            } else {
                // Normal mode: the game returns silently when the faction is missing.
                self.emit(
                    phase,
                    "faction_set",
                    EventStatus::Skipped,
                    None,
                    format!("setFaction: `{}` not found; normal mode returns silently (currentFaction unchanged)", rest.trim()),
                    Some((doc_id, span)),
                    Some(rest.trim().to_string()),
                );
            }
            return;
        }
        if name == "addRank" || name == "addRankSilent" {
            if !self.testing() || self.world.current_faction.is_some() {
                match self.world.current_faction.clone() {
                    Some(fid) => {
                        if let Some(f) = self.world.factions.get_mut(&fid) {
                            f.player_value += value;
                            let new_val = f.player_value;
                            let rank = compute_rank(new_val, f.needed_value);
                            let fname = f.name.clone();
                            self.emit(
                                phase,
                                "rank_changed",
                                EventStatus::Ok,
                                None,
                                format!("{name}({value}): faction `{fname}` playerValue={new_val} rank={rank}"),
                                Some((doc_id, span)),
                                Some(fname),
                            );
                        }
                    }
                    None => {
                        self.error(
                            phase,
                            Some("HN409"),
                            format!(
                                "NullReferenceException in os.currentFaction.addValue ({name}): currentFaction is null; TestingPassOnly=false so the branch is not skipped"
                            ),
                            Some((doc_id, span)),
                            Some(name.to_string()),
                        );
                    }
                }
            } else {
                self.emit(
                    phase,
                    "action_skipped",
                    EventStatus::Skipped,
                    Some("HN409"),
                    format!("{name} skipped in VerificationTests mode because currentFaction is null (!TestingPassOnly || currentFaction != null)"),
                    Some((doc_id, span)),
                    Some(name.to_string()),
                );
            }
            return;
        }
        if let Some(rest) = name.strip_prefix("addRankFaction:") {
            let key = rest.trim().to_ascii_lowercase();
            if let Some(f) = self.world.factions.get_mut(&key) {
                f.player_value += value;
                let fname = f.name.clone();
                let new_val = f.player_value;
                self.emit(
                    phase,
                    "rank_changed",
                    EventStatus::Ok,
                    None,
                    format!("addRankFaction:{rest} ({value}) -> {fname} playerValue={new_val}"),
                    Some((doc_id, span)),
                    Some(rest.trim().to_string()),
                );
            } else {
                self.emit(
                    phase,
                    "action_skipped",
                    EventStatus::Skipped,
                    None,
                    format!("addRankFaction: faction `{}` not found; loop ends silently", rest.trim()),
                    Some((doc_id, span)),
                    Some(rest.trim().to_string()),
                );
            }
            return;
        }
        if let Some(path) = name.strip_prefix("loadConditionalActions:") {
            match resolve_doc_by_rel(self.project, path.trim()) {
                Some(fid) => {
                    self.load_conditional_doc(fid, phase);
                }
                None => {
                    self.error(
                        phase,
                        None,
                        format!("loadConditionalActions: `{}` not found (FileNotFoundException in LoadIntoOS)", path.trim()),
                        Some((doc_id, span)),
                        Some(path.trim().to_string()),
                    );
                }
            }
            return;
        }
        if name.starts_with("setHubServer:") || name.starts_with("setAssetServer:") {
            self.emit(
                phase,
                "action_skipped",
                EventStatus::Skipped,
                None,
                format!("{name}: hub/asset server reference not modeled"),
                Some((doc_id, span)),
                Some(name.to_string()),
            );
            return;
        }
        // Audio / visual / unknown commands are recorded as skipped, not errors.
        self.emit(
            phase,
            "action_skipped",
            EventStatus::Skipped,
            None,
            format!("RunFunction `{name}`: not modeled in M3 simulator"),
            Some((doc_id, span)),
            Some(name.to_string()),
        );
    }

    // -- main loop ----------------------------------------------------------

    fn run_loop(&mut self) {
        loop {
            self.steps += 1;
            if self.limit_reached() {
                break;
            }
            let matched = self.os_update(Phase::Update);
            let fired = self.fire_due(Phase::Update);
            if self.limit_reached() {
                break;
            }
            if matched || fired > 0 {
                continue;
            }
            // Advance virtual time to the next scheduled delayed action.
            if let Some(next_due) = self.world.pending.iter().map(|p| p.due_ms).min() {
                if next_due == self.world.time_ms && fired == 0 {
                    // Defensive: avoid spinning on a due item that could not fire.
                    break;
                }
                self.world.time_ms = next_due;
                continue;
            }
            break;
        }
    }
}

fn root_span_range(span: &Span) -> TextRange {
    TextRange::new(span.byte_start, span.byte_end)
}

fn compute_rank(player_value: i64, needed_value: i64) -> i64 {
    let needed = needed_value.max(1) as f32;
    let num = (player_value as f32).min(needed);
    let max_rank = 5.0f32;
    ((1.0 - num / needed) * max_rank).abs() as i64
}

fn read_faction(doc: &Document) -> (Option<String>, Option<String>, Option<i64>, TextRange) {
    let root = doc.root();
    let elem = doc
        .cst
        .elements
        .iter()
        .find(|e| e.name.ends_with("Faction"))
        .or(root);
    match elem {
        Some(e) => (
            e.attr_value("id", &doc.text).map(|v| v.trim().to_string()).filter(|v| !v.is_empty()),
            e.attr_value("name", &doc.text).map(|v| v.trim().to_string()).filter(|v| !v.is_empty()),
            e.attr_value("neededVal", &doc.text).and_then(|v| v.trim().parse::<i64>().ok()),
            e.name_range,
        ),
        None => (None, None, None, TextRange::new(0, 0)),
    }
}

fn condition_label(cond: &Element, src: &str) -> String {
    let mut parts = Vec::new();
    for a in &cond.attrs {
        parts.push(format!("{}={}", a.name, a.value(src).trim()));
    }
    if parts.is_empty() {
        cond.name.clone()
    } else {
        format!("{}({})", cond.name, parts.join(", "))
    }
}

fn action_label(act: &Element, src: &str) -> String {
    match act.name.as_str() {
        "RunFunction" => format!(
            "RunFunction({})",
            act.attr_value("FunctionName", src).unwrap_or_default().trim()
        ),
        "AddConditionalActions" => format!(
            "AddConditionalActions({})",
            act.attr_value("Filepath", src).unwrap_or_default().trim()
        ),
        other => other.to_string(),
    }
}

// Public API ----------------------------------------------------------------

pub fn run_simulation(project: &Project, config: &SimConfig) -> Simulation {
    let mut engine = Engine::new(project, config.clone());

    // Official verification findings are part of VerificationTests mode before
    // runtime events (matching "Run Verification Tests" calling ExtensionTests +
    // VerifyExtensionInfo).
    if config.mode == RuntimeMode::VerificationTests {
        let findings = official_verify_findings(project);
        for f in findings {
            engine.error(
                Phase::Verification,
                Some(&f.code),
                f.message,
                Some((f.doc, f.range)),
                None,
            );
        }
    }

    engine.boot();
    if !engine.fatal {
        engine.run_loop();
    }
    engine.emit(
        Phase::Done,
        "boot_finished",
        if engine.fatal {
            EventStatus::Error
        } else {
            EventStatus::Ok
        },
        None,
        if engine.fatal {
            "session boot aborted".to_string()
        } else {
            "simulation finished".to_string()
        },
        None,
        None,
    );

    let status = if engine.limit_hit || engine.pending_limit {
        SimStatus::LimitReached
    } else if engine.fatal {
        SimStatus::FailedBoot
    } else {
        SimStatus::Completed
    };

    let errors: Vec<SimError> = engine
        .events
        .iter()
        .filter(|e| e.status == EventStatus::Error)
        .map(|e| SimError {
            seq: e.seq,
            at_ms: e.at_ms,
            code: e.rule.clone().unwrap_or_else(|| "SIM_ERROR".to_string()),
            message: e.message.clone(),
            doc: e.doc.clone(),
            span: e.span,
        })
        .collect();

    let final_rank = engine
        .world
        .current_faction
        .as_ref()
        .and_then(|fid| engine.world.factions.get(fid))
        .map(|f| f.player_value);
    let visible_nodes: Vec<String> = engine
        .world
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.visible)
        .map(|(i, _n)| project.nodes[i].id_name.clone())
        .collect();

    Simulation {
        mode: config.mode,
        seed: config.seed,
        status,
        events: engine.events,
        errors,
        final_flags: engine.world.flags.iter().cloned().collect(),
        final_faction: engine.world.current_faction.clone(),
        final_rank,
        missions_started: engine.missions_started,
        visible_nodes,
        note: "Headless model of extension-relevant OS state. Rendering, audio, terminal input, multiplayer and real HackerScript threads are not simulated; such events are recorded as skipped.".into(),
    }
}

pub struct OfficialFinding {
    pub code: String,
    pub message: String,
    pub doc: FileId,
    pub range: TextRange,
}

fn folder_safe_name(name: &str) -> String {
    let mut s: String = name.replace(' ', "_");
    let invalid: &[char] = &['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
    s.retain(|c| !c.is_control() && !invalid.contains(&c));
    s
}

/// Lightweight replica of what official "Run Verification Tests" reports:
/// `VerifyExtensionInfo` + text-level mission checks + runtime node/mission
/// errors (`ExtensionTests`). Known false positives are preserved on purpose
/// and marked with their diagnostic codes (e.g. HN105 for StartingMission=NONE).
fn official_verify_findings(project: &Project) -> Vec<OfficialFinding> {
    let mut out: Vec<OfficialFinding> = Vec::new();
    let Some(info_id) = project.extension_info_doc else {
        out.push(OfficialFinding {
            code: "HN001".into(),
            message: "No extension info exists for folder (ExtensionInfo.xml missing)".into(),
            doc: FileId(u32::MAX),
            range: TextRange::new(0, 0),
        });
        return out;
    };
    let info_doc = project.doc(info_id);
    let info_root_range = info_doc
        .root()
        .map(|e| e.name_range)
        .unwrap_or(TextRange::new(0, 1.min(info_doc.text.len() as u32)));

    // VerifyExtensionInfo
    match project.info.name.as_deref() {
        None => out.push(OfficialFinding {
            code: "HN101".into(),
            message: "Extension must have a Name".into(),
            doc: info_id,
            range: info_root_range,
        }),
        Some(name) if folder_safe_name(name).trim().is_empty() => out.push(OfficialFinding {
            code: "HN102".into(),
            message: "Extension names require at least one letter or number in them".into(),
            doc: info_id,
            range: info_root_range,
        }),
        _ => {}
    }
    let sm_elem = info_doc.cst.elements_named("StartingMission").into_iter().next();
    let sm_range = sm_elem
        .map(|e| e.name_range)
        .unwrap_or(info_root_range);
    match project.info.starting_mission_raw.as_deref() {
        None | Some("") | Some("NONE") => out.push(OfficialFinding {
            code: "HN105".into(),
            message: "Starting Mission File does not exist! (VerifyExtensionInfo checks FolderPath + \"/\" + StartingMissionPath while NONE/absent becomes null — known official false positive)".into(),
            doc: info_id,
            range: sm_range,
        }),
        Some(path) if !project.root.join(path).is_file() => out.push(OfficialFinding {
            code: "HN104".into(),
            message: "Starting Mission File does not exist!".into(),
            doc: info_id,
            range: sm_range,
        }),
        _ => {}
    }

    // TestAllExtensionNodesRuntime: CheckAndAssignCoreServer for ispComp.
    for n in &project.nodes {
        if n.id_lower() == "ispcomp" && !n.has_daemon("ispSystem") {
            let doc = project.doc(n.doc);
            let root = doc.cst.element(n.elem);
            out.push(OfficialFinding {
                code: "HN202".into(),
                message: "COMPUTER LOAD ERROR: ispComp Does not have an ISP Daemon on it!".into(),
                doc: n.doc,
                range: root.name_range,
            });
        }
    }

    // TestAllExtensionMissions.
    for doc in &project.docs {
        if doc.kind != DocKind::Mission {
            continue;
        }
        match doc.root() {
            Some(r) if r.name == project.schema.mission.root_tag => {}
            other => {
                let range = other
                    .map(|e| e.name_range)
                    .unwrap_or(TextRange::new(0, 0));
                out.push(OfficialFinding {
                    code: "HN301".into(),
                    message: "Error Loading Mission: root tag is not <mission>".into(),
                    doc: doc.id,
                    range,
                });
            }
        }
    }
    for m in &project.missions {
        let doc = project.doc(m.doc);
        let root = doc.cst.element(m.elem);
        if m.goals_elem.is_none() {
            out.push(OfficialFinding {
                code: "HN302".into(),
                message: "<goals> tag was not found where it was expected. It's either missing or out of order.".into(),
                doc: m.doc,
                range: root.name_range,
            });
        }
        if m.next_mission_elem.is_none() {
            out.push(OfficialFinding {
                code: "HN303".into(),
                message: "Could not find \"nextMission\" tag in mission file! This tag needs to exist!".into(),
                doc: m.doc,
                range: root.name_range,
            });
        }
        for goal in &m.goals {
            let gt = goal.goal_type.to_ascii_lowercase();
            if gt == "clearfolder" || gt == "getadminpasswordstring" {
                let ok = goal
                    .target
                    .as_deref()
                    .map(|t| project.resolve_computer(t).node.is_some())
                    .unwrap_or(false);
                if !ok {
                    out.push(OfficialFinding {
                        code: "HN305".into(),
                        message: format!("Error loading mission Goal \"{gt}\" — NullReferenceException (target not found)"),
                        doc: m.doc,
                        range: doc.cst.element(goal.elem).name_range,
                    });
                }
            }
        }
        if !m.has_attachments_close_text {
            out.push(OfficialFinding {
                code: "HN307".into(),
                message: "File does not contain attachments tag at the end of the email! It needs to be there!".into(),
                doc: m.doc,
                range: root.name_range,
            });
        }
    }
    out
}

// Diff report ---------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModeDiffReport {
    pub extension_name: Option<String>,
    pub seed: u64,
    pub verification_errors: usize,
    pub normal_errors: usize,
    pub items: Vec<ModeDiffItem>,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModeDiffItem {
    pub class: String,
    pub code: String,
    pub title: String,
    pub message: String,
    pub doc: Option<String>,
    pub span: Option<Span>,
    pub verification: String,
    pub normal: String,
    pub explanation: String,
    pub sources: Vec<String>,
}

/// Run both modes with the same seed and report divergences.
/// - `TestPassRuntimeFail`: VerificationTests passes, Normal fails.
/// - `TestFailRuntimeOk`   : VerificationTests fails, Normal passes.
pub fn diff_modes(project: &Project, seed: u64) -> ModeDiffReport {
    let normal = run_simulation(
        project,
        &SimConfig {
            mode: RuntimeMode::Normal,
            seed,
            ..Default::default()
        },
    );
    let verification = run_simulation(
        project,
        &SimConfig {
            mode: RuntimeMode::VerificationTests,
            seed,
            ..Default::default()
        },
    );
    let diag = analyze(project);
    let lookup = |code: &str| -> Option<&hnx_diag::Diagnostic> {
        diag.diagnostics.iter().find(|d| d.code == code)
    };
    let sev_label = |s: Severity| match s {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Info => "info",
        Severity::Hint => "hint",
    };
    let make_item = |class: &str, e: &SimError, verification: &str, normal: &str| -> ModeDiffItem {
        let d = lookup(&e.code);
        let table = [
            ("TestPassRuntimeFail", "验证通过但正常运行失败"),
            ("TestFailRuntimeOk", "验证失败但正常运行可行"),
        ];
        let cls_title = table
            .iter()
            .find(|(c, _)| *c == class)
            .map(|(_, t)| *t)
            .unwrap_or(class);
        ModeDiffItem {
            class: class.to_string(),
            code: e.code.clone(),
            title: cls_title.to_string(),
            message: e.message.clone(),
            doc: e.doc.clone(),
            span: e.span,
            verification: verification.to_string(),
            normal: normal.to_string(),
            explanation: d
                .map(|d| d.explain.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| e.message.clone()),
            sources: d.map(|d| d.sources.clone()).unwrap_or_default(),
        }
    };

    let mut items = Vec::new();
    let ver_has_error = !verification.errors.is_empty();
    let nor_has_error = !normal.errors.is_empty();

    if !ver_has_error && nor_has_error {
        for e in &normal.errors {
            items.push(make_item(
                "TestPassRuntimeFail",
                e,
                "pass (0 errors)",
                &format!("error: {} {}", e.code, e.message),
            ));
        }
    } else if ver_has_error && !nor_has_error {
        for e in &verification.errors {
            items.push(make_item(
                "TestFailRuntimeOk",
                e,
                &format!("error: {} {}", e.code, e.message),
                "completed with 0 errors",
            ));
        }
    }
    let _ = sev_label;

    ModeDiffReport {
        extension_name: project.info.name.clone(),
        seed,
        verification_errors: verification.errors.len(),
        normal_errors: normal.errors.len(),
        items,
        note: "VerificationTests mode = official testing semantics (OS.TestingPassOnly + VerifyExtensionInfo/ExtensionTests findings); Normal mode = real gameplay. Only divergences are listed.".into(),
    }
}

// Renderers -----------------------------------------------------------------

pub fn render_simulation_text(sim: &Simulation) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "simulation mode={} seed={} status={:?} events={} errors={} flags={:?} faction={:?} rank={:?}\n",
        sim.mode.as_str(),
        sim.seed,
        sim.status,
        sim.events.len(),
        sim.errors.len(),
        sim.final_flags,
        sim.final_faction,
        sim.final_rank
    ));
    for e in &sim.events {
        let status = match e.status {
            EventStatus::Ok => "ok  ",
            EventStatus::Skipped => "skip",
            EventStatus::Warning => "warn",
            EventStatus::Error => "ERR ",
        };
        let loc = match (&e.doc, &e.span) {
            (Some(doc), Some(span)) => format!(" @ {doc}:{}", span.line_start),
            (Some(doc), None) => format!(" @ {doc}"),
            _ => String::new(),
        };
        s.push_str(&format!(
            "  #{:<3} t={:<6}ms [{}] {} {:<26} {}{}\n",
            e.seq,
            e.at_ms,
            status,
            match e.phase {
                Phase::Boot => "Boot",
                Phase::NodeLoad => "Node",
                Phase::PostAllLoaded => "Post",
                Phase::CoreBind => "Core",
                Phase::StartingActions => "StrtAct",
                Phase::StartingMission => "StartMission",
                Phase::Update => "Update",
                Phase::Verification => "Verify",
                Phase::Done => "Done",
            },
            format!("{}{}", e.kind, e.rule.as_ref().map(|r| format!("[{r}]")).unwrap_or_default()),
            e.message,
            loc
        ));
    }
    s
}

pub fn render_diff_text(report: &ModeDiffReport) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "mode diff for {} (seed={}): verification_errors={} normal_errors={} divergences={}\n",
        report.extension_name.as_deref().unwrap_or("(unnamed)"),
        report.seed,
        report.verification_errors,
        report.normal_errors,
        report.items.len()
    ));
    if report.items.is_empty() {
        s.push_str("no divergence: VerificationTests and Normal behave the same.\n");
        return s;
    }
    for i in &report.items {
        s.push_str(&format!(
            "\n[{}] {} — {}\n  verification: {}\n  normal: {}\n  message: {}\n  explanation: {}\n",
            i.class,
            i.code,
            i.title,
            i.verification,
            i.normal,
            i.message,
            i.explanation
        ));
        if !i.sources.is_empty() {
            s.push_str(&format!("  sources: {}\n", i.sources.join(" ; ")));
        }
        if let (Some(doc), Some(span)) = (&i.doc, &i.span) {
            s.push_str(&format!("  at {doc}:{}\n", span.line_start));
        }
    }
    s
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

    fn base(dir: &Path) {
        write(
            dir,
            "ExtensionInfo.xml",
            "<HacknetExtension><Name>Sim Demo</Name><StartingVisibleNodes>playerComp lostNode</StartingVisibleNodes>\
             <StartingMission>Missions/M1.xml</StartingMission><StartingActions>Actions/Start.xml</StartingActions>\
             <StartsWithTutorial>false</StartsWithTutorial><HasIntroStartup>false</HasIntroStartup>\
             <StartingTheme>HacknetMint</StartingTheme></HacknetExtension>",
        );
        write(
            dir,
            "Nodes/Player.xml",
            r#"<Computer id="playerComp" name="Workstation" type="empty"><FastActionHost/><portsForCrack val="101"/><link target="jmail"/><dlink target="lateComp"/></Computer>"#,
        );
        write(
            dir,
            "Nodes/Mail.xml",
            r#"<Computer id="jmail" name="jmail" ip="146.175.59.98" type="1"><IRCDaemon name="irc"/><mailServer name="jmail"/></Computer>"#,
        );
        write(
            dir,
            "Nodes/Late.xml",
            r#"<Computer id="lateComp" name="Late" ip="10.0.0.9"/>"#,
        );
        write(
            dir,
            "Actions/Start.xml",
            r#"<ConditionalActions>
                 <Instantly>
                   <RunFunction FunctionName="addFlags:booted" FunctionValue="0" />
                   <AddConditionalActions Filepath="Actions/Later.xml" Delay="1" DelayHost="playerComp" />
                 </Instantly>
                 <HasFlags requiredFlags="never_set">
                   <RunFunction FunctionName="addFlags:should_not_fire" FunctionValue="0" />
                 </HasFlags>
               </ConditionalActions>"#,
        );
        write(
            dir,
            "Actions/Later.xml",
            r#"<ConditionalActions>
                 <HasFlags requiredFlags="booted">
                   <RunFunction FunctionName="addFlags:later_loaded" FunctionValue="0" />
                 </HasFlags>
               </ConditionalActions>"#,
        );
        write(
            dir,
            "Missions/M1.xml",
            r#"<mission id="m1"><goals><goal type="getstring" target="x"/></goals>
               <nextMission>NONE</nextMission><missionEnd val="1">addFlags:done</missionEnd>
               <email><attachments></attachments></email></mission>"#,
        );
    }

    #[test]
    fn boot_chain_runs_instantly_sets_and_delayed_actions() {
        let dir = tempfile::tempdir().unwrap();
        base(dir.path());
        let project = Project::load(dir.path(), Schema::embedded());
        let sim = run_simulation(&project, &SimConfig::default());
        assert_eq!(sim.status, SimStatus::Completed, "errors: {:#?}", sim.errors);
        assert!(sim.errors.is_empty(), "errors: {:#?}", sim.errors);
        assert_eq!(sim.missions_started, vec!["m1".to_string()]);
        assert!(sim.visible_nodes.contains(&"playerComp".to_string()));
        assert!(!sim.visible_nodes.contains(&"lostNode".to_string()));
        assert!(sim.final_flags.contains(&"booted".to_string()));
        // HasFlags never_set must not fire
        assert!(!sim.final_flags.contains(&"should_not_fire".to_string()));
        // delayed AddConditionalActions fires at +1000ms and loads Later.xml whose HasFlags(booted) matches in the same update
        let fired = sim
            .events
            .iter()
            .find(|e| e.kind == "delayed_fired")
            .expect("delayed action should fire");
        assert_eq!(fired.at_ms, 1000);
        assert!(sim.final_flags.contains(&"later_loaded".to_string()));
        // unresolved starting visible node is recorded as skipped
        assert!(sim
            .events
            .iter()
            .any(|e| e.kind == "node_discover_skipped" && e.message.contains("lostNode")));
        // dlink to lateComp resolved after load
        assert!(sim
            .events
            .iter()
            .any(|e| e.kind == "link_resolved" && e.subject.as_deref() == Some("dlink:lateComp")));
    }

    #[test]
    fn add_rank_without_faction_is_test_pass_runtime_fail() {
        let dir = tempfile::tempdir().unwrap();
        base(dir.path());
        write(
            dir.path(),
            "Actions/Start.xml",
            r#"<ConditionalActions>
                 <Instantly><RunFunction FunctionName="addRank" FunctionValue="1" /></Instantly>
               </ConditionalActions>"#,
        );
        let project = Project::load(dir.path(), Schema::embedded());
        let normal = run_simulation(
            &project,
            &SimConfig {
                mode: RuntimeMode::Normal,
                ..Default::default()
            },
        );
        let verification = run_simulation(
            &project,
            &SimConfig {
                mode: RuntimeMode::VerificationTests,
                ..Default::default()
            },
        );
        assert!(normal.errors.iter().any(|e| e.code == "HN409"), "errors: {:#?}", normal.errors);
        assert!(
            verification.errors.is_empty(),
            "verification should pass (addRank skipped): {:#?}",
            verification.errors
        );
        let diff = diff_modes(&project, 1);
        assert_eq!(diff.items.len(), 1);
        assert_eq!(diff.items[0].class, "TestPassRuntimeFail");
        assert_eq!(diff.items[0].code, "HN409");
        assert!(!diff.items[0].sources.is_empty());
        assert!(diff.items[0].sources.iter().any(|s| s.contains("MissionFunctions.cs")));
    }

    #[test]
    fn starting_mission_none_is_test_fail_runtime_ok() {
        let dir = tempfile::tempdir().unwrap();
        base(dir.path());
        write(
            dir.path(),
            "ExtensionInfo.xml",
            "<HacknetExtension><Name>Sim Demo</Name><StartingVisibleNodes>playerComp</StartingVisibleNodes>\
             <StartingMission>NONE</StartingMission><StartingActions>Actions/Start.xml</StartingActions>\
             <HasIntroStartup>false</HasIntroStartup><StartingTheme>HacknetMint</StartingTheme></HacknetExtension>",
        );
        // Keep Start.xml free of addRank / Instantly mission checks.
        write(
            dir.path(),
            "Actions/Start.xml",
            r#"<ConditionalActions><Instantly><RunFunction FunctionName="addFlags:booted" FunctionValue="0" /></Instantly></ConditionalActions>"#,
        );
        let project = Project::load(dir.path(), Schema::embedded());
        let diff = diff_modes(&project, 1);
        assert_eq!(diff.verification_errors, 1, "{:#?}", diff);
        assert_eq!(diff.normal_errors, 0);
        assert_eq!(diff.items.len(), 1);
        assert_eq!(diff.items[0].class, "TestFailRuntimeOk");
        assert_eq!(diff.items[0].code, "HN105");
    }

    #[test]
    fn set_faction_and_add_rank_success_path_updates_rank() {
        let dir = tempfile::tempdir().unwrap();
        base(dir.path());
        write(
            dir.path(),
            "Factions/Pulse.xml",
            r#"<CustomFaction id="PULSE" name="PULSE" neededVal="10" playerVal="0" />"#,
        );
        write(
            dir.path(),
            "ExtensionInfo.xml",
            "<HacknetExtension><Name>Sim Demo</Name><StartingVisibleNodes>playerComp</StartingVisibleNodes>\
             <StartingMission>Missions/M1.xml</StartingMission><StartingActions>Actions/Start.xml</StartingActions>\
             <HasIntroStartup>false</HasIntroStartup><StartingTheme>HacknetMint</StartingTheme>\
             <Faction>Factions/Pulse.xml</Faction></HacknetExtension>",
        );
        write(
            dir.path(),
            "Actions/Start.xml",
            r#"<ConditionalActions>
                 <Instantly>
                   <RunFunction FunctionName="setFaction:PULSE" FunctionValue="0" />
                   <RunFunction FunctionName="addRank" FunctionValue="2" />
                 </Instantly>
               </ConditionalActions>"#,
        );
        let project = Project::load(dir.path(), Schema::embedded());
        let sim = run_simulation(&project, &SimConfig::default());
        assert!(sim.errors.is_empty(), "errors: {:#?}", sim.errors);
        assert_eq!(sim.final_faction.as_deref(), Some("pulse"));
        assert_eq!(sim.final_rank, Some(2));
        assert!(sim.events.iter().any(|e| e.kind == "rank_changed"));
        let diff = diff_modes(&project, 1);
        assert!(diff.items.is_empty(), "no divergence expected: {:#?}", diff.items);
    }

    #[test]
    fn limit_guard_stops_infinite_instantly_loop() {
        let dir = tempfile::tempdir().unwrap();
        base(dir.path());
        write(
            dir.path(),
            "Actions/Start.xml",
            r#"<ConditionalActions>
                 <Instantly>
                   <AddConditionalActions Filepath="Actions/Start.xml" Delay="0" DelayHost="playerComp" />
                 </Instantly>
               </ConditionalActions>"#,
        );
        let project = Project::load(dir.path(), Schema::embedded());
        let sim = run_simulation(
            &project,
            &SimConfig {
                max_events: 200,
                max_steps: 500,
                ..Default::default()
            },
        );
        assert_eq!(sim.status, SimStatus::LimitReached);
        assert!(sim.errors.iter().any(|e| e.code == "SIM_LIMIT"));
        assert!(sim.events.len() <= 210);
    }
}
