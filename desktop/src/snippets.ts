/** 内置 XML 模板片段库（结构对齐 rules/SCHEMA.json）。 */

export interface SnippetDef {
  id: string;
  category: "节点" | "任务" | "邮件" | "动作与条件" | "内置";
  title: string;
  description: string;
  body: string;
}

export const SNIPPETS: SnippetDef[] = [
  {
    id: "node-file",
    category: "节点",
    title: "文本文件",
    description: "在节点 home 目录放一个可下载/查看的文本文件（内容直接写元素正文）。",
    body: `<file path="home" name="notes.txt">Put your file content here.</file>`,
  },
  {
    id: "node-account",
    category: "节点",
    title: "用户账户",
    description: "带用户名、密码与权限类型的账户（type 0=普通，1=管理员）。",
    body: `<account username="guest" password="password" type="0" />`,
  },
  {
    id: "node-messageboard",
    category: "节点",
    title: "留言板",
    description: "带名称的节点留言板。",
    body: `<messageBoard name="Message Board" />`,
  },
  {
    id: "node-firewall",
    category: "节点",
    title: "防火墙 / 代理 / 追踪",
    description: "常用安全防护标签合集。",
    body: `<firewall time="1.5" />
<proxy time="2" />
<trace time="3" />`,
  },
  {
    id: "node-link",
    category: "节点",
    title: "网络连接",
    description: "单向 link 与双向 dlink（target 填对方节点 id）。",
    body: `<link target="otherComp" />
<dlink target="anotherComp" />`,
  },
  {
    id: "mission-basic",
    category: "任务",
    title: "完整任务骨架",
    description: "包含目标、开始/结束动作、下一任务与邮件。",
    body: `<mission id="myMission">
  <goals>
    <goal type="hasflag" flag="my_mission_started" />
    <goal type="getadmin" comp="targetComp" />
  </goals>
  <missionStart val="1">addFlags:my_mission_started</missionStart>
  <missionEnd val="1">addFlags:my_mission_complete</missionEnd>
  <nextMission IsSilent="false">NONE</nextMission>
  <email>
    <sender>sender@example.com</sender>
    <subject>New Contract</subject>
    <body>Access the target node and gain admin.</body>
  </email>
</mission>`,
  },
  {
    id: "mission-goals",
    category: "任务",
    title: "常用目标合集",
    description: "下载文件、获取管理员、发送邮件、打标记等目标。",
    body: `<goals>
  <goal type="filedownload" file="secret.txt" target="targetComp" />
  <goal type="getadmin" comp="targetComp" />
  <goal type="sendemail" mail="contact@example.com" subject="Done" />
  <goal type="hasflag" flag="custom_flag" />
</goals>`,
  },
  {
    id: "mission-email",
    category: "邮件",
    title: "任务邮件",
    description: "任务内嵌邮件（发件人、主题、正文）。",
    body: `<email>
  <sender>handler@example.com</sender>
  <subject>Briefing</subject>
  <body>Your message goes here.</body>
</email>`,
  },
  {
    id: "action-instantly",
    category: "动作与条件",
    title: "Instantly 触发器",
    description: "加载后立即执行的一组动作。",
    body: `<ConditionalActions>
  <Instantly>
    <LoadMission MissionFilepath="Missions/Mission-Start.xml" />
  </Instantly>
</ConditionalActions>`,
  },
  {
    id: "action-onconnect",
    category: "动作与条件",
    title: "OnConnect 触发器",
    description: "玩家连接到指定节点时执行动作（TargetComp 可留空或填节点 id）。",
    body: `<OnConnect>
  <GivePlayerUserAccount TargetComp="targetComp" Username="guest" />
</OnConnect>`,
  },
  {
    id: "condition-hasflags",
    category: "动作与条件",
    title: "HasFlags 条件",
    description: "玩家拥有指定标记时触发（NeedsAll=true 表示全部满足）。",
    body: `<HasFlags NeedsAll="true">
  <RequiredFlags>flag_a</RequiredFlags>
  <RequiredFlags>flag_b</RequiredFlags>
  <Actions>
    <HideNode TargetComp="targetComp" />
  </Actions>
</HasFlags>`,
  },
  {
    id: "action-missions",
    category: "动作与条件",
    title: "任务发布与递送动作",
    description: "发布任务到 Hub，或从 Hub 移除任务。",
    body: `<AddMissionToHubServer MissionFilepath="Missions/Mission-Start.xml" TargetComp="hubComp" AssignmentTag="main" />
<RemoveMissionFromHubServer MissionFilepath="Missions/Mission-Start.xml" />`,
  },
  {
    id: "action-fileops",
    category: "动作与条件",
    title: "文件与节点操作",
    description: "写入文件、删除文件、隐藏节点、切换主题。",
    body: `<AppendToFile TargetComp="targetComp" TargetFolderpath="home" TargetFilename="notes.txt">appended line</AppendToFile>
<AddAsset FileName="payload.txt" FileContents="data" TargetComp="targetComp" TargetFolderpath="home" />
<HideNode TargetComp="targetComp" />
<SwitchToTheme ThemePathOrName="Themes/MyTheme.xml" FlickerInDuration="0.5" />`,
  },
  {
    id: "builtin-exe-file",
    category: "内置",
    title: "内置程序文件（节点 bin）",
    description: "把游戏自带 exe 放到节点上：文件名用内置名，内容写 #占位符#，加载时由游戏替换成真实程序数据。",
    body: `<file path="bin" name="SSHCrack.exe">#SSH_CRACK#</file>
<file path="bin" name="FTPBounce.exe">#FTP_CRACK#</file>
<file path="bin" name="WebServerWorm.exe">#WEB_CRACK#</file>`,
  },
  {
    id: "builtin-theme-changer",
    category: "内置",
    title: "主题切换器与主题数据",
    description: "在节点放 themechanger.exe，并把内置主题数据写成文件（#GREEN_THEME# 等）。",
    body: `<file path="bin" name="themechanger.exe">#THEMECHANGER_EXE#</file>
<file path="home" name="HackerGreen.txt">#GREEN_THEME#</file>`,
  },
  {
    id: "builtin-customthemefile",
    category: "内置",
    title: "节点自定义主题文件（customthemefile）",
    description: "给节点挂一个自定义主题：themePath 指向扩展内主题文件，游戏自动生成对应虚拟文件。",
    body: `<customthemefile path="home" name="Custom_x-server.sys" themePath="Themes/MyTheme.xml" />`,
  },
  {
    id: "builtin-addasset",
    category: "内置",
    title: "AddAsset 投放内置程序",
    description: "用条件动作把内置 exe 直接投放到目标节点（FileContents 写 #占位符#）。",
    body: `<AddAsset TargetComp="targetComp" TargetFolderpath="bin" FileName="SSHCrack.exe" FileContents="#SSH_CRACK#" />
<AddAsset TargetComp="targetComp" TargetFolderpath="home" FileName="payload.txt" FileContents="data" />`,
  },
];
