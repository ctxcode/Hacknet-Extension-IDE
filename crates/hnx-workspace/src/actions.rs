//! 条件动作（ConditionalActions）可视化编辑模型与最小文本编辑。
//!
//! 与表单（`forms.rs`）采用同一契约：每次编辑只产生针对原始缓冲区的文本修改，
//! 从不整体重新序列化，因此注释、缩进、未知属性/标签都会原样保留。

use crate::{edit_from_bytes, apply_utf16_edits, WsError};
use hnx_mod::{ModAnalysis, ModXmlTag};
use hnx_schema::{Schema, TagSpec};
use hnx_text::{LineIndex, Span, TextEdit};
use hnx_xml::Cst;
use serde::{Deserialize, Serialize};

const ROOT_TAG: &str = "ConditionalActions";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionAttr {
    pub name: String,
    pub ty: String,
    pub required: bool,
    pub value: String,
    pub present: bool,
    pub default: Option<String>,
    pub values: Option<Vec<String>>,
    pub docs: String,
    pub known: bool,
    pub from_mod: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionItem {
    pub tag: String,
    pub known: bool,
    pub from_mod: bool,
    pub docs: String,
    pub attrs: Vec<ActionAttr>,
    pub delay: Option<String>,
    pub delay_host: Option<String>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConditionItem {
    pub tag: String,
    pub known: bool,
    pub from_mod: bool,
    pub docs: String,
    pub attrs: Vec<ActionAttr>,
    pub actions: Vec<ActionItem>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionModel {
    pub file: String,
    pub root_tag: String,
    pub root_present: bool,
    pub conditions: Vec<ConditionItem>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttrCatalog {
    pub name: String,
    pub ty: String,
    pub required: bool,
    pub default: Option<String>,
    pub values: Option<Vec<String>>,
    pub docs: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TagCatalogItem {
    pub tag: String,
    /// `condition` | `action`
    pub kind: String,
    pub docs: String,
    pub attrs: Vec<AttrCatalog>,
    /// 由哪个模组 DLL 声明（内置标签为 None）
    pub from_mod: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionCatalog {
    pub conditions: Vec<TagCatalogItem>,
    pub actions: Vec<TagCatalogItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ActionOp {
    SetAttr { condition: usize, action: Option<usize>, attr: String, value: String },
    AddCondition { tag: String },
    RemoveCondition { condition: usize },
    MoveCondition { from: usize, to: usize },
    AddAction { condition: usize, tag: String },
    RemoveAction { condition: usize, action: usize },
    MoveAction { condition: usize, from: usize, to: usize },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionUpdate {
    pub text: String,
    pub edits: Vec<TextEdit>,
    pub model: ActionModel,
}

// ---------------------------------------------------------------------------
// Catalog
// ---------------------------------------------------------------------------

fn json_to_string(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn attrs_from_spec(spec: &TagSpec) -> Vec<AttrCatalog> {
    let mut out: Vec<AttrCatalog> = spec
        .attrs
        .iter()
        .map(|(name, a)| AttrCatalog {
            name: name.clone(),
            ty: a.ty.clone(),
            required: a.required,
            default: a.default.as_ref().map(json_to_string),
            values: a.values.clone(),
            docs: a.docs.clone().unwrap_or_default(),
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn tags_from_spec(items: &std::collections::BTreeMap<String, TagSpec>, kind: &str) -> Vec<TagCatalogItem> {
    items
        .iter()
        .map(|(name, spec)| TagCatalogItem {
            tag: name.clone(),
            kind: kind.to_string(),
            docs: spec.docs.clone(),
            attrs: attrs_from_spec(spec),
            from_mod: None,
        })
        .collect()
}

fn norm_mod_ty(type_name: &str) -> String {
    let lower = type_name.to_ascii_lowercase();
    if lower.contains("bool") {
        "bool".into()
    } else if lower.contains("float") || lower.contains("double") || lower.contains("single") {
        "float".into()
    } else if lower.contains("int") || lower.contains("long") || lower.contains("short") || lower.contains("byte") {
        "int".into()
    } else {
        "string".into()
    }
}

fn mod_tags<'a>(mods: &'a ModAnalysis, kind: &str) -> Vec<&'a ModXmlTag> {
    mods.xml_tags
        .iter()
        .filter(|t| t.kind.eq_ignore_ascii_case(kind))
        .collect()
}

fn mod_tag_attrs(tag: &ModXmlTag) -> Vec<AttrCatalog> {
    let mut out: Vec<AttrCatalog> = tag
        .attrs
        .iter()
        .filter(|a| !a.is_content && !a.name.trim().is_empty())
        .map(|a| AttrCatalog {
            name: a.name.clone(),
            ty: norm_mod_ty(&a.type_name),
            required: false,
            default: None,
            values: None,
            docs: String::new(),
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub fn catalog(mods: Option<&ModAnalysis>) -> ActionCatalog {
    catalog_with(Schema::embedded(), mods)
}

/// 使用指定 schema（可含 `.hnx/schema.json` 覆盖层）构建动作/条件目录。
pub fn catalog_with(schema: &Schema, mods: Option<&ModAnalysis>) -> ActionCatalog {
    let mut conditions = tags_from_spec(&schema.conditions, "condition");
    let mut actions = tags_from_spec(&schema.actions, "action");
    if let Some(mods) = mods {
        for tag in mod_tags(mods, "Condition") {
            if conditions.iter().any(|c| c.tag == tag.tag) {
                continue;
            }
            conditions.push(TagCatalogItem {
                tag: tag.tag.clone(),
                kind: "condition".into(),
                docs: tag.description.clone(),
                attrs: mod_tag_attrs(tag),
                from_mod: Some(tag.mod_file.clone()),
            });
        }
        for tag in mod_tags(mods, "Action") {
            if actions.iter().any(|a| a.tag == tag.tag) {
                continue;
            }
            actions.push(TagCatalogItem {
                tag: tag.tag.clone(),
                kind: "action".into(),
                docs: tag.description.clone(),
                attrs: mod_tag_attrs(tag),
                from_mod: Some(tag.mod_file.clone()),
            });
        }
    }
    ActionCatalog { conditions, actions }
}

// ---------------------------------------------------------------------------
// Model building
// ---------------------------------------------------------------------------

fn schema_spec<'a>(schema: &'a Schema, kind: &str, tag: &str) -> Option<&'a TagSpec> {
    if kind == "condition" {
        schema.conditions.get(tag)
    } else {
        schema.actions.get(tag)
    }
}

fn build_attrs(
    schema: &Schema,
    el: &hnx_xml::Element,
    text: &str,
    kind: &str,
    mod_tag: Option<&ModXmlTag>,
) -> (Vec<ActionAttr>, bool, bool, String) {
    let spec = schema_spec(schema, kind, &el.name);
    let mut attrs: Vec<ActionAttr> = Vec::new();
    let mut known = false;
    let mut from_mod = false;
    let mut docs = String::new();
    if let Some(spec) = spec {
        known = true;
        docs = spec.docs.clone();
        for (name, aspec) in &spec.attrs {
            let value = el.attr_value(name, text);
            attrs.push(ActionAttr {
                name: name.clone(),
                ty: aspec.ty.clone(),
                required: aspec.required,
                present: value.is_some(),
                value: value.unwrap_or_default(),
                default: aspec.default.as_ref().map(json_to_string),
                values: aspec.values.clone(),
                docs: aspec.docs.clone().unwrap_or_default(),
                known: true,
                from_mod: false,
            });
        }
        attrs.sort_by(|a, b| a.name.cmp(&b.name));
    } else if let Some(tag) = mod_tag {
        known = true;
        from_mod = true;
        docs = tag.description.clone();
        for a in mod_tag_attrs(tag) {
            let value = el.attr_value(&a.name, text);
            attrs.push(ActionAttr {
                name: a.name.clone(),
                ty: a.ty.clone(),
                required: false,
                present: value.is_some(),
                value: value.unwrap_or_default(),
                default: None,
                values: None,
                docs: String::new(),
                known: true,
                from_mod: true,
            });
        }
    }
    for a in &el.attrs {
        if attrs.iter().any(|x| x.name == a.name) {
            continue;
        }
        attrs.push(ActionAttr {
            name: a.name.clone(),
            ty: String::new(),
            required: false,
            present: true,
            value: a.value(text),
            default: None,
            values: None,
            docs: String::new(),
            known: false,
            from_mod: false,
        });
    }
    (attrs, known, from_mod, docs)
}

fn find_mod_tag<'a>(mods: Option<&'a ModAnalysis>, kind: &str, tag: &str) -> Option<&'a ModXmlTag> {
    mods?.xml_tags
        .iter()
        .find(|t| t.kind.eq_ignore_ascii_case(kind) && t.tag == tag)
}

pub fn build_model(file: &str, text: &str, mods: Option<&ModAnalysis>) -> ActionModel {
    build_model_with(Schema::embedded(), file, text, mods)
}

/// 使用指定 schema（可含 `.hnx/schema.json` 覆盖层）构建动作模型。
pub fn build_model_with(
    schema: &Schema,
    file: &str,
    text: &str,
    mods: Option<&ModAnalysis>,
) -> ActionModel {
    let cst = hnx_xml::parse(text);
    let index = LineIndex::new(text);
    let root = match cst.root_element() {
        Some(r) => r,
        None => {
            return ActionModel {
                file: file.to_string(),
                root_tag: ROOT_TAG.into(),
                root_present: false,
                conditions: Vec::new(),
                note: Some("缺少 <ConditionalActions> 根元素，请在源码模式修复。".into()),
            };
        }
    };
    let root_present = root.name == ROOT_TAG;
    let mut conditions = Vec::new();
    for &cid in &root.children {
        let el = &cst.elements[cid];
        let (attrs, known, from_mod, docs) = build_attrs(
            schema,
            el,
            text,
            "condition",
            find_mod_tag(mods, "Condition", &el.name),
        );
        let mut actions = Vec::new();
        for &aid in &el.children {
            let ael = &cst.elements[aid];
            let (aattrs, ak, afm, adocs) = build_attrs(
                schema,
                ael,
                text,
                "action",
                find_mod_tag(mods, "Action", &ael.name),
            );
            let delay = aattrs.iter().find(|a| a.name == "Delay").map(|a| a.value.clone());
            let delay_host = aattrs.iter().find(|a| a.name == "DelayHost").map(|a| a.value.clone());
            actions.push(ActionItem {
                tag: ael.name.clone(),
                known: ak,
                from_mod: afm,
                docs: adocs,
                attrs: aattrs,
                delay,
                delay_host,
                span: index.span(hnx_text::FileId(0), text, ael.full_range()),
            });
        }
        conditions.push(ConditionItem {
            tag: el.name.clone(),
            known,
            from_mod,
            docs,
            attrs,
            actions,
            span: index.span(hnx_text::FileId(0), text, el.full_range()),
        });
    }
    let note = if root_present {
        Some("条件按文档顺序逐个判定；命中后其下动作按顺序依次执行。".into())
    } else {
        Some(format!(
            "根元素是 <{}>，游戏期望 <{ROOT_TAG}>；仍可预览，但建议在源码模式修正。",
            root.name
        ))
    };
    ActionModel {
        file: file.to_string(),
        root_tag: root.name.clone(),
        root_present,
        conditions,
        note,
    }
}

// ---------------------------------------------------------------------------
// Minimal XML edits
// ---------------------------------------------------------------------------

fn xml_escape_attr(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

fn is_xml_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    name.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':'))
}

fn line_start(text: &str, byte: usize) -> usize {
    let b = byte.min(text.len());
    text[..b].rfind('\n').map(|i| i + 1).unwrap_or(0)
}

fn leading_ws(text: &str, byte: usize) -> String {
    let ls = line_start(text, byte);
    text[ls..byte.min(text.len())]
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect()
}

fn replace_range(
    text: &str,
    start: u32,
    end: u32,
    replacement: &str,
) -> Result<(String, Vec<TextEdit>), WsError> {
    let edit = edit_from_bytes(text, start, end, replacement)
        .ok_or_else(|| WsError::Form("cannot map byte offsets to UTF-16".into()))?;
    let new_text = apply_utf16_edits(text, std::slice::from_ref(&edit))?;
    Ok((new_text, vec![edit]))
}

fn full_edit(original: &str, new_text: &str) -> Vec<TextEdit> {
    let len = hnx_text::byte_to_utf16(original, original.len() as u32).unwrap_or(0);
    vec![TextEdit::new(0, len, new_text)]
}

/// 元素独占若干整行时返回其整行范围（含行尾换行），否则返回 None。
fn alone_line_bounds(text: &str, el: &hnx_xml::Element) -> Option<(usize, usize)> {
    let start = el.start as usize;
    let end = el.end as usize;
    if start > text.len() || end > text.len() {
        return None;
    }
    let ls = line_start(text, start);
    if !text[ls..start].chars().all(|c| c == ' ' || c == '\t') {
        return None;
    }
    let rest = &text[end..];
    let (tail_end, after) = match rest.find('\n') {
        Some(i) => (end + i, end + i + 1),
        None => (text.len(), text.len()),
    };
    if !text[end..tail_end].trim().is_empty() {
        return None;
    }
    Some((ls, after))
}

/// 抽出一个元素用于移动/删除：尽量连同整行缩进与换行一起处理。
fn element_block(text: &str, el: &hnx_xml::Element) -> (usize, usize, String) {
    if let Some((ls, after)) = alone_line_bounds(text, el) {
        return (ls, after, text[ls..after].to_string());
    }
    let indent = leading_ws(text, el.start as usize);
    let raw = &text[el.start as usize..el.end as usize];
    (el.start as usize, el.end as usize, format!("{indent}{raw}\n"))
}

fn append_child_block(
    text: &str,
    parent: &hnx_xml::Element,
    build: &dyn Fn(&str) -> String,
) -> Result<(String, Vec<TextEdit>), WsError> {
    let parent_indent = leading_ws(text, parent.start as usize);
    let child_indent = format!("{parent_indent}  ");
    let block = build(&child_indent);
    if parent.self_closing {
        let open_raw = &text[parent.start as usize..parent.open_end as usize];
        let open = match open_raw.trim_end().strip_suffix("/>") {
            Some(stripped) => format!("{stripped}>"),
            None => open_raw.to_string(),
        };
        let replacement = format!("{open}\n{block}\n{parent_indent}</{}>", parent.name);
        return replace_range(text, parent.start, parent.end, &replacement);
    }
    let close = parent.close_start.ok_or_else(|| {
        WsError::Form(format!("<{}> 没有闭合标签，无法在其内部插入内容", parent.name))
    })? as usize;
    let cls = line_start(text, close);
    if text[cls..close].trim().is_empty() {
        replace_range(text, cls as u32, cls as u32, &format!("{block}\n"))
    } else {
        replace_range(
            text,
            close as u32,
            close as u32,
            &format!("\n{block}\n{parent_indent}"),
        )
    }
}

fn child_id(cst: &Cst, parent: usize, index: usize, what: &str) -> Result<usize, WsError> {
    cst.elements[parent]
        .children
        .get(index)
        .copied()
        .ok_or_else(|| WsError::Form(format!("{what} #{index} 不存在（文件可能已被修改，请重试）")))
}

fn root_id(cst: &Cst) -> Result<usize, WsError> {
    cst.root
        .ok_or_else(|| WsError::Form("文件缺少根元素".into()))
}

fn set_attr(
    text: &str,
    el: &hnx_xml::Element,
    name: &str,
    value: &str,
) -> Result<Option<(String, Vec<TextEdit>)>, WsError> {
    if !is_xml_name(name) {
        return Err(WsError::Form(format!("非法属性名 `{name}`")));
    }
    let value = value.trim();
    if let Some(attr) = el.attr(name) {
        let current = attr.value(text);
        if value.is_empty() {
            let bytes = text.as_bytes();
            let mut s = attr.name_range.start as usize;
            while s > 0 && matches!(bytes[s - 1], b' ' | b'\t') {
                s -= 1;
            }
            let mut e = attr.name_range.end as usize;
            if let Some(vr) = attr.value_range {
                e = vr.end as usize;
                if let Some(q) = attr.quote {
                    if e < bytes.len() && bytes[e] == q {
                        e += 1;
                    }
                }
            }
            let (t, edits) = replace_range(text, s as u32, e as u32, "")?;
            return Ok(Some((t, edits)));
        }
        if current == value {
            return Ok(None);
        }
        return match attr.value_range {
            Some(vr) => {
                let (t, edits) = replace_range(text, vr.start, vr.end, &xml_escape_attr(value))?;
                Ok(Some((t, edits)))
            }
            None => {
                let pos = attr.name_range.end;
                let (t, edits) =
                    replace_range(text, pos, pos, &format!("=\"{}\"", xml_escape_attr(value)))?;
                Ok(Some((t, edits)))
            }
        };
    }
    let pos = el.name_range.end;
    let (t, edits) = replace_range(
        text,
        pos,
        pos,
        &format!(" {name}=\"{}\"", xml_escape_attr(value)),
    )?;
    Ok(Some((t, edits)))
}

enum MoveParent {
    Root,
    Condition(usize),
}

/// 在已解析的 CST 中按父定位插入抽出的块。`parent_path` 描述父节点位置。
fn move_element_impl(
    text: &str,
    parent_path: MoveParent,
    from: usize,
    to: usize,
    what: &str,
) -> Result<String, WsError> {
    let cst = hnx_xml::parse(text);
    let parent_id = match &parent_path {
        MoveParent::Root => root_id(&cst)?,
        MoveParent::Condition(c) => {
            let root = root_id(&cst)?;
            child_id(&cst, root, *c, "条件")?
        }
    };
    let from_id = child_id(&cst, parent_id, from, what)?;
    if from == to {
        return Ok(text.to_string());
    }
    let (rs, re, mut block) = element_block(text, &cst.elements[from_id]);
    if !block.ends_with('\n') {
        block.push('\n');
    }
    let mut without = String::with_capacity(text.len());
    without.push_str(&text[..rs]);
    without.push_str(&text[re..]);

    let cst2 = hnx_xml::parse(&without);
    let parent2 = match &parent_path {
        MoveParent::Root => root_id(&cst2)?,
        MoveParent::Condition(c) => {
            let root = root_id(&cst2)?;
            child_id(&cst2, root, *c, "条件")?
        }
    };
    let children = &cst2.elements[parent2].children;
    let mut out = String::with_capacity(without.len() + block.len());
    if to < children.len() {
        let target = &cst2.elements[children[to]];
        let (ts, _, _) = element_block(&without, target);
        out.push_str(&without[..ts]);
        out.push_str(&block);
        out.push_str(&without[ts..]);
    } else {
        let close = cst2.elements[parent2].close_start.ok_or_else(|| {
            WsError::Form(format!("<{}> 没有闭合标签，无法移动子元素", cst2.elements[parent2].name))
        })? as usize;
        let cls = line_start(&without, close);
        if without[cls..close].trim().is_empty() {
            out.push_str(&without[..cls]);
            out.push_str(&block);
            out.push_str(&without[cls..]);
        } else {
            out.push_str(&without[..close]);
            out.push('\n');
            out.push_str(&block);
            out.push_str(&without[close..]);
        }
    }
    Ok(out)
}

fn apply_op_text(text: &str, op: &ActionOp) -> Result<(String, Vec<TextEdit>), WsError> {
    let cst = hnx_xml::parse(text);
    match op {
        ActionOp::SetAttr { condition, action, attr, value } => {
            let root = root_id(&cst)?;
            let cond_id = child_id(&cst, root, *condition, "条件")?;
            let target = match action {
                Some(i) => child_id(&cst, cond_id, *i, "动作")?,
                None => cond_id,
            };
            match set_attr(text, &cst.elements[target], attr, value)? {
                Some(res) => Ok(res),
                None => Ok((text.to_string(), Vec::new())),
            }
        }
        ActionOp::AddCondition { tag } => {
            let tag = tag.trim();
            if !is_xml_name(tag) {
                return Err(WsError::Form(format!("非法条件标签 `{tag}`")));
            }
            let root = root_id(&cst)?;
            let (new_text, _) = append_child_block(text, &cst.elements[root], &|indent| {
                format!("{indent}<{tag}>\n{indent}</{tag}>")
            })?;
            Ok((new_text, Vec::new()))
        }
        ActionOp::AddAction { condition, tag } => {
            let tag = tag.trim();
            if !is_xml_name(tag) {
                return Err(WsError::Form(format!("非法动作标签 `{tag}`")));
            }
            let root = root_id(&cst)?;
            let cond_id = child_id(&cst, root, *condition, "条件")?;
            let (new_text, _) = append_child_block(text, &cst.elements[cond_id], &|indent| {
                format!("{indent}<{tag} />")
            })?;
            Ok((new_text, Vec::new()))
        }
        ActionOp::RemoveCondition { condition } => {
            let root = root_id(&cst)?;
            let id = child_id(&cst, root, *condition, "条件")?;
            let (rs, re, _) = element_block(text, &cst.elements[id]);
            let new_text = format!("{}{}", &text[..rs], &text[re..]);
            Ok((new_text, Vec::new()))
        }
        ActionOp::RemoveAction { condition, action } => {
            let root = root_id(&cst)?;
            let cond_id = child_id(&cst, root, *condition, "条件")?;
            let id = child_id(&cst, cond_id, *action, "动作")?;
            let (rs, re, _) = element_block(text, &cst.elements[id]);
            let new_text = format!("{}{}", &text[..rs], &text[re..]);
            Ok((new_text, Vec::new()))
        }
        ActionOp::MoveCondition { from, to } => {
            let new_text = move_element_impl(text, MoveParent::Root, *from, *to, "条件")?;
            Ok((new_text, Vec::new()))
        }
        ActionOp::MoveAction { condition, from, to } => {
            let new_text = move_element_impl(text, MoveParent::Condition(*condition), *from, *to, "动作")?;
            Ok((new_text, Vec::new()))
        }
    }
}

/// 对动作文件应用一次可视化编辑，返回新全文与更新后的模型。
pub fn apply_op(
    rel: &str,
    text: &str,
    op: &ActionOp,
    mods: Option<&ModAnalysis>,
) -> Result<ActionUpdate, WsError> {
    apply_op_with(Schema::embedded(), rel, text, op, mods)
}

/// 使用指定 schema（可含 `.hnx/schema.json` 覆盖层）应用可视化编辑。
pub fn apply_op_with(
    schema: &Schema,
    rel: &str,
    text: &str,
    op: &ActionOp,
    mods: Option<&ModAnalysis>,
) -> Result<ActionUpdate, WsError> {
    let (new_text, mut edits) = apply_op_text(text, op)?;
    if edits.is_empty() && new_text != text {
        edits = full_edit(text, &new_text);
    }
    let model = build_model_with(schema, rel, &new_text, mods);
    Ok(ActionUpdate {
        text: new_text,
        edits,
        model,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<ConditionalActions>
  <Instantly>
    <!-- 注释必须保留 -->
    <RunFunction FunctionName="addFlags:booted" FunctionValue="0" />
    <SwitchToTheme ThemePathOrName="x" Delay="1.5" />
  </Instantly>
  <HasFlags requiredFlags="a,b">
  </HasFlags>
</ConditionalActions>
"#;

    #[test]
    fn builds_model_with_docs_and_delay() {
        let model = build_model("Actions/Start.xml", SAMPLE, None);
        assert!(model.root_present);
        assert_eq!(model.conditions.len(), 2);
        let c0 = &model.conditions[0];
        assert_eq!(c0.tag, "Instantly");
        assert!(c0.known);
        assert_eq!(c0.actions.len(), 2);
        let run = &c0.actions[0];
        assert_eq!(run.tag, "RunFunction");
        let name = run.attrs.iter().find(|a| a.name == "FunctionName").unwrap();
        assert!(name.present && name.required);
        assert_eq!(name.value, "addFlags:booted");
        assert_eq!(c0.actions[1].delay.as_deref(), Some("1.5"));
        assert_eq!(model.conditions[1].actions.len(), 0);
    }

    #[test]
    fn set_attr_produces_minimal_edit_and_keeps_comments() {
        let op = ActionOp::SetAttr {
            condition: 0,
            action: Some(0),
            attr: "FunctionValue".into(),
            value: "7".into(),
        };
        let res = apply_op("Actions/Start.xml", SAMPLE, &op, None).unwrap();
        assert_eq!(res.edits.len(), 1);
        assert!(res.text.contains("FunctionValue=\"7\""));
        assert!(res.text.contains("<!-- 注释必须保留 -->"));
        assert_eq!(
            res.model.conditions[0].actions[0]
                .attrs
                .iter()
                .find(|a| a.name == "FunctionValue")
                .unwrap()
                .value,
            "7"
        );
        // 清空值 = 删除属性
        let remove = ActionOp::SetAttr {
            condition: 0,
            action: Some(0),
            attr: "FunctionValue".into(),
            value: "".into(),
        };
        let res = apply_op("Actions/Start.xml", SAMPLE, &remove, None).unwrap();
        assert!(!res.text.contains("FunctionValue"));
        assert!(res.text.contains("FunctionName=\"addFlags:booted\""));
    }

    #[test]
    fn add_move_and_remove_actions() {
        let add = ActionOp::AddAction { condition: 1, tag: "RunFunction".into() };
        let res = apply_op("Actions/Start.xml", SAMPLE, &add, None).unwrap();
        assert_eq!(res.model.conditions[1].actions.len(), 1);
        assert!(res.text.contains("<RunFunction />"));

        let mv = ActionOp::MoveAction { condition: 0, from: 0, to: 1 };
        let res = apply_op("Actions/Start.xml", SAMPLE, &mv, None).unwrap();
        let tags: Vec<&str> = res.model.conditions[0].actions.iter().map(|a| a.tag.as_str()).collect();
        assert_eq!(tags, vec!["SwitchToTheme", "RunFunction"]);

        let rm = ActionOp::RemoveAction { condition: 0, action: 0 };
        let res = apply_op("Actions/Start.xml", SAMPLE, &rm, None).unwrap();
        assert_eq!(res.model.conditions[0].actions.len(), 1);
        assert_eq!(res.model.conditions[0].actions[0].tag, "SwitchToTheme");
        assert!(res.text.contains("<!-- 注释必须保留 -->"));
    }

    #[test]
    fn add_and_remove_conditions_and_self_closing_root() {
        let add = ActionOp::AddCondition { tag: "OnConnect".into() };
        let res = apply_op("Actions/Start.xml", SAMPLE, &add, None).unwrap();
        assert_eq!(res.model.conditions.len(), 3);
        assert_eq!(res.model.conditions[2].tag, "OnConnect");

        let rm = ActionOp::RemoveCondition { condition: 0 };
        let res = apply_op("Actions/Start.xml", SAMPLE, &rm, None).unwrap();
        assert_eq!(res.model.conditions.len(), 1);
        assert_eq!(res.model.conditions[0].tag, "HasFlags");

        let empty = "<ConditionalActions />\n";
        let res = apply_op("Actions/New.xml", empty, &add, None).unwrap();
        assert_eq!(res.model.conditions.len(), 1);
        assert!(res.model.root_present);
        assert!(res.text.contains("</ConditionalActions>"));

        let bad = ActionOp::AddAction { condition: 0, tag: "Bad Tag".into() };
        assert!(apply_op("Actions/New.xml", empty, &bad, None).is_err());
    }
}
