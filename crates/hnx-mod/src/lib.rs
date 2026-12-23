//! HNX Studio 模组（扩展 `Plugins` 目录里的 .NET DLL）静态识别。
//!
//! 对齐 Hacknet Pathfinder 的加载约定：插件是 BepInEx/HacknetPlugin DLL，
//! 通过 `Pathfinder.Meta.Load.*` 特性声明 XML 标签、端口、命令与选项，通过
//! `#xxx#` 字符串声明/引用可执行文件代号，通过 `XMLStorage` 标记可写入 XML
//! 的参数。本模块只做静态读取，不执行任何模组代码。

pub mod dotnet;

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use dotnet::{Attr, AttrVal, IlEvent, TypeInfo};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModAnalysis {
    /// 找到的插件目录名（保持磁盘上的大小写，例如 `Plugins`）
    pub plugins_dir: Option<String>,
    pub mods: Vec<ModDll>,
    /// 所有模组声明的 XML 标签（聚合，供自动补全使用）
    pub xml_tags: Vec<ModXmlTag>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PluginInfo {
    pub guid: String,
    pub name: String,
    pub version: String,
    pub class: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModDll {
    pub path: String,
    pub file_name: String,
    pub size: u64,
    pub assembly_name: String,
    pub version: String,
    pub is_net: bool,
    pub parse_error: Option<String>,
    pub plugins: Vec<PluginInfo>,
    /// `functional` / `content` / `hybrid` / `unknown`
    pub kind: String,
    pub kind_label: String,
    pub categories: Vec<String>,
    pub exes: Vec<ModExe>,
    pub ports: Vec<ModPort>,
    pub xml_tags: Vec<ModXmlTag>,
    pub xml_storage: Vec<ModStorage>,
    pub commands: Vec<ModCommand>,
    pub options: Vec<ModOption>,
    pub features: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModExe {
    pub name: String,
    pub code: String,
    pub class: String,
    /// `port_cracker` / `executable` / `exe_code` / `unknown`
    pub kind: String,
    pub kind_label: String,
    /// 端口破解器对应端口提示（如 “SSH（22）”），没有则为空
    pub target: String,
    pub description: String,
    pub source: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModPort {
    /// 协议 / 端口名
    pub name: String,
    pub display: String,
    pub number: Option<i64>,
    pub member: String,
    pub class: String,
    pub source: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModXmlTag {
    pub tag: String,
    /// 声明它的 Pathfinder 特性短名（Executable / Action / Condition / ...）
    pub kind: String,
    pub class: String,
    pub mod_file: String,
    pub attrs: Vec<ModXmlAttr>,
    pub description: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModXmlAttr {
    pub name: String,
    pub type_name: String,
    pub is_content: bool,
    /// `XMLStorage` 或 `成员`
    pub source: String,
    pub class: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModStorage {
    pub name: String,
    pub type_name: String,
    pub is_content: bool,
    pub class: String,
    pub mod_file: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModCommand {
    pub name: String,
    pub class: String,
    pub add_autocomplete: bool,
    pub case_sensitive: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModOption {
    pub tag: String,
    pub member: String,
    pub class: String,
}

fn cache() -> &'static Mutex<HashMap<PathBuf, (String, ModAnalysis)>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, (String, ModAnalysis)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 扫描工作区根目录下的 `Plugins`（大小写不敏感）中的全部 DLL。
/// 结果按目录内 DLL 的文件名/大小/mtime 缓存，适合在每次补全/分析时调用。
pub fn scan_root(root: &Path) -> ModAnalysis {
    let plugins = find_plugins_dir(root);
    let fp = fingerprint(plugins.as_ref().map(|(p, _)| p.as_path()));
    let key = root.to_path_buf();
    if let Ok(guard) = cache().lock() {
        if let Some((cached_fp, cached)) = guard.get(&key) {
            if *cached_fp == fp {
                return cached.clone();
            }
        }
    }
    let analysis = scan_uncached(root, plugins.as_ref());
    if let Ok(mut guard) = cache().lock() {
        guard.insert(key, (fp, analysis.clone()));
    }
    analysis
}

pub fn find_plugins_dir(root: &Path) -> Option<(PathBuf, String)> {
    let entries = std::fs::read_dir(root).ok()?;
    let mut found: Vec<(PathBuf, String)> = Vec::new();
    for e in entries.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        if !ft.is_dir() {
            continue;
        }
        let name = e.file_name().to_string_lossy().to_string();
        if name.eq_ignore_ascii_case("plugins") {
            found.push((e.path(), name));
        }
    }
    found.sort_by_key(|(_, n)| if n == "Plugins" { 0 } else { 1 });
    found.into_iter().next()
}

fn collect_dlls(dir: &Path, rel_prefix: &str, out: &mut Vec<(PathBuf, String)>, depth: usize) {
    if depth > 5 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut items: Vec<_> = entries.flatten().collect();
    items.sort_by_key(|e| e.file_name().to_string_lossy().to_ascii_lowercase());
    for e in items {
        let path = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let rel = format!("{rel_prefix}/{name}");
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if matches!(
                name.to_ascii_lowercase().as_str(),
                "obj" | "bin" | ".git" | "node_modules"
            ) {
                continue;
            }
            collect_dlls(&path, &rel, out, depth + 1);
        } else if name.to_ascii_lowercase().ends_with(".dll") {
            out.push((path, rel));
        }
    }
}

fn fingerprint(plugins: Option<&Path>) -> String {
    let Some(dir) = plugins else {
        return "none".into();
    };
    let mut out = Vec::new();
    collect_dlls(dir, "", &mut out, 0);
    let mut parts = Vec::new();
    for (p, rel) in out {
        let meta = std::fs::metadata(&p).ok();
        let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let mtime = meta
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        parts.push(format!("{rel}:{size}:{mtime}"));
    }
    parts.join("|")
}

fn scan_uncached(root: &Path, plugins: Option<&(PathBuf, String)>) -> ModAnalysis {
    let mut analysis = ModAnalysis::default();
    let Some((dir, dir_name)) = plugins else {
        return analysis;
    };
    analysis.plugins_dir = Some(dir_name.clone());
    let mut dlls = Vec::new();
    collect_dlls(dir, &dir_name, &mut dlls, 0);
    for (abs, rel) in dlls {
        let bytes = match std::fs::read(&abs) {
            Ok(b) => b,
            Err(e) => {
                analysis
                    .warnings
                    .push(format!("{rel}: 无法读取文件：{e}"));
                continue;
            }
        };
        let size = bytes.len() as u64;
        let mod_dll = analyze_dll(&rel, size, &bytes);
        for tag in &mod_dll.xml_tags {
            if !analysis
                .xml_tags
                .iter()
                .any(|t| t.tag == tag.tag && t.class == tag.class && t.mod_file == tag.mod_file)
            {
                analysis.xml_tags.push(tag.clone());
            }
        }
        analysis.mods.push(mod_dll);
    }
    analysis.mods.sort_by(|a, b| a.path.cmp(&b.path));
    let _ = root;
    analysis
}

// ---------------------------------------------------------------------------
// 单个 DLL 分析
// ---------------------------------------------------------------------------

fn has_attr<'a>(attrs: &'a [Attr], short: &str) -> Option<&'a Attr> {
    attrs.iter().find(|a| a.short == short)
}

fn attr_bool(attr: &Attr, idx: usize) -> bool {
    match attr.fixed.get(idx) {
        Some(AttrVal::Bool(b)) => *b,
        Some(AttrVal::Int(i)) => *i != 0,
        _ => false,
    }
}

fn attr_named_bool(attr: &Attr, name: &str) -> bool {
    attr.named
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, v)| matches!(v, AttrVal::Bool(true)) || matches!(v, AttrVal::Int(i) if *i != 0))
        .unwrap_or(false)
}

fn is_exe_code(s: &str) -> bool {
    let t = s.trim();
    t.len() >= 4
        && t.starts_with('#')
        && t.ends_with('#')
        && t[1..t.len() - 1]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
        && t[1..t.len() - 1].chars().any(|c| c.is_ascii_alphanumeric())
}

fn find_exe_code(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'#' {
            let mut j = i + 1;
            let mut valid = true;
            while j < bytes.len() && bytes[j] != b'#' {
                let c = bytes[j];
                if !(c.is_ascii_alphanumeric() || c == b'_') {
                    valid = false;
                    break;
                }
                j += 1;
                if j - i > 42 {
                    valid = false;
                    break;
                }
            }
            if valid && j < bytes.len() && bytes[j] == b'#' && j - i >= 4 {
                let cand = &s[i..=j];
                if is_exe_code(cand) {
                    return Some(cand.to_string());
                }
            }
        }
        i += 1;
    }
    None
}

/// 已知的 Hacknet 内置 exe 代号 → (目标端口提示, 描述)
fn known_port_code(upper: &str) -> Option<(&'static str, &'static str)> {
    match upper {
        "#SSH_CRACK#" => Some(("SSH（22）", "端口破裂器：SSH 端口破解")),
        "#FTP_CRACK#" => Some(("FTP（21）", "端口破裂器：FTP 端口破解")),
        "#SMTP_CRACK#" => Some(("SMTP（25）", "端口破裂器：SMTP 端口破解")),
        "#SQL_CRACK#" => Some(("SQL（1433）", "端口破裂器：SQL 端口破解")),
        "#WEB_CRACK#" => Some(("Web（80/443）", "端口破裂器：Web 端口破解")),
        "#PORTHACK#" | "#PORT_HACK#" => Some(("全部端口", "PortHack：破解目标全部端口")),
        _ => None,
    }
}

fn target_from_hint(hint: &str) -> String {
    let u = hint.to_ascii_uppercase();
    for (key, label) in [
        ("SSH", "SSH（22）"),
        ("FTP", "FTP（21）"),
        ("SMTP", "SMTP（25）"),
        ("SQL", "SQL（1433）"),
        ("RTSP", "RTSP（554）"),
        ("HTTP", "HTTP（80）"),
        ("WEB", "Web（80/443）"),
        ("ADMIN", "Admin"),
        ("PORTHACK", "全部端口"),
    ] {
        if u.contains(key) {
            return label.to_string();
        }
    }
    String::new()
}

fn classify_exe_code(code: &str, class: &str, hint_text: &str, source: &str) -> (String, String, String) {
    let upper = code.trim().to_ascii_uppercase();
    if let Some((target, desc)) = known_port_code(&upper) {
        return (
            "port_cracker".into(),
            target.into(),
            format!("{desc}（代号 {code}）"),
        );
    }
    let lower_all = format!("{} {} {}", class, code, hint_text).to_ascii_lowercase();
    let looks_port = lower_all.contains("porthack")
        || lower_all.contains("port_hack")
        || lower_all.contains("port hack")
        || lower_all.contains("portcrack")
        || lower_all.contains("portcracker")
        || lower_all.contains("port_crack")
        || lower_all.contains("port breaker")
        || lower_all.contains("portbreaker")
        || (lower_all.contains("port") && (lower_all.contains("crack") || lower_all.contains("hack") || lower_all.contains("break")))
        || upper.ends_with("_CRACK#");
    if looks_port {
        let mut target = target_from_hint(&upper);
        if target.is_empty() {
            target = target_from_hint(class);
        }
        if target.is_empty() {
            target = target_from_hint(hint_text);
        }
        let desc = if target.is_empty() {
            format!("端口破裂器（代号 {code}）")
        } else {
            format!("端口破裂器：破解 {target}（代号 {code}）")
        };
        return ("port_cracker".into(), target, desc);
    }
    if source == "字符串引用" {
        (
            "exe_code".into(),
            String::new(),
            format!("模组引用的 exe 代号 {code}"),
        )
    } else {
        (
            "executable".into(),
            String::new(),
            format!("自定义可执行文件（代号 {code}）"),
        )
    }
}

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "port_cracker" => "端口破裂器",
        "executable" => "自定义 EXE",
        "exe_code" => "EXE 代号",
        "functional" => "功能性模组",
        "content" => "内容/机制扩展",
        "hybrid" => "混合模组",
        _ => "未识别",
    }
}

const XML_TAG_ATTRS: &[&str] = &[
    "Executable",
    "Action",
    "Condition",
    "Goal",
    "Administrator",
    "Daemon",
    "ComputerExecutor",
    "ExtensionInfoExecutor",
    "MissionExecutor",
    "SaveExecutor",
];

fn is_exe_base(base: &str) -> bool {
    let short = base.rsplit('.').next().unwrap_or(base).to_ascii_lowercase();
    matches!(
        short.as_str(),
        "gameexecutable"
            | "baseexecutable"
            | "exemodule"
            | "gameexecutablemodule"
            | "basemodule"
            | "hacknetexecutable"
            | "executable"
            | "exe"
    ) || short.ends_with("executable")
}

fn type_all_strings(t: &TypeInfo) -> Vec<String> {
    let mut out = Vec::new();
    for f in &t.fields {
        if let Some(s) = &f.const_string {
            out.push(s.clone());
        }
    }
    for m in &t.methods {
        let mut last_str: Option<String> = None;
        for e in &m.events {
            match e {
                IlEvent::Str(s) => {
                    out.push(s.clone());
                    last_str = Some(s.clone());
                }
                IlEvent::Call { .. } => {
                    last_str = None;
                }
                IlEvent::StoreField { name, .. } => {
                    if let Some(s) = last_str.take() {
                        // 以字段名形式补充一条可搜索字符串，供 exe 代号/推断使用
                        out.push(format!("{name}={s}"));
                        out.push(s);
                    }
                }
                _ => {}
            }
        }
    }
    out
}

fn member_xml_storage(attrs: &[Attr]) -> Option<bool> {
    has_attr(attrs, "XMLStorage").map(|a| attr_named_bool(a, "IsContent"))
}

fn extract_port_args(pending: &[IlEvent]) -> Option<(String, String, i64)> {
    // 在最近的事件里找一个 Int 及其前面的两个 Str（RegisterPort("proto", "name", num)）
    let mut int_idx = None;
    for i in (0..pending.len()).rev() {
        if let IlEvent::Int(v) = pending[i] {
            int_idx = Some((i, v));
            break;
        }
        if matches!(pending[i], IlEvent::Str(_)) && i + 2 < pending.len() {
            // 继续向前找 Int 的常见形态由下方兜底
        }
    }
    let (ii, num) = int_idx?;
    let mut strs: Vec<String> = Vec::new();
    for j in (0..ii).rev() {
        if let IlEvent::Str(s) = &pending[j] {
            strs.push(s.clone());
            if strs.len() == 2 {
                break;
            }
        }
    }
    if strs.is_empty() {
        return None;
    }
    if strs.len() == 1 {
        return Some((strs[0].clone(), strs[0].clone(), num));
    }
    // strs 逆序收集：第 0 个是较靠近 Int 的（通常是显示名），第 1 个是协议名
    Some((strs[1].clone(), strs[0].clone(), num))
}

fn extract_registered_exe_args(pending: &[IlEvent]) -> (Option<String>, Vec<String>) {
    let typ = pending.iter().rev().find_map(|e| match e {
        IlEvent::TypeTok(t) => Some(t.clone()),
        _ => None,
    });
    let strs = pending
        .iter()
        .rev()
        .filter_map(|e| match e {
            IlEvent::Str(s) => Some(s.clone()),
            _ => None,
        })
        .take(4)
        .collect::<Vec<_>>();
    (typ, strs)
}

fn analyze_dll(rel: &str, size: u64, bytes: &[u8]) -> ModDll {
    let mut dll = ModDll {
        path: rel.to_string(),
        file_name: rel.rsplit('/').next().unwrap_or(rel).to_string(),
        size,
        ..Default::default()
    };
    let parsed = match dotnet::parse(bytes) {
        Ok(p) => p,
        Err(e) => {
            dll.parse_error = Some(e.clone());
            dll.notes.push(format!("无法按 .NET 程序集解析：{e}"));
            let codes = raw_exe_codes(bytes);
            for code in codes {
                let (kind, target, desc) = classify_exe_code(&code, "", "", "字符串扫描");
                dll.exes.push(ModExe {
                    name: code.trim_matches('#').to_string(),
                    code,
                    kind: kind.clone(),
                    kind_label: kind_label(&kind).into(),
                    target,
                    description: desc,
                    class: String::new(),
                    source: "字符串扫描".into(),
                });
            }
            if !dll.exes.is_empty() {
                dll.categories.push("原生/无法解析元数据".into());
            }
            dll.kind = "unknown".into();
            dll.kind_label = kind_label(&dll.kind).into();
            return dll;
        }
    };

    dll.is_net = true;
    dll.assembly_name = parsed.assembly_name.clone();
    dll.version = parsed.assembly_version.clone();
    let refs_lower = parsed
        .assembly_refs
        .iter()
        .map(|s| s.to_ascii_lowercase())
        .collect::<Vec<_>>();
    let references_pathfinder = refs_lower.iter().any(|r| r.contains("pathfinder"));
    let references_hacknet = refs_lower.iter().any(|r| r.contains("hacknet"));
    let references_bepinex = refs_lower.iter().any(|r| r.contains("bepinex"));

    let mut ports: Vec<ModPort> = Vec::new();
    let mut field_assigned: HashMap<(String, String), String> = HashMap::new();
    let mut reg_exes: Vec<(Option<String>, Vec<String>)> = Vec::new();
    let mut all_strings: Vec<String> = Vec::new();

    for t in &parsed.types {
        // 1) 插件信息
        if let Some(attr) = has_attr(&t.attrs, "BepInPlugin") {
            let guid = attr
                .fixed
                .get(0)
                .and_then(|v| v.as_str())
                .unwrap_or(&t.name)
                .to_string();
            let name = attr
                .fixed
                .get(1)
                .and_then(|v| v.as_str())
                .unwrap_or(&t.name)
                .to_string();
            let version = attr
                .fixed
                .get(2)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            dll.plugins.push(PluginInfo {
                guid,
                name,
                version,
                class: t.full_name.clone(),
            });
        }

        // 2) 字段 / 属性的 [Port] [Option] [XMLStorage]
        for member in t.fields.iter().chain(t.properties.iter()) {
            if let Some(a) = has_attr(&member.attrs, "Port") {
                let display = a
                    .fixed
                    .iter()
                    .filter_map(|v| v.as_str())
                    .find(|s| !s.is_empty())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| member.type_name.clone());
                ports.push(ModPort {
                    name: member.name.clone(),
                    display,
                    number: None,
                    member: member.name.clone(),
                    class: t.full_name.clone(),
                    source: "[Port]".into(),
                });
            }
            if let Some(a) = has_attr(&member.attrs, "Option") {
                let tag = a
                    .fixed
                    .iter()
                    .filter_map(|v| v.as_str())
                    .next()
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| member.name.clone());
                dll.options.push(ModOption {
                    tag,
                    member: member.name.clone(),
                    class: t.full_name.clone(),
                });
            }
            if let Some(is_content) = member_xml_storage(&member.attrs) {
                dll.xml_storage.push(ModStorage {
                    name: member.name.clone(),
                    type_name: member.type_name.clone(),
                    is_content,
                    class: t.full_name.clone(),
                    mod_file: dll.file_name.clone(),
                });
            }
        }

        // 3) 方法上的 [Command] [Event] / 补丁
        for m in &t.methods {
            if let Some(a) = has_attr(&m.attrs, "Command") {
                let name = a
                    .fixed
                    .get(0)
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| m.name.clone());
                dll.commands.push(ModCommand {
                    name,
                    class: t.full_name.clone(),
                    add_autocomplete: attr_bool(a, 1),
                    case_sensitive: attr_bool(a, 2),
                });
            }
            if let Some(a) = has_attr(&m.attrs, "Event") {
                let ev_name = a
                    .fixed
                    .iter()
                    .filter_map(|v| v.as_str())
                    .next()
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| m.name.clone());
                dll.features.push(format!("事件处理器：{ev_name}（{}.{}）", t.name, m.name));
            }
            if let Some(a) = has_attr(&m.attrs, "HarmonyPatch")
                .or_else(|| has_attr(&m.attrs, "HarmonyPrefix"))
                .or_else(|| has_attr(&m.attrs, "HarmonyPostfix"))
                .or_else(|| has_attr(&m.attrs, "HarmonyTranspiler"))
            {
                let kind = a.short.clone();
                dll.features
                    .push(format!("Harmony 补丁：{}.{}（{kind}）", t.name, m.name));
            }
        }
        if has_attr(&t.attrs, "HarmonyPatch").is_some() {
            dll.features
                .push(format!("Harmony 补丁类：{}", t.full_name));
        }

        // 4) XML 标签声明
        for attr in &t.attrs {
            if !XML_TAG_ATTRS.contains(&attr.short.as_str()) {
                continue;
            }
            let tag = attr
                .fixed
                .iter()
                .find_map(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    if attr.short == "Daemon" {
                        "Daemon".to_string()
                    } else {
                        t.name.clone()
                    }
                });
            let mut attrs: Vec<ModXmlAttr> = Vec::new();
            let members: Vec<&dotnet::MemberInfo> = t.fields.iter().chain(t.properties.iter()).collect();
            let has_storage = members
                .iter()
                .any(|m| member_xml_storage(&m.attrs).is_some());
            for m in members {
                let storage = member_xml_storage(&m.attrs);
                if storage.is_none() && (has_storage || m.name.starts_with('<') || m.name.is_empty()) {
                    continue;
                }
                if attrs.iter().any(|a| a.name == m.name) {
                    continue;
                }
                let (is_content, source) = match storage {
                    Some(c) => (c, "XMLStorage"),
                    None => (false, "成员"),
                };
                attrs.push(ModXmlAttr {
                    name: m.name.clone(),
                    type_name: m.type_name.clone(),
                    is_content,
                    source: source.into(),
                    class: t.full_name.clone(),
                });
            }
            dll.xml_tags.push(ModXmlTag {
                tag: tag.clone(),
                kind: attr.short.clone(),
                class: t.full_name.clone(),
                mod_file: dll.file_name.clone(),
                attrs,
                description: format!("Pathfinder [{}] 定义的自定义 XML 元素", attr.short),
            });
        }

        // 5) 方法 IL：RegisterPort / RegisterExecutable / static 字段赋值
        for m in &t.methods {
            let mut pending: Vec<IlEvent> = Vec::new();
            for ev in &m.events {
                match ev {
                    IlEvent::Str(_) | IlEvent::Int(_) | IlEvent::TypeTok(_) => {
                        pending.push(ev.clone());
                        if pending.len() > 8 {
                            pending.remove(0);
                        }
                    }
                    IlEvent::StoreField { name, owner } => {
                        if let Some(IlEvent::Str(s)) = pending.last() {
                            field_assigned
                                .insert((owner.clone(), name.clone()), s.clone());
                        }
                        pending.clear();
                    }
                    IlEvent::Call { name, owner, ctor } => {
                        let owner_short = owner.rsplit('.').next().unwrap_or(owner.as_str());
                        let lname = name.to_ascii_lowercase();
                        if lname == "registerport" || (lname.contains("registerport")) {
                            if let Some((proto, display, num)) = extract_port_args(&pending) {
                                ports.push(ModPort {
                                    name: proto.clone(),
                                    display,
                                    number: Some(num),
                                    member: String::new(),
                                    class: t.full_name.clone(),
                                    source: "RegisterPort".into(),
                                });
                            }
                        } else if (*ctor && owner_short.eq_ignore_ascii_case("PortRecord"))
                            || (*ctor && owner_short.eq_ignore_ascii_case("PortData"))
                        {
                            if let Some((proto, display, num)) = extract_port_args(&pending) {
                                ports.push(ModPort {
                                    name: proto,
                                    display,
                                    number: Some(num),
                                    member: String::new(),
                                    class: t.full_name.clone(),
                                    source: "PortRecord".into(),
                                });
                            }
                        } else if lname.starts_with("registerexecutable")
                            || (owner.to_ascii_lowercase().contains("executablemanager")
                                && lname.contains("register"))
                        {
                            reg_exes.push(extract_registered_exe_args(&pending));
                        }
                        pending.clear();
                    }
                }
            }
        }
    }

    // 合并字段赋值字符串并收集全部字符串
    let mut type_string_list: Vec<(String, Vec<String>)> = Vec::new();
    for t in &parsed.types {
        let mut strings = type_all_strings(t);
        for f in &t.fields {
            if let Some(v) = field_assigned.get(&(t.full_name.clone(), f.name.clone())) {
                strings.push(v.clone());
            }
        }
        for p in &t.properties {
            if let Some(v) = field_assigned.get(&(t.full_name.clone(), p.name.clone())) {
                strings.push(v.clone());
            }
        }
        all_strings.extend(strings.iter().cloned());
        type_string_list.push((t.full_name.clone(), strings));
    }

    // 6) 可执行文件
    let mut exes: Vec<ModExe> = Vec::new();
    for (ti, t) in parsed.types.iter().enumerate() {
        let strings = type_string_list
            .get(ti)
            .map(|x| x.1.clone())
            .unwrap_or_default();
        let exe_attr = has_attr(&t.attrs, "Executable");
        let base_is_exe = t.base.as_deref().map(is_exe_base).unwrap_or(false);
        let name_is_exe_like = {
            let n = t.name.to_ascii_lowercase();
            n.ends_with("exe")
                || n.ends_with("exemodule")
                || n.contains("porthack")
                || n.contains("cracker")
                || n.contains("crackexe")
                || n.contains("breaker")
        };
        let codes: Vec<String> = strings.iter().filter_map(|s| find_exe_code(s)).collect();
        if exe_attr.is_none() && !base_is_exe && !(name_is_exe_like && !codes.is_empty()) {
            continue;
        }
        let attr_arg = exe_attr
            .and_then(|a| a.fixed.get(0))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_default();
        let (xml_name, mut code) = if is_exe_code(&attr_arg) {
            (String::new(), Some(attr_arg.clone()))
        } else {
            (attr_arg.clone(), None)
        };
        if code.is_none() {
            code = codes.first().cloned();
        }
        let code = code.unwrap_or_default();
        let display_name = if !xml_name.is_empty() {
            xml_name.clone()
        } else if code.is_empty() {
            t.name.clone()
        } else {
            let base = t.name.trim_end_matches("Exe").trim_end_matches("Module");
            if base.is_empty() || base.eq_ignore_ascii_case("PortHack") {
                t.name.clone()
            } else {
                base.to_string()
            }
        };
        let hint = strings.join(" ");
        let (kind, target, desc) = classify_exe_code(&code, &t.full_name, &hint, "类型定义");
        let description = if code.is_empty() {
            format!("自定义可执行文件（{}）", if xml_name.is_empty() { t.full_name.clone() } else { format!("XML 名称 {xml_name}") })
        } else {
            desc
        };
        exes.push(ModExe {
            name: display_name,
            code,
            class: t.full_name.clone(),
            kind: kind.clone(),
            kind_label: kind_label(&kind).into(),
            target,
            description,
            source: if exe_attr.is_some() {
                "[Executable] 类型".into()
            } else {
                "EXE 类型".into()
            },
        });
    }
    for (typ, strs) in &reg_exes {
        let class_name = typ.clone().unwrap_or_default();
        let mut code = strs.iter().find(|s| is_exe_code(s)).cloned().unwrap_or_default();
        let mut xml_name = strs.iter().find(|s| !is_exe_code(s)).cloned().unwrap_or_default();
        if code.is_empty() && !xml_name.is_empty() && is_exe_code(&xml_name) {
            code = xml_name.clone();
            xml_name = String::new();
        }
        let name = if !xml_name.is_empty() {
            xml_name
        } else if !class_name.is_empty() {
            class_name.rsplit('.').next().unwrap_or(&class_name).to_string()
        } else if !code.is_empty() {
            code.trim_matches('#').to_string()
        } else {
            "CustomExe".into()
        };
        let (kind, target, desc) = classify_exe_code(&code, &class_name, &strs.join(" "), "注册调用");
        let description = if code.is_empty() {
            format!("通过 RegisterExecutable 注册{}{}", if name.is_empty() { "" } else { "：" }, name)
        } else {
            desc
        };
        // 合并同代号/同类型条目
        if let Some(existing) = exes
            .iter_mut()
            .find(|e| (!code.is_empty() && e.code == code) || (!class_name.is_empty() && e.class == class_name))
        {
            if existing.code.is_empty() && !code.is_empty() {
                existing.code = code;
                existing.kind = kind;
                existing.kind_label = kind_label(&existing.kind.clone()).into();
                existing.target = target;
                existing.description = description;
            }
        } else {
            exes.push(ModExe {
                name,
                code,
                class: class_name,
                kind: kind.clone(),
                kind_label: kind_label(&kind).into(),
                target,
                description,
                source: "RegisterExecutable".into(),
            });
        }
    }
    // 剩余仅被引用的 exe 代号
    let mut seen_codes: BTreeSet<String> = exes
        .iter()
        .filter(|e| !e.code.is_empty())
        .map(|e| e.code.clone())
        .collect();
    let mut seen_leftover = BTreeSet::new();
    for s in &all_strings {
        if let Some(code) = find_exe_code(s) {
            if seen_codes.contains(&code) || !seen_leftover.insert(code.clone()) {
                continue;
            }
            let (kind, target, desc) = classify_exe_code(&code, "", s, "字符串引用");
            exes.push(ModExe {
                name: code.trim_matches('#').to_string(),
                code: code.clone(),
                class: String::new(),
                kind: kind.clone(),
                kind_label: kind_label(&kind).into(),
                target,
                description: desc,
                source: "字符串引用".into(),
            });
            seen_codes.insert(code);
        }
    }
    // 去重（同代号同来源）
    let mut dedup: BTreeMap<(String, String, String), ModExe> = BTreeMap::new();
    for e in exes {
        dedup
            .entry((e.code.clone(), e.class.clone(), e.source.clone()))
            .or_insert(e);
    }
    dll.exes = dedup.into_values().collect();
    // 端口去重
    let mut port_keys = BTreeSet::new();
    ports.retain(|p| {
        let key = (
            p.name.clone(),
            p.number.unwrap_or(-1),
            p.member.clone(),
            p.class.clone(),
            p.source.clone(),
        );
        port_keys.insert(key)
    });
    dll.ports = ports;
    dll.commands.sort_by(|a, b| a.name.cmp(&b.name));
    dll.commands.dedup_by(|a, b| a.name == b.name && a.class == b.class);
    dll.options.sort_by(|a, b| a.tag.cmp(&b.tag));
    dll.options.dedup_by(|a, b| a.tag == b.tag && a.member == b.member);
    dll.features.sort();
    dll.features.dedup();
    dll.xml_storage.sort_by(|a, b| (&a.class, &a.name).cmp(&(&b.class, &b.name)));
    dll.xml_storage.dedup_by(|a, b| a.class == b.class && a.name == b.name);
    dll.xml_tags.sort_by(|a, b| (&a.tag, &a.class).cmp(&(&b.tag, &b.class)));
    dll.xml_tags.dedup_by(|a, b| a.tag == b.tag && a.class == b.class && a.kind == b.kind);

    // 7) 分类与类型
    if !dll.plugins.is_empty() {
        dll.categories.push("BepInEx 插件".into());
    }
    if references_pathfinder {
        dll.categories.push("Pathfinder 模组".into());
    } else if references_hacknet || references_bepinex {
        dll.categories.push("Hacknet/BepInEx 引用".into());
    }
    if !dll.xml_tags.is_empty()
        || !dll.ports.is_empty()
        || dll.exes.iter().any(|e| e.source != "字符串引用")
    {
        dll.categories.push("游戏机制扩展".into());
    }
    if !dll.commands.is_empty() {
        dll.categories.push("自定义命令".into());
    }
    if !dll.options.is_empty() {
        dll.categories.push("插件选项".into());
    }
    if !dll.features.is_empty() {
        dll.categories.push("补丁/事件".into());
    }
    if !dll.xml_storage.is_empty() {
        dll.categories.push("XML 参数".into());
    }
    if dll.plugins.is_empty() && dll.kind.is_empty() && !dll.features.is_empty() {
        dll.categories.push("功能性模组".into());
    }
    let has_mechanism = !dll.xml_tags.is_empty()
        || !dll.ports.is_empty()
        || dll.exes.iter().any(|e| e.source != "字符串引用");
    dll.kind = if dll.plugins.is_empty() {
        if has_mechanism {
            "content".into()
        } else {
            "unknown".into()
        }
    } else if has_mechanism {
        "hybrid".into()
    } else {
        "functional".into()
    };
    dll.kind_label = kind_label(&dll.kind).into();
    if dll.plugins.is_empty() {
        dll.notes.push("未在 DLL 中找到 BepInPlugin 插件入口".into());
    }
    if dll.xml_tags.is_empty() && dll.xml_storage.is_empty() {
        dll.notes.push("未发现模组声明的 XML 标签或 XMLStorage 参数".into());
    }
    if dll.exes.is_empty() {
        dll.notes.push("未发现可执行文件或 #xxx# 代号".into());
    }
    if dll.ports.is_empty() {
        dll.notes.push("未发现端口定义".into());
    }
    dll
}

fn scan_codes_in(s: &str, out: &mut BTreeSet<String>) {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'#' {
            let mut j = i + 1;
            let mut valid = true;
            while j < bytes.len() && bytes[j] != b'#' {
                let c = bytes[j];
                if !(c.is_ascii_alphanumeric() || c == b'_') {
                    valid = false;
                    break;
                }
                j += 1;
                if j - i > 42 {
                    valid = false;
                    break;
                }
            }
            if valid && j < bytes.len() && bytes[j] == b'#' && j - i >= 4 {
                let cand = &s[i..=j];
                if is_exe_code(cand) {
                    out.insert(cand.to_string());
                }
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
}

fn raw_exe_codes(bytes: &[u8]) -> Vec<String> {
    let mut out = BTreeSet::new();
    let ascii: String = bytes
        .iter()
        .map(|b| if b.is_ascii_graphic() || *b == b' ' { *b as char } else { '\u{FFFD}' })
        .collect();
    scan_codes_in(&ascii, &mut out);
    for offset in [0usize, 1] {
        if offset < bytes.len() {
            let units: Vec<u16> = bytes[offset..]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let s = String::from_utf16_lossy(&units);
            scan_codes_in(&s, &mut out);
        }
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_exe_codes() {
        assert!(is_exe_code("#PORT_HACK#"));
        assert!(is_exe_code("#A1#"));
        assert!(!is_exe_code("##"));
        assert!(!is_exe_code("#bad code#"));
        assert_eq!(find_exe_code("run #MY_EXE# now").as_deref(), Some("#MY_EXE#"));
    }

    #[test]
    fn classifies_port_cracker_codes() {
        let (kind, target, _) = classify_exe_code("#SSH_CRACK#", "", "", "类型定义");
        assert_eq!(kind, "port_cracker");
        assert!(target.contains("SSH"));
        let (kind, target, _) = classify_exe_code("#PORTHACK#", "", "", "类型定义");
        assert_eq!(kind, "port_cracker");
        assert_eq!(target, "全部端口");
    }

    #[test]
    fn analyzes_external_dll_from_env() {
        let Ok(path) = std::env::var("HNX_MOD_TEST_DLL") else {
            return;
        };
        let bytes = std::fs::read(&path).unwrap();
        let dll = analyze_dll("Plugins/TestMod.dll", bytes.len() as u64, &bytes);
        println!(
            "kind={} plugins={:?}\n exes={:?}\n ports={:?}\n tags={:?}\n storage={:?}\n cmds={:?}\n opts={:?}\n features={:?}",
            dll.kind,
            dll.plugins,
            dll.exes,
            dll.ports,
            dll.xml_tags,
            dll.xml_storage,
            dll.commands,
            dll.options,
            dll.features
        );
        assert!(dll.is_net, "parse_error: {:?}", dll.parse_error);
        assert_eq!(dll.plugins.len(), 1);
        assert_eq!(dll.plugins[0].guid, "com.example.portmod");
        assert!(dll.ports.iter().any(|p| p.name == "myproto" && p.number == Some(2323)));
        assert!(dll.ports.iter().any(|p| p.name == "ssh2" && p.number == Some(2222)));
        assert!(dll.ports.iter().any(|p| p.source == "[Port]" && p.name == "customPort"));
        assert!(dll
            .exes
            .iter()
            .any(|e| e.code == "#CUSTOM_BREAK#" && e.kind == "port_cracker" || e.code == "#CUSTOM_BREAK#"));
        assert!(dll.exes.iter().any(|e| e.code == "#PORT_HACK#" && e.kind == "port_cracker"));
        assert!(dll.xml_tags.iter().any(|t| t.tag == "MyAction" && t.kind == "Action"));
        assert!(dll.xml_tags.iter().any(|t| t.tag == "MyCondition" && t.kind == "Condition"));
        assert!(dll
            .xml_tags
            .iter()
            .find(|t| t.tag == "MyAction")
            .map(|t| t.attrs.iter().any(|a| a.name == "body" && a.is_content))
            .unwrap_or(false));
        assert!(dll.commands.iter().any(|c| c.name == "crackit"));
        assert!(dll.options.iter().any(|o| o.tag == "enableExtra"));
        assert!(dll.features.iter().any(|f| f.contains("Harmony")));
    }

    #[test]
    fn parses_pathfinder_api_if_present() {
        let path = Path::new("../../../hacknet - 副本/BepInEx/plugins/PathfinderAPI.dll");
        if !path.exists() {
            return;
        }
        let bytes = std::fs::read(path).unwrap();
        let dll = analyze_dll("Plugins/PathfinderAPI.dll", bytes.len() as u64, &bytes);
        assert!(dll.is_net, "parse_error: {:?}", dll.parse_error);
        assert!(dll.assembly_name.contains("Pathfinder"), "assembly = {}", dll.assembly_name);
        assert!(
            dll.plugins.iter().any(|p| p.class.contains("PathfinderAPIPlugin")),
            "plugins = {:?}",
            dll.plugins
        );
        assert!(
            dll.categories.iter().any(|c| c.contains("补丁")),
            "categories = {:?}",
            dll.categories
        );
    }

    #[test]
    fn scan_root_finds_plugins_dlls() {
        let dir = tempfile::tempdir().unwrap();
        let plugins = dir.path().join("Plugins");
        std::fs::create_dir_all(plugins.join("Sub")).unwrap();
        std::fs::write(plugins.join("A.dll"), b"not a dotnet dll #FAKE_EXE#").unwrap();
        std::fs::write(plugins.join("Sub").join("B.dll"), b"plain").unwrap();
        std::fs::write(plugins.join("readme.txt"), b"ignored").unwrap();
        std::fs::write(dir.path().join("Outside.dll"), b"ignored").unwrap();

        let analysis = scan_root(dir.path());
        assert_eq!(analysis.plugins_dir.as_deref(), Some("Plugins"));
        let names: Vec<&str> = analysis.mods.iter().map(|m| m.file_name.as_str()).collect();
        assert!(names.contains(&"A.dll"), "mods = {names:?}");
        assert!(names.contains(&"B.dll"), "mods = {names:?}");
        assert_eq!(analysis.mods.len(), 2);
        let a = analysis.mods.iter().find(|m| m.file_name == "A.dll").unwrap();
        assert!(!a.is_net);
        assert!(a.exes.iter().any(|e| e.code == "#FAKE_EXE#"));
    }
}
