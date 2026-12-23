//! Timeline / Gantt pre-evaluation for delayed actions.
//!
//! Semantics come from `DelayableActionSystem` and the per-action `Trigger`
//! implementations:
//! - `Delay <= 0` executes immediately (not a timeline event).
//! - `Delay > 0` needs a host node (attribute `DelayHost`, except
//!   `AddIRCMessage` which reuses `TargetComp`) with a daemon that supports
//!   delayed actions (`IRCDaemon` / `DLCHubServer` / `FastActionHost`);
//!   otherwise the action throws at trigger time.
//! - Time is expressed relative to an anchor (`boot` or a mission trigger):
//!   `at_ms = base_ms + delay_ms`. Because condition sets are evaluated on
//!   state change, `Instantly` (without `needsMissionComplete`) is marked
//!   deterministic at t=0; all other conditions are marked conditional
//!   ("earliest possible").

use hnx_model::{DocKind, Document, Project};
use hnx_text::{FileId, Span, TextRange};
use hnx_xml::Element;
use hnx_topology_bridge::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

// A tiny local alias module keeps the dependency surface explicit.
mod hnx_topology_bridge {
    pub use hnx_topo::{find_mission_index, mission_key, mission_logic_docs, resolve_doc_by_rel};
}

#[derive(Debug, thiserror::Error)]
pub enum TimelineError {
    #[error("mission not found: {0}")]
    MissionNotFound(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Certainty {
    /// Condition is `Instantly` (without `needsMissionComplete`): fires on first update.
    Deterministic,
    /// Depends on `HasFlags` / `OnConnect` / mission completion / ...: shows earliest possible time.
    Conditional,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimelineTrack {
    pub id: String,
    pub host: Option<String>,
    pub label: String,
    pub supports_delay: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimelineEvent {
    pub id: String,
    pub track: String,
    /// Earliest possible due time relative to the anchor, in milliseconds.
    pub at_ms: u64,
    pub delay_ms: u64,
    pub action: String,
    pub label: String,
    pub host_attr: String,
    pub host_raw: String,
    pub host_key: Option<String>,
    pub certainty: Certainty,
    pub condition: String,
    pub doc: String,
    pub span: Span,
    /// The ConditionalActions file that contains the action.
    pub source_file: String,
    /// Parent event id when the file was loaded by a delayed AddConditionalActions.
    pub parent: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimelineIssue {
    pub kind: String,
    pub message: String,
    pub doc: String,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Timeline {
    pub anchor: String,
    pub anchor_mission: Option<String>,
    pub tracks: Vec<TimelineTrack>,
    pub events: Vec<TimelineEvent>,
    pub issues: Vec<TimelineIssue>,
    pub note: String,
}

struct Builder<'a> {
    project: &'a Project,
    tracks: Vec<TimelineTrack>,
    track_map: std::collections::BTreeMap<String, usize>,
    events: Vec<TimelineEvent>,
    issues: Vec<TimelineIssue>,
    visited_docs: BTreeSet<u32>,
    seq: usize,
}

pub fn build_timeline(project: &Project, mission: Option<&str>) -> Result<Timeline, TimelineError> {
    let mut anchor_mission = None;
    let mut docs: Vec<FileId> = Vec::new();

    if let Some(mq) = mission {
        let idx = find_mission_index(project, mq)
            .ok_or_else(|| TimelineError::MissionNotFound(mq.to_string()))?;
        let m = &project.missions[idx];
        anchor_mission = Some(mission_key(project, m));
        let (logic_docs, _) = mission_logic_docs(project, m);
        docs.extend(logic_docs);
    } else {
        // StartingActions first, then all ConditionalActions files in project order.
        if let Some(sa) = project.info.starting_actions.as_deref() {
            if let Some(fid) = resolve_doc_by_rel(project, sa) {
                docs.push(fid);
            }
        }
        for d in &project.docs {
            if d.kind == DocKind::ConditionalActions && !docs.contains(&d.id) {
                docs.push(d.id);
            }
        }
    }

    let mut b = Builder {
        project,
        tracks: Vec::new(),
        track_map: Default::default(),
        events: Vec::new(),
        issues: Vec::new(),
        visited_docs: BTreeSet::new(),
        seq: 0,
    };

    for fid in docs {
        if b.visited_docs.contains(&fid.0) {
            continue;
        }
        b.scan_doc(fid, 0, None, None, 0);
    }

    b.events.sort_by(|a, b| {
        (a.at_ms, a.source_file.as_str(), a.span.byte_start, a.action.as_str()).cmp(&(
            b.at_ms,
            b.source_file.as_str(),
            b.span.byte_start,
            b.action.as_str(),
        ))
    });
    Ok(Timeline {
        anchor: "relative-to-trigger".into(),
        anchor_mission,
        tracks: b.tracks,
        events: b.events,
        issues: b.issues,
        note: "Times are relative to the trigger of the enclosing condition set (t=0 at anchor). Times for conditions other than Instantly are earliest-possible (certainty=conditional). Delay<=0 actions are immediate and not listed.".into(),
    })
}

impl<'a> Builder<'a> {
    fn track_for(&mut self, host_raw: &str, host_idx: Option<usize>) -> String {
        let key = match host_idx {
            Some(i) => format!("node:{i}"),
            None => format!("host:{host_raw}"),
        };
        if let Some(&existing) = self.track_map.get(&key) {
            return self.tracks[existing].id.clone();
        }
        let (label, supports_delay, host) = match host_idx {
            Some(i) => {
                let n = &self.project.nodes[i];
                let ok = self
                    .project
                    .schema
                    .delayable_daemon_tags
                    .iter()
                    .any(|d| n.has_daemon(d));
                (format!("{} [{}]", n.id_name, n.name), ok, Some(n.id_name.clone()))
            }
            None => (
                if host_raw.is_empty() {
                    "(missing host attribute)".to_string()
                } else {
                    format!("? {host_raw} (unresolved)")
                },
                false,
                None,
            ),
        };
        let id = format!("track{}", self.tracks.len() + 1);
        self.tracks.push(TimelineTrack {
            id: id.clone(),
            host,
            label,
            supports_delay,
        });
        self.track_map.insert(key, self.tracks.len() - 1);
        id
    }

    fn issue(&mut self, kind: &str, message: String, doc: &Document, range: TextRange) {
        self.issues.push(TimelineIssue {
            kind: kind.to_string(),
            message,
            doc: doc.rel_path.clone(),
            span: doc.span(range),
        });
    }

    fn scan_doc(
        &mut self,
        doc_id: FileId,
        base_ms: u64,
        parent_event: Option<String>,
        origin_file: Option<String>,
        depth: usize,
    ) {
        if depth > 8 {
            return;
        }
        self.visited_docs.insert(doc_id.0);
        let project = self.project;
        let doc = project.doc(doc_id);
        let schema = &project.schema;
        let source_file = origin_file.unwrap_or_else(|| doc.rel_path.clone());
        let Some(root) = doc.root() else {
            return;
        };
        if root.name != schema.conditional_actions_root {
            return;
        }
        let src = &doc.text;

        for &cid in &root.children {
            let cond = doc.cst.element(cid);
            if !schema.conditions.contains_key(&cond.name)
                && !schema.is_unregistered_condition(&cond.name)
            {
                continue;
            }
            let deterministic =
                cond.name == "Instantly" && !attr_is_true(cond, "needsMissionComplete", src);
            let condition_label = format_condition(cond, src);

            for &aid in &cond.children {
                let act = doc.cst.element(aid);
                let Some(spec) = schema.actions.get(&act.name) else {
                    continue;
                };
                if !spec.attrs.contains_key("Delay") {
                    continue;
                }
                let delay_sec = match act.attr_value("Delay", src) {
                    Some(v) => match v.trim().parse::<f64>() {
                        Ok(f) => f,
                        Err(_) => {
                            self.issue(
                                "invalid_delay",
                                format!("<{}> 的 Delay=\"{}\" 不是数字", act.name, v.trim()),
                                doc,
                                act.attr_value_range("Delay").unwrap_or(act.name_range),
                            );
                            continue;
                        }
                    },
                    None => continue,
                };
                if delay_sec <= 0.0 {
                    // Immediate: still follow AddConditionalActions files, whose own
                    // delayed actions are anchored at the same base time.
                    if act.name == "AddConditionalActions" {
                        self.follow_file(act, doc, base_ms, parent_event.clone(), depth);
                    }
                    continue;
                }
                let delay_ms = (delay_sec * 1000.0).round().max(0.0) as u64;
                let host_attr = if act.name == "AddIRCMessage" {
                    "TargetComp"
                } else {
                    "DelayHost"
                };
                let host_raw = act
                    .attr_value(host_attr, src)
                    .map(|v| v.trim().to_string())
                    .unwrap_or_default();
                let host_span = act
                    .attr_value_range(host_attr)
                    .unwrap_or(act.name_range);
                let resolution = if host_raw.is_empty() {
                    None
                } else {
                    project.resolve_computer(&host_raw).node
                };
                let track = self.track_for(&host_raw, resolution);
                if host_raw.is_empty() {
                    self.issue(
                        "missing_host_attr",
                        format!(
                            "<{}> Delay={} 但缺少 {host_attr}：运行期 getComputer(..., null) 返回 null 并抛 NullReferenceException",
                            act.name, delay_sec
                        ),
                        doc,
                        host_span,
                    );
                } else if resolution.is_none() {
                    self.issue(
                        "unresolved_host",
                        format!(
                            "<{}> 的 {host_attr}=\"{host_raw}\" 找不到宿主节点（运行期 NullReferenceException）",
                            act.name
                        ),
                        doc,
                        host_span,
                    );
                } else if let Some(hi) = resolution {
                    let n = &project.nodes[hi];
                    let supports = schema
                        .delayable_daemon_tags
                        .iter()
                        .any(|d| n.has_daemon(d));
                    if !supports {
                        self.issue(
                            "host_lacks_delayable_daemon",
                            format!(
                                "<{}> 的宿主 {host_attr}=\"{host_raw}\"（{}）没有 IRCDaemon / FastActionHost：运行期抛 InvalidOperationException",
                                act.name, doc.rel_path
                            ),
                            doc,
                            host_span,
                        );
                    }
                }

                self.seq += 1;
                let tmp_id = format!("t{}", self.seq);
                let at_ms = base_ms.saturating_add(delay_ms);
                let label = format_action_label(act, src);
                self.events.push(TimelineEvent {
                    id: tmp_id.clone(),
                    track,
                    at_ms,
                    delay_ms,
                    action: act.name.clone(),
                    label,
                    host_attr: host_attr.to_string(),
                    host_raw: host_raw.clone(),
                    host_key: resolution.map(|i| project.nodes[i].id_name.clone()),
                    certainty: if deterministic {
                        Certainty::Deterministic
                    } else {
                        Certainty::Conditional
                    },
                    condition: condition_label.clone(),
                    doc: doc.rel_path.clone(),
                    span: doc.span(act.name_range),
                    source_file: source_file.clone(),
                    parent: parent_event.clone(),
                });

                if act.name == "AddConditionalActions" {
                    self.follow_file(act, doc, at_ms, Some(tmp_id), depth);
                }
            }
        }
    }

    fn follow_file(
        &mut self,
        act: &Element,
        doc: &Document,
        base_ms: u64,
        parent_event: Option<String>,
        depth: usize,
    ) {
        let project = self.project;
        let Some(path) = act.attr_value("Filepath", &doc.text) else {
            return;
        };
        match resolve_doc_by_rel(project, &path) {
            Some(fid) => {
                if !self.visited_docs.contains(&fid.0) {
                    let origin = project.doc(fid).rel_path.clone();
                    self.scan_doc(fid, base_ms, parent_event, Some(origin), depth + 1);
                }
            }
            None => self.issue(
                "unresolved_filepath",
                format!(
                    "AddConditionalActions Filepath=\"{}\" 找不到对应文件，后续延迟事件无法展开",
                    path.trim()
                ),
                doc,
                act.attr_value_range("Filepath").unwrap_or(act.name_range),
            ),
        }
    }
}

fn attr_is_true(elem: &Element, attr: &str, src: &str) -> bool {
    elem.attr_value(attr, src)
        .map(|v| v.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

fn format_condition(cond: &Element, src: &str) -> String {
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

fn format_action_label(act: &Element, src: &str) -> String {
    match act.name.as_str() {
        "RunFunction" => format!(
            "RunFunction({})",
            act.attr_value("FunctionName", src)
                .unwrap_or_default()
                .trim()
        ),
        "AddConditionalActions" => format!(
            "AddConditionalActions({})",
            act.attr_value("Filepath", src).unwrap_or_default().trim()
        ),
        "LaunchHackScript" => format!(
            "LaunchHackScript({})",
            act.attr_value("Filepath", src).unwrap_or_default().trim()
        ),
        other => other.to_string(),
    }
}

pub fn render_timeline_text(tl: &Timeline) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "timeline anchor={} mission={} tracks={} events={} issues={}\n",
        tl.anchor,
        tl.anchor_mission.as_deref().unwrap_or("-"),
        tl.tracks.len(),
        tl.events.len(),
        tl.issues.len()
    ));
    for t in &tl.tracks {
        s.push_str(&format!(
            "track {}: {} (host={}, delayable={})\n",
            t.id,
            t.label,
            t.host.as_deref().unwrap_or("?"),
            t.supports_delay
        ));
    }
    s.push_str("events (sorted by earliest time, ms relative to trigger):\n");
    for e in &tl.events {
        s.push_str(&format!(
            "  +{:>6} ms  [{}]  {:<22} on {:<16} [{:?}]  {}  ({}){}\n",
            e.at_ms,
            e.track,
            e.label,
            e.host_key.as_deref().unwrap_or("-"),
            e.certainty,
            e.condition,
            format!("{}:{}", e.doc, e.span.line_start),
            e.parent
                .as_ref()
                .map(|p| format!(" ← {p}"))
                .unwrap_or_default()
        ));
    }
    if !tl.issues.is_empty() {
        s.push_str("issues:\n");
        for i in &tl.issues {
            s.push_str(&format!(
                "  [{}] {}:{} — {}\n",
                i.kind, i.doc, i.span.line_start, i.message
            ));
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

    fn fixture() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "ExtensionInfo.xml",
            "<HacknetExtension><Name>Timeline Demo</Name><StartingActions>Actions/Start.xml</StartingActions></HacknetExtension>",
        );
        write(
            dir.path(),
            "Nodes/Player.xml",
            r#"<Computer id="playerComp" name="Workstation" type="empty"><FastActionHost/></Computer>"#,
        );
        write(
            dir.path(),
            "Nodes/Mail.xml",
            r#"<Computer id="jmail" name="jmail" ip="146.175.59.98" type="1"><IRCDaemon name="irc"/><mailServer name="jmail"/></Computer>"#,
        );
        write(
            dir.path(),
            "Nodes/Router.xml",
            r#"<Computer id="router" name="Router" ip="10.0.0.1"/>"#,
        );
        write(
            dir.path(),
            "Actions/Next.xml",
            r#"<ConditionalActions>
                 <Instantly>
                   <RunFunction FunctionName="addFlags:next" Delay="1.5" DelayHost="jmail" FunctionValue="0"/>
                 </Instantly>
               </ConditionalActions>"#,
        );
        write(
            dir.path(),
            "Actions/Start.xml",
            r#"<ConditionalActions>
                 <Instantly>
                   <RunFunction FunctionName="addFlags:booted" Delay="2" DelayHost="playerComp" FunctionValue="0"/>
                   <AddConditionalActions Filepath="Actions/Next.xml" Delay="1" DelayHost="playerComp"/>
                 </Instantly>
                 <HasFlags requiredFlags="go">
                   <RunFunction FunctionName="addRank" Delay="1" DelayHost="ghostHost"/>
                   <KillExe ExeName="x" Delay="1" DelayHost="router"/>
                 </HasFlags>
               </ConditionalActions>"#,
        );
        write(
            dir.path(),
            "Missions/M1.xml",
            r#"<mission id="m1"><goals><goal type="getstring" target="x"/></goals>
               <nextMission>NONE</nextMission><missionEnd>NONE</missionEnd>
               <email><attachments></attachments></email></mission>"#,
        );
        dir
    }

    #[test]
    fn expands_delay_and_delay_host_into_sorted_events() {
        let dir = fixture();
        let project = Project::load(dir.path(), Schema::embedded());
        let tl = build_timeline(&project, None).unwrap();
        // events: booted at 2000, AddConditionalActions at 1000, nested addFlags at 1000+1500=2500,
        // ghostHost addRank at 1000 (conditional), router KillExe at 1000 (conditional, host lacks daemon)
        assert_eq!(tl.events.len(), 5, "events: {:#?}", tl.events);
        assert_eq!(tl.events[0].at_ms, 1000);
        let nested = tl
            .events
            .iter()
            .find(|e| e.label == "RunFunction(addFlags:next)")
            .expect("nested delayed action from loaded file");
        assert_eq!(nested.at_ms, 2500);
        assert_eq!(nested.track, {
            tl.tracks
                .iter()
                .find(|t| t.host.as_deref() == Some("jmail"))
                .unwrap()
                .id
                .clone()
        });
        assert!(nested.parent.is_some(), "nested event must point to loading event");
        let parent = nested.parent.as_ref().unwrap();
        assert!(tl.events.iter().any(|e| &e.id == parent && e.action == "AddConditionalActions"));

        let booted = tl
            .events
            .iter()
            .find(|e| e.label == "RunFunction(addFlags:booted)")
            .unwrap();
        assert_eq!(booted.at_ms, 2000);
        assert!(matches!(booted.certainty, Certainty::Deterministic));

        let conditional = tl
            .events
            .iter()
            .find(|e| e.label == "RunFunction(addRank)")
            .unwrap();
        assert_eq!(conditional.at_ms, 1000);
        assert!(matches!(conditional.certainty, Certainty::Conditional));
        assert_eq!(conditional.host_key, None);

        let kinds: Vec<&str> = tl.issues.iter().map(|i| i.kind.as_str()).collect();
        assert!(kinds.contains(&"unresolved_host"));
        assert!(kinds.contains(&"host_lacks_delayable_daemon"));
        // track list includes a delayable track for playerComp and jmail
        assert!(tl.tracks.iter().any(|t| t.host.as_deref() == Some("playerComp") && t.supports_delay));
        assert!(tl.tracks.iter().any(|t| t.host.as_deref() == Some("jmail") && t.supports_delay));
        assert!(tl.tracks.iter().any(|t| t.host.as_deref() == Some("router") && !t.supports_delay));
    }

    #[test]
    fn mission_filter_scopes_docs_and_reports_unknown_mission() {
        let dir = fixture();
        let project = Project::load(dir.path(), Schema::embedded());
        let tl = build_timeline(&project, Some("m1")).unwrap();
        assert_eq!(tl.anchor_mission.as_deref(), Some("m1"));
        assert!(!tl.events.is_empty());
        assert!(matches!(
            build_timeline(&project, Some("missing")),
            Err(TimelineError::MissionNotFound(_))
        ));
    }
}
