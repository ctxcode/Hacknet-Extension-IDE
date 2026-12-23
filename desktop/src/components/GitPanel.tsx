import { useEffect, useState } from "react";
import { api } from "../api";
import type { BranchInfo, CommitInfo, GitIdentity, GitStatus } from "../types";

interface Props {
  open: boolean;
  onClose: () => void;
  trusted: boolean;
  onChanged: () => void;
  onToast: (msg: string, kind?: "info" | "error" | "ok") => void;
}

export function GitPanel({ open, onClose, trusted, onChanged, onToast }: Props) {
  const [status, setStatus] = useState<GitStatus | null>(null);
  const [log, setLog] = useState<CommitInfo[]>([]);
  const [branches, setBranches] = useState<BranchInfo[]>([]);
  const [diff, setDiff] = useState<{ path: string; text: string } | null>(null);
  const [message, setMessage] = useState("");
  const [newBranch, setNewBranch] = useState("");
  const [confirmInit, setConfirmInit] = useState(false);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [identity, setIdentity] = useState<GitIdentity | null>(null);
  const [idName, setIdName] = useState("");
  const [idEmail, setIdEmail] = useState("");
  const [idBusy, setIdBusy] = useState(false);

  const loadIdentity = async () => {
    try {
      const id = await api.gitIdentityGet();
      setIdentity(id);
      setIdName(id.name ?? "");
      setIdEmail(id.email ?? "");
    } catch {
      /* 身份读取失败不阻塞其它 Git 功能 */
    }
  };

  const saveIdentity = async () => {
    const name = idName.trim();
    const email = idEmail.trim();
    if (!name || !email) return;
    setIdBusy(true);
    setError("");
    try {
      const saved = await api.gitIdentitySet(name, email);
      setIdentity(saved);
      setIdName(saved.name ?? "");
      setIdEmail(saved.email ?? "");
      onToast(`已保存 Git 身份：${saved.name} <${saved.email}>`, "ok");
    } catch (e) {
      setError(String(e));
      onToast(String(e), "error");
    } finally {
      setIdBusy(false);
    }
  };

  const refresh = async () => {
    setError("");
    try {
      const st = await api.gitStatus();
      setStatus(st);
      if (st.is_repo) {
        const [lg, br] = await Promise.all([api.gitLog(30), api.gitBranches()]);
        setLog(lg);
        setBranches(br);
      } else {
        setLog([]);
        setBranches([]);
      }
    } catch (e) {
      setError(String(e));
    }
  };

  useEffect(() => {
    if (open) {
      setDiff(null);
      void refresh();
      void loadIdentity();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  if (!open) return null;

  const run = async (fn: () => Promise<unknown>, okMsg?: string) => {
    setBusy(true);
    setError("");
    try {
      await fn();
      if (okMsg) onToast(okMsg, "ok");
      await refresh();
      onChanged();
    } catch (e) {
      setError(String(e));
      onToast(String(e), "error");
    } finally {
      setBusy(false);
    }
  };

  const showDiff = async (path: string, staged: boolean) => {
    setError("");
    try {
      const text = await api.gitDiff(path, staged);
      setDiff({ path, text });
    } catch (e) {
      setError(String(e));
    }
  };

  const doInit = () => {
    if (!confirmInit) return;
    void run(async () => {
      await api.gitInit(true);
      await api.gitGitignore();
    }, "已初始化仓库并写入推荐 .gitignore（未自动提交）");
  };

  const doCommit = () => {
    if (!status) return;
    const msg = message.trim();
    if (!msg) return;
    const summary = `暂存 ${status.staged} 个、未暂存 ${status.unstaged} 个、未跟踪 ${status.untracked} 个文件。\n\n提交信息：${msg}`;
    if (!window.confirm(`确认创建 Git 提交？\n\n${summary}\n\n不会推送到任何远端。`)) return;
    void run(async () => {
      await api.gitCommit(msg, true);
      setMessage("");
    }, "已创建提交");
  };

  return (
    <div className="drawer-backdrop" onClick={onClose}>
      <div className="git-drawer" onClick={(e) => e.stopPropagation()}>
        <div className="drawer-head">
          <div>
            <b>Git 版本管理</b>
            <span className="tag-local">仅本地</span>
          </div>
          <button className="icon-btn" onClick={onClose}>✕</button>
        </div>
        {!trusted && (
          <div className="trust-banner">
            当前工作区为 <b>Restricted（受限）</b>：只能查看状态与历史。初始化、暂存、提交、切换分支、回滚等写操作需要先在顶栏切换为 Trusted。
          </div>
        )}
        {error && <div className="panel-error">{error}</div>}
        {!status && <div className="empty-hint">读取仓库状态…</div>}
        {status && (
          <div className="git-section git-id-section">
            <div className="section-label">提交作者身份</div>
            <p className="dim small">
              Git 提交必须有 <code>user.name</code> 与 <code>user.email</code>。这里填写后会写入你的全局 Git 配置（
              <code>~/.gitconfig</code>，本机所有仓库共用），hnx-ide 不会替你伪造作者。
            </p>
            {identity?.configured && (
              <div className="git-id-current">
                当前身份：<b>{identity.name}</b> &lt;{identity.email}&gt;
              </div>
            )}
            <div className="btn-row git-id-row">
              <input
                type="text"
                className="inline-input"
                spellCheck={false}
                placeholder="用户名 (user.name)"
                value={idName}
                onChange={(e) => setIdName(e.target.value)}
              />
              <input
                type="text"
                className="inline-input"
                spellCheck={false}
                placeholder="邮箱 (user.email)"
                value={idEmail}
                onChange={(e) => setIdEmail(e.target.value)}
              />
              <button
                className="ghost-btn"
                disabled={idBusy || !idName.trim() || !idEmail.trim()}
                onClick={() => void saveIdentity()}
              >
                {idBusy ? "保存中…" : identity?.configured ? "更新身份" : "保存身份"}
              </button>
            </div>
          </div>
        )}
        {status && !status.is_repo && (
          <div className="git-section">
            <div className="section-label">当前目录不是 Git 仓库</div>
            <p className="dim">可以把此扩展目录纳入本地 Git 版本管理。hnx-ide 不会自动提交、不会执行仓库 hooks、不会访问远端；提交作者只取你的全局 git 配置。</p>
            <label className="check">
              <input type="checkbox" checked={confirmInit} onChange={(e) => setConfirmInit(e.target.checked)} />
              我确认在 <code>{status.project_root}</code> 执行 git init 并生成推荐 .gitignore
            </label>
            <div className="btn-row">
              <button className="primary-btn" disabled={!trusted || !confirmInit || busy} onClick={doInit}>初始化仓库</button>
            </div>
          </div>
        )}
        {status && status.is_repo && (
          <>
            <div className="git-status-head">
              <div className="branch-pill">⎇ {status.branch ?? "(detached)"}</div>
              <span className={`status-pill ${status.clean ? "status-completed" : "status-limit_reached"}`}>
                {status.clean ? "干净" : "有变更"}
              </span>
              <span className="dim">
                暂存 {status.staged} · 未暂存 {status.unstaged} · 未跟踪 {status.untracked}
                {status.conflicts > 0 && ` · 冲突 ${status.conflicts}`}
              </span>
              <span className="spacer" />
              <button className="mini-btn" onClick={() => void refresh()} disabled={busy}>刷新</button>
              <button
                className="mini-btn"
                disabled={!trusted || busy}
                onClick={() => void run(() => api.gitGitignore(), "已生成/合并 .gitignore")}
              >
                写入 .gitignore
              </button>
            </div>
            {!status.is_own_root && (
              <div className="warn-strip">检测到仓库根在上级目录：<code>{status.repo_root}</code>，而不是扩展目录本身。提交前请确认路径范围。</div>
            )}
            {status.unborn && (
              <div className="note-line">仓库尚无提交（unborn）。首次提交会创建初始提交，需要你填写信息并确认。</div>
            )}
            <div className="git-section">
              <div className="section-label">工作区变更</div>
              {status.entries.length === 0 && <div className="empty-hint small">工作区干净。</div>}
              {status.entries.map((en) => {
                const staged = en.index !== "." && en.index !== "?";
                return (
                  <div className="git-entry" key={en.path}>
                    <span className="git-xy" title="index / worktree 状态">{en.index}{en.worktree}</span>
                    <button className="link-btn path" onClick={() => void showDiff(en.path, staged)}>{en.path}</button>
                    {en.conflicted && <span className="badge-sev sev-error">冲突</span>}
                    {staged ? (
                      <button className="mini-btn" disabled={!trusted || busy} onClick={() => void run(() => api.gitUnstage([en.path]), "已取消暂存")}>取消暂存</button>
                    ) : (
                      <button className="mini-btn" disabled={!trusted || busy} onClick={() => void run(() => api.gitStage([en.path]), "已暂存")}>暂存</button>
                    )}
                  </div>
                );
              })}
              <div className="btn-row">
                <button className="ghost-btn" disabled={!trusted || busy || status.entries.length === 0} onClick={() => void run(() => api.gitStageAll(), "已暂存全部变更")}>暂存全部</button>
                <button className="ghost-btn" disabled={!trusted || busy || status.staged === 0} onClick={() => void run(() => api.gitUnstageAll(), "已取消全部暂存")}>取消全部暂存</button>
              </div>
            </div>
            {diff && (
              <div className="git-section">
                <div className="section-label">差异：<code>{diff.path}</code></div>
                <pre className="diff-view">{diff.text || "（没有可显示的差异）"}</pre>
              </div>
            )}
            <div className="git-section">
              <div className="section-label">提交（不会自动提交 / 不会推送）</div>
              <textarea
                className="commit-input"
                rows={2}
                placeholder="提交信息，例如：Initial extension scaffold"
                value={message}
                onChange={(e) => setMessage(e.target.value)}
              />
              <div className="btn-row">
                <button className="primary-btn" disabled={!trusted || busy || !message.trim()} onClick={doCommit}>提交（需确认）</button>
                <span className="dim">作者与时间取自真实 git 配置，不伪造</span>
              </div>
            </div>
            <div className="git-section">
              <div className="section-label">分支</div>
              <div className="branch-list">
                {branches.map((b) => (
                  <div key={b.name} className="branch-row">
                    <span className={b.current ? "branch-current" : ""}>{b.current ? "● " : "○ "}{b.name}</span>
                    {!b.current && (
                      <button
                        className="mini-btn"
                        disabled={!trusted || busy}
                        onClick={() => {
                          if (!window.confirm(`确认切换到分支 ${b.name}？\n未提交的改动可能阻止切换或被 git 拒绝。`)) return;
                          void run(() => api.gitSwitch(b.name, true), `已切换到分支 ${b.name}`);
                        }}
                      >
                        切换
                      </button>
                    )}
                  </div>
                ))}
              </div>
              <div className="btn-row">
                <input
                  type="text"
                  className="inline-input"
                  placeholder="新分支名"
                  value={newBranch}
                  onChange={(e) => setNewBranch(e.target.value)}
                />
                <button
                  className="ghost-btn"
                  disabled={!trusted || busy || !newBranch.trim()}
                  onClick={() => {
                    const name = newBranch.trim();
                    if (!window.confirm(`确认创建分支 ${name}（并切换过去）？`)) return;
                    void run(async () => {
                      await api.gitBranchCreate(name, true);
                      setNewBranch("");
                    }, `已创建分支 ${name}`);
                  }}
                >
                  创建分支
                </button>
              </div>
            </div>
            <div className="git-section">
              <div className="section-label">最近提交</div>
              {log.length === 0 && <div className="empty-hint small">还没有提交。</div>}
              {log.map((c) => (
                <div className="commit-row" key={c.hash}>
                  <code className="commit-hash">{c.short_hash}</code>
                  <span className="commit-subject">{c.subject}</span>
                  <span className="dim">{c.author_name} · {c.date_iso}</span>
                  <button
                    className="mini-btn danger"
                    disabled={!trusted || busy}
                    onClick={() => {
                      if (!window.confirm(`确认回滚到提交 ${c.short_hash}？\n\n会先创建备份分支并把未提交改动复制到 .hnx/backups/，然后执行 reset --hard。`)) return;
                      void run(async () => {
                        const r = await api.gitRollback(c.hash, true);
                        onToast(`已回滚；备份分支 ${r.backup_branch}，脏文件备份在 ${r.backup_dir}`, "ok");
                      });
                    }}
                  >
                    回滚
                  </button>
                </div>
              ))}
            </div>
          </>
        )}
      </div>
    </div>
  );
}
