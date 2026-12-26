!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr HKCU "Software\Classes\*\shell\FileWorksDelivery" "" "Review delivery in FileWorks"
  WriteRegStr HKCU "Software\Classes\*\shell\FileWorksDelivery" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\*\shell\FileWorksDelivery\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --delivery "%1"'
  WriteRegStr HKCU "Software\Classes\Directory\shell\FileWorksDelivery" "" "Review delivery in FileWorks"
  WriteRegStr HKCU "Software\Classes\Directory\shell\FileWorksDelivery" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\Directory\shell\FileWorksDelivery\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --delivery "%1"'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ReadRegStr $0 HKCU "Software\Classes\*\shell\FileWorksDelivery\command" ""
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --delivery "%1"' 0 +2
  DeleteRegKey HKCU "Software\Classes\*\shell\FileWorksDelivery"
  ReadRegStr $0 HKCU "Software\Classes\Directory\shell\FileWorksDelivery\command" ""
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --delivery "%1"' 0 +2
  DeleteRegKey HKCU "Software\Classes\Directory\shell\FileWorksDelivery"
!macroend
