//! 内置模组 schema 预设。
//!
//! 当工程里检测到某个知名模组（按 `Plugins` 下的 DLL / 约定配置文件判断）时，
//! 自动把该模组给扩展新增的 XML 标签合并进 schema，避免「合法标签被报未知」。
//!
//! 数据来源全部是各模组的公开文档与源码（MIT / 公开 Wiki），只记录标签与属性这类事实；
//! 每个预设都会在合并结果里保留出处，供悬停与「规则溯源」显示。

use crate::custom::SchemaOverlay;
use crate::Schema;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub struct Preset {
    /// 稳定标识（界面与设置里用）。
    pub id: &'static str,
    /// 展示名。
    pub name: &'static str,
    /// 文档地址。
    pub docs_url: &'static str,
    /// 命中即视为安装了该模组：`Plugins` 下文件名（小写）包含任一子串。
    pub dll_markers: &'static [&'static str],
    /// 扩展根目录下命中即视为使用该模组（小写文件名或目录名）。
    pub file_markers: &'static [&'static str],
    /// 覆盖层 JSON（与 `.hnx/schema.json` 同格式）。
    pub json: &'static str,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActivePreset {
    pub id: String,
    pub name: String,
    /// 命中的依据，例如 `Plugins/KernelExtensions.dll`。
    pub reason: String,
}

impl Preset {
    pub fn overlay(&self) -> SchemaOverlay {
        SchemaOverlay::from_json(self.json).expect("内置预设必须是合法的 schema 覆盖层")
    }
}

/// 所有内置预设。
pub const PRESETS: &[Preset] = &[KERNEL_EXTENSIONS, STUXNET, ZERODAY];

const KERNEL_EXTENSIONS: Preset = Preset {
    id: "kernelextensions",
    name: "KernelExtensions",
    docs_url: "https://ldtchara.github.io/KernelExtensions/",
    dll_markers: &["kernelextensions"],
    file_markers: &[],
    json: r#"{
  "name": "KernelExtensions",
  "description": "KernelExtensions：自定义试炼、VM 攻击、飞机 Daemon 与一组自定义 Action。",
  "actions": {
    "PlaySound": {
      "docs": "播放扩展目录里的 WAV 音效。",
      "sources": ["KernelExtensions Wiki / Custom Actions"],
      "attrs": {
        "Path": { "ty": "string", "required": true, "docs": "相对扩展根目录的音频路径" },
        "Volume": { "ty": "number", "docs": "音量" },
        "Pitch": { "ty": "number", "docs": "音高偏移" },
        "Delay": { "ty": "number", "docs": "延迟秒数" },
        "DelayHost": { "ty": "string", "docs": "提供延迟服务的节点 id（需 FastActionHost）" }
      }
    },
    "TerminalWrite": {
      "docs": "向终端输出一行文本。",
      "sources": ["KernelExtensions Wiki / Custom Actions"],
      "attrs": {
        "text": { "ty": "string", "required": true },
        "Delay": { "ty": "number" },
        "DelayHost": { "ty": "string" }
      }
    },
    "TerminalType": {
      "docs": "逐字符打出文本。",
      "sources": ["KernelExtensions Wiki / Custom Actions"],
      "attrs": {
        "text": { "ty": "string", "required": true },
        "CharDelay": { "ty": "number", "docs": "每字符间隔秒数" },
        "Delay": { "ty": "number" },
        "DelayHost": { "ty": "string" }
      }
    },
    "TerminalFocus": {
      "docs": "播放终端聚焦特效（全屏变暗 + 边框扩张）。",
      "sources": ["KernelExtensions Wiki / Custom Actions"],
      "attrs": {
        "Duration": { "ty": "number" },
        "BorderDuration": { "ty": "number" },
        "FadeInDuration": { "ty": "number" }
      }
    },
    "RenameNode": {
      "docs": "按节点 id 重命名节点，立即生效并写入存档。",
      "sources": ["KernelExtensions Wiki / Custom Actions"],
      "attrs": {
        "NodeID": { "ty": "string", "required": true },
        "NewName": { "ty": "string", "required": true }
      }
    },
    "FailTrial": {
      "docs": "让正在运行的 CustomTrial 立即失败。",
      "sources": ["KernelExtensions Wiki / Custom Actions"],
      "attrs": {
        "Delay": { "ty": "number" },
        "DelayHost": { "ty": "string" }
      }
    },
    "RestoreCustomTrialNodes": {
      "docs": "带特效恢复上一次试炼中被摧毁的节点。",
      "sources": ["KernelExtensions Wiki / Custom Actions"],
      "attrs": {
        "ConfigName": { "ty": "string", "required": true, "docs": "试炼配置名" }
      }
    },
    "LaunchVMAttack": {
      "docs": "触发指定的虚拟机攻击。",
      "sources": ["KernelExtensions Wiki / Custom Actions"],
      "attrs": {
        "ConfigName": { "ty": "string", "required": true, "docs": "VM 攻击配置名" }
      }
    },
    "AttackAircraft": {
      "docs": "攻击指定飞机，造成固件故障并坠毁。",
      "sources": ["KernelExtensions Wiki / Custom Actions"],
      "attrs": {
        "NodeID": { "ty": "string", "required": true },
        "FallDuration": { "ty": "number", "docs": "坠毁时长（秒）" }
      }
    },
    "UploadAircraftSysFile": {
      "docs": "向目标机器写入可修复飞机的 747FlightOps.dll。",
      "sources": ["KernelExtensions Wiki / Custom Actions"],
      "attrs": {
        "NodeID": { "ty": "string", "required": true }
      }
    },
    "ShowAircraftOverlay": {
      "docs": "显示指定飞机的高度计浮层。",
      "sources": ["KernelExtensions Wiki / Custom Actions"],
      "attrs": {
        "NodeID": { "ty": "string", "required": true }
      }
    },
    "HideAircraftOverlay": {
      "docs": "关闭飞机高度计浮层。",
      "sources": ["KernelExtensions Wiki / Custom Actions"],
      "attrs": {}
    }
  },
  "node": {
    "daemons": {
      "FlightDaemon": {
        "docs": "KernelExtensions 的飞机 Daemon：可配置坠毁时长与修复/坠毁时的动作，并带全局高度计浮层（替代原版 AircraftDaemon）。",
        "sources": ["KernelExtensions Wiki / Custom Daemons"],
        "attrs": {
          "FallDuration": { "ty": "number", "docs": "坠毁所需秒数" },
          "OnFailed": { "ty": "string", "docs": "坠毁时执行的动作名" },
          "OnSaved": { "ty": "string", "docs": "修复时执行的动作名" }
        }
      }
    }
  }
}"#,
};

const STUXNET: Preset = Preset {
    id: "stuxnet",
    name: "Stuxnet",
    docs_url: "https://github.com/AutumnRivers/StuxnetHN",
    dll_markers: &["stuxnet"],
    file_markers: &[],
    json: r#"{
  "name": "Stuxnet",
  "description": "StuxnetHN：RadioV3、Sequencer、Vault、章节标题/对话、存档控制、节点摆放、通配符、持久化等动作与条件。",
  "conditions": {
    "OnFullscreenCreditsEnd": { "docs": "全屏制作人员名单播放结束时触发。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": {} },
    "OnForkbombComplete": {
      "docs": "玩家本机 forkbomb 完成时触发。",
      "sources": ["StuxnetHN docs/Actions.md"],
      "attrs": {
        "PreventCrash": { "ty": "bool", "docs": "true 时不崩机直接结束 forkbomb" },
        "DiscardOnKilled": { "ty": "bool", "docs": "true 时下次玩家杀掉 forkbomb 后丢弃本动作组" }
      }
    },
    "HasFlagsStx": {
      "docs": "HasFlags 的 Stuxnet 版本，额外支持 CheckOnce。",
      "sources": ["StuxnetHN docs/Actions.md"],
      "attrs": { "requiredFlags": { "ty": "string", "required": true }, "CheckOnce": { "ty": "bool" } }
    },
    "DoesNotHaveFlagsStx": {
      "docs": "DoesNotHaveFlags 的 Stuxnet 版本，额外支持 CheckOnce。",
      "sources": ["StuxnetHN docs/Actions.md"],
      "attrs": { "Flags": { "ty": "string", "required": true }, "CheckOnce": { "ty": "bool" } }
    },
    "HasPersistentFlags": {
      "docs": "持久化数据里拥有全部指定 flag 时触发。",
      "sources": ["StuxnetHN docs/Actions.md"],
      "attrs": { "Flags": { "ty": "string", "required": true }, "CheckOnce": { "ty": "bool" } }
    },
    "DoesNotHavePersistentFlags": {
      "docs": "持久化数据里不拥有指定 flag 时触发。",
      "sources": ["StuxnetHN docs/Actions.md"],
      "attrs": { "Flags": { "ty": "string", "required": true }, "CheckOnce": { "ty": "bool" } }
    }
  },
  "actions": {
    "PreventRadioAccess": { "docs": "禁止玩家操作 RadioV3。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "Delay": { "ty": "number" }, "DelayHost": { "ty": "string" } } },
    "AllowRadioAccess": { "docs": "恢复玩家对 RadioV3 的操作。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "Delay": { "ty": "number" }, "DelayHost": { "ty": "string" } } },
    "AddSongToRadio": { "docs": "给 RadioV3 解锁指定歌曲（逗号分隔多个 SongID）。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "SongID": { "ty": "string", "required": true } } },
    "RemoveSongFromRadio": { "docs": "从 RadioV3 移除一首歌（仅单个 SongID）。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "SongID": { "ty": "string", "required": true } } },
    "ChangeSequencerManually": { "docs": "手动修改 ESequencer 的信息。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "RequiredFlag": { "ty": "string" }, "TargetID": { "ty": "string" }, "SpinUpTime": { "ty": "number" }, "ActionsToRun": { "ty": "string" } } },
    "ChangeSequencerFromID": { "docs": "按 Stuxnet 全局配置里的 SequencerID 切换 ESequencer。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "SequencerID": { "ty": "string", "required": true } } },
    "ClearCustomSequencer": { "docs": "清除自定义 Sequencer，恢复 ExtensionInfo 默认值。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "Delay": { "ty": "number" }, "DelayHost": { "ty": "string" } } },
    "DenySaves": { "docs": "禁止玩家存档。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "Delay": { "ty": "number" }, "DelayHost": { "ty": "string" } } },
    "AllowSaves": { "docs": "允许玩家存档。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "Delay": { "ty": "number" }, "DelayHost": { "ty": "string" } } },
    "RequireFlagForSaves": { "docs": "要求玩家持有（或避开）指定 flag 才能存档。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "Flag": { "ty": "string" }, "AvoidFlag": { "ty": "bool" }, "Delay": { "ty": "number" }, "DelayHost": { "ty": "string" } } },
    "AddVaultKey": { "docs": "为 VaultDaemon 添加一把钥匙。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "KeyName": { "ty": "string", "required": true }, "Delay": { "ty": "number" }, "DelayHost": { "ty": "string" } } },
    "RemoveVaultKey": { "docs": "从 VaultDaemon 移除一把钥匙。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "KeyName": { "ty": "string", "required": true }, "Delay": { "ty": "number" }, "DelayHost": { "ty": "string" } } },
    "ShowChapterTitle": { "docs": "显示章节标题（隐藏所有模块）。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "ChapterTitle": { "ty": "string", "required": true }, "ChapterSubTitle": { "ty": "string" }, "HideTopBar": { "ty": "bool" }, "BackingOpacity": { "ty": "number" }, "Delay": { "ty": "number" }, "DelayHost": { "ty": "string" } } },
    "HideChapterTitle": { "docs": "隐藏章节标题。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "Delay": { "ty": "number" }, "DelayHost": { "ty": "string" } } },
    "ShowCTCDialogue": { "docs": "显示点击继续的对话；元素文本为对话内容。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "TextSpeed": { "ty": "number" }, "HideTopBar": { "ty": "bool" }, "TextColor": { "ty": "string" }, "EndDialogueActions": { "ty": "string" }, "BackingOpacity": { "ty": "number" } } },
    "ShowAutoDialogue": { "docs": "显示自动推进的对话；元素文本为对话内容。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "TextSpeed": { "ty": "number" }, "HideTopBar": { "ty": "bool" }, "TextColor": { "ty": "string" }, "ContinueDelay": { "ty": "number" }, "EndDialogueActions": { "ty": "string" }, "BackingOpacity": { "ty": "number" } } },
    "ShowFullscreenCredits": { "docs": "全屏播放制作人员名单。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "CreditsPath": { "ty": "string", "required": true }, "Delay": { "ty": "number" }, "DelayHost": { "ty": "string" } } },
    "PlaceNodeOnNetMap": { "docs": "把节点放到网络地图上的指定偏移位置（百分比 0~1）。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "TargetCompID": { "ty": "string", "required": true }, "Offset": { "ty": "string", "required": true }, "Delay": { "ty": "number" }, "DelayHost": { "ty": "string" } } },
    "SaveNetMap": { "docs": "保存当前网络地图状态到缓存。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "Overwrite": { "ty": "bool" }, "AutoClear": { "ty": "bool" }, "Delay": { "ty": "number" }, "DelayHost": { "ty": "string" } } },
    "LoadNetMap": { "docs": "读取缓存的网络地图（未 SaveNetMap 会抛异常）。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "Append": { "ty": "bool" }, "Delay": { "ty": "number" }, "DelayHost": { "ty": "string" } } },
    "AddCustomWildcard": { "docs": "添加自定义通配符（#NAME#）。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "Name": { "ty": "string", "required": true }, "Value": { "ty": "string" } } },
    "AddNodeIPWildcard": { "docs": "把节点 IP 加为通配符（#NAME_IP#）。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "Name": { "ty": "string", "required": true }, "CompID": { "ty": "string", "required": true } } },
    "AddNodeAdminWildcard": { "docs": "把节点管理员密码加为通配符（#NAME_PASS#）。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "Name": { "ty": "string", "required": true }, "CompID": { "ty": "string", "required": true } } },
    "DisableAlertsIcon": { "docs": "隐藏右上角提醒图标。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "Delay": { "ty": "number" }, "DelayHost": { "ty": "string" } } },
    "EnableAlertsIcon": { "docs": "显示右上角提醒图标。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "Delay": { "ty": "number" }, "DelayHost": { "ty": "string" } } },
    "ForceConnectPlayer": { "docs": "强制把玩家连接到指定节点。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "TargetCompID": { "ty": "string", "required": true }, "LikeReallyForce": { "ty": "bool" }, "Delay": { "ty": "number" }, "DelayHost": { "ty": "string" } } },
    "WriteToTerminal": { "docs": "向终端写文本；元素文本为内容。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "Quietly": { "ty": "bool" }, "Delay": { "ty": "number" }, "DelayHost": { "ty": "string" } } },
    "ForceCloseGame": { "docs": "强制关闭游戏（慎用）。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "Delay": { "ty": "number" }, "DelayHost": { "ty": "string" } } },
    "AddPersistentFlag": { "docs": "把一个 flag 写入跨存档的持久化数据。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "Flag": { "ty": "string", "required": true }, "Delay": { "ty": "number" }, "DelayHost": { "ty": "string" } } },
    "RemovePersistentFlag": { "docs": "从持久化数据移除 flag。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "Flag": { "ty": "string", "required": true }, "Delay": { "ty": "number" }, "DelayHost": { "ty": "string" } } },
    "ClearPersistentFlags": { "docs": "清空全部持久化 flag。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "Delay": { "ty": "number" }, "DelayHost": { "ty": "string" } } },
    "CollectAchievement": { "docs": "解锁一个 Stuxnet 成就。", "sources": ["StuxnetHN docs/Actions.md"], "attrs": { "Name": { "ty": "string", "required": true }, "Quietly": { "ty": "bool" }, "Delay": { "ty": "number" }, "DelayHost": { "ty": "string" } } }
  },
  "node": {
    "daemons": {
      "CodeRedemptionDaemon": { "docs": "兑换码 Daemon：在节点连接页接受玩家输入兑换码。", "sources": ["StuxnetHN docs/Daemons.md"], "attrs": { "CodePrefix": { "ty": "string" }, "Message": { "ty": "string" } } },
      "DebugDaemon": { "docs": "仅当玩家开启调试命令（且若设置密码则存档密码匹配）时允许连接。", "sources": ["StuxnetHN docs/Daemons.md"], "attrs": { "RequiredPassword": { "ty": "string" } } },
      "VaultDaemon": { "docs": "保险库 Daemon：需要收集 KeyName 对应钥匙（配合 AddVaultKey / RemoveVaultKey）。", "sources": ["StuxnetHN docs/Daemons.md"], "attrs": { "Name": { "ty": "string" }, "KeyName": { "ty": "string", "required": true }, "MaximumKeys": { "ty": "int" }, "Message": { "ty": "string" } } }
    }
  }
}"#,
};

const ZERODAY: Preset = Preset {
    id: "zerodaytoolkit",
    name: "ZeroDayToolKit",
    docs_url: "https://github.com/prodzpod/ZeroDayToolKit",
    dll_markers: &["zerodaytoolkit", "zeroday", "0dtk"],
    file_markers: &["networks"],
    json: r#"{
  "name": "ZeroDayToolKit",
  "description": "0DTK：IRC 消息/附件条件、文件创建/删除条件、TraceV2 相关条件、事件系统与一组自定义动作。",
  "actions": {
    "SetRAM": { "docs": "设置玩家可用 RAM。", "sources": ["ZeroDayToolKit README"], "attrs": { "ram": { "ty": "number", "required": true } } },
    "RunCommand": { "docs": "在目标机器上执行一条终端命令。", "sources": ["ZeroDayToolKit README"], "attrs": { "command": { "ty": "string", "required": true } } },
    "ResetIRCDelay": { "docs": "重置该节点的 IRC 延迟。", "sources": ["ZeroDayToolKit README"], "attrs": { "target": { "ty": "string", "required": true } } },
    "SetNumberOfChoices": { "docs": "设置交互式 IRC 日志的选项数量。", "sources": ["ZeroDayToolKit README"], "attrs": { "choices": { "ty": "int", "required": true } } },
    "DisableCommand": { "docs": "禁止玩家使用指定终端命令。", "sources": ["ZeroDayToolKit README"], "attrs": { "command": { "ty": "string", "required": true } } },
    "EnableCommand": { "docs": "允许玩家使用指定终端命令。", "sources": ["ZeroDayToolKit README"], "attrs": { "command": { "ty": "string", "required": true } } },
    "EnableStrictLog": { "docs": "让该机器也检测（断）连接日志。", "sources": ["ZeroDayToolKit README"], "attrs": { "targetComp": { "ty": "string", "required": true } } },
    "DisableStrictLog": { "docs": "关闭该机器的严格日志检测。", "sources": ["ZeroDayToolKit README"], "attrs": { "targetComp": { "ty": "string", "required": true } } },
    "SendEvent": { "docs": "发送事件信号，触发所有匹配的 OnEvent。", "sources": ["ZeroDayToolKit README"], "attrs": { "signal": { "ty": "string", "required": true } } }
  },
  "conditions": {
    "OnIRCMessageAny": { "docs": "IRC 收到任意消息时触发。", "sources": ["ZeroDayToolKit README"], "attrs": { "target": { "ty": "string" }, "user": { "ty": "string" }, "notUser": { "ty": "string" }, "minDelay": { "ty": "number" }, "maxDelay": { "ty": "number" }, "requiredFlags": { "ty": "string" }, "doesNotHaveFlags": { "ty": "string" } } },
    "OnIRCMessage": { "docs": "IRC 出现指定词时触发（支持 & 与 |）。", "sources": ["ZeroDayToolKit README"], "attrs": { "target": { "ty": "string" }, "user": { "ty": "string" }, "notUser": { "ty": "string" }, "minDelay": { "ty": "number" }, "maxDelay": { "ty": "number" }, "requiredFlags": { "ty": "string" }, "doesNotHaveFlags": { "ty": "string" }, "word": { "ty": "string", "required": true } } },
    "OnIRCMessageTone": { "docs": "IRC 出现指定语气（no/yes/help/hey/1-10）时触发。", "sources": ["ZeroDayToolKit README"], "attrs": { "target": { "ty": "string" }, "user": { "ty": "string" }, "notUser": { "ty": "string" }, "minDelay": { "ty": "number" }, "maxDelay": { "ty": "number" }, "requiredFlags": { "ty": "string" }, "doesNotHaveFlags": { "ty": "string" }, "tone": { "ty": "string", "required": true } } },
    "OnIRCAttachment": { "docs": "IRC 消息是附件时触发。", "sources": ["ZeroDayToolKit README"], "attrs": { "target": { "ty": "string" }, "user": { "ty": "string" }, "notUser": { "ty": "string" }, "minDelay": { "ty": "number" }, "maxDelay": { "ty": "number" }, "requiredFlags": { "ty": "string" }, "doesNotHaveFlags": { "ty": "string" }, "name": { "ty": "string" } } },
    "OnIRCAttachmentLink": { "docs": "IRC 附件是链接时触发。", "sources": ["ZeroDayToolKit README"], "attrs": { "target": { "ty": "string" }, "user": { "ty": "string" }, "notUser": { "ty": "string" }, "minDelay": { "ty": "number" }, "maxDelay": { "ty": "number" }, "requiredFlags": { "ty": "string" }, "doesNotHaveFlags": { "ty": "string" }, "name": { "ty": "string" }, "ip": { "ty": "string" } } },
    "OnIRCAttachmentAccount": { "docs": "IRC 附件是账户信息时触发。", "sources": ["ZeroDayToolKit README"], "attrs": { "target": { "ty": "string" }, "user": { "ty": "string" }, "notUser": { "ty": "string" }, "minDelay": { "ty": "number" }, "maxDelay": { "ty": "number" }, "requiredFlags": { "ty": "string" }, "doesNotHaveFlags": { "ty": "string" }, "name": { "ty": "string" }, "ip": { "ty": "string" }, "id": { "ty": "string" }, "password": { "ty": "string" } } },
    "OnIRCAttachmentFile": { "docs": "IRC 附件是文件时触发。", "sources": ["ZeroDayToolKit README"], "attrs": { "target": { "ty": "string" }, "user": { "ty": "string" }, "notUser": { "ty": "string" }, "minDelay": { "ty": "number" }, "maxDelay": { "ty": "number" }, "requiredFlags": { "ty": "string" }, "doesNotHaveFlags": { "ty": "string" }, "name": { "ty": "string" }, "content": { "ty": "string" } } },
    "OnFileCreation": { "docs": "指定机器上创建文件时触发。", "sources": ["ZeroDayToolKit README"], "attrs": { "target": { "ty": "string" }, "path": { "ty": "string" }, "name": { "ty": "string" }, "content": { "ty": "string" } } },
    "OnFileDeletion": { "docs": "指定机器上删除文件时触发。", "sources": ["ZeroDayToolKit README"], "attrs": { "target": { "ty": "string" }, "path": { "ty": "string" }, "name": { "ty": "string" }, "content": { "ty": "string" } } },
    "OnCrash": { "docs": "指定机器或网络头节点崩溃时触发。", "sources": ["ZeroDayToolKit README"], "attrs": { "requiredFlags": { "ty": "string" }, "doesNotHaveFlags": { "ty": "string" }, "targetComp": { "ty": "string" }, "targetNetwork": { "ty": "string" } } },
    "OnReboot": { "docs": "指定机器或网络头节点重启时触发。", "sources": ["ZeroDayToolKit README"], "attrs": { "requiredFlags": { "ty": "string" }, "doesNotHaveFlags": { "ty": "string" }, "targetComp": { "ty": "string" }, "targetNetwork": { "ty": "string" } } },
    "OnRebootCompleted": { "docs": "网络 Retrace 计时结束时触发。", "sources": ["ZeroDayToolKit README"], "attrs": { "requiredFlags": { "ty": "string" }, "doesNotHaveFlags": { "ty": "string" }, "targetNetwork": { "ty": "string" }, "RequireLogsOnSource": { "ty": "bool" }, "RequireSourceIntact": { "ty": "bool" } } },
    "OnHostileActionTaken": { "docs": "玩家对指定机器/网络采取敌对动作时触发。", "sources": ["ZeroDayToolKit README"], "attrs": { "requiredFlags": { "ty": "string" }, "doesNotHaveFlags": { "ty": "string" }, "targetComp": { "ty": "string" }, "targetNetwork": { "ty": "string" } } },
    "OnEvent": { "docs": "收到 SendEvent 发出的同名信号时触发。", "sources": ["ZeroDayToolKit README"], "attrs": { "signal": { "ty": "string", "required": true } } }
  }
}"#,
};

/// `Plugins` 下最多枚举的层数。
const MAX_PLUGIN_DEPTH: usize = 4;

/// 扫描工程根目录，返回命中的内置预设。
pub fn detect(root: &Path) -> Vec<ActivePreset> {
    let mut found: Vec<ActivePreset> = Vec::new();
    let plugins = root.join("Plugins");
    let mut names: Vec<(String, String)> = Vec::new();
    collect_names(&plugins, 0, &mut names);
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str() {
                names.push((name.to_lowercase(), name.to_string()));
            }
        }
    }

    for preset in PRESETS {
        if found.iter().any(|p| p.id == preset.id) {
            continue;
        }
        let hit = names.iter().find(|(lower, _)| {
            preset.dll_markers.iter().any(|m| lower.contains(m))
                || preset.file_markers.iter().any(|m| lower.contains(m))
        });
        if let Some((_, original)) = hit {
            found.push(ActivePreset {
                id: preset.id.to_string(),
                name: preset.name.to_string(),
                reason: original.clone(),
            });
        }
    }
    found
}

fn collect_names(dir: &Path, depth: usize, out: &mut Vec<(String, String)>) {
    if depth > MAX_PLUGIN_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            out.push((name.to_lowercase(), format!("Plugins/{name}")));
        }
        if path.is_dir() {
            collect_names(&path, depth + 1, out);
        }
    }
}

/// 把命中的预设合并进 `base`（预设在前，调用方随后可再叠自定义覆盖层）。
pub fn merge_presets(base: &Schema, active: &[ActivePreset]) -> Schema {
    let mut schema = base.clone();
    for item in active {
        if let Some(preset) = PRESETS.iter().find(|p| p.id == item.id) {
            schema = schema.with_overlay(&preset.overlay());
        }
    }
    schema
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_presets_parse_and_merge() {
        let active: Vec<ActivePreset> = PRESETS
            .iter()
            .map(|p| ActivePreset {
                id: p.id.into(),
                name: p.name.into(),
                reason: format!("Plugins/{}.dll", p.name),
            })
            .collect();
        let schema = merge_presets(&Schema::embedded(), &active);
        assert!(schema.is_registered_action("PlaySound"));
        assert!(schema.is_registered_action("AttackAircraft"));
        assert!(schema.is_known_node_tag("FlightDaemon"));
        assert!(schema.is_registered_action("ShowChapterTitle"));
        assert!(schema.is_registered_condition("HasFlagsStx"));
        assert!(schema.is_known_node_tag("VaultDaemon"));
        assert!(schema.is_registered_action("SetRAM"));
        assert!(schema.is_registered_condition("OnIRCMessageTone"));
        assert_eq!(schema.actions["PlaySound"].attrs["Path"].ty, "string");
        assert!(schema.actions["PlaySound"].attrs["Path"].required);
        // 预设之间不冲突，内置规则不受影响
        assert!(!Schema::embedded().is_registered_action("PlaySound"));
        assert!(!Schema::embedded().is_registered_action("SetRAM"));
        assert!(!Schema::embedded().is_registered_condition("OnEvent"));
    }

    #[test]
    fn detect_finds_plugin_dll_by_name() {
        let dir = std::env::temp_dir().join(format!("hnx-preset-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Plugins")).unwrap();
        std::fs::write(dir.join("Plugins").join("KernelExtensions.dll"), b"x").unwrap();
        let found = detect(&dir);
        assert!(found.iter().any(|p| p.id == "kernelextensions"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
