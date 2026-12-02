//! Hudobné CD: mechaniky, obsah disku, čítanie skladieb (rýchle alebo presné) a uloženie cez
//! konverziu zvuku.
//!
//! - **Čítanie** ide cez crate `cd-da-reader` (SCSI vo Windows a Linuxe, IOKit v macOS). FFmpeg,
//!   ktorý Kometa používa, CD čítať nevie.
//! - **Presný režim:** každá skladba sa prečíta dvakrát a porovnajú sa kontrolné súčty úsekov.
//!   Úsek, ktorý sa líši, sa číta znova, kým sa dve čítania nezhodnú; keď sa nezhodnú ani po
//!   viacerých pokusoch, skladba sa označí ako neistá.
//! - **Chránené, šifrované a nie-zvukové disky** Kometa slušne odmietne – nič neobchádza.
//! - Prečítané skladby (WAV v dočasnom priečinku) idú ako jedna dávka do konverzie zvuku
//!   ([`super::zvuk`]) so značkami a obalom z MusicBrainz ([`super::musicbrainz`]); ReplayGain
//!   albumu sa tak meria nad celým CD. Dočasné súbory sa potom zmažú.

use super::musicbrainz::{self, TocDisku, Vydanie};
use super::znacky::{Obal, Znacky};
use super::zvuk::{self, SuborZOkna, VolbaObalu, VolbyZvuku};
use super::Vnutro;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

/// Bajtov zvuku v jednom sektore (1/75 s, 16 bit stereo 44,1 kHz).
pub const SEKTOR: usize = 2352;
/// Sektorov za sekundu.
pub const ZA_SEKUNDU: u32 = 75;
/// Sektorov v jednom čítaní.
const USEK: u32 = 27;
/// Medzera medzi zvukovou a dátovou časťou CD-Extra (sektory).
const MEDZERA_CD_EXTRA: u32 = 11_400;
/// Koľkokrát sa úsek v presnom režime číta znova, kým sa dve čítania nezhodnú.
const POKUSOV_NAVYSE: usize = 6;

pub const NIE_HUDOBNE: &str = "V mechanike nie je hudobné CD – je to dátový disk (napríklad DVD, \
    CD s programami alebo s MP3). Kometa číta len hudobné CD; zvukové súbory z dátového disku \
    otvoríš v karte Konverzia zvuku.";
pub const CHRANENE: &str = "Disk je chránený proti kopírovaniu alebo šifrovaný (jeho obsah je \
    zámerne upravený). Kometa ochranu neobchádza, takýto disk neprečíta.";
pub const PRAZDNA: &str = "V mechanike nie je disk.";
pub const ZRUSENE: &str = "Zrušené";

// ---------------------------------------------------------------------------------------------
// Obsah disku
// ---------------------------------------------------------------------------------------------

/// Skladba na disku.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Skladba {
    pub cislo: u8,
    /// prvý sektor (LBA, 0 = začiatok programu)
    pub zaciatok: u32,
    pub sektorov: u32,
    pub zvuk: bool,
}

impl Skladba {
    pub fn sekundy(&self) -> f64 {
        self.sektorov as f64 / ZA_SEKUNDU as f64
    }
}

/// Obsah disku (TOC).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Disk {
    pub skladby: Vec<Skladba>,
    /// koniec disku (lead-out, LBA)
    pub koniec: u32,
}

impl Disk {
    /// Z čísel skladieb, začiatkov, zvuk/dáta a konca disku. Skladba končí, kde začína ďalšia;
    /// posledná zvuková skladba pred dátovou časťou CD-Extra bez medzery medzi nimi.
    pub fn z_casti(casti: &[(u8, u32, bool)], koniec: u32) -> Disk {
        let mut skladby = vec![];
        for (i, &(cislo, zaciatok, zvuk)) in casti.iter().enumerate() {
            let dalsia = casti.get(i + 1);
            let mut k = dalsia.map(|d| d.1).unwrap_or(koniec);
            if let Some(&(_, z, false)) = dalsia {
                if zvuk && z > zaciatok + MEDZERA_CD_EXTRA {
                    k = z - MEDZERA_CD_EXTRA;
                }
            }
            skladby.push(Skladba {
                cislo,
                zaciatok,
                sektorov: k.saturating_sub(zaciatok),
                zvuk,
            });
        }
        Disk { skladby, koniec }
    }

    fn z_toc(t: &cd_da_reader::Toc) -> Disk {
        let casti: Vec<(u8, u32, bool)> = t
            .tracks
            .iter()
            .map(|s| (s.number, s.start_lba, s.is_audio))
            .collect();
        Disk::z_casti(&casti, t.leadout_lba)
    }

    pub fn zvukove(&self) -> impl Iterator<Item = &Skladba> {
        self.skladby.iter().filter(|s| s.zvuk)
    }

    /// Je to hudobné CD s rozumným obsahom? Inak zrozumiteľná správa (dátový disk, chránený).
    pub fn over(&self) -> Result<(), String> {
        if self.skladby.is_empty() {
            return Err("Disk je prázdny (nenapálený) alebo sa nedá prečítať.".into());
        }
        if self.zvukove().next().is_none() {
            return Err(NIE_HUDOBNE.into());
        }
        let rastie = self
            .skladby
            .windows(2)
            .all(|w| w[1].zaciatok > w[0].zaciatok && w[1].cislo > w[0].cislo);
        let posledny = self.skladby.last().map(|s| s.zaciatok).unwrap_or(0);
        // skladba kratšia ako sekunda, disk dlhší ako 100 minút alebo skladby mimo poradia –
        // obsah je poškodený alebo zámerne upravený (ochrana proti kopírovaniu)
        if !rastie
            || self.koniec <= posledny
            || self.koniec > 100 * 60 * ZA_SEKUNDU
            || self.zvukove().any(|s| s.sektorov < ZA_SEKUNDU)
        {
            return Err(CHRANENE.into());
        }
        Ok(())
    }

    /// Obsah pre MusicBrainz (len zvukové skladby, posuny so 150 sektormi úvodu).
    pub fn toc_mb(&self) -> TocDisku {
        let z: Vec<&Skladba> = self.zvukove().collect();
        let prva = z.first().map(|s| s.cislo).unwrap_or(1);
        let posledna = z.last().map(|s| s.cislo).unwrap_or(1);
        let koniec = z
            .last()
            .map(|s| s.zaciatok + s.sektorov + 150)
            .unwrap_or(self.koniec + 150);
        TocDisku {
            prva,
            posledna,
            koniec,
            zaciatky: z.iter().map(|s| s.zaciatok + 150).collect(),
        }
    }

    pub fn dlzka(&self) -> f64 {
        self.zvukove().map(Skladba::sekundy).sum()
    }

    pub fn pre_okno(&self) -> Value {
        json!({
            "skladby": self.zvukove().map(|s| json!({"cislo": s.cislo, "dlzka": s.sekundy()})).collect::<Vec<_>>(),
            "dlzka": self.dlzka(),
            "datova": self.skladby.iter().any(|s| !s.zvuk),
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Mechanika
// ---------------------------------------------------------------------------------------------

/// Chyba mechaniky: stav pre okno („prazdna“, „data“, „chranene“, „chyba“) a správa.
pub type ChybaMechaniky = (&'static str, String);

/// Prečo čítanie zlyhalo.
#[derive(Debug, Clone, PartialEq)]
pub enum Zlyhanie {
    /// sektor sa nedá prečítať (škrabanec, nečistota) – skúsi sa znova, po sektoroch
    Necitatelne,
    /// ďalej sa čítať nedá (disk zmizol, šifrovaný disk…) – správa pre človeka
    Koniec(String),
}

/// Zdroj zvuku z CD – skutočná mechanika alebo falošná pre skúšky.
pub trait Citac: Send {
    fn disk(&self) -> Result<Disk, String>;
    /// `n` sektorov od `lba` – presne `n × 2352` bajtov.
    fn citaj(&self, lba: u32, n: u32) -> Result<Vec<u8>, Zlyhanie>;
}

/// Mechanika pre okno.
#[derive(Debug, Clone, Serialize)]
pub struct InfoMechaniky {
    pub cesta: String,
    pub nazov: String,
    /// „hudobne“, „prazdna“, „data“, „chranene“, „chyba“
    pub stav: String,
    pub text: String,
    pub disc_id: Option<String>,
    pub skladieb: usize,
    pub dlzka: f64,
}

/// Meno mechaniky pre človeka: `\\.\D:` → „D:“.
pub fn nazov_mechaniky(cesta: &str) -> String {
    if let Some(p) = cesta.strip_prefix(r"\\.\") {
        return p.to_string();
    }
    if let Some(i) = cesta.strip_prefix("skuska:") {
        return format!("Skúšobná mechanika {i}");
    }
    cesta.to_string()
}

/// Druh chyby mechaniky: (stav pre okno, správa).
fn popis_io(e: &std::io::Error, cesta: &str) -> (&'static str, String) {
    let m = nazov_mechaniky(cesta);
    if e.kind() == std::io::ErrorKind::PermissionDenied {
        return ("chyba", pristup_odmietnuty(&m));
    }
    match e.raw_os_error() {
        // EBUSY (Linux, macOS); ERROR_SHARING_VIOLATION (Windows)
        Some(16) if cfg!(unix) => ("chyba", obsadena(&m)),
        Some(32) if cfg!(windows) => ("chyba", obsadena(&m)),
        // ENOMEDIUM (Linux); ERROR_NOT_READY (Windows)
        Some(123) if cfg!(target_os = "linux") => ("prazdna", PRAZDNA.into()),
        Some(21) if cfg!(windows) => ("prazdna", PRAZDNA.into()),
        _ => ("chyba", format!("Mechanika {m} sa nedá otvoriť ({e}).")),
    }
}

fn pristup_odmietnuty(m: &str) -> String {
    if cfg!(target_os = "linux") {
        format!(
            "Kometa nemá prístup k mechanike {m}. Pridaj svoj účet do skupiny cdrom \
             (príkaz: sudo usermod -aG cdrom $USER), odhlás sa a prihlás znova."
        )
    } else if cfg!(target_os = "macos") {
        format!(
            "macOS nedovolil prístup k mechanike {m}. Zatvor programy, ktoré CD používajú \
             (Hudba, iTunes), prípadne odpoj zväzok CD príkazom diskutil unmountDisk {m} \
             a skús to znova."
        )
    } else {
        format!(
            "Windows nedovolil prístup k mechanike {m}. Zatvor programy, ktoré CD práve \
             používajú (prehrávač, napaľovanie), a skús to znova."
        )
    }
}

fn obsadena(m: &str) -> String {
    if cfg!(target_os = "macos") {
        format!(
            "Mechaniku {m} práve používa iný program alebo systém. Zatvor Hudbu či iTunes, \
             prípadne odpoj zväzok CD (diskutil unmountDisk {m}) a skús to znova."
        )
    } else {
        format!(
            "Mechaniku {m} práve používa iný program. Zatvor ho (prehrávač, napaľovanie) \
             a skús to znova."
        )
    }
}

/// Chyba z cd-da-reader pri otváraní a čítaní obsahu disku: (stav pre okno, správa).
fn popis_chyby(e: &cd_da_reader::CdReaderError, cesta: &str) -> (&'static str, String) {
    use cd_da_reader::CdReaderError as E;
    match e {
        E::Io(io) => popis_io(io, cesta),
        E::Scsi(s) => popis_scsi(s.sense_key, s.asc),
        E::Parse(_) => (
            "chranene",
            format!("Obsah disku sa nedá prečítať. {CHRANENE}"),
        ),
        E::NoUsableDrive => ("prazdna", PRAZDNA.into()),
        e => ("chyba", format!("Mechanika hlási chybu: {e}")),
    }
}

/// SCSI: kľúč a kód chyby (sense key, ASC) → (stav, správa).
fn popis_scsi(kluc: Option<u8>, asc: Option<u8>) -> (&'static str, String) {
    match (kluc, asc) {
        (_, Some(0x3A)) => ("prazdna", PRAZDNA.into()),
        (Some(2), Some(0x04)) | (_, Some(0x28)) => (
            "prazdna",
            "Disk sa ešte načítava – o chvíľu to skúsim znova.".into(),
        ),
        // kopírovacia ochrana (CSS, AACS a pod.)
        (_, Some(0x6F)) => ("chranene", CHRANENE.into()),
        (Some(5), Some(0x24)) | (Some(5), Some(0x64)) | (Some(3), _) => (
            "chyba",
            "Disk sa nedá prečítať – je prázdny (nenapálený), poškodený, alebo to nie je hudobné CD."
                .into(),
        ),
        _ => (
            "chyba",
            "Mechanika disk neprečítala – skús ho vybrať, očistiť a vložiť znova.".into(),
        ),
    }
}

/// Skutočná mechanika.
struct Mechanika {
    r: cd_da_reader::CdReader,
    cesta: String,
}

impl Citac for Mechanika {
    fn disk(&self) -> Result<Disk, String> {
        let t = self
            .r
            .read_toc()
            .map_err(|e| popis_chyby(&e, &self.cesta).1)?;
        Ok(Disk::z_toc(&t))
    }

    fn citaj(&self, lba: u32, n: u32) -> Result<Vec<u8>, Zlyhanie> {
        use cd_da_reader::{CdReaderError as E, ReadOptions, RetryConfig};
        let o = ReadOptions::default().with_retry(RetryConfig::default().with_max_attempts(3));
        match self.r.read_sector_range(lba, n, &o) {
            Ok(d) if d.len() == n as usize * SEKTOR => Ok(d),
            Ok(_) => Err(Zlyhanie::Necitatelne),
            Err(E::Scsi(s)) => match popis_scsi(s.sense_key, s.asc) {
                ("prazdna", _) => Err(Zlyhanie::Koniec(
                    "Disk z mechaniky zmizol – vlož ho späť a začni znova.".into(),
                )),
                ("chranene", t) => Err(Zlyhanie::Koniec(t)),
                _ => Err(Zlyhanie::Necitatelne),
            },
            Err(E::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
                ) =>
            {
                Err(Zlyhanie::Koniec(popis_io(&e, &self.cesta).1))
            }
            Err(_) => Err(Zlyhanie::Necitatelne),
        }
    }
}

/// Mechaniky v počítači (pre skúšky falošné z `KOMETA_SKUSKA_CD`).
fn cesty_mechanik() -> Vec<String> {
    if let Some(f) = Falosna::nastavenie() {
        return (0..f.mechaniky.len())
            .map(|i| format!("skuska:{i}"))
            .collect();
    }
    match cd_da_reader::CdReader::list_drives() {
        Ok(m) => m.into_iter().map(|d| d.path).collect(),
        Err(_) => vec![],
    }
}

/// Otvorí mechaniku.
pub fn otvor(cesta: &str) -> Result<Box<dyn Citac>, ChybaMechaniky> {
    if let Some(i) = cesta.strip_prefix("skuska:") {
        let f = Falosna::nastavenie().ok_or(("chyba", "Skúšobná mechanika nie je.".into()))?;
        let i: usize = i.parse().unwrap_or(usize::MAX);
        let m = f
            .mechaniky
            .get(i)
            .cloned()
            .ok_or(("chyba", "Skúšobná mechanika nie je.".into()))?;
        if m.stav == "pristup" {
            let e = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
            return Err(popis_io(&e, cesta));
        }
        if VYSUNUTE.lock().unwrap().contains(&i) {
            return Err(("prazdna", PRAZDNA.into()));
        }
        return Ok(Box::new(Falosna::new(m)));
    }
    match cd_da_reader::CdReader::open_path(cesta) {
        Ok(r) => Ok(Box::new(Mechanika {
            r,
            cesta: cesta.to_string(),
        })),
        Err(e) => Err(popis_chyby(&e, cesta)),
    }
}

/// Otvorí mechaniku a prečíta obsah disku; overí, že je to hudobné CD.
pub fn nacitaj_disk(cesta: &str) -> Result<(Box<dyn Citac>, Disk), ChybaMechaniky> {
    let c = otvor(cesta)?;
    let d = c.disk().map_err(|t| {
        let stav = if t == PRAZDNA || t.starts_with("Disk sa ešte") {
            "prazdna"
        } else if t.contains("chránený") {
            "chranene"
        } else {
            "chyba"
        };
        (stav, t)
    })?;
    if let Err(t) = d.over() {
        let stav = if t == NIE_HUDOBNE {
            "data"
        } else if t == CHRANENE {
            "chranene"
        } else {
            "chyba"
        };
        return Err((stav, t));
    }
    Ok((c, d))
}

/// Všetky mechaniky a čo je v nich (blokuje – disk sa roztočí).
pub fn mechaniky() -> Vec<InfoMechaniky> {
    cesty_mechanik()
        .into_iter()
        .map(|cesta| {
            let nazov = nazov_mechaniky(&cesta);
            match nacitaj_disk(&cesta) {
                Ok((_, d)) => InfoMechaniky {
                    text: format!(
                        "Hudobné CD – {} skladieb, {}",
                        d.zvukove().count(),
                        dlzka_text(d.dlzka())
                    ),
                    disc_id: Some(d.toc_mb().disc_id()),
                    skladieb: d.zvukove().count(),
                    dlzka: d.dlzka(),
                    stav: "hudobne".into(),
                    cesta,
                    nazov,
                },
                Err((stav, text)) => InfoMechaniky {
                    cesta,
                    nazov,
                    stav: stav.into(),
                    text,
                    disc_id: None,
                    skladieb: 0,
                    dlzka: 0.0,
                },
            }
        })
        .collect()
}

fn dlzka_text(s: f64) -> String {
    let s = s.round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// Vysunie disk (príkazom systému).
pub fn vysun(cesta: &str) -> bool {
    if let Some(i) = cesta.strip_prefix("skuska:") {
        if let Ok(i) = i.parse() {
            VYSUNUTE.lock().unwrap().push(i);
        }
        return true;
    }
    #[cfg(windows)]
    {
        let pismeno = nazov_mechaniky(cesta);
        let s = format!(
            "(New-Object -ComObject Shell.Application).Namespace(17).ParseName({}).InvokeVerb('Eject')",
            super::prostredie::ps_retazec(&format!("{pismeno}\\"))
        );
        super::prostredie::powershell(&s).is_some()
    }
    #[cfg(target_os = "macos")]
    {
        super::prostredie::spusti("diskutil", &["eject", cesta]).is_some()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        super::prostredie::spusti("eject", &[cesta]).is_some()
    }
}

// ---------------------------------------------------------------------------------------------
// Čítanie skladby
// ---------------------------------------------------------------------------------------------

/// Ako dopadla skladba.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct VysledokSkladby {
    /// sektory, ktoré sa ani po opakovaní nedali prečítať (nahradilo ich ticho)
    pub necitatelne: u32,
    /// sektory, pri ktorých sa ani po opakovaní nezhodli dve čítania (presný režim)
    pub neiste: u32,
    /// úseky, ktoré sa pri overení líšili a opravili sa (presný režim)
    pub opravene: u32,
}

fn hlavicka_wav(bajtov: u32) -> Vec<u8> {
    let mut h = Vec::with_capacity(44);
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(36 + bajtov).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes()); // PCM
    h.extend_from_slice(&2u16.to_le_bytes()); // stereo
    h.extend_from_slice(&44_100u32.to_le_bytes());
    h.extend_from_slice(&(44_100u32 * 4).to_le_bytes());
    h.extend_from_slice(&4u16.to_le_bytes());
    h.extend_from_slice(&16u16.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&bajtov.to_le_bytes());
    h
}

fn odtlacok(d: &[u8]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    d.hash(&mut h);
    h.finish()
}

/// Najviac nečitateľných sektorov v skladbe: viac znamená poškodený alebo chránený disk.
fn limit_necitatelnych(sektorov: u32) -> u32 {
    (sektorov / 50).max(ZA_SEKUNDU)
}

/// Úsek: celý naraz, pri chybe po sektoroch; nečitateľný sektor nahradí ticho.
fn citaj_usek(c: &dyn Citac, lba: u32, n: u32, necitatelne: &mut u32) -> Result<Vec<u8>, String> {
    match c.citaj(lba, n) {
        Ok(d) if d.len() == n as usize * SEKTOR => return Ok(d),
        Err(Zlyhanie::Koniec(t)) => return Err(t),
        _ => {}
    }
    let mut out = Vec::with_capacity(n as usize * SEKTOR);
    for s in 0..n {
        let mut ok = None;
        for _ in 0..3 {
            match c.citaj(lba + s, 1) {
                Ok(d) if d.len() == SEKTOR => {
                    ok = Some(d);
                    break;
                }
                Err(Zlyhanie::Koniec(t)) => return Err(t),
                _ => {}
            }
        }
        match ok {
            Some(d) => out.extend_from_slice(&d),
            None => {
                *necitatelne += 1;
                out.extend(std::iter::repeat_n(0u8, SEKTOR));
            }
        }
    }
    Ok(out)
}

/// Prečíta úsek inde na disku, aby sa ďalšie čítanie nevzalo z vyrovnávacej pamäte mechaniky.
fn preplach(c: &dyn Citac, lba: Option<u32>) {
    if let Some(l) = lba {
        let _ = c.citaj(l, USEK);
    }
}

/// Prečíta skladbu do WAV. `presne` – druhé čítanie a porovnanie, rozdielne úseky znova.
/// `preplach` – sektor ďaleko od skladby (vyprázdnenie vyrovnávacej pamäte mechaniky).
/// `priebeh` dostane počet práve prečítaných sektorov (pri presnom režime spolu 2× dĺžka).
#[allow(clippy::too_many_arguments)]
pub fn citaj_skladbu(
    c: &dyn Citac,
    s: &Skladba,
    presne: bool,
    preplach_lba: Option<u32>,
    subor: &Path,
    zrus: &dyn Fn() -> bool,
    priebeh: &mut dyn FnMut(u32),
) -> Result<VysledokSkladby, String> {
    let bajtov = s.sektorov as u64 * SEKTOR as u64;
    if bajtov > u32::MAX as u64 - 36 {
        return Err(CHRANENE.into());
    }
    let chyba_zapisu = |e: std::io::Error| format!("Zápis na disk zlyhal: {e}");
    let subor = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(subor)
        .map_err(chyba_zapisu)?;
    let mut f = std::io::BufWriter::new(subor);
    f.write_all(&hlavicka_wav(bajtov as u32))
        .map_err(chyba_zapisu)?;
    let mut v = VysledokSkladby::default();
    let mut odtlacky = vec![];
    let limit = limit_necitatelnych(s.sektorov);
    let nedalo = || {
        format!(
            "Skladba {} sa nedá prečítať – disk je silno poškodený alebo chránený proti \
             kopírovaniu. Kometa ochranu neobchádza; poškriabaný disk skús očistiť.",
            s.cislo
        )
    };
    let mut lba = s.zaciatok;
    let koniec = s.zaciatok + s.sektorov;
    while lba < koniec {
        if zrus() {
            return Err(ZRUSENE.into());
        }
        let n = USEK.min(koniec - lba);
        let d = citaj_usek(c, lba, n, &mut v.necitatelne)?;
        if v.necitatelne > limit {
            return Err(nedalo());
        }
        f.write_all(&d).map_err(chyba_zapisu)?;
        odtlacky.push(odtlacok(&d));
        priebeh(n);
        lba += n;
    }
    let mut f = f.into_inner().map_err(|e| chyba_zapisu(e.into_error()))?;
    if presne {
        preplach(c, preplach_lba);
        let mut lba = s.zaciatok;
        let mut i = 0;
        while lba < koniec {
            if zrus() {
                return Err(ZRUSENE.into());
            }
            let n = USEK.min(koniec - lba);
            let mut navyse = 0;
            let d = citaj_usek(c, lba, n, &mut navyse)?;
            if odtlacok(&d) != odtlacky[i] {
                // čítania: prvé (zo súboru), druhé a ďalšie, kým sa dve nezhodnú
                let pozicia = 44 + (lba - s.zaciatok) as u64 * SEKTOR as u64;
                let mut prve = vec![0u8; d.len()];
                f.seek(SeekFrom::Start(pozicia)).map_err(chyba_zapisu)?;
                std::io::Read::read_exact(&mut f, &mut prve).map_err(chyba_zapisu)?;
                let mut citania: Vec<(u64, Vec<u8>)> = vec![(odtlacky[i], prve), (odtlacok(&d), d)];
                let mut vitaz = None;
                for _ in 0..POKUSOV_NAVYSE {
                    preplach(c, preplach_lba);
                    let mut x = 0;
                    let d = citaj_usek(c, lba, n, &mut x)?;
                    let h = odtlacok(&d);
                    let zhoda = citania.iter().any(|(o, _)| *o == h);
                    citania.push((h, d));
                    if zhoda {
                        vitaz = Some(h);
                        break;
                    }
                }
                match vitaz {
                    Some(h) if h != odtlacky[i] => {
                        let data = &citania.iter().find(|(o, _)| *o == h).unwrap().1;
                        f.seek(SeekFrom::Start(pozicia)).map_err(chyba_zapisu)?;
                        f.write_all(data).map_err(chyba_zapisu)?;
                        v.opravene += 1;
                    }
                    Some(_) => {}
                    None => v.neiste += n,
                }
                f.seek(SeekFrom::End(0)).map_err(chyba_zapisu)?;
            }
            priebeh(n);
            lba += n;
            i += 1;
        }
    }
    f.flush().map_err(chyba_zapisu)?;
    Ok(v)
}

// ---------------------------------------------------------------------------------------------
// Falošná mechanika pre skúšky (`KOMETA_SKUSKA_CD` = súbor JSON)
// ---------------------------------------------------------------------------------------------

static VYSUNUTE: Mutex<Vec<usize>> = Mutex::new(Vec::new());

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct NastavenieFalosnej {
    pub mechaniky: Vec<FalosnaMechanika>,
}

/// Skúšobný disk: dĺžky skladieb v sekundách a miesta, ktoré sa čítajú zle.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct FalosnaMechanika {
    /// „hudobne“, „prazdna“, „data“, „chranene“, „pristup“
    pub stav: String,
    pub skladby: Vec<f64>,
    /// za zvukovými skladbami dátová časť (CD-Extra)
    pub data_na_konci: bool,
    /// sektor → koľko čítaní vráti pokazené dáta
    pub zle: HashMap<u32, u32>,
    /// sektory, ktoré vrátia zakaždým iné dáta
    pub nestale: Vec<u32>,
    /// sektory, ktoré sa nedajú prečítať vôbec
    pub necitatelne: Vec<u32>,
    /// spomalenie každého čítania (ms) – na skúšku zrušenia
    pub pomaly_ms: u64,
}

pub struct Falosna {
    m: FalosnaMechanika,
    disk: Disk,
    zle: Mutex<HashMap<u32, u32>>,
    citani: AtomicU32,
}

impl Falosna {
    fn nastavenie() -> Option<NastavenieFalosnej> {
        let p = std::env::var("KOMETA_SKUSKA_CD")
            .ok()
            .filter(|x| !x.is_empty())?;
        serde_json::from_slice(&std::fs::read(p).ok()?).ok()
    }

    pub fn new(m: FalosnaMechanika) -> Self {
        let mut casti = vec![];
        let mut lba = 0u32;
        for (i, s) in m.skladby.iter().enumerate() {
            casti.push((i as u8 + 1, lba, true));
            lba += (s * ZA_SEKUNDU as f64).round() as u32;
        }
        if m.data_na_konci {
            lba += MEDZERA_CD_EXTRA;
            casti.push((casti.len() as u8 + 1, lba, false));
            lba += 30 * ZA_SEKUNDU;
        }
        let disk = match m.stav.as_str() {
            "data" => Disk::z_casti(&[(1, 0, false)], 300_000),
            // skladby mimo poradia – takto vyzerá zámerne upravený obsah
            "chranene" => Disk::z_casti(&[(1, 0, true), (2, 0, true)], 500_000),
            "prazdna" => Disk {
                skladby: vec![],
                koniec: 0,
            },
            _ => Disk::z_casti(&casti, lba),
        };
        Falosna {
            zle: Mutex::new(m.zle.clone()),
            m,
            disk,
            citani: AtomicU32::new(0),
        }
    }

    /// Zvuk sektora: tón podľa skladby (každá skladba iná výška).
    pub fn sektor(&self, lba: u32) -> Vec<u8> {
        let skladba = self
            .disk
            .skladby
            .iter()
            .rposition(|s| s.zaciatok <= lba)
            .unwrap_or(0);
        let f = 220.0 + 110.0 * skladba as f64;
        let mut out = Vec::with_capacity(SEKTOR);
        for k in 0..(SEKTOR / 4) {
            let t = (lba as u64 * (SEKTOR as u64 / 4) + k as u64) as f64 / 44_100.0;
            let x = ((2.0 * std::f64::consts::PI * f * t).sin() * 9000.0) as i16;
            let y = ((2.0 * std::f64::consts::PI * f * 1.5 * t).sin() * 6000.0) as i16;
            out.extend_from_slice(&x.to_le_bytes());
            out.extend_from_slice(&y.to_le_bytes());
        }
        out
    }
}

impl Citac for Falosna {
    fn disk(&self) -> Result<Disk, String> {
        if self.m.stav == "prazdna" {
            return Err(PRAZDNA.into());
        }
        Ok(self.disk.clone())
    }

    fn citaj(&self, lba: u32, n: u32) -> Result<Vec<u8>, Zlyhanie> {
        if self.m.pomaly_ms > 0 {
            std::thread::sleep(Duration::from_millis(self.m.pomaly_ms));
        }
        let c = self.citani.fetch_add(1, Ordering::Relaxed);
        let mut out = Vec::with_capacity(n as usize * SEKTOR);
        let mut zle = self.zle.lock().unwrap();
        for l in lba..lba + n {
            if self.m.necitatelne.contains(&l) {
                return Err(Zlyhanie::Necitatelne);
            }
            let mut d = self.sektor(l);
            if let Some(z) = zle.get_mut(&l) {
                if *z > 0 {
                    *z -= 1;
                    d[100] ^= 0x55;
                }
            }
            if self.m.nestale.contains(&l) {
                d[200] = d[200].wrapping_add(c as u8).wrapping_add(1);
                d[201] = d[201].wrapping_add((c >> 8) as u8);
            }
            out.extend_from_slice(&d);
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------------------------------
// Úloha: prečítať CD a uložiť ho cez konverziu zvuku
// ---------------------------------------------------------------------------------------------

/// Skladba na uloženie (z okna).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct SkladbaZOkna {
    pub cislo: u8,
    pub znacky: Znacky,
}

/// Obal albumu z okna.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ObalCd {
    /// obal vydania z Cover Art Archive (MBID)
    Mb(String),
    /// obrázok zo súboru
    Subor(PathBuf),
    #[default]
    Ziadny,
}

#[derive(Debug, Clone, Serialize)]
pub struct StavSkladby {
    pub cislo: u8,
    pub nazov: String,
    /// „caka“, „cita“, „overuje“, „precitana“, „chyba“, „zrusene“
    pub stav: String,
    pub podiel: f64,
    #[serde(flatten)]
    pub vysledok: VysledokSkladby,
    /// úloha konverzie zvuku
    pub uloha: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Citanie {
    pub id: String,
    /// „cita“, „konvertuje“, „hotovo“, „chyba“, „zrusene“
    pub stav: String,
    pub mechanika: String,
    pub album: String,
    pub presne: bool,
    pub skladby: Vec<StavSkladby>,
    pub podiel: f64,
    /// rýchlosť čítania (násobok rýchlosti prehrávania)
    pub rychlost: Option<f64>,
    pub text: String,
}

#[derive(Default)]
pub struct StavCd {
    pub citanie: Option<Citanie>,
    zrusenie: Option<CancellationToken>,
    /// obaly vydaní (MBID → obal)
    obaly: HashMap<String, Option<Obal>>,
    /// posledný zoznam mechaník (počas čítania sa mechaniky neotvárajú)
    pub mechaniky: Vec<InfoMechaniky>,
}

impl StavCd {
    pub fn pre_okno(&self) -> Value {
        json!({"citanie": self.citanie})
    }

    pub fn cita(&self) -> bool {
        self.citanie
            .as_ref()
            .is_some_and(|c| matches!(c.stav.as_str(), "cita" | "konvertuje"))
    }
}

fn uprav(v: &Vnutro, f: impl FnOnce(&mut Citanie)) {
    if let Some(c) = v.cd.lock().unwrap().citanie.as_mut() {
        f(c);
    }
}

/// Obal vydania z Cover Art Archive (zapamätá sa).
pub async fn obal_vydania(v: &Vnutro, id: &str) -> Option<Obal> {
    if let Some(o) = v.cd.lock().unwrap().obaly.get(id) {
        return o.clone();
    }
    let o = musicbrainz::obal(id).await;
    v.cd.lock().unwrap().obaly.insert(id.into(), o.clone());
    o
}

/// Načíta disk v mechanike a vyhľadá ho v MusicBrainz.
pub async fn nacitaj(v: &Arc<Vnutro>, cesta: String) -> Result<Value, String> {
    if v.cd.lock().unwrap().cita() {
        return Err("Z CD sa práve číta – počkaj, kým čítanie skončí.".into());
    }
    let c2 = cesta.clone();
    let d = tokio::task::spawn_blocking(move || nacitaj_disk(&c2).map(|(_, d)| d))
        .await
        .map_err(|_| "Mechanika neodpovedá.".to_string())?
        .map_err(|(_, t)| t)?;
    let toc = d.toc_mb();
    let (vydania, chyba_mb): (Vec<Vydanie>, Option<String>) =
        match musicbrainz::vyhladaj(&toc).await {
            Ok(x) => (x, None),
            Err(e) => (vec![], Some(e)),
        };
    v.zapis(format!(
        "CD {}: {} skladieb, Disc ID {}, MusicBrainz: {} vydaní",
        nazov_mechaniky(&cesta),
        d.zvukove().count(),
        toc.disc_id(),
        vydania.len()
    ));
    Ok(json!({
        "mechanika": cesta,
        "disk": d.pre_okno(),
        "disc_id": toc.disc_id(),
        "odkaz_pridat": toc.odkaz_pridat(),
        "vydania": vydania,
        "chyba_mb": chyba_mb,
    }))
}

/// Spustí čítanie CD a potom konverziu skladieb.
pub fn spusti(
    v: &Arc<Vnutro>,
    cesta: String,
    skladby: Vec<SkladbaZOkna>,
    obal: ObalCd,
    volby: VolbyZvuku,
    presne: bool,
    vysunut: bool,
) -> Result<(), String> {
    if skladby.is_empty() {
        return Err("Vyber aspoň jednu skladbu.".into());
    }
    if let Some(e) = super::nazvy::chyba_vzoru(&volby.vzor) {
        return Err(e);
    }
    let token = CancellationToken::new();
    {
        let mut s = v.cd.lock().unwrap();
        if s.cita() {
            return Err("Z CD sa už číta.".into());
        }
        s.zrusenie = Some(token.clone());
        s.citanie = Some(Citanie {
            id: super::fronta::nove_id(),
            stav: "cita".into(),
            mechanika: nazov_mechaniky(&cesta),
            album: skladby
                .first()
                .map(|s| s.znacky.album.clone())
                .unwrap_or_default(),
            presne,
            skladby: skladby
                .iter()
                .map(|s| StavSkladby {
                    cislo: s.cislo,
                    nazov: s.znacky.nazov.clone(),
                    stav: "caka".into(),
                    podiel: 0.0,
                    vysledok: VysledokSkladby::default(),
                    uloha: None,
                })
                .collect(),
            podiel: 0.0,
            rychlost: None,
            text: "Otváram mechaniku…".into(),
        });
    }
    let v2 = v.clone();
    v.rt_spawn(async move {
        let docasny = v2
            .priecinok_konverzie()
            .join(format!(".kometa-cd-{}", super::fronta::nove_id()));
        let vysledok = pracuj(
            &v2, &cesta, skladby, obal, volby, presne, vysunut, &docasny, &token,
        )
        .await;
        let _ = tokio::fs::remove_dir_all(&docasny).await;
        let zrusene = token.is_cancelled();
        uprav(&v2, |c| match vysledok {
            Ok(text) => {
                c.stav = "hotovo".into();
                c.text = text;
                c.rychlost = None;
            }
            Err(_) if zrusene => {
                c.stav = "zrusene".into();
                c.text = ZRUSENE.into();
                c.rychlost = None;
                // nedočítané skladby nie sú chybné – čítanie zastavil človek
                for s in c.skladby.iter_mut() {
                    if matches!(s.stav.as_str(), "caka" | "cita" | "overuje" | "chyba") {
                        s.stav = "zrusene".into();
                    }
                }
            }
            Err(e) => {
                c.stav = "chyba".into();
                c.text = e;
                c.rychlost = None;
            }
        });
        if let Some(c) = v2.cd.lock().unwrap().citanie.as_ref() {
            v2.zapis(format!("CD {}: {}", c.mechanika, c.text));
        }
        v2.cd.lock().unwrap().zrusenie = None;
    });
    Ok(())
}

pub fn zrus(v: &Vnutro) {
    let (t, ulohy) = {
        let s = v.cd.lock().unwrap();
        (
            s.zrusenie.clone(),
            s.citanie
                .as_ref()
                .map(|c| {
                    c.skladby
                        .iter()
                        .filter_map(|s| s.uloha.clone())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default(),
        )
    };
    if let Some(t) = t {
        t.cancel();
    }
    zvuk::zrus(v, &ulohy);
}

pub fn vycisti(v: &Vnutro) {
    let mut s = v.cd.lock().unwrap();
    if !s.cita() {
        s.citanie = None;
    }
}

#[allow(clippy::too_many_arguments)]
async fn pracuj(
    v: &Arc<Vnutro>,
    cesta: &str,
    skladby: Vec<SkladbaZOkna>,
    obal: ObalCd,
    volby: VolbyZvuku,
    presne: bool,
    vysunut: bool,
    docasny: &Path,
    token: &CancellationToken,
) -> Result<String, String> {
    if v.nastroje.ffmpeg().is_none() {
        return Err("Na uloženie skladieb treba FFmpeg – doinštaluj ho tlačidlom v karte.".into());
    }
    tokio::fs::create_dir_all(docasny)
        .await
        .map_err(|e| format!("Dočasný priečinok sa nedá vytvoriť: {e}"))?;
    // obal sa stiahne, kým sa číta
    let obal_ulohy = {
        let v = v.clone();
        let docasny = docasny.to_path_buf();
        tokio::spawn(async move {
            match obal {
                ObalCd::Mb(id) => {
                    let o = obal_vydania(&v, &id).await?;
                    let p = docasny.join(if o.mime == "image/png" {
                        "obal.png"
                    } else {
                        "obal.jpg"
                    });
                    tokio::fs::write(&p, &o.data).await.ok()?;
                    Some(VolbaObalu::Subor(p))
                }
                ObalCd::Subor(p) => Some(VolbaObalu::Subor(p)),
                ObalCd::Ziadny => None,
            }
        })
    };

    // čítanie (blokuje – vo vlastnom vlákne)
    let v2 = v.clone();
    let cesta2 = cesta.to_string();
    let cisla: Vec<u8> = skladby.iter().map(|s| s.cislo).collect();
    let docasny2 = docasny.to_path_buf();
    let t2 = token.clone();
    let subory =
        tokio::task::spawn_blocking(move || precitaj(&v2, &cesta2, &cisla, presne, &docasny2, &t2))
            .await
            .map_err(|_| "Čítanie CD sa neočakávane skončilo.".to_string())??;
    if vysunut {
        let c = cesta.to_string();
        let _ = tokio::task::spawn_blocking(move || vysun(&c)).await;
    }
    let volba_obalu = obal_ulohy
        .await
        .ok()
        .flatten()
        .unwrap_or(VolbaObalu::Odstranit);

    // konverzia
    let mut volby = volby;
    volby.pomenovanie = "vzor".into();
    volby.kam = "priecinok".into();
    volby.do_kosa = false;
    let zoznam: Vec<SuborZOkna> = skladby
        .iter()
        .zip(&subory)
        .map(|(s, p)| SuborZOkna {
            cesta: p.clone(),
            koren: Some(docasny.to_path_buf()),
            znacky: Some(s.znacky.clone()),
            obal: volba_obalu.clone(),
        })
        .collect();
    let ids = zvuk::pridaj(v, zoznam, &volby);
    uprav(v, |c| {
        c.stav = "konvertuje".into();
        c.text = "Ukladám skladby…".into();
        c.rychlost = None;
        for (s, id) in c.skladby.iter_mut().zip(&ids) {
            s.uloha = Some(id.clone());
        }
    });
    loop {
        let stavy: Vec<(String, f64, String)> = {
            let z = v.zvuk.lock().unwrap();
            ids.iter()
                .filter_map(|id| z.ulohy.iter().find(|u| &u.id == id))
                .map(|u| (u.stav.clone(), u.podiel, u.text.clone()))
                .collect()
        };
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
            / ids.len().max(1) as f64;
        uprav(v, |c| {
            c.podiel = podiel;
            c.text = format!("Ukladám skladby… {hotove} z {}", ids.len());
        });
        if hotove == stavy.len() {
            let chyby = stavy.iter().filter(|(s, _, _)| s == "chyba").count();
            let zrusene = stavy.iter().filter(|(s, _, _)| s == "zrusene").count();
            if zrusene > 0 && token.is_cancelled() {
                return Err(ZRUSENE.into());
            }
            if chyby > 0 {
                return Err(format!(
                    "{} z {} skladieb sa nepodarilo uložiť – príčina je pri skladbe.",
                    chyby,
                    ids.len()
                ));
            }
            let (neiste, necit, oprav) = {
                let s = v.cd.lock().unwrap();
                let c = s.citanie.as_ref();
                let sum = |f: fn(&VysledokSkladby) -> u32| {
                    c.map(|c| c.skladby.iter().map(|s| f(&s.vysledok)).sum::<u32>())
                        .unwrap_or(0)
                };
                (
                    sum(|r| r.neiste),
                    sum(|r| r.necitatelne),
                    sum(|r| r.opravene),
                )
            };
            let n = ids.len();
            let mut t = match n {
                1 => "Hotovo – uložená 1 skladba".to_string(),
                2..=4 => format!("Hotovo – uložené {n} skladby"),
                _ => format!("Hotovo – uložených {n} skladieb"),
            };
            if necit > 0 || neiste > 0 {
                t.push_str(
                    ". Niektoré miesta sa nedali prečítať presne – pri skladbe je to označené",
                );
            } else if presne {
                t.push_str(if oprav > 0 {
                    ", overené dvojitým čítaním (chybne prečítané miesta sa opravili)"
                } else {
                    ", overené dvojitým čítaním"
                });
            }
            t.push('.');
            return Ok(t);
        }
        if token.is_cancelled() {
            zvuk::zrus(v, &ids);
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
}

/// Prečíta vybrané skladby do WAV v dočasnom priečinku (blokuje).
fn precitaj(
    v: &Arc<Vnutro>,
    cesta: &str,
    cisla: &[u8],
    presne: bool,
    docasny: &Path,
    token: &CancellationToken,
) -> Result<Vec<PathBuf>, String> {
    let (c, d) = nacitaj_disk(cesta).map_err(|(_, t)| t)?;
    let vybrane: Vec<Skladba> = cisla
        .iter()
        .map(|n| {
            d.zvukove()
                .find(|s| s.cislo == *n)
                .cloned()
                .ok_or_else(|| "V mechanike je iný disk – načítaj ho znova.".to_string())
        })
        .collect::<Result<_, _>>()?;
    // vyrovnávaciu pamäť mechaniky vyprázdni čítanie ďaleko od skladby
    let zvukove: Vec<&Skladba> = d.zvukove().collect();
    let prvy = zvukove.first().map(|s| s.zaciatok).unwrap_or(0);
    let posledny = zvukove
        .last()
        .map(|s| (s.zaciatok + s.sektorov).saturating_sub(USEK))
        .unwrap_or(0);
    let celkom: u64 =
        vybrane.iter().map(|s| s.sektorov as u64).sum::<u64>() * if presne { 2 } else { 1 };
    let mut hotovo = 0u64;
    let zaciatok = Instant::now();
    let zrus = || token.is_cancelled();
    let mut subory = vec![];
    for (i, s) in vybrane.iter().enumerate() {
        let p = docasny.join(format!("Skladba {:02}.wav", s.cislo));
        let preplach_lba = if s.zaciatok - prvy < posledny.saturating_sub(s.zaciatok + s.sektorov) {
            Some(posledny)
        } else {
            Some(prvy)
        };
        uprav(v, |c| {
            c.skladby[i].stav = "cita".into();
            c.text = format!("Čítam skladbu {} z {}", i + 1, vybrane.len());
        });
        let mur = s.sektorov as f64 * if presne { 2.0 } else { 1.0 };
        let mut skladba = 0u64;
        let posledne = AtomicBool::new(false);
        let r = citaj_skladbu(c.as_ref(), s, presne, preplach_lba, &p, &zrus, &mut |n| {
            hotovo += n as u64;
            skladba += n as u64;
            let rychlost =
                hotovo as f64 / ZA_SEKUNDU as f64 / zaciatok.elapsed().as_secs_f64().max(0.001);
            let overuje = presne && skladba > s.sektorov as u64;
            if overuje && !posledne.swap(true, Ordering::Relaxed) {
                uprav(v, |c| c.skladby[i].stav = "overuje".into());
            }
            uprav(v, |c| {
                c.skladby[i].podiel = skladba as f64 / mur;
                c.podiel = hotovo as f64 / celkom.max(1) as f64;
                c.rychlost = Some(rychlost);
            });
        });
        match r {
            Ok(vysledok) => {
                uprav(v, |c| {
                    c.skladby[i].stav = "precitana".into();
                    c.skladby[i].podiel = 1.0;
                    c.skladby[i].vysledok = vysledok;
                });
                subory.push(p);
            }
            Err(e) => {
                let stav = if token.is_cancelled() {
                    "zrusene"
                } else {
                    "chyba"
                };
                uprav(v, |c| c.skladby[i].stav = stav.into());
                return Err(e);
            }
        }
    }
    Ok(subory)
}

#[cfg(test)]
mod skusky {
    use super::*;

    fn falosna(f: impl FnOnce(&mut FalosnaMechanika)) -> Falosna {
        let mut m = FalosnaMechanika {
            stav: "hudobne".into(),
            skladby: vec![3.0, 2.0, 4.0],
            ..Default::default()
        };
        f(&mut m);
        Falosna::new(m)
    }

    fn precitaj_do(
        c: &Falosna,
        cislo: u8,
        presne: bool,
        meno: &str,
    ) -> (Result<VysledokSkladby, String>, PathBuf, u64) {
        let d = c.disk().unwrap();
        let s = d.skladby.iter().find(|s| s.cislo == cislo).unwrap().clone();
        let p = std::env::temp_dir().join(format!("kometa-cd-{}-{meno}.wav", std::process::id()));
        let mut spolu = 0u64;
        let r = citaj_skladbu(c, &s, presne, Some(0), &p, &|| false, &mut |n| {
            spolu += n as u64
        });
        (r, p, spolu)
    }

    fn cisty_zvuk(c: &Falosna, cislo: u8) -> Vec<u8> {
        let d = c.disk().unwrap();
        let s = d.skladby.iter().find(|s| s.cislo == cislo).unwrap();
        let mut out = hlavicka_wav(s.sektorov * SEKTOR as u32);
        for l in s.zaciatok..s.zaciatok + s.sektorov {
            out.extend(c.sektor(l));
        }
        out
    }

    #[test]
    fn obsah_disku_a_musicbrainz() {
        let d = Disk::z_casti(
            &[
                (1, 0, true),
                (2, 13_959, true),
                (3, 33_436, true),
                (4, 114_424 + MEDZERA_CD_EXTRA, false),
            ],
            150_000,
        );
        assert!(d.over().is_ok());
        assert_eq!(d.zvukove().count(), 3);
        // posledná zvuková skladba CD-Extra končí pred medzerou k dátam
        assert_eq!(d.skladby[2].sektorov, 114_424 - 33_436);
        let t = d.toc_mb();
        assert_eq!((t.prva, t.posledna, t.koniec), (1, 3, 114_424 + 150));
        assert_eq!(t.zaciatky, vec![150, 14_109, 33_586]);
    }

    #[test]
    fn disc_id_zo_skutocneho_toc() {
        // TOC tak, ako ho mechanika vráti príkazom READ TOC (LBA bez 150 sektorov úvodu) –
        // rovnako vo Windows, v Linuxe aj v macOS
        let toc = |zac: &[u32]| -> Vec<(u8, u32, bool)> {
            zac.iter()
                .enumerate()
                .map(|(i, &z)| (i as u8 + 1, z - 150, true))
                .collect()
        };
        // bežné CD z dokumentácie MusicBrainz (lead-out LBA 95 312)
        let d = Disk::z_casti(&toc(&[150, 15_363, 32_314, 46_592, 63_414, 80_489]), 95_312);
        assert_eq!(d.toc_mb().disc_id(), "49HHV7Eb8UKF3aQiNmu1GR8vKTY-");
        // Enhanced CD (CD-Extra): 13 zvukových skladieb a dátová stopa 14 v druhej relácii;
        // lead-out pre MusicBrainz = začiatok dátovej stopy − 11 400 (nezávislý vektor z cdtoc)
        let mut casti = toc(&[
            150, 15_197, 30_947, 46_145, 60_547, 79_092, 94_757, 108_545, 125_532, 146_267,
            163_055, 177_547, 194_932,
        ]);
        casti.push((14, 220_502 - 150, false));
        let d = Disk::z_casti(&casti, 333_000 - 150);
        assert!(d.over().is_ok());
        let t = d.toc_mb();
        assert_eq!((t.prva, t.posledna, t.koniec), (1, 13, 220_502 - 11_400));
        assert_eq!(t.disc_id(), "ucgpiD84p.2iBxO4j3hdjSjhtnw-");
    }

    #[test]
    fn nie_hudobne_a_chranene_disky() {
        let data = falosna(|m| m.stav = "data".into());
        assert_eq!(data.disk().unwrap().over().unwrap_err(), NIE_HUDOBNE);
        let ch = falosna(|m| m.stav = "chranene".into());
        assert_eq!(ch.disk().unwrap().over().unwrap_err(), CHRANENE);
        let prazdna = falosna(|m| m.stav = "prazdna".into());
        assert_eq!(prazdna.disk().unwrap_err(), PRAZDNA);
        // skladba kratšia ako sekunda
        let d = Disk::z_casti(&[(1, 0, true), (2, 10, true)], 20_000);
        assert_eq!(d.over().unwrap_err(), CHRANENE);
    }

    #[test]
    fn spravy_o_pristupe_k_mechanike() {
        let e = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        let (stav, t) = popis_io(&e, "/dev/sr0");
        assert_eq!(stav, "chyba");
        if cfg!(target_os = "linux") {
            assert!(t.contains("skupiny cdrom"), "{t}");
        } else if cfg!(target_os = "macos") {
            assert!(t.contains("diskutil unmountDisk"), "{t}");
        } else {
            assert!(t.contains("Windows nedovolil"), "{t}");
        }
        assert_eq!(popis_scsi(Some(2), Some(0x3A)).0, "prazdna");
        assert_eq!(
            popis_scsi(Some(5), Some(0x6F)),
            ("chranene", CHRANENE.to_string())
        );
        assert_eq!(nazov_mechaniky(r"\\.\D:"), "D:");
    }

    #[test]
    fn rychle_citanie() {
        let c = falosna(|_| {});
        let (r, p, spolu) = precitaj_do(&c, 2, false, "rychle");
        assert_eq!(r.unwrap(), VysledokSkladby::default());
        assert_eq!(spolu, 150);
        assert_eq!(std::fs::read(&p).unwrap(), cisty_zvuk(&c, 2));
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn presne_citanie_opravi_chybny_usek() {
        // skladba 2 začína na sektore 225; sektor 240 sa prvýkrát prečíta zle
        let c = falosna(|m| {
            m.zle.insert(240, 1);
        });
        let (r, p, spolu) = precitaj_do(&c, 2, true, "presne");
        let r = r.unwrap();
        assert_eq!((r.opravene, r.neiste, r.necitatelne), (1, 0, 0));
        assert_eq!(spolu, 300);
        assert_eq!(std::fs::read(&p).unwrap(), cisty_zvuk(&c, 2));
        let _ = std::fs::remove_file(p);
        // rýchle čítanie by chybu nespoznalo
        let c = falosna(|m| {
            m.zle.insert(240, 1);
        });
        let (r, p, _) = precitaj_do(&c, 2, false, "rychle-zle");
        assert_eq!(r.unwrap(), VysledokSkladby::default());
        assert_ne!(std::fs::read(&p).unwrap(), cisty_zvuk(&c, 2));
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn nestale_miesto_je_neiste() {
        let c = falosna(|m| m.nestale = vec![230]);
        let (r, p, _) = precitaj_do(&c, 2, true, "nestale");
        let r = r.unwrap();
        assert_eq!(r.neiste, USEK);
        assert_eq!(r.opravene, 0);
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn necitatelne_sektory_a_chraneny_disk() {
        // pár nečitateľných sektorov: nahradí ich ticho, skladba sa uloží
        let c = falosna(|m| m.necitatelne = vec![230, 231]);
        let (r, p, _) = precitaj_do(&c, 2, false, "necit");
        assert_eq!(r.unwrap().necitatelne, 2);
        let wav = std::fs::read(&p).unwrap();
        let o = 44 + (230 - 225) * SEKTOR;
        assert!(wav[o..o + 2 * SEKTOR].iter().all(|b| *b == 0));
        let _ = std::fs::remove_file(p);
        // celá skladba nečitateľná – disk je poškodený alebo chránený, čítanie sa zastaví
        let c = falosna(|m| m.necitatelne = (225..375).collect());
        let (r, p, _) = precitaj_do(&c, 2, true, "chranene");
        let e = r.unwrap_err();
        assert!(
            e.contains("Skladba 2 sa nedá prečítať") && e.contains("neobchádza"),
            "{e}"
        );
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn hlavicka_wav_sedi() {
        let h = hlavicka_wav(SEKTOR as u32 * 75);
        assert_eq!(h.len(), 44);
        assert_eq!(&h[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(h[40..44].try_into().unwrap()), 176_400);
    }
}
