// Shapes mirror the Rust structs serialized by the Tauri command layer.

export interface Span {
  file: number;
  byte_start: number;
  byte_end: number;
  line_start: number;
  col_start_utf16: number;
  line_end: number;
  col_end_utf16: number;
}

export interface FixHint {
  title: string;
  requires_confirm: boolean;
}

export interface Diagnostic {
  code: string;
  severity: "error" | "warning" | "info" | "hint";
  confidence: string;
  title: string;
  message: string;
  primary: Span;
  related: { span: Span; message: string }[];
  explain: string;
  sources: string[];
  fixes: FixHint[];
}

export interface DiagReport {
  schema_version: number;
  diagnostics: Diagnostic[];
  summary: { errors: number; warnings: number; infos: number; hints: number };
  /** 被 `.hnxignore` / 设置规则忽略掉的诊断数量。 */
  ignored: number;
}

export interface FileNode {
  name: string;
  path: string;
  is_dir: boolean;
  kind: string;
  children: FileNode[];
}

/** 二进制资源（音乐等）的 base64 载荷。 */
export interface AssetData {
  mime: string;
  size: number;
  data: string;
}

/** 行级说明（CodeLens）：编辑器在该行上方显示一句话。 */
export interface LineHint {
  line: number;
  label: string;
  text: string;
  sources: string[];
  kind: "element" | "attribute";
}

/** Quick Fix 结果：新全文由前端放进未保存缓冲区。 */
export interface FixApplied {
  title: string;
  text: string;
}

export interface RefHit {
  file: string;
  line: number;
  col: number;
  text: string;
}

export interface RefRewrite {
  file: string;
  line: number;
  from: string;
  to: string;
}

export interface RenameResult {
  moved_to: string;
  rewritten: RefRewrite[];
  remaining_refs: RefHit[];
}

export interface SearchHit {
  file: string;
  line: number;
  col: number;
  col_end: number;
  text: string;
}

export interface SearchResult {
  hits: SearchHit[];
  files_scanned: number;
  truncated: boolean;
  total: number;
}

export interface ReplaceResult {
  files_changed: string[];
  replacements: number;
}

export interface ImportOutcome {
  workspace: WorkspaceInfo;
  created_files: string[];
  skipped_existing: string[];
}

export interface WorkspaceInfo {
  root: string;
  name: string;
  extension_name: string | null;
  is_extension: boolean;
  trust: string;
}

export interface CreateResult {
  root: string;
  created_files: string[];
  skipped_existing: string[];
}

export interface DocRef {
  file: number;
  rel_path: string;
  kind: string;
}

export type TopoNodeKind = "player_comp" | "isp_comp" | "mail_server" | "empty" | "computer";
export type EdgeKind = "link" | "dlink" | "position_near" | "external";

export interface TopoNode {
  index: number;
  key: string;
  id_name: string;
  name: string;
  ip: string | null;
  doc: string;
  span: Span;
  kind: TopoNodeKind;
  daemons: string[];
  ports_needed_for_crack: number | null;
  missions: string[];
  factions: string[];
  out_degree: number;
  in_degree: number;
}

export interface TopoEdge {
  id: number;
  from: number;
  to: number;
  kind: EdgeKind;
  raw: string;
  doc: string;
  span: Span;
  phase: "immediate" | "post_all_loaded";
  matched_by: "ip" | "id_name" | "name";
  shadowed: number[];
}

export interface ExternalEndpoint {
  owner: number;
  owner_key: string;
  server: string | null;
  endpoint_name: string | null;
  doc: string;
  span: Span;
}

export interface UnresolvedRef {
  from: number;
  from_key: string;
  kind: EdgeKind;
  attr: string;
  raw: string;
  phase: "immediate" | "post_all_loaded";
  is_layout: boolean;
  doc: string;
  span: Span;
  reason: string;
  duplicates: number[];
}

export interface TopoSummary {
  node_count: number;
  edge_count: number;
  link_count: number;
  dlink_count: number;
  position_near_count: number;
  external_count: number;
  unresolved_count: number;
}

export interface Topology {
  nodes: TopoNode[];
  edges: TopoEdge[];
  externals: ExternalEndpoint[];
  unresolved: UnresolvedRef[];
  summary: TopoSummary;
}

export interface TimelineTrack {
  id: string;
  host: string | null;
  label: string;
  supports_delay: boolean;
}

export interface TimelineEvent {
  id: string;
  track: string;
  at_ms: number;
  delay_ms: number;
  action: string;
  label: string;
  host_attr: string;
  host_raw: string;
  host_key: string | null;
  certainty: "deterministic" | "conditional";
  condition: string;
  doc: string;
  span: Span;
  source_file: string;
  parent: string | null;
}

export interface TimelineIssue {
  kind: string;
  message: string;
  doc: string;
  span: Span;
}

export interface Timeline {
  anchor: string;
  anchor_mission: string | null;
  tracks: TimelineTrack[];
  events: TimelineEvent[];
  issues: TimelineIssue[];
  note: string;
}

export interface MissionLite {
  key: string;
  id: string;
  doc: string;
  line_start: number;
}

export interface PluginInfo {
  guid: string;
  name: string;
  version: string;
  class: string;
}

export interface ModExe {
  name: string;
  code: string;
  class: string;
  kind: string;
  kind_label: string;
  target: string;
  description: string;
  source: string;
}

export interface ModPort {
  name: string;
  display: string;
  number: number | null;
  member: string;
  class: string;
  source: string;
}

export interface ModXmlAttr {
  name: string;
  type_name: string;
  is_content: boolean;
  source: string;
  class: string;
}

export interface ModXmlTag {
  tag: string;
  kind: string;
  class: string;
  mod_file: string;
  attrs: ModXmlAttr[];
  description: string;
}

export interface ModStorage {
  name: string;
  type_name: string;
  is_content: boolean;
  class: string;
  mod_file: string;
}

export interface ModCommand {
  name: string;
  class: string;
  add_autocomplete: boolean;
  case_sensitive: boolean;
}

export interface ModOption {
  tag: string;
  member: string;
  class: string;
}

export interface ModDll {
  path: string;
  file_name: string;
  size: number;
  assembly_name: string;
  version: string;
  is_net: boolean;
  parse_error: string | null;
  plugins: PluginInfo[];
  kind: string;
  kind_label: string;
  categories: string[];
  exes: ModExe[];
  ports: ModPort[];
  xml_tags: ModXmlTag[];
  xml_storage: ModStorage[];
  commands: ModCommand[];
  options: ModOption[];
  features: string[];
  notes: string[];
}

export interface ModAnalysis {
  plugins_dir: string | null;
  mods: ModDll[];
  xml_tags: ModXmlTag[];
  warnings: string[];
}

export interface SchemaPresetInfo {
  id: string;
  name: string;
  reason: string;
}

export interface SchemaStatus {
  custom: boolean;
  error: string | null;
  entries: number;
  presets?: SchemaPresetInfo[];
}

export interface AnalysisSnapshot {
  root: string;
  extension_name: string | null;
  diag: DiagReport;
  topo: Topology;
  timeline: Timeline | null;
  missions: MissionLite[];
  docs: DocRef[];
  load_errors: string[];
  mods: ModAnalysis;
  schema_status: SchemaStatus;
  /** 发布前体检清单（对照官方 ExtensionTests + 静默失败专项）。 */
  checklist: ChecklistReport;
}

/* ---------------------------- 发布前体检 ---------------------------- */

export interface ChecklistItem {
  id: string;
  group: string;
  title: string;
  status: "pass" | "warn" | "fail" | "skip";
  detail: string;
  sources: string[];
  diag_codes: string[];
}

export interface ChecklistReport {
  items: ChecklistItem[];
  pass: number;
  warn: number;
  fail: number;
  skip: number;
  score: number;
}

/* ---------------------------- 符号重命名 / 本地历史 ---------------------------- */

export interface FileEdit {
  file: string;
  text: string;
}

export interface SymbolEdit {
  file: string;
  line: number;
  from: string;
  to: string;
}

export interface SymbolRenameResult {
  kind: string;
  old: string;
  new: string;
  files: FileEdit[];
  changes: SymbolEdit[];
  remaining_refs: RefHit[];
}

export interface HistoryEntry {
  id: string;
  size: number;
  saved_at_ms: number;
  preview: string;
}

export interface EnvCheck {
  game_found: boolean;
  install_dir: string | null;
  dlc_installed: boolean;
  pathfinder_installed: boolean;
  extension_mods: string[];
  dlc_usages: string[];
  notes: string[];
}

/* ---------------------------- 内置 AI 助手 ---------------------------- */

export interface AiConfig {
  provider: "openai" | "anthropic";
  base_url: string;
  api_key: string;
  model: string;
  max_tokens?: number;
}

export interface AiToolCall {
  id: string;
  name: string;
  /** JSON 字符串形式的参数（Anthropic 的 input 对象由后端统一序列化） */
  arguments: string;
}

export interface AiToolDef {
  name: string;
  description: string;
  /** JSON Schema：OpenAI 的 parameters / Anthropic 的 input_schema */
  parameters: Record<string, unknown>;
}

export interface AiMessage {
  role: "user" | "assistant" | "system" | "tool";
  content: string;
  /** assistant 消息携带的工具调用 */
  tool_calls?: AiToolCall[];
  /** role = "tool" 时对应哪次工具调用 */
  tool_call_id?: string;
  /** role = "tool" 时的工具名 */
  name?: string;
}

export interface AiChatResult {
  text: string;
  model: string | null;
  provider: string;
  usage: Record<string, unknown> | null;
  /** 模型请求调用的工具（为空表示这是最终回答） */
  tool_calls: AiToolCall[];
  stop_reason: string | null;
  /** 推理过程（DeepSeek reasoner 的 reasoning_content / Anthropic thinking），没有则为空串 */
  reasoning: string;
}

/** 在工程根目录执行终端命令的结果（AI run_command 工具）。 */
export interface WorkspaceCommandResult {
  exit_code: number | null;
  stdout: string;
  stderr: string;
  timed_out: boolean;
}

/** 一个 MCP 工具（来自用户配置的 MCP 服务器）。 */
export interface McpTool {
  server_id: string;
  server_name: string;
  name: string;
  description: string;
  input_schema: Record<string, unknown>;
}

export interface McpCallResult {
  content: string;
  is_error: boolean;
}

export interface CompletionItem {
  label: string;
  kind: string;
  detail: string;
  documentation: string;
  sort_text: string;
  sources: string[];
  risk: string | null;
  /** 选中后实际插入的 snippet 模板（`${1:默认值}` 为占位符）；缺省时插入 label。 */
  insert?: string;
}

export interface CompletionList {
  context: string;
  prefix: string;
  replace_from: number;
  replace_to: number;
  items: CompletionItem[];
  note: string | null;
}

export interface HoverInfo {
  kind: string;
  title: string;
  markdown: string;
  sources: string[];
  span: Span | null;
}

export interface FormField {
  key: string;
  ty: string;
  value: string;
  present: boolean;
  required: boolean;
  default: string | null;
  values: string[] | null;
  docs: string;
  sources: string[];
  span: Span | null;
  risk: string | null;
  /** 取值 -> 该值在游戏里的真实语义（布尔字段用于下拉框解释）。 */
  value_hints?: Record<string, string>;
}

export interface FormGroup {
  title: string;
  keys: string[];
}

export interface FormModel {
  file: string;
  kind: string;
  root_tag: string;
  root_present: boolean;
  fields: FormField[];
  groups: FormGroup[];
  unknown_children: string[];
  note: string | null;
}

export interface TextEdit {
  start_utf16: number;
  end_utf16: number;
  new_text: string;
}

export interface FormUpdate {
  text: string;
  edits: TextEdit[];
}

/** 条件动作文件（ConditionalActions）的可视化模型。 */
export interface ActionAttr {
  name: string;
  ty: string;
  required: boolean;
  value: string;
  present: boolean;
  default: string | null;
  values: string[] | null;
  docs: string;
  known: boolean;
  from_mod: boolean;
}

export interface ActionItem {
  tag: string;
  known: boolean;
  from_mod: boolean;
  docs: string;
  attrs: ActionAttr[];
  delay: string | null;
  delay_host: string | null;
  span: Span;
}

export interface ConditionItem {
  tag: string;
  known: boolean;
  from_mod: boolean;
  docs: string;
  attrs: ActionAttr[];
  actions: ActionItem[];
  span: Span;
}

export interface ActionModel {
  file: string;
  root_tag: string;
  root_present: boolean;
  conditions: ConditionItem[];
  note: string | null;
}

/** 条件动作节点图里的文件引用（AddConditionalActions / LaunchHackScript / LoadMission…）。 */
export interface GraphFileRef {
  /** actions | script | mission */
  kind: string;
  path: string;
  exists: boolean;
  resolved: string | null;
}

export interface GraphNode {
  id: string;
  /** condition | action */
  kind: string;
  tag: string;
  detail: string;
  line: number;
  col: number;
  known: boolean;
  delay: string | null;
  flags_added: string[];
  flags_removed: string[];
  flags_required: string[];
  file_refs: GraphFileRef[];
}

export interface GraphEdge {
  from: string;
  to: string;
  /** sequence | flag | flag_remove */
  kind: string;
  label: string;
}

export interface FlagFlow {
  flag: string;
  setters: string[];
  removers: string[];
  readers: string[];
  external_setters: { file: string; line: number; col: number; text: string }[];
  never_set: boolean;
}

export interface ActionGraph {
  file: string;
  nodes: GraphNode[];
  edges: GraphEdge[];
  flags: FlagFlow[];
  notes: string[];
}

export interface AttrCatalog {
  name: string;
  ty: string;
  required: boolean;
  default: string | null;
  values: string[] | null;
  docs: string;
}

export interface TagCatalogItem {
  tag: string;
  kind: "condition" | "action" | string;
  docs: string;
  attrs: AttrCatalog[];
  from_mod: string | null;
}

export interface ActionCatalog {
  conditions: TagCatalogItem[];
  actions: TagCatalogItem[];
}

export type ActionOp =
  | { kind: "set_attr"; condition: number; action: number | null; attr: string; value: string }
  | { kind: "add_condition"; tag: string }
  | { kind: "remove_condition"; condition: number }
  | { kind: "move_condition"; from: number; to: number }
  | { kind: "add_action"; condition: number; tag: string }
  | { kind: "remove_action"; condition: number; action: number }
  | { kind: "move_action"; condition: number; from: number; to: number };

export interface ActionUpdate {
  text: string;
  edits: TextEdit[];
  model: ActionModel;
}

/** 自动备份快照。 */
export interface BackupFile {
  rel: string;
  size: number;
  existed: boolean;
  hash: string;
}

export interface BackupInfo {
  id: string;
  created_at: number;
  kind: string;
  label: string;
  files: BackupFile[];
}

export interface DiffLine {
  kind: "same" | "add" | "del";
  old_no: number | null;
  new_no: number | null;
  text: string;
}

export interface BackupDiff {
  id: string;
  rel: string;
  backup_exists: boolean;
  current_exists: boolean;
  binary: boolean;
  truncated: boolean;
  added: number;
  removed: number;
  lines: DiffLine[];
}

export interface RestoreResult {
  restored: string[];
  removed: string[];
  safety_snapshot: string | null;
}

export interface ChainItem {
  id: string;
  layer: string;
  kind: string;
  label: string;
  doc: string;
  span: Span;
}

export interface ChainLink {
  from: string;
  to: string;
  kind: string;
}

export interface RiskMark {
  item_id: string;
  code: string;
  severity: string;
  confidence: string;
  message: string;
  span: Span;
}

export interface ChainView {
  mission: string;
  mission_file: string;
  layers: { missions: ChainItem[]; logic: ChainItem[]; targets: ChainItem[] };
  links: ChainLink[];
  risk_marks: RiskMark[];
  warnings: string[];
  note: string;
}

/* ---------------------------- 项目流程图 ---------------------------- */

export interface FlowEntry {
  extension_name: string | null;
  doc: string | null;
  line: number;
  col: number;
  starting_mission: string;
  starting_actions: string;
}

export interface FlowNode {
  id: string;
  /** entry | mission | actions | script | missing */
  kind: string;
  title: string;
  subtitle: string;
  doc: string | null;
  line: number;
  col: number;
  column: number;
  row: number;
  x: number;
  y: number;
  w: number;
  h: number;
  glyph: string;
  summary: string[];
  required_flags: string[];
  added_flags: string[];
  tags: string[];
  issues: string[];
  reachable: boolean;
  mission_index: number | null;
}

export interface FlowEdge {
  from: string;
  to: string;
  kind: string;
  label: string;
  doc: string | null;
  line: number;
  col: number;
  heuristic: boolean;
}

export interface FlowLane {
  id: string;
  column: number;
  label: string;
  kind: string;
  x: number;
  y: number;
  w: number;
  h: number;
  doc: string | null;
  line: number;
}

export interface FlowIssue {
  severity: string;
  message: string;
  node: string | null;
  doc: string | null;
  line: number;
  col: number;
}

export interface FlowSummary {
  missions: number;
  reachable_missions: number;
  actions: number;
  reachable_actions: number;
  scripts: number;
  edges: number;
  issues: number;
  columns: number;
  nodes: number;
}

export interface ProjectFlow {
  entry: FlowEntry;
  nodes: FlowNode[];
  edges: FlowEdge[];
  lanes: FlowLane[];
  issues: FlowIssue[];
  summary: FlowSummary;
  note: string;
  fingerprint: string;
}

export interface FlowPos {
  x: number;
  y: number;
}

export interface FlowLayout {
  positions: Record<string, FlowPos>;
}

/* ---------------------------- 游戏预览器 ---------------------------- */

export interface PreviewGoal {
  kind: string;
  target: string;
  file: string | null;
  path: string | null;
  done: boolean;
}

export interface PreviewMission {
  index: number;
  id: string;
  file: string;
  line: number;
  col: number;
  /** pending | active | completed */
  state: string;
  goals: PreviewGoal[];
  next: string | null;
}

export interface PreviewNode {
  index: number;
  id: string;
  name: string;
  ip: string;
  visible: boolean;
  discovered: boolean;
  connected: boolean;
  crashed: boolean;
  security: number;
  ports_needed: number;
  daemons: string[];
  links: string[];
  doc: string | null;
  line: number;
}

export interface PreviewPending {
  due_ms: number;
  in_ms: number;
  label: string;
  doc: string | null;
  line: number;
}

export interface PreviewEvent {
  seq: number;
  time_ms: number;
  kind: string;
  level: string;
  message: string;
  doc: string | null;
  line: number;
  col: number;
}

export interface PreviewCondition {
  tag: string;
  label: string;
  file: string;
  line: number;
  col: number;
  required_flags: string[];
  missing_flags: string[];
  target_node: string | null;
  needs_mission_complete: boolean;
  action_count: number;
  has_delay: boolean;
  matches: boolean;
  reason: string;
}

export interface PreviewError {
  message: string;
  doc: string | null;
  line: number;
  col: number;
}

export interface PreviewSnapshot {
  extension_name: string | null;
  root: string;
  seed: number;
  time_ms: number;
  flags: string[];
  current_faction: string | null;
  current_faction_name: string | null;
  rank: number | null;
  faction_value: number | null;
  connected_node: number | null;
  current_mission: number | null;
  mission_complete: boolean;
  missions: PreviewMission[];
  nodes: PreviewNode[];
  pending: PreviewPending[];
  conditions: PreviewCondition[];
  active_conditions: number;
  log: PreviewEvent[];
  errors: PreviewError[];
  notes: string[];
}

export interface PreviewCommandResult {
  output: string[];
  snapshot: PreviewSnapshot;
}

export interface SimEvent {
  seq: number;
  at_ms: number;
  phase: string;
  kind: string;
  status: "ok" | "skipped" | "warning" | "error";
  rule: string | null;
  message: string;
  doc: string | null;
  span: Span | null;
  subject: string | null;
}

export interface SimError {
  seq: number;
  at_ms: number;
  code: string;
  message: string;
  doc: string | null;
  span: Span | null;
}

export interface Simulation {
  mode: string;
  seed: number;
  status: "completed" | "failed_boot" | "limit_reached";
  events: SimEvent[];
  errors: SimError[];
  final_flags: string[];
  final_faction: string | null;
  final_rank: number | null;
  missions_started: string[];
  visible_nodes: string[];
  note: string;
}

export interface ModeDiffItem {
  class: string;
  code: string;
  title: string;
  message: string;
  doc: string | null;
  span: Span | null;
  verification: string;
  normal: string;
  explanation: string;
  sources: string[];
}

export interface ModeDiffReport {
  extension_name: string | null;
  seed: number;
  verification_errors: number;
  normal_errors: number;
  items: ModeDiffItem[];
  note: string;
}

export interface LauncherCandidate {
  path: string;
  file_name: string;
  /** original | pathfinder | unknown */
  kind: string;
  evidence: string;
  size: number;
  modified_ms: number;
}

export interface GameInstall {
  exe: string | null;
  install_dir: string | null;
  extensions_dir: string | null;
  /** 推荐启动器（Pathfinder 版优先）。 */
  launcher: string | null;
  pathfinder_launcher: string | null;
  /** normal | half | broken | none */
  pathfinder_state: string;
  launchers: LauncherCandidate[];
  /** saved | steam-registry | steam-library | common-path | none */
  source: string;
  /** 是否检测到 DLC1（游戏目录下 Content/DLC/DLCFaction.xml）。 */
  dlc_installed?: boolean;
}

export interface LaunchArgSpec {
  flag: string;
  label: string;
  detail: string;
  /** safe | test | debug */
  risk: string;
}

export interface LaunchReport {
  pid: number;
  command: string;
  /** 以 `-extstart` 进入的扩展；进主菜单时为 null。 */
  extension: string | null;
  deployed: boolean;
  deployed_to: string | null;
  log_path: string | null;
}

/** 仅部署（不启动）的结果。 */
export interface DeployReport {
  target: string;
  copied: boolean;
}

/** 扩展打包为 zip 的结果。 */
export interface ExtensionExportReport {
  path: string;
  files: number;
  bytes: number;
}

/** 文件夹选择器里的一个子目录。 */
export interface FolderItem {
  name: string;
  path: string;
  is_extension: boolean;
  extension_name: string | null;
}

/** 文件夹选择器当前目录列表；path 为空表示盘符列表。 */
export interface FolderListing {
  path: string;
  parent: string | null;
  is_extension: boolean;
  extension_name: string | null;
  folders: FolderItem[];
}

export interface GameStatus {
  running: boolean;
  pid: number | null;
  extension: string | null;
  log_path: string | null;
  error_lines: number;
}

export interface LogEntry {
  name: string;
  path: string;
  size: number;
  modified_ms: number;
  error_lines: number;
}

export interface PathfinderStatus {
  installed: boolean;
  /** normal | half | broken | none */
  state: string;
  bep_in_ex: string | null;
  api_dll: string | null;
  original_exe: string | null;
  launcher: string | null;
}

export interface PathfinderInstallReport {
  copied: number;
  backed_up: number;
  backup_dir: string | null;
  patched: boolean;
  launcher: string | null;
}

/** 随程序分发的 Pathfinder 离线包。 */
export interface BundledPathfinder {
  version: string;
  path: string;
  size: number;
  sha256: string | null;
}

export interface GitStatusEntry {
  path: string;
  orig_path: string | null;
  index: string;
  worktree: string;
  untracked: boolean;
  conflicted: boolean;
}

/** 提交作者身份（来自用户自己的全局 git 配置）。 */
export interface GitIdentity {
  name: string | null;
  email: string | null;
  configured: boolean;
}

export interface CommitInfo {
  hash: string;
  short_hash: string;
  author_name: string;
  author_email: string;
  date_iso: string;
  subject: string;
  parents: string[];
}

export interface BranchInfo {
  name: string;
  current: boolean;
}

export interface GitStatus {
  is_repo: boolean;
  project_root: string;
  repo_root: string | null;
  is_own_root: boolean;
  branch: string | null;
  detached: boolean;
  unborn: boolean;
  head: string | null;
  last_commit: CommitInfo | null;
  clean: boolean;
  staged: number;
  unstaged: number;
  untracked: number;
  conflicts: number;
  entries: GitStatusEntry[];
}

export interface GitInitResult {
  created: boolean;
  already_existed: boolean;
  repo_root: string;
  branch: string | null;
}

export interface GitignoreResult {
  path: string;
  created: boolean;
  added: string[];
}

export interface RollbackResult {
  backup_branch: string;
  backup_dir: string;
  previous_head: string;
  target_head: string;
  dirty_files_backed_up: number;
}

export interface UpdateInfo {
  current: string;
  latest: string;
  notes: string;
  available: boolean;
}

export interface UpdateDownload {
  path: string;
  size: number;
  version: string;
}
