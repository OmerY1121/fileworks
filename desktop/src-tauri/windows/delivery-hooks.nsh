LangString FWfolder ${LANG_ENGLISH} "Extract to folder"
LangString FWfolder ${LANG_TURKISH} "Klasöre çıkart"
LangString FWhere ${LANG_ENGLISH} "Extract here"
LangString FWhere ${LANG_TURKISH} "Buraya çıkart"
LangString FWzip ${LANG_ENGLISH} "Create ZIP with FileWorks"
LangString FWzip ${LANG_TURKISH} "FileWorks ile ZIP oluştur"
LangString FWextract ${LANG_ENGLISH} "Extract with FileWorks"
LangString FWextract ${LANG_TURKISH} "FileWorks ile çıkart"
LangString FWinspect ${LANG_ENGLISH} "View in FileWorks"
LangString FWinspect ${LANG_TURKISH} "FileWorks ile görüntüle"
LangString FileWorksReview ${LANG_ENGLISH} "Review delivery in FileWorks"
LangString FileWorksReview ${LANG_TURKISH} "Teslimi FileWorks ile incele"

!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.7z\shell\FileWorksfolder" "" "$(FWfolder)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.7z\shell\FileWorksfolder" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.7z\shell\FileWorksfolder\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --folder "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.rar\shell\FileWorksfolder" "" "$(FWfolder)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.rar\shell\FileWorksfolder" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.rar\shell\FileWorksfolder\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --folder "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.zip\shell\FileWorksfolder" "" "$(FWfolder)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.zip\shell\FileWorksfolder" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.zip\shell\FileWorksfolder\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --folder "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.7z\shell\FileWorkshere" "" "$(FWhere)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.7z\shell\FileWorkshere" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.7z\shell\FileWorkshere\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --here "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.rar\shell\FileWorkshere" "" "$(FWhere)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.rar\shell\FileWorkshere" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.rar\shell\FileWorkshere\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --here "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.zip\shell\FileWorkshere" "" "$(FWhere)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.zip\shell\FileWorkshere" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.zip\shell\FileWorkshere\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --here "%1"'
  WriteRegStr HKCU "Software\Classes\FileWorks.Archive" "" "FileWorks Archive"
  WriteRegStr HKCU "Software\Classes\FileWorks.Archive\shell\open\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --browse "%1"'
  WriteRegStr HKCU "Software\Classes\.zip\OpenWithProgids" "FileWorks.Archive" ""
  WriteRegStr HKCU "Software\Classes\.7z\OpenWithProgids" "FileWorks.Archive" ""
  WriteRegStr HKCU "Software\Classes\.rar\OpenWithProgids" "FileWorks.Archive" ""
  WriteRegStr HKCU "Software\Classes\*\shell\FileWorkszip" "" "$(FWzip)"
  WriteRegStr HKCU "Software\Classes\*\shell\FileWorkszip" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\*\shell\FileWorkszip\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --zip "%1"'
  WriteRegStr HKCU "Software\Classes\Directory\shell\FileWorkszip" "" "$(FWzip)"
  WriteRegStr HKCU "Software\Classes\Directory\shell\FileWorkszip" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\Directory\shell\FileWorkszip\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --zip "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.zip\shell\FileWorksextract" "" "$(FWextract)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.zip\shell\FileWorksextract" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.zip\shell\FileWorksextract\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --extract "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.tar\shell\FileWorksextract" "" "$(FWextract)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.tar\shell\FileWorksextract" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.tar\shell\FileWorksextract\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --extract "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.tgz\shell\FileWorksextract" "" "$(FWextract)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.tgz\shell\FileWorksextract" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.tgz\shell\FileWorksextract\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --extract "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.gz\shell\FileWorksextract" "" "$(FWextract)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.gz\shell\FileWorksextract" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.gz\shell\FileWorksextract\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --extract "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.gzip\shell\FileWorksextract" "" "$(FWextract)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.gzip\shell\FileWorksextract" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.gzip\shell\FileWorksextract\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --extract "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.zip\shell\FileWorksinspect" "" "$(FWinspect)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.zip\shell\FileWorksinspect" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.zip\shell\FileWorksinspect\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --inspect "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.tar\shell\FileWorksinspect" "" "$(FWinspect)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.tar\shell\FileWorksinspect" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.tar\shell\FileWorksinspect\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --inspect "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.tgz\shell\FileWorksinspect" "" "$(FWinspect)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.tgz\shell\FileWorksinspect" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.tgz\shell\FileWorksinspect\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --inspect "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.gz\shell\FileWorksinspect" "" "$(FWinspect)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.gz\shell\FileWorksinspect" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.gz\shell\FileWorksinspect\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --inspect "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.gzip\shell\FileWorksinspect" "" "$(FWinspect)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.gzip\shell\FileWorksinspect" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.gzip\shell\FileWorksinspect\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --inspect "%1"'
  WriteRegStr HKCU "Software\Classes\*\shell\FileWorksDelivery" "" "$(FileWorksReview)"
  WriteRegStr HKCU "Software\Classes\*\shell\FileWorksDelivery" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\*\shell\FileWorksDelivery\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --delivery "%1"'
  WriteRegStr HKCU "Software\Classes\Directory\shell\FileWorksDelivery" "" "$(FileWorksReview)"
  WriteRegStr HKCU "Software\Classes\Directory\shell\FileWorksDelivery" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\Directory\shell\FileWorksDelivery\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --delivery "%1"'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ReadRegStr $0 HKCU "Software\Classes\SystemFileAssociations\.7z\shell\FileWorksfolder\command" ""
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --folder "%1"' 0 +2
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.7z\shell\FileWorksfolder"
  ReadRegStr $0 HKCU "Software\Classes\SystemFileAssociations\.rar\shell\FileWorksfolder\command" ""
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --folder "%1"' 0 +2
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.rar\shell\FileWorksfolder"
  ReadRegStr $0 HKCU "Software\Classes\SystemFileAssociations\.zip\shell\FileWorksfolder\command" ""
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --folder "%1"' 0 +2
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.zip\shell\FileWorksfolder"
  ReadRegStr $0 HKCU "Software\Classes\SystemFileAssociations\.7z\shell\FileWorkshere\command" ""
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --here "%1"' 0 +2
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.7z\shell\FileWorkshere"
  ReadRegStr $0 HKCU "Software\Classes\SystemFileAssociations\.rar\shell\FileWorkshere\command" ""
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --here "%1"' 0 +2
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.rar\shell\FileWorkshere"
  ReadRegStr $0 HKCU "Software\Classes\SystemFileAssociations\.zip\shell\FileWorkshere\command" ""
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --here "%1"' 0 +2
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.zip\shell\FileWorkshere"
  ReadRegStr $0 HKCU "Software\Classes\FileWorks.Archive\shell\open\command" ""
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --browse "%1"' 0 fw_keep_associations
  DeleteRegValue HKCU "Software\Classes\.zip\OpenWithProgids" "FileWorks.Archive"
  DeleteRegValue HKCU "Software\Classes\.7z\OpenWithProgids" "FileWorks.Archive"
  DeleteRegValue HKCU "Software\Classes\.rar\OpenWithProgids" "FileWorks.Archive"
  DeleteRegKey HKCU "Software\Classes\FileWorks.Archive"
  fw_keep_associations:
  ReadRegStr $0 HKCU "Software\Classes\*\shell\FileWorkszip\command" ""
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --zip "%1"' 0 +2
  DeleteRegKey HKCU "Software\Classes\*\shell\FileWorkszip"
  ReadRegStr $0 HKCU "Software\Classes\Directory\shell\FileWorkszip\command" ""
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --zip "%1"' 0 +2
  DeleteRegKey HKCU "Software\Classes\Directory\shell\FileWorkszip"
  ReadRegStr $0 HKCU "Software\Classes\SystemFileAssociations\.zip\shell\FileWorksextract\command" ""
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --extract "%1"' 0 +2
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.zip\shell\FileWorksextract"
  ReadRegStr $0 HKCU "Software\Classes\SystemFileAssociations\.tar\shell\FileWorksextract\command" ""
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --extract "%1"' 0 +2
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.tar\shell\FileWorksextract"
  ReadRegStr $0 HKCU "Software\Classes\SystemFileAssociations\.tgz\shell\FileWorksextract\command" ""
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --extract "%1"' 0 +2
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.tgz\shell\FileWorksextract"
  ReadRegStr $0 HKCU "Software\Classes\SystemFileAssociations\.gz\shell\FileWorksextract\command" ""
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --extract "%1"' 0 +2
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.gz\shell\FileWorksextract"
  ReadRegStr $0 HKCU "Software\Classes\SystemFileAssociations\.gzip\shell\FileWorksextract\command" ""
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --extract "%1"' 0 +2
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.gzip\shell\FileWorksextract"
  ReadRegStr $0 HKCU "Software\Classes\SystemFileAssociations\.zip\shell\FileWorksinspect\command" ""
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --inspect "%1"' 0 +2
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.zip\shell\FileWorksinspect"
  ReadRegStr $0 HKCU "Software\Classes\SystemFileAssociations\.tar\shell\FileWorksinspect\command" ""
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --inspect "%1"' 0 +2
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.tar\shell\FileWorksinspect"
  ReadRegStr $0 HKCU "Software\Classes\SystemFileAssociations\.tgz\shell\FileWorksinspect\command" ""
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --inspect "%1"' 0 +2
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.tgz\shell\FileWorksinspect"
  ReadRegStr $0 HKCU "Software\Classes\SystemFileAssociations\.gz\shell\FileWorksinspect\command" ""
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --inspect "%1"' 0 +2
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.gz\shell\FileWorksinspect"
  ReadRegStr $0 HKCU "Software\Classes\SystemFileAssociations\.gzip\shell\FileWorksinspect\command" ""
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --inspect "%1"' 0 +2
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.gzip\shell\FileWorksinspect"
  ReadRegStr $0 HKCU "Software\Classes\*\shell\FileWorksDelivery\command" ""
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --delivery "%1"' 0 +2
  DeleteRegKey HKCU "Software\Classes\*\shell\FileWorksDelivery"
  ReadRegStr $0 HKCU "Software\Classes\Directory\shell\FileWorksDelivery\command" ""
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" --delivery "%1"' 0 +2
  DeleteRegKey HKCU "Software\Classes\Directory\shell\FileWorksDelivery"
!macroend
