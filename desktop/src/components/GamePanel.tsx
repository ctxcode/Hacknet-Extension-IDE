import { useEffect, useState } from "react";
import { api } from "../api";
import type {
  BundledPathfinder,
  GameInstall,
  GameStatus,
  LaunchArgSpec,
  LogEntry,
  PathfinderStatus,
} from "../types";
import { AppSettings } from "../settings";
import { FolderPicker } from "./FolderPicker";
import { LogReplay } from "./LogReplay";

interface Props {
  open: boolean;
  onClose: () => void;
  settings: AppSettings;
  onChange: (next: AppSettings) => void;
  /** 当前工程根目录（绝对路径），用于部署。 */
  projectRoot: string | null;
  /** 默认扩展名（工程目录名）。 */
  defaultExtension: string;
  status: GameStatus;
  onLaunched: () => void;
  onToast: (msg: string, kind?: "info" | "error" | "ok") => void;
  /** 从日志里的 `文件:行号` 跳到编辑器。 */
  onOpenLocation?: (rel: string, line: number) => void;
}

/** 默认导出位置：扩展工程目录的同级目录，文件名带时间戳。 */
function defaultExportZipPath(projectRoot: string | null, name: string): string {
  if (!projectRoot) return "";
  const trimmed = projectRoot.replace(/[\\/]+$/, "");
  const idx = Math.max(trimmed.lastIndexOf("\\"), trimmed.lastIndexOf("/"));
  const parent = idx >= 0 ? trimmed.slice(0, idx) : ".";
  const folder = (trimmed.slice(idx + 1) || name || "extension").replace(/[\\/:*?"<>|]/g, "_");
  const d = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  const stamp = `${d.getFullYear()}${pad(d.getMonth() + 1)}${pad(d.getDate())}-${pad(d.getHours())}${pad(d.getMinutes())}`;
  return `${parent}\\${folder}-${stamp}.zip`;
}

const SOURCE_LABEL: Record<string, string> = {
  saved: "已保存的路径",
  "steam-registry": "Steam 注册表",
  "steam-library": "Steam 库目录",
  "common-path": "常见安装路径",
  none: "未检测到",
};

const PF_STATE_LABEL: Record<string, string> = {
  normal: "已安装（正常）",
  half: "半装：有 BepInEx 但没有原版备份",
  broken: "异常：有原版备份但 BepInEx 丢了",
  none: "未安装",
};

/** `-enabledebug` 后可在游戏终端里直接敲的调试命令（不是启动参数）。 */
const DEBUG_COMMANDS = [
  { cmd: "_fh_", desc: "直接拿下当前连接电脑的权限" },
  { cmd: "_dscan <ComputerID>", desc: "在网图上显示指定节点" },
  { cmd: "_ra_", desc: "Reveal All：整张网络地图全部显示" },
  { cmd: "_reloadtext_", desc: "热重载当前扩展的 XML 节点数据（不重载 DLL）" },
  { cmd: "_printflags", desc: "打印玩家全部 flag 变量，校验任务标记" },
];

export function GamePanel({
  open,
  onClose,
  settings,
  onChange,
  projectRoot,
  defaultExtension,
  status,
  onLaunched,
  onToast,
  onOpenLocation,
}: Props) {
  const [install, setInstall] = useState<GameInstall | null>(null);
  const [extensions, setExtensions] = useState<string[]>([]);
  const [argSpecs, setArgSpecs] = useState<LaunchArgSpec[]>([]);
  const [extension, setExtension] = useState(defaultExtension);
  const [detecting, setDetecting] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [pf, setPf] = useState<PathfinderStatus | null>(null);
  const [pfZip, setPfZip] = useState("");
  const [pfDeleteZip, setPfDeleteZip] = useState(false);
  const [pfBundled, setPfBundled] = useState<BundledPathfinder | null>(null);
  const [pfBusy, setPfBusy] = useState(false);
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const [logView, setLogView] = useState<{ name: string; content: string } | null>(null);
  const [exportZip, setExportZip] = useState("");
  const [exportBusy, setExportBusy] = useState(false);
  const [deployBusy, setDeployBusy] = useState(false);
  const [pickerOpen, setPickerOpen] = useState(false);

  const detect = async () => {
    setDetecting(true);
    setError("");
    try {
      const found = await api.gameDetect(settings.gameExe.trim() || null);
      setInstall(found);
      const dir = found.extensions_dir ?? "";
      setExtensions(dir ? await api.gameListExtensions(dir) : []);
      setPf(found.install_dir ? await api.pathfinderStatus(found.install_dir) : null);
      setPfBundled(await api.pathfinderBundledInfo().catch(() => null));
    } catch (e) {
      setError(String(e));
    } finally {
      setDetecting(false);
    }
  };

  const refreshLogs = async () => {
    try {
      setLogs(await api.gameLogs());
    } catch {
      setLogs([]);
    }
  };

  useEffect(() => {
    if (!open) return;
    setExtension(defaultExtension);
    setPickerOpen(false);
    setExportZip(defaultExportZipPath(projectRoot, defaultExtension));
    void detect();
    void refreshLogs();
    api.gameLaunchArgs().then(setArgSpecs).catch(() => setArgSpecs([]));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, defaultExtension, projectRoot]);

  if (!open) return null;

  const candidates = install?.launchers ?? [];
  const originalPath =
    settings.launcherOriginal || candidates.find((c) => c.kind === "original")?.path || "";
  const pathfinderPath =
    settings.launcherPathfinder || candidates.find((c) => c.kind === "pathfinder")?.path || "";
  const mode: "auto" | "pathfinder" | "original" =
    settings.gameLauncher && settings.gameLauncher === pathfinderPath
      ? "pathfinder"
      : settings.gameLauncher && settings.gameLauncher === originalPath
        ? "original"
        : "auto";
  const activeLauncher =
    settings.gameLauncher ||
    pathfinderPath ||
    originalPath ||
    install?.launcher ||
    settings.gameExe.trim();
  const extDir = settings.gameExtensionsDir.trim() || install?.extensions_dir || "";

  const setMode = (next: "auto" | "pathfinder" | "original") => {
    const path = next === "pathfinder" ? pathfinderPath : next === "original" ? originalPath : "";
    onChange({ ...settings, gameLauncher: path });
  };

  const markCandidate = (path: string, kind: "original" | "pathfinder") => {
    onChange({
      ...settings,
      launcherOriginal: kind === "original" ? path : settings.launcherOriginal,
      launcherPathfinder: kind === "pathfinder" ? path : settings.launcherPathfinder,
    });
    onToast(`已把 ${path.split(/[\\/]/).pop()} 标记为${kind === "original" ? "原版" : "Pathfinder"}启动器`, "ok");
  };

  const toggleArg = (flag: string, on: boolean) => {
    const next = on
      ? Array.from(new Set([...settings.gameArgs, flag]))
      : settings.gameArgs.filter((a) => a !== flag);
    onChange({ ...settings, gameArgs: next });
  };

  const previewArgs = [
    ...(settings.gameEnterExtension && extension.trim() ? ["-extstart", extension.trim()] : []),
    ...settings.gameArgs,
  ];
  const commandPreview = `${activeLauncher || "<请先指定启动器>"}${
    previewArgs.length ? " " + previewArgs.join(" ") : ""
  }`;

  const launch = async () => {
    if (!activeLauncher) {
      setError("没有可用的启动器：请检测、手动指定，或在候选列表里标记一个。");
      return;
    }
    if (settings.gameDeploy && !extDir) {
      setError("部署需要 Extensions 目录：请填写，或先指定游戏路径。");
      return;
    }
    if (settings.gameEnterExtension && !extension.trim()) {
      setError("直接进入扩展时扩展名不能为空。");
      return;
    }
    if (settings.gameDeploy && extension.trim() && extensions.includes(extension.trim())) {
      const ok = window.confirm(
        `Extensions 下已存在同名扩展 ${extension.trim()}，部署会覆盖它（先删除再复制）。继续？`,
      );
      if (!ok) return;
    }
    setBusy(true);
    setError("");
    try {
      const rep = await api.gameLaunch({
        exe: activeLauncher,
        extensionsDir: extDir,
        extension: extension.trim(),
        deployFrom: settings.gameDeploy ? projectRoot : null,
        enterExtension: settings.gameEnterExtension,
        extraArgs: settings.gameArgs,
      });
      const target = rep.extension ? `已进入扩展 ${rep.extension}` : "已启动到游戏主菜单";
      onToast(
        rep.deployed ? `${target}（已部署到 ${rep.deployed_to}，pid ${rep.pid}）` : `${target}（pid ${rep.pid}）`,
        "ok",
      );
      onLaunched();
      await refreshLogs();
      if (extDir) setExtensions(await api.gameListExtensions(extDir));
    } catch (e) {
      setError(String(e));
      onToast(String(e), "error");
    } finally {
      setBusy(false);
    }
  };

  const stop = async () => {
    try {
      const killed = await api.gameStop();
      onToast(killed ? "已结束游戏进程" : "没有正在跟踪的游戏进程", killed ? "ok" : "info");
      onLaunched();
      await refreshLogs();
    } catch (e) {
      setError(String(e));
    }
  };

  const copy = (text: string) => {
    navigator.clipboard?.writeText(text).then(
      () => onToast(`已复制：${text}`, "ok"),
      () => onToast("复制失败，请手动选中", "error"),
    );
  };

  const installDir = install?.install_dir ?? "";

  const afterPfInstall = async (report: { copied: number; backed_up: number; backup_dir: string | null }) => {
    onToast(
      `Pathfinder 已安装：${report.copied} 个文件，备份 ${report.backed_up} 个${
        report.backup_dir ? ` → ${report.backup_dir}` : ""
      }`,
      "ok",
    );
    await detect();
  };

  const installFromZip = async () => {
    if (!installDir) {
      setError("先确定游戏目录（点「重新检测」或填写游戏路径）。");
      return;
    }
    if (!pfZip.trim()) {
      setError("请填写本地 zip 路径。");
      return;
    }
    if (status.running) {
      setError("游戏正在运行：请先结束进程再安装。");
      return;
    }
    if (!window.confirm(`将解压安装包、运行 PathfinderPatcher.exe 并替换启动器：\n${installDir}\n\n被覆盖的文件会先备份。继续？`)) {
      return;
    }
    setPfBusy(true);
    setError("");
    try {
      await afterPfInstall(await api.pathfinderInstallZip(pfZip.trim(), installDir, pfDeleteZip));
    } catch (e) {
      setError(String(e));
      onToast(String(e), "error");
    } finally {
      setPfBusy(false);
    }
  };

  /** 首选：用随程序分发的离线包安装（不联网）。 */
  const installBundled = async () => {
    if (!installDir) {
      setError("先确定游戏目录（点「重新检测」或填写游戏路径）。");
      return;
    }
    if (status.running) {
      setError("游戏正在运行：请先结束进程再安装。");
      return;
    }
    const ver = pfBundled ? `v${pfBundled.version}` : "内置版";
    if (
      !window.confirm(
        `用内置离线包 ${ver} 安装 Pathfinder 到：\n${installDir}\n\n会解压、运行 PathfinderPatcher.exe 并替换启动器；被覆盖的文件会先备份。继续？`,
      )
    ) {
      return;
    }
    setPfBusy(true);
    setError("");
    try {
      await afterPfInstall(await api.pathfinderInstallBundled(installDir));
    } catch (e) {
      setError(String(e));
      onToast(String(e), "error");
    } finally {
      setPfBusy(false);
    }
  };

  const downloadInstall = async () => {    if (!installDir) {
      setError("先确定游戏目录（点「重新检测」或填写游戏路径）。");
      return;
    }
    if (status.running) {
      setError("游戏正在运行：请先结束进程再安装。");
      return;
    }
    if (!window.confirm(`将从 GitHub 下载 Pathfinder.Release.zip 并安装到：\n${installDir}\n\n需要能访问 GitHub；失败请改用本地 zip。继续？`)) {
      return;
    }
    setPfBusy(true);
    setError("");
    try {
      await afterPfInstall(await api.pathfinderDownloadInstall(installDir));
    } catch (e) {
      setError(String(e));
      onToast(String(e), "error");
    } finally {
      setPfBusy(false);
    }
  };

  const uninstallPf = async () => {
    if (!installDir) return;
    if (status.running) {
      setError("游戏正在运行：请先结束进程再卸载。");
      return;
    }
    if (!window.confirm("卸载 Pathfinder：删除当前启动器、恢复 HacknetOld.exe、删除 BepInEx。继续？")) return;
    setPfBusy(true);
    setError("");
    try {
      await api.pathfinderUninstall(installDir);
      // 失效的 Pathfinder 启动器记录一并清掉，避免下次指向被替换掉的文件
      const nextLauncher =
        settings.gameLauncher === pathfinderPath ? "" : settings.gameLauncher;
      onChange({
        ...settings,
        gameLauncher: nextLauncher,
        launcherPathfinder: "",
      });
      onToast("Pathfinder 已卸载，启动器已恢复原版", "ok");
      await detect();
    } catch (e) {
      setError(String(e));
      onToast(String(e), "error");
    } finally {
      setPfBusy(false);
    }
  };

  const openLog = async (entry: LogEntry) => {
    try {
      setLogView({ name: entry.name, content: await api.gameLogRead(entry.path) });
    } catch (e) {
      onToast(String(e), "error");
    }
  };

  const normPath = (p: string) => p.replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase();

  /** 选定一个文件夹作为要进入的扩展；不在当前 Extensions 下时询问是否把上级目录设为 Extensions。 */
  const chooseFolder = (folderPath: string, folderName?: string) => {
    const cleaned = folderPath.replace(/[\\/]+$/, "");
    const segs = cleaned.split(/[\\/]/);
    const name = folderName ?? segs[segs.length - 1] ?? "";
    if (!name) return;
    const cut = Math.max(cleaned.lastIndexOf("\\"), cleaned.lastIndexOf("/"));
    let parent = cut > 0 ? cleaned.slice(0, cut) : "";
    if (/^[A-Za-z]:$/.test(parent)) parent += "\\";
    const curExt = extDir.trim();
    if (!curExt || normPath(parent) !== normPath(curExt)) {
      if (curExt) {
        const ok = window.confirm(
          `所选文件夹不在当前 Extensions 目录下：\n${curExt}\n\n是否把它所在的目录设为 Extensions 目录？\n${parent || "（根目录）"}`,
        );
        if (!ok) return;
      }
      if (parent) {
        onChange({ ...settings, gameExtensionsDir: parent });
        onToast(`已将 Extensions 目录设为 ${parent}`, "info");
      }
    }
    setExtension(name);
    onToast(`已选择扩展：${name}`, "ok");
  };

  /** 只部署到 Extensions（不启动游戏）。 */
  const deployOnly = async () => {
    if (!projectRoot) {
      setError("当前没有打开的扩展工程");
      return;
    }
    const name = extension.trim() || defaultExtension;
    if (!extDir) {
      setError("部署需要 Extensions 目录：请填写，或先检测游戏路径。");
      return;
    }
    if (!name) {
      setError("扩展目录名不能为空");
      return;
    }
    if (extensions.includes(name)) {
      const ok = window.confirm(
        `Extensions 下已存在同名扩展 ${name}，部署会覆盖它（先删除再复制）。继续？`,
      );
      if (!ok) return;
    }
    setDeployBusy(true);
    setError("");
    try {
      const rep = await api.gameDeployOnly(projectRoot, extDir, name);
      onToast(rep.copied ? `已部署到 ${rep.target}` : `工程已位于 ${rep.target}，无需复制`, "ok");
      if (extDir) setExtensions(await api.gameListExtensions(extDir));
    } catch (e) {
      setError(String(e));
      onToast(String(e), "error");
    } finally {
      setDeployBusy(false);
    }
  };

  /** 把当前扩展打包为 zip。 */
  const exportZipNow = async () => {
    const out = exportZip.trim();
    if (!out) {
      setError("请填写导出 zip 路径");
      return;
    }
    setExportBusy(true);
    setError("");
    try {
      const rep = await api.extensionExportZip(out);
      onToast(
        `已导出 ${rep.files} 个文件（${(rep.bytes / 1024).toFixed(1)} KB）→ ${rep.path}`,
        "ok",
      );
    } catch (e) {
      setError(String(e));
      onToast(String(e), "error");
    } finally {
      setExportBusy(false);
    }
  };

  return (
    <div className="drawer-backdrop" onClick={onClose}>
      <div className="git-drawer game-drawer" onClick={(e) => e.stopPropagation()}>
        <div className="drawer-head">
          <div>
            <b>真游戏</b>
            <span className="tag-local">启动器 / Pathfinder / 日志</span>
          </div>
          <button className="icon-btn" onClick={onClose}>✕</button>
        </div>

        <div className={`game-state ${status.running ? "on" : ""}`}>
          {status.running
            ? `运行中 · pid ${status.pid} · ${status.extension ? `扩展 ${status.extension}` : "主菜单"}${
                status.error_lines ? ` · 日志中 ${status.error_lines} 条疑似错误` : ""
              }`
            : "未连接：启动时可选进主菜单或直接进扩展"}
          {status.running && <button className="mini-btn danger" onClick={() => void stop()}>结束进程</button>}
        </div>

        <section className="git-section">
          <div className="section-label">游戏路径</div>
          <div className="settings-row">
            <input
              className="wide-input"
              value={settings.gameExe}
              placeholder={install?.exe ?? "例如 D:\\Steam\\steamapps\\common\\Hacknet\\Hacknet.exe"}
              onChange={(e) => onChange({ ...settings, gameExe: e.target.value })}
            />
            <button className="ghost-btn small" disabled={detecting} onClick={() => void detect()}>
              {detecting ? "检测中…" : "重新检测"}
            </button>
          </div>
          <div className="dim small">
            检测来源：{SOURCE_LABEL[install?.source ?? "none"] ?? install?.source}
            {install?.install_dir ? ` · 安装目录 ${install.install_dir}` : ""}
          </div>
          <div className="dim small">
            Extensions：{install?.extensions_dir || settings.gameExtensionsDir || "（未确定）"}
          </div>
        </section>

        <section className="git-section">
          <div className="section-label">启动器</div>
          {candidates.length === 0 && <div className="dim small">没有扫描到候选 exe（先检测游戏路径）。</div>}
          {candidates.map((c) => (
            <div className="launcher-row" key={c.path}>
              <code>{c.file_name}</code>
              <span className={`badge-sev ${c.kind === "pathfinder" ? "sev-info" : c.kind === "original" ? "sev-warning" : "sev-hint"}`}>
                {c.kind === "pathfinder" ? "Pathfinder 版" : c.kind === "original" ? "原版" : "未知"}
              </span>
              <span className="dim small">{c.evidence}</span>
              <span className="spacer" />
              <button className="mini-btn" onClick={() => markCandidate(c.path, "pathfinder")}>标为 Pathfinder</button>
              <button className="mini-btn" onClick={() => markCandidate(c.path, "original")}>标为原版</button>
            </div>
          ))}
          <div className="launch-mode">
            <label className="check">
              <input type="radio" checked={mode === "pathfinder"} onChange={() => setMode("pathfinder")} />
              Pathfinder 启动
            </label>
            <label className="check">
              <input type="radio" checked={mode === "original"} onChange={() => setMode("original")} />
              原版启动
            </label>
            <label className="check">
              <input type="radio" checked={mode === "auto"} onChange={() => setMode("auto")} />
              自动（Pathfinder 优先）
            </label>
          </div>
          <div className="dim small">
            原版：{originalPath || "未找到"} · Pathfinder：{pathfinderPath || "未找到"}
          </div>
          {mode === "pathfinder" && !pathfinderPath && (
            <div className="warn-strip small">没有可用的 Pathfinder 启动器；请先安装，或在候选里标记一个。</div>
          )}
          {mode === "original" && !originalPath && (
            <div className="warn-strip small">没有可用的原版启动器；请手动指定候选 exe。</div>
          )}
        </section>

        <section className="git-section">
          <div className="section-label">Pathfinder</div>
          <div className={`game-state ${pf?.state === "normal" ? "on" : ""}`}>
            {pf ? PF_STATE_LABEL[pf.state] ?? pf.state : "等待检测游戏目录…"}
          </div>
          <div className="settings-row">
            <button
              className="primary-btn"
              disabled={pfBusy || !installDir}
              title={
                pfBundled
                  ? `使用随程序打包的离线包 ${pfBundled.path}（无需联网）`
                  : "未找到内置离线包：可能安装时未勾选，请改用本地 zip"
              }
              onClick={() => void installBundled()}
            >
              {pfBusy ? "处理中…" : `一键安装 Pathfinder${pfBundled ? `（内置 v${pfBundled.version}）` : ""}`}
            </button>
            {pf && pf.state !== "none" && (
              <button className="ghost-btn" disabled={pfBusy} onClick={() => void uninstallPf()}>
                {pf.state === "broken" ? "恢复原版启动器" : "卸载 Pathfinder"}
              </button>
            )}
          </div>
          <div className="dim small">
            {pfBundled
              ? `内置离线包 v${pfBundled.version}（${(pfBundled.size / 1024).toFixed(0)} KB）已随程序安装，全程不需要联网；升级 HNX Studio 即可带上新版。`
              : "没有检测到内置离线包（vendor/Pathfinder.Release.zip）：请重新安装 HNX Studio，或用下面的本地 zip / 在线下载。"}
          </div>
          <div className="settings-row">
            <input
              className="wide-input"
              value={pfZip}
              placeholder="或指定本地 Pathfinder.Release.zip 路径"
              onChange={(e) => setPfZip(e.target.value)}
            />
            <button className="ghost-btn small" disabled={pfBusy} onClick={() => void installFromZip()}>
              从 zip 安装
            </button>
          </div>
          <label className="check">
            <input
              type="checkbox"
              checked={pfDeleteZip}
              onChange={(e) => setPfDeleteZip(e.target.checked)}
            />
            安装成功后删除这个 zip（内置包不会删除）
          </label>
          <div className="settings-row">
            <button className="ghost-btn" disabled={pfBusy} onClick={() => void downloadInstall()}>
              {pfBusy ? "处理中…" : "从 GitHub 在线下载（需能访问 GitHub）"}
            </button>
          </div>
          <div className="dim small">
            安装 = 解压 → 运行 PathfinderPatcher.exe → 删除中间文件 → Hacknet.exe 备份为 HacknetOld.exe、
            Pathfinder 版顶替 Hacknet.exe。卸载会恢复原版并删除 BepInEx。
          </div>
          <div className="dim small">
            注意：Steam「验证游戏文件完整性」会把 Hacknet.exe 还原，Pathfinder 随之失效——重新安装即可。
          </div>
        </section>

        <section className="git-section">
          <div className="section-label">启动到</div>
          <select
            className="wide-input"
            value={settings.gameEnterExtension ? "ext" : "menu"}
            onChange={(e) => onChange({ ...settings, gameEnterExtension: e.target.value === "ext" })}
          >
            <option value="menu">游戏主菜单（不传 -extstart）</option>
            <option value="ext">直接进入扩展（-extstart）</option>
          </select>
          <div className="settings-row">
            <input
              className="wide-input"
              value={extension}
              list="hnx-extensions"
              placeholder="扩展目录名（Extensions 下），也可点「浏览…」选择"
              onChange={(e) => setExtension(e.target.value)}
            />
            <button
              className="ghost-btn small"
              title="浏览文件夹，直接选择要进入的扩展目录"
              onClick={() => setPickerOpen(true)}
            >
              浏览…
            </button>
            <datalist id="hnx-extensions">
              {extensions.map((n) => <option key={n} value={n} />)}
            </datalist>
          </div>
          <label className="check">
            <input
              type="checkbox"
              checked={settings.gameDeploy}
              onChange={(e) => onChange({ ...settings, gameDeploy: e.target.checked })}
              disabled={!projectRoot}
            />
            启动前把当前工程部署到 Extensions（推荐）
          </label>
        </section>

        <section className="git-section">
          <div className="section-label">启动参数</div>
          {argSpecs.map((spec) => {
            const on = settings.gameArgs.includes(spec.flag);
            return (
              <label className="check game-arg" key={spec.flag} title={spec.detail}>
                <input type="checkbox" checked={on} onChange={(e) => toggleArg(spec.flag, e.target.checked)} />
                <code>{spec.flag}</code>
                <span>{spec.label}</span>
                <span className={`badge-sev sev-${spec.risk === "safe" ? "info" : spec.risk === "test" ? "warning" : "hint"}`}>
                  {spec.risk === "safe" ? "安全" : spec.risk === "test" ? "影响流程" : "调试"}
                </span>
                <span className="dim small arg-detail">{spec.detail}</span>
              </label>
            );
          })}
          <div className="cmd-preview">
            <span className="section-label">命令行预览</span>
            <code>{commandPreview}</code>
            <button className="mini-btn" onClick={() => copy(commandPreview)}>复制</button>
          </div>
        </section>

        <section className="git-section">
          <div className="section-label">扩展打包与安装</div>
          <div className="dim small">
            打包：把当前扩展压成 zip（顶层带扩展目录名，解压到游戏的 Extensions 目录即可分享/安装；自动跳过
            .git、.hnx 等内部目录）。
          </div>
          <div className="settings-row">
            <input
              className="wide-input"
              value={exportZip}
              placeholder="导出 zip 路径，例如 D:\\Exports\\MyExt.zip"
              onChange={(e) => setExportZip(e.target.value)}
              spellCheck={false}
            />
            <button
              className="ghost-btn small"
              disabled={exportBusy || !projectRoot || !exportZip.trim()}
              title={projectRoot ? "把当前扩展打包为 zip" : "先打开一个扩展工程"}
              onClick={() => void exportZipNow()}
            >
              {exportBusy ? "导出中…" : "导出 zip 包"}
            </button>
          </div>
          <div className="settings-row">
            <button
              className="ghost-btn"
              disabled={deployBusy || !projectRoot || !extDir || !(extension.trim() || defaultExtension)}
              title="只把扩展复制到游戏的 Extensions 目录，不启动游戏"
              onClick={() => void deployOnly()}
            >
              {deployBusy ? "部署中…" : `仅部署到 Extensions（不启动）`}
            </button>
            <span className="dim small">
              目标：{extDir ? `${extDir}\\${extension.trim() || defaultExtension}` : "（未确定 Extensions 目录）"}
            </span>
          </div>
        </section>

        {settings.gameArgs.includes("-enabledebug") && (
          <section className="git-section">
            <div className="section-label">调试终端命令（进游戏后在终端输入）</div>
            {DEBUG_COMMANDS.map((c) => (
              <div className="debug-cmd" key={c.cmd}>
                <button className="link-btn" onClick={() => copy(c.cmd)} title="复制">
                  {c.cmd}
                </button>
                <span className="dim small">{c.desc}</span>
              </div>
            ))}
          </section>
        )}

        <section className="git-section">
          <div className="section-label">
            启动日志
            <button className="mini-btn" onClick={() => void refreshLogs()}>刷新</button>
          </div>
          {logs.length === 0 && <div className="dim small">还没有日志：每次启动都会在 %LOCALAPPDATA%\hnx-ide\logs 生成一个文件。</div>}
          {logs.slice(0, 8).map((l) => (
            <div className="log-row" key={l.path}>
              <button className="link-btn" onClick={() => void openLog(l)}>{l.name}</button>
              {l.error_lines > 0 && <span className="badge-code err">{l.error_lines} 错误行</span>}
              <span className="dim small">{(l.size / 1024).toFixed(1)} KB</span>
              {status.log_path === l.path && <span className="badge-code">当前</span>}
            </div>
          ))}
          {logView && (
            <div className="log-view-wrap">
              <div className="settings-row">
                <b>{logView.name}</b>
                <span className="spacer" />
                <button className="mini-btn" onClick={() => setLogView(null)}>收起</button>
              </div>
              <LogReplay name={logView.name} content={logView.content} onOpenLocation={onOpenLocation} />
            </div>
          )}
        </section>

        {error && <div className="panel-error">{error}</div>}

        <div className="game-actions">
          <button className="primary-btn" disabled={busy} onClick={() => void launch()}>
            {busy ? "启动中…" : settings.gameEnterExtension ? "部署并启动（进扩展）" : "部署并启动"}
          </button>
          <button className="ghost-btn" onClick={onClose}>关闭</button>
        </div>
      </div>
      <FolderPicker
        open={pickerOpen}
        title="选择扩展文件夹"
        requireExtension
        initialPath={extDir.trim() || projectRoot || ""}
        onClose={() => setPickerOpen(false)}
        onPick={(p, name) => {
          setPickerOpen(false);
          chooseFolder(p, name);
        }}
      />
    </div>
  );
}
