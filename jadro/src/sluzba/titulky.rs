//! Titulky z YouTube: výber zdroja pre každý jazyk, šetrné sťahovanie a názvy stôp.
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
//! dokončí bez nich – nič neobchádza (žiadne cookies, tokeny ani napodobňovanie prehliadača).

use serde_json::Value;
use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::LazyLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Jazyky titulkov, ktoré sa dajú vybrať (v tomto poradí); k nim voliteľne originál.
pub const JAZYKY: [&str; 3] = ["cs", "sk", "en"];

/// Vybrané jazyky v pevnom poradí CZ → SK → EN, bez neznámych a opakovaní.
pub fn ocisti(v: &[String]) -> Vec<String> {
    JAZYKY
        .iter()
        .filter(|j| v.iter().any(|x| x.trim().eq_ignore_ascii_case(j)))
        .map(|j| j.to_string())
        .collect()
}

fn zaklad(kod: &str) -> String {
    kod.split(['-', '_'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// Odkiaľ titulky sú.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zdroj {
    /// od autora videa
    Autor,
    /// automaticky rozpoznaná reč (pôvodný jazyk)
    Rozpoznane,
    /// preklad YouTube (titulkov autora alebo rozpoznanej reči)
    Preklad,
}

/// Jedna možnosť, odkiaľ stiahnuť titulky v jazyku.
#[derive(Clone, Debug, PartialEq)]
pub struct Moznost {
    pub url: String,
    pub pripona: String,
    pub zdroj: Zdroj,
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
    let z = zoznam.as_array()?;
    ["json3", "vtt"].iter().find_map(|p| {
        z.iter()
            .find(|f| s(f, "ext") == *p && !s(f, "url").is_empty())
            .map(|f| (s(f, "url").to_string(), p.to_string()))
    })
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

/// Titulky autora v jazyku `j` (základný kód).
fn od_autora(info: &Value, j: &str) -> Option<Moznost> {
    let m = info.get("subtitles")?.as_object()?;
    kluce_jazyka(m, j).into_iter().find_map(|k| {
        format(&m[k]).map(|(url, pripona)| Moznost {
            url,
            pripona,
            zdroj: Zdroj::Autor,
        })
    })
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
pub fn jazyk_originalu(info: &Value, zvuk_originalu: Option<&str>) -> Option<String> {
    zvuk_originalu
        .map(zaklad)
        .filter(|k| !k.is_empty())
        .or_else(|| {
            info.get("automatic_captions")?
                .as_object()?
                .keys()
                .find_map(|k| k.strip_suffix("-orig").map(zaklad))
        })
}

/// Možnosti pre jazyk `j`. `original` = jazyk videa (vtedy sa nič neprekladá).
fn moznosti(info: &Value, j: &str, original: bool, auto: bool) -> Vec<Moznost> {
    let mut out = vec![];
    if let Some(a) = od_autora(info, j) {
        // titulky autora sú – preklad sa nepýta
        return vec![a];
    }
    if !auto {
        return out;
    }
    let auto_m = info.get("automatic_captions").and_then(Value::as_object);
    let rozpoznane = auto_m.and_then(|m| {
        m.iter()
            .find(|(k, _)| k.ends_with("-orig"))
            .and_then(|(_, z)| format(z))
    });
    if original {
        if let Some((url, pripona)) = rozpoznane {
            out.push(Moznost {
                url,
                pripona,
                zdroj: Zdroj::Rozpoznane,
            });
        }
        return out;
    }
    // preklad titulkov autora: z pôvodného jazyka, inak z angličtiny, inak z prvých
    if let Some(m) = info.get("subtitles").and_then(Value::as_object) {
        let mut zdroje: Vec<(&String, &Value)> = m
            .iter()
            .filter(|(k, _)| !k.starts_with("live_chat"))
            .collect();
        let orig = jazyk_originalu(info, None).unwrap_or_default();
        zdroje.sort_by_key(|(k, _)| {
            let z = zaklad(k);
            (z != orig, z != "en", (*k).clone())
        });
        if let Some((url, pripona)) = zdroje.first().and_then(|(_, z)| format(z)) {
            if let Some(u) = s_prekladom(&url, j) {
                out.push(Moznost {
                    url: u,
                    pripona,
                    zdroj: Zdroj::Preklad,
                });
            }
        }
    }
    // preklad rozpoznanej reči: yt-dlp ho vypíše pod kódom jazyka; ak nie, odvodí sa z originálu
    let vypisany = auto_m.and_then(|m| kluce_jazyka(m, j).into_iter().find_map(|k| format(&m[k])));
    let preklad = vypisany.or_else(|| {
        let (url, p) = rozpoznane?;
        Some((s_prekladom(&url, j)?, p))
    });
    if let Some((url, pripona)) = preklad {
        if !out.iter().any(|m| m.url == url) {
            out.push(Moznost {
                url,
                pripona,
                zdroj: Zdroj::Preklad,
            });
        }
    }
    out
}

/// Titulky pre režim „Vybrané jazyky“: CZ, SK, EN (podľa `chcene`) a originál na konci.
/// Jazyk originálu sa ako preklad nepýta – je raz, ako originál. Vráti (ciele, chýbajúce kódy).
pub fn vyber(
    info: &Value,
    chcene: &[String],
    s_originalom: bool,
    zvuk_originalu: Option<&str>,
    auto: bool,
) -> (Vec<Ciel>, Vec<String>) {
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
        let m = moznosti(info, &j, o, auto);
        if m.is_empty() {
            chyba.push(j);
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
pub fn k_zvuku(info: &Value, kod: &str, original: bool, auto: bool) -> Option<Ciel> {
    let j = zaklad(kod);
    if j.is_empty() || !(original || JAZYKY.contains(&j.as_str())) {
        return None;
    }
    let m = moznosti(info, &j, original, auto);
    (!m.is_empty()).then(|| Ciel {
        kod: kod.to_string(),
        original,
        moznosti: m,
    })
}

/// Názov stopy titulkov, napr. „Čeština – automatický preklad YouTube“.
pub fn nazov_stopy(nazov_jazyka: &str, zdroj: Zdroj, original: bool) -> String {
    match (zdroj, original) {
        (Zdroj::Autor, true) => format!("{nazov_jazyka} – originál"),
        (Zdroj::Autor, false) => nazov_jazyka.to_string(),
        (Zdroj::Rozpoznane, _) => format!("{nazov_jazyka} – automaticky rozpoznané (originál)"),
        (Zdroj::Preklad, _) => format!("{nazov_jazyka} – automatický preklad YouTube"),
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

/// Výsledok jedného pokusu.
#[derive(Debug)]
pub enum Pokus {
    /// počet titulkov (0 = nič použiteľné)
    Ok(usize),
    /// YouTube odmietol (429/403) – preklady pozastavené
    Odmietnute,
    Chyba(String),
}

/// Stiahne titulky a uloží ich ako SRT. `nacitane` = kedy sa načítali údaje o videu.
pub async fn stiahni(m: &Moznost, ciel: &Path, nacitane: Instant) -> Pokus {
    let preklad = m.zdroj == Zdroj::Preklad;
    if preklad && preklady_pozastavene() {
        return Pokus::Odmietnute;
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
        Ok(t) => {
            if preklad {
                ODMIETNUTI.store(0, Ordering::Relaxed);
            }
            let titulky = if m.pripona == "json3" {
                crate::media::srt::z_json3(&t)
            } else {
                crate::media::srt::z_vtt(&t)
            };
            if titulky.is_empty() {
                return Pokus::Ok(0);
            }
            match tokio::fs::write(ciel, crate::media::srt::na_srt(&titulky)).await {
                Ok(()) => Pokus::Ok(titulky.len()),
                Err(e) => Pokus::Chyba(e.to_string()),
            }
        }
        Err((Some(stav @ (429 | 403)), retry)) => {
            if preklad {
                odmietnute(retry);
                Pokus::Odmietnute
            } else {
                Pokus::Chyba(format!("YouTube odmietol (chyba {stav})"))
            }
        }
        Err((Some(stav), _)) => Pokus::Chyba(format!("chyba {stav}")),
        Err((None, _)) => Pokus::Chyba("bez odpovede".into()),
    }
}

/// GET bez cookies; chyba = (stav HTTP, Retry-After v sekundách).
async fn poziadavka(url: &str) -> Result<String, (Option<u16>, Option<u64>)> {
    let k =
        crate::klient::klient(&crate::klient::Nastavenia::default()).map_err(|_| (None, None))?;
    let r = k
        .get(url)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|_| (None, None))?;
    let stav = r.status();
    if !stav.is_success() {
        let retry = r
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|h| h.to_str().ok())
            .and_then(|h| h.trim().parse().ok());
        return Err((Some(stav.as_u16()), retry));
    }
    r.text().await.map_err(|_| (None, None))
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
        assert_eq!(c[1].moznosti[0].zdroj, Zdroj::Preklad);
        assert!(c[1].moznosti[0].url.ends_with("fmt=json3&tlang=sk"));
        assert_eq!(c[3].moznosti[0].zdroj, Zdroj::Rozpoznane);
        assert!(!c[3].moznosti[0].url.contains("tlang"));
        // bez automatických nič
        let (c, chyba) = vyber(&info, &chcene, true, None, false);
        assert!(c.is_empty() && chyba == vec!["cs", "sk", "en", "ru"]);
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
        assert_eq!(c[1].moznosti.len(), 1, "titulky autora – preklad sa nepýta");
        assert_eq!(c[1].moznosti[0].zdroj, Zdroj::Autor);
        assert_eq!(c[2].moznosti[0].zdroj, Zdroj::Rozpoznane);
        // CZ: preklad titulkov autora (nemecké – nie pôvodné ani anglické, ale jediné okrem SK) a rozpoznanej reči
        assert_eq!(c[0].moznosti.len(), 2);
        assert!(c[0]
            .moznosti
            .iter()
            .all(|m| m.zdroj == Zdroj::Preklad && m.url.contains("tlang=cs")));
        // bez originálu a bez EN: originál sa nepridá
        let (c, _) = vyber(&info, &["cs".to_string()], false, Some("en"), true);
        assert_eq!(c.len(), 1);
        // k jazyku zvuku: poľština sa nevkladá
        assert!(k_zvuku(&info, "pl", false, true).is_none());
        assert!(
            k_zvuku(&info, "de", true, true).is_some(),
            "originál v hocijakom jazyku"
        );
    }

    #[test]
    fn nazvy_stop() {
        assert_eq!(
            nazov_stopy("Čeština", Zdroj::Preklad, false),
            "Čeština – automatický preklad YouTube"
        );
        assert_eq!(
            nazov_stopy("Ruština", Zdroj::Rozpoznane, true),
            "Ruština – automaticky rozpoznané (originál)"
        );
        assert_eq!(nazov_stopy("Slovenčina", Zdroj::Autor, false), "Slovenčina");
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
