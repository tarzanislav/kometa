# Pravidlá pre kód a dokumentáciu Komety

Krátke pravidlá, aby repozitár ostal v poriadku voči autorom, službám aj licenciám. Platia pre
každú zmenu (aj pre AI pomocníkov).

## Skúšky a príklady

- **Žiadne skutočné odkazy ani ID** v skúškach, príkladoch, dokumentácii a obrázkoch: nie skutočné
  videá (YouTube, Vimeo, TikTok, Instagram, Facebook…), kanály, súbory z úložísk (Webshare,
  Fastshare, Datoid), názvy filmov, seriálov, hudby ani skutočné kurzy a ich predajcovia.
  Použi vymyslené: ID YouTube `skuska00001` (11 znakov `[A-Za-z0-9_-]`), Vimeo `123456789`
  s kľúčom `abcdef1234`, domény `example.org`, `example.com`, `*.example`.
- **Skúšky len na napodobených serveroch** (lokálne servery v `tests/` a v skúškach v Ruste),
  nikdy proti skutočným službám.
- Snímky obrazovky do `docs/` len s vymyslenými údajmi.

## Žiadne obchádzanie ochrán

V Komete nesmie byť kód, ktorý obchádza ochrany služieb alebo obsahu:

- DRM a ochrany diskov proti kopírovaniu – Kometa ich odmietne;
- podpisy a parameter „n“ YouTube, PO tokeny, riešenie výziev proti botom;
- napodobňovanie odtlačku TLS, `--impersonate`, `--extractor-args` s PO tokenom alebo iným klientom;
- vlastné čítanie cookies z prehliadača používateľa (prihlásenie z prehliadača rieši len yt-dlp,
  keď ho používateľ v Účtoch zapne; kurzy používajú prihlásenie z vlastného okna Komety).

## Cudzie súčasti

- **yt-dlp a FFmpeg nikdy nepribaliť** do inštalátora ani do repozitára – Kometa ich sťahuje
  z oficiálnych vydaní ako samostatné programy (rovnako Deno).
- **Každá nová súčasť** (knižnica, písmo, model, pomocník, dáta) sa zapíše do
  [THIRD-PARTY-LICENSES.md](../THIRD-PARTY-LICENSES.md) a [zdroje.md](zdroje.md); plné znenie
  licencie, ktoré treba šíriť, ide do priečinka `licencie/`.
- Po zmene `Cargo.lock` spusti `tools/licencie.sh` (aktualizuje `licencie/rust-crates.html`);
  CI to kontroluje.
- Len licencie, ktoré dovoľujú použitie v projekte pod MIT. Nová licencia sa najprv posúdi a
  zapíše do `about.toml`.
