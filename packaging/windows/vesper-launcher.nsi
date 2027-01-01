; Vesper Launcher for Windows: installer (NSIS, cross-built on Linux by build-launcher.sh).
;
; Installs the Launcher service (vesper-launcher.exe, run by the scheduled task "Vesper Launcher"
; as SYSTEM from boot: launcher-task.ps1) and its tray icon (vesper-launcher-tray.exe, started
; at every sign-in) into Program Files\Vesper Launcher, creates the local group "idn" (with
; the person signed in at the PC in it) that Vesper's programs share the machine's IDN Node with,
; and allows vesper-launcher.exe through the Windows firewall (on a PC without a Vesper server it
; hosts the IDN Node of the PC's link in its own process). Vesper Camera (camera\): the program
; the tray starts while the camera is on, and the camera's media source idn_camera.dll, registered
; here for the whole PC (Windows' camera service loads it; Windows 11 only, unused before it) and
; unregistered by the uninstaller. No IDN Node program of its own since
; 0.2.0: an idn-node\ folder an earlier version installed is left as it is on upgrade and
; removed by the uninstaller. Its state folder is
; %ProgramData%\Vesper Launcher (launcher.json, the site's Launcher key, kept packages). On its
; own it makes a display box or a control PC; the Vesper server's installer adds the server as
; one of its products (launcher.d\vesper.json). Silent: `/S` (the Launcher's own self-update
; runs it so). Uninstalling keeps the state folder.
;
; makensis -DVERSION=0.1.0 -DSTAGE=<folder with the files> -DOUTFILE=<installer.exe> vesper-launcher.nsi

Unicode true
SetCompressor /SOLID lzma
RequestExecutionLevel admin
ManifestDPIAware true

!ifndef VERSION
  !error "VERSION is not defined"
!endif
!ifndef STAGE
  !error "STAGE is not defined"
!endif
!ifndef OUTFILE
  !error "OUTFILE is not defined"
!endif

!include "MUI2.nsh"
!include "x64.nsh"
!include "LogicLib.nsh"
!include "TextFunc.nsh"

Name "Vesper Launcher"
OutFile "${OUTFILE}"
InstallDir "$PROGRAMFILES64\Vesper Launcher"
BrandingText "Vesper Launcher ${VERSION}"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Vesper Launcher"
VIAddVersionKey "FileDescription" "Vesper Launcher installer"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "MIT OR Apache-2.0"

!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\VesperLauncher"
!define RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"
!define STATE "$APPDATA\Vesper Launcher"

!define MUI_ICON "${STAGE}\vesper-launcher.ico"
!define MUI_UNICON "${STAGE}\vesper-launcher.ico"
!define MUI_FINISHPAGE_TEXT "The Vesper Launcher now runs in the background (scheduled task $\"Vesper Launcher$\" in Task Scheduler, from Windows' start; its log is in %ProgramData%\Vesper Launcher\logs).$\r$\n$\r$\nIts window opens now and is in the Start menu as $\"Vesper Launcher$\"; its tray icon (by the clock, perhaps under ^) starts at every sign-in. The window is also at http://127.0.0.1:5556/ in a browser on this PC."
!insertmacro MUI_PAGE_LICENSE "${STAGE}\licenses\LICENSES.txt"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; The 64-bit PowerShell (Sysnative: this 32-bit installer would otherwise get SysWOW64's).
!define POWERSHELL "$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe"
!macro Task SCRIPT_ARGS
  nsExec::ExecToLog '"${POWERSHELL}" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$INSTDIR\launcher-task.ps1" ${SCRIPT_ARGS}'
  Pop $0
!macroend

; The 64-bit one, as above.
!define REGSVR32 "$WINDIR\Sysnative\regsvr32.exe"
; Deletes the camera's media source; one in use is renamed and deleted at the next restart (which
; nobody has to do now: no "restart" question at the end).
!macro DropCameraSource
  Delete "$INSTDIR\camera\idn_camera.dll"
  ${If} ${FileExists} "$INSTDIR\camera\idn_camera.dll"
    GetTempFileName $R4 "$INSTDIR\camera"
    Delete $R4
    Rename "$INSTDIR\camera\idn_camera.dll" $R4
    Delete /REBOOTOK $R4
    SetRebootFlag false
  ${EndIf}
!macroend

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "Vesper needs 64-bit Windows." /SD IDOK
    SetErrorLevel 2
    Abort
  ${EndIf}
  SetRegView 64
  SetShellVarContext all
  ${If} $INSTDIR == "$PROGRAMFILES64\Vesper Launcher"
    ReadRegStr $R2 HKLM "Software\Vesper\Launcher" "InstallDir"
    ${If} $R2 != ""
      StrCpy $INSTDIR $R2
    ${EndIf}
  ${EndIf}
FunctionEnd

; The installation failed after -Stop: the Launcher that was there runs again.
Function .onInstFailed
  nsExec::ExecToLog '"${POWERSHELL}" -NoProfile -NonInteractive -Command "if (Get-ScheduledTask -TaskName $\'Vesper Launcher$\' -ErrorAction SilentlyContinue) { Enable-ScheduledTask -TaskName $\'Vesper Launcher$\' -ErrorAction SilentlyContinue | Out-Null; Start-ScheduledTask -TaskName $\'Vesper Launcher$\' -ErrorAction SilentlyContinue }"'
  Pop $0
FunctionEnd

Function un.onInit
  SetRegView 64
  SetShellVarContext all
FunctionEnd

; The person signed in at this PC's console (DOMAIN\name), else the installer's own account
; unless that is SYSTEM's (a silent install by the Launcher), else "": on the stack.
Function ConsoleUser
  Push $0
  Push $1
  nsExec::ExecToStack '"${POWERSHELL}" -NoProfile -NonInteractive -Command "(Get-CimInstance Win32_ComputerSystem).UserName"'
  Pop $0
  Pop $1
  ${TrimNewLines} $1 $1
  ${If} $0 != 0
    StrCpy $1 ""
  ${EndIf}
  ${If} $1 == ""
    ReadEnvStr $1 USERNAME
    StrCpy $0 $1 1 -1
    ${If} $0 == "$$"
    ${OrIf} $1 == "SYSTEM"
      StrCpy $1 ""
    ${EndIf}
  ${EndIf}
  Pop $0
  Exch $1
FunctionEnd

Section "Vesper Launcher" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"
  ; An upgrade: the Launcher, the tray icons and the IDN programs an earlier version installed
  ; hold their files. This
  ; version's script ends them (it notes the trays it ends, and -Install starts them again in
  ; their users' sessions).
  ${If} ${FileExists} "$INSTDIR\launcher-task.ps1"
    InitPluginsDir
    File "/oname=$PLUGINSDIR\launcher-task.ps1" "${STAGE}\launcher-task.ps1"
    nsExec::ExecToLog '"${POWERSHELL}" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\launcher-task.ps1" -Stop -Dir "$INSTDIR"'
    Pop $0
    ; It waits for them to exit; one still running holds its files, which a silent File would
    ; skip (keeping the old program): the installation fails instead and the old Launcher runs
    ; again (.onInstFailed).
    ${If} $0 != 0
      MessageBox MB_ICONSTOP "The running Vesper Launcher could not be stopped (code $0). See the details." /SD IDOK
      SetErrorLevel 2
      Abort
    ${EndIf}
  ${EndIf}

  File "${STAGE}\vesper-launcher.exe"
  File "${STAGE}\vesper-launcher-tray.exe"
  File "${STAGE}\WebView2Loader.dll"
  File "${STAGE}\vesper-launcher.ico"
  File "${STAGE}\launcher-task.ps1"
  ; The Launcher's window (its local API serves it from ui\): this version's files only.
  RMDir /r "$INSTDIR\ui"
  SetOutPath "$INSTDIR\ui"
  File /r "${STAGE}\ui\*"
  SetOutPath "$INSTDIR\licenses"
  File /r "${STAGE}\licenses\*"

  ; Vesper Camera. Windows' camera service may still hold the media source of the version before
  ; (a video call is on): that one is moved aside and goes at the next restart.
  SetOutPath "$INSTDIR\camera"
  File "${STAGE}\camera\idn-display.exe"
  !insertmacro DropCameraSource
  File "${STAGE}\camera\idn_camera.dll"
  ExecWait '"${REGSVR32}" /s "$INSTDIR\camera\idn_camera.dll"' $0
  ${If} $0 != 0
    DetailPrint "Vesper Camera could not be registered (code $0): it needs Windows 11."
  ${EndIf}
  SetOutPath "$INSTDIR"

  ; The configuration: the Launcher itself as a product (its self-update). Kept when an admin
  ; edited it; products of their own (the server's launcher.d\vesper.json) come from their
  ; installers. The state folder is made safe first: what another user put there (before an
  ; install, Users may create folders under ProgramData) is renamed `.untrusted`, never kept
  ; as the configuration the SYSTEM task loads.
  !insertmacro Task "-Secure"
  ${If} $0 != 0
    MessageBox MB_ICONSTOP "The Launcher's state folder ${STATE} could not be made safe (code $0). See the details." /SD IDOK
    SetErrorLevel 2
    Abort
  ${EndIf}
  CreateDirectory "${STATE}"
  CreateDirectory "${STATE}\launcher.d"
  SetOutPath "${STATE}"
  SetOverwrite off
  File "${STAGE}\launcher.json"
  SetOverwrite on
  SetOutPath "$INSTDIR"

  ; Firewall: on a PC without a Vesper server the Launcher hosts the IDN Node of the PC's link
  ; in its own process (the apps' IDN media come through it: receiving, discovery (mDNS) and
  ; the site's time (PTP 319/320)); its local API, window and the apps' proxy are on 127.0.0.1
  ; only. One program rule covers it, as Vesper Mosaic's installer does its own. The
  ; "Vesper IDN Node" rules an earlier version made for its idn-node\ folder stay while that
  ; folder does (the uninstaller removes both).
  nsExec::ExecToLog 'netsh advfirewall firewall delete rule name="Vesper Launcher"'
  Pop $0
  nsExec::ExecToLog 'netsh advfirewall firewall add rule name="Vesper Launcher" dir=in action=allow program="$INSTDIR\vesper-launcher.exe" enable=yes profile=any'
  Pop $0

  ; The local group "idn" (the group IDN's own installer uses) that Vesper's programs share the
  ; machine's IDN Node's pipe and memory with: created when missing, with the person signed in
  ; at this PC added when not in it yet (`net` refuses both harmlessly when they are), as the
  ; server's installer does (ConsoleUser: not the installer's own account, which is SYSTEM's
  ; for the Launcher's silent self-update).
  nsExec::ExecToLog 'net.exe localgroup idn /add /comment:"Programs that share the IDN Node"'
  Pop $0
  Call ConsoleUser
  Pop $R3
  ${If} $R3 != ""
    nsExec::ExecToLog 'net.exe localgroup idn "$R3" /add'
    Pop $0
  ${EndIf}

  ; The tray icon at every sign-in, for every user (an icon only: --autostart), and the Start
  ; menu entry that opens its window.
  WriteRegStr HKLM "${RUN_KEY}" "Vesper Launcher" '"$INSTDIR\vesper-launcher-tray.exe" --autostart'
  CreateShortCut "$SMPROGRAMS\Vesper Launcher.lnk" "$INSTDIR\vesper-launcher-tray.exe" "" "$INSTDIR\vesper-launcher.ico" 0 SW_SHOWNORMAL "" "Installs, updates and monitors Vesper on this PC"

  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKLM "Software\Vesper\Launcher" "InstallDir" "$INSTDIR"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayName" "Vesper Launcher"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${UNINST_KEY}" "Publisher" "Vesper"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\vesper-launcher.ico"
  WriteRegStr HKLM "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKLM "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINST_KEY}" "NoRepair" 1

  DetailPrint "Registering the Vesper Launcher scheduled task"
  !insertmacro Task "-Install"
  ${If} $0 != 0
    MessageBox MB_ICONEXCLAMATION "The scheduled task could not be registered (code $0). See the details, or run launcher-task.ps1 -Install from an administrator PowerShell in $INSTDIR." /SD IDOK
    ; A silent install (the Launcher's self-update) must not wait for a click nobody can give,
    ; and must say it failed.
    SetErrorLevel 2
  ${EndIf}

  ; The window now, for the user who installed (not elevated: Explorer starts it, as from the
  ; Start menu). Not on a silent install (the Launcher's own self-update): -Install has already
  ; started the trays it ended again.
  ${IfNot} ${Silent}
    Exec '"$WINDIR\explorer.exe" "$INSTDIR\vesper-launcher-tray.exe"'
  ${EndIf}
SectionEnd

Section "Uninstall"
  ; An idn-node\ folder an earlier version installed goes, with its firewall rules (no Node
  ; service ran from it: no such display box was ever deployed).
  ${If} ${FileExists} "$INSTDIR\launcher-task.ps1"
    !insertmacro Task "-Remove"
  ${EndIf}
  nsExec::ExecToLog 'netsh advfirewall firewall delete rule name="Vesper IDN Node"'
  Pop $0
  nsExec::ExecToLog 'netsh advfirewall firewall delete rule name="Vesper Launcher"'
  Pop $0
  DeleteRegValue HKLM "${RUN_KEY}" "Vesper Launcher"
  Delete "$SMPROGRAMS\Vesper Launcher.lnk"

  ExecWait '"${REGSVR32}" /u /s "$INSTDIR\camera\idn_camera.dll"' $0
  !insertmacro DropCameraSource
  RMDir /r /REBOOTOK "$INSTDIR\camera"
  SetRebootFlag false

  Delete "$INSTDIR\vesper-launcher.exe"
  Delete "$INSTDIR\vesper-launcher-tray.exe"
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\vesper-launcher.ico"
  Delete "$INSTDIR\launcher-task.ps1"
  RMDir /r "$INSTDIR\idn-node"
  RMDir /r "$INSTDIR\ui"
  RMDir /r "$INSTDIR\licenses"
  Delete "$INSTDIR\uninstall.exe"
  RMDir /REBOOTOK "$INSTDIR"
  SetRebootFlag false

  DeleteRegKey HKLM "${UNINST_KEY}"
  DeleteRegKey HKLM "Software\Vesper\Launcher"
  DeleteRegKey /ifempty HKLM "Software\Vesper"
  ; %ProgramData%\Vesper Launcher (its configuration, the site's key, kept packages) is kept.
SectionEnd
