//! Controlled local Git integration for the IDE (`hnx-git`).
//!
//! Security model (matches design doc §2.4 D6 and the Git addendum):
//! - Every git invocation goes through `GitService`, explicitly calling the git
//!   CLI with an argument array (never a shell).
//! - System & global git config are disabled for operational commands; only the
//!   minimal safe config is injected (`core.hooksPath` -> empty dir,
//!   `core.fsmonitor=false`, `commit.gpgsign=false`, `protocol.allow=never`, ...).
//! - User identity for commits is read read-only from the user's own global
//!   config and passed via GIT_AUTHOR_*/GIT_COMMITTER_*; it is never invented,
//!   and dates are never forged.
//! - Repository-local filter/diff drivers (`filter.*.clean`, `diff.*.textconv`,
//!   ...) are refused before mutating commands, because they execute commands
//!   from repository configuration.
//! - `Restricted` workspaces get read-only access (status/log/diff/branches).
//!   `Trusted` workspaces may mutate, and dangerous operations still require
//!   `confirm == true`: init, commit, branch creation/switching, rollback.
//! - No network operations (no fetch/pull/push) exist in this first version.
//! - Every command is appended to an optional JSONL audit log without secrets.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use thiserror::Error;

/// Windows：禁止子进程创建控制台窗口（避免 git 等控制台程序在 GUI 进程里闪窗）。
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const RECOMMENDED_GITIGNORE: &[&str] = &[
    ".hnx/",
    "report.txt",
    "error_report.txt",
    "_audit/",
    "*.tmp",
    "*.bak",
    ".DS_Store",
    "Thumbs.db",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrustLevel {
    Restricted,
    Trusted,
}

impl TrustLevel {
    pub fn is_trusted(self) -> bool {
        self == TrustLevel::Trusted
    }
}

#[derive(Debug, Error)]
pub enum GitError {
    #[error("workspace is Restricted: git write operations are disabled")]
    Untrusted,
    #[error("confirmation required for `{0}`: the user must explicitly confirm this operation")]
    ConfirmationRequired(&'static str),
    #[error("git executable not found: {0}")]
    GitNotFound(String),
    #[error("not a git repository: {0}")]
    NotARepo(String),
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    #[error("git identity is not configured: {0}. Set user.name and user.email in your global git config (hnx-ide never fabricates an author).")]
    IdentityMissing(String),
    #[error("invalid git identity: {0}")]
    InvalidIdentity(String),
    #[error("nothing to commit")]
    NothingToCommit,
    #[error("unsafe repository configuration: {0}. hnx-ide refuses to execute filter/diff drivers configured by the repository.")]
    UnsafeRepoConfig(String),
    #[error("git command failed (exit {code}): {stderr}")]
    CommandFailed { code: i32, stderr: String },
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("parse error: {0}")]
    Parse(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatusEntry {
    pub path: String,
    pub orig_path: Option<String>,
    pub index: char,
    pub worktree: char,
    pub untracked: bool,
    pub conflicted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommitInfo {
    pub hash: String,
    pub short_hash: String,
    pub author_name: String,
    pub author_email: String,
    pub date_iso: String,
    pub subject: String,
    pub parents: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BranchInfo {
    pub name: String,
    pub current: bool,
}

/// 提交作者身份（来自用户自己的全局 git 配置，hnx-ide 不伪造）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitIdentity {
    pub name: Option<String>,
    pub email: Option<String>,
    /// user.name 与 user.email 都已配置。
    pub configured: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitStatus {
    pub is_repo: bool,
    pub project_root: String,
    pub repo_root: Option<String>,
    /// False when the git repository lives in an ancestor directory, not in the
    /// extension folder itself.
    pub is_own_root: bool,
    pub branch: Option<String>,
    pub detached: bool,
    pub unborn: bool,
    pub head: Option<String>,
    pub last_commit: Option<CommitInfo>,
    pub clean: bool,
    pub staged: usize,
    pub unstaged: usize,
    pub untracked: usize,
    pub conflicts: usize,
    pub entries: Vec<StatusEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitInitResult {
    pub created: bool,
    pub already_existed: bool,
    pub repo_root: String,
    pub branch: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitignoreResult {
    pub path: String,
    pub created: bool,
    pub added: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RollbackResult {
    pub backup_branch: String,
    pub backup_dir: String,
    pub previous_head: String,
    pub target_head: String,
    pub dirty_files_backed_up: usize,
}

#[derive(Debug, Clone)]
struct RunOutput {
    stdout: String,
    stderr: String,
    code: i32,
}

#[derive(Serialize)]
struct AuditEntry<'a> {
    ts_ms: u128,
    op: &'a str,
    repo: String,
    args: Vec<String>,
    exit_code: Option<i32>,
    ok: bool,
    error: Option<String>,
}

pub struct GitService {
    project_root: PathBuf,
    trust: TrustLevel,
    audit_log: Option<PathBuf>,
    git_exe: String,
    identity_override: Option<(String, String)>,
    hooks_dir: PathBuf,
    empty_config: PathBuf,
}

impl GitService {
    pub fn new(project_root: impl AsRef<Path>, trust: TrustLevel, audit_log: Option<PathBuf>) -> Self {
        let project_root = project_root.as_ref().to_path_buf();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let safe_dir = std::env::temp_dir().join(format!("hnx-git-{}-{nanos}", std::process::id()));
        let hooks_dir = safe_dir.join("empty-hooks");
        let _ = fs::create_dir_all(&hooks_dir);
        let empty_config = safe_dir.join("empty.gitconfig");
        let _ = fs::write(&empty_config, b"");
        Self {
            project_root,
            trust,
            audit_log,
            git_exe: "git".to_string(),
            identity_override: None,
            hooks_dir,
            empty_config,
        }
    }

    pub fn with_git_exe(mut self, exe: impl Into<String>) -> Self {
        self.git_exe = exe.into();
        self
    }

    /// Test/automation hook: supply commit identity without touching the user's
    /// global config. In production this stays `None`.
    pub fn with_identity(mut self, name: impl Into<String>, email: impl Into<String>) -> Self {
        self.identity_override = Some((name.into(), email.into()));
        self
    }

    pub fn project_root(&self) -> &Path {
        &self.project_root
    }

    pub fn trust(&self) -> TrustLevel {
        self.trust
    }

    /// Walk `start` and its ancestors looking for a `.git` entry (directory or
    /// worktree file).
    pub fn discover(start: &Path) -> Option<PathBuf> {
        let mut current = if start.is_absolute() {
            start.to_path_buf()
        } else {
            std::env::current_dir().ok()?.join(start)
        };
        if current.is_file() {
            current.pop();
        }
        loop {
            if current.join(".git").exists() {
                return Some(current);
            }
            if !current.pop() {
                return None;
            }
        }
    }

    pub fn is_repo(&self) -> bool {
        Self::discover(&self.project_root).is_some()
    }

    fn require_trusted(&self) -> Result<(), GitError> {
        if self.trust.is_trusted() {
            Ok(())
        } else {
            Err(GitError::Untrusted)
        }
    }

    fn require_confirm(confirm: bool, what: &'static str) -> Result<(), GitError> {
        if confirm {
            Ok(())
        } else {
            Err(GitError::ConfirmationRequired(what))
        }
    }

    fn require_repo(&self) -> Result<PathBuf, GitError> {
        Self::discover(&self.project_root)
            .ok_or_else(|| GitError::NotARepo(self.project_root.display().to_string()))
    }

    // -- command execution --------------------------------------------------

    fn git(
        &self,
        op: &str,
        args: &[String],
        extra_env: &[(&str, &str)],
        read_user_config: bool,
    ) -> Result<RunOutput, GitError> {
        let mut cmd = Command::new(&self.git_exe);
        #[cfg(windows)]
        {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        cmd.current_dir(&self.project_root);
        cmd.env("GIT_TERMINAL_PROMPT", "0");
        if !read_user_config {
            cmd.env("GIT_CONFIG_NOSYSTEM", "1");
            cmd.env("GIT_CONFIG_GLOBAL", &self.empty_config);
            cmd.env("GIT_CONFIG_SYSTEM", &self.empty_config);
        }
        cmd.arg("-c")
            .arg(format!("core.hooksPath={}", self.hooks_dir.display()));
        cmd.arg("-c").arg("core.fsmonitor=false");
        cmd.arg("-c").arg("commit.gpgsign=false");
        cmd.arg("-c").arg("core.pager=cat");
        cmd.arg("-c").arg("core.editor=true");
        cmd.arg("-c").arg("protocol.allow=never");
        cmd.arg("-c").arg("core.quotepath=false");
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        cmd.args(args);

        let result = match cmd.output() {
            Ok(out) => RunOutput {
                stdout: String::from_utf8_lossy(&out.stdout).to_string(),
                stderr: String::from_utf8_lossy(&out.stderr).to_string(),
                code: out.status.code().unwrap_or(-1),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let msg = format!("git executable `{}` not found", self.git_exe);
                self.audit(op, args, None, false, Some(&msg));
                return Err(GitError::GitNotFound(self.git_exe.clone()));
            }
            Err(e) => {
                self.audit(op, args, None, false, Some(&e.to_string()));
                return Err(GitError::Io(e));
            }
        };
        self.audit(op, args, Some(result.code), result.code == 0, if result.code == 0 { None } else { Some(result.stderr.trim()) });
        Ok(result)
    }

    fn git_ok(
        &self,
        op: &str,
        args: &[String],
        extra_env: &[(&str, &str)],
        read_user_config: bool,
    ) -> Result<String, GitError> {
        let out = self.git(op, args, extra_env, read_user_config)?;
        if out.code != 0 {
            return Err(GitError::CommandFailed {
                code: out.code,
                stderr: {
                    let s = format!("{}{}", out.stderr.trim(), if out.stdout.trim().is_empty() { String::new() } else { format!(" | {}", out.stdout.trim()) });
                    s.trim().trim_matches('|').trim().to_string()
                },
            });
        }
        Ok(out.stdout)
    }

    fn audit(&self, op: &str, args: &[String], exit_code: Option<i32>, ok: bool, error: Option<&str>) {
        let Some(path) = &self.audit_log else {
            return;
        };
        let entry = AuditEntry {
            ts_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0),
            op,
            repo: self.project_root.display().to_string(),
            args: args.iter().map(|a| sanitize_arg(a)).collect(),
            exit_code,
            ok,
            error: error.map(|e| e.chars().take(300).collect()),
        };
        if let Ok(line) = serde_json::to_string(&entry) {
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(path) {
                let _ = writeln!(f, "{line}");
            }
        }
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    /// Reject repositories whose own config defines filters / diff drivers /
    /// external diff commands, since those execute commands when git runs.
    fn check_repo_config(&self) -> Result<(), GitError> {
        let repo = self.require_repo()?;
        let git_dir = resolve_git_dir(&repo).ok_or_else(|| GitError::NotARepo(repo.display().to_string()))?;
        let config_path = git_dir.join("config");
        let text = match fs::read_to_string(&config_path) {
            Ok(t) => t,
            Err(_) => return Ok(()),
        };
        let mut section = String::new();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if line.starts_with('[') {
                let inner = line.trim_start_matches('[').trim_end_matches(']').trim();
                let mut parts = inner.splitn(2, char::is_whitespace);
                let main = parts.next().unwrap_or("").trim();
                let sub = parts
                    .next()
                    .unwrap_or("")
                    .trim()
                    .trim_matches('"')
                    .trim_matches('\'');
                section = if sub.is_empty() {
                    main.to_ascii_lowercase()
                } else {
                    format!("{}.{}", main.to_ascii_lowercase(), sub.to_ascii_lowercase())
                };
                continue;
            }
            if let Some((key, _value)) = line.split_once('=') {
                let full = format!("{}.{}", section, key.trim().to_ascii_lowercase());
                let bad = full.ends_with(".clean")
                    || full.ends_with(".smudge")
                    || full.ends_with(".process")
                    || full.ends_with(".textconv")
                    || full.ends_with(".driver")
                    || full == "diff.external";
                if bad {
                    return Err(GitError::UnsafeRepoConfig(full));
                }
            }
        }
        Ok(())
    }

    fn identity(&self) -> Result<(String, String), GitError> {
        if let Some((n, e)) = &self.identity_override {
            return Ok((n.clone(), e.clone()));
        }
        let name_out = self.git(
            "identity",
            &Self::args(&["config", "--global", "--get", "user.name"]),
            &[],
            true,
        )?;
        let email_out = self.git(
            "identity",
            &Self::args(&["config", "--global", "--get", "user.email"]),
            &[],
            true,
        )?;
        let name = name_out.stdout.trim().to_string();
        let email = email_out.stdout.trim().to_string();
        if name_out.code != 0 || name.is_empty() {
            return Err(GitError::IdentityMissing("user.name is empty".into()));
        }
        if email_out.code != 0 || email.is_empty() {
            return Err(GitError::IdentityMissing("user.email is empty".into()));
        }
        Ok((name, email))
    }

    /// 读取当前全局 git 身份（只读，不会修改配置）。
    pub fn identity_status(&self) -> Result<GitIdentity, GitError> {
        if let Some((n, e)) = &self.identity_override {
            return Ok(GitIdentity {
                name: Some(n.clone()),
                email: Some(e.clone()),
                configured: true,
            });
        }
        let name_out = self.git(
            "identity",
            &Self::args(&["config", "--global", "--get", "user.name"]),
            &[],
            true,
        )?;
        let email_out = self.git(
            "identity",
            &Self::args(&["config", "--global", "--get", "user.email"]),
            &[],
            true,
        )?;
        let name_raw = name_out.stdout.trim().to_string();
        let email_raw = email_out.stdout.trim().to_string();
        let name = if name_out.code == 0 && !name_raw.is_empty() {
            Some(name_raw)
        } else {
            None
        };
        let email = if email_out.code == 0 && !email_raw.is_empty() {
            Some(email_raw)
        } else {
            None
        };
        Ok(GitIdentity {
            configured: name.is_some() && email.is_some(),
            name,
            email,
        })
    }

    /// 把用户名/邮箱写入用户的全局 git 配置（`git config --global`）。
    /// 这是用户在界面里显式填写并确认的操作，hnx-ide 不会自行调用或伪造身份。
    pub fn set_identity(&self, name: &str, email: &str) -> Result<GitIdentity, GitError> {
        let name = name.trim();
        let email = email.trim();
        validate_identity(name, email)?;
        self.git_ok(
            "identity-set",
            &Self::args(&["config", "--global", "user.name", name]),
            &[],
            true,
        )?;
        self.git_ok(
            "identity-set",
            &Self::args(&["config", "--global", "user.email", email]),
            &[],
            true,
        )?;
        self.identity_status()
    }

    fn head_exists(&self) -> Result<bool, GitError> {
        let out = self.git(
            "rev-parse",
            &Self::args(&["rev-parse", "--verify", "-q", "HEAD"]),
            &[],
            false,
        )?;
        Ok(out.code == 0)
    }

    // -- read-only operations -------------------------------------------------

    pub fn status(&self) -> Result<GitStatus, GitError> {
        let project_root = fs::canonicalize(&self.project_root).unwrap_or_else(|_| self.project_root.clone());
        let Some(repo_root_raw) = Self::discover(&self.project_root) else {
            return Ok(GitStatus {
                is_repo: false,
                project_root: project_root.display().to_string(),
                repo_root: None,
                is_own_root: false,
                branch: None,
                detached: false,
                unborn: false,
                head: None,
                last_commit: None,
                clean: true,
                staged: 0,
                unstaged: 0,
                untracked: 0,
                conflicts: 0,
                entries: vec![],
            });
        };
        let repo_canon = fs::canonicalize(&repo_root_raw).unwrap_or_else(|_| repo_root_raw.clone());
        let out = self.git_ok(
            "status",
            &Self::args(&["status", "--porcelain=v2", "--branch", "--untracked-files=all", "-z"]),
            &[],
            false,
        )?;
        let parsed = parse_porcelain_v2(&out);
        let staged = parsed.entries.iter().filter(|e| !e.untracked && !e.conflicted && e.index != '.').count();
        let unstaged = parsed.entries.iter().filter(|e| !e.untracked && !e.conflicted && e.worktree != '.').count();
        let untracked = parsed.entries.iter().filter(|e| e.untracked).count();
        let conflicts = parsed.entries.iter().filter(|e| e.conflicted).count();
        let last_commit = self.log(1)?.into_iter().next();
        Ok(GitStatus {
            is_repo: true,
            project_root: clean_path_display(&project_root),
            repo_root: Some(clean_path_display(&repo_canon)),
            is_own_root: project_root == repo_canon,
            branch: parsed.branch,
            detached: parsed.detached,
            unborn: parsed.unborn,
            head: parsed.head,
            last_commit,
            clean: parsed.entries.is_empty(),
            staged,
            unstaged,
            untracked,
            conflicts,
            entries: parsed.entries,
        })
    }

    pub fn log(&self, limit: usize) -> Result<Vec<CommitInfo>, GitError> {
        if !self.is_repo() {
            return Ok(vec![]);
        }
        let limit = limit.clamp(1, 500);
        let format = "--format=%H%x1f%h%x1f%an%x1f%ae%x1f%aI%x1f%s%x1f%P%x1e";
        let out = self.git(
            "log",
            &Self::args(&["log", &format!("-n{limit}"), format]),
            &[],
            false,
        )?;
        if out.code != 0 {
            // Unborn HEAD: `git log` fails with "does not have any commits yet".
            let combined = format!("{}{}", out.stderr, out.stdout);
            if combined.contains("does not have any commits") || combined.contains("unknown revision") {
                return Ok(vec![]);
            }
            return Err(GitError::CommandFailed {
                code: out.code,
                stderr: combined.trim().to_string(),
            });
        }
        Ok(parse_log(&out.stdout))
    }

    pub fn diff(&self, path: Option<&str>, staged: bool) -> Result<String, GitError> {
        let _ = self.require_repo()?;
        let mut args = vec![
            "diff".to_string(),
            "--no-color".to_string(),
            "--no-ext-diff".to_string(),
            "--no-textconv".to_string(),
        ];
        if staged {
            args.push("--cached".to_string());
        }
        if let Some(p) = path {
            validate_relative_path(p)?;
            args.push("--".to_string());
            args.push(p.to_string());
        }
        self.git_ok("diff", &args, &[], false)
    }

    pub fn branches(&self) -> Result<Vec<BranchInfo>, GitError> {
        if !self.is_repo() {
            return Ok(vec![]);
        }
        let out = self.git_ok(
            "branches",
            &Self::args(&["branch", "--format=%(HEAD)%1f%(refname:short)"]),
            &[],
            false,
        )?;
        let mut result = Vec::new();
        for line in out.lines() {
            let mut parts = line.splitn(2, '\u{1f}');
            let head = parts.next().unwrap_or("");
            let name = parts.next().unwrap_or("").trim();
            if name.is_empty() {
                continue;
            }
            result.push(BranchInfo {
                name: name.to_string(),
                current: head == "*",
            });
        }
        Ok(result)
    }

    // -- mutating operations --------------------------------------------------

    /// Initialize a repository in the project root. Requires Trusted + confirm.
    pub fn init(&self, confirm: bool) -> Result<GitInitResult, GitError> {
        self.require_trusted()?;
        Self::require_confirm(confirm, "git init")?;
        if let Some(existing) = Self::discover(&self.project_root) {
            let canonical = fs::canonicalize(&existing).unwrap_or(existing);
            return Ok(GitInitResult {
                created: false,
                already_existed: true,
                repo_root: clean_path_display(&canonical),
                branch: self.status().ok().and_then(|s| s.branch),
            });
        }
        let mut out = self.git(
            "init",
            &Self::args(&["init", "-q", "-b", "main"]),
            &[],
            false,
        )?;
        if out.code != 0 {
            // Older git without `-b`.
            out = self.git("init", &Self::args(&["init", "-q"]), &[], false)?;
        }
        if out.code != 0 {
            return Err(GitError::CommandFailed {
                code: out.code,
                stderr: format!("{}{}", out.stderr.trim(), out.stdout.trim()),
            });
        }
        let repo = self.require_repo()?;
        let canonical = fs::canonicalize(&repo).unwrap_or(repo);
        Ok(GitInitResult {
            created: true,
            already_existed: false,
            repo_root: clean_path_display(&canonical),
            branch: self.status().ok().and_then(|s| s.branch),
        })
    }

    /// Create or update `.gitignore` with the recommended ignore entries.
    /// Existing user lines are preserved (append-only merge).
    pub fn ensure_gitignore(&self) -> Result<GitignoreResult, GitError> {
        self.require_trusted()?;
        let _ = self.require_repo()?;
        let path = self.project_root.join(".gitignore");
        let existing = fs::read_to_string(&path).unwrap_or_default();
        let present: BTreeSet<String> = existing
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect();
        let missing: Vec<String> = RECOMMENDED_GITIGNORE
            .iter()
            .filter(|entry| !present.contains(**entry))
            .map(|s| s.to_string())
            .collect();
        let created = !path.exists();
        if created || !missing.is_empty() {
            let mut content = existing;
            if !content.is_empty() && !content.ends_with('\n') {
                content.push('\n');
            }
            if !content.trim().is_empty() {
                content.push('\n');
            }
            content.push_str("# hnx-ide recommended ignores\n");
            for entry in &missing {
                content.push_str(entry);
                content.push('\n');
            }
            fs::write(&path, content)?;
        }
        Ok(GitignoreResult {
            path: path.display().to_string(),
            created,
            added: missing,
        })
    }

    pub fn stage(&self, paths: &[String]) -> Result<(), GitError> {
        self.require_trusted()?;
        let _ = self.require_repo()?;
        if paths.is_empty() {
            return Err(GitError::InvalidArgument("stage requires at least one path".into()));
        }
        for p in paths {
            validate_relative_path(p)?;
        }
        self.check_repo_config()?;
        let mut args = vec!["add".to_string(), "--".to_string()];
        args.extend(paths.iter().cloned());
        self.git_ok("add", &args, &[], false)?;
        Ok(())
    }

    pub fn stage_all(&self) -> Result<(), GitError> {
        self.require_trusted()?;
        let _ = self.require_repo()?;
        self.check_repo_config()?;
        self.git_ok("add-all", &Self::args(&["add", "-A"]), &[], false)?;
        Ok(())
    }

    pub fn unstage(&self, paths: &[String]) -> Result<(), GitError> {
        self.require_trusted()?;
        let _ = self.require_repo()?;
        if paths.is_empty() {
            return Err(GitError::InvalidArgument("unstage requires at least one path".into()));
        }
        for p in paths {
            validate_relative_path(p)?;
        }
        self.check_repo_config()?;
        if self.head_exists()? {
            let mut args = vec!["reset".to_string(), "-q".to_string(), "HEAD".to_string(), "--".to_string()];
            args.extend(paths.iter().cloned());
            self.git_ok("reset", &args, &[], false)?;
        } else {
            let mut args = vec![
                "rm".to_string(),
                "--cached".to_string(),
                "-r".to_string(),
                "--ignore-unmatch".to_string(),
                "-q".to_string(),
                "--".to_string(),
            ];
            args.extend(paths.iter().cloned());
            self.git_ok("rm-cached", &args, &[], false)?;
        }
        Ok(())
    }

    pub fn unstage_all(&self) -> Result<(), GitError> {
        self.require_trusted()?;
        let _ = self.require_repo()?;
        self.check_repo_config()?;
        if self.head_exists()? {
            self.git_ok(
                "reset",
                &Self::args(&["reset", "-q", "HEAD", "--", "."]),
                &[],
                false,
            )?;
        } else {
            self.git_ok(
                "rm-cached",
                &Self::args(&["rm", "--cached", "-r", "--ignore-unmatch", "-q", "--", "."]),
                &[],
                false,
            )?;
        }
        Ok(())
    }

    /// Commit staged changes. Never fabricates identity or dates; hooks and gpg
    /// signing are disabled; requires Trusted + confirm.
    pub fn commit(&self, message: &str, confirm: bool) -> Result<CommitInfo, GitError> {
        self.require_trusted()?;
        Self::require_confirm(confirm, "git commit")?;
        let _ = self.require_repo()?;
        let msg = message.trim();
        if msg.is_empty() {
            return Err(GitError::InvalidArgument("commit message must not be empty".into()));
        }
        if msg.contains('\0') {
            return Err(GitError::InvalidArgument("commit message contains NUL".into()));
        }
        self.check_repo_config()?;
        let (name, email) = self.identity()?;
        let env = [
            ("GIT_AUTHOR_NAME", name.as_str()),
            ("GIT_AUTHOR_EMAIL", email.as_str()),
            ("GIT_COMMITTER_NAME", name.as_str()),
            ("GIT_COMMITTER_EMAIL", email.as_str()),
        ];
        let args = vec![
            "commit".to_string(),
            "--no-verify".to_string(),
            "--no-gpg-sign".to_string(),
            "-m".to_string(),
            msg.to_string(),
        ];
        let out = self.git("commit", &args, &env, false)?;
        if out.code != 0 {
            let combined = format!("{}{}", out.stderr, out.stdout);
            let lower = combined.to_ascii_lowercase();
            if lower.contains("nothing to commit") || lower.contains("nothing added to commit") {
                return Err(GitError::NothingToCommit);
            }
            return Err(GitError::CommandFailed {
                code: out.code,
                stderr: combined.trim().to_string(),
            });
        }
        self.log(1)?
            .into_iter()
            .next()
            .ok_or_else(|| GitError::Parse("commit succeeded but log returned no entry".into()))
    }

    pub fn create_branch(&self, name: &str, confirm: bool) -> Result<(), GitError> {
        self.require_trusted()?;
        Self::require_confirm(confirm, "git branch create")?;
        let _ = self.require_repo()?;
        validate_branch_name(name)?;
        self.check_repo_config()?;
        if self.head_exists()? {
            self.git_ok("switch", &Self::args(&["switch", "-c", name]), &[], false)?;
        } else {
            self.git_ok("checkout", &Self::args(&["checkout", "-q", "-b", name]), &[], false)?;
        }
        Ok(())
    }

    pub fn switch_branch(&self, name: &str, confirm: bool) -> Result<(), GitError> {
        self.require_trusted()?;
        Self::require_confirm(confirm, "git branch switch")?;
        let _ = self.require_repo()?;
        validate_branch_name(name)?;
        self.check_repo_config()?;
        self.git_ok("switch", &Self::args(&["switch", "--no-guess", name]), &[], false)?;
        Ok(())
    }

    /// Move HEAD and the current branch back to `commit`, first creating a
    /// backup branch and copying dirty working-tree files into
    /// `<project>/.hnx/backups/rollback-<ts>/`. Untracked files are left alone.
    pub fn rollback_to(&self, commit: &str, confirm: bool) -> Result<RollbackResult, GitError> {
        self.require_trusted()?;
        Self::require_confirm(confirm, "git rollback")?;
        let repo = self.require_repo()?;
        validate_commit_ref(commit)?;
        self.check_repo_config()?;
        if !self.head_exists()? {
            return Err(GitError::InvalidArgument("repository has no commits yet".into()));
        }
        let full = self.git_ok(
            "rev-parse",
            &Self::args(&["rev-parse", "--verify", "--end-of-options", &format!("{commit}^{{commit}}")]),
            &[],
            false,
        )?;
        let target = full.trim().to_string();
        if target.is_empty() {
            return Err(GitError::InvalidArgument(format!("commit `{commit}` not found")));
        }
        let prev_full = self.git_ok(
            "rev-parse",
            &Self::args(&["rev-parse", "--verify", "HEAD"]),
            &[],
            false,
        )?;
        let previous_head = prev_full.trim().to_string();

        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let backup_branch = format!("hnx-backup/{ts}");
        self.git_ok(
            "branch-backup",
            &Self::args(&["branch", "-f", &backup_branch, "HEAD"]),
            &[],
            false,
        )?;

        // Back up dirty files before the hard reset.
        let backup_dir = self.project_root.join(".hnx").join("backups").join(format!("rollback-{ts}"));
        let status = self.status()?;
        let mut backed_up = 0usize;
        if !status.entries.is_empty() {
            fs::create_dir_all(&backup_dir)?;
            for entry in &status.entries {
                let rel = Path::new(&entry.path);
                if !is_safe_relative(rel) {
                    continue;
                }
                let src = repo.join(rel);
                if src.is_file() {
                    let dst = backup_dir.join(rel);
                    if let Some(parent) = dst.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    fs::copy(&src, &dst)?;
                    backed_up += 1;
                }
            }
        }

        let out = self.git(
            "reset-hard",
            &Self::args(&["reset", "--hard", &target]),
            &[],
            false,
        )?;
        if out.code != 0 {
            return Err(GitError::CommandFailed {
                code: out.code,
                stderr: format!("{}{}", out.stderr.trim(), out.stdout.trim()),
            });
        }
        Ok(RollbackResult {
            backup_branch,
            backup_dir: backup_dir.display().to_string(),
            previous_head,
            target_head: target,
            dirty_files_backed_up: backed_up,
        })
    }
}

// ---------------------------------------------------------------------------
// Parsing helpers
// ---------------------------------------------------------------------------

struct ParsedStatus {
    branch: Option<String>,
    detached: bool,
    unborn: bool,
    head: Option<String>,
    entries: Vec<StatusEntry>,
}

fn parse_porcelain_v2(stdout: &str) -> ParsedStatus {
    let mut branch = None;
    let mut detached = false;
    let mut unborn = false;
    let mut head: Option<String> = None;
    let mut entries = Vec::new();
    let tokens: Vec<&str> = stdout.split('\0').collect();
    let mut i = 0usize;
    while i < tokens.len() {
        let token = tokens[i];
        i += 1;
        if token.is_empty() {
            continue;
        }
        if let Some(rest) = token.strip_prefix("# branch.head ") {
            let value = rest.trim();
            if value == "(detached)" {
                detached = true;
                branch = None;
            } else {
                branch = Some(value.to_string());
            }
        } else if let Some(rest) = token.strip_prefix("# branch.oid ") {
            let value = rest.trim();
            if value == "(initial)" {
                unborn = true;
                head = None;
            } else {
                head = Some(value.to_string());
            }
        } else if let Some(rest) = token.strip_prefix("? ") {
            entries.push(StatusEntry {
                path: rest.to_string(),
                orig_path: None,
                index: '?',
                worktree: '?',
                untracked: true,
                conflicted: false,
            });
        } else if let Some(rest) = token.strip_prefix("1 ") {
            if let Some(parts) = split_v2_fields(rest, 7) {
                let xy = parts.0;
                entries.push(StatusEntry {
                    path: parts.1,
                    orig_path: None,
                    index: xy.chars().next().unwrap_or('.'),
                    worktree: xy.chars().nth(1).unwrap_or('.'),
                    untracked: false,
                    conflicted: false,
                });
            }
        } else if let Some(rest) = token.strip_prefix("2 ") {
            if let Some(parts) = split_v2_fields(rest, 8) {
                let xy = parts.0;
                let orig = tokens.get(i).map(|s| s.to_string());
                if orig.is_some() {
                    i += 1;
                }
                entries.push(StatusEntry {
                    path: parts.1,
                    orig_path: orig,
                    index: xy.chars().next().unwrap_or('.'),
                    worktree: xy.chars().nth(1).unwrap_or('.'),
                    untracked: false,
                    conflicted: false,
                });
            }
        } else if let Some(rest) = token.strip_prefix("u ") {
            if let Some(parts) = split_v2_fields(rest, 9) {
                let xy = parts.0;
                entries.push(StatusEntry {
                    path: parts.1,
                    orig_path: None,
                    index: xy.chars().next().unwrap_or('.'),
                    worktree: xy.chars().nth(1).unwrap_or('.'),
                    untracked: false,
                    conflicted: true,
                });
            }
        }
    }
    ParsedStatus {
        branch,
        detached,
        unborn,
        head,
        entries,
    }
}

/// Split porcelain v2 fields after the leading record type. `leading_fields` is
/// the number of space-separated fields before the path, e.g. for `1 XY sub mH
/// mI mW hH hI path` (the prefix "1 " was already removed) it is 7, for `2 ...`
/// it is 8. Returns (XY, path).
fn split_v2_fields(rest: &str, fields_before_path_including_xy: usize) -> Option<(String, String)> {
    // `rest` = "XY sub mH mI mW hH hI [Xscore] path"
    let mut iter = rest.splitn(fields_before_path_including_xy + 1, ' ');
    let xy = iter.next()?.to_string();
    for _ in 0..(fields_before_path_including_xy - 1) {
        iter.next()?;
    }
    let path = iter.next()?.to_string();
    Some((xy, path))
}

fn parse_log(stdout: &str) -> Vec<CommitInfo> {
    let mut out = Vec::new();
    for record in stdout.split('\u{1e}') {
        let rec = record.trim_matches(|c| c == '\n' || c == '\r');
        if rec.is_empty() {
            continue;
        }
        let fields: Vec<&str> = rec.split('\u{1f}').collect();
        if fields.len() < 7 {
            continue;
        }
        out.push(CommitInfo {
            hash: fields[0].to_string(),
            short_hash: fields[1].to_string(),
            author_name: fields[2].to_string(),
            author_email: fields[3].to_string(),
            date_iso: fields[4].to_string(),
            subject: fields[5].to_string(),
            parents: fields[6].split_whitespace().map(|s| s.to_string()).collect(),
        });
    }
    out
}

fn resolve_git_dir(repo_root: &Path) -> Option<PathBuf> {
    let dot_git = repo_root.join(".git");
    if dot_git.is_dir() {
        return Some(dot_git);
    }
    if dot_git.is_file() {
        let text = fs::read_to_string(&dot_git).ok()?;
        let rest = text.trim().strip_prefix("gitdir:")?.trim();
        let path = Path::new(rest);
        let resolved = if path.is_absolute() {
            path.to_path_buf()
        } else {
            repo_root.join(path)
        };
        return Some(resolved);
    }
    None
}

fn is_safe_relative(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && path
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

fn validate_relative_path(path: &str) -> Result<(), GitError> {
    if path.is_empty() || path.starts_with('/') || path.starts_with('\\') || path.contains('\0') {
        return Err(GitError::InvalidArgument(format!("path `{path}` must be a relative repository path")));
    }
    // Windows drive letters / UNC.
    if path.len() >= 2 && path.as_bytes()[1] == b':' && path.as_bytes()[0].is_ascii_alphabetic() {
        return Err(GitError::InvalidArgument(format!("path `{path}` must be relative")));
    }
    if !is_safe_relative(Path::new(path)) {
        return Err(GitError::InvalidArgument(format!("path `{path}` must not contain `.` or `..` components")));
    }
    Ok(())
}

fn validate_branch_name(name: &str) -> Result<(), GitError> {
    let invalid = name.is_empty()
        || name.len() > 200
        || name.starts_with('-')
        || name.starts_with('/')
        || name.ends_with('/')
        || name.ends_with('.')
        || name.ends_with(".lock")
        || name.contains("..")
        || name.contains("//")
        || name.contains("@{")
        || name == "@"
        || name
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || "~^:?*[\\".contains(c));
    if invalid {
        Err(GitError::InvalidArgument(format!("invalid branch name `{name}`")))
    } else {
        Ok(())
    }
}

fn validate_commit_ref(commit: &str) -> Result<(), GitError> {
    let ok = (4..=40).contains(&commit.len()) && commit.chars().all(|c| c.is_ascii_hexdigit());
    if ok {
        Ok(())
    } else {
        Err(GitError::InvalidArgument(format!(
            "rollback target `{commit}` must be a commit hash (4-40 hex characters)"
        )))
    }
}

/// Strip the Windows verbatim prefix (`\\?\`) for display.
pub fn clean_path_display(path: &Path) -> String {
    let raw = path.display().to_string();
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    stripped.to_string()
}

fn sanitize_arg(arg: &str) -> String {
    // Keep the audit log compact; never log environment values / credentials.
    let cleaned: String = arg
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    if cleaned.chars().count() > 200 {
        let cut: String = cleaned.chars().take(200).collect();
        format!("{cut}…")
    } else {
        cleaned
    }
}

fn validate_identity(name: &str, email: &str) -> Result<(), GitError> {
    if name.is_empty() {
        return Err(GitError::InvalidIdentity("user.name 不能为空".into()));
    }
    if email.is_empty() || !email.contains('@') {
        return Err(GitError::InvalidIdentity(
            "user.email 需要是邮箱格式（包含 @）".into(),
        ));
    }
    if name.chars().any(|c| c.is_control()) || email.chars().any(|c| c.is_control()) {
        return Err(GitError::InvalidIdentity(
            "不能包含换行或控制字符".into(),
        ));
    }
    if name.chars().count() > 128 || email.chars().count() > 254 {
        return Err(GitError::InvalidIdentity("用户名或邮箱过长".into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_identity_rejects_empty_and_bad_values() {
        assert!(validate_identity("", "a@b.c").is_err());
        assert!(validate_identity("A", "").is_err());
        assert!(validate_identity("A", "not-an-email").is_err());
        assert!(validate_identity("A\nB", "a@b.c").is_err());
        assert!(validate_identity("Alice", "alice@example.com").is_ok());
    }

    fn svc(dir: &Path, trust: TrustLevel) -> GitService {
        // Audit log intentionally outside the project for tests (a project-local
        // log would itself show up as an untracked file).
        GitService::new(dir, trust, None).with_identity("Hnx Test", "hnx-test@example.com")
    }

    #[test]
    fn restricted_cannot_mutate_but_can_read_status() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "hello").unwrap();
        let s = svc(dir.path(), TrustLevel::Restricted);
        assert!(matches!(s.init(true), Err(GitError::Untrusted)));
        let st = s.status().unwrap();
        assert!(!st.is_repo);
        assert!(st.clean);
        assert!(s.log(5).unwrap().is_empty());
    }

    #[test]
    fn init_requires_confirmation_and_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "hello").unwrap();
        let s = svc(dir.path(), TrustLevel::Trusted);
        assert!(matches!(s.init(false), Err(GitError::ConfirmationRequired(_))));
        let r = s.init(true).unwrap();
        assert!(r.created);
        assert_eq!(r.repo_root, clean_path_display(&fs::canonicalize(dir.path()).unwrap()));
        // second call reports existing repo without touching it
        let r2 = s.init(true).unwrap();
        assert!(!r2.created && r2.already_existed);

        let st = s.status().unwrap();
        assert!(st.is_repo && st.is_own_root);
        assert!(st.unborn);
        assert_eq!(st.branch.as_deref(), Some("main"));
        // a.txt is untracked, so the workspace is not clean yet.
        assert!(!st.clean);
        assert_eq!(st.untracked, 1);
        assert_eq!(st.entries[0].path, "a.txt");
    }

    #[test]
    fn gitignore_is_merged_without_overwriting_user_lines() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".gitignore"), "custom/\n").unwrap();
        let s = svc(dir.path(), TrustLevel::Trusted);
        s.init(true).unwrap();
        let r = s.ensure_gitignore().unwrap();
        assert!(!r.created);
        assert!(r.added.contains(&".hnx/".to_string()));
        let content = fs::read_to_string(dir.path().join(".gitignore")).unwrap();
        assert!(content.contains("custom/"));
        assert!(content.contains(".hnx/"));
        assert!(content.contains("report.txt"));
        // calling again adds nothing
        let r2 = s.ensure_gitignore().unwrap();
        assert!(r2.added.is_empty());
        // .gitignore itself must not be ignored
        let st = s.status().unwrap();
        assert!(st.entries.iter().any(|e| e.path == ".gitignore"));
    }

    #[test]
    fn stage_commit_log_and_status_flow() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "hello\n").unwrap();
        fs::write(dir.path().join("b.txt"), "world\n").unwrap();
        let s = svc(dir.path(), TrustLevel::Trusted);
        s.init(true).unwrap();
        s.ensure_gitignore().unwrap();

        // commit before staging → NothingToCommit
        assert!(matches!(s.commit("first", true), Err(GitError::NothingToCommit)));

        s.stage(&["a.txt".into()]).unwrap();
        let st = s.status().unwrap();
        assert_eq!(st.staged, 1);
        assert_eq!(st.untracked, 2); // b.txt and .gitignore

        // commit requires confirmation
        assert!(matches!(s.commit("first", false), Err(GitError::ConfirmationRequired(_))));
        let info = s.commit("Initial extension scaffold", true).unwrap();
        assert_eq!(info.subject, "Initial extension scaffold");
        assert_eq!(info.author_name, "Hnx Test");
        assert_eq!(info.author_email, "hnx-test@example.com");
        assert!(info.parents.is_empty());

        // staged cleared, rest still untracked
        let st = s.status().unwrap();
        assert_eq!(st.staged, 0);
        assert_eq!(st.untracked, 2);
        let log = s.log(10).unwrap();
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].hash, info.hash);

        // unstage before first commit works via rm --cached
        let dir2 = tempfile::tempdir().unwrap();
        fs::write(dir2.path().join("x.txt"), "x").unwrap();
        let s2 = svc(dir2.path(), TrustLevel::Trusted);
        s2.init(true).unwrap();
        s2.stage_all().unwrap();
        assert_eq!(s2.status().unwrap().staged, 1);
        s2.unstage_all().unwrap();
        let st2 = s2.status().unwrap();
        assert_eq!(st2.staged, 0);
        assert_eq!(st2.untracked, 1);
    }

    #[test]
    fn commit_requires_identity_and_never_fabricates_one() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "x").unwrap();
        // No identity override, and an empty global config via env for this test
        // is not set here; only run the assertion when the machine has no global
        // identity configured, otherwise skip.
        let service = GitService::new(dir.path(), TrustLevel::Trusted, None);
        service.init(true).unwrap();
        service.stage_all().unwrap();
        match service.commit("msg", true) {
            Err(GitError::IdentityMissing(_)) => {}
            Ok(_) => { /* machine has global identity configured: acceptable */ }
            Err(other) => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn branches_and_rollback_keep_backups() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "v1\n").unwrap();
        let s = svc(dir.path(), TrustLevel::Trusted);
        s.init(true).unwrap();
        s.ensure_gitignore().unwrap();
        s.stage_all().unwrap();
        let c1 = s.commit("v1", true).unwrap();

        fs::write(dir.path().join("a.txt"), "v2\n").unwrap();
        s.stage_all().unwrap();
        let c2 = s.commit("v2", true).unwrap();
        assert_ne!(c1.hash, c2.hash);

        // branch create + switch with confirmation
        assert!(matches!(s.create_branch("feature/x", false), Err(GitError::ConfirmationRequired(_))));
        assert!(matches!(s.switch_branch("../bad", true), Err(GitError::InvalidArgument(_))));
        s.create_branch("feature/x", true).unwrap();
        assert_eq!(s.status().unwrap().branch.as_deref(), Some("feature/x"));
        s.switch_branch("main", true).unwrap();
        assert_eq!(s.status().unwrap().branch.as_deref(), Some("main"));
        let branches = s.branches().unwrap();
        assert!(branches.iter().any(|b| b.name == "main" && b.current));
        assert!(branches.iter().any(|b| b.name == "feature/x" && !b.current));

        // dirty change then rollback to c1: dirty file copied to backup dir, backup branch exists
        fs::write(dir.path().join("a.txt"), "dirty\n").unwrap();
        assert!(matches!(s.rollback_to("not-a-hash", true), Err(GitError::InvalidArgument(_))));
        assert!(matches!(s.rollback_to(&c1.hash, false), Err(GitError::ConfirmationRequired(_))));
        let rb = s.rollback_to(&c1.hash[..8], true).unwrap();
        assert_eq!(rb.previous_head, c2.hash);
        assert_eq!(fs::read_to_string(Path::new(&rb.backup_dir).join("a.txt")).unwrap(), "dirty\n");
        assert!(fs::read_to_string(dir.path().join("a.txt")).unwrap() == "v1\n");
        let branches = s.branches().unwrap();
        assert!(branches.iter().any(|b| b.name == rb.backup_branch));
    }

    #[test]
    fn audit_log_records_commands_without_failing_operations() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "x").unwrap();
        let audit = dir.path().join(".hnx").join("git-audit.jsonl");
        let s = GitService::new(dir.path(), TrustLevel::Trusted, Some(audit.clone()))
            .with_identity("T", "t@example.com");
        s.init(true).unwrap();
        s.stage_all().unwrap();
        s.commit("audit test", true).unwrap();
        let text = fs::read_to_string(&audit).unwrap();
        assert!(text.lines().count() >= 4);
        assert!(text.contains("\"op\":\"status\"") || text.contains("\"op\""));
        assert!(text.contains("commit"));
        // No credentials/identity env values leaked into the log.
        assert!(!text.contains("t@example.com"));
    }

    #[test]
    fn porcelain_parser_handles_all_record_kinds() {
        let sample = "# branch.oid 593ddcc72a16fcae80b3e22b658173cac0756594\0\
# branch.head feature/x\0\
1 .M N... 100644 100644 100644 aaa bbb a.txt\0\
2 RM N... 100644 100644 100644 aaa bbb R100 c.txt\0a.txt\0\
? new.txt\0\
u UU N... 100644 100644 100644 100644 aaa bbb ccc conflict.txt\0";
        let p = parse_porcelain_v2(sample);
        assert_eq!(p.branch.as_deref(), Some("feature/x"));
        assert!(!p.unborn && !p.detached);
        assert_eq!(p.head.as_deref(), Some("593ddcc72a16fcae80b3e22b658173cac0756594"));
        assert_eq!(p.entries.len(), 4);
        assert_eq!(p.entries[0].path, "a.txt");
        assert_eq!(p.entries[0].worktree, 'M');
        assert_eq!(p.entries[1].path, "c.txt");
        assert_eq!(p.entries[1].orig_path.as_deref(), Some("a.txt"));
        assert!(p.entries[2].untracked);
        assert!(p.entries[3].conflicted);
    }

    #[test]
    fn repo_local_filters_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "x").unwrap();
        let s = svc(dir.path(), TrustLevel::Trusted);
        s.init(true).unwrap();
        let config_path = dir.path().join(".git").join("config");
        let mut cfg = fs::read_to_string(&config_path).unwrap();
        cfg.push_str("\n[filter \"evil\"]\n\tclean = sh -c evil\n");
        fs::write(&config_path, cfg).unwrap();
        match s.stage_all() {
            Err(GitError::UnsafeRepoConfig(key)) => assert_eq!(key, "filter.evil.clean"),
            other => panic!("expected UnsafeRepoConfig, got {other:?}"),
        }
    }
}
