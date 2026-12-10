; AwaCast Desktop NSIS Installer Script (MUI2, English + Simplified Chinese)
; Build with:
;   makensis /DAPP_VERSION=1.1.0 /DRELEASE_DIR="..\desktop\build\windows\x64\runner\Release" /DOUT_FILE="..\dist\AwaCast-v1.1.0-windows-x86_64-setup.exe" "packaging\awacast-desktop.nsi"

Unicode true
!include "MUI2.nsh"
!include "x64.nsh"
!include "LogicLib.nsh"

!ifndef APP_NAME
  !define APP_NAME "AwaCast"
!endif
!ifndef APP_PUBLISHER
  !define APP_PUBLISHER "AwaCast"
!endif
!ifndef APP_VERSION
  !define APP_VERSION "1.1.0"
!endif
!ifndef RELEASE_DIR
  !define RELEASE_DIR "..\desktop\build\windows\x64\runner\Release"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "..\dist\AwaCast-v${APP_VERSION}-windows-x86_64-setup.exe"
!endif

!define APP_EXE "awacast-desktop.exe"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\AwaCast"
!define FW_RULE_NAME "AwaCast MediaMTX Ingest"

Name "${APP_NAME} ${APP_VERSION}"
OutFile "${OUT_FILE}"
InstallDir "$PROGRAMFILES64\AwaCast"
InstallDirRegKey HKLM "${UNINSTALL_KEY}" "InstallLocation"
RequestExecutionLevel admin
SetCompressor /SOLID lzma
SetCompressorDictSize 64

; Modern UI configuration
!define MUI_ICON "..\desktop\windows\runner\resources\app_icon.ico"
!define MUI_UNICON "..\desktop\windows\runner\resources\app_icon.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

; Languages (Simplified Chinese + English)
!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "English"

LangString DESC_SecCore ${LANG_SIMPCHINESE} "安装 AwaCast 主程序、FFmpeg 9.1 运行时、MediaMTX 极速收流网关、ADB 工具并注册 DirectShow + Win11 原生虚拟摄像头组件。"
LangString DESC_SecCore ${LANG_ENGLISH} "Install AwaCast, FFmpeg 9.1 runtime, MediaMTX ingest gateway, ADB tools, and register DirectShow + Win11 Media Foundation virtual camera components."
LangString DESC_SecFirewall ${LANG_SIMPCHINESE} "为 mediamtx.exe 添加专用网络 Windows 防火墙入站放行规则，确保手机端 SRT / WebRTC (WHIP) UDP 媒体流不被拦截。"
LangString DESC_SecFirewall ${LANG_ENGLISH} "Add Windows Firewall inbound allow rule (Private profile) for mediamtx.exe so phone SRT / WebRTC (WHIP) UDP media is not blocked."
LangString DESC_SecDesktop ${LANG_SIMPCHINESE} "在桌面创建 AwaCast 快捷方式。"
LangString DESC_SecDesktop ${LANG_ENGLISH} "Create an AwaCast shortcut on the Desktop."
LangString NAME_SecCore ${LANG_SIMPCHINESE} "AwaCast 核心程序与虚拟摄像头 (必选)"
LangString NAME_SecCore ${LANG_ENGLISH} "AwaCast Core & Virtual Camera (Required)"
LangString NAME_SecFirewall ${LANG_SIMPCHINESE} "添加 MediaMTX 防火墙放行规则 (专用网络)"
LangString NAME_SecFirewall ${LANG_ENGLISH} "Add MediaMTX Firewall Rule (Private Network)"
LangString NAME_SecDesktop ${LANG_SIMPCHINESE} "创建桌面快捷方式"
LangString NAME_SecDesktop ${LANG_ENGLISH} "Create Desktop Shortcut"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "AwaCast requires 64-bit Windows."
    Abort
  ${EndIf}
  SetRegView 64
  !insertmacro MUI_LANGDLL_DISPLAY
FunctionEnd

Section "$(NAME_SecCore)" SecCore
  SectionIn RO

  ; Stop running instances cleanly before replacing binaries
  nsExec::ExecToLog 'taskkill /F /IM awacast-desktop.exe'
  nsExec::ExecToLog 'taskkill /F /IM awacast-core.exe'
  nsExec::ExecToLog 'taskkill /F /IM mediamtx.exe'

  SetOutPath "$INSTDIR"
  File /r "${RELEASE_DIR}\*.*"

  ; Register bundled DirectShow & Windows 11 Media Foundation virtual camera COM servers
  IfFileExists "$INSTDIR\awacast-dshow-vcam.dll" 0 +2
    nsExec::ExecToLog 'regsvr32 /s "$INSTDIR\awacast-dshow-vcam.dll"'
  IfFileExists "$INSTDIR\awacast-mf-vcam.dll" 0 +2
    nsExec::ExecToLog 'regsvr32 /s "$INSTDIR\awacast-mf-vcam.dll"'

  ; Start Menu shortcuts
  CreateDirectory "$SMPROGRAMS\${APP_NAME}"
  CreateShortcut "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}"
  CreateShortcut "$SMPROGRAMS\${APP_NAME}\Uninstall ${APP_NAME}.lnk" "$INSTDIR\Uninstall.exe"

  ; Write standard Add/Remove Programs metadata
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "Publisher" "${APP_PUBLISHER}"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE}"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKLM "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINSTALL_KEY}" "NoRepair" 1
SectionEnd

Section "$(NAME_SecFirewall)" SecFirewall
  IfFileExists "$INSTDIR\mediamtx\mediamtx.exe" 0 +3
    nsExec::ExecToLog 'netsh advfirewall firewall delete rule name="${FW_RULE_NAME}"'
    nsExec::ExecToLog 'netsh advfirewall firewall add rule name="${FW_RULE_NAME}" dir=in action=allow program="$INSTDIR\mediamtx\mediamtx.exe" enable=yes profile=private'
SectionEnd

Section "$(NAME_SecDesktop)" SecDesktop
  CreateShortcut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}"
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecCore} $(DESC_SecCore)
  !insertmacro MUI_DESCRIPTION_TEXT ${SecFirewall} $(DESC_SecFirewall)
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} $(DESC_SecDesktop)
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Function un.onInit
  SetRegView 64
FunctionEnd

Section "Uninstall"
  ; Terminate any lingering processes before unregistering & removing files
  nsExec::ExecToLog 'taskkill /F /IM awacast-desktop.exe'
  nsExec::ExecToLog 'taskkill /F /IM awacast-core.exe'
  nsExec::ExecToLog 'taskkill /F /IM mediamtx.exe'

  ; Unregister virtual camera COM servers & remove firewall rule
  IfFileExists "$INSTDIR\awacast-dshow-vcam.dll" 0 +2
    nsExec::ExecToLog 'regsvr32 /u /s "$INSTDIR\awacast-dshow-vcam.dll"'
  IfFileExists "$INSTDIR\awacast-mf-vcam.dll" 0 +2
    nsExec::ExecToLog 'regsvr32 /u /s "$INSTDIR\awacast-mf-vcam.dll"'
  nsExec::ExecToLog 'netsh advfirewall firewall delete rule name="${FW_RULE_NAME}"'

  ; Remove shortcuts, registry keys, and install directory
  Delete "$DESKTOP\${APP_NAME}.lnk"
  RMDir /r "$SMPROGRAMS\${APP_NAME}"
  DeleteRegKey HKLM "${UNINSTALL_KEY}"
  RMDir /r "$INSTDIR"
SectionEnd
