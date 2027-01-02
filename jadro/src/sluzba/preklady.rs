//! Priečinok prekladov a rad prekladov IRIS.
//!
//! Priečinok prekladov (`preklad_priecinok`, predvolene `<priečinok sťahovania>/Preklady`) má
//! podpriečinky, ktoré vytvorí Kometa: [`NA_PREKLAD`] (sem si človek dáva svoje súbory),
//! [`PREKLADA_SA`] (videá, ktoré čakajú na preklad alebo sa prekladajú) a [`PRELOZENE`] (hotové –
//! ostávajú tam natrvalo).
//!
//! - Video z YouTube, ktoré dostane preklad IRIS, sa po stiahnutí uloží do „2 Prekladá sa“
//!   (kanál do podpriečinka s názvom kanála, jednotlivé video do priečinka s názvom videa), vedľa
//!   neho titulky ako .srt (aj titulky originálu – podklad prekladu) a **lístok úlohy**
//!   `<video>.preklad.json` s kópiou v `~/.kometa/preklad/rad/`. Rad prežije zatvorenie Komety
//!   (obnoví sa pri štarte).
//! - Úloha radu preloží titulky ([`ziskaj::preloz_iris`]), skontroluje, že video sa medzitým
//!   nezmenilo (veľkosť a čas zmeny z lístka), vloží titulky do videa (nový súbor vedľa →
//!   kontrola → nahradenie, [`vloz`]) a presunie ho do „3 Preložené“. Keď video zmizlo alebo sa
//!   zmenilo, úloha sa zastaví a preklad sa uloží ako .srt do „3 Preložené“ s dôvodom – nič sa
//!   neprepíše.
//! - Priečinok zo „1 Na preklad“ (karta Titulky a preklad) sa presúva celý so všetkým obsahom
//!   a do „3 Preložené“ ide až po preložení všetkých videí v ňom.
//! - Presun na tom istom disku = premenovanie; na iný disk kópia → overenie veľkosti → zmazanie
//!   pôvodného ([`presun`]). Nič sa neprepíše (obsadené meno dostane číslo).
//!
//! **Ochrana:** položky frontu, ktoré čakajú na preklad, a súbory v „1 Na preklad“ a „2 Prekladá
//! sa“ (aj v „3 Preložené“) hromadné mazanie a čistenie frontu nezoberie – úloha sa dá odstrániť
//! len výslovným „Zrušiť preklad“ (súbory ostanú).

use super::fronta::PrekladPolozky;
use super::spracovanie::titulky::evidencia;
use super::spracovanie::titulky::iris::IrisPrekladac;
use super::spracovanie::titulky::povod::{self, Stitok};
use super::spracovanie::titulky::vloz::{self, Vlozenie};
use super::spracovanie::titulky::ziskaj::{self, Prekladac, Stopa};
use super::spracovanie::ulohy::Rad;
use super::titulky::Povod;
use super::{vymena, Vnutro};
use crate::chyba::{Chyba, Vysledok};
use crate::jazyk::zaklad;
use crate::media::srt::Titulok;
use crate::media::Doplnky;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::UNIX_EPOCH;
use tokio_util::sync::CancellationToken;

/// Súbory a priečinky, ktoré si človek dá preložiť (karta Titulky a preklad).
pub const NA_PREKLAD: &str = "1 Na preklad";
/// Videá, ktoré čakajú na preklad alebo sa prekladajú.
pub const PREKLADA_SA: &str = "2 Prekladá sa";
/// Preložené videá – ostávajú tu natrvalo.
pub const PRELOZENE: &str = "3 Preložené";

/// Prípona lístka úlohy vedľa videa.
const PRIPONA_LISTKA: &str = "preklad.json";

// ---------------------------------------------------------------------------------------------
// Priečinky
// ---------------------------------------------------------------------------------------------

/// Priečinok prekladov podľa nastavení.
pub fn koren(v: &Vnutro) -> PathBuf {
    super::preklad::priecinok_prekladov(&v.nastavenia.lock().unwrap())
}

/// Vytvorí podpriečinky prekladov; vráti (1 Na preklad, 2 Prekladá sa, 3 Preložené).
pub fn priprav(koren: &Path) -> io::Result<[PathBuf; 3]> {
    let p = [
        koren.join(NA_PREKLAD),
        koren.join(PREKLADA_SA),
        koren.join(PRELOZENE),
    ];
    for x in &p {
        std::fs::create_dir_all(x)?;
    }
    Ok(p)
}

/// Cesta na porovnanie: najdlhší existujúci predok kanonicky (Windows `\\?\`, macOS `/private`)
/// a zvyšok bez „.“ a „..“ – aby sa dali porovnať existujúce aj ešte neexistujúce cesty.
fn na_porovnanie(p: &Path) -> PathBuf {
    let mut zvysok: Vec<std::ffi::OsString> = vec![];
    let mut predok = p.to_path_buf();
    loop {
        if let Ok(k) = std::fs::canonicalize(&predok) {
            let mut out = k;
            for c in zvysok.iter().rev() {
                if c == ".." {
                    out.pop();
                } else if c != "." {
                    out.push(c);
                }
            }
            return out;
        }
        match (
            predok.file_name().map(|x| x.to_os_string()),
            predok.parent(),
        ) {
            (Some(n), Some(r)) => {
                zvysok.push(n);
                predok = r.to_path_buf();
            }
            _ => return p.to_path_buf(),
        }
    }
}

/// Je cesta v priečinku prekladov (v ktoromkoľvek podpriečinku)?
pub fn v_prekladoch(koren: &Path, cesta: &Path) -> bool {
    if koren.as_os_str().is_empty() {
        return false;
    }
    let (k, c) = (na_porovnanie(koren), na_porovnanie(cesta));
    if cfg!(windows) {
        let (k, c) = (
            k.to_string_lossy().to_lowercase(),
            c.to_string_lossy().to_lowercase(),
        );
        c == k || c.starts_with(&format!("{}\\", k.trim_end_matches('\\')))
    } else {
        c.starts_with(&k)
    }
}

/// Je cesta v „1 Na preklad“ alebo „2 Prekladá sa“ (tam Kometa nič nemaže ani nepresúva sama)?
pub fn chraneny_subor(koren: &Path, cesta: &Path) -> bool {
    v_prekladoch(&koren.join(NA_PREKLAD), cesta) || v_prekladoch(&koren.join(PREKLADA_SA), cesta)
}

/// Súbor sa nesmie zmazať ani presunúť: čaká na preklad alebo na výmenu prekladu (v ktoromkoľvek
/// priečinku).
pub fn chraneny(v: &Vnutro, cesta: &Path) -> bool {
    chraneny_subor(&koren(v), cesta) || vymena::vo_vymene(v, cesta)
}

/// Rovnaký súbor (bez ohľadu na zápis cesty)? Najprv podľa mena – pri tisícoch súborov by sa
/// inak na disk siahalo zbytočne.
pub fn rovnaka_cesta(a: &Path, b: &Path) -> bool {
    let meno = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_lowercase());
    a == b || meno(a) == meno(b) && na_porovnanie(a) == na_porovnanie(b)
}

/// Voľné meno priečinka: „Názov“, inak „Názov (2)“…
fn volny_priecinok(p: PathBuf) -> PathBuf {
    if !p.exists() {
        return p;
    }
    let meno = p
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    (2..)
        .map(|i| p.with_file_name(format!("{meno} ({i})")))
        .find(|c| !c.exists())
        .unwrap_or(p)
}

fn velkost_stromu(p: &Path) -> io::Result<Vec<(PathBuf, u64)>> {
    let mut out = vec![];
    let m = std::fs::symlink_metadata(p)?;
    if m.is_dir() {
        let mut polozky: Vec<_> = std::fs::read_dir(p)?.flatten().map(|e| e.path()).collect();
        polozky.sort();
        for c in polozky {
            for (x, n) in velkost_stromu(&c)? {
                out.push((x, n));
            }
        }
    } else {
        out.push((p.to_path_buf(), m.len()));
    }
    Ok(out)
}

fn kopiruj_strom(z: &Path, do_: &Path) -> io::Result<()> {
    let m = std::fs::symlink_metadata(z)?;
    if m.is_dir() {
        std::fs::create_dir_all(do_)?;
        for e in std::fs::read_dir(z)?.flatten() {
            kopiruj_strom(&e.path(), &do_.join(e.file_name()))?;
        }
    } else {
        std::fs::copy(z, do_)?;
    }
    Ok(())
}

/// Presunie súbor alebo priečinok na voľné miesto `ciel` (obsadené meno dostane číslo, nič sa
/// neprepíše). Na tom istom disku premenovanie, inak kópia → overenie veľkosti každého súboru
/// → zmazanie pôvodného. Vráti skutočný cieľ.
pub fn presun(z: &Path, ciel: &Path) -> io::Result<PathBuf> {
    let je_priecinok = std::fs::symlink_metadata(z)?.is_dir();
    if let Some(d) = ciel.parent() {
        std::fs::create_dir_all(d)?;
    }
    let ciel = if je_priecinok {
        volny_priecinok(ciel.to_path_buf())
    } else {
        vloz::jedinecna(ciel.to_path_buf())
    };
    match std::fs::rename(z, &ciel) {
        Ok(()) => return Ok(ciel),
        Err(e)
            if e.kind() == io::ErrorKind::CrossesDevices
                || crate::preklad::modely::iny_disk(z, ciel.parent().unwrap_or(&ciel)) => {}
        Err(e) => return Err(e),
    }
    // iný disk: kópia pod dočasným menom → overenie → premenovanie → zmazanie pôvodného
    let meno = ciel
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let docasny = ciel.with_file_name(format!(".{meno}.kometa-presun"));
    let _ = std::fs::remove_dir_all(&docasny);
    let _ = std::fs::remove_file(&docasny);
    let upratat = |d: &Path| {
        let _ = std::fs::remove_dir_all(d);
        let _ = std::fs::remove_file(d);
    };
    if let Err(e) = kopiruj_strom(z, &docasny) {
        upratat(&docasny);
        return Err(e);
    }
    let povodne = velkost_stromu(z)?;
    let kopia = velkost_stromu(&docasny)?;
    let sedi = povodne.len() == kopia.len()
        && povodne.iter().zip(&kopia).all(|((a, x), (b, y))| {
            x == y && a.strip_prefix(z).ok() == b.strip_prefix(&docasny).ok()
        });
    if !sedi {
        upratat(&docasny);
        return Err(io::Error::other(
            "kópia na iný disk nesedí (veľkosť) – pôvodný súbor ostal",
        ));
    }
    std::fs::rename(&docasny, &ciel)?;
    if je_priecinok {
        std::fs::remove_dir_all(z)?;
    } else {
        std::fs::remove_file(z)?;
    }
    Ok(ciel)
}

/// Prázdny priečinok zmaže (a prázdnych rodičov až po `koren`, ten nie).
fn zmaz_prazdne(mut d: PathBuf, koren: &Path) {
    while d != koren && d.starts_with(koren) {
        if std::fs::remove_dir(&d).is_err() {
            break;
        }
        if !d.pop() {
            break;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Lístok úlohy
// ---------------------------------------------------------------------------------------------

/// Titulky vedľa videa, ktoré úloha pozná.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StopaListka {
    /// kód jazyka stopy (napr. „cs“)
    pub kod: String,
    /// meno súboru .srt vedľa videa
    pub subor: String,
    /// pôvod: „autor“, „rozpoznane“, „preklad_zdroja“, „iris“, „rec“
    pub povod: String,
    /// pri IRIS: jazyk, z ktorého sa prekladalo
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub z: String,
    #[serde(default)]
    pub original: bool,
    /// vloží sa do videa (titulky originálu len ako podklad prekladu sa nevkladajú)
    #[serde(default = "ano")]
    pub vlozit: bool,
    /// štítok strojového prekladu – značka stopy vo videu (pozri [`Stitok`])
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub znacka: String,
}

fn ano() -> bool {
    true
}

fn povod_text(p: Povod) -> (String, String) {
    match p {
        Povod::Autor => ("autor".into(), String::new()),
        Povod::Rozpoznane => ("rozpoznane".into(), String::new()),
        Povod::PrekladZdroja => ("preklad_zdroja".into(), String::new()),
        Povod::PrekladIris { z } => ("iris".into(), z.to_string()),
        Povod::Rec => ("rec".into(), String::new()),
    }
}

fn povod_z_textu(p: &str, z: &str) -> Povod {
    match p {
        "rozpoznane" => Povod::Rozpoznane,
        "preklad_zdroja" => Povod::PrekladZdroja,
        "iris" => Povod::PrekladIris {
            z: crate::jazyk::podla_kodu(z).map(|j| j.kod).unwrap_or("und"),
        },
        "rec" => Povod::Rec,
        _ => Povod::Autor,
    }
}

impl StopaListka {
    pub fn z_povodu(kod: &str, subor: &str, povod: Povod, original: bool, vlozit: bool) -> Self {
        let (povod, z) = povod_text(povod);
        StopaListka {
            kod: kod.to_string(),
            subor: subor.to_string(),
            povod,
            z,
            original,
            vlozit,
            znacka: String::new(),
        }
    }
    pub fn povod(&self) -> Povod {
        povod_z_textu(&self.povod, &self.z)
    }
}

/// Údaje o videu, ktoré sa pri vložení titulkov zapíšu do súboru znova.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DoplnkyListka {
    #[serde(default)]
    pub titul: String,
    #[serde(default)]
    pub povodny_titul: Option<String>,
    #[serde(default)]
    pub autor: Option<String>,
    #[serde(default)]
    pub datum: Option<String>,
    #[serde(default)]
    pub zdroj: Option<String>,
    #[serde(default)]
    pub popis: Option<String>,
    /// (začiatok v ns, názov)
    #[serde(default)]
    pub kapitoly: Vec<(i64, String)>,
    /// meno súboru s obrázkom vedľa videa
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub obal: String,
    #[serde(default)]
    pub trvanie: Option<i64>,
}

impl DoplnkyListka {
    pub fn z_doplnkov(d: &Doplnky, obal: &str) -> Self {
        DoplnkyListka {
            titul: d.titul.clone(),
            povodny_titul: d.povodny_titul.clone(),
            autor: d.autor.clone(),
            datum: d.datum.clone(),
            zdroj: d.zdroj.clone(),
            popis: d.popis.clone(),
            kapitoly: d.kapitoly.iter().map(|k| (k.od, k.nazov.clone())).collect(),
            obal: obal.to_string(),
            trvanie: d.trvanie,
        }
    }
}

/// Lístok úlohy prekladu (JSON vedľa videa a kópia v `~/.kometa/preklad/rad/`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Listok {
    pub verzia: u32,
    pub id: String,
    /// položka frontu (prázdne = z karty Titulky a preklad)
    #[serde(default)]
    pub polozka: String,
    pub nazov: String,
    /// video (alebo pri samotných titulkoch .srt) v „2 Prekladá sa“
    pub video: String,
    /// veľkosť a čas zmeny videa, keď sa lístok zapísal (video sa nesmie zmeniť)
    pub velkost: u64,
    pub zmenene_ms: u64,
    /// jazyk zdroja (originálu), napr. „ru“
    pub z: String,
    /// cieľové jazyky, napr. ["cs", "sk"]
    pub ciele: Vec<String>,
    /// titulky originálu (podklad prekladu) – meno súboru vedľa videa
    pub zdroj: String,
    /// titulky vedľa videa (aj hotové preklady IRIS)
    #[serde(default)]
    pub titulky: Vec<StopaListka>,
    /// titulky aj ako .srt vedľa videa
    #[serde(default)]
    pub aj_srt: bool,
    /// pôvodný jazyk videa (pravidlo predvolených titulkov)
    #[serde(default)]
    pub orig: Option<String>,
    /// údaje o videu na zápis (None = súbor odinakiaľ – údaje sa nevedia)
    #[serde(default)]
    pub doplnky: Option<DoplnkyListka>,
    /// priečinok prekladov, v ktorom úloha je
    pub koren: String,
    /// relatívna cesta podpriečinka v „2 Prekladá sa“ / „3 Preložené“ (kanál, názov videa)
    #[serde(default)]
    pub cast: String,
    /// priečinok (relatívne k „2 Prekladá sa“), ktorý sa do „3 Preložené“ presunie celý, keď sú
    /// hotové všetky jeho videá
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub skupina: String,
    /// len titulky (vstup .srt) – výsledok sú .srt
    #[serde(default)]
    pub len_titulky: bool,
    /// titulky sú už vložené do videa (po reštarte sa nevkladajú znova, len sa video presunie)
    #[serde(default)]
    pub vlozene: bool,
    /// výmena staršieho prekladu na mieste (súbor sa nikam nepresúva) – pozri [`super::vymena`]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vymena: Option<vymena::VymenaListka>,
    /// caka | bezi | prelozene | chyba | hotovo | zastavene | zrusene
    pub stav: String,
    #[serde(default)]
    pub dovod: String,
    #[serde(default)]
    pub vytvorene: f64,
}

impl Listok {
    pub fn video(&self) -> PathBuf {
        PathBuf::from(&self.video)
    }
    fn priecinok(&self) -> PathBuf {
        self.video()
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default()
    }
    /// Úloha skončila (nič už nerobí).
    pub fn skoncila(&self) -> bool {
        matches!(self.stav.as_str(), "hotovo" | "zastavene" | "zrusene")
    }
}

/// Veľkosť a čas zmeny súboru (ms od 1970).
pub fn odtlacok(p: &Path) -> Option<(u64, u64)> {
    let m = std::fs::metadata(p).ok()?;
    let cas = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    Some((m.len(), cas))
}

/// Priečinok kópií lístkov (`~/.kometa/preklad/rad`).
pub fn priecinok_radu() -> PathBuf {
    super::nastavenia::priecinok_nastaveni()
        .join("preklad")
        .join("rad")
}

/// Lístok vedľa videa: „<meno videa>.preklad.json“.
pub fn listok_vedla(video: &Path) -> PathBuf {
    let meno = video
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    video.with_file_name(format!("{meno}.{PRIPONA_LISTKA}"))
}

/// Uloží lístok vedľa videa aj do radu (kópia v radu je hlavná – podľa nej sa rad obnoví). Pri
/// výmene na mieste a po skončení len do radu – do priečinkov človeka sa nič nepridáva.
pub fn uloz_listok(l: &Listok) -> io::Result<()> {
    evidencia::zapis_json(&priecinok_radu().join(format!("{}.json", l.id)), l)?;
    if l.vymena.is_none() && !l.skoncila() && !l.video.is_empty() && l.priecinok().is_dir() {
        let _ = evidencia::zapis_json(&listok_vedla(&l.video()), l);
    }
    Ok(())
}

/// Ako [`uloz_listok`], ale lístok v rade prežije aj výpadok prúdu – pred nahradením videa.
pub fn uloz_listok_trvalo(l: &Listok) -> io::Result<()> {
    uloz_listok(l)?;
    evidencia::zapis_json_trvalo(&priecinok_radu().join(format!("{}.json", l.id)), l)
}

/// Zmaže lístok z radu aj vedľa videa.
fn zmaz_listok(l: &Listok) {
    let _ = std::fs::remove_file(priecinok_radu().join(format!("{}.json", l.id)));
    if l.vymena.is_none() {
        let _ = std::fs::remove_file(listok_vedla(&l.video()));
    }
}

/// Lístky, ktoré Kometa 2.8.0 zabudla v „3 Preložené“ (po preložení celého priečinka): zmaže len
/// súbor „<video>.preklad.json“, ktorý je naozaj lístkom **skončenej** úlohy toho videa a v rade už
/// nie je.
fn uprac_zabudnute_listky(prelozene: &Path) {
    fn prejdi(d: &Path, hlbka: usize) {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let (p, typ) = (e.path(), e.file_type());
            if typ.as_ref().is_ok_and(|t| t.is_dir()) {
                if hlbka < 6 {
                    prejdi(&p, hlbka + 1);
                }
                continue;
            }
            let meno = e.file_name().to_string_lossy().into_owned();
            let Some(video) = meno.strip_suffix(&format!(".{PRIPONA_LISTKA}")) else {
                continue;
            };
            let nas = std::fs::read(&p)
                .ok()
                .and_then(|b| serde_json::from_slice::<Listok>(&b).ok())
                .is_some_and(|l| {
                    l.skoncila()
                        && !l.id.is_empty()
                        && l.video().file_name().is_some_and(|n| n == video)
                        && nacitaj_listok(&l.id).is_none()
                });
            if nas {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
    prejdi(prelozene, 0);
}

/// Lístky v rade (staršie prvé).
pub fn listky() -> Vec<Listok> {
    let mut out: Vec<Listok> = std::fs::read_dir(priecinok_radu())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok())
        .collect();
    out.sort_by(|a: &Listok, b: &Listok| a.vytvorene.total_cmp(&b.vytvorene));
    out
}

fn nacitaj_listok(id: &str) -> Option<Listok> {
    serde_json::from_slice(&std::fs::read(priecinok_radu().join(format!("{id}.json"))).ok()?).ok()
}

// ---------------------------------------------------------------------------------------------
// Stav pre okno
// ---------------------------------------------------------------------------------------------

/// Úloha prekladu v okne (karta Titulky a preklad, položka frontu).
#[derive(Clone, Debug, Default, Serialize)]
pub struct UlohaOkna {
    pub id: String,
    pub polozka: String,
    pub nazov: String,
    /// meno súboru videa (titulkov)
    pub subor: String,
    pub ciele: Vec<String>,
    /// caka | bezi | hotovo | chyba | zastavene | zrusene
    pub stav: String,
    pub text: String,
    pub podiel: Option<f64>,
    pub dovod: String,
    /// kde je výsledok (po skončení)
    pub vysledok: String,
    /// „“ = nový preklad, „vymena“ = výmena staršieho prekladu, „vratenie“ = návrat predošlého
    pub druh: String,
    /// celá cesta videa (pri výmene – ostáva na mieste)
    pub cesta: String,
    /// záznam odloženého prekladu, ktorý sa dá vrátiť (po výmene)
    pub predosly: String,
}

/// Stav prekladov.
#[derive(Default)]
pub struct StavPrekladov {
    pub ulohy: Vec<UlohaOkna>,
    /// úlohy zrušené človekom („Zrušiť preklad“) – zrušenie nie je pauza
    zrusene: HashSet<String>,
    /// ukážka pred výmenou starších prekladov
    pub ukazka: vymena::StavUkazky,
}

impl StavPrekladov {
    pub fn uprav(&mut self, id: &str, f: impl FnOnce(&mut UlohaOkna)) {
        if let Some(u) = self.ulohy.iter_mut().find(|u| u.id == id) {
            f(u);
        }
    }
}

/// Výsledok úlohy pre súhrn dávky.
struct Vysledok1 {
    ok: bool,
    /// výmena alebo vrátenie prekladu (nie nový preklad)
    vymena: bool,
}

/// Rad úloh prekladu.
static RAD: LazyLock<Rad<Vysledok1>> = LazyLock::new(Rad::default);

fn uloha_okna(l: &Listok) -> UlohaOkna {
    UlohaOkna {
        id: l.id.clone(),
        polozka: l.polozka.clone(),
        nazov: l.nazov.clone(),
        subor: l
            .video()
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
        ciele: l.ciele.clone(),
        stav: match l.stav.as_str() {
            "prelozene" | "vlozene" | "bezi" => "caka".into(),
            s => s.into(),
        },
        text: String::new(),
        podiel: None,
        dovod: l.dovod.clone(),
        vysledok: String::new(),
        druh: l
            .vymena
            .as_ref()
            .map(|x| x.druh.clone())
            .unwrap_or_default(),
        cesta: l
            .vymena
            .as_ref()
            .map(|_| l.video.clone())
            .unwrap_or_default(),
        predosly: String::new(),
    }
}

/// Zapíše stav úlohy do okna a k položke frontu.
fn nastav_stav(v: &Vnutro, l: &Listok, stav: &str, dovod: &str, vysledok: Option<&Path>) {
    v.preklady.lock().unwrap().uprav(&l.id, |u| {
        u.stav = stav.into();
        u.dovod = dovod.into();
        u.text.clear();
        u.podiel = None;
        if let Some(c) = vysledok {
            u.vysledok = c.to_string_lossy().into_owned();
            u.subor = c
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
        }
    });
    if l.polozka.is_empty() {
        return;
    }
    let mut f = v.fronta.lock().unwrap();
    f.uprav(&l.polozka, |x| {
        let p = x.preklad.get_or_insert_with(PrekladPolozky::default);
        p.stav = stav.into();
        p.vymena = l.vymena.is_some();
        p.dovod = dovod.into();
        p.uloha = l.id.clone();
        p.jazyky = l.ciele.clone();
        p.text.clear();
        p.podiel = None;
        if let Some(c) = vysledok.filter(|_| stav == "hotovo") {
            x.subor = c.to_string_lossy().into_owned();
        }
    });
    f.uloz(true);
}

pub(super) fn hlas_priebeh(v: &Vnutro, l: &Listok, text: &str, podiel: Option<f64>) {
    v.preklady.lock().unwrap().uprav(&l.id, |u| {
        u.stav = "bezi".into();
        u.text = text.into();
        u.podiel = podiel;
    });
    if !l.polozka.is_empty() {
        v.fronta.lock().unwrap().uprav(&l.polozka, |x| {
            if let Some(p) = x.preklad.as_mut() {
                p.stav = "bezi".into();
                p.text = text.into();
                p.podiel = podiel;
            }
        });
    }
}

/// Stav pre okno (`stav.preklady`).
pub fn pre_okno(v: &Vnutro) -> Value {
    let koren = koren(v);
    let s = v.preklady.lock().unwrap();
    let (bezi, caka) = RAD.stav();
    json!({
        "ulohy": s.ulohy,
        "bezi": bezi,
        "caka": caka,
        "priecinok": koren.to_string_lossy(),
        "prelozene": koren.join(PRELOZENE).to_string_lossy(),
        "ukazka": s.ukazka.pre_okno(),
    })
}

// ---------------------------------------------------------------------------------------------
// Rad
// ---------------------------------------------------------------------------------------------

/// Zaradí úlohu z lístka (už uloženého) do radu prekladov.
pub fn zarad(v: &Arc<Vnutro>, l: &Listok) {
    {
        let mut s = v.preklady.lock().unwrap();
        s.zrusene.remove(&l.id);
        match s.ulohy.iter_mut().find(|u| u.id == l.id) {
            Some(u) => *u = uloha_okna(l),
            None => s.ulohy.push(uloha_okna(l)),
        }
    }
    nastav_stav(v, l, "caka", "", None);
    let (v1, v2, id) = (v.clone(), v.clone(), l.id.clone());
    RAD.pridaj(
        &l.id,
        move |zrus| async move { uloha(&v1, &id, zrus).await },
        move |vysledky| suhrn(&v2, &vysledky),
        |p| v.rt_spawn(p),
    );
}

/// Spustí úlohu podľa id lístka (po stiahnutí videa, ktoré čaká na preklad).
pub fn spusti(v: &Arc<Vnutro>, id: &str) {
    if RAD.obsahuje(id) {
        return;
    }
    if let Some(l) = nacitaj_listok(id).filter(|l| !l.skoncila() && l.stav != "chyba") {
        zarad(v, &l);
    }
}

/// Po štarte Komety: obnoví rad z lístkov v `~/.kometa/preklad/rad/`.
pub fn obnov(v: &Arc<Vnutro>) {
    // skôr než sa čokoľvek posúdi: zvyšky po prerušenom nahradení súboru
    for c in super::spracovanie::titulky::nahradenie::uprac_po_starte() {
        v.zapis(format!(
            "ℹ Obnovený súbor po prerušenom zápise: {}",
            c.display()
        ));
    }
    let mut skupiny: Vec<(String, String)> = vec![];
    for l in listky() {
        if l.skoncila() {
            // hotová úloha skupiny čaká na ostatné videá priečinka
            if !l.skupina.is_empty() {
                skupiny.push((l.koren.clone(), l.skupina.clone()));
                v.preklady.lock().unwrap().ulohy.push(uloha_okna(&l));
            } else {
                zmaz_listok(&l);
            }
            continue;
        }
        if l.stav == "chyba" {
            // chyba ostane – človek ju skúsi znova alebo zruší
            v.preklady.lock().unwrap().ulohy.push(uloha_okna(&l));
            nastav_stav(v, &l, "chyba", &l.dovod, None);
            continue;
        }
        zarad(v, &l);
    }
    vymena::uprac_zvysky();
    skupiny.dedup();
    for (k, s) in skupiny {
        skus_presunut_skupinu(v, Path::new(&k), &s);
    }
    let prelozene = koren(v).join(PRELOZENE);
    v.rt_spawn(async move {
        let _ = tokio::task::spawn_blocking(move || uprac_zabudnute_listky(&prelozene)).await;
    });
    // položka frontu čaká na preklad, ale lístok zmizol: chyba s dôvodom (ochrana ostane, kým
    // človek preklad nezruší)
    let rad = priecinok_radu();
    let mut f = v.fronta.lock().unwrap();
    let mut zmena = false;
    for x in f.polozky.iter_mut() {
        if let Some(p) = x.preklad.as_mut().filter(|p| {
            p.chraneny() && p.stav != "chyba" && !rad.join(format!("{}.json", p.uloha)).is_file()
        }) {
            p.stav = "chyba".into();
            p.dovod = "lístok úlohy prekladu chýba – zruš preklad (súbory ostanú)".into();
            zmena = true;
        }
    }
    if zmena {
        f.uloz(true);
    }
}

/// „Zrušiť preklad“: úloha sa zruší (čakajúca vyradí, bežiaca zastaví), lístok sa zmaže, súbory
/// ostanú, kde sú. Vráti, či taká úloha bola.
pub fn zrus(v: &Arc<Vnutro>, id: &str) -> bool {
    let l = nacitaj_listok(id);
    let bola = l.is_some() || v.preklady.lock().unwrap().ulohy.iter().any(|u| u.id == id);
    v.preklady.lock().unwrap().zrusene.insert(id.to_string());
    let bezi = RAD.stav().0.as_deref() == Some(id);
    RAD.zrus(id);
    if let Some(l) = &l {
        // bežiaca úloha sa zastaví sama a zapíše stav; čakajúca a chybná hneď
        if !bezi {
            v.preklady.lock().unwrap().zrusene.remove(id);
            ukonci_zrusenu(v, l);
        }
    } else {
        // položka frontu bez lístka (napr. lístok zmizol): ochrana preč
        let mut f = v.fronta.lock().unwrap();
        for x in f.polozky.iter_mut() {
            if x.preklad.as_ref().is_some_and(|p| p.uloha == id) {
                if let Some(p) = x.preklad.as_mut() {
                    p.stav = "zrusene".into();
                }
            }
        }
        f.uloz(true);
        v.preklady
            .lock()
            .unwrap()
            .uprav(id, |u| u.stav = "zrusene".into());
    }
    bola
}

fn ukonci_zrusenu(v: &Arc<Vnutro>, l: &Listok) {
    let mut l = l.clone();
    l.stav = "zrusene".into();
    if l.skupina.is_empty() {
        zmaz_listok(&l);
    } else {
        let _ = uloz_listok(&l);
        skus_presunut_skupinu(v, Path::new(&l.koren), &l.skupina);
    }
    let vymenene = l.vymena.is_some() && vymena::uprac(&l);
    let sprava = match (&l.vymena, vymenene) {
        (None, _) => "Preklad zrušený – súbory ostali na mieste.",
        (_, false) => "Zrušené – video ostalo, ako bolo.",
        // napr. .srt vedľa videa sa nedalo prepísať
        (_, true) => {
            "Zrušené, ale preklad vo videu (alebo jeho časť) už je vymenený. Predošlý sa dá vrátiť."
        }
    };
    nastav_stav(v, &l, "zrusene", sprava, None);
    if vymenene {
        let id = l.id.clone();
        v.preklady.lock().unwrap().uprav(&l.id, |u| u.predosly = id);
    }
    v.zapis(format!("✖ {} – {sprava}", l.nazov));
}

/// Úloha s chybou znova do radu. Vráti, či sa zaradila.
pub fn znova(v: &Arc<Vnutro>, id: &str) -> bool {
    let Some(mut l) = nacitaj_listok(id) else {
        return false;
    };
    if l.stav != "chyba" {
        return false;
    }
    l.stav = if l.vlozene || l.titulky.iter().any(|t| t.povod == "iris") {
        "prelozene".into()
    } else {
        "caka".into()
    };
    l.dovod.clear();
    let _ = uloz_listok(&l);
    zarad(v, &l);
    true
}

/// Skončené úlohy preč zo zoznamu karty (bežiace a čakajúce ostanú).
pub fn vycisti(v: &Vnutro) {
    v.preklady
        .lock()
        .unwrap()
        .ulohy
        .retain(|u| matches!(u.stav.as_str(), "caka" | "bezi" | "chyba"));
}

/// Súhrn po dávke prekladov.
fn suhrn(v: &Vnutro, vysledky: &[Vysledok1]) {
    let spolu = vysledky.len();
    let ok = vysledky.iter().filter(|x| x.ok).count();
    if spolu == 0 {
        return;
    }
    let co = if vysledky.iter().all(|x| x.vymena) {
        "Výmena prekladov je hotová"
    } else {
        "Preložené titulky"
    };
    let t = if ok == spolu {
        format!("{co} pri {spolu} videách.")
    } else {
        format!("{co} pri {ok} z {spolu} videí.")
    };
    v.zapis(format!("🏁 Preklad titulkov IRIS: {t}"));
    v.prostredie
        .oznam_so_strankou("Kometa – preklad titulkov", &t, "preklady");
}

/// Ako úloha skončila.
pub(super) enum Koniec {
    /// preložené a presunuté (cesta k výsledku)
    Hotovo(PathBuf),
    /// zastavená (video zmizlo/zmenilo sa) – dôvod a kam sa uložili .srt
    Zastavene(String, PathBuf),
    /// výmena na mieste – čo sa zmenilo a záznam, z ktorého sa dá vrátiť predošlý preklad
    Vymenene { sprava: String, predosly: String },
}

async fn uloha(v: &Arc<Vnutro>, id: &str, zrus: CancellationToken) -> Vysledok1 {
    let Some(mut l) = nacitaj_listok(id) else {
        return Vysledok1 {
            ok: false,
            vymena: false,
        };
    };
    Vysledok1 {
        ok: uloha_s_listkom(v, &mut l, zrus).await,
        vymena: l.vymena.is_some(),
    }
}

async fn uloha_s_listkom(v: &Arc<Vnutro>, l: &mut Listok, zrus: CancellationToken) -> bool {
    if super::spracovanie::ulohy::TAZKA_PRACA.try_lock().is_err() {
        hlas_priebeh(v, l, "Čaká, kým skončia titulky z dabingu…", None);
    }
    let praca = tokio::select! {
        p = super::spracovanie::ulohy::TAZKA_PRACA.lock() => Some(p),
        _ = zrus.cancelled() => None,
    };
    hlas_priebeh(v, l, "Pripravujem preklad…", None);
    let r = if praca.is_none() {
        Err(Chyba::Pauza)
    } else if l.vymena.is_some() {
        match pockaj_pre_skusku(&zrus).await {
            Ok(()) => vymena::vykonaj(v, l, &zrus).await,
            Err(e) => Err(e),
        }
    } else {
        vykonaj(v, l, &zrus).await
    };
    drop(praca);
    let zrusena = v.preklady.lock().unwrap().zrusene.remove(&l.id);
    match r {
        Ok(Koniec::Hotovo(c)) => {
            l.stav = "hotovo".into();
            if l.skupina.is_empty() {
                zmaz_listok(l);
            } else {
                let _ = uloz_listok(l);
            }
            nastav_stav(v, l, "hotovo", "", Some(&c));
            v.zapis(format!(
                "💬 {} – titulky IRIS {}: {}",
                l.nazov,
                l.ciele
                    .iter()
                    .map(|c| c.to_uppercase())
                    .collect::<Vec<_>>()
                    .join(", "),
                c.display()
            ));
            if !l.skupina.is_empty() {
                skus_presunut_skupinu(v, Path::new(&l.koren), &l.skupina);
            }
            true
        }
        Ok(Koniec::Vymenene { sprava, predosly }) => {
            l.stav = "hotovo".into();
            zmaz_listok(l);
            nastav_stav(v, l, "hotovo", &sprava, Some(&l.video()));
            v.preklady
                .lock()
                .unwrap()
                .uprav(&l.id, |u| u.predosly = predosly);
            v.zapis(format!("🔁 {} – {sprava}", l.nazov));
            true
        }
        Ok(Koniec::Zastavene(dovod, kam)) => {
            l.stav = "zastavene".into();
            l.dovod = dovod.clone();
            if l.skupina.is_empty() {
                zmaz_listok(l);
            } else {
                let _ = uloz_listok(l);
                skus_presunut_skupinu(v, Path::new(&l.koren), &l.skupina);
            }
            nastav_stav(v, l, "zastavene", &dovod, Some(&kam));
            v.zapis(format!("ℹ {} – preklad zastavený: {dovod}", l.nazov));
            false
        }
        Err(Chyba::Pauza) if zrusena => {
            ukonci_zrusenu(v, l);
            false
        }
        Err(Chyba::Pauza) => {
            // zastavené bez zrušenia (zatvorenie): ostane v rade na ďalšie spustenie
            let _ = uloz_listok(l);
            false
        }
        Err(e) => {
            let dovod = e.to_string().lines().next().unwrap_or("").to_string();
            l.stav = "chyba".into();
            l.dovod = dovod.clone();
            let _ = uloz_listok(l);
            nastav_stav(v, l, "chyba", &dovod, None);
            v.zapis(format!("✖ {} – preklad titulkov: {dovod}", l.nazov));
            false
        }
    }
}

pub(super) fn citaj_srt(p: &Path) -> Vysledok<Vec<Titulok>> {
    let t = std::fs::read_to_string(p)
        .map_err(|e| Chyba::Ine(format!("titulky originálu sa nedajú prečítať: {e}")))?;
    Ok(crate::media::srt::z_vtt(t.trim_start_matches('\u{feff}')))
}

/// Preložené titulky jazyka so štítkom.
pub(super) type Oznacene = (String, Vec<Titulok>, Stitok);

/// Pridá k prekladom IRIS štítky (čím a akou cestou vznikli). Číta súbory modelov – volaj mimo
/// vlákien async.
pub(super) fn oznac(
    p: &IrisPrekladac,
    hotove: Vec<(String, Vec<Titulok>)>,
    z: &str,
    sposob: &str,
    original: &str,
) -> Vec<Oznacene> {
    hotove
        .into_iter()
        .map(|(kod, t)| {
            let zaznam = p.povod(&zaklad(z), &zaklad(&kod)).unwrap_or_default();
            let mut s = Stitok::novy(povod::IRIS, z, &kod, sposob, zaznam, &t);
            s.original = original.to_string();
            (kod, t, s)
        })
        .collect()
}

/// Poradie titulkov vo videu: CZ, SK, EN, ostatné, originál na konci.
fn poradie(t: &StopaListka) -> (bool, usize) {
    (
        t.original,
        super::titulky::JAZYKY
            .iter()
            .position(|j| zaklad(&t.kod) == *j)
            .unwrap_or(super::titulky::JAZYKY.len()),
    )
}

/// Sú vo videu už všetky preklady tejto úlohy? Spoznajú sa podľa štítku stopy – má v sebe čas
/// a odtlačok textu, takže iná úloha rovnaký nemá.
fn uz_vlozene(l: &Listok) -> bool {
    let nase: Vec<&str> = l
        .titulky
        .iter()
        .filter(|t| t.vlozit && !t.znacka.is_empty())
        .map(|t| t.znacka.as_str())
        .collect();
    !nase.is_empty()
        && crate::media::otvor(&l.video()).is_ok_and(|c| {
            nase.iter()
                .all(|z| c.stopy().iter().any(|s| s.znacka.as_deref() == Some(*z)))
        })
}

/// Len pre skúšky: kým existuje súbor z premennej `KOMETA_SKUSKA_PREKLAD_CAKA`, úloha čaká (skúšky
/// tak vidia video v „2 Prekladá sa“ a ochranu pred mazaním).
async fn pockaj_pre_skusku(zrus: &CancellationToken) -> Vysledok<()> {
    let Some(f) = std::env::var_os("KOMETA_SKUSKA_PREKLAD_CAKA") else {
        return Ok(());
    };
    while Path::new(&f).exists() {
        if zrus.is_cancelled() {
            return Err(Chyba::Pauza);
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    Ok(())
}

async fn vykonaj(v: &Arc<Vnutro>, l: &mut Listok, zrus: &CancellationToken) -> Vysledok<Koniec> {
    pockaj_pre_skusku(zrus).await?;
    let video = l.video();
    let priecinok = l.priecinok();
    // 1. preklad (ak ešte nie je – po reštarte sa preložené neprekladá znova)
    if l.stav != "prelozene" {
        l.stav = "bezi".into();
        let _ = uloz_listok(l);
        let zdroj = citaj_srt(&priecinok.join(&l.zdroj))?;
        if zdroj.is_empty() {
            return Err(Chyba::Ine(
                "titulky originálu sú prázdne – nie je z čoho prekladať".into(),
            ));
        }
        let (z, ciele) = (l.z.clone(), l.ciele.clone());
        let volby = super::spracovanie::titulky::iris::volby(&v.nastavenia.lock().unwrap());
        let (z2, c2) = (z.clone(), ciele.clone());
        let p = tokio::task::spawn_blocking(move || IrisPrekladac::z_volieb(volby, Some(&z2), &c2))
            .await
            .map_err(|e| Chyba::Ine(e.to_string()))?
            .map_err(Chyba::Ine)?;
        let (v2, l2, zr) = (v.clone(), l.clone(), zrus.clone());
        let pocet = ciele.len().max(1) as f64;
        let ciele2 = ciele.clone();
        // titulky originálu nebudú vo videu ani vedľa neho: odložia sa do evidencie, aby sa video
        // dalo v budúcnosti preložiť znova
        let original = if l.doplnky.is_some() && l.titulky.iter().any(|t| t.original && !t.vlozit) {
            evidencia::odloz_original(&zdroj)
        } else {
            String::new()
        };
        let hotove = tokio::task::spawn_blocking(move || {
            let hotove = ziskaj::preloz_iris(&p, &zdroj, &z, &ciele2, &zr, &|j, h, s| {
                let i = ciele2.iter().position(|c| zaklad(c) == j).unwrap_or(0) as f64;
                let podiel = (i + h as f64 / s.max(1) as f64) / pocet;
                hlas_priebeh(&v2, &l2, &ziskaj::text_priebehu(j, h, s), Some(podiel));
            })?;
            Ok(oznac(&p, hotove, &z, "rad", &original))
        })
        .await
        .map_err(|e| Chyba::Ine(format!("preklad sa prerušil: {e}")))?;
        if zrus.is_cancelled() {
            return Err(Chyba::Pauza);
        }
        let hotove: Vec<Oznacene> = hotove.map_err(|e| match e {
            Chyba::Pauza => Chyba::Pauza,
            e => Chyba::Ine(format!(
                "strojový preklad IRIS zlyhal: {}",
                e.to_string().lines().next().unwrap_or("")
            )),
        })?;
        let kmen = video
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let kmen = if l.len_titulky {
            // „film.ru.srt“ → „film“
            kmen.rsplit_once('.')
                .filter(|(_, j)| zaklad(j) == zaklad(&l.z))
                .map(|(k, _)| k.to_string())
                .unwrap_or(kmen)
        } else {
            kmen
        };
        for (kod, t, stitok) in hotove {
            if t.is_empty() {
                continue;
            }
            evidencia::zapis(&stitok);
            let c = vloz::jedinecna(priecinok.join(format!("{kmen}.{}.srt", zaklad(&kod))));
            tokio::fs::write(&c, crate::media::srt::na_srt(&t)).await?;
            let meno = c
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let povod = Povod::PrekladIris {
                z: crate::jazyk::podla_kodu(&l.z)
                    .map(|j| j.kod)
                    .unwrap_or("und"),
            };
            l.titulky.retain(|x| !(x.povod == "iris" && x.kod == kod));
            l.titulky.push(StopaListka {
                znacka: stitok.znacka(),
                ..StopaListka::z_povodu(&kod, &meno, povod, false, true)
            });
        }
        if !l.titulky.iter().any(|t| t.povod == "iris") {
            return Err(Chyba::Ine("strojový preklad IRIS je prázdny".into()));
        }
        l.stav = "prelozene".into();
        let _ = uloz_listok(l);
    }
    if zrus.is_cancelled() {
        return Err(Chyba::Pauza);
    }
    hlas_priebeh(v, l, "Vkladám titulky…", Some(1.0));
    let koren = PathBuf::from(&l.koren);
    let ciel_priecinok = koren.join(PRELOZENE).join(&l.cast);
    // 2. video sa medzitým nesmie zmeniť (po vložení titulkov má lístok nový odtlačok)
    let teraz = odtlacok(&video);
    if let Some(o) = teraz {
        // Kometa sa zatvorila tesne po nahradení videa, ešte pred zápisom lístka: titulky už v ňom
        // sú (rozhoduje štítok – čas súboru sa nahradením nemení)
        if !l.len_titulky && !l.vlozene && uz_vlozene(l) {
            l.vlozene = true;
            (l.velkost, l.zmenene_ms) = o;
            let _ = uloz_listok(l);
        }
    }
    let zmena = match teraz {
        None => Some("video v „2 Prekladá sa“ zmizlo".to_string()),
        Some((n, cas)) if n != l.velkost || cas != l.zmenene_ms => {
            Some("video v „2 Prekladá sa“ sa medzitým zmenilo".to_string())
        }
        _ => None,
    };
    if let Some(dovod) = zmena {
        // preklad ako .srt do „3 Preložené“, nič sa neprepíše
        let kam = ciel_priecinok.clone();
        std::fs::create_dir_all(&kam)?;
        for t in l.titulky.iter().filter(|t| t.povod == "iris") {
            let z = priecinok.join(&t.subor);
            if z.is_file() {
                presun(&z, &kam.join(&t.subor))?;
            }
        }
        return Ok(Koniec::Zastavene(
            format!("{dovod} – preklad je uložený ako .srt v „{PRELOZENE}“"),
            kam,
        ));
    }
    // 3. vloženie do videa (nový súbor vedľa → kontrola → nahradenie)
    let mut vedla: Option<String> = None;
    let mut vlozene = l.vlozene;
    if !l.len_titulky && !l.vlozene {
        let mut stopy: Vec<&StopaListka> = l
            .titulky
            .iter()
            .filter(|t| t.vlozit && priecinok.join(&t.subor).is_file())
            .collect();
        stopy.sort_by_key(|t| poradie(t));
        let stopy: Vec<Stopa> = stopy
            .into_iter()
            .map(|t| Stopa {
                kod: t.kod.clone(),
                cesta: priecinok.join(&t.subor),
                povod: t.povod(),
                original: t.original,
                znacka: Some(t.znacka.clone()).filter(|z| !z.is_empty()),
            })
            .collect();
        // štítky v lístku musia byť na disku skôr, než sa video nahradí
        uloz_listok_trvalo(l)?;
        let povodne = vloz::stopy_suboru(&video).await?;
        // kapitoly, obrázok a údaje ostanú zo súboru; čo sa preniesť nedá, ostane .srt vedľa
        match vloz::vloz(&video, &povodne, &stopy, l.orig.as_deref(), false).await? {
            Vlozenie::DoSuboru => vlozene = true,
            Vlozenie::Vedla(d) => vedla = Some(d),
        }
    }
    if vlozene && !l.vlozene {
        // po reštarte sa titulky nevložia znova – len sa video presunie
        l.vlozene = true;
        if let Some((n, cas)) = odtlacok(&video) {
            l.velkost = n;
            l.zmenene_ms = cas;
        }
        let _ = uloz_listok(l);
    }
    // pracovné súbory: vložené titulky (ak sa nechcú aj ako .srt), podklad, obrázok, lístok
    if vlozene {
        for t in &l.titulky {
            if !l.aj_srt || !t.vlozit {
                let _ = std::fs::remove_file(priecinok.join(&t.subor));
            }
        }
    }
    if let Some(d) = &l.doplnky {
        if !d.obal.is_empty() {
            let _ = std::fs::remove_file(priecinok.join(&d.obal));
        }
    }
    let _ = std::fs::remove_file(listok_vedla(&video));
    if let Some(d) = &vedla {
        v.zapis(format!(
            "ℹ {} – titulky nie sú vložené do súboru: {d}",
            l.nazov
        ));
    }
    // 4. presun do „3 Preložené“ (skupina: celý priečinok, keď sú hotové všetky videá)
    if !l.skupina.is_empty() {
        return Ok(Koniec::Hotovo(video));
    }
    std::fs::create_dir_all(&ciel_priecinok)?;
    let novy = presun(
        &video,
        &ciel_priecinok.join(video.file_name().unwrap_or_default()),
    )?;
    for t in &l.titulky {
        let z = priecinok.join(&t.subor);
        if z.is_file() {
            let _ = presun(&z, &ciel_priecinok.join(&t.subor));
        }
    }
    zmaz_prazdne(priecinok, &koren.join(PREKLADA_SA));
    Ok(Koniec::Hotovo(novy))
}

/// Keď sú všetky úlohy skupiny (priečinka zo „1 Na preklad“) skončené, presunie celý priečinok
/// do „3 Preložené“ a lístky skupiny zmaže.
fn skus_presunut_skupinu(v: &Vnutro, koren: &Path, skupina: &str) {
    let vsetky: Vec<Listok> = listky()
        .into_iter()
        .filter(|l| l.skupina == skupina && Path::new(&l.koren) == koren)
        .collect();
    if vsetky.is_empty() || !vsetky.iter().all(Listok::skoncila) {
        return;
    }
    let z = koren.join(PREKLADA_SA).join(skupina);
    if z.is_dir() {
        match presun(&z, &koren.join(PRELOZENE).join(skupina)) {
            Ok(novy) => {
                v.zapis(format!(
                    "📁 {skupina} – všetko preložené, priečinok je v „{PRELOZENE}“"
                ));
                let mut s = v.preklady.lock().unwrap();
                for l in &vsetky {
                    s.uprav(&l.id, |u| {
                        if let Ok(rel) = l.video().strip_prefix(&z) {
                            u.vysledok = novy.join(rel).to_string_lossy().into_owned();
                        }
                    });
                }
            }
            Err(e) => {
                v.zapis(format!(
                    "✖ {skupina} – priečinok sa nepodarilo presunúť do „{PRELOZENE}“: {e}"
                ));
                return;
            }
        }
    }
    for l in &vsetky {
        zmaz_listok(l);
    }
}

// ---------------------------------------------------------------------------------------------
// Karta Titulky a preklad: vlastné súbory a priečinky
// ---------------------------------------------------------------------------------------------

/// Prípony, ktoré karta Titulky a preklad hľadá.
pub const PRIPONY: [&str; 5] = ["mkv", "mp4", "m4v", "srt", "vtt"];

pub(super) fn pripona(p: &Path) -> String {
    p.extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default()
}

pub(super) fn je_titulky(p: &Path) -> bool {
    matches!(pripona(p).as_str(), "srt" | "vtt")
}

/// Titulková stopa v súbore.
#[derive(Clone, Debug, Serialize)]
pub struct TitulkyVSubore {
    pub index: usize,
    /// dvojpísmenový kód (prázdny = stopa bez jazyka)
    pub jazyk: String,
    pub nazov: String,
}

/// Súbor nájdený na preklad (karta Titulky a preklad).
#[derive(Clone, Debug, Serialize)]
pub struct NajdenySubor {
    pub cesta: String,
    /// cesta na ukážku (relatívne k vybranému priečinku)
    pub meno: String,
    /// „video“ alebo „titulky“ (samotné .srt)
    pub druh: &'static str,
    pub titulky: Vec<TitulkyVSubore>,
    /// stopa, z ktorej sa bude prekladať (pri .srt 0)
    pub stopa: Option<usize>,
    /// jazyk titulkov podľa značky stopy alebo mena súboru (prázdny = treba vybrať ručne)
    pub jazyk: String,
    /// titulky vedľa videa („film.ru.srt“) – zdroj, keď video vlastné nemá
    pub srt_vedla: String,
    /// vybraný priečinok, v ktorom súbor je (presúva sa celý) – prázdny = samostatný súbor
    pub priecinok: String,
    /// súbor je v „1 Na preklad“
    pub na_preklad: bool,
    pub chyba: String,
}

/// Jazyk z mena titulkov: „film.ru.srt“ → „ru“.
pub(super) fn jazyk_z_mena(p: &Path) -> String {
    let kmen = p
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    kmen.rsplit_once('.')
        .map(|(_, j)| crate::jazyk::iso639_1(j))
        .filter(|j| j.len() == 2 && crate::jazyk::podla_kodu(j).is_some())
        .unwrap_or_default()
}

pub(super) fn zoznam_suborov(p: &Path, hlbka: usize, najviac: usize, out: &mut Vec<PathBuf>) {
    if out.len() >= najviac {
        return;
    }
    if p.is_dir() {
        if hlbka > 6 {
            return;
        }
        let mut polozky: Vec<PathBuf> = std::fs::read_dir(p)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|x| {
                !x.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with('.'))
            })
            .collect();
        polozky.sort();
        for x in polozky {
            zoznam_suborov(&x, hlbka + 1, najviac, out);
        }
    } else if PRIPONY.contains(&pripona(p).as_str()) {
        out.push(p.to_path_buf());
    }
}

/// Titulky vedľa videa: „film.srt“ alebo „film.<jazyk>.srt“.
fn srt_vedla(video: &Path, vsetky: &[PathBuf]) -> Option<PathBuf> {
    let kmen = video.file_stem()?.to_string_lossy().into_owned();
    vsetky
        .iter()
        .filter(|s| je_titulky(s) && s.parent() == video.parent())
        .find(|s| {
            let k = s
                .file_stem()
                .map(|x| x.to_string_lossy().into_owned())
                .unwrap_or_default();
            k == kmen || k.rsplit_once('.').is_some_and(|(a, _)| a == kmen)
        })
        .cloned()
}

/// Skupina (priečinok, ktorý sa presúva celý) pre súbor: v „1 Na preklad“ prvý podpriečinok, inak
/// vybraný priečinok; samostatný súbor nemá skupinu.
fn skupina_suboru(koren: &Path, vybrane: &Path, subor: &Path) -> Option<PathBuf> {
    let na = koren.join(NA_PREKLAD);
    if let Ok(rel) = subor.strip_prefix(&na) {
        let mut c = rel.components();
        let prvy = c.next()?;
        // súbor priamo v „1 Na preklad“ je samostatný
        return c.next().map(|_| na.join(prvy));
    }
    if vybrane.is_dir() && vybrane != koren && !v_prekladoch(koren, vybrane) {
        return Some(vybrane.to_path_buf());
    }
    None
}

const CAKA_NA_DABING: &str =
    "video (alebo iné v tom istom priečinku) je v rade titulkov z dabingu – skús to, keď skončí";

/// Nájde videá a titulky vo vybraných súboroch a priečinkoch (karta Titulky a preklad).
pub async fn nacitaj(v: &Arc<Vnutro>, cesty: Vec<PathBuf>) -> Value {
    let koren = koren(v);
    let k2 = koren.clone();
    let v2 = v.clone();
    let r = tokio::task::spawn_blocking(move || {
        let koren = k2;
        let mut out: Vec<NajdenySubor> = vec![];
        for vybrane in &cesty {
            let mut subory = vec![];
            zoznam_suborov(vybrane, 0, 2000, &mut subory);
            // titulky podľa dabingu nie sú originál: ani ako zdroj, ani namiesto .srt originálu
            if *vybrane != subory.first().cloned().unwrap_or_default() {
                subory.retain(|s| !je_titulky(s) || !crate::rec::evidencia::srt_z_reci(s));
            }
            for s in &subory {
                // titulky pri videu sa neukazujú zvlášť
                if je_titulky(s)
                    && subory
                        .iter()
                        .any(|x| !je_titulky(x) && srt_vedla(x, &subory).as_ref() == Some(s))
                {
                    continue;
                }
                if out.iter().any(|o| Path::new(&o.cesta) == s) {
                    continue;
                }
                let skupina = skupina_suboru(&koren, vybrane, s);
                let meno = match &skupina {
                    Some(g) => s
                        .strip_prefix(g.parent().unwrap_or(g))
                        .unwrap_or(s)
                        .to_string_lossy()
                        .into_owned(),
                    None => s
                        .file_name()
                        .map(|x| x.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                };
                let mut n = NajdenySubor {
                    cesta: s.to_string_lossy().into_owned(),
                    meno,
                    druh: if je_titulky(s) { "titulky" } else { "video" },
                    titulky: vec![],
                    stopa: None,
                    jazyk: String::new(),
                    srt_vedla: String::new(),
                    priecinok: skupina
                        .map(|g| g.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    na_preklad: chraneny_subor(&koren, s)
                        && v_prekladoch(&koren.join(NA_PREKLAD), s),
                    chyba: String::new(),
                };
                if super::dabing::v_rade(&v2, s) {
                    n.chyba = CAKA_NA_DABING.into();
                } else if je_titulky(s) {
                    n.jazyk = jazyk_z_mena(s);
                    n.stopa = Some(0);
                    if crate::rec::evidencia::srt_z_reci(s) {
                        n.chyba = crate::rec::evidencia::ODMIETNUTE.into();
                    }
                    n.titulky.push(TitulkyVSubore {
                        index: 0,
                        jazyk: n.jazyk.clone(),
                        nazov: String::new(),
                    });
                } else {
                    match crate::media::otvor(s) {
                        Ok(c) => {
                            for (i, t) in c.stopy().iter().enumerate() {
                                if t.druh() == crate::media::Druh::Titulky
                                    && !crate::rec::evidencia::je_stopa_z_reci(t)
                                {
                                    n.titulky.push(TitulkyVSubore {
                                        index: i,
                                        jazyk: t
                                            .jazyk
                                            .as_deref()
                                            .map(crate::jazyk::iso639_1)
                                            .filter(|j| j != "und")
                                            .unwrap_or_default(),
                                        nazov: t.nazov.clone().unwrap_or_default(),
                                    });
                                }
                            }
                        }
                        Err(e) => n.chyba = format!("súbor sa nedá prečítať: {e}"),
                    }
                    if let Some(t) = n.titulky.first() {
                        // radšej titulky, ktoré nie sú v našich jazykoch (originál)
                        let t = n
                            .titulky
                            .iter()
                            .find(|x| {
                                !x.jazyk.is_empty() && !IrisPrekladac::prekladany_jazyk(&x.jazyk)
                            })
                            .unwrap_or(t);
                        n.stopa = Some(t.index);
                        n.jazyk = t.jazyk.clone();
                    } else if let Some(srt) = srt_vedla(s, &subory) {
                        n.jazyk = jazyk_z_mena(&srt);
                        n.srt_vedla = srt.to_string_lossy().into_owned();
                    } else if n.chyba.is_empty() {
                        n.chyba = "video nemá titulky (ani .srt vedľa)".into();
                    }
                }
                out.push(n);
            }
        }
        out
    })
    .await
    .unwrap_or_default();
    json!({ "subory": r, "priecinok": koren.to_string_lossy() })
}

/// Čo preložiť: súbor, jazyk titulkov a stopa (z [`nacitaj`]).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct NaPreklad {
    pub cesta: String,
    #[serde(default)]
    pub jazyk: String,
    #[serde(default)]
    pub stopa: Option<usize>,
    #[serde(default)]
    pub srt_vedla: String,
    #[serde(default)]
    pub priecinok: String,
}

/// Zaradí vlastné súbory do radu prekladov: presunie ich do „2 Prekladá sa“ (priečinok celý so
/// všetkým obsahom; súbor do priečinka s jeho názvom). Súbor z iného disku sa skopíruje
/// a pôvodný ostane. Vráti počet úloh, kópie a chyby.
pub async fn pridaj(
    v: &Arc<Vnutro>,
    polozky: Vec<NaPreklad>,
    ciele: Vec<String>,
) -> Vysledok<Value> {
    let ciele: Vec<String> = super::titulky::ocisti(&ciele);
    if ciele.is_empty() {
        return Err(Chyba::Ine(
            "Vyber aspoň jeden jazyk prekladu (CZ, SK, EN).".into(),
        ));
    }
    let koren = koren(v);
    let v2 = v.clone();
    let r = tokio::task::spawn_blocking(move || pridaj_blokujuco(&v2, &koren, polozky, &ciele))
        .await
        .map_err(|e| Chyba::Ine(e.to_string()))??;
    Ok(r)
}

fn pridaj_blokujuco(
    v: &Arc<Vnutro>,
    koren: &Path,
    polozky: Vec<NaPreklad>,
    ciele: &[String],
) -> Vysledok<Value> {
    let [_, bezi, _] = priprav(koren)?;
    let mut chyby: Vec<String> = vec![];
    let mut kopie: Vec<String> = vec![];
    let mut pridane = 0usize;
    // skupiny: (zdroj, priečinok alebo None = samostatný súbor) → súbory
    let mut skupiny: Vec<(PathBuf, bool, Vec<NaPreklad>)> = vec![];
    for p in polozky {
        let cesta = PathBuf::from(&p.cesta);
        let meno = cesta
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !cesta.is_file() {
            chyby.push(format!("{meno}: súbor už nie je"));
            continue;
        }
        // preklad video (alebo celý priečinok) presúva – to, čo čaká na prepis dabingu, sa nesmie pohnúť
        let presun_co = if p.priecinok.is_empty() {
            &cesta
        } else {
            Path::new(&p.priecinok)
        };
        if super::dabing::v_rade_pod(v, presun_co) {
            chyby.push(format!("{meno}: {CAKA_NA_DABING}"));
            continue;
        }
        if v_prekladoch(&bezi, &cesta) || v_prekladoch(&koren.join(PRELOZENE), &cesta) {
            chyby.push(format!(
                "{meno}: už je v priečinku prekladov – preklad vymeníš v časti „Staršie preklady“"
            ));
            continue;
        }
        let jazyk = zaklad(&p.jazyk);
        if crate::jazyk::podla_kodu(&jazyk).is_none() {
            chyby.push(format!("{meno}: vyber jazyk titulkov"));
            continue;
        }
        if !ciele.iter().any(|c| *c != jazyk) {
            chyby.push(format!("{meno}: titulky už sú v cieľovom jazyku"));
            continue;
        }
        let (zdroj, priecinok) = if p.priecinok.is_empty() {
            (cesta.clone(), false)
        } else {
            (PathBuf::from(&p.priecinok), true)
        };
        match skupiny.iter_mut().find(|(z, _, _)| *z == zdroj) {
            Some((_, _, s)) => s.push(p),
            None => skupiny.push((zdroj, priecinok, vec![p])),
        }
    }
    for (zdroj, priecinok, subory) in skupiny {
        let meno = zdroj
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let iny_disk = crate::preklad::modely::iny_disk(&zdroj, koren);
        // cieľ v „2 Prekladá sa“: priečinok celý, samostatný súbor do priečinka s jeho názvom
        let (ciel_skupiny, novy_koren) = if priecinok {
            let c = volny_priecinok(bezi.join(&meno));
            let r = if iny_disk {
                kopiruj_strom(&zdroj, &c).map(|_| c.clone())
            } else {
                presun(&zdroj, &c)
            };
            match r {
                Ok(c) => (c.clone(), c),
                Err(e) => {
                    chyby.push(format!("{meno}: priečinok sa nepodarilo presunúť ({e})"));
                    continue;
                }
            }
        } else {
            let kmen = zdroj
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let d = volny_priecinok(bezi.join(super::zdroje::bezpecny_nazov(&kmen, 140)));
            std::fs::create_dir_all(&d)?;
            let presun_subor = |z: &Path| -> io::Result<PathBuf> {
                let c = d.join(z.file_name().unwrap_or_default());
                if iny_disk {
                    std::fs::copy(z, &c)?;
                    Ok(c)
                } else {
                    presun(z, &c)
                }
            };
            if let Err(e) = presun_subor(&zdroj) {
                chyby.push(format!("{meno}: súbor sa nepodarilo presunúť ({e})"));
                let _ = std::fs::remove_dir(&d);
                continue;
            }
            for s in subory.iter().filter(|s| !s.srt_vedla.is_empty()) {
                let _ = presun_subor(Path::new(&s.srt_vedla));
            }
            (
                d.clone(),
                zdroj.parent().map(Path::to_path_buf).unwrap_or_default(),
            )
        };
        if iny_disk {
            kopie.push(meno.clone());
        }
        let skupina = if priecinok {
            ciel_skupiny
                .strip_prefix(&bezi)
                .map(|r| r.to_string_lossy().into_owned())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let mut zalozene = 0usize;
        let mut nove_srt: Vec<PathBuf> = vec![];
        for s in subory {
            // nová cesta súboru v „2 Prekladá sa“
            let stara = PathBuf::from(&s.cesta);
            let nova = if priecinok {
                stara
                    .strip_prefix(&zdroj)
                    .map(|r| novy_koren.join(r))
                    .unwrap_or_else(|_| stara.clone())
            } else {
                ciel_skupiny.join(stara.file_name().unwrap_or_default())
            };
            if !s.srt_vedla.is_empty() && !priecinok {
                nove_srt.push(
                    ciel_skupiny.join(Path::new(&s.srt_vedla).file_name().unwrap_or_default()),
                );
            }
            match zaloz_vlastny(&nova, &s, ciele, koren, &bezi, &skupina, &zdroj) {
                Ok(l) => {
                    zarad(v, &l);
                    pridane += 1;
                    zalozene += 1;
                }
                Err(e) => chyby.push(format!(
                    "{}: {e}",
                    nova.file_name().unwrap_or_default().to_string_lossy()
                )),
            }
        }
        if zalozene == 0 {
            // nič sa nezaradilo: späť, odkiaľ to prišlo (kópia z iného disku preč)
            if iny_disk {
                let _ = std::fs::remove_dir_all(&ciel_skupiny);
            } else if priecinok {
                let _ = presun(&ciel_skupiny, &zdroj);
            } else {
                let _ = presun(
                    &ciel_skupiny.join(zdroj.file_name().unwrap_or_default()),
                    &zdroj,
                );
                let rodic = zdroj.parent().unwrap_or(Path::new("."));
                for x in &nove_srt {
                    let _ = presun(x, &rodic.join(x.file_name().unwrap_or_default()));
                }
                let _ = std::fs::remove_dir(&ciel_skupiny);
            }
        }
    }
    if pridane > 0 {
        v.zapis(format!(
            "💬 Preklad titulkov: zaradené {pridane} {} do radu",
            match pridane {
                1 => "súbor",
                2..=4 => "súbory",
                _ => "súborov",
            }
        ));
    }
    Ok(json!({"pridane": pridane, "kopie": kopie, "chyby": chyby}))
}

/// Stopa z prepisu dabingu sa ako zdroj prekladu odmietne.
fn odmietni_rec(video: &Path, stopa: usize) -> Vysledok<()> {
    let c = crate::media::otvor(video)?;
    if c.stopy()
        .get(stopa)
        .is_some_and(crate::rec::evidencia::je_stopa_z_reci)
    {
        return Err(Chyba::Ine(crate::rec::evidencia::ODMIETNUTE.into()));
    }
    Ok(())
}

/// Lístok pre vlastný súbor (už v „2 Prekladá sa“): titulky zo stopy alebo zo .srt.
fn zaloz_vlastny(
    video: &Path,
    s: &NaPreklad,
    ciele: &[String],
    koren: &Path,
    bezi: &Path,
    skupina: &str,
    _zdroj: &Path,
) -> Vysledok<Listok> {
    let z = zaklad(&s.jazyk);
    let dir = video.parent().unwrap_or(Path::new("."));
    let kmen = video
        .file_stem()
        .map(|x| x.to_string_lossy().into_owned())
        .unwrap_or_default();
    let len_titulky = je_titulky(video);
    let meno = |p: &Path| {
        p.file_name()
            .map(|x| x.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let zdroj = if len_titulky {
        meno(video)
    } else if !s.srt_vedla.is_empty() {
        let srt = dir.join(Path::new(&s.srt_vedla).file_name().unwrap_or_default());
        if !srt.is_file() {
            return Err(Chyba::Ine("titulky vedľa videa chýbajú".into()));
        }
        meno(&srt)
    } else {
        let stopa = s
            .stopa
            .ok_or_else(|| Chyba::Ine("video nemá titulky".into()))?;
        odmietni_rec(video, stopa)?;
        let t = vloz::titulky_zo_stopy(video, stopa)?;
        if t.is_empty() {
            return Err(Chyba::Ine("titulky vo videu sú prázdne".into()));
        }
        let c = vloz::jedinecna(dir.join(format!("{kmen}.{z}.srt")));
        std::fs::write(&c, crate::media::srt::na_srt(&t))?;
        meno(&c)
    };
    if crate::rec::evidencia::je_z_reci(&citaj_srt(&dir.join(&zdroj))?) {
        return Err(Chyba::Ine(crate::rec::evidencia::ODMIETNUTE.into()));
    }
    let (velkost, zmenene_ms) = odtlacok(video).ok_or_else(|| Chyba::Ine("súbor zmizol".into()))?;
    let povod = Povod::Autor;
    let cast = if skupina.is_empty() {
        dir.strip_prefix(bezi)
            .map(|r| r.to_string_lossy().into_owned())
            .unwrap_or_default()
    } else {
        dir.strip_prefix(bezi)
            .map(|r| r.to_string_lossy().into_owned())
            .unwrap_or_else(|_| skupina.to_string())
    };
    let l = Listok {
        verzia: 1,
        id: super::fronta::nove_id(),
        polozka: String::new(),
        nazov: kmen.clone(),
        video: video.to_string_lossy().into_owned(),
        velkost,
        zmenene_ms,
        z: z.clone(),
        ciele: ciele.iter().filter(|c| **c != z).cloned().collect(),
        zdroj: zdroj.clone(),
        titulky: vec![StopaListka::z_povodu(&z, &zdroj, povod, true, false)],
        aj_srt: false,
        orig: Some(z),
        doplnky: None,
        koren: koren.to_string_lossy().into_owned(),
        cast,
        skupina: skupina.to_string(),
        len_titulky,
        vlozene: false,
        vymena: None,
        stav: "caka".into(),
        dovod: String::new(),
        vytvorene: super::fronta::teraz(),
    };
    uloz_listok(&l)?;
    Ok(l)
}

// ---------------------------------------------------------------------------------------------
// Príkaz `kometa preloz film.mkv|titulky.srt --do cs,sk`
// ---------------------------------------------------------------------------------------------

/// Kam hlásiť priebeh prekladu súboru: (jazyk, hotovo, spolu).
pub type PriebehPrekladu = Arc<dyn Fn(&str, usize, usize) + Send + Sync>;

/// Preloží titulky súboru: video (MKV/MP4) dostane titulky do súboru ([`vloz`]: nový súbor vedľa
/// → kontrola → nahradenie); pri .srt, neznámych stopách alebo cudzích kapitolách a obrázku sú
/// výsledkom .srt vedľa. `z` = jazyk titulkov (inak podľa značky stopy alebo mena súboru). Vráti
/// výsledné súbory a prípadný dôvod, prečo titulky nie sú vo videu.
pub async fn preloz_subor(
    subor: &Path,
    z: Option<&str>,
    ciele: &[String],
    p: IrisPrekladac,
    priebeh: PriebehPrekladu,
) -> Vysledok<(Vec<PathBuf>, Option<String>)> {
    if !subor.is_file() {
        return Err(Chyba::Ine(format!("súbor neexistuje: {}", subor.display())));
    }
    let titulky = je_titulky(subor);
    let s2 = subor.to_path_buf();
    let z_arg = z.map(zaklad);
    // zdroj: (titulky, jazyk)
    let (zdroj, z) = tokio::task::spawn_blocking(move || -> Vysledok<(Vec<Titulok>, String)> {
        if titulky {
            let j = z_arg.unwrap_or_else(|| jazyk_z_mena(&s2));
            return Ok((citaj_srt(&s2)?, j));
        }
        let c = crate::media::otvor(&s2)?;
        let stopy: Vec<(usize, String)> = c
            .stopy()
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                t.druh() == crate::media::Druh::Titulky
                    && !crate::rec::evidencia::je_stopa_z_reci(t)
            })
            .map(|(i, t)| {
                (
                    i,
                    t.jazyk
                        .as_deref()
                        .map(crate::jazyk::iso639_1)
                        .unwrap_or_default(),
                )
            })
            .collect();
        drop(c);
        let vybrana = match &z_arg {
            Some(z) => stopy.iter().find(|(_, j)| j == z).or(stopy.first()),
            None => stopy
                .iter()
                .find(|(_, j)| !j.is_empty() && !IrisPrekladac::prekladany_jazyk(j))
                .or(stopy.first()),
        };
        if let Some((i, j)) = vybrana {
            let j = z_arg.clone().unwrap_or_else(|| j.clone());
            return Ok((vloz::titulky_zo_stopy(&s2, *i)?, j));
        }
        let vedla = std::fs::read_dir(s2.parent().unwrap_or(Path::new(".")))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| !je_titulky(p) || !crate::rec::evidencia::srt_z_reci(p))
            .collect::<Vec<_>>();
        let srt = srt_vedla(&s2, &vedla)
            .ok_or_else(|| Chyba::Ine("súbor nemá titulky (ani .srt vedľa)".into()))?;
        let j = z_arg.unwrap_or_else(|| jazyk_z_mena(&srt));
        Ok((citaj_srt(&srt)?, j))
    })
    .await
    .map_err(|e| Chyba::Ine(e.to_string()))??;
    if crate::jazyk::podla_kodu(&z).is_none() {
        return Err(Chyba::Ine(
            "neznámy jazyk titulkov – zadaj ho voľbou --from (napr. --from ru)".into(),
        ));
    }
    if zdroj.is_empty() {
        return Err(Chyba::Ine("titulky sú prázdne".into()));
    }
    let ciele: Vec<String> = ciele
        .iter()
        .map(|c| zaklad(c))
        .filter(|c| *c != z)
        .collect();
    if ciele.is_empty() {
        return Err(Chyba::Ine("titulky už sú v cieľovom jazyku".into()));
    }
    let (z2, c2) = (z.clone(), ciele.clone());
    let hotove = tokio::task::spawn_blocking(move || -> Vysledok<Vec<Oznacene>> {
        let hotove =
            ziskaj::preloz_iris(&p, &zdroj, &z2, &c2, &CancellationToken::new(), &*priebeh)?;
        Ok(oznac(&p, hotove, &z2, "prikaz", ""))
    })
    .await
    .map_err(|e| Chyba::Ine(e.to_string()))??;
    hotove.iter().for_each(|(_, _, s)| evidencia::zapis(s));
    let dir = subor.parent().unwrap_or(Path::new(".")).to_path_buf();
    let kmen = subor
        .file_stem()
        .map(|x| x.to_string_lossy().into_owned())
        .unwrap_or_default();
    if titulky {
        let kmen = kmen
            .rsplit_once('.')
            .filter(|(_, j)| zaklad(j) == z)
            .map(|(k, _)| k.to_string())
            .unwrap_or(kmen);
        let mut out = vec![];
        for (kod, t, _) in hotove {
            let c = vloz::jedinecna(dir.join(format!("{kmen}.{kod}.srt")));
            tokio::fs::write(&c, crate::media::srt::na_srt(&t)).await?;
            out.push(c);
        }
        return Ok((out, None));
    }
    let tmp = dir.join(format!(".kometa_preklad_{}", super::server::novy_kluc()));
    tokio::fs::create_dir_all(&tmp).await?;
    let vysledok = async {
        let povod = Povod::PrekladIris {
            z: crate::jazyk::podla_kodu(&z).map(|j| j.kod).unwrap_or("und"),
        };
        let mut stopy = vec![];
        for (kod, t, stitok) in &hotove {
            let c = tmp.join(format!("{kod}.srt"));
            tokio::fs::write(&c, crate::media::srt::na_srt(t)).await?;
            stopy.push(Stopa {
                kod: kod.clone(),
                cesta: c,
                povod,
                original: false,
                znacka: Some(stitok.znacka()),
            });
        }
        // preklad je hotový – keď sa do videa nedostane, uloží sa vedľa (nič sa neprepíše)
        let povodne = vloz::stopy_suboru(subor).await?;
        let dovod = vloz::skus_vlozit(subor, &povodne, &stopy, Some(&z))
            .await
            .unwrap_or_else(|e| Some(e.to_string()));
        if dovod.is_none() {
            return Ok((vec![subor.to_path_buf()], None));
        }
        let out = vloz::uloz_vedla(subor, &stopy, vloz::Existujuce::Vedla).await;
        if out.len() < stopy.len() {
            return Err(Chyba::Ine(format!(
                "preklad sa nepodarilo uložiť ani vedľa videa ({})",
                dovod.unwrap_or_default()
            )));
        }
        Ok((out, dovod))
    }
    .await;
    let _ = tokio::fs::remove_dir_all(&tmp).await;
    vysledok
}

#[cfg(test)]
mod testy {
    use super::*;

    fn docasny(meno: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("kometa-preklady-{meno}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn presun_nic_neprepise_a_priecinok_cely() {
        let d = docasny("presun");
        let a = d.join("a");
        std::fs::create_dir_all(a.join("vnutri")).unwrap();
        std::fs::write(a.join("film.mkv"), b"video").unwrap();
        std::fs::write(a.join("vnutri/obal.jpg"), b"jpg").unwrap();
        std::fs::create_dir_all(d.join("ciel/a")).unwrap();
        // obsadené meno: priečinok dostane číslo, obsah aj štruktúra ostanú
        let novy = presun(&a, &d.join("ciel/a")).unwrap();
        assert_eq!(novy, d.join("ciel/a (2)"));
        assert!(!a.exists());
        assert_eq!(std::fs::read(novy.join("vnutri/obal.jpg")).unwrap(), b"jpg");
        // súbor: obsadené meno → „meno (2).mkv“
        std::fs::write(d.join("x.mkv"), b"1").unwrap();
        std::fs::write(d.join("ciel/x.mkv"), b"povodny").unwrap();
        let novy = presun(&d.join("x.mkv"), &d.join("ciel/x.mkv")).unwrap();
        assert_eq!(novy, d.join("ciel/x (2).mkv"));
        assert_eq!(std::fs::read(d.join("ciel/x.mkv")).unwrap(), b"povodny");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn zabudnute_listky_len_skoncenych_uloh() {
        let d = docasny("zabudnute");
        let k = d.join("Seriál");
        std::fs::create_dir_all(&k).unwrap();
        let listok = |video: &str, stav: &str| {
            let l = Listok {
                id: format!("skuska-{stav}-{}", std::process::id()),
                video: format!("/x/2 Prekladá sa/Seriál/{video}"),
                stav: stav.into(),
                ..Default::default()
            };
            serde_json::to_vec(&l).unwrap()
        };
        std::fs::write(k.join("a.mkv.preklad.json"), listok("a.mkv", "hotovo")).unwrap();
        std::fs::write(k.join("b.mkv.preklad.json"), listok("b.mkv", "bezi")).unwrap();
        std::fs::write(k.join("c.mkv.preklad.json"), listok("ine.mkv", "hotovo")).unwrap();
        std::fs::write(k.join("d.mkv.preklad.json"), b"{\"moje\": 1}").unwrap();
        std::fs::write(k.join("poznamky.json"), b"{}").unwrap();
        uprac_zabudnute_listky(&d);
        let mut ostalo: Vec<String> = std::fs::read_dir(&k)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        ostalo.sort();
        assert_eq!(
            ostalo,
            [
                "b.mkv.preklad.json",
                "c.mkv.preklad.json",
                "d.mkv.preklad.json",
                "poznamky.json"
            ]
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn listok_a_cesty_v_prekladoch() {
        let d = docasny("listok");
        let koren = d.join("Preklady");
        let [na, bezi, hotove] = priprav(&koren).unwrap();
        assert!(
            na.ends_with(NA_PREKLAD) && bezi.ends_with(PREKLADA_SA) && hotove.ends_with(PRELOZENE)
        );
        assert!(chraneny_subor(&koren, &bezi.join("Kanál/01_video.mkv")));
        assert!(chraneny_subor(&koren, &na.join("film.mkv")));
        assert!(!chraneny_subor(&koren, &hotove.join("film.mkv")));
        assert!(v_prekladoch(&koren, &hotove.join("film.mkv")));
        assert!(!v_prekladoch(&koren, &d.join("ine/film.mkv")));
        assert!(!v_prekladoch(&koren, &d.join("Preklady2/film.mkv")));
        let s = StopaListka::z_povodu(
            "sk",
            "v.sk.srt",
            Povod::PrekladIris { z: "ru" },
            false,
            true,
        );
        assert_eq!(s.povod(), Povod::PrekladIris { z: "ru" });
        assert_eq!(
            listok_vedla(Path::new("/x/01_Film [cs].mkv")),
            Path::new("/x/01_Film [cs].mkv.preklad.json")
        );
        // starý lístok bez nových polí sa načíta
        let l: Listok = serde_json::from_value(json!({"verzia": 1, "id": "a", "nazov": "n",
            "video": "/x/v.mkv", "velkost": 1, "zmenene_ms": 2, "z": "ru", "ciele": ["cs"],
            "zdroj": "v.ru.srt", "koren": "/x", "stav": "caka"}))
        .unwrap();
        assert!(l.titulky.is_empty() && !l.skoncila() && l.skupina.is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }
}
