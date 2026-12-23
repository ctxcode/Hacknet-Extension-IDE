//! 拓扑图直接编辑：在节点 XML 里增删 `<link target="..." />` / `<dlink ... />`。

use crate::{FileEdit, WsError, Workspace};

impl Workspace {
    /// 在节点文件 `doc_rel` 里添加或删除一条 link / dlink，写回磁盘并返回新全文。
    /// `kind` 只能是 `link` 或 `dlink`；`target` 是目标节点的 idName（写入 target 属性）。
    pub fn link_edit(
        &self,
        doc_rel: &str,
        target: &str,
        kind: &str,
        add: bool,
    ) -> Result<FileEdit, WsError> {
        self.ensure_writable()?;
        if !matches!(kind, "link" | "dlink") {
            return Err(WsError::InvalidPath(format!("不支持的连接类型：{kind}")));
        }
        let target = target.trim();
        if target.is_empty() {
            return Err(WsError::InvalidPath("目标节点不能为空".into()));
        }
        let text = self.read_file(doc_rel)?;
        let cst = hnx_xml::parse(&text);
        let root = cst
            .root_element()
            .filter(|e| e.name.eq_ignore_ascii_case("Computer"))
            .ok_or_else(|| WsError::InvalidPath("不是节点文件（根标签须为 Computer）".into()))?;

        let out = if add {
            let exists = root.children.iter().any(|&cid| {
                let c = &cst.elements[cid];
                c.name == kind
                    && c.attr_value("target", &text)
                        .map(|v| v.trim().eq_ignore_ascii_case(target))
                        .unwrap_or(false)
            });
            if exists {
                text.clone()
            } else if root.self_closing {
                let before = &text[..root.open_end as usize];
                let lt = before
                    .rfind('/')
                    .ok_or_else(|| WsError::InvalidPath("无法解析自闭合 Computer 标签".into()))?;
                format!(
                    "{}>\n  <{kind} target=\"{target}\" />\n</Computer>{}",
                    &text[..lt],
                    &text[root.open_end as usize..]
                )
            } else {
                let close = root.close_start.unwrap_or(root.end.saturating_sub(2));
                let before = &text[..close as usize];
                let line_start = before.rfind('\n').map(|i| i + 1).unwrap_or(0);
                let lead = &text[line_start..close as usize];
                let indent = if lead.trim().is_empty() { lead } else { "  " };
                format!(
                    "{}  {}<{kind} target=\"{target}\" />\n{}",
                    &text[..line_start],
                    indent,
                    &text[line_start..]
                )
            }
        } else {
            let mut ranges: Vec<(u32, u32)> = Vec::new();
            for &cid in &root.children {
                let c = &cst.elements[cid];
                if c.name != kind {
                    continue;
                }
                let matches = c
                    .attr_value("target", &text)
                    .map(|v| v.trim().eq_ignore_ascii_case(target))
                    .unwrap_or(false);
                if !matches {
                    continue;
                }
                let mut s = c.start;
                let mut e = c.end;
                let line_start = text[..s as usize].rfind('\n').map(|i| i + 1).unwrap_or(0);
                if text[line_start..s as usize].trim().is_empty() {
                    s = line_start as u32;
                    if text[e as usize..].starts_with("\r\n") {
                        e += 2;
                    } else if text[e as usize..].starts_with('\n') {
                        e += 1;
                    }
                }
                ranges.push((s, e));
            }
            if ranges.is_empty() {
                return Ok(FileEdit {
                    file: doc_rel.to_string(),
                    text,
                });
            }
            ranges.sort_by(|a, b| b.0.cmp(&a.0));
            let mut out = text.clone();
            for (s, e) in ranges {
                out.replace_range(s as usize..e as usize, "");
            }
            out
        };

        if out != text {
            self.write_file(doc_rel, &out)?;
        }
        Ok(FileEdit {
            file: doc_rel.to_string(),
            text: out,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, Workspace) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("Nodes")).unwrap();
        std::fs::write(
            root.join("Nodes/A.xml"),
            r#"<Computer id="nodeA">
  <ports>22</ports>
  <link target="nodeB" />
</Computer>
"#,
        )
        .unwrap();
        std::fs::write(
            root.join("Nodes/B.xml"),
            r#"<Computer id="nodeB" />"#,
        )
        .unwrap();
        let ws = Workspace::open(root)
            .unwrap()
            .with_trust(hnx_git::TrustLevel::Trusted);
        (dir, ws)
    }

    #[test]
    fn add_and_remove_dlink() {
        let (dir, ws) = setup();
        let edit = ws.link_edit("Nodes/A.xml", "nodeC", "dlink", true).unwrap();
        assert!(edit.text.contains("<dlink target=\"nodeC\" />"));
        // 重复添加不产生第二条
        let again = ws.link_edit("Nodes/A.xml", "nodeC", "dlink", true).unwrap();
        assert_eq!(again.text.matches("dlink target=\"nodeC\"").count(), 1);
        let removed = ws.link_edit("Nodes/A.xml", "nodeC", "dlink", false).unwrap();
        assert!(!removed.text.contains("dlink"));
        assert!(removed.text.contains("<link target=\"nodeB\" />"));
        let _ = dir;
    }

    #[test]
    fn expand_self_closing_computer() {
        let (_dir, ws) = setup();
        let edit = ws.link_edit("Nodes/B.xml", "nodeA", "link", true).unwrap();
        assert!(edit.text.contains(">\n  <link target=\"nodeA\" />\n</Computer>"));
    }
}
