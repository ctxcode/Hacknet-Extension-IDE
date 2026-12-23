//! Static "health check" engine.
//!
//! Each diagnostic carries a stable code, the game-side explanation and the
//! decompiled source references that justify it. Rules replicate the real load
//! chain (`ExtensionLoader.LoadNewExtensionSession`, `ComputerLoader.loadComputer`,
//! `ComputerLoader.readMission`, `SerializableCondition/Action.Deserialize`)
//! rather than inventing a friendlier dialect.

use hnx_model::{DocKind, Document, Project, Resolution};
use hnx_schema::TagSpec;
use hnx_text::{FileId, Span, TextRange};
use hnx_xml::Element;
use serde::{Deserialize, Serialize};

mod checklist;
pub use checklist::{build as build_checklist, ChecklistItem, ChecklistReport};
mod ignore;
pub use ignore::{analyze_with_ignore, glob_match, IgnoreRules};

/// Synthetic file id used for project-level diagnostics that have no document.
pub const PROJECT_FILE: FileId = FileId(u32::MAX);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Info,
    Hint,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Related {
    pub span: Span,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Diagnostic {
    pub code: String,
    pub severity: Severity,
    /// "confirmed" | "official_test" | "heuristic"
    pub confidence: String,
    pub title: String,
    pub message: String,
    pub primary: Span,
    pub related: Vec<Related>,
    pub explain: String,
    pub sources: Vec<String>,
    pub fixes: Vec<Fix>,
}

/// Quick-fix placeholder: the desktop UI applies these edits through the same
/// text-edit channel; CLI currently lists them as suggestions only.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fix {
    pub title: String,
    pub requires_confirm: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagSummary {
    pub errors: usize,
    pub warnings: usize,
    pub infos: usize,
    pub hints: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagReport {
    pub schema_version: u32,
    pub diagnostics: Vec<Diagnostic>,
    pub summary: DiagSummary,
    /// 被 `.hnxignore` / 设置规则忽略掉的诊断数量。
    #[serde(default)]
    pub ignored: usize,
}

impl DiagReport {
    pub fn has_errors(&self) -> bool {
        self.summary.errors > 0
    }
}

pub fn analyze(project: &Project) -> DiagReport {
    let mut out: Vec<Diagnostic> = Vec::new();
    check_load_errors(project, &mut out);
    check_xml_errors(project, &mut out);
    check_extension_info(project, &mut out);
    check_nodes(project, &mut out);
    check_missions(project, &mut out);
    check_conditional_actions(project, &mut out);
    check_add_rank(project, &mut out);
    check_flags(project, &mut out);
    check_silent_failures(project, &mut out);

    // Deterministic order: project-level first, then by file, position, code.
    out.sort_by(|a, b| {
        let ka = (
            a.primary.file != PROJECT_FILE,
            a.primary.file.0,
            a.primary.byte_start,
            a.code.clone(),
            a.primary.byte_end,
        );
        let kb = (
            b.primary.file != PROJECT_FILE,
            b.primary.file.0,
            b.primary.byte_start,
            b.code.clone(),
            b.primary.byte_end,
        );
        ka.cmp(&kb)
    });

    let mut report = DiagReport {
        schema_version: project.schema.schema_version,
        diagnostics: out,
        summary: DiagSummary {
            errors: 0,
            warnings: 0,
            infos: 0,
            hints: 0,
        },
        ignored: 0,
    };
    report.recount();
    report
}

fn project_span() -> Span {
    Span {
        file: PROJECT_FILE,
        byte_start: 0,
        byte_end: 0,
        line_start: 1,
        col_start_utf16: 1,
        line_end: 1,
        col_end_utf16: 1,
    }
}

fn diag(
    code: &str,
    severity: Severity,
    confidence: &str,
    title: impl Into<String>,
    message: impl Into<String>,
    primary: Span,
) -> Diagnostic {
    Diagnostic {
        code: code.to_string(),
        severity,
        confidence: confidence.to_string(),
        title: title.into(),
        message: message.into(),
        primary,
        related: Vec::new(),
        explain: String::new(),
        sources: Vec::new(),
        fixes: Vec::new(),
    }
}

impl Diagnostic {
    fn with_explain(mut self, explain: impl Into<String>) -> Self {
        self.explain = explain.into();
        self
    }

    fn with_sources(mut self, sources: &[&str]) -> Self {
        self.sources = sources.iter().map(|s| s.to_string()).collect();
        self
    }

    fn with_related(mut self, related: Vec<Related>) -> Self {
        self.related = related;
        self
    }
}

fn elem_name_span(doc: &Document, elem: &Element) -> Span {
    doc.span(elem.name_range)
}

fn attr_span(doc: &Document, elem: &Element, attr: &str) -> Span {
    match elem.attr(attr) {
        Some(a) => doc.span(a.value_range.unwrap_or(a.name_range)),
        None => doc.span(elem.name_range),
    }
}

fn non_empty_attr(elem: &Element, attr: &str, src: &str) -> bool {
    elem.attr_value(attr, src)
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Load errors / XML syntax
// ---------------------------------------------------------------------------

fn check_load_errors(project: &Project, out: &mut Vec<Diagnostic>) {
    for err in &project.load_errors {
        out.push(
            diag(
                "HN002",
                Severity::Error,
                "confirmed",
                "工程文件无法读取",
                format!("{}：{}", err.path, err.message),
                project_span(),
            )
            .with_explain("扩展加载阶段需要读取扩展目录内的 XML 资源，读取失败会直接中断加载。")
            .with_sources(&["Hacknet.Extensions/ExtensionLoader.cs:19"]),
        );
    }
}

fn check_xml_errors(project: &Project, out: &mut Vec<Diagnostic>) {
    for doc in &project.docs {
        for err in &doc.cst.errors {
            let severity = match err.kind {
                hnx_xml::ErrorKind::DtdNotSupported => Severity::Warning,
                _ => Severity::Error,
            };
            out.push(
                diag(
                    "HN003",
                    severity,
                    "confirmed",
                    "XML 结构问题",
                    format!("{}：{}", doc.rel_path, err.message),
                    doc.span(err.range),
                )
                .with_explain(
                    "游戏使用 XmlReader 顺序读取扩展 XML；未闭合、错配的标签或非法属性会导致读取异常或后续字段被吞掉。",
                )
                .with_sources(&["Hacknet/ComputerLoader.cs:42", "Hacknet.Extensions/ExtensionInfo.cs:78"]),
            );
        }
    }
}

// ---------------------------------------------------------------------------
// ExtensionInfo.xml
// ---------------------------------------------------------------------------

fn check_extension_info(project: &Project, out: &mut Vec<Diagnostic>) {
    let Some(info_doc_id) = project.extension_info_doc else {
        out.push(
            diag(
                "HN001",
                Severity::Error,
                "confirmed",
                "缺少 ExtensionInfo.xml",
                format!(
                    "No extension info exists for folder {}（扩展根目录必须包含 ExtensionInfo.xml）",
                    project.root.display()
                ),
                project_span(),
            )
            .with_explain("ExtensionsMenuScreen 只把包含 ExtensionInfo.xml 的文件夹识别为扩展。")
            .with_sources(&[
                "Hacknet.Extensions/ExtensionInfo.cs:24",
                "Hacknet.Extensions/ExtensionInfo.cs:204",
            ]),
        );
        return;
    };
    let doc = project.doc(info_doc_id);
    let root_range = doc
        .root()
        .map(|e| e.name_range)
        .unwrap_or(TextRange::new(0, 1.min(doc.text.len() as u32)));
    let root_span = doc.span(root_range);

    // HN101: Name missing altogether.
    let name_elem = doc.cst.elements_named("Name").into_iter().next();
    if name_elem.is_none() {
        out.push(
            diag(
                "HN101",
                Severity::Error,
                "confirmed",
                "ExtensionInfo 缺少 Name",
                "VerifyExtensionInfo 会抛出 NullReferenceException(\"Extension must have a Name\")",
                root_span,
            )
            .with_explain(
                "ExtensionInfo.ReadExtensionInfo 只有在读到 <Name> 时才给 Name 赋值；缺失时 Name 为 null，官方验证与扩展菜单都会失败。",
            )
            .with_sources(&[
                "Hacknet.Extensions/ExtensionInfo.cs:86",
                "Hacknet.Extensions/ExtensionInfo.cs:246",
            ]),
        );
    } else if let Some(name) = project.info.name.as_deref() {
        if folder_safe_name(name).trim().is_empty() {
            let span = name_elem.map(|e| doc.span(e.name_range)).unwrap_or(root_span);
            out.push(
                diag(
                    "HN102",
                    Severity::Error,
                    "confirmed",
                    "Name 去除无效字符后为空",
                    "Extension names require at least one letter or number in them",
                    span,
                )
                .with_explain("GetFoldersafeName 会把空格替换为下划线并删除文件名非法字符，结果为空时官方验证失败。")
                .with_sources(&[
                    "Hacknet.Extensions/ExtensionInfo.cs:252",
                    "Hacknet.Extensions/ExtensionInfo.cs:283",
                ]),
            );
        }
    }

    // HN103: Logo.jpg leads to File.OpenRead(Logo.png) and a crash of the whole
    // info read (audit G-34).
    let has_png = project.root.join("Logo.png").is_file();
    let has_jpg = project.root.join("Logo.jpg").is_file();
    if has_jpg && !has_png {
        out.push(
            diag(
                "HN103",
                Severity::Error,
                "confirmed",
                "Logo.jpg 会导致扩展信息读取失败",
                "存在 Logo.jpg 但没有 Logo.png：ReadExtensionInfo 在 .jpg 分支里把路径改成 \".png\" 后执行 File.OpenRead，抛出 FileNotFoundException，整个扩展被标记为加载失败。",
                root_span,
            )
            .with_explain(
                "源码：else if (File.Exists(text2 + \".jpg\")) { text2 += \".png\"; flag = true; } ... File.OpenRead(text2)。请同时提供 Logo.png（或删除 Logo.jpg、改名并保持文件为 PNG 格式）。",
            )
            .with_sources(&["Hacknet.Extensions/ExtensionInfo.cs:220-234"]),
        );
    }
    let _ = has_png;

    // StartingMission checks
    let starting_mission_elem = doc.cst.elements_named("StartingMission").into_iter().next();
    if let Some(raw) = project.info.starting_mission_raw.as_deref() {
        if raw == "NONE" {
            if let Some(elem) = starting_mission_elem {
                out.push(
                    diag(
                        "HN105",
                        Severity::Info,
                        "official_test",
                        "StartingMission=NONE 会被官方校验误报",
                        "运行期 ReadExtensionInfo 会把 NONE 转成 null（视为无启动任务），但 VerifyExtensionInfo 仍执行 File.Exists(FolderPath + \"/\" + null) 并抛出 \"Starting Mission File does not exist!\"。",
                        doc.span(elem.name_range),
                    )
                    .with_explain("这是官方校验器的缺陷（审计 G-35），不是你的扩展有问题；不要因此修改 NONE。")
                    .with_sources(&[
                        "Hacknet.Extensions/ExtensionInfo.cs:107-114",
                        "Hacknet.Extensions/ExtensionInfo.cs:256-258",
                    ]),
                );
            }
        }
    }
    if let Some(mission) = project.info.starting_mission.as_deref() {
        if !project.root.join(mission).is_file() {
            out.push(
                diag(
                    "HN104",
                    Severity::Error,
                    "confirmed",
                    "StartingMission 文件不存在",
                    format!("Starting Mission File does not exist!（找不到 {mission}）"),
                    starting_mission_elem
                        .map(|e| doc.span(e.name_range))
                        .unwrap_or(root_span),
                )
                .with_explain(
                    "启动任务在 Session 创建后的下一帧通过 ExtensionLoader.ActiveExtensionInfo.FolderPath + \"/\" + StartingMissionPath 读取；文件不存在会抛 FileNotFoundException，扩展无法正常开始。",
                )
                .with_sources(&[
                    "Hacknet.Extensions/ExtensionInfo.cs:256-258",
                    "Hacknet.Extensions/ExtensionLoader.cs:170",
                ]),
            );
        }
    }

    // StartingActions checks
    let starting_actions_elem = doc.cst.elements_named("StartingActions").into_iter().next();
    if let Some(actions) = project.info.starting_actions.as_deref() {
        if !project.root.join(actions).is_file() {
            out.push(
                diag(
                    "HN106",
                    Severity::Error,
                    "confirmed",
                    "StartingActions 文件不存在",
                    format!("找不到启动 Action 文件：{actions}"),
                    starting_actions_elem
                        .map(|e| doc.span(e.name_range))
                        .unwrap_or(root_span),
                )
                .with_explain(
                    "LoadNewExtensionSession 在扩展加载时调用 RunnableConditionalActions.LoadIntoOS(StartingActionsPath)，内部 File.OpenRead 失败会抛出 FileNotFoundException。",
                )
                .with_sources(&[
                    "Hacknet.Extensions/ExtensionLoader.cs:120-123",
                    "Hacknet/RunnableConditionalActions.cs:80",
                ]),
            );
        }
    }

    // StartingVisibleNodes unresolved entries are silently skipped by the game.
    for node_name in &project.info.starting_visible_nodes {
        if project.resolve_computer(node_name).node.is_none() {
            out.push(
                diag(
                    "HN107",
                    Severity::Warning,
                    "confirmed",
                    "StartingVisibleNodes 引用了不存在的节点",
                    format!("初始可见节点 `{node_name}` 找不到；ExtensionLoader 会静默跳过（不报错，但该节点开始时不可见）。"),
                    root_span,
                )
                .with_explain("解析使用 Programs.getComputer，以 ip / idName / name 首个命中节点为准。")
                .with_sources(&[
                    "Hacknet.Extensions/ExtensionLoader.cs:67-76",
                    "Hacknet/Programs.cs:1570-1580",
                ]),
            );
        }
    }

    // Faction descriptors
    for fac_elem in doc.cst.elements_named("Faction") {
        let path = fac_elem.text(&doc.text);
        let path = path.trim();
        if path.is_empty() {
            continue;
        }
        if !project.root.join(path).is_file() {
            out.push(
                diag(
                    "HN108",
                    Severity::Error,
                    "confirmed",
                    "Faction 描述文件不存在",
                    format!("Faction 文件 `{path}` 不存在；加载时 File.OpenRead 失败，外层抛 FormatException(\"Error loading Faction: ...\")。"),
                    doc.span(fac_elem.name_range),
                )
                .with_explain("Faction 文件按 ExtensionInfo.FolderPath + \"/\" + 路径读取，缺失会中断整个扩展会话的加载。")
                .with_sources(&["Hacknet.Extensions/ExtensionLoader.cs:83-98"]),
            );
        }
    }

    // StartingTheme: built-in enum name or custom theme file path.
    const BUILTIN_THEMES: &[&str] = &[
        "terminalonlyblack",
        "hacknetblue",
        "hacknetteal",
        "hacknetyellow",
        "hackergreen",
        "hacknetwhite",
        "hacknetpurple",
        "hacknetmint",
    ];
    let theme_lower = project.info.starting_theme.to_ascii_lowercase();
    let theme = theme_lower.as_str();
    if !BUILTIN_THEMES.contains(&theme) && !project.root.join(theme).is_file() {
        out.push(
            diag(
                "HN109",
                Severity::Warning,
                "heuristic",
                "StartingTheme 既非已知内置主题也不存在主题文件",
                format!("StartingTheme=`{theme}` 不在已知内置主题列表中，扩展目录下也找不到该文件；若它不是其它内置枚举值，游戏不会切换主题（静默保持默认）。"),
                root_span,
            )
            .with_explain("ExtensionLoader 先枚举 OSTheme 小写名匹配；不匹配时才按 ThemeManager.setThemeOnComputer 读取自定义主题文件，文件不存在则什么也不做。")
            .with_sources(&[
                "Hacknet.Extensions/ExtensionLoader.cs:97-118",
                "Hacknet/ThemeManager.cs:87",
            ]),
        );
    }
}

fn folder_safe_name(name: &str) -> String {
    let mut s: String = name.replace(' ', "_");
    let invalid: &[char] = &['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
    s.retain(|c| !c.is_control() && !invalid.contains(&c));
    s
}

// ---------------------------------------------------------------------------
// Nodes
// ---------------------------------------------------------------------------

fn node_root<'a>(project: &'a Project, node: &hnx_model::NodeRecord) -> &'a Element {
    project.doc(node.doc).cst.element(node.elem)
}

fn node_root_span(project: &Project, node: &hnx_model::NodeRecord) -> Span {
    let doc = project.doc(node.doc);
    elem_name_span(doc, node_root(project, node))
}

fn check_nodes(project: &Project, out: &mut Vec<Diagnostic>) {
    let schema = &project.schema;

    for doc in &project.docs {
        if doc.kind != DocKind::Node {
            continue;
        }
        match doc.root() {
            Some(root) if root.name == schema.node.root_tag => {}
            _ => {
                let span = doc
                    .root()
                    .map(|e| doc.span(e.name_range))
                    .unwrap_or(TextSpanFallback::start(doc));
                out.push(
                    diag(
                        "HN201",
                        Severity::Error,
                        "confirmed",
                        "节点文件根标签不是 Computer",
                        "ComputerLoader.loadComputer 会一直 Read 直到 Name == \"Computer\"，找不到则返回 null，该节点不会被加载。",
                        span,
                    )
                    .with_explain("Nodes 目录下的每个 .xml 必须使用 <Computer> 作为根元素。")
                    .with_sources(&["Hacknet/ComputerLoader.cs:45-52"]),
                );
            }
        }
    }

    // Unknown node tags, root attributes and portsForCrack val.
    for node in &project.nodes {
        let doc = project.doc(node.doc);
        let root = node_root(project, node);

        for &cid in &root.children {
            let child = doc.cst.element(cid);
            if !schema.is_known_node_tag(&child.name) && find_mod_tag(project, &child.name).is_none() {
                let hint = closest_known_tag(project, &child.name);
                let message = match hint {
                    Some(h) => format!("节点标签 <{}> 不在游戏解析表中（是否应为 <{h}>？大小写敏感）。该标签会被 loadComputer 跳过。", child.name),
                    None => format!("节点标签 <{}> 不在游戏解析表中，loadComputer 会直接跳过它（不报错，但也不生效）。", child.name),
                };
                out.push(
                    diag(
                        "HN206",
                        Severity::Warning,
                        "confirmed",
                        "未知节点标签",
                        message,
                        elem_name_span(doc, child),
                    )
                    .with_explain("ComputerLoader 对子标签使用 Name.Equals(\"...\") 逐支匹配，未匹配的标签不产生任何效果。")
                    .with_sources(&["Hacknet/ComputerLoader.cs:236"]),
                );
            }
        }

        for attr in &root.attrs {
            if !schema.node.root_attrs.contains_key(&attr.name) {
                let hint = schema
                    .node
                    .root_attrs
                    .keys()
                    .find(|k| k.eq_ignore_ascii_case(&attr.name))
                    .cloned();
                let message = match hint {
                    Some(h) => format!("Computer 属性 `{}` 不会被识别（大小写敏感，是否应为 `{h}`？）", attr.name),
                    None => format!("Computer 属性 `{}` 不在 loadComputer 读取的根属性列表中，会被忽略。", attr.name),
                };
                out.push(
                    diag(
                        "HN207",
                        Severity::Warning,
                        "confirmed",
                        "未知或大小写错误的 Computer 属性",
                        message,
                        doc.span(attr.value_range.unwrap_or(attr.name_range)),
                    )
                    .with_explain("XmlReader.MoveToAttribute(\"id\" / \"name\" / \"security\" / \"type\" / \"ip\" / \"icon\" / \"allowsDefaultBootModule\") 区分大小写，写错即静默取默认值。")
                    .with_sources(&["Hacknet/ComputerLoader.cs:54-86"]),
                );
            }
        }

        for child in doc.cst.children_named(root.id, "portsForCrack") {
            match child.attr_value("val", &doc.text) {
                None => {
                    out.push(
                        diag(
                            "HN208",
                            Severity::Warning,
                            "confirmed",
                            "portsForCrack 缺少 val 属性",
                            "未写 val 时 num4 保持 -1，游戏不会给 portsNeededForCrack 赋值；且属性名必须精确为小写 `val`。",
                            elem_name_span(doc, child),
                        )
                        .with_explain("val 的实际含义：portsNeededForCrack = val - 1（仅当 val != -1）。例如需要破解 2 个端口应写 val=\"3\"。")
                        .with_sources(&["Hacknet/ComputerLoader.cs:299-310"]),
                    );
                }
                Some(v) if v.trim().parse::<i64>().is_err() => {
                    out.push(
                        diag(
                            "HN208",
                            Severity::Warning,
                            "confirmed",
                            "portsForCrack val 不是整数",
                            format!("val=\"{}\" 无法被 ReadContentAsInt 解析为整数。", v.trim()),
                            attr_span(doc, child, "val"),
                        )
                        .with_explain("ReadContentAsInt 遇到非整数值会抛 FormatException，中断节点加载。")
                        .with_sources(&["Hacknet/ComputerLoader.cs:302-305"]),
                    );
                }
                _ => {}
            }
        }

        // 防火墙：只认 level / solution / additionalTime；写了 solution 时
        // solutionLength = 字符数，level 小于字符数或 <= 0 都会让玩家侧看到的
        // 等级与实际要敲的密码对不上（社区约定 level >= 字符数）。
        for child in doc.cst.children_named(root.id, "firewall") {
            if let Some(spec) = schema.node_tag("firewall") {
                for attr in &child.attrs {
                    if !spec.attrs.contains_key(&attr.name) {
                        let hint = spec
                            .attrs
                            .keys()
                            .find(|k| k.eq_ignore_ascii_case(&attr.name))
                            .cloned();
                        let message = match hint {
                            Some(h) => format!(
                                "<firewall> 的属性 `{}` 不会被读取（是否应为 `{h}`？属性名大小写敏感）。",
                                attr.name
                            ),
                            None => format!(
                                "<firewall> 的属性 `{}` 不在 ComputerLoader 的读取列表中（只读 level / solution / additionalTime），会被忽略。",
                                attr.name
                            ),
                        };
                        out.push(
                            diag(
                                "HN212",
                                Severity::Warning,
                                "confirmed",
                                "未知的 firewall 属性",
                                message,
                                doc.span(attr.value_range.unwrap_or(attr.name_range)),
                            )
                            .with_explain("ComputerLoader 对 <firewall> 用 MoveToAttribute(\"level\" / \"solution\" / \"additionalTime\") 读取；其它属性（如 time）不会生效。")
                            .with_sources(&["Hacknet/ComputerLoader.cs:311-343"]),
                        );
                    }
                }
            }

            let level = child
                .attr_value("level", &doc.text)
                .and_then(|v| v.trim().parse::<i64>().ok());
            let solution = child.attr_value("solution", &doc.text);
            let sol_chars = solution
                .as_deref()
                .map(|s| s.chars().count() as i64)
                .unwrap_or(0);
            let level_span = child
                .attr("level")
                .map(|a| doc.span(a.value_range.unwrap_or(a.name_range)))
                .unwrap_or_else(|| elem_name_span(doc, child));

            match level {
                Some(l) if l <= 0 => out.push(
                    diag(
                        "HN213",
                        Severity::Warning,
                        "confirmed",
                        "firewall level <= 0",
                        format!("level=\"{l}\"：ComputerLoader 只有 level > 0 才创建防火墙，等于这台机器没有防火墙。"),
                        level_span,
                    )
                    .with_explain("Firewall 的复杂度同时决定缺失 solution 时随机密码的长度（6 + level）。")
                    .with_sources(&["Hacknet/ComputerLoader.cs:313-343", "Hacknet/Firewall.cs:35-40"]),
                ),
                Some(l) if sol_chars > 0 && l < sol_chars => out.push(
                    diag(
                        "HN213",
                        Severity::Warning,
                        "heuristic",
                        "firewall level 小于 solution 字符数",
                        format!(
                            "level=\"{l}\"，但 solution=\"{}\" 有 {sol_chars} 个字符：写了 solution 时 solutionLength 直接取字符数，level 比它小会让玩家看到的等级与要敲的字符数不一致。建议 level >= {sol_chars}。",
                            solution.clone().unwrap_or_default()
                        ),
                        level_span,
                    )
                    .with_explain("Firewall(int complexity, string solution, ...) 中 solutionLength = solution.Length，level 只作为复杂度保存；社区约定 level >= 密码字符数。")
                    .with_sources(&["Hacknet/Firewall.cs:42-55", "Hacknet/ComputerLoader.cs:311-343"]),
                ),
                _ => {}
            }
        }
    }

    // Core node rules.
    let mut isp_nodes: Vec<usize> = Vec::new();
    for (idx, node) in project.nodes.iter().enumerate() {
        let root_span = node_root_span(project, node);
        if node.id_lower() == "ispcomp" {
            isp_nodes.push(idx);
            if !node.has_daemon("ispSystem") {
                out.push(
                    diag(
                        "HN202",
                        Severity::Error,
                        "confirmed",
                        "ispComp 缺少 ispSystem",
                        "ispComp Does not have an ISP Daemon on it!（CheckAndAssignCoreServer 检查 c.getDaemon(typeof(ISPDaemon)) == null 后抛 InvalidOperationException）",
                        root_span,
                    )
                    .with_explain("id=\"ispComp\" 的节点必须包含 <ispSystem /> 子标签，否则整个扩展加载失败。")
                    .with_sources(&["Hacknet.Extensions/ExtensionLoader.cs:194-200"]),
                );
            }
        }
        if node.id_lower() == "jmail" && !node.has_daemon("mailServer") {
            out.push(
                diag(
                    "HN211",
                    Severity::Warning,
                    "confirmed",
                    "jmail 节点没有 mailServer 子标签",
                    "id=\"jmail\" 但缺少 <mailServer> 时，CheckAndAssignCoreServer 不会把它绑定为 netMap.mailServer；同时 getComputer(\"jmail\") 非空又会让加载器跳过自动创建 jmail 的兜底逻辑。",
                    root_span,
                )
                .with_explain("建议给 jmail 节点补上 <mailServer .../>，或改掉它的 id。")
                .with_sources(&[
                    "Hacknet.Extensions/ExtensionLoader.cs:189-192",
                    "Hacknet.Extensions/ExtensionLoader.cs:57-66",
                ]),
            );
        }
    }

    if isp_nodes.len() > 1 {
        let first = &project.nodes[isp_nodes[0]];
        let message = format!(
            "工程中存在 {} 个 id=\"ispComp\" 的节点：CheckAndAssignCoreServer 会把除当前节点外第一个遇到的 ispComp 改名为 ispOriginalComp 并随机更换 IP，引用它的链接/任务可能因此断裂。",
            isp_nodes.len()
        );
        let related = isp_nodes[1..]
            .iter()
            .map(|&i| Related {
                span: node_root_span(project, &project.nodes[i]),
                message: format!("另一个 ispComp：{}", project.doc(project.nodes[i].doc).rel_path),
            })
            .collect();
        out.push(
            diag(
                "HN203",
                Severity::Warning,
                "confirmed",
                "重复的 ispComp 节点",
                message,
                node_root_span(project, first),
            )
            .with_related(related)
            .with_explain("源码里对旧节点执行 idName = \"ispOriginalComp\" 与 generateRandomIP()；这是游戏处理重复 ispComp 的隐式改名行为。")
            .with_sources(&["Hacknet.Extensions/ExtensionLoader.cs:201-208"]),
        );
    }

    // Duplicate ids / ips (based on explicitly written values only, so the
    // default "UNKNOWN" id does not create noise).
    let mut id_groups: std::collections::BTreeMap<String, Vec<usize>> = Default::default();
    let mut ip_groups: std::collections::BTreeMap<String, Vec<usize>> = Default::default();
    for (idx, node) in project.nodes.iter().enumerate() {
        let root = node_root(project, node);
        if root.attr("id").is_some() && !node.id_name.is_empty() {
            id_groups.entry(node.id_name.clone()).or_default().push(idx);
        }
        if let Some(ip) = &node.ip {
            if !ip.is_empty() {
                ip_groups.entry(ip.clone()).or_default().push(idx);
            }
        }
    }
    for (id, group) in &id_groups {
        if group.len() > 1 {
            emit_duplicate(
                project,
                out,
                "HN204",
                "重复的节点 id",
                &format!("节点 id `{id}` 被 {} 个节点使用", group.len()),
                "link / dlink / DelayHost 等通过 Programs.getComputer 解析，按 netMap 加载顺序返回第一个命中的节点；后续同 id 节点永远无法被名字解析到。",
                group,
                &["Hacknet/Programs.cs:1570-1580"],
            );
        }
    }
    for (ip, group) in &ip_groups {
        if group.len() > 1 {
            emit_duplicate(
                project,
                out,
                "HN205",
                "重复的节点 IP",
                &format!("IP `{ip}` 被 {} 个节点使用", group.len()),
                "按 IP 连接/查找时只会命中加载顺序中的第一个节点；任务的 target 与链接会指向错误的机器。",
                group,
                &["Hacknet/Programs.cs:1570-1580"],
            );
        }
    }

    // ExternalCounterpart and unresolved node references.
    for node in &project.nodes {
        let doc_for_ext = project.doc(node.doc);
        for ext in &node.externals {
            let id_ok = ext.id_attr.as_deref().map(|v| !v.trim().is_empty()).unwrap_or(false);
            let name_ok = ext.name_attr.as_deref().map(|v| !v.trim().is_empty()).unwrap_or(false);
            if !id_ok || !name_ok {
                out.push(
                    diag(
                        "HN210",
                        Severity::Warning,
                        "confirmed",
                        "ExternalCounterpart 属性不完整",
                        format!(
                            "ExternalCounterpart 需要 id（服务器名，经 getIPForServerName 派生 IP）与 name（端点 idName）；当前 id={} name={}",
                            if id_ok { "OK" } else { "缺失" },
                            if name_ok { "OK" } else { "缺失" }
                        ),
                        doc_for_ext.span(ext.range),
                    )
                    .with_explain("缺属性时游戏使用空字符串构造 ExternalCounterpart，导致外部端点无法正确匹配。")
                    .with_sources(&["Hacknet/ComputerLoader.cs:447-460"]),
                );
            }
        }

        for r in &node.refs {
            let doc = project.doc(node.doc);
            let span = doc.span(r.target_range);
            let phase_text = if r.phase == "immediate" {
                "节点加载时立即解析"
            } else {
                "postAllLoadedActions 阶段（全部节点加载完后）解析"
            };
            let is_layout = r.rel == "position_near";
            let empty = r.raw.is_empty();
            let resolution = if empty {
                Resolution { node: None, matched_by: None, duplicates: vec![] }
            } else {
                project.resolve_computer(&r.raw)
            };
            if empty || resolution.node.is_none() {
                let (what, consequence) = if is_layout {
                    ("positionNear", "游戏找不到目标时会跳过位置设置，节点停留在随机位置（仅影响布局，不是连接）。")
                } else {
                    ("节点引用", "游戏会静默忽略它：既不报错，也不会添加连接。")
                };
                let msg = if empty {
                    format!("<{}> 缺少 target（或为空）：{}", rel_tag_name(&r.rel), consequence)
                } else {
                    format!(
                        "<{} target=\"{}\"> 在工程内找不到 ip / idName / name 匹配的节点（{}）；{}",
                        rel_tag_name(&r.rel), r.raw, phase_text, consequence
                    )
                };
                let mut d = diag(
                    "HN209",
                    Severity::Warning,
                    "confirmed",
                    format!("未解析的{what}引用"),
                    msg,
                    span,
                )
                .with_explain(format!(
                    "解析规则：Programs.getComputer 按 netMap 加载顺序逐节点比较 ip / idName / name，返回首个命中；dlink / positionNear 的解析委托在 postAllLoadedActions 中执行。{}",
                    if is_layout { "positionNear 只设置 location。" } else { "" }
                ));
                if !resolution.duplicates.is_empty() {
                    let rel: Vec<Related> = resolution
                        .duplicates
                        .iter()
                        .map(|&i| Related {
                            span: node_root_span(project, &project.nodes[i]),
                            message: format!("同名/同 IP 的其它节点：{}", project.doc(project.nodes[i].doc).rel_path),
                        })
                        .collect();
                    d = d.with_related(rel);
                }
                out.push(d.with_sources(&reference_sources(&r.rel)));
            }
        }
    }
}

fn emit_duplicate(
    project: &Project,
    out: &mut Vec<Diagnostic>,
    code: &str,
    title: &str,
    message: &str,
    explain: &str,
    group: &[usize],
    sources: &[&str],
) {
    let primary = node_root_span(project, &project.nodes[group[1]]);
    let related: Vec<Related> = group
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != 1)
        .map(|(_, &idx)| Related {
            span: node_root_span(project, &project.nodes[idx]),
            message: format!("同值节点：{}", project.doc(project.nodes[idx].doc).rel_path),
        })
        .collect();
    out.push(
        diag(code, Severity::Warning, "confirmed", title, message, primary)
            .with_explain(explain)
            .with_related(related)
            .with_sources(sources),
    );
}

fn rel_tag_name(rel: &str) -> &str {
    match rel {
        "link" => "link",
        "dlink" => "dlink",
        "position_near" => "positionNear",
        other => other,
    }
}

fn reference_sources(rel: &str) -> Vec<&'static str> {
    match rel {
        "link" => vec!["Hacknet/ComputerLoader.cs:344-355", "Hacknet/Programs.cs:1570-1580"],
        "dlink" => vec!["Hacknet/ComputerLoader.cs:357", "Hacknet/Programs.cs:1570-1580"],
        "position_near" => vec!["Hacknet/ComputerLoader.cs:244-281", "Hacknet/Programs.cs:1570-1580"],
        _ => vec!["Hacknet/ComputerLoader.cs:236"],
    }
}

fn closest_known_tag(project: &Project, name: &str) -> Option<String> {
    let schema = &project.schema;
    let lower = name.to_ascii_lowercase();
    schema
        .node
        .tags
        .keys()
        .chain(schema.node.daemons.keys())
        .find(|k| k.to_ascii_lowercase() == lower)
        .cloned()
}

struct TextSpanFallback;
impl TextSpanFallback {
    fn start(doc: &Document) -> Span {
        doc.span(TextRange::new(0, 1.min(doc.text.len() as u32)))
    }
}

// ---------------------------------------------------------------------------
// Missions
// ---------------------------------------------------------------------------

fn check_missions(project: &Project, out: &mut Vec<Diagnostic>) {
    let schema = &project.schema;
    for doc in &project.docs {
        if doc.kind != DocKind::Mission {
            continue;
        }
        match doc.root() {
            Some(root) if root.name == schema.mission.root_tag => {}
            _ => {
                out.push(
                    diag(
                        "HN301",
                        Severity::Error,
                        "confirmed",
                        "任务文件根标签不是 mission",
                        "readMission 会一直 Read 直到 Name == \"mission\"；找不到时返回 null，该任务不会被加载。",
                        doc.root()
                            .map(|e| doc.span(e.name_range))
                            .unwrap_or_else(|| TextSpanFallback::start(doc)),
                    )
                    .with_explain("Missions 目录下的任务 XML 必须以 <mission> 为根。")
                    .with_sources(&["Hacknet/ComputerLoader.cs:1274-1281"]),
                );
            }
        }
    }

    for m in &project.missions {
        let doc = project.doc(m.doc);
        let root = doc.cst.element(m.elem);
        let root_span = elem_name_span(doc, root);

        if m.goals_elem.is_none() {
            out.push(
                diag(
                    "HN302",
                    Severity::Error,
                    "confirmed",
                    "任务缺少 goals",
                    "<goals> tag was not found where it was expected. It's either missing or out of order.",
                    root_span,
                )
                .with_explain("readMission 读取 <mission> 后会寻找 <goals> 或 <generationKeys>，找不到就抛 FormatException。")
                .with_sources(&["Hacknet/ComputerLoader.cs:1288-1298"]),
            );
        }
        if m.next_mission_elem.is_none() {
            out.push(
                diag(
                    "HN303",
                    Severity::Error,
                    "confirmed",
                    "任务缺少 nextMission",
                    "Could not find \"nextMission\" tag in mission file! This tag needs to exist!",
                    root_span,
                )
                .with_explain("readMission 在 goals 之后必须找到 nextMission（可以是 NONE），否则抛 FormatException。")
                .with_sources(&["Hacknet/ComputerLoader.cs:1716-1731"]),
            );
        }

        for goal in &m.goals {
            let goal_elem = doc.cst.element(goal.elem);
            let goal_span = elem_name_span(doc, goal_elem);
            let gt = goal.goal_type.to_ascii_lowercase();
            let mod_goal = project
                .mods
                .xml_tags
                .iter()
                .any(|t| t.kind == "Goal" && t.tag.eq_ignore_ascii_case(&goal.goal_type));
            if !mod_goal && (gt.is_empty() || !schema.mission.goal_types.iter().any(|t| *t == gt)) {
                out.push(
                    diag(
                        "HN304",
                        Severity::Warning,
                        "confirmed",
                        "未知的 goal type",
                        format!("goal type=\"{}\" 不在 readMission 的匹配列表中：游戏不会添加任何目标，也不会报错。", goal.goal_type),
                        goal_span,
                    )
                    .with_explain("常见 type：getstring / hasflag / filedeletion / filedownload / fileupload / filechange / clearfolder / sendemail / delay / adddegree / wipedegrees / getadmin / getadminpasswordstring / databaseentrychange。")
                    .with_sources(&["Hacknet/ComputerLoader.cs:1327-1650"]),
                );
            } else if gt == "clearfolder" || gt == "getadminpasswordstring" {
                let resolved = goal
                    .target
                    .as_deref()
                    .map(|t| project.resolve_computer(t).node.is_some())
                    .unwrap_or(false);
                if !resolved {
                    out.push(
                        diag(
                            "HN305",
                            Severity::Error,
                            "confirmed",
                            format!("goal(type={gt}) 的 target 节点不存在"),
                            format!(
                                "Error loading mission Goal \"{gt}\" — NullReferenceException: readMission 对此类 goal 直接访问 findComp(target).ip，target 缺失或解析不到节点时抛 FormatException，任务加载失败。"
                            ),
                            goal_span,
                        )
                        .with_explain("findComp 与 Programs.getComputer 同样按 ip / idName / name 解析。")
                        .with_sources(&["Hacknet/ComputerLoader.cs:1361-1395"]),
                    );
                }
            }
        }

        if !m.has_attachments_close_text {
            out.push(
                diag(
                    "HN307",
                    Severity::Warning,
                    "official_test",
                    "缺少 </attachments> 字面量",
                    "File does not contain attachments tag at the end of the email! It needs to be there!（官方 Run Verification Tests 的纯文本检查会报错）",
                    root_span,
                )
                .with_explain("ExtensionTests.TestExtensionMission 直接对文件全文执行 Contains(\"</attachments>\")；注释里的字面量也会让它通过。运行时 XmlReader 未必要求该段，但官方体检会判失败。")
                .with_sources(&["Hacknet.Misc/ExtensionTests.cs:173-177"]),
            );
        }

        if let Some(next_val) = m.next_mission.as_deref() {
            let v = next_val.trim();
            if !v.is_empty() && v != "NONE" {
                let basename = v.rsplit(['/', '\\']).next().unwrap_or(v);
                let found = project.docs.iter().any(|d| {
                    let rel = d.rel_path.as_str();
                    rel.eq_ignore_ascii_case(v)
                        || rel.ends_with(&format!("/{}", v.trim_start_matches('/')))
                        || rel
                            .rsplit('/')
                            .next()
                            .map(|f| f.eq_ignore_ascii_case(basename))
                            .unwrap_or(false)
                });
                if !found {
                    out.push(
                        diag(
                            "HN308",
                            Severity::Warning,
                            "heuristic",
                            "nextMission 指向的任务文件不存在",
                            format!("nextMission=`{v}` 在本工程 Missions 中找不到对应文件；任务完成切换时可能读取失败。"),
                            m.next_mission_elem
                                .map(|id| elem_name_span(doc, doc.cst.element(id)))
                                .unwrap_or(root_span),
                        )
                        .with_explain("nextMission 按任务目录规则解析（NONE 表示没有下一任务）。")
                        .with_sources(&["Hacknet/ComputerLoader.cs:1723-1745"]),
                    );
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// ConditionalActions
// ---------------------------------------------------------------------------

fn check_conditional_actions(project: &Project, out: &mut Vec<Diagnostic>) {
    let schema = &project.schema;
    for doc in &project.docs {
        if doc.kind != DocKind::ConditionalActions {
            continue;
        }
        let root = match doc.root() {
            Some(r) if r.name == schema.conditional_actions_root => r,
            other => {
                let span = other
                    .map(|e| doc.span(e.name_range))
                    .unwrap_or_else(|| TextSpanFallback::start(doc));
                out.push(
                    diag(
                        "HN401",
                        Severity::Error,
                        "confirmed",
                        "ConditionalActions 根标签错误",
                        format!(
                            "Unexpected end of file trying to deserialize Runnable Conditional Actions!（期望根标签 <{}>）",
                            schema.conditional_actions_root
                        ),
                        span,
                    )
                    .with_explain("RunnableConditionalActions.Deserialize 会一直读到 Name == \"ConditionalActions\" 才继续，否则到 EOF 抛 FormatException。")
                    .with_sources(&["Hacknet/RunnableConditionalActions.cs:47-74"]),
                );
                continue;
            }
        };
        let src = &doc.text;

        for &cond_id in &root.children {
            let cond = doc.cst.element(cond_id);
            let cond_spec = schema.conditions.get(&cond.name);
            if cond_spec.is_none() && find_mod_tag(project, &cond.name).is_some() {
                // Pathfinder 模组通过 [Condition]/[Action] 注册的自定义条件/动作标签。
                continue;
            }
            if cond_spec.is_none() {
                let (message, title) = if schema.is_unregistered_condition(&cond.name) {
                    (
                        format!(
                            "条件 <{}> 未在 SerializableCondition.Deserialize 的注册表中（只注册了 OnAdminGained / OnConnect / HasFlags / Instantly / OnDisconnect 五个）。同名类存在但字典里没有它，加载到此处会读不到已知标签并在 EOF 抛 \"Unexpected end of file!\"。",
                            cond.name
                        ),
                        "条件标签未注册（含 DoesNotHaveFlags）",
                    )
                } else {
                    (
                        format!(
                            "条件标签 <{}> 未在 SerializableCondition.Deserialize 注册；反序列化会跳过它并最终抛 \"Unexpected end of file!\"。",
                            cond.name
                        ),
                        "未知/未注册的条件标签",
                    )
                };
                out.push(
                    diag(
                        "HN402",
                        Severity::Error,
                        "confirmed",
                        title,
                        message,
                        elem_name_span(doc, cond),
                    )
                    .with_explain("条件集只能直接使用 5 个已注册条件标签；动作必须是条件元素的直接子元素。")
                    .with_sources(&[
                        "Hacknet/SerializableCondition.cs:40-47",
                        "Hacknet/RunnableConditionalActions.cs:52-76",
                    ]),
                );
                continue;
            }
            let spec = cond_spec.unwrap();
            check_tag_attrs(project, doc, cond, spec, "条件", out);

            if cond.name == "Instantly" {
                if cond
                    .attr_value("needsMissionComplete", src)
                    .map(|v| v.trim().eq_ignore_ascii_case("true"))
                    .unwrap_or(false)
                {
                    out.push(
                        diag(
                            "HN410",
                            Severity::Warning,
                            "confirmed",
                            "Instantly needsMissionComplete 的空引用风险",
                            "SCInstantly.Check 在 needsMissionComplete=true 时直接调用 ((OS)os_obj).currentMission.isComplete()，没有判空；若此时尚未加载任务（例如 StartingActions 在启动任务邮件之前加载），会抛 NullReferenceException。",
                            elem_name_span(doc, cond),
                        )
                        .with_explain("StartActions 的 LoadIntoOS 会在扩展加载阶段立刻 Update(0)，而启动任务是在下一帧才读取并赋给 currentMission。")
                        .with_sources(&[
                            "Hacknet/SCInstantly.cs:9-16",
                            "Hacknet.Extensions/ExtensionLoader.cs:120-128",
                        ]),
                    );
                }
            }

            for &act_id in &cond.children {
                let act = doc.cst.element(act_id);
                check_action(project, doc, act, out);
            }
        }
    }
}

/// 查找扩展 `Plugins` 模组声明的 XML 标签（Pathfinder Meta.Load 特性）。
fn find_mod_tag<'a>(project: &'a Project, name: &str) -> Option<&'a hnx_mod::ModXmlTag> {
    project.mods.xml_tags.iter().find(|t| t.tag == name)
}

fn check_tag_attrs(
    project: &Project,
    doc: &Document,
    elem: &Element,
    spec: &TagSpec,
    kind: &str,
    out: &mut Vec<Diagnostic>,
) {
    let src = &doc.text;
    for attr in &elem.attrs {
        if !spec.attrs.contains_key(&attr.name) {
            let hint = spec
                .attrs
                .keys()
                .find(|k| k.eq_ignore_ascii_case(&attr.name))
                .cloned();
            let message = match hint {
                Some(h) => format!(
                    "{kind} <{}> 的属性 `{}` 无法被识别：XmlReader.MoveToAttribute 区分大小写，是否应为 `{h}`？",
                    elem.name, attr.name
                ),
                None => format!(
                    "{kind} <{}> 的属性 `{}` 不在其反序列化器读取列表中，会被忽略（静默取默认值）。",
                    elem.name, attr.name
                ),
            };
            out.push(
                diag(
                    "HN405",
                    Severity::Warning,
                    "confirmed",
                    "未知或大小写错误的属性",
                    message,
                    doc.span(attr.value_range.unwrap_or(attr.name_range)),
                )
                .with_explain("条件/动作的 DeserializeFromReader 通过 MoveToAttribute(\"精确名称\") 读取属性，大小写写错即被忽略。")
                .with_sources(&["Hacknet/SerializableAction.cs:59-87"]),
            );
        }
    }
    for (attr_name, attr_spec) in &spec.attrs {
        if attr_spec.required && !non_empty_attr(elem, attr_name, src) {
            let msg = match (elem.name.as_str(), attr_name.as_str()) {
                ("RunFunction", "FunctionName") => {
                    "Invalid function name：FunctionName 缺失或为空白时，SARunFunction.DeserializeFromReader 抛 FormatException。".to_string()
                }
                ("AddConditionalActions", "Filepath") => {
                    "Invalid Filepath：Filepath 缺失或为空白时，SAAddConditionalActions.DeserializeFromReader 抛 FormatException。".to_string()
                }
                _ => format!(
                    "{kind} <{}> 缺少必需属性 `{attr_name}`（游戏读取该属性失败后会使用默认值或直接异常）。",
                    elem.name
                ),
            };
            out.push(
                diag(
                    "HN404",
                    Severity::Error,
                    "confirmed",
                    "缺少必需属性",
                    msg,
                    elem_name_span(doc, elem),
                )
                .with_explain("必需属性由 rules/SCHEMA.json 标注，并逐条对应反序列化器里的非空校验。")
                .with_sources(&["Hacknet/SerializableAction.cs:59-87"]),
            );
        }
    }
    let _ = project;
}

fn check_action(project: &Project, doc: &Document, act: &Element, out: &mut Vec<Diagnostic>) {
    let schema = &project.schema;
    let src = &doc.text;

    let spec = match schema.actions.get(&act.name) {
        Some(s) => s,
        None => {
            // Pathfinder 模组通过 [Action] 注册的自定义动作标签。
            if find_mod_tag(project, &act.name).is_some() {
                return;
            }
            let hint = schema
                .actions
                .keys()
                .find(|k| k.eq_ignore_ascii_case(&act.name))
                .cloned();
            let message = match hint {
                Some(h) => format!(
                    "动作标签 <{}> 不在 SerializableAction.Deserialize 的 26 个注册标签中（是否应为 <{h}>？大小写敏感）；反序列化会跳过并最终抛 \"Unexpected end of file!\"。",
                    act.name
                ),
                None => format!(
                    "动作标签 <{}> 不在 SerializableAction.Deserialize 的注册表中；反序列化会跳过并最终抛 \"Unexpected end of file!\"。",
                    act.name
                ),
            };
            out.push(
                diag(
                    "HN403",
                    Severity::Error,
                    "confirmed",
                    "未知/未注册的动作标签",
                    message,
                    elem_name_span(doc, act),
                )
                .with_explain("已注册动作见 rules/SCHEMA.json 的 actions 表（由 SerializableAction.cs:62-87 核对）。")
                .with_sources(&["Hacknet/SerializableAction.cs:59-87"]),
            );
            return;
        }
    };

    check_tag_attrs(project, doc, act, spec, "动作", out);

    // Delay / DelayHost handling shared by every delayed action.
    if let Some(delay_raw) = act.attr_value("Delay", src) {
        match delay_raw.trim().parse::<f64>() {
            Err(_) => {
                out.push(
                    diag(
                        "HN411",
                        Severity::Error,
                        "confirmed",
                        "Delay 不是数字",
                        format!("Delay=\"{}\" 无法被 ReadContentAsFloat 解析，反序列化会抛 FormatException。", delay_raw.trim()),
                        attr_span(doc, act, "Delay"),
                    )
                    .with_explain("ReadContentAsFloat 使用 invariant culture 解析浮点数。")
                    .with_sources(&["Hacknet/SerializableAction.cs:62-87"]),
                );
            }
            Ok(delay) if delay > 0.0 => {
                // AddIRCMessage has no DelayHost attribute: it reuses TargetComp
                // as the delay host (SAAddIRCMessage.Trigger).
                let host_attr = if act.name == "AddIRCMessage" {
                    "TargetComp"
                } else {
                    "DelayHost"
                };
                let host = act
                    .attr_value(host_attr, src)
                    .map(|v| v.trim().to_string())
                    .unwrap_or_default();
                if host.is_empty() {
                    out.push(
                        diag(
                            "HN406",
                            Severity::Error,
                            "confirmed",
                            format!("<{}> 设置了 Delay 但没有 {}", act.name, host_attr),
                            format!("Delay > 0 时需要 {} 指向带延迟能力的节点；缺失时 Programs.getComputer(..., null) 返回 null，Trigger 抛出 NullReferenceException。", host_attr),
                            attr_span(doc, act, "Delay"),
                        )
                        .with_explain("延迟动作不会立即执行：先找宿主节点，再取该节点的 IRCDaemon / DLCHubServer / FastActionHost 的 DelayedActions 入队。AddIRCMessage 的宿主字段是 TargetComp，其余延迟动作使用 DelayHost。")
                        .with_sources(&[
                            "Hacknet/SAAddConditionalActions.cs:13-31",
                            "Hacknet/SAAddIRCMessage.cs:21-56",
                            "Hacknet/DelayableActionSystem.cs:129-144",
                        ]),
                    );
                } else {
                    let resolution = project.resolve_computer(&host);
                    match resolution.node {
                        None => {
                            out.push(
                                diag(
                                    "HN406",
                                    Severity::Error,
                                    "confirmed",
                                    format!("<{}> 的 {} 找不到节点", act.name, host_attr),
                                    format!(
                                        "{host_attr}=\"{host}\" 在工程内解析不到节点；运行期 Trigger 会抛 NullReferenceException(\"Computer ... could not be found as ...\")。"
                                    ),
                                    attr_span(doc, act, host_attr),
                                )
                                .with_explain("DelayHost 使用 Programs.getComputer 解析（ip / idName / name 首命中）。")
                                .with_sources(&[
                                    "Hacknet/SAAddConditionalActions.cs:22-28",
                                    "Hacknet/Programs.cs:1570-1580",
                                ]),
                            );
                        }
                        Some(idx) => {
                            let host_node = &project.nodes[idx];
                            let ok = schema
                                .delayable_daemon_tags
                                .iter()
                                .any(|d| host_node.has_daemon(d));
                            if !ok {
                                out.push(
                                    diag(
                                        "HN407",
                                        Severity::Error,
                                        "confirmed",
                                        format!("<{}> 的延迟宿主节点不支持延迟动作", act.name),
                                        format!(
                                            "{host_attr}=`{host}` 对应的节点 {} 没有 IRCDaemon 或 FastActionHost 子标签；运行期 FindDelayableActionSystemOnComputer 会抛 InvalidOperationException(\"Target computer ... does not contain a Daemon that supports delayable actions\")。",
                                            project.doc(host_node.doc).rel_path
                                        ),
                                        attr_span(doc, act, host_attr),
                                    )
                                    .with_explain("可承载延迟队列的 Daemon 只有 IRCDaemon、DLCHubServer、FastActionHost；其中可通过节点 XML 添加的是 IRCDaemon 与 FastActionHost。")
                                    .with_sources(&["Hacknet/DelayableActionSystem.cs:129-144"]),
                                );
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    if act.name == "KillExe" {
        let exe = act.attr_value("ExeName", src).unwrap_or_default();
        if exe.trim() == "*" {
            out.push(
                diag(
                    "HN408",
                    Severity::Warning,
                    "confirmed",
                    "KillExe(\"*\") 会结束所有进程",
                    "SAKillExe 遇到 ExeName=\"*\" 会把字段改成空串，然后对每个 exe 判断 name.Contains(\"\")（恒为 true），最终把所有运行中的程序都标记为退出。",
                    attr_span(doc, act, "ExeName"),
                )
                .with_explain("如果确实想清空所有进程，这种写法有效但过于粗暴；建议改用具体进程名。")
                .with_sources(&["Hacknet/SAKillExe.cs:17-31"]),
            );
        }
    }
}

// ---------------------------------------------------------------------------
// addRank without faction (test-pass vs runtime-crash)
// ---------------------------------------------------------------------------

struct AddRankSite {
    span: Span,
    label: String,
}

fn check_add_rank(project: &Project, out: &mut Vec<Diagnostic>) {
    let mut sites: Vec<AddRankSite> = Vec::new();
    let mut set_faction_used = false;

    for doc in &project.docs {
        let src = &doc.text;
        for elem in &doc.cst.elements {
            match elem.name.as_str() {
                "RunFunction" => {
                    if let Some(fn_name) = elem.attr_value("FunctionName", src) {
                        let name = fn_name.trim();
                        if name == "addRank" || name == "addRankSilent" {
                            sites.push(AddRankSite {
                                span: attr_span(doc, elem, "FunctionName"),
                                label: format!("RunFunction({name})"),
                            });
                        }
                        if name.starts_with("setFaction:") {
                            set_faction_used = true;
                        }
                    }
                }
                "missionStart" | "missionEnd" => {
                    let text = elem.text(src);
                    let name = text.trim();
                    if name == "addRank" || name == "addRankSilent" {
                        sites.push(AddRankSite {
                            span: doc.span(elem.name_range),
                            label: format!("{} {name}", elem.name),
                        });
                    }
                    if name.starts_with("setFaction:") {
                        set_faction_used = true;
                    }
                }
                _ => {}
            }
        }
    }
    if sites.is_empty() {
        return;
    }
    let declared_factions = !project.info.factions.is_empty()
        || project.docs.iter().any(|d| d.kind == DocKind::Faction);
    if declared_factions {
        return;
    }

    for site in &sites {
        let (severity, confidence, message) = if set_faction_used {
            (
                Severity::Warning,
                "heuristic",
                format!(
                    "{} 会调用 addRank，但 ExtensionInfo 没有声明任何 <Faction> 文件；工程里虽出现了 setFaction: 调用，若它指向不存在的阵营，正常模式仍会在 os.currentFaction.addValue 处空引用。",
                    site.label
                ),
            )
        } else {
            (
                Severity::Error,
                "confirmed",
                format!(
                    "{} 会调用 addRank/addRankSilent，但工程未通过 <Faction> 声明任何 Faction，也没有任何 setFaction: 调用；正常模式下 os.currentFaction 为 null，执行 os.currentFaction.addValue 会抛 NullReferenceException。注意条件 `!OS.TestingPassOnly || os.currentFaction != null` 在 VerificationTests 模式下为 false 会跳过，所以官方测试可能通过而进游戏崩溃。",
                    site.label
                ),
            )
        };
        out.push(
            diag(
                "HN409",
                severity,
                confidence,
                "addRank 在无 Faction 时运行期空引用",
                message,
                site.span.clone(),
            )
            .with_explain("MissionFunctions.runCommand 的 addRank / addRankSilent 分支正常模式总会进入 `os.currentFaction.addValue(value, os)`；只有 TestingPassOnly 且 currentFaction==null 时才会走跳过分支。")
            .with_sources(&[
                "Hacknet/MissionFunctions.cs:27-31",
                "Hacknet/MissionFunctions.cs:51-56",
                "Hacknet.Extensions/ExtensionLoader.cs:83-98",
            ]),
        );
    }
}

// ---------------------------------------------------------------------------
// Flag dead-ends
// ---------------------------------------------------------------------------

fn check_flags(project: &Project, out: &mut Vec<Diagnostic>) {
    let usage = project.flag_usage();
    for (flag, spans) in &usage.readers {
        if !usage.writers.contains_key(flag) {
            let primary = spans[0].clone();
            let related = spans[1..]
                .iter()
                .map(|s| Related {
                    span: s.clone(),
                    message: "另一个读取点".to_string(),
                })
                .collect();
            out.push(
                diag(
                    "HN601",
                    Severity::Warning,
                    "heuristic",
                    "条件读取的 flag 没有任何写入点",
                    format!("flag `{flag}` 被 HasFlags / OnConnect requiredFlags 读取，但全工程找不到 addFlags:{flag}（或 missionStart/missionEnd 中的 addFlags:…）；该条件可能永远不会成立。"),
                    primary,
                )
                .with_related(related)
                .with_explain("flag 写入点目前识别：RunFunction FunctionName=\"addFlags:…\"，以及 missionStart/missionEnd 文本命令 addFlags:…。若 flag 由游戏本体或其他系统写入，可忽略本提示。")
                .with_sources(&["Hacknet/MissionFunctions.cs:59-72"]),
            );
        }
    }
    for (flag, spans) in &usage.writers {
        if usage.readers.contains_key(flag) {
            continue;
        }
        out.push(
            diag(
                "HN602",
                Severity::Info,
                "heuristic",
                "flag 只有写入没有读取",
                format!("flag `{flag}` 被写入但没有被任何 HasFlags / OnConnect 读取；可能是未接上的任务断点，或仅作为成就/调试标记。"),
                spans[0].clone(),
            )
            .with_explain("用于发现任务逻辑断头路（写入后没有后续条件/任务分支消费它）。")
            .with_sources(&["Hacknet/MissionFunctions.cs:59-72", "Hacknet/SCHasFlags.cs:13-26"]),
        );
    }
}

// ---------------------------------------------------------------------------
// 静默失败专项（HN5xx）：游戏不报错但也不生效的写法
// ---------------------------------------------------------------------------

const BUILTIN_THEME_ENUM: &[&str] = &[
    "TerminalOnlyBlack",
    "HacknetBlue",
    "HacknetTeal",
    "HacknetYellow",
    "HackerGreen",
    "HacknetWhite",
    "HacknetPurple",
    "HacknetMint",
    "Colamaeleon",
    "GreenCompact",
    "Riptide",
    "Riptide2",
];

/// 从文本里提取 `#TOKEN#` 形式的占位符（跳过 `#RGB`/`#RRGGBB` 颜色值）。
fn extract_tokens(s: &str) -> Vec<(usize, usize, &str)> {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != b'#' {
            i += 1;
            continue;
        }
        let start = i;
        let mut j = i + 1;
        while j < bytes.len() && bytes[j] != b'#' && j - start <= 41 {
            let b = bytes[j];
            if !(b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
                break;
            }
            j += 1;
        }
        if j < bytes.len() && bytes[j] == b'#' && j > start + 1 {
            let inner = &s[start + 1..j];
            let is_hex_color = (3..=8).contains(&inner.len())
                && inner.bytes().all(|b| b.is_ascii_hexdigit());
            let looks_like_token = inner.as_bytes()[0].is_ascii_uppercase()
                && !is_hex_color
                && inner != "PLAYERLOCATION"; // 由游戏特殊处理，不作过滤
            if looks_like_token && !inner.bytes().all(|b| b.is_ascii_digit()) {
                out.push((start, j + 1, inner));
            }
            i = j + 1;
            continue;
        }
        i += 1;
    }
    out
}

fn check_silent_failures(project: &Project, out: &mut Vec<Diagnostic>) {
    use hnx_schema::builtins;

    // 模组注册的自定义 `#代号#` 也算合法占位符。
    let mod_codes: std::collections::BTreeSet<String> = project
        .mods
        .mods
        .iter()
        .flat_map(|m| m.exes.iter())
        .filter(|e| !e.code.is_empty())
        .map(|e| e.code.clone())
        .collect();

    // HN110：Name 含文件夹非法字符（GetFoldersafeName 会改写目录名）。
    if let Some(info_id) = project.extension_info_doc {
        let doc = project.doc(info_id);
        if let Some(name) = project.info.name.as_deref() {
            if name
                .chars()
                .any(|c| matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control())
            {
                if let Some(root) = doc.root() {
                    out.push(
                        diag(
                            "HN110",
                            Severity::Warning,
                            "confirmed",
                            "Name 含有文件夹非法字符",
                            format!("扩展名 `{name}` 含 < > : \" / \\ | ? * 或控制字符；ExtensionInfo.GetFoldersafeName 会改写生成的文件夹名，可能与你预期的目录名不同。"),
                            elem_name_span(doc, root),
                        )
                        .with_explain("GetFoldersafeName 把空格替换为下划线，并删除文件名非法字符。")
                        .with_sources(&["Hacknet.Extensions/ExtensionInfo.cs:283"]),
                    );
                }
            }
        }
    }

    for doc in &project.docs {
        let src = &doc.text;
        let is_xml = matches!(
            doc.kind,
            DocKind::Node
                | DocKind::Mission
                | DocKind::ConditionalActions
                | DocKind::Theme
                | DocKind::Faction
                | DocKind::People
                | DocKind::ExtensionInfo
                | DocKind::WebPage
                | DocKind::Unknown
        );
        if !is_xml {
            continue;
        }
        // 主题文件里的 #RRGGBB 颜色值不参与占位符扫描。
        let scan_tokens = doc.kind != DocKind::Theme;
        let mut reported: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();

        // 标签/属性名首尾空白（VSIX 提示清单里 `ConditionalActions.OnAdminGained ` 这类错误）。
        for el in &doc.cst.elements {
            if el.name != el.name.trim() {
                out.push(
                    diag(
                        "HN507",
                        Severity::Warning,
                        "confirmed",
                        "标签名带有首尾空白",
                        format!("标签名 `<{}>` 含首尾空白（可能来自模板/复制）；XmlReader 读取 `Name` 时不会自动 trim，条件/动作会识别失败。", el.name),
                        doc.span(el.name_range),
                    )
                    .with_explain("标签名必须精确匹配；尾随空格会让它变成未知标签。")
                    .with_sources(&["Hacknet/SerializableAction.cs:59-87"]),
                );
            }
            for a in &el.attrs {
                if a.name != a.name.trim() {
                    out.push(
                        diag(
                            "HN507",
                            Severity::Warning,
                            "confirmed",
                            "属性名带有首尾空白",
                            format!("属性名 `{}` 含首尾空白；XmlReader.MoveToAttribute 精确匹配属性名，该属性会被忽略。", a.name),
                            doc.span(a.name_range),
                        )
                        .with_explain("属性名不得带空格。")
                        .with_sources(&["Hacknet/SerializableAction.cs:59-87"]),
                    );
                }
            }

            // HN504：SwitchToTheme 目标不存在（游戏会在终端报 ERROR LOADING X-SERVER 并生成 xserver_error.txt）。
            if el.name == "SwitchToTheme" {
                if let Some(v) = el.attr_value("ThemePathOrName", src) {
                    let t = v.trim();
                    let builtin = BUILTIN_THEME_ENUM.iter().any(|n| n.eq_ignore_ascii_case(t));
                    let file_ok = !t.is_empty() && project.root.join(t.replace('/', std::path::MAIN_SEPARATOR_STR)).is_file();
                    if !t.is_empty() && !builtin && !file_ok {
                        out.push(
                            diag(
                                "HN504",
                                Severity::Warning,
                                "confirmed",
                                "SwitchToTheme 目标主题不存在",
                                format!("ThemePathOrName=`{t}` 既不是内置主题枚举名，也不是扩展目录下存在的主题文件；触发时游戏不会切换主题（会在终端打印 ERROR LOADING X-SERVER）。"),
                                doc.span(el.attr_value_range("ThemePathOrName").unwrap_or(el.name_range)),
                            )
                            .with_explain("内置主题名必须与 OSTheme 枚举一致（如 HackerGreen / HacknetBlue），自定义主题写相对扩展根目录的文件路径。")
                            .with_sources(&["Hacknet/SASwitchToTheme.cs:13-45", "Hacknet/OSTheme.cs:3-18"]),
                        );
                    }
                }
            }

            // HN505：AddAsset 目标目录必须已存在。
            if el.name == "AddAsset" {
                if let Some(fp) = el.attr_value("TargetFolderpath", src) {
                    let p = fp.trim().trim_matches('/');
                    if !matches!(p, "home" | "bin" | "sys" | "log") {
                        out.push(
                            diag(
                                "HN505",
                                Severity::Warning,
                                "confirmed",
                                "AddAsset 目标目录不是标准文件夹",
                                format!("TargetFolderpath=`{}` 不是 home / bin / sys / log 之一；Programs.getFolderAtPath 找不到时返回 null，触发会抛 NullReferenceException。", fp.trim()),
                                doc.span(el.attr_value_range("TargetFolderpath").unwrap_or(el.name_range)),
                            )
                            .with_explain("AddAsset 只会往目标节点已存在的文件夹里放文件；通常写 home 或 bin。")
                            .with_sources(&["Hacknet/SAAddAsset.cs:15-27"]),
                        );
                    }
                }
            }

            // HN502：内置 exe 文件名与内容不匹配。
            let name_attr = if el.name == "file" || el.name == "encryptedFile" {
                el.attr_value("name", src)
            } else {
                None
            };
            if let Some(name_val) = name_attr {
                let name = name_val.trim();
                if let Some(e) = builtins::exe_by_name(name) {
                    let content = el.text(src);
                    let toks = extract_tokens(&content);
                    let has_expected = toks.iter().any(|(_, _, t)| *t == e.token);
                    if !has_expected {
                        let other = toks
                            .iter()
                            .find(|(_, _, t)| {
                                builtins::token_info(t)
                                    .map(|ti| ti.kind == "exe" && ti.token != e.token)
                                    .unwrap_or(false)
                            })
                            .map(|(_, _, t)| *t);
                        let msg = match other {
                            Some(o) => format!("文件名 `{name}` 对应占位符 `{}`，但内容写的是 `#{o}#`；加载后文件内容会变成另一个程序，文件名与内容不一致。", e.token),
                            None => format!("文件名 `{name}` 是游戏内置 exe，但内容没有写占位符 `{}`；加载后它只是普通文本文件，玩家无法运行。", e.token),
                        };
                        out.push(
                            diag(
                                "HN502",
                                Severity::Warning,
                                "confirmed",
                                "内置 exe 文件名与内容不匹配",
                                msg,
                                doc.span(el.name_range),
                            )
                            .with_explain("游戏按内容识别 exe（PortExploits.GetExeNameForData 先比对程序数据再比对文件名）；内容必须写对应 `#XXX#` 才会被替换成真实程序。")
                            .with_sources(&["Hacknet/PortExploits.cs:45-282", "Hacknet/ComputerLoader.cs:1995-2047"]),
                        );
                    }
                }
            }

            // 属性值里的 #占位符#：未知的不会被替换（HN501）。
            if scan_tokens {
                for a in &el.attrs {
                    let Some(range) = a.value_range else { continue };
                    let raw = &src[range.start as usize..range.end as usize];
                    for (s, e, tok) in extract_tokens(raw) {
                        if builtins::token_info(&format!("#{tok}#")).is_some() || mod_codes.contains(&format!("#{tok}#")) {
                            continue;
                        }
                        if !reported.insert(tok.to_string()) {
                            continue;
                        }
                        out.push(
                            diag(
                                "HN501",
                                Severity::Warning,
                                "confirmed",
                                "未知的 #占位符# 不会被替换",
                                format!("`#{tok}#` 不在内置替换表与已安装模组的 `#代号#` 中；`ComputerLoader.filter()` 不会替换它，玩家会直接看到字面量。"),
                                doc.span(TextRange::new(range.start + s as u32, range.start + e as u32)),
                            )
                            .with_explain("可用占位符见内置真值表（#SSH_CRACK# / #PLAYERNAME# / #GREEN_THEME# 等）；拼写错误不会报错。")
                            .with_sources(&["Hacknet/ComputerLoader.cs:1995-2047"]),
                        );
                    }
                }
            }
        }

        // 元素文本里的 #占位符#（file 内容 / 邮件正文 / posting 等）。
        if scan_tokens {
            for el in &doc.cst.elements {
                if !el.children.is_empty() || el.self_closing {
                    continue;
                }
                let inner = el.inner(src);
                if !inner.contains('#') {
                    continue;
                }
                let base = el.open_end;
                for (s, e, tok) in extract_tokens(inner) {
                    if builtins::token_info(&format!("#{tok}#")).is_some() || mod_codes.contains(&format!("#{tok}#")) {
                        continue;
                    }
                    if !reported.insert(tok.to_string()) {
                        continue;
                    }
                    out.push(
                        diag(
                            "HN501",
                            Severity::Warning,
                            "confirmed",
                            "未知的 #占位符# 不会被替换",
                            format!("`#{tok}#` 不在内置替换表与已安装模组的 `#代号#` 中；加载时原样保留，玩家会看到字面量。"),
                            doc.span(TextRange::new(base + s as u32, base + e as u32)),
                        )
                        .with_explain("可用占位符见内置真值表（#SSH_CRACK# / #PLAYERNAME# / #GREEN_THEME# 等）；拼写错误不会报错。")
                        .with_sources(&["Hacknet/ComputerLoader.cs:1995-2047"]),
                    );
                }
            }
        }
    }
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

    fn codes(report: &DiagReport) -> Vec<&str> {
        report.diagnostics.iter().map(|d| d.code.as_str()).collect()
    }

    fn base_project(dir: &Path) {
        write(dir, "ExtensionInfo.xml", "<HacknetExtension><Name>Test Extension</Name><StartingMission>Missions/M.xml</StartingMission></HacknetExtension>");
        write(
            dir,
            "Nodes/PlayerComp.xml",
            r##"<Computer id="playerComp" name="#PLAYERNAME# Workstation" security="3" allowsDefaultBootModule="true" type="empty">
                 <ports>21, 22</ports>
                 <proxy time="-1" />
                 <portsForCrack val="101" />
                 <trace time="300" />
               </Computer>"##,
        );
        write(
            dir,
            "Missions/M.xml",
            r#"<mission id="m1" activeCheck="false"><goals><goal type="getstring" target="DependableSkeleton" /></goals>
               <nextMission IsSilent="false">NONE</nextMission>
               <email><sender>s</sender><subject>x</subject><body>b</body><attachments></attachments></email>
               </mission>"#,
        );
    }

    #[test]
    fn clean_template_has_no_errors() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "ExtensionInfo.xml",
            "<HacknetExtension><Name>Test Extension</Name><StartingMission>Missions/M.xml</StartingMission>\
             <StartingActions>Actions/Start.xml</StartingActions>\
             <StartingVisibleNodes>playerComp</StartingVisibleNodes></HacknetExtension>",
        );
        write(
            dir.path(),
            "Nodes/PlayerComp.xml",
            r#"<Computer id="playerComp" name="Workstation" type="empty"><ports>21, 22</ports><portsForCrack val="101"/></Computer>"#,
        );
        write(dir.path(), "Actions/Start.xml", "<ConditionalActions><Instantly><RunFunction FunctionName=\"addFlags:booted\" FunctionValue=\"0\"/></Instantly></ConditionalActions>");
        write(
            dir.path(),
            "Missions/M.xml",
            r#"<mission id="m1"><goals><goal type="getstring" target="x"/></goals><nextMission IsSilent="false">NONE</nextMission><email><attachments></attachments></email></mission>"#,
        );
        let project = Project::load(dir.path(), Schema::embedded());
        let report = analyze(&project);
        assert_eq!(report.summary.errors, 0, "diagnostics: {:#?}", report.diagnostics);
    }

    #[test]
    fn detects_logo_jpg_and_starting_mission_none_false_positive() {
        let dir = tempfile::tempdir().unwrap();
        base_project(dir.path());
        fs::write(dir.path().join("Logo.jpg"), b"jpg").unwrap();
        fs::write(
            dir.path().join("ExtensionInfo.xml"),
            "<HacknetExtension><Name>Test</Name><StartingMission>NONE</StartingMission></HacknetExtension>",
        )
        .unwrap();
        let project = Project::load(dir.path(), Schema::embedded());
        let report = analyze(&project);
        let cs = codes(&report);
        assert!(cs.contains(&"HN103"), "expected Logo.jpg error, got {:?}", cs);
        let none_diag = report
            .diagnostics
            .iter()
            .find(|d| d.code == "HN105")
            .expect("StartingMission=NONE info should exist");
        assert_eq!(none_diag.severity, Severity::Info);
        assert_eq!(none_diag.confidence, "official_test");
        assert!(!cs.contains(&"HN104"), "NONE must not be reported as missing mission file");
        assert!(dir.path().join("Logo.jpg").exists());
    }

    #[test]
    fn detects_core_node_and_unsafe_condition_rules() {
        let dir = tempfile::tempdir().unwrap();
        base_project(dir.path());
        write(
            dir.path(),
            "Nodes/ISP.xml",
            r#"<Computer id="ispComp" name="ISP" type="empty"><portsForCrack val="3"/></Computer>"#,
        );
        write(
            dir.path(),
            "Nodes/Mail.xml",
            r#"<Computer id="jmail" name="jmail"><ports>25</ports></Computer>"#,
        );
        write(
            dir.path(),
            "Nodes/Other.xml",
            r#"<Computer id="ispComp" name="ISP2" ip="9.9.9.9" badAttr="1"><ispSystem/><unknownThing/></Computer>"#,
        );
        write(
            dir.path(),
            "Nodes/Links.xml",
            r#"<Computer id="router" ip="9.9.9.9"><link target="ghost"/><dlink target="ispComp"/><positionNear target="nope"/><ExternalCounterpart id="avconServer"/></Computer>"#,
        );
        let project = Project::load(dir.path(), Schema::embedded());
        let report = analyze(&project);
        let cs = codes(&report);
        for expected in ["HN202", "HN203", "HN205", "HN206", "HN207", "HN209", "HN210", "HN211"] {
            assert!(cs.contains(&expected), "expected {expected}, got {cs:?}");
        }
        let hn202 = report.diagnostics.iter().find(|d| d.code == "HN202").unwrap();
        assert!(hn202.message.contains("ispComp Does not have an ISP Daemon"));
        let hn209: Vec<_> = report.diagnostics.iter().filter(|d| d.code == "HN209").collect();
        assert!(hn209.iter().any(|d| d.message.contains("ghost")));
        assert!(hn209.iter().any(|d| d.message.contains("positionNear")));
    }

    #[test]
    fn detects_condition_and_action_deserializer_traps() {
        let dir = tempfile::tempdir().unwrap();
        base_project(dir.path());
        write(
            dir.path(),
            "Actions/Traps.xml",
            r#"<ConditionalActions>
                 <DoesNotHaveFlags requiredFlags="x"><RunFunction FunctionName="addRank"/></DoesNotHaveFlags>
                 <HasFlags requiredFlags="ghost_flag">
                    <RunFunction FunctionName="addRank"/>
                    <RunFunction FunctionName="addRank" Delay="2" DelayHost="playerComp"/>
                    <RunFunction FunctionName="addRank" Delay="2" DelayHost="missingHost"/>
                    <RunFunction FunctionValue="0"/>
                    <AddConditionalActions/>
                    <KillExe ExeName="*"/>
                    <NotARealAction/>
                 </HasFlags>
                 <Instantly needsMissionComplete="true"><RunFunction FunctionName="addFlags:ghost_flag"/></Instantly>
                 <HasFlags requiredflags="typo"/>
               </ConditionalActions>"#,
        );
        let project = Project::load(dir.path(), Schema::embedded());
        let report = analyze(&project);
        let cs = codes(&report);
        for expected in ["HN402", "HN403", "HN404", "HN405", "HN406", "HN407", "HN408", "HN409", "HN410"] {
            assert!(cs.contains(&expected), "expected {expected}, got {cs:?}");
        }
        let hn409: Vec<_> = report.diagnostics.iter().filter(|d| d.code == "HN409").collect();
        assert!(!hn409.is_empty());
        assert!(hn409.iter().all(|d| d.severity == Severity::Error));
        // flag written by RunFunction addFlags:ghost_flag and read by HasFlags: no HN601 for it.
        let hn601: Vec<_> = report.diagnostics.iter().filter(|d| d.code == "HN601").collect();
        assert!(hn601.iter().all(|d| !d.message.contains("ghost_flag")));
    }

    #[test]
    fn mission_order_and_goal_rules() {
        let dir = tempfile::tempdir().unwrap();
        base_project(dir.path());
        write(
            dir.path(),
            "Missions/Bad.xml",
            r#"<mission id="bad"><missionEnd val="1">addRank</missionEnd></mission>"#,
        );
        write(
            dir.path(),
            "Missions/WrongRoot.xml",
            r#"<quest id="q"><goals/></quest>"#,
        );
        write(
            dir.path(),
            "Missions/BadGoal.xml",
            r#"<mission id="bad2"><goals>
                 <goal type="teleport" target="x"/>
                 <goal type="clearfolder" target="missing"/>
               </goals><nextMission>Missions/Nope.xml</nextMission><missionEnd>NONE</missionEnd></mission>"#,
        );
        let project = Project::load(dir.path(), Schema::embedded());
        let report = analyze(&project);
        let cs = codes(&report);
        for expected in ["HN301", "HN302", "HN303", "HN304", "HN305", "HN307", "HN308", "HN409"] {
            assert!(cs.contains(&expected), "expected {expected}, got {cs:?}");
        }
    }
}
