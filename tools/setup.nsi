Unicode true
!include "MUI2.nsh"
!include "x64.nsh"
!define APP "星团"
!ifndef VERSION
!define VERSION "0.5.2"
!endif
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Xingtuan"
!define MUI_ICON "..\icons\icon.ico"
!define MUI_UNICON "..\icons\icon.ico"
Name "星团"
OutFile "..\dist\${VERSION}\星团_${VERSION}_x64-setup.exe"
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\Xingtuan"
InstallDirRegKey HKCU "${KEY}" "InstallLocation"
SetCompressor /SOLID lzma
SetCompressorDictSize 8
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "星团"
VIAddVersionKey "FileDescription" "星团安装程序"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "星团"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "星团需要 64 位 Windows 系统。"
    Abort
  ${EndIf}
FunctionEnd

Section
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  File "..\target\release\Xingtuan.exe"
  WriteUninstaller "$INSTDIR\Uninstall-Xingtuan.exe"
  CreateShortcut "$SMPROGRAMS\星团.lnk" "$INSTDIR\Xingtuan.exe" "" "$INSTDIR\Xingtuan.exe" 0
  CreateShortcut "$DESKTOP\星团.lnk" "$INSTDIR\Xingtuan.exe" "" "$INSTDIR\Xingtuan.exe" 0
  WriteRegStr HKCU "${KEY}" "DisplayName" "${APP}"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\Xingtuan.exe,0"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\Uninstall-Xingtuan.exe"'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  SetShellVarContext current
  ClearErrors
  Delete "$INSTDIR\Xingtuan.exe"
  IfErrors 0 +3
  MessageBox MB_OK|MB_ICONEXCLAMATION "请先右键托盘中的星团图标并退出，然后重试卸载。"
  Abort
  Delete "$SMPROGRAMS\星团.lnk"
  Delete "$DESKTOP\星团.lnk"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Xingtuan"
  DeleteRegKey HKCU "${KEY}"
  Delete "$INSTDIR\Uninstall-Xingtuan.exe"
  RMDir "$INSTDIR"
SectionEnd
