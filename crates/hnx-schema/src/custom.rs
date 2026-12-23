//! 工作区自定义 schema 覆盖层（`.hnx/schema.json`）。
//!
//! 覆盖层只描述"额外/覆盖"的标签与属性，加载时合并进内置 `rules/SCHEMA.json`，
//! 因此诊断、补全、悬停、表单与动作编辑器会共享同一份结果。
//!
//! 结构示例：
//! ```json
//! {
//!   "name": "My Mod",
//!   "node": { "tags": { "MyDaemon": { "docs": "...", "attrs": { "rate": { "ty": "int" } } } } },
//!   "conditions": { "MyCondition": { "docs": "...", "attrs": { "flag": { "ty": "string" } } } },
//!   "actions": { "MyAction": { "docs": "..." } }
//! }
//! ```

use crate::{AttrSpec, Schema, SchemaError, TagSpec};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const OVERLAY_REL_PATH: &str = ".hnx/schema.json";

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SchemaOverlay {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub extension_info: Option<TagGroupOverlay>,
    #[serde(default)]
    pub node: Option<NodeOverlay>,
    #[serde(default)]
    pub mission: Option<MissionOverlay>,
    #[serde(default)]
    pub conditions: BTreeMap<String, TagSpec>,
    #[serde(default)]
    pub unregistered_conditions: BTreeMap<String, TagSpec>,
    #[serde(default)]
    pub actions: BTreeMap<String, TagSpec>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TagGroupOverlay {
    #[serde(default)]
    pub tags: BTreeMap<String, TagSpec>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NodeOverlay {
    #[serde(default)]
    pub root_attrs: BTreeMap<String, AttrSpec>,
    #[serde(default)]
    pub tags: BTreeMap<String, TagSpec>,
    #[serde(default)]
    pub daemons: BTreeMap<String, TagSpec>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MissionOverlay {
    #[serde(default)]
    pub root_attrs: BTreeMap<String, AttrSpec>,
    #[serde(default)]
    pub tags: BTreeMap<String, TagSpec>,
    #[serde(default)]
    pub goal_types: Vec<String>,
}

impl SchemaOverlay {
    pub fn from_json(json: &str) -> Result<Self, SchemaError> {
        serde_json::from_str(json).map_err(|e| SchemaError::Parse(e.to_string()))
    }

    pub fn workspace_path(root: &Path) -> PathBuf {
        root.join(".hnx").join("schema.json")
    }

    /// 读取 `<root>/.hnx/schema.json`；文件不存在返回 `Ok(None)`。
    pub fn load_for_workspace(root: &Path) -> Result<Option<Self>, SchemaError> {
        let path = Self::workspace_path(root);
        if !path.is_file() {
            return Ok(None);
        }
        let text = std::fs::read_to_string(&path).map_err(|e| SchemaError::Custom {
            path: path.display().to_string(),
            message: e.to_string(),
        })?;
        Self::from_json(&text).map(Some).map_err(|e| match e {
            SchemaError::Parse(msg) => SchemaError::Custom {
                path: path.display().to_string(),
                message: msg,
            },
            other => other,
        })
    }

    /// 覆盖层声明的条目总数（标签 + 属性 + goal 类型），用于界面提示。
    pub fn entry_count(&self) -> usize {
        let tags = |map: &BTreeMap<String, TagSpec>| {
            map.values().map(|s| 1 + s.attrs.len()).sum::<usize>()
        };
        let attrs = |map: &BTreeMap<String, AttrSpec>| map.len();
        let mut n = tags(&self.conditions) + tags(&self.unregistered_conditions) + tags(&self.actions);
        if let Some(g) = &self.extension_info {
            n += tags(&g.tags);
        }
        if let Some(g) = &self.node {
            n += tags(&g.tags) + tags(&g.daemons) + attrs(&g.root_attrs);
        }
        if let Some(g) = &self.mission {
            n += tags(&g.tags) + attrs(&g.root_attrs) + g.goal_types.len();
        }
        n
    }

    /// 合并进 `base`，返回新的完整 schema（overlay 优先）。
    pub fn merge_into(&self, base: &Schema) -> Schema {
        let mut out = base.clone();
        if let Some(group) = &self.extension_info {
            merge_tags(&mut out.extension_info.tags, &group.tags);
        }
        if let Some(node) = &self.node {
            merge_attrs(&mut out.node.root_attrs, &node.root_attrs);
            merge_tags(&mut out.node.tags, &node.tags);
            merge_tags(&mut out.node.daemons, &node.daemons);
        }
        if let Some(mission) = &self.mission {
            merge_attrs(&mut out.mission.root_attrs, &mission.root_attrs);
            merge_tags(&mut out.mission.tags, &mission.tags);
            for gt in &mission.goal_types {
                if !out.mission.goal_types.contains(gt) {
                    out.mission.goal_types.push(gt.clone());
                }
            }
        }
        merge_tags(&mut out.conditions, &self.conditions);
        merge_tags(&mut out.unregistered_conditions, &self.unregistered_conditions);
        merge_tags(&mut out.actions, &self.actions);
        out
    }

    /// 生成一份空的可编辑脚手架（不改变内置规则）。
    pub fn scaffold_json() -> &'static str {
        r#"{
  "name": "My extension schema",
  "description": "自定义 schema 覆盖层：声明的标签/属性会合并进内置 rules/SCHEMA.json，用于诊断、补全、悬停、表单和动作编辑器。",
  "extension_info": { "tags": {} },
  "node": { "root_attrs": {}, "tags": {}, "daemons": {} },
  "mission": { "root_attrs": {}, "tags": {}, "goal_types": [] },
  "conditions": {},
  "unregistered_conditions": {},
  "actions": {}
}
"#
    }
}

impl Schema {
    pub fn with_overlay(&self, overlay: &SchemaOverlay) -> Schema {
        overlay.merge_into(self)
    }
}

fn merge_attrs(base: &mut BTreeMap<String, AttrSpec>, extra: &BTreeMap<String, AttrSpec>) {
    for (name, spec) in extra {
        base.insert(name.clone(), spec.clone());
    }
}

fn merge_tags(base: &mut BTreeMap<String, TagSpec>, extra: &BTreeMap<String, TagSpec>) {
    for (name, spec) in extra {
        match base.get_mut(name) {
            Some(existing) => {
                if !spec.docs.trim().is_empty() {
                    existing.docs = spec.docs.clone();
                }
                if !spec.sources.is_empty() {
                    existing.sources.extend(spec.sources.clone());
                }
                if spec.ty.is_some() {
                    existing.ty = spec.ty.clone();
                }
                if spec.required {
                    existing.required = true;
                }
                if spec.default.is_some() {
                    existing.default = spec.default.clone();
                }
                if spec.values.is_some() {
                    existing.values = spec.values.clone();
                }
                if spec.repeat {
                    existing.repeat = true;
                }
                if spec.note.is_some() {
                    existing.note = spec.note.clone();
                }
                if !spec.effects.is_empty() {
                    existing.effects = spec.effects.clone();
                }
                for (an, aspec) in &spec.attrs {
                    existing.attrs.insert(an.clone(), aspec.clone());
                }
            }
            None => {
                base.insert(name.clone(), spec.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Schema;

    #[test]
    fn overlay_adds_condition_action_and_node_tag() {
        let overlay = SchemaOverlay::from_json(
            r#"{
              "name": "test",
              "node": {
                "tags": { "MyDaemon": { "docs": "自定义守护进程", "attrs": { "rate": { "ty": "int", "required": true } } } },
                "root_attrs": { "customId": { "ty": "string" } }
              },
              "conditions": { "MyCondition": { "docs": "自定义条件", "attrs": { "flag": { "ty": "string", "docs": "标志位" } } } },
              "actions": { "MyAction": { "docs": "自定义动作" } },
              "mission": { "goal_types": ["MyGoal"], "tags": { "extra": { "docs": "额外字段" } } }
            }"#,
        )
        .unwrap();
        let schema = Schema::embedded().with_overlay(&overlay);
        assert!(schema.is_registered_condition("MyCondition"));
        assert!(schema.is_registered_action("MyAction"));
        assert!(schema.is_known_node_tag("MyDaemon"));
        assert_eq!(schema.node_tag("MyDaemon").unwrap().attrs["rate"].ty, "int");
        assert!(schema.node.root_attrs.contains_key("customId"));
        assert!(schema.is_known_mission_tag("extra"));
        assert!(schema.mission.goal_types.iter().any(|g| g == "MyGoal"));
        assert!(overlay.entry_count() >= 7);
        // 内置规则不受影响
        assert!(!Schema::embedded().is_registered_condition("MyCondition"));
    }

    #[test]
    fn overlay_overrides_existing_tag_docs_and_attrs() {
        let overlay = SchemaOverlay::from_json(
            r#"{ "conditions": { "Instantly": { "docs": "覆盖说明", "attrs": { "custom": { "ty": "bool" } } } } }"#,
        )
        .unwrap();
        let schema = Schema::embedded().with_overlay(&overlay);
        let spec = &schema.conditions["Instantly"];
        assert_eq!(spec.docs, "覆盖说明");
        assert!(spec.attrs.contains_key("custom"));
    }

    #[test]
    fn overlay_rejects_unknown_fields() {
        let err = SchemaOverlay::from_json(r#"{ "nope": 1 }"#);
        assert!(err.is_err());
    }
}
