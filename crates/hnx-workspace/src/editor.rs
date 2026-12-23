//! Editor intelligence backed by the game-truth schema.
//!
//! Nothing here is a regex guess: completion/hover look at the lossless XML CST
//! of the buffer up to the cursor, classify the syntactic context (tag name,
//! attribute name, attribute value, element content), and answer from
//! `rules/SCHEMA.json`, the loaded project model and explicit game-source
//! tables (RunFunction commands, built-in themes, node resolution).

use crate::{builtins, classify_rel, edit_from_bytes, join_rel, normalize_rel, WsError};
use hnx_model::{MatchField, Project, Resolution};
use hnx_schema::{AttrSpec, Schema, TagSpec};
use hnx_text::{byte_to_utf16, LineIndex, Span, TextEdit};
use hnx_xml::Element;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

// ---------------------------------------------------------------------------
// Public data shapes (serialized straight to the frontend)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompletionItem {
    pub label: String,
    /// `tag` | `attr` | `node` | `file` | `value` | `command` | `theme` | `flag`
    pub kind: String,
    pub detail: String,
    pub documentation: String,
    pub sort_text: String,
    #[serde(default)]
    pub sources: Vec<String>,
    /// `error` / `warning` marker rendered as a red/yellow badge in the list.
    #[serde(default)]
    pub risk: Option<String>,
    /// 选中后实际插入的文本（snippet：`${1:默认值}` 为占位符）。空表示直接插入
    /// `label`。标签/属性候选都带完整骨架，避免只把标签名塞进缓冲区。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insert: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompletionList {
    /// tag_name | attr_name | attr_value | content | comment | none
    pub context: String,
    pub prefix: String,
    pub replace_from: u32,
    pub replace_to: u32,
    pub items: Vec<CompletionItem>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HoverInfo {
    pub kind: String,
    pub title: String,
    pub markdown: String,
    #[serde(default)]
    pub sources: Vec<String>,
    pub span: Option<Span>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormField {
    pub key: String,
    pub ty: String,
    pub value: String,
    pub present: bool,
    pub required: bool,
    pub default: Option<String>,
    pub values: Option<Vec<String>>,
    pub docs: String,
    pub sources: Vec<String>,
    pub span: Option<Span>,
    #[serde(default)]
    pub risk: Option<String>,
    /// value -> 该取值在游戏里的真实语义（用于下拉框/控件下方的灰字解释）。
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub value_hints: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormGroup {
    pub title: String,
    pub keys: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormModel {
    pub file: String,
    /// `extension_info` | `node` | `mission` | `theme` | `people`
    pub kind: String,
    pub root_tag: String,
    pub root_present: bool,
    pub fields: Vec<FormField>,
    pub groups: Vec<FormGroup>,
    pub unknown_children: Vec<String>,
    /// Kind-specific caveat shown above the form.
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormUpdate {
    pub text: String,
    pub edits: Vec<TextEdit>,
}

/// 布尔字段的取值语义：`true`/`false` 分别意味着什么（直接取自反编译源码，
/// 见每条的注释来源）。表单用它在下拉框里显示 `true — …` 的灰字解释。
///
/// 键按「字段路径的最后一段、去掉 `@`」匹配，因此 `@activeCheck` 与
/// `activeCheck` 命中同一条。
pub(crate) fn value_hints(key: &str) -> std::collections::BTreeMap<String, String> {
    let leaf = key.rsplit('/').next().unwrap_or(key).trim_start_matches('@');
    let pair: Option<(&str, &str)> = match leaf {
        // Hacknet.Screens/ExtensionsMenuScreen.cs:277-286 —— AllowSave=false 时
        // 扩展菜单只有「新建账号」，没有载入存档入口。
        "AllowSaves" => Some((
            "允许存档：扩展菜单会出现载入存档入口，进度可保留",
            "禁止存档：扩展菜单只有「新建账号」，退出后进度不保留",
        )),
        // Hacknet.Extensions/ExtensionLoader.cs:127
        "StartsWithTutorial" => Some((
            "从官方教程开始：先走教程流程，再进入扩展内容",
            "跳过教程，直接进入扩展内容",
        )),
        "HasIntroStartup" => Some((
            "播放标准开场启动序列（含 IntroStartupSong）",
            "跳过开场序列；非教程扩展会直接自动派发启动任务邮件",
        )),
        // Hacknet/ThemeManager.cs:576-588 —— true 时用 DrawSpriteAspectCorrect
        // 等比缩放，并用 BackgroundImageFillColor 填边。
        "UseAspectPreserveBackgroundScaling" => Some((
            "背景图保持原始宽高比缩放，空白边缘用 BackgroundImageFillColor 填充",
            "背景图拉伸铺满整个窗口（会按窗口比例变形）",
        )),
        // Hacknet/Daemon.cs:54-60 —— false 时 daemon 不注册为默认启动模块，
        // 节点重启后不会自动恢复。
        "allowsDefaultBootModule" => Some((
            "节点上的 daemon 注册为默认启动模块，节点重启后自动恢复",
            "daemon 不注册为默认启动模块，重启后不会自动恢复",
        )),
        // Hacknet/ActiveMission.cs:76-83 —— true 时每帧 isComplete() 达成即 finish()。
        "activeCheck" => Some((
            "每帧检查目标，全部达成即自动完成任务（不必写 missionEnd）",
            "不做自动完成判定：只能靠 missionEnd、条件动作或脚本结束任务",
        )),
        // Hacknet/MailServer.cs:739 —— 回信完成任务时校验回信发件人。
        "shouldIgnoreSenderVerification" => Some((
            "回信完成任务时不校验发件人：任何人回信都算完成",
            "回信发件人必须等于任务邮件的 sender，否则不算完成",
        )),
        "suppress" => Some((
            "抑制该行的提示文本（任务开始/结束时不再弹出这一行）",
            "保留提示文本",
        )),
        // Hacknet/People.cs —— isMale 只影响人物资料里的 Gender 行。
        "isMale" => Some((
            "人物资料里 Gender 显示为 Male",
            "人物资料里 Gender 显示为 Female",
        )),
        "isHacker" => Some((
            "标记为黑客：纳入黑客名单与相关生成/任务逻辑",
            "按普通市民处理",
        )),
        // Hacknet/People.cs:199-207 —— 仅在装了 DLC1 时生效。
        "forceHasNeopals" => Some((
            "强制生成 Neopals 社交账号（需要已安装 DLC1）",
            "不强制生成；该人物可能完全没有 Neopals 账号",
        )),
        _ => None,
    };
    let mut out = std::collections::BTreeMap::new();
    if let Some((yes, no)) = pair {
        out.insert("true".to_string(), yes.to_string());
        out.insert("false".to_string(), no.to_string());
    }
    out
}

// ---------------------------------------------------------------------------
// Game-derived tables
// ---------------------------------------------------------------------------

/// `MissionFunctions.runCommand` commands. Each entry documents the real
/// behavior and any known crash trap; the list is intentionally limited to
/// commands the game actually checks (`MissionFunctions.cs`).
const RUN_COMMANDS: &[(&str, &str, &str)] = &[
    (
        "addRank",
        "给当前 Faction 增加 rank（`currentFaction.addValue(1)`）。正常模式无 Faction 时抛 NullReferenceException（HN409）；`VerificationTests` 模式（TestingPassOnly）会跳过，因此存在“测试通过 ≠ 运行通过”。",
        "Hacknet/MissionFunctions.cs:27-31",
    ),
    (
        "addRankSilent",
        "同 `addRank`，但不播放提示音/不显示通知。正常模式无 Faction 同样会空引用（HN409）。",
        "Hacknet/MissionFunctions.cs:51-56",
    ),
    (
        "addFlags:",
        "前缀命令：`addFlags:name` 添加一个 flag（多个用空格/逗号分隔的写法请以实际文件为准）。",
        "Hacknet/MissionFunctions.cs:59-72",
    ),
    (
        "removeFlags:",
        "前缀命令：`removeFlags:name` 移除 flag。",
        "Hacknet/MissionFunctions.cs:73-89",
    ),
    (
        "setFaction:",
        "前缀命令：`setFaction:idName` 把当前阵营切到指定 Faction；找不到时正常模式静默、测试模式抛异常。",
        "Hacknet/MissionFunctions.cs:90-108",
    ),
    (
        "loadConditionalActions:",
        "前缀命令：`loadConditionalActions:path` 立即加载并执行一个 ConditionalActions 文件（相对扩展目录）。",
        "Hacknet/MissionFunctions.cs:109-114",
    ),
    (
        "addRankFaction:",
        "前缀命令：`addRankFaction:factionId` 给指定阵营加 rank。",
        "Hacknet/MissionFunctions.cs:670-684",
    ),
    (
        "setHubServer:",
        "前缀命令：`setHubServer:nodeId` 设置任务面板的 Hub Server。",
        "Hacknet/MissionFunctions.cs:685-689",
    ),
    (
        "setAssetServer:",
        "前缀命令：`setAssetServer:nodeId` 设置 Asset Server。",
        "Hacknet/MissionFunctions.cs:690-694",
    ),
    (
        "playCustomSong:",
        "前缀命令：`playCustomSong:path` 播放扩展内 `.ogg` 曲目。",
        "Hacknet/MissionFunctions.cs:695-712",
    ),
    (
        "playCustomSongImmediatley:",
        "前缀命令：立即播放扩展内 `.ogg` 曲目（注意命令名拼写为 Immediatley）。",
        "Hacknet/MissionFunctions.cs:713-740",
    ),
    (
        "changeSong",
        "切换背景音乐（FunctionName 后无冒号参数时按默认曲目处理）。",
        "Hacknet/MissionFunctions.cs:146-185",
    ),
    (
        "flashUI",
        "闪烁界面反馈。",
        "Hacknet/MissionFunctions.cs:660-669",
    ),
];

const BUILTIN_THEMES: &[&str] = &[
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

const EXE_NAMES: &[(&str, &str)] = &[
    ("*", "通配符：SAKillExe 把 `*` 改写为空串后用 `Contains(\"\")` 匹配，会结束所有进程"),
];

/// 光标是否正处在输入 `#...#` 替换占位符的位置（返回 `#` 的字节位置与已输入前缀）。
fn replace_token_prefix(text: &str, byte: usize) -> Option<(usize, String)> {
    let before = &text[..byte.min(text.len())];
    let mut start = before.len();
    for (i, ch) in before.char_indices().rev() {
        if ch == '#' {
            start = i;
            break;
        }
        if !(ch.is_ascii_alphanumeric() || ch == '_') {
            return None;
        }
    }
    if start == before.len() {
        return None;
    }
    let prefix = &before[start..];
    if prefix.len() > 32 {
        return None;
    }
    Some((start, prefix.to_string()))
}

/// 输入 `#` 时的内置 `#...#` 替换占位符补全。
fn complete_replace_tokens(text: &str, byte: usize, offset_utf16: u32) -> Option<CompletionList> {
    let (start, prefix) = replace_token_prefix(text, byte)?;
    let mut items = Vec::new();
    for t in builtins::REPLACE_TOKENS {
        let detail = match (t.kind, t.exe, t.port) {
            ("exe", Some(exe), Some(port)) => format!(
                "内置 exe · {exe} · 端口 {port}{}",
                if t.dlc { " · 需要 DLC1" } else { "" }
            ),
            ("theme", _, _) => "内置主题数据".to_string(),
            ("firmware", _, _) => "起搏器固件数据".to_string(),
            ("path", _, _) => "扩展目录路径".to_string(),
            ("marker", _, _) => "任务 posting 警告条标记".to_string(),
            _ => "玩家/随机文本变量".to_string(),
        };
        let kind = match t.kind {
            "exe" | "firmware" => "file",
            "theme" => "theme",
            _ => "value",
        };
        let mut it = item(
            t.token,
            kind,
            detail,
            builtins::token_markdown(t),
            &["Hacknet/ComputerLoader.cs:1995-2047".to_string()],
        );
        it.sort_text = format!("0_{}", t.token);
        if t.dlc {
            it.risk = Some("需要 DLC1".into());
        }
        items.push(it);
    }
    Some(CompletionList {
        context: "replace_token".into(),
        prefix,
        replace_from: byte_to_utf16(text, start as u32).unwrap_or(offset_utf16),
        replace_to: offset_utf16,
        items,
        note: Some(format!(
            "游戏内置 #...# 替换占位符 {} 个（含 DLC 标记）",
            builtins::REPLACE_TOKENS.len()
        )),
    })
}

/// 内置 exe 文件名候选（用于 file@name / AddAsset@FileName / DeleteFile@FileName 等）。
fn builtin_exe_items() -> Vec<CompletionItem> {
    let mut out = Vec::new();
    for e in builtins::BUILTIN_EXES
        .iter()
        .chain(builtins::EXTRA_EXES.iter())
    {
        let mut it = item(
            e.file_name,
            "file",
            format!("内置 exe · 端口 {} · 内容写 {}", e.port, e.token),
            format!(
                "**{}**（游戏内识别名 `{}`，端口 {}）\n\n{}\n\n文件内容写 `{}`，加载时由 `ComputerLoader.filter()` 替换成程序数据。{}",
                e.file_name,
                e.actual_name,
                e.port,
                e.desc,
                e.token,
                if e.dlc {
                    "\n\n⚠ 需要安装 DLC1，否则占位符原样残留。"
                } else {
                    ""
                }
            ),
            &[
                "Hacknet/PortExploits.cs:45-282".to_string(),
                "Hacknet/ComputerLoader.cs:1995-2047".to_string(),
            ],
        );
        it.sort_text = format!("0_{}", e.file_name.to_ascii_lowercase());
        if e.dlc {
            it.risk = Some("需要 DLC1".into());
        }
        out.push(it);
    }
    out
}

/// 悬停位置上的 `#...#` 占位符。
fn token_at_byte(text: &str, byte: usize) -> Option<&'static builtins::ReplaceToken> {
    let byte = byte.min(text.len());
    let head = &text[..byte];
    let hash = head.rfind('#')?;
    let tail = &text[hash + 1..];
    let end_rel = tail.find('#')?;
    let end = hash + 1 + end_rel + 1;
    if byte > end {
        return None;
    }
    let inner = &text[hash + 1..end - 1];
    if inner.is_empty()
        || inner.len() > 40
        || !inner.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return None;
    }
    builtins::token_info(&text[hash..end])
}

// ---------------------------------------------------------------------------
// Context detection
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum RawCtx {
    None,
    TagName {
        parent_stack: Vec<String>,
        /// 当前父元素已存在的直接子元素名（用于跳过不可重复的标签）。
        existing: Vec<String>,
        closing: bool,
        prefix: String,
        replace_start: usize,
    },
    AttrName {
        tag: String,
        prefix: String,
        replace_start: usize,
        existing: Vec<String>,
    },
    AttrValue {
        tag: String,
        attr: String,
        prefix: String,
        replace_start: usize,
    },
    Content {
        stack: Vec<String>,
        existing: Vec<String>,
        prefix: String,
        replace_start: usize,
    },
}

fn byte_offset(text: &str, offset_utf16: u32) -> usize {
    let byte = hnx_text::utf16_to_byte(text, offset_utf16).unwrap_or(text.len() as u32);
    let mut b = (byte as usize).min(text.len());
    while b > 0 && !text.is_char_boundary(b) {
        b -= 1;
    }
    b
}

fn in_comment(text: &str, byte: usize) -> bool {
    let before = &text[..byte];
    let open = before.rfind("<!--");
    let close = before.rfind("-->");
    match (open, close) {
        (Some(o), Some(c)) => o > c,
        (Some(_), None) => true,
        _ => false,
    }
}

fn in_cdata(text: &str, byte: usize) -> bool {
    let before = &text[..byte];
    let open = before.rfind("<![CDATA[");
    let close = before.rfind("]]>");
    match (open, close) {
        (Some(o), Some(c)) => o > c,
        (Some(_), None) => true,
        _ => false,
    }
}

/// 最内层未闭合元素的祖先链（从根到当前元素），以及当前元素已存在的直接子元素名。
fn open_scope(prefix: &str) -> (Vec<String>, Vec<String>) {
    if !prefix.contains('<') {
        return (Vec::new(), Vec::new());
    }
    let cst = hnx_xml::parse(prefix);
    let mut best: Option<&Element> = None;
    for e in &cst.elements {
        if !e.self_closing && e.close_start.is_none() && (e.open_end as usize) <= prefix.len() {
            if best.map(|b| e.start >= b.start).unwrap_or(true) {
                best = Some(e);
            }
        }
    }
    let children = best
        .map(|e| {
            e.children
                .iter()
                .map(|&c| cst.elements[c].name.clone())
                .collect()
        })
        .unwrap_or_default();
    let mut stack = Vec::new();
    let mut cur = best;
    while let Some(e) = cur {
        stack.push(e.name.clone());
        cur = e.parent.map(|p| &cst.elements[p]);
    }
    stack.reverse();
    (stack, children)
}

fn is_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n')
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | ':' | '.')
}

#[derive(Debug, Clone)]
enum ScanResult {
    TagName { prefix: String, replace_start: usize },
    AttrName { tag: String, prefix: String, replace_start: usize, existing: Vec<String> },
    AttrValue { tag: String, attr: String, prefix: String, replace_start: usize },
}

/// Scan an open start tag body (text after `<`) up to the cursor.
fn scan_tag_body(body: &str) -> ScanResult {
    let bytes = body.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i < len && !is_ws(bytes[i]) && bytes[i] != b'/' && bytes[i] != b'>' && bytes[i] != b'=' {
        i += 1;
    }
    let name = &body[..i];
    if i == len {
        return ScanResult::TagName {
            prefix: name.to_string(),
            replace_start: 0,
        };
    }
    let tag = name.to_string();
    let mut existing: Vec<String> = Vec::new();
    loop {
        while i < len && is_ws(bytes[i]) {
            i += 1;
        }
        if i >= len {
            return ScanResult::AttrName {
                tag,
                prefix: String::new(),
                replace_start: len,
                existing,
            };
        }
        if bytes[i] == b'/' || bytes[i] == b'>' {
            i += 1;
            continue;
        }
        let an_start = i;
        while i < len
            && !is_ws(bytes[i])
            && bytes[i] != b'='
            && bytes[i] != b'/'
            && bytes[i] != b'>'
        {
            i += 1;
        }
        let an = &body[an_start..i];
        if i == len {
            return ScanResult::AttrName {
                tag,
                prefix: an.to_string(),
                replace_start: an_start,
                existing,
            };
        }
        let mut j = i;
        while j < len && is_ws(bytes[j]) {
            j += 1;
        }
        if j >= len {
            return ScanResult::AttrName {
                tag,
                prefix: String::new(),
                replace_start: len,
                existing,
            };
        }
        existing.push(an.to_string());
        if bytes[j] != b'=' {
            i = j;
            continue;
        }
        j += 1;
        while j < len && is_ws(bytes[j]) {
            j += 1;
        }
        if j >= len {
            return ScanResult::AttrValue {
                tag,
                attr: an.to_string(),
                prefix: String::new(),
                replace_start: len,
            };
        }
        let q = bytes[j];
        if q == b'"' || q == b'\'' {
            let val_start = j + 1;
            let mut k = val_start;
            let mut closed = false;
            while k < len {
                if bytes[k] == q {
                    closed = true;
                    break;
                }
                k += 1;
            }
            if !closed {
                return ScanResult::AttrValue {
                    tag,
                    attr: an.to_string(),
                    prefix: body[val_start..].to_string(),
                    replace_start: val_start,
                };
            }
            i = k + 1;
            continue;
        }
        let val_start = j;
        let mut k = j;
        while k < len && !is_ws(bytes[k]) && bytes[k] != b'>' && bytes[k] != b'/' {
            k += 1;
        }
        if k == len {
            return ScanResult::AttrValue {
                tag,
                attr: an.to_string(),
                prefix: body[val_start..].to_string(),
                replace_start: val_start,
            };
        }
        i = k;
    }
}

fn analyze_ctx(text: &str, byte: usize) -> RawCtx {
    if in_comment(text, byte) || in_cdata(text, byte) {
        return RawCtx::None;
    }
    let before = &text[..byte];
    let bytes = before.as_bytes();
    let mut in_tag = false;
    let mut quote = 0u8;
    let mut tag_start = 0usize;
    for (i, &c) in bytes.iter().enumerate() {
        if in_tag {
            if quote != 0 {
                if c == quote {
                    quote = 0;
                }
            } else if c == b'"' || c == b'\'' {
                quote = c;
            } else if c == b'>' {
                in_tag = false;
            }
        } else if c == b'<' {
            in_tag = true;
            tag_start = i;
        }
    }
    if !in_tag {
        // element content: take the current word as prefix
        let mut start = byte;
        for (idx, ch) in before.char_indices().rev() {
            if is_name_char(ch) {
                start = idx;
            } else {
                break;
            }
        }
        let (stack, existing) = open_scope(before);
        return RawCtx::Content {
            stack,
            existing,
            prefix: before[start..].to_string(),
            replace_start: start,
        };
    }
    let (parent_stack, parent_children) = open_scope(&text[..tag_start]);
    let body = &text[tag_start + 1..byte];
    if body.starts_with('!') || body.starts_with('?') {
        return RawCtx::None;
    }
    if let Some(rest) = body.strip_prefix('/') {
        let prefix_chars: String = rest.chars().take_while(|c| is_name_char(*c)).collect();
        // The whole rest must be the closing tag name for completion.
        if prefix_chars.len() == rest.chars().count() || rest.len() == prefix_chars.len() {
            return RawCtx::TagName {
                parent_stack,
                existing: parent_children,
                closing: true,
                replace_start: tag_start + 2,
                prefix: rest.to_string(),
            };
        }
        return RawCtx::None;
    }
    match scan_tag_body(body) {
        ScanResult::TagName { prefix, replace_start } => RawCtx::TagName {
            parent_stack,
            existing: parent_children,
            closing: false,
            prefix,
            replace_start: tag_start + 1 + replace_start,
        },
        ScanResult::AttrName {
            tag,
            prefix,
            replace_start,
            existing,
        } => RawCtx::AttrName {
            tag,
            prefix,
            replace_start: tag_start + 1 + replace_start,
            existing,
        },
        ScanResult::AttrValue {
            tag,
            attr,
            prefix,
            replace_start,
        } => RawCtx::AttrValue {
            tag,
            attr,
            prefix,
            replace_start: tag_start + 1 + replace_start,
        },
    }
}

// ---------------------------------------------------------------------------
// Schema helpers
// ---------------------------------------------------------------------------

fn tag_spec<'a>(schema: &'a Schema, kind: &str, tag: &str) -> Option<&'a TagSpec> {
    match kind {
        "extension_info" => schema.extension_info.tags.get(tag),
        "node" => schema
            .node
            .tags
            .get(tag)
            .or_else(|| schema.node.daemons.get(tag)),
        "mission" => schema.mission.tags.get(tag),
        "actions" => schema
            .conditions
            .get(tag)
            .or_else(|| schema.unregistered_conditions.get(tag))
            .or_else(|| schema.actions.get(tag)),
        _ => None,
    }
}

fn root_tag<'a>(schema: &'a Schema, kind: &str) -> Option<&'a str> {
    match kind {
        "extension_info" => Some(schema.extension_info.root_tag.as_str()),
        "node" => Some(schema.node.root_tag.as_str()),
        "mission" => Some(schema.mission.root_tag.as_str()),
        "actions" => Some(schema.conditional_actions_root.as_str()),
        _ => None,
    }
}

fn root_attrs<'a>(schema: &'a Schema, kind: &str) -> Option<&'a BTreeMap<String, AttrSpec>> {
    match kind {
        "node" => Some(&schema.node.root_attrs),
        "mission" => Some(&schema.mission.root_attrs),
        _ => None,
    }
}

fn attrs_for<'a>(
    schema: &'a Schema,
    kind: &str,
    tag: &str,
) -> Option<&'a BTreeMap<String, AttrSpec>> {
    if root_tag(schema, kind) == Some(tag) {
        return root_attrs(schema, kind);
    }
    tag_spec(schema, kind, tag).map(|s| &s.attrs)
}

/// Tags allowed as direct children of `parent_stack` in a document of `kind`.
fn allowed_children<'a>(
    schema: &'a Schema,
    kind: &str,
    stack: &[String],
) -> Vec<(&'a str, Option<&'a TagSpec>, &'static str, bool)> {
    // returns (name, spec, group label, is_unregistered_condition)
    let mut out = Vec::new();
    let depth = stack.len();
    let last = stack.last().map(|s| s.as_str()).unwrap_or("");
    let root = root_tag(schema, kind).unwrap_or("");
    let at_root = depth == 0 || (depth == 1 && last == root);
    match kind {
        "extension_info" if at_root => {
            for (name, spec) in &schema.extension_info.tags {
                out.push((name.as_str(), Some(spec), "ExtensionInfo", false));
            }
        }
        "node" if at_root => {
            for (name, spec) in &schema.node.tags {
                out.push((name.as_str(), Some(spec), "节点标签", false));
            }
            for (name, spec) in &schema.node.daemons {
                out.push((name.as_str(), Some(spec), "核心 Daemon", false));
            }
        }
        "mission" if at_root => {
            let nested_only = [
                "goal",
                "sender",
                "subject",
                "body",
                "attachments",
                "branch",
                "note",
                "link",
                "account",
            ];
            for (name, spec) in &schema.mission.tags {
                if !nested_only.contains(&name.as_str()) {
                    out.push((name.as_str(), Some(spec), "任务标签", false));
                }
            }
        }
        "mission" if depth >= 2 && last == "goals" => {
            if let Some(spec) = schema.mission.tags.get("goal") {
                out.push(("goal", Some(spec), "任务目标", false));
            }
        }
        "mission" if depth >= 2 && last == "branchMissions" => {
            if let Some(spec) = schema.mission.tags.get("branch") {
                out.push(("branch", Some(spec), "分支任务", false));
            }
        }
        "mission" if depth >= 2 && last == "email" => {
            for n in ["sender", "subject", "body", "attachments"] {
                if let Some(spec) = schema.mission.tags.get(n) {
                    out.push((n, Some(spec), "邮件字段", false));
                }
            }
        }
        // 邮件附件：note / link / account 都可重复（ComputerLoader.cs:1870-1959）。
        "mission" if depth >= 2 && last == "attachments" => {
            for n in ["note", "link", "account"] {
                if let Some(spec) = schema.mission.tags.get(n) {
                    out.push((n, Some(spec), "邮件附件", false));
                }
            }
        }
        "actions" if at_root => {
            for (name, spec) in &schema.conditions {
                out.push((name.as_str(), Some(spec), "条件（已注册）", false));
            }
            for (name, spec) in &schema.unregistered_conditions {
                out.push((name.as_str(), Some(spec), "条件（未注册，写入即失效）", true));
            }
        }
        "actions" if depth >= 2 => {
            // inside a condition (or unknown nested block): offer all actions
            let is_cond = schema.conditions.contains_key(last)
                || schema.unregistered_conditions.contains_key(last);
            if is_cond || depth == 2 && last == root {
                if last == root {
                    // direct child of ConditionalActions handled by at_root; this
                    // branch only guards odd shapes.
                } else {
                    for (name, spec) in &schema.actions {
                        out.push((name.as_str(), Some(spec), "动作", false));
                    }
                }
            }
        }
        _ => {}
    }
    out
}

fn spec_risk(kind: &str, name: &str, spec: &TagSpec, unregistered: bool) -> Option<String> {
    if unregistered {
        return Some("error: 此类存在于源码但不在 SerializableCondition.Deserialize 的 5 项字典中，写入即无法反序列化".into());
    }
    if kind == "actions" && schema_has_no_risk(name) {
        return None;
    }
    if let Some(note) = &spec.note {
        if !note.trim().is_empty() {
            return Some(format!("info: {note}"));
        }
    }
    match name {
        "KillExe" => Some("warning: `ExeName=\"*\"` 会改写为空串并匹配所有进程（HN408）".into()),
        "RunFunction" => Some("warning: 未知 FunctionName 只是静默无操作；addRank 无 Faction 在正常模式会空引用（HN409）".into()),
        "AddIRCMessage" => Some("info: 消息文本是元素内容；Delay>0 时用 TargetComp 作延迟宿主，没有 DelayHost 属性".into()),
        "portsForCrack" => Some("info: 语义换算 `portsNeededForCrack = val - 1`（val=-1 时忽略）".into()),
        "Instantly" => Some("warning: 带 needsMissionComplete=\"true\" 且 currentMission 为空时 HasMission 判定可能空引用（HN410）".into()),
        "logo" => Some("error: 游戏只识别 Logo.png；Logo.jpg 会走 .png 重命名分支导致扩展信息读取失败（HN103）".into()),
        _ => None,
    }
}

fn schema_has_no_risk(_name: &str) -> bool {
    false
}

fn format_attrs_markdown(attrs: &BTreeMap<String, AttrSpec>) -> String {
    if attrs.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    out.push_str("**属性**\n\n| 属性 | 类型 | 必填 | 默认 | 说明 |\n|---|---|---|---|---|\n");
    for (name, spec) in attrs {
        let req = if spec.required { "是" } else { "否" };
        let default = spec
            .default
            .as_ref()
            .map(|v| match v {
                serde_json::Value::String(s) => format!("`{s}`"),
                other => format!("`{other}`"),
            })
            .unwrap_or_else(|| "—".into());
        let docs = spec.docs.clone().unwrap_or_default().replace('\n', " ");
        let values = spec
            .values
            .as_ref()
            .map(|v| format!(" 取值：{}", v.join(" / ")))
            .unwrap_or_default();
        out.push_str(&format!(
            "| `{name}` | `{}` | {req} | {default} | {docs}{values} |\n",
            spec.ty
        ));
    }
    out.push('\n');
    out
}

fn spec_markdown(title: &str, spec: &TagSpec, kind: &str, name: &str, unregistered: bool) -> String {
    let mut md = format!("### {title}\n\n");
    if !spec.docs.trim().is_empty() {
        md.push_str(spec.docs.trim());
        md.push_str("\n\n");
    }
    if spec.registered == false {
        md.push_str("**未注册**：不在游戏反序列化字典中。\n\n");
    }
    if let Some(risk) = spec_risk(kind, name, spec, unregistered) {
        md.push_str(&format!("> **提示**：{risk}\n\n"));
    }
    md.push_str(&format_attrs_markdown(&spec.attrs));
    if !spec.effects.is_empty() {
        md.push_str("**内建效果（声明式）**\n\n");
        for eff in &spec.effects {
            let json = serde_json::to_string(eff).unwrap_or_default();
            md.push_str(&format!("- `{json}`\n"));
        }
        md.push('\n');
    }
    if !spec.sources.is_empty() {
        md.push_str("**源码依据**\n\n");
        for s in &spec.sources {
            md.push_str(&format!("- `{s}`\n"));
        }
    }
    md
}

fn attr_markdown(name: &str, spec: &AttrSpec) -> String {
    let mut md = format!("### 属性 `{name}`\n\n");
    if let Some(docs) = &spec.docs {
        if !docs.trim().is_empty() {
            md.push_str(docs.trim());
            md.push_str("\n\n");
        }
    }
    md.push_str(&format!(
        "- 类型：`{}`\n- 必填：{}\n",
        spec.ty,
        if spec.required { "是（缺失会导致反序列化失败或取值失败）" } else { "否" }
    ));
    if let Some(default) = &spec.default {
        md.push_str(&format!("- 默认值：`{default}`\n"));
    }
    if let Some(values) = &spec.values {
        md.push_str(&format!("- 可选值：{}\n", values.iter().map(|v| format!("`{v}`")).collect::<Vec<_>>().join(" / ")));
    }
    if !spec.sources.is_empty() {
        md.push_str("\n**源码依据**\n\n");
        for s in &spec.sources {
            md.push_str(&format!("- `{s}`\n"));
        }
    }
    md
}

// ---------------------------------------------------------------------------
// Completion
// ---------------------------------------------------------------------------

fn item(
    label: impl Into<String>,
    kind: &str,
    detail: impl Into<String>,
    documentation: impl Into<String>,
    sources: &[String],
) -> CompletionItem {
    let label = label.into();
    CompletionItem {
        sort_text: label.clone(),
        label,
        kind: kind.into(),
        detail: detail.into(),
        documentation: documentation.into(),
        sources: sources.to_vec(),
        risk: None,
        insert: None,
    }
}

/// 光标所在行的前导空白，作为 snippet 换行时的基准缩进。
fn line_indent(text: &str, byte: usize) -> &str {
    let byte = byte.min(text.len());
    let start = text[..byte].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line = &text[start..byte];
    let end = line
        .char_indices()
        .find(|(_, c)| *c != ' ' && *c != '\t')
        .map(|(i, _)| i)
        .unwrap_or(line.len());
    &line[..end]
}

/// 除 schema 的 leaf-list `ty` 之外，还有元素文本内容的标签。
const TEXT_CONTENT_TAGS: &[&str] = &[
    "sender",
    "subject",
    "body",
    "note",
    "posting",
    "missionStart",
    "missionEnd",
    "nextMission",
    "branch",
    "file",
    "encryptedFile",
    "memoryDumpFile",
];

fn text_default(name: &str) -> &'static str {
    match name {
        "sender" => "发送者",
        "subject" => "邮件主题",
        "body" => "邮件内容",
        "note" => "笔记内容",
        _ => "",
    }
}

/// 生成标签插入模板（`${n:默认值}` 是占位符，语法与 VS Code snippet 一致）：
/// - 必填属性带默认值；
/// - 根元素 → 多行占位；
/// - 有文本内容的标签 → 单行占位（无默认值时分三行）；
/// - 其余 → 自闭合 ` />`。
fn tag_snippet(schema: &Schema, kind: &str, name: &str, indent: &str) -> String {
    let is_root = root_tag(schema, kind) == Some(name);
    let attrs = if is_root {
        root_attrs(schema, kind)
    } else {
        tag_spec(schema, kind, name).map(|s| &s.attrs)
    };
    let mut out = format!("<{name}");
    let mut index = 1;
    if let Some(attrs) = attrs {
        for (attr, spec) in attrs {
            if !spec.required {
                continue;
            }
            let default = spec.default.as_ref().map(json_to_string).unwrap_or_default();
            let placeholder = if default.is_empty() {
                format!("${{{index}}}")
            } else {
                format!("${{{index}:{default}}}")
            };
            out.push_str(&format!(" {attr}=\"{placeholder}\""));
            index += 1;
        }
    }
    let has_text = !is_root
        && (tag_spec(schema, kind, name)
            .map(|s| s.ty.is_some())
            .unwrap_or(false)
            || TEXT_CONTENT_TAGS.contains(&name));
    if is_root {
        out.push_str(&format!(">\n{indent}  ${{{index}}}\n{indent}</{name}>"));
    } else if has_text {
        let default = text_default(name);
        if default.is_empty() {
            out.push_str(&format!(">\n{indent}  ${{{index}}}\n{indent}</{name}>"));
        } else {
            out.push_str(&format!(">${{{index}:{default}}}</{name}>"));
        }
    } else {
        out.push_str(" />");
    }
    out
}

/// 模组注册的自定义 XML 元素候选（标签名 + 来源/说明）。
fn mod_tag_item(t: &hnx_mod::ModXmlTag, detail: String) -> CompletionItem {
    let mut doc = format!(
        "Pathfinder 模组 `{}`（{}）通过 [{}] 注册的自定义 XML 元素。",
        t.mod_file, t.class, t.kind
    );
    if !t.attrs.is_empty() {
        let attrs: Vec<String> = t
            .attrs
            .iter()
            .map(|a| {
                if a.is_content {
                    format!("{}（元素文本内容，{}）", a.name, a.type_name)
                } else {
                    format!("{}=\"{}\"（XML 参数，{}）", a.name, a.name, a.type_name)
                }
            })
            .collect();
        doc.push_str(&format!("\n可用参数：{}", attrs.join("，")));
    }
    item(
        t.tag.clone(),
        "tag",
        detail,
        doc,
        &[format!("Plugins: {}", t.mod_file)],
    )
}

/// 生成模组标签插入模板：非内容成员作为属性占位符，存在 [XMLStorage(IsContent=true)]
/// 成员时生成成对标签和文本占位符。
fn mod_tag_snippet(t: &hnx_mod::ModXmlTag, _indent: &str) -> String {
    let mut out = format!("<{}", t.tag);
    let mut idx = 1;
    let mut has_content = false;
    for a in &t.attrs {
        if a.is_content {
            has_content = true;
            continue;
        }
        out.push_str(&format!(" {}=\"${{{idx}}}\"", a.name));
        idx += 1;
    }
    if has_content {
        out.push_str(&format!(">${{{idx}}}</{}>", t.tag));
    } else {
        out.push_str(" />");
    }
    out
}

fn attr_detail(spec: &AttrSpec) -> String {
    let mut parts = vec![spec.ty.clone()];
    if spec.required {
        parts.push("必填".into());
    }
    if let Some(d) = &spec.default {
        parts.push(format!("默认 {d}"));
    }
    if let Some(values) = &spec.values {
        parts.push(format!("取值 {}", values.join("|")));
    }
    parts.join(" · ")
}

fn node_items(project: &Project, prefix: &str) -> Vec<CompletionItem> {
    let mut out = Vec::new();
    let q = prefix.trim();
    for n in &project.nodes {
        let ip = n.ip.as_deref().unwrap_or("(随机生成 IP)");
        let daemon_note = if n.has_daemon("IRCDaemon") || n.has_daemon("FastActionHost") {
            " · 支持延迟动作"
        } else {
            ""
        };
        let doc_md = format!(
            "**节点** `{}`\n\n- 名称：{}\n- IP：{}\n- 来源：`{}`\n- 类型：`{}`\n- Daemon：{}{}\n\n游戏按 `ip → idName → name` 的顺序取 `netMap` 首个命中节点。",
            n.id_name,
            n.name,
            ip,
            project.doc(n.doc).rel_path,
            n.comp_type,
            if n.daemons.is_empty() { "无".to_string() } else { n.daemons.join(", ") },
            daemon_note
        );
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut push = |label: String, detail: &str, out: &mut Vec<CompletionItem>| {
            if !seen.insert(label.clone()) {
                return;
            }
            let is_primary = label == n.id_name;
            let mut it = item(
                label,
                "node",
                format!("{detail} · {}", n.name),
                doc_md.clone(),
                &["Hacknet/Programs.cs:1570-1580".to_string()],
            );
            if is_primary {
                it.sort_text = format!("0_{}", it.label);
            }
            out.push(it);
        };
        push(n.id_name.clone(), "节点 idName", &mut out);
        if let Some(ip) = &n.ip {
            if !ip.is_empty() && ip != "UNKNOWN" {
                push(ip.clone(), "节点 ip", &mut out);
            }
        }
        if !n.name.is_empty() && n.name != "UNKNOWN" && !n.name.contains('#') {
            push(n.name.clone(), "节点 name", &mut out);
        }
        let _ = q;
    }
    out
}

fn file_items(project: &Project, kinds: &[&str]) -> Vec<CompletionItem> {
    let mut out = Vec::new();
    for d in &project.docs {
        let kind = match d.kind {
            hnx_model::DocKind::Mission => "mission",
            hnx_model::DocKind::ConditionalActions => "actions",
            hnx_model::DocKind::Node => "node",
            hnx_model::DocKind::Theme => "theme",
            hnx_model::DocKind::Faction => "faction",
            hnx_model::DocKind::People => "people",
            hnx_model::DocKind::WebPage => "web",
            hnx_model::DocKind::HackerScript => "hackerscript",
            hnx_model::DocKind::Text => "docs",
            hnx_model::DocKind::ExtensionInfo => "extension_info",
            hnx_model::DocKind::Unknown => "other",
        };
        if !kinds.is_empty() && !kinds.contains(&kind) {
            continue;
        }
        if kind == "extension_info" {
            continue;
        }
        let mut it = item(
            d.rel_path.clone(),
            "file",
            format!("工程文件 · {kind}"),
            format!("相对扩展根目录的路径：`{}`", d.rel_path),
            &[],
        );
        it.sort_text = d.rel_path.clone();
        out.push(it);
    }
    out
}

fn value_items(
    project: &Project,
    kind: &str,
    tag: &str,
    attr: &str,
    prefix: &str,
) -> (Vec<CompletionItem>, Option<String>) {
    let mut items: Vec<CompletionItem> = Vec::new();
    let mut note: Option<String> = None;
    match (tag, attr) {
        ("RunFunction", "FunctionName") => {
            for (name, docs, src) in RUN_COMMANDS {
                let mut it = item(
                    *name,
                    "command",
                    if name.ends_with(':') { "前缀命令，需接参数" } else { "MissionFunctions 命令" },
                    *docs,
                    &[src.to_string()],
                );
                if name.starts_with("addRank") {
                    it.risk = Some("warning: 无 Faction 时正常模式空引用（HN409）".into());
                }
                items.push(it);
            }
            // Also offer concrete addFlags:/setFaction:/... suggestions from the project.
            let mut flags: BTreeSet<String> = BTreeSet::new();
            for (flag, spans) in &project.flag_usage().writers {
                let _ = spans;
                flags.insert(flag.clone());
            }
            for flag in flags {
                let mut it = item(
                    format!("addFlags:{flag}"),
                    "command",
                    "添加 flag（工程内已出现）",
                    format!("`addFlags:{flag}`"),
                    &["Hacknet/MissionFunctions.cs:59-72".to_string()],
                );
                it.sort_text = format!("1_{}", it.label);
                items.push(it);
            }
        }
        (_, "StartingTheme") => {
            for t in BUILTIN_THEMES {
                let it = item(
                    *t,
                    "theme",
                    "内置主题",
                    format!("OSTheme.{t}（内置）。扩展内自定义主题文件请填写相对路径，如 `Themes/Black.xml`。"),
                    &["Hacknet/OSTheme.cs:3-18".to_string()],
                );
                items.push(it);
            }
            let themes = file_items(project, &["theme"]);
            items.extend(themes);
        }
        (
            "StartingMission" | "StartingActions" | "Faction" | "ActionsToRunOnSequencerStart",
            _,
        ) if kind == "extension_info" => {
            let file_kinds: &[&str] = match tag {
                "StartingMission" => &["mission"],
                "StartingActions" | "ActionsToRunOnSequencerStart" => &["actions"],
                _ => &["faction"],
            };
            items.extend(file_items(project, file_kinds));
            if tag == "StartingMission" || tag == "StartingActions" {
                let it = item(
                    "NONE",
                    "value",
                    "无启动任务/动作",
                    "`NONE` 被 ReadExtensionInfo 解析为 null；但官方 `VerifyExtensionInfo` 仍检查 `路径/NONE` 文件存在，会对 `StartingMission=NONE` 误报（HN105）。",
                    &["Hacknet.Extensions/ExtensionInfo.cs:107-123".to_string(), "Hacknet.Extensions/ExtensionInfo.cs:256-258".to_string()],
                );
                items.push(it);
            }
        }
        ("goal", "type") => {
            for t in &project.schema.mission.goal_types {
                let it = item(
                    t.clone(),
                    "value",
                    "goal 类型",
                    format!("任务目标类型 `{t}`。target 的语义随类型变化（节点 id/IP、文本、文件名、flag 等），Hacknet 源码 `ComputerLoader.readMission` 按此字符串分支。"),
                    &["Hacknet/ComputerLoader.cs:1320-1650".to_string()],
                );
                items.push(it);
            }
        }
        (_, "DelayHost") | (_, "TargetComp") => {
            items.extend(node_items(project, prefix));
            note = Some("延迟宿主必须带 `<IRCDaemon/>` 或 `<FastActionHost/>`；`AddIRCMessage` 复用 `TargetComp` 作宿主。".into());
        }
        (
            "link" | "dlink" | "positionNear",
            "target",
        ) => {
            items.extend(node_items(project, prefix));
            note = match tag {
                "link" => Some("`link` 在加载时立即解析；找不到目标会被游戏静默忽略。".into()),
                "dlink" => Some("`dlink` 延迟到 `postAllLoadedActions` 解析；找不到目标会被静默忽略，拓扑中以虚线占位。".into()),
                _ => Some("`positionNear` 只影响地图位置，不是连接。".into()),
            };
        }
        (_, "Filepath") | (_, "path") => {
            items.extend(file_items(project, &[]));
        }
        (_, "exeName") | (_, "ExeName") => {
            items.extend(builtin_exe_items());
            for (name, docs) in EXE_NAMES {
                items.push(item(
                    *name,
                    "value",
                    "可执行文件名",
                    *docs,
                    &["Hacknet/SAKillExe.cs:17-31".to_string()],
                ));
            }
            for e in &project.mods.mods {
                for x in &e.exes {
                    if !x.code.is_empty() {
                        items.push(item(
                            x.code.clone(),
                            "value",
                            format!("模组 EXE · {}", x.kind_label),
                            format!(
                                "由 `{}` 提供（{}，{}）：{}",
                                e.file_name, x.class, x.name, x.description
                            ),
                            &[format!("Plugins: {}", e.file_name)],
                        ));
                    }
                    if !x.name.is_empty() {
                        items.push(item(
                            x.name.clone(),
                            "value",
                            format!("模组 EXE 名 · {}", x.kind_label),
                            format!(
                                "由 `{}` 提供（{}），代号 {}。",
                                e.file_name,
                                x.class,
                                if x.code.is_empty() { "未识别" } else { &x.code }
                            ),
                            &[format!("Plugins: {}", e.file_name)],
                        ));
                    }
                }
            }
        }
        // 内置主题引用：customthemefile 的 themePath、SwitchToTheme 的
        // ThemePathOrName 都接受「内置主题名」或「主题文件路径」两种写法。
        (_, "themePath") | (_, "ThemePathOrName") => {
            for t in BUILTIN_THEMES {
                let it = item(
                    *t,
                    "theme",
                    "内置主题名",
                    format!(
                        "`{t}` 是游戏内置主题；填这里等于切换/引用 `ThemeManager.getThemeDataString(OSTheme.{t})`。也可以改填扩展内的主题文件相对路径。"
                    ),
                    &["Hacknet/OSTheme.cs:3-18".to_string(), "Hacknet/ThemeManager.cs:576-620".to_string()],
                );
                items.push(it);
            }
            items.extend(file_items(project, &["theme"]));
            note = Some(
                "内置主题名与主题文件路径二选一；`customthemefile` 用于给节点挂一个自定义主题文件，`SwitchToTheme` 用于全局切换主题。"
                    .into(),
            );
        }
        // 文件槽位：这里是「游戏自带 exe」最常见的落点（内容写 #XXX#）。
        ("file", "name")
        | ("encryptedFile", "name")
        | (_, "FileContents")
        | (_, "FileName")
        | (_, "SourceFileName") => {
            items.extend(builtin_exe_items());
            note = Some(
                "游戏自带 exe 的写法：文件名用内置名（如 SSHCrack.exe），内容写对应占位符 `#SSH_CRACK#`，加载时由游戏替换成真实程序数据。"
                    .into(),
            );
        }
        (_, "id") if tag == "ExternalCounterpart" => {
            for name in ["avconServer", "cs", "csec", "enTech"] {
                // Only advertise names the schema actually mentions; otherwise
                // leave free text (the game resolves via getIPForServerName).
                let _ = name;
            }
            note = Some("`id` 是外部服务器名（getIPForServerName 的输入）；`name` 是端点 idName。".into());
        }
        _ => {}
    }
    // Generic fallback: if attr spec has enum values.
    let spec_values = tag_spec(&project.schema, kind, tag)
        .and_then(|s| s.attrs.get(attr))
        .and_then(|a| a.values.clone())
        .or_else(|| {
            if root_tag(&project.schema, kind) == Some(tag) {
                root_attrs(&project.schema, kind)
                    .and_then(|m| m.get(attr))
                    .and_then(|a| a.values.clone())
            } else {
                None
            }
        });
    if items.is_empty() {
        if let Some(values) = spec_values {
            for v in values {
                items.push(item(
                    v,
                    "value",
                    "枚举值",
                    format!("`{attr}` 的合法取值。"),
                    &[],
                ));
            }
        }
    }
    // If we have target-like attribute but tag was unknown, offer nodes.
    if items.is_empty()
        && matches!(
            attr,
            "target" | "TargetComp" | "Computer" | "SourceComp" | "Source" | "Owner" | "Comp" | "comp"
        )
    {
        items.extend(node_items(project, prefix));
    }
    (items, note)
}

/// HackerScript 的一条命令（名称 / 插入模板 / 说明）。
struct ScriptCommand {
    name: &'static str,
    insert: &'static str,
    doc: &'static str,
}

/// 命令表逐条对应 `Hacknet/HackerScriptExecuter.cs` 的 switch 分支。
const SCRIPT_COMMANDS: &[ScriptCommand] = &[
    ScriptCommand {
        name: "config",
        insert: "config ${1:targetId} ${2:sourceId} ${3:5}",
        doc: "切换脚本作用的机器并设置超时：`config <target> <source> <秒>`。target/source 可以是节点 id / ip / name。",
    },
    ScriptCommand {
        name: "delay",
        insert: "delay ${1:1}",
        doc: "等待指定秒数（浮点）。",
    },
    ScriptCommand { name: "connect", insert: "connect", doc: "让脚本里的 target 机器连接到 source 机器。" },
    ScriptCommand {
        name: "openPort",
        insert: "openPort ${1:22}",
        doc: "在 target 机器上打开指定端口。",
    },
    ScriptCommand {
        name: "delete",
        insert: "delete ${1:/} ${2:file.txt}",
        doc: "删除 target 机器上的文件：`delete <路径> <文件名>`（路径用 / 分隔，/ 表示根目录）。",
    },
    ScriptCommand { name: "reboot", insert: "reboot", doc: "重启 target 机器。" },
    ScriptCommand { name: "forkbomb", insert: "forkbomb", doc: "对 target 机器发起 forkbomb。" },
    ScriptCommand { name: "disconnect", insert: "disconnect", doc: "断开 target 与 source 的连接。" },
    ScriptCommand { name: "systakeover", insert: "systakeover", doc: "播放敌对黑客接管 target 的入侵序列。" },
    ScriptCommand { name: "clearTerminal", insert: "clearTerminal", doc: "清屏（仅当 target 是玩家本机时生效）。" },
    ScriptCommand { name: "write", insert: "write ${1:文本}", doc: "在终端写一行（带黄色警告闪烁）。" },
    ScriptCommand { name: "write_silent", insert: "write_silent ${1:文本}", doc: "在终端写一行，不闪烁。" },
    ScriptCommand { name: "writel", insert: "writel ${1:文本}", doc: "换行后写入文本（带闪烁）。" },
    ScriptCommand { name: "writel_silent", insert: "writel_silent ${1:文本}", doc: "换行后写入文本，不闪烁。" },
    ScriptCommand { name: "hideNetMap", insert: "hideNetMap", doc: "隐藏 netMap 面板。" },
    ScriptCommand { name: "hideRam", insert: "hideRam", doc: "隐藏 RAM 面板。" },
    ScriptCommand { name: "hideDisplay", insert: "hideDisplay", doc: "隐藏 Display 面板。" },
    ScriptCommand { name: "hideTerminal", insert: "hideTerminal", doc: "隐藏 Terminal 面板。" },
    ScriptCommand { name: "showNetMap", insert: "showNetMap", doc: "显示 netMap 面板。" },
    ScriptCommand { name: "showRam", insert: "showRam", doc: "显示 RAM 面板。" },
    ScriptCommand { name: "showDisplay", insert: "showDisplay", doc: "显示 Display 面板。" },
    ScriptCommand { name: "showTerminal", insert: "showTerminal", doc: "显示 Terminal 面板。" },
    ScriptCommand { name: "stopMusic", insert: "stopMusic", doc: "停止当前音乐并播放停止音效。" },
    ScriptCommand { name: "startMusic", insert: "startMusic", doc: "重新开始播放音乐。" },
    ScriptCommand { name: "trackseq", insert: "trackseq", doc: "把下一次 forkbomb 完成标记为跟踪完成序列。" },
    ScriptCommand { name: "instanttrace", insert: "instanttrace", doc: "立即触发 ETA 追踪。" },
    ScriptCommand { name: "flash", insert: "flash", doc: "触发屏幕警告闪烁。" },
    ScriptCommand { name: "openCDTray", insert: "openCDTray", doc: "弹出光驱托盘（彩蛋命令）。" },
    ScriptCommand { name: "closeCDTray", insert: "closeCDTray", doc: "收回光驱托盘。" },
    ScriptCommand {
        name: "setAdminPass",
        insert: "setAdminPass ${1:password}",
        doc: "把 target 机器的管理员密码改成指定值。",
    },
    ScriptCommand {
        name: "makeFile",
        insert: "makeFile ${1:/} ${2:file.txt} ${3:内容}",
        doc: "在 target 机器上创建文件：`makeFile <文件夹> <文件名> <内容…>`。",
    },
];

/// 常见端口（Hacknet 默认端口表）。
const SCRIPT_PORTS: &[&str] = &[
    "21", "22", "25", "80", "104", "143", "443", "465", "587", "993", "995", "1433", "3306",
    "3389", "5900", "6881", "8080",
];

/// HackerScripts/*.txt 的行内补全：第一条为命令名，其后按命令给参数提示。
fn complete_hacker_script(project: &Project, text: &str, offset_utf16: u32) -> CompletionList {
    let byte = (byte_offset(text, offset_utf16) as usize).min(text.len());
    let head = &text[..byte];
    let line_start = head.rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line = &head[line_start..];
    let tok_start = line
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_whitespace())
        .map(|(i, c)| i + c.len_utf8())
        .unwrap_or(0);
    let prefix = line[tok_start..].to_string();
    let before: Vec<&str> = line[..tok_start].split_whitespace().collect();
    let arg_index = before.len();
    let mut list = CompletionList {
        context: "hackerscript".into(),
        prefix: prefix.clone(),
        replace_from: byte_to_utf16(text, (line_start + tok_start) as u32).unwrap_or(offset_utf16),
        replace_to: offset_utf16,
        items: Vec::new(),
        note: None,
    };

    if arg_index == 0 {
        for cmd in SCRIPT_COMMANDS {
            let mut it = item(
                cmd.name,
                "command",
                "HackerScript 命令",
                cmd.doc,
                &["Hacknet/HackerScriptExecuter.cs".to_string()],
            );
            // HackerScript 每条命令以 `$#%#$` 结尾（HackerScriptExecuter.splitDelimiter）。
            it.insert = Some(format!("{} $#%#$", cmd.insert));
            list.items.push(it);
        }
        let mut sep = item(
            "$#%#$",
            "value",
            "命令分隔符",
            "HackerScript 用 `$#%#$` 分隔命令；每条命令（含最后一个）末尾都要写。",
            &["Hacknet/HackerScriptExecuter.cs".to_string()],
        );
        sep.insert = Some("$#%#$".into());
        list.items.push(sep);
        list.note = Some(format!("HackerScript 命令 {} 条", SCRIPT_COMMANDS.len()));
        return list;
    }

    let cmd = before[0];
    let mut push = |label: &str, kind: &str, detail: &str| {
        let mut it = item(label, kind, detail, detail, &["Hacknet/HackerScriptExecuter.cs".to_string()]);
        it.insert = Some(label.to_string());
        list.items.push(it);
    };
    match (cmd, arg_index) {
        ("config", 1) | ("config", 2) => {
            for node in &project.nodes {
                let label = if node.id_name.is_empty() {
                    node.ip.clone().unwrap_or_default()
                } else {
                    node.id_name.clone()
                };
                if label.is_empty() {
                    continue;
                }
                let mut it = item(
                    label.clone(),
                    "node",
                    "节点 id / ip / name",
                    format!(
                        "{}（ip {}，name {}）",
                        node.id_name,
                        node.ip.clone().unwrap_or_else(|| "-".into()),
                        if node.name.is_empty() { "-".to_string() } else { node.name.clone() }
                    ),
                    &["Hacknet/Programs.cs:1570".to_string()],
                );
                it.insert = Some(label);
                list.items.push(it);
            }
            for v in ["[SOURCE_COMP]", "[TARGET_COMP]"] {
                let mut it = item(
                    v,
                    "value",
                    "替换占位符",
                    "`config` 里可用 [SOURCE_COMP] / [TARGET_COMP]，运行时由脚本调用者替换成机器名。",
                    &["Hacknet/HackerScriptExecuter.cs".to_string()],
                );
                it.insert = Some(v.to_string());
                list.items.push(it);
            }
            list.note = Some("config 的目标/来源机器".into());
        }
        ("config", 3) => {
            for v in ["1", "3", "5", "10", "30"] {
                push(v, "value", "超时秒数");
            }
            list.note = Some("超时秒数".into());
        }
        ("openPort", 1) => {
            for p in SCRIPT_PORTS {
                push(p, "value", "端口");
            }
            list.note = Some("常用端口".into());
        }
        ("delay", 1) => {
            for v in ["0.5", "1", "2", "5", "10"] {
                push(v, "value", "等待秒数");
            }
        }
        ("delete", 1) | ("makeFile", 1) => {
            for v in ["/", "/bin", "/home", "/sys"] {
                push(v, "value", "目标机器上的目录");
            }
        }
        _ => {
            list.note = Some(format!("`{cmd}` 的参数没有可枚举候选"));
        }
    }
    list
}

/// Compute completions at a UTF-16 cursor offset.
pub fn complete(project: &Project, rel: &str, text: &str, offset_utf16: u32) -> CompletionList {
    let kind = classify_rel(rel);
    if kind == "hackerscript" {
        return complete_hacker_script(project, text, offset_utf16);
    }
    let byte = byte_offset(text, offset_utf16);
    // 输入 `#` 时优先弹出内置替换占位符（#SSH_CRACK# / #PLAYERNAME# 等）。
    // 主题文件里 `#` 是颜色值前缀，不弹占位符。
    if kind != "theme" {
        if let Some(list) = complete_replace_tokens(text, byte, offset_utf16) {
            return list;
        }
    }
    let ctx = analyze_ctx(text, byte);
    let offsets = |start: usize| -> (u32, u32) {
        (
            byte_to_utf16(text, start as u32).unwrap_or(0),
            offset_utf16,
        )
    };
    let mut list = CompletionList {
        context: "none".into(),
        prefix: String::new(),
        replace_from: offset_utf16,
        replace_to: offset_utf16,
        items: Vec::new(),
        note: None,
    };

    match ctx {
        RawCtx::None => list,
        RawCtx::TagName {
            parent_stack,
            existing,
            closing,
            prefix,
            replace_start,
        } => {
            list.context = "tag_name".into();
            list.prefix = prefix.clone();
            let (from, to) = offsets(replace_start);
            list.replace_from = from;
            list.replace_to = to;
            let _ = closing;
            let schema = &project.schema;
            let indent = line_indent(text, byte);
            let mut items: Vec<CompletionItem> = Vec::new();
            // A closing tag matching the current open element is always useful.
            // In a closing-tag context the replace range starts after `</`, so
            // the inserted text must not repeat `</`.
            if let Some(open) = parent_stack.last() {
                let label = if closing {
                    format!("{open}>")
                } else {
                    format!("</{open}>")
                };
                let mut it = item(
                    label,
                    "tag",
                    "闭合当前元素",
                    format!("闭合当前打开的 `<{open}>` 元素。"),
                    &[],
                );
                // `<` 已经在缓冲区里，插入内容不能再带 `<`。
                it.insert = Some(if closing {
                    format!("{open}>")
                } else {
                    format!("/{open}>")
                });
                items.push(it);
            }
            // A few common root elements when the file is empty.
            if parent_stack.is_empty() {
                if let Some(root) = root_tag(schema, kind) {
                    let spec_docs = match kind {
                        "node" => "节点文件根元素。根属性：id / name / ip / security / type / icon / allowsDefaultBootModule。",
                        "mission" => "任务文件根元素。",
                        "actions" => "条件动作文件根元素，直接子元素为 5 种已注册条件。",
                        "extension_info" => "扩展清单根元素。",
                        _ => "",
                    };
                    let mut it = item(root, "tag", "根元素", spec_docs, &[]);
                    let mut snippet = tag_snippet(schema, kind, root, indent);
                    snippet.remove(0);
                    it.insert = Some(snippet);
                    items.push(it);
                }
                list.items = items;
                list.note = Some("文件根元素".into());
                return list;
            }
            for (name, spec_opt, group, unregistered) in allowed_children(schema, kind, &parent_stack) {
                let spec = match spec_opt {
                    Some(s) => s,
                    None => continue,
                };
                let repeatable = spec.repeat || kind == "actions";
                if !repeatable && existing.iter().any(|c| c == name) {
                    continue;
                }
                let req: Vec<&str> = spec
                    .attrs
                    .iter()
                    .filter(|(_, a)| a.required)
                    .map(|(n, _)| n.as_str())
                    .collect();
                let detail = if req.is_empty() {
                    format!("{group} · <{name}>")
                } else {
                    format!("{group} · 必填: {}", req.join(", "))
                };
                let mut it = item(
                    name,
                    "tag",
                    detail,
                    spec.docs.clone(),
                    &spec.sources,
                );
                let mut snippet = tag_snippet(schema, kind, name, indent);
                snippet.remove(0);
                it.insert = Some(snippet);
                it.risk = spec_risk(kind, name, spec, unregistered);
                if unregistered {
                    it.sort_text = format!("9_{}", it.label);
                }
                list.items.push(it);
            }
            list.items.extend(items);
            // 模组（Pathfinder 插件 DLL）注册的自定义 XML 元素。
            if kind != "extension_info" {
                for t in &project.mods.xml_tags {
                    if existing.iter().any(|c| c == &t.tag) {
                        continue;
                    }
                    let mut it = mod_tag_item(t, format!("模组 · {} · [{}]", t.mod_file, t.kind));
                    let mut snippet = mod_tag_snippet(t, indent);
                    snippet.remove(0);
                    it.insert = Some(snippet);
                    it.sort_text = format!("9_{}", it.label);
                    list.items.push(it);
                }
            }
            // Avoid duplicates by label (keep first).
            dedup_items(&mut list.items);
            list
        }
        RawCtx::AttrName {
            tag,
            prefix,
            replace_start,
            existing,
        } => {
            list.context = "attr_name".into();
            list.prefix = prefix.clone();
            let (from, to) = offsets(replace_start);
            list.replace_from = from;
            list.replace_to = to;
            let schema = &project.schema;
            if let Some(attrs) = attrs_for(schema, kind, &tag) {
                for (name, spec) in attrs {
                    if existing.contains(name) {
                        continue;
                    }
                    let docs = spec.docs.clone().unwrap_or_default();
                    let mut it = item(
                        name,
                        "attr",
                        attr_detail(spec),
                        docs,
                        &spec.sources,
                    );
                    let default = spec.default.as_ref().map(json_to_string).unwrap_or_default();
                    let placeholder = if default.is_empty() {
                        "${1}".to_string()
                    } else {
                        format!("${{1:{default}}}")
                    };
                    it.insert = Some(format!("{name}=\"{placeholder}\" "));
                    if spec.required {
                        it.sort_text = format!("0_{name}");
                    }
                    if matches!(name.as_str(), "Delay") && tag != "AddIRCMessage" {
                        // Delay without DelayHost is dangerous; hint via detail.
                    }
                    list.items.push(it);
                }
            }
            // 模组在 XML 标签上声明的参数（[XMLStorage] 字段/属性）。
            for t in project.mods.xml_tags.iter().filter(|t| t.tag == tag) {
                for a in &t.attrs {
                    if a.is_content || existing.contains(&a.name) {
                        continue;
                    }
                    let mut it = item(
                        a.name.clone(),
                        "attr",
                        format!("模组属性 · {}", a.type_name),
                        format!(
                            "`{}` 模组 `{}`（{}）通过 [XMLStorage] 声明的 XML 参数。",
                            t.tag, t.mod_file, t.class
                        ),
                        &[format!("Plugins: {}", t.mod_file)],
                    );
                    it.insert = Some(format!("{}=\"${{1}}\" ", a.name));
                    it.sort_text = format!("2_{}", a.name);
                    list.items.push(it);
                }
            }
            list
        }
        RawCtx::AttrValue {
            tag,
            attr,
            prefix,
            replace_start,
        } => {
            list.context = "attr_value".into();
            list.prefix = prefix.clone();
            let (from, to) = offsets(replace_start);
            list.replace_from = from;
            list.replace_to = to;
            let schema = &project.schema;
            // First check enum values declared in schema.
            if let Some(spec) = attrs_for(schema, kind, &tag).and_then(|m| m.get(&attr)) {
                if let Some(values) = &spec.values {
                    for v in values {
                        list.items.push(item(
                            v.clone(),
                            "value",
                            format!("{} 的合法取值", attr),
                            spec.docs.clone().unwrap_or_default(),
                            &spec.sources,
                        ));
                    }
                }
            }
            if list.items.is_empty() {
                let (items, note) = value_items(project, kind, &tag, &attr, &prefix);
                list.items = items;
                list.note = note;
            }
            list
        }
        RawCtx::Content {
            stack,
            existing,
            prefix,
            replace_start,
        } => {
            list.context = "content".into();
            list.prefix = prefix.clone();
            let (from, to) = offsets(replace_start);
            list.replace_from = from;
            list.replace_to = to;
            let schema = &project.schema;
            // Only offer tags when the current word looks like a tag start or is empty;
            // if the user is typing plain text (e.g. email body), do not spam.
            let parent_is_leaf = stack.last().map(|t| {
                tag_spec(schema, kind, t).map(|s| s.attrs.is_empty() && s.sources.is_empty()).unwrap_or(false)
            }).unwrap_or(false);
            let _ = parent_is_leaf;
            let allowed = allowed_children(schema, kind, &stack);
            let can_have_children = !allowed.is_empty();
            // Heuristic: only complete tags when the text right before the word is
            // `<` or whitespace/newline and we are not inside a text-only leaf
            // (email body/sender/subject/description etc.).
            if can_have_children {
                let leaf_text_tags = [
                    "body", "sender", "subject", "Description", "Name", "Language",
                    "WorkshopDescription", "WorkshopTags", "WorkshopLanguage", "note", "posting",
                    "information", "password", "data", "adminPass", "account",
                ];
                let in_text_leaf = stack.last().map(|t| leaf_text_tags.contains(&t.as_str())).unwrap_or(false);
                if !in_text_leaf {
                    let indent = line_indent(text, byte);
                    for (name, spec_opt, group, unregistered) in allowed {
                        let spec = match spec_opt {
                            Some(s) => s,
                            None => continue,
                        };
                        // 已经存在且不可重复的标签不再提示（同 VSIX 的 multi 规则）。
                        // 条件动作里的动作本身可重复执行，始终保留。
                        let repeatable = spec.repeat || kind == "actions";
                        if !repeatable && existing.iter().any(|c| c == name) {
                            continue;
                        }
                        let mut it = item(name, "tag", group, spec.docs.clone(), &spec.sources);
                        it.insert = Some(tag_snippet(schema, kind, name, indent));
                        it.risk = spec_risk(kind, name, spec, unregistered);
                        list.items.push(it);
                    }
                    if kind != "extension_info" {
                        for t in &project.mods.xml_tags {
                            let mut it = mod_tag_item(t, format!("模组 · {} · [{}]", t.mod_file, t.kind));
                            it.insert = Some(mod_tag_snippet(t, indent));
                            it.sort_text = format!("9_{}", it.label);
                            list.items.push(it);
                        }
                    }
                }
            }
            list
        }
    }
}

fn dedup_items(items: &mut Vec<CompletionItem>) {
    let mut seen = BTreeSet::new();
    items.retain(|it| seen.insert(it.label.clone()));
}

// ---------------------------------------------------------------------------
// Hover
// ---------------------------------------------------------------------------

fn span_for(text: &str, start: usize, end: usize) -> Span {
    let idx = LineIndex::new(text);
    idx.span(hnx_text::FileId(0), text, hnx_text::TextRange::new(start as u32, end as u32))
}

/// Hover for the symbol under a UTF-16 cursor offset.
/// HackerScript 的悬停说明：光标所在单词是命令时给出用途与参数格式。
fn hacker_script_hover(text: &str, offset_utf16: u32) -> Option<HoverInfo> {
    let byte = (byte_offset(text, offset_utf16) as usize).min(text.len());
    let head = &text[..byte];
    let start = head
        .char_indices()
        .rev()
        .find(|(_, c)| !(c.is_alphanumeric() || *c == '_' || *c == '$' || *c == '#' || *c == '%' || *c == '[' || *c == ']'))
        .map(|(i, c)| i + c.len_utf8())
        .unwrap_or(0);
    let tail = &text[byte..];
    let end = tail
        .char_indices()
        .find(|(_, c)| !(c.is_alphanumeric() || *c == '_' || *c == '$' || *c == '#' || *c == '%' || *c == '[' || *c == ']'))
        .map(|(i, _)| byte + i)
        .unwrap_or(text.len());
    if start >= end {
        return None;
    }
    let word = &text[start..end];
    if word == "$#%#$" {
        return Some(HoverInfo {
            kind: "command".into(),
            title: "$#%#$".into(),
            markdown: "**命令分隔符**\n\nHackerScript 用 `$#%#$` 分隔每条命令（`HackerScriptExecuter.splitDelimiter`），命令末尾必须写。".into(),
            sources: vec!["Hacknet/HackerScriptExecuter.cs".into()],
            span: None,
        });
    }
    if word.starts_with('[') {
        return Some(HoverInfo {
            kind: "value".into(),
            title: word.into(),
            markdown: format!(
                "**替换占位符** `{word}`\n\n脚本运行时由调用者替换成机器名（`runScript` 的 sourceCompReplacer / targetCompReplacer）。"
            ),
            sources: vec!["Hacknet/HackerScriptExecuter.cs:25-33".into()],
            span: None,
        });
    }
    let cmd = SCRIPT_COMMANDS.iter().find(|c| c.name == word)?;
    Some(HoverInfo {
        kind: "command".into(),
        title: cmd.name.into(),
        markdown: format!("**{}**（HackerScript）\n\n{}\n\n```\n{}\n```", cmd.name, cmd.doc, cmd.insert),
        sources: vec!["Hacknet/HackerScriptExecuter.cs".into()],
        span: None,
    })
}

pub fn hover(project: &Project, rel: &str, text: &str, offset_utf16: u32) -> Option<HoverInfo> {
    let kind = classify_rel(rel);
    if kind == "hackerscript" {
        return hacker_script_hover(text, offset_utf16);
    }
    let byte = byte_offset(text, offset_utf16) as u32;
    let schema = &project.schema;
    let cst = hnx_xml::parse(text);

    // 0) 光标正好落在 `#SSH_CRACK#` 这类内置替换占位符里：直接给占位符说明。
    if let Some(t) = token_at_byte(text, byte as usize) {
        let start = text[..byte as usize].rfind('#').unwrap_or(0);
        return Some(HoverInfo {
            kind: "replace_token".into(),
            title: t.token.to_string(),
            markdown: builtins::token_markdown(t),
            sources: vec!["Hacknet/ComputerLoader.cs:1995-2047".to_string()],
            span: Some(span_for(text, start, (start + t.token.len()).min(text.len()))),
        });
    }

    // 1) inside a start tag? find the element whose start tag covers the cursor.
    let tag_el = cst.elements.iter().find(|e| {
        e.start <= byte && byte <= e.open_end && !e.self_closing || (e.self_closing && e.start <= byte && byte <= e.end)
    });
    if let Some(el) = tag_el {
        let parent_stack: Vec<String> = {
            let mut stack = Vec::new();
            let mut cur = el.parent;
            while let Some(pid) = cur {
                let p = &cst.elements[pid];
                stack.push(p.name.clone());
                cur = p.parent;
            }
            stack.reverse();
            stack
        };
        // tag name hover
        if el.name_range.start <= byte && byte <= el.name_range.end {
            if let Some(spec) = tag_spec(schema, kind, &el.name) {
                let unregistered = schema.unregistered_conditions.contains_key(&el.name);
                let md = spec_markdown(&format!("标签 `<{}>`", el.name), spec, kind, &el.name, unregistered);
                return Some(HoverInfo {
                    kind: "tag".into(),
                    title: format!("<{}>", el.name),
                    markdown: md,
                    sources: spec.sources.clone(),
                    span: Some(span_for(text, el.name_range.start as usize, el.name_range.end as usize)),
                });
            }
            if root_tag(schema, kind) == Some(el.name.as_str()) {
                let attrs = root_attrs(schema, kind);
                let mut md = format!("### 根元素 `<{}>`\n\n", el.name);
                if let Some(attrs) = attrs {
                    md.push_str(&format_attrs_markdown(attrs));
                }
                if kind == "actions" {
                    md.push_str("直接子元素必须是 `SerializableCondition.Deserialize` 注册的 5 个条件之一：`OnAdminGained`、`OnConnect`、`HasFlags`、`Instantly`、`OnDisconnect`。`DoesNotHaveFlags` 虽在源码中存在但未注册，写入后反序列化会失败。\n");
                }
                return Some(HoverInfo {
                    kind: "root".into(),
                    title: format!("<{}>", el.name),
                    markdown: md,
                    sources: vec![
                        "Hacknet/SerializableCondition.cs:40-47".into(),
                        "Hacknet/SerializableAction.cs:59-87".into(),
                    ],
                    span: Some(span_for(text, el.name_range.start as usize, el.name_range.end as usize)),
                });
            }
            let _ = parent_stack;
            return Some(HoverInfo {
                kind: "tag_unknown".into(),
                title: format!("<{}>", el.name),
                markdown: format!(
                    "### `<{}>`\n\n该标签不在 `rules/SCHEMA.json` 中。\n\n- 节点文件：未知标签会被 `hnx check` 标记为 Warning，游戏读取时忽略。\n- 条件/动作文件：未知标签会让 `SerializableCondition/Action.Deserialize` 无法识别，属于 Error。\n",
                    el.name
                ),
                sources: vec![],
                span: Some(span_for(text, el.name_range.start as usize, el.name_range.end as usize)),
            });
        }
        // attribute hover (name or value)
        for attr in &el.attrs {
            let in_name = attr.name_range.start <= byte && byte <= attr.name_range.end;
            let in_value = attr
                .value_range
                .map(|r| r.start <= byte && byte <= r.end)
                .unwrap_or(false);
            if !in_name && !in_value {
                continue;
            }
            let attr_spec = attrs_for(schema, kind, &el.name).and_then(|m| m.get(&attr.name));
            let mut md = String::new();
            let mut sources: Vec<String> = Vec::new();
            if let Some(spec) = attr_spec {
                md.push_str(&attr_markdown(&attr.name, spec));
                sources.extend(spec.sources.clone());
            } else {
                md.push_str(&format!(
                    "### 属性 `{}`\n\n该属性未被 SCHEMA 收录，游戏很可能静默忽略（`XmlReader.MoveToAttribute` 精确匹配属性名，大小写敏感）。\n",
                    attr.name
                ));
            }
            // Dynamic value hints.
            let value = attr.raw_value(text).trim().to_string();
            if !value.is_empty() {
                md.push_str(&format!("\n---\n\n**当前值**：`{value}`\n\n"));
                if matches!(
                    attr.name.as_str(),
                    "target" | "DelayHost" | "TargetComp" | "Computer" | "SourceComp" | "Source" | "Comp"
                ) {
                    let res: Resolution = project.resolve_computer(&value);
                    match res.node {
                        Some(index) => {
                            let n = &project.nodes[index];
                            md.push_str(&format!(
                                "**解析结果**：命中节点 `{}`（{}，`{}`，匹配字段 `{}`）\n",
                                n.id_name,
                                n.name,
                                project.doc(n.doc).rel_path,
                                match res.matched_by {
                                    Some(MatchField::Ip) => "ip",
                                    Some(MatchField::IdName) => "idName",
                                    Some(MatchField::Name) => "name",
                                    None => "?",
                                }
                            ));
                            if attr.name == "DelayHost" {
                                let ok = n.has_daemon("IRCDaemon") || n.has_daemon("FastActionHost");
                                md.push_str(&format!(
                                    "\n延迟能力：{}（需要 `<IRCDaemon/>` 或 `<FastActionHost/>`）\n",
                                    if ok { "具备" } else { "**缺失** → 运行期 HN407" }
                                ));
                            }
                            if !res.duplicates.is_empty() {
                                md.push_str(&format!(
                                    "\n另有 {} 个节点也匹配该值，但被首个命中遮蔽（Programs.getComputer 首命中即返回）。\n",
                                    res.duplicates.len()
                                ));
                            }
                        }
                        None => {
                            md.push_str("**解析结果**：未找到节点。游戏对 `link`/`dlink`/`positionNear` 会静默忽略；对 `DelayHost`/`TargetComp` 等运行期 `Programs.getComputer` 返回 null 后会抛 NullReferenceException。\n");
                        }
                    }
                }
                if el.name == "RunFunction" && attr.name == "FunctionName" {
                    if let Some((name, docs, src)) = RUN_COMMANDS
                        .iter()
                        .find(|(n, _, _)| *n == value || (n.ends_with(':') && value.starts_with(*n)))
                    {
                        md.push_str(&format!("\n**命令** `{name}`：{docs}\n\n- 源码：`{src}`\n"));
                        sources.push(src.to_string());
                    } else {
                        md.push_str("\n该值不是已知的 `MissionFunctions.runCommand` 命令；游戏会静默不执行。\n");
                    }
                }
                if el.name == "StartingTheme" && kind == "extension_info" {
                    if BUILTIN_THEMES.contains(&value.as_str()) {
                        md.push_str("\n内置主题。\n");
                    } else {
                        let p = project.root.join(value.replace('/', std::path::MAIN_SEPARATOR_STR));
                        md.push_str(&format!(
                            "\n非内置主题名，按扩展内主题文件相对路径解析：{}\n",
                            if p.is_file() { "文件存在" } else { "**文件不存在**" }
                        ));
                    }
                }
                if el.name == "goal" && attr.name == "target" {
                    md.push_str("\n`goal.target` 的含义随同一 `<goal>` 的 `type` 属性变化：节点目标用节点 id/ip/name；文本目标按字面字符串；flag 目标写 flag 名。\n");
                }
                // 属性值本身是内置 exe 文件名 / `#...#` 占位符时补一段说明。
                let bare = value.trim_matches('"').trim();
                if let Some(t) = builtins::token_info(bare) {
                    md.push_str(&format!("\n---\n\n{}\n", builtins::token_markdown(t)));
                    sources.push("Hacknet/ComputerLoader.cs:1995-2047".to_string());
                } else if let Some(e) = builtins::exe_by_name(bare) {
                    md.push_str(&format!(
                        "\n---\n\n**游戏自带 exe**：`{}`（识别名 `{}`，端口 {}）。{}\n\n内容请写 `{}`，加载时由 `ComputerLoader.filter()` 替换成真实程序数据。\n",
                        e.file_name,
                        e.actual_name,
                        e.port,
                        if e.dlc { "⚠ 需要安装 DLC1。" } else { "" },
                        e.token
                    ));
                    sources.push("Hacknet/PortExploits.cs:45-282".to_string());
                }
            }
            let range = if in_value {
                attr.value_range.unwrap_or(attr.name_range)
            } else {
                attr.name_range
            };
            return Some(HoverInfo {
                kind: "attr".into(),
                title: format!("{}@{}", el.name, attr.name),
                markdown: md,
                sources,
                span: Some(span_for(text, range.start as usize, range.end as usize)),
            });
        }
    }

    // 2) content hover: deepest element whose inner range contains the cursor.
    let mut best: Option<&Element> = None;
    for e in &cst.elements {
        if e.self_closing {
            continue;
        }
        let inner = e.inner_range();
        if inner.start <= byte && byte <= inner.end {
            if best.map(|b| e.start >= b.start).unwrap_or(true) {
                best = Some(e);
            }
        }
    }
    if let Some(el) = best {
        if let Some(spec) = tag_spec(schema, kind, &el.name) {
            let mut md = format!("### `<{}>` 文本内容\n\n", el.name);
            if !spec.docs.trim().is_empty() {
                md.push_str(spec.docs.trim());
                md.push_str("\n\n");
            }
            md.push_str("元素文本（XMLContent）会被 `Element.text()` 读取并做实体解码；带 `#PLAYERNAME#` 等占位符时注意 `ComputerLoader.filter()` 的替换。\n");
            return Some(HoverInfo {
                kind: "content".into(),
                title: format!("<{}> 内容", el.name),
                markdown: md,
                sources: spec.sources.clone(),
                span: Some(span_for(text, el.name_range.start as usize, el.name_range.end as usize)),
            });
        }
    }
    None
}

// ---------------------------------------------------------------------------
// ExtensionInfo form <-> source
// ---------------------------------------------------------------------------

fn json_to_string(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Build the form model for `ExtensionInfo.xml` text.
pub fn extension_form(text: &str) -> FormModel {
    let schema = Schema::embedded();
    let cst = hnx_xml::parse(text);
    let idx = LineIndex::new(text);
    let root_present = cst
        .root_element()
        .map(|r| r.name == schema.extension_info.root_tag)
        .unwrap_or(false);
    let root_tag_name = schema.extension_info.root_tag.clone();
    let mut fields = Vec::new();
    for (key, spec) in &schema.extension_info.tags {
        let el = cst.elements_named(key).into_iter().next();
        let (value, span) = match el {
            Some(e) => {
                let val = if e.self_closing { String::new() } else { e.text(text) };
                let sp = idx.span(
                    hnx_text::FileId(0),
                    text,
                    hnx_text::TextRange::new(e.name_range.start, e.full_range().end.min(text.len() as u32)),
                );
                (val, Some(sp))
            }
            None => (String::new(), None),
        };
        let risk = match key.as_str() {
            "Name" if !value.trim().is_empty() => None,
            "StartingMission" if value.trim().eq_ignore_ascii_case("NONE") && span.is_some() => {
                Some("官方 VerifyExtensionInfo 会对 NONE 误报缺少启动任务文件（HN105），运行期实际正常".to_string())
            }
            "StartingTheme" if !value.trim().is_empty() && !BUILTIN_THEMES.contains(&value.trim()) => None,
            _ => None,
        };
        fields.push(FormField {
            key: key.clone(),
            ty: spec.ty.clone().unwrap_or_else(|| "string".into()),
            value,
            present: span.is_some(),
            required: spec.required,
            default: spec.default.as_ref().map(json_to_string),
            values: spec.values.clone(),
            docs: spec.docs.clone(),
            sources: spec.sources.clone(),
            span,
            risk,
            value_hints: value_hints(key),
        });
    }
    let known: BTreeSet<&str> = schema.extension_info.tags.keys().map(|s| s.as_str()).collect();
    let mut unknown_children = Vec::new();
    if let Some(root) = cst.root_element() {
        for &cid in &root.children {
            let child = &cst.elements[cid];
            if !known.contains(child.name.as_str()) {
                unknown_children.push(child.name.clone());
            }
        }
    }
    FormModel {
        file: "ExtensionInfo.xml".into(),
        kind: "extension_info".into(),
        root_tag: root_tag_name,
        root_present,
        fields,
        groups: Vec::new(),
        unknown_children,
        note: None,
    }
}

pub(crate) fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Produce the smallest edit for one ExtensionInfo field. Returns the full new
/// text plus a UTF-16 `TextEdit` for the editor to apply as a single undo step.
pub fn update_extension_form_field(
    text: &str,
    field: &str,
    value: &str,
) -> Result<FormUpdate, WsError> {
    let schema = Schema::embedded();
    let spec = schema
        .extension_info
        .tags
        .get(field)
        .ok_or_else(|| WsError::Form(format!("unknown ExtensionInfo field `{field}`")))?;
    let mut new_value = value.trim().to_string();
    match spec.ty.as_deref().unwrap_or("string") {
        "bool" => {
            new_value = if new_value.eq_ignore_ascii_case("true") || new_value == "1" {
                "true".into()
            } else {
                "false".into()
            };
        }
        "int" | "float" => {
            if new_value.is_empty() {
                new_value = spec.default.as_ref().map(json_to_string).unwrap_or_default();
            }
        }
        _ => {}
    }
    let cst = hnx_xml::parse(text);
    let escaped = xml_escape(&new_value);
    if let Some(el) = cst.elements_named(field).into_iter().next() {
        let current = if el.self_closing { String::new() } else { el.text(text) };
        let same_bool = spec.ty.as_deref() == Some("bool")
            && !el.self_closing
            && (current.trim().eq_ignore_ascii_case("true") || current.trim() == "1")
                == (new_value.eq_ignore_ascii_case("true") || new_value == "1");
        if (current == new_value || same_bool) && !el.self_closing {
            return Ok(FormUpdate {
                text: text.to_string(),
                edits: Vec::new(),
            });
        }
        let (start, end, replacement) = if el.self_closing {
            (
                el.full_range().start,
                el.full_range().end,
                format!("<{field}>{escaped}</{field}>"),
            )
        } else {
            let inner = el.inner_range();
            (inner.start, inner.end, escaped)
        };
        let edit = edit_from_bytes(text, start, end, &replacement)
            .ok_or_else(|| WsError::Form("cannot map byte offsets to UTF-16".into()))?;
        let new_text = crate::apply_utf16_edits(text, std::slice::from_ref(&edit))?;
        return Ok(FormUpdate {
            text: new_text,
            edits: vec![edit],
        });
    }
    // Missing field: insert before the root closing tag.
    let root = cst
        .root_element()
        .ok_or_else(|| WsError::Form("ExtensionInfo.xml has no root element".into()))?;
    let close_start = root
        .close_start
        .ok_or_else(|| WsError::Form("ExtensionInfo.xml root element is not closed".into()))? as usize;
    let line_start = text[..close_start].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let indent = if text[line_start..close_start].trim().is_empty() {
        "  ".to_string()
    } else {
        "\n  ".to_string()
    };
    let insertion = format!("{indent}<{field}>{escaped}</{field}>\n");
    let insert_at = if text[line_start..close_start].trim().is_empty() {
        line_start
    } else {
        close_start
    };
    let edit = edit_from_bytes(text, insert_at as u32, insert_at as u32, &insertion)
        .ok_or_else(|| WsError::Form("cannot map insertion offset".into()))?;
    let new_text = crate::apply_utf16_edits(text, std::slice::from_ref(&edit))?;
    Ok(FormUpdate {
        text: new_text,
        edits: vec![edit],
    })
}

/// Join a base relative dir with a child name (re-export for callers).
pub fn join_rel_pub(base: &str, name: &str) -> String {
    join_rel(base, name)
}

/// Normalize a relative path (re-export for callers).
pub fn normalize_rel_pub(rel: &str) -> String {
    normalize_rel(rel)
}
