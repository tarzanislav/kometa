# Cudzie súčasti Komety

Kód Komety je vlastný (MIT). Cudzie súčasti majú vlastné licencie: väčšina je slobodná, knižnica UnRAR má licenciu s obmedzením a pomocníci yt-dlp a FFmpeg sú pod GPL.

Úplný zoznam s licenciami, autormi a plnými zneniami je v [THIRD-PARTY-LICENSES.md](../THIRD-PARTY-LICENSES.md) a v priečinku [`licencie/`](../licencie). Prehľad, na čo Kometa jednotlivé súčasti používa:

| súčasť | licencia | kde | na čo |
|---|---|---|---|
| [Svelte](https://svelte.dev) | MIT | rozhranie (preložené do `jadro/webui`) | komponenty rozhrania |
| [Vite](https://vite.dev), [TypeScript](https://www.typescriptlang.org) | MIT, Apache-2.0 | len zostavenie rozhrania | preklad rozhrania |
| [Atkinson Hyperlegible Next](https://www.brailleinstitute.org/freefont/) | SIL OFL 1.1 | rozhranie | písmo textu |
| [Bricolage Grotesque](https://github.com/ateliertriay/bricolage) | SIL OFL 1.1 | rozhranie | písmo nadpisov |
| Rust: tokio, reqwest, rustls, roxmltree, serde, clap, thiserror | MIT / Apache-2.0 | jadro v Ruste | asynchrónny beh, HTTP, XML, CLI |
| Rust: sha2, md-5, sha1 (RustCrypto), getrandom | MIT / Apache-2.0 | jadro v Ruste | kontrola yt-dlp (SHA-256), heslo Webshare, tajný kľúč okna |
| Rust: [keyring](https://github.com/hwchen/keyring-rs) | MIT / Apache-2.0 | jadro (Windows, macOS) | heslá v Správcovi poverení / Kľúčenke |
| [Tauri](https://tauri.app) 2 + pluginy dialog, clipboard-manager, single-instance | MIT / Apache-2.0 | aplikácia | natívne okno, dialógy, schránka, jedno spustenie |
| WebView2 (Windows), WebKit (macOS), WebKitGTK (Linux) | súčasť systému | aplikácia | zobrazenie rozhrania |
| [yt-dlp](https://github.com/yt-dlp/yt-dlp) (vydania na GitHube) | vlastný kód Unlicense, oficiálne spustiteľné súbory GPLv3+ | Kometa ho sama stiahne do `~/.kometa/nastroje` (samostatný program) | YouTube a ďalšie služby; overuje sa SHA-256 z vydania |
| [Deno](https://deno.com) (vydania denoland/deno) | MIT | Kometa ho sama stiahne do `~/.kometa/nastroje` (samostatný program) | JavaScript, ktorý yt-dlp potrebuje pre YouTube; overuje sa SHA-256 z vydania |
| FFmpeg ([BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds), GPL zostavenie) | GPL-3.0-or-later | aplikácia ho na požiadanie stiahne do `~/.kometa/nastroje` (samostatný program, nie súčasť Komety) | MP3, prevod Opus → AAC, zriedkavé formáty; overuje sa SHA-256 z vydania |
| Rust: [trash](https://github.com/Byron/trash-rs) | MIT | jadro v Ruste | presun stiahnutých súborov do Koša |
| Rust: [zip](https://github.com/zip-rs/zip2) | MIT | jadro v Ruste | rozbaľovanie ZIP (aj AES a ZipCrypto) |
| Rust: [sevenz-rust2](https://github.com/hasenbanck/sevenz-rust2) | Apache-2.0 | jadro v Ruste | rozbaľovanie 7z (aj AES) |
| Rust: [unrar](https://github.com/muja/unrar.rs) + knižnica UnRAR (RARLAB) | unrar: MIT/Apache-2.0 (upravená kópia `vendor/unrar`); UnRAR 7.21: licencia UnRAR – nie open-source, len na rozbaľovanie, nie na tvorbu RAR ([plné znenie](../licencie/UnRAR.txt)) | jadro v Ruste | rozbaľovanie RAR; skúšobný archív `jadro/testdata/zaheslovany.rar` je z balíka unrar |
| [tauri-plugin-notification](https://github.com/tauri-apps/plugins-workspace) | MIT / Apache-2.0 | aplikácia | oznámenie, keď strážca schránky zachytí odkaz |
| Prekladač [IRIS](https://github.com/tarzanislav/iris) 0.6.2 – prepis do Rustu | pôvodne Apache-2.0, autor dovolil MIT | jadro v Ruste (`jadro/src/preklad`) | offline preklad titulkov; modely `.iris` z vydaní IRIS (tc-big, MultiSlav CC BY 4.0, ostatné OPUS-MT Apache-2.0) nie sú súčasťou Komety |
| Prekladové modely z [vydania IRIS v0.6.2](https://github.com/tarzanislav/iris/releases/tag/v0.6.2): OPUS-MT tc-big RU→CS a RU→EN (Jörg Tiedemann a Helsinki-NLP), MultiSlav CS→SK (Allegro.com a Laniqo.com) | **CC BY 4.0**; upravené: prevod do formátu IRIS, kvantovanie int8 | stiahne ich Kometa na požiadanie (`~/.kometa/preklad/modely`, overenie SHA-256), nepribaľujú sa | offline preklad titulkov; autori v okne (Nastavenia → Preklad titulkov, O programe) a v [THIRD-PARTY-LICENSES.md](../THIRD-PARTY-LICENSES.md) |

Pravidlá pre nové súčasti: len licencie, ktoré dovoľujú použitie v projekte pod MIT (výnimka:
UnRAR, len na rozbaľovanie); súčasť musí byť nahraditeľná a zapísaná v tejto tabuľke aj
v [THIRD-PARTY-LICENSES.md](../THIRD-PARTY-LICENSES.md) – pri knižnici v Ruste spusti
`tools/licencie.sh`. Ďalšie pravidlá sú v [pravidla.md](pravidla.md). Modely a dátové sady pre AI (titulky,
preklad, hlasy) sa sem zapíšu tiež, s licenciou dát – pozri [plan-ai.md](plan-ai.md).
