//! 新建文档骨架（节点 / 任务 / 动作集 / 阵营 / 主题）与文件名合法性校验。
//!
//! 所有骨架都以反编译源码与真实工坊扩展为准，生成后必须能通过 `hnx check`
//! （0 Error）。规则依据见 `rules/RULES.md` 与
//! `_audit/decompiled/hacknet`。

use serde::{Deserialize, Serialize};

/// 可新建的扩展文档类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocKind {
    Node,
    /// 带 adminPass / account / file / eosDevice / Memory 的完整节点示例。
    NodeFull,
    Mission,
    Actions,
    Faction,
    Theme,
    People,
    HackerScript,
    Text,
}

impl DocKind {
    /// 默认目录（相对扩展根）。
    pub fn default_dir(self) -> &'static str {
        match self {
            DocKind::Node | DocKind::NodeFull => "Nodes",
            DocKind::Mission => "Missions",
            DocKind::Actions => "Actions",
            DocKind::Faction => "Factions",
            DocKind::Theme => "Themes",
            DocKind::People => "People",
            DocKind::HackerScript => "HackerScripts",
            DocKind::Text => "Docs",
        }
    }

    /// 根据目标目录推断该建哪种文档；目录不在已知列表时返回 None。
    pub fn for_dir(dir: &str) -> Option<DocKind> {
        let first = dir
            .replace('\\', "/")
            .split('/')
            .find(|s| !s.is_empty())?
            .to_ascii_lowercase();
        Some(match first.as_str() {
            "nodes" => DocKind::Node,
            "missions" => DocKind::Mission,
            "actions" => DocKind::Actions,
            "factions" => DocKind::Faction,
            "themes" => DocKind::Theme,
            "people" => DocKind::People,
            "hackerscripts" => DocKind::HackerScript,
            "docs" | "web" => DocKind::Text,
            _ => return None,
        })
    }

    pub fn extension(self) -> &'static str {
        match self {
            DocKind::Text | DocKind::HackerScript => "txt",
            _ => "xml",
        }
    }

    /// 文件名里不允许出现扩展已经替代的字符（id 由调用方单独校验）。
    pub fn validate_id(self, id: &str) -> Result<(), String> {
        let trimmed = id.trim();
        if trimmed.is_empty() {
            return Err("id 不能为空".into());
        }
        if trimmed.chars().count() > 64 {
            return Err("id 最长 64 个字符".into());
        }
        let ok = trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
        if !ok {
            return Err("id 只能包含字母、数字、下划线、连字符和点".into());
        }
        if trimmed == "." || trimmed == ".." {
            return Err("id 不能是 . 或 ..".into());
        }
        Ok(())
    }
}

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

/// 生成指定类型的文档骨架。
pub fn skeleton(kind: DocKind, id: &str, name: &str) -> String {
    let id = xml_escape(id);
    let name = xml_escape(name);
    match kind {
        DocKind::Node => format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<Computer id=\"{id}\" name=\"{name}\" security=\"2\" allowsDefaultBootModule=\"true\" type=\"empty\" icon=\"chip\">\n\
  <!-- portsForCrack 的 val 减 1 才是破解所需端口数（ComputerLoader.cs: portsNeededForCrack = val - 1） -->\n\
  <ports>21, 22, 25, 80</ports>\n\
  <portsForCrack val=\"2\" />\n\
  <proxy time=\"-1\" />\n\
  <trace time=\"120\" />\n\
</Computer>\n"
        ),
        DocKind::NodeFull => format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<Computer id=\"{id}\" name=\"{name}\" security=\"2\" allowsDefaultBootModule=\"true\" icon=\"chip\" type=\"empty\">\n\
  <adminPass pass=\"12345\" />\n\
  <portsForCrack val=\"3\" />\n\
  <ports>22, 21, 25</ports>\n\
  <trace time=\"100\" />\n\
\n\
  <account username=\"Matt\" password=\"testpass\" type=\"ALL\" />\n\
\n\
  <file path=\"home\" name=\"example.txt\">This is a file!</file>\n\
  <file path=\"bin\" name=\"SSHCrack.exe\">#SSH_CRACK#</file>\n\
\n\
  <encryptedFile path=\"home\" name=\"encrypted_File.dec\" extension=\".txt\" ip=\"192.168.1.1\" header=\"This is the header\" pass=\"decryptionPassword\">\n\
    This generates an encrypted file that can be decrypted using the password above.\n\
  </encryptedFile>\n\
\n\
  <Memory>\n\
    <Commands>\n\
      <Command>cd /log</Command>\n\
    </Commands>\n\
    <Data>\n\
      <Block>This appears in the \"files\" section</Block>\n\
    </Data>\n\
    <Images>\n\
      <Image>imgPath</Image>\n\
    </Images>\n\
  </Memory>\n\
</Computer>\n"
        ),
        DocKind::Mission => format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<mission id=\"{id}\" activeCheck=\"true\">\n\
  <!-- goal 的合法 type 见 rules/SCHEMA.json 的 goal_types；delay 是必定能完成的占位目标 -->\n\
  <goals>\n\
    <goal type=\"delay\" time=\"5\" />\n\
  </goals>\n\
  <nextMission IsSilent=\"false\">NONE</nextMission>\n\
  <email>\n\
    <sender>{name}</sender>\n\
    <subject>New Mission</subject>\n\
    <body>把这段文字换成任务简报；附件用 &lt;link comp=\"节点id\" /&gt; 指向目标机器。</body>\n\
    <attachments>\n\
    </attachments>\n\
  </email>\n\
</mission>\n"
        ),
        DocKind::Actions => format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<ConditionalActions>\n\
  <Instantly>\n\
    <!-- 条件动作只能使用 5 个已注册条件：Instantly / OnConnect / OnDisconnect / OnAdminGained / HasFlags -->\n\
    <RunFunction FunctionName=\"addFlags:{id}_done\" FunctionValue=\"1\" />\n\
  </Instantly>\n\
</ConditionalActions>\n"
        ),
        DocKind::Faction => format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<CustomFaction name=\"{name}\" id=\"{id}\" playerVal=\"0\">\n\
  <!-- 阵营动作：玩家阵营值 &gt;= ValueRequired 且拥有 Flags 中的全部 flag 时触发一次。\n\
  <Action ValueRequired=\"10\">\n\
    <RunFunction FunctionName=\"addFlags:{id}_rank10\" FunctionValue=\"1\" />\n\
  </Action>\n\
  -->\n\
</CustomFaction>\n"
        ),
        DocKind::Theme => format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<CustomTheme>\n\
  <!-- themeLayoutName 决定布局：blue / green / greencompact / white / mint / riptide / colamaeleon -->\n\
  <themeLayoutName>blue</themeLayoutName>\n\
  <defaultHighlightColor>0,139,199,255</defaultHighlightColor>\n\
  <darkBackgroundColor>8,8,8</darkBackgroundColor>\n\
</CustomTheme>\n"
        ),
        DocKind::People => format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<Person id=\"{id}\" handle=\"{name}\" firstName=\"Joe\" lastName=\"Citizen\" isMale=\"true\" forceHasNeopals=\"true\">\n\
  <Birthplace name=\"Califonia\" />\n\
  <Degrees>\n\
    <Degree uni=\"University of California\" gpa=\"3.2\">Bachelor of Software Engineering</Degree>\n\
  </Degrees>\n\
  <Medical>\n\
    <Blood>AA</Blood>\n\
    <Height>178</Height>\n\
    <Allergies>Commas,Separate,Allergies</Allergies>\n\
    <Perscription>Spironolactone x70 bi-monthly</Perscription>\n\
    <Notes>医疗档案里的备注</Notes>\n\
  </Medical>\n\
  <DOB>17/02/1990 09:00:00</DOB>\n\
  <Notes>游戏不会读取顶层 Notes，仅给自己看。</Notes>\n\
</Person>\n"
        ),
        DocKind::HackerScript => "\
# HackerScript：每条指令一行，写法 `指令 参数... $#%#`\n\
config playerComp [SOURCE_COMP] 0 $#%#$\n\
openPort 22 $#%#$\n\
delay 1.3 $#%#$\n"
            .to_string(),
        DocKind::Text => format!("{name}\n"),
    }
}

/// 校验用户给出的文件名（不含目录）。
pub fn validate_file_name(file: &str) -> Result<(), String> {
    let trimmed = file.trim();
    if trimmed.is_empty() {
        return Err("文件名不能为空".into());
    }
    if trimmed.chars().count() > 120 {
        return Err("文件名最长 120 个字符".into());
    }
    if trimmed.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
        return Err("文件名不能包含 / \\ : * ? \" < > |".into());
    }
    if trimmed == "." || trimmed == ".." || trimmed.starts_with("..") {
        return Err("非法文件名".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skeletons_contain_required_elements() {
        let node = skeleton(DocKind::Node, "advPC", "Advanced PC");
        assert!(node.contains("id=\"advPC\""));
        assert!(node.contains("<portsForCrack val=\"2\" />"));
        let mission = skeleton(DocKind::Mission, "m1", "Mission One");
        assert!(mission.contains("<goals>"));
        assert!(mission.contains("<nextMission"));
        let faction = skeleton(DocKind::Faction, "PULSE", "PULSE");
        assert!(faction.contains("<CustomFaction"));
        let theme = skeleton(DocKind::Theme, "t", "T");
        assert!(theme.contains("<CustomTheme>"));
        let full = skeleton(DocKind::NodeFull, "pc", "PC");
        assert!(full.contains("<adminPass"));
        assert!(full.contains("<Memory>"));
        let people = skeleton(DocKind::People, "p1", "Person");
        assert!(people.contains("<Person"));
        assert!(people.contains("<Medical>"));
        let script = skeleton(DocKind::HackerScript, "s1", "script");
        assert!(script.contains("openPort"));
    }

    #[test]
    fn for_dir_maps_known_folders() {
        assert_eq!(DocKind::for_dir("Nodes"), Some(DocKind::Node));
        assert_eq!(DocKind::for_dir("Nodes/Sub"), Some(DocKind::Node));
        assert_eq!(DocKind::for_dir("Missions"), Some(DocKind::Mission));
        assert_eq!(DocKind::for_dir("people"), Some(DocKind::People));
        assert_eq!(DocKind::for_dir("HackerScripts"), Some(DocKind::HackerScript));
        assert_eq!(DocKind::for_dir("Assets"), None);
        assert_eq!(DocKind::for_dir(""), None);
    }

    #[test]
    fn ids_and_file_names_are_validated() {
        assert!(DocKind::Node.validate_id("adv_pc-1").is_ok());
        assert!(DocKind::Node.validate_id("../escape").is_err());
        assert!(DocKind::Node.validate_id("").is_err());
        assert!(validate_file_name("adv.xml").is_ok());
        assert!(validate_file_name("a/b.xml").is_err());
        assert!(validate_file_name("..").is_err());
    }
}
