//! XML 格式化（美化）：统一缩进与属性间距。
//!
//! 只做机械排版：不增删元素、不改属性值、不丢注释 / CDATA / 处理指令；
//! 文本内容（如邮件正文）的换行保留。XML 有结构错误时直接拒绝，避免把坏文件改得更乱。

#[derive(Debug, Clone)]
enum Tok {
    Decl(String),
    Comment(String),
    CData(String),
    Doctype(String),
    Open {
        /// 规范化后的开始标签文本（`<name a="1" />`）。
        tag: String,
        name: String,
        self_closing: bool,
    },
    Close {
        name: String,
    },
    Text(String),
}

fn is_name_end(b: u8) -> bool {
    b.is_ascii_whitespace() || matches!(b, b'/' | b'>' | b'<' | b'=' | b'!' | b'?')
}

fn tokenize(src: &str) -> Result<Vec<Tok>, String> {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut toks = Vec::new();
    let mut pos = 0usize;
    let mut text_start = 0usize;
    while pos < len {
        let Some(rel) = src[pos..].find('<') else {
            break;
        };
        pos += rel;
        if pos > text_start {
            toks.push(Tok::Text(src[text_start..pos].to_string()));
        }
        if src[pos..].starts_with("<!--") {
            let end = src[pos + 4..]
                .find("-->")
                .ok_or("未闭合的注释")?
                + pos
                + 4
                + 3;
            toks.push(Tok::Comment(src[pos..end].to_string()));
            pos = end;
        } else if src[pos..].starts_with("<![CDATA[") {
            let end = src[pos + 9..]
                .find("]]>")
                .ok_or("未闭合的 CDATA")?
                + pos
                + 9
                + 3;
            toks.push(Tok::CData(src[pos..end].to_string()));
            pos = end;
        } else if src[pos..].starts_with("<?") {
            let end = src[pos + 2..]
                .find("?>")
                .ok_or("未闭合的处理指令")?
                + pos
                + 2
                + 2;
            toks.push(Tok::Decl(src[pos..end].to_string()));
            pos = end;
        } else if src[pos..].starts_with("<!") {
            let end = src[pos + 2..]
                .find('>')
                .ok_or("未闭合的 DOCTYPE")?
                + pos
                + 2
                + 1;
            toks.push(Tok::Doctype(src[pos..end].to_string()));
            pos = end;
        } else if src[pos..].starts_with("</") {
            let mut i = pos + 2;
            while i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            let ns = i;
            while i < len && !is_name_end(bytes[i]) {
                i += 1;
            }
            let name = src[ns..i].to_string();
            if name.is_empty() {
                return Err("结束标签名为空".into());
            }
            let end = src[i..].find('>').ok_or("未闭合的结束标签")? + i + 1;
            toks.push(Tok::Close { name });
            pos = end;
        } else {
            // 开始标签 / 自闭合标签：重新拼接属性，属性值原样保留
            let mut i = pos + 1;
            let ns = i;
            while i < len && !is_name_end(bytes[i]) {
                i += 1;
            }
            let name = src[ns..i].to_string();
            if name.is_empty() {
                return Err("标签名为空".into());
            }
            let mut attrs: Vec<String> = Vec::new();
            let mut self_closing = false;
            loop {
                while i < len && bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                if i >= len {
                    return Err("开始标签未闭合".into());
                }
                if bytes[i] == b'>' {
                    i += 1;
                    break;
                }
                if bytes[i] == b'/' {
                    i += 1;
                    while i < len && bytes[i].is_ascii_whitespace() {
                        i += 1;
                    }
                    if i < len && bytes[i] == b'>' {
                        i += 1;
                        self_closing = true;
                        break;
                    }
                    return Err("自闭合标签缺少 '>'".into());
                }
                let an = i;
                while i < len && !is_name_end(bytes[i]) && bytes[i] != b'=' {
                    i += 1;
                }
                let attr_name = src[an..i].to_string();
                if attr_name.is_empty() {
                    return Err("属性名为空".into());
                }
                while i < len && bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                if i < len && bytes[i] == b'=' {
                    i += 1;
                    while i < len && bytes[i].is_ascii_whitespace() {
                        i += 1;
                    }
                    if i < len && (bytes[i] == b'"' || bytes[i] == b'\'') {
                        let q = bytes[i];
                        let vs = i;
                        i += 1;
                        while i < len && bytes[i] != q {
                            i += 1;
                        }
                        if i >= len {
                            return Err("属性值未闭合".into());
                        }
                        i += 1;
                        attrs.push(format!("{attr_name}={}", &src[vs..i]));
                    } else {
                        let vs = i;
                        while i < len
                            && !bytes[i].is_ascii_whitespace()
                            && bytes[i] != b'>'
                        {
                            i += 1;
                        }
                        attrs.push(format!("{attr_name}={}", &src[vs..i]));
                    }
                } else {
                    attrs.push(attr_name);
                }
            }
            let mut tag = String::from("<");
            tag.push_str(&name);
            for a in &attrs {
                tag.push(' ');
                tag.push_str(a);
            }
            if self_closing {
                tag.push_str(" />");
            } else {
                tag.push('>');
            }
            toks.push(Tok::Open {
                tag,
                name,
                self_closing,
            });
            pos = i;
        }
        text_start = pos;
    }
    if text_start < len {
        toks.push(Tok::Text(src[text_start..].to_string()));
    }
    Ok(toks)
}

fn matching_close(toks: &[Tok], open_idx: usize, name: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (i, t) in toks.iter().enumerate().skip(open_idx + 1) {
        match t {
            Tok::Open {
                name: n,
                self_closing: false,
                ..
            } if n == name => depth += 1,
            Tok::Close { name: n } if n == name => {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

fn only_text_between(toks: &[Tok], from: usize, to: usize) -> bool {
    toks[from..to].iter().all(|t| matches!(t, Tok::Text(_)))
}

fn emit_leaf(out: &mut Vec<String>, pad: &str, open_tag: &str, name: &str, inner: &str) {
    if inner.trim().is_empty() {
        out.push(format!("{pad}{open_tag}</{name}>"));
        return;
    }
    if !inner.contains('\n') {
        let trimmed = inner
            .trim_matches(|c: char| c == ' ' || c == '\t' || c == '\r' || c == '\n');
        out.push(format!("{pad}{open_tag}{trimmed}</{name}>"));
        return;
    }
    // 多行文本（如邮件正文）：保留换行，逐行去首尾空白并重新缩进
    out.push(format!("{pad}{open_tag}"));
    let inner_pad = format!("{pad}  ");
    for line in inner.lines() {
        let t = line.trim();
        if t.is_empty() {
            out.push(String::new());
        } else {
            out.push(format!("{inner_pad}{t}"));
        }
    }
    out.push(format!("{pad}</{name}>"));
}

fn format_block(
    toks: &[Tok],
    idx: &mut usize,
    depth: usize,
    out: &mut Vec<String>,
    expected_close: Option<&str>,
) -> Result<(), String> {
    let pad = "  ".repeat(depth);
    while *idx < toks.len() {
        match &toks[*idx] {
            Tok::Close { name } => {
                if let Some(exp) = expected_close {
                    if name != exp {
                        return Err(format!("闭合标签不匹配：</{name}>（应为 </{exp}>）"));
                    }
                    // 闭合标签与开始标签同级（子块的 depth 比元素本身深一层）
                    let close_pad = "  ".repeat(depth.saturating_sub(1));
                    out.push(format!("{close_pad}</{name}>"));
                    *idx += 1;
                    return Ok(());
                }
                return Err("出现多余的闭合标签".into());
            }
            Tok::Open {
                tag,
                name,
                self_closing,
            } => {
                if *self_closing {
                    out.push(format!("{pad}{tag}"));
                    *idx += 1;
                    continue;
                }
                if let Some(close_idx) = matching_close(toks, *idx, name) {
                    if only_text_between(toks, *idx + 1, close_idx) {
                        let mut inner = String::new();
                        for t in &toks[*idx + 1..close_idx] {
                            if let Tok::Text(s) = t {
                                inner.push_str(s);
                            }
                        }
                        *idx = close_idx + 1;
                        emit_leaf(out, &pad, tag, name, &inner);
                        continue;
                    }
                }
                out.push(format!("{pad}{tag}"));
                *idx += 1;
                format_block(toks, idx, depth + 1, out, Some(name))?;
            }
            Tok::Text(s) => {
                for line in s.lines() {
                    let t = line.trim();
                    if !t.is_empty() {
                        out.push(format!("{pad}{t}"));
                    }
                }
                *idx += 1;
            }
            Tok::Comment(raw) | Tok::CData(raw) | Tok::Decl(raw) | Tok::Doctype(raw) => {
                out.push(format!("{pad}{raw}"));
                *idx += 1;
            }
        }
    }
    if let Some(exp) = expected_close {
        return Err(format!("缺少闭合标签 </{exp}>"));
    }
    Ok(())
}

/// 格式化 XML 文本，返回排版后的全文。结构有错误时返回 `Err`。
pub fn format_xml(text: &str) -> Result<String, String> {
    let cst = hnx_xml::parse(text);
    if !cst.errors.is_empty() {
        return Err(format!(
            "XML 有 {} 处结构错误，请先修复再格式化",
            cst.errors.len()
        ));
    }
    let toks = tokenize(text)?;
    let mut out: Vec<String> = Vec::new();
    let mut idx = 0usize;
    format_block(&toks, &mut idx, 0, &mut out, None)?;
    while out.last().map(|l| l.trim().is_empty()).unwrap_or(false) {
        out.pop();
    }
    let mut result = out.join("\n");
    if !result.is_empty() {
        result.push('\n');
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_messy_node() {
        let messy = "<Computer id=\"a\"  Name=\"B\">\n<ports>22, 80</ports>\n<ispSystem />\n<!-- 注释 -->\n</Computer>";
        let out = format_xml(messy).unwrap();
        assert_eq!(
            out,
            "<Computer id=\"a\" Name=\"B\">\n  <ports>22, 80</ports>\n  <ispSystem />\n  <!-- 注释 -->\n</Computer>\n"
        );
    }

    #[test]
    fn keeps_declaration_and_multiline_text() {
        let src = "<?xml version=\"1.0\"?><mission id=\"m1\"><email><sender>Boss</sender><body>第一行\n第二行</body></email></mission>";
        let out = format_xml(src).unwrap();
        assert_eq!(
            out,
            "<?xml version=\"1.0\"?>\n<mission id=\"m1\">\n  <email>\n    <sender>Boss</sender>\n    <body>\n      第一行\n      第二行\n    </body>\n  </email>\n</mission>\n"
        );
    }

    #[test]
    fn preserves_quoted_angle_brackets_and_cdata() {
        let src = "<a title=\"1 &gt; 0\" ><b><![CDATA[<raw> & stuff]]></b></a>";
        let out = format_xml(src).unwrap();
        assert!(out.contains("<a title=\"1 &gt; 0\">"), "got {out}");
        assert!(out.contains("<![CDATA[<raw> & stuff]]>"), "got {out}");
    }

    #[test]
    fn rejects_broken_xml() {
        assert!(format_xml("<a><b></a>").is_err());
        assert!(format_xml("<a><b></b>").is_err());
    }

    #[test]
    fn formatting_is_idempotent() {
        let src = "<Computer id=\"a\">\n<ports>22</ports>\n<firewall level=\"3\" solution=\"abc\" /></Computer>\n";
        let once = format_xml(src).unwrap();
        let twice = format_xml(&once).unwrap();
        assert_eq!(once, twice);
    }

    #[test]
    fn keeps_entities_and_unicode_text() {
        let src = "<body>&lt;你好&gt; &amp; 世界</body>";
        let out = format_xml(src).unwrap();
        assert_eq!(out, "<body>&lt;你好&gt; &amp; 世界</body>\n");
    }
}
