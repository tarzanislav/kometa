//! Titulky z dabingu v okne: nájdenie videí, rad, prepis a vloženie do videa na mieste.
//!
//! - **Rad** je na disku: `~/.kometa/rec/rad/<id>.json` (lístok) a `<id>.srt` (hotový prepis). Úlohy
//!   idú po jednej a nikdy nie naraz s prekladom titulkov ([`ulohy::TAZKA_PRACA`]).
//! - **Postup úlohy:** prepis ([`crate::rec::prepis`], po prerušení pokračuje po oknách) → lístok
//!   „prepisane“ → vloženie do videa ([`vloz`]: nový súbor vedľa → kontrola → nahradenie) → koniec.
//!   Po výpadku v ktoromkoľvek kroku sa pokračuje od posledného hotového; dokončené vloženie sa spozná
//!   podľa štítku stopy.
//! - **Video sa nikam nepresúva a nič sa v ňom nemaže.** Keď sa medzitým zmenilo, zmizlo alebo sa doň
//!   titulky vložiť nedajú, ostane bez zmeny a titulky sú vedľa ako .srt.
//! - Opakované vytvorenie nahradí len vlastnú stopu z dabingu v tom jazyku – po súhlase. Predošlá sa
//!   odloží (`~/.kometa/rec/predosle/<id>`) a dá sa vrátiť.
//! - Kým je video v rade, Kometa ho nezmaže ani nepresunie ([`v_rade`]).
//! - Text titulkov nejde do záznamu (denníka).

use super::nastavenia::Nastavenia;
use super::preklady::{self, citaj_srt, odtlacok, rovnaka_cesta};
use super::rec_modely;
use super::spracovanie::titulky::evidencia::{zapis_json_trvalo, zapis_trvalo};
use super::spracovanie::titulky::povod::{self, DruhStopy, Stitok, REC};
use super::spracovanie::titulky::vloz::{self, Vlozenie, Vymena};
use super::spracovanie::titulky::ziskaj::Stopa;
use super::spracovanie::ulohy;
use super::titulky::Povod;
use super::{konverzia, Vnutro};
use crate::chyba::{Chyba, Vysledok};
use crate::jazyk::iso639_1;
use crate::media::srt::na_srt;
use crate::media::Druh;
use crate::rec::{self, Rezim};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

// ---------------------------------------------------------------------------------------------
// Lístky
// ---------------------------------------------------------------------------------------------

/// Úloha radu.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Listok {
    pub id: String,
    pub video: String,
    /// veľkosť a čas zmeny pri zaradení (0 = ešte sa nezistili)
    pub velkost: u64,
    pub zmenene_ms: u64,
    pub trvanie_ms: i64,
    /// odtlačok začiatku zvuku pri prepise – spozná iné video pod tým istým menom
    #[serde(default)]
    pub zvuk: String,
    /// „cs“ / „sk“
    pub jazyk: String,
    /// zvuková stopa od 1
    pub stopa: usize,
    pub rezim: Option<Rezim>,
    #[serde(default)]
    pub malo_pamate: bool,
    /// človek súhlasil s nahradením predošlých titulkov z dabingu
    #[serde(default)]
    pub nahradit: bool,
    /// caka | bezi | prepisane | chyba
    pub stav: String,
    #[serde(default)]
    pub dovod: String,
    /// miesta (ms), ktoré si treba pozrieť
    #[serde(default)]
    pub neiste: Vec<i64>,
    /// upozornenia prepisu (napr. kratší zvuk)
    #[serde(default)]
    pub upozornenia: Vec<String>,
    /// poradie v rade
    pub vytvorene: f64,
}

impl Listok {
    fn cesta(&self) -> &Path {
        Path::new(&self.video)
    }

    fn nazov(&self) -> String {
        self.cesta()
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

fn priecinok_radu() -> PathBuf {
    rec::koren().join("rad")
}

fn subor_listka(id: &str) -> PathBuf {
    priecinok_radu().join(format!("{id}.json"))
}

fn subor_prepisu(id: &str) -> PathBuf {
    priecinok_radu().join(format!("{id}.srt"))
}

fn uloz_listok(l: &Listok) -> Vysledok<()> {
    Ok(zapis_json_trvalo(&subor_listka(&l.id), l)?)
}

fn zmaz_listok(id: &str) {
    let _ = std::fs::remove_file(subor_listka(id));
    let _ = std::fs::remove_file(subor_prepisu(id));
}

fn listky() -> Vec<Listok> {
    let mut out: Vec<Listok> = std::fs::read_dir(priecinok_radu())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok())
        .collect();
    out.sort_by(|a, b| a.vytvorene.total_cmp(&b.vytvorene));
    out
}

/// Uloží lístok úlohy, ktorá ešte platí. Keď ho medzitým zmazala druhá Kometa (zrušenie), neobnoví ho.
fn uloz_platny(l: &Listok) -> Vysledok<()> {
    if !subor_listka(&l.id).is_file() {
        return Err(Chyba::Pauza);
    }
    uloz_listok(l)
}

// ---------------------------------------------------------------------------------------------
// Stav pre okno
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Serialize)]
pub struct Uloha {
    pub id: String,
    pub nazov: String,
    pub cesta: String,
    pub jazyk: String,
    /// caka | bezi | hotovo | vedla | chyba | zrusene
    pub stav: String,
    pub text: String,
    pub podiel: Option<f64>,
    /// dôvod chyby alebo prečo sú titulky vedľa videa
    pub dovod: String,
    pub vysledok: String,
    /// miesta na kontrolu („12:05“)
    pub neiste: Vec<String>,
    pub upozornenia: Vec<String>,
    /// predošlé titulky z dabingu sa dajú vrátiť
    pub vratit: bool,
}

#[derive(Default)]
pub struct StavDabingu {
    pub ulohy: Vec<Uloha>,
    listky: Vec<Listok>,
    bezi: Option<(String, CancellationToken)>,
    pracovnik: bool,
    pauza: bool,
    /// pauza sa nedala zapísať na disk – platí aspoň tu
    pauza_len_tu: bool,
    zrusene: HashSet<String>,
    /// prehľadávanie súborov: hotové, spolu
    hladanie: Option<(usize, usize)>,
}

impl StavDabingu {
    fn uprav(&mut self, id: &str, f: impl FnOnce(&mut Uloha)) {
        if let Some(u) = self.ulohy.iter_mut().find(|u| u.id == id) {
            f(u);
        }
    }
}

/// Režim prepisu a úsporné modely z nastavení.
pub fn volby(n: &Nastavenia) -> (Rezim, bool) {
    let rezim = if n.text("rec_rezim") == "rychly" {
        Rezim::Rychly
    } else {
        Rezim::Presny
    };
    (rezim, n.ano("rec_usporny", false))
}

/// Práve sa prepisuje alebo vkladá?
pub fn bezi(v: &Vnutro) -> bool {
    v.dabing.lock().unwrap().bezi.is_some()
}

/// Čaká súbor na titulky z dabingu (aj keď sa nepodarili a dajú sa skúsiť znova)? Taký súbor sa
/// nesmie zmazať, presunúť ani meniť.
pub fn v_rade(v: &Vnutro, cesta: &Path) -> bool {
    let cesty: Vec<String> = v
        .dabing
        .lock()
        .unwrap()
        .listky
        .iter()
        .map(|l| l.video.clone())
        .collect();
    cesty.iter().any(|c| rovnaka_cesta(Path::new(c), cesta))
}

/// To isté aj pre priečinok: čaká niektoré video v ňom?
pub fn v_rade_pod(v: &Vnutro, cesta: &Path) -> bool {
    let cesty: Vec<PathBuf> = {
        let s = v.dabing.lock().unwrap();
        s.listky.iter().map(|l| PathBuf::from(&l.video)).collect()
    };
    cesty
        .iter()
        .any(|c| c.ancestors().any(|p| rovnaka_cesta(p, cesta)))
}

/// Označí položky frontu, ktorých súbor je v rade – hromadné tlačidlá ich nezoberú.
fn oznac_polozky(v: &Vnutro) {
    let cesty: Vec<String> = {
        let s = v.dabing.lock().unwrap();
        s.listky.iter().map(|l| l.video.clone()).collect()
    };
    let mut f = v.fronta.lock().unwrap();
    for p in f.polozky.iter_mut() {
        p.dabing = !p.subor.is_empty()
            && cesty
                .iter()
                .any(|c| rovnaka_cesta(Path::new(c), Path::new(&p.subor)));
    }
}

fn uloha_z_listka(l: &Listok) -> Uloha {
    Uloha {
        id: l.id.clone(),
        nazov: l.nazov(),
        cesta: l.video.clone(),
        jazyk: l.jazyk.clone(),
        stav: if l.stav == "chyba" { "chyba" } else { "caka" }.into(),
        dovod: l.dovod.clone(),
        ..Default::default()
    }
}

/// Zmerané rýchlosti tohto počítača: „cs-presny“ → sekundy výpočtu na minútu videa.
fn rychlosti() -> std::collections::BTreeMap<String, f64> {
    std::fs::read(rec::koren().join("rychlost.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn kluc_rychlosti(jazyk: &str, rezim: Rezim, malo_pamate: bool) -> String {
    format!(
        "{jazyk}-{}{}",
        if rezim == Rezim::Presny {
            "presny"
        } else {
            "rychly"
        },
        if malo_pamate { "-usporny" } else { "" }
    )
}

/// Odhad sekúnd výpočtu na minútu videa: zmeraný, inak podľa merania na serveri so 4 vláknami.
fn odhad(jazyk: &str, rezim: Rezim, malo_pamate: bool) -> (f64, bool) {
    if let Some(x) = rychlosti().get(&kluc_rychlosti(jazyk, rezim, malo_pamate)) {
        return (*x, true);
    }
    let vaha: f64 = rec::katalog::zostava(jazyk, rezim, malo_pamate, false)
        .map_or(0.0, |z| z.modely().map(|m| m.vaha).sum());
    let jadra = super::preklad::jadra() as f64;
    // dve vlákna jadra pomôžu málo: server mal 4 vlákna, bežný počítač ich má 8 až 16
    (vaha * (4.0 / jadra.clamp(2.0, 8.0)).sqrt(), false)
}

/// Stav pre okno (`stav.dabing`).
pub fn pre_okno(v: &Vnutro) -> Value {
    let (rezim, usporny) = volby(&v.nastavenia.lock().unwrap());
    let rychlost: Vec<Value> = ["cs", "sk"]
        .iter()
        .map(|j| {
            let (s, zmerana) = odhad(j, rezim, usporny);
            json!({"jazyk": j, "sekund_na_minutu": s, "zmerana": zmerana})
        })
        .collect();
    let s = v.dabing.lock().unwrap();
    json!({
        "ulohy": s.ulohy,
        "bezi": s.bezi.as_ref().map(|b| &b.0),
        "pauza": s.pauza,
        "caka": s.listky.iter().filter(|l| l.stav != "chyba").count(),
        "hladanie": s.hladanie,
        "rychlost": rychlost,
    })
}

// ---------------------------------------------------------------------------------------------
// Nájdenie videí
// ---------------------------------------------------------------------------------------------

/// Zvuková stopa na výber.
#[derive(Clone, Debug, Serialize)]
pub struct StopaZvuku {
    /// od 1
    pub cislo: usize,
    pub popis: String,
    /// dvojpísmenový kód, prázdny = súbor ho neuvádza
    pub jazyk: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct NajdeneVideo {
    pub cesta: String,
    pub nazov: String,
    pub priecinok: String,
    pub trvanie_ms: i64,
    pub velkost: u64,
    pub stopy: Vec<StopaZvuku>,
    /// istý výber: [jazyk, stopa]
    pub ponuka: Vec<(String, usize)>,
    /// titulky z dabingu už vo videu (jazyky) a či sa dá vrátiť predošlá verzia (id záznamu)
    pub ma_dabing: Vec<String>,
    pub vratit: Vec<(String, String)>,
    /// titulky autora (alebo neznámeho pôvodu) v našich jazykoch
    pub ma_autora: Vec<String>,
    /// do tohto súboru sa titulky nevložia – budú vedľa
    pub vedla: bool,
    /// prečo sa súbor nedá použiť
    pub preskocit: String,
}

fn preskoc(cesta: &Path, dovod: impl Into<String>) -> NajdeneVideo {
    NajdeneVideo {
        preskocit: dovod.into(),
        ..zaklad_videa(cesta)
    }
}

fn zaklad_videa(cesta: &Path) -> NajdeneVideo {
    let text = |x: Option<&std::ffi::OsStr>| {
        x.map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    NajdeneVideo {
        cesta: cesta.to_string_lossy().into_owned(),
        nazov: text(cesta.file_name()),
        priecinok: text(cesta.parent().and_then(Path::file_name)),
        velkost: std::fs::metadata(cesta).map_or(0, |m| m.len()),
        ..Default::default()
    }
}

/// Čo sa o súbore dá zistiť z jeho hlavičiek.
async fn posud_video(v: &Arc<Vnutro>, ff: &Path, cesta: &Path) -> NajdeneVideo {
    if v_rade(v, cesta) {
        return preskoc(cesta, "už je v rade titulkov z dabingu");
    }
    if preklady::chraneny(v, cesta) {
        return preskoc(
            cesta,
            "čaká na preklad titulkov – pridaj ho, keď preklad skončí",
        );
    }
    let r = match konverzia::rozbor(v, ff, cesta).await {
        Ok(r) => r,
        Err(e) => return preskoc(cesta, e),
    };
    let mut n = zaklad_videa(cesta);
    n.trvanie_ms = (r.trvanie.unwrap_or(0.0) * 1000.0) as i64;
    n.stopy = r
        .stopy
        .iter()
        .filter(|s| s.druh == "zvuk")
        .enumerate()
        .map(|(i, s)| StopaZvuku {
            cislo: i + 1,
            popis: rec::zvuk::popis_stopy(i, s),
            jazyk: Some(iso639_1(&s.jazyk))
                .filter(|j| !s.jazyk.is_empty() && j != "und")
                .unwrap_or_default(),
        })
        .collect();
    if n.stopy.is_empty() {
        n.preskocit = "súbor nemá zvuk".into();
        return n;
    }
    for j in ["cs", "sk"] {
        // istý je len výber bez upozornenia; inak si stopu vyberie človek
        if let Ok(x) = rec::zvuk::vyber(&r, j, None) {
            if x.upozornenie.is_none() {
                n.ponuka.push((j.into(), x.poradie + 1));
            }
        }
    }
    if n.ponuka.is_empty()
        && n.stopy
            .iter()
            .all(|s| !s.jazyk.is_empty() && !["cs", "sk"].contains(&s.jazyk.as_str()))
    {
        let j: Vec<String> = n
            .stopy
            .iter()
            .map(|s| crate::jazyk::nazov(&s.jazyk, "").to_lowercase())
            .collect();
        n.preskocit = format!("nemá český ani slovenský zvuk ({})", j.join(", "));
        return n;
    }
    let c = cesta.to_path_buf();
    let titulky = tokio::task::spawn_blocking(move || {
        let m = crate::media::otvor(&c).ok()?;
        let vklada = vloz::da_sa_vlozit(
            &c,
            &vloz::StopySuboru {
                stopy: m.stopy().to_vec(),
                nezname: m.nezname_stopy(),
            },
        )
        .is_ok();
        // vynútené titulky (nápisy v obraze) nie sú preklad celého videa
        let d = crate::media::prebal::citaj(&c).ok();
        let vynutene: Vec<usize> = (d.iter().flat_map(|d| d.stopy.iter().enumerate()))
            .filter(|(_, s)| s.vynutena)
            .map(|(i, _)| i)
            .collect();
        Some((m.stopy().to_vec(), vynutene, vklada))
    })
    .await
    .ok()
    .flatten();
    let Some((stopy, vynutene, vklada)) = titulky else {
        n.vedla = true;
        return n;
    };
    n.vedla = !vklada;
    for (i, s) in stopy.iter().enumerate() {
        if s.druh() != Druh::Titulky || vynutene.contains(&i) {
            continue;
        }
        let j = s.jazyk.as_deref().map(iso639_1).unwrap_or_default();
        if !["cs", "sk"].contains(&j.as_str()) {
            continue;
        }
        match povod::rozpoznaj(s.nazov.as_deref().unwrap_or(""), s.znacka.as_deref(), &j) {
            DruhStopy::Rec if nasa(s, &j).is_some() => {
                let id = nasa(s, &j).map(|x| x.vymena).unwrap_or_default();
                if nacitaj_predosle(&id).is_some() {
                    n.vratit.push((j.clone(), id));
                }
                n.ma_dabing.push(j);
            }
            DruhStopy::Ine | DruhStopy::Original => n.ma_autora.push(j),
            _ => {}
        }
    }
    n
}

/// Štítok stopy, ktorú v jazyku `jazyk` vytvorila Kometa z dabingu.
fn nasa(s: &crate::media::InfoStopy, jazyk: &str) -> Option<Stitok> {
    if s.druh() != Druh::Titulky || s.jazyk.as_deref().map(iso639_1).as_deref() != Some(jazyk) {
        return None;
    }
    Stitok::z_textu(s.znacka.as_deref()?).filter(|x| x.druh == REC)
}

/// Nájde videá v súboroch a priečinkoch (aj celý kanál) a povie, čo s nimi ide.
pub async fn nacitaj(v: &Arc<Vnutro>, cesty: Vec<PathBuf>) -> Vysledok<Value> {
    let ff = v.nastroje.ffmpeg().ok_or_else(chyba_ffmpeg)?;
    let subory: Vec<PathBuf> =
        tokio::task::spawn_blocking(move || konverzia::najdi_subory(&cesty, true))
            .await
            .map_err(|e| Chyba::Ine(e.to_string()))?
            .into_iter()
            .map(|(s, _)| s)
            .collect();
    let spolu = subory.len();
    v.dabing.lock().unwrap().hladanie = Some((0, spolu));
    let mut hotove = vec![];
    let mut prud = futures_util::stream::iter(subory.into_iter().map(|s| {
        let (v, ff) = (v.clone(), ff.clone());
        async move { posud_video(&v, &ff, &s).await }
    }))
    .buffered(4);
    while let Some(n) = prud.next().await {
        hotove.push(n);
        v.dabing.lock().unwrap().hladanie = Some((hotove.len(), spolu));
    }
    v.dabing.lock().unwrap().hladanie = None;
    // najmenej voľného miesta na diskoch videí a v domovskom priečinku (dočasný zvuk)
    let mut priecinky: Vec<PathBuf> = hotove.iter().map(|n| PathBuf::from(&n.cesta)).collect();
    priecinky.sort_by(|a, b| a.parent().cmp(&b.parent()));
    priecinky.dedup_by(|a, b| a.parent() == b.parent());
    priecinky.truncate(200);
    priecinky.push(rec::koren());
    let volne = priecinky.iter().filter_map(|p| vloz::volne_miesto(p)).min();
    Ok(json!({ "videa": hotove, "volne": volne, "najviac": spolu >= konverzia::NAJVIAC_SUBOROV }))
}

fn chyba_ffmpeg() -> Chyba {
    Chyba::Ine("Chýba FFmpeg – doinštaluj ho v Nastaveniach.".into())
}

// ---------------------------------------------------------------------------------------------
// Rad
// ---------------------------------------------------------------------------------------------

/// Čo vytvoriť (z okna).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct NaDabing {
    pub cesta: String,
    pub jazyk: String,
    pub stopa: usize,
    #[serde(default)]
    pub trvanie_ms: i64,
    #[serde(default)]
    pub nahradit: bool,
}

/// Zaradí videá do radu.
pub fn pridaj(v: &Arc<Vnutro>, polozky: Vec<NaDabing>) -> Vysledok<Value> {
    zosulad_s_diskom(&mut v.dabing.lock().unwrap());
    let (rezim, malo_pamate) = volby(&v.nastavenia.lock().unwrap());
    if v.nastroje.ffmpeg().is_none() {
        return Err(chyba_ffmpeg());
    }
    let mut chyby = vec![];
    let mut pridane = 0;
    for p in polozky {
        let cesta = PathBuf::from(&p.cesta);
        let nazov = cesta
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let dovod = if !["cs", "sk"].contains(&p.jazyk.as_str()) || p.stopa == 0 {
            "vyber jazyk a zvukovú stopu".into()
        } else if !cesta.is_file() {
            "súbor už nie je".into()
        } else if preklady::chraneny(v, &cesta) && !v_rade(v, &cesta) {
            "čaká na preklad titulkov".into()
        } else if caka_rovnaka(v, &cesta, &p.jazyk) {
            "už je v rade".into()
        } else {
            rec_modely::prekazka(v, &p.jazyk, rezim, malo_pamate)
        };
        if !dovod.is_empty() {
            chyby.push(format!("{nazov}: {dovod}"));
            continue;
        }
        let Some((velkost, zmenene_ms)) = odtlacok(&cesta) else {
            chyby.push(format!("{nazov}: súbor sa nedá prečítať"));
            continue;
        };
        let l = Listok {
            id: super::fronta::nove_id(),
            video: p.cesta,
            velkost,
            zmenene_ms,
            trvanie_ms: p.trvanie_ms,
            jazyk: p.jazyk,
            stopa: p.stopa,
            rezim: Some(rezim),
            malo_pamate,
            nahradit: p.nahradit,
            stav: "caka".into(),
            vytvorene: super::fronta::teraz() + f64::from(pridane) * 1e-3,
            ..Default::default()
        };
        uloz_listok(&l)?;
        let mut s = v.dabing.lock().unwrap();
        // pracovník ho medzitým mohol načítať z disku sám
        if !s.listky.iter().any(|x| x.id == l.id) {
            s.ulohy.push(uloha_z_listka(&l));
            s.listky.push(l);
        }
        pridane += 1;
    }
    if pridane > 0 {
        v.zapis(format!("🎙 Titulky z dabingu: v rade pribudlo {pridane}"));
        oznac_polozky(v);
        rozbehni(v);
    }
    Ok(json!({ "pridane": pridane, "chyby": chyby }))
}

fn caka_rovnaka(v: &Vnutro, cesta: &Path, jazyk: &str) -> bool {
    let cesty: Vec<String> = {
        let s = v.dabing.lock().unwrap();
        let rovnake = s.listky.iter().filter(|l| l.jazyk == jazyk);
        rovnake.map(|l| l.video.clone()).collect()
    };
    cesty.iter().any(|c| rovnaka_cesta(Path::new(c), cesta))
}

fn subor_pauzy() -> PathBuf {
    priecinok_radu().join("pauza")
}

/// Po štarte Komety: obnoví rad z disku a pokračuje (ak ho človek nepozastavil).
pub fn obnov(v: &Arc<Vnutro>) {
    zosulad_s_diskom(&mut v.dabing.lock().unwrap());
    uprac_bez_listka();
    oznac_polozky(v);
    rozbehni(v);
}

/// Po páde alebo zrušení v druhej Komete: rozpracované časti a prepisy úloh, ktoré už nie sú v rade.
fn uprac_bez_listka() {
    rec::zmaz_pracu(|id| !subor_listka(id).is_file());
    for p in std::fs::read_dir(priecinok_radu())
        .into_iter()
        .flatten()
        .flatten()
    {
        let p = p.path();
        if p.extension().is_some_and(|x| x == "srt") && !p.with_extension("json").is_file() {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Rad v pamäti podľa disku – nad tým istým priečinkom môže bežať aj druhá Kometa. Čo na disku už nie
/// je, dokončila alebo zrušila ona; čo pribudlo, sa pridá; platí aj jej pauza.
fn zosulad_s_diskom(s: &mut StavDabingu) {
    s.pauza = s.pauza_len_tu || subor_pauzy().is_file();
    let bezi = s.bezi.as_ref().map(|b| b.0.clone());
    let mut nove = listky();
    for l in std::mem::take(&mut s.listky) {
        if nove.iter().any(|x| x.id == l.id) {
            continue;
        }
        // bežiacu ukončí jej vlastný postup; lístok, ktorý sa len nedal prečítať, ostáva
        if bezi.as_ref() == Some(&l.id) || subor_listka(&l.id).is_file() {
            nove.push(l);
            continue;
        }
        s.uprav(&l.id, |u| {
            u.stav = "zrusene".into();
            u.text.clear();
            u.podiel = None;
            u.dovod = INA_KOMETA.into();
        });
    }
    nove.sort_by(|a, b| a.vytvorene.total_cmp(&b.vytvorene));
    for l in &nove {
        match s.ulohy.iter_mut().find(|u| u.id == l.id) {
            None => s.ulohy.push(uloha_z_listka(l)),
            Some(u) if matches!(u.stav.as_str(), "caka" | "chyba") => {
                if (u.stav == "chyba") != (l.stav == "chyba") {
                    *u = uloha_z_listka(l);
                }
            }
            Some(_) => {}
        }
    }
    s.listky = nove;
}

const INA_KOMETA: &str = "Dokončila alebo zrušila ju druhá spustená Kometa.";

/// Pozastaví rad: bežiaci prepis sa zastaví a neskôr pokračuje tam, kde skončil.
pub fn pozastav(v: &Vnutro) {
    let zapis =
        std::fs::create_dir_all(priecinok_radu()).and_then(|()| std::fs::write(subor_pauzy(), ""));
    let mut s = v.dabing.lock().unwrap();
    s.pauza = true;
    s.pauza_len_tu = zapis.is_err();
    if let Some((_, z)) = &s.bezi {
        z.cancel();
    }
}

pub fn pokracuj(v: &Arc<Vnutro>) {
    let _ = std::fs::remove_file(subor_pauzy());
    {
        let mut s = v.dabing.lock().unwrap();
        s.pauza_len_tu = false;
        zosulad_s_diskom(&mut s);
    }
    rozbehni(v);
}

/// Zruší úlohu. Video ostane, ako je; hotový aj rozpracovaný prepis a zvuk sa zmažú.
pub fn zrus(v: &Arc<Vnutro>, id: &str) -> bool {
    let (bola, bezi) = {
        let mut s = v.dabing.lock().unwrap();
        let bola = s.listky.iter().any(|l| l.id == id);
        let bezi = s.bezi.as_ref().filter(|b| b.0 == id).map(|b| b.1.clone());
        if bezi.is_some() {
            s.zrusene.insert(id.into());
        }
        (bola, bezi)
    };
    match bezi {
        // bežiaca sa zastaví sama a upratuje po sebe
        Some(z) => z.cancel(),
        None if bola => ukonci(v, id, "zrusene", "", None),
        None => {}
    }
    bola
}

/// Skúsi znova úlohu, ktorá sa nepodarila.
pub fn znova(v: &Arc<Vnutro>, id: &str) -> Vysledok<bool> {
    let l = {
        let mut s = v.dabing.lock().unwrap();
        zosulad_s_diskom(&mut s);
        let Some(l) = s
            .listky
            .iter_mut()
            .find(|l| l.id == id && l.stav == "chyba")
        else {
            return Ok(false);
        };
        l.stav = if subor_prepisu(id).is_file() && !l.dovod.starts_with(NEPREPISANE) {
            "prepisane"
        } else {
            "caka"
        }
        .into();
        l.dovod.clear();
        l.clone()
    };
    uloz_listok(&l)?;
    v.dabing
        .lock()
        .unwrap()
        .uprav(id, |u| *u = uloha_z_listka(&l));
    rozbehni(v);
    Ok(true)
}

/// Skončené úlohy preč zo zoznamu; čakajúce, bežiace a nepodarené ostanú.
pub fn vycisti(v: &Vnutro) {
    v.dabing
        .lock()
        .unwrap()
        .ulohy
        .retain(|u| matches!(u.stav.as_str(), "caka" | "bezi" | "chyba"));
}

/// Úloha skončila natrvalo: lístok preč, stav do okna.
fn ukonci(v: &Arc<Vnutro>, id: &str, stav: &str, dovod: &str, vysledok: Option<&Path>) {
    zmaz_listok(id);
    rec::zmaz_pracu(|x| x == id);
    {
        let mut s = v.dabing.lock().unwrap();
        s.listky.retain(|l| l.id != id);
        s.uprav(id, |u| {
            u.stav = stav.into();
            u.dovod = dovod.into();
            u.text.clear();
            u.podiel = None;
            if let Some(c) = vysledok {
                u.vysledok = c.to_string_lossy().into_owned();
            }
        });
    }
    oznac_polozky(v);
}

fn rozbehni(v: &Arc<Vnutro>) {
    {
        let mut s = v.dabing.lock().unwrap();
        let praca = s.listky.iter().any(|l| l.stav != "chyba");
        if s.pracovnik || s.pauza || !praca {
            return;
        }
        s.pracovnik = true;
    }
    let v2 = v.clone();
    v.rt_spawn(async move { pracuj(v2).await });
}

/// Zámok radu: dve spustené Komety nerobia tú istú prácu. `Err` = počas čakania práca zmizla (spravila
/// ju druhá Kometa) alebo je pauza – pracovník končí.
async fn zamok_radu(v: &Vnutro) -> Result<Option<std::fs::File>, ()> {
    let _ = std::fs::create_dir_all(priecinok_radu());
    let Ok(f) = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(priecinok_radu().join("zamok"))
    else {
        return Ok(None);
    };
    loop {
        match f.try_lock() {
            Ok(()) => return Ok(Some(f)),
            Err(std::fs::TryLockError::Error(_)) => return Ok(None),
            Err(std::fs::TryLockError::WouldBlock) => {
                let koniec = {
                    let mut s = v.dabing.lock().unwrap();
                    zosulad_s_diskom(&mut s);
                    let koniec = s.pauza || s.listky.iter().all(|l| l.stav == "chyba");
                    s.pracovnik = !koniec;
                    koniec
                };
                oznac_polozky(v);
                if koniec {
                    return Err(());
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        }
    }
}

async fn pracuj(v: Arc<Vnutro>) {
    let Ok(_zamok) = zamok_radu(&v).await else {
        return;
    };
    let (mut ok, mut spolu) = (0, 0);
    loop {
        let dalsi = {
            let mut s = v.dabing.lock().unwrap();
            zosulad_s_diskom(&mut s);
            let l = s.listky.iter().find(|l| l.stav != "chyba").cloned();
            match l.filter(|_| !s.pauza) {
                Some(l) => {
                    let z = CancellationToken::new();
                    s.bezi = Some((l.id.clone(), z.clone()));
                    Some((l, z))
                }
                None => {
                    s.pracovnik = false;
                    None
                }
            }
        };
        oznac_polozky(&v);
        let Some((l, z)) = dalsi else { break };
        spolu += 1;
        ok += usize::from(uloha(&v, l, z).await);
        v.dabing.lock().unwrap().bezi = None;
    }
    if spolu > 0
        && v.dabing
            .lock()
            .unwrap()
            .listky
            .iter()
            .all(|l| l.stav == "chyba")
    {
        let t = format!("Titulky z dabingu sú hotové pri {ok} z {spolu} videí.");
        v.zapis(format!("🏁 {t}"));
        v.prostredie
            .oznam_so_strankou("Kometa – titulky z dabingu", &t, "preklady");
    }
}

/// Kým úloha beží: zrušenie alebo pauza z druhej Komety ju zastaví.
async fn sleduj_disk(v: Arc<Vnutro>, id: String, zrus: CancellationToken) {
    let mut chyba = 0;
    loop {
        tokio::time::sleep(Duration::from_millis(500)).await;
        // dvakrát po sebe: pri prepisovaní lístka môže súbor na okamih chýbať
        chyba = if subor_listka(&id).is_file() {
            0
        } else {
            chyba + 1
        };
        let pauza = subor_pauzy().is_file();
        if chyba < 2 && !pauza {
            continue;
        }
        let mut s = v.dabing.lock().unwrap();
        if chyba >= 2 {
            s.zrusene.insert(id);
        } else {
            s.pauza = true;
        }
        zrus.cancel();
        return;
    }
}

/// Ako sa skončilo vkladanie.
enum Koniec {
    DoVidea {
        vratit: bool,
    },
    /// dôvod a kde je .srt
    Vedla(String, PathBuf),
}

async fn uloha(v: &Arc<Vnutro>, mut l: Listok, zrus: CancellationToken) -> bool {
    let id = l.id.clone();
    let hlas = |text: &str, podiel: Option<f64>| {
        v.dabing.lock().unwrap().uprav(&id, |u| {
            u.stav = "bezi".into();
            u.text = text.into();
            u.podiel = podiel;
            u.dovod.clear();
        });
    };
    let obsadene = ulohy::TAZKA_PRACA.try_lock().is_err();
    hlas(
        if obsadene {
            "Čaká, kým skončí preklad titulkov…"
        } else {
            "Pripravujem…"
        },
        None,
    );
    let strazca = tokio::spawn(sleduj_disk(v.clone(), id.clone(), zrus.clone()));
    let r = {
        let praca = tokio::select! {
            p = ulohy::TAZKA_PRACA.lock() => Some(p),
            _ = zrus.cancelled() => None,
        };
        match praca {
            Some(_p) => vykonaj(v, &mut l, &zrus, &hlas).await,
            None => Err(Chyba::Pauza),
        }
    };
    strazca.abort();
    let zrusena = v.dabing.lock().unwrap().zrusene.remove(&id) || !subor_listka(&id).is_file();
    let nazov = l.nazov();
    match r {
        Ok(k) => {
            let neiste: Vec<String> = l.neiste.iter().map(|t| rec::cas(*t)).collect();
            let (stav, dovod, kde, vratit) = match k {
                Koniec::DoVidea { vratit } => {
                    ("hotovo", String::new(), l.cesta().to_path_buf(), vratit)
                }
                Koniec::Vedla(d, c) => ("vedla", d, c, false),
            };
            ukonci(v, &id, stav, &dovod, Some(&kde));
            v.dabing.lock().unwrap().uprav(&id, |u| {
                u.neiste = neiste;
                u.upozornenia = l.upozornenia.clone();
                u.vratit = vratit;
            });
            v.zapis(if stav == "hotovo" {
                format!(
                    "🎙 {nazov} – titulky z dabingu ({}) sú vo videu",
                    l.jazyk.to_uppercase()
                )
            } else {
                format!("🎙 {nazov} – titulky z dabingu sú vedľa videa: {dovod}")
            });
            true
        }
        Err(_) if zrusena => {
            ukonci(v, &id, "zrusene", "Zrušené – video ostalo, ako bolo.", None);
            v.zapis(format!("✖ {nazov} – titulky z dabingu zrušené"));
            false
        }
        Err(Chyba::Pauza) => {
            // pozastavené alebo sa Kometa zatvára: lístok ostáva
            let mut s = v.dabing.lock().unwrap();
            s.uprav(&id, |u| {
                *u = uloha_z_listka(&l);
                u.text = "Pozastavené – bude pokračovať, kde skončilo.".into();
            });
            if let Some(x) = s.listky.iter_mut().find(|x| x.id == id) {
                *x = l;
            }
            false
        }
        Err(e) => {
            let dovod = e.to_string();
            l.stav = "chyba".into();
            l.dovod = dovod.clone();
            let _ = uloz_listok(&l);
            let mut s = v.dabing.lock().unwrap();
            s.uprav(&id, |u| *u = uloha_z_listka(&l));
            if let Some(x) = s.listky.iter_mut().find(|x| x.id == id) {
                *x = l;
            }
            drop(s);
            v.zapis(format!("✖ {nazov} – titulky z dabingu: {dovod}"));
            false
        }
    }
}

/// Začiatok dôvodu, keď zlyhal prepis (nie vloženie).
const NEPREPISANE: &str = "Prepis:";

async fn vykonaj(
    v: &Arc<Vnutro>,
    l: &mut Listok,
    zrus: &CancellationToken,
    hlas: &(dyn Fn(&str, Option<f64>) + Send + Sync),
) -> Vysledok<Koniec> {
    if l.stav != "prepisane" || !subor_prepisu(&l.id).is_file() {
        let ff = v.nastroje.ffmpeg().ok_or_else(chyba_ffmpeg)?;
        if !l.cesta().is_file() {
            return Err(Chyba::Ine(
                "Video sa nenašlo. Ak je na odpojenom disku, pripoj ho a skús to znova.".into(),
            ));
        }
        l.stav = "bezi".into();
        l.zvuk = odtlacok_zvuku(l.cesta(), l.stopa).await.unwrap_or_default();
        // prepisuje sa dnešný obsah súboru – od tejto chvíle sa už meniť nesmie
        if let Some((velkost, zmenene)) = odtlacok(l.cesta()) {
            (l.velkost, l.zmenene_ms) = (velkost, zmenene);
        }
        uloz_platny(l)?;
        let z = rec::Ziadost {
            uloha: Some(l.id.clone()),
            subor: l.cesta().to_path_buf(),
            jazyk: l.jazyk.clone(),
            rezim: l.rezim.unwrap_or(Rezim::Presny),
            stopa: Some(l.stopa),
            modely: None,
            vystup: Some(subor_prepisu(&l.id)),
            prepisat: true,
            malo_pamate: l.malo_pamate,
            bez_tretieho: false,
            vlakna: None,
        };
        let zaciatok = Instant::now();
        let prve = std::sync::Mutex::new(None::<f64>);
        let r = rec::prepis(&z, &ff, zrus, &|t, p| {
            prve.lock().unwrap().get_or_insert(p);
            hlas(t, Some(p * 0.98));
        })
        .await
        .map_err(|e| match e {
            Chyba::Pauza => Chyba::Pauza,
            e => Chyba::Ine(format!("{NEPREPISANE} {e}")),
        })?;
        l.neiste = r.neiste;
        l.upozornenia = r.upozornenia;
        l.stav = "prepisane".into();
        uloz_platny(l)?;
        zapamataj_rychlost(l, zaciatok.elapsed());
    }
    // tesne pred zásahom do videa: nezrušila alebo nepozastavila to medzitým druhá Kometa?
    if !subor_listka(&l.id).is_file() {
        return Err(Chyba::Pauza);
    }
    if subor_pauzy().is_file() {
        v.dabing.lock().unwrap().pauza = true;
        return Err(Chyba::Pauza);
    }
    hlas("Vkladám titulky do videa…", Some(0.98));
    let k = vloz_do_videa(l, zrus).await?;
    if matches!(k, Koniec::DoVidea { .. }) {
        zosulad_ostatne(v, l);
    }
    Ok(k)
}

/// Vloženie video zmenilo; ďalšie úlohy toho istého videa (druhý jazyk) to nesmú brať ako cudziu zmenu.
fn zosulad_ostatne(v: &Vnutro, l: &Listok) {
    let Some((velkost, zmenene)) = odtlacok(l.cesta()) else {
        return;
    };
    let mut s = v.dabing.lock().unwrap();
    for x in s.listky.iter_mut().filter(|x| {
        x.id != l.id && x.video == l.video && (x.velkost, x.zmenene_ms) == (l.velkost, l.zmenene_ms)
    }) {
        (x.velkost, x.zmenene_ms) = (velkost, zmenene);
        let _ = uloz_platny(x);
    }
}

fn zapamataj_rychlost(l: &Listok, cas: Duration) {
    // krátke videá a dokončené po prerušení by odhad skreslili
    let minut = l.trvanie_ms as f64 / 60_000.0;
    if minut < 3.0 {
        return;
    }
    let mut r = rychlosti();
    let k = kluc_rychlosti(&l.jazyk, l.rezim.unwrap_or(Rezim::Presny), l.malo_pamate);
    let nova = cas.as_secs_f64() / minut;
    let x = r.entry(k).or_insert(nova);
    *x = if nova < *x * 0.3 {
        *x
    } else {
        *x * 0.5 + nova * 0.5
    };
    let _ = zapis_json_trvalo(&rec::koren().join("rychlost.json"), &r);
}

/// SHA-256 prvých asi 30 s zvukovej stopy (od 1) tak, ako je v súbore; `None` = súbor sa nedá prečítať.
/// Zmena titulkov, značiek či prebalenie ho nemenia, iné video má iný.
async fn odtlacok_zvuku(video: &Path, stopa: usize) -> Option<String> {
    use sha2::{Digest, Sha256};
    const PAKETOV: usize = 1500;
    let video = video.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let mut c = crate::media::otvor(&video).ok()?;
        let i = (c.stopy().iter().enumerate())
            .filter(|(_, s)| s.druh() == Druh::Zvuk)
            .nth(stopa.checked_sub(1)?)?
            .0;
        let (mut h, mut n) = (Sha256::new(), 0);
        while n < PAKETOV {
            let Some(x) = c.dalsia().ok()? else { break };
            if x.stopa == i {
                h.update(&x.data);
                n += 1;
            }
        }
        (n > 0).then(|| h.finalize().iter().map(|b| format!("{b:02x}")).collect())
    })
    .await
    .ok()
    .flatten()
}

/// Je vo videu stopa, ktorú vložila úloha `id`?
fn je_od_ulohy(stopy: &[crate::media::InfoStopy], jazyk: &str, id: &str) -> bool {
    stopy
        .iter()
        .any(|s| nasa(s, jazyk).is_some_and(|x| x.vymena == id))
}

async fn vloz_do_videa(l: &Listok, zrus: &CancellationToken) -> Vysledok<Koniec> {
    let video = l.cesta().to_path_buf();
    let t = citaj_srt(&subor_prepisu(&l.id))?;
    let mut stitok = Stitok::novy(
        REC,
        &l.jazyk,
        &l.jazyk,
        "dabing",
        json!({
            "rezim": l.rezim,
            "modely": rec::katalog::zostava(&l.jazyk, l.rezim.unwrap_or(Rezim::Presny), l.malo_pamate, false)
                .iter().flat_map(|z| z.modely().map(|m| m.revizia).collect::<Vec<_>>()).collect::<Vec<_>>(),
        }),
        &t,
    );
    // podľa id úlohy sa po výpadku spozná, že vloženie už prebehlo
    stitok.vymena = l.id.clone();
    let stopa = Stopa {
        kod: l.jazyk.clone(),
        cesta: subor_prepisu(&l.id),
        povod: Povod::Rec,
        original: false,
        znacka: Some(stitok.znacka()),
    };
    let dir = video.parent().map(Path::to_path_buf).unwrap_or_default();
    if !dir.is_dir() {
        return Err(Chyba::Ine(
            "Priečinok s videom sa nenašiel. Ak je na odpojenom disku, pripoj ho a skús to znova. Prepis je hotový a uložený.".into(),
        ));
    }
    let vedla = |dovod: String| {
        let (video, stopa) = (video.clone(), stopa.clone());
        async move {
            vloz::uloz_vedla(&video, &[stopa], vloz::Existujuce::Vedla)
                .await
                .pop()
                .map(|c| Koniec::Vedla(dovod, c))
                .ok_or_else(|| {
                    Chyba::Ine("Titulky sa nedajú uložiť vedľa videa – skontroluj miesto na disku a práva. Prepis je hotový a uložený.".into())
                })
        }
    };
    if !video.is_file() {
        return vedla("video medzitým zmizlo alebo ho niekto premenoval".into()).await;
    }
    let povodne = vloz::stopy_suboru(&video).await.ok();
    if (povodne.iter()).any(|p| je_od_ulohy(&p.stopy, &l.jazyk, &l.id)) {
        return Ok(Koniec::DoVidea {
            vratit: nacitaj_predosle(&l.id).is_some(),
        });
    }
    if odtlacok(&video) != Some((l.velkost, l.zmenene_ms)) {
        let zvuk = odtlacok_zvuku(&video, l.stopa).await;
        if zvuk.is_none_or(|z| z != l.zvuk) {
            return Err(Chyba::Ine(
                "Pod týmto menom je teraz iné video, preto som titulky nikam neuložil. Úlohu zruš a video pridaj znova.".into(),
            ));
        }
        return vedla("video sa medzitým zmenilo, preto som ho nechal tak".into()).await;
    }
    let Some(povodne) = povodne else {
        return vedla("do tohto druhu súboru sa titulky nevkladajú".into()).await;
    };
    let moja = povodne
        .stopy
        .iter()
        .enumerate()
        .find_map(|(i, s)| Some((i, nasa(s, &l.jazyk)?)));
    if let Err(d) = vloz::da_sa_vlozit(&video, &povodne) {
        return vedla(d).await;
    }
    let Some((i, stary)) = moja else {
        return match vloz::skus_vlozit(&video, &povodne, std::slice::from_ref(&stopa), None).await {
            Ok(None) => Ok(Koniec::DoVidea { vratit: false }),
            Ok(Some(d)) => vedla(d).await,
            Err(Chyba::Pauza) => Err(Chyba::Pauza),
            Err(e) => Err(Chyba::Ine(format!(
                "Titulky sa do videa nepodarilo vložiť: {e}. Video ostalo bez zmeny, prepis je uložený – skús to znova."
            ))),
        };
    };
    if !l.nahradit {
        return vedla("video už titulky z dabingu má a nahradiť ich si nepotvrdil".into()).await;
    }
    odloz_predosle(l, &video, i, &stary).await?;
    match vloz::vymen(
        &video,
        &vloz::odtlacok_stop(&povodne.stopy),
        &[Vymena {
            stopa: i,
            nova: stopa.clone(),
        }],
        zrus,
    )
    .await?
    {
        Vlozenie::DoSuboru => Ok(Koniec::DoVidea { vratit: true }),
        Vlozenie::Vedla(d) => {
            let teraz = vloz::stopy_suboru(&video).await.ok().map(|p| p.stopy);
            match po_nevydarenej_vymene(teraz.as_deref(), &l.jazyk, &l.id) {
                PoVymene::Vymenene => return Ok(Koniec::DoVidea { vratit: true }),
                PoVymene::Povodne => zmaz_predosle(&l.id),
                PoVymene::Neiste => {}
            }
            if zrus.is_cancelled() {
                return Err(Chyba::Pauza);
            }
            Err(Chyba::Ine(format!(
                "Titulky sa vo videu nepodarilo nahradiť: {d}. Video ostalo bez zmeny, prepis je uložený – skús to znova."
            )))
        }
    }
}

/// Čo je vo videu, keď výmena ohlásila neúspech.
#[derive(Debug, PartialEq)]
enum PoVymene {
    /// nová stopa tam predsa je – predošlé titulky sú už len odložené
    Vymenene,
    /// nová stopa tam určite nie je – odložená kópia je zbytočná
    Povodne,
    /// video sa nedá prečítať – odložená kópia ostáva
    Neiste,
}

fn po_nevydarenej_vymene(
    stopy: Option<&[crate::media::InfoStopy]>,
    jazyk: &str,
    id: &str,
) -> PoVymene {
    match stopy {
        None => PoVymene::Neiste,
        Some(s) if je_od_ulohy(s, jazyk, id) => PoVymene::Vymenene,
        Some(_) => PoVymene::Povodne,
    }
}

// ---------------------------------------------------------------------------------------------
// Predošlé titulky z dabingu
// ---------------------------------------------------------------------------------------------

/// Odložená stopa, ktorú nahradila úloha `id`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Predosle {
    id: String,
    video: String,
    jazyk: String,
    /// štítok pôvodnej stopy, bez zmeny
    znacka: String,
}

fn priecinok_predosleho(id: &str) -> PathBuf {
    rec::koren().join("predosle").join(id)
}

fn nacitaj_predosle(id: &str) -> Option<Predosle> {
    // id je zo štítku v súbore – nikdy nesmie byť cestou
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let d = priecinok_predosleho(id);
    let p: Predosle = serde_json::from_slice(&std::fs::read(d.join("zaznam.json")).ok()?).ok()?;
    d.join("titulky.srt").is_file().then_some(p)
}

fn zmaz_predosle(id: &str) {
    if nacitaj_predosle(id).is_some() {
        let _ = std::fs::remove_dir_all(priecinok_predosleho(id));
    }
}

/// Pred nahradením: pôvodné titulky trvalo na disk.
async fn odloz_predosle(l: &Listok, video: &Path, stopa: usize, stary: &Stitok) -> Vysledok<()> {
    let (video, l, znacka) = (video.to_path_buf(), l.clone(), stary.znacka());
    tokio::task::spawn_blocking(move || {
        let t = vloz::titulky_zo_stopy(&video, stopa)?;
        let d = priecinok_predosleho(&l.id);
        zapis_trvalo(&d.join("titulky.srt"), na_srt(&t).as_bytes())?;
        zapis_json_trvalo(
            &d.join("zaznam.json"),
            &Predosle {
                id: l.id.clone(),
                video: l.video.clone(),
                jazyk: l.jazyk.clone(),
                znacka,
            },
        )?;
        Ok(())
    })
    .await
    .map_err(|e| Chyba::Ine(e.to_string()))?
}

/// Vráti titulky z dabingu, ktoré boli vo videu pred úlohou `id`.
pub async fn vrat(v: &Arc<Vnutro>, id: &str, cesta: &str) -> Vysledok<Value> {
    let p = nacitaj_predosle(id)
        .ok_or_else(|| Chyba::Ine("Predošlé titulky už nie sú odložené.".into()))?;
    let video = PathBuf::from(if cesta.is_empty() { &p.video } else { cesta });
    if v_rade(v, &video) || preklady::chraneny(v, &video) {
        return Err(Chyba::Ine(
            "Video je práve v rade – počkaj, kým skončí.".into(),
        ));
    }
    let povodne = vloz::stopy_suboru(&video).await?;
    let i = povodne
        .stopy
        .iter()
        .position(|s| nasa(s, &p.jazyk).is_some_and(|x| x.vymena == p.id))
        .ok_or_else(|| Chyba::Ine("Vo videu už nie sú titulky, ktoré sa majú vrátiť.".into()))?;
    let stopa = Stopa {
        kod: p.jazyk.clone(),
        cesta: priecinok_predosleho(id).join("titulky.srt"),
        povod: Povod::Rec,
        original: false,
        znacka: Some(p.znacka.clone()),
    };
    match vloz::vymen(
        &video,
        &vloz::odtlacok_stop(&povodne.stopy),
        &[Vymena {
            stopa: i,
            nova: stopa,
        }],
        &CancellationToken::new(),
    )
    .await?
    {
        Vlozenie::DoSuboru => {
            zmaz_predosle(id);
            v.dabing.lock().unwrap().uprav(id, |u| {
                u.vratit = false;
                u.dovod = "Vrátené predošlé titulky.".into();
            });
            v.zapis(format!(
                "↩ {} – vrátené predošlé titulky z dabingu",
                video.file_name().unwrap_or_default().to_string_lossy()
            ));
            Ok(json!(true))
        }
        Vlozenie::Vedla(d) => Err(Chyba::Ine(format!(
            "Predošlé titulky sa nepodarilo vrátiť: {d}. Video ostalo bez zmeny."
        ))),
    }
}

#[cfg(test)]
mod testy {
    use super::*;

    #[test]
    fn predosle_titulky_sa_zmazu_len_ked_vymena_urcite_nebola() {
        let stopa = |id: &str| {
            let mut z = Stitok::novy(REC, "cs", "cs", "dabing", json!({}), &[]);
            z.vymena = id.into();
            crate::media::InfoStopy {
                kodek: crate::media::Kodek::Srt,
                konfig: vec![],
                sirka: 0,
                vyska: 0,
                frekvencia: 0,
                kanaly: 0,
                jazyk: Some("cze".into()),
                nazov: None,
                znacka: Some(z.znacka()),
            }
        };
        let po = |s: Option<&[crate::media::InfoStopy]>| po_nevydarenej_vymene(s, "cs", "nova");
        assert_eq!(po(None), PoVymene::Neiste);
        assert_eq!(po(Some(&[stopa("stara")])), PoVymene::Povodne);
        assert_eq!(po(Some(&[stopa("nova")])), PoVymene::Vymenene);
    }
}
