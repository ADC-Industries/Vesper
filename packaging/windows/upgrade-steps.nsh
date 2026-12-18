; Steps the server's and Vesper Mosaic Display's installers share to replace a running program
; (included by vesper-server.nsi and vesper-mosaic-display.nsi, after LogicLib, FileFunc,
; TextFunc and WordFunc). An upgrade:
;  1. stops the program with THIS installer's task script (from its temporary folder, -Stop
;     -Dir), not the installed one: an old script that didn't wait for the program to exit is
;     what left 0.4.3's vesper.exe in place (its silent File skipped the file it couldn't
;     write, and the old server came back). The script waits up to 30 s and fails when the
;     program still runs;
;  2. checks that the old program and the DLLs in its folder can be replaced (opened for
;     writing with no sharing: refused while a program runs from or holds one), up to 10 tries
;     1 s apart, and fails the installation if one can't, with the previous version whole;
;     then MOVES them (and the folders and files the installer names with BackUpItem) into
;     $INSTDIR\previous, so no File can leave an old one in place and a later failure can put
;     the previous version back (an upgrade only: a first install moves nothing);
;  3. writes every file with its result checked (InstallFile, InstallTree): a file that isn't
;     written fails the installation.
; A failure is logged, the installer exits 2 (Abort) and .onInstFailed puts the moved files
; back (RestorePrevious: whatever the new version had written in their place is removed) and
; starts the previous program again. A finished installation deletes previous\
; (DropPrevious). Each step is logged with a time to ${LOG_DIR}\install.log (append), which
; the Vesper Launcher shows when an update fails.
;
; Defines needed: PRODUCT_NAME, PROGRAM (the program's file name), TASK_SCRIPT (the task
; script's file name, with -Stop and -Dir), DATA_DIR (the product's data folder; the log is in
; its logs\), STAGE, VERSION, POWERSHELL.

!define LOG_DIR "${DATA_DIR}\logs"

Var LogLine
Var StepTries
Var StepLeft
Var StepFind
Var StepName
Var StepOk
Var StepErr
Var Moved

; Whether $StepName is a link (a reparse point) -> $StepOk 1, else 0 (also when it doesn't
; exist).
Function IsLink
  System::Call 'kernel32::GetFileAttributesW(w "$StepName")i .s'
  Pop $StepOk
  ${If} $StepOk = -1
    StrCpy $StepOk 0
  ${Else}
    IntOp $StepOk $StepOk & 0x400
    ${If} $StepOk <> 0
      StrCpy $StepOk 1
    ${EndIf}
  ${EndIf}
FunctionEnd

; $LogLine to the details and, with the time, to install.log. Never through a link: the data
; folder may be writable by the account a desktop program runs for, and this runs elevated.
Function InstallLog
  DetailPrint "$LogLine"
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4
  Push $5
  Push $6
  Push $7
  CreateDirectory "${LOG_DIR}"
  StrCpy $7 0
  ${ForEach} $6 1 3 + 1
    ${If} $6 = 1
      StrCpy $StepName "${DATA_DIR}"
    ${ElseIf} $6 = 2
      StrCpy $StepName "${LOG_DIR}"
    ${Else}
      StrCpy $StepName "${LOG_DIR}\install.log"
    ${EndIf}
    Call IsLink
    ${If} $StepOk = 1
      StrCpy $7 1
    ${EndIf}
  ${Next}
  ${If} $7 = 1
    DetailPrint "(not written to ${LOG_DIR}\install.log: a link is in its path)"
  ${Else}
    ${GetTime} "" "L" $0 $1 $2 $3 $4 $5 $6
    ClearErrors
    FileOpen $7 "${LOG_DIR}\install.log" a
    ${IfNot} ${Errors}
      FileSeek $7 0 END
      FileWrite $7 "$2-$1-$0 $4:$5:$6 ${PRODUCT_NAME} ${VERSION} installer: $LogLine$\r$\n"
      FileClose $7
    ${EndIf}
  ${EndIf}
  Pop $7
  Pop $6
  Pop $5
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
FunctionEnd

; Logs $LogLine as the reason the installation failed and aborts it (exit code 2): the
; previous program is started again by .onInstFailed.
Function InstallFailed
  StrCpy $LogLine "FAILED: $LogLine"
  Call InstallLog
  MessageBox MB_ICONSTOP "${PRODUCT_NAME} ${VERSION} could not be installed: $LogLine$\r$\n$\r$\nThe previous version is started again. Log: ${LOG_DIR}\install.log" /SD IDOK
  SetErrorLevel 2
  Abort
FunctionEnd

; Step 1: the running program stopped by this installer's own task script (-Stop -Dir).
Function StopRunning
  InitPluginsDir
  File "/oname=$PLUGINSDIR\${TASK_SCRIPT}" "${STAGE}\${TASK_SCRIPT}"
  nsExec::ExecToStack '"${POWERSHELL}" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\${TASK_SCRIPT}" -Stop -Dir "$INSTDIR"'
  Pop $StepErr
  Pop $StepLeft
  ${TrimNewLines} $StepLeft $StepLeft
  ${WordReplace} $StepLeft "$\r$\n" " / " "+" $StepLeft
  ${WordReplace} $StepLeft "$\n" " / " "+" $StepLeft
  ${If} $StepErr != 0
    StrCpy $LogLine "${PROGRAM} could not be stopped (exit $StepErr): $StepLeft"
    Call InstallFailed
  ${EndIf}
  ${If} $StepLeft != ""
    StrCpy $LogLine "stopped the running ${PROGRAM} ($StepLeft)"
  ${Else}
    StrCpy $LogLine "stopped the running ${PROGRAM}"
  ${EndIf}
  Call InstallLog
FunctionEnd

; Adds $StepName and Windows' reason ($StepErr, a Win32 error code) to $StepLeft.
Function NoteLeft
  ${If} $StepErr = 5
    StrCpy $StepErr "access denied: still running?"
  ${ElseIf} $StepErr = 32
    StrCpy $StepErr "in use by a program"
  ${Else}
    StrCpy $StepErr "Windows error $StepErr"
  ${EndIf}
  ${If} $StepLeft != ""
    StrCpy $StepLeft "$StepLeft, "
  ${EndIf}
  StrCpy $StepLeft "$StepLeft$StepName ($StepErr)"
FunctionEnd

; Whether $INSTDIR\$StepName can be replaced: opened for writing and deleting with no sharing,
; which Windows refuses while a program runs from it, has it loaded or open. A file that isn't
; there is fine; one that can't be opened goes to $StepLeft. Nothing is changed.
Function CheckOld
  ; GENERIC_WRITE | DELETE, no sharing, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL.
  System::Call 'kernel32::CreateFileW(w "$INSTDIR\$StepName", i 0x40010000, i 0, i 0, i 3, i 0x80, i 0)i .s ?e'
  Pop $StepErr
  Pop $StepOk
  ${If} $StepOk = -1
    ${If} $StepErr <> 2
      Call NoteLeft
    ${EndIf}
  ${Else}
    System::Call 'kernel32::CloseHandle(i $StepOk)'
  ${EndIf}
FunctionEnd

; Moves $INSTDIR\$StepName (a file or a folder) into $INSTDIR\previous; one that can't be
; moved goes to $StepLeft (one that isn't there is fine). Same folder, same volume: a rename.
Function MoveOld
  System::Call 'kernel32::MoveFileExW(w "$INSTDIR\$StepName", w "$INSTDIR\previous\$StepName", i 0)i .s ?e'
  Pop $StepErr
  Pop $StepOk
  ${If} $StepOk = 0
  ${AndIf} $StepErr <> 2
    Call NoteLeft
  ${EndIf}
FunctionEnd

; Calls the function at address $StepFn for the program and each DLL in $INSTDIR, with
; $StepLeft emptied first.
Var StepFn
Function ForEachOld
  StrCpy $StepLeft ""
  StrCpy $StepName "${PROGRAM}"
  Call $StepFn
  ; A helper program an earlier version had beside it (the server's idn-plugin-host.exe), when
  ; the installer names one and it is there: moved aside with it, so it goes with previous\.
  !ifdef HELPER_PROGRAM
    ${If} ${FileExists} "$INSTDIR\${HELPER_PROGRAM}"
      StrCpy $StepName "${HELPER_PROGRAM}"
      Call $StepFn
    ${EndIf}
  !endif
  ClearErrors
  FindFirst $StepFind $StepName "$INSTDIR\*.dll"
  ${DoWhile} $StepName != ""
    Call $StepFn
    FindNext $StepFind $StepName
  ${Loop}
  FindClose $StepFind
FunctionEnd

; Step 2: the old program and its DLLs checked replaceable (up to 10 tries, 1 s apart: Windows
; may hold a file a moment after its program ended), only then moved into previous\, so no File
; later leaves an old one in place. The previous version stays whole when the check fails; a
; failure from the move on is undone by RestorePrevious.
Function MoveOldProgram
  StrCpy $StepTries 0
  ${Do}
    GetFunctionAddress $StepFn CheckOld
    Call ForEachOld
    ${If} $StepLeft == ""
      ${Break}
    ${EndIf}
    IntOp $StepTries $StepTries + 1
    ${If} $StepTries >= 10
      StrCpy $LogLine "the old files can't be replaced (tried 10 times, 1 s apart): $StepLeft"
      Call InstallFailed
    ${EndIf}
    Sleep 1000
  ${Loop}
  ; A previous\ left by an installation that didn't finish (a crash) is stale: emptied first.
  RMDir /r "$INSTDIR\previous"
  CreateDirectory "$INSTDIR\previous"
  StrCpy $Moved 1
  GetFunctionAddress $StepFn MoveOld
  ; Up to 3 passes: DLLs moved out of the folder while it is listed may be skipped in a pass.
  ${ForEach} $StepTries 1 3 + 1
    Call ForEachOld
    ${IfNot} ${FileExists} "$INSTDIR\*.dll"
    ${OrIf} $StepLeft != ""
      ${Break}
    ${EndIf}
  ${Next}
  ${If} $StepLeft == ""
  ${AndIf} ${FileExists} "$INSTDIR\*.dll"
    StrCpy $StepLeft "a DLL (still in $INSTDIR after 3 passes)"
  ${EndIf}
  ${If} $StepLeft == ""
  ${AndIfNot} ${FileExists} "$INSTDIR\${PROGRAM}"
    StrCpy $LogLine "moved the old ${PROGRAM} and DLLs to $INSTDIR\previous"
    Call InstallLog
  ${Else}
    ${If} $StepLeft == ""
      StrCpy $StepLeft "${PROGRAM} (still there after it was moved)"
    ${EndIf}
    StrCpy $LogLine "the old files could not be moved aside: $StepLeft"
    Call InstallFailed
  ${EndIf}
FunctionEnd

; Step 2 (an upgrade, after MoveOldProgram): NAME, a file or folder in $INSTDIR, moved into
; previous\ too, so a failure puts the previous version's copy back.
!macro BackUpItem NAME
  StrCpy $StepLeft ""
  StrCpy $StepName "${NAME}"
  Call MoveOld
  ${If} $StepLeft != ""
    StrCpy $LogLine "the old files could not be moved aside: $StepLeft"
    Call InstallFailed
  ${EndIf}
!macroend

; After a failed upgrade (.onInstFailed), once the move began ($Moved): every file and folder in
; previous\ goes back, replacing what the new version wrote in its place, and previous\ is
; removed. A failure before the move changed nothing, so nothing is restored (and a stale
; previous\ from a crash is never restored over a working version).
Function RestorePrevious
  ${If} $Moved != 1
    Return
  ${EndIf}
  ; Up to 3 passes: entries moved out of a folder while it is listed may be skipped in a pass.
  ${ForEach} $StepTries 1 3 + 1
    StrCpy $StepLeft ""
    ClearErrors
    FindFirst $StepFind $StepName "$INSTDIR\previous\*"
    ${DoWhile} $StepName != ""
      ${If} $StepName != "."
      ${AndIf} $StepName != ".."
        ${If} ${FileExists} "$INSTDIR\$StepName\*"
          RMDir /r "$INSTDIR\$StepName"
        ${Else}
          Delete "$INSTDIR\$StepName"
        ${EndIf}
        System::Call 'kernel32::MoveFileExW(w "$INSTDIR\previous\$StepName", w "$INSTDIR\$StepName", i 0)i .s ?e'
        Pop $StepErr
        Pop $StepOk
        ${If} $StepOk = 0
          Call NoteLeft
        ${EndIf}
      ${EndIf}
      FindNext $StepFind $StepName
    ${Loop}
    FindClose $StepFind
  ${Next}
  ${If} $StepLeft == ""
    RMDir /r "$INSTDIR\previous"
    StrCpy $LogLine "put the previous version back"
  ${Else}
    StrCpy $LogLine "FAILED to put back from $INSTDIR\previous: $StepLeft"
  ${EndIf}
  Call InstallLog
FunctionEnd

; A finished installation: the previous version's files (previous\) deleted.
Function DropPrevious
  ${If} ${FileExists} "$INSTDIR\previous\*"
    RMDir /r "$INSTDIR\previous"
  ${EndIf}
FunctionEnd

; Step 3: NAME (a file in ${STAGE}) written to $OUTDIR, or the installation fails.
!macro InstallFile NAME
  ClearErrors
  File "${STAGE}\${NAME}"
  ${If} ${Errors}
  ${OrIfNot} ${FileExists} "$OUTDIR\${NAME}"
    StrCpy $LogLine "${NAME} could not be written to $OUTDIR"
    Call InstallFailed
  ${EndIf}
!macroend

; Step 3: the folder ${STAGE}\FOLDER written to $INSTDIR\FOLDER, or the installation fails.
!macro InstallTree FOLDER
  SetOutPath "$INSTDIR\${FOLDER}"
  ClearErrors
  File /r "${STAGE}\${FOLDER}\*"
  ${If} ${Errors}
    StrCpy $LogLine "a file in ${FOLDER}\ could not be written to $INSTDIR\${FOLDER}"
    Call InstallFailed
  ${EndIf}
  SetOutPath "$INSTDIR"
!macroend
