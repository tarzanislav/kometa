//! Konverzia videí a zvuku do iného formátu (napr. AV1 → H.264, Opus → AAC) – jeden súbor aj celé
//! série v podpriečinkoch.
//!
//! Rýchlosť bez straty kvality:
//! - prekóduje sa len to, čo treba – vyhovujúce stopy sa kopírujú bez zmeny (keď vadí len zvuk
//!   Opus, obraz ostane presne taký, aký bol, a konverzia trvá sekundy);
//! - obraz kóduje grafická karta, ak ju systém má (NVIDIA NVENC, Intel Quick Sync, AMD AMF,
//!   Apple VideoToolbox), inak procesor rýchlym nastavením s pevnou kvalitou (CRF);
//! - hotový súbor sa skontroluje (dĺžka, stopy); až potom môže originál ísť do Koša.
//!
//! Hlasitosť zvuku (EBU R128) sa dá zjednotiť pri každom profile – zvuk sa zmeria a presne
//! upraví (podrobnosti v [`super::hlasitost`]), obraz sa kvôli tomu nikdy neprekóduje.
//!
//! Kóduje FFmpeg (doinštaluje sa v Nastaveniach); súbory rozoberá ffprobe.

use super::hlasitost::{self, lufs, Meranie, Uprava};
use super::Vnutro;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use tokio::io::{AsyncBufReadExt, AsyncReadExt};
use tokio_util::sync::CancellationToken;

/// Prípony súborov, ktoré sa dajú konvertovať (video aj samotný zvuk).
pub const PRIPONY: [&str; 25] = [
    "mkv", "mp4", "m4v", "mov", "webm", "avi", "ts", "m2ts", "mts", "flv", "wmv", "mpg", "mpeg",
    "ogv", "3gp", "opus", "ogg", "oga", "m4a", "mka", "flac", "wav", "mp3", "aac", "wma",
];

/// Najviac súborov z jedného načítania (aby sa okno nezahltilo).
pub const NAJVIAC_SUBOROV: usize = 3000;

// ---------------------------------------------------------------------------------------------
// Rozbor súboru (ffprobe)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Stopa {
    /// poradie stopy v súbore (pre `-map 0:N`)
    pub index: usize,
    /// „video“, „zvuk“, „titulky“, „priloha“, „ine“
    pub druh: String,
    pub kodek: String,
    pub pix: String,
    /// 8, 10, 12 (obraz)
    pub hlbka: u8,
    pub sirka: u32,
    pub vyska: u32,
    pub kanaly: u32,
    /// rozloženie kanálov zvuku („stereo“, „5.1(side)“)
    pub rozlozenie: String,
    /// vzorkovacia frekvencia zvuku (Hz)
    pub frekvencia: u32,
    /// formát vzoriek zvuku („s16“, „fltp“, „s32p“)
    pub vzorky: String,
    /// bitová hĺbka bezstratového zvuku (16, 24), ak ju súbor uvádza
    pub bity: u32,
    /// bitová rýchlosť (kb/s), ak ju súbor uvádza
    pub kbps: u32,
    pub jazyk: String,
    pub nazov: String,
    /// obrázok súboru (obal), nie video
    pub obrazok: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Rozbor {
    pub trvanie: Option<f64>,
    pub stopy: Vec<Stopa>,
    /// značky súboru a prvej zvukovej stopy (kľúče malými písmenami) – pre formáty, ktoré
    /// knižnica značiek nečíta (WMA, MKA)
    pub znacky: std::collections::BTreeMap<String, String>,
    /// celková bitová rýchlosť súboru (kb/s)
    pub kbps: u32,
}

fn cislo(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

/// Rozbor z výstupu `ffprobe -print_format json -show_format -show_streams`.
pub fn rozbor_z_ffprobe(v: &Value) -> Rozbor {
    let stopy = v["streams"]
        .as_array()
        .map(|a| {
            a.iter()
                .enumerate()
                .map(|(i, s)| {
                    let typ = s["codec_type"].as_str().unwrap_or("");
                    let obrazok = s["disposition"]["attached_pic"].as_i64() == Some(1);
                    let pix = s["pix_fmt"].as_str().unwrap_or("").to_string();
                    let hlbka = if pix.contains("12") {
                        12
                    } else if pix.contains("10") || pix.starts_with("p010") {
                        10
                    } else {
                        cislo(&s["bits_per_raw_sample"])
                            .map(|b| b as u8)
                            .filter(|b| *b > 8)
                            .unwrap_or(8)
                    };
                    Stopa {
                        index: s["index"].as_u64().map(|x| x as usize).unwrap_or(i),
                        druh: match typ {
                            "video" => "video",
                            "audio" => "zvuk",
                            "subtitle" => "titulky",
                            "attachment" => "priloha",
                            _ => "ine",
                        }
                        .to_string(),
                        kodek: s["codec_name"].as_str().unwrap_or("").to_string(),
                        pix,
                        hlbka,
                        sirka: s["width"].as_u64().unwrap_or(0) as u32,
                        vyska: s["height"].as_u64().unwrap_or(0) as u32,
                        kanaly: s["channels"].as_u64().unwrap_or(0) as u32,
                        rozlozenie: s["channel_layout"].as_str().unwrap_or("").to_string(),
                        frekvencia: cislo(&s["sample_rate"]).unwrap_or(0.0) as u32,
                        vzorky: s["sample_fmt"].as_str().unwrap_or("").to_string(),
                        bity: if typ == "audio" {
                            cislo(&s["bits_per_raw_sample"])
                                .or_else(|| cislo(&s["bits_per_sample"]))
                                .unwrap_or(0.0) as u32
                        } else {
                            0
                        },
                        // MKV uvádza rýchlosť len v značkách (BPS)
                        kbps: cislo(&s["bit_rate"])
                            .or_else(|| cislo(&s["tags"]["BPS"]))
                            .or_else(|| cislo(&s["tags"]["BPS-eng"]))
                            .map(|b| (b / 1000.0).round() as u32)
                            .unwrap_or(0),
                        jazyk: s["tags"]["language"]
                            .as_str()
                            .filter(|j| *j != "und")
                            .unwrap_or("")
                            .to_string(),
                        nazov: s["tags"]["title"].as_str().unwrap_or("").to_string(),
                        obrazok,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let mut znacky = std::collections::BTreeMap::new();
    let zvuk = v["streams"]
        .as_array()
        .and_then(|a| a.iter().find(|s| s["codec_type"].as_str() == Some("audio")));
    // značky stopy (Ogg ich má pri stope) dopĺňajú značky súboru
    for t in [zvuk.map(|s| &s["tags"]), Some(&v["format"]["tags"])]
        .into_iter()
        .flatten()
    {
        if let Some(m) = t.as_object() {
            for (k, x) in m {
                if let Some(x) = x.as_str() {
                    znacky.insert(k.to_lowercase(), x.to_string());
                }
            }
        }
    }
    Rozbor {
        trvanie: cislo(&v["format"]["duration"]).filter(|d| *d > 0.0),
        stopy,
        znacky,
        kbps: cislo(&v["format"]["bit_rate"])
            .map(|b| (b / 1000.0).round() as u32)
            .unwrap_or(0),
    }
}

/// Názov kodeku pre človeka.
pub fn meno_kodeku(k: &str) -> String {
    match k {
        "h264" => "H.264",
        "hevc" => "HEVC",
        "av1" => "AV1",
        "vp9" => "VP9",
        "vp8" => "VP8",
        "mpeg4" => "MPEG-4",
        "mpeg2video" => "MPEG-2",
        "mjpeg" => "JPEG",
        "png" => "PNG",
        "opus" => "Opus",
        "aac" => "AAC",
        "ac3" => "AC-3",
        "eac3" => "E-AC-3",
        "mp3" => "MP3",
        "vorbis" => "Vorbis",
        "flac" => "FLAC",
        "dts" => "DTS",
        "truehd" => "TrueHD",
        "alac" => "ALAC",
        "wmav2" => "WMA",
        "subrip" => "SRT",
        "ass" | "ssa" => "ASS",
        "webvtt" => "WebVTT",
        "mov_text" => "MP4 text",
        "hdmv_pgs_subtitle" => "PGS",
        "dvd_subtitle" => "VobSub",
        "dvb_subtitle" => "DVB",
        k if k.starts_with("pcm_") => "PCM",
        k => return k.to_uppercase(),
    }
    .to_string()
}

fn kanaly(n: u32) -> String {
    match n {
        0 => String::new(),
        1 => "mono".into(),
        2 => "2.0".into(),
        6 => "5.1".into(),
        8 => "7.1".into(),
        n => format!("{n} kan."),
    }
}

/// Krátky popis stopy: „AV1 1920×1080 10-bit“, „Opus 5.1 (sk)“.
pub fn popis_stopy(s: &Stopa) -> String {
    let mut t = meno_kodeku(&s.kodek);
    if s.druh == "video" && s.sirka > 0 {
        t.push_str(&format!(" {}×{}", s.sirka, s.vyska));
        if s.hlbka > 8 {
            t.push_str(&format!(" {}-bit", s.hlbka));
        }
    }
    if s.druh == "zvuk" && s.kanaly > 0 {
        t.push(' ');
        t.push_str(&kanaly(s.kanaly));
    }
    if !s.jazyk.is_empty() {
        t.push_str(&format!(" ({})", s.jazyk));
    }
    t
}

// ---------------------------------------------------------------------------------------------
// Voľby a plán
// ---------------------------------------------------------------------------------------------

fn tv() -> String {
    "tv".into()
}
fn vysoka() -> String {
    "vysoka".into()
}
fn auto() -> String {
    "auto".into()
}
fn vedla() -> String {
    "vedla".into()
}
fn zvlast() -> String {
    "zvlast".into()
}

/// Cieľ profilu „Len hlasitosť“, keď cieľ nie je zvolený (TV a mobil).
pub const CIEL_PREDVOLENY: f64 = -16.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Volby {
    /// „tv“ – MP4 s H.264 a AAC (prehrá takmer všetko); „zvuk“ – len zvuk na AAC, obraz bez
    /// zmeny; „hevc“ – obraz HEVC (menší súbor), zvuk AAC; „hlasitost“ – formát, obraz aj kodeky
    /// ostanú, upraví sa len hlasitosť zvuku
    #[serde(default = "tv")]
    pub profil: String,
    /// cieľová hlasitosť zvuku v LUFS (−16 TV a mobil, −23 ako vysielanie); bez hodnoty sa
    /// hlasitosť nemení
    #[serde(default)]
    pub hlasitost: Option<f64>,
    /// zjemnenie dynamiky na noc: „“ (vypnuté), „mierne“, „silne“
    #[serde(default)]
    pub noc: String,
    /// viac súborov naraz: „zvlast“ – každý presne na cieľ; „spolu“ – celý výber jedným
    /// posunom (ako album, zachová rozdiely medzi dielmi)
    #[serde(default = "zvlast")]
    pub seria: String,
    /// „vysoka“, „vyrovnana“, „mensia“ (súbor)
    #[serde(default = "vysoka")]
    pub kvalita: String,
    /// „auto“ – grafická karta, ak je; „procesor“
    #[serde(default = "auto")]
    pub akceleracia: String,
    /// „vedla“ – vedľa originálu; „priecinok“ – do priečinka pre konverzie (so štruktúrou zdroja)
    #[serde(default = "vedla")]
    pub kam: String,
    /// originál po úspešnej a overenej konverzii do Koša
    #[serde(default)]
    pub do_kosa: bool,
}

impl Default for Volby {
    fn default() -> Self {
        serde_json::from_value(json!({})).unwrap()
    }
}

impl Volby {
    /// Cieľová hlasitosť (LUFS), ak sa má hlasitosť upraviť.
    pub fn ciel_hlasitosti(&self) -> Option<f64> {
        match self.hlasitost.filter(|x| x.is_finite()) {
            Some(x) => Some(x.clamp(hlasitost::CIEL_OD, hlasitost::CIEL_DO)),
            None if self.profil == "hlasitost" => Some(CIEL_PREDVOLENY),
            None => None,
        }
    }

    /// Celý výber sa upraví spoločne (ako album).
    pub fn spolu(&self) -> bool {
        self.seria == "spolu" && self.ciel_hlasitosti().is_some()
    }
}

/// Kodéry zvuku z knižníc, ktoré nemusí mať každé zostavenie FFmpeg.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Kodery {
    pub mp3: bool,
    pub opus: bool,
    pub vorbis: bool,
}

impl Kodery {
    /// Z výpisu `ffmpeg -encoders`.
    pub fn z_vypisu(vypis: &str) -> Self {
        let ma = |k: &str| vypis.contains(&format!(" {k} "));
        Kodery {
            mp3: ma("libmp3lame"),
            opus: ma("libopus"),
            vorbis: ma("libvorbis"),
        }
    }
}

/// Ako sa zakóduje zvuk s upravenou hlasitosťou (upravený zvuk sa nedá len skopírovať).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Kodovanie {
    /// kodér FFmpeg („aac“, „ac3“, „libopus“, „flac“, „pcm_s16le“…)
    pub koder: String,
    /// bitová rýchlosť (kb/s) stratových kodekov
    pub kbps: Option<u32>,
    /// formát vzoriek bezstratového výsledku (16 bitov ostane 16 bitov)
    pub vzorky: Option<&'static str>,
}

impl Kodovanie {
    fn stratove(koder: &str, kbps: u32) -> Self {
        Kodovanie {
            koder: koder.into(),
            kbps: Some(kbps),
            vzorky: None,
        }
    }

    fn bezstratove(koder: &str, vzorky: Option<&'static str>) -> Self {
        Kodovanie {
            koder: koder.into(),
            kbps: None,
            vzorky,
        }
    }

    pub fn meno(&self) -> String {
        match self.koder.as_str() {
            "libopus" => "Opus".into(),
            "libmp3lame" => "MP3".into(),
            "libvorbis" => "Vorbis".into(),
            k => meno_kodeku(k),
        }
    }

    /// „AC-3 448 kb/s“, „FLAC bezstratovo“.
    pub fn popis(&self) -> String {
        match self.kbps {
            Some(b) => format!("{} {b} kb/s", self.meno()),
            None => format!("{} bezstratovo", self.meno()),
        }
    }
}

/// Udrží formát súboru (pre `-f`) zvuk z tohto kodéra?
fn pasuje(format: &str, koder: &str) -> bool {
    match format {
        "mp4" => matches!(koder, "aac" | "ac3" | "eac3" | "libmp3lame" | "alac"),
        "mp3" => koder == "libmp3lame",
        "flac" => koder == "flac",
        "wav" => koder.starts_with("pcm_"),
        "ogg" => matches!(koder, "libvorbis" | "libopus" | "flac"),
        "opus" => koder == "libopus",
        _ => true,
    }
}

/// Kodek zvuku s upravenou hlasitosťou: ostane pôvodný, ak ho FFmpeg vie dobre zakódovať a
/// výsledok ho udrží (AAC, AC-3, E-AC-3, MP3; pri profile „Len hlasitosť“ aj Opus, Vorbis, FLAC,
/// ALAC a PCM). Bitová rýchlosť aspoň ako originál. DTS sa zmení na AC-3, TrueHD na FLAC,
/// ostatné na AAC.
pub fn kodovanie_hlasitosti(s: &Stopa, format: &str, volny: bool, kodery: &Kodery) -> Kodovanie {
    let ch = s.kanaly.max(1);
    let viackanalovy = ch > 2;
    let rychlost = |zaklad: u32, strop: u32| s.kbps.max(zaklad).min(strop);
    let mp4 = format == "mp4";
    let bezstratove_vzorky = |planarne: bool| -> Option<&'static str> {
        let s16 = s.vzorky.starts_with("s16") || s.vzorky.starts_with("u8");
        Some(match (s16, planarne) {
            (true, false) => "s16",
            (false, false) => "s32",
            (true, true) => "s16p",
            (false, true) => "s32p",
        })
    };
    let aac = || Kodovanie::stratove("aac", rychlost(aac_kbps(ch), 512));
    match s.kodek.as_str() {
        "aac" => aac(),
        "ac3" if ch <= 6 => {
            Kodovanie::stratove("ac3", rychlost(if viackanalovy { 448 } else { 192 }, 640))
        }
        "eac3" if ch <= 6 => {
            Kodovanie::stratove("eac3", rychlost(if viackanalovy { 640 } else { 256 }, 1024))
        }
        "mp3" if kodery.mp3 && ch <= 2 => Kodovanie::stratove("libmp3lame", rychlost(192, 320)),
        "opus" if volny && kodery.opus && !mp4 => Kodovanie::stratove(
            "libopus",
            rychlost(if viackanalovy { 48 * ch } else { 128 }, 512),
        ),
        "vorbis" if volny && kodery.vorbis && !mp4 => Kodovanie::stratove(
            "libvorbis",
            rychlost(if viackanalovy { 64 * ch } else { 192 }, 500),
        ),
        "flac" if volny && !mp4 => Kodovanie::bezstratove("flac", bezstratove_vzorky(false)),
        "alac" if volny && (mp4 || format == "matroska") => {
            Kodovanie::bezstratove("alac", bezstratove_vzorky(true))
        }
        k if volny && k.starts_with("pcm_") && !mp4 => Kodovanie::bezstratove(k, None),
        "truehd" | "mlp" if volny && !mp4 => {
            Kodovanie::bezstratove("flac", bezstratove_vzorky(false))
        }
        "dts" if volny && !mp4 && ch <= 6 => Kodovanie::stratove("ac3", 640),
        _ => aac(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Kodek {
    H264,
    Hevc,
}

impl Kodek {
    fn meno(self) -> &'static str {
        match self {
            Kodek::H264 => "H.264",
            Kodek::Hevc => "HEVC",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Akcia {
    Kopia,
    /// prekódovať obraz
    Obraz(Kodek),
    /// prekódovať zvuk na AAC s touto bitovou rýchlosťou (kb/s)
    Zvuk(u32),
    /// upraviť hlasitosť zvuku a zakódovať ho takto
    Hlasitost(Kodovanie),
    /// previesť textové titulky („mov_text“ do MP4, „srt“ do MKV)
    Titulky(&'static str),
    /// stopa sa do výsledku nedá – prečo
    Vynechat(&'static str),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// „mp4“, „matroska“; pri profile „Len hlasitosť“ aj „mp3“, „flac“, „wav“, „ogg“, „opus“
    /// (pre `-f`)
    pub format: &'static str,
    /// prípona výsledku
    pub pripona: &'static str,
    pub stopy: Vec<(Stopa, Akcia)>,
    /// cieľová hlasitosť zvuku (LUFS)
    pub hlasitost: Option<f64>,
    /// profil „Len hlasitosť“: keď niet čo upraviť, súbor sa nechá tak (ani formát sa nemení)
    pub len_hlasitost: bool,
}

const ZVUK_OK: [&str; 4] = ["aac", "mp3", "ac3", "eac3"];
const OBRAZ_DO_MP4: [&str; 7] = ["h264", "hevc", "av1", "vp9", "mpeg4", "mjpeg", "png"];
const TEXT_TITULKY: [&str; 6] = ["subrip", "ass", "ssa", "webvtt", "mov_text", "text"];

impl Plan {
    /// Prekóduje sa obraz (pomalá časť)?
    pub fn obraz(&self) -> bool {
        self.stopy.iter().any(|(_, a)| matches!(a, Akcia::Obraz(_)))
    }

    /// Netreba nič robiť: všetko sa kopíruje a formát súboru ostáva.
    pub fn netreba(&self, pripona_zdroja: &str) -> bool {
        let rovnaky = self.len_hlasitost
            || self.pripona == pripona_zdroja
            || (self.pripona == "mp4" && pripona_zdroja == "m4v");
        rovnaky && self.stopy.iter().all(|(_, a)| *a == Akcia::Kopia)
    }

    /// Upraví sa hlasitosť niektorej stopy?
    pub fn upravuje_hlasitost(&self) -> bool {
        self.stopy
            .iter()
            .any(|(_, a)| matches!(a, Akcia::Hlasitost(_)))
    }

    /// Stopy výsledku: (poradie v origináli, poradie vo výsledku, akcia).
    pub fn vystupne_stopy(&self) -> Vec<(usize, usize, &Akcia)> {
        self.stopy
            .iter()
            .filter(|(_, a)| !matches!(a, Akcia::Vynechat(_)))
            .enumerate()
            .map(|(o, (s, a))| (s.index, o, a))
            .collect()
    }

    /// Čo sa stane so stopami – pre človeka.
    pub fn popis(&self) -> Vec<String> {
        self.stopy
            .iter()
            .map(|(s, a)| {
                let co = match s.druh.as_str() {
                    "video" if s.obrazok => "obrázok súboru",
                    "video" => "obraz",
                    "zvuk" => "zvuk",
                    "titulky" => "titulky",
                    "priloha" => "príloha",
                    _ => "stopa",
                };
                let p = popis_stopy(s);
                match a {
                    Akcia::Kopia => format!("{co} {p} – bez zmeny"),
                    Akcia::Obraz(k) => format!("{co} {p} → {}", k.meno()),
                    Akcia::Zvuk(b) => format!("{co} {p} → AAC {b} kb/s"),
                    Akcia::Hlasitost(k) => format!(
                        "{co} {p} → hlasitosť {} LUFS, {}",
                        lufs(self.hlasitost.unwrap_or(CIEL_PREDVOLENY)),
                        k.popis()
                    ),
                    Akcia::Titulky("mov_text") => format!("{co} {p} → text MP4"),
                    Akcia::Titulky(_) => format!("{co} {p} → SRT"),
                    Akcia::Vynechat(preco) => format!("{co} {p} – vynechané ({preco})"),
                }
            })
            .collect()
    }
}

/// Bitová rýchlosť AAC podľa počtu kanálov (stereo 192 kb/s, 5.1 384 kb/s).
fn aac_kbps(kanaly: u32) -> u32 {
    match kanaly {
        0..=2 => 192,
        k => (k * 64).min(512),
    }
}

/// Formát výsledku profilu „Len hlasitosť“: ostane formát originálu; čo Kometa nezapíše
/// (AVI, TS, WebM…), uloží do MKV, ktoré udrží všetko.
fn format_originalu(pripona: &str, ma_obraz: bool) -> (&'static str, &'static str) {
    let mp4 = if ma_obraz { "mp4" } else { "m4a" };
    let mkv = if ma_obraz { "mkv" } else { "mka" };
    match pripona {
        "mp4" | "m4v" | "mov" | "3gp" | "m4a" | "aac" | "wma" => ("mp4", mp4),
        "mp3" if !ma_obraz => ("mp3", "mp3"),
        "flac" if !ma_obraz => ("flac", "flac"),
        "wav" if !ma_obraz => ("wav", "wav"),
        "ogg" if !ma_obraz => ("ogg", "ogg"),
        "oga" if !ma_obraz => ("ogg", "oga"),
        "opus" if !ma_obraz => ("opus", "opus"),
        _ => ("matroska", mkv),
    }
}

/// Plán profilu „Len hlasitosť“: všetko sa skopíruje, hlasitosť pridá [`s_hlasitostou`].
fn naplanuj_len_hlasitost(r: &Rozbor, pripona_zdroja: &str) -> Plan {
    let ma_obraz = r.stopy.iter().any(|s| s.druh == "video" && !s.obrazok);
    let (format, pripona) = format_originalu(pripona_zdroja, ma_obraz);
    let mp4 = format == "mp4";
    let mkv = format == "matroska";
    let stopy = r
        .stopy
        .iter()
        .map(|s| {
            let a = match s.druh.as_str() {
                "video" if s.obrazok => {
                    if matches!(s.kodek.as_str(), "mjpeg" | "png")
                        && matches!(format, "mp4" | "matroska" | "mp3" | "flac")
                    {
                        Akcia::Kopia
                    } else {
                        Akcia::Vynechat("obal tento formát neudrží")
                    }
                }
                "video" | "zvuk" => Akcia::Kopia,
                "titulky" if mp4 => {
                    if s.kodek == "mov_text" {
                        Akcia::Kopia
                    } else if TEXT_TITULKY.contains(&s.kodek.as_str()) {
                        Akcia::Titulky("mov_text")
                    } else {
                        Akcia::Vynechat("titulky ako obrázky MP4 neudrží")
                    }
                }
                "titulky" if mkv && s.kodek == "mov_text" => Akcia::Titulky("srt"),
                "titulky" | "priloha" if mkv => Akcia::Kopia,
                "titulky" => Akcia::Vynechat("titulky tento formát neudrží"),
                "priloha" => Akcia::Vynechat("prílohy tento formát neudrží"),
                _ => Akcia::Vynechat("neznáma stopa"),
            };
            (s.clone(), a)
        })
        .collect();
    Plan {
        format,
        pripona,
        stopy,
        hlasitost: None,
        len_hlasitost: true,
    }
}

/// Zvukové stopy plánu dostanú úpravu hlasitosti na `ciel` (LUFS). Formát, ktorý by nový kodek
/// neudržal (napr. MP3 bez kodéra LAME), sa zmení na M4A s AAC.
pub fn s_hlasitostou(mut plan: Plan, ciel: f64, kodery: &Kodery) -> Plan {
    let volny = plan.len_hlasitost;
    plan.hlasitost = Some(ciel);
    let nastav = |plan: &mut Plan| {
        let format = plan.format;
        for (s, a) in plan.stopy.iter_mut() {
            if s.druh == "zvuk" && !matches!(a, Akcia::Vynechat(_)) {
                *a = Akcia::Hlasitost(kodovanie_hlasitosti(s, format, volny, kodery));
            }
        }
    };
    nastav(&mut plan);
    let zlyhava = plan.stopy.iter().any(|(_, a)| match a {
        Akcia::Hlasitost(k) => !pasuje(plan.format, &k.koder),
        _ => false,
    });
    if zlyhava {
        plan.format = "mp4";
        plan.pripona = "m4a";
        nastav(&mut plan);
    }
    plan
}

/// Plán podľa všetkých volieb (profil aj hlasitosť).
pub fn naplanuj_volby(r: &Rozbor, volby: &Volby, pripona_zdroja: &str, kodery: &Kodery) -> Plan {
    let plan = naplanuj(r, &volby.profil, pripona_zdroja);
    match volby.ciel_hlasitosti() {
        Some(c) => s_hlasitostou(plan, c, kodery),
        None => plan,
    }
}

/// Plán konverzie súboru pre zvolený profil (bez úpravy hlasitosti).
pub fn naplanuj(r: &Rozbor, profil: &str, pripona_zdroja: &str) -> Plan {
    let pripona_zdroja = pripona_zdroja.to_ascii_lowercase();
    if profil == "hlasitost" {
        return naplanuj_len_hlasitost(r, &pripona_zdroja);
    }
    let ma_obraz = r.stopy.iter().any(|s| s.druh == "video" && !s.obrazok);
    let mp4_zdroj = matches!(
        pripona_zdroja.as_str(),
        "mp4" | "m4v" | "mov" | "m4a" | "3gp"
    );
    // MP4 pre TV; inak formát podľa originálu (MP4 ostane MP4, ostatné MKV)
    let mut mp4 = profil == "tv" || mp4_zdroj;
    if profil != "tv" && mp4 {
        // obraz, ktorý MP4 neudrží (napr. VP8, Theora), si vynúti MKV
        mp4 = r.stopy.iter().all(|s| {
            s.druh != "video" || OBRAZ_DO_MP4.contains(&s.kodek.as_str()) || profil == "hevc"
        });
    }
    let stopy = r
        .stopy
        .iter()
        .map(|s| {
            let a = match s.druh.as_str() {
                "video" if s.obrazok => {
                    if matches!(s.kodek.as_str(), "mjpeg" | "png") {
                        Akcia::Kopia
                    } else {
                        Akcia::Vynechat("neznámy obrázok")
                    }
                }
                "video" => match profil {
                    "hevc" if s.kodek == "hevc" => Akcia::Kopia,
                    "hevc" => Akcia::Obraz(Kodek::Hevc),
                    "zvuk" => Akcia::Kopia,
                    // TV: H.264 8-bit (10-bit H.264 väčšina televízorov neprehrá)
                    _ if s.kodek == "h264" && s.hlbka <= 8 => Akcia::Kopia,
                    _ => Akcia::Obraz(Kodek::H264),
                },
                "zvuk" if ZVUK_OK.contains(&s.kodek.as_str()) => Akcia::Kopia,
                "zvuk" => Akcia::Zvuk(aac_kbps(s.kanaly)),
                "titulky" if mp4 => {
                    if TEXT_TITULKY.contains(&s.kodek.as_str()) {
                        if s.kodek == "mov_text" {
                            Akcia::Kopia
                        } else {
                            Akcia::Titulky("mov_text")
                        }
                    } else {
                        Akcia::Vynechat("titulky ako obrázky MP4 neudrží")
                    }
                }
                "titulky" if s.kodek == "mov_text" => Akcia::Titulky("srt"),
                "titulky" => Akcia::Kopia,
                "priloha" if mp4 => Akcia::Vynechat("prílohy MP4 neudrží"),
                "priloha" => Akcia::Kopia,
                _ => Akcia::Vynechat("neznáma stopa"),
            };
            (s.clone(), a)
        })
        .collect();
    let (format, pripona) = match (mp4, ma_obraz) {
        (true, true) => ("mp4", "mp4"),
        (true, false) => ("mp4", "m4a"),
        (false, true) => ("matroska", "mkv"),
        (false, false) => ("matroska", "mka"),
    };
    Plan {
        format,
        pripona,
        stopy,
        hlasitost: None,
        len_hlasitost: false,
    }
}

// ---------------------------------------------------------------------------------------------
// Kódovače: grafická karta alebo procesor
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Akcelerator {
    /// „nvenc“, „qsv“, „amf“, „videotoolbox“, „procesor“
    pub druh: &'static str,
    pub nazov: &'static str,
}

pub const PROCESOR: Akcelerator = Akcelerator {
    druh: "procesor",
    nazov: "procesor",
};

const KANDIDATI: [Akcelerator; 4] = [
    Akcelerator {
        druh: "nvenc",
        nazov: "grafická karta NVIDIA (NVENC)",
    },
    Akcelerator {
        druh: "qsv",
        nazov: "grafika Intel (Quick Sync)",
    },
    Akcelerator {
        druh: "amf",
        nazov: "grafická karta AMD (AMF)",
    },
    Akcelerator {
        druh: "videotoolbox",
        nazov: "Apple VideoToolbox",
    },
];

pub(crate) fn ffmpeg_prikaz(ff: &Path) -> tokio::process::Command {
    let mut c = tokio::process::Command::new(ff);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000); // bez okna konzoly
    c.stdin(std::process::Stdio::null()).kill_on_drop(true);
    c
}

/// Ktorá grafická karta naozaj kóduje: FFmpeg musí kodér poznať a skúšobné zakódovanie pár
/// snímok musí prejsť (kodér v zostavení ešte neznamená, že je v počítači aj karta).
pub async fn zisti_akcelerator(ff: &Path) -> Akcelerator {
    if let Ok(v) = std::env::var("KOMETA_AKCELERATOR") {
        return KANDIDATI
            .into_iter()
            .find(|k| k.druh == v)
            .unwrap_or(PROCESOR);
    }
    let Ok(o) = ffmpeg_prikaz(ff)
        .args(["-hide_banner", "-encoders"])
        .output()
        .await
    else {
        return PROCESOR;
    };
    let zoznam = String::from_utf8_lossy(&o.stdout).to_string();
    for k in KANDIDATI {
        let h264 = format!("h264_{}", k.druh);
        if !zoznam.contains(&format!(" {h264} ")) {
            continue;
        }
        let skuska = ffmpeg_prikaz(ff)
            .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i"])
            .arg("color=c=black:s=640x360:r=25")
            .args([
                "-frames:v",
                "5",
                "-pix_fmt",
                "nv12",
                "-c:v",
                &h264,
                "-f",
                "null",
                "-",
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        if let Ok(Ok(s)) = tokio::time::timeout(Duration::from_secs(20), skuska).await {
            if s.success() {
                return k;
            }
        }
    }
    PROCESOR
}

/// Úroveň kvality: 0 vysoká, 1 vyrovnaná, 2 menší súbor.
fn uroven(kvalita: &str) -> u32 {
    match kvalita {
        "vyrovnana" => 1,
        "mensia" => 2,
        _ => 0,
    }
}

/// Parametre kódovača obrazu pre výstupnú stopu `o`.
pub fn kodovac(
    a: Akcelerator,
    k: Kodek,
    kvalita: &str,
    hlbka10: bool,
    mp4: bool,
    o: usize,
) -> Vec<String> {
    let u = uroven(kvalita);
    let s = |x: &str| format!("{x}:{o}");
    let mut v: Vec<String> = vec![];
    let mut daj = |a: &str, b: String| {
        v.push(a.to_string());
        v.push(b);
    };
    // 10-bit len pri HEVC (H.264 10-bit väčšina zariadení neprehrá)
    let desat = hlbka10 && k == Kodek::Hevc;
    match a.druh {
        "procesor" => {
            let (meno, crf) = match k {
                Kodek::H264 => ("libx264", 19 + 3 * u),
                Kodek::Hevc => ("libx265", 21 + 3 * u),
            };
            daj(&s("-c"), meno.into());
            // „faster“: veľmi blízko pomalým nastaveniam, ale niekoľkokrát rýchlejšie
            daj(&s("-preset"), "faster".into());
            daj(&s("-crf"), crf.to_string());
            daj(
                &s("-pix_fmt"),
                if desat { "yuv420p10le" } else { "yuv420p" }.into(),
            );
            if k == Kodek::Hevc {
                daj(&s("-x265-params"), "log-level=error".into());
            }
        }
        druh => {
            let kodek = format!(
                "{}_{druh}",
                match k {
                    Kodek::H264 => "h264",
                    Kodek::Hevc => "hevc",
                }
            );
            daj(&s("-c"), kodek);
            let q = match k {
                Kodek::H264 => 19 + 4 * u,
                Kodek::Hevc => 21 + 4 * u,
            };
            match druh {
                "nvenc" => {
                    daj(&s("-preset"), "p5".into());
                    daj(&s("-tune"), "hq".into());
                    daj(&s("-rc"), "vbr".into());
                    daj(&s("-cq"), q.to_string());
                    daj(&s("-b"), "0".into());
                    daj(&s("-spatial-aq"), "1".into());
                    daj(&s("-rc-lookahead"), "20".into());
                }
                "qsv" => {
                    daj(&s("-preset"), "medium".into());
                    daj(&s("-global_quality"), q.to_string());
                }
                "amf" => {
                    daj(&s("-quality"), "quality".into());
                    daj(&s("-rc"), "cqp".into());
                    daj(&s("-qp_i"), (q - 1).to_string());
                    daj(&s("-qp_p"), (q + 1).to_string());
                    if k == Kodek::H264 {
                        daj(&s("-qp_b"), (q + 3).to_string());
                    }
                }
                _ => {
                    // VideoToolbox: stála kvalita 0–100
                    daj(&s("-q"), (66 - 7 * u as i32).to_string());
                }
            }
            daj(&s("-pix_fmt"), if desat { "p010le" } else { "nv12" }.into());
        }
    }
    if k == Kodek::Hevc && mp4 {
        // značka, s ktorou HEVC v MP4 prehrá aj Apple a väčšina televízorov
        daj(&s("-tag"), "hvc1".into());
    }
    v
}

/// Argumenty FFmpeg pre celú konverziu (bez cesty k programu).
pub fn argumenty(
    zdroj: &Path,
    ciel: &Path,
    plan: &Plan,
    volby: &Volby,
    a: Akcelerator,
    upravy: &[Uprava],
) -> Vec<std::ffi::OsString> {
    let mut v: Vec<std::ffi::OsString> = vec![];
    let mut daj = |x: &str| v.push(x.into());
    for x in ["-hide_banner", "-nostdin", "-y", "-loglevel", "error"] {
        daj(x);
    }
    if plan.obraz() && a.druh != "procesor" {
        // aj dekódovanie (napr. AV1) grafickou kartou, keď to vie; inak FFmpeg dekóduje sám
        daj("-hwaccel");
        daj("auto");
    }
    v.push("-i".into());
    v.push(zdroj.as_os_str().to_owned());
    let mut daj = |x: &str| v.push(x.into());
    daj("-map_metadata");
    daj("0");
    daj("-map_chapters");
    daj("0");
    let mp4 = plan.format == "mp4";
    let mut o = 0usize;
    let mut zvysok: Vec<String> = vec![];
    for (s, akcia) in &plan.stopy {
        if matches!(akcia, Akcia::Vynechat(_)) {
            continue;
        }
        zvysok.push("-map".into());
        zvysok.push(format!("0:{}", s.index));
        match akcia {
            Akcia::Kopia => zvysok.extend([format!("-c:{o}"), "copy".into()]),
            Akcia::Obraz(k) => zvysok.extend(kodovac(a, *k, &volby.kvalita, s.hlbka > 8, mp4, o)),
            Akcia::Zvuk(b) => zvysok.extend([
                format!("-c:{o}"),
                "aac".into(),
                format!("-b:{o}"),
                format!("{b}k"),
            ]),
            Akcia::Hlasitost(k) => {
                zvysok.extend([format!("-c:{o}"), k.koder.clone()]);
                if let Some(b) = k.kbps {
                    zvysok.extend([format!("-b:{o}"), format!("{b}k")]);
                }
                if let Some(f) = k.vzorky {
                    zvysok.extend([format!("-sample_fmt:{o}"), f.to_string()]);
                }
                if let Some(u) = upravy
                    .iter()
                    .find(|u| u.index == s.index && u.bez_zmeny.is_none())
                {
                    zvysok.extend([format!("-filter:{o}"), u.filter()]);
                }
            }
            Akcia::Titulky(k) => zvysok.extend([format!("-c:{o}"), k.to_string()]),
            Akcia::Vynechat(_) => {}
        }
        o += 1;
    }
    for x in &zvysok {
        daj(x);
    }
    if mp4 {
        daj("-movflags");
        daj("+faststart");
    }
    for x in [
        "-max_muxing_queue_size",
        "4096",
        "-progress",
        "pipe:1",
        "-nostats",
        "-f",
        plan.format,
    ] {
        daj(x);
    }
    v.push(ciel.as_os_str().to_owned());
    v
}

// ---------------------------------------------------------------------------------------------
// Súbory a ciele
// ---------------------------------------------------------------------------------------------

pub fn je_media(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| PRIPONY.contains(&e.to_ascii_lowercase().as_str()))
        && !p
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with('.'))
}

/// Súbory na konverziu: vybraté súbory a obsah priečinkov (s podpriečinkami, ak `rekurzivne`).
/// Ku každému aj koreň – priečinok, od ktorého sa zachová štruktúra pri ukladaní inam.
pub fn najdi_subory(cesty: &[PathBuf], rekurzivne: bool) -> Vec<(PathBuf, PathBuf)> {
    najdi_subory_podla(cesty, rekurzivne, je_media)
}

/// [`najdi_subory`] pre súbory, ktoré vyberie `je_media`.
pub(crate) fn najdi_subory_podla(
    cesty: &[PathBuf],
    rekurzivne: bool,
    je_media: fn(&Path) -> bool,
) -> Vec<(PathBuf, PathBuf)> {
    let mut out: Vec<(PathBuf, PathBuf)> = vec![];
    for c in cesty {
        if c.is_file() {
            if je_media(c) {
                let koren = c.parent().map(Path::to_path_buf).unwrap_or_default();
                out.push((c.clone(), koren));
            }
        } else if c.is_dir() {
            let mut zasobnik = vec![c.clone()];
            while let Some(d) = zasobnik.pop() {
                let Ok(rd) = std::fs::read_dir(&d) else {
                    continue;
                };
                let mut polozky: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
                polozky.sort();
                for p in polozky.into_iter().rev() {
                    if p.is_dir() {
                        let skryty = p
                            .file_name()
                            .is_some_and(|n| n.to_string_lossy().starts_with('.'));
                        if rekurzivne && !skryty {
                            zasobnik.push(p);
                        }
                    } else if je_media(&p) {
                        out.push((p, c.clone()));
                    }
                }
                if out.len() >= NAJVIAC_SUBOROV {
                    break;
                }
            }
        }
        if out.len() >= NAJVIAC_SUBOROV {
            break;
        }
    }
    // poradie ako v správcovi súborov, bez dvojíc
    let mut videne = std::collections::HashSet::new();
    out.retain(|(p, _)| videne.insert(p.clone()));
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out.truncate(NAJVIAC_SUBOROV);
    out
}

/// Kam uložiť výsledok: vedľa originálu, alebo do priečinka pre konverzie `vystup` (vlastného,
/// oddeleného od stiahnutých súborov) s rovnakou štruktúrou priečinkov ako zdroj – od vybraného
/// priečinka („Seriál/S01/E01.mkv“), pri samostatnom súbore od jeho priečinka. Rovnaký názov
/// ako originál (alebo existujúci súbor) dostane „(konverzia)“.
pub fn ciel(zdroj: &Path, koren: &Path, pripona: &str, volby: &Volby, vystup: &Path) -> PathBuf {
    ciel_so_strukturou(
        zdroj,
        koren,
        pripona,
        volby.kam == "priecinok",
        vystup,
        &|_| false,
    )
}

/// Priečinok výsledku: vedľa originálu, alebo v priečinku `vystup` so štruktúrou zdroja od
/// priečinka nad koreňom (vybraný priečinok sa zachová ako prvý stupeň).
pub(crate) fn priecinok_so_strukturou(
    zdroj: &Path,
    koren: &Path,
    do_priecinka: bool,
    vystup: &Path,
) -> PathBuf {
    if do_priecinka {
        let nad = koren.parent().unwrap_or(koren);
        let rel = zdroj
            .parent()
            .and_then(|p| p.strip_prefix(nad).ok())
            .map(Path::to_path_buf)
            .unwrap_or_default();
        vystup.join(rel)
    } else {
        zdroj.parent().map(Path::to_path_buf).unwrap_or_default()
    }
}

/// [`ciel`] s ďalšími obsadenými menami (`obsadene`) – súbory, ktoré dostanú iné úlohy tej istej
/// dávky, ešte nie sú na disku.
pub(crate) fn ciel_so_strukturou(
    zdroj: &Path,
    koren: &Path,
    pripona: &str,
    do_priecinka: bool,
    vystup: &Path,
    obsadene: &dyn Fn(&Path) -> bool,
) -> PathBuf {
    let priecinok = priecinok_so_strukturou(zdroj, koren, do_priecinka, vystup);
    let kmen = zdroj
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "video".into());
    let volny = |c: &Path| c != zdroj && !c.exists() && !obsadene(c);
    let c = priecinok.join(format!("{kmen}.{pripona}"));
    if volny(&c) {
        return c;
    }
    (1..)
        .map(|i| {
            let k = if i == 1 {
                "(konverzia)".to_string()
            } else {
                format!("(konverzia {i})")
            };
            priecinok.join(format!("{kmen} {k}.{pripona}"))
        })
        .find(|c| volny(c))
        .unwrap()
}

fn ffprobe(ff: &Path) -> Option<PathBuf> {
    let meno = if cfg!(windows) {
        "ffprobe.exe"
    } else {
        "ffprobe"
    };
    let vedla = ff.with_file_name(meno);
    if vedla.is_file() {
        return Some(vedla);
    }
    super::nastroje::v_ceste("ffprobe")
}

/// Rozbor súboru cez ffprobe.
pub async fn rozober(ff: &Path, subor: &Path) -> Result<Rozbor, String> {
    let probe =
        ffprobe(ff).ok_or("Chýba ffprobe (patrí k FFmpeg) – doinštaluj FFmpeg v Nastaveniach.")?;
    let mut c = ffmpeg_prikaz(&probe);
    c.args([
        "-v",
        "error",
        "-print_format",
        "json",
        "-show_format",
        "-show_streams",
    ])
    .arg(subor);
    let o = tokio::time::timeout(Duration::from_secs(60), c.output())
        .await
        .map_err(|_| "Rozbor súboru trval priveľmi dlho.".to_string())?
        .map_err(|e| format!("ffprobe sa nespustil: {e}"))?;
    if !o.status.success() {
        let e = String::from_utf8_lossy(&o.stderr);
        let e = e.lines().last().unwrap_or("").trim().to_string();
        return Err(if e.is_empty() {
            "Súbor sa nedá prečítať (nie je to video ani zvuk?).".into()
        } else {
            format!("Súbor sa nedá prečítať: {e}")
        });
    }
    let v: Value = serde_json::from_slice(&o.stdout).map_err(|e| e.to_string())?;
    let r = rozbor_z_ffprobe(&v);
    if !r
        .stopy
        .iter()
        .any(|s| s.druh == "video" || s.druh == "zvuk")
    {
        return Err("V súbore nie je obraz ani zvuk.".into());
    }
    Ok(r)
}

// ---------------------------------------------------------------------------------------------
// Úlohy konverzie (front)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct Uloha {
    pub id: String,
    pub zdroj: PathBuf,
    #[serde(skip)]
    pub koren: PathBuf,
    #[serde(skip)]
    pub volby: Volby,
    /// „caka“, „bezi“, „hotovo“, „preskocene“, „chyba“, „zrusene“
    pub stav: String,
    pub podiel: f64,
    /// koľkonásobok reálneho času (2.5 = 2,5× rýchlejšie ako prehrávanie)
    pub rychlost: Option<f64>,
    pub zostava: Option<f64>,
    pub text: String,
    pub ciel: Option<PathBuf>,
    pub kodovac: String,
    pub velkost_pred: u64,
    pub velkost_po: Option<u64>,
    pub trvalo: Option<f64>,
    /// súbory pridané naraz s voľbou „celý výber spolu“ – hlasitosť sa im upraví spoločne
    #[serde(skip)]
    pub skupina: Option<String>,
    /// úpravy hlasitosti vypočítané vopred (pri celom výbere spolu)
    #[serde(skip)]
    pub upravy: Option<Vec<Uprava>>,
    /// hlasitosť zvukových stôp pred a po
    pub hlasitost: Vec<HlasitostStopy>,
}

/// Hlasitosť jednej zvukovej stopy v prehľade.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HlasitostStopy {
    /// jazyk alebo „stopa N“
    pub nazov: String,
    /// LUFS pred úpravou
    pub pred: Option<f64>,
    /// LUFS výsledku (zmerané na hotovom súbore)
    pub po: Option<f64>,
    /// skutočná špička výsledku (dBTP)
    pub spicka: Option<f64>,
    /// o koľko dB obmedzovač stiahol najhlasnejšie miesta
    pub obmedzenie: f64,
    /// cieľ sa mierne znížil, aby sa zvuk neskreslil
    pub znizeny: bool,
    /// stopa ostala bez zmeny – „sedí“ alebo „ticho“
    pub bez_zmeny: Option<&'static str>,
}

fn na_desatiny(x: f64) -> Option<f64> {
    x.is_finite().then_some((x * 10.0).round() / 10.0)
}

impl HlasitostStopy {
    fn z_upravy(u: &Uprava, vysledok: Option<&Meranie>) -> Self {
        let zmena = u.bez_zmeny.is_none();
        HlasitostStopy {
            nazov: u.nazov.clone(),
            pred: na_desatiny(u.pred.i),
            po: vysledok.and_then(|m| na_desatiny(m.i)),
            spicka: vysledok.and_then(|m| na_desatiny(m.tp)),
            obmedzenie: if zmena {
                na_desatiny(u.obmedzenie).unwrap_or(0.0)
            } else {
                0.0
            },
            znizeny: zmena && u.znizeny,
            bez_zmeny: u.bez_zmeny,
        }
    }
}

#[derive(Default)]
pub struct Konverzie {
    pub ulohy: Vec<Uloha>,
    bezi: Option<(String, CancellationToken)>,
    pracovnik: bool,
    rozbory: HashMap<PathBuf, (Odtlacok, Rozbor)>,
    pub akcelerator: Option<Akcelerator>,
    kodery: Option<Kodery>,
}

impl Konverzie {
    pub fn pre_okno(&self) -> Value {
        let ulohy: Vec<Value> = self
            .ulohy
            .iter()
            .map(|u| {
                json!({
                    "id": u.id, "stav": u.stav, "podiel": u.podiel, "rychlost": u.rychlost,
                    "zostava": u.zostava, "text": u.text, "kodovac": u.kodovac,
                    "nazov": u.zdroj.file_name().map(|n| n.to_string_lossy().into_owned()),
                    "zdroj": u.zdroj,
                    "ciel": u.ciel,
                    "velkost_pred": u.velkost_pred, "velkost_po": u.velkost_po, "trvalo": u.trvalo,
                    "hlasitost": u.hlasitost,
                })
            })
            .collect();
        json!({ "ulohy": ulohy, "akcelerator": self.akcelerator.map(|a| a.nazov) })
    }
}

/// Veľkosť, čas zmeny a počet nahradení súboru Kometou (výmena titulkov čas súboru nemení).
pub(crate) type Odtlacok = (u64, Option<SystemTime>, u64);

pub(crate) fn odtlacok(p: &Path) -> Odtlacok {
    let n = super::spracovanie::titulky::nahradenie::pocet_zmien(p);
    std::fs::metadata(p)
        .map(|m| (m.len(), m.modified().ok(), n))
        .unwrap_or((0, None, n))
}

/// Rozbor zo zapamätaných (kým sa súbor nezmenil), inak ffprobe.
pub async fn rozbor(v: &Vnutro, ff: &Path, subor: &Path) -> Result<Rozbor, String> {
    let o = odtlacok(subor);
    if let Some((d, r)) = v.konverzia.lock().unwrap().rozbory.get(subor) {
        if *d == o {
            return Ok(r.clone());
        }
    }
    let r = rozober(ff, subor).await?;
    let mut k = v.konverzia.lock().unwrap();
    if k.rozbory.len() > 20_000 {
        k.rozbory.clear();
    }
    k.rozbory.insert(subor.to_path_buf(), (o, r.clone()));
    Ok(r)
}

/// Kodéry zvuku, ktoré má FFmpeg (zistia sa raz).
pub async fn kodery(v: &Vnutro, ff: &Path) -> Kodery {
    if let Some(k) = v.konverzia.lock().unwrap().kodery {
        return k;
    }
    let k = match ffmpeg_prikaz(ff)
        .args(["-hide_banner", "-encoders"])
        .output()
        .await
    {
        Ok(o) => Kodery::z_vypisu(&String::from_utf8_lossy(&o.stdout)),
        Err(_) => Kodery::default(),
    };
    v.konverzia.lock().unwrap().kodery = Some(k);
    k
}

pub(crate) fn pripona(p: &Path) -> String {
    p.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// Súbory s rozborom a plánom pre okno.
pub async fn pre_okno(v: &Arc<Vnutro>, subory: Vec<(PathBuf, PathBuf)>, volby: &Volby) -> Value {
    use futures_util::StreamExt;
    let Some(ff) = v.nastroje.ffmpeg() else {
        return json!({"ffmpeg": false, "subory": []});
    };
    let kodery = kodery(v, &ff).await;
    let vystup = v.priecinok_konverzie();
    let vysledky: Vec<Value> = futures_util::stream::iter(subory)
        .map(|(subor, koren)| {
            let ff = ff.clone();
            let v = v.clone();
            let vystup = vystup.clone();
            async move {
                let velkost = odtlacok(&subor).0;
                let nazov = subor
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let priecinok = subor
                    .parent()
                    .and_then(|p| p.strip_prefix(koren.parent().unwrap_or(&koren)).ok())
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                match rozbor(&v, &ff, &subor).await {
                    Ok(r) => {
                        let plan = naplanuj_volby(&r, volby, &pripona(&subor), &kodery);
                        let netreba = plan.netreba(&pripona(&subor));
                        let obraz: Vec<String> = r
                            .stopy
                            .iter()
                            .filter(|s| s.druh == "video" && !s.obrazok)
                            .map(popis_stopy)
                            .collect();
                        let zvuk: Vec<String> = r
                            .stopy
                            .iter()
                            .filter(|s| s.druh == "zvuk")
                            .map(popis_stopy)
                            .collect();
                        let ciel = (!netreba)
                            .then(|| ciel(&subor, &koren, plan.pripona, volby, &vystup));
                        json!({
                            "cesta": subor, "koren": koren, "nazov": nazov, "priecinok": priecinok,
                            "velkost": velkost, "trvanie": r.trvanie,
                            "obraz": obraz, "zvuk": zvuk,
                            "titulky": r.stopy.iter().filter(|s| s.druh == "titulky").count(),
                            "plan": plan.popis(), "prekodovat_obraz": plan.obraz(), "netreba": netreba,
                            "hlasitost": plan.upravuje_hlasitost(),
                            "ciel": ciel.as_ref().and_then(|c| c.file_name()).map(|n| n.to_string_lossy().into_owned()),
                            "vystup": plan.pripona.to_uppercase(),
                        })
                    }
                    Err(e) => json!({
                        "cesta": subor, "koren": koren, "nazov": nazov, "priecinok": priecinok,
                        "velkost": velkost, "chyba": e,
                    }),
                }
            }
        })
        .buffered(4)
        .collect()
        .await;
    json!({"ffmpeg": true, "subory": vysledky})
}

/// Pridá súbory do konverzie a spustí ju (ak ešte nebeží). Súbory pridané naraz s voľbou
/// „celý výber spolu“ tvoria skupinu so spoločnou úpravou hlasitosti.
pub fn pridaj(v: &Arc<Vnutro>, subory: Vec<(PathBuf, PathBuf)>, volby: &Volby) -> usize {
    let mut k = v.konverzia.lock().unwrap();
    let skupina = volby.spolu().then(super::fronta::nove_id);
    let mut nove: Vec<usize> = vec![];
    for (zdroj, koren) in subory {
        // ten istý súbor, ktorý ešte čaká alebo beží, sa nepridá znova
        if k.ulohy
            .iter()
            .any(|u| u.zdroj == zdroj && matches!(u.stav.as_str(), "caka" | "bezi"))
        {
            continue;
        }
        let velkost_pred = odtlacok(&zdroj).0;
        nove.push(k.ulohy.len());
        k.ulohy.push(Uloha {
            id: super::fronta::nove_id(),
            zdroj,
            koren,
            volby: volby.clone(),
            stav: "caka".into(),
            podiel: 0.0,
            rychlost: None,
            zostava: None,
            text: String::new(),
            ciel: None,
            kodovac: String::new(),
            velkost_pred,
            velkost_po: None,
            trvalo: None,
            skupina: skupina.clone(),
            upravy: None,
            hlasitost: vec![],
        });
    }
    if nove.len() < 2 {
        // jeden súbor „spolu“ je to isté ako „zvlášť“ – a ten sa ešte doladí presnejšie
        for &i in &nove {
            k.ulohy[i].skupina = None;
        }
    }
    let n = nove.len();
    if n > 0 && !k.pracovnik {
        k.pracovnik = true;
        let v2 = v.clone();
        v.rt_spawn(async move { pracuj(v2).await });
    }
    n
}

/// Zruší bežiacu konverziu alebo odstráni čakajúce (podľa id).
pub fn zrus(v: &Vnutro, ids: &[String]) {
    let mut k = v.konverzia.lock().unwrap();
    if let Some((id, t)) = &k.bezi {
        if ids.contains(id) {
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

/// Pri zatváraní Komety: zruší bežiacu aj čakajúce konverzie (FFmpeg sa ukončí, rozpracované
/// súbory sa upracú ako pri „Zrušiť“).
pub fn zastav_vsetko(v: &Vnutro) {
    let ids: Vec<String> = v
        .konverzia
        .lock()
        .unwrap()
        .ulohy
        .iter()
        .map(|u| u.id.clone())
        .collect();
    zrus(v, &ids);
}

/// Beží ešte konverzia (pracovník, ktorý spúšťa FFmpeg)?
pub fn pracuje(v: &Vnutro) -> bool {
    let k = v.konverzia.lock().unwrap();
    k.pracovnik || k.bezi.is_some()
}

/// Odstráni zo zoznamu skončené úlohy (hotové, preskočené, chyby, zrušené).
pub fn vycisti(v: &Vnutro) {
    v.konverzia
        .lock()
        .unwrap()
        .ulohy
        .retain(|u| matches!(u.stav.as_str(), "caka" | "bezi"));
}

fn uprav(v: &Vnutro, id: &str, f: impl FnOnce(&mut Uloha)) {
    if let Some(u) = v
        .konverzia
        .lock()
        .unwrap()
        .ulohy
        .iter_mut()
        .find(|u| u.id == id)
    {
        f(u);
    }
}

fn najdi(v: &Vnutro, id: &str) -> Option<Uloha> {
    v.konverzia
        .lock()
        .unwrap()
        .ulohy
        .iter()
        .find(|u| u.id == id)
        .cloned()
}

async fn pracuj(v: Arc<Vnutro>) {
    loop {
        let dalsia = {
            let mut k = v.konverzia.lock().unwrap();
            match k.ulohy.iter_mut().find(|u| u.stav == "caka") {
                Some(u) => {
                    u.stav = "bezi".into();
                    u.text = "Pripravujem…".into();
                    let t = CancellationToken::new();
                    let u = u.clone();
                    k.bezi = Some((u.id.clone(), t.clone()));
                    Some((u, t))
                }
                None => {
                    k.pracovnik = false;
                    k.bezi = None;
                    None
                }
            }
        };
        let Some((u, t)) = dalsia else {
            return;
        };
        let zaciatok = Instant::now();
        let vysledok = konvertuj(&v, &u, &t).await;
        let trvalo = zaciatok.elapsed().as_secs_f64();
        let meno = u
            .zdroj
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match vysledok {
            Ok(Koniec::Hotovo {
                ciel,
                text,
                hlasitost,
            }) => {
                let po = odtlacok(&ciel).0;
                v.zapis(format!(
                    "🎞 Konverzia: {meno} → {} ({text})",
                    ciel.file_name().unwrap_or_default().to_string_lossy()
                ));
                uprav(&v, &u.id, |x| {
                    x.stav = "hotovo".into();
                    x.podiel = 1.0;
                    x.zostava = None;
                    x.text = text;
                    x.velkost_po = Some(po);
                    x.ciel = Some(ciel);
                    x.trvalo = Some(trvalo);
                    x.hlasitost = hlasitost;
                });
            }
            Ok(Koniec::Netreba { text, hlasitost }) => uprav(&v, &u.id, |x| {
                x.stav = "preskocene".into();
                x.podiel = 0.0;
                x.zostava = None;
                x.text = text;
                x.hlasitost = hlasitost;
            }),
            Err(e) if t.is_cancelled() => {
                let _ = e;
                uprav(&v, &u.id, |x| {
                    x.stav = "zrusene".into();
                    x.text = "Zrušené".into();
                    x.zostava = None;
                })
            }
            Err(e) => {
                v.zapis(format!("✖ Konverzia {meno}: {e}"));
                uprav(&v, &u.id, |x| {
                    x.stav = "chyba".into();
                    x.text = e;
                    x.zostava = None;
                })
            }
        }
        v.konverzia.lock().unwrap().bezi = None;
    }
}

enum Koniec {
    Hotovo {
        ciel: PathBuf,
        text: String,
        hlasitost: Vec<HlasitostStopy>,
    },
    Netreba {
        text: String,
        hlasitost: Vec<HlasitostStopy>,
    },
}

// ---------------------------------------------------------------------------------------------
// Hlasitosť: meranie a výpočet úprav
// ---------------------------------------------------------------------------------------------

/// Zvuková stopa, ktorej sa upraví hlasitosť.
#[derive(Debug, Clone)]
pub struct StopaHlasitosti {
    pub stopa: Stopa,
    /// do prehľadu: jazyk („slk“, druhá slovenská „slk 2“) alebo „stopa N“
    pub nazov: String,
    /// kodér výsledku (podľa neho rezerva pod stropom špičiek)
    pub koder: String,
}

/// Zvukové stopy plánu, ktorým sa upraví hlasitosť. Podľa mena sa pri celom výbere spolu
/// zladia rovnaké stopy všetkých dielov (slovenský dabing so slovenským dabingom).
pub fn stopy_hlasitosti(plan: &Plan) -> Vec<StopaHlasitosti> {
    let zvuk: Vec<&Stopa> = plan
        .stopy
        .iter()
        .filter(|(s, _)| s.druh == "zvuk")
        .map(|(s, _)| s)
        .collect();
    plan.stopy
        .iter()
        .filter_map(|(s, a)| match a {
            Akcia::Hlasitost(k) => Some((s, k)),
            _ => None,
        })
        .map(|(s, k)| {
            let poradie = zvuk.iter().position(|x| x.index == s.index).unwrap_or(0);
            let skor = zvuk[..poradie]
                .iter()
                .filter(|x| x.jazyk == s.jazyk)
                .count();
            let nazov = if s.jazyk.is_empty() {
                format!("stopa {}", poradie + 1)
            } else if skor > 0 {
                format!("{} {}", s.jazyk, skor + 1)
            } else {
                s.jazyk.clone()
            };
            StopaHlasitosti {
                stopa: s.clone(),
                nazov,
                koder: k.koder.clone(),
            }
        })
        .collect()
}

fn nova_uprava(s: &StopaHlasitosti, m: Meranie) -> Uprava {
    Uprava::nova(
        s.stopa.index,
        s.nazov.clone(),
        s.stopa.frekvencia,
        m,
        &s.koder,
    )
}

fn indexy(stopy: &[StopaHlasitosti]) -> Vec<(usize, String)> {
    stopy
        .iter()
        .map(|s| (s.stopa.index, String::new()))
        .collect()
}

/// Zmeria hlasitosť stôp `(poradie stopy, reťazec filtrov pred meraním)` súboru; priebeh hlási
/// do úlohy `id`.
#[allow(clippy::too_many_arguments)]
async fn zmeraj(
    v: &Arc<Vnutro>,
    id: &str,
    t: &CancellationToken,
    ff: &Path,
    subor: &Path,
    stopy: &[(usize, String)],
    trvanie: Option<f64>,
    text: &str,
) -> Result<Vec<Meranie>, String> {
    if stopy.is_empty() {
        return Ok(vec![]);
    }
    let text = text.to_string();
    uprav(v, id, |x| {
        x.text = text;
        x.podiel = 0.0;
        x.rychlost = None;
        x.zostava = None;
        x.kodovac = "meranie hlasitosti (EBU R128)".into();
    });
    let (ok, vypis) = ffmpeg_s_priebehom(
        v,
        id,
        t,
        ff,
        hlasitost::argumenty_merania(subor, stopy),
        trvanie,
    )
    .await?;
    if !ok {
        return Err(format!(
            "Meranie hlasitosti zlyhalo: {}",
            posledna_chyba(&vypis)
        ));
    }
    let m = hlasitost::rozbor_merania(&vypis);
    (0..stopy.len())
        .map(|n| {
            m.get(&n)
                .copied()
                .ok_or_else(|| "Meranie hlasitosti nevrátilo výsledok.".to_string())
        })
        .collect()
}

/// Zmeria tie úpravy, pre ktoré `retazec` vráti reťazec filtrov; výsledok podľa poradia stopy.
#[allow(clippy::too_many_arguments)]
async fn zmeraj_vyber(
    v: &Arc<Vnutro>,
    id: &str,
    t: &CancellationToken,
    ff: &Path,
    subor: &Path,
    upravy: &[Uprava],
    retazec: impl Fn(&Uprava) -> Option<String>,
    trvanie: Option<f64>,
    text: &str,
) -> Result<HashMap<usize, Meranie>, String> {
    let vyber: Vec<(usize, String)> = upravy
        .iter()
        .filter_map(|u| retazec(u).map(|r| (u.index, r)))
        .collect();
    let m = zmeraj(v, id, t, ff, subor, &vyber, trvanie, text).await?;
    Ok(vyber.iter().map(|(i, _)| *i).zip(m).collect())
}

fn rozlozenie(stopy: &[StopaHlasitosti], index: usize) -> String {
    stopy
        .iter()
        .find(|s| s.stopa.index == index)
        .map(|s| s.stopa.rozlozenie.clone())
        .unwrap_or_default()
}

/// Úpravy hlasitosti jedného súboru: 1. meranie, 2. pri zjemnení dynamiky meranie po ňom,
/// 3. zisk na cieľ, 4. pri obmedzovači premeranie celého reťazca a doladenie.
#[allow(clippy::too_many_arguments)]
async fn priprav_hlasitost(
    v: &Arc<Vnutro>,
    id: &str,
    t: &CancellationToken,
    ff: &Path,
    zdroj: &Path,
    r: &Rozbor,
    plan: &Plan,
    volby: &Volby,
) -> Result<Vec<Uprava>, String> {
    let ciel = plan.hlasitost.unwrap_or(CIEL_PREDVOLENY);
    let stopy = stopy_hlasitosti(plan);
    let m = zmeraj(
        v,
        id,
        t,
        ff,
        zdroj,
        &indexy(&stopy),
        r.trvanie,
        "Meriam hlasitosť…",
    )
    .await?;
    let mut upravy: Vec<Uprava> = stopy
        .iter()
        .zip(m)
        .map(|(s, m)| nova_uprava(s, m))
        .collect();
    let mut po_noci: HashMap<usize, Meranie> = HashMap::new();
    if !volby.noc.is_empty() {
        for u in upravy.iter_mut().filter(|u| u.bez_zmeny.is_none()) {
            if let Some(f) = hlasitost::filter_noci(&volby.noc, &rozlozenie(&stopy, u.index)) {
                let pred = Uprava::predzosilnenie_noci(u.pred.i);
                u.zjemnit(f, pred);
            }
        }
        po_noci = zmeraj_vyber(
            v,
            id,
            t,
            ff,
            zdroj,
            &upravy,
            |u| u.noc.as_ref().map(|_| u.retazec_pred_ziskom()),
            r.trvanie,
            "Meriam po zjemnení dynamiky…",
        )
        .await?;
    }
    for u in upravy.iter_mut() {
        let m = po_noci.get(&u.index).copied().unwrap_or(u.pred);
        u.urci(ciel - m.i, &m);
    }
    let trvanie = r.trvanie;
    hlasitost::dolad_upravy(&mut upravy, |vyber, kolo| async move {
        let text = hlasitost::text_doladenia(kolo);
        let m = zmeraj(v, id, t, ff, zdroj, &vyber, trvanie, &text).await?;
        Ok(vyber.iter().map(|(i, _)| *i).zip(m).collect())
    })
    .await?;
    Ok(upravy)
}

/// Spoločná hlasitosť rovnakých stôp (podľa mena) všetkých dielov.
fn spolocne_podla_mena(
    diely: &[DielSerie],
    hodnota: impl Fn(&DielSerie, &Uprava) -> Option<f64>,
) -> HashMap<String, f64> {
    let mut skupiny: HashMap<String, Vec<(f64, f64)>> = HashMap::new();
    for d in diely {
        for u in &d.upravy {
            if let Some(i) = hodnota(d, u) {
                skupiny
                    .entry(u.nazov.clone())
                    .or_default()
                    .push((i, d.trvanie));
            }
        }
    }
    skupiny
        .into_iter()
        .filter_map(|(k, m)| hlasitost::spolocna(&m).map(|i| (k, i)))
        .collect()
}

struct DielSerie {
    id: String,
    zdroj: PathBuf,
    trvanie: f64,
    stopy: Vec<StopaHlasitosti>,
    upravy: Vec<Uprava>,
    po_noci: HashMap<usize, Meranie>,
}

/// Celý výber spolu (ako album): zmerajú sa všetky diely skupiny a rovnaké stopy dostanú jeden
/// spoločný posun – zámerné rozdiely medzi dielmi ostanú. Diel, ktorý sa nedá zmerať, sa
/// skonvertuje samostatne (a chybu ukáže sám). Chyba sa vráti len pri zrušení.
async fn zmeraj_seriu(v: &Arc<Vnutro>, prvy: &Uloha, t: &CancellationToken) -> Result<(), String> {
    let Some(skupina) = prvy.skupina.clone() else {
        return Ok(());
    };
    let Some(ff) = v.nastroje.ffmpeg() else {
        return Ok(());
    };
    let kodery = kodery(v, &ff).await;
    let ciel = prvy.volby.ciel_hlasitosti().unwrap_or(CIEL_PREDVOLENY);
    let noc = prvy.volby.noc.clone();
    let clenovia: Vec<Uloha> = v
        .konverzia
        .lock()
        .unwrap()
        .ulohy
        .iter()
        .filter(|x| x.skupina.as_ref() == Some(&skupina) && (x.id == prvy.id || x.stav == "caka"))
        .cloned()
        .collect();
    let n = clenovia.len();
    let mut diely: Vec<DielSerie> = vec![];
    let vyrad = |id: &str| uprav(v, id, |x| x.skupina = None);
    for (i, c) in clenovia.iter().enumerate() {
        let text = format!("Meriam hlasitosť celého výberu ({}/{n})…", i + 1);
        let zmerany = async {
            let r = rozbor(v, &ff, &c.zdroj).await?;
            let plan = naplanuj_volby(&r, &c.volby, &pripona(&c.zdroj), &kodery);
            let stopy = stopy_hlasitosti(&plan);
            let m = zmeraj(
                v,
                &prvy.id,
                t,
                &ff,
                &c.zdroj,
                &indexy(&stopy),
                r.trvanie,
                &text,
            )
            .await?;
            Ok::<_, String>((r.trvanie, stopy, m))
        }
        .await;
        match zmerany {
            Ok((trvanie, stopy, m)) => {
                let upravy = stopy
                    .iter()
                    .zip(m)
                    .map(|(s, m)| nova_uprava(s, m))
                    .collect();
                diely.push(DielSerie {
                    id: c.id.clone(),
                    zdroj: c.zdroj.clone(),
                    trvanie: trvanie.unwrap_or(1.0),
                    stopy,
                    upravy,
                    po_noci: HashMap::new(),
                });
                if c.id != prvy.id {
                    uprav(v, &c.id, |x| {
                        x.text = "Hlasitosť zmeraná – čaká na konverziu".into()
                    });
                }
            }
            Err(e) if t.is_cancelled() => return Err(e),
            Err(_) => vyrad(&c.id),
        }
    }
    if !noc.is_empty() {
        let pred = spolocne_podla_mena(&diely, |_, u| u.bez_zmeny.is_none().then_some(u.pred.i));
        for d in diely.iter_mut() {
            for u in d.upravy.iter_mut().filter(|u| u.bez_zmeny.is_none()) {
                let filtre = hlasitost::filter_noci(&noc, &rozlozenie(&d.stopy, u.index));
                if let (Some(f), Some(i)) = (filtre, pred.get(&u.nazov)) {
                    u.zjemnit(f, Uprava::predzosilnenie_noci(*i));
                }
            }
        }
        let pocet = diely.len();
        let mut zle: Vec<String> = vec![];
        for (i, d) in diely.iter_mut().enumerate() {
            let text = format!("Meriam po zjemnení dynamiky ({}/{pocet})…", i + 1);
            match zmeraj_vyber(
                v,
                &prvy.id,
                t,
                &ff,
                &d.zdroj,
                &d.upravy,
                |u| u.noc.as_ref().map(|_| u.retazec_pred_ziskom()),
                Some(d.trvanie),
                &text,
            )
            .await
            {
                Ok(m) => d.po_noci = m,
                Err(e) if t.is_cancelled() => return Err(e),
                Err(_) => zle.push(d.id.clone()),
            }
        }
        for id in &zle {
            vyrad(id);
        }
        diely.retain(|d| !zle.contains(&d.id));
    }
    let spolocne = spolocne_podla_mena(&diely, |d, u| {
        u.bez_zmeny
            .is_none()
            .then(|| d.po_noci.get(&u.index).copied().unwrap_or(u.pred).i)
    });
    for d in diely.iter_mut() {
        for u in d.upravy.iter_mut() {
            let m = d.po_noci.get(&u.index).copied().unwrap_or(u.pred);
            match spolocne.get(&u.nazov) {
                Some(i) => u.urci(ciel - i, &m),
                None => u.urci(ciel - m.i, &m),
            }
        }
        let upravy = d.upravy.clone();
        uprav(v, &d.id, |x| x.upravy = Some(upravy));
    }
    Ok(())
}

fn pocet_stop(n: usize) -> String {
    match n {
        1 => "1 stopy".into(),
        n => format!("{n} stôp"),
    }
}

async fn konvertuj(v: &Arc<Vnutro>, u: &Uloha, t: &CancellationToken) -> Result<Koniec, String> {
    let ff = v
        .nastroje
        .ffmpeg()
        .ok_or("Na konverziu treba FFmpeg – doinštaluj ho v Nastaveniach (Pomocné programy).")?;
    if !u.zdroj.is_file() {
        return Err("Súbor už nie je na disku.".into());
    }
    let kodery = kodery(v, &ff).await;
    let r = rozbor(v, &ff, &u.zdroj).await?;
    let pripona_zdroja = pripona(&u.zdroj);
    let povodny = naplanuj(&r, &u.volby.profil, &pripona_zdroja);
    let mut plan = naplanuj_volby(&r, &u.volby, &pripona_zdroja, &kodery);
    // hlasitosť: zmerať a vypočítať úpravy (pri celom výbere spolu vopred pre všetky diely)
    let mut upravy: Vec<Uprava> = vec![];
    if plan.upravuje_hlasitost() {
        let mut vopred = u.upravy.clone();
        if vopred.is_none() && u.skupina.is_some() {
            zmeraj_seriu(v, u, t).await?;
            vopred = najdi(v, &u.id).and_then(|x| x.upravy);
        }
        upravy = match vopred {
            Some(x) => x,
            None => priprav_hlasitost(v, &u.id, t, &ff, &u.zdroj, &r, &plan, &u.volby).await?,
        };
        // stopy, ktoré už sedia (alebo sú ticho), sa nemenia – ostane im pôvodný plán
        for (i, (s, a)) in plan.stopy.iter_mut().enumerate() {
            let upravi = upravy
                .iter()
                .any(|x| x.index == s.index && x.bez_zmeny.is_none());
            if matches!(a, Akcia::Hlasitost(_)) && !upravi {
                *a = povodny.stopy[i].1.clone();
            }
        }
    }
    let mut prehlad: Vec<HlasitostStopy> = upravy
        .iter()
        .map(|x| HlasitostStopy::z_upravy(x, None))
        .collect();
    if plan.netreba(&pripona_zdroja) {
        let text = if upravy.is_empty() {
            "Súbor už vyhovuje – nie je čo konvertovať."
        } else {
            "Hlasitosť už sedí – nie je čo meniť."
        };
        return Ok(Koniec::Netreba {
            text: text.into(),
            hlasitost: prehlad,
        });
    }
    let mut akc = PROCESOR;
    if plan.obraz() && u.volby.akceleracia != "procesor" {
        let znamy = v.konverzia.lock().unwrap().akcelerator;
        akc = match znamy {
            Some(a) => a,
            None => {
                uprav(v, &u.id, |x| x.text = "Zisťujem grafickú kartu…".into());
                let a = zisti_akcelerator(&ff).await;
                v.konverzia.lock().unwrap().akcelerator = Some(a);
                a
            }
        };
    }
    let vystup = v.priecinok_konverzie();
    let ciel = ciel(&u.zdroj, &u.koren, plan.pripona, &u.volby, &vystup);
    let priecinok = ciel.parent().map(Path::to_path_buf).unwrap_or_default();
    std::fs::create_dir_all(&priecinok).map_err(|e| format!("Priečinok sa nedá vytvoriť: {e}"))?;
    let docasny = priecinok.join(format!(
        ".{}.kometa-konverzia",
        ciel.file_name().unwrap_or_default().to_string_lossy()
    ));
    let mut vysledok = spusti_ffmpeg(v, u, t, &ff, &docasny, &plan, akc, r.trvanie, &upravy).await;
    if vysledok.is_err() && !t.is_cancelled() && akc != PROCESOR {
        // grafická karta zlyhala (napr. nepodporovaný formát) – ešte raz procesorom
        v.zapis(format!(
            "Konverzia: {} to nezvládla, kódujem procesorom",
            akc.nazov
        ));
        akc = PROCESOR;
        vysledok = spusti_ffmpeg(v, u, t, &ff, &docasny, &plan, akc, r.trvanie, &upravy).await;
    }
    if let Err(e) = vysledok {
        let _ = std::fs::remove_file(&docasny);
        return Err(e);
    }
    // kontrola výsledku: dĺžka a počet stôp
    uprav(v, &u.id, |x| x.text = "Kontrolujem výsledok…".into());
    let kontrola = rozober(&ff, &docasny).await;
    let ocakavane = plan
        .stopy
        .iter()
        .filter(|(s, a)| {
            !matches!(a, Akcia::Vynechat(_)) && (s.druh == "video" || s.druh == "zvuk")
        })
        .count();
    let chyba_kontroly = match &kontrola {
        Err(e) => Some(e.clone()),
        Ok(k) => {
            let stop = k
                .stopy
                .iter()
                .filter(|s| s.druh == "video" || s.druh == "zvuk")
                .count();
            let dlzka_sedi = match (r.trvanie, k.trvanie) {
                (Some(a), Some(b)) => (a - b).abs() <= (a * 0.02).max(2.0),
                _ => true,
            };
            if stop != ocakavane {
                Some(format!(
                    "výsledok má {stop} stôp obrazu a zvuku, čakalo sa {ocakavane}"
                ))
            } else if !dlzka_sedi {
                Some("výsledok je kratší ako originál".into())
            } else {
                None
            }
        }
    };
    if let Some(e) = chyba_kontroly {
        let _ = std::fs::remove_file(&docasny);
        return Err(format!(
            "Kontrola výsledku neprešla: {e}. Originál ostal bez zmeny."
        ));
    }
    // kontrola hlasitosti: upravené stopy sa zmerajú na hotovom súbore
    let kontrolovane: Vec<(usize, &Uprava)> = plan
        .vystupne_stopy()
        .into_iter()
        .filter_map(|(i, o, a)| match a {
            Akcia::Hlasitost(_) => upravy
                .iter()
                .find(|x| x.index == i && x.bez_zmeny.is_none())
                .map(|x| (o, x)),
            _ => None,
        })
        .collect();
    if !kontrolovane.is_empty() {
        let kodovac = najdi(v, &u.id).map(|x| x.kodovac).unwrap_or_default();
        let stopy: Vec<(usize, String)> = kontrolovane
            .iter()
            .map(|(o, _)| (*o, String::new()))
            .collect();
        let namerane = zmeraj(
            v,
            &u.id,
            t,
            &ff,
            &docasny,
            &stopy,
            r.trvanie,
            "Kontrolujem hlasitosť výsledku…",
        )
        .await;
        let chyba = match &namerane {
            Err(e) => Some(e.clone()),
            Ok(m) => kontrolovane
                .iter()
                .zip(m)
                .find_map(|((_, x), m)| hlasitost::vysledok_sedi(x, m).err()),
        };
        if let Some(e) = chyba {
            let _ = std::fs::remove_file(&docasny);
            if t.is_cancelled() {
                return Err(e);
            }
            return Err(format!(
                "Kontrola hlasitosti neprešla: {e}. Originál ostal bez zmeny."
            ));
        }
        uprav(v, &u.id, |x| x.kodovac = kodovac);
        let namerane = namerane.unwrap_or_default();
        for ((_, x), m) in kontrolovane.iter().zip(&namerane) {
            if let Some(p) = prehlad.iter_mut().find(|p| p.nazov == x.nazov) {
                *p = HlasitostStopy::z_upravy(x, Some(m));
            }
        }
    }
    let mut ciel = ciel;
    std::fs::rename(&docasny, &ciel).map_err(|e| format!("Výsledok sa nedá uložiť: {e}"))?;
    let mut text = if plan.obraz() {
        format!(
            "obraz {} – {}",
            plan.stopy
                .iter()
                .find_map(|(_, a)| match a {
                    Akcia::Obraz(k) => Some(k.meno()),
                    _ => None,
                })
                .unwrap_or(""),
            akc.nazov
        )
    } else {
        "obraz bez zmeny".to_string()
    };
    let upravene: Vec<&HlasitostStopy> = prehlad.iter().filter(|p| p.bez_zmeny.is_none()).collect();
    let zmena = |p: &HlasitostStopy| {
        format!(
            "{} → {}",
            p.pred.map(lufs).unwrap_or_default(),
            p.po.map(lufs).unwrap_or_default()
        )
    };
    match upravene.as_slice() {
        [] => {}
        [p] => text.push_str(&format!(", hlasitosť {} LUFS", zmena(p))),
        p if p.len() <= 3 => {
            let stopy: Vec<String> = p
                .iter()
                .map(|p| format!("{} {}", p.nazov, zmena(p)))
                .collect();
            text.push_str(&format!(", hlasitosť {} LUFS", stopy.join(" · ")))
        }
        p => text.push_str(&format!(
            ", hlasitosť {} na {} LUFS",
            pocet_stop(p.len()),
            lufs(plan.hlasitost.unwrap_or(CIEL_PREDVOLENY))
        )),
    }
    if upravene.iter().any(|p| p.znizeny) {
        text.push_str(" – cieľ mierne znížený, aby sa zvuk neskreslil");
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
            // „Film (konverzia).mkv“ → „Film.mkv“, keď sa uvoľnil názov originálu
            let povodny = u.zdroj.with_extension(plan.pripona);
            if ciel.parent() == u.zdroj.parent()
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
    Ok(Koniec::Hotovo {
        ciel,
        text,
        hlasitost: prehlad,
    })
}

pub(crate) fn posledna_chyba(vypis: &str) -> String {
    let riadky: Vec<&str> = vypis
        .lines()
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .collect();
    riadky
        .iter()
        .rev()
        .find(|r| {
            let r = r.to_ascii_lowercase();
            r.contains("error") || r.contains("invalid") || r.contains("no such")
        })
        .or(riadky.last())
        .map(|r| r.to_string())
        .unwrap_or_else(|| "neznáma chyba".into())
}

/// Priebeh FFmpeg z `-progress pipe:1`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Priebeh {
    /// spracovaný čas (s)
    pub cas: f64,
    /// koľkonásobok reálneho času
    pub rychlost: Option<f64>,
}

impl Priebeh {
    /// Podiel hotového a odhad zostávajúceho času pri známej dĺžke.
    pub fn podiel_a_zostava(&self, trvanie: Option<f64>) -> (Option<f64>, Option<f64>) {
        let podiel = trvanie.map(|d| (self.cas / d).clamp(0.0, 1.0));
        let zostava = match (trvanie, self.rychlost) {
            (Some(d), Some(r)) => Some(((d - self.cas).max(0.0)) / r),
            _ => None,
        };
        (podiel, zostava)
    }
}

/// Spustí FFmpeg (argumenty s `-progress pipe:1`) a každý ohlásený priebeh pošle do `hlas`.
/// Vráti, či skončil úspešne, a jeho výpis (stderr). Pri zrušení ho zastaví a vráti chybu
/// „Zrušené“.
pub(crate) async fn spusti_s_priebehom(
    t: &CancellationToken,
    ff: &Path,
    args: Vec<std::ffi::OsString>,
    mut hlas: impl FnMut(Priebeh) + Send + 'static,
) -> Result<(bool, String), String> {
    let mut c = ffmpeg_prikaz(ff);
    c.args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut d = c.spawn().map_err(|e| format!("FFmpeg sa nespustil: {e}"))?;
    let stdout = d.stdout.take().unwrap();
    let mut stderr = d.stderr.take().unwrap();
    let vypis = tokio::spawn(async move {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s).await;
        s
    });
    let priebeh = tokio::spawn(async move {
        let mut riadky = tokio::io::BufReader::new(stdout).lines();
        let mut p = Priebeh {
            cas: 0.0,
            rychlost: None,
        };
        while let Ok(Some(r)) = riadky.next_line().await {
            if let Some(x) = r
                .strip_prefix("out_time_us=")
                .or_else(|| r.strip_prefix("out_time_ms="))
            {
                // obe hodnoty sú v mikrosekundách
                if let Ok(us) = x.trim().parse::<f64>() {
                    p.cas = us / 1_000_000.0;
                }
            } else if let Some(x) = r.strip_prefix("speed=") {
                p.rychlost = x
                    .trim()
                    .trim_end_matches('x')
                    .trim()
                    .parse()
                    .ok()
                    .filter(|r: &f64| *r > 0.0);
            } else if r.starts_with("progress=") {
                hlas(p);
            }
        }
    });
    let stav = tokio::select! {
        s = d.wait() => s.map_err(|e| e.to_string())?,
        _ = t.cancelled() => {
            let _ = d.kill().await;
            let _ = priebeh.await;
            return Err("Zrušené".into());
        }
    };
    let _ = priebeh.await;
    let vypis = vypis.await.unwrap_or_default();
    Ok((stav.success(), vypis))
}

/// Spustí FFmpeg a hlási priebeh do úlohy konverzie `id`.
async fn ffmpeg_s_priebehom(
    v: &Arc<Vnutro>,
    id: &str,
    t: &CancellationToken,
    ff: &Path,
    args: Vec<std::ffi::OsString>,
    trvanie: Option<f64>,
) -> Result<(bool, String), String> {
    let id = id.to_string();
    let v2 = v.clone();
    spusti_s_priebehom(t, ff, args, move |p| {
        let (podiel, zostava) = p.podiel_a_zostava(trvanie);
        uprav(&v2, &id, |x| {
            if let Some(p) = podiel {
                x.podiel = p;
            }
            x.rychlost = p.rychlost;
            x.zostava = zostava;
        });
    })
    .await
}

#[allow(clippy::too_many_arguments)]
async fn spusti_ffmpeg(
    v: &Arc<Vnutro>,
    u: &Uloha,
    t: &CancellationToken,
    ff: &Path,
    docasny: &Path,
    plan: &Plan,
    akc: Akcelerator,
    trvanie: Option<f64>,
    upravy: &[Uprava],
) -> Result<(), String> {
    let kodovac = if plan.obraz() {
        akc.nazov.to_string()
    } else if plan.upravuje_hlasitost() {
        "obraz sa kopíruje, upravuje sa zvuk".to_string()
    } else {
        "len kopírovanie a zvuk".to_string()
    };
    uprav(v, &u.id, |x| {
        x.kodovac = kodovac;
        x.text = "Konvertujem…".into();
        x.podiel = 0.0;
        x.rychlost = None;
        x.zostava = None;
    });
    let args = argumenty(&u.zdroj, docasny, plan, &u.volby, akc, upravy);
    match ffmpeg_s_priebehom(v, &u.id, t, ff, args, trvanie).await {
        Ok((true, _)) => Ok(()),
        Ok((false, vypis)) => Err(format!(
            "FFmpeg skončil s chybou: {}",
            posledna_chyba(&vypis)
        )),
        Err(e) => {
            let _ = std::fs::remove_file(docasny);
            Err(e)
        }
    }
}

#[cfg(test)]
mod skusky {
    use super::*;

    fn rozbor() -> Rozbor {
        rozbor_z_ffprobe(&json!({
            "format": {"duration": "1325.4"},
            "streams": [
                {"index": 0, "codec_type": "video", "codec_name": "av1", "width": 1920, "height": 1080, "pix_fmt": "yuv420p10le"},
                {"index": 1, "codec_type": "audio", "codec_name": "opus", "channels": 6, "tags": {"language": "slk", "title": "Slovenčina"}},
                {"index": 2, "codec_type": "audio", "codec_name": "aac", "channels": 2, "tags": {"language": "eng"}},
                {"index": 3, "codec_type": "subtitle", "codec_name": "subrip", "tags": {"language": "slk"}},
                {"index": 4, "codec_type": "subtitle", "codec_name": "hdmv_pgs_subtitle"},
                {"index": 5, "codec_type": "attachment", "codec_name": "ttf"},
                {"index": 6, "codec_type": "video", "codec_name": "mjpeg", "disposition": {"attached_pic": 1}}
            ]
        }))
    }

    #[test]
    fn rozbor_a_popis() {
        let r = rozbor();
        assert_eq!(r.trvanie, Some(1325.4));
        assert_eq!(popis_stopy(&r.stopy[0]), "AV1 1920×1080 10-bit");
        assert_eq!(popis_stopy(&r.stopy[1]), "Opus 5.1 (slk)");
        assert!(r.stopy[6].obrazok);
    }

    #[test]
    fn plan_tv() {
        let p = naplanuj(&rozbor(), "tv", "mkv");
        assert_eq!((p.format, p.pripona), ("mp4", "mp4"));
        let a: Vec<&Akcia> = p.stopy.iter().map(|x| &x.1).collect();
        assert_eq!(
            a,
            [
                &Akcia::Obraz(Kodek::H264),
                &Akcia::Zvuk(384),
                &Akcia::Kopia,
                &Akcia::Titulky("mov_text"),
                &Akcia::Vynechat("titulky ako obrázky MP4 neudrží"),
                &Akcia::Vynechat("prílohy MP4 neudrží"),
                &Akcia::Kopia,
            ]
        );
        assert!(p.obraz());
        assert_eq!(p.popis()[0], "obraz AV1 1920×1080 10-bit → H.264");
        assert_eq!(p.popis()[1], "zvuk Opus 5.1 (slk) → AAC 384 kb/s");
    }

    #[test]
    fn plan_len_zvuk_ostane_mkv_a_obraz_sa_kopiruje() {
        let p = naplanuj(&rozbor(), "zvuk", "mkv");
        assert_eq!((p.format, p.pripona), ("matroska", "mkv"));
        assert_eq!(p.stopy[0].1, Akcia::Kopia);
        assert_eq!(p.stopy[1].1, Akcia::Zvuk(384));
        assert_eq!(p.stopy[4].1, Akcia::Kopia); // PGS v MKV ostane
        assert_eq!(p.stopy[5].1, Akcia::Kopia); // písma
        assert!(!p.obraz());
        assert!(!p.netreba("mkv"));
        // MP4 s H.264 a AAC netreba konvertovať
        let ok = rozbor_z_ffprobe(&json!({"streams": [
            {"codec_type": "video", "codec_name": "h264", "pix_fmt": "yuv420p", "width": 1280, "height": 720},
            {"codec_type": "audio", "codec_name": "aac", "channels": 2}]}));
        assert!(naplanuj(&ok, "tv", "mp4").netreba("mp4"));
        assert!(!naplanuj(&ok, "tv", "mkv").netreba("mkv")); // MKV → MP4 (bez prekódovania)
        assert!(naplanuj(&ok, "zvuk", "mkv").netreba("mkv"));
        // samotný zvuk Opus → M4A
        let zvuk = rozbor_z_ffprobe(
            &json!({"streams": [{"codec_type": "audio", "codec_name": "opus", "channels": 2}]}),
        );
        let p = naplanuj(&zvuk, "zvuk", "opus");
        assert_eq!((p.format, p.pripona), ("matroska", "mka"));
        let p = naplanuj(&zvuk, "tv", "opus");
        assert_eq!(
            (p.format, p.pripona, &p.stopy[0].1),
            ("mp4", "m4a", &Akcia::Zvuk(192))
        );
    }

    #[test]
    fn plan_hevc_a_vp8_v_mp4() {
        let r = rozbor_z_ffprobe(&json!({"streams": [
            {"codec_type": "video", "codec_name": "vp8", "width": 640, "height": 360, "pix_fmt": "yuv420p"},
            {"codec_type": "audio", "codec_name": "vorbis", "channels": 2}]}));
        // VP8 MP4 neudrží → pri „zvuk“ MKV
        assert_eq!(naplanuj(&r, "zvuk", "mp4").pripona, "mkv");
        let p = naplanuj(&r, "hevc", "mp4");
        assert_eq!(
            (p.pripona, &p.stopy[0].1),
            ("mp4", &Akcia::Obraz(Kodek::Hevc))
        );
    }

    #[test]
    fn argumenty_ffmpeg() {
        let p = naplanuj(&rozbor(), "tv", "mkv");
        let a = argumenty(
            Path::new("/v/film.mkv"),
            Path::new("/v/.film.mp4.kometa-konverzia"),
            &p,
            &Volby::default(),
            KANDIDATI[0],
            &[],
        );
        let a: Vec<String> = a.iter().map(|x| x.to_string_lossy().into_owned()).collect();
        let t = a.join(" ");
        assert!(
            t.starts_with("-hide_banner -nostdin -y -loglevel error -hwaccel auto -i /v/film.mkv"),
            "{t}"
        );
        assert!(t.contains("-map 0:0 -c:0 h264_nvenc -preset:0 p5"), "{t}");
        assert!(
            t.contains("-cq:0 19") && t.contains("-pix_fmt:0 nv12"),
            "{t}"
        );
        assert!(t.contains("-map 0:1 -c:1 aac -b:1 384k -map 0:2 -c:2 copy -map 0:3 -c:3 mov_text -map 0:6 -c:4 copy"), "{t}");
        assert!(!t.contains("0:4") && !t.contains("0:5"), "{t}");
        assert!(t.ends_with("-movflags +faststart -max_muxing_queue_size 4096 -progress pipe:1 -nostats -f mp4 /v/.film.mp4.kometa-konverzia"), "{t}");
        // procesor, HEVC 10-bit, menší súbor
        let p = naplanuj(&rozbor(), "hevc", "mkv");
        let volby = Volby {
            kvalita: "mensia".into(),
            ..Volby::default()
        };
        let a = argumenty(
            Path::new("a.mkv"),
            Path::new("b"),
            &p,
            &volby,
            PROCESOR,
            &[],
        );
        let t: Vec<String> = a.iter().map(|x| x.to_string_lossy().into_owned()).collect();
        let t = t.join(" ");
        assert!(!t.contains("-hwaccel"), "{t}");
        assert!(
            t.contains("-c:0 libx265 -preset:0 faster -crf:0 27 -pix_fmt:0 yuv420p10le"),
            "{t}"
        );
        assert!(t.ends_with("-f matroska b"), "{t}");
    }

    const VSETKY: Kodery = Kodery {
        mp3: true,
        opus: true,
        vorbis: true,
    };

    fn film() -> Rozbor {
        rozbor_z_ffprobe(&json!({
            "format": {"duration": "2700"},
            "streams": [
                {"index": 0, "codec_type": "video", "codec_name": "hevc", "width": 1920, "height": 1080, "pix_fmt": "yuv420p10le"},
                {"index": 1, "codec_type": "audio", "codec_name": "ac3", "channels": 6, "channel_layout": "5.1(side)", "sample_rate": "48000", "sample_fmt": "fltp", "bit_rate": "384000", "tags": {"language": "slk"}},
                {"index": 2, "codec_type": "audio", "codec_name": "opus", "channels": 2, "channel_layout": "stereo", "sample_rate": "48000", "tags": {"language": "eng", "BPS": "96000"}},
                {"index": 3, "codec_type": "audio", "codec_name": "flac", "channels": 2, "sample_rate": "44100", "sample_fmt": "s16", "tags": {"language": "slk", "title": "Komentár"}},
                {"index": 4, "codec_type": "subtitle", "codec_name": "hdmv_pgs_subtitle"},
                {"index": 5, "codec_type": "attachment", "codec_name": "ttf"}
            ]
        }))
    }

    #[test]
    fn rozbor_zvuku() {
        let r = film();
        let s = &r.stopy[1];
        assert_eq!(
            (
                s.rozlozenie.as_str(),
                s.frekvencia,
                s.vzorky.as_str(),
                s.kbps
            ),
            ("5.1(side)", 48_000, "fltp", 384)
        );
        assert_eq!(r.stopy[2].kbps, 96); // MKV: rýchlosť zo značky BPS
        assert_eq!(r.stopy[3].frekvencia, 44_100);
        let k =
            Kodery::z_vypisu(" A....D aac  AAC\n A....D libmp3lame  MP3\n A....D libopus Opus\n");
        assert_eq!(
            k,
            Kodery {
                mp3: true,
                opus: true,
                vorbis: false
            }
        );
    }

    #[test]
    fn volby_hlasitosti() {
        let v: Volby = serde_json::from_value(json!({"profil": "zvuk"})).unwrap();
        assert_eq!(
            (v.ciel_hlasitosti(), v.noc.as_str(), v.seria.as_str()),
            (None, "", "zvlast")
        );
        let v: Volby = serde_json::from_value(json!({"profil": "hlasitost"})).unwrap();
        assert_eq!(v.ciel_hlasitosti(), Some(-16.0));
        let v: Volby =
            serde_json::from_value(json!({"profil": "tv", "hlasitost": -23, "seria": "spolu"}))
                .unwrap();
        assert_eq!(v.ciel_hlasitosti(), Some(-23.0));
        assert!(v.spolu());
        // nezmyselný cieľ sa obmedzí
        let v: Volby = serde_json::from_value(json!({"hlasitost": -2})).unwrap();
        assert_eq!(v.ciel_hlasitosti(), Some(hlasitost::CIEL_DO));
        let v: Volby = serde_json::from_value(json!({"seria": "spolu"})).unwrap();
        assert!(!v.spolu()); // bez hlasitosti nie je čo robiť spolu
    }

    #[test]
    fn plan_len_hlasitost() {
        // MKV ostane MKV, obraz HEVC 10-bit aj titulky PGS a prílohy sa skopírujú
        let p = naplanuj_volby(
            &film(),
            &serde_json::from_value(json!({"profil": "hlasitost"})).unwrap(),
            "mkv",
            &VSETKY,
        );
        assert_eq!(
            (p.format, p.pripona, p.hlasitost),
            ("matroska", "mkv", Some(-16.0))
        );
        assert!(!p.obraz() && p.upravuje_hlasitost());
        assert_eq!(p.stopy[0].1, Akcia::Kopia);
        assert_eq!(p.stopy[4].1, Akcia::Kopia);
        assert_eq!(p.stopy[5].1, Akcia::Kopia);
        // kodek ostane: AC-3 (aspoň 448 kb/s pri 5.1), Opus, FLAC 16-bit
        assert_eq!(
            p.stopy[1].1,
            Akcia::Hlasitost(Kodovanie {
                koder: "ac3".into(),
                kbps: Some(448),
                vzorky: None
            })
        );
        assert_eq!(
            p.stopy[2].1,
            Akcia::Hlasitost(Kodovanie {
                koder: "libopus".into(),
                kbps: Some(128),
                vzorky: None
            })
        );
        assert_eq!(
            p.stopy[3].1,
            Akcia::Hlasitost(Kodovanie {
                koder: "flac".into(),
                kbps: None,
                vzorky: Some("s16")
            })
        );
        assert_eq!(
            p.popis()[1],
            "zvuk AC-3 5.1 (slk) → hlasitosť −16 LUFS, AC-3 448 kb/s"
        );
        assert_eq!(
            p.popis()[3],
            "zvuk FLAC 2.0 (slk) → hlasitosť −16 LUFS, FLAC bezstratovo"
        );
        // bez kodéra Opus: AAC
        let p2 = naplanuj_volby(
            &film(),
            &serde_json::from_value(json!({"profil": "hlasitost"})).unwrap(),
            "mkv",
            &Kodery::default(),
        );
        assert_eq!(
            p2.stopy[2].1,
            Akcia::Hlasitost(Kodovanie {
                koder: "aac".into(),
                kbps: Some(192),
                vzorky: None
            })
        );
        // bez hlasitosti by sa nerobilo nič – súbor netreba
        let bez = naplanuj(&film(), "hlasitost", "mkv");
        assert!(bez.netreba("mkv"));
        // AVI ani TS Kometa nezapíše – MKV; keď hlasitosť sedí, ani ten sa nerobí
        let r = rozbor_z_ffprobe(&json!({"streams": [
            {"index": 0, "codec_type": "video", "codec_name": "mpeg4", "width": 720, "height": 576},
            {"index": 1, "codec_type": "audio", "codec_name": "mp3", "channels": 2, "bit_rate": "128000"}]}));
        let p = naplanuj(&r, "hlasitost", "avi");
        assert_eq!((p.format, p.pripona), ("matroska", "mkv"));
        assert!(p.netreba("avi"));
        let p = s_hlasitostou(p, -16.0, &VSETKY);
        assert_eq!(
            p.stopy[1].1,
            Akcia::Hlasitost(Kodovanie {
                koder: "libmp3lame".into(),
                kbps: Some(192),
                vzorky: None
            })
        );
        assert!(!p.netreba("avi"));
    }

    #[test]
    fn plan_hlasitost_v_ostatnych_profiloch() {
        let tv: Volby = serde_json::from_value(json!({"profil": "tv", "hlasitost": -16})).unwrap();
        let p = naplanuj_volby(&film(), &tv, "mkv", &VSETKY);
        // obraz HEVC 10-bit sa pre TV prekóduje ako predtým – kvôli profilu, nie kvôli hlasitosti
        assert_eq!(p.stopy[0].1, Akcia::Obraz(Kodek::H264));
        // AC-3 ostane AC-3, Opus a FLAC sa v profile TV menia na AAC
        assert!(matches!(&p.stopy[1].1, Akcia::Hlasitost(k) if k.koder == "ac3"));
        assert!(matches!(&p.stopy[2].1, Akcia::Hlasitost(k) if k.koder == "aac"));
        assert!(matches!(&p.stopy[3].1, Akcia::Hlasitost(k) if k.koder == "aac"));
        // profil „len zvuk“ s hlasitosťou: obraz sa skopíruje
        let z: Volby = serde_json::from_value(json!({"profil": "zvuk", "hlasitost": -23})).unwrap();
        let p = naplanuj_volby(&film(), &z, "mkv", &VSETKY);
        assert_eq!(p.stopy[0].1, Akcia::Kopia);
        assert!(p.popis()[1].contains("hlasitosť −23 LUFS"));
        // MP3 bez kodéra LAME: zvuk z MP3 skončí ako M4A s AAC
        let mp3 = rozbor_z_ffprobe(&json!({"streams": [
            {"index": 0, "codec_type": "audio", "codec_name": "mp3", "channels": 2, "bit_rate": "320000"},
            {"index": 1, "codec_type": "video", "codec_name": "mjpeg", "disposition": {"attached_pic": 1}}]}));
        let h: Volby = serde_json::from_value(json!({"profil": "hlasitost"})).unwrap();
        let p = naplanuj_volby(&mp3, &h, "mp3", &VSETKY);
        assert_eq!((p.format, p.pripona), ("mp3", "mp3"));
        assert!(
            matches!(&p.stopy[0].1, Akcia::Hlasitost(k) if k.koder == "libmp3lame" && k.kbps == Some(320))
        );
        assert_eq!(p.stopy[1].1, Akcia::Kopia); // obal ostane
        let p = naplanuj_volby(&mp3, &h, "mp3", &Kodery::default());
        assert_eq!((p.format, p.pripona), ("mp4", "m4a"));
        assert!(
            matches!(&p.stopy[0].1, Akcia::Hlasitost(k) if k.koder == "aac" && k.kbps == Some(320))
        );
        // WAV ostane WAV (PCM)
        let wav = rozbor_z_ffprobe(
            &json!({"streams": [{"index": 0, "codec_type": "audio", "codec_name": "pcm_s24le", "channels": 2}]}),
        );
        let p = naplanuj_volby(&wav, &h, "wav", &VSETKY);
        assert_eq!(
            (p.format, &p.stopy[0].1),
            (
                "wav",
                &Akcia::Hlasitost(Kodovanie {
                    koder: "pcm_s24le".into(),
                    kbps: None,
                    vzorky: None
                })
            )
        );
    }

    #[test]
    fn mena_stop_hlasitosti() {
        let h: Volby = serde_json::from_value(json!({"profil": "hlasitost"})).unwrap();
        let p = naplanuj_volby(&film(), &h, "mkv", &VSETKY);
        let mena: Vec<String> = stopy_hlasitosti(&p).into_iter().map(|s| s.nazov).collect();
        assert_eq!(mena, ["slk", "eng", "slk 2"]);
        let r = rozbor_z_ffprobe(&json!({"streams": [
            {"index": 0, "codec_type": "video", "codec_name": "h264"},
            {"index": 1, "codec_type": "audio", "codec_name": "aac", "channels": 2},
            {"index": 2, "codec_type": "audio", "codec_name": "aac", "channels": 2}]}));
        let p = naplanuj_volby(&r, &h, "mp4", &VSETKY);
        let mena: Vec<String> = stopy_hlasitosti(&p).into_iter().map(|s| s.nazov).collect();
        assert_eq!(mena, ["stopa 1", "stopa 2"]);
    }

    #[test]
    fn argumenty_s_hlasitostou() {
        let h: Volby =
            serde_json::from_value(json!({"profil": "hlasitost", "hlasitost": -16})).unwrap();
        let p = naplanuj_volby(&film(), &h, "mkv", &VSETKY);
        let mut u1 = Uprava::nova(
            1,
            "slk".into(),
            48_000,
            Meranie {
                i: -24.0,
                lra: 15.0,
                tp: -0.5,
            },
            "ac3",
        );
        u1.urci(8.0, &u1.pred.clone());
        let mut u3 = Uprava::nova(
            3,
            "slk 2".into(),
            44_100,
            Meranie {
                i: -14.0,
                lra: 5.0,
                tp: -6.0,
            },
            "flac",
        );
        u3.urci(-2.0, &u3.pred.clone());
        let a = argumenty(
            Path::new("/v/film.mkv"),
            Path::new("/v/.film (konverzia).mkv.kometa-konverzia"),
            &p,
            &h,
            PROCESOR,
            &[u1, u3],
        );
        let t: Vec<String> = a.iter().map(|x| x.to_string_lossy().into_owned()).collect();
        let t = t.join(" ");
        // obraz sa nikdy neprekóduje
        assert!(t.contains("-map 0:0 -c:0 copy"), "{t}");
        assert!(!t.contains("-hwaccel"), "{t}");
        assert!(t.contains("-map 0:1 -c:1 ac3 -b:1 448k -filter:1 volume=8.00dB:precision=float,aresample=192000,alimiter="), "{t}");
        // stopa bez úpravy v zozname sa len prekóduje (sem by sa nedostala – vráti sa jej kópia)
        assert!(
            t.contains("-map 0:2 -c:2 libopus -b:2 128k -map 0:3"),
            "{t}"
        );
        assert!(t.contains("-map 0:3 -c:3 flac -sample_fmt:3 s16 -filter:3 volume=-2.00dB:precision=float -map 0:4 -c:4 copy"), "{t}");
        assert!(
            t.ends_with("-f matroska /v/.film (konverzia).mkv.kometa-konverzia"),
            "{t}"
        );
        // výstupné poradie stôp
        let o: Vec<(usize, usize)> = p
            .vystupne_stopy()
            .into_iter()
            .map(|(i, o, _)| (i, o))
            .collect();
        assert_eq!(o, [(0, 0), (1, 1), (2, 2), (3, 3), (4, 4), (5, 5)]);
        let tv = naplanuj_volby(
            &film(),
            &serde_json::from_value(json!({"profil": "tv", "hlasitost": -16})).unwrap(),
            "mkv",
            &VSETKY,
        );
        let o: Vec<(usize, usize)> = tv
            .vystupne_stopy()
            .into_iter()
            .map(|(i, o, _)| (i, o))
            .collect();
        assert_eq!(o, [(0, 0), (1, 1), (2, 2), (3, 3)]); // PGS a príloha MP4 neudrží
    }

    #[test]
    fn subory_a_ciele() {
        let d = std::env::temp_dir().join(format!("kometa-konverzia-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let s = d.join("Seriál");
        std::fs::create_dir_all(s.join("S01")).unwrap();
        std::fs::create_dir_all(s.join(".skryty")).unwrap();
        for f in [
            "S01/E02.mkv",
            "S01/E01.mkv",
            "S01/popis.txt",
            "obal.jpg",
            "film.MP4",
            ".skryty/x.mkv",
            "S01/.E01.mp4.kometa-konverzia",
        ] {
            std::fs::write(s.join(f), b"x").unwrap();
        }
        let n = najdi_subory(std::slice::from_ref(&s), true);
        let mena: Vec<String> = n
            .iter()
            .map(|(p, _)| {
                p.strip_prefix(&s)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(mena, ["S01/E01.mkv", "S01/E02.mkv", "film.MP4"]);
        assert!(n.iter().all(|(_, k)| *k == s));
        assert_eq!(najdi_subory(std::slice::from_ref(&s), false).len(), 1);
        // vedľa originálu; rovnaký názov → „(konverzia)“
        let v = Volby::default();
        let e1 = s.join("S01/E01.mkv");
        assert_eq!(ciel(&e1, &s, "mp4", &v, &d), s.join("S01/E01.mp4"));
        assert_eq!(
            ciel(&e1, &s, "mkv", &v, &d),
            s.join("S01/E01 (konverzia).mkv")
        );
        std::fs::write(s.join("S01/E01 (konverzia).mkv"), b"x").unwrap();
        assert_eq!(
            ciel(&e1, &s, "mkv", &v, &d),
            s.join("S01/E01 (konverzia 2).mkv")
        );
        // do priečinka pre konverzie so štruktúrou od vybraného priečinka
        let v = Volby {
            kam: "priecinok".into(),
            ..Volby::default()
        };
        assert_eq!(
            ciel(&e1, &s, "mp4", &v, &d.join("out")),
            d.join("out/Seriál/S01/E01.mp4")
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}
