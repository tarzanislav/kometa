//! Názvy videí z YouTube v jazyku podľa poradia (predvolene čeština → slovenčina → angličtina →
//! pôvodný názov).
//!
//! YouTube dáva názov videa podľa jazyka rozhrania (`hl`): preklad od autora, strojový preklad
//! YouTube, alebo – keď prekladu niet – pôvodný názov. yt-dlp bez voľby `lang` vracia pôvodný
//! názov a pri zoznamoch (kanál, playlist) anglický. Voľba `lang` sa nesmie dať do behu yt-dlp,
//! ktorý zisťuje formáty alebo sťahuje: mení aj názvy zvukových stôp a podľa anglického
//! „original“ sa spoznáva pôvodná stopa.
//!
//! Odkiaľ sú názvy:
//! * kanál a playlist – `yt-dlp --flat-playlist` s `lang` (jedna požiadavka na desiatky videí),
//!   pôvodný názov cez oEmbed (pozri [`povodne_nazvy`]);
//! * jedno video – stránka videa s `hl` (pôvodný aj preložený názov naraz, pozri [`pre_video`]).
//!
//! Šetrne: najviac dve stránky videí a štyri oEmbed naraz, výsledky sa pamätajú. Keď YouTube
//! žiada overenie (ochrana proti botom, 429, súhlas), Kometa na chvíľu prestane a použije pôvodný
//! názov – nič neobchádza.
//!
//! Či preklad v jazyku X naozaj je, rozhodne [`rozhodni`] – funguje, aj keď YouTube pri chýbajúcom
//! preklade vráti pôvodný názov, aj keď dá strojový preklad.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Predvolené poradie jazykov názvu (za nimi vždy pôvodný názov).
pub const PREDVOLENE: [&str; 3] = ["cs", "sk", "en"];

/// Najviac jazykov v poradí (každý môže znamenať jednu požiadavku navyše).
pub const NAJVIAC: usize = 5;

/// Jazyky, ktoré sa dajú vybrať: (kód Komety, kód YouTube `hl`, písmo).
const JAZYKY: &[(&str, &str, Pismo)] = &[
    ("cs", "cs", Pismo::Latinka),
    ("sk", "sk", Pismo::Latinka),
    ("en", "en", Pismo::Latinka),
    ("pl", "pl", Pismo::Latinka),
    ("hu", "hu", Pismo::Latinka),
    ("de", "de", Pismo::Latinka),
    ("fr", "fr", Pismo::Latinka),
    ("es", "es", Pismo::Latinka),
    ("it", "it", Pismo::Latinka),
    ("pt", "pt", Pismo::Latinka),
    ("nl", "nl", Pismo::Latinka),
    ("ro", "ro", Pismo::Latinka),
    ("hr", "hr", Pismo::Latinka),
    ("sl", "sl", Pismo::Latinka),
    ("tr", "tr", Pismo::Latinka),
    ("uk", "uk", Pismo::Cyrilika),
    ("ru", "ru", Pismo::Cyrilika),
    ("bg", "bg", Pismo::Cyrilika),
];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Pismo {
    Latinka,
    Cyrilika,
}

/// Kód YouTube (`hl`) pre jazyk Komety; `None` = jazyk sa nedá vybrať.
pub fn hl(kod: &str) -> Option<&'static str> {
    let k = kod.trim().to_lowercase();
    JAZYKY.iter().find(|(x, _, _)| *x == k).map(|(_, h, _)| *h)
}

/// Kódy jazykov, ktoré sa dajú vybrať (pre okno).
pub fn podporovane() -> Vec<&'static str> {
    JAZYKY.iter().map(|(k, _, _)| *k).collect()
}

/// Očistené poradie z nastavení: len známe jazyky, bez opakovaní, najviac [`NAJVIAC`].
pub fn ocisti(poradie: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for k in poradie {
        let k = k.trim().to_lowercase();
        if hl(&k).is_some() && !out.contains(&k) && out.len() < NAJVIAC {
            out.push(k);
        }
    }
    out
}

/// Čo vieme o názve jedného videa.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct NazvyVidea {
    /// pôvodný názov (prázdny = zatiaľ neznámy)
    #[serde(default)]
    pub povodny: String,
    /// jazyk pôvodného názvu, ak ho vieme (pôvodná zvuková stopa, rozpoznaná reč, vzorka kanála)
    #[serde(default)]
    pub jazyk_originalu: String,
    /// čo YouTube vrátil pre jazyk rozhrania X (môže to byť aj pôvodný názov)
    #[serde(default)]
    pub kandidati: BTreeMap<String, String>,
}

/// Zvolený názov: text a jazyk („“ = pôvodný názov).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Volba {
    pub nazov: String,
    pub jazyk: String,
}

fn norm(t: &str) -> String {
    t.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn zaklad(k: &str) -> String {
    k.trim()
        .to_lowercase()
        .split(['-', '_'])
        .next()
        .unwrap_or("")
        .to_string()
}

/// Sedí písmo textu s jazykom? (ruský originál pri hl=cs nie je český názov)
fn pismo_sedi(kod: &str, t: &str) -> bool {
    let Some(p) = JAZYKY
        .iter()
        .find(|(x, _, _)| *x == zaklad(kod))
        .map(|x| x.2)
    else {
        return true;
    };
    let (mut lat, mut cyr, mut ine) = (0usize, 0usize, 0usize);
    for c in t.chars().filter(|c| c.is_alphabetic()) {
        match c as u32 {
            0x41..=0x24F | 0x1E00..=0x1EFF => lat += 1,
            0x400..=0x52F => cyr += 1,
            _ => ine += 1,
        }
    }
    match p {
        Pismo::Latinka => lat >= cyr + ine,
        Pismo::Cyrilika => cyr >= lat + ine,
    }
}

/// Jazyk pôvodného názvu podľa písmen, ktoré má len čeština (ě, ř, ů) alebo len slovenčina
/// (ľ, ĺ, ŕ) – keď ho nevieme inak.
fn jazyk_podla_pismen(t: &str) -> &'static str {
    let t = t.to_lowercase();
    if t.chars().any(|c| matches!(c, 'ě' | 'ř' | 'ů')) {
        "cs"
    } else if t.chars().any(|c| matches!(c, 'ľ' | 'ĺ' | 'ŕ')) {
        "sk"
    } else {
        ""
    }
}

/// Je to, čo YouTube vrátil pre jazyk `x`, naozaj názov v tomto jazyku?
fn platny(n: &NazvyVidea, x: &str) -> bool {
    let Some(t) = n
        .kandidati
        .get(x)
        .map(|t| t.trim())
        .filter(|t| !t.is_empty())
    else {
        return false;
    };
    if !pismo_sedi(x, t) {
        return false; // napr. ruský názov pri češtine – YouTube vrátil originál
    }
    let povodny = n.povodny.trim();
    let jazyk_orig = if n.jazyk_originalu.is_empty() {
        jazyk_podla_pismen(povodny).to_string()
    } else {
        zaklad(&n.jazyk_originalu)
    };
    if !povodny.is_empty() && norm(t) == norm(povodny) {
        // pôvodný názov: platí len vtedy, keď video je v tomto jazyku
        return jazyk_orig == zaklad(x);
    }
    if zaklad(x) != "en" {
        // rovnaký text ako anglický preklad – YouTube vrátil angličtinu
        if let Some(en) = n.kandidati.get("en").map(|e| e.trim()) {
            let en_je_preklad = povodny.is_empty() || norm(en) != norm(povodny);
            if !en.is_empty() && en_je_preklad && norm(en) == norm(t) && jazyk_orig != zaklad(x) {
                return false;
            }
        }
    }
    true
}

/// Názov podľa poradia jazykov: prvý jazyk, v ktorom názov naozaj je, inak pôvodný názov.
pub fn rozhodni(n: &NazvyVidea, poradie: &[String]) -> Volba {
    for x in poradie {
        let x = x.trim().to_lowercase();
        if platny(n, &x) {
            return Volba {
                nazov: n.kandidati[&x].trim().to_string(),
                jazyk: x,
            };
        }
    }
    Volba {
        nazov: n.povodny.trim().to_string(),
        jazyk: String::new(),
    }
}

// ---------------------------------------------------------------------------------------------
// Stránka videa, oEmbed, šetrnosť
// ---------------------------------------------------------------------------------------------

/// Do kedy (sekundy od 1970) YouTube nežiadať – po ochrane proti botom alebo 429.
static PAUZA_DO: AtomicU64 = AtomicU64::new(0);
const PAUZA: u64 = 10 * 60;

fn teraz() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// YouTube teraz preložené názvy nedáva (žiadal overenie) – neskúšať.
pub fn pozastavene() -> bool {
    PAUZA_DO.load(Ordering::Relaxed) > teraz()
}

fn pozastav() {
    PAUZA_DO.store(teraz() + PAUZA, Ordering::Relaxed);
}

static STRANKY: LazyLock<tokio::sync::Semaphore> = LazyLock::new(|| tokio::sync::Semaphore::new(2));
static OEMBED: LazyLock<tokio::sync::Semaphore> = LazyLock::new(|| tokio::sync::Semaphore::new(4));

/// Pamäť: (id, hl) → stránka videa; id → pôvodný názov z oEmbed. Platí 6 hodín.
type Pamat<K, V> = Mutex<HashMap<K, (Instant, V)>>;
static PAMAT_STRANOK: LazyLock<Pamat<(String, String), Option<Stranka>>> =
    LazyLock::new(Default::default);
static PAMAT_OEMBED: LazyLock<Pamat<String, Option<String>>> = LazyLock::new(Default::default);
const PLATNOST: Duration = Duration::from_secs(6 * 3600);

fn z_pamate<K: std::hash::Hash + Eq, V: Clone>(p: &Pamat<K, V>, k: &K) -> Option<V> {
    let m = p.lock().unwrap();
    m.get(k)
        .filter(|(kedy, _)| kedy.elapsed() < PLATNOST)
        .map(|(_, v)| v.clone())
}

fn do_pamate<K: std::hash::Hash + Eq, V>(p: &Pamat<K, V>, k: K, v: V) {
    let mut m = p.lock().unwrap();
    if m.len() > 5000 {
        m.retain(|_, (kedy, _)| kedy.elapsed() < PLATNOST);
        if m.len() > 5000 {
            m.clear();
        }
    }
    m.insert(k, (Instant::now(), v));
}

fn zaklad_youtube() -> String {
    std::env::var("KOMETA_YOUTUBE_ZAKLAD")
        .unwrap_or_else(|_| "https://www.youtube.com".into())
        .trim_end_matches('/')
        .to_string()
}

/// Čo je na stránke videa pre jeden jazyk rozhrania.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stranka {
    /// pôvodný názov (videoDetails)
    pub povodny: String,
    /// názov pre jazyk rozhrania (microformat) – preklad alebo pôvodný
    pub prelozeny: String,
    /// jazyk rozpoznanej reči (automatické titulky), ak ho stránka uvádza
    pub jazyk_reci: String,
}

/// JSON priradený v stránke do premennej `znacka` (`var x = {…}` aj `window["x"] = {…}`).
fn json_za(html: &str, znacka: &str) -> Option<Value> {
    let mut od = 0;
    while let Some(i) = html[od..].find(znacka) {
        let za = od + i + znacka.len();
        let zvysok = html[za..].trim_start_matches(['"', '\'', ']']).trim_start();
        if let Some(z) = zvysok.strip_prefix('=') {
            let z = z.trim_start();
            if z.starts_with('{') {
                let mut it = serde_json::Deserializer::from_str(z).into_iter::<Value>();
                if let Some(Ok(v)) = it.next() {
                    return Some(v);
                }
            }
        }
        od = za;
    }
    None
}

/// Údaje prehrávača zo stránky videa (`ytInitialPlayerResponse`).
pub fn z_html(html: &str) -> Option<Stranka> {
    z_odpovede(&json_za(html, "ytInitialPlayerResponse")?)
}

/// Názov kanála zo stránky kanála (`ytInitialData`): názov v hlavičke stránky (ten YouTube
/// prekladá do jazyka rozhrania), inak z údajov kanála.
pub fn nazov_kanala_z_html(html: &str) -> Option<String> {
    let v = json_za(html, "ytInitialData")?;
    [
        "/header/pageHeaderRenderer/content/pageHeaderViewModel/title/dynamicTextViewModel/text/content",
        "/header/pageHeaderRenderer/pageTitle",
        "/header/c4TabbedHeaderRenderer/title",
        "/metadata/channelMetadataRenderer/title",
    ]
    .iter()
    .find_map(|c| {
        v.pointer(c)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string)
    })
}

fn text(v: &Value) -> String {
    if let Some(s) = v.get("simpleText").and_then(Value::as_str) {
        return s.to_string();
    }
    if let Some(r) = v.get("runs").and_then(Value::as_array) {
        return r
            .iter()
            .filter_map(|x| x.get("text").and_then(Value::as_str))
            .collect();
    }
    v.as_str().unwrap_or("").to_string()
}

fn z_odpovede(v: &Value) -> Option<Stranka> {
    let povodny = v
        .pointer("/videoDetails/title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let prelozeny = v
        .pointer("/microformat/playerMicroformatRenderer/title")
        .map(text)
        .unwrap_or_default()
        .trim()
        .to_string();
    if povodny.is_empty() && prelozeny.is_empty() {
        return None;
    }
    let jazyk_reci = v
        .pointer("/captions/playerCaptionsTracklistRenderer/captionTracks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|t| t.get("kind").and_then(Value::as_str) == Some("asr"))
        .and_then(|t| t.get("languageCode").and_then(Value::as_str))
        .unwrap_or("")
        .to_string();
    Some(Stranka {
        povodny,
        prelozeny,
        jazyk_reci,
    })
}

/// Výsledok požiadavky na YouTube.
enum Odpoved<T> {
    Ok(T),
    /// video nemá údaje (súkromné, neexistuje…) alebo chyba siete
    Nic,
    /// YouTube žiada overenie – prestať
    Blokovane,
}

fn klient() -> Option<reqwest::Client> {
    crate::klient::klient(&crate::klient::Nastavenia::default()).ok()
}

/// Rozbalí odpoveď s gzip (klient sám nerozbaľuje, sťahovanie súborov potrebuje surové bajty).
async fn telo(r: reqwest::Response) -> Option<String> {
    let gzip = r
        .headers()
        .get(reqwest::header::CONTENT_ENCODING)
        .and_then(|h| h.to_str().ok())
        .is_some_and(|h| h.eq_ignore_ascii_case("gzip"));
    let b = r.bytes().await.ok()?;
    if b.len() > 8 << 20 {
        return None;
    }
    if gzip {
        use std::io::Read;
        let mut s = String::new();
        flate2::read::GzDecoder::new(&b[..])
            .take(16 << 20)
            .read_to_string(&mut s)
            .ok()?;
        Some(s)
    } else {
        Some(String::from_utf8_lossy(&b).into_owned())
    }
}

async fn stiahni_stranku(id: &str, hl: &str) -> Odpoved<Stranka> {
    match stiahni_html("/watch", &[("v", id)], hl).await {
        Odpoved::Ok(html) => match z_html(&html) {
            Some(s) => Odpoved::Ok(s),
            None if html.contains("not a bot") || html.contains("/sorry/") => Odpoved::Blokovane,
            None => Odpoved::Nic,
        },
        Odpoved::Nic => Odpoved::Nic,
        Odpoved::Blokovane => Odpoved::Blokovane,
    }
}

/// Stránka YouTube (`cesta` od koreňa) v jazyku rozhrania `hl`.
async fn stiahni_html(cesta: &str, query: &[(&str, &str)], hl: &str) -> Odpoved<String> {
    let Some(k) = klient() else {
        return Odpoved::Nic;
    };
    let _p = STRANKY.acquire().await;
    if pozastavene() {
        return Odpoved::Blokovane;
    }
    let adresa = format!("{}{cesta}", zaklad_youtube());
    let mut q: Vec<(&str, &str)> = query.to_vec();
    q.extend([("hl", hl), ("persist_hl", "1")]);
    let r = k
        .get(&adresa)
        .query(&q)
        // jazyk rozhrania a súhlas s cookies ako yt-dlp; nič z prehliadača používateľa
        .header(
            reqwest::header::COOKIE,
            format!("PREF=hl={hl}&tz=UTC; SOCS=CAI"),
        )
        .header(reqwest::header::ACCEPT_LANGUAGE, hl)
        .header(reqwest::header::ACCEPT_ENCODING, "gzip")
        .timeout(Duration::from_secs(20))
        .send()
        .await;
    let Ok(r) = r else { return Odpoved::Nic };
    let stav = r.status().as_u16();
    if stav == 429
        || r.url()
            .host_str()
            .is_some_and(|h| h.starts_with("consent."))
    {
        return Odpoved::Blokovane;
    }
    if !r.status().is_success() {
        return Odpoved::Nic;
    }
    match telo(r).await {
        Some(html) => Odpoved::Ok(html),
        None => Odpoved::Nic,
    }
}

/// Názov kanála v jazyku `hl` zo stránky kanála (`cesta` napr. „/@kanal“).
async fn stranka_kanala(cesta: &str, hl: &str) -> Option<String> {
    if pozastavene() {
        return None;
    }
    match stiahni_html(cesta, &[], hl).await {
        Odpoved::Ok(html) => {
            let n = nazov_kanala_z_html(&html);
            if n.is_none() && (html.contains("not a bot") || html.contains("/sorry/")) {
                pozastav();
            }
            n
        }
        Odpoved::Nic => None,
        Odpoved::Blokovane => {
            pozastav();
            None
        }
    }
}

/// Jazyk rozhrania, ktorý YouTube pozná, ale nič doňho neprekladá – stránka ukáže pôvodné názvy
/// (laoština; tak to robí aj rozšírenie YouTube Anti Translate).
const HL_POVODNY: &str = "lo";

/// Názov kanála podľa poradia jazykov. Kandidáti: hlavička stránky kanála v každom jazyku
/// (inak názov z behu `--flat-playlist` s `lang`); pôvodný názov zo stránky v jazyku, do ktorého
/// YouTube neprekladá. Vráti (údaje, voľba) – voľba s prázdnym jazykom = preklad nie je.
pub async fn nazov_kanala(
    adresa_kanala: &str,
    poradie: &[String],
    zo_zoznamu: &BTreeMap<String, String>,
) -> (NazvyVidea, Volba) {
    let poradie = ocisti(poradie);
    let cesta = url::Url::parse(adresa_kanala)
        .map(|u| u.path().trim_end_matches('/').to_string())
        .unwrap_or_default();
    let mut n = NazvyVidea::default();
    if !cesta.is_empty() {
        let mut ulohy = vec![(String::new(), HL_POVODNY)];
        ulohy.extend(poradie.iter().filter_map(|k| Some((k.clone(), hl(k)?))));
        let vysledky =
            futures_util::future::join_all(ulohy.iter().map(|(_, h)| stranka_kanala(&cesta, h)))
                .await;
        for ((k, _), v) in ulohy.iter().zip(vysledky) {
            if let Some(t) = v {
                if k.is_empty() {
                    n.povodny = t;
                } else {
                    n.kandidati.insert(k.clone(), t);
                }
            }
        }
    }
    for (k, t) in zo_zoznamu {
        n.kandidati.entry(k.clone()).or_insert_with(|| t.clone());
    }
    let mut v = rozhodni(&n, &poradie);
    if v.nazov.is_empty() {
        // pôvodný nepoznáme a žiadny jazyk neplatí: názov z anglického zoznamu (ako doteraz)
        v.nazov = zo_zoznamu
            .get("en")
            .or_else(|| zo_zoznamu.values().next())
            .cloned()
            .unwrap_or_default();
    }
    (n, v)
}

/// Stránka videa pre jazyk (z pamäte, inak zo siete). `None` = nedá sa zistiť.
async fn stranka(id: &str, kod: &str) -> Option<Stranka> {
    let hl = hl(kod)?;
    let kluc = (id.to_string(), hl.to_string());
    if let Some(s) = z_pamate(&PAMAT_STRANOK, &kluc) {
        return s;
    }
    if pozastavene() {
        return None;
    }
    match stiahni_stranku(id, hl).await {
        Odpoved::Ok(s) => {
            do_pamate(&PAMAT_STRANOK, kluc, Some(s.clone()));
            Some(s)
        }
        Odpoved::Nic => {
            do_pamate(&PAMAT_STRANOK, kluc, None);
            None
        }
        Odpoved::Blokovane => {
            pozastav();
            None
        }
    }
}

/// Pôvodný názov cez oEmbed (verejné rozhranie YouTube na vkladanie videí).
async fn oembed(id: &str) -> Option<String> {
    if let Some(v) = z_pamate(&PAMAT_OEMBED, &id.to_string()) {
        return v;
    }
    if pozastavene() {
        return None;
    }
    let k = klient()?;
    let _p = OEMBED.acquire().await;
    let zaklad = std::env::var("KOMETA_OEMBED_ZAKLAD")
        .unwrap_or_else(|_| format!("{}/oembed", zaklad_youtube()));
    let r = k
        .get(zaklad)
        .query(&[
            (
                "url",
                format!("https://www.youtube.com/watch?v={id}").as_str(),
            ),
            ("format", "json"),
        ])
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .ok()?;
    if r.status().as_u16() == 429 {
        pozastav();
        return None;
    }
    let v = if r.status().is_success() {
        telo(r)
            .await
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|j| j.get("title")?.as_str().map(|t| t.trim().to_string()))
            .filter(|t| !t.is_empty())
    } else {
        None // 401 = vkladanie vypnuté, 404 = video nie je
    };
    do_pamate(&PAMAT_OEMBED, id.to_string(), v.clone());
    v
}

/// Doplní pôvodné názvy (oEmbed) videám zo zoznamu: `(id, údaje)` → údaje s pôvodným názvom.
/// Pýta sa len pri videách, pri ktorých jazyky vrátili rôzne texty (inak je to jedno).
pub async fn povodne_nazvy(polozky: Vec<(String, NazvyVidea)>) -> Vec<(String, NazvyVidea)> {
    let mut ulohy = tokio::task::JoinSet::new();
    for (i, (id, mut n)) in polozky.into_iter().enumerate() {
        ulohy.spawn(async move {
            let rozne = {
                let mut t: Vec<String> = n
                    .kandidati
                    .values()
                    .map(|x| norm(x))
                    .filter(|x| !x.is_empty())
                    .collect();
                t.dedup();
                t.len() > 1
            };
            if n.povodny.is_empty() && rozne && !id.is_empty() {
                if let Some(p) = oembed(&id).await {
                    n.povodny = p;
                }
            }
            (i, id, n)
        });
    }
    let mut out = vec![];
    while let Some(Ok(x)) = ulohy.join_next().await {
        out.push(x);
    }
    out.sort_by_key(|x| x.0);
    out.into_iter().map(|(_, id, n)| (id, n)).collect()
}

/// Názov jedného videa: k tomu, čo už vieme (`n` – kandidáti zo zoznamu, pôvodný názov a jazyk
/// z yt-dlp), doplní zo stránky videa len jazyky, ktoré treba – po prvý platný. Pri jazyku inom
/// ako angličtina zistí aj anglický (kontrola, či YouTube nevrátil angličtinu).
pub async fn pre_video(id: &str, mut n: NazvyVidea, poradie: &[String]) -> (NazvyVidea, Volba) {
    let poradie = ocisti(poradie);
    if !id.is_empty() {
        for x in &poradie {
            let treba_en =
                x != "en" && poradie.iter().any(|p| p == "en") && !n.kandidati.contains_key("en");
            let mut chcem: Vec<&str> = vec![];
            if !n.kandidati.contains_key(x.as_str()) {
                chcem.push(x);
            }
            if treba_en {
                chcem.push("en");
            }
            if chcem.is_empty() || pozastavene() {
                if platny(&n, x) {
                    break;
                }
                continue;
            }
            let vysledky = futures_join(id, &chcem).await;
            let mut nic = true;
            for (k, s) in chcem.iter().zip(vysledky) {
                if let Some(s) = s {
                    nic = false;
                    if n.povodny.is_empty() {
                        n.povodny = s.povodny.clone();
                    }
                    if n.jazyk_originalu.is_empty() && !s.jazyk_reci.is_empty() {
                        n.jazyk_originalu = zaklad(&s.jazyk_reci);
                    }
                    if !s.prelozeny.is_empty() {
                        n.kandidati.insert(k.to_string(), s.prelozeny);
                    }
                }
            }
            if platny(&n, x) {
                break;
            }
            if nic && pozastavene() {
                break; // YouTube žiada overenie – ďalej len pôvodný názov
            }
        }
    }
    let v = rozhodni(&n, &poradie);
    (n, v)
}

async fn futures_join(id: &str, kody: &[&str]) -> Vec<Option<Stranka>> {
    match kody {
        [a] => vec![stranka(id, a).await],
        [a, b] => {
            let (x, y) = tokio::join!(stranka(id, a), stranka(id, b));
            vec![x, y]
        }
        _ => {
            let mut out = vec![];
            for k in kody {
                out.push(stranka(id, k).await);
            }
            out
        }
    }
}

/// Názov kolekcie (kanál, playlist) podľa poradia: kandidáti z behov zoznamu, pôvodný nepoznáme –
/// rozhoduje písmo; inak `zaloha`.
pub fn nazov_kolekcie(
    kandidati: BTreeMap<String, String>,
    poradie: &[String],
    zaloha: &str,
) -> String {
    let n = NazvyVidea {
        kandidati,
        ..Default::default()
    };
    let v = rozhodni(&n, &ocisti(poradie));
    if v.nazov.is_empty() {
        zaloha.to_string()
    } else {
        v.nazov
    }
}

/// Slovenský popis jazyka názvu do záznamu.
pub fn popis_jazyka(kod: &str) -> String {
    if kod.is_empty() {
        "pôvodný".into()
    } else {
        super::jazyky::nazov_jazyka(kod, "").to_lowercase()
    }
}

#[cfg(test)]
mod testy {
    use super::*;

    fn n(povodny: &str, orig: &str, k: &[(&str, &str)]) -> NazvyVidea {
        NazvyVidea {
            povodny: povodny.into(),
            jazyk_originalu: orig.into(),
            kandidati: k
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
        }
    }

    fn p() -> Vec<String> {
        PREDVOLENE.iter().map(|s| s.to_string()).collect()
    }

    const RU: &str = "Самая Смертоносная Метель В Истории Человечества | ИРАН 1972";
    const SK: &str = "Najsmrteľnejšia snehová víchrica v dejinách ľudstva | IRÁN 1972";
    const CS: &str = "Nejsmrtelnější sněhová bouře v dějinách lidstva | ÍRÁN 1972";
    const EN: &str = "The Deadliest Blizzard in Human History | IRAN 1972";

    #[test]
    fn cestina_je() {
        let v = rozhodni(&n(RU, "ru", &[("cs", CS), ("sk", SK), ("en", EN)]), &p());
        assert_eq!(
            v,
            Volba {
                nazov: CS.into(),
                jazyk: "cs".into()
            }
        );
    }

    #[test]
    fn cestina_vrati_original_alebo_anglictinu() {
        // YouTube pri chýbajúcom preklade vráti pôvodný názov
        let v = rozhodni(&n(RU, "ru", &[("cs", RU), ("sk", SK), ("en", EN)]), &p());
        assert_eq!(v.jazyk, "sk");
        // … aj keď pôvodný názov nepoznáme (písmo nesedí)
        let v = rozhodni(&n("", "", &[("cs", RU), ("sk", SK), ("en", EN)]), &p());
        assert_eq!(v.jazyk, "sk");
        // … alebo vráti angličtinu
        let v = rozhodni(&n(RU, "ru", &[("cs", EN), ("sk", SK), ("en", EN)]), &p());
        assert_eq!(v.jazyk, "sk");
        // nemecký originál bez českého a slovenského prekladu → angličtina
        let de = "Der tödlichste Schneesturm";
        let v = rozhodni(&n(de, "de", &[("cs", de), ("sk", de), ("en", EN)]), &p());
        assert_eq!(
            v,
            Volba {
                nazov: EN.into(),
                jazyk: "en".into()
            }
        );
    }

    #[test]
    fn ziadny_preklad_original() {
        let v = rozhodni(&n(RU, "ru", &[("cs", RU), ("sk", RU), ("en", RU)]), &p());
        assert_eq!(
            v,
            Volba {
                nazov: RU.into(),
                jazyk: String::new()
            }
        );
        let v = rozhodni(&n(RU, "ru", &[]), &[]);
        assert_eq!(v.nazov, RU);
        // prázdne poradie = vždy pôvodný názov
        let v = rozhodni(&n(RU, "ru", &[("cs", CS)]), &[]);
        assert_eq!(v.jazyk, "");
    }

    #[test]
    fn cesky_original() {
        // české video s anglickým prekladom: český pôvodný názov, nie angličtina
        let c = "Praha 1968 – den poté";
        let v = rozhodni(
            &n(c, "cs", &[("cs", c), ("sk", c), ("en", "Prague 1968")]),
            &p(),
        );
        assert_eq!(
            v,
            Volba {
                nazov: c.into(),
                jazyk: "cs".into()
            }
        );
        // jazyk neznámy, ale české písmená
        let c2 = "Řeka, kde se ztratil čas";
        let v = rozhodni(&n(c2, "", &[("cs", c2), ("en", "River")]), &p());
        assert_eq!(v.jazyk, "cs");
        // anglické video: anglický pôvodný názov
        let v = rozhodni(&n(EN, "en", &[("cs", EN), ("sk", EN), ("en", EN)]), &p());
        assert_eq!(
            v,
            Volba {
                nazov: EN.into(),
                jazyk: "en".into()
            }
        );
    }

    #[test]
    fn strojovy_preklad_berie_sa() {
        // YouTube dá strojový preklad do každého jazyka – platí prvý v poradí
        let v = rozhodni(
            &n(RU, "ru", &[("cs", CS), ("sk", SK), ("en", EN)]),
            &["sk".into(), "cs".into()],
        );
        assert_eq!(v.jazyk, "sk");
    }

    #[test]
    fn pismo() {
        assert!(pismo_sedi("cs", CS));
        assert!(!pismo_sedi("cs", RU));
        assert!(pismo_sedi("ru", RU));
        assert!(pismo_sedi("cs", "1972"));
        assert!(pismo_sedi("ja", "日本"));
    }

    #[test]
    fn poradie_z_nastaveni() {
        let v = ocisti(&[
            "CS".into(),
            "sk".into(),
            "cs".into(),
            "xx".into(),
            "en".into(),
        ]);
        assert_eq!(v, ["cs", "sk", "en"]);
        assert_eq!(hl("uk"), Some("uk"));
        assert_eq!(hl("he"), None);
    }

    #[test]
    fn stranka_videa() {
        let html = format!(
            "<script>var ytInitialPlayerResponse = {{\"videoDetails\":{{\"title\":\"{RU}\"}},\
             \"microformat\":{{\"playerMicroformatRenderer\":{{\"title\":{{\"simpleText\":\"{SK}\"}}}}}},\
             \"captions\":{{\"playerCaptionsTracklistRenderer\":{{\"captionTracks\":[{{\"languageCode\":\"ru\",\"kind\":\"asr\"}}]}}}}}};var meta = 1;</script>"
        );
        let s = z_html(&html).unwrap();
        assert_eq!(
            s,
            Stranka {
                povodny: RU.into(),
                prelozeny: SK.into(),
                jazyk_reci: "ru".into()
            }
        );
        assert!(z_html("<html>nič</html>").is_none());
        // názov po častiach („runs“)
        let h2 = r#"ytInitialPlayerResponse={"videoDetails":{"title":"A"},"microformat":{"playerMicroformatRenderer":{"title":{"runs":[{"text":"B"},{"text":"C"}]}}}};"#;
        assert_eq!(z_html(h2).unwrap().prelozeny, "BC");
    }

    #[test]
    fn stranka_kanala_html() {
        let h = r#"<script>var ytInitialData = {"metadata":{"channelMetadataRenderer":{"title":"MEMORIA"}},"header":{"pageHeaderRenderer":{"pageTitle":"MEMORIA: Jeden den"}}};</script>"#;
        assert_eq!(
            nazov_kanala_z_html(h).as_deref(),
            Some("MEMORIA: Jeden den")
        );
        let h2 = r#"window["ytInitialData"] = {"metadata":{"channelMetadataRenderer":{"title":"Kanál"}}};"#;
        assert_eq!(nazov_kanala_z_html(h2).as_deref(), Some("Kanál"));
        // ruský kanál bez prekladu: všetky jazyky vrátia pôvodný → pôvodný názov
        let ru = "MEMORIA: Один день в истории";
        let v = rozhodni(&n(ru, "", &[("cs", ru), ("sk", ru), ("en", ru)]), &p());
        assert_eq!(
            v,
            Volba {
                nazov: ru.into(),
                jazyk: String::new()
            }
        );
    }

    #[test]
    fn kolekcia() {
        let k: BTreeMap<String, String> = [
            ("cs", "MEMORIA: Один день"),
            ("en", "MEMORIA: One day in history"),
        ]
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
        assert_eq!(nazov_kolekcie(k, &p(), "x"), "MEMORIA: One day in history");
        assert_eq!(nazov_kolekcie(BTreeMap::new(), &p(), "x"), "x");
    }
}
