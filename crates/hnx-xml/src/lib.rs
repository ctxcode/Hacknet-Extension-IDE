//! Lossless, error-tolerant XML concrete syntax tree with byte ranges.
//!
//! We deliberately do NOT use a validating XML parser:
//! - Hacknet extension files are frequently sloppy (unquoted values, stray text),
//!   and the editor must still produce a useful tree and precise diagnostics.
//! - We never rewrite the whole document; callers apply text edits to the
//!   original string, so comments/formatting/unknown tags survive untouched.
//! - DTDs and external entities are refused (we never expand them).

use hnx_text::TextRange;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorKind {
    InvalidTagName,
    UnexpectedEof,
    MismatchedTag,
    UnexpectedEndTag,
    MultipleRoots,
    DuplicateAttribute,
    MissingAttributeValue,
    UnterminatedAttributeValue,
    UnquotedAttributeValue,
    UnterminatedComment,
    DtdNotSupported,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CstError {
    pub kind: ErrorKind,
    pub message: String,
    pub range: TextRange,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attr {
    pub name: String,
    pub name_range: TextRange,
    /// Range of the value *without* quotes.
    pub value_range: Option<TextRange>,
    pub quote: Option<u8>,
}

impl Attr {
    pub fn raw_value<'a>(&self, src: &'a str) -> &'a str {
        match self.value_range {
            Some(r) => slice(src, r),
            None => "",
        }
    }

    pub fn value(&self, src: &str) -> String {
        unescape(self.raw_value(src))
    }
}

#[derive(Debug, Clone)]
pub struct Element {
    pub id: usize,
    pub parent: Option<usize>,
    pub name: String,
    pub name_range: TextRange,
    pub attrs: Vec<Attr>,
    pub children: Vec<usize>,
    /// Offset of the opening `<`.
    pub start: u32,
    /// Offset right after the opening tag's `>`.
    pub open_end: u32,
    /// Offset of the closing `</` when the element was closed explicitly.
    pub close_start: Option<u32>,
    /// Offset right after the closing `>` (or after `/>` for self-closing tags).
    pub end: u32,
    pub self_closing: bool,
}

impl Element {
    pub fn attr(&self, name: &str) -> Option<&Attr> {
        self.attrs.iter().find(|a| a.name == name)
    }

    pub fn attr_raw<'a>(&self, name: &str, src: &'a str) -> Option<&'a str> {
        self.attr(name).map(|a| a.raw_value(src))
    }

    pub fn attr_value(&self, name: &str, src: &str) -> Option<String> {
        self.attr(name).map(|a| a.value(src))
    }

    pub fn has_attr(&self, name: &str) -> bool {
        self.attr(name).is_some()
    }

    /// Raw inner content between the start tag and closing tag.
    pub fn inner<'a>(&self, src: &'a str) -> &'a str {
        if self.self_closing {
            return "";
        }
        let end = self.close_start.unwrap_or(self.end).min(src.len() as u32);
        let start = self.open_end.min(end);
        slice(src, TextRange::new(start, end))
    }

    /// Trimmed, entity-decoded text content. Only meaningful for leaf elements.
    pub fn text(&self, src: &str) -> String {
        unescape(self.inner(src).trim())
    }

    pub fn full_range(&self) -> TextRange {
        TextRange::new(self.start, self.end)
    }

    pub fn inner_range(&self) -> TextRange {
        let end = self.close_start.unwrap_or(self.end);
        TextRange::new(self.open_end.min(end), end)
    }

    /// Byte offset of the value of attribute `name` (without quotes), useful for
    /// placing diagnostics / form edits precisely inside the value.
    pub fn attr_value_range(&self, name: &str) -> Option<TextRange> {
        self.attr(name).and_then(|a| a.value_range)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Cst {
    pub elements: Vec<Element>,
    pub root: Option<usize>,
    pub errors: Vec<CstError>,
    pub declaration: Option<TextRange>,
}

impl Cst {
    pub fn element(&self, id: usize) -> &Element {
        &self.elements[id]
    }

    pub fn root_element(&self) -> Option<&Element> {
        self.root.map(|id| &self.elements[id])
    }

    pub fn elements_named(&self, name: &str) -> Vec<&Element> {
        self.elements.iter().filter(|e| e.name == name).collect()
    }

    pub fn children_named(&self, parent: usize, name: &str) -> Vec<&Element> {
        self.elements[parent]
            .children
            .iter()
            .map(|&id| &self.elements[id])
            .filter(|e| e.name == name)
            .collect()
    }

    /// All descendant element ids in document order (excluding `id` itself).
    pub fn descendants(&self, id: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut stack: Vec<usize> = self.elements[id].children.iter().rev().copied().collect();
        while let Some(current) = stack.pop() {
            out.push(current);
            stack.extend(self.elements[current].children.iter().rev().copied());
        }
        out
    }

    /// Visit every element in document order, returning those matching `pred`.
    pub fn filter_elements<F: Fn(&Element) -> bool>(&self, pred: F) -> Vec<&Element> {
        self.elements.iter().filter(|e| pred(e)).collect()
    }
}

/// Parse `src` into a CST. Never panics and never returns an error: problems are
/// recorded in `Cst::errors` with byte ranges so diagnostics can show them.
pub fn parse(src: &str) -> Cst {
    Parser::new(src).run()
}

pub fn slice(src: &str, range: TextRange) -> &str {
    let start = (range.start as usize).min(src.len());
    let end = (range.end as usize).min(src.len());
    if start >= end || !src.is_char_boundary(start) || !src.is_char_boundary(end) {
        return "";
    }
    &src[start..end]
}

fn is_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n')
}

fn is_name_end(b: u8) -> bool {
    is_ws(b) || matches!(b, b'/' | b'>' | b'<' | b'=' | b'!' | b'?')
}

struct Parser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    elements: Vec<Element>,
    stack: Vec<usize>,
    root: Option<usize>,
    errors: Vec<CstError>,
    declaration: Option<TextRange>,
}

impl<'a> Parser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
            elements: Vec::new(),
            stack: Vec::new(),
            root: None,
            errors: Vec::new(),
            declaration: None,
        }
    }

    fn error(&mut self, kind: ErrorKind, message: impl Into<String>, start: usize, end: usize) {
        self.errors.push(CstError {
            kind,
            message: message.into(),
            range: TextRange::new(start as u32, end as u32),
        });
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && is_ws(self.bytes[self.pos]) {
            self.pos += 1;
        }
    }

    fn starts_with(&self, pat: &str) -> bool {
        self.src[self.pos..].starts_with(pat)
    }

    fn find_from(&self, from: usize, needle: &str) -> Option<usize> {
        self.src[from..].find(needle).map(|i| from + i)
    }

    fn run(mut self) -> Cst {
        let len = self.bytes.len();
        while self.pos < len {
            let Some(rel) = self.src[self.pos..].find('<') else {
                break;
            };
            self.pos += rel;
            if self.pos >= len {
                break;
            }
            if self.starts_with("<!--") {
                self.handle_comment();
            } else if self.starts_with("<![CDATA[") {
                match self.find_from(self.pos + 9, "]]>") {
                    Some(end) => self.pos = end + 3,
                    None => {
                        self.error(
                            ErrorKind::UnexpectedEof,
                            "unterminated CDATA section",
                            self.pos,
                            len,
                        );
                        self.pos = len;
                    }
                }
            } else if self.starts_with("<?") {
                self.handle_pi();
            } else if self.starts_with("<!") {
                self.handle_doctype();
            } else if self.starts_with("</") {
                self.handle_end_tag();
            } else {
                self.handle_start_tag();
            }
        }
        // Any element still open at EOF was never closed.
        let leftover: Vec<usize> = self.stack.drain(..).collect();
        for id in leftover {
            let (start, name) = {
                let e = &self.elements[id];
                (e.start, e.name.clone())
            };
            self.error(
                ErrorKind::UnexpectedEof,
                format!("element <{name}> is not closed"),
                start as usize,
                len,
            );
            self.elements[id].close_start = None;
            self.elements[id].end = len as u32;
        }
        let mut cst = Cst {
            elements: self.elements,
            root: self.root,
            errors: self.errors,
            declaration: self.declaration,
        };
        // Keep errors deterministic: sort by position, stable for equal offsets.
        cst.errors.sort_by_key(|e| (e.range.start, e.range.end));
        cst
    }

    fn handle_comment(&mut self) {
        let start = self.pos;
        match self.find_from(self.pos + 4, "-->") {
            Some(end) => self.pos = end + 3,
            None => {
                self.error(
                    ErrorKind::UnterminatedComment,
                    "unterminated comment",
                    start,
                    self.bytes.len(),
                );
                self.pos = self.bytes.len();
            }
        }
    }

    fn handle_pi(&mut self) {
        let start = self.pos;
        match self.find_from(self.pos + 2, "?>") {
            Some(end) => {
                if self.src[start..].starts_with("<?xml") {
                    self.declaration = Some(TextRange::new(start as u32, (end + 2) as u32));
                }
                self.pos = end + 2;
            }
            None => {
                self.error(
                    ErrorKind::UnexpectedEof,
                    "unterminated processing instruction",
                    start,
                    self.bytes.len(),
                );
                self.pos = self.bytes.len();
            }
        }
    }

    fn handle_doctype(&mut self) {
        let start = self.pos;
        self.error(
            ErrorKind::DtdNotSupported,
            "DTD/DOCTYPE is not supported by Hacknet's XmlReader usage and is ignored",
            start,
            start + 2,
        );
        // Skip to the matching '>' (good enough for diagnostics; we never expand).
        let mut depth = 0i32;
        while self.pos < self.bytes.len() {
            match self.bytes[self.pos] {
                b'[' => depth += 1,
                b']' => depth -= 1,
                b'>' if depth <= 0 => {
                    self.pos += 1;
                    return;
                }
                _ => {}
            }
            self.pos += 1;
        }
    }

    fn handle_start_tag(&mut self) {
        let start = self.pos;
        let len = self.bytes.len();
        self.pos += 1; // '<'
        let name_start = self.pos;
        while self.pos < len && !is_name_end(self.bytes[self.pos]) {
            self.pos += 1;
        }
        let name_end = self.pos;
        let name = self.src[name_start..name_end].to_string();
        if name.is_empty() {
            self.error(ErrorKind::InvalidTagName, "empty tag name", start, len.min(start + 1));
            self.pos = (start + 1).max(self.pos);
            return;
        }

        let mut attrs: Vec<Attr> = Vec::new();
        let mut self_closing = false;
        let mut tag_closed = true;
        loop {
            self.skip_ws();
            if self.pos >= len {
                self.error(
                    ErrorKind::UnexpectedEof,
                    format!("unterminated start tag <{name}>"),
                    start,
                    len,
                );
                tag_closed = false;
                break;
            }
            match self.bytes[self.pos] {
                b'>' => {
                    self.pos += 1;
                    break;
                }
                b'/' => {
                    let slash_pos = self.pos;
                    self.pos += 1;
                    self.skip_ws();
                    if self.pos < len && self.bytes[self.pos] == b'>' {
                        self.pos += 1;
                        self_closing = true;
                        break;
                    }
                    self.error(
                        ErrorKind::InvalidTagName,
                        "expected '>' after '/' in start tag",
                        slash_pos,
                        self.pos.min(len),
                    );
                }
                _ => {
                    let attr_name_start = self.pos;
                    while self.pos < len
                        && !is_name_end(self.bytes[self.pos]) && self.bytes[self.pos] != b'='
                    {
                        self.pos += 1;
                    }
                    let attr_name_end = self.pos;
                    let attr_name = self.src[attr_name_start..attr_name_end].to_string();
                    if attr_name.is_empty() {
                        self.error(
                            ErrorKind::InvalidTagName,
                            "invalid attribute name",
                            attr_name_start,
                            self.pos.min(len),
                        );
                        self.pos = (self.pos + 1).min(len);
                        continue;
                    }
                    self.skip_ws();
                    let mut value_range = None;
                    let mut quote = None;
                    if self.pos < len && self.bytes[self.pos] == b'=' {
                        self.pos += 1;
                        self.skip_ws();
                        if self.pos < len && (self.bytes[self.pos] == b'"' || self.bytes[self.pos] == b'\'') {
                            let q = self.bytes[self.pos];
                            let q_pos = self.pos;
                            self.pos += 1;
                            let v_start = self.pos;
                            while self.pos < len && self.bytes[self.pos] != q {
                                self.pos += 1;
                            }
                            let v_end = self.pos;
                            if self.pos < len {
                                self.pos += 1;
                            } else {
                                self.error(
                                    ErrorKind::UnterminatedAttributeValue,
                                    format!("unterminated value for attribute `{attr_name}`"),
                                    q_pos,
                                    len,
                                );
                            }
                            value_range = Some(TextRange::new(v_start as u32, v_end as u32));
                            quote = Some(q);
                        } else {
                            let v_start = self.pos;
                            while self.pos < len
                                && !is_ws(self.bytes[self.pos])
                                && self.bytes[self.pos] != b'>'
                            {
                                self.pos += 1;
                            }
                            let v_end = self.pos;
                            self.error(
                                ErrorKind::UnquotedAttributeValue,
                                format!("attribute `{attr_name}` value must be quoted"),
                                v_start,
                                v_end,
                            );
                            value_range = Some(TextRange::new(v_start as u32, v_end as u32));
                        }
                    } else {
                        self.error(
                            ErrorKind::MissingAttributeValue,
                            format!("attribute `{attr_name}` has no value"),
                            attr_name_start,
                            attr_name_end,
                        );
                    }
                    if attrs.iter().any(|a| a.name == attr_name) {
                        self.error(
                            ErrorKind::DuplicateAttribute,
                            format!("duplicate attribute `{attr_name}`"),
                            attr_name_start,
                            attr_name_end,
                        );
                    } else {
                        attrs.push(Attr {
                            name: attr_name,
                            name_range: TextRange::new(
                                attr_name_start as u32,
                                attr_name_end as u32,
                            ),
                            value_range,
                            quote,
                        });
                    }
                }
            }
        }

        let after_tag = self.pos;
        let parent = self.stack.last().copied();
        let id = self.elements.len();
        let elem = Element {
            id,
            parent,
            name,
            name_range: TextRange::new(name_start as u32, name_end as u32),
            attrs,
            children: Vec::new(),
            start: start as u32,
            open_end: after_tag as u32,
            close_start: None,
            end: after_tag as u32,
            self_closing,
        };
        self.elements.push(elem);
        match parent {
            Some(p) => self.elements[p].children.push(id),
            None => {
                if self.root.is_none() {
                    self.root = Some(id);
                } else {
                    self.error(
                        ErrorKind::MultipleRoots,
                        "multiple root elements",
                        start,
                        after_tag,
                    );
                }
            }
        }
        if !self_closing && tag_closed {
            self.stack.push(id);
        }
    }

    fn handle_end_tag(&mut self) {
        let len = self.bytes.len();
        let start = self.pos;
        self.pos += 2;
        self.skip_ws();
        let name_start = self.pos;
        while self.pos < len && !is_name_end(self.bytes[self.pos]) {
            self.pos += 1;
        }
        let name_end = self.pos;
        let name = self.src[name_start..name_end].to_string();
        self.skip_ws();
        if self.pos < len && self.bytes[self.pos] == b'>' {
            self.pos += 1;
        } else {
            self.error(
                ErrorKind::UnexpectedEof,
                format!("unterminated end tag </{name}>"),
                start,
                len.min(self.pos.max(start + 2)),
            );
            while self.pos < len && self.bytes[self.pos] != b'>' {
                self.pos += 1;
            }
            if self.pos < len {
                self.pos += 1;
            }
        }
        if name.is_empty() {
            self.error(ErrorKind::InvalidTagName, "empty end tag name", start, self.pos);
            return;
        }
        let close_end = self.pos;
        if let Some(idx) = self.stack.iter().rposition(|&id| self.elements[id].name == name) {
            if idx + 1 != self.stack.len() {
                let top = self.elements[*self.stack.last().unwrap()].name.clone();
                for &implicit in &self.stack[idx + 1..] {
                    self.elements[implicit].close_start = None;
                    self.elements[implicit].end = start as u32;
                }
                self.error(
                    ErrorKind::MismatchedTag,
                    format!("closing </{name}> while <{top}> is still open"),
                    start,
                    close_end,
                );
            }
            let id = self.stack[idx];
            self.elements[id].close_start = Some(start as u32);
            self.elements[id].end = close_end as u32;
            self.stack.truncate(idx);
        } else {
            self.error(
                ErrorKind::UnexpectedEndTag,
                format!("end tag </{name}> has no matching start tag"),
                start,
                close_end,
            );
        }
    }
}

/// Decode the five predefined XML entities plus numeric character references.
pub fn unescape(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(idx) = rest.find('&') {
        out.push_str(&rest[..idx]);
        rest = &rest[idx..];
        if let Some(end) = rest.find(';') {
            let entity = &rest[1..end];
            let decoded: Option<String> = match entity {
                "amp" => Some("&".into()),
                "lt" => Some("<".into()),
                "gt" => Some(">".into()),
                "quot" => Some("\"".into()),
                "apos" => Some("'".into()),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                        .map(|c| c.to_string())
                }
                _ if entity.starts_with('#') => entity[1..]
                    .parse::<u32>()
                    .ok()
                    .and_then(char::from_u32)
                    .map(|c| c.to_string()),
                _ => None,
            };
            match decoded {
                Some(text) => {
                    out.push_str(&text);
                    rest = &rest[end + 1..];
                }
                None => {
                    out.push('&');
                    rest = &rest[1..];
                }
            }
        } else {
            out.push_str(rest);
            rest = "";
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nested_and_self_closing_elements() {
        let src = r#"<?xml version="1.0"?>
<!-- comment -->
<Computer id="playerComp" type="empty">
  <ports>21, 22</ports>
  <ispSystem />
  <link target="jmail"></link>
</Computer>"#;
        let cst = parse(src);
        assert!(cst.errors.is_empty(), "errors: {:?}", cst.errors);
        let root = cst.root_element().unwrap();
        assert_eq!(root.name, "Computer");
        assert_eq!(root.attr_value("id", src).as_deref(), Some("playerComp"));
        assert_eq!(cst.children_named(root.id, "ports").len(), 1);
        let ports = cst.children_named(root.id, "ports")[0];
        assert_eq!(ports.text(src), "21, 22");
        let isp = cst.children_named(root.id, "ispSystem")[0];
        assert!(isp.self_closing);
        let link = cst.children_named(root.id, "link")[0];
        assert_eq!(link.attr_value("target", src).as_deref(), Some("jmail"));
        assert!(link.close_start.is_some());
        // spans point at exact attribute values
        let id_attr = root.attr("id").unwrap();
        assert_eq!(&src[id_attr.value_range.unwrap().start as usize..id_attr.value_range.unwrap().end as usize], "playerComp");
    }

    #[test]
    fn reports_mismatched_and_unclosed_tags_without_panicking() {
        let src = "<a><b></a></c>";
        let cst = parse(src);
        assert!(cst.errors.iter().any(|e| e.kind == ErrorKind::MismatchedTag));
        assert!(cst.errors.iter().any(|e| e.kind == ErrorKind::UnexpectedEndTag));
        assert_eq!(cst.root_element().unwrap().name, "a");

        let truncated = "<a attr=\"x";
        let cst = parse(truncated);
        assert!(!cst.errors.is_empty());
        assert!(cst.root.is_some());
    }

    #[test]
    fn entities_are_decoded() {
        let src = r#"<a name="x &amp; y">1 &lt; 2 &#x4E2D;</a>"#;
        let cst = parse(src);
        let root = cst.root_element().unwrap();
        assert_eq!(root.attr_value("name", src).as_deref(), Some("x & y"));
        assert_eq!(root.text(src), "1 < 2 中");
    }

    #[test]
    fn doctype_is_rejected_as_diagnostic() {
        let cst = parse("<!DOCTYPE foo [<!ENTITY x \"y\">]><a/>");
        assert!(cst.errors.iter().any(|e| e.kind == ErrorKind::DtdNotSupported));
        assert_eq!(cst.root_element().unwrap().name, "a");
    }

    #[test]
    fn duplicate_attributes_are_reported() {
        let cst = parse(r#"<a x="1" x="2"/>"#);
        assert!(cst.errors.iter().any(|e| e.kind == ErrorKind::DuplicateAttribute));
        // first value wins, mirroring a simple reader
        assert_eq!(cst.root_element().unwrap().attr_value("x", r#"<a x="1" x="2"/>"#).as_deref(), Some("1"));
    }
}
