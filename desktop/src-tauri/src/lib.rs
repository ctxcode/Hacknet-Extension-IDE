//! Tauri command layer for HNX Studio.
//!
//! All domain logic lives in `hnx-workspace` and the other core crates; this
//! file only adapts them into IPC commands and owns the currently open
//! workspace. The frontend never touches the filesystem directly.

use hnx_schema::Schema;
use hnx_sim::{diff_modes, run_simulation, ModeDiffReport, RuntimeMode, SimConfig, Simulation};
use hnx_timeline::{build_timeline, Timeline};
use hnx_topo::{chain_for_mission, ChainView};
use hnx_workspace::{
    complete, doc_form_with, has_form, hints_for_with, hover, update_doc_form_field_with,
    ActionCatalog, ActionModel, ActionOp, ActionUpdate, AnalysisSnapshot, BackupDiff, BackupInfo,
    BackupStore, CompletionList, CreateResult, FormModel, FormUpdate, HoverInfo, RestoreResult,
    Workspace, WorkspaceInfo, WsError,
};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::Mutex;
use tauri::State;

mod ai;
mod command;
mod game;
mod mcp;
mod update;

use game::{GameInstall, GameStatus, LaunchReport};

struct AppState {
    ws: Mutex<Option<Workspace>>,
    game: Mutex<game::GameProc>,
    preview: Mutex<Option<hnx_workspace::PreviewSession>>,
}

#[derive(Debug, Clone, Deserialize)]
struct DirtyDoc {
    rel: String,
    text: String,
}

fn overlay_of(dirty: &[DirtyDoc]) -> BTreeMap<String, String> {
    dirty
        .iter()
        .map(|d| (d.rel.replace('\\', "/"), d.text.clone()))
        .collect()
}

fn map_err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn with_ws<T>(
    state: &State<'_, AppState>,
    f: impl FnOnce(&Workspace) -> Result<T, WsError>,
) -> Result<T, String> {
    let guard = state.ws.lock().map_err(|_| "workspace lock poisoned".to_string())?;
    let ws = guard
        .as_ref()
        .ok_or_else(|| "no workspace is open".to_string())?;
    f(ws).map_err(map_err)
}

fn with_ws_project<T>(
    state: &State<'_, AppState>,
    dirty: &[DirtyDoc],
    f: impl FnOnce(&hnx_model::Project, &Workspace) -> T,
) -> Result<T, String> {
    let guard = state.ws.lock().map_err(|_| "workspace lock poisoned".to_string())?;
    let ws = guard
        .as_ref()
        .ok_or_else(|| "no workspace is open".to_string())?;
    let overlay = overlay_of(dirty);
    let project = ws.project_with(None, &overlay);
    Ok(f(&project, ws))
}

// ---------------------------------------------------------------------------
// Workspace / files
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "snake_case")]
fn workspace_current(state: State<'_, AppState>) -> Result<Option<WorkspaceInfo>, String> {
    let guard = state.ws.lock().map_err(|_| "workspace lock poisoned".to_string())?;
    Ok(guard.as_ref().map(|w| w.info()))
}

#[tauri::command(rename_all = "snake_case")]
fn workspace_open(state: State<'_, AppState>, path: String) -> Result<WorkspaceInfo, String> {
    let mut ws = Workspace::open(&path).map_err(map_err)?;
    ws.set_trust(hnx_git::TrustLevel::Restricted);
    let info = ws.info();
    let mut guard = state.ws.lock().map_err(|_| "workspace lock poisoned".to_string())?;
    *guard = Some(ws);
    if let Ok(mut p) = state.preview.lock() {
        *p = None;
    }
    Ok(info)
}

#[tauri::command(rename_all = "snake_case")]
fn workspace_create(
    state: State<'_, AppState>,
    path: String,
    name: Option<String>,
    overwrite: bool,
) -> Result<CreateResult, String> {
    let result = Workspace::create(&path, name.as_deref(), overwrite).map_err(map_err)?;
    let mut ws = Workspace::open(&result.root).map_err(map_err)?;
    // 用户刚刚显式创建了这个工程，写入已获授权；打开他人工程仍是 Restricted。
    ws.set_trust(hnx_git::TrustLevel::Trusted);
    let mut guard = state.ws.lock().map_err(|_| "workspace lock poisoned".to_string())?;
    *guard = Some(ws);
    if let Ok(mut p) = state.preview.lock() {
        *p = None;
    }
    Ok(result)
}

#[tauri::command(rename_all = "snake_case")]
fn workspace_close(state: State<'_, AppState>) -> Result<(), String> {
    let mut guard = state.ws.lock().map_err(|_| "workspace lock poisoned".to_string())?;
    *guard = None;
    if let Ok(mut p) = state.preview.lock() {
        *p = None;
    }
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
fn workspace_tree(state: State<'_, AppState>) -> Result<hnx_workspace::FileNode, String> {
    with_ws(&state, |ws| Ok(ws.tree()?))
}

#[tauri::command(rename_all = "snake_case")]
fn file_read(state: State<'_, AppState>, rel: String) -> Result<String, String> {
    with_ws(&state, |ws| Ok(ws.read_file(&rel)?))
}

#[tauri::command(rename_all = "snake_case")]
fn file_write(state: State<'_, AppState>, rel: String, text: String) -> Result<(), String> {
    with_ws(&state, |ws| {
        // 写盘前自动快照旧内容；备份失败不阻塞保存。
        let _ = hnx_workspace::BackupStore::for_workspace(ws.root()).snapshot(
            "save",
            &format!("保存 {rel} 前"),
            std::slice::from_ref(&rel),
            true,
        );
        Ok(ws.write_file(&rel, &text)?)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn folder_create(state: State<'_, AppState>, rel: String) -> Result<(), String> {
    with_ws(&state, |ws| Ok(ws.create_folder(&rel)?))
}

/// 二进制资源（音乐等）的 base64 载荷：前端转 Blob URL 直接播放。
#[derive(Debug, Clone, serde::Serialize)]
pub struct AssetData {
    pub mime: String,
    pub size: u64,
    pub data: String,
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

#[tauri::command(rename_all = "snake_case")]
fn file_read_asset(state: State<'_, AppState>, rel: String) -> Result<AssetData, String> {
    with_ws(&state, |ws| {
        let bytes = ws.read_asset(&rel)?;
        Ok(AssetData {
            mime: hnx_workspace::mime_for_rel(&rel).to_string(),
            size: bytes.len() as u64,
            data: base64_encode(&bytes),
        })
    })
}

fn parse_doc_kind(kind: &str) -> Result<hnx_workspace::DocKind, String> {
    use hnx_workspace::DocKind;
    match kind {
        "node" => Ok(DocKind::Node),
        "node_full" => Ok(DocKind::NodeFull),
        "mission" => Ok(DocKind::Mission),
        "actions" => Ok(DocKind::Actions),
        "faction" => Ok(DocKind::Faction),
        "theme" => Ok(DocKind::Theme),
        "people" => Ok(DocKind::People),
        "hackerscript" => Ok(DocKind::HackerScript),
        "text" => Ok(DocKind::Text),
        other => Err(format!("unknown document kind: {other}")),
    }
}

#[tauri::command(rename_all = "snake_case")]
fn file_create(
    state: State<'_, AppState>,
    dir: String,
    kind: String,
    id: String,
    name: String,
) -> Result<String, String> {
    // `auto` 交给后端按目录推断，前端不需要维护一份目录→类型表。
    let kind = if kind == "auto" {
        hnx_workspace::DocKind::for_dir(&dir)
            .ok_or_else(|| format!("目录 {dir} 没有对应的文档类型，请用「新建文件」"))?
    } else {
        parse_doc_kind(&kind)?
    };
    with_ws(&state, |ws| ws.create_document(&dir, kind, &id, &name))
}

/// VS Code 式「新建文件」：在当前目录建一个空文件。
#[tauri::command(rename_all = "snake_case")]
fn file_create_plain(
    state: State<'_, AppState>,
    dir: String,
    name: String,
) -> Result<String, String> {
    with_ws(&state, |ws| ws.create_plain_file(&dir, &name))
}

/// 当前工作区解析后的 schema（含 `.hnx/schema.json` 覆盖层）；未打开工作区时回退内置 schema。
fn current_schema(state: &State<'_, AppState>) -> Schema {
    state
        .ws
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|ws| ws.resolve_schema().0))
        .unwrap_or_else(|| Schema::embedded().clone())
}

/// 行级说明（CodeLens）。只依赖文本，不写盘。
#[tauri::command(rename_all = "snake_case")]
fn xml_hints(state: State<'_, AppState>, rel: String, text: String) -> Vec<hnx_workspace::LineHint> {
    let schema = current_schema(&state);
    hints_for_with(&schema, &rel, &text)
}

/// Quick Fix：把诊断变成一次文本编辑，返回新全文（由前端放进未保存缓冲区）。
/// 格式化 XML 文本（美化缩进与属性间距），返回新全文；不写盘。
#[tauri::command(rename_all = "snake_case")]
fn format_xml(text: String) -> Result<String, String> {
    hnx_workspace::format_xml(&text)
}

#[tauri::command(rename_all = "snake_case")]
fn quick_fix(
    code: String,
    text: String,
    byte_start: u32,
    byte_end: u32,
) -> Result<hnx_workspace::FixApplied, String> {
    hnx_workspace::apply_fix(&code, &text, byte_start, byte_end).map_err(map_err)
}

#[tauri::command(rename_all = "snake_case")]
fn file_rename(
    state: State<'_, AppState>,
    from: String,
    to: String,
) -> Result<hnx_workspace::RenameResult, String> {
    with_ws(&state, |ws| {
        let _ = hnx_workspace::BackupStore::for_workspace(ws.root()).snapshot(
            "rename",
            &format!("重命名 {from} 前"),
            std::slice::from_ref(&from),
            true,
        );
        ws.rename_path_with_refs(&from, &to)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn file_delete(state: State<'_, AppState>, rel: String) -> Result<String, String> {
    with_ws(&state, |ws| {
        let _ = hnx_workspace::BackupStore::for_workspace(ws.root()).snapshot(
            "delete",
            &format!("删除 {rel} 前"),
            std::slice::from_ref(&rel),
            true,
        );
        ws.delete_path(&rel)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn file_refs(
    state: State<'_, AppState>,
    rel: String,
) -> Result<Vec<hnx_workspace::RefHit>, String> {
    with_ws(&state, |ws| ws.find_references(&rel))
}

/// 符号级重命名（节点 id / 任务 id / flag），改完写盘并返回新全文。
#[tauri::command(rename_all = "snake_case")]
fn rename_symbol(
    state: State<'_, AppState>,
    kind: String,
    old: String,
    new: String,
    dirty: Option<Vec<DirtyDoc>>,
) -> Result<hnx_workspace::SymbolRenameResult, String> {
    let overlay = overlay_of(&dirty.unwrap_or_default());
    with_ws(&state, |ws| ws.rename_symbol(&kind, &old, &new, &overlay))
}

#[tauri::command(rename_all = "snake_case")]
fn local_history_list(
    state: State<'_, AppState>,
    rel: String,
) -> Result<Vec<hnx_workspace::HistoryEntry>, String> {
    with_ws(&state, |ws| ws.history_list(&rel))
}

#[tauri::command(rename_all = "snake_case")]
fn local_history_read(
    state: State<'_, AppState>,
    rel: String,
    id: String,
) -> Result<String, String> {
    with_ws(&state, |ws| ws.history_read(&rel, &id))
}

#[tauri::command(rename_all = "snake_case")]
fn local_history_restore(
    state: State<'_, AppState>,
    rel: String,
    id: String,
) -> Result<String, String> {
    with_ws(&state, |ws| ws.history_restore(&rel, &id))
}

/// 拓扑图编辑：在节点 XML 里增删 link / dlink。
#[tauri::command(rename_all = "snake_case")]
fn topo_link_edit(
    state: State<'_, AppState>,
    doc: String,
    target: String,
    kind: String,
    add: bool,
) -> Result<hnx_workspace::FileEdit, String> {
    with_ws(&state, |ws| ws.link_edit(&doc, &target, &kind, add))
}

/// 全项目文本搜索（Ctrl+Shift+F）。
#[tauri::command(rename_all = "snake_case")]
fn text_search(
    state: State<'_, AppState>,
    query: String,
    case_sensitive: Option<bool>,
    max_hits: Option<usize>,
) -> Result<hnx_workspace::SearchResult, String> {
    with_ws(&state, |ws| {
        ws.search_text(
            &query,
            case_sensitive.unwrap_or(false),
            max_hits.unwrap_or(500),
        )
    })
}

/// 全项目字面量替换（写盘前自动备份命中文件）。
#[tauri::command(rename_all = "snake_case")]
fn text_replace(
    state: State<'_, AppState>,
    query: String,
    replacement: String,
    case_sensitive: Option<bool>,
) -> Result<hnx_workspace::ReplaceResult, String> {
    let cs = case_sensitive.unwrap_or(false);
    with_ws(&state, |ws| {
        let preview = ws.search_text(&query, cs, 5000)?;
        let files: std::collections::BTreeSet<String> =
            preview.hits.into_iter().map(|h| h.file).collect();
        if !files.is_empty() {
            let list: Vec<String> = files.into_iter().collect();
            let _ = hnx_workspace::BackupStore::for_workspace(ws.root()).snapshot(
                "replace",
                &format!("替换「{}」前", query),
                &list,
                true,
            );
        }
        ws.replace_text(&query, &replacement, cs)
    })
}

#[derive(serde::Serialize)]
struct ExtensionExportReport {
    path: String,
    files: usize,
    bytes: u64,
}

/// 把当前工作区扩展打包成 zip（顶层带扩展目录名，解压到 Extensions 即可用）。
#[tauri::command(rename_all = "snake_case")]
fn extension_export_zip(
    state: State<'_, AppState>,
    out_zip: String,
) -> Result<ExtensionExportReport, String> {
    let out = out_zip.trim();
    if out.is_empty() {
        return Err("请填写导出 zip 路径".into());
    }
    if !out.to_ascii_lowercase().ends_with(".zip") {
        return Err("导出文件必须以 .zip 结尾".into());
    }
    let guard = state.ws.lock().map_err(|_| "workspace lock poisoned".to_string())?;
    let ws = guard
        .as_ref()
        .ok_or_else(|| "no workspace is open".to_string())?;
    let root = ws.root().to_path_buf();
    let summary =
        hnx_workspace::export_extension_zip(&root, std::path::Path::new(out)).map_err(map_err)?;
    Ok(ExtensionExportReport {
        path: out.to_string(),
        files: summary.files,
        bytes: summary.bytes,
    })
}

#[derive(serde::Serialize)]
struct ImportOutcome {
    workspace: WorkspaceInfo,
    created_files: Vec<String>,
    skipped_existing: Vec<String>,
}

/// 导入已有扩展目录（可来自游戏 Extensions / 工坊），成功后自动打开为 Trusted 工作区。
#[tauri::command(rename_all = "snake_case")]
fn extension_import(
    state: State<'_, AppState>,
    src: String,
    dest: String,
    name: Option<String>,
    overwrite: bool,
) -> Result<ImportOutcome, String> {
    let dest = dest.trim();
    if dest.is_empty() {
        return Err("请填写目标目录".into());
    }
    if dest.chars().any(|c| c == '\0' || c == '"' || c == '<' || c == '>' || c == '|' || c == '?' || c == '*') {
        return Err("目标目录包含非法字符".into());
    }
    let written = hnx_workspace::import_extension(
        std::path::Path::new(&src),
        std::path::Path::new(dest),
        name.as_deref(),
        overwrite,
    )
    .map_err(map_err)?;
    let mut ws = Workspace::open(dest).map_err(map_err)?;
    ws.set_trust(hnx_git::TrustLevel::Trusted);
    let workspace = ws.info();
    let mut guard = state.ws.lock().map_err(|_| "workspace lock poisoned".to_string())?;
    *guard = Some(ws);
    Ok(ImportOutcome {
        workspace,
        created_files: written.created,
        skipped_existing: written.skipped_existing,
    })
}

#[tauri::command(rename_all = "snake_case")]
fn set_trust(state: State<'_, AppState>, trusted: bool) -> Result<WorkspaceInfo, String> {
    let mut guard = state.ws.lock().map_err(|_| "workspace lock poisoned".to_string())?;
    let ws = guard
        .as_mut()
        .ok_or_else(|| "no workspace is open".to_string())?;
    ws.set_trust(if trusted {
        hnx_git::TrustLevel::Trusted
    } else {
        hnx_git::TrustLevel::Restricted
    });
    Ok(ws.info())
}

// ---------------------------------------------------------------------------
// Analysis / editor intelligence
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "snake_case")]
fn analyze(
    state: State<'_, AppState>,
    dirty: Vec<DirtyDoc>,
    ignore: Option<String>,
) -> Result<AnalysisSnapshot, String> {
    let guard = state.ws.lock().map_err(|_| "workspace lock poisoned".to_string())?;
    let ws = guard
        .as_ref()
        .ok_or_else(|| "no workspace is open".to_string())?;
    let overlay = overlay_of(&dirty);
    Ok(ws.analyze_with_ignore(None, &overlay, ignore.as_deref().unwrap_or("")))
}

#[tauri::command(rename_all = "snake_case")]
fn complete_at(
    state: State<'_, AppState>,
    rel: String,
    text: String,
    offset_utf16: u32,
) -> Result<CompletionList, String> {
    with_ws_project(&state, &[DirtyDoc { rel: rel.clone(), text: text.clone() }], |project, _| {
        complete(project, &rel, &text, offset_utf16)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn hover_at(
    state: State<'_, AppState>,
    rel: String,
    text: String,
    offset_utf16: u32,
) -> Result<Option<HoverInfo>, String> {
    with_ws_project(&state, &[DirtyDoc { rel: rel.clone(), text: text.clone() }], |project, _| {
        hover(project, &rel, &text, offset_utf16)
    })
}

#[tauri::command(rename_all = "snake_case")]
fn doc_form_view(
    state: State<'_, AppState>,
    rel: String,
    text: String,
) -> Result<FormModel, String> {
    let kind = hnx_workspace::classify_rel(&rel);
    if !has_form(kind) {
        return Err(format!("{rel} 没有可用的表单视图"));
    }
    let schema = current_schema(&state);
    Ok(doc_form_with(&schema, kind, &rel, &text))
}

#[tauri::command(rename_all = "snake_case")]
fn doc_form_update(
    state: State<'_, AppState>,
    rel: String,
    text: String,
    field: String,
    value: String,
) -> Result<FormUpdate, String> {
    let kind = hnx_workspace::classify_rel(&rel);
    let schema = current_schema(&state);
    update_doc_form_field_with(&schema, kind, &text, &field, &value).map_err(map_err)
}

// ---------------------------------------------------------------------------
// 条件动作可视化编辑
// ---------------------------------------------------------------------------

fn workspace_mods(state: &State<'_, AppState>) -> Result<hnx_mod::ModAnalysis, String> {
    with_ws(state, |ws| Ok(hnx_mod::scan_root(ws.root())))
}

#[tauri::command(rename_all = "snake_case")]
fn action_catalog(state: State<'_, AppState>) -> Result<ActionCatalog, String> {
    let mods = workspace_mods(&state)?;
    let schema = current_schema(&state);
    Ok(hnx_workspace::action_catalog_with(&schema, Some(&mods)))
}

#[tauri::command(rename_all = "snake_case")]
fn action_model_view(
    state: State<'_, AppState>,
    rel: String,
    text: String,
) -> Result<ActionModel, String> {
    let mods = workspace_mods(&state)?;
    let schema = current_schema(&state);
    Ok(hnx_workspace::actions::build_model_with(&schema, &rel, &text, Some(&mods)))
}

#[tauri::command(rename_all = "snake_case")]
fn action_edit(
    state: State<'_, AppState>,
    rel: String,
    text: String,
    op: ActionOp,
) -> Result<ActionUpdate, String> {
    let mods = workspace_mods(&state)?;
    let schema = current_schema(&state);
    hnx_workspace::actions::apply_op_with(&schema, &rel, &text, &op, Some(&mods)).map_err(map_err)
}

/// 条件动作节点图（条件→动作链、flag 读写、文件引用），`text` 为当前缓冲区。
#[tauri::command(rename_all = "snake_case")]
fn action_graph_view(
    state: State<'_, AppState>,
    rel: String,
    text: String,
) -> Result<hnx_workspace::ActionGraph, String> {
    with_ws(&state, |ws| ws.action_graph(&rel, &text))
}

/// 生成 `.hnx/schema.json` 空覆盖层脚手架（已存在则保留）。
#[tauri::command(rename_all = "snake_case")]
fn custom_schema_scaffold(state: State<'_, AppState>) -> Result<String, String> {
    with_ws(&state, |ws| ws.scaffold_custom_schema())
}

// ---------------------------------------------------------------------------
// 自动备份 / 恢复
// ---------------------------------------------------------------------------

fn backup_store(state: &State<'_, AppState>) -> Result<BackupStore, String> {
    let guard = state.ws.lock().map_err(|_| "workspace lock poisoned".to_string())?;
    let ws = guard
        .as_ref()
        .ok_or_else(|| "no workspace is open".to_string())?;
    Ok(BackupStore::for_workspace(ws.root()))
}

#[tauri::command(rename_all = "snake_case")]
fn backup_list(state: State<'_, AppState>) -> Result<Vec<BackupInfo>, String> {
    Ok(backup_store(&state)?.list())
}

#[tauri::command(rename_all = "snake_case")]
fn backup_create(state: State<'_, AppState>, label: Option<String>) -> Result<Option<BackupInfo>, String> {
    let store = backup_store(&state)?;
    let label = label
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "手动备份".to_string());
    store.snapshot_all(&label).map_err(map_err)
}

#[tauri::command(rename_all = "snake_case")]
fn backup_restore(
    state: State<'_, AppState>,
    id: String,
    paths: Option<Vec<String>>,
) -> Result<RestoreResult, String> {
    backup_store(&state)?.restore(&id, paths.as_deref()).map_err(map_err)
}

#[tauri::command(rename_all = "snake_case")]
fn backup_diff(state: State<'_, AppState>, id: String, rel: String) -> Result<BackupDiff, String> {
    backup_store(&state)?.diff(&id, &rel).map_err(map_err)
}

#[tauri::command(rename_all = "snake_case")]
fn backup_delete(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    backup_store(&state)?.delete(&id).map_err(map_err)
}

#[tauri::command(rename_all = "snake_case")]
fn backup_dir(state: State<'_, AppState>) -> Result<String, String> {
    Ok(backup_store(&state)?.dir().to_string_lossy().to_string())
}

// ---------------------------------------------------------------------------
// Chain / timeline / simulator
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "snake_case")]
fn chain_view(
    state: State<'_, AppState>,
    dirty: Vec<DirtyDoc>,
    mission: String,
) -> Result<ChainView, String> {
    let guard = state.ws.lock().map_err(|_| "workspace lock poisoned".to_string())?;
    let ws = guard
        .as_ref()
        .ok_or_else(|| "no workspace is open".to_string())?;
    let overlay = overlay_of(&dirty);
    let project = ws.project_with(None, &overlay);
    chain_for_mission(&project, &mission).map_err(map_err)
}

#[tauri::command(rename_all = "snake_case")]
fn timeline_view(
    state: State<'_, AppState>,
    dirty: Vec<DirtyDoc>,
    mission: Option<String>,
) -> Result<Timeline, String> {
    let guard = state.ws.lock().map_err(|_| "workspace lock poisoned".to_string())?;
    let ws = guard
        .as_ref()
        .ok_or_else(|| "no workspace is open".to_string())?;
    let overlay = overlay_of(&dirty);
    let project = ws.project_with(None, &overlay);
    build_timeline(&project, mission.as_deref()).map_err(map_err)
}

#[tauri::command(rename_all = "snake_case")]
fn flow_view(
    state: State<'_, AppState>,
    dirty: Vec<DirtyDoc>,
) -> Result<hnx_workspace::ProjectFlow, String> {
    with_ws_project(&state, &dirty, |project, _| hnx_workspace::build_project_flow(project))
}

#[tauri::command(rename_all = "snake_case")]
fn flow_layout_get(state: State<'_, AppState>) -> Result<hnx_workspace::FlowLayout, String> {
    with_ws(&state, |ws| ws.flow_layout())
}

#[tauri::command(rename_all = "snake_case")]
fn flow_layout_save(
    state: State<'_, AppState>,
    layout: hnx_workspace::FlowLayout,
) -> Result<(), String> {
    with_ws(&state, |ws| ws.save_flow_layout(&layout))
}

#[tauri::command(rename_all = "snake_case")]
fn preview_start(
    state: State<'_, AppState>,
    dirty: Vec<DirtyDoc>,
    seed: Option<u64>,
    start_mission: Option<usize>,
) -> Result<hnx_workspace::PreviewSnapshot, String> {
    let project = {
        let guard = state
            .ws
            .lock()
            .map_err(|_| "workspace lock poisoned".to_string())?;
        let ws = guard
            .as_ref()
            .ok_or_else(|| "no workspace is open".to_string())?;
        let overlay = overlay_of(&dirty);
        ws.project_with(None, &overlay)
    };
    let session = hnx_workspace::PreviewSession::start_at(project, seed.unwrap_or(1), start_mission);
    let snapshot = session.snapshot();
    let mut guard = state
        .preview
        .lock()
        .map_err(|_| "preview lock poisoned".to_string())?;
    *guard = Some(session);
    Ok(snapshot)
}

#[tauri::command(rename_all = "snake_case")]
fn preview_command(
    state: State<'_, AppState>,
    input: String,
) -> Result<hnx_workspace::PreviewCommandResult, String> {
    let mut guard = state
        .preview
        .lock()
        .map_err(|_| "preview lock poisoned".to_string())?;
    let session = guard
        .as_mut()
        .ok_or_else(|| "预览尚未启动，请先点击「重载预览」".to_string())?;
    Ok(session.command(&input))
}

#[tauri::command(rename_all = "snake_case")]
fn sim_run(
    state: State<'_, AppState>,
    dirty: Vec<DirtyDoc>,
    mode: String,
    seed: u64,
    max_events: usize,
    max_steps: usize,
) -> Result<Simulation, String> {
    let runtime_mode = match mode.as_str() {
        "verification" => RuntimeMode::VerificationTests,
        _ => RuntimeMode::Normal,
    };
    with_ws_project(&state, &dirty, |project, _| {
        run_simulation(
            project,
            &SimConfig {
                mode: runtime_mode,
                seed,
                max_events: if max_events == 0 { 5000 } else { max_events },
                max_steps: if max_steps == 0 { 10000 } else { max_steps },
            },
        )
    })
}

#[tauri::command(rename_all = "snake_case")]
fn sim_diff(
    state: State<'_, AppState>,
    dirty: Vec<DirtyDoc>,
    seed: u64,
) -> Result<ModeDiffReport, String> {
    with_ws_project(&state, &dirty, |project, _| diff_modes(project, seed))
}

// ---------------------------------------------------------------------------
// Git (controlled local only)
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "snake_case")]
fn git_status(state: State<'_, AppState>) -> Result<hnx_git::GitStatus, String> {
    with_ws(&state, |ws| Ok(ws.git_status()))
}

#[tauri::command(rename_all = "snake_case")]
fn git_log(state: State<'_, AppState>, limit: usize) -> Result<Vec<hnx_git::CommitInfo>, String> {
    with_ws(&state, |ws| ws.git_log(if limit == 0 { 30 } else { limit }))
}

#[tauri::command(rename_all = "snake_case")]
fn git_diff(
    state: State<'_, AppState>,
    path: Option<String>,
    staged: bool,
) -> Result<String, String> {
    with_ws(&state, |ws| ws.git_diff(path.as_deref(), staged))
}

#[tauri::command(rename_all = "snake_case")]
fn git_branches(state: State<'_, AppState>) -> Result<Vec<hnx_git::BranchInfo>, String> {
    with_ws(&state, |ws| ws.git_branches())
}

#[tauri::command(rename_all = "snake_case")]
fn git_init(state: State<'_, AppState>, confirm: bool) -> Result<hnx_git::GitInitResult, String> {
    with_ws(&state, |ws| ws.git_init(confirm))
}

#[tauri::command(rename_all = "snake_case")]
fn git_gitignore(state: State<'_, AppState>) -> Result<hnx_git::GitignoreResult, String> {
    with_ws(&state, |ws| ws.git_ensure_gitignore())
}

/// 读取当前全局 git 身份（user.name / user.email），用于界面展示与表单预填。
#[tauri::command(rename_all = "snake_case")]
fn git_identity_get(state: State<'_, AppState>) -> Result<hnx_git::GitIdentity, String> {
    with_ws(&state, |ws| ws.git_identity())
}

/// 把用户填写的姓名/邮箱写入全局 git 配置（用户显式操作，hnx-ide 不会自动调用）。
#[tauri::command(rename_all = "snake_case")]
fn git_identity_set(
    state: State<'_, AppState>,
    name: String,
    email: String,
) -> Result<hnx_git::GitIdentity, String> {
    with_ws(&state, |ws| ws.git_set_identity(&name, &email))
}

#[tauri::command(rename_all = "snake_case")]
fn git_stage(state: State<'_, AppState>, paths: Vec<String>) -> Result<(), String> {
    with_ws(&state, |ws| ws.git_stage(&paths))
}

#[tauri::command(rename_all = "snake_case")]
fn git_stage_all(state: State<'_, AppState>) -> Result<(), String> {
    with_ws(&state, |ws| ws.git_stage_all())
}

#[tauri::command(rename_all = "snake_case")]
fn git_unstage(state: State<'_, AppState>, paths: Vec<String>) -> Result<(), String> {
    with_ws(&state, |ws| ws.git_unstage(&paths))
}

#[tauri::command(rename_all = "snake_case")]
fn git_unstage_all(state: State<'_, AppState>) -> Result<(), String> {
    with_ws(&state, |ws| ws.git_unstage_all())
}

#[tauri::command(rename_all = "snake_case")]
fn git_commit(
    state: State<'_, AppState>,
    message: String,
    confirm: bool,
) -> Result<hnx_git::CommitInfo, String> {
    with_ws(&state, |ws| ws.git_commit(&message, confirm))
}

#[tauri::command(rename_all = "snake_case")]
fn git_branch_create(
    state: State<'_, AppState>,
    name: String,
    confirm: bool,
) -> Result<(), String> {
    with_ws(&state, |ws| ws.git_create_branch(&name, confirm))
}

#[tauri::command(rename_all = "snake_case")]
fn git_switch(
    state: State<'_, AppState>,
    name: String,
    confirm: bool,
) -> Result<(), String> {
    with_ws(&state, |ws| ws.git_switch_branch(&name, confirm))
}

#[tauri::command(rename_all = "snake_case")]
fn git_rollback(
    state: State<'_, AppState>,
    commit: String,
    confirm: bool,
) -> Result<hnx_git::RollbackResult, String> {
    with_ws(&state, |ws| ws.git_rollback(&commit, confirm))
}

#[allow(dead_code)]
fn _schema_is_embedded() -> &'static Schema {
    Schema::embedded()
}

// ---------------------------------------------------------------------------
// 真游戏：检测安装 / 部署扩展 / 启动 / 状态
// ---------------------------------------------------------------------------

/// 自动定位 Hacknet：`saved_exe`（用户保存过的路径）优先，然后 Steam 注册表、
/// Steam 库目录、常见安装位置。
#[tauri::command(rename_all = "snake_case")]
fn game_detect(saved_exe: Option<String>) -> GameInstall {
    game::detect(saved_exe.as_deref())
}

/// 环境交叉校验结果：本机游戏安装状态 ↔ 当前扩展的依赖。
#[derive(Debug, Clone, serde::Serialize)]
struct EnvCheck {
    game_found: bool,
    install_dir: Option<String>,
    dlc_installed: bool,
    pathfinder_installed: bool,
    /// 扩展 `Plugins` 下携带的模组 DLL。
    extension_mods: Vec<String>,
    /// 扩展中用到、依赖 DLC1 的占位符 / 文件名。
    dlc_usages: Vec<String>,
    notes: Vec<String>,
}

#[tauri::command(rename_all = "snake_case")]
fn environment_check(
    state: State<'_, AppState>,
    saved_exe: Option<String>,
) -> Result<EnvCheck, String> {
    let inst = game::detect(saved_exe.as_deref());
    let dlc_installed = inst.dlc_installed;
    let pathfinder_installed = matches!(inst.pathfinder_state.as_str(), "normal" | "half");
    let (extension_mods, dlc_usages) = with_ws_project(&state, &[], |project, _ws| {
        let mods: Vec<String> = project.mods.mods.iter().map(|m| m.file_name.clone()).collect();
        let mut usages: Vec<String> = Vec::new();
        for t in hnx_workspace::builtins::REPLACE_TOKENS
            .iter()
            .filter(|t| t.dlc)
        {
            if project.docs.iter().any(|d| d.text.contains(t.token)) {
                usages.push(t.token.to_string());
            }
        }
        for e in hnx_workspace::builtins::BUILTIN_EXES.iter().filter(|e| e.dlc) {
            if !usages.iter().any(|u| u == e.token)
                && project
                    .docs
                    .iter()
                    .any(|d| d.text.contains(e.token) || d.text.contains(e.file_name))
            {
                usages.push(e.token.to_string());
            }
        }
        (mods, usages)
    })?;

    let mut notes = Vec::new();
    if inst.install_dir.is_none() {
        notes.push("未检测到 Hacknet 游戏安装目录，无法判断 DLC / Pathfinder 状态。".to_string());
    }
    if !dlc_installed && !dlc_usages.is_empty() {
        notes.push(format!(
            "扩展用到了 DLC1 内容（{}），但本机未安装 DLC1：未装 DLC 的玩家会看到占位符原样残留、对应程序无法运行。",
            dlc_usages.join("、")
        ));
    }
    if !extension_mods.is_empty() && !pathfinder_installed {
        notes.push(format!(
            "扩展携带了 {} 个模组 DLL（{}），但本机未安装 Pathfinder/BepInEx：模组不会加载。",
            extension_mods.len(),
            extension_mods.join(", ")
        ));
    }
    Ok(EnvCheck {
        game_found: inst.install_dir.is_some(),
        install_dir: inst.install_dir.clone(),
        dlc_installed,
        pathfinder_installed,
        extension_mods,
        dlc_usages,
        notes,
    })
}

/// 列出 `Extensions/` 下可直接启动的扩展。
#[tauri::command(rename_all = "snake_case")]
fn game_list_extensions(extensions_dir: String) -> Vec<String> {
    game::list_extensions(&extensions_dir)
}

/// 部署（可选）并启动游戏；`enter_extension=false` 时正常进主菜单。
#[tauri::command(rename_all = "snake_case")]
fn game_launch(
    state: State<'_, AppState>,
    exe: String,
    extensions_dir: String,
    extension: String,
    deploy_from: Option<String>,
    enter_extension: bool,
    extra_args: Vec<String>,
) -> Result<LaunchReport, String> {
    let name = extension.trim().trim_matches('/').replace('\\', "/");
    if enter_extension && name.is_empty() {
        return Err("直接进入扩展时扩展名不能为空".into());
    }
    if name.contains("..") {
        return Err("扩展名不能包含 `..`".into());
    }
    let ext_dir = extensions_dir.trim();
    let mut deployed = false;
    let mut deployed_to = None;
    if let Some(from) = deploy_from.filter(|s| !s.trim().is_empty()) {
        if ext_dir.is_empty() {
            return Err("部署需要先确定 Extensions 目录".into());
        }
        let (to, copied) = game::deploy(
            std::path::Path::new(from.trim()),
            std::path::Path::new(ext_dir),
            &name,
        )?;
        deployed = copied;
        deployed_to = Some(to);
    } else if enter_extension {
        if ext_dir.is_empty() {
            return Err("没有配置 Extensions 目录".into());
        }
        if !std::path::Path::new(ext_dir)
            .join(&name)
            .join("ExtensionInfo.xml")
            .is_file()
        {
            return Err(format!(
                "{} 下没有扩展 `{name}`，请先部署或选择已有扩展",
                ext_dir
            ));
        }
    }
    let exe_path = std::path::PathBuf::from(exe.trim());
    let target_ext = if enter_extension { Some(name.as_str()) } else { None };
    let log_dir = game::default_log_dir();
    let (child, command, log_path, errors) =
        game::launch(&exe_path, target_ext, &extra_args, &log_dir)?;
    let pid = child.id();
    let mut guard = state.game.lock().map_err(|_| "game lock poisoned".to_string())?;
    // 同一时间只跟踪一个实例。
    guard.child = Some(child);
    guard.extension = target_ext.map(|s| s.to_string());
    guard.log_path = log_path.clone();
    guard.errors = errors;
    Ok(LaunchReport {
        pid,
        command,
        extension: target_ext.map(|s| s.to_string()),
        deployed,
        deployed_to,
        log_path,
    })
}

/// 浏览文件夹（用于直接选择扩展目录）；`path` 为空时返回 Windows 盘符列表。
#[tauri::command(rename_all = "snake_case")]
fn game_browse_folders(path: String) -> Result<game::FolderListing, String> {
    game::list_folders(&path)
}

/// 只部署当前扩展到游戏 Extensions 目录（不启动游戏）。
#[tauri::command(rename_all = "snake_case")]
fn game_deploy_only(
    project_root: String,
    extensions_dir: String,
    extension: String,
) -> Result<game::DeployReport, String> {
    game::install_extension(
        std::path::Path::new(project_root.trim()),
        std::path::Path::new(extensions_dir.trim()),
        &extension,
    )
}

/// 卸载 Pathfinder：恢复 `HacknetOld.exe`、删除 BepInEx。
#[tauri::command(rename_all = "snake_case")]
fn pathfinder_uninstall(install_dir: String) -> Result<bool, String> {
    game::uninstall_pathfinder(std::path::Path::new(install_dir.trim()))
}

/// 列出启动日志（新的在前，最多 50 条）。
#[tauri::command(rename_all = "snake_case")]
fn game_logs() -> Vec<game::LogEntry> {
    game::list_logs(&game::default_log_dir())
}

/// 读取单个日志文件（只允许日志目录内的文件）。
#[tauri::command(rename_all = "snake_case")]
fn game_log_read(path: String) -> Result<String, String> {
    let target = std::path::PathBuf::from(path.trim());
    let dir = game::default_log_dir();
    if target.parent() != Some(dir.as_path()) {
        return Err("只能读取启动日志目录内的文件".into());
    }
    game::read_log(&target)
}

/// 已知启动参数（前端渲染成勾选项）。
#[tauri::command(rename_all = "snake_case")]
fn game_launch_args() -> Vec<game::LaunchArgSpec> {
    game::launch_args()
}

/// 检查游戏目录里的 Pathfinder 安装情况。
#[tauri::command(rename_all = "snake_case")]
fn pathfinder_status(install_dir: String) -> game::PathfinderStatus {
    game::pathfinder_status(std::path::Path::new(install_dir.trim()))
}

/// 内置 Pathfinder 离线包信息（随程序分发，未找到时返回 null）。
#[tauri::command(rename_all = "snake_case")]
fn pathfinder_bundled_info() -> Option<game::BundledPathfinder> {
    game::bundled_pathfinder()
}

/// 用内置离线包安装 Pathfinder（推荐路径：不联网、不依赖 GitHub）。
#[tauri::command(rename_all = "snake_case")]
fn pathfinder_install_bundled(install_dir: String) -> Result<game::PathfinderInstallReport, String> {
    game::install_pathfinder_bundled(std::path::Path::new(install_dir.trim()))
}

/// 从本地 zip 安装 Pathfinder（覆盖前自动备份）。
#[tauri::command(rename_all = "snake_case")]
fn pathfinder_install_zip(
    zip_path: String,
    install_dir: String,
    delete_zip: Option<bool>,
) -> Result<game::PathfinderInstallReport, String> {
    let zip = std::path::Path::new(zip_path.trim()).to_path_buf();
    let report = game::install_pathfinder(&zip, std::path::Path::new(install_dir.trim()));
    if delete_zip.unwrap_or(false) && report.is_ok() {
        std::fs::remove_file(&zip).ok();
    }
    report
}

/// 自动下载最新 Pathfinder 并安装。
#[tauri::command(rename_all = "snake_case")]
fn pathfinder_download_install(
    install_dir: String,
) -> Result<game::PathfinderInstallReport, String> {
    let zip = game::download_pathfinder()?;
    let report = game::install_pathfinder(&zip, std::path::Path::new(install_dir.trim()));
    std::fs::remove_file(&zip).ok();
    report
}

#[tauri::command(rename_all = "snake_case")]
fn game_status(state: State<'_, AppState>) -> Result<GameStatus, String> {
    let mut guard = state.game.lock().map_err(|_| "game lock poisoned".to_string())?;
    Ok(guard.status())
}

#[tauri::command(rename_all = "snake_case")]
fn game_stop(state: State<'_, AppState>) -> Result<bool, String> {
    let mut guard = state.game.lock().map_err(|_| "game lock poisoned".to_string())?;
    Ok(guard.stop())
}

// ---------------------------------------------------------------------------
// Updates
// ---------------------------------------------------------------------------

/// 请求版本接口，与本地版本比较；`available=true` 表示远端更新。
#[tauri::command(rename_all = "snake_case")]
async fn update_check() -> Result<update::UpdateInfo, String> {
    tauri::async_runtime::spawn_blocking(update::check)
        .await
        .map_err(map_err)?
}

/// 下载安装包到本地更新目录，返回保存路径。
#[tauri::command(rename_all = "snake_case")]
async fn update_download(version: String) -> Result<update::UpdateDownload, String> {
    tauri::async_runtime::spawn_blocking(move || update::download(&version))
        .await
        .map_err(map_err)?
}

/// 在资源管理器中选中已下载的安装包。
#[tauri::command(rename_all = "snake_case")]
fn update_reveal(path: String) -> Result<(), String> {
    update::reveal(&path)
}

/// 运行已下载的安装包。
#[tauri::command(rename_all = "snake_case")]
fn update_run_installer(path: String) -> Result<(), String> {
    update::run_installer(&path)
}

/// 调用用户自备的 AI 接口（OpenAI 兼容 / Anthropic），可附带工具定义以启用工具调用。
/// 请求在后台线程执行，避免卡住 UI。
#[tauri::command(rename_all = "snake_case")]
async fn ai_chat(
    config: ai::AiConfig,
    messages: Vec<ai::AiMessage>,
    tools: Option<Vec<ai::AiToolDef>>,
) -> Result<ai::AiChatResult, String> {
    let tools = tools.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || ai::chat(&config, messages, tools))
        .await
        .map_err(map_err)?
}

/// 测试 AI 连接（发送一条极短消息）。
#[tauri::command(rename_all = "snake_case")]
async fn ai_test(config: ai::AiConfig) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || ai::test(&config))
        .await
        .map_err(map_err)?
}

/// 连接一个用户配置的 MCP 服务器并列出可用工具（stdio 会拉起子进程后关闭；HTTP 走 Streamable HTTP）。
#[tauri::command(rename_all = "snake_case")]
async fn mcp_probe(server: mcp::McpServerConfig) -> Result<Vec<mcp::McpTool>, String> {
    tauri::async_runtime::spawn_blocking(move || mcp::probe(&server))
        .await
        .map_err(map_err)?
}

/// 调用 MCP 服务器上的某个工具。
#[tauri::command(rename_all = "snake_case")]
async fn mcp_call(
    server: mcp::McpServerConfig,
    tool: String,
    arguments: serde_json::Value,
) -> Result<mcp::McpCallResult, String> {
    tauri::async_runtime::spawn_blocking(move || mcp::call(&server, &tool, arguments))
        .await
        .map_err(map_err)?
}

/// 在当前工程根目录执行终端命令（AI 助手 run_command 工具；需用户开启权限并逐次批准）。
#[tauri::command(rename_all = "snake_case")]
async fn workspace_run_command(
    state: State<'_, AppState>,
    command: String,
    timeout_ms: Option<u64>,
) -> Result<command::CommandResult, String> {
    let root = {
        let guard = state.ws.lock().map_err(|_| "workspace lock poisoned".to_string())?;
        guard
            .as_ref()
            .ok_or_else(|| "no workspace is open".to_string())?
            .root()
            .to_path_buf()
    };
    tauri::async_runtime::spawn_blocking(move || command::run_in(&root, &command, timeout_ms))
        .await
        .map_err(map_err)?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(AppState {
            ws: Mutex::new(None),
            game: Mutex::new(game::GameProc::default()),
            preview: Mutex::new(None),
        })
        .invoke_handler(tauri::generate_handler![
            workspace_current,
            workspace_open,
            workspace_create,
            workspace_close,
            workspace_tree,
            file_read,
            file_read_asset,
            file_write,
            folder_create,
            file_create,
            file_create_plain,
            xml_hints,
            quick_fix,
            format_xml,
            extension_export_zip,
            file_rename,
            file_delete,
            file_refs,
            rename_symbol,
            local_history_list,
            local_history_read,
            local_history_restore,
            topo_link_edit,
            text_search,
            text_replace,
            extension_import,
            set_trust,
            analyze,
            complete_at,
            hover_at,
            doc_form_view,
            doc_form_update,
            action_catalog,
            action_model_view,
            action_edit,
            action_graph_view,
            custom_schema_scaffold,
            backup_list,
            backup_create,
            backup_restore,
            backup_diff,
            backup_delete,
            backup_dir,
            chain_view,
            timeline_view,
            flow_view,
            flow_layout_get,
            flow_layout_save,
            preview_start,
            preview_command,
            sim_run,
            sim_diff,
            git_status,
            git_log,
            git_diff,
            git_branches,
            git_init,
            git_gitignore,
            git_identity_get,
            git_identity_set,
            git_stage,
            git_stage_all,
            git_unstage,
            git_unstage_all,
            git_commit,
            git_branch_create,
            git_switch,
            git_rollback,
            game_detect,
            environment_check,
            game_list_extensions,
            game_launch,
            game_browse_folders,
            game_deploy_only,
            game_launch_args,
            pathfinder_status,
            pathfinder_install_zip,
            pathfinder_install_bundled,
            pathfinder_bundled_info,
            pathfinder_download_install,
            pathfinder_uninstall,
            game_logs,
            game_log_read,
            game_status,
            game_stop,
            update_check,
            update_download,
            update_reveal,
            update_run_installer,
            ai_chat,
            ai_test,
            mcp_probe,
            mcp_call,
            workspace_run_command,
        ])
        .run(tauri::generate_context!())
        .expect("error while running HNX Studio");
}

#[cfg(test)]
mod tests {
    use super::base64_encode;

    #[test]
    fn base64_encodes_with_padding() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        // 二进制（含不可见字节）也要正确编码
        assert_eq!(base64_encode(&[0x00, 0xff, 0x10]), "AP8Q");
    }
}
