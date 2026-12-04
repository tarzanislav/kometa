; Kometa – doplnky inštalátora NSIS (Tauri: bundle > windows > nsis > installerHooks).
;
; Aktualizácia z Komety spúšťa inštalátor s /P (priebeh bez otázok) a Kometa sa pritom sama
; zatvára. Šablóna Tauri hneď na začiatku inštalácie zisťuje (Restart Manager), či Kometa ešte
; beží. Keď ju zastihne práve pri zatváraní, nedokáže ju ukončiť, ohlási „Insufficient permissions
; to close Kometa“ a inštalácia skončí. Preto inštalátor bez otázok najprv počká, kým sa Kometa
; naozaj zatvorí (najviac 60 s), a až potom príde kontrola šablóny. Nič sa neobchádza: ak Kometa
; beží ďalej, rozhodne kontrola šablóny ako doteraz.

!include LogicLib.nsh

!macro NSIS_HOOK_PREINSTALL
  ; len bez otázok (/P z aktualizácie alebo /S) – bežná inštalácia sa na bežiacu Kometu opýta sama
  ${If} $PassiveMode = 1
  ${OrIf} ${Silent}
    !insertmacro KOMETA_POCKAJ_NA_ZATVORENIE "$INSTDIR\${MAINBINARYNAME}.exe" 240
  ${EndIf}
!macroend

; To isté pred odinštalovaním – inštalátor bez otázok ho spúšťa pri preinštalovaní rovnakej verzie.
!macro NSIS_HOOK_PREUNINSTALL
  ${If} $PassiveMode = 1
  ${OrIf} ${Silent}
    !insertmacro KOMETA_POCKAJ_NA_ZATVORENIE "$INSTDIR\${MAINBINARYNAME}.exe" 240
  ${EndIf}
!macroend

; Počká, kým súbor programu nepoužíva žiadny proces (bežiaci program sa nedá otvoriť na zápis),
; najviac `pokusov` × 250 ms. Nič nezapisuje ani nemení.
!macro KOMETA_POCKAJ_NA_ZATVORENIE subor pokusov
  Push $R8
  Push $R9
  ${If} ${FileExists} "${subor}"
    StrCpy $R9 0
    ${Do}
      ClearErrors
      FileOpen $R8 "${subor}" a
      ${IfNot} ${Errors}
        FileClose $R8
        ${ExitDo}
      ${EndIf}
      ${If} $R9 = 0
        DetailPrint "Čakám, kým sa Kometa zatvorí…"
      ${EndIf}
      IntOp $R9 $R9 + 1
      ${If} $R9 >= ${pokusov}
        DetailPrint "Kometa sa nezatvorila včas."
        ${ExitDo}
      ${EndIf}
      Sleep 250
    ${Loop}
  ${EndIf}
  Pop $R9
  Pop $R8
!macroend
