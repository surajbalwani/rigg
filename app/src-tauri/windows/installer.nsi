; rigg's installer and uninstaller (docs/api/installer.md).
;
; Adapted from the NSIS template of the Tauri bundler, which is licensed MIT or Apache-2.0
; (https://github.com/tauri-apps/tauri, crates/tauri-bundler/src/bundle/windows/nsis).
; Tauri fills in the values in double braces and compiles it.
;
; This script only shows pages and copies files. PATH and rigg's data are changed by
; `rigg installer ...`, which is tested Rust code.
Unicode true
ManifestDPIAware true
ManifestDPIAwareness PerMonitorV2
SetCompressor /SOLID "{{compression}}"

{{#if signed_plugins_path}}
!addplugindir "{{signed_plugins_path}}"
{{/if}}
!addplugindir "{{additional_plugins_path}}"

!include MUI2.nsh
!include FileFunc.nsh
!include x64.nsh
!include WordFunc.nsh
!include "utils.nsh"
!include "Win\COM.nsh"
!include "Win\Propkey.nsh"
!include "Win\RestartManager.nsh"

!define WEBVIEW2APPGUID "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
!define MANUFACTURER "{{manufacturer}}"
!define PRODUCTNAME "{{product_name}}"
!define VERSION "{{version}}"
!define HOMEPAGE "{{homepage}}"
!define MAINBINARYNAME "{{main_binary_name}}"
!define BUNDLEID "{{bundle_id}}"
!define ARCH "{{arch}}"
!define WEBVIEW2INSTALLERARGS "{{webview2_installer_args}}"
!define UNINSTALLERSIGNCOMMAND "{{uninstaller_sign_cmd}}"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCTNAME}"
!define MANUKEY "Software\${MANUFACTURER}"
!define MANUPRODUCTKEY "${MANUKEY}\${PRODUCTNAME}"

Var PassiveMode
Var UpdateMode
Var Installed ; the version that is already there, or ""
Var DataDir ; rigg's data, which is never the install folder
Var PathChoice ; add, remove or keep
Var PathCheckbox
Var FolderField
Var OpenCheckbox
Var Leaving ; what uninstalling takes away
Var InUse ; what uninstalling could not delete

Name "${PRODUCTNAME}"
BrandingText " "
OutFile "{{out_file}}"
InstallDir ""
RequestExecutionLevel user
AutoCloseWindow true
ShowInstDetails nevershow
ShowUninstDetails nevershow

VIProductVersion "{{version_with_build}}"
VIAddVersionKey "ProductName" "${PRODUCTNAME}"
VIAddVersionKey "FileDescription" "${PRODUCTNAME} setup"
VIAddVersionKey "LegalCopyright" "{{copyright}}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"

!if "${UNINSTALLERSIGNCOMMAND}" != ""
  !uninstfinalize '${UNINSTALLERSIGNCOMMAND}'
!endif
!define MUI_ICON "{{installer_icon}}"
!define MUI_UNICON "{{uninstaller_icon}}"

Page custom OptionsPage OptionsPageLeave
!insertmacro MUI_PAGE_INSTFILES
Page custom DonePage DonePageLeave

UninstPage custom un.ConfirmPage
!insertmacro MUI_UNPAGE_INSTFILES

{{#each languages}}
!insertmacro MUI_LANGUAGE "{{this}}"
{{/each}}
{{#each language_files}}
  !include "{{this}}"
{{/each}}

!macro UseCurrentUser
  SetShellVarContext current
  !if "${ARCH}" == "x86"
    SetRegView 32
  !else
    ${If} ${RunningX64}
      SetRegView 64
    ${EndIf}
  !endif
!macroend

!macro ReadOptions
  ${GetOptions} $CMDLINE "/P" $0
  ${IfNot} ${Errors}
    StrCpy $PassiveMode 1
  ${EndIf}
  ${GetOptions} $CMDLINE "/UPDATE" $0
  ${IfNot} ${Errors}
    StrCpy $UpdateMode 1
  ${EndIf}
!macroend

; ------------------------------------------------------------------------- install

Function .onInit
  !insertmacro ReadOptions
  !insertmacro UseCurrentUser

  ReadEnvStr $DataDir "RIGG_HOME"
  ${If} $DataDir == ""
    StrCpy $DataDir "$LOCALAPPDATA\rigg"
  ${EndIf}

  ReadRegStr $Installed HKCU "${UNINSTKEY}" "DisplayVersion"
  ${If} $INSTDIR == ""
    ReadRegStr $INSTDIR HKCU "${MANUPRODUCTKEY}" ""
    ${If} $INSTDIR == ""
      StrCpy $INSTDIR "$LOCALAPPDATA\Programs\${PRODUCTNAME}"
    ${EndIf}
  ${EndIf}

  ${If} $Installed != ""
    nsis_tauri_utils::SemverCompare "${VERSION}" $Installed
    Pop $0
    ${If} $0 = -1
      MessageBox MB_ICONINFORMATION "${PRODUCTNAME} $Installed is already installed, and it is newer than ${VERSION}." /SD IDOK
      SetErrorLevel 1
      Quit
    ${EndIf}
  ${EndIf}

  ; The box starts as things are now. On a first install that means ticked.
  StrCpy $PathChoice "add"
  ${If} $Installed != ""
    nsExec::Exec /TIMEOUT=20000 '"$INSTDIR\rigg.exe" installer status'
    Pop $0
    ${If} $0 == "3"
      StrCpy $PathChoice "remove"
    ${EndIf}
  ${EndIf}

  ; Nobody is asked, so what is there stays.
  ${If} ${Silent}
  ${OrIf} $PassiveMode = 1
  ${OrIf} $UpdateMode = 1
    ${GetOptions} $CMDLINE "/NOPATH" $0
    ${IfNot} ${Errors}
      StrCpy $PathChoice "keep"
    ${EndIf}
    ${If} $Installed != ""
    ${OrIf} $UpdateMode = 1
      StrCpy $PathChoice "keep"
    ${EndIf}
    Call CheckFolder
    ${If} $0 != ""
      MessageBox MB_ICONSTOP "$0" /SD IDOK
      SetErrorLevel 2
      Quit
    ${EndIf}
  ${EndIf}
FunctionEnd

; $0: why $INSTDIR cannot be used, or "".
Function CheckFolder
  StrCpy $0 ""
  StrLen $1 "$DataDir\"
  StrCpy $2 "$INSTDIR\" $1
  ${If} $2 == "$DataDir\"
    StrCpy $0 "${PRODUCTNAME} keeps the versions you install in this folder. Choose another one for the app."
    Return
  ${EndIf}
  ClearErrors
  CreateDirectory "$INSTDIR"
  FileOpen $1 "$INSTDIR\.rigg-setup" w
  ${If} ${Errors}
    StrCpy $0 "${PRODUCTNAME} can't be installed in this folder. Choose one you can change."
    Return
  ${EndIf}
  FileClose $1
  Delete "$INSTDIR\.rigg-setup"
FunctionEnd

Function OptionsPage
  ${If} $PassiveMode = 1
  ${OrIf} $UpdateMode = 1
    Abort
  ${EndIf}
  !insertmacro MUI_HEADER_TEXT "Install ${PRODUCTNAME} ${VERSION}" ""
  nsDialogs::Create 1018
  Pop $0

  ${NSD_CreateCheckbox} 0 6u 100% 12u "Add ${PRODUCTNAME} to &PATH"
  Pop $PathCheckbox
  ${If} $PathChoice == "add"
    ${NSD_Check} $PathCheckbox
  ${EndIf}
  ${NSD_CreateLabel} 12u 20u -12u 12u "So your terminal can use the versions you install with ${PRODUCTNAME}."
  Pop $0

  ${NSD_CreateLabel} 0 50u 100% 10u "Install in"
  Pop $0
  ${NSD_CreateDirRequest} 0 62u 236u 13u "$INSTDIR"
  Pop $FolderField
  ${NSD_CreateBrowseButton} 242u 61u 58u 15u "&Browse..."
  Pop $0
  ${NSD_OnClick} $0 BrowseFolder

  GetDlgItem $0 $HWNDPARENT 1
  SendMessage $0 ${WM_SETTEXT} 0 "STR:&Install"
  GetDlgItem $0 $HWNDPARENT 3
  ShowWindow $0 ${SW_HIDE}
  nsDialogs::Show
FunctionEnd

Function BrowseFolder
  ${NSD_GetText} $FolderField $1
  nsDialogs::SelectFolderDialog "Install ${PRODUCTNAME} in" "$1"
  Pop $0
  ${If} $0 == "error"
    Return
  ${EndIf}
  ; The app gets a folder of its own inside the chosen one.
  ${GetFileName} "$0" $1
  ${If} $1 != "${PRODUCTNAME}"
    StrCpy $1 $0 1 -1
    ${If} $1 == "\"
      StrCpy $0 $0 -1
    ${EndIf}
    StrCpy $0 "$0\${PRODUCTNAME}"
  ${EndIf}
  ${NSD_SetText} $FolderField "$0"
FunctionEnd

Function OptionsPageLeave
  ${NSD_GetText} $FolderField $INSTDIR
  Call CheckFolder
  ${If} $0 != ""
    MessageBox MB_ICONEXCLAMATION "$0"
    Abort
  ${EndIf}
  ${NSD_GetState} $PathCheckbox $0
  ${If} $0 = ${BST_CHECKED}
    StrCpy $PathChoice "add"
  ${Else}
    StrCpy $PathChoice "remove"
  ${EndIf}
FunctionEnd

; The app window needs WebView2. Windows 11 has it; older ones may not.
Section WebView2
  ${If} ${RunningX64}
    ReadRegStr $4 HKLM "SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\${WEBVIEW2APPGUID}" "pv"
  ${Else}
    ReadRegStr $4 HKLM "SOFTWARE\Microsoft\EdgeUpdate\Clients\${WEBVIEW2APPGUID}" "pv"
  ${EndIf}
  ${If} $4 == ""
    ReadRegStr $4 HKCU "SOFTWARE\Microsoft\EdgeUpdate\Clients\${WEBVIEW2APPGUID}" "pv"
  ${EndIf}
  ${If} $4 == ""
  ${AndIf} $UpdateMode <> 1
    Delete "$TEMP\MicrosoftEdgeWebview2Setup.exe"
    DetailPrint "$(webview2Downloading)"
    NSISdl::download "https://go.microsoft.com/fwlink/p/?LinkId=2124703" "$TEMP\MicrosoftEdgeWebview2Setup.exe"
    Pop $0
    ${If} $0 != "success"
      DetailPrint "$(webview2DownloadError)"
      Abort "$(webview2AbortError)"
    ${EndIf}
    DetailPrint "$(installingWebview2)"
    ExecWait '"$TEMP\MicrosoftEdgeWebview2Setup.exe" ${WEBVIEW2INSTALLERARGS} /install' $1
    ${If} $1 <> 0
      DetailPrint "$(webview2InstallError)"
      Abort "$(webview2AbortError)"
    ${EndIf}
  ${EndIf}
SectionEnd

Section Install
  SetOutPath $INSTDIR
  !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"

  File "{{main_binary_path}}"
  {{#each binaries}}
    File /a "/oname={{this}}" "{{no-escape @key}}"
  {{/each}}
  WriteUninstaller "$INSTDIR\uninstall.exe"

  WriteRegStr HKCU "${MANUPRODUCTKEY}" "" $INSTDIR
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayName" "${PRODUCTNAME}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayIcon" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\""
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTKEY}" "Publisher" "${MANUFACTURER}"
  WriteRegStr HKCU "${UNINSTKEY}" "InstallLocation" "$\"$INSTDIR$\""
  WriteRegStr HKCU "${UNINSTKEY}" "UninstallString" "$\"$INSTDIR\uninstall.exe$\""
  WriteRegStr HKCU "${UNINSTKEY}" "QuietUninstallString" "$\"$INSTDIR\uninstall.exe$\" /S"
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoModify" "1"
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoRepair" "1"
  ${GetSize} "$INSTDIR" "/S=0K /G=0" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${UNINSTKEY}" "EstimatedSize" "$0"
  !if "${HOMEPAGE}" != ""
    WriteRegStr HKCU "${UNINSTKEY}" "URLInfoAbout" "${HOMEPAGE}"
  !endif

  ${If} $UpdateMode <> 1
    CreateShortcut "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    !insertmacro SetLnkAppUserModelId "$SMPROGRAMS\${PRODUCTNAME}.lnk"
  ${EndIf}

  nsExec::ExecToStack '"$INSTDIR\rigg.exe" installer prepare --path $PathChoice'
  Pop $0
  Pop $1
  ${If} $0 != "0"
    SetErrorLevel 3
    ${If} $PassiveMode <> 1
      MessageBox MB_ICONEXCLAMATION "${PRODUCTNAME} is installed, but its commands are not ready:$\r$\n$\r$\n$1$\r$\nOpen ${PRODUCTNAME} and go to Settings to finish." /SD IDOK
    ${EndIf}
  ${EndIf}
SectionEnd

Function .onInstSuccess
  ; `/R` opens the app again after an update.
  ${If} $PassiveMode = 1
  ${OrIf} ${Silent}
    ${GetOptions} $CMDLINE "/R" $0
    ${IfNot} ${Errors}
      ${GetOptions} $CMDLINE "/ARGS" $0
      nsis_tauri_utils::RunAsUser "$INSTDIR\${MAINBINARYNAME}.exe" "$0"
    ${EndIf}
  ${EndIf}
FunctionEnd

Function DonePage
  ${If} $PassiveMode = 1
  ${OrIf} $UpdateMode = 1
    Abort
  ${EndIf}
  !insertmacro MUI_HEADER_TEXT "${PRODUCTNAME} is installed" ""
  nsDialogs::Create 1018
  Pop $0
  ${NSD_CreateCheckbox} 0 6u 100% 12u "&Open ${PRODUCTNAME} now"
  Pop $OpenCheckbox
  ${NSD_Check} $OpenCheckbox
  ${If} $PathChoice == "add"
    ${NSD_CreateLabel} 0 30u 100% 12u "To use ${PRODUCTNAME} in a terminal, open a new one."
    Pop $0
  ${EndIf}
  GetDlgItem $0 $HWNDPARENT 1
  SendMessage $0 ${WM_SETTEXT} 0 "STR:&Finish"
  GetDlgItem $0 $HWNDPARENT 2
  ShowWindow $0 ${SW_HIDE}
  GetDlgItem $0 $HWNDPARENT 3
  ShowWindow $0 ${SW_HIDE}
  nsDialogs::Show
FunctionEnd

Function DonePageLeave
  ${NSD_GetState} $OpenCheckbox $0
  ${If} $0 = ${BST_CHECKED}
    nsis_tauri_utils::RunAsUser "$INSTDIR\${MAINBINARYNAME}.exe" ""
  ${EndIf}
FunctionEnd

; ----------------------------------------------------------------------- uninstall

Function un.onInit
  !insertmacro ReadOptions
  !insertmacro UseCurrentUser
FunctionEnd

Function un.ConfirmPage
  ${If} $PassiveMode = 1
  ${OrIf} $UpdateMode = 1
    Abort
  ${EndIf}
  nsExec::ExecToStack /TIMEOUT=20000 '"$INSTDIR\rigg.exe" installer preview'
  Pop $0
  Pop $Leaving
  ${If} $0 != "0"
    StrCpy $Leaving "All versions installed with ${PRODUCTNAME}, and their global tools"
  ${EndIf}

  !insertmacro MUI_HEADER_TEXT "Uninstall ${PRODUCTNAME}?" ""
  nsDialogs::Create 1018
  Pop $0
  ${If} $Leaving == ""
    ${NSD_CreateLabel} 0 6u 100% 12u "This removes ${PRODUCTNAME} from your PC."
    Pop $0
  ${Else}
    ${NSD_CreateLabel} 0 6u 100% 12u "These go too:"
    Pop $0
    ${NSD_CreateLabel} 0 24u 100% 90u "$Leaving"
    Pop $0
  ${EndIf}
  GetDlgItem $0 $HWNDPARENT 1
  SendMessage $0 ${WM_SETTEXT} 0 "STR:&Uninstall"
  nsDialogs::Show
FunctionEnd

Section Uninstall
  !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"

  ${If} $UpdateMode <> 1
    ; First, while `rigg.exe` is still there. If PATH can't be changed, nothing is deleted.
    nsExec::ExecToStack '"$INSTDIR\rigg.exe" installer remove'
    Pop $0
    Pop $1
    ${If} $0 == "3"
      StrCpy $InUse $1
    ${ElseIf} $0 == "1"
      SetErrorLevel 2
      MessageBox MB_ICONSTOP "${PRODUCTNAME} could not be taken off your PATH, so nothing was removed:$\r$\n$\r$\n$1" /SD IDOK
      Abort
    ${ElseIf} $0 != "0"
      StrCpy $InUse "$LOCALAPPDATA\rigg"
    ${EndIf}
  ${EndIf}

  ; Only the files the installer put there; the folder goes when that leaves it empty.
  Delete "$INSTDIR\${MAINBINARYNAME}.exe"
  {{#each binaries}}
    Delete "$INSTDIR\\{{this}}"
  {{/each}}
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"

  ${If} $UpdateMode <> 1
    !insertmacro DeleteAppUserModelId
    !insertmacro IsShortcutTarget "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    Pop $0
    ${If} $0 = 1
      !insertmacro UnpinShortcut "$SMPROGRAMS\${PRODUCTNAME}.lnk"
      Delete "$SMPROGRAMS\${PRODUCTNAME}.lnk"
    ${EndIf}
    DeleteRegKey HKCU "${UNINSTKEY}"
    DeleteRegKey HKCU "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty HKCU "${MANUKEY}"
    ; The app window's own data (WebView2), in a folder named after the app's id.
    !if "${BUNDLEID}" == ""
      !error "no bundle id"
    !endif
    RMDir /r "$APPDATA\${BUNDLEID}"
    RMDir /r "$LOCALAPPDATA\${BUNDLEID}"

    ${If} $InUse != ""
      SetErrorLevel 3
      MessageBox MB_ICONINFORMATION "${PRODUCTNAME} is gone, but some files were in use. You can delete them yourself:$\r$\n$\r$\n$InUse" /SD IDOK
    ${EndIf}
  ${EndIf}
SectionEnd
