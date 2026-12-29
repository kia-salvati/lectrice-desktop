; Offers Lectrice under "Open with" for PDFs and never touches which app opens them. Tauri's own `fileAssociations` would:
; it writes the default value of `Software\Classes\.pdf`. SHCTX is HKCU or HKLM, as the app is installed.

!define LECTRICE_APP_KEY "Software\Classes\Applications\${MAINBINARYNAME}.exe"
!define LECTRICE_PDF_ID "Lectrice.pdf"
!define LECTRICE_PDF_KEY "Software\Classes\${LECTRICE_PDF_ID}"
!define LECTRICE_OPEN_WITH_KEY "Software\Classes\.pdf\OpenWithProgids"
!define LECTRICE_OPEN_COMMAND '"$INSTDIR\${MAINBINARYNAME}.exe" "%1"'
!define SHCNE_ASSOCCHANGED_EVENT 0x08000000

; Explorer keeps its own list of what opens what.
!macro LECTRICE_TELL_EXPLORER
  System::Call 'shell32::SHChangeNotify(i ${SHCNE_ASSOCCHANGED_EVENT}, i 0, p 0, p 0)'
!macroend

; Tauri's installer ends only the app before it writes or deletes files. The app's other programs may run on for a moment, and a file that is
; being run can be neither replaced nor deleted: the old one would stay without a word. So each hook below ends them first.

!define LECTRICE_VOICE "lectrice-voice.exe"
!define LECTRICE_PDF_WORKER "lectrice-pdf-worker.exe"
!define LECTRICE_FFMPEG "native\ffmpeg.exe"
!define LECTRICE_TRIES 50
!define LECTRICE_TRY_MS 100
!define LECTRICE_END_WAIT_MS 5000
!define LECTRICE_ID_BYTES 16384
; PROCESS_TERMINATE, PROCESS_QUERY_LIMITED_INFORMATION and SYNCHRONIZE
!define LECTRICE_PROCESS_RIGHTS 0x101001

; Ends the programs that run from this folder. Each is known by its whole path: another program of the same name isn't ours.
!macro LECTRICE_END_HELPERS
  System::Alloc ${LECTRICE_ID_BYTES}
  Pop $1
  System::Call 'psapi::EnumProcesses(p r1, i ${LECTRICE_ID_BYTES}, *i .r2) i .r0'
  ${If} $0 = 0
    StrCpy $2 0
  ${EndIf}
  StrCpy $3 0
  ${DoWhile} $3 < $2
    IntPtrOp $4 $1 + $3
    System::Call '*$4(i .r5)'
    System::Call 'kernel32::OpenProcess(i ${LECTRICE_PROCESS_RIGHTS}, i 0, i r5) p .r6'
    ${If} $6 P<> 0
      StrCpy $7 ""
      System::Call 'kernel32::QueryFullProcessImageNameW(p r6, i 0, w .r7, *i ${NSIS_MAX_STRLEN} .r8) i .r0'
      ${If} $7 == "$INSTDIR\${LECTRICE_VOICE}"
      ${OrIf} $7 == "$INSTDIR\${LECTRICE_PDF_WORKER}"
      ${OrIf} $7 == "$INSTDIR\${LECTRICE_FFMPEG}"
        System::Call 'kernel32::TerminateProcess(p r6, i 1)'
        System::Call 'kernel32::WaitForSingleObject(p r6, i ${LECTRICE_END_WAIT_MS})'
      ${EndIf}
      System::Call 'kernel32::CloseHandle(p r6)'
    ${EndIf}
    IntOp $3 $3 + 4
  ${Loop}
  System::Free $1
!macroend

; The app first, with Tauri's own question: while it lives, it starts its voice program again.
!macro LECTRICE_END_ALL
  !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  !insertmacro LECTRICE_END_HELPERS
!macroend

; Waits until the file can be written. $R9 names it when it can't.
!macro LECTRICE_WAIT_FREE FILE
  ${If} ${FileExists} "$INSTDIR\${FILE}"
    StrCpy $R8 0
    ${Do}
      ClearErrors
      FileOpen $R7 "$INSTDIR\${FILE}" a
      ${IfNot} ${Errors}
        FileClose $R7
        ${ExitDo}
      ${EndIf}
      IntOp $R8 $R8 + 1
      ${If} $R8 >= ${LECTRICE_TRIES}
        StrCpy $R9 "${FILE}"
        ${ExitDo}
      ${EndIf}
      Sleep ${LECTRICE_TRY_MS}
    ${Loop}
  ${EndIf}
!macroend

; Without questions there is nobody to read a message: the exit code (2) says it.
!macro LECTRICE_STOP TEXT
  ${IfNot} ${Silent}
  ${AndIf} $PassiveMode <> 1
    MessageBox MB_OK|MB_ICONSTOP "${TEXT}"
  ${EndIf}
  SetErrorLevel 2
  Abort "${TEXT}"
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro LECTRICE_END_ALL
  StrCpy $R9 ""
  !insertmacro LECTRICE_WAIT_FREE "${LECTRICE_VOICE}"
  !insertmacro LECTRICE_WAIT_FREE "${LECTRICE_PDF_WORKER}"
  !insertmacro LECTRICE_WAIT_FREE "${LECTRICE_FFMPEG}"
  ${If} $R9 != ""
    !insertmacro LECTRICE_STOP "${PRODUCTNAME} was not installed: another program uses the file $R9. Nothing was changed. Restart the computer and try again."
  ${EndIf}
  ; What is there afterwards is new.
  Delete "$INSTDIR\${LECTRICE_VOICE}"
  Delete "$INSTDIR\${LECTRICE_PDF_WORKER}"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro LECTRICE_END_ALL
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ${IfNot} ${FileExists} "$INSTDIR\${LECTRICE_VOICE}"
  ${OrIfNot} ${FileExists} "$INSTDIR\${LECTRICE_PDF_WORKER}"
    !insertmacro LECTRICE_STOP "${PRODUCTNAME} is not complete: a part of it could not be written. Your books are safe. Restart the computer and install it again."
  ${EndIf}

  WriteRegStr SHCTX "${LECTRICE_APP_KEY}" "FriendlyAppName" "${PRODUCTNAME}"
  WriteRegStr SHCTX "${LECTRICE_APP_KEY}\SupportedTypes" ".pdf" ""
  WriteRegStr SHCTX "${LECTRICE_APP_KEY}\shell\open\command" "" '${LECTRICE_OPEN_COMMAND}'

  WriteRegStr SHCTX "${LECTRICE_PDF_KEY}" "" "PDF"
  WriteRegStr SHCTX "${LECTRICE_PDF_KEY}\DefaultIcon" "" '"$INSTDIR\${MAINBINARYNAME}.exe",0'
  WriteRegStr SHCTX "${LECTRICE_PDF_KEY}\shell\open\command" "" '${LECTRICE_OPEN_COMMAND}'
  WriteRegNone SHCTX "${LECTRICE_OPEN_WITH_KEY}" "${LECTRICE_PDF_ID}"
  !insertmacro LECTRICE_TELL_EXPLORER
!macroend

; The keys above `OpenWithProgids` belong to Windows and to other apps, so only our value goes.
!macro NSIS_HOOK_POSTUNINSTALL
  DeleteRegValue SHCTX "${LECTRICE_OPEN_WITH_KEY}" "${LECTRICE_PDF_ID}"
  DeleteRegKey SHCTX "${LECTRICE_PDF_KEY}"
  DeleteRegKey SHCTX "${LECTRICE_APP_KEY}"
  !insertmacro LECTRICE_TELL_EXPLORER

  ; Another program, such as a virus scanner, may have held one of them a moment ago.
  StrCpy $R8 0
  ${DoWhile} $R8 < ${LECTRICE_TRIES}
    ${IfNot} ${FileExists} "$INSTDIR\${LECTRICE_VOICE}"
    ${AndIfNot} ${FileExists} "$INSTDIR\${LECTRICE_PDF_WORKER}"
    ${AndIfNot} ${FileExists} "$INSTDIR\${LECTRICE_FFMPEG}"
      ${ExitDo}
    ${EndIf}
    Sleep ${LECTRICE_TRY_MS}
    Delete "$INSTDIR\${LECTRICE_VOICE}"
    Delete "$INSTDIR\${LECTRICE_PDF_WORKER}"
    Delete "$INSTDIR\${LECTRICE_FFMPEG}"
    IntOp $R8 $R8 + 1
  ${Loop}
  ; Only empty folders go.
  RMDir "$INSTDIR\native"
  RMDir "$INSTDIR"
!macroend
