import { invoke } from "@tauri-apps/api/core";
import type { McpServerConfig } from "./settings";
import type {
  ActionCatalog,
  ActionGraph,
  ActionModel,
  ActionOp,
  ActionUpdate,
  AiChatResult,
  AiConfig,
  AiMessage,
  AiToolDef,
  AnalysisSnapshot,
  AssetData,
  BackupDiff,
  BackupInfo,
  BranchInfo,
  BundledPathfinder,
  ChainView,
  CommitInfo,
  CompletionList,
  CreateResult,
  DeployReport,
  EnvCheck,
  ExtensionExportReport,
  FileEdit,
  FileNode,
  FlowLayout,
  PreviewCommandResult,
  PreviewSnapshot,
  ProjectFlow,
  FolderListing,
  FixApplied,
  FormModel,
  FormUpdate,
  GameInstall,
  GameStatus,
  GitStatus,
  GitInitResult,
  GitIdentity,
  GitignoreResult,
  HistoryEntry,
  HoverInfo,
  LaunchArgSpec,
  LaunchReport,
  LineHint,
  LogEntry,
  McpCallResult,
  McpTool,
  ModeDiffReport,
  PathfinderInstallReport,
  PathfinderStatus,
  RefHit,
  RenameResult,
  ReplaceResult,
  RestoreResult,
  RollbackResult,
  SearchResult,
  Simulation,
  SymbolRenameResult,
  Timeline,
  UpdateDownload,
  UpdateInfo,
  ImportOutcome,
  WorkspaceCommandResult,
  WorkspaceInfo,
} from "./types";

export const isTauri =
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export interface DirtyDoc {
  rel: string;
  text: string;
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauri) {
    throw new Error("此操作需要 Tauri 桌面端（请运行 npm run tauri dev）");
  }
  return invoke<T>(cmd, args);
}

export const api = {
  workspaceCurrent: () => call<WorkspaceInfo | null>("workspace_current"),
  workspaceOpen: (path: string) =>
    call<WorkspaceInfo>("workspace_open", { path }),
  workspaceCreate: (path: string, name: string | null, overwrite: boolean) =>
    call<CreateResult>("workspace_create", { path, name, overwrite }),
  workspaceClose: () => call<void>("workspace_close"),
  workspaceTree: () => call<FileNode>("workspace_tree"),
  fileRead: (rel: string) => call<string>("file_read", { rel }),
  fileReadAsset: (rel: string) => call<AssetData>("file_read_asset", { rel }),
  fileWrite: (rel: string, text: string) =>
    call<void>("file_write", { rel, text }),
  folderCreate: (rel: string) => call<void>("folder_create", { rel }),
  fileCreate: (dir: string, kind: string, id: string, name: string) =>
    call<string>("file_create", { dir, kind, id, name }),
  fileCreatePlain: (dir: string, name: string) =>
    call<string>("file_create_plain", { dir, name }),
  xmlHints: (rel: string, text: string) =>
    call<LineHint[]>("xml_hints", { rel, text }),
  formatXml: (text: string) => call<string>("format_xml", { text }),
  quickFix: (code: string, text: string, byteStart: number, byteEnd: number) =>
    call<FixApplied>("quick_fix", {
      code,
      text,
      byte_start: byteStart,
      byte_end: byteEnd,
    }),
  fileRename: (from: string, to: string) =>
    call<RenameResult>("file_rename", { from, to }),
  fileDelete: (rel: string) => call<string>("file_delete", { rel }),
  fileRefs: (rel: string) => call<RefHit[]>("file_refs", { rel }),
  renameSymbol: (kind: string, oldName: string, newName: string, dirty: DirtyDoc[]) =>
    call<SymbolRenameResult>("rename_symbol", {
      kind,
      old: oldName,
      new: newName,
      dirty,
    }),
  localHistoryList: (rel: string) => call<HistoryEntry[]>("local_history_list", { rel }),
  localHistoryRead: (rel: string, id: string) =>
    call<string>("local_history_read", { rel, id }),
  localHistoryRestore: (rel: string, id: string) =>
    call<string>("local_history_restore", { rel, id }),
  topoLinkEdit: (doc: string, target: string, kind: "link" | "dlink", add: boolean) =>
    call<FileEdit>("topo_link_edit", { doc, target, kind, add }),
  environmentCheck: (savedExe: string | null) =>
    call<EnvCheck>("environment_check", { saved_exe: savedExe }),
  aiChat: (config: AiConfig, messages: AiMessage[], tools: AiToolDef[] = []) =>
    call<AiChatResult>("ai_chat", { config, messages, tools }),
  aiTest: (config: AiConfig) => call<string>("ai_test", { config }),
  mcpProbe: (server: McpServerConfig) => call<McpTool[]>("mcp_probe", { server }),
  mcpCall: (server: McpServerConfig, tool: string, args: Record<string, unknown>) =>
    call<McpCallResult>("mcp_call", { server, tool, arguments: args }),
  workspaceRunCommand: (command: string, timeoutMs = 30000) =>
    call<WorkspaceCommandResult>("workspace_run_command", { command, timeout_ms: timeoutMs }),
  textSearch: (query: string, caseSensitive: boolean, maxHits = 500) =>
    call<SearchResult>("text_search", {
      query,
      case_sensitive: caseSensitive,
      max_hits: maxHits,
    }),
  textReplace: (query: string, replacement: string, caseSensitive: boolean) =>
    call<ReplaceResult>("text_replace", {
      query,
      replacement,
      case_sensitive: caseSensitive,
    }),
  extensionImport: (src: string, dest: string, name: string | null, overwrite: boolean) =>
    call<ImportOutcome>("extension_import", {
      src,
      dest,
      name,
      overwrite,
    }),
  setTrust: (trusted: boolean) =>
    call<WorkspaceInfo>("set_trust", { trusted }),

  analyze: (dirty: DirtyDoc[], ignore = "") =>
    call<AnalysisSnapshot>("analyze", { dirty, ignore }),
  customSchemaScaffold: () => call<string>("custom_schema_scaffold"),
  completeAt: (rel: string, text: string, offset_utf16: number) =>
    call<CompletionList>("complete_at", { rel, text, offset_utf16 }),
  hoverAt: (rel: string, text: string, offset_utf16: number) =>
    call<HoverInfo | null>("hover_at", { rel, text, offset_utf16 }),
  docForm: (rel: string, text: string) =>
    call<FormModel>("doc_form_view", { rel, text }),
  docFormUpdate: (rel: string, text: string, field: string, value: string) =>
    call<FormUpdate>("doc_form_update", { rel, text, field, value }),

  actionCatalog: () => call<ActionCatalog>("action_catalog"),
  actionModel: (rel: string, text: string) =>
    call<ActionModel>("action_model_view", { rel, text }),
  actionEdit: (rel: string, text: string, op: ActionOp) =>
    call<ActionUpdate>("action_edit", { rel, text, op }),
  actionGraph: (rel: string, text: string) =>
    call<ActionGraph>("action_graph_view", { rel, text }),

  backupList: () => call<BackupInfo[]>("backup_list"),
  backupCreate: (label: string | null) =>
    call<BackupInfo | null>("backup_create", { label }),
  backupRestore: (id: string, paths: string[] | null) =>
    call<RestoreResult>("backup_restore", { id, paths }),
  backupDiff: (id: string, rel: string) =>
    call<BackupDiff>("backup_diff", { id, rel }),
  backupDelete: (id: string) => call<boolean>("backup_delete", { id }),
  backupDir: () => call<string>("backup_dir"),

  chainView: (dirty: DirtyDoc[], mission: string) =>
    call<ChainView>("chain_view", { dirty, mission }),
  timelineView: (dirty: DirtyDoc[], mission: string | null) =>
    call<Timeline>("timeline_view", { dirty, mission }),
  flowView: (dirty: DirtyDoc[]) => call<ProjectFlow>("flow_view", { dirty }),
  flowLayoutGet: () => call<FlowLayout>("flow_layout_get"),
  flowLayoutSave: (layout: FlowLayout) => call<void>("flow_layout_save", { layout }),
  previewStart: (dirty: DirtyDoc[], seed?: number, startMission?: number | null) =>
    call<PreviewSnapshot>("preview_start", {
      dirty,
      seed: seed ?? null,
      start_mission: startMission ?? null,
    }),
  previewCommand: (input: string) =>
    call<PreviewCommandResult>("preview_command", { input }),
  simRun: (
    dirty: DirtyDoc[],
    mode: "normal" | "verification",
    seed: number,
    max_events: number,
    max_steps: number,
  ) =>
    call<Simulation>("sim_run", {
      dirty,
      mode,
      seed,
      max_events,
      max_steps,
    }),
  simDiff: (dirty: DirtyDoc[], seed: number) =>
    call<ModeDiffReport>("sim_diff", { dirty, seed }),

  gitStatus: () => call<GitStatus>("git_status"),
  gitLog: (limit: number) => call<CommitInfo[]>("git_log", { limit }),
  gitDiff: (path: string | null, staged: boolean) =>
    call<string>("git_diff", { path, staged }),
  gitBranches: () => call<BranchInfo[]>("git_branches"),
  gitInit: (confirm: boolean) =>
    call<GitInitResult>("git_init", { confirm }),
  gitGitignore: () => call<GitignoreResult>("git_gitignore"),
  gitIdentityGet: () => call<GitIdentity>("git_identity_get"),
  gitIdentitySet: (name: string, email: string) =>
    call<GitIdentity>("git_identity_set", { name, email }),
  gitStage: (paths: string[]) => call<void>("git_stage", { paths }),
  gitStageAll: () => call<void>("git_stage_all"),
  gitUnstage: (paths: string[]) => call<void>("git_unstage", { paths }),
  gitUnstageAll: () => call<void>("git_unstage_all"),
  gitCommit: (message: string, confirm: boolean) =>
    call<CommitInfo>("git_commit", { message, confirm }),
  gitBranchCreate: (name: string, confirm: boolean) =>
    call<void>("git_branch_create", { name, confirm }),
  gitSwitch: (name: string, confirm: boolean) =>
    call<void>("git_switch", { name, confirm }),
  gitRollback: (commit: string, confirm: boolean) =>
    call<RollbackResult>("git_rollback", { commit, confirm }),

  gameDetect: (savedExe: string | null) =>
    call<GameInstall>("game_detect", { saved_exe: savedExe }),
  gameListExtensions: (extensionsDir: string) =>
    call<string[]>("game_list_extensions", { extensions_dir: extensionsDir }),
  gameLaunchArgs: () => call<LaunchArgSpec[]>("game_launch_args"),
  gameLaunch: (args: {
    exe: string;
    extensionsDir: string;
    extension: string;
    deployFrom: string | null;
    enterExtension: boolean;
    extraArgs: string[];
  }) =>
    call<LaunchReport>("game_launch", {
      exe: args.exe,
      extensions_dir: args.extensionsDir,
      extension: args.extension,
      deploy_from: args.deployFrom,
      enter_extension: args.enterExtension,
      extra_args: args.extraArgs,
    }),
  gameStatus: () => call<GameStatus>("game_status"),
  gameStop: () => call<boolean>("game_stop"),

  pathfinderStatus: (installDir: string) =>
    call<PathfinderStatus>("pathfinder_status", { install_dir: installDir }),
  pathfinderInstallZip: (zipPath: string, installDir: string, deleteZip = false) =>
    call<PathfinderInstallReport>("pathfinder_install_zip", {
      zip_path: zipPath,
      install_dir: installDir,
      delete_zip: deleteZip,
    }),
  pathfinderBundledInfo: () => call<BundledPathfinder | null>("pathfinder_bundled_info"),
  pathfinderInstallBundled: (installDir: string) =>
    call<PathfinderInstallReport>("pathfinder_install_bundled", { install_dir: installDir }),
  pathfinderDownloadInstall: (installDir: string) =>
    call<PathfinderInstallReport>("pathfinder_download_install", { install_dir: installDir }),
  pathfinderUninstall: (installDir: string) =>
    call<boolean>("pathfinder_uninstall", { install_dir: installDir }),
  gameLogs: () => call<LogEntry[]>("game_logs"),
  gameLogRead: (path: string) => call<string>("game_log_read", { path }),
  gameBrowseFolders: (path: string) =>
    call<FolderListing>("game_browse_folders", { path }),
  gameDeployOnly: (projectRoot: string, extensionsDir: string, extension: string) =>
    call<DeployReport>("game_deploy_only", {
      project_root: projectRoot,
      extensions_dir: extensionsDir,
      extension,
    }),
  extensionExportZip: (outZip: string) =>
    call<ExtensionExportReport>("extension_export_zip", { out_zip: outZip }),

  updateCheck: () => call<UpdateInfo>("update_check"),
  updateDownload: (version: string) =>
    call<UpdateDownload>("update_download", { version }),
  updateReveal: (path: string) => call<void>("update_reveal", { path }),
  updateRunInstaller: (path: string) =>
    call<void>("update_run_installer", { path }),
};
