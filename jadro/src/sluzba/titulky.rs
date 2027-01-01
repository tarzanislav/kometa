//! Titulky z YouTube: výber zdroja pre každý jazyk, šetrné sťahovanie, pôvod ([`Povod`]) a názvy
//! stôp. Získanie titulkov pre zvolené jazyky a vloženie do súboru je vo vrstve titulkov
//! ([`super::spracovanie::titulky`]).
//!
//! Titulky sa vkladajú len v jazykoch CZ, SK, EN a v pôvodnom jazyku videa – nič iné.
//!
//! YouTube má pri videu len skutočné stopy: titulky od autora a jednu automaticky rozpoznanú
//! (`xx-orig` v údajoch yt-dlp). Preklad (napr. RU → CZ) robí YouTube až na požiadanie – k adrese
//! stopy sa pridá `tlang=cs`, presne ako pri „Automaticky preložiť“ v prehrávači. Poradie zdrojov
//! pre jeden jazyk: titulky autora → preklad titulkov autora → preklad automatických. Jazyk
//! originálu sa ako preklad nepýta (vloží sa originál) a pri titulkoch autora sa preklad nepýta.
//!
//! Šetrne: požiadavky na YouTube idú po jednej a s odstupom, preklad najskôr minútu po načítaní
//! videa. Keď YouTube preklad odmietne (429/403), Kometa preklady na chvíľu pozastaví a video
//! dokončí bez nich – neobchádza ochranu proti botom (žiadne PO tokeny, riešenie výziev ani
//! cookies používateľa).
//!
//! Pri každom chýbajúcom jazyku sa zistí **dôvod** (napr. „YouTube odmietol preklad (HTTP 429)“,
//! „YouTube poslal prázdnu odpoveď“, „video nemá titulky“) – ukáže sa pri položke a v zázname.

use crate::jazyk::zaklad;
use crate::media::srt::Titulok;
use serde_json::Value;
use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::LazyLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Jazyky titulkov, ktoré sa dajú vybrať (v tomto poradí); k nim voliteľne originál.
/// Naše jazyky z registra ([`crate::jazyk::NASE`]).
pub const JAZYKY: [&str; 3] = crate::jazyk::NASE;

/// Vybrané jazyky v pevnom poradí CZ → SK → EN, bez neznámych a opakovaní.
pub fn ocisti(v: &[String]) -> Vec<String> {
    JAZYKY
        .iter()
        .filter(|j| v.iter().any(|x| x.trim().eq_ignore_ascii_case(j)))
        .map(|j| j.to_string())
        .collect()
}

/// Pôvod titulkov (odkiaľ sú) – podľa neho sa volí názov stopy a popis v zázname.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Povod {
    /// od autora videa
    Autor,
    /// automaticky rozpoznaná reč (YouTube, „xx-orig“)
    Rozpoznane,
    /// preklad zdroja (YouTube: titulkov autora alebo rozpoznanej reči, parameter `tlang`)
    PrekladZdroja,
    /// strojový preklad IRIS v Komete; `z` = kód jazyka, z ktorého sa prekladalo (napr. „ru“)
    PrekladIris { z: &'static str },
    /// reč rozpoznaná v Komete (whisper) – pripravuje sa
    Rec,
}

impl Povod {
    /// Preklad zo zdroja (YouTube) – na ten sa vzťahuje šetrnosť a pauza po odmietnutí.
    pub fn je_preklad_zdroja(self) -> bool {
        self == Povod::PrekladZdroja
    }

    /// Krátky popis do záznamu, napr. „ (preklad YouTube)“ (pri titulkoch autora prázdny).
    pub fn popis(self, original: bool) -> String {
        match (self, original) {
            (Povod::Autor, _) => String::new(),
            (Povod::Rozpoznane, true) => " (automatické, originál)".into(),
            (Povod::Rozpoznane, false) => " (automatické)".into(),
            (Povod::PrekladZdroja, _) => " (preklad YouTube)".into(),
            (Povod::PrekladIris { z }, _) => format!(" (preklad IRIS z {})", z.to_uppercase()),
            (Povod::Rec, true) => " (rozpoznaná reč, originál)".into(),
            (Povod::Rec, false) => " (rozpoznaná reč)".into(),
        }
    }
}

/// Jedna možnosť, odkiaľ stiahnuť titulky v jazyku.
#[derive(Clone, Debug, PartialEq)]
pub struct Moznost {
    pub url: String,
    pub pripona: String,
    pub povod: Povod,
}

/// Titulky, ktoré sa majú do súboru vložiť: jazyk stopy a možnosti v poradí kvality.
#[derive(Clone, Debug, PartialEq)]
pub struct Ciel {
    /// kód jazyka stopy (napr. „cs“, pri origináli kód videa, napr. „ru“)
    pub kod: String,
    pub original: bool,
    pub moznosti: Vec<Moznost>,
}

fn s<'a>(f: &'a Value, k: &str) -> &'a str {
    f.get(k).and_then(Value::as_str).unwrap_or("")
}

/// Najlepší formát zo zoznamu yt-dlp (json3, inak WebVTT).
fn format(zoznam: &Value) -> Option<(String, String)> {
    formaty(zoznam).into_iter().next()
}

/// Položka je manifest HLS (.m3u8), nie súbor titulkov – yt-dlp ju dáva medzi titulky ako „vtt“.
fn je_hls(f: &Value) -> bool {
    s(f, "protocol").starts_with("m3u8") || s(f, "url").contains(".m3u8")
}

/// Použiteľné formáty v poradí json3, WebVTT (bez manifestov HLS).
fn formaty(zoznam: &Value) -> Vec<(String, String)> {
    let z = zoznam.as_array().map(Vec::as_slice).unwrap_or(&[]);
    ["json3", "vtt"]
        .iter()
        .filter_map(|p| {
            z.iter()
                .find(|f| s(f, "ext") == *p && !s(f, "url").is_empty() && !je_hls(f))
                .map(|f| (s(f, "url").to_string(), p.to_string()))
        })
        .collect()
}

/// Všetky formáty ako možnosti (keď prvý nedá titulky, skúsi sa ďalší) – nie pri preklade.
fn vsetky(zoznam: &Value, povod: Povod) -> Vec<Moznost> {
    formaty(zoznam)
        .into_iter()
        .map(|(url, pripona)| Moznost {
            url,
            pripona,
            povod,
        })
        .collect()
}

/// Kľúče mapy pre jazyk: presný základný kód, potom varianty („en-US“), bez „-orig“ a prekladov
/// typu „cs-en“ (tie sa skladajú samy).
fn kluce_jazyka<'a>(m: &'a serde_json::Map<String, Value>, j: &str) -> Vec<&'a String> {
    let mut presne: Vec<&String> = m.keys().filter(|k| k.eq_ignore_ascii_case(j)).collect();
    let mut ine: Vec<&String> = m
        .keys()
        .filter(|k| {
            let k = k.to_ascii_lowercase();
            k.starts_with(&format!("{j}-"))
                && !k.ends_with("-orig")
                && k.split('-')
                    .nth(1)
                    .is_some_and(|r| r.len() != 2 || r == "us" || r == "gb")
        })
        .collect();
    ine.sort();
    presne.extend(ine);
    presne
}

/// Titulky autora v jazyku `j` (základný kód), všetky použiteľné formáty.
fn od_autora(info: &Value, j: &str) -> Vec<Moznost> {
    let Some(m) = info.get("subtitles").and_then(Value::as_object) else {
        return vec![];
    };
    kluce_jazyka(m, j)
        .into_iter()
        .map(|k| vsetky(&m[k], Povod::Autor))
        .find(|v| !v.is_empty())
        .unwrap_or_default()
}

/// Rozpoznaná reč v jazyku `j` („cs-orig“), všetky použiteľné formáty.
fn rec_v_jazyku(auto_m: Option<&serde_json::Map<String, Value>>, j: &str) -> Vec<Moznost> {
    auto_m
        .into_iter()
        .flat_map(|m| m.iter())
        .filter(|(k, _)| k.strip_suffix("-orig").is_some_and(|z| zaklad(z) == j))
        .map(|(_, z)| vsetky(z, Povod::Rozpoznane))
        .find(|v| !v.is_empty())
        .unwrap_or_default()
}

/// Adresa s prekladom YouTube do jazyka `j` (parameter `tlang`, ako v prehrávači).
pub fn s_prekladom(url: &str, j: &str) -> Option<String> {
    let mut u = url::Url::parse(url).ok()?;
    let parametre: Vec<(String, String)> = u
        .query_pairs()
        .filter(|(k, _)| k != "tlang")
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    {
        let mut q = u.query_pairs_mut();
        q.clear();
        for (k, v) in &parametre {
            q.append_pair(k, v);
        }
        q.append_pair("tlang", j);
    }
    Some(u.to_string())
}

/// Pôvodný jazyk videa (základný kód): pôvodná zvuková stopa, inak rozpoznaná reč „xx-orig“.
/// Pri automatickom dabingu je „-orig“ stôp veľa (ar-orig, cs-orig…) – vtedy sa originál
/// z nich nehádže (len keď je jediná).
pub fn jazyk_originalu(info: &Value, zvuk_originalu: Option<&str>) -> Option<String> {
    zvuk_originalu
        .map(zaklad)
        .filter(|k| !k.is_empty())
        .or_else(|| {
            let mut orig = info
                .get("automatic_captions")?
                .as_object()?
                .keys()
                .filter_map(|k| k.strip_suffix("-orig").map(zaklad));
            let prvy = orig.next()?;
            orig.all(|k| k == prvy).then_some(prvy)
        })
}

/// Možnosti pre jazyk `j`. `original` = jazyk videa (vtedy sa nič neprekladá), `orig` = kód
/// pôvodného jazyka videa (ak je známy).
pub fn moznosti(
    info: &Value,
    j: &str,
    original: bool,
    orig: Option<&str>,
    auto: bool,
) -> Vec<Moznost> {
    let autor = od_autora(info, j);
    if !autor.is_empty() {
        // titulky autora sú – preklad sa nepýta
        return autor;
    }
    if !auto {
        return vec![];
    }
    let auto_m = info.get("automatic_captions").and_then(Value::as_object);
    // rozpoznaná reč v tomto jazyku: pri origináli jeho reč (nikdy „prvé -orig“ – pri dabingu by
    // to mohol byť cudzí jazyk), inak napr. český dabing – bez prekladu, preklad je záloha
    let mut out = rec_v_jazyku(auto_m, j);
    if original {
        return out;
    }
    let ma_v_jazyku = !out.is_empty();
    // preklad titulkov autora: z pôvodného jazyka, inak z angličtiny, inak z prvých
    if let Some(m) = info.get("subtitles").and_then(Value::as_object) {
        let mut zdroje: Vec<(&String, &Value)> = m
            .iter()
            .filter(|(k, _)| !k.starts_with("live_chat"))
            .collect();
        let o = orig
            .map(zaklad)
            .or_else(|| jazyk_originalu(info, None))
            .unwrap_or_default();
        zdroje.sort_by_key(|(k, _)| {
            let z = zaklad(k);
            (z != o, z != "en", (*k).clone())
        });
        if let Some((url, pripona)) = zdroje.iter().find_map(|(_, z)| format(z)) {
            if let Some(u) = s_prekladom(&url, j) {
                out.push(Moznost {
                    url: u,
                    pripona,
                    povod: Povod::PrekladZdroja,
                });
            }
        }
    }
    // preklad rozpoznanej reči: yt-dlp ho vypíše pod kódom jazyka; ak nie, odvodí sa z reči
    // pôvodného jazyka (nie z reči v tom istom jazyku – YouTube by vrátil poškodené titulky)
    let vypisany = auto_m.and_then(|m| kluce_jazyka(m, j).into_iter().find_map(|k| format(&m[k])));
    let preklad = vypisany.or_else(|| {
        if ma_v_jazyku {
            return None;
        }
        let o = orig.map(zaklad).or_else(|| jazyk_originalu(info, None))?;
        let m = rec_v_jazyku(auto_m, &o).into_iter().next()?;
        Some((s_prekladom(&m.url, j)?, m.pripona))
    });
    if let Some((url, pripona)) = preklad {
        if !out.iter().any(|m| m.url == url) {
            out.push(Moznost {
                url,
                pripona,
                povod: Povod::PrekladZdroja,
            });
        }
    }
    out
}

/// Kľúč, pod ktorý [`super::ytdlp::info`] uloží varovanie yt-dlp o titulkoch, ktoré YouTube
/// bez PO tokenu nedá (Kometa PO tokeny nepoužíva).
pub const VAROVANIE_YTDLP: &str = "_kometa_titulky_varovanie";

/// Prečo pre jazyk nie je odkiaľ titulky stiahnuť (YouTube ich nevypísal).
fn bez_zdroja(info: &Value, original: bool, auto: bool) -> String {
    let od_autora = !jazyky_autora(info).is_empty();
    let automaticke = info
        .get("automatic_captions")
        .and_then(Value::as_object)
        .is_some_and(|m| !m.is_empty());
    let po_token = info.get(VAROVANIE_YTDLP).is_some();
    if !auto {
        return if od_autora {
            "autor dal titulky len v iných jazykoch (automatické sú vypnuté)".into()
        } else {
            "autor titulky nedal (automatické sú vypnuté)".into()
        };
    }
    if po_token {
        "YouTube titulky bez PO tokenu nevypísal (Kometa PO tokeny nepoužíva)".into()
    } else if !(od_autora || automaticke) {
        "video nemá titulky (ani automatické)".into()
    } else if original {
        "video nemá titulky v pôvodnom jazyku".into()
    } else {
        "YouTube k videu preklad do tohto jazyka neponúka".into()
    }
}

/// Titulky pre režim „Vybrané jazyky“: CZ, SK, EN (podľa `chcene`) a originál na konci.
/// Jazyk originálu sa ako preklad nepýta – je raz, ako originál. Vráti (ciele, chýbajúce:
/// kód a dôvod).
pub fn vyber(
    info: &Value,
    chcene: &[String],
    s_originalom: bool,
    zvuk_originalu: Option<&str>,
    auto: bool,
) -> (Vec<Ciel>, Vec<(String, String)>) {
    let orig = jazyk_originalu(info, zvuk_originalu);
    let mut ciele: Vec<(String, bool)> = ocisti(chcene)
        .into_iter()
        .map(|j| {
            let o = orig.as_deref() == Some(j.as_str());
            (j, o)
        })
        .collect();
    if let (true, Some(o)) = (s_originalom, &orig) {
        if !ciele.iter().any(|(j, _)| j == o) {
            ciele.push((o.clone(), true));
        }
    }
    let (mut out, mut chyba) = (vec![], vec![]);
    for (j, o) in ciele {
        let m = moznosti(info, &j, o, orig.as_deref(), auto);
        if m.is_empty() {
            let d = bez_zdroja(info, o, auto);
            chyba.push((j, d));
        } else {
            out.push(Ciel {
                kod: j,
                original: o,
                moznosti: m,
            });
        }
    }
    (out, chyba)
}

/// Režim „K jazykom zvuku“: titulky k jazyku zvukovej stopy (len CZ, SK, EN a originál).
/// `None` = k tomuto jazyku sa titulky nevkladajú (napr. poľština), `Err` = dôvod, prečo chýbajú.
/// `orig` = kód pôvodného jazyka videa (zvuková stopa „original“), ak je známy.
pub fn k_zvuku(
    info: &Value,
    kod: &str,
    original: bool,
    orig: Option<&str>,
    auto: bool,
) -> Option<Result<Ciel, String>> {
    let j = zaklad(kod);
    if j.is_empty() || !(original || JAZYKY.contains(&j.as_str())) {
        return None;
    }
    let m = moznosti(info, &j, original, orig, auto);
    Some(if m.is_empty() {
        Err(bez_zdroja(info, original, auto))
    } else {
        Ok(Ciel {
            kod: kod.to_string(),
            original,
            moznosti: m,
        })
    })
}

/// Chýbajúce titulky v poradí CZ, SK, EN, ostatné (originál) za nimi.
pub fn zorad(chybajuce: &mut [(String, String)]) {
    chybajuce.sort_by_key(|(k, _)| {
        JAZYKY
            .iter()
            .position(|j| zaklad(k) == *j)
            .unwrap_or(JAZYKY.len())
    });
}

/// Zhrnutie chýbajúcich titulkov: „CS, SK – dôvod A; RU – dôvod B“ (rovnaké dôvody spolu,
/// jazyky v poradí CZ, SK, EN, ostatné za nimi). Kódy sa píšu veľkými písmenami.
pub fn zhrn(chybajuce: &[(String, String)]) -> String {
    let mut chybajuce = chybajuce.to_vec();
    zorad(&mut chybajuce);
    let mut skupiny: Vec<(Vec<String>, &str)> = vec![];
    for (k, d) in &chybajuce {
        let k = k.to_uppercase();
        match skupiny.iter_mut().find(|(_, x)| *x == d.as_str()) {
            Some((kody, _)) => {
                if !kody.contains(&k) {
                    kody.push(k)
                }
            }
            None => skupiny.push((vec![k], d.as_str())),
        }
    }
    skupiny
        .iter()
        .map(|(kody, d)| {
            if d.is_empty() {
                kody.join(", ")
            } else {
                format!("{} – {d}", kody.join(", "))
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Jazyk v 2. páde pre názov stopy prekladu IRIS („z ruštiny“) – len jazyky, z ktorých IRIS
/// prekladá; ostatné kódom.
fn z_jazyka(kod: &str) -> String {
    match zaklad(kod).as_str() {
        "ru" => "ruštiny".into(),
        "cs" => "češtiny".into(),
        "en" => "angličtiny".into(),
        "sk" => "slovenčiny".into(),
        "uk" => "ukrajinčiny".into(),
        "pl" => "poľštiny".into(),
        "de" => "nemčiny".into(),
        _ => format!("jazyka {}", kod.to_uppercase()),
    }
}

/// Koniec názvu stopy titulkov, ktoré Kometa prepísala z dabingu.
pub const PODLA_DABINGU: &str = " – podľa dabingu";

/// Názov stopy titulkov (jediné miesto, kde sa skladá), napr. „Čeština – automatický preklad
/// YouTube“. `kod` = jazyk stopy (názov z registra jazykov), `original` = titulky v pôvodnom
/// jazyku videa. Názvy pre IRIS a rozpoznanú reč v Komete sa zatiaľ nepoužívajú.
pub fn nazov_stopy(kod: &str, povod: Povod, original: bool) -> String {
    let jazyk = crate::jazyk::nazov(kod, "");
    match (povod, original) {
        (Povod::Autor, true) => format!("{jazyk} – originál"),
        (Povod::Autor, false) => jazyk,
        (Povod::Rozpoznane, true) => format!("{jazyk} – automaticky rozpoznané (originál)"),
        (Povod::Rozpoznane, false) => format!("{jazyk} – automaticky rozpoznané"),
        (Povod::PrekladZdroja, _) => format!("{jazyk} – automatický preklad YouTube"),
        (Povod::PrekladIris { z }, _) => {
            format!("{jazyk} – strojový preklad IRIS (z {})", z_jazyka(z))
        }
        (Povod::Rec, true) => format!("{jazyk} – rozpoznaná reč (originál)"),
        (Povod::Rec, false) => format!("{jazyk}{PODLA_DABINGU}"),
    }
}

/// Jazyky (základné kódy), ku ktorým dal autor videa titulky.
pub fn jazyky_autora(info: &Value) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for k in info
        .get("subtitles")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|m| m.keys())
    {
        let z = zaklad(k);
        if !z.is_empty() && !k.starts_with("live_chat") && !out.contains(&z) {
            out.push(z);
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Šetrnosť
// ---------------------------------------------------------------------------------------------

/// Do kedy (sekundy od 1970) nežiadať preklady – po odmietnutí od YouTube.
static PAUZA_DO: AtomicU64 = AtomicU64::new(0);
/// Odmietnutia prekladu za sebou (úspech ich vynuluje).
static ODMIETNUTI: AtomicU32 = AtomicU32::new(0);
const PAUZA: u64 = 10 * 60;
const DLHA_PAUZA: u64 = 60 * 60;
/// Odstup medzi požiadavkami na YouTube a čas od načítania videa po prvý preklad.
const ODSTUP: Duration = Duration::from_secs(5);
const PO_NACITANI: Duration = Duration::from_secs(60);

/// Jedna požiadavka na titulky YouTube naraz (pre všetky súbežné úlohy) a čas poslednej.
static RAD: LazyLock<tokio::sync::Mutex<Option<Instant>>> =
    LazyLock::new(|| tokio::sync::Mutex::new(None));

fn teraz() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Preklady sú pozastavené (YouTube ich nedávno odmietol).
pub fn preklady_pozastavene() -> bool {
    PAUZA_DO.load(Ordering::Relaxed) > teraz()
}

/// Odmietnutie prekladu: pauza 10 min (alebo podľa Retry-After), po troch za sebou hodina.
fn odmietnute(retry_after: Option<u64>) {
    let n = ODMIETNUTI.fetch_add(1, Ordering::Relaxed) + 1;
    let p = if n >= 3 { DLHA_PAUZA } else { PAUZA };
    let p = p.max(retry_after.unwrap_or(0).min(DLHA_PAUZA));
    PAUZA_DO.store(teraz() + p, Ordering::Relaxed);
}

fn je_youtube(url: &str) -> bool {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .is_some_and(|h| h == "youtube.com" || h.ends_with(".youtube.com"))
}

/// Neúspešný pokus o titulky.
#[derive(Debug, Clone, PartialEq)]
pub enum Pokus {
    /// YouTube preklad odmietol (stav HTTP) – preklady sa na chvíľu pozastavili
    Odmietnute(u16),
    /// preklady sú pozastavené po nedávnom odmietnutí – YouTube sa nič nepýtalo
    Pozastavene,
    /// titulky sa nepodarilo získať – dôvod pre človeka
    Chyba(String),
}

impl Pokus {
    /// Dôvod neúspechu pre človeka.
    pub fn dovod(&self) -> String {
        match self {
            Pokus::Odmietnute(stav) => {
                format!("YouTube automatický preklad odmietol (HTTP {stav})")
            }
            Pokus::Pozastavene => {
                "YouTube automatický preklad nedávno odmietol – Kometa sa ho chvíľu nepýta".into()
            }
            Pokus::Chyba(e) => e.clone(),
        }
    }
}

/// Prečo z odpovede (HTTP 200) nie sú titulky: prázdna odpoveď, stránka namiesto titulkov…
fn prazdna_odpoved(t: &str, presmerovane: Option<&str>) -> String {
    let t = t.trim_start_matches('\u{feff}').trim();
    if let Some(h) = presmerovane {
        format!("YouTube presmeroval na {h} namiesto titulkov")
    } else if t.is_empty() {
        "YouTube poslal prázdnu odpoveď (HTTP 200 bez titulkov)".into()
    } else if t.starts_with('<') && !t.starts_with("<?xml") && !t.starts_with("<transcript") {
        "YouTube poslal stránku namiesto titulkov".into()
    } else {
        "titulky od YouTube sú prázdne alebo v neznámom formáte".into()
    }
}

/// Stiahne titulky (zápis do súboru je [`uloz_srt`]). `nacitane` = kedy sa načítali údaje
/// o videu. Vráti vždy aspoň jeden titulok.
pub async fn stiahni(m: &Moznost, nacitane: Instant) -> Result<Vec<Titulok>, Pokus> {
    let preklad = m.povod.je_preklad_zdroja();
    if preklad && preklady_pozastavene() {
        return Err(Pokus::Pozastavene);
    }
    let yt = je_youtube(&m.url);
    let mut rad = RAD.lock().await;
    if yt {
        if preklad {
            let uplynulo = nacitane.elapsed();
            if uplynulo < PO_NACITANI {
                tokio::time::sleep(PO_NACITANI - uplynulo).await;
            }
        }
        if let Some(posledna) = *rad {
            let uplynulo = posledna.elapsed();
            if uplynulo < ODSTUP {
                tokio::time::sleep(ODSTUP - uplynulo).await;
            }
        }
    }
    let r = poziadavka(&m.url).await;
    *rad = Some(Instant::now());
    drop(rad);
    match r {
        Ok((t, presmerovane)) => {
            if preklad {
                ODMIETNUTI.store(0, Ordering::Relaxed);
            }
            let titulky = if m.pripona == "json3" {
                crate::media::srt::z_json3(&t)
            } else {
                crate::media::srt::z_vtt(&t)
            };
            if titulky.is_empty() {
                return Err(Pokus::Chyba(prazdna_odpoved(&t, presmerovane.as_deref())));
            }
            Ok(titulky)
        }
        Err(Odpoved::Stav(stav @ (429 | 403), retry)) if preklad => {
            odmietnute(retry);
            Err(Pokus::Odmietnute(stav))
        }
        Err(Odpoved::Stav(stav, _)) => Err(Pokus::Chyba(format!(
            "YouTube titulky nevrátil (HTTP {stav})"
        ))),
        Err(Odpoved::Siet(e)) => Err(Pokus::Chyba(e)),
    }
}

/// Uloží titulky ako SRT; chyba = dôvod pre človeka.
pub async fn uloz_srt(titulky: &[Titulok], ciel: &Path) -> Result<(), Pokus> {
    tokio::fs::write(ciel, crate::media::srt::na_srt(titulky))
        .await
        .map_err(|e| Pokus::Chyba(format!("titulky sa nepodarilo uložiť: {e}")))
}

/// Neúspešná požiadavka: stav HTTP s Retry-After (sekundy), alebo chyba siete (dôvod).
enum Odpoved {
    Stav(u16, Option<u64>),
    Siet(String),
}

fn chyba_siete(e: &reqwest::Error) -> Odpoved {
    Odpoved::Siet(if e.is_timeout() {
        "YouTube neodpovedal včas".into()
    } else if e.is_connect() {
        "spojenie s YouTube zlyhalo (internet?)".into()
    } else {
        format!("titulky sa nepodarilo stiahnuť ({e})")
    })
}

/// GET bez cookies → (text, cudzia doména po presmerovaní).
async fn poziadavka(url: &str) -> Result<(String, Option<String>), Odpoved> {
    let k = crate::klient::klient(&crate::klient::Nastavenia::default())
        .map_err(|e| Odpoved::Siet(e.to_string()))?;
    let r = k
        .get(url)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| chyba_siete(&e))?;
    let stav = r.status();
    if !stav.is_success() {
        let retry = r
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|h| h.to_str().ok())
            .and_then(|h| h.trim().parse().ok());
        return Err(Odpoved::Stav(stav.as_u16(), retry));
    }
    // presmerovanie mimo adresy titulkov (napr. súhlas s cookies) – na dôvod
    let povodny = url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string));
    let presmerovane = r
        .url()
        .host_str()
        .filter(|h| Some(*h) != povodny.as_deref())
        .map(str::to_string);
    let t = r.text().await.map_err(|e| chyba_siete(&e))?;
    Ok((t, presmerovane))
}

#[cfg(test)]
pub fn vynuluj_pauzu() {
    PAUZA_DO.store(0, Ordering::Relaxed);
    ODMIETNUTI.store(0, Ordering::Relaxed);
}

#[cfg(test)]
mod testy {
    use super::*;
    use serde_json::json;

    fn f(u: &str) -> Value {
        json!([{"ext": "vtt", "url": format!("{u}&fmt=vtt")}, {"ext": "json3", "url": format!("{u}&fmt=json3")}])
    }

    #[test]
    fn ocistenie_jazykov() {
        let v: Vec<String> = ["EN", "pl", "cs", "cs"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(ocisti(&v), vec!["cs", "en"]);
    }

    #[test]
    fn preklad_rozpoznanej_reci_a_original() {
        let info = json!({"automatic_captions": {
            "ru-orig": f("https://www.youtube.com/api/timedtext?v=x&lang=ru"),
            "ru": f("https://www.youtube.com/api/timedtext?v=x&lang=ru"),
            "cs": f("https://www.youtube.com/api/timedtext?v=x&lang=ru&tlang=cs"),
            "de": f("https://www.youtube.com/api/timedtext?v=x&lang=ru&tlang=de"),
        }});
        let chcene: Vec<String> = JAZYKY.iter().map(|s| s.to_string()).collect();
        let (c, chyba) = vyber(&info, &chcene, true, None, true);
        let kody: Vec<(&str, bool)> = c.iter().map(|x| (x.kod.as_str(), x.original)).collect();
        assert_eq!(
            kody,
            vec![("cs", false), ("sk", false), ("en", false), ("ru", true)]
        );
        assert!(chyba.is_empty());
        assert!(c[0].moznosti[0].url.contains("tlang=cs") && c[0].moznosti[0].pripona == "json3");
        // SK yt-dlp nevypísal – odvodí sa z originálu
        assert_eq!(c[1].moznosti[0].povod, Povod::PrekladZdroja);
        assert!(c[1].moznosti[0].url.ends_with("fmt=json3&tlang=sk"));
        assert_eq!(c[3].moznosti[0].povod, Povod::Rozpoznane);
        assert!(!c[3].moznosti[0].url.contains("tlang"));
        // bez automatických nič – s dôvodom
        let (c, chyba) = vyber(&info, &chcene, true, None, false);
        let kody: Vec<&str> = chyba.iter().map(|x| x.0.as_str()).collect();
        assert!(c.is_empty() && kody == vec!["cs", "sk", "en", "ru"]);
        assert_eq!(chyba[0].1, "autor titulky nedal (automatické sú vypnuté)");
    }

    #[test]
    fn original_v_anglictine_sa_neprekladá_a_autor_ma_prednost() {
        let info = json!({
            "subtitles": {"sk": f("https://www.youtube.com/api/timedtext?v=x&lang=sk"),
                          "de": f("https://www.youtube.com/api/timedtext?v=x&lang=de"),
                          "live_chat": [{"ext": "json", "url": "https://x"}]},
            "automatic_captions": {"en-orig": f("https://www.youtube.com/api/timedtext?v=x&lang=en")}});
        let chcene: Vec<String> = JAZYKY.iter().map(|s| s.to_string()).collect();
        let (c, _) = vyber(&info, &chcene, true, Some("en-US"), true);
        let kody: Vec<(&str, bool)> = c.iter().map(|x| (x.kod.as_str(), x.original)).collect();
        assert_eq!(
            kody,
            vec![("cs", false), ("sk", false), ("en", true)],
            "EN len raz – ako originál"
        );
        // titulky autora – preklad sa nepýta; json3, záloha WebVTT
        assert!(c[1].moznosti.iter().all(|m| m.povod == Povod::Autor));
        assert_eq!(
            c[1].moznosti
                .iter()
                .map(|m| m.pripona.as_str())
                .collect::<Vec<_>>(),
            vec!["json3", "vtt"]
        );
        assert_eq!(c[2].moznosti[0].povod, Povod::Rozpoznane);
        // CZ: preklad titulkov autora (nemecké – nie pôvodné ani anglické, ale jediné okrem SK) a rozpoznanej reči
        assert_eq!(c[0].moznosti.len(), 2);
        assert!(c[0]
            .moznosti
            .iter()
            .all(|m| m.povod == Povod::PrekladZdroja && m.url.contains("tlang=cs")));
        // bez originálu a bez EN: originál sa nepridá
        let (c, _) = vyber(&info, &["cs".to_string()], false, Some("en"), true);
        assert_eq!(c.len(), 1);
        // k jazyku zvuku: poľština sa nevkladá (a nechýba)
        assert!(k_zvuku(&info, "pl", false, Some("en"), true).is_none());
        assert!(
            k_zvuku(&info, "de", true, Some("de"), true).is_some_and(|x| x.is_ok()),
            "originál v hocijakom jazyku"
        );
    }

    #[test]
    fn viac_zvukovych_stop_rozpoznana_rec_v_jazyku() {
        // ruský originál s českým dabingom: YouTube rozpoznal reč RU aj CS
        let info = json!({"automatic_captions": {
            "cs-orig": f("https://www.youtube.com/api/timedtext?v=x&lang=cs"),
            "ru-orig": f("https://www.youtube.com/api/timedtext?v=x&lang=ru"),
            "sk": f("https://www.youtube.com/api/timedtext?v=x&lang=ru&tlang=sk"),
        }});
        let chcene: Vec<String> = JAZYKY.iter().map(|s| s.to_string()).collect();
        let (c, chyba) = vyber(&info, &chcene, true, Some("ru"), true);
        assert!(chyba.is_empty(), "{chyba:?}");
        // CZ: rozpoznaná česká reč, nie preklad (a nie preklad českej reči do češtiny)
        assert_eq!(c[0].kod, "cs");
        assert!(c[0].moznosti.iter().all(|m| m.povod == Povod::Rozpoznane));
        assert!(
            c[0].moznosti[0].url.contains("lang=cs") && !c[0].moznosti[0].url.contains("tlang")
        );
        // originál RU: ruská rozpoznaná reč, aj keď „cs-orig“ je v abecede prvé
        let ru = c.iter().find(|x| x.kod == "ru").unwrap();
        assert!(ru.original && ru.moznosti[0].url.contains("lang=ru"));
        assert_eq!(
            nazov_stopy("cs", Povod::Rozpoznane, false),
            "Čeština – automaticky rozpoznané"
        );
    }

    #[test]
    fn hls_nie_su_titulky_a_original_sa_nehada() {
        // automatický dabing: veľa „-orig“; prvé položky sú manifesty HLS (.m3u8) označené „vtt“
        let hls = json!([{"ext": "vtt", "protocol": "m3u8_native", "url": "https://manifest.googlevideo.com/x.m3u8"}]);
        let info = json!({"automatic_captions": {
            "ar-orig": f("https://www.youtube.com/api/timedtext?v=x&lang=ar"),
            "cs": hls,
            "ru-orig": f("https://www.youtube.com/api/timedtext?v=x&lang=ru"),
        }});
        assert_eq!(
            jazyk_originalu(&info, None),
            None,
            "viac -orig: originál sa nehádže"
        );
        let (c, ch) = vyber(&info, &["cs".to_string()], true, None, true);
        assert!(
            c.is_empty(),
            "HLS nie sú titulky a originál nie je známy: {c:?}"
        );
        assert_eq!(ch.len(), 1);
        // so známym originálom (zvuk RU): preklad z ruskej reči, nie z arabskej
        let (c, _) = vyber(&info, &["cs".to_string()], true, Some("ru"), true);
        assert!(
            c[0].moznosti[0].url.contains("lang=ru") && c[0].moznosti[0].url.contains("tlang=cs")
        );
        assert!(c[1].original && c[1].moznosti[0].url.contains("lang=ru"));
    }

    #[test]
    fn dovody_chybajucich_titulkov() {
        let chcene: Vec<String> = JAZYKY.iter().map(|s| s.to_string()).collect();
        // video bez titulkov
        let (c, ch) = vyber(&json!({}), &chcene, true, Some("ru"), true);
        assert!(c.is_empty());
        assert_eq!(
            zhrn(&ch),
            "CS, SK, EN, RU – video nemá titulky (ani automatické)"
        );
        // yt-dlp varoval, že titulky bez PO tokenu YouTube nedá
        let info = json!({ VAROVANIE_YTDLP: "There are missing subtitles languages because a PO token was not provided." });
        let (_, ch) = vyber(&info, &chcene, false, Some("ru"), true);
        assert_eq!(
            zhrn(&ch),
            "CS, SK, EN – YouTube titulky bez PO tokenu nevypísal (Kometa PO tokeny nepoužíva)"
        );
        // len titulky autora v nemčine: originál chýba
        let info =
            json!({"subtitles": {"de": f("https://www.youtube.com/api/timedtext?v=x&lang=de")}});
        let (c, ch) = vyber(&info, &["cs".to_string()], true, Some("ru"), true);
        assert_eq!(c.len(), 1, "CZ = preklad titulkov autora");
        assert_eq!(zhrn(&ch), "RU – video nemá titulky v pôvodnom jazyku");
        // k jazyku zvuku: dôvod
        assert_eq!(
            k_zvuku(&json!({}), "cs", false, None, false),
            Some(Err("autor titulky nedal (automatické sú vypnuté)".into()))
        );
        // zhrnutie: rovnaké dôvody spolu
        let z = zhrn(&[
            ("cs".into(), "A".into()),
            ("sk".into(), "B".into()),
            ("en".into(), "A".into()),
        ]);
        assert_eq!(z, "CS, EN – A; SK – B");
    }

    #[test]
    fn dovod_prazdnej_odpovede() {
        assert_eq!(
            prazdna_odpoved("", None),
            "YouTube poslal prázdnu odpoveď (HTTP 200 bez titulkov)"
        );
        assert_eq!(
            prazdna_odpoved("<!DOCTYPE html><html>", None),
            "YouTube poslal stránku namiesto titulkov"
        );
        assert_eq!(
            prazdna_odpoved("<html>", Some("consent.youtube.com")),
            "YouTube presmeroval na consent.youtube.com namiesto titulkov"
        );
        assert_eq!(
            prazdna_odpoved("{\"events\": []}", None),
            "titulky od YouTube sú prázdne alebo v neznámom formáte"
        );
        assert_eq!(
            Pokus::Chyba("x".into()).dovod(),
            "x",
            "dôvod chyby sa nemení"
        );
        assert!(Pokus::Odmietnute(429)
            .dovod()
            .starts_with("YouTube automatický preklad odmietol (HTTP 429)"));
    }

    #[test]
    fn nazvy_stop() {
        assert_eq!(
            nazov_stopy("cs", Povod::PrekladZdroja, false),
            "Čeština – automatický preklad YouTube"
        );
        assert_eq!(
            nazov_stopy("ru", Povod::Rozpoznane, true),
            "Ruština – automaticky rozpoznané (originál)"
        );
        assert_eq!(nazov_stopy("sk", Povod::Autor, false), "Slovenčina");
        assert_eq!(
            nazov_stopy("en", Povod::Autor, true),
            "Angličtina – originál"
        );
        // strojový preklad IRIS (zatiaľ nepoužité)
        for (z, t) in [("ru", "ruštiny"), ("cs", "češtiny"), ("en", "angličtiny")] {
            assert_eq!(
                nazov_stopy("sk", Povod::PrekladIris { z }, false),
                format!("Slovenčina – strojový preklad IRIS (z {t})")
            );
        }
        assert_eq!(
            Povod::PrekladZdroja.popis(false),
            " (preklad YouTube)",
            "popis v zázname"
        );
        assert_eq!(Povod::Rozpoznane.popis(true), " (automatické, originál)");
    }

    #[test]
    fn pauza_po_odmietnuti() {
        vynuluj_pauzu();
        assert!(!preklady_pozastavene());
        odmietnute(None);
        assert!(preklady_pozastavene());
        let do1 = PAUZA_DO.load(Ordering::Relaxed);
        assert!(do1 >= teraz() + PAUZA - 1 && do1 <= teraz() + PAUZA + 1);
        odmietnute(Some(1800));
        assert!(
            PAUZA_DO.load(Ordering::Relaxed) >= teraz() + 1799,
            "Retry-After sa rešpektuje"
        );
        odmietnute(None);
        assert!(
            PAUZA_DO.load(Ordering::Relaxed) >= teraz() + DLHA_PAUZA - 1,
            "po troch hodina"
        );
        vynuluj_pauzu();
        assert!(je_youtube("https://www.youtube.com/api/timedtext?v=x"));
        assert!(!je_youtube("http://127.0.0.1:8000/media/yt/cs.json3"));
    }
}
