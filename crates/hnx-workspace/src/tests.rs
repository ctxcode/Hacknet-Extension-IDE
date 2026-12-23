use super::*;
use std::collections::BTreeMap;

fn template_dir() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("DemoExt");
    Workspace::create(&target, Some("Demo Extension"), false).unwrap();
    dir
}

fn ws_for(dir: &tempfile::TempDir) -> Workspace {
    Workspace::open(dir.path().join("DemoExt"))
        .unwrap()
        .with_trust(TrustLevel::Trusted)
}

fn cursor_at(text: &str, needle: &str, inside: bool) -> u32 {
    let mut byte = text.find(needle).expect("needle");
    if inside {
        byte += needle.len();
    }
    byte_to_utf16(text, byte as u32).unwrap()
}

#[test]
fn create_open_tree_and_analysis() {
    let dir = template_dir();
    let ws = ws_for(&dir);
    assert!(ws.info().is_extension);
    assert_eq!(ws.info().extension_name.as_deref(), Some("Demo Extension"));
    let tree = ws.tree().unwrap();
    assert!(tree.children.iter().any(|c| c.name == "ExtensionInfo.xml" && c.kind == "extension_info"));
    let nodes = tree.children.iter().find(|c| c.name == "Nodes").unwrap();
    assert!(nodes.children.iter().any(|c| c.name == "PlayerComp.xml" && c.kind == "node"));

    let snap = ws.analyze_with(None, &BTreeMap::new());
    assert_eq!(snap.diag.summary.errors, 0, "fresh template must be clean: {:?}", snap.diag.diagnostics);
    assert!(snap.diag.summary.warnings <= 2, "template warnings: {:?}", snap.diag.diagnostics);
    assert!(snap.topo.nodes.len() >= 3);
    assert!(!snap.missions.is_empty());
    assert!(snap.timeline.is_some());
}

#[test]
fn path_traversal_is_rejected() {
    let dir = template_dir();
    let ws = ws_for(&dir);
    assert!(matches!(ws.read_file("../ExtensionInfo.xml"), Err(WsError::PathEscape(_))));
    assert!(matches!(ws.read_file("/etc/passwd"), Err(WsError::PathEscape(_))));
    assert!(matches!(ws.write_file("../evil.txt", "x"), Err(WsError::PathEscape(_))));
    // binary files cannot be overwritten from the editor channel
    assert!(matches!(ws.write_file("Logo.png", "x"), Err(WsError::InvalidPath(_))));
}

#[test]
fn overlay_analysis_does_not_touch_disk() {
    let dir = template_dir();
    let ws = ws_for(&dir);
    let mut overlay = BTreeMap::new();
    let bad = r#"<Computer id="playerComp" name="Workstation" type="empty">
  <DoesNotHaveFlags requiredFlags="x" />
</Computer>"#;
    // add an unknown node tag + duplicate ip through a second node
    let bad2 = r#"<Computer id="clone" name="Clone" ip="1.2.3.4" type="empty"><unknownTag /></Computer>"#;
    overlay.insert("Nodes/PlayerComp.xml".into(), bad.to_string());
    overlay.insert("Nodes/Clone.xml".into(), bad2.to_string());
    let snap = ws.analyze_with(None, &overlay);
    let codes: Vec<&str> = snap.diag.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert!(codes.contains(&"HN206"), "unknown node tag expected, got {codes:?}");
    // disk still holds the original template
    let on_disk = fs::read_to_string(ws.root().join("Nodes/PlayerComp.xml")).unwrap();
    assert!(on_disk.contains("portsForCrack"));
}

#[test]
fn completion_contexts_follow_schema() {
    let dir = template_dir();
    let ws = ws_for(&dir);

    // 1) tag names inside <Computer>
    let text = "<Computer id=\"a\">\n  <po";
    let project = ws.project_with(Some(("Nodes/Test.xml", text)), &BTreeMap::new());
    let offset = cursor_at(text, "<po", true);
    let list = complete(&project, "Nodes/Test.xml", text, offset);
    assert_eq!(list.context, "tag_name");
    let labels: Vec<&str> = list.items.iter().map(|i| i.label.as_str()).collect();
    assert!(labels.contains(&"ports"));
    assert!(labels.contains(&"portsForCrack"));
    assert!(labels.contains(&"positionNear"));
    // fenced to node tags, not mission tags
    assert!(!labels.contains(&"goal"));
    let pfc = list.items.iter().find(|i| i.label == "portsForCrack").unwrap();
    assert!(pfc.documentation.contains("portsForCrack") || !pfc.documentation.is_empty());
    assert!(pfc.sources.iter().any(|s| s.contains("ComputerLoader.cs")));

    // 2) attribute names on <Computer>
    let text = "<Computer ";
    let project = ws.project_with(Some(("Nodes/Test.xml", text)), &BTreeMap::new());
    let list = complete(&project, "Nodes/Test.xml", text, text.len() as u32);
    assert_eq!(list.context, "attr_name");
    let labels: Vec<&str> = list.items.iter().map(|i| i.label.as_str()).collect();
    assert!(labels.contains(&"id"));
    assert!(labels.contains(&"ip"));
    assert!(labels.contains(&"allowsDefaultBootModule"));
    let id_item = list.items.iter().find(|i| i.label == "id").unwrap();
    assert!(id_item.detail.contains("默认"));

    // 3) attr value for link target resolves project nodes; missing node is not offered
    let text = "<Computer id=\"a\"><link target=\"\" /></Computer>";
    let at = text.find("target=\"").unwrap() + "target=\"".len();
    let project = ws.project_with(Some(("Nodes/Test.xml", text)), &BTreeMap::new());
    let list = complete(&project, "Nodes/Test.xml", text, byte_to_utf16(text, at as u32).unwrap());
    assert_eq!(list.context, "attr_value");
    let labels: Vec<&str> = list.items.iter().map(|i| i.label.as_str()).collect();
    assert!(labels.contains(&"playerComp"), "got {labels:?}");
    assert!(labels.contains(&"ispComp"));
    assert!(labels.contains(&"jmail"));
    assert!(!labels.contains(&"ghost"));
    assert!(list.note.as_deref().unwrap_or("").contains("link"));

    // 4) conditions under ConditionalActions; DoesNotHaveFlags marked as risk
    let text = "<ConditionalActions>\n  <";
    let project = ws.project_with(Some(("Actions/Test.xml", text)), &BTreeMap::new());
    let list = complete(&project, "Actions/Test.xml", text, cursor_at(text, "  <", true));
    assert_eq!(list.context, "tag_name");
    let labels: Vec<&str> = list.items.iter().map(|i| i.label.as_str()).collect();
    for c in ["Instantly", "HasFlags", "OnConnect", "OnDisconnect", "OnAdminGained"] {
        assert!(labels.contains(&c), "missing condition {c}: {labels:?}");
    }
    let dnhf = list.items.iter().find(|i| i.label == "DoesNotHaveFlags").unwrap();
    assert!(dnhf.risk.as_deref().unwrap_or("").starts_with("error"));
    assert!(labels.contains(&"</ConditionalActions>"));

    // 5) actions inside a condition
    let text = "<ConditionalActions><Instantly>\n    <";
    let project = ws.project_with(Some(("Actions/Test.xml", text)), &BTreeMap::new());
    let list = complete(&project, "Actions/Test.xml", text, byte_to_utf16(text, (text.len() - 1) as u32).unwrap());
    let labels: Vec<&str> = list.items.iter().map(|i| i.label.as_str()).collect();
    assert!(labels.contains(&"RunFunction"));
    assert!(labels.contains(&"AddConditionalActions"));
    assert!(labels.contains(&"KillExe"));

    // 6) RunFunction.FunctionName values come from MissionFunctions
    let text = "<ConditionalActions><Instantly><RunFunction FunctionName=\"\" /></Instantly></ConditionalActions>";
    let at = text.find("FunctionName=\"").unwrap() + "FunctionName=\"".len();
    let project = ws.project_with(Some(("Actions/Test.xml", text)), &BTreeMap::new());
    let list = complete(&project, "Actions/Test.xml", text, byte_to_utf16(text, at as u32).unwrap());
    let labels: Vec<&str> = list.items.iter().map(|i| i.label.as_str()).collect();
    assert!(labels.contains(&"addRank"));
    assert!(labels.contains(&"addFlags:"));
    let add_rank = list.items.iter().find(|i| i.label == "addRank").unwrap();
    assert!(add_rank.risk.as_deref().unwrap_or("").contains("HN409"));
}

#[test]
fn mission_attachments_complete_with_snippets() {
    let dir = template_dir();
    let ws = ws_for(&dir);

    // 1) 附件容器内：note / link / account 可重复，且带完整插入骨架
    let text = "<mission id=\"m\"><email><sender>a</sender><attachments>\n  ";
    let project = ws.project_with(Some(("Missions/M.xml", text)), &BTreeMap::new());
    let list = complete(&project, "Missions/M.xml", text, text.len() as u32);
    assert_eq!(list.context, "content");
    let labels: Vec<&str> = list.items.iter().map(|i| i.label.as_str()).collect();
    for name in ["note", "link", "account"] {
        assert!(labels.contains(&name), "attachments 内应提示 {name}: {labels:?}");
    }
    let note = list.items.iter().find(|i| i.label == "note").unwrap();
    let note_insert = note.insert.as_deref().unwrap();
    assert!(note_insert.starts_with("<note title=\"${1:Data}\">"), "{note_insert}");
    assert!(note_insert.contains("</note>"));
    let link = list.items.iter().find(|i| i.label == "link").unwrap();
    let link_insert = link.insert.as_deref().unwrap();
    assert_eq!(link_insert, "<link comp=\"${1}\" />");
    let account = list.items.iter().find(|i| i.label == "account").unwrap();
    let account_insert = account.insert.as_deref().unwrap();
    for required in ["comp=\"", "user=\"", "pass=\""] {
        assert!(account_insert.contains(required), "{account_insert}");
    }

    // 2) link 的属性是 comp，不是 target
    let text2 = "<mission id=\"m\"><email><attachments><link ";
    let project = ws.project_with(Some(("Missions/M.xml", text2)), &BTreeMap::new());
    let list = complete(&project, "Missions/M.xml", text2, text2.len() as u32);
    assert_eq!(list.context, "attr_name");
    let attrs: Vec<&str> = list.items.iter().map(|i| i.label.as_str()).collect();
    assert!(attrs.contains(&"comp"), "got {attrs:?}");
    assert!(!attrs.contains(&"target"));
    let comp = list.items.iter().find(|i| i.label == "comp").unwrap();
    assert_eq!(comp.insert.as_deref(), Some("comp=\"${1}\" "));

    // 3) 已经存在且不可重复的标签不再提示
    let text3 = "<mission id=\"m\"><email><sender>a</sender>\n  ";
    let project = ws.project_with(Some(("Missions/M.xml", text3)), &BTreeMap::new());
    let list = complete(&project, "Missions/M.xml", text3, text3.len() as u32);
    let labels: Vec<&str> = list.items.iter().map(|i| i.label.as_str()).collect();
    assert!(!labels.contains(&"sender"), "sender 已存在，不应再提示: {labels:?}");
    assert!(labels.contains(&"subject"));
    assert!(labels.contains(&"attachments"));

    // 4) 标签名上下文（< 已输入）插入片段不重复 `<`
    let text4 = "<mission id=\"m\"><email><attachments>\n  <";
    let project = ws.project_with(Some(("Missions/M.xml", text4)), &BTreeMap::new());
    let list = complete(&project, "Missions/M.xml", text4, text4.len() as u32);
    assert_eq!(list.context, "tag_name");
    let note = list.items.iter().find(|i| i.label == "note").unwrap();
    let insert = note.insert.as_deref().unwrap();
    assert!(!insert.starts_with('<'), "`<` 已在缓冲区里，插入片段不能重复: {insert}");
    assert!(insert.starts_with("note title="), "{insert}");
}

#[test]
fn hover_shows_game_truth_and_pitfalls() {
    let dir = template_dir();
    let ws = ws_for(&dir);
    let project = ws.project_with(None, &BTreeMap::new());

    // tag hover on portsForCrack
    let text = fs::read_to_string(ws.root().join("Nodes/PlayerComp.xml")).unwrap();
    let at = text.find("portsForCrack").unwrap() as u32 + 2;
    let h = hover(&project, "Nodes/PlayerComp.xml", &text, byte_to_utf16(&text, at).unwrap()).unwrap();
    assert_eq!(h.kind, "tag");
    assert!(h.sources.iter().any(|s| s.contains("ComputerLoader.cs:299")));
    let attr_doc = h.markdown.contains("val - 1") || h.markdown.contains("val-1") || h.markdown.contains("portsNeededForCrack");
    assert!(attr_doc, "hover markdown should mention portsForCrack semantics:\n{}", h.markdown);

    // value hover on unresolved target
    let text = "<Computer id=\"a\"><link target=\"ghost\" /></Computer>";
    let project = ws.project_with(Some(("Nodes/Test.xml", text)), &BTreeMap::new());
    let at = text.find("ghost").unwrap() as u32 + 1;
    let h = hover(&project, "Nodes/Test.xml", text, byte_to_utf16(text, at).unwrap()).unwrap();
    assert_eq!(h.kind, "attr");
    assert!(h.markdown.contains("未找到节点"), "{}", h.markdown);

    // resolved target
    let text = "<Computer id=\"a\"><link target=\"ispComp\" /></Computer>";
    let project = ws.project_with(Some(("Nodes/Test.xml", text)), &BTreeMap::new());
    let at = text.find("ispComp").unwrap() as u32 + 1;
    let h = hover(&project, "Nodes/Test.xml", text, byte_to_utf16(text, at).unwrap()).unwrap();
    assert!(h.markdown.contains("命中节点 `ispComp`"), "{}", h.markdown);

    // RunFunction addRank hover
    let text = "<ConditionalActions><Instantly><RunFunction FunctionName=\"addRank\" /></Instantly></ConditionalActions>";
    let project = ws.project_with(Some(("Actions/Test.xml", text)), &BTreeMap::new());
    let at = text.find("addRank").unwrap() as u32 + 2;
    let h = hover(&project, "Actions/Test.xml", text, byte_to_utf16(text, at).unwrap()).unwrap();
    assert!(h.markdown.contains("HN409"), "{}", h.markdown);
    assert!(h.sources.iter().any(|s| s.contains("MissionFunctions.cs")));

    // DoesNotHaveFlags tag hover marks unregistered
    let text = "<ConditionalActions><DoesNotHaveFlags requiredFlags=\"x\" /></ConditionalActions>";
    let project = ws.project_with(Some(("Actions/Test.xml", text)), &BTreeMap::new());
    let at = text.find("DoesNotHaveFlags").unwrap() as u32 + 3;
    let h = hover(&project, "Actions/Test.xml", text, byte_to_utf16(text, at).unwrap()).unwrap();
    assert!(h.markdown.contains("未注册"), "{}", h.markdown);
}

#[test]
fn extension_form_round_trip_and_insertion() {
    let dir = template_dir();
    let ws = ws_for(&dir);
    let text = ws.read_file("ExtensionInfo.xml").unwrap();
    let form = ws.form_for(Some(&text)).unwrap();
    assert!(form.root_present);
    assert_eq!(form.fields.len(), 23);
    let name = form.fields.iter().find(|f| f.key == "Name").unwrap();
    assert_eq!(name.value, "Demo Extension");
    assert!(name.present && name.required && name.ty == "string");
    assert!(name.span.is_some());

    // existing field: minimal edit, surrounding content preserved
    let updated = ws.apply_form_field(&text, "StartingTheme", "HacknetPurple").unwrap();
    assert_eq!(updated.edits.len(), 1);
    assert!(updated.text.contains("<StartingTheme>HacknetPurple</StartingTheme>"));
    assert!(updated.text.contains("<Name>Demo Extension</Name>"));
    let form2 = ws.form_for(Some(&updated.text)).unwrap();
    assert_eq!(form2.fields.iter().find(|f| f.key == "StartingTheme").unwrap().value, "HacknetPurple");
    // unchanged value produces no edit
    let noop = ws.apply_form_field(&updated.text, "StartingTheme", "HacknetPurple").unwrap();
    assert!(noop.edits.is_empty());

    // XML escaping in values
    let escaped = ws.apply_form_field(&updated.text, "Description", "A & B <Test>").unwrap();
    assert!(escaped.text.contains("<Description>A &amp; B &lt;Test&gt;</Description>"));
    let form3 = ws.form_for(Some(&escaped.text)).unwrap();
    assert_eq!(form3.fields.iter().find(|f| f.key == "Description").unwrap().value, "A & B <Test>");

    // bool normalization
    let booled = ws.apply_form_field(&escaped.text, "AllowSaves", "false").unwrap();
    assert!(booled.text.contains("<AllowSaves>false</AllowSaves>"));

    // missing field insertion before closing root tag
    let inserted = ws.apply_form_field(&booled.text, "SequencerTargetID", "ispComp").unwrap();
    assert!(inserted.text.contains("<SequencerTargetID>ispComp</SequencerTargetID>"));
    assert!(inserted.text.trim_end().ends_with("</HacknetExtension>"));
    let form4 = ws.form_for(Some(&inserted.text)).unwrap();
    let f = form4.fields.iter().find(|f| f.key == "SequencerTargetID").unwrap();
    assert!(f.present && f.value == "ispComp");

    // resulting file still parses and passes the health check
    let project = ws.project_with(Some(("ExtensionInfo.xml", &inserted.text)), &BTreeMap::new());
    let snap = ws.analyze_project(&project);
    assert_eq!(snap.diag.summary.errors, 0, "{:?}", snap.diag.diagnostics);
    assert_eq!(snap.extension_name.as_deref(), Some("Demo Extension"));
}

#[test]
fn write_read_roundtrip_and_utf16_offsets() {
    let dir = template_dir();
    let ws = ws_for(&dir);
    let text = "<?xml version=\"1.0\"?>\n<Computer id=\"a\" name=\"测试\"></Computer>";
    ws.write_file("Nodes/Cn.xml", text).unwrap();
    assert_eq!(ws.read_file("Nodes/Cn.xml").unwrap(), text);
    // cursor right after CJK text uses UTF-16 units (BMP chars count 1 each)
    let utf16 = byte_to_utf16(text, text.find("测试").unwrap() as u32 + "测试".len() as u32).unwrap();
    let back = offset_to_byte(text, utf16);
    assert_eq!(back as usize, text.find("测试").unwrap() + "测试".len());
}

#[test]
fn restricted_workspace_refuses_writes() {
    let dir = template_dir();
    let ws = Workspace::open(dir.path().join("DemoExt")).unwrap();
    assert!(matches!(ws.write_file("Nodes/X.xml", "<a/>"), Err(WsError::Untrusted(_))));
    assert!(matches!(ws.create_folder("NewDir"), Err(WsError::Untrusted(_))));
    assert!(matches!(
        ws.create_document("Nodes", DocKind::Node, "advPC", "Advanced PC"),
        Err(WsError::Untrusted(_))
    ));
}

#[test]
fn create_documents_pass_health_check() {
    let dir = template_dir();
    let ws = ws_for(&dir);
    let node = ws.create_document("", DocKind::Node, "advPC", "Advanced PC").unwrap();
    assert_eq!(node, "Nodes/advPC.xml");
    let mission = ws.create_document("", DocKind::Mission, "mission2", "Mission Two").unwrap();
    assert_eq!(mission, "Missions/mission2.xml");
    ws.create_document("", DocKind::Actions, "later", "Later").unwrap();
    ws.create_document("", DocKind::Faction, "PULSE", "PULSE").unwrap();
    ws.create_document("", DocKind::Theme, "theme2", "Theme Two").unwrap();

    let project = ws.project_with(None, &BTreeMap::new());
    let snap = ws.analyze_project(&project);
    assert_eq!(snap.diag.summary.errors, 0, "{:?}", snap.diag.diagnostics);
    assert!(snap.topo.nodes.iter().any(|n| n.id_name == "advPC"));
    // 同名文档拒绝覆盖
    assert!(ws.create_document("", DocKind::Node, "advPC", "Advanced PC").is_err());
    assert!(ws.create_document("Nodes", DocKind::Node, "../escape", "x").is_err());
}

#[test]
fn rename_reports_references_and_delete_goes_to_trash() {
    let dir = template_dir();
    let ws = ws_for(&dir);
    ws.write_file(
        "Missions/Mission-Start.xml",
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<mission id=\"startMission\">\n  <goals><goal type=\"delay\" time=\"1\" /></goals>\n  <nextMission>Missions/Follower.xml</nextMission>\n</mission>\n",
    )
    .unwrap();
    ws.create_document("", DocKind::Mission, "follower", "Follower").unwrap();
    let refs = ws.find_references("Missions/follower.xml").unwrap();
    assert!(!refs.is_empty());
    assert_eq!(refs[0].file, "Missions/Mission-Start.xml");
    assert_eq!(refs[0].line, 4);

    let hits = ws.rename_path("Missions/follower.xml", "Missions/tail.xml").unwrap();
    assert!(!hits.is_empty());
    assert!(ws.read_file("Missions/tail.xml").is_ok());
    assert!(ws.read_file("Missions/follower.xml").is_err());

    let trash = ws.delete_path("Missions/tail.xml").unwrap();
    assert!(trash.starts_with(".hnx/trash/"));
    assert!(ws.read_file("Missions/tail.xml").is_err());
    // 路径穿越与根目录删除都被拒绝
    assert!(ws.delete_path("..").is_err());
    assert!(ws.delete_path("").is_err());
}

#[test]
fn node_form_edits_root_attributes_only() {
    let text = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Computer id=\"playerComp\" name=\"Player\" ip=\"1.2.3.4\" type=\"empty\" security=\"2\">\n  <ports>22</ports>\n  <link target=\"jmail\" />\n</Computer>\n";
    let form = doc_form("node", "Nodes/PlayerComp.xml", text);
    assert!(form.root_present);
    assert_eq!(form.kind, "node");
    assert!(!form.groups.is_empty());
    let id = form.fields.iter().find(|f| f.key == "@id").unwrap();
    assert!(id.present && id.value == "playerComp");
    // 未写入的可选属性
    let icon = form.fields.iter().find(|f| f.key == "@icon").unwrap();
    assert!(!icon.present);
    // 单值标签只在已经存在时出现
    assert!(form.fields.iter().any(|f| f.key == "ports"));
    assert!(!form.fields.iter().any(|f| f.key == "adminPass"));
    // 布尔属性同样带取值解释
    let boot = form.fields.iter().find(|f| f.key == "@allowsDefaultBootModule").unwrap();
    assert!(boot.value_hints["false"].contains("重启后不会自动恢复"));

    let renamed = update_doc_form_field("node", text, "@name", "Player Two").unwrap();
    assert_eq!(renamed.edits.len(), 1);
    assert!(renamed.text.contains("<Computer id=\"playerComp\" name=\"Player Two\""));
    assert!(renamed.text.contains("<link target=\"jmail\" />"));
    let back = doc_form("node", "Nodes/PlayerComp.xml", &renamed.text);
    assert_eq!(back.fields.iter().find(|f| f.key == "@name").unwrap().value, "Player Two");

    // 相同值 = 字节等价 no-op
    let noop = update_doc_form_field("node", &renamed.text, "@name", "Player Two").unwrap();
    assert!(noop.edits.is_empty());
    assert_eq!(noop.text, renamed.text);

    // 缺失属性通过最小插入补齐
    let with_icon = update_doc_form_field("node", &renamed.text, "@icon", "chip").unwrap();
    assert!(with_icon.text.contains("icon=\"chip\""), "{}", with_icon.text);
    assert!(with_icon.text.contains("id=\"playerComp\""));
    let icon_form = doc_form("node", "Nodes/PlayerComp.xml", &with_icon.text);
    assert_eq!(icon_form.fields.iter().find(|f| f.key == "@icon").unwrap().value, "chip");

    // 新建一个不在 schema 的字段名必须被拒绝
    assert!(update_doc_form_field("node", text, "@nope", "x").is_err());
}

#[test]
fn mission_form_covers_goal_email_and_next_mission() {
    let text = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<mission id=\"m1\" activeCheck=\"true\">\n  <goals>\n    <goal type=\"getadmin\" target=\"targetNode\" file=\"Config/x.sys\" />\n    <goal type=\"delay\" target=\"5\" />\n  </goals>\n  <email>\n    <sender>Boss</sender>\n    <subject>Hello</subject>\n    <body>Line one</body>\n  </email>\n  <nextMission>Missions/next.xml</nextMission>\n</mission>\n";
    let form = doc_form("mission", "Missions/M1.xml", text);
    assert!(form.root_present);
    let keys: Vec<&str> = form.fields.iter().map(|f| f.key.as_str()).collect();
    assert!(keys.contains(&"@id"));
    assert!(keys.contains(&"goals/goal[0]/@type"));
    assert!(keys.contains(&"goals/goal[1]/@target"));
    assert!(keys.contains(&"email/sender"));
    assert!(keys.contains(&"nextMission"));
    // 重复的 goal 没有越界项
    assert!(!keys.contains(&"goals/goal[2]/@type"));

    let sender = form.fields.iter().find(|f| f.key == "email/sender").unwrap();
    assert_eq!(sender.value, "Boss");

    // 布尔字段带取值解释（语义取自反编译源码）
    let active = form.fields.iter().find(|f| f.key == "@activeCheck").unwrap();
    assert_eq!(active.value_hints.len(), 2, "true/false 都应有解释");
    assert!(active.value_hints["true"].contains("自动完成任务"));
    assert!(active.value_hints["false"].contains("missionEnd"));

    let retarget = update_doc_form_field("mission", text, "goals/goal[1]/@target", "12").unwrap();
    assert_eq!(retarget.edits.len(), 1);
    assert!(retarget.text.contains("<goal type=\"delay\" target=\"12\" />"));
    assert!(retarget.text.contains("<goal type=\"getadmin\" target=\"targetNode\""));

    let body = update_doc_form_field("mission", &retarget.text, "email/body", "A & B").unwrap();
    assert!(body.text.contains("<body>A &amp; B</body>"));
    let noop = update_doc_form_field("mission", &body.text, "email/body", "A & B").unwrap();
    assert!(noop.edits.is_empty());

    // 缺少 goal 序号时报错而不是乱写
    assert!(update_doc_form_field("mission", text, "goals/goal[7]/@target", "x").is_err());
}

#[test]
fn theme_form_edits_colors_and_creates_missing_fields() {
    let text = "<CustomTheme>\n  <themeLayoutName>white</themeLayoutName>\n  <defaultHighlightColor>27,143,202</defaultHighlightColor>\n  <moduleColorStrong>24,100,173,147</moduleColorStrong>\n</CustomTheme>\n";
    let form = doc_form("theme", "Themes/BEGIN.xml", text);
    assert!(form.root_present);
    let colors: Vec<&FormField> = form.fields.iter().filter(|f| f.ty == "color").collect();
    assert!(colors.len() > 20, "所有配色字段都应可编辑");
    let hl = form.fields.iter().find(|f| f.key == "defaultHighlightColor").unwrap();
    assert_eq!(hl.value, "27,143,202");
    let missing = form.fields.iter().find(|f| f.key == "warningColor").unwrap();
    assert!(!missing.present);

    let changed = update_doc_form_field("theme", text, "defaultHighlightColor", "0,139,199").unwrap();
    assert_eq!(changed.edits.len(), 1);
    assert!(changed.text.contains("<defaultHighlightColor>0,139,199</defaultHighlightColor>"));
    assert!(changed.text.contains("<themeLayoutName>white</themeLayoutName>"));

    // 缺失字段在根闭合标签前按缩进插入
    let created = update_doc_form_field("theme", &changed.text, "warningColor", "255,0,0").unwrap();
    assert!(created.text.contains("  <warningColor>255,0,0</warningColor>\n</CustomTheme>"));

    let booled = update_doc_form_field("theme", &created.text, "UseAspectPreserveBackgroundScaling", "yes").unwrap();
    assert!(booled.text.contains("<UseAspectPreserveBackgroundScaling>false</UseAspectPreserveBackgroundScaling>"));
}

#[test]
fn people_form_edits_attributes_medical_and_degrees() {
    let text = "<?xml version=\"1.0\" encoding=\"UTF-8\" ?>\n<Person id=\"Coel\" handle=\"Coel\" firstName=\"Coel\" lastName=\"Sorenson\" isMale=\"true\">\n    <Birthplace name=\"Oslo, Norway\" />\n    <Degrees>\n        <Degree uni=\"NTNU\" gpa=\"3.6\">Bachelor</Degree>\n    </Degrees>\n    <Medical>\n        <Blood>O-</Blood>\n        <Height>175</Height>\n    </Medical>\n    <DOB>22/11/3090 07:23:15</DOB>\n</Person>\n";
    let form = doc_form("people", "Peoples/SpiritNet/Coel.xml", text);
    assert!(form.root_present);
    assert_eq!(form.root_tag, "Person");
    let keys: Vec<&str> = form.fields.iter().map(|f| f.key.as_str()).collect();
    for key in ["@handle", "Birthplace/@name", "Degrees/Degree[0]/@uni", "Degrees/Degree[0]", "Medical/Blood", "DOB"] {
        assert!(keys.contains(&key), "缺少字段 {key}: {keys:?}");
    }
    // Medical 里没有的字段不作为空行展示
    assert!(!keys.contains(&"Medical/Allergies"));

    let handle = update_doc_form_field("people", text, "@handle", "Coel_2").unwrap();
    assert!(handle.text.contains("handle=\"Coel_2\""));
    let height = update_doc_form_field("people", &handle.text, "Medical/Height", "180").unwrap();
    assert!(height.text.contains("<Height>180</Height>"));
    let degree = update_doc_form_field("people", &height.text, "Degrees/Degree[0]/@gpa", "3.9").unwrap();
    assert!(degree.text.contains("gpa=\"3.9\""));
    let title = update_doc_form_field("people", &degree.text, "Degrees/Degree[0]", "Master").unwrap();
    assert!(title.text.contains(">Master</Degree>"));
    // 其他内容完好
    assert!(title.text.contains("<Blood>O-</Blood>"));
}

#[test]
fn form_models_reject_unknown_kind() {
    assert!(!has_form("actions"));
    assert!(has_form("theme"));
    let model = doc_form("docs", "Docs/News/1.xml", "<Document><title>x</title></Document>");
    assert!(model.fields.is_empty());
}


#[test]
fn real_extension_forms_are_byte_stable() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../hacknet/Extensions");
    if !root.is_dir() {
        return;
    }
    let cases = [
        ("extension_info", "ECHO2/ExtensionInfo.xml"),
        ("node", "ECHO2/Nodes/SYS/PlayerComp.xml"),
        ("mission", "ECHO2/Missions/First/1.xml"),
        ("theme", "ECHO2/Themes/ExampleTheme.xml"),
        ("people", "ECHO2/Peoples/SpiritNet/Coel.xml"),
    ];
    for (kind, rel) in cases {
        let path = root.join(rel);
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let form = doc_form(kind, rel, &text);
        assert!(form.root_present, "{rel} 根元素未被识别");
        assert!(!form.fields.is_empty(), "{rel} 没有表单字段");
        assert!(!form.groups.is_empty(), "{rel} 没有分组");
        for field in form.fields.iter().filter(|f| f.present) {
            let update = update_doc_form_field(kind, &text, &field.key, &field.value)
                .unwrap_or_else(|e| panic!("{rel} {}: {e}", field.key));
            assert!(
                update.edits.is_empty(),
                "{rel} {} 的现值应产生零编辑: {:?}",
                field.key,
                update.edits
            );
            assert_eq!(update.text, text, "{rel} {} 改写了文件字节", field.key);
        }
    }
}

#[test]
fn ignore_rules_filter_diagnostics_and_recount() {
    let dir = template_dir();
    let ws = ws_for(&dir);
    let mut overlay = BTreeMap::new();
    overlay.insert(
        "Nodes/PlayerComp.xml".into(),
        r#"<Computer id="playerComp" name="Workstation" type="empty">
  <unknownTag />
</Computer>"#
            .into(),
    );
    let base = ws.analyze_with(None, &overlay);
    let base_count = base.diag.diagnostics.len();
    let base_before = base.diag.summary.clone();
    assert!(base.diag.diagnostics.iter().any(|d| d.code == "HN206"));
    assert_eq!(base.diag.ignored, 0);

    // 设置里的附加规则
    let snap = ws.analyze_with_ignore(None, &overlay, "code HN206");
    assert_eq!(snap.diag.ignored, 1);
    assert!(!snap.diag.diagnostics.iter().any(|d| d.code == "HN206"));
    assert_eq!(snap.diag.diagnostics.len(), base_count - 1);
    assert_eq!(
        snap.diag.summary.warnings + snap.diag.summary.errors,
        base_before.warnings + base_before.errors
            - base
                .diag
                .diagnostics
                .iter()
                .filter(|d| d.code == "HN206" && matches!(d.severity, hnx_diag::Severity::Error | hnx_diag::Severity::Warning))
                .count()
    );

    // 工程内的 .hnxignore 同样生效
    fs::write(ws.root().join(".hnxignore"), "path Nodes/PlayerComp.xml\n").unwrap();
    let snap2 = ws.analyze_with(None, &overlay);
    assert!(!snap2.diag.diagnostics.iter().any(|d| d.code == "HN206"));
    assert!(snap2.diag.ignored >= 1);
}

#[test]
fn custom_schema_overlay_feeds_analysis_completion_and_actions() {
    let dir = template_dir();
    let ws = ws_for(&dir);
    assert!(!ws.resolve_schema().1.custom);
    assert_eq!(ws.scaffold_custom_schema().unwrap(), ".hnx/schema.json");
    let path = ws.root().join(".hnx/schema.json");
    assert!(path.is_file());

    fs::write(
        &path,
        r#"{
  "name": "test overlay",
  "node": { "tags": { "MyDaemon": { "docs": "自定义守护进程", "attrs": { "rate": { "ty": "int" } } } } },
  "conditions": { "MyCondition": { "docs": "自定义条件", "attrs": { "flag": { "ty": "string" } } } },
  "actions": { "MyAction": { "docs": "自定义动作" } }
}"#,
    )
    .unwrap();

    let (schema, status) = ws.resolve_schema();
    assert!(status.custom);
    assert!(status.error.is_none());
    assert!(status.entries >= 4);
    assert!(schema.is_known_node_tag("MyDaemon"));
    assert!(schema.is_registered_condition("MyCondition"));

    let mut overlay = BTreeMap::new();
    overlay.insert(
        "Nodes/PlayerComp.xml".into(),
        r#"<Computer id="playerComp" name="Workstation" type="empty">
  <MyDaemon rate="3" />
</Computer>"#
            .into(),
    );
    let snap = ws.analyze_with(None, &overlay);
    assert!(snap.schema_status.custom);
    assert!(
        !snap.diag.diagnostics.iter().any(|d| d.code == "HN206"),
        "自定义标签不应再被报未知: {:?}",
        snap.diag.diagnostics
    );

    let text = r#"<Computer id="playerComp" name="Workstation" type="empty">
  <
</Computer>"#;
    let project = ws.project_with(Some(("Nodes/PlayerComp.xml", text)), &BTreeMap::new());
    let off = byte_to_utf16(text, text.find("<\n").unwrap() as u32 + 1).unwrap();
    let list = complete(&project, "Nodes/PlayerComp.xml", text, off);
    assert!(list.items.iter().any(|i| i.label == "MyDaemon"));

    let catalog = crate::action_catalog_with(&schema, None);
    assert!(catalog.conditions.iter().any(|c| c.tag == "MyCondition"));
    assert!(catalog.actions.iter().any(|a| a.tag == "MyAction"));

    // 损坏的自定义 schema 回退内置并通过状态报告错误
    fs::write(&path, "{ not json }").unwrap();
    let (_, bad) = ws.resolve_schema();
    assert!(!bad.custom);
    assert!(bad.error.is_some());
}

#[test]
fn xml_structure_errors_get_quick_fix_buttons() {
    let dir = template_dir();
    let ws = ws_for(&dir);
    // 模拟删掉闭合标签末尾的 `>`：应产生带修复按钮的 HN003
    let broken = "<Computer id=\"playerComp\" name=\"Player\" type=\"empty\" security=\"0\" icon=\"kite\">\n  <ports>22</ports\n</Computer>\n";
    let mut overlay = BTreeMap::new();
    overlay.insert("Nodes/PlayerComp.xml".to_string(), broken.to_string());
    let snap = ws.analyze_with(None, &overlay);
    let d = snap
        .diag
        .diagnostics
        .iter()
        .find(|d| d.code == "HN003" && d.message.contains("unterminated end tag"))
        .unwrap_or_else(|| panic!("找不到可修复的 XML 结构诊断: {:?}", snap.diag.diagnostics));
    assert!(!d.fixes.is_empty(), "HN003 缺少修复按钮: {d:?}");
    let fixed = apply_fix(&d.code, broken, d.primary.byte_start, d.primary.byte_end).unwrap();
    assert!(
        hnx_xml::parse(&fixed.text).errors.is_empty(),
        "修复后仍有 XML 错误: {}",
        fixed.text
    );
    assert!(fixed.text.contains("<ports>22</ports>"));
}
