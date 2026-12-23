//! Quick Fix：把诊断项变成一次可撤销的文本编辑。
//!
//! 只覆盖"机械且安全"的问题（改大小写、补默认属性、删掉游戏完全忽略的标签、
//! 把不存在的路径改成 NONE 等）。任何需要人工判断的都不提供修复。

use hnx_schema::Schema;
use hnx_xml::{Cst, CstError, Element, ErrorKind};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct FixApplied {
    pub title: String,
    pub text: String,
}

/// `(诊断 code, 按钮标题)`。前端只对有修复的卡片显示按钮。
pub const FIXABLE: &[(&str, &str)] = &[
    ("HN201", "把根元素改成 Computer"),
    ("HN206", "改成最接近的合法标签"),
    ("HN207", "修正属性名大小写 / 删除无效属性"),
    ("HN208", "把 portsForCrack val 改为 \"3\""),
    ("HN211", "补上 <mailServer />"),
    ("HN104", "把 StartingMission 改为 NONE"),
    ("HN106", "把 StartingActions 改为 NONE"),
    ("HN108", "删除这个 Faction 条目"),
    ("HN209", "删除这条无效引用"),
    ("HN212", "删除不会被读取的 firewall 属性"),
    ("HN213", "把 level 提升到 solution 字符数"),
];

pub fn title_for(code: &str) -> Option<&'static str> {
    FIXABLE.iter().find(|(c, _)| *c == code).map(|(_, t)| *t)
}

fn extract_between(msg: &str, start_pat: &str, end_pat: &str) -> Option<String> {
    let s = msg.find(start_pat)? + start_pat.len();
    let rest = &msg[s..];
    let e = rest.find(end_pat)?;
    let out = rest[..e].trim();
    if out.is_empty() {
        None
    } else {
        Some(out.to_string())
    }
}

/// 判断 `at` 处是否像一个标签开头（`<name` 或 `</name`）。
fn looks_like_tag_start(text: &str, at: usize) -> bool {
    let Some(rest) = text.get(at..) else {
        return false;
    };
    let mut chars = rest.chars();
    if chars.next() != Some('<') {
        return false;
    }
    let mut next = chars.next();
    if next == Some('/') {
        next = chars.next();
    }
    matches!(next, Some(c) if c.is_ascii_alphabetic() || c == '_')
}

/// XML 结构错误（HN003）里可机械修复的那些，给出按钮文案；需要人工判断的返回 None。
pub fn xml_fix_title(err: &CstError, text: &str) -> Option<String> {
    match err.kind {
        ErrorKind::UnexpectedEof => {
            if err.message.starts_with("unterminated end tag </")
                || err.message.starts_with("unterminated start tag <")
            {
                return Some("补上缺失的 '>'".into());
            }
            if let Some(name) = extract_between(&err.message, "element <", "> is not closed") {
                // 正文里已有同名闭合标签时，多半是被前面缺 `>` 的标签吞掉了，
                // 再补一个只会更乱；先让用户修前一条诊断。
                let rest = text.get(err.range.start as usize..).unwrap_or("");
                if rest.contains(&format!("</{name}")) {
                    return None;
                }
                return Some(format!("补上缺失的 </{name}>"));
            }
            None
        }
        ErrorKind::InvalidTagName => {
            if err.message.contains("expected '>' after '/'") {
                return Some("补上缺失的 '>'".to_string());
            }
            // 开始标签里遇到下一个 `<tag`：说明这个开始标签漏了 `>`
            if err.message == "invalid attribute name"
                && looks_like_tag_start(text, err.range.start as usize)
            {
                return Some("补上缺失的 '>'".to_string());
            }
            None
        }
        ErrorKind::MismatchedTag => extract_between(&err.message, "while <", "> is still open")
            .map(|top| format!("补上缺失的 </{top}>")),
        ErrorKind::UnexpectedEndTag => Some("删除多余的闭合标签".into()),
        ErrorKind::UnterminatedComment => Some("补上注释的 -->".into()),
        ErrorKind::UnquotedAttributeValue => Some("给属性值加上引号".into()),
        ErrorKind::DuplicateAttribute => Some("删除重复属性".into()),
        ErrorKind::UnterminatedAttributeValue
        | ErrorKind::MissingAttributeValue
        | ErrorKind::MultipleRoots
        | ErrorKind::DtdNotSupported => None,
    }
}

fn is_name_end_byte(b: u8) -> bool {
    b.is_ascii_whitespace() || matches!(b, b'/' | b'>' | b'<' | b'=' | b'!' | b'?')
}

fn find_cst_error(errors: &[CstError], start: u32, end: u32) -> Option<&CstError> {
    errors
        .iter()
        .find(|e| e.range.start == start && e.range.end == end)
        .or_else(|| errors.iter().find(|e| e.range.start == start))
        .or_else(|| {
            errors
                .iter()
                .find(|e| e.range.start <= start && start <= e.range.end)
        })
        .or_else(|| errors.iter().min_by_key(|e| e.range.start.abs_diff(start)))
}

/// 按 CST 错误本身做最小修补：补 `>` / 补闭合标签 / 删多余闭合标签等。
fn apply_xml_fix(text: &str, err: &CstError) -> Result<(String, String), String> {
    let bytes = text.as_bytes();
    let (title, out) = match err.kind {
        ErrorKind::UnexpectedEof if err.message.starts_with("unterminated end tag </") => {
            let start = err.range.start as usize;
            if !text.get(start..).map(|s| s.starts_with("</")).unwrap_or(false) {
                return Err("定位不到结尾标签".into());
            }
            let mut i = start + 2;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            let name_start = i;
            while i < bytes.len() && !is_name_end_byte(bytes[i]) {
                i += 1;
            }
            if i == name_start {
                return Err("结尾标签缺少名字".into());
            }
            (
                "已补上缺失的 '>'".to_string(),
                splice(text, i as u32, i as u32, ">"),
            )
        }
        ErrorKind::UnexpectedEof if err.message.starts_with("unterminated start tag <") => (
            "已补上缺失的 '>'".to_string(),
            splice(text, text.len() as u32, text.len() as u32, ">"),
        ),
        ErrorKind::UnexpectedEof => {
            let name = extract_between(&err.message, "element <", "> is not closed")
                .ok_or("没有可用的自动修复")?;
            let close = format!("</{name}>");
            let out = if text.ends_with('\n') {
                format!("{text}{close}\n")
            } else {
                format!("{text}\n{close}")
            };
            (format!("已补上缺失的 </{name}>"), out)
        }
        ErrorKind::InvalidTagName if err.message.contains("expected '>' after '/'") => {
            let at = (err.range.start + 1).min(text.len() as u32);
            (
                "已补上缺失的 '>'".to_string(),
                splice(text, at, at, ">"),
            )
        }
        ErrorKind::InvalidTagName
            if err.message == "invalid attribute name"
                && looks_like_tag_start(text, err.range.start as usize) =>
        {
            // 开始标签漏了 `>`，下一个 `<tag` 被当成了属性名：在 `<` 前补上 `>`
            let at = err.range.start.min(text.len() as u32);
            (
                "已补上缺失的 '>'".to_string(),
                splice(text, at, at, ">"),
            )
        }
        ErrorKind::MismatchedTag => {
            let top = extract_between(&err.message, "while <", "> is still open")
                .ok_or("定位不到未闭合的标签")?;
            (
                format!("已补上缺失的 </{top}>"),
                splice(text, err.range.start, err.range.start, &format!("</{top}>")),
            )
        }
        ErrorKind::UnexpectedEndTag => (
            "已删除多余的闭合标签".to_string(),
            splice(
                text,
                err.range.start,
                err.range.end.min(text.len() as u32),
                "",
            ),
        ),
        ErrorKind::UnterminatedComment => (
            "已补上注释的 -->".to_string(),
            splice(text, text.len() as u32, text.len() as u32, "-->"),
        ),
        ErrorKind::UnquotedAttributeValue => {
            let value = text
                .get(err.range.start as usize..err.range.end as usize)
                .unwrap_or("");
            let quote = if value.contains('"') { '\'' } else { '"' };
            let mut out = splice(text, err.range.end, err.range.end, &quote.to_string());
            out = splice(&out, err.range.start, err.range.start, &quote.to_string());
            ("已给属性值加上引号".to_string(), out)
        }
        ErrorKind::DuplicateAttribute => {
            let mut from = err.range.start as usize;
            while from > 0 && matches!(bytes[from - 1], b' ' | b'\t') {
                from -= 1;
            }
            let mut j = err.range.end as usize;
            while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'=' {
                j += 1;
                while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
                    j += 1;
                }
                if j < bytes.len() && matches!(bytes[j], b'"' | b'\'') {
                    let q = bytes[j];
                    j += 1;
                    while j < bytes.len() && bytes[j] != q {
                        j += 1;
                    }
                    if j < bytes.len() {
                        j += 1;
                    }
                } else {
                    while j < bytes.len() && !bytes[j].is_ascii_whitespace() && bytes[j] != b'>' {
                        j += 1;
                    }
                }
            }
            (
                "已删除重复属性".to_string(),
                splice(text, from as u32, j as u32, ""),
            )
        }
        _ => return Err("这条 XML 结构错误没有自动修复".into()),
    };
    if out == text {
        return Err("修复没有产生改动（文件可能已被修改）".into());
    }
    Ok((title, out))
}

fn splice(text: &str, start: u32, end: u32, replacement: &str) -> String {
    let mut out = String::with_capacity(text.len() + replacement.len());
    out.push_str(&text[..start as usize]);
    out.push_str(replacement);
    out.push_str(&text[end as usize..]);
    out
}

fn element_at<'a>(cst: &'a Cst, offset: u32) -> Option<&'a Element> {
    cst.elements
        .iter()
        .filter(|e| e.start <= offset && offset <= e.end)
        .min_by_key(|e| e.end - e.start)
}

fn attr_at<'a>(elem: &'a Element, offset: u32) -> Option<&'a hnx_xml::Attr> {
    elem.attrs.iter().find(|a| {
        let r = a.value_range.unwrap_or(a.name_range);
        a.name_range.start <= offset && offset <= r.end.max(a.name_range.end)
    })
}

/// 删除整个元素，并一并删掉它独占的那一行（含缩进与换行）。
fn delete_element(text: &str, elem: &Element) -> String {
    let start = elem.start;
    let mut end = elem.end;
    let mut line_start = start;
    let bytes = text.as_bytes();
    while line_start > 0 && bytes[line_start as usize - 1] != b'\n' {
        line_start -= 1;
    }
    let indent_only = text[line_start as usize..start as usize]
        .chars()
        .all(|c| c.is_whitespace());
    let from = if indent_only { line_start } else { start };
    if end < text.len() as u32 && bytes[end as usize] == b'\r' {
        end += 1;
    }
    if end < text.len() as u32 && bytes[end as usize] == b'\n' {
        end += 1;
    }
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..from as usize]);
    out.push_str(&text[end as usize..]);
    out
}

/// 改标签名时同步改闭合标签（先改后面的，避免偏移失效）。
fn rename_tag(text: &str, elem: &Element, new_name: &str) -> String {
    let mut out = text.to_string();
    if let Some(close) = elem.close_start {
        let cstart = close + 2;
        let cend = cstart + elem.name.len() as u32;
        if (cend as usize) <= text.len() {
            out = splice(&out, cstart, cend, new_name);
        }
    }
    splice(&out, elem.name_range.start, elem.name_range.end, new_name)
}

/// 删除一个属性：连同 `="值"` 与前面的空白一起删掉，避免留下 `="x"` 把 XML 写坏。
fn delete_attr(text: &str, attr: &hnx_xml::Attr) -> String {
    let bytes = text.as_bytes();
    let mut start = attr.name_range.start;
    while start > 0 && matches!(bytes[start as usize - 1], b' ' | b'\t') {
        start -= 1;
    }
    let end = match attr.value_range {
        Some(vr) if attr.quote.is_some() => (vr.end + 1).min(text.len() as u32),
        Some(vr) => vr.end,
        None => attr.name_range.end,
    };
    splice(text, start, end, "")
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            cur.push((prev[j] + cost).min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

/// 在候选里找与 `name` 最接近的：先看大小写差异，再看编辑距离。
fn nearest<'a>(candidates: impl Iterator<Item = &'a String>, name: &str) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    let all: Vec<&String> = candidates.collect();
    if let Some(hit) = all.iter().find(|c| c.to_ascii_lowercase() == lower) {
        return Some((*hit).clone());
    }
    let mut best: Option<(usize, &String)> = None;
    for c in &all {
        let d = levenshtein(&lower, &c.to_ascii_lowercase());
        if best.map(|(bd, _)| d < bd).unwrap_or(true) {
            best = Some((d, c));
        }
    }
    match best {
        Some((d, c)) if d <= 2 => Some((*c).clone()),
        _ => None,
    }
}

fn insert_child_before_close(text: &str, root: &Element, snippet: &str) -> Option<String> {
    let close = root.close_start?;
    let mut insert = String::from("\n  ");
    insert.push_str(snippet);
    Some(splice(text, close, close, &insert))
}

/// 应用一个修复。`byte_start` / `byte_end` 来自诊断的 primary span。
pub fn apply_fix(
    code: &str,
    text: &str,
    byte_start: u32,
    byte_end: u32,
) -> Result<FixApplied, String> {
    let cst = hnx_xml::parse(text);
    let offset = byte_start.min(text.len() as u32);
    let schema = Schema::embedded();

    let (title, out): (String, String) = match code {
        "HN201" => {
            let root = cst.root_element().ok_or("找不到根元素")?;
            (
                "已把根元素改名为 Computer".to_string(),
                rename_tag(text, root, "Computer"),
            )
        }
        "HN206" => {
            let elem = element_at(&cst, offset).ok_or("定位不到标签")?;
            let cand = schema.node.tags.keys().chain(schema.node.daemons.keys());
            match nearest(cand, &elem.name) {
                Some(fixed) => (
                    format!("已把 <{}> 改为 <{}>", elem.name, fixed),
                    rename_tag(text, elem, &fixed),
                ),
                None => (
                    format!("已删除未知标签 <{}>", elem.name),
                    delete_element(text, elem),
                ),
            }
        }
        "HN207" => {
            let elem = element_at(&cst, offset).ok_or("定位不到标签")?;
            let attr = attr_at(elem, offset).ok_or("定位不到属性")?;
            match nearest(schema.node.root_attrs.keys(), &attr.name) {
                Some(fixed) => (
                    format!("已把属性 {} 改为 {}", attr.name, fixed),
                    splice(text, attr.name_range.start, attr.name_range.end, &fixed),
                ),
                None => (
                    format!("已删除无效属性 {}", attr.name),
                    delete_attr(text, attr),
                ),
            }
        }
        "HN208" => {
            let elem = element_at(&cst, offset).ok_or("定位不到 portsForCrack")?;
            // 已有 val（非整数）时改写值，缺失时才补属性。
            let out = match elem.attr("val") {
                Some(a) => match a.value_range {
                    Some(r) => splice(text, r.start, r.end, "3"),
                    None => splice(text, a.name_range.end, a.name_range.end, "=\"3\""),
                },
                None => splice(text, elem.name_range.end, elem.name_range.end, " val=\"3\""),
            };
            ("已把 portsForCrack val 改为 \"3\"".to_string(), out)
        }
        "HN211" => {
            let root = cst.root_element().ok_or("找不到根元素")?;
            (
                "已补上 <mailServer />".to_string(),
                insert_child_before_close(text, root, "<mailServer />")
                    .ok_or("根元素没有闭合标签")?,
            )
        }
        "HN104" | "HN106" => {
            let tag = if code == "HN104" {
                "StartingMission"
            } else {
                "StartingActions"
            };
            let elem = cst
                .elements_named(tag)
                .into_iter()
                .next()
                .cloned();
            let out = match elem {
                Some(e) if !e.self_closing => {
                    let inner = e.inner_range();
                    splice(text, inner.start, inner.end, "NONE")
                }
                Some(e) => splice(
                    text,
                    e.start,
                    e.end,
                    &format!("<{tag}>NONE</{tag}>"),
                ),
                None => {
                    let root = cst.root_element().ok_or("找不到根元素")?;
                    insert_child_before_close(text, root, &format!("<{tag}>NONE</{tag}>"))
                        .ok_or("根元素没有闭合标签")?
                }
            };
            (format!("已把 {tag} 改为 NONE"), out)        }
        "HN212" => {
            let elem = element_at(&cst, offset).ok_or("定位不到 <firewall>")?;
            let attr = attr_at(elem, offset).ok_or("定位不到属性")?;
            // 先看能否按拼写/大小写猜出正确属性名（soltion → solution），
            // 猜不到才删除；绝不整段删掉一个只是拼错的属性。
            let cand = schema
                .node
                .tags
                .get("firewall")
                .map(|s| s.attrs.keys())
                .into_iter()
                .flatten();
            match nearest(cand, &attr.name) {
                Some(fixed) => (
                    format!("已把 firewall 属性 {} 改为 {}", attr.name, fixed),
                    splice(text, attr.name_range.start, attr.name_range.end, &fixed),
                ),
                None => (
                    format!("已删除不会被读取的 firewall 属性 {}", attr.name),
                    delete_attr(text, attr),
                ),
            }
        }
        "HN213" => {
            let elem = element_at(&cst, offset).ok_or("定位不到 <firewall>")?;
            let solution = elem.attr_value("solution", text).unwrap_or_default();
            let need = solution.chars().count().max(1);
            let out = match elem.attr("level") {
                Some(a) => match a.value_range {
                    Some(r) => splice(text, r.start, r.end, &need.to_string()),
                    None => splice(text, a.name_range.end, a.name_range.end, &format!("=\"{need}\"")),
                },
                None => splice(text, elem.name_range.end, elem.name_range.end, &format!(" level=\"{need}\"")),
            };
            (format!("已把 firewall level 设为 {need}（solution 字符数）"), out)
        }
        "HN003" => {
            let err = find_cst_error(&cst.errors, byte_start, byte_end)
                .ok_or("定位不到 XML 结构错误（文件可能已被修改）")?;
            let (title, out) = apply_xml_fix(text, err)?;
            (title, out)
        }
        "HN108" | "HN209" => {
            let elem = element_at(&cst, offset).ok_or("定位不到标签")?;
            let what = if code == "HN108" {
                "Faction 条目"
            } else {
                "无效引用"
            };
            (
                format!("已删除{what} <{}>", elem.name),
                delete_element(text, elem),
            )
        }
        other => return Err(format!("{other} 没有自动修复")),
    };

    if out == text {
        return Err("修复没有产生改动（文件可能已被修改）".into());
    }
    Ok(FixApplied {
        title,
        text: out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(code: &str, text: &str, needle: &str) -> String {
        let at = text.find(needle).expect("needle not found") as u32;
        apply_fix(code, text, at, at).unwrap().text
    }

    #[test]
    fn renames_case_wrong_root_attribute() {
        let text = "<Computer id=\"a\" Name=\"A\">\n  <ports>22</ports>\n</Computer>\n";
        let out = apply("HN207", text, "Name=\"A\"");
        assert!(out.contains("name=\"A\""));
        assert!(!out.contains("Name=\"A\""));
    }

    #[test]
    fn fixes_unknown_tag_to_closest() {
        let text = "<Computer id=\"a\">\n  <port>22</port>\n</Computer>\n";
        let out = apply("HN206", text, "<port>");
        assert!(out.contains("<ports>22</ports>"), "got {out}");
    }

    #[test]
    fn inserts_ports_for_crack_val() {
        let text = "<Computer id=\"a\">\n  <portsForCrack />\n</Computer>\n";
        let out = apply("HN208", text, "<portsForCrack");
        assert!(out.contains("<portsForCrack val=\"3\" />"), "got {out}");
    }

    #[test]
    fn rewrites_non_integer_ports_for_crack_val() {
        let text = "<Computer id=\"a\">\n  <portsForCrack val=\"abc\" />\n</Computer>\n";
        let out = apply("HN208", text, "abc");
        assert!(out.contains("<portsForCrack val=\"3\" />"), "got {out}");
    }

    #[test]
    fn sets_starting_mission_to_none() {
        let text = "<HacknetExtension>\n  <Name>X</Name>\n  <StartingMission>Missions/gone.xml</StartingMission>\n</HacknetExtension>\n";
        let out = apply("HN104", text, "<StartingMission>");
        assert!(out.contains("<StartingMission>NONE</StartingMission>"), "got {out}");
    }

    #[test]
    fn deletes_faction_line() {
        let text = "<HacknetExtension>\n  <Name>X</Name>\n  <Faction>Factions/gone.xml</Faction>\n</HacknetExtension>\n";
        let out = apply("HN108", text, "<Faction>");
        assert!(!out.contains("gone.xml"), "got {out}");
        assert!(out.contains("<Name>X</Name>"));
    }

    #[test]
    fn adds_mail_server_to_jmail() {
        let text = "<Computer id=\"jmail\" name=\"Mail\">\n  <ports>25</ports>\n</Computer>\n";
        let out = apply("HN211", text, "<Computer");
        assert!(out.contains("<mailServer />"), "got {out}");
    }

    #[test]
    fn deleting_unknown_root_attr_keeps_xml_valid() {
        let text = "<Computer id=\"a\" bogus=\"x\">\n  <ports>22</ports>\n</Computer>\n";
        let out = apply("HN207", text, "bogus");
        assert!(!out.contains("bogus"), "got {out}");
        assert!(!out.contains("=\"x\""), "残留了属性值：{out}");
        assert!(hnx_xml::parse(&out).errors.is_empty(), "产生了 XML 结构错误：{out}");
        assert!(out.contains("<Computer id=\"a\">"));
    }

    #[test]
    fn deleting_ignored_firewall_attr() {
        let text = "<Computer id=\"a\">\n  <firewall time=\"1\" level=\"3\" solution=\"abc\" />\n</Computer>\n";
        let out = apply("HN212", text, "time");
        assert!(!out.contains("time="), "got {out}");
        assert!(out.contains("level=\"3\""));
        assert!(hnx_xml::parse(&out).errors.is_empty(), "产生了 XML 结构错误：{out}");
    }

    #[test]
    fn fixes_misspelled_firewall_attr_instead_of_deleting() {
        // 只是把 solution 少打了一个 u：必须改名，不能整段删掉。
        let text = "<Computer id=\"a\">\n  <firewall level=\"5\" soltion=\"cipherplay\" additionalTime=\"0.1\" />\n</Computer>\n";
        let out = apply("HN212", text, "soltion");
        assert!(out.contains("solution=\"cipherplay\""), "got {out}");
        assert!(!out.contains("soltion"), "got {out}");
        assert!(out.contains("level=\"5\""));
        assert!(out.contains("additionalTime=\"0.1\""));
        assert!(hnx_xml::parse(&out).errors.is_empty(), "产生了 XML 结构错误：{out}");
    }

    #[test]
    fn bumps_firewall_level_to_solution_length() {
        let text = "<Computer id=\"a\">\n  <firewall level=\"7\" solution=\"cipherplay\" additionalTime=\"0.01\" />\n</Computer>\n";
        let out = apply("HN213", text, "level");
        assert!(out.contains("level=\"10\""), "got {out}");
        assert!(out.contains("solution=\"cipherplay\""));
    }

    #[test]
    fn inserts_firewall_level_when_missing() {
        let text = "<Computer id=\"a\">\n  <firewall solution=\"abcdef\" />\n</Computer>\n";
        let out = apply("HN213", text, "solution");
        assert!(out.contains("<firewall level=\"6\" solution=\"abcdef\" />"), "got {out}");
    }

    fn fix_xml(text: &str) -> String {
        let errs = hnx_xml::parse(text).errors;
        assert!(!errs.is_empty(), "expected xml errors for {text}");
        let (title, out) = apply_xml_fix(text, &errs[0]).expect("xml fix");
        assert!(!title.is_empty());
        out
    }

    fn fix_xml_where(text: &str, pred: impl Fn(&hnx_xml::CstError) -> bool) -> String {
        let errs = hnx_xml::parse(text).errors;
        let err = errs
            .iter()
            .find(|e| pred(e))
            .unwrap_or_else(|| panic!("no matching xml error in {text:?}: {errs:?}"));
        assert!(xml_fix_title(err, text).is_some(), "title missing for {err:?}");
        apply_xml_fix(text, err).expect("xml fix").1
    }

    #[test]
    fn fixes_missing_gt_on_closing_tag() {
        let text = "<Computer id=\"a\">\n  <ports>22</ports\n</Computer>\n";
        // 缺 `>` 的结尾标签会吞掉后面的 `>`，因此级联出的「根元素未闭合」不提供修复按钮
        let errs = hnx_xml::parse(text).errors;
        let not_closed = errs
            .iter()
            .find(|e| e.message.contains("is not closed"))
            .expect("cascade error");
        assert!(xml_fix_title(not_closed, text).is_none());
        let out = fix_xml_where(text, |e| e.message.starts_with("unterminated end tag"));
        assert!(out.contains("<ports>22</ports>"), "got {out}");
        assert!(hnx_xml::parse(&out).errors.is_empty(), "still broken: {out}");
    }

    #[test]
    fn fixes_missing_gt_on_self_closing_tag() {
        let text = "<Computer id=\"a\">\n  <ispSystem /\n</Computer>\n";
        let out = fix_xml_where(text, |e| e.message.contains("expected '>' after '/'"));
        assert!(out.contains("<ispSystem />"), "got {out}");
        assert!(hnx_xml::parse(&out).errors.is_empty(), "still broken: {out}");
    }

    #[test]
    fn fixes_missing_gt_on_opening_tag() {
        let text = "<Computer id=\"a\">\n  <link target=\"x\"\n  <ports>22</ports>\n</Computer>\n";
        let step1 = fix_xml_where(text, |e| e.message == "invalid attribute name");
        // 补上 `>` 后只剩 `</link>` 缺失这一条级联错误
        let errs = hnx_xml::parse(&step1).errors;
        assert!(
            errs.iter().all(|e| e.kind == ErrorKind::MismatchedTag),
            "unexpected cascade: {step1}"
        );
        // 第二步：开始标签补齐后，闭合标签缺失会变成可修的「补上 </link>」
        let mismatch = errs
            .iter()
            .find(|e| e.kind == ErrorKind::MismatchedTag)
            .expect("mismatched error");
        assert!(xml_fix_title(mismatch, &step1).is_some());
        let out = apply_xml_fix(&step1, mismatch).expect("xml fix").1;
        assert!(out.contains("</link>"), "got {out}");
        assert!(hnx_xml::parse(&out).errors.is_empty(), "still broken: {out}");
    }

    #[test]
    fn fixes_missing_closing_tag_before_parent_close() {
        let text = "<Computer id=\"a\">\n  <ports>22\n</Computer>\n";
        let out = fix_xml(text);
        assert!(out.contains("</ports>"), "got {out}");
        assert!(hnx_xml::parse(&out).errors.is_empty(), "still broken: {out}");
    }

    #[test]
    fn fixes_unclosed_root_at_eof() {
        let text = "<Computer id=\"a\">\n  <ports>22</ports>\n";
        let out = fix_xml(text);
        assert!(out.trim_end().ends_with("</Computer>"), "got {out}");
        assert!(hnx_xml::parse(&out).errors.is_empty(), "still broken: {out}");
    }

    #[test]
    fn deletes_stray_closing_tag() {
        let text = "<Computer id=\"a\">\n  <ports>22</ports>\n  </bogus>\n</Computer>\n";
        let out = fix_xml(text);
        assert!(!out.contains("</bogus>"), "got {out}");
        assert!(hnx_xml::parse(&out).errors.is_empty(), "still broken: {out}");
    }

    #[test]
    fn quotes_unquoted_attribute() {
        let text = "<Computer id=a>\n  <ports>22</ports>\n</Computer>\n";
        let out = fix_xml(text);
        assert!(out.contains("<Computer id=\"a\">"), "got {out}");
        assert!(hnx_xml::parse(&out).errors.is_empty(), "still broken: {out}");
    }

    #[test]
    fn removes_duplicate_attribute() {
        let text = "<Computer id=\"a\" id=\"b\">\n  <ports>22</ports>\n</Computer>\n";
        let out = fix_xml(text);
        assert!(out.contains("<Computer id=\"a\">"), "got {out}");
        assert!(hnx_xml::parse(&out).errors.is_empty(), "still broken: {out}");
    }
}
