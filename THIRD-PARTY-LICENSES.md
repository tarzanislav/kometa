# Licencie cudzích súčastí (Third-party licenses)

**Kód Komety je pod licenciou [MIT](LICENSE).** Inštalačné balíky a program `kometa` obsahujú aj
cudzie súčasti s inými licenciami. Plné znenia licencií sú v priečinku [`licencie/`](licencie),
ktorý je pribalený aj v inštalátoroch (priečinok `licencie` v nainštalovanej Komete, v macOS
`Kometa.app/Contents/Resources/licencie`). Program `kometa` ich vypíše príkazom `kometa licencie`.

*Kometa's own code is MIT-licensed. Release packages also contain third-party components under
their own licenses, listed below; full texts are in [`licencie/`](licencie).*

## Zabudované v programe

| súčasť | autor | licencia | plné znenie |
|---|---|---|---|
| **UnRAR 7.21** (beta 1) – knižnica na rozbaľovanie RAR, cez balík [unrar-ng-sys](https://crates.io/crates/unrar-ng-sys) 0.7.7 | © Alexander Roshal (RARLAB) | **licencia UnRAR – nie je open-source:** voľne použiteľná a šíriteľná, ale len na rozbaľovanie; nesmie sa použiť na vývoj archivátora kompatibilného s RAR ani na obnovu kompresného algoritmu RAR | [`licencie/UnRAR.txt`](licencie/UnRAR.txt) |
| [unrar](https://github.com/muja/unrar.rs) 0.5.8 – obal v Ruste, upravená kópia v [`vendor/unrar`](vendor/unrar) (zmeny v [ZMENY.md](vendor/unrar/ZMENY.md)) | Danyel Bayraktar, vjoki | MIT alebo Apache-2.0 | [`vendor/unrar/LICENSE-MIT`](vendor/unrar/LICENSE-MIT), [`LICENSE-APACHE`](vendor/unrar/LICENSE-APACHE) |

Zdrojový kód UnRAR Kometa nemení (prichádza nezmenený v balíku unrar-ng-sys). Z licencie UnRAR,
bod 2: *„UnRAR source code may be used in any software to handle RAR archives without limitations
free of charge, but cannot be used to develop RAR (WinRAR) compatible archiver and to re-create
RAR compression algorithm, which is proprietary. Distribution of modified UnRAR source code in
separate form or as a part of other software is permitted, provided that full text of this
paragraph, starting from "UnRAR source code" words, is included in license, or in documentation
if license is not available, and in source code comments of resulting package."*

### Prekladač titulkov (prepis IRIS)

Modul `jadro/src/preklad` je prepis prekladača [IRIS](https://github.com/tarzanislav/iris) 0.6.2
(© 2026 tarzanislav) z C# do Rustu. IRIS je pod licenciou Apache-2.0; autor dovolil kód prevziať do
Komety pod licenciou MIT. Skúšobné modely SentencePiece v `jadro/testdata/preklad/tokenizer` sú zo
skúšok IRIS (natrénované na vymyslenom texte), malé modely `.iris` tam vyrobil kód IRIS z náhodných čísel.

Funkcia e^x log-softmaxu v `jadro/src/preklad/jadra/exp.rs` je prepis `VectorMath.ExpSingle` z
[.NET](https://github.com/dotnet/runtime) (© .NET Foundation and Contributors, **MIT**), ktorý
vychádza z `vrs4_expf` knižnice [AMD aocl-libm-ose](https://github.com/amd/aocl-libm-ose)
(© 2019-2022 Advanced Micro Devices, Inc., **BSD-3-Clause**) – aby preklad vyšiel na bit ako v IRIS.
Plné znenia: [`licencie/dotnet-ExpSingle.txt`](licencie/dotnet-ExpSingle.txt).

Prekladové modely (súbory `.iris` z vydaní IRIS) nie sú v repozitári ani v inštalátoroch – Kometa
si ich stiahne na požiadanie; autori a licencie sú v časti
[Prekladové modely](#prekladové-modely-ktoré-si-kometa-stiahne-nie-sú-jej-súčasťou).

### Prepis reči (pomocník kometa-rec)

Samostatný program `rec/` (titulky z dabingu) – je v inštalátoroch a balíkoch Komety vedľa nej a ako
súbor `kometa-rec-…` k programu noGUI.

| súčasť | autor | licencia | plné znenie |
|---|---|---|---|
| [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) 0.6.0 cez balíky transcribe-cpp, transcribe-cpp-sys a transcribe-cpp-types | © 2026 The transcribe.cpp authors | MIT | [`licencie/transcribe-cpp.txt`](licencie/transcribe-cpp.txt) |
| [ggml](https://github.com/ggml-org/ggml) – výpočty (v transcribe.cpp) | © 2023–2026 The ggml authors | MIT | tamže |
| [miniz](https://github.com/richgel999/miniz) (v transcribe.cpp) | © 2013–2014 RAD Game Tools and Valve Software, © 2010–2014 Rich Geldreich and Tenacious Software LLC | MIT | tamže |
| [Silero VAD](https://github.com/snakers4/silero-vad) – hľadanie reči: kód v transcribe.cpp a model `rec/testdata/ggml-silero-v6.2.0.bin` ([ggml-org/whisper-vad](https://huggingface.co/ggml-org/whisper-vad), SHA-256 `2aa269b7…`) | © 2020–present Silero Team | MIT | tamže |

Modely na prepis reči nie sú v repozitári ani v inštalátoroch. Kometa si ich stiahne na požiadanie
(*Nastavenia → Titulky z dabingu*) v pripnutej revízii a overí ich SHA-256; adresy a súčty sú len
v `jadro/src/rec/katalog.rs`. Súbory sú upravené: prevod do formátu GGUF a kvantovanie Q8_0.

| model | autor | licencia | úprava | sťahuje sa |
|---|---|---|---|---|
| [Canary 1B v2](https://huggingface.co/nvidia/canary-1b-v2) | NVIDIA | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) | [handy-computer](https://huggingface.co/handy-computer) | áno |
| [Parakeet Ultra](https://huggingface.co/moondream/parakeet-ultra) | NVIDIA, Moondream | CC BY 4.0 | handy-computer | áno |
| [Whisper large-v3](https://huggingface.co/openai/whisper-large-v3) | OpenAI | Apache 2.0 | handy-computer | áno |
| [Whisper large-v3 SK](https://huggingface.co/kinit/whisper-large-v3-sk) | OpenAI; Kempelen Institute of Intelligent Technologies (KInIT) | Apache 2.0 | prevod do GGUF Q8_0 | zatiaľ nie (nezverejnené) |
| [Parakeet TDT 0.6B v3 SK](https://huggingface.co/kinit/parakeet-tdt-0.6b-v3-sk) | NVIDIA; Kempelen Institute of Intelligent Technologies (KInIT) | CC BY 4.0 | prevod do GGUF Q8_0 | zatiaľ nie (nezverejnené) |
| [Whisper large-v3-turbo SK](https://huggingface.co/kinit/whisper-large-v3-turbo-sk) | OpenAI; Kempelen Institute of Intelligent Technologies (KInIT) | MIT | prevod do GGUF Q8_0 | zatiaľ nie (nezverejnené) |

Merania (`tests/rec_meranie.py`) bežia len na serveri GitHub na verejných nahrávkach
([FLEURS](https://huggingface.co/datasets/google/fleurs), Google, CC BY 4.0; dve nahrávky gitary
z Wikimedia Commons, CC0).

### Knižnice v Ruste

Jadro a aplikácia používajú knižnice z [crates.io](https://crates.io) – napr. tokio, reqwest,
rustls, serde, clap, zip, sevenz-rust2, lzma-rust2, lofty, cd-da-reader, trash, keyring a
[Tauri](https://tauri.app) 2. Ich licencie: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC,
Zlib, Unicode-3.0, BSL-1.0, CC0-1.0 a ďalšie uvedené nižšie. **Úplný zoznam knižníc s textami
licencií: [`licencie/rust-crates.html`](licencie/rust-crates.html)** (generuje
[`tools/licencie.sh`](tools/licencie.sh) z `Cargo.lock`).

Osobitne:

| knižnica | licencia | poznámka |
|---|---|---|
| cssparser, cssparser-macros, selectors, dtoa-short, option-ext | MPL-2.0 | nezmenené; zdrojový kód je na crates.io (napr. <https://crates.io/crates/cssparser>) |
| ring | Apache-2.0 a ISC | kryptografia pre TLS |
| webpki-roots | CDLA-Permissive-2.0 | zoznam koreňových certifikátov |
| libbz2-rs-sys | bzip2-1.0.6 | rozbaľovanie bzip2 |
| brotli | BSD-3-Clause a MIT | |
| encoding_rs | (Apache-2.0 alebo MIT) a BSD-3-Clause | |
| ICU4X (icu_*) | Unicode-3.0 | |

### Rozhranie

| súčasť | licencia | plné znenie |
|---|---|---|
| [Svelte](https://svelte.dev) 5 | MIT | preložené do `jadro/webui` |
| písmo [Atkinson Hyperlegible Next](https://github.com/googlefonts/atkinson-hyperlegible-next) (© 2020–2024 The Atkinson Hyperlegible Next Project Authors) | SIL OFL 1.1 | [`licencie/OFL-AtkinsonHyperlegibleNext.txt`](licencie/OFL-AtkinsonHyperlegibleNext.txt) |
| písmo [Bricolage Grotesque](https://github.com/ateliertriay/bricolage) (© 2022 The Bricolage Grotesque Project Authors) | SIL OFL 1.1 | [`licencie/OFL-BricolageGrotesque.txt`](licencie/OFL-BricolageGrotesque.txt) |

Linux AppImage obsahuje aj systémové knižnice (WebKitGTK, GTK 3, GLib, libsoup a ďalšie –
prevažne LGPL), nezmenené, tak ako ich dodáva Ubuntu; zdrojový kód je v balíkoch Ubuntu
(<https://packages.ubuntu.com>).

## Samostatné programy, ktoré si Kometa stiahne (nie sú jej súčasťou)

Tieto programy nie sú v repozitári ani v inštalátoroch. Kometa ich na požiadanie (yt-dlp a Deno aj
sama po prvom spustení) stiahne z ich oficiálnych vydaní do `~/.kometa/nastroje`, overí súčtom
SHA-256 a spúšťa ako samostatné programy.

| program | odkiaľ | licencia |
|---|---|---|
| [yt-dlp](https://github.com/yt-dlp/yt-dlp) | oficiálne vydania `github.com/yt-dlp/yt-dlp/releases` (`yt-dlp.exe`, `yt-dlp_macos`, `yt-dlp_linux`) | vlastný kód Unlicense; oficiálne spustiteľné súbory ako celok **GPLv3+** (pozri `THIRD_PARTY_LICENSES.txt` v yt-dlp) |
| [Deno](https://deno.com) | oficiálne vydania `github.com/denoland/deno/releases` | MIT |
| [FFmpeg](https://ffmpeg.org) | zostavenia [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds) („gpl“, Windows a Linux); v macOS cez Homebrew | **GPL-3.0-or-later**; zdrojový kód na <https://ffmpeg.org> a v BtbN/FFmpeg-Builds |

## Prekladové modely, ktoré si Kometa stiahne (nie sú jej súčasťou)

Offline preklad titulkov používa modely z [vydania IRIS v0.6.2](https://github.com/tarzanislav/iris/releases/tag/v0.6.2).
Kometa ich nepribaľuje: na požiadanie (Nastavenia → Preklad titulkov) ich stiahne do
`~/.kometa/preklad/modely`, overí veľkosť a súčet SHA-256 podľa `packs.json` vydania, alebo použije
rovnaký súbor (zhodný SHA-256) z priečinka aplikácie IRIS – len na čítanie. Autori a licencie podľa
`NOTICE.txt` vydania:

| model (súbor) | pôvodný model | autori | licencia |
|---|---|---|---|
| RU → CS (`opus-mt-tc-big-zle-zlw-ru-cs-int8.iris`) | OPUS-MT (Tatoeba Challenge) [Helsinki-NLP/opus-mt-tc-big-zle-zlw](https://huggingface.co/Helsinki-NLP/opus-mt-tc-big-zle-zlw/tree/e14020b99526d830084be270a1051dca51090eeb), revízia `e14020b` | Jörg Tiedemann and the Language Technology Research Group at the University of Helsinki (Helsinki-NLP) | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| CS → SK (`multislav-bidi-ces-slk-cs-sk-int8.iris`) | MultiSlav [allegro/BiDi-ces-slk](https://huggingface.co/allegro/BiDi-ces-slk/tree/5589b9319b612f1875fd82a18d4474e1def186e4), revízia `5589b93` | Machine Learning Research at Allegro.com (Artur Kot, Mikołaj Koszowski, Wojciech Chojnowski, Mieszko Rutkowski) and Laniqo.com (Artur Nowakowski, Kamil Guttmann, Mikołaj Pokrywka) | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| RU → EN (`opus-mt-tc-big-zle-en-ru-en-int8.iris`) | OPUS-MT (Tatoeba Challenge) [Helsinki-NLP/opus-mt-tc-big-zle-en](https://huggingface.co/Helsinki-NLP/opus-mt-tc-big-zle-en/tree/09a40f722d6d8b76aaad6fe51a06c914622a13d1), revízia `09a40f7` | Jörg Tiedemann and the Language Technology Research Group at the University of Helsinki (Helsinki-NLP) | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |

**Upravené:** prevod do formátu IRIS (vlastné mená tenzorov, váhy nezmenené) a kvantovanie int8
(jedna mierka na riadok) – zmeny pôvodných modelov. Modely sú poskytnuté tak, ako sú, bez záruk,
ako hovoria ich licencie; ich autori Kometu ani IRIS nepodporujú. Citácie: OPUS-MT – Tiedemann
a kol. 2023 (*Democratizing neural machine translation with OPUS-MT*), Tiedemann a Thottingal 2020,
Tiedemann 2020 (*The Tatoeba Translation Challenge*); MultiSlav – Kot a kol. 2025
(arXiv:2502.14509).

## Systémové nástroje a služby

- **Nepribalené systémové nástroje:** cdrskin / libburn (GPL, Linux – napaľovanie), `drutil`
  (macOS), IMAPI2 a WebView2 (Windows), WebKit (macOS). Kometa ich len spúšťa alebo používa.
- **[MusicBrainz](https://musicbrainz.org)** (údaje o hudobných CD): základné údaje sú CC0. Kometa
  sa predstaví menom (User-Agent) a pýta sa najviac raz za sekundu.
- **[Cover Art Archive](https://coverartarchive.org)** (obaly CD): obrázky patria ich vlastníkom;
  Kometa ich ukladá len k CD používateľa.

## Nová súčasť

Každú novú cudziu súčasť (knižnicu, písmo, model, pomocníka) treba zapísať sem; pri knižnici
v Ruste stačí spustiť `tools/licencie.sh`. Pravidlá sú v [docs/pravidla.md](docs/pravidla.md).
