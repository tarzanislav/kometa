// Tvary dát, ktoré posiela jadro (jadro/src/sluzba).

export type StavPolozky = 'caka' | 'stahuje' | 'pauza' | 'hotovo' | 'chyba' | 'rozbalene'

export interface Polozka {
  id: string
  url: string
  zdroj: string
  format: string
  nazov: string
  stav: StavPolozky
  hotovo: number
  celkom: number | null
  rychlost: number
  zostava: number | null
  subor: string
  chyba: string
  podrobnosti: string
  nahlad: string
  dlzka: number | null
  autor: string
  pridane: number
  /** podiel hotovej práce, keď sa nedá rátať v bajtoch (video s jazykmi) */
  podiel?: number | null
  /** čo sa práve robí, napr. „Sťahujem: Čeština (2/3)“ */
  krok?: string
  /** voľby jazykov, napr. „CZ, SK, EN · AAC + Opus · MKV“ */
  jazyky?: string | null
  /** položka je vo fronte YouTube (vlastné sloty súbežnosti) */
  youtube?: boolean
  /** jazykové stopy s titulkami; ktoré titulky chýbajú (napr. „CS, SK“) */
  titulky?: boolean
  titulky_chybaju?: string
  /** prečo titulky chýbajú, napr. „CS, SK – YouTube odmietol preklad (HTTP 429)…“ */
  titulky_dovod?: string
  /** priečinok dávky (kanál, playlist) */
  davka?: string
  /** „subor“ = úložisko chce heslo k súboru */
  treba_heslo?: string
  /** heslo je zadané vopred */
  s_heslom?: boolean
  /** rozbaľovanie archívu po stiahnutí */
  rozbalenie?: Rozbalenie | null
  /** šetrné sťahovanie (kurzy): po jednej, pomalšie, s prestávkami */
  setrne?: boolean
  /** preklad titulkov IRIS (video v priečinku prekladov) */
  preklad?: PrekladPolozky | null
  /** súbor je v rade titulkov z dabingu – chránený pred mazaním */
  dabing?: boolean
}

/** Preklad titulkov IRIS pri položke frontu. */
export interface PrekladPolozky {
  stav: 'caka' | 'bezi' | 'hotovo' | 'chyba' | 'zastavene' | 'zrusene'
  /** id úlohy v rade prekladov */
  uloha: string
  jazyky: string[]
  dovod: string
  /** priebeh, napr. „Prekladám titulky IRIS: CS 132/310“ */
  text: string
  podiel?: number | null
  /** chránená pred hromadným mazaním – odstráni ju len „Zrušiť preklad“ */
  chraneny: boolean
  /** výmena staršieho prekladu na mieste (video sa nepresúva) */
  vymena?: boolean
}

/** Úloha radu prekladov (karta Titulky a preklad). */
export interface UlohaPrekladu {
  id: string
  /** položka frontu (prázdne = z karty Titulky a preklad) */
  polozka: string
  nazov: string
  subor: string
  ciele: string[]
  stav: 'caka' | 'bezi' | 'hotovo' | 'chyba' | 'zastavene' | 'zrusene'
  text: string
  podiel?: number | null
  dovod: string
  /** kde je výsledok */
  vysledok: string
  /** '' = nový preklad, výmena staršieho na mieste, vrátenie predošlého */
  druh: '' | 'vymena' | 'vratenie'
  /** celá cesta videa pri výmene */
  cesta: string
  /** odložený preklad, ktorý sa dá vrátiť (po výmene) */
  predosly: string
}

/** Strojový preklad v súbore (Titulky a preklad → Staršie preklady). */
export interface StarsiPreklad {
  jazyk: string
  /** čím je preložený, napr. „IRIS 0.6.2 · rýchly · 23. 12. 2026“ */
  cim: string
  /** dá sa zlepšiť / len preložiť znova na želanie */
  ponuka: 'zlepsit' | 'znova' | ''
  dovod: string
  /** .srt vedľa videa */
  vedla: boolean
  /** .srt vedľa videa s tými istými titulkami – vymenia sa tiež */
  kopie: string[]
}

export interface StarsiSubor {
  cesta: string
  meno: string
  priecinok: string
  preklady: StarsiPreklad[]
  /** titulky, ktoré ostanú bez zmeny */
  ine: string[]
  stav: 'zlepsit' | 'znova' | 'preskocit'
  dovod: string
  /** odložené preklady, ktoré sa dajú vrátiť (najnovšie prvé) */
  predosle: { id: string; jazyky: string[] }[]
}

/** Ukážka pred výmenou prekladov. */
export interface UkazkaVymeny {
  stav: 'bezi' | 'hotovo' | 'chyba'
  cesta: string
  nazov: string
  chyba: string
  /** napr. že doterajší preklad mohol byť ručne upravený */
  poznamka: string
  miesta: {
    od: number
    original: string
    preklady: { jazyk: string; stary: string; novy: string; ostane_stary: boolean; chyby: string[] }[]
  }[]
}

export interface StavRaduPrekladov {
  ulohy: UlohaPrekladu[]
  /** id bežiacej úlohy */
  bezi: string | null
  caka: number
  /** priečinok prekladov */
  priecinok: string
  /** podpriečinok „3 Preložené“ */
  prelozene: string
  ukazka: UkazkaVymeny | null
}

export interface Rozbalenie {
  stav: 'caka' | 'bezi' | 'hotovo' | 'heslo' | 'chyba' | 'cast' | 'vypnute' | 'prerusene'
  text: string
  podiel?: number | null
  /** názov výsledného súboru alebo priečinka */
  ciel?: string
}

/** Balík: časti jedného rozdeleného archívu (…part1.rar, .7z.001 …) */
export interface Balik {
  kluc: string
  /** meno archívu bez čísla časti */
  meno: string
  druh: 'RAR' | '7z' | 'ZIP'
  /** id častí v poradí čísel */
  casti: string[]
  cisla: number[]
  /** čísla častí, ktoré medzi známymi chýbajú */
  chybajuce: number[]
  /** ZIP delený na disky (.z01) – zatiaľ sa nerozbalí */
  disky: boolean
}

export interface StavUctu {
  stav: 'neprihlaseny' | 'overujem' | 'ok' | 'bez_vip' | 'chyba'
  text: string
  user: string
}

export interface StavJazykov {
  busy: boolean
  frac: number
  text: string
  log: string[]
  file: string
  error: string
  rev: number
}

export interface Zachyteny {
  id: string
  url: string
  zdroj: string
  nazov: string
  nahlad: string
  kolekcia: boolean
  ulozisko: boolean
  cas: number
  /** heslo k súboru alebo archívu (zadané vopred) */
  heslo?: string
  /** heslo našla Kometa v skopírovanom texte */
  heslo_zo_schranky?: boolean
  /** odkazy skopírované naraz */
  skupina?: string
  /** veľkosť súboru, keď ju úložisko povie */
  velkost?: number | null
}

export interface Lekcia {
  url: string
  nazov: string
  odporucana?: boolean
  /** materiál na stiahnutie (PDF, prezentácia, archív…) */
  material?: boolean
  /** dĺžka, ako ju ukazuje stránka */
  dlzka?: string
  /** z prechodu osnovy: video, text, test, material, nezistene */
  druh?: string
  /** adresa prehrávača videa (z prechodu osnovy) */
  zdroj?: string
  /** text alebo test uložený pri prechode */
  obsah_id?: string
  /** poradie v kapitole na stránke (od 1) */
  cislo?: number
}

/** Priebeh prechodu osnovy (Kometa kliká na lekcie v okne prehliadača). */
export interface PrechodOsnovy {
  bezi: boolean
  hotovo: number
  celkom: number
  lekcia: string
  chyba: string
  hotovy: boolean
}

export interface Kapitola {
  nazov: string
  lekcie: Lekcia[]
  /** odkazy z menu a päty stránky – nie sú súčasťou kurzu */
  menu?: boolean
  /** poradie kapitoly v kurze (od 1) */
  cislo?: number
}

/** Stránka s kurzami (heslo je v trezore systému, okno vidí len či je uložené). */
export interface Zalozka {
  id: string
  nazov: string
  adresa: string
  meno: string
  host?: string | null
  s_heslom?: boolean
}

export interface Kurz {
  /** riadky s dĺžkou (lekcie osnovy) na stránke */
  riadkov_osnovy?: number
  nazov: string
  adresa: string
  kapitoly: Kapitola[]
  /** koľko kapitol má celý kurz (aj keď sa sťahuje len časť) */
  kapitol?: number
}

/** Konkrétny kurz uložený do Vybraných (otvorí sa jedným klikom). */
export interface VybranyKurz {
  id: string
  nazov: string
  adresa: string
  host?: string | null
  /** stránka s kurzami, ku ktorej patrí */
  stranka?: string | null
  s_heslom?: boolean
}

/** Súbor na konverziu: rozbor a čo sa s ním stane. */
export interface SuborKonverzie {
  cesta: string
  koren: string
  nazov: string
  /** priečinok voči vybranému priečinku */
  priecinok: string
  velkost: number
  trvanie?: number | null
  obraz?: string[]
  zvuk?: string[]
  titulky?: number
  /** čo sa stane so stopami */
  plan?: string[]
  prekodovat_obraz?: boolean
  /** upraví sa hlasitosť zvuku */
  hlasitost?: boolean
  /** súbor už vyhovuje */
  netreba?: boolean
  /** názov výsledku */
  ciel?: string | null
  vystup?: string
  chyba?: string
}

export interface UlohaKonverzie {
  id: string
  stav: 'caka' | 'bezi' | 'hotovo' | 'preskocene' | 'chyba' | 'zrusene'
  podiel: number
  rychlost: number | null
  zostava: number | null
  text: string
  kodovac: string
  nazov: string
  zdroj: string
  ciel: string | null
  velkost_pred: number
  velkost_po: number | null
  trvalo: number | null
  /** hlasitosť zvukových stôp pred a po */
  hlasitost?: HlasitostStopy[]
}

/** Hlasitosť jednej zvukovej stopy po konverzii (EBU R128). */
export interface HlasitostStopy {
  /** jazyk alebo „stopa N“ */
  nazov: string
  /** LUFS pred úpravou */
  pred: number | null
  /** LUFS výsledku (zmerané na hotovom súbore) */
  po: number | null
  /** skutočná špička výsledku (dBTP) */
  spicka: number | null
  /** o koľko dB obmedzovač stiahol najhlasnejšie miesta */
  obmedzenie: number
  /** cieľ sa mierne znížil, aby sa zvuk neskreslil */
  znizeny: boolean
  /** stopa ostala bez zmeny */
  bez_zmeny: 'sedí' | 'ticho' | null
}

/** Značky skladby (Konverzia zvuku). */
export interface Znacky {
  interpret: string
  interpret_albumu: string
  album: string
  /** rok vydania (prípadne celý dátum) */
  rok: string
  zaner: string
  cislo: number | null
  /** počet skladieb albumu */
  skladieb: number | null
  disk: number | null
  diskov: number | null
  nazov: string
}

/** Zvukový súbor na konverziu. */
export interface SuborZvuku {
  cesta: string
  koren: string
  nazov: string
  /** priečinok voči vybranému priečinku */
  priecinok: string
  velkost: number
  trvanie?: number | null
  /** „FLAC 44,1 kHz 16 bit“ */
  format?: string
  kodek?: string
  znacky?: Znacky
  /** odkiaľ je obal: zo súboru, z priečinka (cover.jpg…), alebo žiadny */
  obal?: 'subor' | 'priecinok' | null
  /** ReplayGain, ktorý súbor už má (dB) */
  replaygain?: { skladba: number | null; album: number | null } | null
  chyba?: string
}

/** Čo sa so zvukovým súborom stane a kam pôjde. */
export interface PlanZvuku {
  cesta: string
  /** cesta výsledku voči priečinku, kam sa ukladá */
  ciel?: string
  ciel_cesta?: string
  postup?: 'kopia' | 'premux' | 'prekodovat'
  popis?: string
  chyba?: string
}

/** Hlasitosť hotovej skladby (ReplayGain alebo úprava EBU R128). */
export interface PrehladHlasitosti {
  pred: number | null
  po: number | null
  /** hlasitosť albumu – presná brána nad celým albumom */
  album: number | null
  zisk_skladby: number | null
  zisk_albumu: number | null
  spicka: number | null
  obmedzenie: number
  znizeny: boolean
  bez_zmeny: 'sedí' | 'ticho' | null
}

export interface UlohaZvuku {
  id: string
  stav: 'caka' | 'bezi' | 'hotovo' | 'chyba' | 'zrusene'
  podiel: number
  rychlost: number | null
  text: string
  nazov: string
  zdroj: string
  ciel: string | null
  velkost_pred: number
  velkost_po: number | null
  trvalo: number | null
  postup: 'kopia' | 'premux' | 'prekodovat' | null
  hlasitost: PrehladHlasitosti | null
}

/** Odkaz v textovom súbore s materiálmi (napr. zdieľaný priečinok). */
export interface OdkazMaterialu {
  subor: string
  host: string | null
  odkaz: string
}

/** Stiahnutý kurz v priečinku KURZY. */
export interface StiahnutyKurz {
  nazov: string
  adresa: string
  lekcii: number
  stiahnutych: number
  priecinok: string
  /** stránka „Prehľad kurzu.html“ */
  prehlad: string | null
}

export interface StavAktualizacie {
  verzia: string
  balik: 'instalator' | 'appimage' | 'deb' | 'dmg' | 'program' | 'zip' | 'rucne'
  najnovsia?: string | null
  stranka?: string | null
  stahuje: boolean
  pripravena: boolean
  pri_starte: boolean
  instaluje: boolean
  nainstalovana: boolean
  kontrola?: string | null
  chyba?: string | null
}

/** Šetrenie linky: spoločný strop pre všetky sťahovania. */
export interface StavLinky {
  zapnute: boolean
  /** strop v B/s (null = bez obmedzenia) */
  strop: number | null
  /** platné percento linky (časť linky, podľa času) */
  podiel: number | null
  /** pásmo rozvrhu */
  pasmo: 'den' | 'noc' | null
  /** percentá sa nedajú použiť – linka nie je zmeraná */
  chyba_kapacity: boolean
  /** kapacita linky v B/s */
  kapacita: number | null
  zdroj: 'rucne' | 'meranie' | 'pasivne' | null
  /** čas merania (sekundy od 1970) */
  kapacita_cas: number | null
  /** rýchlosť celej Komety (B/s) */
  rychlost: number
  /** meranie beží */
  meria: { podiel: number; rychlost: number } | null
  /** výsledok posledného merania */
  sprava: string
  /** najvyššia rýchlosť v každej hodine dňa (B/s) */
  hodiny: number[]
  noc: number | null
  den: number | null
  /** odporúčané percento cez deň */
  odporucanie: number | null
  merania: { cas: number; hodina: number; bps: number; zdroj: string; mb: number }[]
}

/** Prekladový model IRIS (Nastavenia → Preklad titulkov). */
export interface ModelPrekladu {
  par: string
  /** „RU → CS“ */
  nazov: string
  subor: string
  velkost: number
  /** autor („Helsinki-NLP“, „Allegro“) */
  od: string
  licencia: string
  /** veta s licenciou pri prvom stiahnutí */
  veta: string
  nainstalovany: boolean
  /** použitý na mieste z priečinka aplikácie IRIS (Kometa ho nemaže) */
  z_iris: boolean
  cesta: string
  stahuje: boolean
  caka: boolean
  overuje: boolean
  stiahnute: number
  rozpracovane: number
  chyba: string
}

export interface JazykPrekladu {
  kod: string
  nazov: string
  modely: string[]
  pripraveny: boolean
  /** chýbajúce modely */
  chyba: string[]
  velkost_chyba: number
  /** jazyk je zapnutý v titulkoch */
  zapnuty: boolean
  stahuje: boolean
}

export interface StavPrekladu {
  modely: ModelPrekladu[]
  jazyky: JazykPrekladu[]
  bezi: boolean
  zistuje: boolean
  text: string
  /** platný priečinok prekladov */
  priecinok: string
  /** priečinok prekladov je na inom disku než priečinok sťahovania */
  iny_disk: boolean
  vlakna: number
}

export interface Stav {
  /** offline preklad titulkov: modely */
  preklad?: StavPrekladu
  /** rad prekladov titulkov IRIS */
  preklady?: StavRaduPrekladov
  /** titulky z dabingu: modely na prepis reči */
  rec?: StavRecModelov
  /** titulky z dabingu: rad */
  dabing?: StavDabingu
  /** nová verzia Komety */
  aktualizacia?: StavAktualizacie
  /** strážca schránky: zachytené odkazy (len aplikácia) */
  zachytene?: Zachyteny[]
  /** balíky medzi zachytenými odkazmi */
  baliky_schranky?: Balik[]
  /** balíky vo fronte (časti rozdelených archívov) */
  baliky?: Balik[]
  /** karta, na ktorú sa má okno prepnúť (klik na oznámenie) */
  ukaz_stranku?: string | null
  /** okno prehliadača kurzov (null = zatvorené) */
  prehliadac?: { adresa: string; titulok: string } | null
  polozky: Polozka[]
  rychlost: number
  /** šetrné sťahovanie: sekundy do ďalšej šetrnej položky */
  setrne_prestavka?: number | null
  /** kam sa ukladá, čo sa stiahne v prehliadači kurzov (MATERIALY kurzu) */
  prehliadac_materialy?: string
  /** konverzia videí a zvuku */
  konverzia?: { ulohy: UlohaKonverzie[]; akcelerator: string | null }
  /** konverzia zvuku */
  zvuk?: { ulohy: UlohaZvuku[] }
  /** hudobné CD: čítanie a uloženie */
  cd?: { citanie: CitanieCd | null }
  napalovanie?: { uloha: UlohaNapalovania | null }
  graf: number[]
  linka?: StavLinky
  jazyky: StavJazykov
  ucty: Record<string, StavUctu>
  nastroje?: StavNastrojov
}

export interface Nastavenia {
  outdir: string
  dl_preset: string
  parallel: number
  parallel_yt?: number
  connections: number
  autoresume: boolean
  cookies_browser: string
  audio_mode: 'oboje' | 'aac' | 'opus'
  tema: string
  rezim: 'auto' | 'den' | 'noc'
  include_original: boolean
  keep_separate: boolean
  titulky?: 'vypnute' | 'jazyky' | 'vybrane'
  titulky_auto?: boolean
  titulky_jazyky?: string[]
  titulky_original?: boolean
  titulky_srt?: boolean
  /** zdroj titulkov aj strojový preklad IRIS (offline) */
  titulky_iris?: boolean
  vlozit_udaje?: boolean
  vlozit_kapitoly?: boolean
  vlozit_obal?: boolean
  aktualizacie?: boolean
  mode: 'video' | 'existing' | 'audio'
  kontajner: 'mkv' | 'mp4'
  max_height: string
  rozbalovat?: boolean
  po_rozbaleni?: 'nechat' | 'kos'
  strazca?: boolean
  strazca_rezim?: 'zachytit' | 'stiahnut'
  /** po zachytení prepnúť na kartu Zo schránky */
  strazca_ukazat?: boolean
  strazca_format?: string
  /** kurzy: sťahovať šetrne (predvolene áno) */
  kurzy_setrne?: boolean
  /** kurzy: naposledy vybratý formát */
  kurzy_format?: string
  /** šetrné sťahovanie: strop rýchlosti v MB/s */
  setrne_rychlost?: number
  /** šetrné sťahovanie: prestávka medzi videami v sekundách */
  setrne_pauza?: number
  /** poradie jazykov názvov videí z YouTube (za nimi pôvodný názov); prázdne = vždy pôvodný */
  nazvy_jazyky?: string[]
  /** šetrenie linky: zapnuté */
  linka_zapnute?: boolean
  /** šetrenie linky: časť linky, pevná rýchlosť alebo podľa času */
  linka_rezim?: 'podiel' | 'pevna' | 'rozvrh'
  /** šetrenie linky: percento z kapacity linky */
  linka_podiel?: number
  /** šetrenie linky: pevná rýchlosť v MB/s */
  linka_mbs?: number
  /** šetrenie linky: denné pásmo „HH:MM“ */
  linka_den_od?: string
  linka_den_do?: string
  /** šetrenie linky: percento cez deň a v noci (100 = celá linka) */
  linka_den?: number
  linka_noc?: number
  /** rýchlosť linky podľa zmluvy v Mbit/s (0 = Kometa ju zistí sama) */
  linka_kapacita?: number
  /** merať linku samo v noci */
  linka_merat_v_noci?: boolean
  /** offline preklad titulkov (IRIS) zapnutý */
  preklad_zapnute?: boolean
  /** presný (hľadanie lúčom) alebo rýchly (greedy) preklad */
  preklad_rezim?: 'presny' | 'rychly'
  /** priečinok prekladov ('' = <priečinok sťahovania>/Preklady) */
  preklad_priecinok?: string
  /** vlákna prekladu (0 = polovica jadier) */
  preklad_vlakna?: number
  /** titulky z dabingu: presný alebo rýchly prepis */
  rec_rezim?: 'presny' | 'rychly'
  /** titulky z dabingu: úspornejšie modely pre počítač s málo pamäte */
  rec_usporny?: boolean
}

export interface Init {
  verzia: string
  platforma: string
  nastavenia: Nastavenia
  jazyky_poradie: string[]
  /** jazyky, ktoré sa dajú vybrať pre názvy videí z YouTube */
  nazvy_podporovane?: string[]
  /** predvolené poradie jazykov názvov (z registra jazykov jadra) */
  nazvy_predvolene?: string[]
  /** poradie jazykových stôp CZ, SK, EN, PL, HU, RU (z registra jazykov jadra) */
  jazyky_priorita?: string[]
  /** ponuka jazykov [kód, slovenský názov] (z registra jazykov jadra) */
  jazyky_bezne?: [string, string][]
  formaty: { id: string; nazov: string }[]
  prehliadace: string[]
  zvuk: Record<string, string>
  chyba_ffmpeg: boolean
  chyba_ytdlp: boolean
  /** jadro v Ruste (aplikácia alebo `kometa okno`) */
  jadro?: 'rust'
  okno?: 'aplikacia' | 'prehliadac'
  funkcie?: Funkcie
  /** offline preklad titulkov: vydanie IRIS, počet jadier, jazyky a ich modely */
  preklad?: {
    vydanie: string
    jadra: number
    vlakna_predvolene: number
    jazyky: { kod: string; nazov: string; modely: string[] }[]
    upravy: string
  }
}

/** Čo vie toto jadro. */
export interface Funkcie {
  jazyky: boolean
  ucty: boolean
  kolekcie: boolean
  doinstalovat_ytdlp: boolean
  doinstalovat_ffmpeg?: boolean
  /** vlastné spájanie stôp – FFmpeg treba len na MP3 a zriedkavé formáty */
  ffmpeg_volitelny: boolean
  /** rozbaľovanie archívov po stiahnutí */
  archivy?: boolean
  /** strážca schránky (len aplikácia) */
  strazca?: boolean
  /** prehliadač na kurzy (len aplikácia) */
  kurzy?: boolean
  /** napaľovanie diskov */
  napalovanie?: boolean
  /** offline preklad titulkov (modely IRIS) */
  preklad?: boolean
  /** titulky z dabingu (prepis reči) */
  dabing?: boolean
}

export interface StavNastrojov {
  ytdlp: boolean
  ytdlp_verzia?: string | null
  deno?: boolean
  deno_vlastne?: boolean
  ffmpeg: boolean
  instaluje: boolean
  /** čo sa práve inštaluje: „yt-dlp“, „Deno“ alebo „FFmpeg“ */
  co?: string
  text: string
  podiel: number
}

export interface Rozpoznany {
  url: string
  zdroj: string
  kolekcia: boolean
  /** úložisko (Webshare, Fastshare) – jeden hotový súbor, formát sa nevyberá */
  ulozisko?: boolean
}

export interface VideoKolekcie {
  url: string
  title: string
  duration: number | null
  id: string
  date: string
  views: number | null
  nahlad: string
  /** názvy v jazykoch rozhrania YouTube {cs: …, sk: …, en: …} */
  kandidati?: Record<string, string>
  /** po doplnení pôvodného názvu (nazvy_videi) */
  povodny?: string
  /** jazyk zvoleného názvu („“ = pôvodný) */
  jazyk?: string
  nazvy?: NazvyVidea
  /** poradie: v kanáli podľa zverejnenia (najstaršie = 1), v playliste podľa autora */
  cislo?: number
}

/** Čo jadro vie o názve videa (pozri jadro/src/sluzba/nazvy_yt.rs). */
export interface NazvyVidea {
  povodny: string
  jazyk_originalu: string
  kandidati: Record<string, string>
}

export interface Kolekcia {
  title: string
  uploader: string
  url: string
  entries: VideoKolekcie[]
  kanal: boolean
  /** číslovanie: „zverejnenie“ (karta kanála, najstaršie = 1) alebo „playlist“, inak dôvod */
  cislovanie?: { druh?: 'zverejnenie' | 'playlist'; sirka?: number; dovod?: string }
  /** jazyk názvu kanála („“ = pôvodný) a pôvodný názov kanála */
  title_jazyk?: string
  title_povodny?: string
}

export interface Nalez {
  url: string
  druh: string
  druh_text: string
  poskytovatel: string
  nazov: string
  poznamka: string
  skore: number
  referer: string
  odporucane: boolean
  da_sa: boolean
}

export interface Stopa {
  kod: string
  nazov: string
  original: boolean
  aac: boolean
  kbps: number
}

export interface VideoJazyky {
  nazov: string
  /** pôvodný názov (ak je `nazov` preklad) a jazyk názvu („“ = pôvodný) */
  povodny_nazov?: string
  jazyk_nazvu?: string
  autor: string
  dlzka: number | null
  nahlad: string
  original: string
  stopy: Stopa[]
  vybrane: string[]
  /** jazyky (základné kódy), ku ktorým má video titulky od autora */
  titulky?: string[]
  /** má video automatické titulky YouTube */
  auto_titulky?: boolean
  /** pôvodný jazyk videa (základný kód), ak je známy */
  jazyk_originalu?: string | null
}

/** Mechanika CD a čo je v nej. */
export interface MechanikaCd {
  cesta: string
  nazov: string
  stav: 'hudobne' | 'prazdna' | 'data' | 'chranene' | 'chyba'
  text: string
  disc_id: string | null
  skladieb: number
  dlzka: number
}

/** Skladba vydania z MusicBrainz. */
export interface SkladbaMb {
  cislo: number
  nazov: string
  interpret: string
  dlzka: number | null
}

/** Vydanie albumu z MusicBrainz, ktoré zodpovedá disku. */
export interface VydanieMb {
  id: string
  album: string
  interpret_albumu: string
  rok: string
  krajina: string
  zaner: string
  disk: number
  diskov: number
  obal: boolean
  presne: boolean
  skladby: SkladbaMb[]
}

/** Načítaný disk: skladby a nálezy v MusicBrainz. */
export interface DiskCd {
  mechanika: string
  disk: { skladby: { cislo: number; dlzka: number }[]; dlzka: number; datova: boolean }
  disc_id: string
  odkaz_pridat: string
  vydania: VydanieMb[]
  chyba_mb: string | null
}

/** Skladba pri čítaní CD. */
export interface SkladbaCitania {
  cislo: number
  nazov: string
  stav: 'caka' | 'cita' | 'overuje' | 'precitana' | 'chyba' | 'zrusene'
  podiel: number
  necitatelne: number
  neiste: number
  opravene: number
  uloha: string | null
}

/** Čítanie CD a uloženie skladieb. */
export interface CitanieCd {
  id: string
  stav: 'cita' | 'konvertuje' | 'hotovo' | 'chyba' | 'zrusene'
  mechanika: string
  album: string
  presne: boolean
  skladby: SkladbaCitania[]
  podiel: number
  rychlost: number | null
  text: string
}

/** Disk v napaľovačke. */
export interface MediumNapalovania {
  stav: 'prazdny' | 'data' | 'ziadny' | 'nepodporovany' | 'chyba'
  druh: string
  cd: boolean
  prepisovatelny: boolean
  /** prepíše sa bez mazania (DVD+RW, DVD-RAM) */
  bez_mazania: boolean
  /** sektorov prázdneho disku */
  kapacita: number
  volne: number
  text: string
}

export interface Napalovacka {
  cesta: string
  nazov: string
  medium: MediumNapalovania
}

/** Napaľovanie (aj uloženie obrazu, vymazanie). */
export interface UlohaNapalovania {
  druh: 'zvuk' | 'data' | 'obraz' | 'iso' | 'mazanie'
  mechanika: string
  nazov_mechaniky: string
  stav: 'bezi' | 'hotovo' | 'chyba' | 'zrusene'
  faza: '' | 'pripravuje' | 'vytvara' | 'maze' | 'napaluje' | 'uzatvara' | 'overuje'
  podiel: number
  podiel_fazy: number
  rychlost: number | null
  text: string
  popis: string
  vysledok: string | null
  skladby: [number, number] | null
}

/** Plán dátového disku. */
export interface PlanDisku {
  sektorov: number
  bajtov: number
  suborov: number
  priecinkov: number
  upozornenia: string[]
  chyby: string[]
}

/** Model na prepis reči (Nastavenia → Titulky z dabingu). */
export interface ModelReci {
  id: string
  nazov: string
  subor: string
  velkost: number
  licencia: string
  autori: string
  uprava: string
  /** pôvodný model a revízia */
  povod: string
  stranka: string
  jazyk: 'cs' | 'sk'
  /** dá sa stiahnuť */
  zverejneny: boolean
  nainstalovany: boolean
  stahuje: boolean
  caka: boolean
  overuje: boolean
  stiahnute: number
  rozpracovane: number
  chyba: string
}

export interface StavRecModelov {
  modely: ModelReci[]
  jazyky: {
    kod: 'cs' | 'sk'
    nazov: string
    /** modely zvoleného režimu a tie, ktoré z nich chýbajú */
    potrebne: string[]
    chyba: string[]
    pripraveny: boolean
    /** prečo sa prepis nedá spustiť */
    prekazka: string
  }[]
  bezi: boolean
  text: string
  priecinok: string
  /** procesor zvládne prepis (AVX2) */
  procesor: boolean
  malo_pamate: boolean
}

export interface UlohaDabingu {
  id: string
  nazov: string
  cesta: string
  jazyk: 'cs' | 'sk'
  /** vedla = hotové, ale titulky sú v súbore .srt vedľa videa */
  stav: 'caka' | 'bezi' | 'hotovo' | 'vedla' | 'chyba' | 'zrusene'
  text: string
  podiel?: number | null
  dovod: string
  vysledok: string
  /** miesta, ktoré si treba pozrieť („12:05“) */
  neiste: string[]
  upozornenia: string[]
  vratit: boolean
}

export interface StavDabingu {
  ulohy: UlohaDabingu[]
  bezi: string | null
  pauza: boolean
  caka: number
  /** prehľadávanie súborov: hotové, spolu */
  hladanie: [number, number] | null
  rychlost: { jazyk: 'cs' | 'sk'; sekund_na_minutu: number; zmerana: boolean }[]
}

/** Video nájdené na karte Titulky z dabingu. */
export interface VideoDabingu {
  cesta: string
  nazov: string
  priecinok: string
  trvanie_ms: number
  velkost: number
  stopy: { cislo: number; popis: string; jazyk: string }[]
  /** istý výber [jazyk, stopa] */
  ponuka: ['cs' | 'sk', number][]
  ma_dabing: string[]
  /** [jazyk, id] titulkov, ku ktorým je odložená predošlá verzia */
  vratit: [string, string][]
  ma_autora: string[]
  vedla: boolean
  preskocit: string
}
