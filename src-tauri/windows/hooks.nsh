; Installer hooks (tauri.conf.json, bundle.windows.nsis.installerHooks).

; No install hook: the exe already installed may be a version without these flags, and it would start as the app and
; block the installer until closed. An update relaunches Ridge, which hides the indicator again or gives it back.

; Windows' notification banners that Ridge turned off, and the volume and brightness indicator and the taskbar it keeps
; hidden, come back, and so do the Windows keys the bar took (banners.rs, osd.rs, taskbar/explorer.rs, taskbar/keys.rs). Runs before the uninstaller closes Ridge through the Restart
; Manager, which ends Ridge with WM_ENDSESSION (tao turns that into RunEvent::Exit, where Ridge restores again).
!macro NSIS_HOOK_PREUNINSTALL
  ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --restore-banners'
  ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --restore-osd'
  ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --restore-taskbar'
  ${If} $UpdateMode <> 1
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --uninstall-hooks'
    ; Ridge's sensor reader in Program Files, where it is on: one administrator prompt, so not in a silent uninstall.
    ${IfNot} ${Silent}
      ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --sensors-uninstall'
    ${EndIf}
  ${EndIf}
!macroend

; Mark the hook-removal record as finished only when uninstall actually completes without deleting app data
; and not in update mode. Runs after Tauri's DeleteAppData step removes $APPDATA\${BUNDLEID}.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
  ${AndIf} $DeleteAppDataCheckboxState <> 1
    SetShellVarContext current
    ${If} ${FileExists} "$APPDATA\${BUNDLEID}\hook-lifecycle.json"
      FileOpen $0 "$APPDATA\${BUNDLEID}\hook-lifecycle.done" w
      FileWrite $0 "uninstalled"
      FileClose $0
    ${EndIf}
  ${EndIf}
!macroend
