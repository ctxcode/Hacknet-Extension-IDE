import { useEffect, useState } from "react";
import { api } from "../api";
import type { GitIdentity } from "../types";

interface Props {
  open: boolean;
  kind: "create" | "import";
  workspaceName: string;
  onDone: (enabled: boolean, snooze: boolean) => void;
  onToast: (msg: string, kind?: "info" | "error" | "ok") => void;
}

export function GitOnboarding({ open, kind, workspaceName, onDone, onToast }: Props) {
  const [step, setStep] = useState<"ask" | "commit">("ask");
  const [message, setMessage] = useState("Initial extension scaffold");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [identity, setIdentity] = useState<GitIdentity | null>(null);
  const [idName, setIdName] = useState("");
  const [idEmail, setIdEmail] = useState("");
  const [editIdentity, setEditIdentity] = useState(false);

  useEffect(() => {
    if (open) {
      setStep("ask");
      setMessage(kind === "create" ? "Initial extension scaffold" : "Import existing Hacknet extension");
      setError("");
      setIdentity(null);
      setIdName("");
      setIdEmail("");
      setEditIdentity(false);
    }
  }, [open, kind]);

  // 进入「创建首个提交」步骤时读取全局 git 身份；未配置则直接展开输入框。
  useEffect(() => {
    if (!open || step !== "commit") return;
    let cancelled = false;
    api
      .gitIdentityGet()
      .then((id) => {
        if (cancelled) return;
        setIdentity(id);
        setIdName(id.name ?? "");
        setIdEmail(id.email ?? "");
        setEditIdentity(!id.configured);
      })
      .catch(() => {
        if (!cancelled) setEditIdentity(true);
      });
    return () => {
      cancelled = true;
    };
  }, [open, step]);

  if (!open) return null;

  const enable = async () => {
    setBusy(true);
    setError("");
    try {
      // Choosing "启用并初始化仓库" is an explicit confirmation: switch the
      // workspace to Trusted so git writes are permitted, then init + .gitignore.
      // No commit is created until the user confirms in the next step.
      await api.setTrust(true);
      await api.gitInit(true);
      await api.gitGitignore();
      onToast("已初始化本地 Git 仓库并写入推荐 .gitignore", "ok");
      if (kind === "create") {
        setStep("commit");
      } else {
        setStep("commit");
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const doCommit = async () => {
    const msg = message.trim();
    if (!msg) return;
    const needIdentity = !identity?.configured || editIdentity;
    if (needIdentity) {
      if (!idName.trim() || !idEmail.trim()) {
        setError("请填写 Git 用户名与邮箱（提交作者必须存在，hnx-ide 不会伪造作者）。");
        return;
      }
    }
    setBusy(true);
    setError("");
    try {
      if (needIdentity) {
        const saved = await api.gitIdentitySet(idName.trim(), idEmail.trim());
        setIdentity(saved);
        setEditIdentity(false);
      }
      // First commit includes the current scaffold/imported files; staging is
      // part of the user-confirmed first-commit action.
      await api.gitStageAll();
      await api.gitCommit(msg, true);
      onToast("已创建首个提交", "ok");
      onDone(true, false);
    } catch (e) {
      const msg = String(e);
      if (/identity/i.test(msg)) setEditIdentity(true);
      setError(msg);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="modal-backdrop">
      <div className="onboard-modal">
        {step === "ask" && (
          <>
            <div className="onboard-icon">⎇</div>
            <h2>是否为此扩展添加 Git 版本管理？</h2>
            <p className="dim">
              工程 <b>{workspaceName}</b> 已通过初始静态体检（0 Error）。Git 用于本地版本历史，与热重载事务快照相互独立；
              hnx-ide 不会自动提交、不会推送远端、不会执行仓库 hooks，也不会伪造作者。
            </p>
            <div className="onboard-note">
              选择“启用并初始化仓库”会把当前工作区标记为 <b>Trusted</b>，在工程根目录执行 <code>git init</code> 并生成推荐
              <code>.gitignore</code>（忽略 <code>.hnx/</code>、<code>report.txt</code>、<code>error_report.txt</code>、<code>_audit/</code> 等）。
            </div>
            {error && <div className="panel-error">{error}</div>}
            <div className="onboard-actions">
              <button className="primary-btn" disabled={busy} onClick={() => void enable()}>
                启用并初始化仓库
              </button>
              <button className="ghost-btn" disabled={busy} onClick={() => onDone(false, false)}>
                {kind === "create" ? "暂不启用" : "保持无版本管理"}
              </button>
              <button className="link-btn" disabled={busy} onClick={() => onDone(false, true)}>
                {kind === "create" ? "稍后提醒" : "稍后处理"}
              </button>
            </div>
          </>
        )}
        {step === "commit" && (
          <>
            <div className="onboard-icon">✦</div>
            <h2>创建首个提交？（可选）</h2>
            <p className="dim">
              仓库已初始化并写入 <code>.gitignore</code>，但尚未提交任何内容。只有在你确认后才会创建首个 commit。
            </p>
            <input
              className="wide-input"
              value={message}
              onChange={(e) => setMessage(e.target.value)}
              placeholder="提交信息"
            />
            {identity?.configured && !editIdentity ? (
              <div className="onboard-id-line">
                <span className="dim small">提交作者（全局 Git 配置）</span>
                <span className="onboard-id-value">
                  {identity.name} &lt;{identity.email}&gt;
                </span>
                <button className="link-btn" disabled={busy} onClick={() => setEditIdentity(true)}>
                  修改
                </button>
              </div>
            ) : (
              <>
                <div className="dim small onboard-id-hint">
                  Git 提交需要作者身份：填写后写入你的全局 Git 配置（<code>~/.gitconfig</code>），本机所有仓库共用；hnx-ide
                  不会代你伪造作者。
                </div>
                <div className="onboard-id-inputs">
                  <input
                    className="wide-input"
                    value={idName}
                    spellCheck={false}
                    onChange={(e) => setIdName(e.target.value)}
                    placeholder="用户名（user.name），例如 Zhang San"
                  />
                  <input
                    className="wide-input"
                    value={idEmail}
                    spellCheck={false}
                    onChange={(e) => setIdEmail(e.target.value)}
                    placeholder="邮箱（user.email），例如 you@example.com"
                  />
                </div>
              </>
            )}
            {error && <div className="panel-error">{error}</div>}
            <div className="onboard-actions">
              <button className="primary-btn" disabled={busy || !message.trim()} onClick={() => void doCommit()}>
                创建首个提交
              </button>
              <button className="ghost-btn" disabled={busy} onClick={() => onDone(true, false)}>
                暂不提交
              </button>
            </div>
          </>
        )}
      </div>
    </div>
  );
}
