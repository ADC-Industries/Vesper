;; Vesper Cantor | Live's Start menu and desktop shortcuts carry its name ("Vesper Cantor Live":
;; a file name takes no "|"). The installer's product name
;; stays "Vesper Cantor": it names the install folder, the uninstall key (which the installer's
;; own upgrade check reads back, so its DisplayName is left as it is) and, on Linux, the Debian
;; package `vesper-cantor` that the Vesper Launcher and updates follow. Tauri makes the
;; shortcuts as "${PRODUCTNAME}.lnk" (and again on every update); they are renamed after it,
;; and the renamed ones removed with the program.

!define CANTOR_LIVE_NAME "Vesper Cantor Live"
;; The shortcuts' name up to 0.1.1, removed where an update finds them.
!define CANTOR_LIVE_OLD "Cantor Live"

!macro NSIS_HOOK_POSTINSTALL
  Delete "$SMPROGRAMS\${CANTOR_LIVE_OLD}.lnk"
  Delete "$DESKTOP\${CANTOR_LIVE_OLD}.lnk"
  IfFileExists "$SMPROGRAMS\${PRODUCTNAME}.lnk" 0 +3
    Delete "$SMPROGRAMS\${CANTOR_LIVE_NAME}.lnk"
    Rename "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$SMPROGRAMS\${CANTOR_LIVE_NAME}.lnk"
  IfFileExists "$DESKTOP\${PRODUCTNAME}.lnk" 0 +3
    Delete "$DESKTOP\${CANTOR_LIVE_NAME}.lnk"
    Rename "$DESKTOP\${PRODUCTNAME}.lnk" "$DESKTOP\${CANTOR_LIVE_NAME}.lnk"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  Delete "$SMPROGRAMS\${CANTOR_LIVE_NAME}.lnk"
  Delete "$DESKTOP\${CANTOR_LIVE_NAME}.lnk"
!macroend
