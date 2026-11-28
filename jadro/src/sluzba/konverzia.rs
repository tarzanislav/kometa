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
//! Kóduje FFmpeg (doinštaluje sa v Nastaveniach); súbory rozoberá ffprobe.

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
    pub jazyk: String,
    pub nazov: String,
    /// obrázok súboru (obal), nie video
    pub obrazok: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Rozbor {
    pub trvanie: Option<f64>,
    pub stopy: Vec<Stopa>,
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
    Rozbor {
        trvanie: cislo(&v["format"]["duration"]).filter(|d| *d > 0.0),
        stopy,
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Volby {
    /// „tv“ – MP4 s H.264 a AAC (prehrá takmer všetko); „zvuk“ – len zvuk na AAC, obraz bez
    /// zmeny; „hevc“ – obraz HEVC (menší súbor), zvuk AAC
    #[serde(default = "tv")]
    pub profil: String,
    /// „vysoka“, „vyrovnana“, „mensia“ (súbor)
    #[serde(default = "vysoka")]
    pub kvalita: String,
    /// „auto“ – grafická karta, ak je; „procesor“
    #[serde(default = "auto")]
    pub akceleracia: String,
    /// „vedla“ – vedľa originálu; „priecinok“ – do KONVERZIA v priečinku na sťahovanie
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
    /// previesť textové titulky („mov_text“ do MP4, „srt“ do MKV)
    Titulky(&'static str),
    /// stopa sa do výsledku nedá – prečo
    Vynechat(&'static str),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// „mp4“ alebo „matroska“ (pre `-f`)
    pub format: &'static str,
    /// prípona výsledku
    pub pripona: &'static str,
    pub stopy: Vec<(Stopa, Akcia)>,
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
        let rovnaky = match self.pripona {
            "mp4" => matches!(pripona_zdroja, "mp4" | "m4v"),
            "m4a" => pripona_zdroja == "m4a",
            "mkv" => pripona_zdroja == "mkv",
            "mka" => pripona_zdroja == "mka",
            _ => false,
        };
        rovnaky && self.stopy.iter().all(|(_, a)| *a == Akcia::Kopia)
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

/// Plán konverzie súboru pre zvolený profil.
pub fn naplanuj(r: &Rozbor, profil: &str, pripona_zdroja: &str) -> Plan {
    let pripona_zdroja = pripona_zdroja.to_ascii_lowercase();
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

fn ffmpeg_prikaz(ff: &Path) -> tokio::process::Command {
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

/// Kam uložiť výsledok: vedľa originálu, alebo do `KONVERZIA` v priečinku na sťahovanie
/// (so štruktúrou priečinkov od koreňa). Rovnaký názov ako originál (alebo existujúci súbor)
/// dostane „(konverzia)“.
pub fn ciel(zdroj: &Path, koren: &Path, pripona: &str, volby: &Volby, vystup: &Path) -> PathBuf {
    let priecinok = if volby.kam == "priecinok" {
        let nad = koren.parent().unwrap_or(koren);
        let rel = zdroj
            .parent()
            .and_then(|p| p.strip_prefix(nad).ok())
            .map(Path::to_path_buf)
            .unwrap_or_default();
        vystup.join("KONVERZIA").join(rel)
    } else {
        zdroj.parent().map(Path::to_path_buf).unwrap_or_default()
    };
    let kmen = zdroj
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "video".into());
    let c = priecinok.join(format!("{kmen}.{pripona}"));
    if c != zdroj && !c.exists() {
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
        .find(|c| !c.exists())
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
}

#[derive(Default)]
pub struct Konverzie {
    pub ulohy: Vec<Uloha>,
    bezi: Option<(String, CancellationToken)>,
    pracovnik: bool,
    rozbory: HashMap<PathBuf, (u64, Option<SystemTime>, Rozbor)>,
    pub akcelerator: Option<Akcelerator>,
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
                })
            })
            .collect();
        json!({ "ulohy": ulohy, "akcelerator": self.akcelerator.map(|a| a.nazov) })
    }
}

fn odtlacok(p: &Path) -> (u64, Option<SystemTime>) {
    std::fs::metadata(p)
        .map(|m| (m.len(), m.modified().ok()))
        .unwrap_or((0, None))
}

/// Rozbor zo zapamätaných (kým sa súbor nezmenil), inak ffprobe.
pub async fn rozbor(v: &Vnutro, ff: &Path, subor: &Path) -> Result<Rozbor, String> {
    let o = odtlacok(subor);
    if let Some((d, t, r)) = v.konverzia.lock().unwrap().rozbory.get(subor) {
        if (*d, *t) == o {
            return Ok(r.clone());
        }
    }
    let r = rozober(ff, subor).await?;
    let mut k = v.konverzia.lock().unwrap();
    if k.rozbory.len() > 20_000 {
        k.rozbory.clear();
    }
    k.rozbory.insert(subor.to_path_buf(), (o.0, o.1, r.clone()));
    Ok(r)
}

fn pripona(p: &Path) -> String {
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
    let vystup = PathBuf::from(v.priecinok_vystupu());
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
                        let plan = naplanuj(&r, &volby.profil, &pripona(&subor));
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

/// Pridá súbory do konverzie a spustí ju (ak ešte nebeží).
pub fn pridaj(v: &Arc<Vnutro>, subory: Vec<(PathBuf, PathBuf)>, volby: &Volby) -> usize {
    let mut k = v.konverzia.lock().unwrap();
    let mut n = 0;
    for (zdroj, koren) in subory {
        // ten istý súbor, ktorý ešte čaká alebo beží, sa nepridá znova
        if k.ulohy
            .iter()
            .any(|u| u.zdroj == zdroj && matches!(u.stav.as_str(), "caka" | "bezi"))
        {
            continue;
        }
        let velkost_pred = odtlacok(&zdroj).0;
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
        });
        n += 1;
    }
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
            Ok(Koniec::Hotovo { ciel, text }) => {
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
                });
            }
            Ok(Koniec::Netreba) => uprav(&v, &u.id, |x| {
                x.stav = "preskocene".into();
                x.text = "Súbor už vyhovuje – nie je čo konvertovať.".into();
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
    Hotovo { ciel: PathBuf, text: String },
    Netreba,
}

async fn konvertuj(v: &Arc<Vnutro>, u: &Uloha, t: &CancellationToken) -> Result<Koniec, String> {
    let ff = v
        .nastroje
        .ffmpeg()
        .ok_or("Na konverziu treba FFmpeg – doinštaluj ho v Nastaveniach (Pomocné programy).")?;
    if !u.zdroj.is_file() {
        return Err("Súbor už nie je na disku.".into());
    }
    let r = rozbor(v, &ff, &u.zdroj).await?;
    let plan = naplanuj(&r, &u.volby.profil, &pripona(&u.zdroj));
    if plan.netreba(&pripona(&u.zdroj)) {
        return Ok(Koniec::Netreba);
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
    let vystup = PathBuf::from(v.priecinok_vystupu());
    let ciel = ciel(&u.zdroj, &u.koren, plan.pripona, &u.volby, &vystup);
    let priecinok = ciel.parent().map(Path::to_path_buf).unwrap_or_default();
    std::fs::create_dir_all(&priecinok).map_err(|e| format!("Priečinok sa nedá vytvoriť: {e}"))?;
    let docasny = priecinok.join(format!(
        ".{}.kometa-konverzia",
        ciel.file_name().unwrap_or_default().to_string_lossy()
    ));
    let mut vysledok = spusti_ffmpeg(v, u, t, &ff, &docasny, &plan, akc, r.trvanie).await;
    if vysledok.is_err() && !t.is_cancelled() && akc != PROCESOR {
        // grafická karta zlyhala (napr. nepodporovaný formát) – ešte raz procesorom
        v.zapis(format!(
            "Konverzia: {} to nezvládla, kódujem procesorom",
            akc.nazov
        ));
        akc = PROCESOR;
        vysledok = spusti_ffmpeg(v, u, t, &ff, &docasny, &plan, akc, r.trvanie).await;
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
    if u.volby.do_kosa {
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
    Ok(Koniec::Hotovo { ciel, text })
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
) -> Result<(), String> {
    let mut c = ffmpeg_prikaz(ff);
    c.args(argumenty(&u.zdroj, docasny, plan, &u.volby, akc))
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let kodovac = if plan.obraz() {
        akc.nazov.to_string()
    } else {
        "len kopírovanie a zvuk".to_string()
    };
    uprav(v, &u.id, |x| {
        x.kodovac = kodovac;
        x.text = "Konvertujem…".into();
        x.podiel = 0.0;
    });
    let mut d = c.spawn().map_err(|e| format!("FFmpeg sa nespustil: {e}"))?;
    let stdout = d.stdout.take().unwrap();
    let mut stderr = d.stderr.take().unwrap();
    let chyby = tokio::spawn(async move {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s).await;
        s
    });
    let id = u.id.clone();
    let v2 = v.clone();
    let priebeh = tokio::spawn(async move {
        let mut riadky = tokio::io::BufReader::new(stdout).lines();
        let mut cas = 0.0f64;
        let mut rychlost: Option<f64> = None;
        while let Ok(Some(r)) = riadky.next_line().await {
            if let Some(x) = r
                .strip_prefix("out_time_us=")
                .or_else(|| r.strip_prefix("out_time_ms="))
            {
                // obe hodnoty sú v mikrosekundách
                if let Ok(us) = x.trim().parse::<f64>() {
                    cas = us / 1_000_000.0;
                }
            } else if let Some(x) = r.strip_prefix("speed=") {
                rychlost = x
                    .trim()
                    .trim_end_matches('x')
                    .trim()
                    .parse()
                    .ok()
                    .filter(|r: &f64| *r > 0.0);
            } else if r.starts_with("progress=") {
                let podiel = trvanie.map(|d| (cas / d).clamp(0.0, 1.0));
                let zostava = match (trvanie, rychlost) {
                    (Some(d), Some(r)) => Some(((d - cas).max(0.0)) / r),
                    _ => None,
                };
                uprav(&v2, &id, |x| {
                    if let Some(p) = podiel {
                        x.podiel = p;
                    }
                    x.rychlost = rychlost;
                    x.zostava = zostava;
                });
            }
        }
    });
    let stav = tokio::select! {
        s = d.wait() => s.map_err(|e| e.to_string())?,
        _ = t.cancelled() => {
            let _ = d.kill().await;
            let _ = priebeh.await;
            let _ = std::fs::remove_file(docasny);
            return Err("Zrušené".into());
        }
    };
    let _ = priebeh.await;
    let chyby = chyby.await.unwrap_or_default();
    if stav.success() {
        Ok(())
    } else {
        let posledna = chyby
            .lines()
            .rev()
            .find(|r| !r.trim().is_empty())
            .unwrap_or("neznáma chyba")
            .trim()
            .to_string();
        Err(format!("FFmpeg skončil s chybou: {posledna}"))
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
        let a = argumenty(Path::new("a.mkv"), Path::new("b"), &p, &volby, PROCESOR);
        let t: Vec<String> = a.iter().map(|x| x.to_string_lossy().into_owned()).collect();
        let t = t.join(" ");
        assert!(!t.contains("-hwaccel"), "{t}");
        assert!(
            t.contains("-c:0 libx265 -preset:0 faster -crf:0 27 -pix_fmt:0 yuv420p10le"),
            "{t}"
        );
        assert!(t.ends_with("-f matroska b"), "{t}");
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
        // do KONVERZIA so štruktúrou od vybraného priečinka
        let v = Volby {
            kam: "priecinok".into(),
            ..Volby::default()
        };
        assert_eq!(
            ciel(&e1, &s, "mp4", &v, &d.join("out")),
            d.join("out/KONVERZIA/Seriál/S01/E01.mp4")
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}
