; Vesper Oriel's hooks into Tauri's NSIS installer (tauri.conf.json,
; bundle.windows.nsis.installerHooks).
;
; The installer installs per machine (Program Files, for every Windows account). Test builds
; before the first release installed per user (%LOCALAPPDATA%\Vesper Oriel, the account's own
; Start menu). Such an install is found under the installing account's HKCU and removed before
; the new files are copied, so the account doesn't keep a second, older Oriel in its Start menu.
; Its settings live in the account's own app-data folder (named by the app's identifier) and are
; kept. A per-user install of another account (when elevating with a different administrator's
; password) isn't seen: that account removes it in Settings > Apps.
;
; This runs elevated, and both the HKCU value and the per-user folder can be written without
; admin rights. So nothing from there is ever run (the old uninstall.exe could be anyone's):
; the hook removes what Tauri's per-user install put there itself, by name, and only when the
; value names the account's own per-user folder for this product, and that folder isn't a link
; to somewhere else. Oriel has no resources or sidecars: the install is its program, the
; WebView2 loader the GNU build puts beside it, and its uninstaller.

!include "FileFunc.nsh"

!macro NSIS_HOOK_PREINSTALL
  Push $R7
  Push $R8
  Push $R9
  ReadRegStr $R8 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCTNAME}" "InstallLocation"
  ; Written quoted ("C:\...\Vesper Oriel").
  StrCpy $R9 $R8 1
  ${If} $R9 == '"'
    StrCpy $R8 $R8 -1 1
  ${EndIf}
  ${If} $R8 != ""
    ; Where a per-user install of this product goes, for the installing account.
    SetShellVarContext current
    StrCpy $R7 "$LOCALAPPDATA\${PRODUCTNAME}"
    SetShellVarContext all
    ${If} $R8 == $R7
    ${AndIf} $R8 != $INSTDIR
      DetailPrint "Removing the earlier per-user install in $R8 (its settings are kept)"
      ${If} ${FileExists} "$R8\*.*"
        ${GetFileAttributes} "$R8" "REPARSE_POINT" $R9
        ${If} $R9 == "0"
          Delete "$R8\${MAINBINARYNAME}.exe"
          Delete "$R8\WebView2Loader.dll"
          Delete "$R8\uninstall.exe"
          RMDir "$R8"
        ${Else}
          DetailPrint "$R8 is a link to another folder: its files are left alone"
        ${EndIf}
      ${EndIf}
      SetShellVarContext current
      Delete "$SMPROGRAMS\${PRODUCTNAME}.lnk"
      Delete "$DESKTOP\${PRODUCTNAME}.lnk"
      SetShellVarContext all
      DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCTNAME}"
    ${Else}
      DetailPrint "An earlier install is listed in $R8, not where a per-user install goes: left alone"
    ${EndIf}
  ${EndIf}
  Pop $R9
  Pop $R8
  Pop $R7
!macroend
