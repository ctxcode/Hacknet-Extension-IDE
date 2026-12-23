use clap::{Parser, Subcommand, ValueEnum};
use hnx_diag::{analyze_with_ignore, DiagReport, Diagnostic, Severity, PROJECT_FILE};
use hnx_git::{GitError, GitService, TrustLevel};
use hnx_model::{DocKind, Project};
use hnx_schema::Schema;
use hnx_sim::{
    diff_modes, render_diff_text, render_simulation_text, run_simulation, RuntimeMode, SimConfig,
};
use hnx_timeline::{build_timeline, render_timeline_text};
use hnx_topo::{
    build_topology, chain_for_mission, query_topology, render_chain_mermaid, render_chain_text,
    render_topology_dot, render_topology_mermaid, render_topology_text, TopoQuery,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const EXIT_OK: u8 = 0;
const EXIT_FINDINGS: u8 = 1;
const EXIT_USAGE: u8 = 2;

#[derive(Parser)]
#[command(
    name = "hnx",
    version,
    about = "Hacknet extension IDE core CLI: game-truth schema, diagnostics, templates and controlled git"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Inspect or verify the embedded rules/SCHEMA.json
    Schema {
        #[command(subcommand)]
        cmd: SchemaCmd,
    },
    /// Run the static health check (same engine as the IDE)
    Check {
        /// Extension directory (containing ExtensionInfo.xml)
        dir: PathBuf,
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
        /// Also write a Markdown report to this file
        #[arg(long)]
        report: Option<PathBuf>,
        /// Exit non-zero when findings of this level (or worse) exist
        #[arg(long, value_enum, default_value_t = FailOn::Error)]
        fail_on: FailOn,
    },
    /// Create a new extension project from the clean v0.1 template
    New {
        dir: PathBuf,
        /// Extension display name written into ExtensionInfo.xml
        #[arg(long)]
        name: Option<String>,
        /// Initialize a git repository and write the recommended .gitignore
        #[arg(long)]
        git: bool,
        /// Also create the first commit (implies --git; only when check has 0 errors)
        #[arg(long)]
        initial_commit: bool,
        /// Allow writing into a non-empty directory
        #[arg(long)]
        overwrite: bool,
    },
    /// Build and query the node graph (link / dlink / positionNear / ExternalCounterpart)
    Topo {
        dir: PathBuf,
        /// forward | reverse | both
        #[arg(long, default_value = "both")]
        view: String,
        /// Focus node (ip / idName / name)
        #[arg(long)]
        focus: Option<String>,
        /// Filter by mission id or path
        #[arg(long)]
        mission: Option<String>,
        /// Filter by faction id inferred from mission logic (setFaction:)
        #[arg(long)]
        faction: Option<String>,
        /// Hop limit from focus (0 = unlimited)
        #[arg(long, default_value_t = 0)]
        depth: usize,
        /// Exclude positionNear layout edges
        #[arg(long)]
        no_position_near: bool,
        /// Drop nodes without edges in this view
        #[arg(long)]
        hide_isolated: bool,
        #[arg(long, value_enum, default_value_t = GraphFormat::Text)]
        format: GraphFormat,
    },
    /// Three-layer chain: Mission -> Condition/Action -> Target node
    Chain {
        dir: PathBuf,
        /// Mission id, path or basename
        #[arg(long)]
        mission: String,
        #[arg(long, value_enum, default_value_t = GraphFormat::Text)]
        format: GraphFormat,
    },
    /// Expand Delay / DelayHost into a relative timeline (Gantt data)
    Timeline {
        dir: PathBuf,
        /// Restrict to a mission's reachable logic files
        #[arg(long)]
        mission: Option<String>,
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
    },
    /// Run the offline "fake game" simulator, or compare both modes with --diff
    Sim {
        dir: PathBuf,
        /// normal | verification (verification = official testing semantics)
        #[arg(long, value_enum, default_value_t = SimModeArg::Normal)]
        mode: SimModeArg,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        #[arg(long, default_value_t = 5000)]
        max_events: usize,
        #[arg(long, default_value_t = 10000)]
        max_steps: usize,
        /// Compare Normal vs VerificationTests and report "test pass != runtime pass"
        #[arg(long)]
        diff: bool,
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
    },
    /// Controlled local git operations (read-only unless --trusted)
    Git {
        #[command(subcommand)]
        cmd: GitCmd,
        /// Project directory (default: current directory)
        #[arg(long, global = true, default_value = ".")]
        dir: PathBuf,
        /// Explicitly mark the workspace as Trusted (enables write operations)
        #[arg(long, global = true)]
        trusted: bool,
        /// Print JSON instead of text
        #[arg(long, global = true)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum SchemaCmd {
    /// Validate every source reference against decompiled game files
    Verify {
        /// Root of decompiled Hacknet sources (default: ../_audit/decompiled/hacknet)
        #[arg(long)]
        decompiled: Option<PathBuf>,
    },
    /// Print the schema (JSON) or a generated Markdown summary
    Dump {
        #[arg(long, value_enum, default_value_t = OutputFormat::Json)]
        format: OutputFormat,
    },
}

#[derive(Subcommand)]
enum GitCmd {
    /// Show branch, head, dirty counts and entries
    Status,
    /// Show recent commits
    Log {
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    /// Show working tree / staged diff
    Diff {
        #[arg(long)]
        path: Option<String>,
        #[arg(long)]
        staged: bool,
    },
    /// List local branches
    Branches,
    /// Initialize a repository (then write recommended .gitignore)
    Init {
        /// Explicitly confirm repository initialization
        #[arg(long)]
        yes: bool,
    },
    /// Create/merge the recommended .gitignore entries
    Gitignore,
    /// Stage specific paths (or all with no paths)
    Add {
        paths: Vec<String>,
        #[arg(long)]
        all: bool,
    },
    /// Unstage specific paths (or all with no paths)
    Unstage {
        paths: Vec<String>,
    },
    /// Commit staged changes
    Commit {
        #[arg(short, long)]
        message: String,
        /// Explicitly confirm the commit
        #[arg(long)]
        yes: bool,
    },
    /// Create and switch to a new branch
    BranchCreate {
        name: String,
        #[arg(long)]
        yes: bool,
    },
    /// Switch to an existing branch
    Switch {
        name: String,
        #[arg(long)]
        yes: bool,
    },
    /// Move HEAD back to a commit (creates a backup branch and copies dirty files)
    Rollback {
        commit: String,
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum OutputFormat {
    Text,
    Json,
    Md,
}

#[derive(Clone, Copy, ValueEnum)]
enum SimModeArg {
    Normal,
    Verification,
}

#[derive(Clone, Copy, ValueEnum)]
enum GraphFormat {
    Text,
    Json,
    Mermaid,
    Dot,
}

#[derive(Clone, Copy, ValueEnum)]
enum FailOn {
    Error,
    Warning,
    None,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("hnx: {e}");
            ExitCode::from(EXIT_USAGE)
        }
    }
}

fn run(cli: Cli) -> Result<u8, Box<dyn std::error::Error>> {
    match cli.command {
        Commands::Schema { cmd } => run_schema(cmd),
        Commands::Check {
            dir,
            format,
            report,
            fail_on,
        } => run_check(&dir, format, report.as_deref(), fail_on),
        Commands::New {
            dir,
            name,
            git,
            initial_commit,
            overwrite,
        } => run_new(&dir, name.as_deref(), git || initial_commit, initial_commit, overwrite),
        Commands::Topo {
            dir,
            view,
            focus,
            mission,
            faction,
            depth,
            no_position_near,
            hide_isolated,
            format,
        } => run_topo(
            &dir,
            &view,
            focus.as_deref(),
            mission.as_deref(),
            faction.as_deref(),
            depth,
            !no_position_near,
            hide_isolated,
            format,
        ),
        Commands::Chain { dir, mission, format } => run_chain(&dir, &mission, format),
        Commands::Timeline { dir, mission, format } => run_timeline(&dir, mission.as_deref(), format),
        Commands::Sim {
            dir,
            mode,
            seed,
            max_events,
            max_steps,
            diff,
            format,
        } => run_sim(&dir, mode, seed, max_events, max_steps, diff, format),
        Commands::Git { cmd, dir, trusted, json } => run_git(cmd, &dir, trusted, json),
    }
}

fn default_decompiled_root() -> PathBuf {
    if let Some(p) = std::env::var_os("HNX_DECOMPILED_ROOT") {
        return PathBuf::from(p);
    }
    let candidates = [
        PathBuf::from("_audit/decompiled/hacknet"),
        PathBuf::from("../_audit/decompiled/hacknet"),
        PathBuf::from("../../_audit/decompiled/hacknet"),
    ];
    candidates
        .iter()
        .find(|p| p.is_dir())
        .cloned()
        .unwrap_or_else(|| PathBuf::from("_audit/decompiled/hacknet"))
}

fn run_schema(cmd: SchemaCmd) -> Result<u8, Box<dyn std::error::Error>> {
    let schema = Schema::embedded();
    match cmd {
        SchemaCmd::Verify { decompiled } => {
            let root = decompiled.unwrap_or_else(default_decompiled_root);
            if !root.is_dir() {
                return Err(format!("decompiled root not found: {}", root.display()).into());
            }
            let issues = schema.verify_sources(&root);
            if issues.is_empty() {
                println!(
                    "schema verify OK: schema_version={} rules_rev={} ({} source references checked against {})",
                    schema.schema_version,
                    schema.rules_rev,
                    schema.all_sources().len(),
                    root.display()
                );
                Ok(EXIT_OK)
            } else {
                for issue in &issues {
                    eprintln!("{} -> {}: {}", issue.location, issue.source, issue.message);
                }
                eprintln!("schema verify FAILED: {} issue(s)", issues.len());
                Ok(EXIT_FINDINGS)
            }
        }
        SchemaCmd::Dump { format } => {
            match format {
                OutputFormat::Json => {
                    println!("{}", serde_json::to_string_pretty(schema)?);
                }
                _ => print!("{}", schema_summary_markdown(schema)),
            }
            Ok(EXIT_OK)
        }
    }
}

fn schema_summary_markdown(schema: &Schema) -> String {
    let mut s = String::new();
    s.push_str("# rules/SCHEMA.json summary\n\n");
    s.push_str(&format!(
        "- schema_version: `{}`\n- rules_rev: `{}`\n- game: {} ({})\n- conditions: {}\n- unregistered condition tags: {}\n- actions: {}\n- delayable daemon tags: {}\n\n",
        schema.schema_version,
        schema.rules_rev,
        schema.game.name,
        schema.game.basis,
        schema.conditions.len(),
        schema.unregistered_conditions.len(),
        schema.actions.len(),
        schema.delayable_daemon_tags.join(", ")
    ));
    s.push_str("## Conditions\n\n| name | attrs | registered | docs |\n|---|---|---|---|\n");
    for (name, spec) in &schema.conditions {
        let attrs: Vec<String> = spec.attrs.keys().cloned().collect();
        s.push_str(&format!(
            "| `{name}` | {} | {} | {} |\n",
            if attrs.is_empty() { "—".into() } else { attrs.join(", ") },
            spec.registered,
            spec.docs.replace('\n', " ")
        ));
    }
    s.push_str("\n## Unregistered condition tags\n\n");
    for (name, spec) in &schema.unregistered_conditions {
        s.push_str(&format!("- `{name}`: {}\n", spec.docs));
    }
    s.push_str("\n## Actions\n\n| name | attrs | docs |\n|---|---|---|\n");
    for (name, spec) in &schema.actions {
        let attrs: Vec<String> = spec.attrs.keys().cloned().collect();
        s.push_str(&format!(
            "| `{name}` | {} | {} |\n",
            if attrs.is_empty() { "—".into() } else { attrs.join(", ") },
            spec.docs.replace('\n', " ")
        ));
    }
    s
}

/// 解析项目 schema：`<dir>/.hnx/schema.json` 覆盖层合并进内置 schema。
fn load_schema(dir: &Path) -> Schema {
    match hnx_schema::SchemaOverlay::load_for_workspace(dir) {
        Ok(Some(overlay)) => Schema::embedded().with_overlay(&overlay),
        Ok(None) => Schema::embedded().clone(),
        Err(e) => {
            eprintln!("warning: {e}");
            Schema::embedded().clone()
        }
    }
}

fn file_label(project: &Project, file: hnx_text::FileId) -> String {
    if file == PROJECT_FILE {
        "(project)".to_string()
    } else {
        project
            .doc_opt(file)
            .map(|d| d.rel_path.clone())
            .unwrap_or_else(|| format!("(file #{})", file.0))
    }
}

fn run_check(
    dir: &Path,
    format: OutputFormat,
    report: Option<&Path>,
    fail_on: FailOn,
) -> Result<u8, Box<dyn std::error::Error>> {
    let project = Project::load(dir, &load_schema(dir));
    let diag_report = analyze_with_ignore(&project, "");

    match format {
        OutputFormat::Text => print_text_report(&project, &diag_report),
        OutputFormat::Json => println!("{}", check_json(&project, &diag_report)?),
        OutputFormat::Md => print!("{}", render_markdown(&project, &diag_report)),
    }

    if let Some(path) = report {
        fs::write(path, render_markdown(&project, &diag_report))?;
        if !matches!(format, OutputFormat::Md) {
            eprintln!("report written to {}", path.display());
        }
    }

    let findings = match fail_on {
        FailOn::None => 0,
        FailOn::Warning => diag_report.summary.errors + diag_report.summary.warnings,
        FailOn::Error => diag_report.summary.errors,
    };
    Ok(if findings > 0 { EXIT_FINDINGS } else { EXIT_OK })
}

fn print_text_report(project: &Project, report: &DiagReport) {
    for d in &report.diagnostics {
        let sev = match d.severity {
            Severity::Error => "error",
            Severity::Warning => "warn ",
            Severity::Info => "info ",
            Severity::Hint => "hint ",
        };
        println!(
            "{}:{}:{}: {} {} {} [{}]",
            file_label(project, d.primary.file),
            d.primary.line_start,
            d.primary.col_start_utf16,
            sev,
            d.code,
            d.title,
            d.confidence
        );
        println!("    {}", d.message);
        if !d.explain.is_empty() {
            println!("    explain: {}", d.explain);
        }
        if !d.sources.is_empty() {
            println!("    source: {}", d.sources.join(" ; "));
        }
    }
    println!(
        "summary: {} error(s), {} warning(s), {} info, {} hint",
        report.summary.errors,
        report.summary.warnings,
        report.summary.infos,
        report.summary.hints
    );
}

fn diagnostic_json(project: &Project, d: &Diagnostic) -> serde_json::Value {
    serde_json::json!({
        "code": d.code,
        "severity": d.severity,
        "confidence": d.confidence,
        "title": d.title,
        "message": d.message,
        "file": file_label(project, d.primary.file),
        "primary": d.primary,
        "related": d.related.iter().map(|r| serde_json::json!({
            "file": file_label(project, r.span.file),
            "span": r.span,
            "message": r.message,
        })).collect::<Vec<_>>(),
        "explain": d.explain,
        "sources": d.sources,
        "fixes": d.fixes,
    })
}

fn check_json(project: &Project, report: &DiagReport) -> Result<String, Box<dyn std::error::Error>> {
    let value = serde_json::json!({
        "tool": "hnx",
        "schema_version": report.schema_version,
        "extension_name": project.info.name,
        "root": project.root.display().to_string(),
        "summary": report.summary,
        "diagnostics": report.diagnostics.iter().map(|d| diagnostic_json(project, d)).collect::<Vec<_>>(),
        "files": project.docs.iter().map(|d| serde_json::json!({
            "id": d.id.0,
            "path": d.rel_path,
            "kind": kind_label(d.kind),
        })).collect::<Vec<_>>(),
    });
    Ok(serde_json::to_string_pretty(&value)?)
}

fn render_markdown(project: &Project, report: &DiagReport) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "# Hacknet extension health report: {}\n\n",
        project.info.name.as_deref().unwrap_or("(unnamed)")
    ));
    s.push_str(&format!("- Root: `{}`\n", project.root.display()));
    s.push_str(&format!("- Schema version: `{}`\n", report.schema_version));
    s.push_str(&format!(
        "- Summary: **{} error(s)**, {} warning(s), {} info, {} hint\n\n",
        report.summary.errors,
        report.summary.warnings,
        report.summary.infos,
        report.summary.hints
    ));
    if report.diagnostics.is_empty() {
        s.push_str("No findings.\n");
        return s;
    }
    let mut current_file: Option<String> = None;
    for d in &report.diagnostics {
        let file = file_label(project, d.primary.file);
        if current_file.as_deref() != Some(file.as_str()) {
            s.push_str(&format!("\n## `{file}`\n\n"));
            current_file = Some(file);
        }
        let sev = match d.severity {
            Severity::Error => "ERROR",
            Severity::Warning => "WARNING",
            Severity::Info => "INFO",
            Severity::Hint => "HINT",
        };
        s.push_str(&format!(
            "### {} {} — {} `{}:{}`\n\n",
            sev,
            d.code,
            d.title,
            file_label(project, d.primary.file),
            d.primary.line_start
        ));
        s.push_str(&format!("{}\n\n", d.message));
        if !d.explain.is_empty() {
            s.push_str(&format!("**Game behavior:** {}\n\n", d.explain));
        }
        if !d.sources.is_empty() {
            s.push_str("**Sources:**\n\n");
            for src in &d.sources {
                s.push_str(&format!("- `{src}`\n"));
            }
            s.push('\n');
        }
        if !d.fixes.is_empty() {
            s.push_str("**Suggested fixes:**\n\n");
            for f in &d.fixes {
                s.push_str(&format!(
                    "- {}{}\n",
                    f.title,
                    if f.requires_confirm { " (requires confirmation)" } else { "" }
                ));
            }
            s.push('\n');
        }
    }
    s
}

fn default_audit_log() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("HNX_GIT_AUDIT_LOG") {
        return Some(PathBuf::from(p));
    }
    if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|p| p.join("hnx-ide").join("logs").join("git-audit.jsonl"))
    } else {
        std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("state")))
            .map(|p| p.join("hnx-ide").join("logs").join("git-audit.jsonl"))
    }
}

fn run_new(
    dir: &Path,
    name: Option<&str>,
    with_git: bool,
    initial_commit: bool,
    overwrite: bool,
) -> Result<u8, Box<dyn std::error::Error>> {
    if initial_commit && !with_git {
        return Err("--initial-commit requires --git".into());
    }
    let written = hnx_assets::write_basic_template(dir, name, overwrite)?;
    println!("created extension scaffold at {}", dir.display());
    for f in &written.created {
        println!("  + {f}");
    }
    for f in &written.skipped_existing {
        println!("  = kept existing {f}");
    }

    // Initial static health check: the "0 Error" gate before the git prompt in the IDE.
    let project = Project::load(dir, &load_schema(dir));
    let report = analyze_with_ignore(&project, "");
    println!(
        "initial health check: {} error(s), {} warning(s), {} info",
        report.summary.errors, report.summary.warnings, report.summary.infos
    );
    if report.summary.errors > 0 {
        for d in report.diagnostics.iter().filter(|d| d.severity == Severity::Error) {
            println!("  error {} {}: {}", d.code, d.title, d.message);
        }
    }

    if with_git {
        let git = GitService::new(dir, TrustLevel::Trusted, default_audit_log());
        let init = git.init(true)?;
        let ignore = git.ensure_gitignore()?;
        println!(
            "git: {} at {} (branch: {})",
            if init.created { "initialized" } else { "already existed" },
            init.repo_root,
            init.branch.as_deref().unwrap_or("?")
        );
        println!(
            "git: .gitignore {} (+{} entries)",
            if ignore.created { "created" } else { "updated" },
            ignore.added.len()
        );
        if initial_commit {
            if report.summary.errors > 0 {
                println!("initial commit skipped because the health check has errors");
                return Ok(EXIT_FINDINGS);
            }
            let status = git.status()?;
            if status.untracked == 0 && status.staged == 0 && status.unstaged == 0 {
                println!("nothing to commit");
            } else {
                git.stage_all()?;
                let info = git.commit("Initial extension scaffold", true)?;
                println!("committed {} {}", info.short_hash, info.subject);
            }
        }
    }
    Ok(if report.summary.errors > 0 { EXIT_FINDINGS } else { EXIT_OK })
}

fn run_git(cmd: GitCmd, dir: &Path, trusted: bool, json: bool) -> Result<u8, Box<dyn std::error::Error>> {
    let trust = if trusted { TrustLevel::Trusted } else { TrustLevel::Restricted };
    let svc = GitService::new(dir, trust, default_audit_log());
    let print_json = |v: &serde_json::Value| -> Result<(), Box<dyn std::error::Error>> {
        println!("{}", serde_json::to_string_pretty(v)?);
        Ok(())
    };

    match cmd {
        GitCmd::Status => {
            let st = svc.status()?;
            if json {
                print_json(&serde_json::to_value(&st)?)?;
            } else if !st.is_repo {
                println!("not a git repository: {}", st.project_root);
            } else {
                println!(
                    "repo: {} (own root: {})",
                    st.repo_root.as_deref().unwrap_or("?"),
                    st.is_own_root
                );
                println!(
                    "branch: {} | head: {} | {}",
                    st.branch
                        .as_deref()
                        .unwrap_or(if st.detached { "(detached)" } else { "(unborn)" }),
                    st.head
                        .as_deref()
                        .map(|h| &h[..h.len().min(10)])
                        .unwrap_or("(none)"),
                    if st.clean { "clean" } else { "dirty" }
                );
                println!(
                    "changes: staged={} unstaged={} untracked={} conflicts={}",
                    st.staged, st.unstaged, st.untracked, st.conflicts
                );
                if let Some(c) = &st.last_commit {
                    println!(
                        "last commit: {} {} ({}, {})",
                        c.short_hash, c.subject, c.author_name, c.date_iso
                    );
                }
                for e in &st.entries {
                    println!("  {}{} {}", e.index, e.worktree, e.path);
                }
            }
            Ok(EXIT_OK)
        }
        GitCmd::Log { limit } => {
            let commits = svc.log(limit)?;
            if json {
                print_json(&serde_json::to_value(&commits)?)?;
            } else if commits.is_empty() {
                println!("no commits");
            } else {
                for c in &commits {
                    println!("{} {} — {} ({})", c.short_hash, c.subject, c.author_name, c.date_iso);
                }
            }
            Ok(EXIT_OK)
        }
        GitCmd::Diff { path, staged } => {
            let diff = svc.diff(path.as_deref(), staged)?;
            print!("{diff}");
            Ok(EXIT_OK)
        }
        GitCmd::Branches => {
            let branches = svc.branches()?;
            if json {
                print_json(&serde_json::to_value(&branches)?)?;
            } else {
                for b in &branches {
                    println!("{} {}", if b.current { "*" } else { " " }, b.name);
                }
            }
            Ok(EXIT_OK)
        }
        GitCmd::Init { yes } => {
            let result = svc.init(yes)?;
            let ignore = match svc.ensure_gitignore() {
                Ok(r) => Some(r),
                Err(GitError::Untrusted) => None,
                Err(e) => return Err(Box::new(e)),
            };
            if json {
                print_json(&serde_json::json!({ "init": result, "gitignore": ignore }))?;
            } else {
                println!(
                    "git repository {} at {} (branch: {})",
                    if result.created { "initialized" } else { "already exists" },
                    result.repo_root,
                    result.branch.as_deref().unwrap_or("(unborn)")
                );
                if let Some(ig) = ignore {
                    println!(
                        ".gitignore {} (+{} entries)",
                        if ig.created { "created" } else { "updated" },
                        ig.added.len()
                    );
                }
            }
            Ok(EXIT_OK)
        }
        GitCmd::Gitignore => {
            let r = svc.ensure_gitignore()?;
            if json {
                print_json(&serde_json::to_value(&r)?)?;
            } else {
                println!("{} (created: {}, added {} entries)", r.path, r.created, r.added.len());
            }
            Ok(EXIT_OK)
        }
        GitCmd::Add { paths, all } => {
            if all || paths.is_empty() {
                svc.stage_all()?;
                println!("staged all changes");
            } else {
                svc.stage(&paths)?;
                println!("staged {} path(s)", paths.len());
            }
            Ok(EXIT_OK)
        }
        GitCmd::Unstage { paths } => {
            if paths.is_empty() {
                svc.unstage_all()?;
                println!("unstaged all changes");
            } else {
                svc.unstage(&paths)?;
                println!("unstaged {} path(s)", paths.len());
            }
            Ok(EXIT_OK)
        }
        GitCmd::Commit { message, yes } => {
            let info = svc.commit(&message, yes)?;
            if json {
                print_json(&serde_json::to_value(&info)?)?;
            } else {
                println!("committed {} {}", info.short_hash, info.subject);
            }
            Ok(EXIT_OK)
        }
        GitCmd::BranchCreate { name, yes } => {
            svc.create_branch(&name, yes)?;
            println!("created and switched to branch {name}");
            Ok(EXIT_OK)
        }
        GitCmd::Switch { name, yes } => {
            svc.switch_branch(&name, yes)?;
            println!("switched to branch {name}");
            Ok(EXIT_OK)
        }
        GitCmd::Rollback { commit, yes } => {
            let r = svc.rollback_to(&commit, yes)?;
            if json {
                print_json(&serde_json::to_value(&r)?)?;
            } else {
                println!("rolled back to {}", r.target_head);
                println!("backup branch: {}", r.backup_branch);
                println!(
                    "dirty files backed up: {} -> {}",
                    r.dirty_files_backed_up, r.backup_dir
                );
            }
            Ok(EXIT_OK)
        }
    }
}


fn run_topo(
    dir: &Path,
    view: &str,
    focus: Option<&str>,
    mission: Option<&str>,
    faction: Option<&str>,
    depth: usize,
    include_position_near: bool,
    hide_isolated: bool,
    format: GraphFormat,
) -> Result<u8, Box<dyn std::error::Error>> {
    let project = Project::load(dir, &load_schema(dir));
    let topo = build_topology(&project);
    let query = TopoQuery {
        view: view.to_string(),
        focus: focus.map(|s| s.to_string()),
        mission: mission.map(|s| s.to_string()),
        faction: faction.map(|s| s.to_string()),
        depth,
        include_position_near,
        hide_isolated,
    };
    let result = query_topology(&project, &topo, &query);
    match format {
        GraphFormat::Json => println!("{}", serde_json::to_string_pretty(&result)?),
        GraphFormat::Text => print!("{}", render_topology_text(&project, &result)),
        GraphFormat::Mermaid => print!("{}", render_topology_mermaid(&result)),
        GraphFormat::Dot => print!("{}", render_topology_dot(&result)),
    }
    Ok(EXIT_OK)
}

fn run_chain(dir: &Path, mission: &str, format: GraphFormat) -> Result<u8, Box<dyn std::error::Error>> {
    let project = Project::load(dir, &load_schema(dir));
    let chain = chain_for_mission(&project, mission)?;
    match format {
        GraphFormat::Json => println!("{}", serde_json::to_string_pretty(&chain)?),
        GraphFormat::Text => print!("{}", render_chain_text(&chain)),
        GraphFormat::Mermaid => print!("{}", render_chain_mermaid(&chain)),
        GraphFormat::Dot => print!("{}", render_chain_text(&chain)),
    }
    Ok(EXIT_OK)
}

fn run_timeline(dir: &Path, mission: Option<&str>, format: OutputFormat) -> Result<u8, Box<dyn std::error::Error>> {
    let project = Project::load(dir, &load_schema(dir));
    let timeline = build_timeline(&project, mission)?;
    match format {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&timeline)?),
        OutputFormat::Md => {
            println!("# Timeline for {}", timeline.anchor_mission.as_deref().unwrap_or("(all logic)"));
            print!("{}", render_timeline_text(&timeline));
        }
        OutputFormat::Text => print!("{}", render_timeline_text(&timeline)),
    }
    Ok(EXIT_OK)
}


fn run_sim(
    dir: &Path,
    mode: SimModeArg,
    seed: u64,
    max_events: usize,
    max_steps: usize,
    diff: bool,
    format: OutputFormat,
) -> Result<u8, Box<dyn std::error::Error>> {
    let project = Project::load(dir, &load_schema(dir));
    if diff {
        let report = diff_modes(&project, seed);
        match format {
            OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&report)?),
            OutputFormat::Md => {
                println!("# Mode diff for {}", report.extension_name.as_deref().unwrap_or("(unnamed)"));
                println!();
                println!("- verification_errors: {}", report.verification_errors);
                println!("- normal_errors: {}", report.normal_errors);
                println!("- divergences: {}", report.items.len());
                println!();
                for item in &report.items {
                    println!("## [{}] {} — {}", item.class, item.code, item.title);
                    println!();
                    println!("- verification: {}", item.verification);
                    println!("- normal: {}", item.normal);
                    println!("- message: {}", item.message);
                    println!("- explanation: {}", item.explanation);
                    if !item.sources.is_empty() {
                        println!("- sources: {}", item.sources.join(" ; "));
                    }
                    println!();
                }
            }
            OutputFormat::Text => print!("{}", render_diff_text(&report)),
        }
        let failed = !report.items.is_empty() || report.normal_errors > 0;
        return Ok(if failed { EXIT_FINDINGS } else { EXIT_OK });
    }
    let sim_mode = match mode {
        SimModeArg::Normal => RuntimeMode::Normal,
        SimModeArg::Verification => RuntimeMode::VerificationTests,
    };
    let sim = run_simulation(
        &project,
        &SimConfig {
            mode: sim_mode,
            seed,
            max_events,
            max_steps,
        },
    );
    match format {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&sim)?),
        _ => print!("{}", render_simulation_text(&sim)),
    }
    Ok(if sim.errors.is_empty() { EXIT_OK } else { EXIT_FINDINGS })
}

fn kind_label(kind: DocKind) -> &'static str {
    match kind {
        DocKind::ExtensionInfo => "ExtensionInfo",
        DocKind::Node => "Node",
        DocKind::Mission => "Mission",
        DocKind::ConditionalActions => "ConditionalActions",
        DocKind::Faction => "Faction",
        DocKind::Theme => "Theme",
        DocKind::People => "People",
        DocKind::WebPage => "WebPage",
        DocKind::HackerScript => "HackerScript",
        DocKind::Text => "Text",
        DocKind::Unknown => "Unknown",
    }
}
