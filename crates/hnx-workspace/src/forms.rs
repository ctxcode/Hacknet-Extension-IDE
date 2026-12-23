//! Generic form views for every Hacknet document kind.
//!
//! The ExtensionInfo form already lived in `editor.rs`; this module generalises
//! the same idea to `Computer` nodes, missions, `CustomTheme` files and
//! `Person` files. Everything is driven by the real game sources:
//! - nodes / missions: `rules/SCHEMA.json` (itself verified against
//!   `_audit/decompiled/hacknet`);
//! - themes: `Hacknet/CustomTheme.cs` + `Utils.DeserializeObject`;
//! - people: `Hacknet/People.cs` + `Hacknet/MedicalRecord.cs`.
//!
//! The contract is intentional: a form edit produces ONE minimal `TextEdit`
//! against the original buffer, never a re-serialisation. Comments, ordering
//! and unknown elements therefore survive untouched, and an unchanged value is
//! a byte-for-byte no-op.

use crate::editor::{extension_form, FormField, FormGroup, FormModel, FormUpdate};
use crate::{apply_utf16_edits, edit_from_bytes, WsError};
use hnx_schema::Schema;
use hnx_text::LineIndex;
use hnx_xml::Cst;
use std::collections::BTreeSet;

// ---------------------------------------------------------------------------
// Field addressing
// ---------------------------------------------------------------------------

/// A form key addresses one value inside the document:
/// - `@id` — attribute of the root element;
/// - `email/sender` — text of the `<sender>` child of the first `<email>`;
/// - `goal[2]/@target` — attribute of the third `<goal>` child of the root.
#[derive(Debug, Clone)]
struct FieldPath {
    steps: Vec<(String, usize)>,
    attr: Option<String>,
}

fn parse_field_key(key: &str) -> Option<FieldPath> {
    let parts: Vec<&str> = key.split('/').collect();
    let mut steps: Vec<(String, usize)> = Vec::new();
    let mut attr: Option<String> = None;
    for (i, part) in parts.iter().enumerate() {
        let part = part.trim();
        if part.is_empty() {
            return None;
        }
        if let Some(name) = part.strip_prefix('@') {
            if i + 1 != parts.len() || name.is_empty() {
                return None;
            }
            attr = Some(name.to_string());
            break;
        }
        let (name, index) = match part.find('[') {
            Some(open) if part.ends_with(']') => {
                let index: usize = part[open + 1..part.len() - 1].parse().ok()?;
                (&part[..open], index)
            }
            Some(_) => return None,
            None => (part, 0),
        };
        if name.is_empty() {
            return None;
        }
        steps.push((name.to_string(), index));
    }
    if steps.is_empty() && attr.is_none() {
        return None;
    }
    Some(FieldPath { steps, attr })
}

/// Resolve a path to an element id. `steps` are walked from the root element
/// downwards, so every key describes a child of the root (an empty `steps`
/// means the root itself, used for `@attr` keys).
fn resolve_field(cst: &Cst, path: &FieldPath) -> Option<usize> {
    let mut current = cst.root?;
    for (name, index) in &path.steps {
        let matches: Vec<usize> = cst.elements[current]
            .children
            .iter()
            .copied()
            .filter(|&child| cst.elements[child].name == *name)
            .collect();
        current = *matches.get(*index)?;
    }
    Some(current)
}

fn child_count(cst: &Cst, parent: usize, name: &str) -> usize {
    cst.elements[parent]
        .children
        .iter()
        .filter(|&&child| cst.elements[child].name == name)
        .count()
}

/// Count `name` elements inside the first `container` child (`<goals>`, `<Degrees>`).
fn container_count(cst: &Cst, parent: usize, container: &str, name: &str) -> usize {
    match cst.elements[parent]
        .children
        .iter()
        .copied()
        .find(|&child| cst.elements[child].name == container)
    {
        Some(id) => child_count(cst, id, name),
        None => 0,
    }
}

// ---------------------------------------------------------------------------
// Field declarations
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct FieldSpec {
    key: String,
    ty: String,
    required: bool,
    default: Option<String>,
    values: Option<Vec<String>>,
    docs: String,
    sources: Vec<String>,
    risk: Option<String>,
    /// Missing element may be created (inserted before the parent's close tag).
    creatable: bool,
    /// Hide the row entirely unless the addressed element already exists.
    present_only: bool,
    group: &'static str,
}

impl FieldSpec {
    fn new(key: &str, group: &'static str) -> Self {
        Self {
            key: key.to_string(),
            ty: "string".into(),
            required: false,
            default: None,
            values: None,
            docs: String::new(),
            sources: Vec::new(),
            risk: None,
            creatable: false,
            present_only: false,
            group,
        }
    }

    fn ty(mut self, ty: &str) -> Self {
        self.ty = ty.into();
        self
    }

    fn required(mut self) -> Self {
        self.required = true;
        self
    }

    fn values(mut self, values: &[String]) -> Self {
        self.values = Some(values.to_vec());
        self
    }

    fn docs(mut self, docs: &str) -> Self {
        self.docs = docs.into();
        self
    }

    fn source(mut self, source: &str) -> Self {
        self.sources.push(source.into());
        self
    }

    fn risk(mut self, risk: &str) -> Self {
        self.risk = Some(risk.into());
        self
    }

    fn creatable(mut self) -> Self {
        self.creatable = true;
        self
    }

    fn present_only(mut self) -> Self {
        self.present_only = true;
        self
    }
}

// ---------------------------------------------------------------------------
// Per-kind specification tables
// ---------------------------------------------------------------------------

const EXTENSION_INFO_GROUPS: &[(&str, &[&str])] = &[
    (
        "基础信息",
        &[
            "Name",
            "Language",
            "AllowSaves",
            "Description",
            "StartingVisibleNodes",
            "StartsWithTutorial",
            "HasIntroStartup",
            "StartingTheme",
            "IntroStartupSong",
            "IntroStartupSongDelay",
        ],
    ),
    ("启动流程", &["StartingMission", "StartingActions"]),
    (
        "阵营与 Sequencer",
        &[
            "Faction",
            "SequencerSpinUpTime",
            "ActionsToRunOnSequencerStart",
            "SequencerFlagRequiredForStart",
            "SequencerTargetID",
        ],
    ),
    (
        "创意工坊",
        &[
            "WorkshopDescription",
            "WorkshopVisibility",
            "WorkshopTags",
            "WorkshopPreviewImagePath",
            "WorkshopLanguage",
            "WorkshopPublishID",
        ],
    ),
];

const NODE_ROOT_ATTRS: &[&str] = &[
    "id",
    "name",
    "ip",
    "type",
    "security",
    "icon",
    "allowsDefaultBootModule",
];

/// `CustomTheme` fields, in the declaration order of `Hacknet/CustomTheme.cs`.
/// `(element name, ty, default, group)`.
const THEME_FIELDS: &[(&str, &str, &str, &str)] = &[
    // 背景与布局
    ("themeLayoutName", "string", "", "背景与布局"),
    ("backgroundImagePath", "string", "", "背景与布局"),
    ("BackgroundImageFillColor", "color", "0,0,0", "背景与布局"),
    ("UseAspectPreserveBackgroundScaling", "bool", "false", "背景与布局"),
    // 模块窗口
    ("moduleColorSolidDefault", "color", "50,59,90,255", "模块窗口"),
    ("moduleColorStrong", "color", "14,28,40,80", "模块窗口"),
    ("moduleColorBacking", "color", "5,6,7,10", "模块窗口"),
    ("exeModuleTopBar", "color", "130,65,27,80", "模块窗口"),
    ("exeModuleTitleText", "color", "155,85,37,0", "模块窗口"),
    ("outlineColor", "color", "68,68,68", "模块窗口"),
    ("darkBackgroundColor", "color", "8,8,8", "模块窗口"),
    ("indentBackgroundColor", "color", "12,12,12", "模块窗口"),
    ("netmapToolTipColor", "color", "213,245,255,0", "模块窗口"),
    ("netmapToolTipBackground", "color", "0,0,0,70", "模块窗口"),
    // 网络地图与状态
    ("thisComputerNode", "color", "95,220,83", "网络地图与状态"),
    ("connectedNodeHighlight", "color", "222,0,0,195", "网络地图与状态"),
    ("unlockedColor", "color", "39,65,36", "网络地图与状态"),
    ("lockedColor", "color", "65,16,16,200", "网络地图与状态"),
    ("brightLockedColor", "color", "160,0,0", "网络地图与状态"),
    ("brightUnlockedColor", "color", "0,160,0", "网络地图与状态"),
    ("scanlinesColor", "color", "255,255,255,15", "网络地图与状态"),
    // 终端与文本
    ("terminalTextColor", "color", "213,245,255", "终端与文本"),
    ("defaultHighlightColor", "color", "0,139,199,255", "终端与文本"),
    ("defaultTopBarColor", "color", "130,65,27,255", "终端与文本"),
    ("subtleTextColor", "color", "90,90,90", "终端与文本"),
    ("lightGray", "color", "180,180,180", "终端与文本"),
    ("semiTransText", "color", "120,120,120,0", "终端与文本"),
    ("superLightWhite", "color", "2,2,2,30", "终端与文本"),
    ("topBarTextColor", "color", "126,126,126,100", "终端与文本"),
    ("topBarIconsColor", "color", "255,255,255", "终端与文本"),
    ("warningColor", "color", "255,0,0", "终端与文本"),
    ("shellColor", "color", "222,201,24", "终端与文本"),
    ("shellButtonColor", "color", "105,167,188", "终端与文本"),
    // AFX（扩展特效）
    ("AFX_KeyboardMiddle", "color", "0,120,255", "AFX 扩展特效"),
    ("AFX_KeyboardOuter", "color", "255,150,0", "AFX 扩展特效"),
    ("AFX_WordLogo", "color", "0,120,255", "AFX 扩展特效"),
    ("AFX_Other", "color", "0,100,255", "AFX 扩展特效"),
];

const COLOR_DOCS: &str =
    "颜色格式 `R,G,B` 或 `R,G,B,A`（0–255，逗号/空格/`/` 均可分隔）。解析失败会静默变成白色。";

#[derive(Debug, Clone)]
struct KindSpecs {
    root_tag: String,
    /// Root element name is not validated by the game (themes).
    any_root: bool,
    fields: Vec<FieldSpec>,
    note: Option<String>,
}

fn extension_info_specs(schema: &Schema) -> KindSpecs {
    let mut order: Vec<(String, &'static str)> = Vec::new();
    for (group, keys) in EXTENSION_INFO_GROUPS.iter() {
        for key in keys.iter() {
            order.push(((*key).to_string(), *group));
        }
    }
    for key in schema.extension_info.tags.keys() {
        if !order.iter().any(|(k, _)| k == key) {
            order.push((key.clone(), "其他字段"));
        }
    }
    let mut fields = Vec::new();
    for (key, group) in order {
        let Some(spec) = schema.extension_info.tags.get(&key) else {
            continue;
        };
        let mut fs = FieldSpec::new(&key, group)
            .ty(spec.ty.as_deref().unwrap_or("string"))
            .docs(&spec.docs)
            .creatable();
        fs.required = spec.required;
        fs.default = spec.default.as_ref().map(json_to_string);
        fs.values = spec.values.clone();
        fs.sources = spec.sources.clone();
        if key == "StartingMission" {
            fs.risk = Some(
                "写 `NONE` 时官方 VerifyExtensionInfo 会误报缺少启动任务文件（HN105），运行期正常"
                    .into(),
            );
        }
        fields.push(fs);
    }
    KindSpecs {
        root_tag: String::new(),
        any_root: false,
        fields,
        note: None,
    }
}

fn node_specs(schema: &Schema) -> KindSpecs {
    let mut fields = Vec::new();
    for name in NODE_ROOT_ATTRS {
        if let Some(spec) = schema.node.root_attrs.get(*name) {
            let mut fs = FieldSpec::new(&format!("@{name}"), "节点属性")
                .ty(&spec.ty)
                .docs(spec.docs.as_deref().unwrap_or(""))
                .creatable();
            fs.required = spec.required;
            fs.default = spec.default.as_ref().map(json_to_string);
            fs.values = spec.values.clone();
            fs.sources = spec.sources.clone();
            fields.push(fs);
        }
    }
    let extra: &[(&str, &str, &str, &str)] = &[
        (
            "adminPass",
            "string",
            "管理员密码。`admin` 与 `adminPass` 走不同的判定路径，改密码不会动账号。",
            "Hacknet/Computer.cs",
        ),
        (
            "ports",
            "string",
            "开放端口列表，如 `21,22,80`；`portsForCrack` 会另算破解所需端口数。",
            "Hacknet/Computer.cs",
        ),
        (
            "portsForCrack/@val",
            "int",
            "破解所需端口数 = `val - 1`；`val=-1` 表示不限制。",
            "Hacknet/ComputerLoader.cs",
        ),
        (
            "firewall/@time",
            "float",
            "防火墙破解耗时（秒）。",
            "Hacknet/ComputerLoader.cs",
        ),
        (
            "proxy/@time",
            "float",
            "代理服务器破解耗时（秒）。",
            "Hacknet/ComputerLoader.cs",
        ),
        (
            "trace/@time",
            "float",
            "追踪耗时（秒）。",
            "Hacknet/ComputerLoader.cs",
        ),
    ];
    for (key, ty, docs, source) in extra {
        fields.push(
            FieldSpec::new(key, "单值标签")
                .ty(ty)
                .docs(docs)
                .source(source)
                .present_only(),
        );
    }
    KindSpecs {
        root_tag: "Computer".to_string(),
        any_root: false,
        fields,
        note: Some(
            "连接（link/dlink）、守护进程与其它重复元素不在表单中，请在源码模式编辑。".into(),
        ),
    }
}

fn mission_specs(schema: &Schema, cst: &Cst) -> KindSpecs {
    let mut fields = Vec::new();
    for (name, group, ty) in [
        ("id", "任务属性", None),
        ("activeCheck", "任务属性", Some("bool")),
        ("shouldIgnoreSenderVerification", "任务属性", Some("bool")),
    ] {
        if let Some(spec) = schema.mission.root_attrs.get(name) {
            let mut fs = FieldSpec::new(&format!("@{name}"), group)
                .ty(ty.unwrap_or(spec.ty.as_str()))
                .docs(spec.docs.as_deref().unwrap_or(""))
                .creatable();
            fs.default = spec.default.as_ref().map(json_to_string);
            fs.values = spec.values.clone();
            fs.sources = spec.sources.clone();
            fields.push(fs);
        }
    }
    for (key, docs) in [
        (
            "nextMission",
            "完成后接续的任务文件（相对扩展根目录）。`IsSilent` 属性可让接续不弹提示。",
        ),
        ("note", "任务备注，仅编辑器/作者可见。"),
        ("posting", "任务发布者署名（部分 UI 显示）。"),
    ] {
        fields.push(
            FieldSpec::new(key, "任务属性")
                .docs(docs)
                .source("Hacknet/ComputerLoader.cs")
                .present_only(),
        );
    }
    for (key, docs) in [
        ("email/sender", "邮件发件人显示名。"),
        ("email/subject", "邮件标题。"),
        ("email/body", "邮件正文（元素文本，支持换行）。"),
    ] {
        fields.push(
            FieldSpec::new(key, "邮件")
                .docs(docs)
                .source("Hacknet/ComputerLoader.cs")
                .present_only(),
        );
    }
    for (key, ty, docs) in [
        ("missionStart/@val", "int", "任务开始时的延迟/序号参数。"),
        ("missionStart/@suppress", "bool", "抑制任务开始提示。"),
        ("missionEnd/@val", "int", "任务结束参数。"),
    ] {
        fields.push(
            FieldSpec::new(key, "目标与进度")
                .ty(ty)
                .docs(docs)
                .source("Hacknet/ComputerLoader.cs")
                .present_only(),
        );
    }
    let goal_count = cst
        .root
        .map(|root| container_count(cst, root, "goals", "goal"))
        .unwrap_or(0);
    let goal_types = schema.mission.goal_types.clone();
    for index in 0..goal_count {
        let group: &'static str = "目标";
        let base = format!("goals/goal[{index}]");
        let mut goal_type = FieldSpec::new(&format!("{base}/@type"), group)
            .ty("enum")
            .required()
            .values(&goal_types)
            .docs("目标类型；`target` 的语义随类型变化（节点、文件名、文本或 flag）。")
            .source("Hacknet/ComputerLoader.cs")
            .creatable();
        goal_type.risk = Some("缺少 type 的 goal 不会被任务逻辑识别".into());
        fields.push(goal_type);
        fields.push(
            FieldSpec::new(&format!("{base}/@target"), group)
                .docs("目标值：节点 id/IP/名称、文件名、文本或 flag，取决于 type。")
                .source("Hacknet/ComputerLoader.cs")
                .creatable(),
        );
        for (attr, docs) in [
            ("file", "目标文件名（file* 类目标使用）。"),
            ("path", "目标路径（clearfolder 等使用）。"),
        ] {
            fields.push(
                FieldSpec::new(&format!("{base}/@{attr}"), group)
                    .docs(docs)
                    .source("Hacknet/ComputerLoader.cs")
                    .creatable(),
            );
        }
    }
    KindSpecs {
        root_tag: schema.mission.root_tag.clone(),
        any_root: false,
        fields,
        note: Some(
            "任务表单覆盖根属性、邮件、目标与少量单值标签；`branchMissions`、`link` 等重复元素请在源码模式编辑。"
                .into(),
        ),
    }
}

fn theme_specs() -> KindSpecs {
    let fields = THEME_FIELDS
        .iter()
        .map(|(name, ty, default, group)| {
            let group: &'static str = match *group {
                "背景与布局" => "背景与布局",
                "模块窗口" => "模块窗口",
                "网络地图与状态" => "网络地图与状态",
                "终端与文本" => "终端与文本",
                _ => "AFX 扩展特效",
            };
            let mut fs = FieldSpec::new(name, group).ty(ty).creatable();
            if *ty == "color" {
                fs.docs = COLOR_DOCS.to_string();
            }
            if !default.is_empty() {
                fs.default = Some((*default).to_string());
            }
            if *name == "themeLayoutName" {
                fs.docs = "布局名（white / blue / teal / …）。不认识的值会落到 HacknetPurple 布局。"
                    .into();
            }
            if *name == "backgroundImagePath" {
                fs.docs = "背景图相对路径；文件不存在时游戏会回退到纯色背景。".into();
            }
            fs.sources = vec!["Hacknet/CustomTheme.cs:7-87".into()];
            fs
        })
        .collect();
    KindSpecs {
        root_tag: "CustomTheme".to_string(),
        any_root: true,
        fields,
        note: Some(
            "主题只按元素名匹配字段（`Utils.DeserializeObject`），根元素名与未知元素都会被静默忽略。"
                .into(),
        ),
    }
}

fn people_specs(cst: &Cst) -> KindSpecs {
    let mut fields = Vec::new();
    for (attr, ty, docs, risk) in [
        (
            "id",
            "string",
            "人物内部 id。",
            Some("该属性被读取后直接丢弃（People.cs:175-178），真正的人物键是 `handle`"),
        ),
        ("handle", "string", "用户名（显示名），也是人物查找键。", None),
        ("firstName", "string", "名。", None),
        ("lastName", "string", "姓。", None),
        ("isMale", "bool", "性别。", None),
        ("isHacker", "bool", "是否标记为黑客（影响任务/组织逻辑）。", None),
        (
            "forceHasNeopals",
            "bool",
            "强制生成 Neopals 账号（需要 DLC1）。",
            None,
        ),
    ] {
        let mut fs = FieldSpec::new(&format!("@{attr}"), "身份")
            .ty(ty)
            .docs(docs)
            .source("Hacknet/People.cs:159-296")
            .creatable();
        fs.risk = risk.map(|r| r.to_string());
        fields.push(fs);
    }
    fields.push(
        FieldSpec::new("Birthplace/@name", "生平")
            .docs("出生地名（WorldLocation）。找不到时会就近新建一个地区。")
            .source("Hacknet/People.cs:245-258")
            .present_only(),
    );
    let dob = FieldSpec::new("DOB", "生平")
        .docs("出生时间，建议格式 `dd/MM/yyyy HH:mm:ss`（解析失败会退回当前时间）。")
        .source("Hacknet/People.cs:259-272")
        .risk("`Utils.SafeParseDateTime` 解析失败时不会报错，只会换成随机时间")
        .creatable();
    fields.push(dob);
    for (key, ty, docs) in [
        ("Medical/Blood", "string", "血型，如 `O-`。"),
        ("Medical/Height", "int", "身高（cm）。"),
        ("Medical/Allergies", "string", "过敏源，逗号分隔（会按 `,` 切分）。"),
        (
            "Medical/Perscription",
            "string",
            "处方（标签名就是 Perscription）。可重复，表单只编辑第一条。",
        ),
        ("Medical/Notes", "string", "病历备注。"),
    ] {
        fields.push(
            FieldSpec::new(key, "病历")
                .ty(ty)
                .docs(docs)
                .source("Hacknet/MedicalRecord.cs:126-161")
                .present_only(),
        );
    }
    let degree_count = cst
        .root
        .map(|root| container_count(cst, root, "Degrees", "Degree"))
        .unwrap_or(0);
    for index in 0..degree_count {
        let base = format!("Degrees/Degree[{index}]");
        fields.push(
            FieldSpec::new(&base, "学历")
                .docs("学位名称（元素文本）。")
                .source("Hacknet/People.cs:213-244"),
        );
        fields.push(
            FieldSpec::new(&format!("{base}/@uni"), "学历")
                .docs("授予学位的大学名。")
                .source("Hacknet/People.cs:213-244")
                .creatable(),
        );
        fields.push(
            FieldSpec::new(&format!("{base}/@gpa"), "学历")
                .ty("float")
                .docs("GPA（浮点；`N/A` 这类文本会让解析回退为 3.0）。")
                .source("Hacknet/People.cs:213-244")
                .creatable(),
        );
    }
    KindSpecs {
        root_tag: "Person".to_string(),
        any_root: false,
        fields,
        note: Some(
            "People 只读取 Person 的 6 个属性、Birthplace/@name、DOB、Degrees 与 Medical；顶层 `<Notes>` 不会被读取。"
                .into(),
        ),
    }
}

fn specs_for(schema: &Schema, kind: &str, cst: &Cst) -> KindSpecs {
    match kind {
        "extension_info" => extension_info_specs(schema),
        "node" => node_specs(schema),
        "mission" => mission_specs(schema, cst),
        "theme" => theme_specs(),
        "people" => people_specs(cst),
        _ => KindSpecs {
            root_tag: String::new(),
            any_root: false,
            fields: Vec::new(),
            note: None,
        },
    }
}

/// Document kinds that expose a form view.
pub fn has_form(kind: &str) -> bool {
    matches!(kind, "extension_info" | "node" | "mission" | "theme" | "people")
}

// ---------------------------------------------------------------------------
// Building the model
// ---------------------------------------------------------------------------

fn json_to_string(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn field_from_spec(cst: &Cst, text: &str, index: &LineIndex, spec: &FieldSpec) -> Option<FormField> {
    let path = parse_field_key(&spec.key)?;
    let element = resolve_field(cst, &path);
    if spec.present_only && element.is_none() {
        return None;
    }
    let (value, present) = match (element.map(|id| &cst.elements[id]), &path.attr) {
        (Some(el), Some(attr)) => match el.attr(attr) {
            Some(attr) => (attr.value(text), true),
            None => (String::new(), false),
        },
        (Some(el), None) => (
            if el.self_closing {
                String::new()
            } else {
                el.text(text)
            },
            true,
        ),
        (None, _) => (String::new(), false),
    };
    let span = element.map(|id| {
        let el = &cst.elements[id];
        index.span(hnx_text::FileId(0), text, el.full_range())
    });
    Some(FormField {
        key: spec.key.clone(),
        ty: spec.ty.clone(),
        value,
        present,
        required: spec.required,
        default: spec.default.clone(),
        values: spec.values.clone(),
        docs: spec.docs.clone(),
        sources: spec.sources.clone(),
        span,
        risk: spec.risk.clone(),
        value_hints: crate::editor::value_hints(&spec.key),
    })
}

fn groups_from_specs(specs: &[FieldSpec], fields: &[FormField]) -> Vec<FormGroup> {
    let present: BTreeSet<&str> = fields.iter().map(|f| f.key.as_str()).collect();
    let mut groups: Vec<FormGroup> = Vec::new();
    for spec in specs {
        if !present.contains(spec.key.as_str()) {
            continue;
        }
        match groups.iter_mut().find(|g| g.title == spec.group) {
            Some(group) => group.keys.push(spec.key.clone()),
            None => groups.push(FormGroup {
                title: spec.group.to_string(),
                keys: vec![spec.key.clone()],
            }),
        }
    }
    groups
}

/// Build the form model for `text`, which is the buffer of `rel`.
pub fn doc_form(kind: &str, rel: &str, text: &str) -> FormModel {
    doc_form_with(Schema::embedded(), kind, rel, text)
}

/// 使用指定 schema（可含自定义覆盖层）构建表单模型。
pub fn doc_form_with(schema: &Schema, kind: &str, rel: &str, text: &str) -> FormModel {
    if kind == "extension_info" {
        let mut model = extension_form(text);
        let specs = extension_info_specs(schema);
        model.kind = "extension_info".into();
        model.groups = groups_from_specs(&specs.fields, &model.fields);
        return model;
    }
    let cst = hnx_xml::parse(text);
    let index = LineIndex::new(text);
    let spec = specs_for(schema, kind, &cst);
    let expected = spec.root_tag.clone();
    let (root_tag, root_present) = match cst.root_element() {
        Some(root) if spec.any_root => (root.name.clone(), true),
        Some(root) => (
            root.name.clone(),
            expected.is_empty() || root.name == expected,
        ),
        None => (expected, false),
    };
    let fields: Vec<FormField> = spec
        .fields
        .iter()
        .filter_map(|s| field_from_spec(&cst, text, &index, s))
        .collect();
    let groups = groups_from_specs(&spec.fields, &fields);
    let mut known: BTreeSet<&str> = BTreeSet::new();
    for s in &spec.fields {
        if let Some(step) = s.key.split('/').next() {
            if !step.starts_with('@') {
                known.insert(step.split('[').next().unwrap_or(step));
            }
        }
    }
    let mut unknown_children = Vec::new();
    if let Some(root) = cst.root_element() {
        for &child in &root.children {
            let name = &cst.elements[child].name;
            if !known.contains(name.as_str()) {
                unknown_children.push(name.clone());
            }
        }
    }
    FormModel {
        file: rel.to_string(),
        kind: kind.to_string(),
        root_tag,
        root_present,
        fields,
        groups,
        unknown_children,
        note: spec.note,
    }
}

// ---------------------------------------------------------------------------
// Applying one field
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

fn normalize_value(spec: &FieldSpec, value: &str) -> String {
    let trimmed = value.trim();
    match spec.ty.as_str() {
        "bool" => {
            if trimmed.eq_ignore_ascii_case("true") || trimmed == "1" {
                "true".into()
            } else {
                "false".into()
            }
        }
        "int" | "float" | "color" => {
            if trimmed.is_empty() {
                spec.default.clone().unwrap_or_default()
            } else {
                trimmed.to_string()
            }
        }
        _ => trimmed.to_string(),
    }
}

/// `true`/`1` (any case) vs everything else — mirrors XmlConvert/`bool.Parse`
/// leniency so re-saving an unchanged `False` is a true no-op.
fn bool_equivalent(current: &str, new: &str) -> bool {
    let parse = |v: &str| v.trim().eq_ignore_ascii_case("true") || v.trim() == "1";
    parse(current) == parse(new)
}

fn replace_range(text: &str, start: u32, end: u32, replacement: &str) -> Result<FormUpdate, WsError> {
    let edit = edit_from_bytes(text, start, end, replacement)
        .ok_or_else(|| WsError::Form("cannot map byte offsets to UTF-16".into()))?;
    let new_text = apply_utf16_edits(text, std::slice::from_ref(&edit))?;
    Ok(FormUpdate {
        text: new_text,
        edits: vec![edit],
    })
}

fn no_op(text: &str) -> FormUpdate {
    FormUpdate {
        text: text.to_string(),
        edits: Vec::new(),
    }
}

/// Insert a new child element as the last child of `parent`.
fn insert_child(
    text: &str,
    cst: &Cst,
    parent: usize,
    name: &str,
    value: &str,
) -> Result<FormUpdate, WsError> {
    let el = &cst.elements[parent];
    let close = el.close_start.ok_or_else(|| {
        WsError::Form(format!("<{}> 没有闭合标签，无法插入子元素", el.name))
    })? as usize;
    let parent_line_start = text[..el.start as usize]
        .rfind('\n')
        .map(|i| i + 1)
        .unwrap_or(0);
    let parent_indent: String = text[parent_line_start..el.start as usize]
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    let child_indent = format!("{parent_indent}  ");
    let child_xml = format!("<{name}>{}</{name}>", crate::editor::xml_escape(value));
    let close_line_start = text[..close].rfind('\n').map(|i| i + 1).unwrap_or(0);
    if text[close_line_start..close].trim().is_empty() {
        let insertion = format!("{child_indent}{child_xml}\n");
        replace_range(text, close_line_start as u32, close_line_start as u32, &insertion)
    } else {
        let insertion = format!("\n{child_indent}{child_xml}\n{parent_indent}");
        replace_range(text, close as u32, close as u32, &insertion)
    }
}

/// Apply a single form field to the document buffer.
pub fn update_doc_form_field(
    kind: &str,
    text: &str,
    field: &str,
    value: &str,
) -> Result<FormUpdate, WsError> {
    update_doc_form_field_with(Schema::embedded(), kind, text, field, value)
}

/// 使用指定 schema（可含自定义覆盖层）应用表单字段修改。
pub fn update_doc_form_field_with(
    schema: &Schema,
    kind: &str,
    text: &str,
    field: &str,
    value: &str,
) -> Result<FormUpdate, WsError> {
    if kind == "extension_info" {
        return crate::editor::update_extension_form_field(text, field, value);
    }
    let cst = hnx_xml::parse(text);
    let specs = specs_for(schema, kind, &cst);
    let spec = specs
        .fields
        .iter()
        .find(|s| s.key == field)
        .ok_or_else(|| WsError::Form(format!("unknown {kind} field `{field}`")))?;
    let path = parse_field_key(field)
        .ok_or_else(|| WsError::Form(format!("invalid form field key `{field}`")))?;
    let new_value = normalize_value(spec, value);
    let escaped = crate::editor::xml_escape(&new_value);

    if let Some(attr_name) = path.attr.clone() {
        let element_id = resolve_field(&cst, &path).ok_or_else(|| {
            WsError::Form(format!("{field}: 目标元素不存在，请在源码模式补充结构"))
        })?;
        let el = &cst.elements[element_id];
        return match el.attr(&attr_name) {
            Some(attr) => {
                let current = attr.value(text);
                if current == new_value
                    || (spec.ty == "bool" && bool_equivalent(&current, &new_value))
                {
                    return Ok(no_op(text));
                }
                match attr.value_range {
                    Some(range) => replace_range(text, range.start, range.end, &xml_escape_attr(&new_value)),
                    None => replace_range(
                        text,
                        attr.name_range.start,
                        attr.name_range.end,
                        &format!("{attr_name}=\"{}\"", xml_escape_attr(&new_value)),
                    ),
                }
            }
            None => {
                let at = el.name_range.end;
                replace_range(
                    text,
                    at,
                    at,
                    &format!(" {attr_name}=\"{}\"", xml_escape_attr(&new_value)),
                )
            }
        };
    }

    if let Some(element_id) = resolve_field(&cst, &path) {
        let el = &cst.elements[element_id];
        if el.self_closing {
            if new_value.is_empty() {
                return Ok(no_op(text));
            }
            let replacement = format!("<{}>{escaped}</{}>", el.name, el.name);
            return replace_range(text, el.full_range().start, el.full_range().end, &replacement);
        }
        if !el.children.is_empty() {
            return Err(WsError::Form(format!(
                "{field}: <{}> 含子元素，表单不能覆盖其内容（请在源码模式编辑）",
                el.name
            )));
        }
        if el.text(text) == new_value
            || (spec.ty == "bool" && bool_equivalent(&el.text(text), &new_value))
        {
            return Ok(no_op(text));
        }
        let inner = el.inner_range();
        return replace_range(text, inner.start, inner.end, &escaped);
    }

    if !spec.creatable {
        return Err(WsError::Form(format!(
            "{field}: 对应元素不存在，表单不会新建该结构（请在源码模式添加）"
        )));
    }
    if new_value.is_empty() {
        return Ok(no_op(text));
    }
    let (name, _) = path
        .steps
        .last()
        .cloned()
        .ok_or_else(|| WsError::Form(format!("{field}: 缺少元素名")))?;
    let parent_path = FieldPath {
        steps: path.steps[..path.steps.len() - 1].to_vec(),
        attr: None,
    };
    let parent = resolve_field(&cst, &parent_path)
        .ok_or_else(|| WsError::Form(format!("{field}: 父元素不存在，无法插入")))?;
    insert_child(text, &cst, parent, &name, &new_value)
}

