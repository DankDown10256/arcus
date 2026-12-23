; Arcus-Setup.exe, which `cargo xtask windows installer` makes. Installs Arcus for this user, without administrator
; rights. Takes /DVERSION, /DBUILD (the release folder), /DICON and /DOUTPUT.
;
; Arcus runs it with /UPDATE to update itself: it then waits for Arcus to close, asks nothing, and starts it again.
Unicode true
SetCompressor /SOLID lzma
!include MUI2.nsh
!include FileFunc.nsh
Var Updating

Name "Arcus"
OutFile "${OUTPUT}"
; The folder `cargo xtask install` uses too.
InstallDir "$LOCALAPPDATA\Programs\Arcus"
RequestExecutionLevel user
!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\Arcus"

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_WELCOMEPAGE_TEXT "$(WELCOME)"
!define MUI_FINISHPAGE_RUN "$INSTDIR\arcus.exe"
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipWhenUpdating
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipWhenUpdating
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "French"

LangString WELCOME ${LANG_ENGLISH} "This installs Arcus, a web browser with its tabs in a sidebar, for your user only.$\r$\n$\r$\nIf Arcus is already installed, it is updated. Your tabs and settings stay."
LangString WELCOME ${LANG_FRENCH} "Ceci installe Arcus, un navigateur web avec ses onglets dans une barre latérale, pour votre compte uniquement.$\r$\n$\r$\nSi Arcus est déjà installé, il est mis à jour. Vos onglets et vos réglages restent."
LangString RUNNING ${LANG_ENGLISH} "Arcus is running. Quit it, then try again."
LangString RUNNING ${LANG_FRENCH} "Arcus est ouvert. Quittez-le, puis réessayez."

; Windows doesn't let a running program be written to.
!macro CheckNotRunning
  IfFileExists "$INSTDIR\arcus.exe" 0 +7
  ClearErrors
  FileOpen $0 "$INSTDIR\arcus.exe" a
  IfErrors 0 +3
  MessageBox MB_OK|MB_ICONEXCLAMATION "$(RUNNING)"
  Abort
  FileClose $0
!macroend

; Everything a version of Arcus is made of, the older ones included.
!macro RemoveProgram
  Delete "$INSTDIR\arcus.exe"
  Delete "$INSTDIR\*.dll"
  Delete "$INSTDIR\*.pak"
  Delete "$INSTDIR\icudtl.dat"
  Delete "$INSTDIR\v8_context_snapshot.bin"
  Delete "$INSTDIR\vk_swiftshader_icd.json"
  Delete "$INSTDIR\CREDITS.html"
  RMDir /r "$INSTDIR\locales"
!macroend

Function SkipWhenUpdating
  StrCmp $Updating 1 0 +2
  Abort
FunctionEnd

Function .onInit
  StrCpy $Updating 0
  ${GetParameters} $1
  ClearErrors
  ${GetOptions} $1 "/UPDATE" $2
  IfErrors ready
  StrCpy $Updating 1
  SetAutoClose true
  ; Arcus is closing. After a minute, the check below says that it is still there.
  StrCpy $1 0
wait:
  IfFileExists "$INSTDIR\arcus.exe" 0 ready
  ClearErrors
  FileOpen $0 "$INSTDIR\arcus.exe" a
  IfErrors busy
  FileClose $0
  Goto ready
busy:
  IntOp $1 $1 + 1
  IntCmp $1 120 ready 0 ready
  Sleep 500
  Goto wait
ready:
  !insertmacro CheckNotRunning
FunctionEnd

Function .onInstSuccess
  StrCmp $Updating 1 0 +2
  Exec '"$INSTDIR\arcus.exe"'
FunctionEnd

Function un.onInit
  !insertmacro CheckNotRunning
FunctionEnd

Section
  SetOutPath "$INSTDIR"
  ; So that nothing stays of what this version no longer has.
  !insertmacro RemoveProgram
  File "${BUILD}\arcus.exe"
  ; Arcus itself is arcus.dll, which arcus.exe starts.
  File "${BUILD}\*.dll"
  File "${BUILD}\*.pak"
  File "${BUILD}\icudtl.dat"
  File "${BUILD}\v8_context_snapshot.bin"
  File "${BUILD}\vk_swiftshader_icd.json"
  File "${BUILD}\CREDITS.html"
  SetOutPath "$INSTDIR\locales"
  File "${BUILD}\locales\*.*"
  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Arcus.lnk" "$INSTDIR\arcus.exe"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayName" "Arcus"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayIcon" "$INSTDIR\arcus.exe"
  WriteRegStr HKCU "${UNINSTALL}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "${UNINSTALL}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL}" "NoRepair" 1
SectionEnd

; The tabs and settings in %APPDATA%\arcus stay, as with `cargo xtask uninstall`.
Section "Uninstall"
  Delete "$SMPROGRAMS\Arcus.lnk"
  !insertmacro RemoveProgram
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINSTALL}"
  ; What "Make Default" in the settings adds (default_browser.rs).
  DeleteRegValue HKCU "Software\RegisteredApplications" "Arcus"
  DeleteRegKey HKCU "Software\Clients\StartMenuInternet\Arcus"
  DeleteRegKey HKCU "Software\Classes\ArcusHTML"
SectionEnd
