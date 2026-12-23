//! 行级说明（CodeLens）：把 `rules/SCHEMA.json` 里每个标签/属性的 docs
//! 摊到源码行上，供编辑器在行首显示一句"这行是干什么的"。
//!
//! 数据来源与诊断、补全、悬停完全一致（`hnx-schema`），所以不会出现
//! "提示说可以、体检说不行"的分裂。

use hnx_schema::{AttrSpec, Schema, TagSpec};
use hnx_text::LineIndex;
use serde::Serialize;

use crate::classify_rel;

#[derive(Debug, Clone, Serialize)]
pub struct LineHint {
    /// 1 起始行号（与编辑器行号一致）。
    pub line: u32,
    /// 该行出现的标签或属性名，用于 CodeLens 前缀。
    pub label: String,
    pub text: String,
    pub sources: Vec<String>,
    /// `element` | `attribute`
    pub kind: String,
}

fn first_sentence(docs: &str) -> String {
    let trimmed = docs.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    trimmed.to_string()
}

fn tag_spec<'a>(schema: &'a Schema, kind: &str, name: &str) -> Option<&'a TagSpec> {
    match kind {
        "extension_info" => schema.extension_info.tags.get(name),
        "node" => schema
            .node
            .tags
            .get(name)
            .or_else(|| schema.node.daemons.get(name)),
        "mission" => schema.mission.tags.get(name),
        "actions" | "faction" => schema
            .actions
            .get(name)
            .or_else(|| schema.conditions.get(name)),
        _ => None,
    }
}

fn root_attr_spec<'a>(schema: &'a Schema, kind: &str, name: &str) -> Option<&'a AttrSpec> {
    match kind {
        "node" => schema.node.root_attrs.get(name),
        "mission" => schema.mission.root_attrs.get(name),
        _ => None,
    }
}

fn root_docs(kind: &str) -> Option<(&'static str, Vec<String>)> {
    Some(match kind {
        "node" => (
            "Computer：定义一个节点；id / name / security / type / ip / icon 由 ComputerLoader 读取。",
            vec!["Hacknet/ComputerLoader.cs:45-86".into()],
        ),
        "mission" => (
            "mission：定义一个任务；goals 决定完成条件，nextMission 决定结束后的走向。",
            vec!["Hacknet/MissionLoader.cs".into()],
        ),
        "extension_info" => (
            "HacknetExtension：扩展入口；加载时按标签名逐个读取，写错名字的标签会被静默忽略。",
            vec!["Hacknet.Extensions/ExtensionInfo.cs".into()],
        ),
        _ => return None,
    })
}

fn attr_hint(spec: Option<&AttrSpec>, attr_name: &str) -> Option<String> {
    let spec = spec?;
    let docs = spec.docs.clone().unwrap_or_default();
    if docs.trim().is_empty() {
        return Some(format!("{attr_name}（{}）", spec.ty));
    }
    Some(docs)
}

/// 为一份 XML 文本生成行级说明。非 XML 文档返回空列表。
pub fn hints_for(rel: &str, text: &str) -> Vec<LineHint> {
    hints_for_with(Schema::embedded(), rel, text)
}

/// 使用指定 schema（可含 `.hnx/schema.json` 覆盖层）生成行级说明。
pub fn hints_for_with(schema: &Schema, rel: &str, text: &str) -> Vec<LineHint> {
    let kind = classify_rel(rel);
    if kind == "audio" || kind == "other" || kind == "docs" || kind == "web" {
        return Vec::new();
    }
    let cst = hnx_xml::parse(text);
    let index = LineIndex::new(text);
    let mut out: Vec<LineHint> = Vec::new();
    let mut seen_lines: Vec<u32> = Vec::new();

    for elem in &cst.elements {
        let pos = index.position(text, elem.name_range.start);
        let is_root = Some(elem.id) == cst.root;
        let spec = tag_spec(schema, kind, &elem.name);

        let (mut text_out, sources) = match spec {
            Some(s) if !s.docs.trim().is_empty() => (first_sentence(&s.docs), s.sources.clone()),
            _ if is_root => match root_docs(kind) {
                Some((docs, sources)) => (docs.to_string(), sources),
                None => continue,
            },
            _ => continue,
        };
        if text_out.trim().is_empty() {
            continue;
        }

        // 同一行的多个标签只显示最外层的一个，避免 CodeLens 堆叠。
        if !seen_lines.contains(&pos.line) {
            seen_lines.push(pos.line);
            if is_root {
                text_out = format!("{}（根元素）", text_out);
            }
            out.push(LineHint {
                line: pos.line,
                label: elem.name.clone(),
                text: text_out,
                sources,
                kind: "element".into(),
            });
        }

        // 属性单独成行时（根元素常见写法）再各给一条说明。
        for attr in &elem.attrs {
            let attr_pos = index.position(text, attr.name_range.start);
            if attr_pos.line == pos.line || seen_lines.contains(&attr_pos.line) {
                continue;
            }
            let attr_spec = if is_root {
                root_attr_spec(schema, kind, &attr.name)
            } else {
                spec.and_then(|s| s.attrs.get(&attr.name))
            };
            let Some(docs) = attr_hint(attr_spec, &attr.name) else {
                continue;
            };
            seen_lines.push(attr_pos.line);
            out.push(LineHint {
                line: attr_pos.line,
                label: format!("{}@{}", elem.name, attr.name),
                text: docs,
                sources: attr_spec.map(|s| s.sources.clone()).unwrap_or_default(),
                kind: "attribute".into(),
            });
        }
    }

    out.sort_by_key(|h| h.line);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_root_attrs_and_tags_get_hints() {
        let text = "<Computer id=\"advPC\"\n  name=\"advPC\"\n  security=\"2\">\n  <ports>22, 21</ports>\n  <trace time=\"120\" />\n</Computer>\n";
        let hints = hints_for("Nodes/advPC.xml", text);
        assert!(hints.iter().any(|h| h.line == 1 && h.kind == "element"));
        assert!(hints.iter().any(|h| h.line == 2 && h.label == "Computer@name"));
        assert!(hints.iter().any(|h| h.label == "ports"));
        // 行号必须递增且不重复
        let lines: Vec<u32> = hints.iter().map(|h| h.line).collect();
        let mut sorted = lines.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(lines, sorted);
    }

    #[test]
    fn mission_and_actions_have_docs() {
        let mission = "<mission id=\"m1\">\n  <goals>\n    <goal type=\"delay\" time=\"3\" />\n  </goals>\n</mission>\n";
        let hints = hints_for("Missions/m1.xml", mission);
        assert!(hints.iter().any(|h| h.label == "goals"));

        let actions = "<ConditionalActions>\n  <Instantly>\n    <RunFunction FunctionName=\"addFlags:x\" FunctionValue=\"1\" />\n  </Instantly>\n</ConditionalActions>\n";
        let hints = hints_for("Actions/a.xml", actions);
        assert!(hints.iter().any(|h| h.label == "Instantly"));
    }

    #[test]
    fn non_xml_files_have_no_hints() {
        assert!(hints_for("Music/theme.ogg", "").is_empty());
    }
}
