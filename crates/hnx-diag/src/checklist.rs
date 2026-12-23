//! 发布前体检（Preflight Checklist）。
//!
//! 对照官方 `Hacknet.Misc/ExtensionTests.cs`（Run Verification Tests）的检查项，
//! 把作者发布前真正关心的问题汇总成一张清单：每条检查给出 pass / warn / fail / skip，
//! 并关联具体诊断代码，界面可据此跳到源码位置。

use crate::{DiagReport, Severity};
use hnx_model::Project;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChecklistItem {
    pub id: String,
    pub group: String,
    pub title: String,
    /// `pass` | `warn` | `fail` | `skip`
    pub status: String,
    pub detail: String,
    pub sources: Vec<String>,
    /// 触发该项的现有诊断代码（点击可跳到「诊断」列表对应条目）。
    pub diag_codes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ChecklistReport {
    pub items: Vec<ChecklistItem>,
    pub pass: usize,
    pub warn: usize,
    pub fail: usize,
    pub skip: usize,
    /// 0-100 的健康分（fail 重扣、warn 轻扣）。
    pub score: u32,
}

struct Check {
    id: &'static str,
    group: &'static str,
    title: &'static str,
    codes: &'static [&'static str],
    sources: &'static [&'static str],
    /// 固定说明（无命中诊断时显示）。
    ok_detail: &'static str,
    /// 没有命中时是否标记为 skip（例如官方校验里仅提示性的项）。
    skip_when_clean: bool,
}

const CHECKS: &[Check] = &[
    Check {
        id: "C01",
        group: "扩展信息",
        title: "ExtensionInfo.xml 存在且可读",
        codes: &["HN001", "HN002"],
        sources: &["Hacknet.Extensions/ExtensionInfo.cs:204"],
        ok_detail: "ExtensionInfo.xml 存在，扩展可被游戏扩展菜单识别。",
        skip_when_clean: false,
    },
    Check {
        id: "C02",
        group: "扩展信息",
        title: "扩展名称与 Logo",
        codes: &["HN101", "HN102", "HN103"],
        sources: &["Hacknet.Extensions/ExtensionInfo.cs:220-258"],
        ok_detail: "Name 合法；没有会导致读取失败的 Logo.jpg。",
        skip_when_clean: false,
    },
    Check {
        id: "C03",
        group: "扩展信息",
        title: "启动任务 / 启动动作 / 阵营文件存在",
        codes: &["HN104", "HN106", "HN107", "HN108"],
        sources: &["Hacknet.Extensions/ExtensionLoader.cs:67-123"],
        ok_detail: "启动任务、启动动作、阵营描述文件与初始可见节点全部可解析。",
        skip_when_clean: false,
    },
    Check {
        id: "C04",
        group: "扩展信息",
        title: "起始主题有效",
        codes: &["HN109"],
        sources: &["Hacknet/ThemeManager.cs:87"],
        ok_detail: "StartingTheme 是内置主题名或存在的主题文件路径。",
        skip_when_clean: false,
    },
    Check {
        id: "C05",
        group: "XML 与节点",
        title: "XML 语法无错误",
        codes: &["HN003"],
        sources: &["hnx-xml 解析器"],
        ok_detail: "所有 XML 都能完整解析，没有未闭合标签或非法字符。",
        skip_when_clean: false,
    },
    Check {
        id: "C06",
        group: "XML 与节点",
        title: "节点定义合法",
        codes: &["HN201", "HN202", "HN203", "HN206", "HN207", "HN208", "HN210", "HN211", "HN212"],
        sources: &["Hacknet/ComputerLoader.cs:45-300"],
        ok_detail: "节点根标签、必需子标签与属性名均符合游戏读取逻辑。",
        skip_when_clean: false,
    },
    Check {
        id: "C07",
        group: "任务",
        title: "任务结构完整（mission / goals / nextMission）",
        codes: &["HN301", "HN302", "HN303"],
        sources: &["Hacknet/ComputerLoader.cs:1274-1731"],
        ok_detail: "每个任务都有 <mission> 根、<goals> 与 <nextMission>。",
        skip_when_clean: false,
    },
    Check {
        id: "C08",
        group: "任务",
        title: "任务目标合法且可解析",
        codes: &["HN304", "HN305"],
        sources: &["Hacknet/ComputerLoader.cs:1327-1650"],
        ok_detail: "所有 goal 类型都被 readMission 识别，且必需节点存在。",
        skip_when_clean: false,
    },
    Check {
        id: "C09",
        group: "任务",
        title: "官方校验：</attachments> 字面量",
        codes: &["HN307"],
        sources: &["Hacknet.Misc/ExtensionTests.cs:173-177"],
        ok_detail: "每个任务都包含官方 Verify Tests 要求的 </attachments> 字面量。",
        skip_when_clean: false,
    },
    Check {
        id: "C10",
        group: "任务",
        title: "任务链完整且无循环",
        codes: &["HN308"],
        sources: &["Hacknet/ComputerLoader.cs:1723-1745"],
        ok_detail: "nextMission 指向的任务文件都存在，任务链没有死循环。",
        skip_when_clean: false,
    },
    Check {
        id: "C11",
        group: "条件与动作",
        title: "条件/动作可被反序列化",
        codes: &["HN401", "HN402", "HN403", "HN404", "HN405", "HN411"],
        sources: &["Hacknet/SerializableCondition.cs:40-47", "Hacknet/SerializableAction.cs:59-87"],
        ok_detail: "条件标签、动作标签、必需属性与 Delay 数值都能被游戏解析。",
        skip_when_clean: false,
    },
    Check {
        id: "C12",
        group: "条件与动作",
        title: "延迟动作宿主节点可承载延迟队列",
        codes: &["HN406", "HN407"],
        sources: &["Hacknet/DelayableActionSystem.cs:129-144"],
        ok_detail: "所有设置 Delay 的动作都指向带 IRCDaemon / FastActionHost 的节点。",
        skip_when_clean: false,
    },
    Check {
        id: "C13",
        group: "条件与动作",
        title: "addRank 不会在正常模式空引用",
        codes: &["HN409"],
        sources: &["Hacknet/MissionFunctions.cs:27-56"],
        ok_detail: "用到 addRank 时都先通过 setFaction 设置了阵营。",
        skip_when_clean: false,
    },
    Check {
        id: "C14",
        group: "条件与动作",
        title: "flag 读写闭环",
        codes: &["HN601", "HN602"],
        sources: &["Hacknet/MissionFunctions.cs:59-89"],
        ok_detail: "条件读取的 flag 都有写入点；写入的 flag 也有读取点。",
        skip_when_clean: false,
    },
    Check {
        id: "C15",
        group: "静默失败",
        title: "静默失败专项（占位符 / exe / 主题 / 文件夹）",
        codes: &["HN501", "HN502", "HN503", "HN504", "HN505", "HN507"],
        sources: &["Hacknet/ComputerLoader.cs:1995-2047", "Hacknet/PortExploits.cs:45-282"],
        ok_detail: "没有「不报错但也不生效」的写法：占位符可替换、内置 exe 内容匹配、主题与目录存在。",
        skip_when_clean: false,
    },
    Check {
        id: "C16",
        group: "静默失败",
        title: "安装包/扩展名文件夹安全",
        codes: &["HN110"],
        sources: &["Hacknet.Extensions/ExtensionInfo.cs:283"],
        ok_detail: "扩展文件夹名与 Name 能通过 GetFoldersafeName 处理。",
        skip_when_clean: false,
    },
    Check {
        id: "C17",
        group: "静默失败",
        title: "link / dlink / positionNear 目标可解析",
        codes: &["HN509"],
        sources: &["Hacknet/ComputerLoader.cs:244"],
        ok_detail: "所有连接与布局引用的节点都能在工程内解析到。",
        skip_when_clean: false,
    },
];

fn worst_status(diag: &DiagReport, codes: &[&str]) -> (String, usize, usize, usize) {
    let mut errors = 0usize;
    let mut warnings = 0usize;
    let mut infos = 0usize;
    for d in &diag.diagnostics {
        if !codes.iter().any(|c| *c == d.code) {
            continue;
        }
        match d.severity {
            Severity::Error => errors += 1,
            Severity::Warning => warnings += 1,
            Severity::Info | Severity::Hint => infos += 1,
        }
    }
    let status = if errors > 0 {
        "fail"
    } else if warnings > 0 {
        "warn"
    } else {
        "pass"
    };
    (status.to_string(), errors, warnings, infos)
}

/// 任务链闭环检测：nextMission 指向形成环的任务列表。
fn mission_cycles(project: &Project) -> Vec<String> {
    let mut by_id: BTreeMap<String, Option<String>> = BTreeMap::new();
    for m in &project.missions {
        let doc = project.doc(m.doc);
        let key = m
            .id_attr
            .clone()
            .unwrap_or_else(|| doc.rel_path.trim_end_matches(".xml").replace('\\', "/"));
        let next = m.next_mission.as_deref().map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("none"));
        by_id.insert(key, next);
    }
    let mut cyclic: BTreeSet<String> = BTreeSet::new();
    for start in by_id.keys() {
        let mut seen: Vec<String> = Vec::new();
        let mut cur = Some(start.clone());
        while let Some(k) = cur {
            if seen.contains(&k) {
                cyclic.insert(start.clone());
                break;
            }
            seen.push(k.clone());
            cur = by_id.get(&k).cloned().flatten();
        }
    }
    cyclic.into_iter().collect()
}

/// 统计未解析的连接/布局引用数量（游戏会静默忽略）。
fn unresolved_link_count(project: &Project) -> usize {
    let mut count = 0usize;
    for node in &project.nodes {
        let doc = project.doc(node.doc);
        let root = doc.cst.element(node.elem);
        for &cid in &root.children {
            let child = doc.cst.element(cid);
            if !matches!(child.name.as_str(), "link" | "dlink" | "positionNear") {
                continue;
            }
            let Some(target) = child.attr_value("target", &doc.text) else {
                continue;
            };
            let t = target.trim();
            if t.is_empty() || project.resolve_computer(t).node.is_none() {
                count += 1;
            }
        }
    }
    count
}

pub fn build(project: &Project, diag: &DiagReport) -> ChecklistReport {
    let mut items = Vec::new();
    for c in CHECKS {
        let (mut status, errors, warnings, infos) = worst_status(diag, c.codes);
        let total = errors + warnings + infos;
        let detail = if total == 0 {
            c.ok_detail.to_string()
        } else {
            format!("{} 条相关诊断：{} 错误 / {} 警告 / {} 提示。", total, errors, warnings, infos)
        };
        // 额外附加检查：任务链循环 / 未解析连接。
        if c.id == "C10" {
            let cycles = mission_cycles(project);
            if !cycles.is_empty() {
                status = "fail".into();
            }
        }
        if c.id == "C17" {
            let unresolved = unresolved_link_count(project);
            if unresolved > 0 {
                status = "warn".into();
            }
        }
        items.push(ChecklistItem {
            id: c.id.to_string(),
            group: c.group.to_string(),
            title: c.title.to_string(),
            status: status.clone(),
            detail,
            sources: c.sources.iter().map(|s| s.to_string()).collect(),
            diag_codes: c.codes.iter().map(|s| s.to_string()).collect(),
        });
        if c.skip_when_clean && total == 0 {
            items.last_mut().unwrap().status = "skip".into();
        }
    }

    // 附加：任务环明细
    if let Some(item) = items.iter_mut().find(|i| i.id == "C10") {
        let cycles = mission_cycles(project);
        if !cycles.is_empty() {
            item.detail = format!("发现任务链环：{}。nextMission 指向形成闭环，任务切换时会无限循环。", cycles.join(", "));
        }
    }
    if let Some(item) = items.iter_mut().find(|i| i.id == "C17") {
        let unresolved = unresolved_link_count(project);
        if unresolved > 0 {
            item.detail = format!("有 {unresolved} 条 link / dlink / positionNear 的目标节点解析不到；游戏会静默忽略（不报错但连接不生效）。");
        }
    }

    let mut report = ChecklistReport {
        items,
        ..Default::default()
    };
    for it in &report.items {
        match it.status.as_str() {
            "pass" => report.pass += 1,
            "warn" => report.warn += 1,
            "fail" => report.fail += 1,
            _ => report.skip += 1,
        }
    }
    let scored = report.pass + report.warn + report.fail;
    report.score = if scored == 0 {
        0
    } else {
        ((report.pass as f32 + report.warn as f32 * 0.5) / scored as f32 * 100.0).round() as u32
    };
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use hnx_schema::Schema;

    fn write(root: &std::path::Path, rel: &str, text: &str) {
        let p = root.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(p, text).unwrap();
    }

    #[test]
    fn clean_small_extension_scores_high() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "ExtensionInfo.xml", "<HacknetExtension><Name>ChecklistTest</Name></HacknetExtension>");
        write(root, "Nodes/Home.xml", r#"<Computer id="homeNode"><ports>22</ports></Computer>"#);
        write(root, "Missions/M1.xml", r#"<mission id="m1"><goals><goal type="getstring" target="x" mode="file" file="a" /><goal type="hasflag" flag="f" /></goals><missionEnd val="1">addFlags:f</missionEnd><nextMission>NONE</nextMission><attachments></attachments></mission>"#);
        let project = Project::load(root, &Schema::embedded());
        let diag = crate::analyze(&project);
        let report = build(&project, &diag);
        assert!(report.items.len() >= 15);
        assert!(report.score > 60, "score={} report={:?}", report.score, report.items.iter().map(|i| (&i.id, &i.status)).collect::<Vec<_>>());
        assert!(report.items.iter().any(|i| i.id == "C01" && i.status == "pass"));
    }
}
