//! Jazykové stopy z YouTube: video, vybrané jazyky v zvolenom poradí (CZ → SK → ďalšie)
//! a originál v jednom súbore. yt-dlp len zistí formáty; sťahuje jadro po úsekoch
//! a spája vlastné spájanie – aj zvuk Opus z WebM, bez FFmpeg.
//!

use super::nazvy_yt::{self, NazvyVidea, Volba};
use super::preklady::{self, DoplnkyListka, Listok, StopaListka};
use super::spracovanie::titulky::evidencia;
use super::spracovanie::titulky::iris::{self, IrisPrekladac};
use super::spracovanie::titulky::vloz::{self, Existujuce};
use super::spracovanie::titulky::ziskaj::{self, Ciele, Odlozene, Prekladac, Ziadost};
use super::spracovanie::ulohy::{DoKarty, DoPolozky, Hlasenie};
use super::titulky;
use super::ytdlp::{self, FormatNa, Spolocne};
use super::zdroje::bezpecny_nazov;
use super::Vnutro;
use crate::chyba::{Chyba, Vysledok};
use crate::http::{self, Moznosti};
use crate::jazyk::{zaklad as zakladny, PRIORITA as PREDVOLENE_JAZYKY};
use crate::klient::{self, Nastavenia};
use crate::spajanie::{self, Vstup};
use crate::stream;
use crate::udalosti::{Hlasic, Udalost};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio_util::sync::CancellationToken;

/// Pekný slovenský názov jazyka (napr. „en-US“ → „Angličtina (USA)“) – z registra jazykov.
pub use crate::jazyk::nazov as nazov_jazyka;

/// Jedna jazyková stopa videa.
#[derive(Clone, Debug)]
pub struct Stopa {
    pub kod: String,
    pub nazov: String,
    pub original: bool,
    pub najlepsi: Value,
    pub aac: Option<Value>,
    pub opus: Option<Value>,
}

fn s<'a>(f: &'a Value, k: &str) -> &'a str {
    f.get(k).and_then(Value::as_str).unwrap_or("")
}

fn n(f: &Value, k: &str) -> f64 {
    f.get(k).and_then(Value::as_f64).unwrap_or(0.0)
}

fn len_zvuk(f: &Value) -> bool {
    s(f, "vcodec") == "none" && !matches!(s(f, "acodec"), "" | "none")
}

/// Poradie kvality: bez kompresie dynamiky (DRC), priamy súbor, vyšší dátový tok, Opus.
fn poradie(f: &Value) -> (bool, bool, i64, bool) {
    let drc =
        s(f, "format_note").to_lowercase().contains("drc") || s(f, "format_id").contains("drc");
    (
        !drc,
        matches!(
            f.get("protocol").and_then(Value::as_str).unwrap_or("https"),
            "https" | "http"
        ),
        (n(f, "abr").max(n(f, "tbr")) * 1000.0) as i64,
        s(f, "acodec").starts_with("opus"),
    )
}

fn je_aac(f: &Value) -> bool {
    s(f, "acodec").starts_with("mp4a") || s(f, "ext") == "m4a"
}

fn cisty_nazov(poznamka: &str) -> String {
    let prvy = poznamka.split(',').next().unwrap_or("");
    let mut t = prvy.replace("(default)", "").replace("(original)", "");
    for x in ["original", "Original"] {
        t = t.replace(x, "");
    }
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn bez_diakritiky(t: &str) -> String {
    t.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'ä' => 'a',
            'č' => 'c',
            'ď' => 'd',
            'é' | 'ě' => 'e',
            'í' => 'i',
            'ĺ' | 'ľ' => 'l',
            'ň' => 'n',
            'ó' | 'ô' => 'o',
            'ŕ' | 'ř' => 'r',
            'š' => 's',
            'ť' => 't',
            'ú' | 'ů' => 'u',
            'ý' => 'y',
            'ž' => 'z',
            c => c,
        })
        .collect::<String>()
        .to_lowercase()
}

/// Jazykové stopy z údajov yt-dlp: originál prvý, ostatné abecedne (bez ohľadu na diakritiku).
pub fn stopy(info: &Value) -> Vec<Stopa> {
    let mut skupiny: Vec<(String, Vec<&Value>)> = vec![];
    for f in info
        .get("formats")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if !len_zvuk(f) {
            continue;
        }
        let k = s(f, "language").to_string();
        match skupiny.iter_mut().find(|(x, _)| *x == k) {
            Some((_, v)) => v.push(f),
            None => skupiny.push((k, vec![f])),
        }
    }
    let najlepsi = |v: &[&Value]| v.iter().copied().max_by_key(|f| poradie(f)).cloned();
    let mut out: Vec<(Stopa, f64)> = skupiny
        .iter()
        .map(|(kod, f)| {
            let naj = najlepsi(f).unwrap_or(Value::Null);
            let aac: Vec<&Value> = f.iter().copied().filter(|x| je_aac(x)).collect();
            let opus: Vec<&Value> = f
                .iter()
                .copied()
                .filter(|x| s(x, "acodec").starts_with("opus"))
                .collect();
            let original = f.iter().any(|x| {
                x.get("language_preference").and_then(Value::as_i64) == Some(10)
                    || s(x, "format_note").to_lowercase().contains("original")
            });
            let pref = f
                .iter()
                .map(|x| {
                    x.get("language_preference")
                        .and_then(Value::as_f64)
                        .unwrap_or(-1.0)
                })
                .fold(-1.0, f64::max);
            (
                Stopa {
                    kod: kod.clone(),
                    nazov: nazov_jazyka(kod, &cisty_nazov(s(&naj, "format_note"))),
                    original,
                    aac: najlepsi(&aac),
                    opus: najlepsi(&opus),
                    najlepsi: naj,
                },
                pref,
            )
        })
        .collect();
    if !out.is_empty() && !out.iter().any(|(s, _)| s.original) {
        let i = (0..out.len())
            .max_by(|&a, &b| {
                out[a]
                    .1
                    .partial_cmp(&out[b].1)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap_or(0);
        if out.len() == 1 || out[i].1 > 0.0 {
            out[i].0.original = true;
        }
    }
    let mut v: Vec<Stopa> = out.into_iter().map(|(s, _)| s).collect();
    v.sort_by_key(|s| (!s.original, bez_diakritiky(&s.nazov)));
    v
}

/// Poradie variantov jazyka, keď chýba jazyk bez krajiny: pri angličtine USA, potom Británia,
/// ostatné v pôvodnom poradí (min_by_key vráti prvý z rovnakých).
fn uprednostneny_variant(kod: &str) -> u8 {
    match kod.to_lowercase().as_str() {
        "en-us" => 0,
        "en-gb" => 1,
        _ => 2,
    }
}

/// Stopy podľa želaných kódov v zadanom poradí („cs“ nájde aj „cs-CZ“). Vráti (vybrané, nenájdené).
pub fn vyber(stopy: &[Stopa], chcene: &[String]) -> (Vec<Stopa>, Vec<String>) {
    let chcene: Vec<String> = chcene
        .iter()
        .map(|c| c.trim().to_lowercase())
        .filter(|c| !c.is_empty())
        .collect();
    let (mut vybrane, mut chyba): (Vec<Stopa>, Vec<String>) = (vec![], vec![]);
    for w in &chcene {
        let presna = stopy.iter().find(|s| s.kod.to_lowercase() == *w);
        // „cs“ nájde aj „cs-CZ“; pri angličtine bez „en“ prednostne americká (dabingy bývajú v nej)
        let t = presna.or_else(|| {
            let zaklad = w.split('-').next().unwrap_or("");
            let kandidati = stopy.iter().filter(|s| {
                let k = s.kod.to_lowercase();
                k.split('-').next() == Some(zaklad) && !chcene.contains(&k) && !k.ends_with("-desc")
            });
            kandidati.min_by_key(|s| uprednostneny_variant(&s.kod))
        });
        match t {
            None => chyba.push(w.clone()),
            Some(t) if !vybrane.iter().any(|x| x.kod == t.kod) => vybrane.push(t.clone()),
            _ => {}
        }
    }
    (vybrane, chyba)
}

/// Najlepší samotný obraz (do zvolenej výšky; pre MP4 prednostne H.264).
pub fn obraz(info: &Value, vyska: Option<u32>, h264: bool) -> Option<Value> {
    let formaty: Vec<&Value> = info
        .get("formats")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|f| s(f, "acodec") == "none" && !matches!(s(f, "vcodec"), "" | "none"))
        .collect();
    let max = vyska.map(|v| v as f64).unwrap_or(f64::INFINITY);
    let kluc = |f: &&Value| {
        (
            (n(f, "height") * 1000.0) as i64,
            (n(f, "tbr") * 1000.0) as i64,
        )
    };
    let s_kodekom = |k: &str| {
        formaty
            .iter()
            .copied()
            .filter(|f| s(f, "vcodec").starts_with(k))
            .collect::<Vec<_>>()
    };
    let mut poradie: Vec<Vec<&Value>> = vec![];
    if h264 {
        poradie.push(
            s_kodekom("avc1")
                .into_iter()
                .filter(|f| n(f, "height") <= max)
                .collect(),
        );
        poradie.push(s_kodekom("avc1"));
    }
    poradie.push(
        formaty
            .iter()
            .copied()
            .filter(|f| n(f, "height") <= max)
            .collect(),
    );
    poradie.push(formaty.clone());
    poradie
        .into_iter()
        .find_map(|v| v.into_iter().max_by_key(kluc).cloned())
}

// ---------------------------------------------------------------------------------------------
// Stav pre okno a úloha
// ---------------------------------------------------------------------------------------------

/// Načítané video: údaje yt-dlp, stopy, názov a kedy sa načítalo.
type Nacitane = (Value, Vec<Stopa>, Volba, Instant);

#[derive(Default)]
pub struct Jazyky {
    stav: Mutex<StavJazykov>,
    nacitane: Mutex<Option<Nacitane>>,
    zrusenie: Mutex<CancellationToken>,
}

#[derive(Default, Clone)]
struct StavJazykov {
    busy: bool,
    frac: f64,
    text: String,
    log: Vec<String>,
    file: String,
    error: String,
    rev: u64,
}

impl Jazyky {
    pub fn stav(&self) -> Value {
        let s = self.stav.lock().unwrap();
        let od = s.log.len().saturating_sub(80);
        json!({"busy": s.busy, "frac": s.frac, "text": s.text, "log": &s.log[od..], "file": s.file,
               "error": s.error, "rev": s.rev})
    }

    fn uprav(&self, f: impl FnOnce(&mut StavJazykov)) {
        f(&mut self.stav.lock().unwrap());
    }

    pub(crate) fn zapis(&self, t: impl Into<String>) {
        self.uprav(|s| s.log.push(t.into()));
    }

    /// Priebeh úlohy na karte (podiel 0–1 a text kroku).
    pub(crate) fn priebeh(&self, podiel: f64, text: &str) {
        self.uprav(|s| {
            s.frac = podiel;
            s.text = text.to_string();
        });
    }

    pub fn zrus(&self) {
        self.zrusenie.lock().unwrap().cancel();
        self.uprav(|s| s.text = "Ruším…".into());
    }
}

fn je_youtube(url: &str) -> bool {
    matches!(super::zdroje::nazov_zdroja(url), "YouTube")
}

fn spolocne(v: &Vnutro) -> Spolocne {
    Spolocne {
        prehliadac: v.nastavenia.lock().unwrap().text("cookies_browser"),
        ..Default::default()
    }
}

/// Čo o názve vieme z údajov yt-dlp: pôvodný názov a jeho jazyk (pôvodná zvuková stopa, inak
/// rozpoznaná reč „xx-orig“), k tomu názvy uložené pri položke (z výberu kanála).
fn nazvy_z_info(info: &Value, st: &[Stopa], ulozene: Option<NazvyVidea>) -> NazvyVidea {
    let mut n = ulozene.unwrap_or_default();
    let titul = s(info, "title").trim();
    if !titul.is_empty() {
        n.povodny = titul.to_string();
    }
    let jazyk = st
        .iter()
        .find(|t| t.original && !t.kod.is_empty())
        .map(|t| t.kod.clone())
        .or_else(|| {
            info.get("automatic_captions")
                .and_then(Value::as_object)?
                .keys()
                .find_map(|k| k.strip_suffix("-orig").map(str::to_string))
        });
    if let Some(j) = jazyk {
        n.jazyk_originalu = zakladny(&j);
    }
    n
}

/// Názov videa podľa poradia jazykov z nastavení (pri YouTube), inak názov z yt-dlp.
pub async fn nazov_videa(
    v: &Vnutro,
    url: &str,
    info: &Value,
    st: &[Stopa],
    ulozene: Option<NazvyVidea>,
) -> (NazvyVidea, Volba) {
    let n = nazvy_z_info(info, st, ulozene);
    let id = Some(s(info, "id"))
        .filter(|i| !i.is_empty())
        .map(str::to_string)
        .or_else(|| super::zdroje::id_youtube(url))
        .unwrap_or_default();
    let (n, mut volba) = if je_youtube(url) {
        let poradie = v.nastavenia.lock().unwrap().jazyky_nazvov();
        nazvy_yt::pre_video(&id, n, &poradie).await
    } else {
        let volba = nazvy_yt::rozhodni(&n, &[]);
        (n, volba)
    };
    if volba.nazov.is_empty() {
        volba.nazov = Some(s(info, "id"))
            .filter(|x| !x.is_empty())
            .unwrap_or("video")
            .to_string();
    }
    (n, volba)
}

/// Názvy videí zo zoznamu kanála alebo playlistu pre okno: k názvom v jazykoch (z behov
/// `--flat-playlist`) doplní pôvodný názov (oEmbed) a vyberie podľa poradia. `jazyk_kanala` =
/// pôvodný jazyk podľa vzorky videí (ak je známy).
pub async fn nazvy_videi(v: &Arc<Vnutro>, polozky: Vec<Value>, jazyk_kanala: &str) -> Value {
    let poradie = v.nastavenia.lock().unwrap().jazyky_nazvov();
    let vstup: Vec<(String, NazvyVidea)> = polozky
        .iter()
        .take(1000)
        .filter_map(|p| {
            let id = p.get("id")?.as_str()?.to_string();
            let mut n: NazvyVidea = p
                .get("nazvy")
                .and_then(|x| serde_json::from_value(x.clone()).ok())
                .unwrap_or_default();
            if let Some(k) = p
                .get("kandidati")
                .and_then(|x| serde_json::from_value(x.clone()).ok())
            {
                n.kandidati = k;
            }
            if n.jazyk_originalu.is_empty() {
                n.jazyk_originalu = zakladny(jazyk_kanala);
            }
            Some((id, n))
        })
        .collect();
    let vystup = nazvy_yt::povodne_nazvy(vstup).await;
    Value::Array(
        vystup
            .into_iter()
            .map(|(id, n)| {
                let volba = nazvy_yt::rozhodni(&n, &poradie);
                json!({"id": id, "nazov": volba.nazov, "jazyk": volba.jazyk, "povodny": n.povodny, "nazvy": n})
            })
            .collect(),
    )
}

/// Zistí jazyky zvuku vo viacerých videách naraz (playlist, kanál, viac odkazov) – najviac
/// 4 videá súčasne a najviac 60. Vráti každé video (názov, dĺžka, jazyky) aj súčet: v koľkých
/// videách je ktorý jazyk (podľa základného kódu, „en-US“ patrí k „en“).
pub async fn zisti(v: &Arc<Vnutro>, urls: Vec<String>) -> Vysledok<Value> {
    let exe = v.nastroje.ytdlp().ok_or_else(|| {
        Chyba::Ine(
            "Jazyky videí zistí pomocník yt-dlp – v Nastaveniach klikni na „Doinštalovať yt-dlp“."
                .into(),
        )
    })?;
    let sp = spolocne(v);
    let sem = Arc::new(tokio::sync::Semaphore::new(2));
    let mut ulohy = tokio::task::JoinSet::new();
    let urls: Vec<String> = urls
        .into_iter()
        .map(|u| u.trim().to_string())
        .filter(|u| je_youtube(u))
        .take(60)
        .collect();
    for (i, url) in urls.iter().cloned().enumerate() {
        let (exe, sp, sem, v2) = (exe.clone(), sp.clone(), sem.clone(), v.clone());
        ulohy.spawn(async move {
            let _p = sem.acquire_owned().await;
            let r = tokio::time::timeout(
                std::time::Duration::from_secs(90),
                ytdlp::info(&exe, &url, &sp, &CancellationToken::new()),
            )
            .await;
            drop(_p);
            let nazvy = match &r {
                Ok(Ok(info)) if info.get("formats").is_some() => {
                    Some(nazov_videa(&v2, &url, info, &stopy(info), None).await)
                }
                _ => None,
            };
            (i, url, r, nazvy)
        });
    }
    let mut videa: Vec<(usize, Value)> = vec![];
    let mut pocty: Vec<(String, String, usize, usize)> = vec![]; // kód, názov, počet, z toho pôvodný
    while let Some(Ok((i, url, r, nazvy))) = ulohy.join_next().await {
        let info = match r {
            Ok(Ok(info)) if info.get("formats").is_some() => info,
            Ok(Ok(_)) => {
                videa.push((i, json!({"url": url, "chyba": "Nie je to jedno video."})));
                continue;
            }
            Ok(Err(e)) => {
                videa.push((i, json!({"url": url, "chyba": e.to_string()})));
                continue;
            }
            Err(_) => {
                videa.push((
                    i,
                    json!({"url": url, "chyba": "Video neodpovedá – skús neskôr."}),
                ));
                continue;
            }
        };
        let st = stopy(&info);
        let mut kody: Vec<(String, bool)> = vec![];
        for t in &st {
            let z = zakladny(&t.kod);
            if z.is_empty() {
                continue;
            }
            match kody.iter_mut().find(|(k, _)| *k == z) {
                Some(x) => x.1 |= t.original,
                None => kody.push((z, t.original)),
            }
        }
        for (k, orig) in &kody {
            match pocty.iter_mut().find(|x| x.0 == *k) {
                Some(x) => {
                    x.2 += 1;
                    x.3 += usize::from(*orig);
                }
                None => pocty.push((k.clone(), nazov_jazyka(k, ""), 1, usize::from(*orig))),
            }
        }
        videa.push((
            i,
            json!({
                "url": url,
                "nazov": nazvy.as_ref().map(|x| x.1.nazov.as_str()).unwrap_or(s(&info, "title")),
                "povodny": s(&info, "title"),
                "jazyk_nazvu": nazvy.as_ref().map(|x| x.1.jazyk.as_str()).unwrap_or(""),
                "nazvy": nazvy.as_ref().map(|x| &x.0),
                "dlzka": info.get("duration"),
                "nahlad": super::zdroje::nahlad_youtube(&url),
                "jazyky": kody.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>(),
                "original": kody.iter().find(|(_, o)| *o).map(|(k, _)| k.clone()),
            }),
        ));
    }
    videa.sort_by_key(|x| x.0);
    let preskumanych = videa.iter().filter(|x| x.1.get("chyba").is_none()).count();
    // najčastejšie jazyky prvé, pri rovnosti podľa poradia CZ, SK, EN…
    pocty.sort_by_key(|x| {
        (
            std::cmp::Reverse(x.2),
            PREDVOLENE_JAZYKY
                .iter()
                .position(|p| *p == x.0)
                .unwrap_or(99),
        )
    });
    Ok(json!({
        "preskumanych": preskumanych,
        "videa": videa.into_iter().map(|x| x.1).collect::<Vec<_>>(),
        "jazyky": pocty.into_iter().map(|(kod, nazov, pocet, original)| json!({
            "kod": kod, "nazov": nazov, "pocet": pocet, "original": original,
        })).collect::<Vec<_>>(),
    }))
}

pub async fn nacitaj(v: &Arc<Vnutro>, url: &str) -> Vysledok<Value> {
    let url = url.trim();
    if !je_youtube(url) {
        return Err(Chyba::Ine(
            "Vlož odkaz na video z YouTube, napríklad https://www.youtube.com/watch?v=…".into(),
        ));
    }
    let exe = v.nastroje.ytdlp().ok_or_else(|| {
        Chyba::Ine(
            "Jazyky videa zistí pomocník yt-dlp – v Nastaveniach klikni na „Doinštalovať yt-dlp“."
                .into(),
        )
    })?;
    let info = ytdlp::info(&exe, url, &spolocne(v), &CancellationToken::new()).await?;
    if info.get("formats").is_none() {
        return Err(Chyba::Ine(
            "Zadaj odkaz na jedno konkrétne video (nie na playlist alebo kanál).".into(),
        ));
    }
    let st = stopy(&info);
    let (vybrane, _) = vyber(&st, &v.nastavenia.lock().unwrap().jazyky());
    let (_, volba) = nazov_videa(v, url, &info, &st, None).await;
    let orig = st.iter().find(|s| s.original);
    let autor = [s(&info, "uploader"), s(&info, "channel")]
        .into_iter()
        .find(|x| !x.is_empty())
        .unwrap_or("")
        .to_string();
    let nahlad = Some(super::zdroje::nahlad_youtube(url))
        .filter(|x| !x.is_empty())
        .unwrap_or_else(|| s(&info, "thumbnail").to_string());
    let out = json!({
        "nazov": volba.nazov,
        "povodny_nazov": s(&info, "title"),
        "jazyk_nazvu": volba.jazyk,
        "autor": autor,
        "dlzka": info.get("duration"),
        "nahlad": nahlad,
        "original": orig.map(|o| o.nazov.clone()).unwrap_or_default(),
        "stopy": st.iter().map(|t| json!({"kod": t.kod, "nazov": t.nazov, "original": t.original,
            "aac": t.aac.is_some(), "kbps": n(&t.najlepsi, "abr").round() as i64})).collect::<Vec<_>>(),
        "vybrane": vybrane.iter().filter(|t| !t.original).map(|t| t.kod.clone()).collect::<Vec<_>>(),
        "titulky": titulky::jazyky_autora(&info),
        "jazyk_originalu": titulky::jazyk_originalu(&info, orig.map(|o| o.kod.as_str())),
        "auto_titulky": info.get("automatic_captions").and_then(Value::as_object).is_some_and(|m| !m.is_empty()),
    });
    *v.jazyky.nacitane.lock().unwrap() = Some((info, st, volba, Instant::now()));
    Ok(out)
}

/// Voľby z okna.
struct Uloha {
    info: Value,
    /// názov výsledku (podľa poradia jazykov názvov) a jazyk názvu („“ = pôvodný)
    titul: Volba,
    /// číslo pred menom súboru (poradie zverejnenia v kanáli, napr. „01_“)
    predpona: String,
    stopy: Vec<Stopa>,
    original: Option<Stopa>,
    rezim: String,
    existujuce: Option<PathBuf>,
    pridat_original: bool,
    samostatne: bool,
    vyska: Option<u32>,
    /// zvuk pre všetky jazyky: "oboje" (AAC + Opus), "aac", "opus"
    zvuk: String,
    /// voľba pri jednotlivých jazykoch (prebije `zvuk`)
    zvuky: std::collections::HashMap<String, String>,
    mp4: bool,
    priecinok: PathBuf,
    /// kedy sa načítali údaje o videu (preklad titulkov sa pýta najskôr minútu potom)
    nacitane: Instant,
    /// titulky: "vypnute", "jazyky" (k jazykom zvuku) alebo "vybrane" (CZ, SK, EN a originál)
    titulky: String,
    /// aj automatické titulky YouTube (rozpoznané a preložené), keď autor nedal vlastné
    titulky_auto: bool,
    /// režim „vybrane“: jazyky (len cs, sk, en) a či aj originál
    titulky_jazyky: Vec<String>,
    titulky_original: bool,
    /// titulky aj ako .srt vedľa videa
    titulky_srt: bool,
    /// zdroj titulkov aj strojový preklad IRIS (offline)
    titulky_iris: bool,
    /// položka frontu: preklad IRIS sa odloží do radu prekladov (karta prekladá hneď)
    polozka: Option<String>,
    /// kanál/playlist: podpriečinok v priečinku sťahovania (prázdny = jednotlivé video)
    kanal: String,
}

fn rezim_titulkov(t: &str) -> String {
    match t {
        "jazyky" | "vybrane" => t.to_string(),
        _ => "vypnute".into(),
    }
}

pub fn stiahni(v: &Arc<Vnutro>, volby: &Map<String, Value>) -> Vysledok<()> {
    if v.jazyky.stav.lock().unwrap().busy {
        return Err(Chyba::Ine("Sťahovanie jazykov už beží.".into()));
    }
    let (info, vsetky, titul, nacitane) = v
        .jazyky
        .nacitane
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| Chyba::Ine("Najprv načítaj jazyky videa.".into()))?;
    let t = |k: &str| {
        volby
            .get(k)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let b = |k: &str| volby.get(k).and_then(Value::as_bool).unwrap_or(false);
    let poradie: Vec<String> = volby
        .get("poradie")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str().map(str::to_string))
        .collect();
    let stopy: Vec<Stopa> = poradie
        .iter()
        .filter_map(|k| vsetky.iter().find(|s| s.kod == *k).cloned())
        .collect();
    let rezim = Some(t("rezim"))
        .filter(|r| matches!(r.as_str(), "video" | "existing" | "audio"))
        .unwrap_or_else(|| "video".into());
    if stopy.is_empty() && !b("original") {
        return Err(Chyba::Ine("Vyber aspoň jeden jazyk.".into()));
    }
    let existujuce = Some(PathBuf::from(t("subor").trim()))
        .filter(|p| rezim == "existing" && !p.as_os_str().is_empty());
    if rezim == "existing" && !existujuce.as_ref().is_some_and(|p| p.is_file()) {
        return Err(Chyba::Ine("Vyber svoje stiahnuté video.".into()));
    }
    let kvalita = Some(t("kvalita"))
        .filter(|k| !k.is_empty())
        .unwrap_or_else(|| "Najlepšia".into());
    let zvuk = Some(t("zvuk"))
        .filter(|z| matches!(z.as_str(), "oboje" | "aac" | "opus"))
        .unwrap_or_else(|| "oboje".into());
    let mp4 = t("kontajner") == "mp4";
    // staršie okno voľbu neposiela – predvolene áno
    let titulky_iris = volby
        .get("titulky_iris")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let titulky_jazyky = titulky::ocisti(
        &volby
            .get("titulky_jazyky")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect::<Vec<_>>(),
    );
    {
        let mut n = v.nastavenia.lock().unwrap();
        let jazyky: Vec<String> = stopy
            .iter()
            .filter(|s| !s.kod.is_empty() && !s.original)
            .map(|s| s.kod.clone())
            .collect();
        if !jazyky.is_empty() {
            n.nastav("langs", json!(jazyky));
        }
        let mut z = Map::new();
        z.insert("mode".into(), json!(rezim));
        z.insert("include_original".into(), json!(b("original")));
        z.insert("keep_separate".into(), json!(b("samostatne")));
        z.insert("max_height".into(), json!(kvalita));
        z.insert("audio_mode".into(), json!(zvuk));
        z.insert("kontajner".into(), json!(if mp4 { "mp4" } else { "mkv" }));
        z.insert("titulky".into(), json!(rezim_titulkov(&t("titulky"))));
        z.insert("titulky_auto".into(), json!(b("titulky_auto")));
        z.insert("titulky_jazyky".into(), json!(titulky_jazyky));
        z.insert("titulky_original".into(), json!(b("titulky_original")));
        z.insert("titulky_srt".into(), json!(b("titulky_srt")));
        z.insert("titulky_iris".into(), json!(titulky_iris));
        n.zmen(&z);
    }
    let uloha = Uloha {
        original: vsetky.iter().find(|s| s.original).cloned(),
        info,
        titul,
        predpona: String::new(),
        stopy,
        rezim,
        existujuce,
        pridat_original: b("original"),
        samostatne: b("samostatne"),
        vyska: kvalita.strip_suffix('p').and_then(|x| x.parse().ok()),
        zvuk,
        zvuky: volby
            .get("zvuky")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(k, x)| {
                Some((
                    k.clone(),
                    x.as_str()
                        .filter(|z| matches!(*z, "oboje" | "aac" | "opus"))?
                        .to_string(),
                ))
            })
            .collect(),
        mp4,
        priecinok: PathBuf::from(v.nastavenia.lock().unwrap().text("outdir")),
        nacitane,
        titulky: rezim_titulkov(&t("titulky")),
        titulky_auto: b("titulky_auto"),
        titulky_jazyky,
        titulky_original: b("titulky_original"),
        titulky_srt: b("titulky_srt"),
        titulky_iris,
        polozka: None,
        kanal: String::new(),
    };
    let z = CancellationToken::new();
    *v.jazyky.zrusenie.lock().unwrap() = z.clone();
    v.jazyky.uprav(|s| {
        *s = StavJazykov {
            busy: true,
            text: "Pripravujem…".into(),
            rev: s.rev + 1,
            ..Default::default()
        };
    });
    let v2 = v.clone();
    v.rt_spawn(async move {
        let rep: Arc<dyn Hlasenie> = Arc::new(DoKarty(Arc::downgrade(&v2)));
        let r = prace(&v2, uloha, &z, rep).await;
        v2.jazyky.uprav(|s| {
            s.busy = false;
            match &r {
                Ok(p) => {
                    s.frac = 1.0;
                    s.text = "Hotovo".into();
                    s.file = p.to_string_lossy().into_owned();
                    s.log.push(format!("✔ Uložené: {}", p.display()));
                }
                Err(_) if z.is_cancelled() => s.text = "Zrušené".into(),
                Err(e) => {
                    s.text = "Chyba".into();
                    s.error = e.to_string().lines().next().unwrap_or("").to_string();
                }
            }
            s.rev += 1;
        });
    });
    Ok(())
}

/// Video z frontu s jazykovými stopami: zistí jazyky tohto videa, vyberie želané (čo má)
/// a spojí ich ako karta Jazykové stopy. `Nepodporovane` = video nemá samostatné zvukové stopy.
pub async fn z_frontu(
    v: &Arc<Vnutro>,
    p: &super::fronta::Polozka,
    o: &super::fronta::VolbyJazykov,
    z: &CancellationToken,
) -> Vysledok<PathBuf> {
    let exe = v.nastroje.ytdlp().ok_or_else(|| {
        Chyba::Ine(
            "Jazyky videa zistí pomocník yt-dlp – v Nastaveniach klikni na „Doinštalovať yt-dlp“."
                .into(),
        )
    })?;
    let info = ytdlp::info(&exe, &p.url, &spolocne(v), z).await?;
    let nacitane = Instant::now();
    let vsetky = stopy(&info);
    let (nazvy, volba) = nazov_videa(v, &p.url, &info, &vsetky, p.nazvy.clone()).await;
    let titul = volba.nazov.clone();
    let meta = ytdlp::meta_z(&info);
    v.fronta.lock().unwrap().uprav(&p.id, |x| {
        x.nazov = titul.clone();
        x.nazvy = Some(nazvy.clone());
        if x.nahlad.is_empty() {
            x.nahlad = meta.nahlad.clone();
        }
        x.dlzka = meta.dlzka.or(x.dlzka);
        x.autor = meta.autor.clone();
        x.titulky_chybaju.clear();
        x.titulky_dovod.clear();
    });
    if vsetky.is_empty() {
        return Err(Chyba::Nepodporovane(
            "video nemá samostatné zvukové stopy".into(),
        ));
    }
    let r: Arc<dyn Hlasenie> = Arc::new(DoPolozky {
        v: Arc::downgrade(v),
        id: p.id.clone(),
        nazov: titul.clone(),
    });
    let (mut vybrane, chyba) = vyber(&vsetky, &o.poradie);
    let original = vsetky.iter().find(|s| s.original).cloned();
    if vybrane.is_empty() {
        let kody = o
            .poradie
            .iter()
            .map(|k| k.to_uppercase())
            .collect::<Vec<_>>()
            .join(", ");
        if o.bez_jazykov == "preskocit" {
            return Err(Chyba::Ine(format!(
                "Video nemá žiadny z vybraných jazykov ({kody}) – preskočené."
            )));
        }
        let povodny = original
            .clone()
            .or_else(|| vsetky.first().cloned())
            .expect("aspoň jedna stopa");
        r.zapis(format!(
            "nemá {kody} – sťahujem s pôvodným zvukom ({})",
            povodny.nazov
        ));
        vybrane.push(povodny);
    } else if !chyba.is_empty() {
        r.zapis(format!(
            "chýba {}",
            chyba
                .iter()
                .map(|k| k.to_uppercase())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let uloha = Uloha {
        info,
        titul: volba,
        predpona: p.predpona.clone(),
        stopy: vybrane,
        original,
        rezim: if o.rezim == "audio" {
            "audio".into()
        } else {
            "video".into()
        },
        existujuce: None,
        pridat_original: o.original,
        samostatne: false,
        vyska: o.kvalita.strip_suffix('p').and_then(|x| x.parse().ok()),
        zvuk: if matches!(o.zvuk.as_str(), "oboje" | "aac" | "opus") {
            o.zvuk.clone()
        } else {
            "oboje".into()
        },
        zvuky: o
            .zvuky
            .iter()
            .filter(|(_, z)| matches!(z.as_str(), "oboje" | "aac" | "opus"))
            .map(|(k, z)| (k.clone(), z.clone()))
            .collect(),
        mp4: o.kontajner == "mp4",
        priecinok: PathBuf::from(&p.priecinok),
        nacitane,
        titulky: rezim_titulkov(&o.titulky),
        titulky_auto: o.titulky_auto,
        titulky_jazyky: titulky::ocisti(&o.titulky_jazyky),
        titulky_original: o.titulky_original,
        titulky_srt: o.titulky_srt,
        titulky_iris: o.titulky_iris,
        polozka: Some(p.id.clone()),
        kanal: kanal_polozky(v, p),
    };
    prace(v, uloha, z, r).await
}

/// Kanál alebo playlist položky: podpriečinok v priečinku sťahovania (prázdny = jednotlivé video).
fn kanal_polozky(v: &Vnutro, p: &super::fronta::Polozka) -> String {
    let vystup = PathBuf::from(v.priecinok_vystupu());
    Path::new(&p.priecinok)
        .strip_prefix(&vystup)
        .ok()
        .filter(|r| !r.as_os_str().is_empty())
        .map(|r| r.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Krátky popis volieb pre okno (napr. „CZ, SK, EN · AAC + Opus · MKV“).
pub fn popis_volieb(o: &super::fronta::VolbyJazykov) -> String {
    let kody = o
        .poradie
        .iter()
        .map(|k| k.to_uppercase())
        .collect::<Vec<_>>()
        .join(", ");
    let zvuk = match o.zvuk.as_str() {
        "aac" => "AAC",
        "opus" => "Opus",
        _ => "AAC + Opus",
    };
    let mp4 = o.kontajner == "mp4";
    let mut t = format!(
        "{kody}{} · {} · {}",
        if o.original { " + originál" } else { "" },
        if mp4 { "AAC" } else { zvuk },
        if mp4 {
            "MP4"
        } else if o.rezim == "audio" {
            "MKA"
        } else {
            "MKV"
        }
    );
    if !o.zvuky.is_empty() && !mp4 {
        t.push_str(" · rôzny zvuk pri jazykoch");
    }
    if o.titulky == "vybrane" {
        let mut k: Vec<String> = titulky::ocisti(&o.titulky_jazyky)
            .iter()
            .map(|x| x.to_uppercase())
            .collect();
        if o.titulky_original {
            k.push("originál".into());
        }
        if !k.is_empty() {
            t.push_str(&format!(" · titulky {}", k.join(", ")));
        }
    } else if o.titulky == "jazyky" {
        t.push_str(if o.titulky_auto {
            " · titulky (aj automatické)"
        } else {
            " · titulky"
        });
    }
    t
}

/// Priečinky dávok, ktorých koniec už bol oznámený (dve súbežne skončené položky – jedno oznámenie).
static OZNAMENE: std::sync::LazyLock<Mutex<std::collections::HashMap<String, Instant>>> =
    std::sync::LazyLock::new(Default::default);

/// Po skončení položky s jazykmi: keď v jej priečinku nič s jazykmi nečaká ani sa nesťahuje,
/// pošle jedno oznámenie za celú dávku (kanál, playlist, viac videí) – nie pri každom videu.
pub fn po_polozke(v: &Vnutro, p: &super::fronta::Polozka) {
    use super::fronta::Stav;
    if p.jazyky.is_none() {
        return;
    }
    let davka: Vec<super::fronta::Polozka> = {
        let f = v.fronta.lock().unwrap();
        let davka: Vec<_> = f
            .polozky
            .iter()
            .filter(|x| x.jazyky.is_some() && x.priecinok == p.priecinok)
            .cloned()
            .collect();
        if davka
            .iter()
            .any(|x| matches!(x.stav, Stav::Caka | Stav::Stahuje | Stav::Pauza))
        {
            return;
        }
        davka
    };
    if davka.len() < 2 {
        return;
    }
    {
        let mut o = OZNAMENE.lock().unwrap();
        o.retain(|_, kedy| kedy.elapsed() < std::time::Duration::from_secs(30));
        if o.insert(p.priecinok.clone(), Instant::now()).is_some() {
            return;
        }
    }
    let hotove: Vec<_> = davka.iter().filter(|x| x.stav == Stav::Hotovo).collect();
    let zlyhali = davka.len() - hotove.len();
    let kanal = Some(p.autor.trim())
        .filter(|a| !a.is_empty())
        .map(str::to_string)
        .or_else(|| {
            Path::new(&p.priecinok)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "Jazykové stopy".into());
    let videi = |n: usize| match n {
        1 => format!("{n} video"),
        2..=4 => format!("{n} videá"),
        _ => format!("{n} videí"),
    };
    let mut t = if zlyhali == 0 {
        format!(
            "{kanal}: všetko stiahnuté a spojené – {}",
            videi(hotove.len())
        )
    } else {
        format!(
            "{kanal}: hotovo {} z {}, nepodarilo sa {}",
            hotove.len(),
            davka.len(),
            zlyhali
        )
    };
    let s_titulkami = hotove
        .iter()
        .filter(|x| {
            x.jazyky
                .as_ref()
                .is_some_and(|j| j.titulky != "vypnute" && !j.titulky.is_empty())
        })
        .count();
    // videá, ktoré čakajú na preklad IRIS (titulky ešte nie sú úplné)
    let prekladaju = hotove.iter().filter(|x| x.chranena()).count();
    if s_titulkami > 0 && prekladaju > 0 {
        let chybaju = hotove
            .iter()
            .filter(|x| !x.titulky_chybaju.is_empty() && !x.chranena())
            .count();
        let uplne = s_titulkami.saturating_sub(chybaju + prekladaju);
        t.push_str(&format!(
            ", titulky úplné pri {uplne}, preklad titulkov IRIS čaká pri {prekladaju}"
        ));
        if chybaju > 0 {
            t.push_str(&format!(", chýbajú pri {chybaju}"));
        }
    } else if s_titulkami > 0 {
        let chybaju = hotove
            .iter()
            .filter(|x| !x.titulky_chybaju.is_empty())
            .count();
        t.push_str(&if chybaju == 0 {
            ", titulky úplné".to_string()
        } else {
            format!(
                ", titulky úplné pri {}, chýbajú pri {chybaju}",
                s_titulkami - chybaju
            )
        });
    }
    v.zapis(format!("🏁 {t}"));
    v.prostredie
        .oznam_so_strankou("Kometa – jazykové stopy", &t, "jazyky");
}

/// Priebeh celej úlohy: kroky (sťahovania + spojenie) a podiel v aktuálnom kroku.
struct Priebeh {
    krokov: f64,
    krok: f64,
    text: String,
}

fn hlasic(r: &Arc<dyn Hlasenie>, p: &Arc<Mutex<Priebeh>>) -> Hlasic {
    let (r, p) = (r.clone(), p.clone());
    Arc::new(move |u| {
        if let Udalost::Priebeh {
            stiahnute,
            celkom,
            rychlost,
            ..
        } = u
        {
            let (frac, text) = {
                let p = p.lock().unwrap();
                let cast = celkom
                    .map(|c| stiahnute as f64 / c.max(1) as f64)
                    .unwrap_or(0.0)
                    .min(1.0);
                (((p.krok + cast) / p.krokov).min(1.0), p.text.clone())
            };
            r.priebeh(frac, &text, rychlost);
        }
    })
}

fn krok(r: &Arc<dyn Hlasenie>, p: &Arc<Mutex<Priebeh>>, text: String) {
    let frac = {
        let mut p = p.lock().unwrap();
        p.text = text.clone();
        p.krok / p.krokov
    };
    r.priebeh(frac, &text, 0.0);
}

fn dalsi(p: &Arc<Mutex<Priebeh>>) {
    p.lock().unwrap().krok += 1.0;
}

async fn stiahni_format(
    v: &Vnutro,
    f: &FormatNa,
    ciel: &Path,
    z: &CancellationToken,
    h: &Hlasic,
) -> Vysledok<PathBuf> {
    let n = Nastavenia {
        referer: None,
        hlavicky: f.hlavicky.clone(),
        spojenia: v
            .nastavenia
            .lock()
            .unwrap()
            .cislo("connections", 4)
            .clamp(1, 16) as usize,
        max_vyska: None,
        presna_vyska: false,
        jazyky: vec![],
        cookies: vec![],
    };
    let k = klient::klient(&n)?;
    if f.hls {
        let plan = stream::naplanuj(&k, &f.url, &n).await?;
        let c = ciel.with_extension("mp4");
        return stream::stiahni(&k, &plan, &c, &f.id, n.spojenia, z, h).await;
    }
    let c = ciel.with_extension(if f.pripona.is_empty() {
        "bin"
    } else {
        &f.pripona
    });
    let m = Moznosti {
        spojenia: n.spojenia,
        ocakavana_velkost: f.velkost,
        zrusenie: z.clone(),
        hlasic: h.clone(),
    };
    http::stiahni(&k, http::pevna_url(f.url.clone()), &c, &m).await
}

/// Formát z údajov yt-dlp → čo stiahne jadro.
fn na(f: &Value, druh: &'static str) -> Vysledok<FormatNa> {
    ytdlp::format_na(f, druh).ok_or_else(|| {
        Chyba::Nepodporovane(format!(
            "formát {} sa nedá stiahnuť priamo",
            s(f, "format_id")
        ))
    })
}

/// Získa titulky podľa voľby (vrstva titulkov). Čo chýba, zapíše s dôvodom do záznamu aj
/// k položke – video sa uloží aj bez nich.
async fn stiahni_titulky(
    u: &Uloha,
    jazyky: &[(Stopa, Vec<(PathBuf, &'static str)>)],
    tmp: &Path,
    z: &CancellationToken,
    r: &Arc<dyn Hlasenie>,
    iris: Result<Arc<dyn Prekladac>, String>,
    priebeh: ziskaj::Priebeh,
) -> Vysledok<ziskaj::Ziskane> {
    let zvuky: Vec<(String, bool)> = jazyky
        .iter()
        .map(|(t, _)| (t.kod.clone(), t.original))
        .collect();
    let ziadost = Ziadost {
        info: &u.info,
        nacitane: u.nacitane,
        ciele: if u.titulky == "vybrane" {
            Ciele::Vybrane {
                jazyky: &u.titulky_jazyky,
                s_originalom: u.titulky_original,
            }
        } else {
            Ciele::KZvuku(&zvuky)
        },
        zvuk_originalu: u.original.as_ref().map(|o| o.kod.as_str()),
        auto: u.titulky_auto,
        uz_ma: &[],
        prekladac: iris.as_ref().ok().cloned(),
        odlozit_iris: u.polozka.is_some(),
        sposob: "jazykove_stopy",
        priebeh: Some(priebeh),
    };
    let vysledok = ziskaj::ziskaj(&ziadost, tmp, z).await?;
    evidencia::zapis_ziskane(&vysledok);
    if !vysledok.stopy.is_empty() {
        r.zapis(format!(
            "💬 Titulky: {}",
            vysledok
                .stopy
                .iter()
                .map(|t| format!("{}{}", t.kod.to_uppercase(), t.povod.popis(t.original)))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if let Some(o) = &vysledok.odlozene {
        r.zapis(format!(
            "💬 Titulky {}: strojový preklad IRIS z {} – video čaká na preklad v „{}“",
            o.ciele
                .iter()
                .map(|c| c.to_uppercase())
                .collect::<Vec<_>>()
                .join(", "),
            o.z.to_uppercase(),
            preklady::PREKLADA_SA
        ));
    }
    let dovod = vysledok.dovod();
    r.titulky_chybaju(&vysledok.kody(), &dovod);
    if !vysledok.chybaju.is_empty() {
        r.zapis(format!("ℹ Bez titulkov {dovod} (video sa uloží bez nich)"));
        // IRIS by pomohol, len chýba model
        if let Err(d) = &iris {
            let kody: Vec<String> = vysledok
                .chybaju
                .iter()
                .filter(|(k, _)| IrisPrekladac::prekladany_jazyk(k))
                .map(|(k, _)| k.to_uppercase())
                .collect();
            if d == iris::CHYBA_MODEL && !kody.is_empty() {
                r.zapis(format!(
                    "ℹ Strojový preklad IRIS ({}): {d}",
                    kody.join(", ")
                ));
            }
        }
    }
    Ok(vysledok)
}

/// Prekladač IRIS pre úlohu (zapnutý v nastaveniach aj pri sťahovaní, modely nainštalované),
/// inak dôvod.
async fn prekladac_ulohy(
    v: &Vnutro,
    u: &Uloha,
    jazyky: &[(Stopa, Vec<(PathBuf, &'static str)>)],
) -> Result<Arc<dyn Prekladac>, String> {
    if !u.titulky_iris {
        return Err(String::new());
    }
    let ciele: Vec<String> = if u.titulky == "vybrane" {
        u.titulky_jazyky.clone()
    } else {
        jazyky.iter().map(|(t, _)| t.kod.clone()).collect()
    };
    let orig = titulky::jazyk_originalu(&u.info, u.original.as_ref().map(|o| o.kod.as_str()));
    let volby = iris::volby(&v.nastavenia.lock().unwrap());
    tokio::task::spawn_blocking(move || {
        IrisPrekladac::z_volieb(volby, orig.as_deref(), &ciele)
            .map(|p| Arc::new(p) as Arc<dyn Prekladac>)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()))
}

/// Video čaká na preklad: titulky vedľa neho ako .srt (aj titulky originálu – podklad), obrázok
/// a lístok úlohy (vedľa videa aj v rade). Vráti lístok.
#[allow(clippy::too_many_arguments)]
async fn zaloz_listok(
    u: &Uloha,
    video: &Path,
    titul: &str,
    titulky: &[ziskaj::Stopa],
    odl: &Odlozene,
    doplnky: &crate::media::Doplnky,
    koren: &Path,
    cast: &str,
) -> Vysledok<Listok> {
    let dir = video.parent().unwrap_or(Path::new("."));
    let kmen = video
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let meno = |p: &Path| {
        p.file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let mut stopy = vec![];
    for t in titulky {
        let c = vloz::jedinecna(dir.join(format!("{kmen}.{}.srt", zakladny(&t.kod))));
        tokio::fs::copy(&t.cesta, &c).await?;
        stopy.push(StopaListka::z_povodu(
            &t.kod,
            &meno(&c),
            t.povod,
            t.original,
            true,
        ));
        if let (Some(s), Some(z)) = (stopy.last_mut(), &t.znacka) {
            s.znacka = z.clone();
        }
    }
    let zdroj = match stopy
        .iter()
        .find(|t| t.original && zakladny(&t.kod) == odl.z)
    {
        Some(t) => t.subor.clone(),
        None => {
            // titulky originálu sa nevkladajú (Originál nie je zvolený) – len podklad prekladu
            let c = vloz::jedinecna(dir.join(format!("{kmen}.{}.srt", odl.z)));
            tokio::fs::write(&c, crate::media::srt::na_srt(&odl.zdroj)).await?;
            stopy.push(StopaListka::z_povodu(
                odl.z,
                &meno(&c),
                odl.povod,
                true,
                false,
            ));
            meno(&c)
        }
    };
    let mut obal = String::new();
    if let Some(o) = &doplnky.obal {
        let c = vloz::jedinecna(dir.join(format!("{kmen}.obal.{}", o.pripona())));
        if tokio::fs::write(&c, &o.data).await.is_ok() {
            obal = meno(&c);
        }
    }
    let (velkost, zmenene_ms) =
        preklady::odtlacok(video).ok_or_else(|| Chyba::Ine("video na preklad zmizlo".into()))?;
    let l = Listok {
        verzia: 1,
        id: super::fronta::nove_id(),
        polozka: u.polozka.clone().unwrap_or_default(),
        nazov: titul.to_string(),
        video: video.to_string_lossy().into_owned(),
        velkost,
        zmenene_ms,
        z: odl.z.to_string(),
        ciele: odl.ciele.clone(),
        zdroj,
        titulky: stopy,
        aj_srt: u.titulky_srt,
        orig: u.original.as_ref().map(|o| zakladny(&o.kod)),
        doplnky: Some(DoplnkyListka::z_doplnkov(doplnky, &obal)),
        koren: koren.to_string_lossy().into_owned(),
        cast: cast.to_string(),
        skupina: String::new(),
        len_titulky: false,
        vlozene: false,
        vymena: None,
        stav: "caka".into(),
        dovod: String::new(),
        vytvorene: super::fronta::teraz(),
    };
    preklady::uloz_listok(&l)?;
    Ok(l)
}

/// Voľný názov, ktorý si hneď zaberie (prázdny súbor) – dve súbežné úlohy si nevyberú ten istý.
fn rezervuj(p: PathBuf) -> PathBuf {
    let kmen = p
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let pr = p
        .extension()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    for i in 1..10_000 {
        let c = if i == 1 {
            p.clone()
        } else {
            p.with_file_name(format!("{kmen} ({i}).{pr}"))
        };
        if std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&c)
            .is_ok()
        {
            return c;
        }
        if !c.exists() {
            return c; // priečinok sa nedá zapísať – chybu ohlási až zápis
        }
    }
    p
}

use vloz::jedinecna;

async fn na_aac(v: &Vnutro, zdroj: &Path, ciel: &Path) -> Option<PathBuf> {
    let ff = v.nastroje.ffmpeg()?;
    let mut c = tokio::process::Command::new(ff);
    c.args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(zdroj)
        .args(["-vn", "-map", "0:a:0", "-c:a", "aac", "-b:a", "192k"])
        .arg(ciel);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000);
    let o = c.output().await.ok()?;
    (o.status.success() && ciel.exists()).then(|| ciel.to_path_buf())
}

async fn prace(
    v: &Arc<Vnutro>,
    u: Uloha,
    z: &CancellationToken,
    r: Arc<dyn Hlasenie>,
) -> Vysledok<PathBuf> {
    tokio::fs::create_dir_all(&u.priecinok).await?;
    let titul = Some(u.titul.nazov.clone())
        .filter(|t| !t.trim().is_empty())
        .or_else(|| {
            [s(&u.info, "title"), s(&u.info, "id")]
                .into_iter()
                .find(|x| !x.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| "video".into());
    let povodny = s(&u.info, "title").trim().to_string();
    if !u.titul.jazyk.is_empty() && povodny != titul {
        r.zapis(format!(
            "🏷 Názov ({}): {titul} – pôvodný: {povodny}",
            nazvy_yt::popis_jazyka(&u.titul.jazyk)
        ));
    }
    let mut stopy = u.stopy.clone();
    // originál (napr. angličtina) až na koniec – prvé sú jazyky v poradí, ako si ich vybral
    if let (true, Some(o)) = (u.pridat_original, &u.original) {
        if !stopy.iter().any(|t| t.kod == o.kod) {
            stopy.push(o.clone());
        }
    }
    let rezim_stopy = |t: &Stopa| -> &str {
        if u.mp4 {
            "aac" // MP4 = najširšia podpora: H.264 a AAC
        } else {
            u.zvuky.get(&t.kod).map(String::as_str).unwrap_or(&u.zvuk)
        }
    };
    let vystupov: usize = stopy
        .iter()
        .map(|t| if rezim_stopy(t) == "oboje" { 2 } else { 1 })
        .sum();
    let krokov = vystupov as f64
        + if u.rezim == "video" { 1.0 } else { 0.0 }
        + if u.titulky != "vypnute" { 1.0 } else { 0.0 }
        + 1.0;
    let p = Arc::new(Mutex::new(Priebeh {
        krokov,
        krok: 0.0,
        text: String::new(),
    }));
    let h = hlasic(&r, &p);
    let tmp = u
        .priecinok
        .join(format!(".kometa_jazyky_{}", super::server::novy_kluc()));
    tokio::fs::create_dir_all(&tmp).await?;
    let vysledok = async {
        let mut video = None;
        if u.rezim == "video" {
            let f = obraz(&u.info, u.vyska, u.mp4)
                .ok_or_else(|| Chyba::Ine("Video nemá samostatný obraz na stiahnutie.".into()))?;
            let popis = format!(
                "⬇ Video{}{}",
                u.vyska
                    .map(|x| format!(" (najviac {x}p)"))
                    .unwrap_or_else(|| " (najlepšia kvalita)".into()),
                if u.mp4 && s(&f, "vcodec").starts_with("avc1") {
                    " – H.264 pre MP4"
                } else {
                    ""
                }
            );
            r.zapis(popis);
            krok(&r, &p, "Sťahujem video…".into());
            video = Some(stiahni_format(v, &na(&f, "video")?, &tmp.join("video"), z, &h).await?);
            dalsi(&p);
        }
        // každý jazyk: jeho súbory v poradí AAC, Opus (podľa voľby pri jazyku)
        let mut jazyky: Vec<(Stopa, Vec<(PathBuf, &'static str)>)> = vec![];
        for (i, t) in stopy.iter().enumerate() {
            if z.is_cancelled() {
                return Err(Chyba::Pauza);
            }
            let rezim = rezim_stopy(t);
            let (chcem_aac, chcem_opus) = (rezim != "opus", rezim != "aac");
            krok(
                &r,
                &p,
                format!("Sťahujem: {} ({}/{})…", t.nazov, i + 1, stopy.len()),
            );
            let popis_rezimu = match rezim {
                "aac" => "AAC",
                "opus" => "Opus",
                _ => "AAC + Opus",
            };
            r.zapis(format!(
                "⬇ {}  [{}] – {popis_rezimu}",
                t.nazov,
                if t.kod.is_empty() { "—" } else { &t.kod }
            ));
            let meno = |druh: &str| {
                tmp.join(format!(
                    "a{:02}_{}_{druh}",
                    i + 1,
                    bezpecny_nazov(if t.kod.is_empty() { "orig" } else { &t.kod }, 20)
                ))
            };
            let mut subory: Vec<(PathBuf, &'static str)> = vec![];
            let mut opus_cesta: Option<PathBuf> = None;
            if chcem_aac {
                match &t.aac {
                    Some(a) => subory.push((
                        stiahni_format(v, &na(a, "zvuk")?, &meno("aac"), z, &h).await?,
                        "aac",
                    )),
                    None => {
                        // YouTube ponúka len Opus → AAC prevodom (Opus ostane, len ak ho chceš)
                        let zdroj = t.opus.clone().unwrap_or_else(|| t.najlepsi.clone());
                        let o =
                            stiahni_format(v, &na(&zdroj, "zvuk")?, &meno("opus"), z, &h).await?;
                        match na_aac(v, &o, &meno("aac").with_extension("m4a")).await {
                            Some(a) => {
                                r.zapis(format!(
                                    "↻ {} prevedené do AAC (zdroj ho neponúka)",
                                    t.nazov
                                ));
                                subory.push((a, "aac"));
                            }
                            None => {
                                r.zapis(format!(
                                    "ℹ {}: zdroj nemá AAC a bez FFmpeg ostane Opus",
                                    t.nazov
                                ));
                                if !chcem_opus {
                                    subory.push((o.clone(), "opus"));
                                }
                            }
                        }
                        opus_cesta = Some(o);
                    }
                }
                dalsi(&p);
            }
            if chcem_opus {
                match &t.opus {
                    Some(o) => {
                        let cesta = match opus_cesta.take() {
                            Some(c) => c,
                            None => {
                                stiahni_format(v, &na(o, "zvuk")?, &meno("opus"), z, &h).await?
                            }
                        };
                        subory.push((cesta, "opus"));
                    }
                    None if !chcem_aac => {
                        r.zapis(format!("ℹ {}: zdroj nemá Opus – použijem AAC", t.nazov));
                        let a = t.aac.clone().unwrap_or_else(|| t.najlepsi.clone());
                        subory.push((
                            stiahni_format(v, &na(&a, "zvuk")?, &meno("aac"), z, &h).await?,
                            "aac",
                        ));
                    }
                    None => r.zapis(format!("ℹ {}: zdroj nemá Opus – ostane len AAC", t.nazov)),
                }
                dalsi(&p);
            }
            if subory.is_empty() {
                // zdroj nemá ani AAC, ani Opus (iný kodek) – stopa ostane, ako je
                if let Some(c) = opus_cesta {
                    subory.push((c, "opus"));
                }
            }
            jazyky.push((t.clone(), subory));
        }
        if z.is_cancelled() {
            return Err(Chyba::Pauza);
        }
        // titulky (len CZ, SK, EN a originál): k jazykom zvuku alebo vybrané jazyky
        let mut titulky: Vec<ziskaj::Stopa> = vec![];
        let mut odlozene: Option<Odlozene> = None;
        if u.titulky != "vypnute" {
            krok(&r, &p, "Sťahujem titulky…".into());
            let iris = prekladac_ulohy(v, &u, &jazyky).await;
            let (r2, p2) = (r.clone(), p.clone());
            let priebeh: ziskaj::Priebeh = Arc::new(move |t: &str| {
                let frac = {
                    let p = p2.lock().unwrap();
                    p.krok / p.krokov
                };
                r2.priebeh(frac, t, 0.0);
            });
            let mut ziskane = stiahni_titulky(&u, &jazyky, &tmp, z, &r, iris, priebeh).await?;
            odlozene = ziskane.odlozene.take();
            titulky = ziskane.stopy;
            dalsi(&p);
        }
        // preklad IRIS: video do priečinka prekladov – čaká na preklad („2 Prekladá sa“) alebo
        // je už preložené („3 Preložené“, karta prekladá hneď); kanál do podpriečinka kanála,
        // jednotlivé video do priečinka s názvom videa
        let s_iris = titulky
            .iter()
            .any(|t| matches!(t.povod, titulky::Povod::PrekladIris { .. }));
        let preklady_koren = (odlozene.is_some() || s_iris).then(|| preklady::koren(v));
        let cast = if u.kanal.is_empty() {
            bezpecny_nazov(&titul, 140)
        } else {
            u.kanal.clone()
        };
        let cielovy = match &preklady_koren {
            Some(k) => {
                preklady::priprav(k)?;
                let d = k
                    .join(if odlozene.is_some() {
                        preklady::PREKLADA_SA
                    } else {
                        preklady::PRELOZENE
                    })
                    .join(&cast);
                tokio::fs::create_dir_all(&d).await?;
                d
            }
            None => u.priecinok.clone(),
        };
        krok(&r, &p, "Spájam stopy do jedného súboru…".into());
        r.zapis("⇒ Spájam stopy…".into());
        let kody: Vec<String> = jazyky
            .iter()
            .map(|(t, _)| {
                if t.kod.is_empty() {
                    "orig".into()
                } else {
                    t.kod.clone()
                }
            })
            .collect();
        let znacka = if kody.len() <= 8 {
            kody.join("+")
        } else {
            format!("{} jazykov", kody.len())
        };
        let pripona = match (&u.rezim[..], u.mp4) {
            ("audio", true) => "m4a",
            ("audio", false) => "mka",
            (_, true) => "mp4",
            _ => "mkv",
        };
        let mut vstupy: Vec<Vstup> = vec![];
        let ciel = match (&u.rezim[..], &u.existujuce, &video) {
            ("existing", Some(e), _) => {
                vstupy.push(Vstup {
                    cesta: e.clone(),
                    druh: "video".into(),
                    jazyk: None,
                    nazov: None,
                    povodny: None,
                    predvolena: false,
                    prepis: vec![],
                    znacka: None,
                });
                let kmen = e
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                cielovy.join(format!(
                    "{} [{znacka}].{pripona}",
                    bezpecny_nazov(&kmen, 140)
                ))
            }
            (_, _, Some(vid)) => {
                vstupy.push(Vstup {
                    cesta: vid.clone(),
                    druh: "video".into(),
                    jazyk: None,
                    nazov: None,
                    povodny: None,
                    predvolena: false,
                    prepis: vec![],
                    znacka: None,
                });
                cielovy.join(format!(
                    "{}{} [{znacka}].{pripona}",
                    u.predpona,
                    bezpecny_nazov(&titul, 140)
                ))
            }
            _ => cielovy.join(format!(
                "{}{} [{znacka}].{pripona}",
                u.predpona,
                bezpecny_nazov(&titul, 140)
            )),
        };
        // poradie stôp: CZ (AAC), CZ (Opus), SK (AAC), SK (Opus)… – prvá je predvolená
        for (t, subory) in &jazyky {
            for (cesta, kodek) in subory {
                let kodek_v_nazve = match (subory.len() > 1, *kodek) {
                    (false, _) => "",
                    (true, "aac") => " – AAC",
                    (true, _) => " – Opus",
                };
                vstupy.push(Vstup {
                    cesta: cesta.clone(),
                    druh: "zvuk".into(),
                    jazyk: Some(t.kod.clone()).filter(|k| !k.is_empty()),
                    nazov: Some(format!(
                        "{}{}{kodek_v_nazve}",
                        t.nazov,
                        if t.original { " – originál" } else { "" }
                    )),
                    povodny: u.original.is_some().then_some(t.original),
                    predvolena: false,
                    prepis: vec![],
                    znacka: None,
                });
            }
        }
        if let ("existing", Some(e)) = (&u.rezim[..], &u.existujuce) {
            // pôvodný zvuk vlastného videa na koniec; pomenovať len stopu bez názvu
            let e2 = e.clone();
            let povodne = tokio::task::spawn_blocking(move || {
                crate::media::otvor(&e2).map(|c| c.stopy().to_vec())
            })
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default();
            let zvuky: Vec<_> = povodne
                .iter()
                .filter(|s| s.druh() == crate::media::Druh::Zvuk)
                .collect();
            let bez_nazvu = zvuky.len() == 1 && zvuky[0].nazov.is_none();
            vstupy.push(Vstup {
                cesta: e.clone(),
                druh: "zvuk".into(),
                jazyk: if bez_nazvu && zvuky[0].jazyk.is_none() {
                    u.original
                        .as_ref()
                        .map(|o| o.kod.clone())
                        .filter(|k| !k.is_empty())
                } else {
                    None
                },
                nazov: bez_nazvu.then(|| {
                    u.original
                        .as_ref()
                        .map(|o| format!("{} – originál", o.nazov))
                        .unwrap_or_else(|| "Pôvodný zvuk".into())
                }),
                povodny: u.original.is_some().then_some(true),
                predvolena: false,
                prepis: vec![],
                znacka: None,
            });
        }
        {
            // titulky ako samostatné stopy – v MKV aj v MP4 (tx3g) s jazykom a názvom; ktoré sa
            // zapnú, určí jedno pravidlo vo vrstve titulkov (podľa predvoleného – prvého – zvuku)
            let zvuk = jazyky
                .first()
                .map(|(t, _)| zakladny(&t.kod))
                .unwrap_or_default();
            let orig = u.original.as_ref().map(|o| zakladny(&o.kod));
            let zoznam: Vec<(String, bool)> = titulky
                .iter()
                .map(|t| (zakladny(&t.kod), t.original))
                .collect();
            let predvolena = vloz::predvolene_titulky(&zvuk, orig.as_deref(), &zoznam);
            // pri odloženom preklade sa titulky vložia všetky naraz po preklade (správne poradie
            // CZ, SK, EN, originál a predvolené titulky)
            if odlozene.is_none() {
                for (i, t) in titulky.iter().enumerate() {
                    vstupy.push(vloz::vstup(t, predvolena == Some(i)));
                }
            }
        }
        let volby = super::doplnky::Volby::z_nastaveni(&v.nastavenia.lock().unwrap());
        let mut doplnky = super::doplnky::z_info(&u.info, volby).await;
        doplnky.titul = titul.clone();
        if !povodny.is_empty() && povodny != titul {
            doplnky.povodny_titul = Some(povodny.clone());
        }
        let mut vlozene = vec![];
        if doplnky.ma_udaje() {
            vlozene.push("údaje o videu".to_string());
        }
        if !doplnky.kapitoly.is_empty() {
            vlozene.push(format!("kapitoly ({})", doplnky.kapitoly.len()));
        }
        if doplnky.obal.is_some() {
            vlozene.push("obrázok".into());
        }
        if !vlozene.is_empty() {
            r.zapis(format!("🏷 Do súboru: {}", vlozene.join(", ")));
        }
        let ciel = rezervuj(ciel);
        let out = match spajanie::spoj_s(&vstupy, &ciel, &doplnky).await {
            Ok(o) => o,
            Err(e) => {
                if std::fs::metadata(&ciel).is_ok_and(|m| m.len() == 0) {
                    let _ = std::fs::remove_file(&ciel); // zabraný názov uvoľniť
                }
                return Err(e);
            }
        };
        if let (Some(o), Some(k)) = (&odlozene, &preklady_koren) {
            let l = zaloz_listok(&u, &out, &titul, &titulky, o, &doplnky, k, &cast).await?;
            r.preklad_caka(&l.id, &l.ciele);
        }
        // „aj samostatne“ alebo „titulky aj ako .srt“: titulky aj vedľa súboru
        if (u.samostatne || u.titulky_srt) && odlozene.is_none() {
            for c in vloz::uloz_vedla(&out, &titulky, Existujuce::Vedla).await {
                r.zapis(format!(
                    "   ↳ {}",
                    c.file_name().unwrap_or_default().to_string_lossy()
                ));
            }
        }
        if u.samostatne {
            for (t, cesta, kodek) in jazyky
                .iter()
                .filter_map(|(t, s)| s.first().map(|(c, k)| (t, c, k)))
            {
                let p = if *kodek == "aac" { "m4a" } else { "mka" };
                let c = jedinecna(cielovy.join(format!(
                    "{}{} [{}].{p}",
                    u.predpona,
                    bezpecny_nazov(&titul, 140),
                    if t.kod.is_empty() { "orig" } else { &t.kod }
                )));
                let vstup = Vstup {
                    cesta: cesta.clone(),
                    druh: "zvuk".into(),
                    jazyk: Some(t.kod.clone()).filter(|k| !k.is_empty()),
                    nazov: Some(t.nazov.clone()),
                    povodny: u.original.is_some().then_some(t.original),
                    predvolena: false,
                    prepis: vec![],
                    znacka: None,
                };
                if let Ok(x) = spajanie::spoj_s(std::slice::from_ref(&vstup), &c, &doplnky).await {
                    r.zapis(format!(
                        "   ↳ {}",
                        x.file_name().unwrap_or_default().to_string_lossy()
                    ));
                }
            }
        }
        Ok(out)
    }
    .await;
    let _ = tokio::fs::remove_dir_all(&tmp).await;
    // video išlo do priečinka prekladov: prázdny priečinok kanála v priečinku sťahovania preč
    if let Ok(out) = &vysledok {
        if !out.starts_with(&u.priecinok) && u.priecinok != Path::new(&v.priecinok_vystupu()) {
            let _ = std::fs::remove_dir(&u.priecinok);
        }
    }
    vysledok
}

#[cfg(test)]
mod testy {
    use super::*;

    fn f(id: &str, jazyk: &str, kodek: &str, abr: f64, poznamka: &str, pref: i64) -> Value {
        json!({"format_id": id, "language": jazyk, "vcodec": "none", "acodec": kodek, "abr": abr,
               "ext": if kodek.starts_with("mp4a") { "m4a" } else { "webm" }, "protocol": "https",
               "format_note": poznamka, "language_preference": pref, "url": format!("https://cdn/{id}")})
    }

    #[test]
    fn stopy_a_vyber() {
        let info = json!({"formats": [
            f("140-0", "en", "mp4a.40.2", 129.0, "English original (default), medium", 10),
            f("251-0", "en", "opus", 140.0, "English original (default), medium", 10),
            f("251-1", "cs", "opus", 130.0, "Czech, medium", -1),
            f("140-1", "cs", "mp4a.40.2", 129.0, "Czech, medium", -1),
            f("251-2", "sk", "opus", 128.0, "Slovak, medium", -1),
            f("251-3", "de", "opus", 128.0, "German, medium", -1),
            f("251-drc", "de", "opus", 150.0, "German, medium, DRC", -1),
            {"format_id": "137", "vcodec": "avc1.640028", "acodec": "none", "height": 1080, "tbr": 4000, "ext": "mp4"},
            {"format_id": "248", "vcodec": "vp9", "acodec": "none", "height": 1080, "tbr": 2500, "ext": "webm"},
            {"format_id": "313", "vcodec": "vp9", "acodec": "none", "height": 2160, "tbr": 12000, "ext": "webm"},
        ]});
        let st = stopy(&info);
        let nazvy: Vec<&str> = st.iter().map(|s| s.nazov.as_str()).collect();
        assert_eq!(
            nazvy,
            vec!["Angličtina", "Čeština", "Nemčina", "Slovenčina"]
        );
        assert!(st[0].original && st[0].aac.is_some());
        assert_eq!(s(&st[2].najlepsi, "format_id"), "251-3", "DRC až nakoniec");
        assert!(st[3].aac.is_none());
        let (v, chyba) = vyber(&st, &["cs".into(), "sk".into(), "pl".into()]);
        assert_eq!(
            v.iter().map(|x| x.kod.as_str()).collect::<Vec<_>>(),
            vec!["cs", "sk"]
        );
        assert_eq!(chyba, vec!["pl"]);
        assert_eq!(s(&obraz(&info, None, false).unwrap(), "format_id"), "313");
        assert_eq!(
            s(&obraz(&info, Some(1080), false).unwrap(), "format_id"),
            "137"
        );
        assert_eq!(s(&obraz(&info, None, true).unwrap(), "format_id"), "137");
    }

    #[test]
    fn anglictina_bez_en_prednostne_usa() {
        let info = json!({"formats": [
            f("a", "en-GB", "opus", 128.0, "English (United Kingdom)", -1),
            f("b", "en-US", "opus", 128.0, "English (United States)", -1),
            f("c", "en-desc", "opus", 128.0, "English descriptive", -1),
            f("d", "cs", "opus", 128.0, "Czech, original", 10),
        ]});
        let st = stopy(&info);
        let (v, _) = vyber(&st, &["cs".into(), "en".into()]);
        assert_eq!(
            v.iter().map(|x| x.kod.as_str()).collect::<Vec<_>>(),
            vec!["cs", "en-US"]
        );
        // keď je „en“, vyberie sa ono
        let info2 = json!({"formats": [f("a", "en-GB", "opus", 128.0, "", -1), f("b", "en", "opus", 128.0, "", -1)]});
        let (v2, _) = vyber(&stopy(&info2), &["en".into()]);
        assert_eq!(v2[0].kod, "en");
    }

    #[test]
    fn nazvy_jazykov() {
        assert_eq!(nazov_jazyka("en-US", ""), "Angličtina (USA)");
        assert_eq!(nazov_jazyka("cs-CZ", ""), "Čeština (CZ)");
        assert_eq!(nazov_jazyka("en-desc", ""), "Angličtina – zvukový popis");
        assert_eq!(nazov_jazyka("xx", "Klingon"), "Klingon");
        assert_eq!(nazov_jazyka("", ""), "Pôvodná stopa");
    }
}
