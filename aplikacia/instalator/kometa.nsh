; Kometa – doplnky inštalátora NSIS (Tauri: bundle > windows > nsis > installerHooks).
;
; Aktualizácia z Komety spúšťa inštalátor s /P (priebeh bez otázok) a Kometa sa pritom sama
; zatvára. Šablóna Tauri hneď na začiatku inštalácie zisťuje (Restart Manager), či Kometa ešte
; beží. Keď ju zastihne práve pri zatváraní, nedokáže ju ukončiť, ohlási „Insufficient permissions
; to close Kometa“ a inštalácia skončí. Preto inštalátor bez otázok najprv počká, kým sa Kometa
; naozaj zatvorí (najviac 60 s), a až potom príde kontrola šablóny. Nič sa neobchádza: ak Kometa
; beží ďalej, rozhodne kontrola šablóny ako doteraz.
;
; Pomocník kometa-rec.exe (titulky z dabingu) skončí sám hneď, ako zanikne Kometa, ktorá ho spustila.
; Inštalátor na to počká; keby predsa ostal visieť, ukončí ho – inak by sa jeho súbor nedal vymeniť
; a aktualizácia by zlyhala. O prácu sa nepríde, prepis pokračuje po častiach.

!include LogicLib.nsh

!macro NSIS_HOOK_PREINSTALL
  ; len bez otázok (/P z aktualizácie alebo /S) – bežná inštalácia sa na bežiacu Kometu opýta sama
  ${If} $PassiveMode = 1
  ${OrIf} ${Silent}
    !insertmacro KOMETA_POCKAJ_NA_ZATVORENIE "$INSTDIR\${MAINBINARYNAME}.exe" 240
    !insertmacro KOMETA_UVOLNI_POMOCNIKA
  ${EndIf}
!macroend

; To isté pred odinštalovaním – inštalátor bez otázok ho spúšťa pri preinštalovaní rovnakej verzie.
!macro NSIS_HOOK_PREUNINSTALL
  ${If} $PassiveMode = 1
  ${OrIf} ${Silent}
    !insertmacro KOMETA_POCKAJ_NA_ZATVORENIE "$INSTDIR\${MAINBINARYNAME}.exe" 240
    !insertmacro KOMETA_UVOLNI_POMOCNIKA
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

; Pomocník: najprv 10 s čakania, potom ukončenie, ak jeho súbor v priečinku Komety stále niekto drží.
!macro KOMETA_UVOLNI_POMOCNIKA
  !insertmacro KOMETA_POCKAJ_NA_ZATVORENIE "$INSTDIR\kometa-rec.exe" 40
  Push $R8
  ${If} ${FileExists} "$INSTDIR\kometa-rec.exe"
    ClearErrors
    FileOpen $R8 "$INSTDIR\kometa-rec.exe" a
    ${If} ${Errors}
      DetailPrint "Ukončujem pomocný program kometa-rec."
      nsis_tauri_utils::KillProcessCurrentUser "kometa-rec.exe"
      Pop $R8
      !insertmacro KOMETA_POCKAJ_NA_ZATVORENIE "$INSTDIR\kometa-rec.exe" 20
    ${Else}
      FileClose $R8
    ${EndIf}
  ${EndIf}
  Pop $R8
!macroend
