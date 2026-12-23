//! Declarative model of the real Hacknet extension format.
//!
//! Every tag/attribute/effect carries `sources` pointing at the decompiled game
//! (`_audit/decompiled/hacknet`). `hnx schema verify` checks those references so
//! the rules cannot silently drift away from the game.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

mod custom;
pub use custom::{
    MissionOverlay, NodeOverlay, SchemaOverlay, TagGroupOverlay, OVERLAY_REL_PATH,
};
pub mod builtins;
pub mod presets;

pub const SCHEMA_JSON: &str = include_str!("../../../rules/SCHEMA.json");

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Schema {
    pub schema_version: u32,
    pub rules_rev: String,
    pub game: GameInfo,
    pub extension_info: TagGroup,
    pub node: NodeSchema,
    pub mission: MissionSchema,
    pub conditions: BTreeMap<String, TagSpec>,
    pub unregistered_conditions: BTreeMap<String, TagSpec>,
    pub actions: BTreeMap<String, TagSpec>,
    #[serde(default)]
    pub delayable_daemon_tags: Vec<String>,
    pub conditional_actions_root: String,
    #[serde(default)]
    pub comment: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GameInfo {
    pub name: String,
    pub basis: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TagGroup {
    pub root_tag: String,
    #[serde(default)]
    pub tags: BTreeMap<String, TagSpec>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct NodeSchema {
    pub root_tag: String,
    #[serde(default)]
    pub root_attrs: BTreeMap<String, AttrSpec>,
    #[serde(default)]
    pub tags: BTreeMap<String, TagSpec>,
    #[serde(default)]
    pub daemons: BTreeMap<String, TagSpec>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct MissionSchema {
    pub root_tag: String,
    #[serde(default)]
    pub root_attrs: BTreeMap<String, AttrSpec>,
    #[serde(default)]
    pub tags: BTreeMap<String, TagSpec>,
    #[serde(default)]
    pub required_children: Vec<String>,
    #[serde(default)]
    pub goal_types: Vec<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TagSpec {
    #[serde(default)]
    pub attrs: BTreeMap<String, AttrSpec>,
    #[serde(default)]
    pub docs: String,
    #[serde(default)]
    pub sources: Vec<String>,
    #[serde(default = "default_true")]
    pub registered: bool,
    #[serde(default)]
    pub effects: Vec<Effect>,
    #[serde(default)]
    pub repeat: bool,
    #[serde(default)]
    pub note: Option<String>,
    /// Value type for leaf-list tags such as `ExtensionInfo.xml` entries
    /// (`string` / `int` / `float` / `bool`). Optional for structural tags.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ty: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AttrSpec {
    pub ty: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub default: Option<serde_json::Value>,
    #[serde(default)]
    pub values: Option<Vec<String>>,
    #[serde(default)]
    pub docs: Option<String>,
    #[serde(default)]
    pub sources: Vec<String>,
}

/// Declarative effect of a tag. Interpreted by `hnx-model` (and later by the
/// simulator); never executed as a script.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Effect {
    Set {
        field: String,
        expr: Expr,
        #[serde(default)]
        guard: Option<Expr>,
    },
    ResolveRef {
        attr: String,
        rel: String,
        phase: String,
        on_missing: String,
    },
    RequireNodeDaemon {
        attr: Option<String>,
        daemon: String,
        error: String,
    },
    LoadConditionalActions {
        path_attr: String,
    },
}

/// Tiny integer expression language for schema effects (no scripting).
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Expr {
    Attr(String),
    Const(i64),
    Sub((Box<Expr>, i64)),
    Add((Box<Expr>, i64)),
    Ne((Box<Expr>, i64)),
    Eq((Box<Expr>, i64)),
}

impl Expr {
    pub fn eval(&self, get: &dyn Fn(&str) -> Option<i64>) -> Option<i64> {
        match self {
            Expr::Attr(name) => get(name),
            Expr::Const(c) => Some(*c),
            Expr::Sub((inner, k)) => inner.eval(get)?.checked_sub(*k),
            Expr::Add((inner, k)) => inner.eval(get)?.checked_add(*k),
            Expr::Ne((inner, k)) => Some((inner.eval(get)? != *k) as i64),
            Expr::Eq((inner, k)) => Some((inner.eval(get)? == *k) as i64),
        }
    }

    pub fn eval_bool(&self, get: &dyn Fn(&str) -> Option<i64>) -> bool {
        self.eval(get).map(|v| v != 0).unwrap_or(false)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SchemaError {
    #[error("failed to parse SCHEMA.json: {0}")]
    Parse(String),
    #[error("failed to load custom schema {path}: {message}")]
    Custom { path: String, message: String },
}

impl Schema {
    pub fn load_str(json: &str) -> Result<Self, SchemaError> {
        serde_json::from_str(json).map_err(|e| SchemaError::Parse(e.to_string()))
    }

    pub fn embedded() -> &'static Schema {
        static SCHEMA: OnceLock<Schema> = OnceLock::new();
        SCHEMA.get_or_init(|| {
            Schema::load_str(SCHEMA_JSON).expect("embedded rules/SCHEMA.json must be valid")
        })
    }

    pub fn node_tag(&self, name: &str) -> Option<&TagSpec> {
        self.node.tags.get(name).or_else(|| self.node.daemons.get(name))
    }

    pub fn is_known_node_tag(&self, name: &str) -> bool {
        name == self.node.root_tag || self.node_tag(name).is_some()
    }

    pub fn is_known_mission_tag(&self, name: &str) -> bool {
        name == self.mission.root_tag || self.mission.tags.contains_key(name)
    }

    pub fn is_registered_condition(&self, name: &str) -> bool {
        self.conditions.contains_key(name)
    }

    pub fn is_unregistered_condition(&self, name: &str) -> bool {
        self.unregistered_conditions.contains_key(name)
    }

    pub fn is_registered_action(&self, name: &str) -> bool {
        self.actions.contains_key(name)
    }

    /// Every `(location, source)` pair in the schema. `location` is a human
    /// pointer such as `node.tags.portsForCrack` used in verification errors.
    pub fn all_sources(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        fn push_attr(out: &mut Vec<(String, String)>, loc: &str, attr: &AttrSpec) {
            for s in &attr.sources {
                out.push((loc.to_string(), s.clone()));
            }
        }
        fn push_tag(out: &mut Vec<(String, String)>, loc: String, spec: &TagSpec) {
            for s in &spec.sources {
                out.push((loc.clone(), s.clone()));
            }
            for (name, attr) in &spec.attrs {
                push_attr(out, &format!("{loc}.@{name}"), attr);
            }
        }
        for (name, spec) in &self.extension_info.tags {
            push_tag(&mut out, format!("extension_info.tags.{name}"), spec);
        }
        for (name, attr) in &self.node.root_attrs {
            push_attr(&mut out, &format!("node.root_attrs.@{name}"), attr);
        }
        for (name, spec) in &self.node.tags {
            push_tag(&mut out, format!("node.tags.{name}"), spec);
        }
        for (name, spec) in &self.node.daemons {
            push_tag(&mut out, format!("node.daemons.{name}"), spec);
        }
        for (name, attr) in &self.mission.root_attrs {
            push_attr(&mut out, &format!("mission.root_attrs.@{name}"), attr);
        }
        for (name, spec) in &self.mission.tags {
            push_tag(&mut out, format!("mission.tags.{name}"), spec);
        }
        for (name, spec) in &self.conditions {
            push_tag(&mut out, format!("conditions.{name}"), spec);
        }
        for (name, spec) in &self.unregistered_conditions {
            push_tag(&mut out, format!("unregistered_conditions.{name}"), spec);
        }
        for (name, spec) in &self.actions {
            push_tag(&mut out, format!("actions.{name}"), spec);
        }
        out
    }

    /// Validate that every source reference exists and points at non-empty lines.
    /// `decompiled_root` is `_audit/decompiled/hacknet`. References to audit
    /// documents ("审计报告", "指南") are intentionally skipped.
    pub fn verify_sources(&self, decompiled_root: &Path) -> Vec<SourceIssue> {
        let mut issues = Vec::new();
        for (location, source) in self.all_sources() {
            if let Some(issue) = verify_one(decompiled_root, &location, &source) {
                issues.push(issue);
            }
        }
        issues
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceIssue {
    pub location: String,
    pub source: String,
    pub message: String,
}

fn verify_one(root: &Path, location: &str, source: &str) -> Option<SourceIssue> {
    if source.starts_with("审计报告")
        || source.starts_with("指南")
        || source.starts_with("docs/")
    {
        return None;
    }
    let issue = |msg: String| {
        Some(SourceIssue {
            location: location.to_string(),
            source: source.to_string(),
            message: msg,
        })
    };
    // "path::Symbol" — file must contain the symbol text.
    if let Some((file_part, symbol)) = source.split_once("::") {
        let path = root.join(file_part);
        return match std::fs::read_to_string(&path) {
            Err(e) => issue(format!("cannot read {}: {e}", path.display())),
            Ok(text) if !text.contains(symbol) => {
                issue(format!("symbol `{symbol}` not found in {file_part}"))
            }
            Ok(_) => None,
        };
    }
    // "path:line" or "path:start-end".
    let (file_part, lines_part) = match source.rsplit_once(':') {
        Some(pair) => pair,
        None => return issue("source must be `path:line`, `path:start-end` or `path::Symbol`".into()),
    };
    let path = root.join(file_part);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => return issue(format!("cannot read {}: {e}", path.display())),
    };
    let lines: Vec<&str> = text.lines().collect();
    let (start, end) = match lines_part.split_once('-') {
        Some((a, b)) => match (a.parse::<usize>(), b.parse::<usize>()) {
            (Ok(a), Ok(b)) if a >= 1 && b >= a => (a, b),
            _ => return issue(format!("invalid line range `{lines_part}`")),
        },
        None => match lines_part.parse::<usize>() {
            Ok(a) if a >= 1 => (a, a),
            _ => return issue(format!("invalid line number `{lines_part}`")),
        },
    };
    if end > lines.len() {
        return issue(format!(
            "line range {start}-{end} out of bounds (file has {} lines)",
            lines.len()
        ));
    }
    let slice_empty = lines[start - 1..end].iter().all(|l| l.trim().is_empty());
    if slice_empty {
        return issue(format!("lines {start}-{end} are blank"));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn repo_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf()
    }

    #[test]
    fn embedded_schema_is_valid_and_has_game_dictionaries() {
        let schema = Schema::embedded();
        assert_eq!(schema.schema_version, 1);
        assert_eq!(schema.conditions.len(), 5);
        assert!(schema.conditions.contains_key("Instantly"));
        assert!(!schema.conditions.contains_key("DoesNotHaveFlags"));
        assert!(schema.is_unregistered_condition("DoesNotHaveFlags"));
        assert_eq!(schema.actions.len(), 26);
        assert!(schema.is_registered_action("AddConditionalActions"));
        assert!(schema.is_known_node_tag("dlink"));
        assert!(schema.is_known_node_tag("ispSystem"));
    }

    #[test]
    fn ports_for_crack_effect_computes_val_minus_one() {
        let tag = Schema::embedded().node.tags.get("portsForCrack").unwrap();
        let effect = tag.effects.iter().find_map(|e| match e {
            Effect::Set {
                field,
                expr,
                guard,
            } if field == "portsNeededForCrack" => Some((expr, guard)),
            _ => None,
        });
        let (expr, guard) = effect.expect("portsForCrack must declare the portsNeededForCrack effect");
        assert_eq!(expr.eval(&|name| (name == "val").then_some(101)), Some(100));
        assert!(guard.as_ref().unwrap().eval_bool(&|name| (name == "val").then_some(101)));
        assert!(!guard.as_ref().unwrap().eval_bool(&|name| (name == "val").then_some(-1)));
    }

    #[test]
    fn sources_resolve_against_decompiled_game() {
        let root = repo_root().join("_audit").join("decompiled").join("hacknet");
        assert!(
            root.is_dir(),
            "decompiled game sources not found at {} (required for source verification)",
            root.display()
        );
        let issues = Schema::embedded().verify_sources(&root);
        assert!(
            issues.is_empty(),
            "schema source references failed: {issues:#?}"
        );
    }
}
