import { useState } from "react";
import { api } from "../api";
import type { RecentProject } from "../recent";
import { FolderPicker } from "./FolderPicker";

interface CommonProps {
  onToast: (msg: string, kind?: "info" | "error" | "ok") => void;
}

function formatWhen(ms: number): string {
  const d = new Date(ms);
  const now = new Date();
  const sameDay = d.toDateString() === now.toDateString();
  const time = d.toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit", hour12: false });
  if (sameDay) return `今天 ${time}`;
  return `${d.getMonth() + 1}/${d.getDate()} ${time}`;
}

type Mode = "open" | "create" | "import";

interface FormProps {
  mode: Mode;
  setMode: (m: Mode) => void;
  compact?: boolean;
  onToast: CommonProps["onToast"];
  onDone: () => void;
}

/** 打开 / 创建 / 导入 三种模式共用的表单。 */
function WorkspaceForm({ mode, setMode, compact, onToast, onDone }: FormProps) {
  const [path, setPath] = useState("");
  const [name, setName] = useState(compact ? "" : "My Extension");
  const [overwrite, setOverwrite] = useState(false);
  const [src, setSrc] = useState("");
  const [dest, setDest] = useState("");
  const [importName, setImportName] = useState("");
  const [importOverwrite, setImportOverwrite] = useState(false);
  const [gameExts, setGameExts] = useState<{ name: string; path: string }[]>([]);
  const [scanning, setScanning] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  /** 文件夹选择器：目标字段与是否只能选扩展目录。 */
  const [picker, setPicker] = useState<{
    target: "open" | "create" | "src" | "dest";
    requireExtension: boolean;
    title: string;
    initial: string;
  } | null>(null);

  const notifyChanged = () => window.dispatchEvent(new CustomEvent("hnx://workspace-changed"));

  const scanGameExtensions = async () => {
    setScanning(true);
    setError("");
    try {
      const found = await api.gameDetect(null);
      const dir = found.extensions_dir;
      if (!dir) {
        setError("未检测到游戏 Extensions 目录：请在 设置/游戏面板 中指定 Hacknet.exe 路径");
        return;
      }
      const names = await api.gameListExtensions(dir);
      const sep = dir.includes("\\") ? "\\" : "/";
      const list = names.map((n) => ({ name: n, path: `${dir.replace(/[\\/]+$/, "")}${sep}${n}` }));
      setGameExts(list);
      if (list.length === 0) setError(`Extensions 目录中没有可导入的扩展：${dir}`);
      else if (!src.trim()) setSrc(list[0].path);
    } catch (e) {
      setError(String(e));
    } finally {
      setScanning(false);
    }
  };

  const open = async () => {
    if (!path.trim()) return;
    setBusy(true);
    setError("");
    try {
      const info = await api.workspaceOpen(path.trim());
      onToast(`已打开 ${info.name}`, "ok");
      notifyChanged();
      onDone();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const create = async () => {
    if (!path.trim()) return;
    setBusy(true);
    setError("");
    try {
      const res = await api.workspaceCreate(path.trim(), name.trim() || null, overwrite);
      onToast(`已创建扩展骨架：${res.root}`, "ok");
      window.dispatchEvent(new CustomEvent("hnx://workspace-changed", { detail: { created: true } }));
      onDone();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const doImport = async () => {
    if (!src.trim() || !dest.trim()) return;
    setBusy(true);
    setError("");
    try {
      const res = await api.extensionImport(
        src.trim(),
        dest.trim(),
        importName.trim() || null,
        importOverwrite,
      );
      const skipped = res.skipped_existing.length;
      onToast(
        `已导入「${res.workspace.name}」：${res.created_files.length} 个文件${skipped ? `（跳过 ${skipped} 个已存在）` : ""}`,
        "ok",
      );
      notifyChanged();
      onDone();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <div className="welcome-tabs">
        <button className={mode === "open" ? "active" : ""} onClick={() => setMode("open")}>
          打开已有扩展
        </button>
        <button className={mode === "create" ? "active" : ""} onClick={() => setMode("create")}>
          创建新扩展
        </button>
        <button className={mode === "import" ? "active" : ""} onClick={() => setMode("import")}>
          导入扩展
        </button>
      </div>

      {mode === "open" && (
        <div className="welcome-form">
          <label>
            扩展目录（包含 ExtensionInfo.xml）
            <div className="input-row">
              <input
                className="wide-input"
                autoFocus={compact}
                placeholder="例如 D:\\Hacknet\\Extensions\\MyExtension"
                value={path}
                onChange={(e) => setPath(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && void open()}
              />
              <button
                className="ghost-btn"
                title="浏览文件夹，直接选择扩展目录"
                onClick={() =>
                  setPicker({
                    target: "open",
                    requireExtension: true,
                    title: "选择扩展文件夹",
                    initial: path || "",
                  })
                }
              >
                浏览…
              </button>
            </div>
          </label>
          <button className="primary-btn" disabled={busy || !path.trim()} onClick={() => void open()}>
            {compact ? "打开" : "打开工程"}
          </button>
        </div>
      )}

      {mode === "create" && (
        <div className="welcome-form">
          <label>
            {compact ? "新工程目录" : "新工程目录（必须是尚不存在或空目录）"}
            <div className="input-row">
              <input
                className="wide-input"
                autoFocus={compact}
                placeholder="例如 D:\\Projects\\MyExtension"
                value={path}
                onChange={(e) => setPath(e.target.value)}
              />
              <button
                className="ghost-btn"
                title="浏览到一个已存在（或空的）文件夹；想新建子目录可先选父目录再手动补名字"
                onClick={() =>
                  setPicker({
                    target: "create",
                    requireExtension: false,
                    title: "选择工程目录",
                    initial: path || "",
                  })
                }
              >
                浏览…
              </button>
            </div>
          </label>
          <label>
            扩展显示名（写入 &lt;Name&gt;）
            <input
              className="wide-input"
              value={name}
              placeholder="My Extension"
              onChange={(e) => setName(e.target.value)}
            />
          </label>
          <label className="check">
            <input
              type="checkbox"
              checked={overwrite}
              onChange={(e) => setOverwrite(e.target.checked)}
            />
            目标目录非空时覆盖模板文件
          </label>
          <button
            className="primary-btn"
            disabled={busy || !path.trim()}
            onClick={() => void create()}
          >
            {compact ? "创建" : "创建模板工程"}
          </button>
          {!compact && (
            <div className="dim small">
              模板已修正旧版 VSIX 的已知坑：不调用无 Faction 的 addRank、ispComp 带 ispSystem、jmail 带 mailServer、Logo 为 .png。创建并体检 0 Error 后会询问是否启用 Git。
            </div>
          )}
        </div>
      )}

      {mode === "import" && (
        <div className="welcome-form">
          <label>
            源扩展目录（包含 ExtensionInfo.xml，可来自游戏 Extensions / 工坊）
            <div className="input-row">
              <input
                className="wide-input"
                autoFocus={compact}
                placeholder="例如 D:\\Hacknet\\Extensions\\SomeoneElsesMod"
                value={src}
                onChange={(e) => setSrc(e.target.value)}
              />
              <button
                className="ghost-btn"
                title="浏览文件夹，选择要导入的扩展目录"
                onClick={() =>
                  setPicker({
                    target: "src",
                    requireExtension: true,
                    title: "选择要导入的扩展目录",
                    initial: src || "",
                  })
                }
              >
                浏览…
              </button>
              <button
                className="ghost-btn"
                disabled={scanning}
                title="自动检测游戏安装目录并列出其中 Extensions"
                onClick={() => void scanGameExtensions()}
              >
                {scanning ? "扫描中…" : "扫描游戏扩展"}
              </button>
            </div>
          </label>
          {gameExts.length > 0 && (
            <label>
              从游戏 Extensions 选择
              <select
                className="wide-input"
                value={gameExts.some((g) => g.path === src) ? src : ""}
                onChange={(e) => e.target.value && setSrc(e.target.value)}
              >
                <option value="">— 选择已安装的扩展 —</option>
                {gameExts.map((g) => (
                  <option key={g.path} value={g.path}>
                    {g.name}
                  </option>
                ))}
              </select>
            </label>
          )}
          <label>
            导入到目标目录（尚不存在或空目录；将排除 .git / .hnx 等缓存目录）
            <div className="input-row">
              <input
                className="wide-input"
                placeholder="例如 D:\\Projects\\ImportedExtension"
                value={dest}
                onChange={(e) => setDest(e.target.value)}
              />
              <button
                className="ghost-btn"
                title="浏览到一个已存在（或空的）文件夹；想新建子目录可先选父目录再手动补名字"
                onClick={() =>
                  setPicker({
                    target: "dest",
                    requireExtension: false,
                    title: "选择导入目标目录",
                    initial: dest || "",
                  })
                }
              >
                浏览…
              </button>
            </div>
          </label>
          <label>
            新显示名（可选，改写 ExtensionInfo.xml 的 &lt;Name&gt;）
            <input
              className="wide-input"
              placeholder="留空则保留原扩展名"
              value={importName}
              onChange={(e) => setImportName(e.target.value)}
            />
          </label>
          <label className="check">
            <input
              type="checkbox"
              checked={importOverwrite}
              onChange={(e) => setImportOverwrite(e.target.checked)}
            />
            目标目录非空时覆盖同名文件
          </label>
          <button
            className="primary-btn"
            disabled={busy || !src.trim() || !dest.trim()}
            onClick={() => void doImport()}
          >
            {busy ? "导入中…" : "导入并打开"}
          </button>
          <div className="dim small">
            导入会复制全部资源与 Plugins 文件，并在完成后以 Trusted 工作区打开；原目录不会修改。
          </div>
        </div>
      )}

      {error && <div className="panel-error">{error}</div>}

      <FolderPicker
        open={!!picker}
        title={picker?.title ?? "选择文件夹"}
        initialPath={picker?.initial ?? ""}
        requireExtension={picker?.requireExtension ?? false}
        onClose={() => setPicker(null)}
        onPick={(p) => {
          if (picker?.target === "open" || picker?.target === "create") setPath(p);
          else if (picker?.target === "src") setSrc(p);
          else if (picker?.target === "dest") setDest(p);
          setPicker(null);
        }}
      />
    </>
  );
}

interface WelcomeProps extends CommonProps {
  recent: RecentProject[];
  onOpenRecent: (path: string) => void;
  onRemoveRecent: (path: string) => void;
}

export function WelcomeScreen({ onToast, recent, onOpenRecent, onRemoveRecent }: WelcomeProps) {
  const [mode, setMode] = useState<Mode>("open");

  return (
    <div className="welcome">
      <div className="welcome-card">
        <div className="welcome-brand">
          <div className="brand-mark">H</div>
          <div>
            <h1>HNX <span>//</span> Studio</h1>
            <p className="dim">图形化 / XML → 规则查错 → 拓扑可视化 → 离线模拟 → 进游戏看效果</p>
          </div>
        </div>

        {mode === "open" && recent.length > 0 && (
          <div className="recent-list">
            <div className="section-label">最近打开</div>
            {recent.map((r) => (
              <div key={r.path} className="recent-row">
                <button
                  className="recent-main"
                  title={r.path}
                  onClick={() => onOpenRecent(r.path)}
                >
                  <span className="recent-name">{r.name}</span>
                  <span className="recent-path">{r.path}</span>
                  <span className="recent-time">{formatWhen(r.openedAt)}</span>
                </button>
                <button
                  className="icon-btn recent-remove"
                  title="从最近列表中移除"
                  onClick={() => onRemoveRecent(r.path)}
                >
                  ✕
                </button>
              </div>
            ))}
          </div>
        )}

        <WorkspaceForm mode={mode} setMode={setMode} onToast={onToast} onDone={() => {}} />

        <div className="welcome-features">
          <div><b>规则以游戏源码为准</b><span>SCHEMA.json 的每条规则都指向反编译源码行号，并由自动校验防止漂移</span></div>
          <div><b>真实加载链体检</b><span>重复 id/ip、缺失引用、portsForCrack=val-1、Logo.jpg、addRank 无 Faction 等</span></div>
          <div><b>拓扑 / 三层链路 / 甘特时间轴</b><span>link、dlink、positionNear、Delay/DelayHost 按真实解析阶段还原</span></div>
          <div><b>离线“假游戏”模拟器</b><span>Normal 与 VerificationTests 双模式，报告“测试通过 ≠ 运行通过”</span></div>
        </div>
      </div>
    </div>
  );
}

interface ModalProps extends CommonProps {
  onClose: () => void;
}

export function WorkspaceModal({ onClose, onToast }: ModalProps) {
  const [mode, setMode] = useState<Mode>("open");

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="workspace-modal" onClick={(e) => e.stopPropagation()}>
        <h2>工作区</h2>
        <WorkspaceForm
          mode={mode}
          setMode={setMode}
          compact
          onToast={onToast}
          onDone={onClose}
        />
        <div className="btn-row">
          <button className="ghost-btn" onClick={onClose}>关闭</button>
        </div>
      </div>
    </div>
  );
}
