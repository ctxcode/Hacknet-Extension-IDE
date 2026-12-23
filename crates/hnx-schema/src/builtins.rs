//! 游戏内置 exe / 可替换文本 `#...#` 真值表。
//!
//! 来源：VSIX `Hacknet-EditorHint.xml` 的 `CommonTextHint` / `ReplaceTextHint`，
//! 并用反编译源码 `Hacknet/ComputerLoader.cs:1995-2047`（`filter()`）与
//! `Hacknet/PortExploits.cs`（`cracks` / `crackExeData`）核对真实文件名、端口与 DLC 限制。

/// 一个 `#...#` 替换占位符。
#[derive(Debug, Clone)]
pub struct ReplaceToken {
    pub token: &'static str,
    /// `exe` | `theme` | `firmware` | `variable` | `path` | `marker`
    pub kind: &'static str,
    /// 替换出来的程序/数据对应的真实文件名（exe 类）。
    pub exe: Option<&'static str>,
    /// 端口（exe 类，PortExploits.cracks 的索引）。
    pub port: Option<u16>,
    /// 仅当安装 DLC1 时游戏才会替换（未安装时原样残留）。
    pub dlc: bool,
    pub desc: &'static str,
}

/// 一个游戏自带 exe（VSIX `CommonTextHint` 的 29 项），并映射到对应占位符。
#[derive(Debug, Clone)]
pub struct BuiltinExe {
    /// VSIX 常用/推荐文件名。
    pub file_name: &'static str,
    /// 游戏 `PortExploits.cracks` 里的真实文件名。
    pub actual_name: &'static str,
    /// 该 exe 对应的替换占位符（写进文件内容会变成它）。
    pub token: &'static str,
    pub port: u16,
    pub dlc: bool,
    pub desc: &'static str,
}

const T_SSH: &str = "#SSH_CRACK#";
const T_FTP: &str = "#FTP_CRACK#";
const T_WEB: &str = "#WEB_CRACK#";
const T_DECYPHER: &str = "#DECYPHER_PROGRAM#";
const T_DECHEAD: &str = "#DECHEAD_PROGRAM#";
const T_CLOCK: &str = "#CLOCK_PROGRAM#";
const T_MEDICAL: &str = "#MEDICAL_PROGRAM#";
const T_SMTP: &str = "#SMTP_CRACK#";
const T_SQL: &str = "#SQL_CRACK#";
const T_SECURITY: &str = "#SECURITYTRACER_PROGRAM#";
const T_HACKNET: &str = "#HACKNET_EXE#";
const T_HEXCLOCK: &str = "#HEXCLOCK_EXE#";
const T_SEQUENCER: &str = "#SEQUENCER_EXE#";
const T_THEMECHANGER: &str = "#THEMECHANGER_EXE#";
const T_EOS_SCANNER: &str = "#EOS_SCANNER_EXE#";
const T_TRACEKILL: &str = "#TRACEKILL_EXE#";
const T_RTSP: &str = "#RTSP_EXE#";
const T_EXT_SEQUENCER: &str = "#EXT_SEQUENCER_EXE#";
const T_SHELL_OPENER: &str = "#SHELL_OPENER_EXE#";
const T_FTP_FAST: &str = "#FTP_FAST_EXE#";
const T_TORRENT: &str = "#TORRENT_EXE#";
const T_SSL: &str = "#SSL_EXE#";
const T_KAGUYA: &str = "#KAGUYA_EXE#";
const T_SIGNAL: &str = "#SIGNAL_SCRAMBLER_EXE#";
const T_MEM_FORENSICS: &str = "#MEM_FORENSICS_EXE#";
const T_MEM_DUMP: &str = "#MEM_DUMP_GENERATOR#";
const T_PACIFIC: &str = "#PACIFIC_EXE#";
const T_NETMAP: &str = "#NETMAP_ORGANIZER_EXE#";
const T_SHELL_CONTROLLER: &str = "#SHELL_CONTROLLER_EXE#";
const T_NOTES_DUMPER: &str = "#NOTES_DUMPER_EXE#";
const T_CLOCK_V2: &str = "#CLOCK_V2_EXE#";
const T_TUNESWAP: &str = "#DLC_MUSIC_EXE#";

/// 全部可用的 `#...#` 占位符（VSIX 的 48 项 + 游戏支持但 VSIX 漏列的 3 项）。
pub const REPLACE_TOKENS: &[ReplaceToken] = &[
    ReplaceToken { token: "#BINARY#", kind: "variable", exe: None, port: None, dlc: false, desc: "随机生成较长的 0/1 二进制文本（2000 字符）" },
    ReplaceToken { token: "#BINARYSMALL#", kind: "variable", exe: None, port: None, dlc: false, desc: "随机生成较短的 0/1 二进制文本（800 字符）" },
    ReplaceToken { token: "#PLAYERNAME#", kind: "variable", exe: None, port: None, dlc: false, desc: "玩家名称" },
    ReplaceToken { token: "#PLAYER_IP#", kind: "variable", exe: None, port: None, dlc: false, desc: "玩家电脑 IP" },
    ReplaceToken { token: "#PLAYER_ACCOUNT_PASSWORD#", kind: "variable", exe: None, port: None, dlc: false, desc: "玩家账户密码" },
    ReplaceToken { token: "#RANDOM_IP#", kind: "variable", exe: None, port: None, dlc: false, desc: "随机 IP" },
    ReplaceToken { token: "#PLAYERLOCATION#", kind: "variable", exe: None, port: None, dlc: false, desc: "玩家位置（游戏当前固定替换为 UNKNOWN；VSIX 清单漏列）" },
    ReplaceToken { token: "#EXTENSION_FOLDER_PATH#", kind: "path", exe: None, port: None, dlc: false, desc: "当前激活扩展的完整目录路径" },
    ReplaceToken { token: "#SSH_CRACK#", kind: "exe", exe: Some("SSHcrack.exe"), port: Some(22), dlc: false, desc: "SSHCrack（端口 22）" },
    ReplaceToken { token: "#FTP_CRACK#", kind: "exe", exe: Some("FTPBounce.exe"), port: Some(21), dlc: false, desc: "FTPBounce（端口 21）" },
    ReplaceToken { token: "#WEB_CRACK#", kind: "exe", exe: Some("WebServerWorm.exe"), port: Some(80), dlc: false, desc: "WebServerWorm（端口 80）" },
    ReplaceToken { token: "#DECYPHER_PROGRAM#", kind: "exe", exe: Some("Decypher.exe"), port: Some(9), dlc: false, desc: "Decypher（端口 9）" },
    ReplaceToken { token: "#DECHEAD_PROGRAM#", kind: "exe", exe: Some("DECHead.exe"), port: Some(10), dlc: false, desc: "DECHead（端口 10）" },
    ReplaceToken { token: "#CLOCK_PROGRAM#", kind: "exe", exe: Some("Clock.exe"), port: Some(11), dlc: false, desc: "Clock（端口 11）" },
    ReplaceToken { token: "#MEDICAL_PROGRAM#", kind: "exe", exe: Some("KBT_PortTest.exe"), port: Some(104), dlc: false, desc: "KBTPortTest / KBT_PortTest（端口 104）" },
    ReplaceToken { token: "#SMTP_CRACK#", kind: "exe", exe: Some("SMTPoverflow.exe"), port: Some(25), dlc: false, desc: "SMTPOverflow / SMTPoverflow（端口 25）" },
    ReplaceToken { token: "#SQL_CRACK#", kind: "exe", exe: Some("SQL_MemCorrupt.exe"), port: Some(1433), dlc: false, desc: "SQLBufferOverflow / SQL_MemCorrupt（端口 1433）" },
    ReplaceToken { token: "#SECURITYTRACER_PROGRAM#", kind: "exe", exe: Some("SecurityTracer.exe"), port: Some(4), dlc: false, desc: "SecurityTracer（端口 4）" },
    ReplaceToken { token: "#HACKNET_EXE#", kind: "exe", exe: Some("hacknet.exe"), port: Some(15), dlc: false, desc: "hacknet.exe（端口 15）" },
    ReplaceToken { token: "#HEXCLOCK_EXE#", kind: "exe", exe: Some("HexClock.exe"), port: Some(16), dlc: false, desc: "HexClock（端口 16）" },
    ReplaceToken { token: "#SEQUENCER_EXE#", kind: "exe", exe: Some("Sequencer.exe"), port: Some(17), dlc: false, desc: "Sequence / Sequencer（端口 17）" },
    ReplaceToken { token: "#THEMECHANGER_EXE#", kind: "exe", exe: Some("themechanger.exe"), port: Some(14), dlc: false, desc: "ThemeChanger / themechanger（端口 14）" },
    ReplaceToken { token: "#EOS_SCANNER_EXE#", kind: "exe", exe: Some("eosDeviceScan.exe"), port: Some(13), dlc: false, desc: "eosDeviceScan（端口 13）" },
    ReplaceToken { token: "#TRACEKILL_EXE#", kind: "exe", exe: Some("TraceKill.exe"), port: Some(12), dlc: false, desc: "Tracekill / TraceKill（端口 12）" },
    ReplaceToken { token: "#RTSP_EXE#", kind: "exe", exe: Some("RTSPCrack.exe"), port: Some(554), dlc: false, desc: "RTSPCrack（端口 554）" },
    ReplaceToken { token: "#EXT_SEQUENCER_EXE#", kind: "exe", exe: Some("ESequencer.exe"), port: Some(40), dlc: false, desc: "ESequencer（端口 40）" },
    ReplaceToken { token: "#SHELL_OPENER_EXE#", kind: "exe", exe: Some("OpShell.exe"), port: Some(41), dlc: false, desc: "OpShell（端口 41）" },
    ReplaceToken { token: "#FTP_FAST_EXE#", kind: "exe", exe: Some("FTPSprint.exe"), port: Some(211), dlc: false, desc: "FTPSprint（端口 211）" },
    ReplaceToken { token: "#TORRENT_EXE#", kind: "exe", exe: Some("TorrentStreamInjector.exe"), port: Some(6881), dlc: true, desc: "TorrentStreamInjector（端口 6881，需要 DLC1）" },
    ReplaceToken { token: "#SSL_EXE#", kind: "exe", exe: Some("SSLTrojan.exe"), port: Some(443), dlc: true, desc: "SSLTrojan（端口 443，需要 DLC1）" },
    ReplaceToken { token: "#KAGUYA_EXE#", kind: "exe", exe: Some("KaguyaTrial.exe"), port: Some(31), dlc: true, desc: "KaguyaTrial（端口 31，需要 DLC1）" },
    ReplaceToken { token: "#SIGNAL_SCRAMBLER_EXE#", kind: "exe", exe: Some("SignalScramble.exe"), port: Some(32), dlc: true, desc: "SignalScramble（端口 32，需要 DLC1）" },
    ReplaceToken { token: "#MEM_FORENSICS_EXE#", kind: "exe", exe: Some("MemForensics.exe"), port: Some(33), dlc: true, desc: "MemForensics（端口 33，需要 DLC1）" },
    ReplaceToken { token: "#MEM_DUMP_GENERATOR#", kind: "exe", exe: Some("MemDumpGenerator.exe"), port: Some(34), dlc: true, desc: "MemDumpGenerator（端口 34，需要 DLC1）" },
    ReplaceToken { token: "#PACIFIC_EXE#", kind: "exe", exe: Some("PacificPortcrusher.exe"), port: Some(192), dlc: true, desc: "PacificPortcrusher（端口 192，需要 DLC1）" },
    ReplaceToken { token: "#NETMAP_ORGANIZER_EXE#", kind: "exe", exe: Some("NetmapOrganizer.exe"), port: Some(35), dlc: true, desc: "NetmapOrganizer（端口 35，需要 DLC1）" },
    ReplaceToken { token: "#SHELL_CONTROLLER_EXE#", kind: "exe", exe: Some("ComShell.exe"), port: Some(36), dlc: true, desc: "ComShell（端口 36，需要 DLC1）" },
    ReplaceToken { token: "#NOTES_DUMPER_EXE#", kind: "exe", exe: Some("DNotes.exe"), port: Some(37), dlc: true, desc: "DNotes（端口 37，需要 DLC1）" },
    ReplaceToken { token: "#CLOCK_V2_EXE#", kind: "exe", exe: Some("ClockV2.exe"), port: Some(38), dlc: true, desc: "Clockv2 / ClockV2（端口 38，需要 DLC1）" },
    ReplaceToken { token: "#DLC_MUSIC_EXE#", kind: "exe", exe: Some("Tuneswap.exe"), port: Some(39), dlc: true, desc: "Tuneswap（端口 39，需要 DLC1）" },
    ReplaceToken { token: "#GREEN_THEME#", kind: "theme", exe: None, port: None, dlc: false, desc: "内置主题数据：HackerGreen" },
    ReplaceToken { token: "#WHITE_THEME#", kind: "theme", exe: None, port: None, dlc: false, desc: "内置主题数据：HacknetWhite" },
    ReplaceToken { token: "#YELLOW_THEME#", kind: "theme", exe: None, port: None, dlc: false, desc: "内置主题数据：HacknetYellow" },
    ReplaceToken { token: "#TEAL_THEME#", kind: "theme", exe: None, port: None, dlc: false, desc: "内置主题数据：HacknetTeal" },
    ReplaceToken { token: "#BASE_THEME#", kind: "theme", exe: None, port: None, dlc: false, desc: "内置主题数据：HacknetBlue" },
    ReplaceToken { token: "#PURPLE_THEME#", kind: "theme", exe: None, port: None, dlc: false, desc: "内置主题数据：HacknetPurple" },
    ReplaceToken { token: "#MINT_THEME#", kind: "theme", exe: None, port: None, dlc: false, desc: "内置主题数据：HacknetMint" },
    ReplaceToken { token: "#PACEMAKER_FW_WORKING#", kind: "firmware", exe: None, port: None, dlc: false, desc: "正常起搏器固件数据（KBT_Firmware_v1.2.dll / LiveFirmware.dll）" },
    ReplaceToken { token: "#PACEMAKER_FW_DANGER#", kind: "firmware", exe: None, port: None, dlc: false, desc: "危险起搏器固件数据（PacemakerFirmware_Cycle_Test.dll）" },
    ReplaceToken { token: "#GIBSON_IP#", kind: "variable", exe: None, port: None, dlc: true, desc: "Gibson 的 IP（需要 DLC1；VSIX 清单漏列）" },
    ReplaceToken { token: "#IMPORTANT#", kind: "marker", exe: None, port: None, dlc: false, desc: "任务 posting 的警告条前缀标记（如 `#IMPORTANT# - 标题`），不是 filter() 替换项" },
];

/// VSIX `CommonTextHint` 的 29 个内置 exe，按 VSIX 顺序。
pub const BUILTIN_EXES: &[BuiltinExe] = &[
    BuiltinExe { file_name: "SSHCrack.exe", actual_name: "SSHcrack.exe", token: T_SSH, port: 22, dlc: false, desc: "SSH 破解程序" },
    BuiltinExe { file_name: "FTPBounce.exe", actual_name: "FTPBounce.exe", token: T_FTP, port: 21, dlc: false, desc: "FTP 破解程序" },
    BuiltinExe { file_name: "WebServerWorm.exe", actual_name: "WebServerWorm.exe", token: T_WEB, port: 80, dlc: false, desc: "网页服务器破解程序" },
    BuiltinExe { file_name: "Decypher.exe", actual_name: "Decypher.exe", token: T_DECYPHER, port: 9, dlc: false, desc: "解密程序" },
    BuiltinExe { file_name: "Clock.exe", actual_name: "Clock.exe", token: T_CLOCK, port: 11, dlc: false, desc: "时钟程序" },
    BuiltinExe { file_name: "KBTPortTest.exe", actual_name: "KBT_PortTest.exe", token: T_MEDICAL, port: 104, dlc: false, desc: "医疗端口测试程序" },
    BuiltinExe { file_name: "SMTPOverflow.exe", actual_name: "SMTPoverflow.exe", token: T_SMTP, port: 25, dlc: false, desc: "SMTP 溢出程序" },
    BuiltinExe { file_name: "SQLBufferOverflow.exe", actual_name: "SQL_MemCorrupt.exe", token: T_SQL, port: 1433, dlc: false, desc: "SQL 注入程序" },
    BuiltinExe { file_name: "SecurityTracer.exe", actual_name: "SecurityTracer.exe", token: T_SECURITY, port: 4, dlc: false, desc: "追踪清除程序" },
    BuiltinExe { file_name: "HexClock.exe", actual_name: "HexClock.exe", token: T_HEXCLOCK, port: 16, dlc: false, desc: "十六进制时钟" },
    BuiltinExe { file_name: "Sequence.exe", actual_name: "Sequencer.exe", token: T_SEQUENCER, port: 17, dlc: false, desc: "Sequencer 启动器" },
    BuiltinExe { file_name: "ThemeChanger.exe", actual_name: "themechanger.exe", token: T_THEMECHANGER, port: 14, dlc: false, desc: "主题切换程序" },
    BuiltinExe { file_name: "eosDeviceScan.exe", actual_name: "eosDeviceScan.exe", token: T_EOS_SCANNER, port: 13, dlc: false, desc: "EOS 设备扫描" },
    BuiltinExe { file_name: "Tracekill.exe", actual_name: "TraceKill.exe", token: T_TRACEKILL, port: 12, dlc: false, desc: "追踪清除程序" },
    BuiltinExe { file_name: "RTSPCrack.exe", actual_name: "RTSPCrack.exe", token: T_RTSP, port: 554, dlc: false, desc: "RTSP 破解程序" },
    BuiltinExe { file_name: "ESequencer.exe", actual_name: "ESequencer.exe", token: T_EXT_SEQUENCER, port: 40, dlc: false, desc: "扩展 Sequencer" },
    BuiltinExe { file_name: "OpShell.exe", actual_name: "OpShell.exe", token: T_SHELL_OPENER, port: 41, dlc: false, desc: "Shell 打开器" },
    BuiltinExe { file_name: "FTPSprint.exe", actual_name: "FTPSprint.exe", token: T_FTP_FAST, port: 211, dlc: false, desc: "高速 FTP 程序" },
    BuiltinExe { file_name: "TorrentStreamInjector.exe", actual_name: "TorrentStreamInjector.exe", token: T_TORRENT, port: 6881, dlc: true, desc: "BT 注入器（DLC1）" },
    BuiltinExe { file_name: "SSLTrojan.exe", actual_name: "SSLTrojan.exe", token: T_SSL, port: 443, dlc: true, desc: "SSL 木马（DLC1）" },
    BuiltinExe { file_name: "SignalScramble.exe", actual_name: "SignalScramble.exe", token: T_SIGNAL, port: 32, dlc: true, desc: "信号干扰（DLC1）" },
    BuiltinExe { file_name: "MemForensics.exe", actual_name: "MemForensics.exe", token: T_MEM_FORENSICS, port: 33, dlc: true, desc: "内存取证（DLC1）" },
    BuiltinExe { file_name: "MemDumpGenerator.exe", actual_name: "MemDumpGenerator.exe", token: T_MEM_DUMP, port: 34, dlc: true, desc: "内存转储生成器（DLC1）" },
    BuiltinExe { file_name: "PacificPortcrusher.exe", actual_name: "PacificPortcrusher.exe", token: T_PACIFIC, port: 192, dlc: true, desc: "端口粉碎器（DLC1）" },
    BuiltinExe { file_name: "NetmapOrganizer.exe", actual_name: "NetmapOrganizer.exe", token: T_NETMAP, port: 35, dlc: true, desc: "网络图整理器（DLC1）" },
    BuiltinExe { file_name: "ComShell.exe", actual_name: "ComShell.exe", token: T_SHELL_CONTROLLER, port: 36, dlc: true, desc: "Shell 控制器（DLC1）" },
    BuiltinExe { file_name: "DNotes.exe", actual_name: "DNotes.exe", token: T_NOTES_DUMPER, port: 37, dlc: true, desc: "笔记导出（DLC1）" },
    BuiltinExe { file_name: "Clockv2.exe", actual_name: "ClockV2.exe", token: T_CLOCK_V2, port: 38, dlc: true, desc: "时钟 v2（DLC1）" },
    BuiltinExe { file_name: "Tuneswap.exe", actual_name: "Tuneswap.exe", token: T_TUNESWAP, port: 39, dlc: true, desc: "音乐替换（DLC1）" },
];

/// 未出现在 `CommonTextHint` 但可用的 exe 占位符（DECHead / KaguyaTrial）。
pub const EXTRA_EXES: &[BuiltinExe] = &[
    BuiltinExe { file_name: "DECHead.exe", actual_name: "DECHead.exe", token: T_DECHEAD, port: 10, dlc: false, desc: "解密头信息程序" },
    BuiltinExe { file_name: "KaguyaTrial.exe", actual_name: "KaguyaTrial.exe", token: T_KAGUYA, port: 31, dlc: true, desc: "Kaguya 试玩（DLC1）" },
    BuiltinExe { file_name: "hacknet.exe", actual_name: "hacknet.exe", token: T_HACKNET, port: 15, dlc: false, desc: "Hacknet 本体程序内容" },
];

pub fn token_info(token: &str) -> Option<&'static ReplaceToken> {
    REPLACE_TOKENS.iter().find(|t| t.token == token)
}

pub fn exe_by_token(token: &str) -> Option<&'static BuiltinExe> {
    BUILTIN_EXES
        .iter()
        .chain(EXTRA_EXES.iter())
        .find(|e| e.token == token)
}

/// 按文件名查（大小写不敏感，去掉 `.exe` 再比）。
pub fn exe_by_name(name: &str) -> Option<&'static BuiltinExe> {
    let norm = name.trim().trim_end_matches(".exe").to_ascii_lowercase();
    BUILTIN_EXES.iter().chain(EXTRA_EXES.iter()).find(|e| {
        e.file_name.trim_end_matches(".exe").to_ascii_lowercase() == norm
            || e.actual_name.trim_end_matches(".exe").to_ascii_lowercase() == norm
    })
}

/// 悬停说明用的 Markdown。
pub fn token_markdown(t: &ReplaceToken) -> String {
    let mut md = format!("### 替换占位符 `{}`\n\n{}\n\n", t.token, t.desc);
    md.push_str("游戏加载时由 `ComputerLoader.filter()` 统一替换。\n\n");
    if let Some(exe) = t.exe {
        md.push_str(&format!("- 替换为可执行程序数据：`{exe}`"));
        if let Some(port) = t.port {
            md.push_str(&format!("（端口 {port}）"));
        }
        md.push('\n');
        md.push_str(&format!(
            "- 对应写法：`<file path=\"bin\" name=\"{exe}\">{}</file>` 或 `AddAsset FileName=\"{exe}\" FileContents=\"{}\"`\n",
            t.token, t.token
        ));
    }
    if t.dlc {
        md.push_str("- **需要安装 DLC1**：未安装时该占位符不会被替换，会原样留在文件里。\n");
    }
    if t.kind == "theme" {
        md.push_str("- 用于写入主题数据（如 `<file path=\"sys\" name=\"x-server.sys\">#BASE_THEME#</file>`）；引用自定义主题文件请用 `<customthemefile themePath=\"Themes/xxx.xml\">`。\n");
    }
    md.push_str("\n源码：`Hacknet/ComputerLoader.cs:1995-2047`");
    md
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_table_is_consistent() {
        // 32 个 exe 占位符 + 7 主题 + 2 固件 + 9 变量/路径 + 1 marker = 51
        assert_eq!(REPLACE_TOKENS.len(), 51);
        let exes: Vec<_> = REPLACE_TOKENS.iter().filter(|t| t.kind == "exe").collect();
        assert_eq!(exes.len(), 32);
        assert_eq!(exes.iter().filter(|t| t.dlc).count(), 12);
        for e in BUILTIN_EXES.iter().chain(EXTRA_EXES.iter()) {
            let tok = token_info(e.token).unwrap_or_else(|| panic!("missing token {}", e.token));
            assert_eq!(tok.kind, "exe", "{} 应为 exe", e.token);
            assert_eq!(tok.port, Some(e.port), "{} 端口不一致", e.token);
            assert_eq!(tok.dlc, e.dlc, "{} DLC 标记不一致", e.token);
        }
    }

    #[test]
    fn lookups_resolve_known_names() {
        assert_eq!(exe_by_name("SSHCrack.exe").unwrap().port, 22);
        assert_eq!(exe_by_name("ssh crack").is_none(), true);
        assert_eq!(exe_by_name("MemForensics").unwrap().dlc, true);
        let t = token_info("#PLAYERLOCATION#").unwrap();
        assert_eq!(t.kind, "variable");
        assert!(token_markdown(token_info("#MEM_FORENSICS_EXE#").unwrap()).contains("DLC1"));
    }
}
