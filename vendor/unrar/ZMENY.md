# Zmeny Komety v kópii `unrar` 0.5.8

Toto je upravená kópia balíka [unrar](https://crates.io/crates/unrar) 0.5.8
(<https://github.com/muja/unrar.rs>, autori Danyel Bayraktar a vjoki), licencia MIT alebo
Apache-2.0 – pôvodné licencie sú v `LICENSE-MIT` a `LICENSE-APACHE` a platia aj pre zmeny.
Kometa ju používa cez `[patch.crates-io]` v koreňovom `Cargo.toml`.

Zmenený je len obal v Ruste. Zdrojový kód knižnice UnRAR (RARLAB, Alexander Roshal) sa
nemení – prichádza nezmenený z balíka `unrar-ng-sys` 0.7.7 (UnRAR 7.21) a platí preň licencia
UnRAR (`licencie/UnRAR.txt` v koreni repozitára).

## Čo Kometa zmenila

- `Cargo.toml`: namiesto `unrar_sys` 0.5 používa `unrar-ng-sys` = 0.7.7 (novšia knižnica
  UnRAR 7); odstránené príklady, skúšky a `tempfile` (v kópii nie sú).
- `src/open_archive.rs`, zmena časti archívu (`UCM_CHANGEVOLUMEW`): meno ďalšej časti sa
  číta len po koncovú nulu. Pôvodný kód vždy skopíroval 2048 znakov, teda aj pamäť za krátkym
  menom – nedefinované správanie (v ladiacom zostavení pád).
- `src/open_archive.rs`, `FileHeader`: nové pole `redir_type` a funkcia `is_redirect()` –
  Kometa pri rozbaľovaní vynechá symbolické odkazy, junction a pevné odkazy.
- `src/open_archive.rs`, `From<HeaderDataEx>`: meno súboru sa najprv skopíruje zo zbalenej
  štruktúry (zarovnanie pamäte) a neznáme príznaky položky nezhodia program
  (`from_bits_truncate` namiesto `from_bits(..).unwrap()`).

Zmeny sú v kóde označené komentárom „Kometa:“.
