use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_hnx")
}

fn project_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn run(args: &[&str], env: &[(&str, String)]) -> Output {
    let mut cmd = Command::new(bin());
    cmd.args(args);
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.output().expect("failed to run hnx")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).to_string()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).to_string()
}

fn write_global_identity(home: &Path) {
    fs::create_dir_all(home).unwrap();
    fs::write(
        home.join(".gitconfig"),
        "[user]\n\tname = CLI Test\n\temail = cli-test@example.com\n",
    )
    .unwrap();
}

fn home_env(home: &Path) -> Vec<(&'static str, String)> {
    vec![
        ("HOME", home.display().to_string()),
        ("USERPROFILE", home.display().to_string()),
    ]
}

#[test]
fn schema_verify_passes_against_decompiled_game() {
    let decompiled = repo_root().join("_audit").join("decompiled").join("hacknet");
    assert!(decompiled.is_dir(), "decompiled sources missing at {}", decompiled.display());
    let out = run(
        &["schema", "verify", "--decompiled", &decompiled.display().to_string()],
        &[],
    );
    assert!(out.status.success(), "stderr: {}\nstdout: {}", stderr(&out), stdout(&out));
    assert!(stdout(&out).contains("schema verify OK"));
    assert!(stdout(&out).contains("171 source references") || stdout(&out).contains("source references checked"));
}

#[test]
fn new_project_checks_clean_and_json_contract_is_stable() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("MyExt");
    let out = run(
        &[
            "new",
            &project.display().to_string(),
            "--name",
            "CLI Demo",
        ],
        &[],
    );
    assert!(out.status.success(), "stderr: {}\nstdout: {}", stderr(&out), stdout(&out));
    let text = stdout(&out);
    assert!(text.contains("initial health check: 0 error(s)"));
    assert!(project.join("ExtensionInfo.xml").is_file());
    assert!(project.join("Logo.png").is_file());

    let out = run(
        &["check", &project.display().to_string(), "--format", "json"],
        &[],
    );
    assert!(out.status.success(), "stderr: {}\nstdout: {}", stderr(&out), stdout(&out));
    let v: serde_json::Value = serde_json::from_str(&stdout(&out)).expect("check json must parse");
    assert_eq!(v["summary"]["errors"], 0);
    assert_eq!(v["summary"]["warnings"], 0);
    assert_eq!(v["extension_name"], "CLI Demo");
    assert!(v["files"].as_array().unwrap().len() >= 6);
    // every diagnostic carries a human file label, span and sources array
    for d in v["diagnostics"].as_array().unwrap() {
        assert!(d["file"].is_string());
        assert!(d["sources"].is_array());
        assert!(d["primary"]["line_start"].is_number());
    }
}

#[test]
fn broken_fixture_reports_known_pitfalls() {
    let fixture = project_root().join("fixtures").join("broken-extension");
    assert!(fixture.is_dir());
    let out = run(
        &["check", &fixture.display().to_string(), "--format", "json"],
        &[],
    );
    assert!(!out.status.success(), "broken fixture must fail with errors");
    let v: serde_json::Value = serde_json::from_str(&stdout(&out)).unwrap();
    let codes: Vec<String> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["code"].as_str().unwrap().to_string())
        .collect();
    for expected in [
        "HN103", "HN107", "HN202", "HN203", "HN204", "HN205", "HN206", "HN207", "HN209", "HN210",
        "HN211", "HN302", "HN304", "HN305", "HN307", "HN402", "HN403", "HN404", "HN406", "HN407",
        "HN408", "HN409", "HN410", "HN601", "HN602",
    ] {
        assert!(
            codes.iter().any(|c| c == expected),
            "expected diagnostic {expected} in {codes:?}"
        );
    }
    let hn409 = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["code"] == "HN409")
        .unwrap();
    assert_eq!(hn409["severity"], "error");
    assert!(hn409["sources"].as_array().unwrap().iter().any(|s| s.as_str().unwrap().contains("MissionFunctions.cs")));
}

#[test]
fn git_requires_trust_and_confirmation_and_commits_with_user_identity() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("GitExt");
    let home = dir.path().join("home");
    write_global_identity(&home);
    let audit = dir.path().join("audit").join("git.jsonl");
    let env = {
        let mut e = home_env(&home);
        e.push(("HNX_GIT_AUDIT_LOG", audit.display().to_string()));
        e
    };
    let p = project.display().to_string();

    let out = run(&["new", &p, "--name", "Git Demo"], &env);
    assert!(out.status.success(), "{}", stderr(&out));

    // Restricted by default: init must fail even with --yes.
    let out = run(&["git", "init", "--dir", &p, "--yes"], &env);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("Restricted"));

    // Trusted but not confirmed.
    let out = run(&["git", "init", "--dir", &p, "--trusted"], &env);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("confirmation required"));

    // Trusted + confirmed: init also writes .gitignore.
    let out = run(&["git", "init", "--dir", &p, "--trusted", "--yes"], &env);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(project.join(".gitignore").is_file());
    let ignore = fs::read_to_string(project.join(".gitignore")).unwrap();
    assert!(ignore.contains(".hnx/"));
    assert!(ignore.contains("report.txt"));

    let out = run(&["git", "add", "--dir", &p, "--trusted", "--all"], &env);
    assert!(out.status.success(), "{}", stderr(&out));

    // Commit without --yes is refused.
    let out = run(
        &["git", "commit", "--dir", &p, "--trusted", "-m", "Initial extension scaffold"],
        &env,
    );
    assert!(!out.status.success());
    assert!(stderr(&out).contains("confirmation required"));

    let out = run(
        &[
            "git", "commit", "--dir", &p, "--trusted", "-m", "Initial extension scaffold", "--yes",
        ],
        &env,
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("Initial extension scaffold"));

    let out = run(&["git", "log", "--dir", &p, "--json", "--limit", "5"], &env);
    assert!(out.status.success(), "{}", stderr(&out));
    let commits: serde_json::Value = serde_json::from_str(&stdout(&out)).unwrap();
    let commits = commits.as_array().unwrap();
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0]["author_name"], "CLI Test");
    assert_eq!(commits[0]["author_email"], "cli-test@example.com");
    assert_eq!(commits[0]["subject"], "Initial extension scaffold");

    let out = run(&["git", "status", "--dir", &p, "--json"], &env);
    assert!(out.status.success());
    let st: serde_json::Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(st["is_repo"], true);
    assert_eq!(st["is_own_root"], true);
    assert_eq!(st["branch"], "main");
    assert_eq!(st["clean"], true);

    // Audit log recorded commands but no identity/email secrets.
    let text = fs::read_to_string(&audit).expect("audit log must exist");
    assert!(text.lines().count() >= 5);
    assert!(!text.contains("cli-test@example.com"));
    assert!(text.contains("\"op\":\"commit\""));
}

#[test]
fn new_with_git_and_initial_commit_produces_clean_repo() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("NewGitExt");
    let home = dir.path().join("home");
    write_global_identity(&home);
    let env = {
        let mut e = home_env(&home);
        e.push(("HNX_GIT_AUDIT_LOG", dir.path().join("audit.jsonl").display().to_string()));
        e
    };
    let p = project.display().to_string();
    let out = run(&["new", &p, "--name", "New Git Ext", "--git", "--initial-commit"], &env);
    assert!(out.status.success(), "stderr: {}\nstdout: {}", stderr(&out), stdout(&out));
    let text = stdout(&out);
    assert!(text.contains("committed"));
    assert!(text.contains("Initial extension scaffold"));

    let out = run(&["git", "status", "--dir", &p, "--json"], &env);
    let st: serde_json::Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(st["clean"], true);
    assert_eq!(st["branch"], "main");
    assert!(st["last_commit"]["subject"] == "Initial extension scaffold");
}

#[test]
fn topo_chain_timeline_commands_work_on_demo_fixture() {
    let fixture = project_root().join("fixtures").join("topo-demo");
    let p = fixture.display().to_string();

    // --- topology: full graph ---
    let out = run(&["topo", &p, "--format", "json"], &[]);
    assert!(out.status.success(), "{}", stderr(&out));
    let topo: serde_json::Value = serde_json::from_str(&stdout(&out)).unwrap();
    let nodes = topo["nodes"].as_array().unwrap();
    assert_eq!(nodes.len(), 4);
    let unresolved = topo["unresolved"].as_array().unwrap();
    assert_eq!(unresolved.len(), 1);
    assert_eq!(unresolved[0]["raw"], "ghostTarget");
    assert_eq!(unresolved[0]["kind"], "dlink");
    assert_eq!(unresolved[0]["is_layout"], false);
    assert!(topo["edges"].as_array().unwrap().iter().any(|e| e["kind"] == "dlink"));
    assert!(topo["edges"].as_array().unwrap().iter().any(|e| e["kind"] == "position_near"));

    // --- topology: reverse view (who links to jmail) ---
    let out = run(
        &[
            "topo", &p, "--view", "reverse", "--focus", "jmail", "--depth", "1", "--format", "json",
        ],
        &[],
    );
    let rev: serde_json::Value = serde_json::from_str(&stdout(&out)).unwrap();
    let ids: Vec<&str> = rev["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["id_name"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&"jmail"));
    assert!(ids.contains(&"routerComp"));
    assert!(!ids.contains(&"lateComp"));

    // --- topology: mission filter + mermaid ---
    let out = run(&["topo", &p, "--mission", "mainMission", "--format", "json"], &[]);
    let filtered: serde_json::Value = serde_json::from_str(&stdout(&out)).unwrap();
    let ids: Vec<&str> = filtered["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["id_name"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&"routerComp"));
    assert!(ids.contains(&"playerComp"));
    assert!(!ids.contains(&"lateComp"));

    let out = run(&["topo", &p, "--format", "mermaid"], &[]);
    let mmd = stdout(&out);
    assert!(mmd.contains("flowchart LR"));
    assert!(mmd.contains("ghost_0"));
    assert!(mmd.contains("ghostTarget"));

    // --- three-layer chain: HN409 error marked on the addRank action ---
    let out = run(&["chain", &p, "--mission", "mainMission", "--format", "json"], &[]);
    assert!(out.status.success(), "{}", stderr(&out));
    let chain: serde_json::Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(chain["mission"], "mainMission");
    let risks = chain["risk_marks"].as_array().unwrap();
    let hn409 = risks
        .iter()
        .find(|r| r["code"] == "HN409")
        .expect("HN409 must be attached to the chain");
    assert_eq!(hn409["severity"], "error");
    let item_id = hn409["item_id"].as_str().unwrap();
    assert!(item_id.starts_with("act:"));
    let logic = chain["layers"]["logic"].as_array().unwrap();
    assert!(logic
        .iter()
        .any(|i| i["id"] == item_id && i["label"].as_str().unwrap().contains("addRank")));
    assert!(chain["layers"]["targets"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["label"].as_str().unwrap().contains("routerComp")));
    // every chain link references existing items
    let all_ids: Vec<&str> = chain["layers"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|layer| layer.as_array().unwrap())
        .map(|i| i["id"].as_str().unwrap())
        .collect();
    for l in chain["links"].as_array().unwrap() {
        assert!(all_ids.contains(&l["from"].as_str().unwrap()), "missing from {:?}", l["from"]);
        assert!(all_ids.contains(&l["to"].as_str().unwrap()), "missing to {:?}", l["to"]);
    }

    let out = run(&["chain", &p, "--mission", "mainMission", "--format", "mermaid"], &[]);
    let cmmd = stdout(&out);
    assert!(cmmd.contains("subgraph layer0"));
    assert!(cmmd.contains("✖ HN409"));

    // --- timeline: 5 events, nested delay accumulates, issues reported ---
    let out = run(&["timeline", &p, "--mission", "mainMission", "--format", "json"], &[]);
    assert!(out.status.success(), "{}", stderr(&out));
    let tl: serde_json::Value = serde_json::from_str(&stdout(&out)).unwrap();
    let events = tl["events"].as_array().unwrap();
    assert_eq!(events.len(), 5);
    let nested = events
        .iter()
        .find(|e| e["label"] == "RunFunction(addFlags:next_loaded)")
        .expect("nested action from AddConditionalActions file");
    assert_eq!(nested["at_ms"], 2500);
    assert_eq!(nested["certainty"], "deterministic");
    let parent_id = nested["parent"].as_str().expect("nested event must have parent");
    let parent = events
        .iter()
        .find(|e| e["id"] == parent_id)
        .expect("parent event must exist");
    assert_eq!(parent["action"], "AddConditionalActions");
    assert_eq!(parent["at_ms"], 1000);
    let kinds: Vec<&str> = tl["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"unresolved_host"));
    assert!(kinds.contains(&"host_lacks_delayable_daemon"));
    let booted = events
        .iter()
        .find(|e| e["label"] == "RunFunction(addFlags:booted)")
        .unwrap();
    assert_eq!(booted["certainty"], "deterministic");
    assert_eq!(booted["at_ms"], 2000);
}

fn write_files(root: &Path, files: &[(&str, &str)]) {
    for (rel, content) in files {
        let p = root.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(p, content).unwrap();
    }
}

fn sim_project(dir: &Path, starting_mission: &str, actions_xml: &str) {
    let info = format!(
        "<HacknetExtension><Name>Sim CLI</Name><StartingVisibleNodes>playerComp</StartingVisibleNodes>\
         <StartingMission>{starting_mission}</StartingMission><StartingActions>Actions/Start.xml</StartingActions>\
         <StartsWithTutorial>false</StartsWithTutorial><HasIntroStartup>false</HasIntroStartup>\
         <StartingTheme>HacknetMint</StartingTheme></HacknetExtension>"
    );
    write_files(
        dir,
        &[
            ("ExtensionInfo.xml", &info),
            (
                "Nodes/Player.xml",
                r#"<Computer id="playerComp" name="Workstation" type="empty"><FastActionHost/></Computer>"#,
            ),
            ("Actions/Start.xml", actions_xml),
            (
                "Missions/M1.xml",
                r#"<mission id="m1"><goals><goal type="getstring" target="x"/></goals>
                   <nextMission>NONE</nextMission><missionEnd val="1">addFlags:done</missionEnd>
                   <email><attachments></attachments></email></mission>"#,
            ),
        ],
    );
}

#[test]
fn sim_diff_reports_test_pass_runtime_fail_for_add_rank() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("AddRankExt");
    sim_project(
        &project,
        "Missions/M1.xml",
        r#"<ConditionalActions><Instantly><RunFunction FunctionName="addRank" FunctionValue="1" /></Instantly></ConditionalActions>"#,
    );
    let p = project.display().to_string();

    // Normal mode: crash (HN409), exit code 1.
    let out = run(&["sim", &p, "--mode", "normal", "--format", "json"], &[]);
    assert_eq!(out.status.code(), Some(1), "stderr: {}", stderr(&out));
    let normal: serde_json::Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(normal["status"], "completed");
    let codes: Vec<&str> = normal["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["code"].as_str().unwrap())
        .collect();
    assert!(codes.contains(&"HN409"), "errors: {codes:?}");

    // VerificationTests mode: addRank skipped, official checks clean -> exit 0.
    let out = run(&["sim", &p, "--mode", "verification", "--format", "json"], &[]);
    assert_eq!(out.status.code(), Some(0), "stderr: {}\nstdout: {}", stderr(&out), stdout(&out));
    let ver: serde_json::Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(ver["errors"].as_array().unwrap().len(), 0);
    assert!(ver["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["kind"] == "action_skipped" && e["rule"] == "HN409"));

    // Diff: TestPassRuntimeFail.
    let out = run(&["sim", &p, "--diff", "--format", "json"], &[]);
    assert_eq!(out.status.code(), Some(1));
    let diff: serde_json::Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(diff["verification_errors"], 0);
    assert_eq!(diff["normal_errors"], 1);
    let items = diff["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["class"], "TestPassRuntimeFail");
    assert_eq!(items[0]["code"], "HN409");
    assert!(items[0]["sources"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s.as_str().unwrap().contains("MissionFunctions.cs")));

    let out = run(&["sim", &p, "--diff"], &[]);
    let text = stdout(&out);
    assert!(text.contains("TestPassRuntimeFail"));
    assert!(text.contains("HN409"));
}

#[test]
fn sim_diff_reports_test_fail_runtime_ok_for_starting_mission_none() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("NoneMissionExt");
    sim_project(
        &project,
        "NONE",
        r#"<ConditionalActions><Instantly><RunFunction FunctionName="addFlags:booted" FunctionValue="0" /></Instantly></ConditionalActions>"#,
    );
    let p = project.display().to_string();

    let out = run(&["sim", &p, "--mode", "normal", "--format", "json"], &[]);
    assert_eq!(out.status.code(), Some(0), "stderr: {}\nstdout: {}", stderr(&out), stdout(&out));
    let normal: serde_json::Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(normal["errors"].as_array().unwrap().len(), 0);
    assert_eq!(normal["final_flags"], serde_json::json!(["booted"]));

    let out = run(&["sim", &p, "--diff", "--format", "json"], &[]);
    assert_eq!(out.status.code(), Some(1));
    let diff: serde_json::Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(diff["normal_errors"], 0);
    let items = diff["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["class"], "TestFailRuntimeOk");
    assert_eq!(items[0]["code"], "HN105");
}

#[test]
fn sim_runs_delayed_actions_and_respects_limits_on_demo_fixture() {
    let fixture = project_root().join("fixtures").join("topo-demo");
    let p = fixture.display().to_string();
    let out = run(&["sim", &p, "--mode", "normal", "--format", "json"], &[]);
    assert_eq!(out.status.code(), Some(0), "stderr: {}\nstdout: {}", stderr(&out), stdout(&out));
    let sim: serde_json::Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(sim["status"], "completed");
    assert_eq!(sim["errors"].as_array().unwrap().len(), 0);
    let flags: Vec<&str> = sim["final_flags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f.as_str().unwrap())
        .collect();
    assert!(flags.contains(&"booted"));
    assert!(flags.contains(&"next_loaded"));
    let fired_times: Vec<i64> = sim["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "delayed_fired")
        .map(|e| e["at_ms"].as_i64().unwrap())
        .collect();
    assert_eq!(fired_times, vec![1000, 2000, 2500]);
    assert!(sim["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["kind"] == "link_unresolved" && e["message"].as_str().unwrap().contains("ghostTarget")));
    // Mission start command / flag from topo-demo missionEnd is not executed until mission completes.
    assert!(!flags.contains(&"done"));
}
