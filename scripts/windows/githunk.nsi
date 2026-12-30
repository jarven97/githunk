; GitHunk all-users installer. Compiled by scripts/bundle-windows.sh.
Unicode true
!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"

!ifndef VERSION
  !define VERSION "0.0.0"
!endif
!ifndef VERSIONQUAD
  !define VERSIONQUAD "0.0.0.0"
!endif
!ifndef BIN
  !error "BIN is required"
!endif
!ifndef ICON
  !define ICON "..\..\assets\githunk.ico"
!endif
!ifndef LICENSE
  !define LICENSE "..\..\LICENSE"
!endif
!ifndef THEMES_DIR
  !define THEMES_DIR "..\..\crates\theme\builtin"
!endif
!ifndef OUT
  !define OUT "GitHunk-setup.exe"
!endif

Name "GitHunk"
OutFile "${OUT}"
InstallDir "$PROGRAMFILES64\GitHunk"
RequestExecutionLevel admin
SetCompressor /SOLID lzma
BrandingText "GitHunk"
VIProductVersion "${VERSIONQUAD}"
VIAddVersionKey "ProductName" "GitHunk"
VIAddVersionKey "FileDescription" "GitHunk setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "Apache-2.0"
!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "SimpChinese"

LangString DESC_Main ${LANG_ENGLISH} "GitHunk application (required)."
LangString DESC_Main ${LANG_SIMPCHINESE} "GitHunk 主程序（必需）。"
LangString DESC_Desktop ${LANG_ENGLISH} "Create a desktop shortcut."
LangString DESC_Desktop ${LANG_SIMPCHINESE} "创建桌面快捷方式。"
LangString MSG_RUNNING ${LANG_ENGLISH} "GitHunk is running. Setup must close it to continue."
LangString MSG_RUNNING ${LANG_SIMPCHINESE} "GitHunk 正在运行，需要先关闭才能继续。"

!macro EnsureGitHunkClosed
  nsExec::ExecToStack '"$SYSDIR\tasklist.exe" /FI "IMAGENAME eq GitHunk.exe" /NH /FO CSV'
  Pop $0
  Pop $1
  StrCpy $2 $1 1
  ${If} $2 == '"'
    ; Silent runs are in-app updates and must not prompt.
    ${IfNot} ${Silent}
      MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION "$(MSG_RUNNING)" /SD IDOK IDOK +2
      Abort
    ${EndIf}
    nsExec::Exec '"$SYSDIR\taskkill.exe" /IM GitHunk.exe /F'
    Pop $0
    Sleep 800
  ${EndIf}
!macroend

Function .onInit
  SetRegView 64
  ReadRegStr $0 HKLM "Software\GitHunk" "InstallDir"
  ${If} $0 != ""
    StrCpy $INSTDIR $0
  ${EndIf}
  !insertmacro EnsureGitHunkClosed
FunctionEnd
Function un.onInit
  SetRegView 64
  !insertmacro EnsureGitHunkClosed
FunctionEnd

Section "GitHunk" SecMain
  SectionIn RO
  SetShellVarContext all
  SetRegView 64
  SetOutPath "$INSTDIR"
  File "/oname=GitHunk.exe" "${BIN}"
  File "/oname=GitHunk.ico" "${ICON}"
  File "/oname=LICENSE.txt" "${LICENSE}"
  SetOutPath "$INSTDIR\themes"
  File /r "${THEMES_DIR}\*.*"
  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateDirectory "$SMPROGRAMS\GitHunk"
  CreateShortcut "$SMPROGRAMS\GitHunk\GitHunk.lnk" "$INSTDIR\GitHunk.exe" "" "$INSTDIR\GitHunk.exe" 0
  CreateShortcut "$SMPROGRAMS\GitHunk\Uninstall GitHunk.lnk" "$INSTDIR\uninstall.exe"
  WriteRegStr HKLM "Software\GitHunk" "InstallDir" "$INSTDIR"
  !define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\GitHunk"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "DisplayName" "GitHunk"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "Publisher" "GitHunk"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\GitHunk.ico"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKLM "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKLM "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINSTALL_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKLM "${UNINSTALL_KEY}" "EstimatedSize" $0
SectionEnd

Section "Desktop shortcut" SecDesktop
  IfSilent desktop_done
  SetShellVarContext all
  CreateShortcut "$DESKTOP\GitHunk.lnk" "$INSTDIR\GitHunk.exe" "" "$INSTDIR\GitHunk.exe" 0
  desktop_done:
SectionEnd
!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
!insertmacro MUI_DESCRIPTION_TEXT ${SecMain} $(DESC_Main)
!insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} $(DESC_Desktop)
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  SetShellVarContext all
  SetRegView 64
  Delete "$INSTDIR\GitHunk.exe"
  Delete "$INSTDIR\GitHunk.ico"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\uninstall.exe"
  RMDir /r "$INSTDIR\themes"
  RMDir "$INSTDIR"
  Delete "$DESKTOP\GitHunk.lnk"
  Delete "$SMPROGRAMS\GitHunk\GitHunk.lnk"
  Delete "$SMPROGRAMS\GitHunk\Uninstall GitHunk.lnk"
  RMDir "$SMPROGRAMS\GitHunk"
  DeleteRegKey HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\GitHunk"
  DeleteRegKey HKLM "Software\GitHunk"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "GitHunk"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" "GitHunk"
SectionEnd
