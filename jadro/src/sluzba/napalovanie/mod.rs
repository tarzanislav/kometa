//! Napaľovanie: zvukové CD zo skladieb, dátové CD a DVD zo súborov a priečinkov, hotový obraz ISO
//! a vymazanie prepisovateľného disku.
//!
//! - **Zvukové CD:** skladby prejdú konverziou zvuku ([`super::zvuk`]) do WAV 16 bit / 44,1 kHz /
//!   stereo s vyrovnanou hlasitosťou (EBU R128, predvolene −14 LUFS), potom sa zapíšu naraz
//!   (Disc-At-Once) s 2 s medzerami alebo bez nich ([`zvuk_cd`]);
//! - **dátový disk:** vlastný obraz ISO 9660 + Joliet ([`iso`]) v dočasnom súbore, napálenie
//!   a overenie; disk sa vždy uzavrie;
//! - **zápis na disk** robí systém: Windows IMAPI2 ([`imapi`]), macOS `drutil` ([`drutil`]),
//!   Linux `cdrskin` ([`cdrskin`], treba ho doinštalovať). Pre skúšky je falošná napaľovačka
//!   ([`falosna`], `KOMETA_SKUSKA_NAPALOVANIE`).

pub mod iso;
pub mod zvuk_cd;

mod falosna;

#[cfg(windows)]
mod imapi;

#[cfg(target_os = "macos")]
mod drutil;

#[cfg(not(any(windows, target_os = "macos")))]
mod cdrskin;

use super::{zvuk, Vnutro};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use zvuk_cd::PripraveneCd;

pub const ZRUSENE: &str = "Zrušené";
pub const BEZ_DISKU: &str = "V napaľovačke nie je disk – vlož prázdny CD alebo DVD.";

// ---------------------------------------------------------------------------------------------
// Mechanika a disk
// ---------------------------------------------------------------------------------------------

/// Disk v napaľovačke.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Medium {
    /// „prazdny“, „data“ (niečo je napálené), „ziadny“ (bez disku), „nepodporovany“, „chyba“
    pub stav: String,
    /// „CD-R“, „CD-RW“, „DVD+R“, „DVD-RW“, „DVD+R DL“…
    pub druh: String,
    pub cd: bool,
    /// dá sa vymazať alebo prepísať
    pub prepisovatelny: bool,
    /// prepíše sa bez mazania (DVD+RW, DVD-RAM, BD-RE)
    pub bez_mazania: bool,
    /// sektorov prázdneho disku (2048 B dát, pri CD aj 1/75 s zvuku)
    pub kapacita: u64,
    /// voľných sektorov teraz
    pub volne: u64,
    /// pre človeka
    pub text: String,
}

impl Medium {
    pub fn bez_disku() -> Medium {
        Medium {
            stav: "ziadny".into(),
            text: BEZ_DISKU.into(),
            ..Default::default()
        }
    }

    pub fn chyba(t: impl Into<String>) -> Medium {
        Medium {
            stav: "chyba".into(),
            text: t.into(),
            ..Default::default()
        }
    }

    /// Doplní príznaky podľa druhu disku a text pre človeka.
    pub fn dopln(mut self) -> Medium {
        let d = self.druh.to_ascii_uppercase();
        self.cd = d.starts_with("CD");
        self.prepisovatelny |= d.contains("RW") || d.contains("RAM") || d.contains("RE");
        self.bez_mazania = d.starts_with("DVD+RW") || d.contains("RAM") || d.starts_with("BD-RE");
        if self.text.is_empty() {
            self.text = popis_media(&self);
        }
        self
    }
}

/// Veľkosť pre človeka: CD v minútach a MB, DVD v GB.
pub fn velkost_disku(sektorov: u64, cd: bool) -> String {
    let mb = sektorov as f64 * 2048.0 / 1_000_000.0;
    if cd {
        format!("{} min · {:.0} MB", sektorov / (75 * 60), mb)
    } else if mb >= 1000.0 {
        format!("{:.1} GB", mb / 1000.0).replace('.', ",")
    } else {
        format!("{mb:.0} MB")
    }
}

fn popis_media(m: &Medium) -> String {
    match m.stav.as_str() {
        "prazdny" => format!(
            "Prázdne {} · {}",
            m.druh,
            velkost_disku(m.kapacita.max(m.volne), m.cd)
        ),
        "data" if m.bez_mazania => format!("{} s dátami – pri napálení sa prepíše", m.druh),
        "data" if m.prepisovatelny => format!("{} s dátami – pred napálením sa vymaže", m.druh),
        "data" => format!(
            "{} už je napálené – vlož prázdny disk",
            if m.druh.is_empty() { "Disk" } else { &m.druh }
        ),
        "nepodporovany" => format!(
            "Na tento disk ({}) sa napaľovať nedá – vlož CD-R, CD-RW, DVD±R alebo DVD±RW.",
            if m.druh.is_empty() {
                "neznámy"
            } else {
                &m.druh
            }
        ),
        "ziadny" => BEZ_DISKU.into(),
        _ => m.text.clone(),
    }
}

/// Napaľovačka pre okno.
#[derive(Debug, Clone, Default, Serialize)]
pub struct InfoNapalovacky {
    pub cesta: String,
    pub nazov: String,
    pub medium: Medium,
}

// ---------------------------------------------------------------------------------------------
// Zapisovač (systém) a priebeh
// ---------------------------------------------------------------------------------------------

type Hlas = Arc<dyn Fn(&str, f64, Option<f64>) + Send + Sync>;

/// Priebeh zápisu: fáza („napaluje“, „uzatvara“, „overuje“, „maze“), podiel fázy, rýchlosť (×).
pub struct Priebeh {
    zrusene: Arc<AtomicBool>,
    hlas: Hlas,
}

impl Priebeh {
    pub fn new(
        zrusene: Arc<AtomicBool>,
        hlas: impl Fn(&str, f64, Option<f64>) + Send + Sync + 'static,
    ) -> Self {
        Priebeh {
            zrusene,
            hlas: Arc::new(hlas),
        }
    }

    /// Ďalší odkaz na ten istý priebeh (pre udalosti systému).
    pub fn klon(&self) -> Priebeh {
        Priebeh {
            zrusene: self.zrusene.clone(),
            hlas: self.hlas.clone(),
        }
    }

    pub fn faza(&self, faza: &str, podiel: f64, rychlost: Option<f64>) {
        let p = if podiel.is_finite() {
            podiel.clamp(0.0, 1.0)
        } else {
            0.0
        };
        (self.hlas)(faza, p, rychlost.filter(|r| r.is_finite() && *r > 0.0));
    }

    pub fn zrusene(&self) -> bool {
        self.zrusene.load(Ordering::Relaxed)
    }
}

/// Voľby zápisu.
#[derive(Debug, Clone, Default)]
pub struct VolbyZapisu {
    /// pomalší zápis – istejšie pre staré prehrávače a autá
    pub pomaly: bool,
    pub overit: bool,
    /// disk s dátami sa smie vymazať
    pub vymazat: bool,
}

/// Čo vie systém s napaľovačkou. Všetko blokuje (volá sa v `spawn_blocking`).
pub trait Zapisovac: Send + Sync {
    fn mechaniky(&self) -> Result<Vec<InfoNapalovacky>, String>;
    /// Napáli obraz ISO (a pri `overit` ho porovná s diskom).
    fn napal_obraz(
        &self,
        cesta: &str,
        obraz: &Path,
        v: &VolbyZapisu,
        p: &Priebeh,
    ) -> Result<(), String>;
    /// Napáli zvukové CD naraz (Disc-At-Once). `docasny` – priečinok na pomocné súbory.
    fn napal_zvuk(
        &self,
        cesta: &str,
        cd: &PripraveneCd,
        docasny: &Path,
        v: &VolbyZapisu,
        p: &Priebeh,
    ) -> Result<(), String>;
    fn vymaz(&self, cesta: &str, uplne: bool, p: &Priebeh) -> Result<(), String>;
    fn vysun(&self, cesta: &str) -> bool;
    /// Overí napálené zvukové CD: počet a začiatky skladieb v obsahu disku.
    fn over_zvuk(&self, cesta: &str, cd: &PripraveneCd) -> Result<(), String> {
        over_zvuk_cez_citanie(cesta, cd)
    }
}

/// Zapisovač podľa systému (pre skúšky falošný).
pub fn zapisovac() -> Box<dyn Zapisovac> {
    if let Some(f) = falosna::Falosna::nacitaj() {
        return Box::new(f);
    }
    #[cfg(windows)]
    {
        Box::new(imapi::Imapi)
    }
    #[cfg(target_os = "macos")]
    {
        Box::new(drutil::Drutil)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        Box::new(cdrskin::Cdrskin)
    }
}

/// Chýba systémový nástroj (Linux: cdrskin)? Návod pre človeka.
pub fn chyba_nastroja() -> Option<String> {
    if falosna::Falosna::nacitaj().is_some() {
        return None;
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        cdrskin::chyba_nastroja()
    }
    #[cfg(any(windows, target_os = "macos"))]
    {
        None
    }
}

/// Porovná obsah napáleného disku (začiatky a dĺžky zvukových skladieb) s pripraveným CD.
pub fn porovnaj_obsah(skladby: &[(u32, u32)], cd: &PripraveneCd) -> Result<(), String> {
    if skladby.len() != cd.stopy.len() {
        return Err(format!(
            "Napálené CD má {} skladieb namiesto {} – zápis sa asi nepodaril.",
            skladby.len(),
            cd.stopy.len()
        ));
    }
    // pri zápise po skladbách (TAO) pribudnú k medzerám ešte prechodové sektory
    let tolerancia = zvuk_cd::MEDZERA + 30;
    for (i, ((zac, _), ocak)) in skladby.iter().zip(cd.zaciatky()).enumerate() {
        if zac.abs_diff(ocak) > tolerancia * i as u32 {
            return Err(format!(
                "Skladba {} na napálenom CD začína inde, ako mala – zápis sa asi nepodaril.",
                i + 1
            ));
        }
    }
    Ok(())
}

/// Overenie zvukového CD čítaním obsahu disku (cd-da-reader). Mechanika chvíľu po zápise disk
/// ešte načítava – skúša sa niekoľkokrát.
pub fn over_zvuk_cez_citanie(cesta: &str, cd: &PripraveneCd) -> Result<(), String> {
    let mut posledna = String::new();
    for _ in 0..15 {
        match super::cd::otvor(cesta).and_then(|c| c.disk().map_err(|t| ("chyba", t))) {
            Ok(d) => {
                let s: Vec<(u32, u32)> = d.zvukove().map(|s| (s.zaciatok, s.sektorov)).collect();
                return porovnaj_obsah(&s, cd);
            }
            Err((_, t)) => posledna = t,
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    Err(format!(
        "Napálené CD sa nedá prečítať na overenie: {posledna}"
    ))
}

// ---------------------------------------------------------------------------------------------
// Úloha
// ---------------------------------------------------------------------------------------------

/// Napaľovanie pre okno.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Uloha {
    /// „zvuk“, „data“, „obraz“ (hotové ISO), „iso“ (len uložiť obraz), „mazanie“
    pub druh: String,
    pub mechanika: String,
    pub nazov_mechaniky: String,
    /// „bezi“, „hotovo“, „chyba“, „zrusene“
    pub stav: String,
    /// „pripravuje“, „vytvara“, „maze“, „napaluje“, „uzatvara“, „overuje“
    pub faza: String,
    /// celkový priebeh 0–1
    pub podiel: f64,
    /// priebeh fázy 0–1
    pub podiel_fazy: f64,
    /// rýchlosť zápisu (× ako mechanika)
    pub rychlost: Option<f64>,
    pub text: String,
    /// popis (napr. „14 skladieb · 52:10“)
    pub popis: String,
    /// uložený obraz ISO
    pub vysledok: Option<PathBuf>,
    /// pripravené skladby (hotové, spolu)
    pub skladby: Option<(usize, usize)>,
    #[serde(skip)]
    overit: bool,
}

#[derive(Default)]
pub struct StavNapalovania {
    pub uloha: Option<Uloha>,
    zrusene: Option<Arc<AtomicBool>>,
    /// posledný zoznam napaľovačiek (počas napaľovania sa mechaniky neotvárajú)
    pub mechaniky: Vec<InfoNapalovacky>,
    /// úlohy konverzie zvuku, ktoré pripravujú skladby
    zvuk_ids: Vec<String>,
}

impl StavNapalovania {
    pub fn pre_okno(&self) -> Value {
        json!({"uloha": self.uloha})
    }

    pub fn bezi(&self) -> bool {
        self.uloha.as_ref().is_some_and(|u| u.stav == "bezi")
    }
}

/// „1 skladba“, „3 skladby“, „12 skladieb“.
pub fn pocet_skladieb(n: usize) -> String {
    match n {
        1 => "1 skladba".into(),
        2..=4 => format!("{n} skladby"),
        _ => format!("{n} skladieb"),
    }
}

/// Rozsah fázy v celkovom priebehu.
fn rozsah(druh: &str, faza: &str, overit: bool) -> (f64, f64) {
    let over = overit;
    match (druh, faza) {
        ("zvuk", "pripravuje") => (0.0, 0.35),
        ("zvuk", "maze") => (0.35, 0.4),
        ("zvuk", "napaluje") => (0.4, if over { 0.9 } else { 0.98 }),
        ("zvuk", "uzatvara") => (if over { 0.9 } else { 0.98 }, if over { 0.92 } else { 1.0 }),
        ("zvuk", "overuje") => (0.92, 1.0),
        ("data", "vytvara") => (0.0, 0.25),
        ("data", "maze") => (0.25, 0.3),
        ("data", "napaluje") => (0.3, if over { 0.62 } else { 0.97 }),
        ("data", "uzatvara") => (
            if over { 0.62 } else { 0.97 },
            if over { 0.65 } else { 1.0 },
        ),
        ("data", "overuje") => (0.65, 1.0),
        ("obraz", "maze") => (0.0, 0.05),
        ("obraz", "napaluje") => (0.05, if over { 0.5 } else { 0.97 }),
        ("obraz", "uzatvara") => (if over { 0.5 } else { 0.97 }, if over { 0.53 } else { 1.0 }),
        ("obraz", "overuje") => (0.53, 1.0),
        ("iso", _) => (0.0, 1.0),
        ("mazanie", _) => (0.0, 1.0),
        _ => (0.0, 1.0),
    }
}

fn text_fazy(faza: &str) -> &'static str {
    match faza {
        "pripravuje" => "Pripravujem skladby (prevod a hlasitosť)…",
        "vytvara" => "Vytváram obraz disku…",
        "maze" => "Mažem disk…",
        "napaluje" => "Napaľujem…",
        "uzatvara" => "Uzatváram disk…",
        "overuje" => "Overujem napálený disk…",
        _ => "Pracujem…",
    }
}

fn uprav(v: &Vnutro, f: impl FnOnce(&mut Uloha)) {
    if let Some(u) = v.napalovanie.lock().unwrap().uloha.as_mut() {
        f(u);
    }
}

fn faza(v: &Vnutro, faza: &str, podiel: f64, rychlost: Option<f64>) {
    uprav(v, |u| {
        let (od, do_) = rozsah(&u.druh, faza, u.overit);
        let novy = od + (do_ - od) * podiel;
        u.podiel = novy.max(if u.faza == faza { u.podiel } else { 0.0 });
        if u.faza != faza {
            u.text = text_fazy(faza).into();
        }
        u.faza = faza.into();
        u.podiel_fazy = podiel;
        u.rychlost = rychlost;
    });
}

fn priebeh(v: &Arc<Vnutro>, zrusene: &Arc<AtomicBool>) -> Priebeh {
    let v2 = v.clone();
    Priebeh::new(zrusene.clone(), move |f, p, r| faza(&v2, f, p, r))
}

// ---------------------------------------------------------------------------------------------
// Zadania z okna
// ---------------------------------------------------------------------------------------------

/// Voľby z okna.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct VolbyOkna {
    /// „pomaly“ (odporúčané pre staré prehrávače a autá) alebo „najvyssia“
    pub rychlost: String,
    pub overit: bool,
    pub vysunut: bool,
    /// disk s dátami sa smie vymazať (človek to potvrdil)
    pub vymazat: bool,
    /// zvukové CD: 2 s medzery medzi skladbami
    pub medzery: bool,
    pub cdtext: bool,
    /// „rovnako“ (všetky skladby rovnako hlasné), „album“ (zachovať rozdiely), „bez“
    pub hlasitost: String,
    /// cieľ EBU R128 (LUFS)
    pub ciel: f64,
}

impl Default for VolbyOkna {
    fn default() -> Self {
        VolbyOkna {
            rychlost: "pomaly".into(),
            overit: true,
            vysunut: true,
            vymazat: false,
            medzery: true,
            cdtext: true,
            hlasitost: "rovnako".into(),
            ciel: -14.0,
        }
    }
}

/// Skladba z okna.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct SkladbaOkna {
    pub cesta: PathBuf,
    pub nazov: String,
    pub interpret: String,
}

/// Album z okna (CD-Text).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AlbumOkna {
    pub album: String,
    pub interpret: String,
}

pub enum Zadanie {
    Zvuk {
        skladby: Vec<SkladbaOkna>,
        album: AlbumOkna,
    },
    Data {
        cesty: Vec<PathBuf>,
        nazov: String,
    },
    Obraz {
        cesta: PathBuf,
    },
    /// len uložiť obraz ISO (bez napaľovačky)
    UlozitIso {
        cesty: Vec<PathBuf>,
        nazov: String,
        priecinok: PathBuf,
    },
    Mazanie {
        uplne: bool,
    },
}

impl Zadanie {
    fn druh(&self) -> &'static str {
        match self {
            Zadanie::Zvuk { .. } => "zvuk",
            Zadanie::Data { .. } => "data",
            Zadanie::Obraz { .. } => "obraz",
            Zadanie::UlozitIso { .. } => "iso",
            Zadanie::Mazanie { .. } => "mazanie",
        }
    }
}

/// Napaľovačky (blokuje – disky sa roztočia). Počas napaľovania vráti posledný zoznam.
pub fn mechaniky(v: &Vnutro) -> Result<Vec<InfoNapalovacky>, String> {
    if v.napalovanie.lock().unwrap().bezi() {
        return Ok(v.napalovanie.lock().unwrap().mechaniky.clone());
    }
    let m = zapisovac().mechaniky()?;
    v.napalovanie.lock().unwrap().mechaniky = m.clone();
    Ok(m)
}

/// Plán dátového disku pre okno.
pub fn plan_dat(cesty: &[PathBuf], nazov: &str) -> Value {
    let p = iso::Plan::naplanuj(cesty, nazov);
    json!(p.prehlad())
}

/// Spustí napaľovanie (alebo uloženie obrazu, vymazanie).
pub fn spusti(
    v: &Arc<Vnutro>,
    mechanika: String,
    zadanie: Zadanie,
    volby: VolbyOkna,
) -> Result<(), String> {
    {
        let n = v.napalovanie.lock().unwrap();
        if n.bezi() {
            return Err("Napaľovanie už beží – počkaj, kým skončí.".into());
        }
    }
    if v.cd.lock().unwrap().cita() {
        return Err("Karta Hudobné CD práve číta disk – počkaj, kým skončí.".into());
    }
    let druh = zadanie.druh();
    match &zadanie {
        Zadanie::Zvuk { skladby, .. } => {
            if skladby.is_empty() {
                return Err("Pridaj aspoň jednu skladbu.".into());
            }
            if skladby.len() > zvuk_cd::NAJVIAC_SKLADIEB {
                return Err(format!(
                    "Na CD sa zmestí najviac {} skladieb – vybraných je {}.",
                    zvuk_cd::NAJVIAC_SKLADIEB,
                    skladby.len()
                ));
            }
            if let Some(s) = skladby.iter().find(|s| !s.cesta.is_file()) {
                return Err(format!("Skladba {} sa nenašla.", s.cesta.display()));
            }
            if v.nastroje.ffmpeg().is_none() {
                return Err(
                    "Na prípravu skladieb treba FFmpeg – doinštaluj ho v karte Konverzia zvuku."
                        .into(),
                );
            }
        }
        Zadanie::Data { cesty, .. } | Zadanie::UlozitIso { cesty, .. } => {
            if cesty.is_empty() {
                return Err("Pridaj aspoň jeden súbor alebo priečinok.".into());
            }
        }
        Zadanie::Obraz { cesta } => {
            iso::over_obraz(cesta)?;
        }
        Zadanie::Mazanie { .. } => {}
    }
    if druh != "iso" && mechanika.is_empty() {
        return Err("Vyber napaľovačku.".into());
    }
    let nazov_mechaniky = v
        .napalovanie
        .lock()
        .unwrap()
        .mechaniky
        .iter()
        .find(|m| m.cesta == mechanika)
        .map(|m| m.nazov.clone())
        .unwrap_or_else(|| mechanika.clone());
    let zrusene = Arc::new(AtomicBool::new(false));
    {
        let mut n = v.napalovanie.lock().unwrap();
        n.zrusene = Some(zrusene.clone());
        n.zvuk_ids.clear();
        n.uloha = Some(Uloha {
            druh: druh.into(),
            mechanika: mechanika.clone(),
            nazov_mechaniky,
            stav: "bezi".into(),
            faza: String::new(),
            text: "Začínam…".into(),
            overit: volby.overit && druh != "iso",
            ..Default::default()
        });
    }
    let v2 = v.clone();
    v.rt_spawn(async move {
        let id = super::fronta::nove_id();
        let docasny = std::env::temp_dir().join(format!("kometa-napalovanie-{id}"));
        let r = pracuj(&v2, &mechanika, zadanie, &volby, &docasny, &zrusene).await;
        let _ = tokio::fs::remove_dir_all(&docasny).await;
        let ids = std::mem::take(&mut v2.napalovanie.lock().unwrap().zvuk_ids);
        if !ids.is_empty() {
            zvuk::zrus(&v2, &ids);
            // úlohy konverzie, ktoré sa práve rušia, dobehnú samy – zmažú sa, keď skončia
            for _ in 0..100 {
                if zvuk::stav_uloh(&v2, &ids)
                    .iter()
                    .all(|(s, _, _)| !matches!(s.as_str(), "caka" | "bezi"))
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            zvuk::odstran(&v2, &ids);
        }
        let zrus = zrusene.load(Ordering::Relaxed);
        let druh = v2
            .napalovanie
            .lock()
            .unwrap()
            .uloha
            .as_ref()
            .map(|u| u.druh.clone())
            .unwrap_or_default();
        match &r {
            Ok(t) => v2.zapis(format!("💿 {t}")),
            Err(e) if !zrus => v2.zapis(format!("✖ Napaľovanie: {e}")),
            _ => {}
        }
        uprav(&v2, |u| {
            u.rychlost = None;
            match r {
                Ok(t) => {
                    u.stav = "hotovo".into();
                    u.podiel = 1.0;
                    u.text = t;
                }
                Err(_) if zrus => {
                    u.stav = "zrusene".into();
                    u.text = ZRUSENE.into();
                }
                Err(e) => {
                    u.stav = "chyba".into();
                    u.text = e;
                }
            }
        });
        let (nadpis, text) = {
            let n = v2.napalovanie.lock().unwrap();
            let u = n.uloha.clone().unwrap_or_default();
            (
                match u.stav.as_str() {
                    "hotovo" if druh == "mazanie" => "Disk je vymazaný",
                    "hotovo" if druh == "iso" => "Obraz je uložený",
                    "hotovo" => "Disk je napálený",
                    "zrusene" => "Napaľovanie zrušené",
                    _ => "Napaľovanie sa nepodarilo",
                },
                u.text,
            )
        };
        v2.prostredie
            .oznam_so_strankou(nadpis, &text, "napalovanie");
        // zoznam mechaník po zápise (disk sa zmenil)
        let v3 = v2.clone();
        let _ = tokio::task::spawn_blocking(move || mechaniky(&v3)).await;
    });
    Ok(())
}

/// Zruší bežiace napaľovanie.
pub fn zrus(v: &Vnutro) {
    let n = v.napalovanie.lock().unwrap();
    if let Some(z) = &n.zrusene {
        z.store(true, Ordering::Relaxed);
    }
    let ids = n.zvuk_ids.clone();
    drop(n);
    if !ids.is_empty() {
        zvuk::zrus(v, &ids);
    }
}

/// Odstráni skončenú úlohu z okna.
pub fn vycisti(v: &Vnutro) {
    let mut n = v.napalovanie.lock().unwrap();
    if !n.bezi() {
        n.uloha = None;
    }
}

/// Disk z napaľovačky: skontroluje, že sa naň dá zapisovať, a či ho treba najprv vymazať.
fn over_medium(
    m: &Medium,
    zvuk: bool,
    sektorov: Option<u64>,
    vymazat: bool,
) -> Result<bool, String> {
    match m.stav.as_str() {
        "ziadny" => return Err(BEZ_DISKU.into()),
        "chyba" | "nepodporovany" => return Err(m.text.clone()),
        _ => {}
    }
    if zvuk && !m.cd {
        return Err(format!(
            "Zvukové CD sa dá napáliť len na CD-R alebo CD-RW – v napaľovačke je {}.",
            if m.druh.is_empty() {
                "iný disk"
            } else {
                &m.druh
            }
        ));
    }
    let treba_vymazat = m.stav != "prazdny" && !m.bez_mazania;
    if m.stav != "prazdny" {
        if !m.prepisovatelny {
            return Err(format!(
                "{} už je napálené a nedá sa zmazať – vlož prázdny disk.",
                if m.druh.is_empty() { "Disk" } else { &m.druh }
            ));
        }
        if !vymazat {
            return Err("Na disku sú dáta – potvrď, že sa môžu vymazať.".into());
        }
    }
    if let Some(n) = sektorov {
        let miesto = if m.stav == "prazdny" {
            m.volne.max(m.kapacita)
        } else {
            m.kapacita.max(m.volne)
        };
        if miesto > 0 && n > miesto {
            let (treba, je) = if zvuk {
                (zvuk_cd::cas(n), zvuk_cd::cas(miesto))
            } else {
                (velkost_disku(n, false), velkost_disku(miesto, false))
            };
            return Err(format!(
                "Nezmestí sa – treba {treba}, na disk sa zmestí {je}. {}",
                if zvuk {
                    "Vyber menej skladieb."
                } else {
                    "Vyber menej súborov alebo väčší disk (DVD)."
                }
            ));
        }
    }
    Ok(treba_vymazat)
}

/// Aktuálny disk v napaľovačke (blokuje).
fn medium(z: &dyn Zapisovac, cesta: &str) -> Result<Medium, String> {
    z.mechaniky()?
        .into_iter()
        .find(|m| m.cesta == cesta)
        .map(|m| m.medium)
        .ok_or_else(|| "Napaľovačka sa nenašla – je pripojená?".to_string())
}

/// Zabráni uspatiu počítača, kým žije.
struct Bdenie {
    #[cfg(not(windows))]
    proces: Option<std::process::Child>,
}

impl Bdenie {
    fn new() -> Bdenie {
        #[cfg(windows)]
        {
            imapi::nespat(true);
            Bdenie {}
        }
        #[cfg(target_os = "macos")]
        {
            let p = std::process::Command::new("caffeinate")
                .args(["-i", "-w", &std::process::id().to_string()])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .ok();
            Bdenie { proces: p }
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            let p = std::process::Command::new("systemd-inhibit")
                .args([
                    "--what=sleep:idle",
                    "--who=Kometa",
                    "--why=Napaľovanie disku",
                    "--mode=block",
                    "cat",
                ])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .ok();
            Bdenie { proces: p }
        }
    }
}

impl Drop for Bdenie {
    fn drop(&mut self) {
        #[cfg(windows)]
        imapi::nespat(false);
        #[cfg(not(windows))]
        if let Some(p) = self.proces.as_mut() {
            let _ = p.kill();
            let _ = p.wait();
        }
    }
}

fn spoj(r: Result<Result<String, String>, tokio::task::JoinError>) -> Result<String, String> {
    r.unwrap_or_else(|e| Err(format!("Napaľovanie spadlo: {e}")))
}

async fn pracuj(
    v: &Arc<Vnutro>,
    mechanika: &str,
    zadanie: Zadanie,
    volby: &VolbyOkna,
    docasny: &Path,
    zrusene: &Arc<AtomicBool>,
) -> Result<String, String> {
    std::fs::create_dir_all(docasny)
        .map_err(|e| format!("Dočasný priečinok sa nedá vytvoriť ({e})."))?;
    let vz = VolbyZapisu {
        pomaly: volby.rychlost != "najvyssia",
        overit: volby.overit,
        vymazat: volby.vymazat,
    };
    let vysunut = volby.vysunut;
    match zadanie {
        Zadanie::Mazanie { uplne } => {
            let (v2, m, z) = (v.clone(), mechanika.to_string(), zrusene.clone());
            spoj(
                tokio::task::spawn_blocking(move || {
                    let _b = Bdenie::new();
                    let zap = zapisovac();
                    let me = medium(zap.as_ref(), &m)?;
                    match me.stav.as_str() {
                        "ziadny" => return Err(BEZ_DISKU.to_string()),
                        "chyba" => return Err(me.text),
                        _ => {}
                    }
                    if !me.prepisovatelny {
                        return Err(format!(
                            "Tento disk ({}) sa nedá vymazať – vymazať ide len CD-RW, DVD-RW či DVD+RW.",
                            if me.druh.is_empty() { "neznámy" } else { &me.druh }
                        ));
                    }
                    let p = priebeh(&v2, &z);
                    p.faza("maze", 0.0, None);
                    zap.vymaz(&m, uplne, &p)?;
                    if vysunut {
                        zap.vysun(&m);
                    }
                    Ok(format!("Disk {} je vymazaný a pripravený na napálenie.", me.druh))
                })
                .await,
            )
        }
        Zadanie::Obraz { cesta } => {
            let sektorov = iso::over_obraz(&cesta)?;
            let (v2, m, z) = (v.clone(), mechanika.to_string(), zrusene.clone());
            uprav(v, |u| {
                u.popis = format!("Obraz {}", velkost_disku(sektorov, false))
            });
            spoj(
                tokio::task::spawn_blocking(move || {
                    let _b = Bdenie::new();
                    let zap = zapisovac();
                    let me = medium(zap.as_ref(), &m)?;
                    let vymazat = over_medium(&me, false, Some(sektorov), vz.vymazat)?;
                    napal_iso(&v2, zap.as_ref(), &m, &cesta, vymazat, &vz, &z, vysunut)
                })
                .await,
            )
        }
        Zadanie::UlozitIso {
            cesty,
            nazov,
            priecinok,
        } => {
            let (v2, z) = (v.clone(), zrusene.clone());
            spoj(
                tokio::task::spawn_blocking(move || {
                    let plan = iso::Plan::naplanuj(&cesty, &nazov);
                    if let Some(c) = plan.chyby.first() {
                        return Err(c.clone());
                    }
                    std::fs::create_dir_all(&priecinok).map_err(|e| {
                        format!("Priečinok {} sa nedá vytvoriť ({e}).", priecinok.display())
                    })?;
                    let meno = super::nazvy::bezpecna_cast(if nazov.trim().is_empty() {
                        "Disk"
                    } else {
                        nazov.trim()
                    });
                    let mut ciel = priecinok.join(format!("{meno}.iso"));
                    let mut i = 2;
                    while ciel.exists() {
                        ciel = priecinok.join(format!("{meno} ({i}).iso"));
                        i += 1;
                    }
                    let p = priebeh(&v2, &z);
                    if let Err(e) = vytvor_obraz(&plan, &ciel, &p) {
                        let _ = std::fs::remove_file(&ciel);
                        return Err(e);
                    }
                    uprav(&v2, |u| u.vysledok = Some(ciel.clone()));
                    Ok(format!(
                        "Obraz {} je uložený ({}).",
                        ciel.file_name().unwrap_or_default().to_string_lossy(),
                        velkost_disku(plan.sektorov, false)
                    ))
                })
                .await,
            )
        }
        Zadanie::Data { cesty, nazov } => {
            let (v2, m, z, d) = (
                v.clone(),
                mechanika.to_string(),
                zrusene.clone(),
                docasny.to_path_buf(),
            );
            spoj(
                tokio::task::spawn_blocking(move || {
                    let _b = Bdenie::new();
                    let plan = iso::Plan::naplanuj(&cesty, &nazov);
                    if let Some(c) = plan.chyby.first() {
                        return Err(c.clone());
                    }
                    uprav(&v2, |u| {
                        u.popis = format!(
                            "{} súborov · {}",
                            plan.suborov,
                            velkost_disku(plan.sektorov, false)
                        )
                    });
                    let zap = zapisovac();
                    let me = medium(zap.as_ref(), &m)?;
                    let vymazat = over_medium(&me, false, Some(plan.sektorov), vz.vymazat)?;
                    let obraz = d.join("disk.iso");
                    let p = priebeh(&v2, &z);
                    vytvor_obraz(&plan, &obraz, &p)?;
                    napal_iso(&v2, zap.as_ref(), &m, &obraz, vymazat, &vz, &z, vysunut)
                })
                .await,
            )
        }
        Zadanie::Zvuk { skladby, album } => {
            // disk sa skontroluje ešte pred prípravou skladieb (tá trvá)
            let m = mechanika.to_string();
            let me = tokio::task::spawn_blocking(move || medium(zapisovac().as_ref(), &m))
                .await
                .map_err(|e| e.to_string())??;
            over_medium(&me, true, None, vz.vymazat)?;
            let cd = priprav_skladby(v, &skladby, &album, volby, docasny, zrusene).await?;
            let (v2, m, z, d) = (
                v.clone(),
                mechanika.to_string(),
                zrusene.clone(),
                docasny.to_path_buf(),
            );
            spoj(
                tokio::task::spawn_blocking(move || {
                    let _b = Bdenie::new();
                    let zap = zapisovac();
                    let me = medium(zap.as_ref(), &m)?;
                    let vymazat = over_medium(&me, true, Some(cd.sektorov()), vz.vymazat)?;
                    let p = priebeh(&v2, &z);
                    if vymazat {
                        p.faza("maze", 0.0, None);
                        zap.vymaz(&m, false, &p)?;
                    }
                    if p.zrusene() {
                        return Err(ZRUSENE.into());
                    }
                    p.faza("napaluje", 0.0, None);
                    zap.napal_zvuk(&m, &cd, &d, &vz, &p)?;
                    if vz.overit {
                        p.faza("overuje", 0.0, None);
                        zap.over_zvuk(&m, &cd)?;
                        p.faza("overuje", 1.0, None);
                    }
                    if vysunut {
                        zap.vysun(&m);
                    }
                    let n = cd.stopy.len();
                    Ok(format!(
                        "Hotovo – napálené zvukové CD ({} · {}){}.",
                        pocet_skladieb(n),
                        zvuk_cd::cas(cd.sektorov()),
                        if vz.overit { ", overené" } else { "" }
                    ))
                })
                .await,
            )
        }
    }
}

/// Vytvorí obraz ISO do súboru s priebehom „vytvara“.
fn vytvor_obraz(plan: &iso::Plan, ciel: &Path, p: &Priebeh) -> Result<(), String> {
    let f = std::fs::File::create(ciel).map_err(|e| format!("Obraz sa nedá vytvoriť ({e})."))?;
    let mut w = std::io::BufWriter::with_capacity(1 << 20, f);
    let celkom = plan.bajtov().max(1) as f64;
    p.faza("vytvara", 0.0, None);
    plan.zapis(&mut w, &mut |n| {
        p.faza("vytvara", n as f64 / celkom, None);
        !p.zrusene()
    })
    .map_err(|e| {
        if e.contains("No space") || e.contains("os error 28") || e.contains("os error 112") {
            format!(
                "Na disku počítača nie je dosť miesta pre dočasný obraz ({}).",
                velkost_disku(plan.sektorov, false)
            )
        } else {
            e
        }
    })?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn napal_iso(
    v: &Arc<Vnutro>,
    zap: &dyn Zapisovac,
    m: &str,
    obraz: &Path,
    vymazat: bool,
    vz: &VolbyZapisu,
    z: &Arc<AtomicBool>,
    vysunut: bool,
) -> Result<String, String> {
    let p = priebeh(v, z);
    if vymazat {
        p.faza("maze", 0.0, None);
        zap.vymaz(m, false, &p)?;
    }
    if p.zrusene() {
        return Err(ZRUSENE.into());
    }
    p.faza("napaluje", 0.0, None);
    zap.napal_obraz(m, obraz, vz, &p)?;
    if vysunut {
        zap.vysun(m);
    }
    Ok(format!(
        "Hotovo – disk je napálený{}.",
        if vz.overit { " a overený" } else { "" }
    ))
}

/// Skladby → konverzia zvuku (WAV pre CD) → surový zvuk po sektoroch.
async fn priprav_skladby(
    v: &Arc<Vnutro>,
    skladby: &[SkladbaOkna],
    album: &AlbumOkna,
    volby: &VolbyOkna,
    docasny: &Path,
    zrusene: &Arc<AtomicBool>,
) -> Result<PripraveneCd, String> {
    let n = skladby.len();
    faza(v, "pripravuje", 0.0, None);
    uprav(v, |u| {
        u.skladby = Some((0, n));
        u.popis = pocet_skladieb(n);
    });
    let hlasitost = volby.hlasitost.as_str();
    let vz = zvuk::VolbyZvuku {
        format: zvuk::Format::Wav,
        hlbka: 16,
        frekvencia: 44_100,
        kanaly: 2,
        pomenovanie: "struktura".into(),
        kam: "priecinok".into(),
        hlasitost: if hlasitost == "bez" { "bez" } else { "r128" }.into(),
        ciel: volby
            .ciel
            .clamp(super::hlasitost::CIEL_OD, super::hlasitost::CIEL_DO),
        album: hlasitost == "album",
        do_kosa: false,
        obal_k_vysledku: false,
        ..Default::default()
    };
    let subory: Vec<(zvuk::SuborZOkna, PathBuf)> = skladby
        .iter()
        .enumerate()
        .map(|(i, s)| {
            (
                zvuk::SuborZOkna {
                    cesta: s.cesta.clone(),
                    ..Default::default()
                },
                docasny.join(format!("{:02}.wav", i + 1)),
            )
        })
        .collect();
    let ids = zvuk::pridaj_skryte(v, subory, &vz, hlasitost == "album");
    v.napalovanie.lock().unwrap().zvuk_ids = ids.clone();
    loop {
        let stavy = zvuk::stav_uloh(v, &ids);
        let hotove = stavy
            .iter()
            .filter(|(s, _, _)| !matches!(s.as_str(), "caka" | "bezi"))
            .count();
        let podiel = stavy
            .iter()
            .map(|(s, p, _)| {
                if matches!(s.as_str(), "caka" | "bezi") {
                    *p
                } else {
                    1.0
                }
            })
            .sum::<f64>()
            / n.max(1) as f64;
        faza(v, "pripravuje", podiel, None);
        uprav(v, |u| {
            u.skladby = Some((hotove, n));
            u.text = format!("Pripravujem skladby (prevod a hlasitosť)… {hotove} z {n}");
        });
        if zrusene.load(Ordering::Relaxed) {
            zvuk::zrus(v, &ids);
            return Err(ZRUSENE.into());
        }
        if hotove == n {
            if let Some((i, (_, _, t))) = stavy
                .iter()
                .enumerate()
                .find(|(_, (s, _, _))| s != "hotovo")
            {
                let meno = skladby[i]
                    .cesta
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                return Err(format!(
                    "Skladba {} ({meno}) sa nedala pripraviť: {t}",
                    i + 1
                ));
            }
            break;
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
    let (sk, al, d) = (skladby.to_vec(), album.clone(), docasny.to_path_buf());
    let (medzery, cdtext) = (volby.medzery, volby.cdtext);
    tokio::task::spawn_blocking(move || {
        let mut cd = PripraveneCd {
            medzery,
            cdtext,
            album: al.album,
            interpret: al.interpret,
            ..Default::default()
        };
        for (i, s) in sk.iter().enumerate() {
            let wav = d.join(format!("{:02}.wav", i + 1));
            let pcm = d.join(format!("{:02}.pcm", i + 1));
            let sektorov =
                zvuk_cd::wav_na_pcm(&wav, &pcm).map_err(|e| format!("Skladba {}: {e}", i + 1))?;
            let _ = std::fs::remove_file(&wav);
            cd.stopy.push(zvuk_cd::Stopa {
                pcm,
                sektorov,
                nazov: s.nazov.clone(),
                interpret: s.interpret.clone(),
            });
        }
        Ok(cd)
    })
    .await
    .map_err(|e| e.to_string())?
}
