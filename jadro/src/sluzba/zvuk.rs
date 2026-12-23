//! Konverzia zvuku: MP3, AAC (M4A), Opus, Ogg Vorbis, WMA, FLAC, ALAC a WAV – jeden súbor aj
//! celé albumy v podpriečinkoch, viac súborov naraz.
//!
//! - **Bez zbytočnej straty:** súbor, ktorý už je v cieľovom formáte a zvuk netreba meniť, sa
//!   neprekóduje – skopíruje sa (alebo prebalí do iného kontajnera) a zmenia sa len značky.
//! - **Značky a obal** sa zachovajú a zapíšu do výsledku ([`super::znacky`]); súbory sa dajú
//!   pomenovať a roztriediť podľa značiek ([`super::nazvy`]).
//! - **Hlasitosť:** ReplayGain 2.0 (len značky, zvuk sa nemení) alebo skutočná úprava podľa
//!   EBU R128 ([`super::hlasitost`]). Album sa meria presne – brána normy nad všetkými 400 ms
//!   úsekmi celého albumu, nie priemer skladieb. Meria sa v spoločnej fáze pred prevodom.
//! - Hotový súbor sa skontroluje (dĺžka, dekódovanie celého zvuku, značky, pri úprave hlasitosť);
//!   až potom môže originál ísť do Koša.

use super::hlasitost::{self, lufs, Meranie, Uprava};
use super::konverzia::{self, Kodery, Rozbor, Stopa};
use super::nazvy;
use super::znacky::{self, HlasitostZnacky, Obal, ZapisHlasitosti, ZapisObalu, Znacky};
use super::Vnutro;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime};
use tokio_util::sync::CancellationToken;

/// Prípony zvukových súborov, ktoré karta načíta.
pub const PRIPONY: [&str; 17] = [
    "mp3", "mp2", "m4a", "m4b", "aac", "flac", "ogg", "oga", "opus", "wav", "wma", "aif", "aiff",
    "ape", "wv", "mka", "ac3",
];

pub fn je_zvuk(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| PRIPONY.contains(&e.to_ascii_lowercase().as_str()))
        && !p
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with('.'))
}

// ---------------------------------------------------------------------------------------------
// Formáty a kvalita
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    #[default]
    Mp3,
    Aac,
    Opus,
    Vorbis,
    Wma,
    Flac,
    Alac,
    Wav,
}

impl Format {
    pub const VSETKY: [Format; 8] = [
        Format::Mp3,
        Format::Aac,
        Format::Opus,
        Format::Vorbis,
        Format::Wma,
        Format::Flac,
        Format::Alac,
        Format::Wav,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Format::Mp3 => "mp3",
            Format::Aac => "aac",
            Format::Opus => "opus",
            Format::Vorbis => "vorbis",
            Format::Wma => "wma",
            Format::Flac => "flac",
            Format::Alac => "alac",
            Format::Wav => "wav",
        }
    }

    pub fn meno(self) -> &'static str {
        match self {
            Format::Mp3 => "MP3",
            Format::Aac => "AAC",
            Format::Opus => "Opus",
            Format::Vorbis => "Ogg Vorbis",
            Format::Wma => "WMA",
            Format::Flac => "FLAC",
            Format::Alac => "ALAC",
            Format::Wav => "WAV",
        }
    }

    pub fn pripona(self) -> &'static str {
        match self {
            Format::Mp3 => "mp3",
            Format::Aac | Format::Alac => "m4a",
            Format::Opus => "opus",
            Format::Vorbis => "ogg",
            Format::Wma => "wma",
            Format::Flac => "flac",
            Format::Wav => "wav",
        }
    }

    /// Formát FFmpeg (`-f`).
    fn muxer(self) -> &'static str {
        match self {
            Format::Mp3 => "mp3",
            Format::Aac | Format::Alac => "mp4",
            Format::Opus => "opus",
            Format::Vorbis => "ogg",
            Format::Wma => "asf",
            Format::Flac => "flac",
            Format::Wav => "wav",
        }
    }

    /// Kontajner výsledku (súbor sa dá skopírovať, keď je zdroj v rovnakom).
    fn kontajner(self) -> &'static str {
        match self {
            Format::Mp3 => "mp3",
            Format::Aac | Format::Alac => "mp4",
            Format::Opus | Format::Vorbis => "ogg",
            Format::Wma => "asf",
            Format::Flac => "flac",
            Format::Wav => "wav",
        }
    }

    pub fn bezstratovy(self) -> bool {
        matches!(self, Format::Flac | Format::Alac | Format::Wav)
    }

    /// Kodér FFmpeg pri bitovej hĺbke `hlbka` (bezstratové).
    pub fn koder(self, hlbka: u32) -> &'static str {
        match self {
            Format::Mp3 => "libmp3lame",
            Format::Aac => "aac",
            Format::Opus => "libopus",
            Format::Vorbis => "libvorbis",
            Format::Wma => "wmav2",
            Format::Flac => "flac",
            Format::Alac => "alac",
            Format::Wav if hlbka >= 24 => "pcm_s24le",
            Format::Wav => "pcm_s16le",
        }
    }

    /// Kodek výsledku tak, ako ho ukáže ffprobe.
    pub fn kodek(self, hlbka: u32) -> &'static str {
        match self {
            Format::Mp3 => "mp3",
            Format::Aac => "aac",
            Format::Opus => "opus",
            Format::Vorbis => "vorbis",
            Format::Wma => "wmav2",
            f => f.koder(hlbka),
        }
    }

    fn najviac_kanalov(self) -> u32 {
        match self {
            Format::Mp3 | Format::Wma => 2,
            _ => 8,
        }
    }

    /// Má FFmpeg kodér pre tento formát? AAC, FLAC, ALAC, WMA a WAV má každé zostavenie.
    pub fn ma_koder(self, k: &Kodery) -> bool {
        match self {
            Format::Mp3 => k.mp3,
            Format::Opus => k.opus,
            Format::Vorbis => k.vorbis,
            _ => true,
        }
    }
}

/// Kontajner podľa prípony zdroja.
fn kontajner_pripony(p: &str) -> &'static str {
    match p {
        "mp3" => "mp3",
        "m4a" | "m4b" | "mp4" => "mp4",
        "ogg" | "oga" | "opus" => "ogg",
        "wma" => "asf",
        "flac" => "flac",
        "wav" => "wav",
        _ => "",
    }
}

/// Bezstratové kodeky zdroja.
fn bezstratovy_kodek(k: &str) -> bool {
    matches!(
        k,
        "flac" | "alac" | "wavpack" | "ape" | "tta" | "mlp" | "truehd"
    ) || k.starts_with("pcm_")
}

/// Voľby konverzie zvuku z okna.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VolbyZvuku {
    pub format: Format,
    /// MP3: „v0“ – „v9“ (LAME VBR) alebo „c128“ – „c320“ (CBR)
    pub mp3: String,
    /// AAC (kb/s)
    pub aac: u32,
    /// Opus (kb/s, VBR) pre stereo
    pub opus: u32,
    /// Ogg Vorbis: kvalita 0–10
    pub vorbis: u32,
    /// WMA (kb/s)
    pub wma: u32,
    /// FLAC: úroveň kompresie 0–8
    pub flac: u32,
    /// bezstratové formáty: 0 – ako originál, 16 alebo 24 bitov
    pub hlbka: u32,
    /// vzorkovacia frekvencia (Hz), 0 – ako originál
    pub frekvencia: u32,
    /// kanály: 0 – ako originál, 1 mono, 2 stereo
    pub kanaly: u32,
    /// „struktura“ – mená a priečinky ako zdroj; „vzor“ – podľa značiek
    pub pomenovanie: String,
    pub vzor: String,
    pub bez_diakritiky: bool,
    /// „priecinok“ – do priečinka pre konverzie; „vedla“ – vedľa originálu
    pub kam: String,
    pub do_kosa: bool,
    /// k výsledku uložiť aj obal ako cover.jpg
    pub obal_k_vysledku: bool,
    /// „bez“, „replaygain“ (len značky) alebo „r128“ (úprava zvuku)
    pub hlasitost: String,
    /// cieľ úpravy EBU R128 (LUFS)
    pub ciel: f64,
    /// úprava EBU R128 podľa albumu (rovnaký posun pre celý album), inak každá skladba zvlášť
    pub album: bool,
    /// koľko súborov naraz (0 – podľa počtu jadier, najviac 8)
    pub naraz: u32,
}

impl Default for VolbyZvuku {
    fn default() -> Self {
        VolbyZvuku {
            format: Format::Mp3,
            mp3: "v2".into(),
            aac: 256,
            opus: 128,
            vorbis: 6,
            wma: 192,
            flac: 5,
            hlbka: 0,
            frekvencia: 0,
            kanaly: 0,
            pomenovanie: "struktura".into(),
            vzor: nazvy::VZOR_PREDVOLENY.into(),
            bez_diakritiky: false,
            kam: "priecinok".into(),
            do_kosa: false,
            obal_k_vysledku: false,
            hlasitost: "bez".into(),
            ciel: -16.0,
            album: false,
            naraz: 0,
        }
    }
}

/// Najviac súborov naraz.
pub const NAJVIAC_NARAZ: usize = 8;

/// Súbežných prevodov podľa počtu jadier (najviac 8).
pub fn naraz_podla_jadier() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(1, NAJVIAC_NARAZ)
}

impl VolbyZvuku {
    pub fn naraz(&self) -> usize {
        match self.naraz {
            0 => naraz_podla_jadier(),
            n => (n as usize).clamp(1, NAJVIAC_NARAZ),
        }
    }

    pub fn replaygain(&self) -> bool {
        self.hlasitost == "replaygain"
    }

    /// Cieľ úpravy EBU R128, ak sa zvuk upravuje.
    pub fn r128(&self) -> Option<f64> {
        (self.hlasitost == "r128").then(|| {
            if self.ciel.is_finite() {
                self.ciel.clamp(hlasitost::CIEL_OD, hlasitost::CIEL_DO)
            } else {
                -16.0
            }
        })
    }

    pub fn meria(&self) -> bool {
        self.replaygain() || self.r128().is_some()
    }

    pub fn do_priecinka(&self) -> bool {
        self.kam != "vedla"
    }

    pub fn podla_vzoru(&self) -> bool {
        self.pomenovanie == "vzor"
    }

    /// MP3: VBR V0–V9 alebo CBR (kb/s).
    fn mp3_rezim(&self) -> Result<u32, u32> {
        let m = self.mp3.trim().to_ascii_lowercase();
        if let Some(b) = m.strip_prefix('c').and_then(|x| x.parse::<u32>().ok()) {
            let b = [
                32u32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
            ]
            .into_iter()
            .min_by_key(|x| x.abs_diff(b))
            .unwrap();
            return Err(b);
        }
        Ok(m.strip_prefix('v')
            .and_then(|x| x.parse::<u32>().ok())
            .unwrap_or(2)
            .min(9))
    }
}

/// Približná bitová rýchlosť LAME VBR V0–V9 (kb/s).
const MP3_VBR_KBPS: [u32; 10] = [245, 225, 190, 175, 165, 130, 115, 100, 85, 65];
/// Približná bitová rýchlosť Ogg Vorbis q0–q10 (kb/s).
const VORBIS_KBPS: [u32; 11] = [64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 500];

/// Kvalita pre človeka: „MP3 VBR V2 (≈ 190 kb/s)“, „FLAC 24 bit, úroveň 5“.
pub fn popis_kvality(f: Format, v: &VolbyZvuku, hlbka: u32) -> String {
    match f {
        Format::Mp3 => match v.mp3_rezim() {
            Ok(q) => format!("MP3 VBR V{q} (≈ {} kb/s)", MP3_VBR_KBPS[q as usize]),
            Err(b) => format!("MP3 CBR {b} kb/s"),
        },
        Format::Aac => format!("AAC {} kb/s (M4A)", v.aac.clamp(64, 512)),
        Format::Opus => format!("Opus {} kb/s", v.opus.clamp(32, 512)),
        Format::Vorbis => {
            let q = v.vorbis.min(10);
            format!("Ogg Vorbis q{q} (≈ {} kb/s)", VORBIS_KBPS[q as usize])
        }
        Format::Wma => format!("WMA {} kb/s", v.wma.clamp(64, 320)),
        Format::Flac => format!("FLAC {hlbka} bit, úroveň {}", v.flac.min(8)),
        Format::Alac => format!("ALAC {hlbka} bit (M4A)"),
        Format::Wav => format!("WAV {hlbka} bit"),
    }
}

/// Argumenty kodéra FFmpeg pre formát (bez filtrov). `kanaly` – počet kanálov výsledku (Opus
/// dostane pri viacerých kanáloch úmerne vyššiu rýchlosť).
pub fn argumenty_kodera(f: Format, v: &VolbyZvuku, hlbka: u32, kanaly: u32) -> Vec<String> {
    let s = |x: &str| x.to_string();
    let mut a = vec![s("-c:a"), s(f.koder(hlbka))];
    let mut daj = |k: &str, x: String| {
        a.push(k.to_string());
        a.push(x);
    };
    match f {
        Format::Mp3 => match v.mp3_rezim() {
            Ok(q) => daj("-q:a", q.to_string()),
            Err(b) => daj("-b:a", format!("{b}k")),
        },
        Format::Aac => daj("-b:a", format!("{}k", v.aac.clamp(64, 512))),
        Format::Opus => {
            let k = v.opus.clamp(32, 512) * kanaly.max(2) / 2;
            daj("-b:a", format!("{}k", k.min(1024)));
            daj("-vbr", s("on"));
        }
        Format::Vorbis => daj("-q:a", v.vorbis.min(10).to_string()),
        Format::Wma => daj("-b:a", format!("{}k", v.wma.clamp(64, 320))),
        Format::Flac => {
            daj("-compression_level", v.flac.min(8).to_string());
            if hlbka >= 24 {
                daj("-sample_fmt", s("s32"));
                daj("-bits_per_raw_sample", s("24"));
            } else {
                daj("-sample_fmt", s("s16"));
            }
        }
        Format::Alac => daj("-sample_fmt", s(if hlbka >= 24 { "s32p" } else { "s16p" })),
        Format::Wav => {}
    }
    a
}

/// Bitová hĺbka zdroja: bezstratový zvuk podľa súboru, stratový `None`.
fn bity_zdroja(s: &Stopa) -> Option<u32> {
    if !bezstratovy_kodek(&s.kodek) {
        return None;
    }
    if s.bity > 0 {
        return Some(s.bity);
    }
    Some(match s.vzorky.trim_end_matches('p') {
        "u8" => 8,
        "s16" => 16,
        "s32" if s.kodek == "pcm_s24le" || s.kodek == "pcm_s24be" => 24,
        _ => 32,
    })
}

/// Bitová hĺbka bezstratového výsledku: 16 alebo 24 (32-bitový a float zdroj → 24, stratový → 16).
fn cielova_hlbka(volba: u32, zdroj: Option<u32>) -> u32 {
    match volba {
        16 => 16,
        24 => 24,
        _ => match zdroj {
            Some(b) if b > 16 => 24,
            _ => 16,
        },
    }
}

/// Frekvencie, ktoré stratové formáty udržia (MP3, AAC, Vorbis a WMA do 48 kHz; Opus vždy 48 kHz).
const FREKVENCIE_STRATOVE: [u32; 9] =
    [8000, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000];

/// Vzorkovacia frekvencia výsledku, ak sa mení (`None` = ostane).
fn cielova_frekvencia(f: Format, volba: u32, zdroj: u32) -> Option<u32> {
    let ziadana = if volba > 0 { volba } else { zdroj };
    let novu = match f {
        Format::Opus => 48_000,
        _ if f.bezstratovy() => ziadana.clamp(8_000, 384_000),
        _ if FREKVENCIE_STRATOVE.contains(&ziadana) => ziadana,
        // 88,2 a 176,4 kHz → 44,1 kHz; 96 a 192 kHz → 48 kHz
        _ if ziadana > 48_000 && ziadana % 44_100 == 0 => 44_100,
        _ if ziadana > 48_000 => 48_000,
        _ => FREKVENCIE_STRATOVE
            .into_iter()
            .min_by_key(|x| x.abs_diff(ziadana))
            .unwrap(),
    };
    ((novu != zdroj && zdroj > 0) || (zdroj == 0 && volba > 0)).then_some(novu)
}

/// „44,1 kHz“, „48 kHz“.
pub fn khz(f: u32) -> String {
    let k = f as f64 / 1000.0;
    if (k - k.round()).abs() < 1e-9 {
        format!("{} kHz", k.round() as u32)
    } else {
        format!("{k}").replace('.', ",") + " kHz"
    }
}

fn kanaly_text(n: u32) -> String {
    match n {
        1 => "mono".into(),
        2 => "stereo".into(),
        6 => "5.1".into(),
        8 => "7.1".into(),
        n => format!("{n} kanálov"),
    }
}

/// Formát zdroja pre človeka: „FLAC 44,1 kHz 16 bit“, „MP3 320 kb/s 44,1 kHz“.
pub fn popis_formatu(s: &Stopa, r: &Rozbor, pripona: &str) -> String {
    let mut t = match s.kodek.as_str() {
        k if k.starts_with("pcm_") => match pripona {
            "aif" | "aiff" | "aifc" => "AIFF".to_string(),
            _ => "WAV".to_string(),
        },
        "wavpack" => "WavPack".into(),
        "ape" => "Monkey's Audio".into(),
        "wmav2" | "wmav1" => "WMA".into(),
        "wmapro" => "WMA Pro".into(),
        "wmalossless" => "WMA Lossless".into(),
        k => konverzia::meno_kodeku(k),
    };
    match bity_zdroja(s) {
        Some(_) => {}
        None => {
            let kbps = if s.kbps > 0 { s.kbps } else { r.kbps };
            if kbps > 0 {
                t.push_str(&format!(" {kbps} kb/s"));
            }
        }
    }
    if s.frekvencia > 0 {
        t.push(' ');
        t.push_str(&khz(s.frekvencia));
    }
    if let Some(b) = bity_zdroja(s) {
        if s.vzorky.starts_with("flt") || s.vzorky.starts_with("dbl") {
            t.push_str(&format!(" {b} bit float"));
        } else {
            t.push_str(&format!(" {b} bit"));
        }
    }
    if s.kanaly > 0 && s.kanaly != 2 {
        t.push(' ');
        t.push_str(&kanaly_text(s.kanaly));
    }
    t
}

// ---------------------------------------------------------------------------------------------
// Plán súboru
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Postup {
    /// súbor sa skopíruje bez zmeny zvuku, zmenia sa len značky
    Kopia,
    /// zvuk sa bez prekódovania prebalí do iného kontajnera
    Premux,
    /// zvuk sa prekóduje
    Prekodovat,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlanZvuku {
    pub format: Format,
    pub postup: Postup,
    /// zvuková stopa zdroja
    pub stopa: Stopa,
    /// nová vzorkovacia frekvencia
    pub frekvencia: Option<u32>,
    /// nový počet kanálov
    pub kanaly: Option<u32>,
    /// bitová hĺbka bezstratového výsledku (stratové 0)
    pub hlbka: u32,
    /// pri znížení na 16 bitov (alebo po úprave zvuku) sa pridá dithering
    pub dither: bool,
    zdroj_bity: Option<u32>,
}

/// Slušná správa o chýbajúcom kodéri s ponukou iného formátu.
pub fn chyba_kodera(f: Format) -> String {
    let (koder, nahrada) = match f {
        Format::Mp3 => ("MP3 (LAME)", "AAC"),
        Format::Opus => ("Opus (libopus)", "AAC alebo Ogg Vorbis"),
        _ => ("Ogg Vorbis (libvorbis)", "Opus alebo AAC"),
    };
    format!(
        "Tento FFmpeg nemá kodér {koder} – zvoľ iný formát, napríklad {nahrada}, alebo doinštaluj FFmpeg v Nastaveniach."
    )
}

/// Plán konverzie súboru do formátu z volieb (bez úpravy hlasitosti – tú pridá
/// [`PlanZvuku::s_upravou`]).
pub fn naplanuj(
    r: &Rozbor,
    pripona_zdroja: &str,
    v: &VolbyZvuku,
    kodery: &Kodery,
) -> Result<PlanZvuku, String> {
    let s = r
        .stopy
        .iter()
        .find(|s| s.druh == "zvuk")
        .ok_or("V súbore nie je zvuk.")?
        .clone();
    let f = v.format;
    let ch = s.kanaly.max(1);
    let kanaly = match v.kanaly {
        1 | 2 if v.kanaly != ch => Some(v.kanaly),
        _ if ch > f.najviac_kanalov() => Some(2),
        _ => None,
    };
    let frekvencia = cielova_frekvencia(f, v.frekvencia, s.frekvencia);
    let zdroj_bity = bity_zdroja(&s);
    let hlbka = if f.bezstratovy() {
        cielova_hlbka(v.hlbka, zdroj_bity)
    } else {
        0
    };
    let rovnaky_kodek = match f {
        Format::Flac | Format::Alac => s.kodek == f.kodek(hlbka) && zdroj_bity == Some(hlbka),
        Format::Wav => s.kodek == f.kodek(hlbka),
        _ => s.kodek == f.kodek(hlbka),
    };
    let zmena = kanaly.is_some() || frekvencia.is_some();
    let postup = if rovnaky_kodek && !zmena {
        let jedina = r
            .stopy
            .iter()
            .filter(|x| !(x.druh == "video" && x.obrazok))
            .count()
            == 1;
        // WMA prebalí FFmpeg – značky do neho zapisuje on
        if jedina
            && f != Format::Wma
            && kontajner_pripony(&pripona_zdroja.to_ascii_lowercase()) == f.kontajner()
        {
            Postup::Kopia
        } else {
            Postup::Premux
        }
    } else {
        Postup::Prekodovat
    };
    if postup == Postup::Prekodovat && !f.ma_koder(kodery) {
        return Err(chyba_kodera(f));
    }
    let mut p = PlanZvuku {
        format: f,
        postup,
        stopa: s,
        frekvencia,
        kanaly,
        hlbka,
        dither: false,
        zdroj_bity,
    };
    p.dither = p.treba_dither(false);
    Ok(p)
}

impl PlanZvuku {
    fn treba_dither(&self, uprava: bool) -> bool {
        self.hlbka == 16
            && self.postup == Postup::Prekodovat
            && (self.zdroj_bity != Some(16)
                || uprava
                || self.frekvencia.is_some()
                || self.kanaly.is_some())
    }

    /// Plán s úpravou hlasitosti – zvuk sa vždy prekóduje.
    pub fn s_upravou(mut self, kodery: &Kodery) -> Result<Self, String> {
        if !self.format.ma_koder(kodery) {
            return Err(chyba_kodera(self.format));
        }
        self.postup = Postup::Prekodovat;
        self.dither = self.treba_dither(true);
        Ok(self)
    }

    /// Kanály výsledku.
    pub fn kanaly_vysledku(&self) -> u32 {
        self.kanaly.unwrap_or(self.stopa.kanaly.max(1))
    }

    /// Reťazec pred úpravou hlasitosti (zmiešanie kanálov) – meria sa s ním, aby zisk sedel na
    /// výsledok. Prázdny, keď sa kanály nemenia.
    pub fn pred_upravou(&self) -> String {
        match self.kanaly {
            Some(1) => "aformat=channel_layouts=mono".into(),
            Some(2) => "aformat=channel_layouts=stereo".into(),
            _ => String::new(),
        }
    }

    /// Reťazec filtrov zvuku: zmiešanie kanálov → úprava hlasitosti → nová frekvencia →
    /// dithering na 16 bitov.
    pub fn filtre(&self, uprava: Option<&str>) -> Option<String> {
        let mut f: Vec<String> = vec![];
        let pred = self.pred_upravou();
        if !pred.is_empty() {
            f.push(pred);
        }
        if let Some(u) = uprava.filter(|u| !u.is_empty()) {
            f.push(u.to_string());
        }
        let mut resample: Vec<String> = vec![];
        if let Some(hz) = self.frekvencia {
            resample.push(hz.to_string());
        }
        if self.dither {
            resample.push("osf=s16".into());
            resample.push("dither_method=triangular_hp".into());
        }
        if !resample.is_empty() {
            f.push(format!("aresample={}", resample.join(":")));
        }
        (!f.is_empty()).then(|| f.join(","))
    }

    /// Argumenty FFmpeg (bez cesty k programu) pre prebalenie alebo prekódovanie. `metadata` –
    /// značky navyše (WMA).
    pub fn argumenty(
        &self,
        zdroj: &Path,
        ciel: &Path,
        v: &VolbyZvuku,
        uprava: Option<&str>,
        metadata: &[(String, String)],
    ) -> Vec<OsString> {
        let mut a: Vec<OsString> = ["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-i"]
            .iter()
            .map(OsString::from)
            .collect();
        a.push(zdroj.as_os_str().to_owned());
        let mut z: Vec<String> = vec![
            "-map".into(),
            format!("0:{}", self.stopa.index),
            "-map_metadata".into(),
            "0".into(),
        ];
        match self.postup {
            Postup::Kopia | Postup::Premux => z.extend(["-c:a".into(), "copy".into()]),
            Postup::Prekodovat => {
                z.extend(argumenty_kodera(
                    self.format,
                    v,
                    self.hlbka,
                    self.kanaly_vysledku(),
                ));
                if let Some(f) = self.filtre(uprava) {
                    z.extend(["-filter:a".into(), f]);
                }
                if let Some(hz) = self.frekvencia {
                    z.extend(["-ar".into(), hz.to_string()]);
                }
                if let Some(k) = self.kanaly {
                    z.extend(["-ac".into(), k.to_string()]);
                }
            }
        }
        for (k, x) in metadata {
            z.extend(["-metadata".into(), format!("{k}={x}")]);
        }
        if self.format.muxer() == "mp4" {
            z.extend(["-movflags".into(), "+faststart".into()]);
        }
        z.extend(
            ["-progress", "pipe:1", "-nostats", "-f", self.format.muxer()]
                .iter()
                .map(|x| x.to_string()),
        );
        a.extend(z.into_iter().map(OsString::from));
        a.push(ciel.as_os_str().to_owned());
        a
    }

    /// Čo sa so súborom stane – pre človeka.
    pub fn popis(&self, v: &VolbyZvuku) -> String {
        match self.postup {
            Postup::Kopia => "skopíruje sa bez prekódovania – zmenia sa len značky".into(),
            Postup::Premux => format!(
                "prebalí sa do {} bez prekódovania",
                self.format.pripona().to_uppercase()
            ),
            Postup::Prekodovat => {
                let mut t = format!("→ {}", popis_kvality(self.format, v, self.hlbka));
                if let Some(hz) = self.frekvencia {
                    t.push_str(&format!(", {}", khz(hz)));
                }
                match self.kanaly {
                    Some(1) => t.push_str(", zmiešané do mono"),
                    Some(2) => t.push_str(", zmiešané do sterea"),
                    _ => {}
                }
                if self.dither && self.zdroj_bity.is_some_and(|b| b > 16) {
                    t.push_str(&format!(
                        ", {} → 16 bit s ditheringom",
                        self.zdroj_bity.unwrap_or(24)
                    ));
                }
                t
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Ciele: štruktúra zdroja alebo vzor
// ---------------------------------------------------------------------------------------------

/// Kam uložiť výsledok súboru. `obsadene` – kľúče mien ([`nazvy::kluc_mena`]), ktoré už majú iné
/// súbory tej istej dávky alebo bežiace úlohy. Vráti cestu a priečinok, od ktorého sa ukáže v okne.
pub fn ciel_suboru(
    zdroj: &Path,
    koren: &Path,
    z: &Znacky,
    v: &VolbyZvuku,
    vystup: &Path,
    obsadene: &HashSet<String>,
) -> (PathBuf, PathBuf) {
    let pripona = v.format.pripona();
    let volny = |c: &Path| !obsadene.contains(&nazvy::kluc_mena(c));
    let zaklad = if v.do_priecinka() {
        vystup.to_path_buf()
    } else {
        koren.parent().unwrap_or(koren).to_path_buf()
    };
    if !v.podla_vzoru() || nazvy::chyba_vzoru(&v.vzor).is_some() {
        let c =
            konverzia::ciel_so_strukturou(zdroj, koren, pripona, v.do_priecinka(), vystup, &|c| {
                !volny(c)
            });
        return (c, zaklad);
    }
    let kmen = zdroj
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "zvuk".into());
    let zaklad = if v.do_priecinka() {
        vystup.to_path_buf()
    } else {
        koren.to_path_buf()
    };
    let rel = nazvy::podla_vzoru(&v.vzor, z, &kmen, v.bez_diakritiky);
    let mut c = zaklad.join(&rel);
    let meno = c
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "zvuk".into());
    c.set_file_name(format!("{meno}.{pripona}"));
    let mut i = 2;
    while c == zdroj || c.exists() || !volny(&c) {
        c.set_file_name(format!("{meno} ({i}).{pripona}"));
        i += 1;
    }
    (c, zaklad)
}

/// Skupina albumu: album s interpretom albumu; bez interpreta albumu album s priečinkom; bez
/// albumu priečinok.
pub fn skupina_albumu(z: &Znacky, zdroj: &Path) -> String {
    let priecinok = zdroj
        .parent()
        .map(|p| p.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let album = z.album.trim().to_lowercase();
    let interpret = z.interpret_albumu.trim().to_lowercase();
    match (album.is_empty(), interpret.is_empty()) {
        (false, false) => format!("a\u{1}{album}\u{1}{interpret}"),
        (false, true) => format!("p\u{1}{album}\u{1}{priecinok}"),
        _ => format!("d\u{1}{priecinok}"),
    }
}

// ---------------------------------------------------------------------------------------------
// Obal a náhľad
// ---------------------------------------------------------------------------------------------

/// Čo urobiť s obalom súboru (z okna).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VolbaObalu {
    /// obal súboru; keď nemá, obal z priečinka (cover.jpg, folder.jpg, front.jpg)
    #[default]
    Zachovat,
    Odstranit,
    /// obrázok zo súboru
    Subor(PathBuf),
}

/// Obal zdroja: vlastný (lofty, inak FFmpeg), alebo obal z priečinka. Vráti aj odkiaľ je.
async fn obal_zdroja(ff: &Path, zdroj: &Path) -> Option<(Obal, &'static str)> {
    let z = zdroj.to_path_buf();
    let vlastny = tokio::task::spawn_blocking(move || znacky::precitaj(&z).map(|p| p.obal))
        .await
        .ok()
        .flatten();
    let vlastny = match vlastny {
        Some(o) => o,
        // formát, ktorý lofty nečíta (WMA, MKA): obal ako pripojený obrázok cez FFmpeg
        None => obal_cez_ffmpeg(ff, zdroj).await,
    };
    if let Some(o) = vlastny {
        return Some((o, "subor"));
    }
    let p = zdroj.parent().and_then(znacky::obal_v_priecinku)?;
    Obal::zo_suboru(&p).map(|o| (o, "priecinok"))
}

async fn obal_cez_ffmpeg(ff: &Path, zdroj: &Path) -> Option<Obal> {
    let mut c = konverzia::ffmpeg_prikaz(ff);
    c.args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(zdroj)
        .args([
            "-map",
            "0:v:0",
            "-c",
            "copy",
            "-frames:v",
            "1",
            "-f",
            "image2pipe",
            "pipe:1",
        ])
        .stderr(std::process::Stdio::null());
    let o = tokio::time::timeout(std::time::Duration::from_secs(30), c.output())
        .await
        .ok()?
        .ok()?;
    Obal::z_dat(o.stdout)
}

/// Zmenší obrázok (FFmpeg) na JPEG najviac `px` × `px` s kvalitou `q` (2 najlepšia – 31).
async fn zmensi_obrazok(ff: &Path, data: &[u8], px: u32, q: u32) -> Option<Vec<u8>> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut c = konverzia::ffmpeg_prikaz(ff);
    c.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "image2pipe",
        "-i",
        "pipe:0",
        "-frames:v",
        "1",
        "-vf",
        &format!("scale='min({px},iw)':'min({px},ih)':force_original_aspect_ratio=decrease"),
        "-pix_fmt",
        "yuvj420p",
        "-c:v",
        "mjpeg",
        "-q:v",
        &q.to_string(),
        "-f",
        "image2pipe",
        "pipe:1",
    ])
    .stdin(std::process::Stdio::piped())
    .stdout(std::process::Stdio::piped())
    .stderr(std::process::Stdio::null());
    let mut d = c.spawn().ok()?;
    let mut vstup = d.stdin.take()?;
    let data = data.to_vec();
    let zapis = tokio::spawn(async move {
        let _ = vstup.write_all(&data).await;
    });
    let mut out = vec![];
    let mut stdout = d.stdout.take()?;
    let citanie = async {
        let _ = stdout.read_to_end(&mut out).await;
        d.wait().await
    };
    let stav = tokio::time::timeout(std::time::Duration::from_secs(30), citanie)
        .await
        .ok()?
        .ok()?;
    let _ = zapis.await;
    (stav.success() && out.starts_with(&[0xFF, 0xD8])).then_some(out)
}

/// Base64 pre adresu `data:` náhľadu.
pub(super) fn base64(d: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(d.len().div_ceil(3) * 4);
    for k in d.chunks(3) {
        let b = [k[0], *k.get(1).unwrap_or(&0), *k.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for i in 0..4 {
            if i <= k.len() {
                s.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

/// Náhľad obalu ako adresa `data:` (JPEG najviac 160 px); bez FFmpeg menší obal priamo.
pub(super) async fn nahlad(ff: Option<&Path>, o: &Obal) -> Option<String> {
    let zmenseny = match ff {
        Some(ff) => zmensi_obrazok(ff, &o.data, 160, 5).await,
        None => None,
    };
    match zmenseny {
        Some(j) => Some(format!("data:image/jpeg;base64,{}", base64(&j))),
        None if o.data.len() <= 400_000 => {
            Some(format!("data:{};base64,{}", o.mime, base64(&o.data)))
        }
        None => None,
    }
}

/// Náhľad obalu súboru pre okno (zapamätá sa, kým sa súbor nezmení).
pub async fn nahlad_suboru(v: &Arc<Vnutro>, subor: &Path) -> Value {
    let o = konverzia::odtlacok(subor);
    if let Some((t, x)) = v.zvuk.lock().unwrap().nahlady.get(subor) {
        if *t == o {
            return x.clone();
        }
    }
    let ff = v.nastroje.ffmpeg();
    let x = match ff.as_deref() {
        Some(ff) => match obal_zdroja(ff, subor).await {
            Some((obal, odkial)) => json!({
                "nahlad": nahlad(Some(ff), &obal).await,
                "zdroj": odkial,
                "velkost": obal.data.len(),
            }),
            None => json!({"nahlad": null, "zdroj": null}),
        },
        None => json!({"nahlad": null, "zdroj": null}),
    };
    let mut z = v.zvuk.lock().unwrap();
    if z.nahlady.len() > 2000 {
        z.nahlady.clear();
    }
    z.nahlady.insert(subor.to_path_buf(), (o, x.clone()));
    x
}

/// Náhľad obrázka, ktorý si človek vybral za obal.
pub async fn nahlad_obrazka(v: &Arc<Vnutro>, p: &Path) -> Result<Value, String> {
    let o = Obal::zo_suboru(p).ok_or("Obal musí byť obrázok JPEG alebo PNG.")?;
    let ff = v.nastroje.ffmpeg();
    Ok(json!({"cesta": p, "nahlad": nahlad(ff.as_deref(), &o).await}))
}

// ---------------------------------------------------------------------------------------------
// Načítanie súborov pre okno
// ---------------------------------------------------------------------------------------------

/// Značky a hlasitosť zdroja: lofty, pre formáty, ktoré nepozná, ffprobe.
async fn znacky_zdroja(subor: &Path, r: &Rozbor) -> (Znacky, HlasitostZnacky, bool) {
    let s = subor.to_path_buf();
    let p = tokio::task::spawn_blocking(move || znacky::precitaj(&s))
        .await
        .ok()
        .flatten();
    match p {
        Some(p) => {
            let obal = p.obal.is_some();
            (p.znacky, p.hlasitost, obal)
        }
        None => (
            Znacky::z_ffprobe(&r.znacky),
            znacky::hlasitost_z_ffprobe(&r.znacky),
            r.stopy.iter().any(|s| s.obrazok),
        ),
    }
}

/// Súbory pre okno: formát, dĺžka, značky, či má obal.
pub async fn nacitaj(v: &Arc<Vnutro>, subory: Vec<(PathBuf, PathBuf)>) -> Value {
    use futures_util::StreamExt;
    let Some(ff) = v.nastroje.ffmpeg() else {
        return json!({"ffmpeg": false, "subory": []});
    };
    let vysledky: Vec<Value> = futures_util::stream::iter(subory)
        .map(|(subor, koren)| {
            let ff = ff.clone();
            let v = v.clone();
            async move {
                let velkost = konverzia::odtlacok(&subor).0;
                let nazov = subor
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let priecinok = subor
                    .parent()
                    .and_then(|p| p.strip_prefix(koren.parent().unwrap_or(&koren)).ok())
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let zaklad = json!({
                    "cesta": subor, "koren": koren, "nazov": nazov, "priecinok": priecinok,
                    "velkost": velkost,
                });
                let r = match konverzia::rozbor(&v, &ff, &subor).await {
                    Ok(r) => r,
                    Err(e) => return pridaj_k(zaklad, json!({"chyba": e})),
                };
                let Some(s) = r.stopy.iter().find(|s| s.druh == "zvuk") else {
                    return pridaj_k(zaklad, json!({"chyba": "V súbore nie je zvuk."}));
                };
                let (z, h, ma_obal) = znacky_zdroja(&subor, &r).await;
                let obal = if ma_obal {
                    Some("subor")
                } else {
                    let p = subor.clone();
                    tokio::task::spawn_blocking(move || {
                        p.parent().and_then(znacky::obal_v_priecinku)
                    })
                    .await
                    .ok()
                    .flatten()
                    .map(|_| "priecinok")
                };
                pridaj_k(
                    zaklad,
                    json!({
                        "trvanie": r.trvanie,
                        "format": popis_formatu(s, &r, &konverzia::pripona(&subor)),
                        "kodek": s.kodek,
                        "znacky": z,
                        "obal": obal,
                        "replaygain": h.je().then_some(h),
                    }),
                )
            }
        })
        .buffered(6)
        .collect()
        .await;
    json!({"ffmpeg": true, "subory": vysledky})
}

fn pridaj_k(mut a: Value, b: Value) -> Value {
    if let (Some(a), Some(b)) = (a.as_object_mut(), b.as_object()) {
        for (k, x) in b {
            a.insert(k.clone(), x.clone());
        }
    }
    a
}

/// Súbor z okna: cesta, koreň (vybraný priečinok), upravené značky a voľba obalu.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct SuborZOkna {
    pub cesta: PathBuf,
    pub koren: Option<PathBuf>,
    pub znacky: Option<Znacky>,
    pub obal: VolbaObalu,
}

impl SuborZOkna {
    fn koren(&self) -> PathBuf {
        self.koren
            .clone()
            .or_else(|| self.cesta.parent().map(Path::to_path_buf))
            .unwrap_or_default()
    }
}

/// Mená, ktoré už majú čakajúce a bežiace úlohy.
fn obsadene_ulohami(v: &Vnutro) -> HashSet<String> {
    v.zvuk
        .lock()
        .unwrap()
        .ulohy
        .iter()
        .filter(|u| matches!(u.stav.as_str(), "caka" | "bezi"))
        .filter_map(|u| u.ciel.as_deref().map(nazvy::kluc_mena))
        .collect()
}

/// Plán pre okno: kam pôjde každý súbor (ukážka mena) a čo sa s ním stane.
pub async fn plan(v: &Arc<Vnutro>, subory: Vec<SuborZOkna>, volby: &VolbyZvuku) -> Value {
    let Some(ff) = v.nastroje.ffmpeg() else {
        return json!({"ffmpeg": false, "subory": []});
    };
    let kodery = konverzia::kodery(v, &ff).await;
    let vystup = v.priecinok_konverzie();
    let mut obsadene = obsadene_ulohami(v);
    let mut out = vec![];
    for s in subory {
        let koren = s.koren();
        let r = match konverzia::rozbor(v, &ff, &s.cesta).await {
            Ok(r) => r,
            Err(e) => {
                out.push(json!({"cesta": s.cesta, "chyba": e}));
                continue;
            }
        };
        let z = match &s.znacky {
            Some(z) => z.clone(),
            None => znacky_zdroja(&s.cesta, &r).await.0,
        };
        let plan = naplanuj(&r, &konverzia::pripona(&s.cesta), volby, &kodery);
        let (c, zaklad) = ciel_suboru(&s.cesta, &koren, &z, volby, &vystup, &obsadene);
        obsadene.insert(nazvy::kluc_mena(&c));
        let ukazka = c
            .strip_prefix(&zaklad)
            .unwrap_or(&c)
            .to_string_lossy()
            .into_owned();
        match plan {
            Ok(p) => {
                let popis = if volby.r128().is_some() {
                    match p.clone().s_upravou(&kodery) {
                        Ok(pu) => format!("{}, hlasitosť sa upraví", pu.popis(volby)),
                        Err(e) => e,
                    }
                } else {
                    p.popis(volby)
                };
                out.push(json!({
                    "cesta": s.cesta, "ciel": ukazka, "ciel_cesta": c, "postup": p.postup,
                    "popis": popis,
                }))
            }
            Err(e) => out.push(json!({"cesta": s.cesta, "ciel": ukazka, "chyba": e})),
        }
    }
    json!({"ffmpeg": true, "subory": out, "chyba_vzoru": volby.podla_vzoru().then(|| nazvy::chyba_vzoru(&volby.vzor)).flatten()})
}

// ---------------------------------------------------------------------------------------------
// Úlohy
// ---------------------------------------------------------------------------------------------

/// Meranie hlasitosti skladby v spoločnej fáze.
#[derive(Debug, Clone)]
pub struct MeranieSkladby {
    pub m: Meranie,
    /// hlasitosť 400 ms úsekov (pre album)
    pub bloky: Vec<f64>,
}

/// Prehľad hlasitosti hotovej skladby.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct PrehladHlasitosti {
    /// zmeraná hlasitosť zdroja (LUFS)
    pub pred: Option<f64>,
    /// hlasitosť výsledku po úprave (LUFS)
    pub po: Option<f64>,
    /// hlasitosť albumu (LUFS, presná brána nad celým albumom)
    pub album: Option<f64>,
    /// ReplayGain skladby a albumu (dB)
    pub zisk_skladby: Option<f64>,
    pub zisk_albumu: Option<f64>,
    /// skutočná špička (dBTP) – zdroja pri ReplayGain, výsledku pri úprave
    pub spicka: Option<f64>,
    pub obmedzenie: f64,
    pub znizeny: bool,
    /// „sedí“, „ticho“ – zvuk sa neupravoval
    pub bez_zmeny: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UlohaZvuku {
    pub id: String,
    pub zdroj: PathBuf,
    #[serde(skip)]
    pub koren: PathBuf,
    #[serde(skip)]
    pub volby: Arc<VolbyZvuku>,
    #[serde(skip)]
    pub znacky: Znacky,
    #[serde(skip)]
    pub obal: VolbaObalu,
    /// súbory pridané naraz (merajú sa spolu, album sa počíta v rámci dávky)
    #[serde(skip)]
    pub davka: String,
    #[serde(skip)]
    pub skupina: String,
    #[serde(skip)]
    pub meranie: Option<MeranieSkladby>,
    /// hlasitosť albumu (LUFS) a jeho najvyššia špička (dBTP)
    #[serde(skip)]
    pub album: Option<(f64, f64)>,
    /// „caka“, „bezi“, „hotovo“, „chyba“, „zrusene“
    pub stav: String,
    pub podiel: f64,
    pub rychlost: Option<f64>,
    pub text: String,
    pub ciel: Option<PathBuf>,
    pub velkost_pred: u64,
    pub velkost_po: Option<u64>,
    pub trvalo: Option<f64>,
    pub postup: Option<Postup>,
    pub hlasitost: Option<PrehladHlasitosti>,
    /// úloha inej karty (napaľovanie) – v zozname konverzie zvuku sa neukáže
    #[serde(skip)]
    pub skryta: bool,
}

type Odtlacok = (u64, Option<SystemTime>);

#[derive(Default)]
pub struct KonverzieZvuku {
    pub ulohy: Vec<UlohaZvuku>,
    zrusenie: HashMap<String, CancellationToken>,
    pracovnik: bool,
    nahlady: HashMap<PathBuf, (Odtlacok, Value)>,
}

impl KonverzieZvuku {
    pub fn pre_okno(&self) -> Value {
        let ulohy: Vec<Value> = self
            .ulohy
            .iter()
            .filter(|u| !u.skryta)
            .map(|u| {
                json!({
                    "id": u.id, "stav": u.stav, "podiel": u.podiel, "rychlost": u.rychlost,
                    "text": u.text,
                    "nazov": u.zdroj.file_name().map(|n| n.to_string_lossy().into_owned()),
                    "zdroj": u.zdroj, "ciel": u.ciel,
                    "velkost_pred": u.velkost_pred, "velkost_po": u.velkost_po, "trvalo": u.trvalo,
                    "postup": u.postup, "hlasitost": u.hlasitost,
                })
            })
            .collect();
        json!({ "ulohy": ulohy })
    }
}

fn uprav(v: &Vnutro, id: &str, f: impl FnOnce(&mut UlohaZvuku)) {
    if let Some(u) = v.zvuk.lock().unwrap().ulohy.iter_mut().find(|u| u.id == id) {
        f(u);
    }
}

fn najdi(v: &Vnutro, id: &str) -> Option<UlohaZvuku> {
    v.zvuk
        .lock()
        .unwrap()
        .ulohy
        .iter()
        .find(|u| u.id == id)
        .cloned()
}

fn token(v: &Vnutro, id: &str) -> CancellationToken {
    v.zvuk
        .lock()
        .unwrap()
        .zrusenie
        .get(id)
        .cloned()
        .unwrap_or_default()
}

/// Pridá súbory do konverzie a spustí ju. Súbory pridané naraz tvoria dávku – hlasitosť sa im
/// zmeria spolu (album) a ciele dostanú rôzne mená.
pub fn pridaj(v: &Arc<Vnutro>, subory: Vec<SuborZOkna>, volby: &VolbyZvuku) -> Vec<String> {
    let vystup = v.priecinok_konverzie();
    let volby = Arc::new(volby.clone());
    let mut obsadene = obsadene_ulohami(v);
    let davka = super::fronta::nove_id();
    let mut nove = vec![];
    {
        let k = v.zvuk.lock().unwrap();
        for s in subory {
            if k.ulohy
                .iter()
                .any(|u| u.zdroj == s.cesta && matches!(u.stav.as_str(), "caka" | "bezi"))
            {
                continue;
            }
            nove.push(s);
        }
    }
    let mut ulohy = vec![];
    for s in nove {
        let koren = s.koren();
        // značky z okna; keď ich okno neposlalo, zo súboru
        let z = s.znacky.clone().unwrap_or_else(|| {
            znacky::precitaj(&s.cesta)
                .map(|p| p.znacky)
                .unwrap_or_default()
        });
        let (c, _) = ciel_suboru(&s.cesta, &koren, &z, &volby, &vystup, &obsadene);
        obsadene.insert(nazvy::kluc_mena(&c));
        ulohy.push(UlohaZvuku {
            id: super::fronta::nove_id(),
            velkost_pred: konverzia::odtlacok(&s.cesta).0,
            skupina: skupina_albumu(&z, &s.cesta),
            zdroj: s.cesta,
            koren,
            volby: volby.clone(),
            znacky: z,
            obal: s.obal,
            davka: davka.clone(),
            meranie: None,
            album: None,
            stav: "caka".into(),
            podiel: 0.0,
            rychlost: None,
            text: String::new(),
            ciel: Some(c),
            velkost_po: None,
            trvalo: None,
            postup: None,
            hlasitost: None,
            skryta: false,
        });
    }
    zarad(v, ulohy)
}

/// Skryté úlohy pre inú kartu (napaľovanie): presný cieľ každého súboru, všetky v jednej
/// skupine albumu (`album_celok`) a v poradí zdrojov – aj keď sa ten istý súbor opakuje.
pub fn pridaj_skryte(
    v: &Arc<Vnutro>,
    subory: Vec<(SuborZOkna, PathBuf)>,
    volby: &VolbyZvuku,
    album_celok: bool,
) -> Vec<String> {
    let volby = Arc::new(volby.clone());
    let davka = super::fronta::nove_id();
    let ulohy: Vec<UlohaZvuku> = subory
        .into_iter()
        .map(|(s, ciel)| {
            let koren = s.koren();
            let z = s.znacky.clone().unwrap_or_else(|| {
                znacky::precitaj(&s.cesta)
                    .map(|p| p.znacky)
                    .unwrap_or_default()
            });
            UlohaZvuku {
                id: super::fronta::nove_id(),
                velkost_pred: konverzia::odtlacok(&s.cesta).0,
                skupina: if album_celok {
                    davka.clone()
                } else {
                    skupina_albumu(&z, &s.cesta)
                },
                zdroj: s.cesta,
                koren,
                volby: volby.clone(),
                znacky: z,
                obal: VolbaObalu::Odstranit,
                davka: davka.clone(),
                meranie: None,
                album: None,
                stav: "caka".into(),
                podiel: 0.0,
                rychlost: None,
                text: String::new(),
                ciel: Some(ciel),
                velkost_po: None,
                trvalo: None,
                postup: None,
                hlasitost: None,
                skryta: true,
            }
        })
        .collect();
    zarad(v, ulohy)
}

/// Stav skrytých úloh: (stav, podiel, text) v poradí `ids`.
pub fn stav_uloh(v: &Vnutro, ids: &[String]) -> Vec<(String, f64, String)> {
    let z = v.zvuk.lock().unwrap();
    ids.iter()
        .map(|id| {
            z.ulohy
                .iter()
                .find(|u| &u.id == id)
                .map(|u| (u.stav.clone(), u.podiel, u.text.clone()))
                .unwrap_or_else(|| ("chyba".into(), 0.0, "Úloha sa stratila.".into()))
        })
        .collect()
}

/// Odstráni (skončené) skryté úlohy.
pub fn odstran(v: &Vnutro, ids: &[String]) {
    let mut k = v.zvuk.lock().unwrap();
    k.ulohy.retain(|u| !ids.contains(&u.id));
    k.zrusenie.retain(|id, _| !ids.contains(id));
}

fn zarad(v: &Arc<Vnutro>, ulohy: Vec<UlohaZvuku>) -> Vec<String> {
    let ids: Vec<String> = ulohy.iter().map(|u| u.id.clone()).collect();
    let mut k = v.zvuk.lock().unwrap();
    for u in ulohy {
        k.zrusenie.insert(u.id.clone(), CancellationToken::new());
        k.ulohy.push(u);
    }
    if !ids.is_empty() && !k.pracovnik {
        k.pracovnik = true;
        let v2 = v.clone();
        v.rt_spawn(async move { pracuj(v2).await });
    }
    ids
}

/// Zruší úlohy (bežiace aj čakajúce).
pub fn zrus(v: &Vnutro, ids: &[String]) {
    let mut k = v.zvuk.lock().unwrap();
    for id in ids {
        if let Some(t) = k.zrusenie.get(id) {
            t.cancel();
        }
    }
    for u in k.ulohy.iter_mut() {
        if ids.contains(&u.id) && u.stav == "caka" {
            u.stav = "zrusene".into();
            u.text = "Zrušené".into();
        }
    }
}

/// Pri zatváraní Komety: zruší všetky konverzie zvuku (FFmpeg sa ukončí).
pub fn zastav_vsetko(v: &Vnutro) {
    let ids: Vec<String> = v
        .zvuk
        .lock()
        .unwrap()
        .ulohy
        .iter()
        .map(|u| u.id.clone())
        .collect();
    zrus(v, &ids);
}

/// Beží ešte konverzia zvuku?
pub fn pracuje(v: &Vnutro) -> bool {
    v.zvuk.lock().unwrap().pracovnik
}

/// Odstráni skončené úlohy zo zoznamu.
pub fn vycisti(v: &Vnutro) {
    let mut k = v.zvuk.lock().unwrap();
    k.ulohy
        .retain(|u| u.skryta || matches!(u.stav.as_str(), "caka" | "bezi"));
    let zive: HashSet<String> = k.ulohy.iter().map(|u| u.id.clone()).collect();
    k.zrusenie.retain(|id, _| zive.contains(id));
}

async fn pracuj(v: Arc<Vnutro>) {
    loop {
        let davka = {
            let mut k = v.zvuk.lock().unwrap();
            match k.ulohy.iter().find(|u| u.stav == "caka") {
                Some(u) => u.davka.clone(),
                None => {
                    k.pracovnik = false;
                    return;
                }
            }
        };
        spracuj_davku(&v, &davka).await;
    }
}

fn caka(v: &Vnutro, davka: &str) -> Vec<String> {
    v.zvuk
        .lock()
        .unwrap()
        .ulohy
        .iter()
        .filter(|u| u.davka == davka && u.stav == "caka")
        .map(|u| u.id.clone())
        .collect()
}

fn skonci(v: &Vnutro, id: &str, vysledok: Result<Koniec, String>, t: &CancellationToken) {
    let meno = najdi(v, id)
        .and_then(|u| {
            u.zdroj
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
        })
        .unwrap_or_default();
    match vysledok {
        Ok(k) => {
            v.zapis(format!(
                "🎵 Konverzia zvuku: {meno} → {} ({})",
                k.ciel.file_name().unwrap_or_default().to_string_lossy(),
                k.text
            ));
            let po = konverzia::odtlacok(&k.ciel).0;
            uprav(v, id, |x| {
                x.stav = "hotovo".into();
                x.podiel = 1.0;
                x.rychlost = None;
                x.text = k.text;
                x.ciel = Some(k.ciel);
                x.velkost_po = Some(po);
                x.postup = Some(k.postup);
                x.hlasitost = k.hlasitost;
            });
        }
        Err(_) if t.is_cancelled() => uprav(v, id, |x| {
            x.stav = "zrusene".into();
            x.text = "Zrušené".into();
            x.rychlost = None;
        }),
        Err(e) => {
            v.zapis(format!("✖ Konverzia zvuku {meno}: {e}"));
            uprav(v, id, |x| {
                x.stav = "chyba".into();
                x.text = e;
                x.rychlost = None;
            })
        }
    }
}

async fn spracuj_davku(v: &Arc<Vnutro>, davka: &str) {
    use futures_util::StreamExt;
    let ids = caka(v, davka);
    let Some(prva) = ids.first().and_then(|id| najdi(v, id)) else {
        return;
    };
    let volby = prva.volby.clone();
    let Some(ff) = v.nastroje.ffmpeg() else {
        for id in &ids {
            uprav(v, id, |x| {
                x.stav = "chyba".into();
                x.text = "Na konverziu treba FFmpeg – doinštaluj ho v Nastaveniach.".into();
            });
        }
        return;
    };
    let kodery = konverzia::kodery(v, &ff).await;
    let n = volby.naraz();
    // 1. spoločné meranie hlasitosti (ReplayGain, úprava EBU R128)
    if volby.meria() {
        futures_util::stream::iter(ids.clone())
            .for_each_concurrent(n, |id| {
                let (v, ff) = (v.clone(), ff.clone());
                async move {
                    let t = token(&v, &id);
                    let zaciatok = Instant::now();
                    match zmeraj_ulohu(&v, &id, &t, &ff, &kodery).await {
                        Ok(()) => uprav(&v, &id, |x| {
                            x.stav = "caka".into();
                            x.podiel = 0.0;
                            x.rychlost = None;
                            x.text = "Hlasitosť zmeraná – čaká na prevod".into();
                            x.trvalo = Some(zaciatok.elapsed().as_secs_f64());
                        }),
                        Err(e) => skonci(&v, &id, Err(e), &t),
                    }
                }
            })
            .await;
        spocitaj_albumy(v, davka);
    }
    // 2. prevod
    let ids = caka(v, davka);
    futures_util::stream::iter(ids)
        .for_each_concurrent(n, |id| {
            let (v, ff) = (v.clone(), ff.clone());
            async move {
                let t = token(&v, &id);
                if t.is_cancelled() {
                    return skonci(&v, &id, Err("Zrušené".into()), &t);
                }
                let skor = najdi(&v, &id).and_then(|u| u.trvalo).unwrap_or(0.0);
                let zaciatok = Instant::now();
                let r = konvertuj(&v, &id, &t, &ff, &kodery).await;
                uprav(&v, &id, |x| {
                    x.trvalo = Some(skor + zaciatok.elapsed().as_secs_f64())
                });
                skonci(&v, &id, r, &t);
            }
        })
        .await;
}

/// Hlasitosť albumov dávky: presná brána nad úsekmi všetkých zmeraných skladieb skupiny.
fn spocitaj_albumy(v: &Vnutro, davka: &str) {
    let mut k = v.zvuk.lock().unwrap();
    let mut skupiny: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, u) in k.ulohy.iter().enumerate() {
        if u.davka == davka && u.stav == "caka" && u.meranie.is_some() {
            skupiny.entry(u.skupina.clone()).or_default().push(i);
        }
    }
    for clenovia in skupiny.values() {
        let bloky: Vec<&[f64]> = clenovia
            .iter()
            .filter_map(|&i| k.ulohy[i].meranie.as_ref().map(|m| m.bloky.as_slice()))
            .collect();
        let i_albumu = hlasitost::hlasitost_albumu(&bloky);
        let spicka = clenovia
            .iter()
            .filter_map(|&i| k.ulohy[i].meranie.as_ref().map(|m| m.m.tp))
            .filter(|x| x.is_finite())
            .fold(f64::NEG_INFINITY, f64::max);
        if let Some(a) = i_albumu {
            for &i in clenovia {
                k.ulohy[i].album = Some((a, spicka));
            }
        }
    }
}

/// Zmeria zvuk súboru `subor` (stopa `index`, pred meraním reťazec `pred`) – hlasitosť,
/// špičku a s `bloky` aj 400 ms úseky. Priebeh do úlohy `id`.
#[allow(clippy::too_many_arguments)]
async fn zmeraj_subor(
    v: &Arc<Vnutro>,
    id: &str,
    t: &CancellationToken,
    ff: &Path,
    subor: &Path,
    stopy: &[(usize, String)],
    trvanie: Option<f64>,
    text: &str,
    bloky: bool,
) -> Result<(HashMap<usize, Meranie>, HashMap<usize, Vec<f64>>), String> {
    let text = text.to_string();
    uprav(v, id, |x| {
        x.stav = "bezi".into();
        x.text = text;
        x.podiel = 0.0;
        x.rychlost = None;
    });
    let id2 = id.to_string();
    let v2 = v.clone();
    let (ok, vypis) = konverzia::spusti_s_priebehom(
        t,
        ff,
        hlasitost::argumenty_merania_s(subor, stopy, bloky),
        move |p| {
            let (podiel, _) = p.podiel_a_zostava(trvanie);
            uprav(&v2, &id2, |x| {
                x.podiel = podiel.unwrap_or(0.0);
                x.rychlost = p.rychlost;
            })
        },
    )
    .await?;
    if !ok {
        return Err(format!(
            "Meranie hlasitosti zlyhalo: {}",
            konverzia::posledna_chyba(&vypis)
        ));
    }
    let m = hlasitost::rozbor_merania(&vypis);
    if m.len() < stopy.len() {
        return Err("Meranie hlasitosti nevrátilo výsledok.".into());
    }
    let b = if bloky {
        hlasitost::bloky_merania(&vypis)
    } else {
        HashMap::new()
    };
    Ok((m, b))
}

/// Fáza merania: hlasitosť zdroja tak, ako bude znieť výsledok (aj so zmiešaním kanálov).
async fn zmeraj_ulohu(
    v: &Arc<Vnutro>,
    id: &str,
    t: &CancellationToken,
    ff: &Path,
    kodery: &Kodery,
) -> Result<(), String> {
    let u = najdi(v, id).ok_or("Úloha sa stratila.")?;
    if !u.zdroj.is_file() {
        return Err("Súbor už nie je na disku.".into());
    }
    uprav(v, id, |x| {
        x.stav = "bezi".into();
        x.text = "Pripravujem…".into();
    });
    let r = konverzia::rozbor(v, ff, &u.zdroj).await?;
    let p = naplanuj(&r, &konverzia::pripona(&u.zdroj), &u.volby, kodery)?;
    let (m, b) = zmeraj_subor(
        v,
        id,
        t,
        ff,
        &u.zdroj,
        &[(p.stopa.index, p.pred_upravou())],
        r.trvanie,
        "Meriam hlasitosť…",
        true,
    )
    .await?;
    let bloky = b.get(&0).cloned().unwrap_or_default();
    let mut m = m[&0];
    // hlasitosť skladby z tých istých úsekov ako album (súhrn FFmpeg je zaokrúhlený na desatiny)
    if let Some(i) = hlasitost::brana(bloky.iter().copied()) {
        if (i - m.i).abs() < 0.1 {
            m.i = i;
        }
    }
    let meranie = MeranieSkladby { m, bloky };
    uprav(v, id, |x| x.meranie = Some(meranie));
    Ok(())
}

struct Koniec {
    ciel: PathBuf,
    text: String,
    postup: Postup,
    hlasitost: Option<PrehladHlasitosti>,
}

fn dlzka_sedi(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => (a - b).abs() <= (a * 0.01).max(0.5),
        _ => true,
    }
}

/// Obal výsledku podľa voľby: (čo zapísať, obal na cover.jpg).
async fn obal_vysledku(ff: &Path, u: &UlohaZvuku, postup: Postup) -> (ZapisObalu, Option<Obal>) {
    match &u.obal {
        VolbaObalu::Odstranit => (ZapisObalu::Odstranit, None),
        VolbaObalu::Subor(p) => match Obal::zo_suboru(p) {
            Some(o) => (ZapisObalu::Nastavit(o.clone()), Some(o)),
            None => (ZapisObalu::Nechat, None),
        },
        VolbaObalu::Zachovat => match obal_zdroja(ff, &u.zdroj).await {
            // pri kópii ostane obal (aj ďalšie obrázky) tak, ako je
            Some((o, "subor")) if postup == Postup::Kopia => (ZapisObalu::Nechat, Some(o)),
            Some((o, _)) => (ZapisObalu::Nastavit(o.clone()), Some(o)),
            None => (ZapisObalu::Nechat, None),
        },
    }
}

/// Značky hlasitosti, ktoré dostane výsledok.
fn zapis_hlasitosti(
    u: &UlohaZvuku,
    plan: &PlanZvuku,
    upravene: bool,
    zdroj: HlasitostZnacky,
) -> (ZapisHlasitosti, Option<PrehladHlasitosti>) {
    if u.volby.replaygain() {
        let Some(m) = &u.meranie else {
            return (ZapisHlasitosti::Odstranit, None);
        };
        let lin = |tp: f64| {
            if tp.is_finite() {
                10f64.powf(tp / 20.0)
            } else {
                0.0
            }
        };
        let (album, spicka_albumu) = u.album.unwrap_or((m.m.i, m.m.tp));
        let h = HlasitostZnacky {
            skladba: Some(hlasitost::zisk_rg(m.m.i)),
            spicka_skladby: Some(lin(m.m.tp)),
            album: Some(hlasitost::zisk_rg(album)),
            spicka_albumu: Some(lin(spicka_albumu)),
        };
        let p = PrehladHlasitosti {
            pred: Some(m.m.i),
            album: Some(album),
            zisk_skladby: h.skladba,
            zisk_albumu: h.album,
            spicka: Some(m.m.tp).filter(|x| x.is_finite()),
            ..Default::default()
        };
        return (ZapisHlasitosti::Zapisat(h), Some(p));
    }
    if upravene || plan.kanaly.is_some() {
        // zvuk sa zmenil – staré hodnoty ReplayGain by neplatili
        return (ZapisHlasitosti::Odstranit, None);
    }
    if zdroj.je() {
        // pôvodné hodnoty ostanú, v správnom tvare pre nový formát (Opus ↔ ostatné)
        return (ZapisHlasitosti::Zapisat(zdroj), None);
    }
    (ZapisHlasitosti::Odstranit, None)
}

async fn konvertuj(
    v: &Arc<Vnutro>,
    id: &str,
    t: &CancellationToken,
    ff: &Path,
    kodery: &Kodery,
) -> Result<Koniec, String> {
    let u = najdi(v, id).ok_or("Úloha sa stratila.")?;
    if !u.zdroj.is_file() {
        return Err("Súbor už nie je na disku.".into());
    }
    uprav(v, id, |x| {
        x.stav = "bezi".into();
        x.text = "Pripravujem…".into();
        x.podiel = 0.0;
    });
    let r = konverzia::rozbor(v, ff, &u.zdroj).await?;
    let mut plan = naplanuj(&r, &konverzia::pripona(&u.zdroj), &u.volby, kodery)?;
    // úprava hlasitosti EBU R128 (skladba alebo album)
    let mut uprava: Option<Uprava> = None;
    if let Some(ciel_lufs) = u.volby.r128() {
        let m = u.meranie.as_ref().ok_or("Hlasitosť sa nezmerala.")?.m;
        let mut x = Uprava::nova(
            plan.stopa.index,
            "zvuk".into(),
            plan.stopa.frekvencia,
            m,
            plan.format.koder(plan.hlbka),
        );
        let referencia = match (u.volby.album, u.album) {
            (true, Some((a, _))) => a,
            _ => m.i,
        };
        x.urci(ciel_lufs - referencia, &m);
        if !u.volby.album && x.doladit() {
            let pred = plan.pred_upravou();
            let index = plan.stopa.index;
            let mut upravy = [x];
            let zdroj = u.zdroj.clone();
            let trvanie = r.trvanie;
            hlasitost::dolad_upravy(&mut upravy, |vyber, kolo| {
                let (pred, zdroj) = (pred.clone(), zdroj.clone());
                async move {
                    let stopy: Vec<(usize, String)> = vyber
                        .iter()
                        .map(|(i, f)| {
                            let f = if pred.is_empty() {
                                f.clone()
                            } else {
                                format!("{pred},{f}")
                            };
                            (*i, f)
                        })
                        .collect();
                    let text = hlasitost::text_doladenia(kolo);
                    let (m, _) =
                        zmeraj_subor(v, id, t, ff, &zdroj, &stopy, trvanie, &text, false).await?;
                    Ok(m.get(&0).map(|m| (index, *m)).into_iter().collect())
                }
            })
            .await?;
            let [y] = upravy;
            x = y;
        }
        if x.bez_zmeny.is_none() {
            plan = plan.s_upravou(kodery)?;
        }
        uprava = Some(x);
    }
    let upravuje = uprava.as_ref().is_some_and(|x| x.bez_zmeny.is_none());
    // ciel: rezervovaný pri pridaní; keby ho medzitým niekto zabral, nový
    let vystup = v.priecinok_konverzie();
    let mut ciel = u.ciel.clone().unwrap_or_default();
    if ciel.as_os_str().is_empty() || ciel.exists() {
        let mut obsadene = obsadene_ulohami(v);
        obsadene.remove(&nazvy::kluc_mena(&ciel));
        ciel = ciel_suboru(&u.zdroj, &u.koren, &u.znacky, &u.volby, &vystup, &obsadene).0;
        let c = ciel.clone();
        uprav(v, id, |x| x.ciel = Some(c));
    }
    let priecinok = ciel.parent().map(Path::to_path_buf).unwrap_or_default();
    std::fs::create_dir_all(&priecinok).map_err(|e| format!("Priečinok sa nedá vytvoriť: {e}"))?;
    let docasny = priecinok.join(format!(
        ".{}.kometa-zvuk",
        ciel.file_name().unwrap_or_default().to_string_lossy()
    ));
    let (_, zdroj_h, _) = znacky_zdroja(&u.zdroj, &r).await;
    let (zapis_h, mut prehlad) = zapis_hlasitosti(&u, &plan, upravuje, zdroj_h);
    let (zapis_o, obal) = obal_vysledku(ff, &u, plan.postup).await;
    let wma = plan.format == Format::Wma;
    // WMA: značky a hlasitosť zapíše FFmpeg
    let mut metadata: Vec<(String, String)> = vec![];
    if wma {
        metadata = u.znacky.pre_ffmpeg();
        for k in [
            "replaygain_track_gain",
            "replaygain_track_peak",
            "replaygain_album_gain",
            "replaygain_album_peak",
            "r128_track_gain",
            "r128_album_gain",
        ] {
            metadata.push((k.into(), String::new()));
        }
        if let ZapisHlasitosti::Zapisat(h) = &zapis_h {
            for (k, x) in znacky::polozky_hlasitosti(h, false) {
                if let Some(m) = metadata.iter_mut().find(|(m, _)| m == znacky::kluc_wma(&k)) {
                    m.1 = x;
                }
            }
        }
    }
    let hotovo = async {
        match plan.postup {
            Postup::Kopia => {
                uprav(v, id, |x| x.text = "Kopírujem…".into());
                let (z, d) = (u.zdroj.clone(), docasny.clone());
                tokio::task::spawn_blocking(move || std::fs::copy(z, d))
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| format!("Súbor sa nedá skopírovať: {e}"))?;
            }
            _ => {
                let text = if plan.postup == Postup::Premux {
                    "Prebaľujem…"
                } else {
                    "Konvertujem…"
                };
                uprav(v, id, |x| {
                    x.text = text.into();
                    x.podiel = 0.0;
                });
                let filter = uprava
                    .as_ref()
                    .filter(|x| x.bez_zmeny.is_none())
                    .map(|x| x.filter());
                let args =
                    plan.argumenty(&u.zdroj, &docasny, &u.volby, filter.as_deref(), &metadata);
                let id2 = id.to_string();
                let v2 = v.clone();
                let trvanie = r.trvanie;
                let (ok, vypis) = konverzia::spusti_s_priebehom(t, ff, args, move |p| {
                    let (podiel, _) = p.podiel_a_zostava(trvanie);
                    uprav(&v2, &id2, |x| {
                        x.podiel = podiel.unwrap_or(0.0);
                        x.rychlost = p.rychlost;
                    })
                })
                .await?;
                if !ok {
                    return Err(format!(
                        "FFmpeg skončil s chybou: {}",
                        konverzia::posledna_chyba(&vypis)
                    ));
                }
            }
        }
        // kontrola: formát a dĺžka, potom celý zvuk sa dekóduje (pri úprave zároveň premeria)
        uprav(v, id, |x| {
            x.text = "Kontrolujem výsledok…".into();
            x.rychlost = None;
        });
        let k = konverzia::rozober(ff, &docasny)
            .await
            .map_err(|e| format!("Kontrola výsledku neprešla: {e}"))?;
        let zvuk = k.stopy.iter().find(|s| s.druh == "zvuk");
        let ocakavany = plan.format.kodek(plan.hlbka);
        match zvuk {
            Some(s) if plan.postup == Postup::Prekodovat && s.kodek != ocakavany => {
                return Err(format!(
                    "Kontrola výsledku neprešla: zvuk je {}, čakal sa {}",
                    s.kodek, ocakavany
                ))
            }
            None => return Err("Kontrola výsledku neprešla: výsledok nemá zvuk.".into()),
            _ => {}
        }
        if !dlzka_sedi(r.trvanie, k.trvanie) {
            return Err("Kontrola výsledku neprešla: výsledok má inú dĺžku ako originál.".into());
        }
        let index = zvuk.map(|s| s.index).unwrap_or(0);
        if let Some(x) = uprava.as_ref().filter(|x| x.bez_zmeny.is_none()) {
            let (m, _) = zmeraj_subor(
                v,
                id,
                t,
                ff,
                &docasny,
                &[(index, String::new())],
                k.trvanie,
                "Kontrolujem hlasitosť výsledku…",
                false,
            )
            .await?;
            let m = m[&0];
            hlasitost::vysledok_sedi(x, &m)
                .map_err(|e| format!("Kontrola hlasitosti neprešla: {e}"))?;
            prehlad = Some(PrehladHlasitosti {
                pred: Some(x.pred.i),
                po: Some(m.i),
                album: u.album.map(|a| a.0).filter(|_| u.volby.album),
                spicka: Some(m.tp).filter(|x| x.is_finite()),
                obmedzenie: x.obmedzenie,
                znizeny: x.znizeny,
                ..Default::default()
            });
        } else {
            over_dekodovanie(t, ff, &docasny, index).await?;
            if let Some(x) = &uprava {
                prehlad = Some(PrehladHlasitosti {
                    pred: Some(x.pred.i),
                    po: Some(x.pred.i),
                    bez_zmeny: x.bez_zmeny,
                    ..Default::default()
                });
            }
        }
        // značky a obal
        uprav(v, id, |x| x.text = "Zapisujem značky…".into());
        if wma {
            if let ZapisObalu::Nastavit(o) = &zapis_o {
                if let Some(o) = obal_pre_wma(ff, o).await {
                    let d = docasny.clone();
                    tokio::task::spawn_blocking(move || znacky::vloz_obal_asf(&d, &o))
                        .await
                        .map_err(|e| e.to_string())??;
                }
            }
        } else {
            let (d, z, o, h) = (docasny.clone(), u.znacky.clone(), zapis_o.clone(), zapis_h);
            tokio::task::spawn_blocking(move || znacky::zapis(&d, &z, &o, &h))
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| format!("Do výsledku sa nedali zapísať značky: {e}"))?;
        }
        over_znacky(ff, &docasny, &u.znacky, &zapis_h, wma).await?;
        Ok::<(), String>(())
    }
    .await;
    if let Err(e) = hotovo {
        let _ = std::fs::remove_file(&docasny);
        return Err(e);
    }
    std::fs::rename(&docasny, &ciel).map_err(|e| {
        let _ = std::fs::remove_file(&docasny);
        format!("Výsledok sa nedá uložiť: {e}")
    })?;
    let mut text = match plan.postup {
        Postup::Kopia => "bez prekódovania, zmenené len značky".to_string(),
        Postup::Premux => format!(
            "prebalené do {} bez prekódovania",
            plan.format.pripona().to_uppercase()
        ),
        Postup::Prekodovat => popis_kvality(plan.format, &u.volby, plan.hlbka),
    };
    if let Some(p) = &prehlad {
        match (p.zisk_skladby, p.po) {
            (Some(zs), _) => text.push_str(&format!(
                ", ReplayGain skladba {} dB, album {} dB",
                lufs(zs),
                lufs(p.zisk_albumu.unwrap_or(zs))
            )),
            (None, Some(po)) if p.bez_zmeny.is_none() => text.push_str(&format!(
                ", hlasitosť {} → {} LUFS",
                lufs(p.pred.unwrap_or(po)),
                lufs(po)
            )),
            _ if p.bez_zmeny == Some("sedí") => text.push_str(", hlasitosť už sedí"),
            _ => {}
        }
        if p.znizeny {
            text.push_str(" – cieľ mierne znížený, aby sa zvuk neskreslil");
        }
    }
    // obal aj ako súbor k výsledku (raz na priečinok)
    if u.volby.obal_k_vysledku {
        if let Some(o) = &obal {
            let p = priecinok.join(format!("cover.{}", o.pripona()));
            if !p.exists() && znacky::obal_v_priecinku(&priecinok).is_none() {
                let _ = std::fs::write(&p, &o.data);
            }
        }
    }
    // originál v priečinku prekladov („1 Na preklad“, „2 Prekladá sa“) alebo súbor, ktorý čaká na
    // výmenu prekladu, sa do Koša nedáva
    let chraneny = super::preklady::chraneny(v, &u.zdroj);
    if u.volby.do_kosa && chraneny {
        text.push_str(", originál ostal (čaká na preklad titulkov)");
    } else if u.volby.do_kosa {
        let zdroj = u.zdroj.clone();
        let zmazany = tokio::task::spawn_blocking(move || trash::delete(&zdroj).is_ok())
            .await
            .unwrap_or(false);
        if zmazany {
            text.push_str(", originál v Koši");
            let povodny = u.zdroj.with_extension(plan.format.pripona());
            if !u.volby.podla_vzoru()
                && ciel.parent() == u.zdroj.parent()
                && !povodny.exists()
                && povodny != ciel
                && std::fs::rename(&ciel, &povodny).is_ok()
            {
                ciel = povodny;
            }
        } else {
            text.push_str(", originál sa nepodarilo dať do Koša");
        }
    }
    Ok(Koniec {
        ciel,
        text,
        postup: plan.postup,
        hlasitost: prehlad,
    })
}

/// Obal do WMA: zmestí sa do WM/Picture, inak sa zmenší.
async fn obal_pre_wma(ff: &Path, o: &Obal) -> Option<Obal> {
    if o.data.len() <= znacky::NAJVIAC_OBAL_WMA {
        return Some(o.clone());
    }
    for (px, q) in [(800, 3), (600, 4), (500, 6), (400, 8), (300, 10)] {
        if let Some(j) = zmensi_obrazok(ff, &o.data, px, q).await {
            if j.len() <= znacky::NAJVIAC_OBAL_WMA {
                return Obal::z_dat(j);
            }
        }
    }
    None
}

/// Celý zvuk výsledku sa dá dekódovať bez chyby.
async fn over_dekodovanie(
    t: &CancellationToken,
    ff: &Path,
    subor: &Path,
    index: usize,
) -> Result<(), String> {
    let mut a: Vec<OsString> = ["-hide_banner", "-nostdin", "-v", "error", "-i"]
        .iter()
        .map(OsString::from)
        .collect();
    a.push(subor.as_os_str().to_owned());
    for x in [
        "-map".to_string(),
        format!("0:{index}"),
        "-f".into(),
        "null".into(),
        "-progress".into(),
        "pipe:1".into(),
        "-".into(),
    ] {
        a.push(x.into());
    }
    let (ok, vypis) = konverzia::spusti_s_priebehom(t, ff, a, |_| {}).await?;
    if !ok || !vypis.trim().is_empty() {
        return Err(format!(
            "Kontrola výsledku neprešla: zvuk sa nedá celý prečítať ({})",
            konverzia::posledna_chyba(&vypis)
        ));
    }
    Ok(())
}

/// Značky výsledku sedia s tým, čo sa malo zapísať (prečítané znova zo súboru).
async fn over_znacky(
    ff: &Path,
    subor: &Path,
    z: &Znacky,
    h: &ZapisHlasitosti,
    wma: bool,
) -> Result<(), String> {
    let (precitane, hlas) = if wma {
        let r = konverzia::rozober(ff, subor).await?;
        (
            Znacky::z_ffprobe(&r.znacky),
            znacky::hlasitost_z_ffprobe(&r.znacky),
        )
    } else {
        let s = subor.to_path_buf();
        let p = tokio::task::spawn_blocking(move || znacky::precitaj(&s))
            .await
            .ok()
            .flatten()
            .ok_or("Kontrola značiek neprešla: výsledok sa nedá prečítať.")?;
        (p.znacky, p.hlasitost)
    };
    let zle = |co: &str| -> Result<(), String> {
        Err(format!("Kontrola značiek neprešla: nesedí {co}."))
    };
    let rovnake = |a: &str, b: &str| a.trim() == b.trim();
    if !rovnake(&precitane.nazov, &z.nazov) {
        return zle("názov");
    }
    if !rovnake(&precitane.interpret, &z.interpret) {
        return zle("interpret");
    }
    if !rovnake(&precitane.album, &z.album) {
        return zle("album");
    }
    if z.cislo.is_some() && precitane.cislo != z.cislo {
        return zle("číslo skladby");
    }
    if let ZapisHlasitosti::Zapisat(x) = h {
        let blizko = |a: Option<f64>, b: Option<f64>| match (a, b) {
            (Some(a), Some(b)) => (a - b).abs() < 0.02,
            (None, None) => true,
            _ => false,
        };
        if !blizko(hlas.skladba, x.skladba.map(|z| (z * 100.0).round() / 100.0))
            && !blizko(hlas.skladba, x.skladba)
        {
            return zle("ReplayGain");
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Značky do originálov
// ---------------------------------------------------------------------------------------------

/// Uloží upravené značky (a obal) priamo do originálov – bez prevodu. Vráti počet uložených
/// a chyby (názov súboru, prečo).
pub async fn uloz_do_originalov(
    v: &Arc<Vnutro>,
    subory: Vec<SuborZOkna>,
) -> (usize, Vec<(String, String)>) {
    let ff = v.nastroje.ffmpeg();
    let mut ulozene = 0;
    let mut chyby = vec![];
    for s in subory {
        let meno = s
            .cesta
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Some(z) = s.znacky.clone() else {
            continue;
        };
        let obal = match &s.obal {
            VolbaObalu::Zachovat => ZapisObalu::Nechat,
            VolbaObalu::Odstranit => ZapisObalu::Odstranit,
            VolbaObalu::Subor(p) => match Obal::zo_suboru(p) {
                Some(o) => ZapisObalu::Nastavit(o),
                None => {
                    chyby.push((meno, "obal sa nedá prečítať".into()));
                    continue;
                }
            },
        };
        let c = s.cesta.clone();
        let vysledok = if znacky::zapisatelny(&c) {
            tokio::task::spawn_blocking(move || {
                znacky::zapis(&c, &z, &obal, &ZapisHlasitosti::Nechat)
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()))
        } else if konverzia::pripona(&c) == "wma" && ff.is_some() {
            uloz_do_wma(ff.as_deref().unwrap(), &c, &z, &obal).await
        } else {
            Err("do tohto formátu Kometa značky priamo nezapisuje – prever ho do iného".into())
        };
        match vysledok {
            Ok(()) => ulozene += 1,
            Err(e) => chyby.push((meno, e)),
        }
    }
    v.zvuk.lock().unwrap().nahlady.clear();
    (ulozene, chyby)
}

/// Značky do originálu WMA: FFmpeg ho bez prekódovania prebalí so značkami, výsledok sa
/// skontroluje a až potom nahradí originál.
async fn uloz_do_wma(ff: &Path, subor: &Path, z: &Znacky, obal: &ZapisObalu) -> Result<(), String> {
    let r = konverzia::rozober(ff, subor).await?;
    let s = r
        .stopy
        .iter()
        .find(|s| s.druh == "zvuk")
        .ok_or("V súbore nie je zvuk.")?;
    let docasny = subor.with_file_name(format!(
        ".{}.kometa-znacky",
        subor.file_name().unwrap_or_default().to_string_lossy()
    ));
    let mut a: Vec<OsString> = ["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-i"]
        .iter()
        .map(OsString::from)
        .collect();
    a.push(subor.as_os_str().to_owned());
    let mut z2: Vec<String> = vec![
        "-map".into(),
        format!("0:{}", s.index),
        "-map_metadata".into(),
        "0".into(),
        "-c".into(),
        "copy".into(),
    ];
    for (k, x) in z.pre_ffmpeg() {
        z2.extend(["-metadata".into(), format!("{k}={x}")]);
    }
    z2.extend(["-f".into(), "asf".into()]);
    a.extend(z2.into_iter().map(OsString::from));
    a.push(docasny.as_os_str().to_owned());
    let t = CancellationToken::new();
    let vysledok = async {
        let (ok, vypis) = konverzia::spusti_s_priebehom(&t, ff, a, |_| {}).await?;
        if !ok {
            return Err(konverzia::posledna_chyba(&vypis));
        }
        let o = match obal {
            ZapisObalu::Nastavit(o) => Some(o.clone()),
            // pôvodný obal sa pri prebalení stratí – vloží sa späť
            ZapisObalu::Nechat => obal_cez_ffmpeg(ff, subor).await,
            ZapisObalu::Odstranit => None,
        };
        if let Some(o) = o {
            if let Some(o) = obal_pre_wma(ff, &o).await {
                znacky::vloz_obal_asf(&docasny, &o)?;
            }
        }
        let k = konverzia::rozober(ff, &docasny).await?;
        if !dlzka_sedi(r.trvanie, k.trvanie) {
            return Err("výsledok má inú dĺžku ako originál".into());
        }
        std::fs::rename(&docasny, subor).map_err(|e| e.to_string())
    }
    .await;
    if vysledok.is_err() {
        let _ = std::fs::remove_file(&docasny);
    }
    vysledok
}

#[cfg(test)]
mod skusky {
    use super::*;

    fn rozbor(kodek: &str, frekvencia: u32, bity: u32, kanaly: u32) -> Rozbor {
        konverzia::rozbor_z_ffprobe(&json!({
            "format": {"duration": "252.0", "bit_rate": "320000"},
            "streams": [
                {"index": 0, "codec_type": "audio", "codec_name": kodek, "channels": kanaly,
                 "sample_rate": frekvencia.to_string(),
                 "sample_fmt": if bity > 16 { "s32" } else if bity == 16 { "s16" } else { "fltp" },
                 "bits_per_raw_sample": bity.to_string()},
                {"index": 1, "codec_type": "video", "codec_name": "mjpeg", "disposition": {"attached_pic": 1}}
            ]
        }))
    }

    const VSETKY: Kodery = Kodery {
        mp3: true,
        opus: true,
        vorbis: true,
    };

    fn volby(f: Format) -> VolbyZvuku {
        VolbyZvuku {
            format: f,
            ..Default::default()
        }
    }

    fn text(a: &[OsString]) -> String {
        a.iter()
            .map(|x| x.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn argumenty_kodera_pre_kazdy_format() {
        let v = VolbyZvuku::default();
        assert_eq!(
            argumenty_kodera(Format::Mp3, &v, 0, 2),
            ["-c:a", "libmp3lame", "-q:a", "2"]
        );
        let v = VolbyZvuku {
            mp3: "c320".into(),
            aac: 192,
            opus: 96,
            vorbis: 7,
            wma: 160,
            flac: 8,
            ..Default::default()
        };
        assert_eq!(
            argumenty_kodera(Format::Mp3, &v, 0, 2),
            ["-c:a", "libmp3lame", "-b:a", "320k"]
        );
        assert_eq!(
            argumenty_kodera(Format::Aac, &v, 0, 2),
            ["-c:a", "aac", "-b:a", "192k"]
        );
        assert_eq!(
            argumenty_kodera(Format::Opus, &v, 0, 2),
            ["-c:a", "libopus", "-b:a", "96k", "-vbr", "on"]
        );
        // Opus 5.1: rýchlosť úmerne počtu kanálov
        assert_eq!(argumenty_kodera(Format::Opus, &v, 0, 6)[3], "288k");
        assert_eq!(
            argumenty_kodera(Format::Vorbis, &v, 0, 2),
            ["-c:a", "libvorbis", "-q:a", "7"]
        );
        assert_eq!(
            argumenty_kodera(Format::Wma, &v, 0, 2),
            ["-c:a", "wmav2", "-b:a", "160k"]
        );
        assert_eq!(
            argumenty_kodera(Format::Flac, &v, 16, 2),
            [
                "-c:a",
                "flac",
                "-compression_level",
                "8",
                "-sample_fmt",
                "s16"
            ]
        );
        assert_eq!(
            argumenty_kodera(Format::Flac, &v, 24, 2),
            [
                "-c:a",
                "flac",
                "-compression_level",
                "8",
                "-sample_fmt",
                "s32",
                "-bits_per_raw_sample",
                "24"
            ]
        );
        assert_eq!(
            argumenty_kodera(Format::Alac, &v, 24, 2),
            ["-c:a", "alac", "-sample_fmt", "s32p"]
        );
        assert_eq!(
            argumenty_kodera(Format::Wav, &v, 16, 2),
            ["-c:a", "pcm_s16le"]
        );
        assert_eq!(
            argumenty_kodera(Format::Wav, &v, 24, 2),
            ["-c:a", "pcm_s24le"]
        );
        // nezmysly z okna sa obmedzia
        let v = VolbyZvuku {
            mp3: "v15".into(),
            vorbis: 40,
            flac: 99,
            ..Default::default()
        };
        assert_eq!(argumenty_kodera(Format::Mp3, &v, 0, 2)[3], "9");
        assert_eq!(argumenty_kodera(Format::Vorbis, &v, 0, 2)[3], "10");
        assert_eq!(argumenty_kodera(Format::Flac, &v, 16, 2)[3], "8");
        let v = VolbyZvuku {
            mp3: "c300".into(),
            ..Default::default()
        };
        assert_eq!(argumenty_kodera(Format::Mp3, &v, 0, 2)[3], "320k");
        assert_eq!(
            popis_kvality(Format::Mp3, &VolbyZvuku::default(), 0),
            "MP3 VBR V2 (≈ 190 kb/s)"
        );
        assert_eq!(
            popis_kvality(Format::Vorbis, &VolbyZvuku::default(), 0),
            "Ogg Vorbis q6 (≈ 192 kb/s)"
        );
    }

    #[test]
    fn rovnaky_format_sa_neprekoduje() {
        // FLAC 16 bit → FLAC: kópia, len značky (aj pri inej úrovni kompresie)
        let r = rozbor("flac", 44_100, 16, 2);
        let p = naplanuj(&r, "flac", &volby(Format::Flac), &VSETKY).unwrap();
        assert_eq!((p.postup, p.hlbka), (Postup::Kopia, 16));
        assert_eq!(
            p.popis(&volby(Format::Flac)),
            "skopíruje sa bez prekódovania – zmenia sa len značky"
        );
        // FLAC v Matroske → FLAC: prebalí sa
        assert_eq!(
            naplanuj(&r, "mka", &volby(Format::Flac), &VSETKY)
                .unwrap()
                .postup,
            Postup::Premux
        );
        // MP3 → MP3 aj bez kodéra LAME
        let mp3 = rozbor("mp3", 44_100, 0, 2);
        let bez = Kodery::default();
        assert_eq!(
            naplanuj(&mp3, "mp3", &volby(Format::Mp3), &bez)
                .unwrap()
                .postup,
            Postup::Kopia
        );
        // … ale úprava hlasitosti ho potrebuje
        let p = naplanuj(&mp3, "mp3", &volby(Format::Mp3), &bez).unwrap();
        assert!(p.s_upravou(&bez).unwrap_err().contains("LAME"));
        // AAC z MP4 videa → M4A: prebalí sa (len zvuk)
        let r = konverzia::rozbor_z_ffprobe(&json!({"streams": [
            {"index": 0, "codec_type": "video", "codec_name": "h264"},
            {"index": 1, "codec_type": "audio", "codec_name": "aac", "channels": 2, "sample_rate": "48000"}]}));
        let p = naplanuj(&r, "m4a", &volby(Format::Aac), &VSETKY).unwrap();
        assert_eq!((p.postup, p.stopa.index), (Postup::Premux, 1));
        // WAV 24 bit → WAV „ako originál“: kópia; → 16 bit: prekódovanie s ditheringom
        let r = konverzia::rozbor_z_ffprobe(&json!({"streams": [
            {"index": 0, "codec_type": "audio", "codec_name": "pcm_s24le", "channels": 2,
             "sample_rate": "96000", "sample_fmt": "s32", "bits_per_sample": 24}]}));
        assert_eq!(
            naplanuj(&r, "wav", &volby(Format::Wav), &VSETKY)
                .unwrap()
                .postup,
            Postup::Kopia
        );
        let v = VolbyZvuku {
            format: Format::Wav,
            hlbka: 16,
            frekvencia: 44_100,
            ..Default::default()
        };
        let p = naplanuj(&r, "wav", &v, &VSETKY).unwrap();
        assert_eq!(
            (p.postup, p.hlbka, p.dither, p.frekvencia),
            (Postup::Prekodovat, 16, true, Some(44_100))
        );
        assert_eq!(
            p.filtre(None).unwrap(),
            "aresample=44100:osf=s16:dither_method=triangular_hp"
        );
        assert_eq!(
            p.popis(&v),
            "→ WAV 16 bit, 44,1 kHz, 24 → 16 bit s ditheringom"
        );
        // Opus → Opus z .ogg: kópia (rovnaký kontajner Ogg)
        let r = rozbor("opus", 48_000, 0, 2);
        assert_eq!(
            naplanuj(&r, "ogg", &volby(Format::Opus), &VSETKY)
                .unwrap()
                .postup,
            Postup::Kopia
        );
        // WMA → WMA: prebalí FFmpeg (zapíše značky)
        let r = rozbor("wmav2", 44_100, 0, 2);
        assert_eq!(
            naplanuj(&r, "wma", &volby(Format::Wma), &VSETKY)
                .unwrap()
                .postup,
            Postup::Premux
        );
    }

    #[test]
    fn prekodovanie_frekvencie_a_kanaly() {
        // FLAC 96 kHz 24 bit → MP3: 48 kHz, bez ditheringu (stratový kodér berie float)
        let r = rozbor("flac", 96_000, 24, 2);
        let p = naplanuj(&r, "flac", &volby(Format::Mp3), &VSETKY).unwrap();
        assert_eq!(
            (p.postup, p.frekvencia, p.dither, p.hlbka),
            (Postup::Prekodovat, Some(48_000), false, 0)
        );
        // 88,2 kHz → 44,1 kHz
        let r = rozbor("flac", 88_200, 24, 2);
        assert_eq!(
            naplanuj(&r, "flac", &volby(Format::Aac), &VSETKY)
                .unwrap()
                .frekvencia,
            Some(44_100)
        );
        // FLAC 24 bit → ALAC „ako originál“: 24 bit; → FLAC 16: dithering
        let r = rozbor("flac", 44_100, 24, 2);
        let p = naplanuj(&r, "flac", &volby(Format::Alac), &VSETKY).unwrap();
        assert_eq!((p.hlbka, p.dither), (24, false));
        let v = VolbyZvuku {
            format: Format::Flac,
            hlbka: 16,
            ..Default::default()
        };
        let p = naplanuj(&r, "flac", &v, &VSETKY).unwrap();
        assert!(p.dither && p.postup == Postup::Prekodovat);
        // 16-bit FLAC → WAV 16: bitovo presne, bez ditheringu; po úprave hlasitosti s ditheringom
        let r = rozbor("flac", 44_100, 16, 2);
        let p = naplanuj(&r, "flac", &volby(Format::Wav), &VSETKY).unwrap();
        assert!(!p.dither && p.filtre(None).is_none());
        let p = p.s_upravou(&VSETKY).unwrap();
        assert!(p.dither);
        assert_eq!(
            p.filtre(Some("volume=2.00dB:precision=float")).unwrap(),
            "volume=2.00dB:precision=float,aresample=osf=s16:dither_method=triangular_hp"
        );
        // MP3 → FLAC: stratový zdroj → 16 bit
        let r = rozbor("mp3", 44_100, 0, 2);
        assert_eq!(
            naplanuj(&r, "mp3", &volby(Format::Flac), &VSETKY)
                .unwrap()
                .hlbka,
            16
        );
        // 5.1 → MP3: zmieša sa do sterea (aj pri meraní hlasitosti)
        let r = rozbor("flac", 48_000, 16, 6);
        let p = naplanuj(&r, "flac", &volby(Format::Mp3), &VSETKY).unwrap();
        assert_eq!(p.kanaly, Some(2));
        assert_eq!(p.pred_upravou(), "aformat=channel_layouts=stereo");
        assert!(p.popis(&volby(Format::Mp3)).contains("zmiešané do sterea"));
        // 5.1 → Opus ostane 5.1, Opus vždy 48 kHz
        let p = naplanuj(&r, "flac", &volby(Format::Opus), &VSETKY).unwrap();
        assert_eq!((p.kanaly, p.frekvencia), (None, None));
        let r = rozbor("flac", 44_100, 16, 2);
        assert_eq!(
            naplanuj(&r, "flac", &volby(Format::Opus), &VSETKY)
                .unwrap()
                .frekvencia,
            Some(48_000)
        );
        // mono na želanie
        let v = VolbyZvuku {
            format: Format::Aac,
            kanaly: 1,
            ..Default::default()
        };
        assert_eq!(naplanuj(&r, "flac", &v, &VSETKY).unwrap().kanaly, Some(1));
        // chýbajúci kodér: slušne a s ponukou iného formátu
        let e = naplanuj(&r, "flac", &volby(Format::Mp3), &Kodery::default()).unwrap_err();
        assert!(e.contains("LAME") && e.contains("AAC"), "{e}");
        let e = naplanuj(&r, "flac", &volby(Format::Opus), &Kodery::default()).unwrap_err();
        assert!(e.contains("libopus"), "{e}");
        // bez zvuku
        let r = konverzia::rozbor_z_ffprobe(
            &json!({"streams": [{"codec_type": "video", "codec_name": "h264"}]}),
        );
        assert!(naplanuj(&r, "mp4", &volby(Format::Mp3), &VSETKY).is_err());
    }

    #[test]
    fn argumenty_celej_konverzie() {
        let r = rozbor("flac", 96_000, 24, 2);
        let v = volby(Format::Mp3);
        let p = naplanuj(&r, "flac", &v, &VSETKY).unwrap();
        let a = text(&p.argumenty(
            Path::new("/h/01.flac"),
            Path::new("/k/.01.mp3.kometa-zvuk"),
            &v,
            Some("volume=-3.00dB:precision=float"),
            &[],
        ));
        assert!(
            a.starts_with("-hide_banner -nostdin -y -loglevel error -i /h/01.flac -map 0:0 -map_metadata 0 -c:a libmp3lame -q:a 2"),
            "{a}"
        );
        assert!(
            a.contains("-filter:a volume=-3.00dB:precision=float,aresample=48000 -ar 48000"),
            "{a}"
        );
        assert!(
            a.ends_with("-progress pipe:1 -nostats -f mp3 /k/.01.mp3.kometa-zvuk"),
            "{a}"
        );
        // prebalenie do M4A so značkami pre WMA (tu len skúška zápisu)
        let r = rozbor("aac", 44_100, 0, 2);
        let v = volby(Format::Aac);
        let p = naplanuj(&r, "aac", &v, &VSETKY).unwrap();
        let a = text(&p.argumenty(
            Path::new("a.aac"),
            Path::new("b.m4a"),
            &v,
            None,
            &[("title".into(), "Polnoc".into())],
        ));
        assert!(
            a.contains("-c:a copy -metadata title=Polnoc -movflags +faststart"),
            "{a}"
        );
        assert!(a.contains("-f mp4 b.m4a"), "{a}");
    }

    #[test]
    fn popis_zdroja() {
        let r = rozbor("flac", 44_100, 16, 2);
        assert_eq!(
            popis_formatu(&r.stopy[0], &r, "flac"),
            "FLAC 44,1 kHz 16 bit"
        );
        let r = rozbor("mp3", 44_100, 0, 2);
        assert_eq!(
            popis_formatu(&r.stopy[0], &r, "mp3"),
            "MP3 320 kb/s 44,1 kHz"
        );
        let r = rozbor("pcm_s24le", 96_000, 24, 6);
        assert_eq!(
            popis_formatu(&r.stopy[0], &r, "wav"),
            "WAV 96 kHz 24 bit 5.1"
        );
        assert_eq!(khz(22_050), "22,05 kHz");
        assert_eq!(base64(b"Kometa!"), "S29tZXRhIQ==");
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(base64(b"abc"), "YWJj");
    }

    #[test]
    fn ciele_a_skupiny() {
        let d = std::env::temp_dir().join(format!("kometa-zvuk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let alb = d.join("Hudba").join("Album");
        std::fs::create_dir_all(&alb).unwrap();
        let s1 = alb.join("01.flac");
        let s2 = alb.join("01.wav");
        std::fs::write(&s1, b"x").unwrap();
        let koren = d.join("Hudba");
        let out = d.join("Konverzie");
        let z = Znacky {
            interpret: "Zlatá Kométa".into(),
            album: "Nočná obloha".into(),
            rok: "2024".into(),
            cislo: Some(1),
            nazov: "CON".into(),
            ..Default::default()
        };
        // štruktúra zdroja: priečinok pre konverzie, druhý súbor s rovnakým menom dostane
        // „(konverzia)“
        let v = volby(Format::Mp3);
        let mut obs = HashSet::new();
        let (c1, zaklad) = ciel_suboru(&s1, &koren, &z, &v, &out, &obs);
        assert_eq!(
            (c1.clone(), zaklad),
            (out.join("Hudba/Album/01.mp3"), out.clone())
        );
        obs.insert(nazvy::kluc_mena(&c1));
        let (c2, _) = ciel_suboru(&s2, &koren, &z, &v, &out, &obs);
        assert_eq!(c2, out.join("Hudba/Album/01 (konverzia).mp3"));
        // podľa vzoru, rezervované meno, duplicita v dávke
        let v = VolbyZvuku {
            pomenovanie: "vzor".into(),
            vzor: "{interpret}/{album} ({rok})/{cislo} - {nazov}".into(),
            bez_diakritiky: true,
            ..Default::default()
        };
        let mut obs = HashSet::new();
        let (c1, _) = ciel_suboru(&s1, &koren, &z, &v, &out, &obs);
        assert_eq!(
            c1,
            out.join("Zlata Kometa/Nocna obloha (2024)/01 - CON.mp3")
        );
        obs.insert(nazvy::kluc_mena(&c1));
        let (c2, _) = ciel_suboru(&s2, &koren, &z, &v, &out, &obs);
        assert_eq!(
            c2,
            out.join("Zlata Kometa/Nocna obloha (2024)/01 - CON (2).mp3")
        );
        // vedľa originálu podľa vzoru: od vybraného priečinka
        let v = VolbyZvuku {
            kam: "vedla".into(),
            ..v
        };
        let (c, zaklad) = ciel_suboru(&s1, &koren, &z, &v, &out, &HashSet::new());
        assert_eq!(
            c,
            koren.join("Zlata Kometa/Nocna obloha (2024)/01 - CON.mp3")
        );
        assert_eq!(zaklad, koren);
        // skupiny albumu
        let a = Znacky {
            album: "Nočná obloha".into(),
            interpret_albumu: "Zlatá Kométa".into(),
            ..Default::default()
        };
        let b = Znacky {
            interpret: "Iný".into(),
            ..a.clone()
        };
        assert_eq!(
            skupina_albumu(&a, &s1),
            skupina_albumu(&b, &d.join("x/02.flac"))
        );
        let bez_ia = Znacky {
            album: "Nočná obloha".into(),
            ..Default::default()
        };
        assert_ne!(
            skupina_albumu(&bez_ia, &s1),
            skupina_albumu(&bez_ia, &d.join("x/02.flac"))
        );
        assert_eq!(
            skupina_albumu(&Znacky::default(), &s1),
            skupina_albumu(&Znacky::default(), &s2)
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn hlasitost_do_znaciek() {
        let u = |hlasitost: &str| UlohaZvuku {
            id: "x".into(),
            zdroj: "a.flac".into(),
            koren: ".".into(),
            volby: Arc::new(VolbyZvuku {
                hlasitost: hlasitost.into(),
                ..Default::default()
            }),
            znacky: Znacky::default(),
            obal: VolbaObalu::Zachovat,
            davka: String::new(),
            skupina: String::new(),
            meranie: Some(MeranieSkladby {
                m: Meranie {
                    i: -11.52,
                    lra: 6.0,
                    tp: -0.1,
                },
                bloky: vec![],
            }),
            album: Some((-12.0, 0.0)),
            stav: "caka".into(),
            podiel: 0.0,
            rychlost: None,
            text: String::new(),
            ciel: None,
            velkost_pred: 0,
            velkost_po: None,
            trvalo: None,
            postup: None,
            hlasitost: None,
            skryta: false,
        };
        let r = rozbor("flac", 44_100, 16, 2);
        let p = naplanuj(&r, "flac", &volby(Format::Mp3), &VSETKY).unwrap();
        let (z, prehlad) = zapis_hlasitosti(&u("replaygain"), &p, false, Default::default());
        let ZapisHlasitosti::Zapisat(h) = z else {
            panic!("{z:?}")
        };
        assert!((h.skladba.unwrap() - -6.48).abs() < 1e-9);
        assert!((h.album.unwrap() - -6.0).abs() < 1e-9);
        assert!((h.spicka_skladby.unwrap() - 0.988553).abs() < 1e-6);
        assert_eq!(h.spicka_albumu, Some(1.0));
        assert_eq!(prehlad.unwrap().album, Some(-12.0));
        // bez zmeny: pôvodné hodnoty prejdú do nového formátu; po úprave zvuku sa zmažú
        let povodne = HlasitostZnacky {
            skladba: Some(-3.0),
            ..Default::default()
        };
        assert_eq!(
            zapis_hlasitosti(&u("bez"), &p, false, povodne).0,
            ZapisHlasitosti::Zapisat(povodne)
        );
        assert_eq!(
            zapis_hlasitosti(&u("r128"), &p, true, povodne).0,
            ZapisHlasitosti::Odstranit
        );
    }
}
