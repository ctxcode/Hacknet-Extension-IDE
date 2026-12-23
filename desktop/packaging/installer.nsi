; HNX Studio 安装包脚本（NSIS 3）。
; 编译示例（在 desktop 目录）：
;   makensis /DSOURCE_DIR="..\..\hnx-studio-release" /DOUTPUT_DIR="..\..\hnx-studio-release" /DICON_FILE="src-tauri\icons\icon.ico" packaging\installer.nsi

Unicode true
!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"

!define APP_NAME "HNX Studio"
!define APP_VERSION "26.12.23"
!define APP_PUBLISHER "HNX Studio"
!define APP_EXE "HNX Studio.exe"
!define APP_ID "HNXStudio"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_ID}"

!ifndef SOURCE_DIR
  !define SOURCE_DIR "."
!endif
!ifndef OUTPUT_DIR
  !define OUTPUT_DIR "."
!endif

Name "${APP_NAME}"
OutFile "${OUTPUT_DIR}\HNX-Studio-${APP_VERSION}-setup.exe"
InstallDir "$LOCALAPPDATA\Programs\HNX Studio"
InstallDirRegKey HKCU "${UNINSTALL_KEY}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ShowInstDetails show
ShowUninstDetails show

VIProductVersion "26.12.23.0"
VIAddVersionKey /LANG=2052 "ProductName" "${APP_NAME}"
VIAddVersionKey /LANG=2052 "FileDescription" "HNX Studio 安装程序"
VIAddVersionKey /LANG=2052 "FileVersion" "${APP_VERSION}"
VIAddVersionKey /LANG=2052 "ProductVersion" "${APP_VERSION}"
VIAddVersionKey /LANG=2052 "CompanyName" "${APP_PUBLISHER}"
VIAddVersionKey /LANG=2052 "LegalCopyright" "${APP_PUBLISHER}"

!define MUI_ABORTWARNING
!ifdef ICON_FILE
  !define MUI_ICON "${ICON_FILE}"
  !define MUI_UNICON "${ICON_FILE}"
!endif

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "English"

; ----------------------------- 升级前处理（先卸后装）
;
; 行为：
;   1. 从注册表读取上一次的安装目录（没有记录时看默认目录）；
;   2. 先用 taskkill 强制结束正在运行的主程序（只按映像名结束，安装程序不受影响）；
;   3. 找到旧的 uninstall.exe 就静默卸载：`_?=$0` 不能加引号 —— NSIS 把
;      `_?=` 之后的整行当路径，加引号会把引号算进路径，卸载器会返回 2 且什么都不删；
;   4. 校验主程序是否真的删掉了，没删掉就手动清理；再补删 uninstall.exe / vendor；
;   5. 把 $INSTDIR 固定为原安装目录，然后才进入安装。

Function .onInit
  ; 上一次的安装目录：优先注册表，其次看默认目录下有没有主程序
  ReadRegStr $0 HKCU "${UNINSTALL_KEY}" "InstallLocation"
  ${If} $0 == ""
    ${If} ${FileExists} "$INSTDIR\${APP_EXE}"
      StrCpy $0 "$INSTDIR"
    ${EndIf}
  ${EndIf}

  ${If} $0 == ""
    Goto upgrade_done
  ${EndIf}

  ; 只处理确实存在安装痕迹的目录
  ${IfNot} ${FileExists} "$0\${APP_EXE}"
    ${AndIfNot} ${FileExists} "$0\uninstall.exe"
      Goto upgrade_done
  ${EndIf}

  DetailPrint "检测到已安装版本：$0"
  DetailPrint "正在结束正在运行的 ${APP_NAME}（安装程序不受影响）…"
  ; /F 强制结束；只按主程序映像名匹配，避免误杀安装程序
  nsExec::Exec 'taskkill /F /IM "${APP_EXE}"'
  Pop $1
  Sleep 500

  ${If} ${FileExists} "$0\uninstall.exe"
    DetailPrint "正在静默卸载旧版本…"
    ExecWait '"$0\uninstall.exe" /S _?=$0' $2
    DetailPrint "旧版本卸载程序返回码：$2"
    Sleep 600
  ${EndIf}

  ; 校验卸载结果：主程序还在就手动清理，保证真的「卸干净」再装
  ${If} ${FileExists} "$0\${APP_EXE}"
    DetailPrint "旧版本未能自动卸载，改为手动清理：$0"
    Delete "$0\${APP_EXE}"
    RMDir /r "$0\vendor"
  ${EndIf}
  ; 卸载器在 _?= 模式下删不掉自己，这里统一补删，随后由本安装包重新写入
  Delete "$0\uninstall.exe"
  RMDir "$0"

  ; 装回原目录
  StrCpy $INSTDIR "$0"

upgrade_done:
FunctionEnd

; ----------------------------- Sections

Section "HNX Studio 主程序" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"
  SetOverwrite on
  File "${SOURCE_DIR}\${APP_EXE}"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "${APP_PUBLISHER}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1

  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" "$0"
SectionEnd

Section "开始菜单快捷方式" SecStartMenu
  CreateDirectory "$SMPROGRAMS\HNX Studio"
  CreateShortcut "$SMPROGRAMS\HNX Studio\HNX Studio.lnk" "$INSTDIR\${APP_EXE}"
  CreateShortcut "$SMPROGRAMS\HNX Studio\卸载 HNX Studio.lnk" "$INSTDIR\uninstall.exe"
SectionEnd

Section "Pathfinder 离线安装包" SecVendor
  SetOutPath "$INSTDIR\vendor"
  SetOverwrite on
  File "${SOURCE_DIR}\vendor\Pathfinder.Release.zip"
  File "${SOURCE_DIR}\vendor\Pathfinder-LICENSE.txt"
  File "${SOURCE_DIR}\vendor\README.txt"
SectionEnd

Section "桌面快捷方式" SecDesktop
  CreateShortcut "$DESKTOP\HNX Studio.lnk" "$INSTDIR\${APP_EXE}"
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecMain} "HNX Studio 主程序（必需）。"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecVendor} "随程序携带 Pathfinder 离线安装包（约 1.2 MB，MIT），安装 Pathfinder 时无需联网。"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecStartMenu} "在开始菜单创建 HNX Studio 文件夹与快捷方式。"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "在桌面创建 HNX Studio 快捷方式。"
!insertmacro MUI_FUNCTION_DESCRIPTION_END

; ----------------------------- Uninstall

Section "Uninstall"
  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\uninstall.exe"
  RMDir /r "$INSTDIR\vendor"
  RMDir "$INSTDIR"

  Delete "$DESKTOP\HNX Studio.lnk"
  Delete "$SMPROGRAMS\HNX Studio\HNX Studio.lnk"
  Delete "$SMPROGRAMS\HNX Studio\卸载 HNX Studio.lnk"
  RMDir "$SMPROGRAMS\HNX Studio"

  DeleteRegKey HKCU "${UNINSTALL_KEY}"
SectionEnd
