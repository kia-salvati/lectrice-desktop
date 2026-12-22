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

!macro NSIS_HOOK_POSTINSTALL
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
!macroend
