; TokGlass installer hooks.
;
; The stock NSIS template only creates a desktop shortcut for silent/passive
; installs, or when the person ticks a checkbox on the last page. TokGlass is a
; small utility people expect to find on the desktop, so always create it, and
; always keep the Start menu entry (the main install already does that).

!macro NSIS_HOOK_POSTINSTALL
  Call CreateOrUpdateDesktopShortcut
!macroend

; Leaving a dead shortcut behind after uninstall is worse than none.
!macro NSIS_HOOK_PREUNINSTALL
  Delete "$DESKTOP\${PRODUCTNAME}.lnk"
!macroend
