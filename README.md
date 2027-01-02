<p align="center"><img src="assets/kometa_256.png" width="96" alt="Kometa"></p>

<h1 align="center">Kometa</h1>

<p align="center">Sťahovanie videí a súborov z webu – s pokračovaním prerušeného sťahovania<br>
YouTube · Vimeo (aj vložené) · Facebook · Instagram · TikTok · Webshare · Fastshare · Datoid · kurzy a články</p>

![Sťahovanie](docs/stahovanie.png)

## Čo Kometa vie

- **Moderné rozhranie** so 7 farebnými témami, každou v dennom aj nočnom režime (alebo podľa systému). Priebeh sťahovania je kométa so svietiacim jadrom; front má náhľady videí. Odkazy stačí vložiť `Ctrl+V` alebo pretiahnuť z prehliadača. Viac v [docs/dizajn.md](docs/dizajn.md).
- **Sťahuje z YouTube, Facebooku, Instagramu, TikToku** a z ďalších viac ako 1000 stránok, ktoré podporuje [yt-dlp](https://github.com/yt-dlp/yt-dlp), aj z priamych odkazov na súbory.
- **Skener stránok.** Nájde video vložené na stránke: prehrávače (Vimeo, YouTube, Wistia…), streamy HLS/DASH, `<video>`. Reklamné videá do výberu neberie a prehrávaču pošle adresu stránky, na ktorej je vložený – ako prehliadač.
- **Viac spojení naraz.** Veľké súbory sa delia na úseky; voľné spojenie prevezme polovicu najväčšieho zvyšku a pri odmietnutí serverom (429/503) sa počet spojení sám zníži. Streamy HLS/DASH sa sťahujú po viacerých kúskoch súčasne.
- **Playlisty a kanály.** Celý playlist alebo kanál YouTube (Videá, Shorts, Naživo) so zoznamom na výber: všetky, najnovších N alebo podľa filtra názvu. Ukladá sa do priečinka s názvom playlistu.
- **Webshare.cz, Fastshare.cz a Datoid.cz** cez tvoj vlastný účet (Webshare a Datoid cez ich rozhranie pre programy). Súbory chránené heslom: heslo zadáš pri odkaze alebo pri položke.
- **Archívy sa po stiahnutí samy rozbalia** – ZIP, 7z a RAR, aj zaheslované a rozdelené na časti (`.part1.rar`, `.7z.001`…). Rozdelený archív sa rozbalí, keď sú stiahnuté všetky časti.
- **Strážca schránky** (aplikácia): skopíruješ odkaz (`Ctrl+C`) a Kometa ho zachytí – len odloží, alebo hneď stiahne.
- **Kurzy po prihlásení** (aplikácia): vlastné okno prehliadača, v ktorom sa prihlásiš; Kometa načíta lekcie kurzu a stiahne ich do priečinkov podľa kapitol. Video chránené DRM nestiahne.
- **Pokračovanie prerušeného sťahovania.** Pri pauze, výpadku siete aj po zatvorení programu sa pokračuje od miesta, kde sa skončilo. Keď odkaz z úložiska vyprší, Kometa si vypýta nový.
- **Front sťahovania**: viac súborov naraz, pauza a pokračovanie, front ostane uložený aj po reštarte.
- **Šetrenie linky:** Kometa nezahltí domácu sieť – strop pre všetko, čo sťahuje (75, 50, 25 % linky, pevná rýchlosť alebo inak cez deň a v noci). Prepína sa hneď v bočnom paneli, platí okamžite aj počas sťahovania. Kapacitu linky Kometa zmeria (asi 10 s), naučí sa z bežného sťahovania alebo ju zadáš podľa zmluvy.
- **Jazykové stopy z YouTube**: z videí s preloženým zvukom stiahne vybrané jazyky a spojí ich s videom do jedného `.mkv` alebo `.mp4`. Predvolené poradie je CZ, SK, EN, PL, HU, RU (zmeníš ho ťahaním) a pôvodná stopa ide na koniec. Pri každom jazyku zvolíš AAC, Opus alebo oboje; stopy idú po jazykoch – CZ (AAC), CZ (Opus), SK (AAC)… Jazyky zvolíš aj pre celý playlist či kanál naraz.
- **Názvy videí z YouTube po česky či slovensky**: názov videa (aj meno súboru) v prvom jazyku, v ktorom ho video na YouTube má – predvolene čeština → slovenčina → angličtina → pôvodný názov (poradie zmeníš v Nastaveniach). Pôvodný názov ostane v súbore ako ďalšia značka.
- **Offline preklad titulkov (IRIS):** titulky z ruštiny do češtiny, slovenčiny a angličtiny bez internetu a bez YouTube – pri sťahovaní z YouTube aj pre tvoje vlastné videá a priečinky (karta *Titulky a preklad*). Preklady sú pokope v priečinku prekladov (*1 Na preklad → 2 Prekladá sa → 3 Preložené*) a nič, čo čaká na preklad, nezmaže žiadne hromadné mazanie.
- **Titulky z dabingu:** z českého dabingu vytvorí Kometa titulky priamo v tvojom počítači – prepíše reč, opraví začiatky viet podľa zvuku a vloží ich do videa. Zvuk ani text nikam neodchádza. Slovenčina pribudne po zverejnení slovenských modelov.
- **Titulky, kapitoly, údaje o videu a obrázok priamo v súbore** – v MKV aj v MP4, vlastným kódom bez FFmpeg. Titulky v CZ, SK, EN a v origináli (aj automatický preklad YouTube), kapitoly z YouTube, názov, autor, dátum, odkaz a popis videa, náhľad ako obrázok súboru; dabing a pôvodný jazyk sú označené (prehrávače a Jellyfin to ukážu).
- **Konverzia videa:** jeden súbor aj celé série v podpriečinkoch – napr. AV1 alebo VP9 → H.264, Opus → AAC, do MP4 pre TV a mobil alebo menšieho HEVC. Prekóduje sa len to, čo treba, obraz kóduje grafická karta (NVIDIA, Intel, AMD, Apple), ak ju máš. Výsledky idú do vlastného priečinka pre konverzie (oddelene od stiahnutých súborov) s rovnakou štruktúrou priečinkov ako zdroj.
- **Konverzia zvuku:** hudba do MP3 (LAME VBR aj CBR), AAC, Opus, Ogg Vorbis, WMA, FLAC, ALAC a WAV – celé albumy, viac súborov naraz. Značky a obal sa zachovajú a dajú sa upraviť (aj hromadne, z názvu súboru, obal z priečinka), súbory sa roztriedia podľa vzoru `{interpret}/{album} ({rok})/{cislo} - {nazov}`. Hlasitosť cez **ReplayGain 2.0** (len značky, skladba aj album) alebo skutočnou úpravou podľa EBU R128; album sa meria presne podľa normy nad celým albumom. Čo už je v cieľovom formáte, sa neprekóduje.
- **Hudobné CD:** vlož CD a Kometa ho uloží do FLAC, MP3 či iného formátu – album, názvy skladieb a obal nájde v MusicBrainz, súbory roztriedi podľa značiek. Presné čítanie overí každú skladbu dvojitým čítaním. Chránené a šifrované disky slušne odmietne.
- **Napaľovanie:** zvukové CD zo skladieb (MP3, FLAC…) s vyrovnanou hlasitosťou, ktoré prehrá aj starý prehrávač a auto; dátové CD a DVD zo súborov a priečinkov (ISO 9660 + Joliet) a hotové obrazy ISO. Disk sa uzavrie a overí, prepisovateľný disk sa dá vymazať. Vo Windows cez systémové IMAPI2, v macOS a Linuxe zatiaľ skúšobne.
- **Rovnaká hlasitosť zvuku (EBU R128):** tiché dialógy, hlasné efekty aj rozdiely medzi dielmi seriálu sa vyrovnajú – zvuk sa celý zmeria a v dvoch prechodoch presne upraví na −16 LUFS (TV a mobil) alebo −23 LUFS (vysielanie), špičky pod −1 dBTP. Voliteľne zjemnenie dynamiky na nočné pozeranie. Obraz sa pri tom neprekóduje.
- **Aktualizácia po kliknutí:** novú verziu Kometa nájde na GitHube, stiahne a overí kontrolným súčtom; nainštaluje ju, len keď na to klikneš – nikdy sama.
- Formáty: najlepšia kvalita, **Full HD 1080p presne** (keď ho video nemá, najbližšia kvalita), MP4 pre TV a mobil, najviac 1080p alebo 720p, MP3, zvuk v pôvodnej kvalite.

| Nastavenia a témy | Nočný režim |
|---|---|
| ![Nastavenia](docs/nastavenia.png) | ![Noc](docs/stahovanie-noc.png) |

| Téma Súmrak | Nastavenia v noci |
|---|---|
| ![Súmrak](docs/tema-sumrak.png) | ![Nastavenia v noci](docs/nastavenia-noc.png) |

## Inštalácia

Z [Vydaní (Releases)](https://github.com/tarzanislav/kometa/releases) stiahni súbor pre svoj systém:

- **Windows 10/11:** `Kometa-X.Y.Z-windows-x64-setup.exe` – inštaluje sa len pre teba, bez práv správcu. Inštalátor nie je digitálne podpísaný, preto Windows ukáže „Windows ochránil váš počítač“ → **Ďalšie informácie → Spustiť aj tak**.
- **macOS 11+ (Apple Silicon aj Intel):** `Kometa-X.Y.Z-macos.dmg` – presuň Kometu do Aplikácií. Pri prvom spustení: pravé tlačidlo → **Otvoriť** (alebo Nastavenia systému → Súkromie a bezpečnosť → **Aj tak otvoriť**).
- **Linux:** `Kometa-X.Y.Z-linux-x86_64.AppImage` (stačí povoliť spustenie) alebo `Kometa-X.Y.Z-linux-amd64.deb` pre Ubuntu/Debian.
- **Bez inštalácie, pre príkazový riadok:** `kometa-X.Y.Z-…-noGUI` je jeden súbor bez vlastného okna (dvojklikom sa nič neotvorí). Príkaz `kometa okno` z neho otvorí rozhranie v okne Edge/Chrome, ostatné príkazy sú v časti o jadre nižšie. Na bežné používanie stačí aplikácia vyššie. Na titulky z dabingu si k nemu stiahni aj `kometa-rec-X.Y.Z-…` rovnakej verzie a daj ho do toho istého priečinka bez premenovania (v macOS a Linuxe mu povoľ spustenie); v aplikácii už je. Obidva súbory drž vo vlastnom priečinku, nie medzi stiahnutými súbormi.

Kontrolné súčty všetkých súborov sú v `SHA256SUMS.txt`.

### Prechod z Kometa pre Python

Kometa 2.0 je už len aplikácia – Kometa pre Python sa ďalej nevydáva. Ak ju ešte máš, nainštaluj aplikáciu (vo verzii 1.12 to urobí tlačidlo **Prejsť na aplikáciu**). Aplikácia prevezme nastavenia a účty a pri prvom spustení aj nedokončené sťahovania z frontu. Python, FFmpeg ani Deno, ktoré inštaloval `Instalacia.bat`, aplikácia nepotrebuje: pomocníkov si stiahne sama. Priečinok so starou Kometou potom môžeš zmazať.

## Používanie

### Sťahovanie
1. Vlož jeden alebo viac odkazov (každý na nový riadok), klikni na **Vložiť zo schránky**, stlač `Ctrl+V` kdekoľvek v okne alebo odkaz pretiahni z prehliadača. Pod poľom vidíš, čo Kometa v odkazoch rozpoznala.
2. Vyber formát a klikni na **Stiahnuť** (alebo `Enter`). Formát platí len pre videostránky (YouTube, Vimeo…); súbory z Webshare a Fastshare sa stiahnu tak, ako sú na úložisku – s pôvodným názvom a príponou. Odkaz môže byť aj na bežnú stránku (kurz, článok): ak ju yt-dlp nepozná, Kometa ju prehľadá skenerom – jedno video stiahne hneď, viac videí pridá do frontu.
   - **Playlist alebo kanál** ukáže mriežku videí; vyber všetky, žiadne, najnovších N alebo hľadaj v názvoch. Pri YouTube zapni nad videami **S jazykovými stopami** – ukáže sa výber jazykov pre všetky vybrané videá naraz (viac nižšie).
   - **Prehľadať stránku** ukáže všetko, čo sa na stránke našlo (prehrávače, streamy, videá, súbory); odporúčané sú vybrané. Pri videu chránenom heslom (Vimeo) ho zadaj dole v okne.
3. Front je rozdelený na *Sťahuje sa*, *V poradí*, *Nepodarilo sa* a *Hotové*. Pri každej položke je pauza alebo pokračovanie, kopírovanie odkazu a odstránenie; pri hotovej otvorenie priečinka, pri chybe vysvetlenie a **Skúsiť znova**. Hotovú položku odstrániš len zo zoznamu, alebo aj so súborom.
4. Tlačidlo **⋯** vedľa *Priečinok*:
   - **Vyčistiť front** – odstráni všetky položky (aj rozpracované); stiahnuté súbory ostanú na disku.
   - **Vymazať stiahnuté súbory…** – po potvrdení presunie do **Koša** súbory, ktoré stiahla Kometa, a vyčistí front. Iné súbory v priečinku ostanú; z Koša sa dajú obnoviť.

### Jazykové stopy (YouTube)
Pre videá, ktoré majú na YouTube viac zvukových stôp (preklad či dabing). Vlož odkaz a klikni na **Načítať jazyky**. Predvolené jazyky sú vybrané v poradí CZ, SK, EN, PL, HU, RU; poradie zmeníš ťahaním alebo šípkami, ďalšie jazyky pridáš kliknutím (zaradia sa za ne). Prvá stopa bude predvolená. Vyber, čo vytvoriť – **video s jazykmi**, **jazyky k tvojmu stiahnutému videu** alebo **len zvuk** – a formát **MKV** alebo **MP4**.

- **MKV** udrží všetky stopy vrátane kvalitnejšieho Opus.
- **MP4** má obraz H.264 a zvuk AAC – prehrá ho takmer každé zariadenie. Stopy Opus sa doň nepridávajú; H.264 dáva YouTube najviac v rozlíšení 1080p.

**Zvuk – AAC, Opus alebo oboje.** YouTube dáva preklady najmä vo formáte Opus, ktorý niektoré televízory, autorádiá a staršie prehrávače nevedia prehrať. Preto si pri jazykoch vyberieš:

- **AAC + Opus** (predvolené) – každý jazyk dvakrát: AAC, ktorý prehrá každý prehrávač, a hneď za ním ten istý jazyk v kvalitnejšom Opus;
- **Len AAC** – bez stôp Opus. Ak YouTube jazyk v AAC ponúka, len sa prebalí („AAC zo zdroja“); ak má len Opus, prevedie sa do AAC („AAC prevodom“, 192 kb/s) a Opus sa vynechá;
- **Len Opus** – menší súbor v pôvodnej kvalite.

Voľba **Zvuk pre všetky jazyky** nastaví všetky jazyky naraz a **pri každom jazyku** ju môžeš zmeniť zvlášť (napr. čeština AAC + Opus, slovenčina len AAC). Stopy idú vo výsledku po jazykoch: **CZ (AAC) → CZ (Opus) → SK (AAC) → SK (Opus) → EN (AAC) → EN (Opus)…** a prvá je predvolená. Predvolené poradie jazykov je **CZ, SK, EN, PL, HU, RU**; ďalšie jazyky, ktoré pridáš, idú za nimi. Ak video nemá stopu „EN“, ale má viac variantov angličtiny, vyberie sa americká (EN-US), inak britská.

Prevod do AAC potrebuje FFmpeg (doinštaluješ ho jedným klikom v *Nastaveniach → Pomocníci*; bez neho Kometa nechá Opus a povie to). Rovnaká voľba zvuku je v Nastaveniach a platí aj pre bežné sťahovanie videí z YouTube.

**Viac videí naraz, celý kanál alebo playlist.** Do karty *Jazykové stopy* vlož namiesto jedného videa viac odkazov (každý na nový riadok) alebo odkaz na kanál či playlist:
- **Viac odkazov:** Kometa zistí, aké jazyky má každé video, a ukáže ich pri videu aj v súčte („CZ 3/3, SK 2/3…“). Nastavíš jazyky raz pre všetky a stiahneš vybrané videá, voliteľne do vlastného priečinka.
- **Kanál alebo playlist:** otvorí sa výber videí (všetky, žiadne, najnovších N, hľadanie) so zapnutými jazykovými stopami a s voľbami z karty. Rovnako to funguje v karte *Sťahovanie* → **Playlist alebo kanál** → prepínač **S jazykovými stopami**.

Výber jazykov je rovnaký ako pri jednom videu – poradie jazykov, AAC/Opus pre všetky aj pre každý jazyk zvlášť, video alebo len zvuk, MKV alebo MP4, kvalita a pôvodná stopa na koniec. Pri kanáli Kometa zistí jazyky zo vzorky 10 videí z celého výberu: pri každom jazyku vidno, v koľkých videách je („8/10“ alebo „nie je“), a jazyky, ktoré videá majú navyše, pridáš jedným klikom. Každé video potom dostane tie z vybraných jazykov, ktoré naozaj má, v zvolenom poradí; ktoré chýbajú, uvidíš v zázname. Pre video bez žiadneho z vybraných jazykov zvolíš **Stiahnuť s pôvodným zvukom** alebo **Preskočiť**. Pri položke vo fronte vidno, aké jazyky sa sťahujú, a priebeh ukazuje aj krok (napr. „Sťahujem: Slovenčina (2/4)…“).

**Titulky CZ, SK, EN a originál.** Pri jednom videu aj pri viacerých zvolíš **Bez titulkov**, **K jazykom zvuku** alebo **CZ, SK, EN**. Titulky sa vkladajú len v češtine, slovenčine, angličtine a v jazyku originálu (každý sa dá vypnúť). Pre každý jazyk Kometa vezme najprv titulky od autora videa, inak (prepínač **Aj automatické titulky**) automatický preklad YouTube – ten istý, ako *Automaticky preložiť* v prehrávači; YouTube má pri videu len rozpoznanú reč originálu a preklad robí na požiadanie. Keď je zapnutý **Strojový preklad IRIS (offline)** a máš modely, pred prekladom YouTube ich Kometa preloží sama, bez internetu (pozri [Titulky a preklad](#titulky-a-preklad-offline-iris)). Jazyk originálu sa neprekladá; keď YouTube rozpoznal reč aj v inom jazyku videa (napr. v dabingu), použije sa tá namiesto prekladu. Titulky sa vložia do súboru ako samostatné stopy s jazykom a názvom (napr. „Čeština – automatický preklad YouTube“) – do MKV ako SRT (jazyk ISO 639-2 aj BCP 47), do MP4 ako titulky MP4 (3GPP Timed Text), ktoré prehrajú aj telefóny, televízory a zariadenia Apple. Keď zvuk nie je v jazyku titulkov (napr. len ruský zvuk), české, slovenské alebo anglické titulky sa v prehrávači zapnú samy, inak sú vypnuté; titulky v iných jazykoch sa samy nezapínajú. Voľba **Titulky aj ako .srt** ich uloží aj vedľa videa ako `video.cs.srt`. Titulky sa sťahujú šetrne – po jednej, s odstupom; keď YouTube preklad odmietne (chyba 429), Kometa sa na chvíľu prestane pýtať, video stiahne bez chýbajúcich titulkov a napíše to do záznamu. Po dokončení celého kanála alebo playlistu príde jedno oznámenie so súhrnom. Keď niektoré titulky chýbajú, pri hotovom videu je napísané aj **prečo** (napr. *YouTube automatický preklad odmietol (HTTP 429)*, *YouTube poslal prázdnu odpoveď*, *video nemá titulky*) – rovnako v zázname – a je tam tlačidlo **Doplniť titulky** a pri dávke **Doplniť chýbajúce titulky (N)** – chýbajúce titulky sa vložia do hotového MKV alebo MP4 bez nového sťahovania videa (stopy sa len skopírujú, súbor sa nahradí až po kontrole). Priebeh titulkov dávky („Titulky: 23/70“) vidno v karte *Jazykové stopy* aj v *Sťahovaní*.

**Vlastná fronta pre YouTube.** Videá, kanály a playlisty z YouTube majú vlastné súbežné sťahovania (*Nastavenia → Súčasne z YouTube*), takže veľký kanál neblokuje Webshare, Fastshare ani iné sťahovania. Pri položke vidno štítok *fronta YouTube*.

**Názvy videí v tvojom jazyku.** YouTube ukazuje názov videa preložený do jazyka rozhrania (preklad od autora alebo strojový preklad YouTube). Kometa vezme názov v prvom jazyku z poradia **CZ → SK → EN**, v ktorom video naozaj je, inak pôvodný názov – pri jednom videu, viacerých odkazoch, kanáli aj playliste a aj pri bežnom sťahovaní z YouTube. Rovnaký názov uvidíš vo výbere videí, vo fronte aj v mene súboru, podľa toho istého poradia sa pomenuje aj priečinok kanála. Pôvodný názov sa vloží do súboru ako ďalšia značka (MKV `ORIGINAL/TITLE`, MP4 `ORIGINAL TITLE`), popis videa ostane pôvodný. Poradie (aj iné jazyky, najviac päť, alebo vždy pôvodný názov) nastavíš v *Nastaveniach → Sťahovanie → Jazyk názvov videí z YouTube*. Ako Kometa spozná, že preklad naozaj je: keď YouTube pre jazyk vráti pôvodný názov, text v inom písme (napr. ruský názov pri češtine) alebo anglický preklad, jazyk sa preskočí – okrem prípadu, že je to jazyk videa. Pri kanáli stačí na názvy pár požiadaviek (jedna na desiatky videí a jazyk), pôvodné názvy sa zistia cez verejné oEmbed; pri jednom videu sa načíta stránka videa v danom jazyku. Keď YouTube žiada overenie, Kometa sa na 10 minút prestane pýtať a použije pôvodný názov.

**Kanál: priečinok a číslovanie.** Priečinok kanála (*Do vlastného priečinka*) sa pomenuje podľa toho istého poradia jazykov – Kometa číta názov kanála zo stránky kanála v každom jazyku; keď ho YouTube preložený nemá, ostane pôvodný a okno to napíše. Voľba **Číslovať podľa poradia zverejnenia** (zapnutá spolu s vlastným priečinkom) dá súborom číslo pred názvom – `01_Názov videa.mkv`, kde 01 je vždy najstaršie video karty kanála (Videá, Shorts a Naživo zvlášť), takže nové videá dostanú ďalšie čísla, aj keď stiahneš len časť. Pri viac ako 99 videách sú čísla trojmiestne. Pri playliste je číslo poradie v playliste. Keď poradie nie je isté (neúplný zoznam, videá nezoradené podľa dátumu), Kometa nečísluje a napíše to do záznamu. Už stiahnuté súbory sa nepremenúvajú.

**Vymazať frontu.** V karte *Jazykové stopy* vidno, koľko videí s jazykmi sa práve sťahuje, čaká, je hotových alebo s chybou. **Vymazať frontu** ich všetky odstráni z frontu (rozbehnuté zruší, rozpracované súbory uprace); stiahnuté súbory ostanú na disku a ostatné sťahovania sa nezmenia. Keď niečo beží alebo čaká, Kometa sa najprv opýta.

Formát **Video s jazykmi** je aj v bežnom zozname formátov – vtedy sa pre každý vložený odkaz z YouTube použijú jazyky a voľby z karty *Jazykové stopy*. Odkazy z iných stránok sa stiahnu ako obyčajné video.

### Titulky a preklad (offline, IRIS)

Kometa prekladá titulky sama – modelmi IRIS, bez internetu a bez YouTube – z ruštiny do **češtiny, slovenčiny a angličtiny** (slovenčina sa prekladá z celých českých viet). Modely stiahneš raz v *Nastaveniach → Preklad titulkov* (RU → CS, CS → SK, RU → EN, každý ~200 MB; kto má aplikáciu IRIS, Kometa použije jej modely). Tam zvolíš aj **Presný** alebo **Rýchly** preklad, počet vlákien a **priečinok prekladov** (predvolene `Preklady` v priečinku sťahovania).

**Pri sťahovaní z YouTube** (Jazykové stopy, kanál, playlist) je pri titulkoch voľba **Strojový preklad IRIS (offline)**. Pre každý jazyk platí poradie: titulky od autora → rozpoznaná reč v tom jazyku → **preklad IRIS** → automatický preklad YouTube. Prekladá sa z titulkov originálu (stiahnu sa vždy, aj keď originál nevkladáš). Video, ktoré dostane preklad, sa po stiahnutí uloží do **2 Prekladá sa** (kanál do priečinka kanála s číslovaním `01_…`, jednotlivé video do priečinka s názvom videa), preloží sa v rade prekladov a po vložení titulkov sa presunie do **3 Preložené**, kde ostáva. Stopa sa volá napr. „Slovenčina – strojový preklad IRIS (z ruštiny)“. Rad prekladov prežije zatvorenie Komety – po spustení pokračuje. Pri položke frontu vidno *Čaká na preklad*, *Prekladám titulky IRIS: CS 132/310*, *hotovo* alebo chybu s dôvodom.

**Ochrana:** čo čaká na preklad, nezoberie **Vyčistiť hotové**, **Vyčistiť front**, **Vymazať frontu** ani **Vymazať stiahnuté súbory** – súbory v *1 Na preklad* a *2 Prekladá sa* Kometa sama nemaže ani nepresúva. Úlohu odstráni len **Zrušiť preklad** (s potvrdením; súbory ostanú).

**Karta Titulky a preklad:** vyber svoje videá (MKV, MP4), titulky (.srt) alebo celé priečinky (napr. z *1 Na preklad*). Kometa nájde titulky – jazyk podľa značky stopy alebo mena `film.ru.srt`, inak ho vyberieš – a zvolíš CZ, SK, EN. Priečinok sa presunie celý so všetkým obsahom a do *3 Preložené* ide až po preložení všetkých videí v ňom; súbory z iného disku sa skopírujú a pôvodné ostanú. Titulky sa vložia do videa ako nové stopy – kapitoly, obrázok, údaje a všetky ostatné stopy ostanú. Nový súbor sa pred nahradením celý porovná s pôvodným (na disku treba na chvíľu voľné miesto vo veľkosti videa); keď sa niečo zachovať nedá (napr. stopy DTS alebo PGS), video ostane bez zmeny a preklad je vedľa ako `.srt`. Z príkazového riadka: `kometa preloz film.mkv --do cs,sk`.

**Staršie preklady – výmena za lepšie:** preklady sa časom zlepšujú, preto si stiahnuté videá stačí nechať. V karte *Titulky a preklad* prepni na **Staršie preklady** a vyber video, priečinok kanála alebo celé *3 Preložené*. Kometa ukáže, čím je čo preložené (IRIS a jeho verzia, rýchly či presný režim, preklad YouTube), čo sa dá zlepšiť a čo preskočí a prečo. Po **ukážke** pár viet (originál / doterajší / nový preklad) výmenu potvrdíš alebo zrušíš. Prekladá sa vždy z titulkov originálu; mení sa len strojový preklad – titulky autora, originál, prepis dabingu a preklad, ktorý si upravil, ostanú. Kde má nový preklad zjavnú chybu (chýbajúca veta alebo číslo, azbuka, stratený zápor, slová dokola), ostane doterajší text. Video ostáva v svojom priečinku a nič sa nesťahuje; doterajší preklad sa odloží a tlačidlo **Vrátiť predošlý preklad** ho dá späť. Ktorý model je lepší, meria projekt [IRIS](https://github.com/tarzanislav/iris) – Kometa len porovná verziu a ponúkne výmenu.

### Titulky z dabingu (offline)

Keď má video český dabing, ale nemá české titulky, Kometa ich z neho vytvorí: v karte *Titulky a preklad* prepni na **Titulky z dabingu**. Sú to titulky **podľa dabingu, nie preklad** – dabing býva skrátený alebo voľnejší než originál.

1. V *Nastaveniach → Titulky z dabingu* stiahni modely na prepis reči. **Presný (odporúčané)** použije tri modely (spolu asi 3,6 GB) a výsledky porovná; často trvá dlhšie než samo video. **Rýchly** použije jeden (asi 740 MB), je mnohonásobne rýchlejší, ale má viac chýb. Modely sa overia kontrolným súčtom a prerušené sťahovanie pokračuje.
2. Pridaj videá, priečinok alebo celý kanál. Kometa vyberie zvukovú stopu podľa označenia jazyka; keď si nie je istá, nebude hádať a stopu vyberieš ty. Ukáže odhad času, potrebné miesto a čo preskočí a prečo.
3. **Vytvoriť titulky.** Videá idú po jednom a nie naraz s prekladom titulkov. Prácu môžeš pozastaviť, zrušiť aj zavrieť Kometu – pokračuje tam, kde skončila.

Titulky sa vložia do videa ako ďalšia stopa **„Čeština – podľa dabingu“**; obraz, zvuk a všetky ostatné titulky ostanú bez zmeny a nový súbor sa pred nahradením celý porovná s pôvodným. Keď sa do súboru vložiť nedajú (napr. AVI alebo stopy DTS), video ostane tak a titulky sú vedľa ako `.srt`. Nič sa nemaže, zmeniť sa však môže, **ktoré titulky sa samy zapnú**: poradie je titulky autora → podľa dabingu → strojový preklad. Keď je predvolený zvuk v češtine, titulky sa samy nezapnú – zapneš ich v prehrávači. Prvé vloženie sa tlačidlom vrátiť nedá; stopu v prehrávači jednoducho nevyberieš. Nové vytvorenie nahradí len predošlé titulky z dabingu v tom istom jazyku, po tvojom súhlase, a dá sa vrátiť. Video v rade Kometa nezmaže ani nepresunie. Nespúšťaj dve Komety naraz.

Automatický prepis nie je bez chýb, najmä pri menách, hluku a hudbe. Miesta, kde si Kometa nebola istá, po skončení vypíše. Titulky z dabingu sa nikdy nepoužijú ako zdroj prekladu. Treba procesor s AVX2 (Intel od r. 2013, AMD od r. 2015) alebo Apple Silicon a asi 2,5 GB voľnej pamäte.

**Slovenčina** zatiaľ nie je: bude dostupná, keď budú zverejnené slovenské modely. Z príkazového riadka: `kometa prepis film.mkv --jazyk cs`.

### Údaje o videu, kapitoly a obrázok

Do stiahnutého videa (MKV aj MP4) Kometa vloží:
- **údaje o videu** – názov, autora (kanál), dátum zverejnenia, odkaz na video a popis; ukážu ich prehrávače, Windows vo vlastnostiach súboru aj knižnice médií (Plex, Jellyfin, Kodi);
- **kapitoly** – ak ich video má (YouTube: od autora, z popisu aj automatické); v prehrávači preskočíš na kapitolu. V MP4 sú v oboch bežných podobách (zoznam kapitol aj kapitolová stopa pre zariadenia Apple);
- **obrázok videa** – náhľad ako obrázok súboru (v MKV príloha `cover.jpg`, v MP4 obal);
- **roly stôp** – preložený zvuk je označený ako dabing, pôvodný jazyk ako originál.

Každú z týchto vecí vypneš v *Nastaveniach* (časť *Do stiahnutého videa vložiť*). Aplikácia to zapisuje vlastným kódom pri spájaní stôp (aj do `.opus`); pri MP3, ktoré sťahuje a prevádza yt-dlp s FFmpeg, použije jeho voľby na vloženie údajov, kapitol a obrázka. Priamy súbor z bežnej stránky ostane presne taký, aký je na webe.

### Aktualizácia

Kometa sa po spustení a potom raz za 12 hodín pozrie na [vydania na GitHube](https://github.com/tarzanislav/kometa/releases). Novú verziu stiahne a overí súčtom SHA-256 zo zoznamu `SHA256SUMS.txt` (aj odtlačkom, ktorý o súbore uvádza GitHub) – neoverený súbor nikdy nespustí. V okne sa objaví pás **Nová verzia … je stiahnutá a overená** s tlačidlami **Nainštalovať teraz** a **Pri ďalšom spustení**. **Bez kliknutia sa nenainštaluje nič** – ani pri spustení, ani pri zatvorení Komety. Voľba platí na jeden pokus; keď sa inštalácia nedokončí, neskúša sa dookola a okno to povie.

- **Windows:** Kometa sa zatvorí (sťahovania uloží, konverzie a čítanie CD zastaví), inštalátor počká na jej úplné zatvorenie, beží viditeľne s ukazovateľom priebehu, bez otázok, a potom sa Kometa spustí znova. Počas napaľovania disku sa aktualizácia nespustí.
- **Linux:** AppImage sa vymení na mieste; balík DEB si vypýta heslo správcu.
- **macOS:** aplikácia sa vymení z obrazu DMG.
- **Program bez okna (noGUI)** sa vymení, nová verzia platí od ďalšieho spustenia.

Hľadanie a sťahovanie nových verzií vypneš v *Nastaveniach → Aktualizácie*; tam je aj **Skontrolovať teraz**.

### Heslá a archívy
- **Súbor chránený heslom** (Webshare, Datoid): heslo zadaj vopred tlačidlom **Heslo** pod poľom na odkazy, alebo neskôr – položka sa hneď na začiatku zastaví a pri nej je políčko na heslo.
- **Archív po stiahnutí:** ZIP, 7z a RAR sa samy rozbalia vedľa archívu. Jediný súbor alebo priečinok z archívu sa dá rovno vedľa neho, viac súborov do priečinka s menom archívu. Zaheslovaný archív si vypýta heslo pri položke (nič sa nesťahuje znova); heslo zadané vopred sa použije aj pre archív. Nič z archívu sa nezapíše mimo cieľového priečinka: odkazy z archívu (symbolické odkazy, junction, hardlinky) sa nevytvoria a RAR rozbaľuje aktuálna knižnica UnRAR 7.21 s ochranou dátových prúdov NTFS (CVE-2025-8088).
- **Rozdelené archívy** (`.part1.rar`, `.r00`, `.7z.001`, `.zip.001`): rozbaľuje sa, keď sú stiahnuté všetky časti; dovtedy položka čaká.
- **Heslá vopred pre veľa súborov naraz:** vo fronte aj v karte *Zo schránky* označ položky (zaškrtávacie políčka, aj „všetko v časti“) a zadaj **jedno heslo pre všetky označené**. Pri jednej položke stačí ikona zámku. Položky s heslom majú štítok *S heslom* – stiahnu sa a rozbalia bez pýtania.
- **Poradie vo fronte:** označ jednu alebo viac položiek a v lište označených ich presuň **úplne hore**, **vyššie**, **nižšie** alebo **úplne dole**. V časti *V poradí* je to aj poradie sťahovania – čo je vyššie, stiahne sa skôr.
- **Zabudnuté heslo:** keď archív zadané heslo neprijme alebo heslo chýba, Kometa najprv skúsi heslá, ktoré si zadal pri iných súboroch vo fronte (často má celá skupina jedno heslo). Až keď nesedí žiadne, opýta sa pri položke.
- V *Nastaveniach → Archívy* vypneš automatické rozbaľovanie (archív potom rozbalíš tlačidlom pri položke) a zvolíš, či archív po rozbalení ostane, alebo pôjde do Koša.

### Zo schránky (aplikácia)
Zapni **Sledovať schránku**. Keď potom skopíruješ odkaz na YouTube, Webshare, Fastshare, Datoid, Vimeo, TikTok a pod. alebo priamy odkaz na video či archív, objaví sa v karte *Zo schránky* (pri YouTube s názvom a náhľadom). Odtiaľ ho stiahneš alebo zahodíš. Pri voľbe **Hneď stiahnuť** ide odkaz rovno do sťahovania zvoleným formátom; playlisty a kanály vždy počkajú na výber videí. Text, ktorý bol v schránke pred zapnutím, sa nezachytí, a ten istý odkaz sa nezachytí dvakrát.

Kometa sa po zachytení sama prepne na kartu *Zo schránky* priamo k novým odkazom a na chvíľu ich zvýrazní – nie však, keď práve píšeš v Komete (prepínač **Ukázať zachytené odkazy**).

Keď je Kometa v pozadí, zachytenie ohlási oznámením systému. **Klik na oznámenie** Kometu ukáže vpredu na karte *Zo schránky* (pri **Hneď stiahnuť** na karte *Sťahovanie*, kde odkaz práve je).

Odkazy skopírované naraz (napr. všetky časti jedného archívu) sú pod spoločným nadpisom *Skopírované naraz* – celú skupinu označíš jedným kliknutím a priradíš jej heslo. Keď je heslo priamo v skopírovanom texte (riadok „Heslo: …“, „Password: …“), Kometa ho priradí odkazom z tej istej kópie sama (štítok *Heslo zo schránky*).

### Kurzy (aplikácia)
Pre kurzy, na ktoré si prihlásený:
1. V karte *Kurzy* klikni na kurz vo **Vybraných kurzoch** alebo na stránku v **Moje stránky s kurzami** (alebo zadaj adresu a klikni na **Otvoriť prehliadač**). Otvorí sa okno Komety s bežným prehliadačom – prihlás sa a prejdi na stránku kurzu so zoznamom lekcií. Lišta v rohu okna funguje ako v prehliadači: **Späť**, **Dopredu**, **Obnoviť** a **adresa** stránky (dá sa skopírovať aj prepísať; lištu skryješ a znova ukážeš tlačidlom K). Adresy v textových súboroch (.txt) sú klikateľné.
2. Klikni na **Načítať lekcie z tejto stránky**. Kometa ukáže lekcie zoskupené podľa kapitol tak, ako sú na stránke, aj s dĺžkou. Lekcie poznáva podľa osnovy kurzu (zoznam lekcií s dĺžkami, napr. v bočnom paneli); odkazy z menu a päty stránky (iné kurzy, archívy, bonusy) sú zvlášť, zbalené a nikdy sa neoznačia samy. **Materiály** (PDF, prezentácie, archívy) sú pri kapitolách.
   Na portáloch, kde sa lekcie otvárajú **kliknutím na tej istej stránke** (napr. stránka „priebeh kurzu“ s osnovou v bočnom paneli), klikni na **Prejsť lekcie v osnove**. Kometa v okne prehliadača postupne otvorí každú lekciu osnovy a zapíše si, čo sa ukázalo: **video** (prehrávač, napr. Vimeo), **text** lekcie, **test** s otázkami a **materiály** v lekcii. Trvá to pár sekúnd na lekciu a dá sa zastaviť; stránka si lekcie môže označiť ako pozreté. Keď bežné načítanie nájde menej lekcií, než je v osnove riadkov s dĺžkou, Kometa to sama navrhne.
3. **Označiť všetky kapitoly a materiály** vyberie celý kurz jedným klikom (alebo *Len odporúčané*, *Zrušiť výber*). Uprav názov priečinka alebo lekcií, vyber formát (napr. *Full HD 1080p presne*) a klikni na **Stiahnuť**. Kurz sa uloží do priečinka **KURZY** v priečinku na sťahovanie: `KURZY/Názov kurzu/01 Kapitola/01 Lekcia.mp4`. Čísla kapitol a lekcií sú podľa poradia na stránke – aj keď stiahneš len časť kurzu a zvyšok neskôr. Materiály majú svoju príponu (`01 Skratky.pdf`) a sťahujú sa ako súbory, texty a testy lekcií ako stránky HTML (`02 Chatovacie nástroje.html`) – otvoríš ich v prehliadači aj bez pripojenia (obrázky sa načítajú z pôvodnej stránky).

**Prehľad kurzu:** v priečinku kurzu je stránka `Prehľad kurzu.html` – otvoríš ju v prehliadači aj bez internetu (dvojklikom alebo v Komete *Stiahnuté kurzy → Otvoriť prehľad*). Je v nej osnova s kapitolami, lekciami a dĺžkami, prehrávač videí, texty, testy a materiály, tlačidlá *Predchádzajúca* a *Ďalšia* (aj klávesy P a N), rýchlosť prehrávania a hľadanie lekcie. Prehliadač si pamätá, čo je pozreté a kde si vo videu skončil. Stránka sa obnovuje, ako lekcie pribúdajú; čo ešte nie je stiahnuté, je označené.

**Šetrné sťahovanie** (pri kurzoch zapnuté, voľba *Sťahovať šetrne*): jedna lekcia naraz, jedno spojenie na server, strop rýchlosti (predvolene 2 MB/s) a prestávka medzi videami okolo 45 s (o niečo kratšia alebo dlhšia, po malom materiáli krátka). Domáca sieť ostane voľná a stránka kurzu nezaťažená. Ostatné sťahovanie ide popri tom normálne. Rýchlosť a prestávku zmeníš v *Nastaveniach → Šetrné sťahovanie kurzov*.

**Materiály s odkazom** (textový súbor s odkazom na zdieľaný priečinok, napr. „Materiály kurzu (Odkaz vo vnútri súboru).txt“): Kometa stiahne len ten súbor, do priečinka kurzu **MATERIALY**. Do zdieľaného úložiska sama nechodí. V *Stiahnuté kurzy* je pri kurze tlačidlo **Otvoriť v prehliadači kurzov** – odkaz sa otvorí tam, kde si prihlásený. Čo v prehliadači kurzov stiahneš (napr. ZIP), uloží sa do **MATERIALY** otvoreného kurzu a pribudne do zoznamu aj do prehľadu kurzu. Rovnaký názov dostane na koniec číslo (`Materiály (2).zip`) – nič sa neprepíše.

**Vybrané kurzy:** keď je v prehliadači otvorená stránka konkrétneho kurzu, klikni na **Pridať do Vybraných kurzov** – nabudúce ho otvoríš jedným klikom (s uloženým prihlásením sa vyplní aj prihlásenie). Kurzy odstrániš po jednom (×), označené alebo všetky.

**Moje stránky s kurzami:** ulož si portály, kde máš kúpené kurzy (*Pridať stránku*, pri otvorenom prehliadači *Pridať otvorenú stránku*). K stránke môžeš uložiť prihlasovacie meno a heslo – heslo ide do trezoru systému (vo Windows Správca poverení, v macOS Kľúčenka, v Linuxe Secret Service), nie do súborov Komety. Na prihlasovacej stránke ho vyplní tlačidlo **Vyplniť prihlásenie** (pri otvorení záložky aj samo) – len na doméne tej stránky, a prihlásiť sa klikneš ty.

Prihlásenie (cookies) sa vezme z okna prehliadača, drží sa len v pamäti a pošle sa iba stránke kurzu – nie vloženým prehrávačom iných služieb. Okno prehliadača nemá žiadny prístup k jadru Komety. Video chránené DRM Kometa nestiahne a pri lekcii to napíše.

### Konverzia videa
Karta *Konverzia videa* (do verzie 2.0.6 *Konverzia*) prevedie videá do formátu, ktorý prehrá tvoj televízor, mobil či strihový program. Potrebuje FFmpeg (doinštaluje sa tlačidlom v karte, v macOS cez Homebrew).

1. **Pridať súbory…** alebo **Pridať priečinok…** (s voľbou *aj podpriečinky* – celá séria naraz), prípadne vlož cestu. Kometa pri každom súbore ukáže obraz a zvuk (napr. `AV1 1920×1080 10-bit · Opus 5.1`) a čo sa s ním stane. Súbor, ktorý už vyhovuje, preskočí.
2. Vyber, na čo konvertovať:
   - **Pre TV a mobil** – MP4 s H.264 a AAC, prehrá takmer každé zariadenie. Obraz AV1, VP9, HEVC alebo 10-bit sa prekóduje, H.264 sa len skopíruje. Textové titulky ostanú (ako text MP4).
   - **Len zvuk na AAC** – najrýchlejšie: Opus, Vorbis, FLAC, DTS… sa prevedú na AAC, obraz sa len skopíruje a formát (MKV, MP4) ostane.
   - **Menší súbor** – obraz HEVC (H.265), zvuk AAC.
   - **Len hlasitosť** – obraz, titulky, formát aj kodeky ostanú, upraví sa len hlasitosť zvuku (MKV ostane MKV, AC-3 ostane AC-3).
3. Kvalita (*Vysoká* je na nerozoznanie od originálu), kódovanie obrazu (*grafickou kartou, ak je*, alebo *len procesorom*), kam uložiť a či dať originál do Koša.
   - **Do priečinka pre konverzie** (predvolene) – vlastný priečinok, oddelený od stiahnutých súborov, aby sa nemiešali. Predvolene `Videá/Kometa konverzie`, zmeníš ho tlačidlom **Zmeniť…** priamo v karte. Štruktúra priečinkov ostane ako pri zdroji: zo série `Seriál/S01/E01.mkv` bude `<priečinok konverzií>/Seriál/S01/E01.mp4`.
   - **Vedľa originálu.**
4. **Hlasitosť zvuku** (voliteľne, pri každom profile) a klikni na **Konvertovať**.

**Hlasitosť zvuku (EBU R128):** zvukové stopy bývajú nevyvážené – tiché dialógy, hlasné efekty, každý diel seriálu inak hlasný. Kometa každú stopu najprv celú zmeria podľa normy EBU R128 (hlasitosť tak, ako ju vníma ucho, rozsah hlasitosti a skutočné špičky) a potom ju zosilní či zoslabí presne o rozdiel k cieľu – v dvoch prechodoch, nie „za pochodu“. Hotový súbor ešte raz premeria.
- **Cieľ:** *TV a mobil* −16 LUFS (odporúčané – dobre počuť aj z reproduktorov televízora či mobilu), *Ako vysielanie* −23 LUFS (norma európskej televízie, viac dynamiky pre domáce kino), alebo vlastný (−31 až −9 LUFS).
- **Špičky −1 dBTP:** keď by zosilnený zvuk prerazil strop, obmedzovač stiahne len najhlasnejšie okamihy (pracuje so 4× zhusteným zvukom, aby chytil aj špičky medzi vzorkami, a zvuk ostane presne s obrazom). Kometa potom hlasitosť doladí. Keby muselo ísť o viac ako 10 dB, cieľ radšej mierne zníži a povie to.
- **Zjemnenie dynamiky na noc:** *Mierne* alebo *Silné* – stíši hlasné pasáže, takže dialógy počuť a výbuchy nebudia. Pri zvuku 5.1 zdvihne stredový kanál s dialógmi, silné zjemnenie stíši aj basový kanál LFE.
- **Viac súborov naraz:** *Každý diel zvlášť* – každý presne na cieľ, celá séria rovnako hlasná (zladia sa aj jazykové stopy). *Celý výber spolu* – jeden spoločný posun ako pri albume; zámerné rozdiely medzi dielmi ostanú.
- **Obraz sa kvôli hlasitosti nikdy neprekóduje.** Zvuk sa zakóduje znova, ak sa dá rovnakým kodekom a aspoň s pôvodnou bitovou rýchlosťou. Stopa, ktorá už sedí, ostane úplne bez zmeny; súbor, v ktorom sedí všetko, Kometa preskočí.

**Prečo je to rýchle:** prekóduje sa len to, čo treba – keď vadí len zvuk, obraz sa skopíruje bez zmeny a konverzia trvá sekundy. Obraz kóduje grafická karta (NVIDIA NVENC, Intel Quick Sync, AMD AMF, Apple VideoToolbox), ktorú Kometa sama nájde a vyskúša; bez nej procesor rýchlym nastavením s pevnou kvalitou. Keď grafická karta súbor nezvládne, Kometa ho prekóduje procesorom. Hotový súbor sa skontroluje (dĺžka a stopy) – až potom môže originál ísť do Koša. Súbory sa konvertujú po jednom, s priebehom, rýchlosťou a odhadom času; konverziu môžeš zrušiť.

### Konverzia zvuku
Karta *Konverzia zvuku* prevedie hudbu a iné zvukové súbory (MP3, M4A, FLAC, Opus, Ogg, WAV, WMA, AIFF, APE, WavPack…) do iného formátu. Potrebuje FFmpeg ako konverzia videa.

1. **Pridať súbory…**, **Pridať priečinok…** (aj s podpriečinkami – celá zbierka naraz) alebo vlož cestu. Pri každom súbore vidno formát (`FLAC 44,1 kHz 16 bit · 4:12`), značky, obal a kam pôjde výsledok.
   - **Značky** jednej skladby upravíš ceruzkou, celý výber naraz v časti *Značky a obal vybraných*: interpret, interpret albumu, album, rok, žáner, disk; **Očíslovať podľa poradia**; **značky z názvu súboru** podľa vzoru (`{cislo} - {interpret} - {nazov}`, s lomkou aj z priečinkov).
   - **Obal** ostane zo súboru; keď ho súbor nemá, vezme sa `cover.jpg`, `folder.jpg` alebo `front.jpg` z priečinka. Dá sa vybrať iný obrázok alebo obal odstrániť.
   - **Uložiť značky do originálov** zapíše úpravy priamo do pôvodných súborov bez prevodu – až po výslovnom potvrdení.
2. **Formát a kvalita:** MP3 (LAME VBR V0 – V9, predvolene V2 ≈ 190 kb/s, alebo CBR 128 – 320 kb/s), AAC v M4A, Opus (predvolene 128 kb/s), Ogg Vorbis, WMA, a bezstratovo FLAC (úroveň 0 – 8), ALAC a WAV (16/24 bit). Pri každom je odporúčaná kvalita s vysvetlením; v rozšírených voľbách vzorkovacia frekvencia, kanály a bitová hĺbka (pri znížení s ditheringom). Súbor, ktorý už je v cieľovom formáte a zvuk netreba meniť, sa neprekóduje – skopíruje sa a zmenia sa len značky.
3. **Pomenovanie:** *Ako zdroj* (mená a priečinky ostanú), alebo *Podľa značiek* so vzorom, napríklad `{interpret}/{album} ({rok})/{cislo} - {nazov}`, s ukážkou výsledku. Zástupné mená: `{interpret}`, `{interpret_albumu}`, `{album}`, `{rok}`, `{zaner}`, `{cislo}`, `{disk}`, `{nazov}`, `{subor}`. Chýbajúca značka dostane náhradu, znaky a mená zakázané vo Windows sa ošetria, rovnaké mená dostanú číslo; voliteľne bez diakritiky (autorádiá). Výsledky idú do priečinka pre konverzie (ako pri videu) alebo vedľa originálu, voliteľne aj s `cover.jpg`.
4. **Hlasitosť:**
   - **ReplayGain** – zvuk sa nemení, zapíšu sa značky pre skladbu aj album (voči −18 LUFS, so skutočnou špičkou). Do Opus podľa normy `R128_TRACK_GAIN`/`R128_ALBUM_GAIN` voči −23 LUFS. Funguje v prehrávačoch, ktoré ReplayGain poznajú (foobar2000, VLC, Kodi…).
   - **Upraviť zvuk (EBU R128)** – hlasitosť sa naozaj zmení, hrá rovnako všade, aj v aute; cieľ −14, −16, −18, −23 LUFS alebo vlastný, po skladbách alebo po albumoch. Hotový súbor sa premeria.
   - **Album** sa meria presne: brána normy nad všetkými 400 ms úsekmi celého albumu, nie priemer skladieb. Album Kometa spozná podľa značiek album a interpret albumu, inak podľa priečinka.
5. **Konvertovať** – viac súborov naraz (podľa počtu jadier, najviac 8), s priebehom a zrušením. Hotový súbor sa skontroluje (dĺžka, celé dekódovanie, značky, pri úprave hlasitosť); až potom môže originál ísť do Koša.

### Hudobné CD
Karta *Hudobné CD* uloží hudobné CD do súborov. Potrebuje FFmpeg ako konverzia zvuku a mechaniku CD/DVD.

1. **Vlož CD.** Kometa ho sama nájde (alebo klikni na **Obnoviť**), z obsahu disku vypočíta Disc ID a v [MusicBrainz](https://musicbrainz.org) nájde album, interpreta, rok, žáner, názvy skladieb a obal (Cover Art Archive). Posiela sa len obsah disku – počet skladieb a ich dĺžky.
   - Viac vydaní albumu: vyber správne v zozname **Vydanie**. Všetko sa dá upraviť ručne.
   - Disk sa nenašiel: názvy doplň ručne; tlačidlo **Pridať disk do MusicBrainz** otvorí stránku, kde ho pridáš pre ostatných.
   - Zaškrtni skladby, ktoré chceš uložiť. Dátová časť disku (CD-Extra) sa vynechá.
2. **Formát a kvalita** ako v *Konverzii zvuku* – predvolene bezstratový **FLAC**.
3. **Pomenovanie** podľa vzoru, predvolene `{interpret_albumu}/{album} ({rok})/{cislo} - {nazov}`, do priečinka pre konverzie; voliteľne aj `cover.jpg`.
4. **Hlasitosť** (ReplayGain alebo úprava EBU R128 – album sa meria nad celým CD) a **čítanie**:
   - **Presné** (odporúčané): každá skladba sa prečíta dvakrát a porovná; úseky, ktoré sa líšia, sa čítajú znova, kým sa dve čítania nezhodnú. Trvá asi dvakrát dlhšie. Pri skladbe vidno, ak sa niečo opravilo, nedalo overiť alebo prečítať.
   - **Rýchle**: jedno čítanie, pri chybe sa miesto číta znova.
5. **Uložiť z CD** – skladby sa prečítajú, potom uložia (viac naraz) a skontrolujú. Po prečítaní sa CD môže samo vysunúť.

**Chránené, šifrované a dátové disky** (DVD, CD s programami či MP3) Kometa nečíta a povie prečo – ochranu proti kopírovaniu neobchádza. Keď k mechanike nemá prístup, poradí: v Linuxe pridať účet do skupiny `cdrom`, v macOS zatvoriť Hudbu či iTunes alebo odpojiť zväzok CD (`diskutil unmountDisk`).

### Napaľovanie
Karta *Napaľovanie* napáli CD a DVD. Hore vyber napaľovačku – Kometa ukáže, aký disk je v nej (*Prázdne CD-R · 80 min · 737 MB*, *DVD+RW s dátami*…). Prepisovateľný disk s dátami sa dá **vymazať** (rýchlo alebo úplne); pred napálením sa Kometa opýta, či ho smie vymazať. Disk sa vždy uzavrie, aby ho prečítalo čo najviac zariadení. Pod tým vyber, čo napáliť:

- **Zvukové CD** – pridaj skladby (MP3, FLAC, AAC, Opus, WAV…), uprav ich poradie a názvy. Kometa ich cez konverziu zvuku (potrebuje FFmpeg) prevedie na zvuk CD (16 bit, 44,1 kHz, stereo) a vyrovná **hlasitosť**: predvolene sú všetky skladby rovnako hlasné na −14 LUFS; keď sú všetky z jedného albumu, upraví sa celý album jedným posunom (rozdiely medzi skladbami ostanú). Medzi skladbami **2 s ticha** alebo **bez medzier** (koncert, mix). CD sa zapíše naraz (Disc-At-Once) a po napálení sa skontroluje obsah disku. Predvolená pomalšia rýchlosť je istejšia pre staré prehrávače a autá. Najviac 99 skladieb a toľko minút, koľko disk unesie (74 či 80).
- **Dátový disk** – súbory a celé priečinky na CD alebo DVD. Mená s diakritikou ostanú (Joliet, najviac 64 znakov – dlhšie sa skrátia a Kometa to vopred ukáže), staré prehrávače a autá vidia mená 8.3 (ISO 9660). Súbor nad 4 GB sa nedá zapísať. Kometa obraz vytvorí v dočasnom priečinku, napáli, porovná s diskom a zmaže; **Len uložiť obraz ISO** ho uloží do priečinka konverzií.
- **Obraz ISO** – napáli hotový obraz (napríklad inštalačku systému) a overí ho.

Ako sa napaľuje:
- **Windows:** systémové IMAPI2, nič netreba inštalovať. Počas napaľovania sa vypne AutoPlay a počítač sa neuspí.
- **macOS:** systémový `drutil` – zatiaľ **skúšobne**.
- **Linux:** program **cdrskin** (`sudo apt install cdrskin`, Fedora `sudo dnf install cdrskin`, Arch `sudo pacman -S libburn`) – zatiaľ **skúšobne**. Účet musí byť v skupine `cdrom`. Len tu sa už teraz zapíšu názvy skladieb na displej prehrávača (CD-Text, bez diakritiky – CD-Text slovenské písmená nepozná); vo Windows a macOS CD-Text príde v ďalšej verzii.

Video DVD a Blu-ray Kometa zatiaľ nenapaľuje.

### Účty
- **Webshare / Fastshare / Datoid:** zadaj meno (pri Datoide e-mail) a heslo a klikni na **Prihlásiť**. Heslo sa uloží do systémovej kľúčenky (vo Windows *Správca poverení*), nikam inam sa neposiela. Na rýchle sťahovanie treba **VIP (Webshare)** alebo **kredit (Fastshare, Datoid)**. Kometa neobchádza obmedzenia bezplatných účtov.
- **Stránky po prihlásení** (Instagram, Facebook, kurzy, ktoré máš kúpené, tvoje súkromné videá na Vimeo): prihlás sa v prehliadači a tu ho vyber – Kometa použije jeho prihlásenie (cookies) pri sťahovaní aj pri prehľadávaní stránok. Cookies sa použijú len vtedy, keď stránka prihlásenie naozaj žiada (najprv sa skúsi bez nich). Najspoľahlivejší je **Firefox**; Chrome a Edge treba pri sťahovaní zavrieť.

### Nastavenia
- **Vzhľad:** 7 tém (Kometa, Polárna žiara, Súmrak, Les, More, Levanduľa, Grafit) a režim podľa systému, deň alebo noc. Režim prepneš aj ikonami dole v bočnom paneli.
- **Súčasne sťahovať** (1–6 súborov naraz) a **Spojenia na jeden súbor** (1–16, predvolene 4).
- **Šetrenie linky:** koľko internetovej linky smie Kometa použiť – **časť linky** (5–95 % z kapacity), **pevná rýchlosť** v MB/s alebo **podľa času** (napr. cez deň 7:00–23:00 50 %, v noci celá linka). Strop platí pre všetky sťahovania spolu (aj yt-dlp, Jazykové stopy, kurzy, účty, aktualizácie) a zmena platí hneď, aj počas sťahovania. Rýchly prepínač **Vyp / 75 % / 50 % / 25 %** je v bočnom paneli pod rýchlosťou. **Kapacita linky:** *Zmerať teraz* (asi 10 s, testovací súbor z verejného servera Hetzner alebo OVH, 100–400 MB; sťahovania medzitým počkajú), rýchlosť podľa zmluvy v Mbit/s, alebo odhad z bežného sťahovania (nič navyše sa nesťahuje). Voliteľne meranie samo v noci (2:00–5:00, najviac raz za tri noci) a porovnanie noci a dňa s odporúčaním, koľko linky nechať Komete cez deň. Údaje sú v `~/.kometa/linka.json`.
- **Zvuk vo videách z YouTube** (AAC + Opus, len AAC, len Opus) a **pokračovanie nedokončených sťahovaní po spustení**.
- **Do stiahnutého videa vložiť:** údaje o videu, kapitoly, obrázok videa (každé sa dá vypnúť).
- **Aktualizácie:** hľadať a stiahnuť nové verzie (predvolene zapnuté; inštaluje sa len po kliknutí) a **Skontrolovať teraz**.
- **Priečinok na sťahovanie.** (Konverzie majú vlastný priečinok – nastavíš ho v karte *Konverzia videa* alebo *Konverzia zvuku*.)
- **Titulky z dabingu:** presný alebo rýchly prepis, modely na prepis reči (stiahnuť, pokračovať, zmazať) a na počítači s menšou pamäťou úsporné modely.
- **Pomocníci:** **yt-dlp** a **Deno** (JavaScript, ktorý yt-dlp potrebuje na YouTube) si Kometa doinštaluje sama chvíľu po prvom spustení a raz denne skontroluje, či nie je nový yt-dlp (Deno pri novej hlavnej verzii) – z oficiálnych vydaní, overené kontrolným súčtom. Nepoužíva tie zo systému, takže nič netreba inštalovať zvlášť. FFmpeg (len MP3) sa dá doinštalovať jedným klikom. FFmpeg sa stiahne zo zostavení [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds) (Windows, Linux) a pred použitím sa overí kontrolný súčet; v macOS ho nainštaluješ cez Homebrew (`brew install ffmpeg`).

## Ako funguje pokračovanie sťahovania

Rozpracovaný súbor sa ukladá ako `názov.part`. Pri ďalšom pokuse sa server požiada len o zvyšok (HTTP Range), takže sa nesťahuje od začiatku. Pri sťahovaní cez viac spojení sa stav jednotlivých úsekov ukladá do `názov.kometa`. Pri výpadku siete Kometa skúša znova (až 12-krát, s narastajúcim čakaním). Keď dočasný odkaz z Webshare alebo Fastshare vyprší, vypýta si nový a pokračuje. Front sa ukladá do `~/.kometa/fronta-jadro.json` (vo Windows `%USERPROFILE%\.kometa`), takže po zatvorení programu sa nedokončené súbory po ďalšom spustení samy dokončia.

## Príkazový riadok

Program `kometa` (súbor `kometa-X.Y.Z-…-noGUI` z vydaní, alebo `cargo build --release`) je celé jadro v jednom súbore bez inštalácie:

```
kometa okno                                        # okno Komety (rozhranie v okne prehliadača)
kometa skenuj STRÁNKA                              # čo je na stránke (★ = odporúčané), --json pre program
kometa info ODKAZ -j cs,sk                         # čo sa stiahne: kvality, jazyky a stopy – nič nesťahuje
kometa stiahni ODKAZ -o PRIEČINOK -j cs,sk,en      # stránka, prehrávač, HLS/DASH → MKV (alebo --mp4), súbor
kometa stiahni ODKAZ_NA_VIMEO --referer STRÁNKA    # vložené video: adresa stránky, na ktorej je prehrávač
kometa stiahni ODKAZ --max-vyska 1080 --json       # udalosti ako JSON pre okno Komety
kometa stiahni ODKAZ --presne 1080                 # presne Full HD (keď ho video nemá, najbližšia kvalita)
kometa spoj -o film.mkv video.ts "cs.ts#zvuk#cs#Čeština" "sk.ts#zvuk#sk#Slovenčina"   # vlastné súbory → MKV/MP4
kometa spoj -o film.mp4 video.mp4 "sk.m4a#zvuk#sk#Slovenčina#dabing" "en.webm#zvuk#en#English#povodny" \
   "sk.srt#titulky#sk#Slovenčina" --kapitola "0=Úvod" --kapitola "95=Druhá časť" --obal nahlad.jpg \
   -t "Názov" --autor "Kanál" --datum 2024-05-17 --zdroj https://…   # titulky, kapitoly, údaje a obrázok
kometa preloz --models MODELY --from ru --to sk < riadky.json   # offline preklad riadkov modelmi IRIS (JSON ako iris lines)
kometa preloz film.mkv --do cs,sk                                # preloží titulky videa (alebo .srt) modelmi Komety
kometa prepis film.mkv --jazyk cs                                # titulky z dabingu do film.cs.srt (potrebuje kometa-rec)
kometa licencie                                    # licencia Komety a cudzích súčastí (--rust: knižnice v Ruste, HTML)
```

YouTube a služby cez yt-dlp, jazykové stopy a účty sú v okne (`kometa okno`).

## Keď niečo nejde

- **YouTube / TikTok zrazu nefunguje:** zatvor Kometu a spusti ju znova – do pol minúty si sama skontroluje a stiahne nový yt-dlp (inak to robí raz denne).
- **„Obsah vyžaduje prihlásenie“:** na stránke *Účty* vyber prehliadač, v ktorom si prihlásený.
- **Webshare / Fastshare hlási chybu účtu:** na stránke *Účty* sa prihlás znova a skontroluj VIP alebo kredit.
- **Okno sa neotvorí:** spusti program noGUI príkazom `kometa okno` – rozhranie sa otvorí v okne Edge/Chrome.
- **Napaľovanie:** prvý raz skús prepisovateľný disk (CD-RW). Keď napaľovačku drží iný program (napaľovací program, Prieskumník), zatvor ho. Staršie autá často nečítajú CD-RW – na zvukové CD do auta použi CD-R a pomalšiu rýchlosť.
- **„Chýba yt-dlp / Deno / FFmpeg“:** *Nastavenia → Pomocníci → Doinštalovať*.
- **Antivírus hlási Kometu ako trójskeho koňa** (napr. Kaspersky `PDM:Trojan.Win32.Generic`): ide o odhad podľa správania – Kometa sťahuje súbory a spúšťa pomocníkov (yt-dlp, FFmpeg), ktorých si sama stiahla, a jej súbory zatiaľ nie sú digitálne podpísané. Over inštalačku: jej súčet SHA-256 porovnaj so `SHA256SUMS.txt` vo vydaní a skontroluj ju na [virustotal.com](https://www.virustotal.com). Falošný poplach nahlás výrobcovi antivírusu a Kometu pridaj medzi dôveryhodné aplikácie. Kometa sa správa čo najopatrnejšie: cookies prehliadača číta, len keď stránka žiada prihlásenie, archívy rozbaľuje vlastným kódom a schránku číta len po zmene.

## Štruktúra projektu

```
jadro/               jadro v Ruste: sťahovanie, skener, spájanie MKV/MP4/Ogg, služba pre okno (src/sluzba)
  webui/             preložené rozhranie (vzniká z ui/ príkazom npm run build, vkladá sa do programu)
rec/                 pomocník kometa-rec: prepis reči (titulky z dabingu) ako samostatný program
aplikacia/           aplikácia Tauri – natívne okno nad jadrom
ui/                  zdrojový kód rozhrania (Svelte 5 + TypeScript, Vite)
tests/               skúšky celého jadra (Python ako nástroj skúšok, nie súčasť Komety)
docs/                plány, poznámky k vydaniam, zdroje
```

### Vývoj rozhrania

```
cd ui
npm ci
npm run dev      # vývoj; jadro spusti zvlášť: cargo run -- okno --port 8765 --bez-okna
                 # a otvor adresu z Vite s kľúčom z výpisu jadra (#t=…)
npm run check    # kontrola typov
npm run build    # preloží rozhranie do jadro/webui
```

Preložené rozhranie je súčasťou repozitára, aby sa jadro dalo zostaviť bez Node.js. CI overuje, že zodpovedá zdrojovému kódu v `ui/`.

### Vydanie

Nová verzia = číslo v `Cargo.toml` (`[workspace.package]`) a `ui/package.json` a poznámky `docs/releases/vX.Y.Z.md`. Po odoslaní do vetvy `main` GitHub vydanie sám otestuje a zabalí a **čaká na schválenie vlastníkom** (prostredie `release` so schvaľovaním → *Review deployments → Approve*). Bez nastaveného schvaľovania sa automaticky nezverejní nič – vtedy sa vydanie spustí ručne cez *Actions → Vydanie → Run workflow* (verziu netreba písať).

## Aplikácia

![Aplikácia Kometa s jadrom v Ruste](docs/aplikacia.png)

Natívne okno (Tauri – WebView2 vo Windows, WebKit v macOS a Linuxe) nad vlastným jadrom v Ruste. Okno sa s jadrom rozpráva jediným príkazom `volaj(metóda, argumenty)`; `kometa okno` ponúka tie isté metódy cez lokálny server, takže rozhranie je pre obe okná spoločné.

- **front sťahovania** – súbežné sťahovanie, pauza a pokračovanie (aj po zatvorení a novom spustení), upratanie rozpracovaných častí pri odstránení; stránka s viacerými videami sa rozbalí do frontu;
- **všetko z jadra** – stránky, Vimeo, JW Player, Wistia, Cloudflare, Bunny, HLS, DASH a súbory, spájanie MKV/MP4 bez FFmpeg;
- **Webshare a Fastshare** cez vlastný účet (heslá v Správcovi poverení, Kľúčenke alebo Secret Service);
- **YouTube a stovky ďalších služieb cez yt-dlp** – ak chýba, doinštaluje sa jedným klikom v Nastaveniach z oficiálnych vydaní a overí sa SHA-256. yt-dlp len zistí formáty – najlepší obraz (AV1, VP9, HEVC, H.264) a zvuk AAC aj Opus vyberie, stiahne po úsekoch a spojí jadro (MP4 pri H.264 s AAC, inak MKV; samotný zvuk do `.m4a` alebo `.opus`). **FFmpeg treba už len na prevod do MP3** (a pri jazykových stopách na prevod Opus → AAC, keď zdroj AAC neponúka) – vtedy sťahuje samotný yt-dlp s FFmpeg;
- **nastavenia** v `~/.kometa/nastavenia.json`, front v `fronta-jadro.json`.

**Jazykové stopy z YouTube** robí aplikácia celé sama: yt-dlp len zistí, aké jazyky video má; obraz a zvuky stiahne jadro po úsekoch a spojí ich vlastným spájaním – aj zvuk Opus z WebM a aj do videa, ktoré už máš stiahnuté. FFmpeg treba len vtedy, keď YouTube jazyk ponúka iba v Opus a chceš ho mať aj v AAC.

```
cargo build --release -p kometa-aplikacia     # natívna aplikácia (Linux potrebuje WebKitGTK 4.1)
tools/pomocnik.sh                              # pomocník kometa-rec do balíka; potom v aplikacia/:
                                               #   tauri build --config tauri.balik.conf.json
cargo run --release -- okno                    # to isté rozhranie v okne Edge/Chrome, bez inštalácie
```

`kometa okno` je jeden súbor: rozhranie je vložené v programe a beží nad malým serverom na 127.0.0.1, ktorý odpovedá len s tajným 128-bitovým kľúčom z adresy okna a len pre hlavičku Host 127.0.0.1/localhost.

Na zostavenie jadra a aplikácie treba Rust 1.93 alebo novší (pomocníkovi `kometa-rec` stačí 1.89), na `kometa-rec` aj CMake a prekladač C++.

## Vlastné jadro v Ruste

V priečinku [`jadro/`](jadro) je jadro Komety v Ruste: jeden spustiteľný súbor bez inštalácie pre Windows, macOS, Linux a neskôr Android. Vie:

- **súbory** po úsekoch cez viac spojení s pokračovaním, adaptívnym počtom spojení a obnovou odkazov;
- **HLS** (`.m3u8`) aj **DASH** (`.mpd` – šablóny s číslom aj časovou osou, zoznamy, BaseURL) – vlastné parsery, kúsky sa sťahujú súbežne a po prerušení sa pokračuje;
- **výber kvality** (`--max-vyska`) a **jazykov zvuku v poradí** (`-j cs,sk,en`);
- **zvuk Opus do `.opus` (Ogg) bez FFmpeg** – s názvom, autorom, kapitolami a obrázkom;
- **vlastné spájanie do MKV aj MP4 – bez FFmpeg.** Číta MPEG-TS (H.264, AAC), MP4/fragmentované MP4 a Matroska/WebM (H.264, HEVC, AV1, VP9, AAC, Opus, MP3, AC-3, E-AC-3 – pri MKV dopočíta časy dekódovania snímok B), zapisuje Matroska aj MP4 s jazykmi, názvami, rolami (dabing, originál), predvolenou stopou a bodmi na pretáčanie. **Titulky** číta aj zapisuje – v MKV ako S_TEXT/UTF8, v MP4 ako 3GPP Timed Text (`tx3g`, čas bez titulku vyplnia prázdne vzorky); **kapitoly** (MKV Chapters, v MP4 zoznam `chpl` aj kapitolová stopa), **údaje o videu** (MKV Tags, MP4 `ilst`) a **obrázok** (príloha MKV, obal MP4). Nič sa neprekóduje, výsledok sa po zápise skontroluje. Zvláda B-snímky, edit listy aj nespojitosti časov v HLS. Pamäť ~10 MB aj pri veľkých súboroch. FFmpeg sa použije len pre formát, ktorý vlastné spájanie zatiaľ nepozná (napr. HEVC v MPEG-TS) – a nikdy potichu;
- **skener stránok** – vlastný čítač HTML prejde stránku aj vnorené rámčeky (2 úrovne), nájde prehrávače, streamy a súbory v značkách, atribútoch `data-*`, metaúdajoch (Open Graph, JSON-LD) aj v skriptoch, vynechá reklamy a vyberie hlavné video. Či ide o stránku, stream alebo súbor, rozhodne obsah – nie len typ, ktorý pošle server;
- **Vimeo** – verejné a vložené videá (aj odkaz s kľúčom `h=…`); pri vloženom videu pošle adresu stránky, kde je vložené. Súkromné video ani video s heslom bez hesla nestiahne.
- **JW Player, Wistia, Cloudflare Stream a Bunny Stream** cez ich verejné rozhrania prehrávača;
- **šifrovaný obsah (DRM) zámerne nesťahuje** – skončí kódom 2; živé vysielanie kódom 4; služby, ktoré jadro nepozná (napr. YouTube), kódom 5 – tie sťahuje okno Komety cez yt-dlp. Príkazy sú v časti [Príkazový riadok](#príkazový-riadok).


Ďalej: titulky z Vimea a Android.

## Plán ďalšieho vývoja

1. **Jadro v Ruste a aplikácia** – hotové: súbory, HLS, DASH, vlastné spájanie do MKV/MP4 bez FFmpeg, skener stránok, Vimeo a ďalšie prehrávače, front, účty Webshare/Fastshare, yt-dlp ako pomocník a natívne okno (Tauri). Jazykové stopy YouTube, inštalačné balíky a aktualizácia po kliknutí sú hotové; od verzie 2.0 je Kometa len aplikácia, bez Pythonu. Ďalej titulky a Android.
2. **Titulky a preklad lokálnou AI** – prepis reči, preložené titulky vložené do MKV/MP4. Bez účtu, bez internetu, bez kreditov.
3. **AI dabing** – preklad zvuku do iného jazyka ako nová zvuková stopa: šablóny hlasov (ženské a mužské, rôzny vek), prirodzený prednes, zachovaná hudba a zvuky pozadia. Podrobný plán a pravidlá (licencie hlasov, ochrana skutočných ľudí, označovanie) sú v [docs/plan-ai.md](docs/plan-ai.md).

## Zodpovedné používanie

Kometa slúži na ukladanie obsahu, ku ktorému máš legálny prístup: vlastné videá a súbory, voľne šírené diela, kurzy, ktoré máš kúpené, a kópie pre vlastnú potrebu tam, kde ich zákon dovoľuje.

- **Ochrany neobchádza.** Obsah chránený DRM a disky chránené proti kopírovaniu Kometa odmietne; kód na obchádzanie ochrán neobsahuje.
- **Tvoje prihlásenie ostáva u teba.** Účty a cookies prehliadača sa použijú len na obsah, ku ktorému máš prístup ty, a neopúšťajú tvoj počítač.
- **Rešpektuj autorov a služby.** Stiahnuté diela ďalej nešír bez súhlasu autora a dodržiavaj podmienky služby, z ktorej sťahuješ. Za to, čo sťahuješ, zodpovedáš ty.
- **Pomocné programy.** YouTube a sociálne siete obsluhuje samostatný program yt-dlp, prevody FFmpeg. Kometa ich sťahuje z ich oficiálnych vydaní; nie sú jej súčasťou a majú vlastné licencie ([zoznam](THIRD-PARTY-LICENSES.md)).
- **Držitelia práv:** ak v tomto repozitári vidíte problém, otvorte prosím [issue](https://github.com/tarzanislav/kometa/issues) – vyriešime ho.

Kometa nie je spojená so službami, z ktorých vie sťahovať; ich názvy patria ich vlastníkom.

## Licencia

Kód Komety: [MIT](LICENSE). Balíky obsahujú aj cudzie súčasti s vlastnými licenciami (napr. UnRAR, len na rozbaľovanie) – zoznam je v [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md).

Pravidlá pre prispievateľov (skúšky len s vymyslenými údajmi, žiadne obchádzanie ochrán, nové súčasti a licencie): [docs/pravidla.md](docs/pravidla.md).
