//! Značky zvukových súborov (interpret, album, rok, číslo skladby…) a obal.
//!
//! Čítanie aj zápis cez knižnicu lofty: ID3v2 v MP3 a WAV, MP4 v M4A (AAC aj ALAC), Vorbis
//! komentáre vo FLAC, Ogg Vorbis a Opus. MP3 dostane ID3v2.3 – prečíta ho aj staršie autorádio.
//! WMA (ASF) lofty nepozná: značky zapíše FFmpeg pri kódovaní a obal (WM/Picture) doplní
//! vlastný zapisovač hlavičky ASF ([`vloz_obal_asf`]).
//!
//! Hlasitosť v značkách:
//! - ReplayGain 2.0 – `REPLAYGAIN_TRACK_GAIN` („-6.48 dB“), `REPLAYGAIN_TRACK_PEAK` (lineárna
//!   skutočná špička), to isté pre album; v MP3 ako TXXX, v M4A ako voľné atómy
//!   `com.apple.iTunes:replaygain_*`, vo FLAC a Ogg ako Vorbis komentáre;
//! - Opus podľa RFC 7845 len `R128_TRACK_GAIN` a `R128_ALBUM_GAIN` (Q7.8 voči −23 LUFS) –
//!   `REPLAYGAIN_*` sa do Opus nepíše a hlavička (output gain) sa nemení.

use super::hlasitost;
use lofty::config::WriteOptions;
use lofty::file::{AudioFile, FileType, TaggedFileExt};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::tag::{Accessor, ItemKey, Tag};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Značky skladby, ktoré Kometa ukazuje a upravuje.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Znacky {
    pub interpret: String,
    pub interpret_albumu: String,
    pub album: String,
    /// rok vydania („2024“, prípadne celý dátum)
    pub rok: String,
    pub zaner: String,
    /// číslo skladby
    pub cislo: Option<u32>,
    /// počet skladieb albumu
    pub skladieb: Option<u32>,
    pub disk: Option<u32>,
    pub diskov: Option<u32>,
    /// názov skladby
    pub nazov: String,
}

/// „3/12“, „03“ → (3, Some(12)).
fn cislo_a_pocet(t: &str) -> (Option<u32>, Option<u32>) {
    let mut c = t.split('/');
    let cislo = |x: Option<&str>| {
        x.map(str::trim)
            .and_then(|x| x.parse::<u32>().ok())
            .filter(|n| *n > 0)
    };
    let a = cislo(c.next());
    (a, cislo(c.next()))
}

impl Znacky {
    /// Zo značiek, ktoré prečítal ffprobe (kľúče malými písmenami) – pre formáty, ktoré lofty
    /// nepozná (WMA, MKA…).
    pub fn z_ffprobe(m: &BTreeMap<String, String>) -> Self {
        let daj = |kluce: &[&str]| {
            kluce
                .iter()
                .find_map(|k| m.get(*k).map(|x| x.trim().to_string()))
                .unwrap_or_default()
        };
        let (cislo, skladieb) = cislo_a_pocet(&daj(&["track", "tracknumber", "wm/tracknumber"]));
        let (disk, diskov) = cislo_a_pocet(&daj(&["disc", "discnumber", "wm/partofset"]));
        let rok = daj(&["date", "year", "wm/year", "originaldate"]);
        Znacky {
            interpret: daj(&["artist", "author", "performer"]),
            interpret_albumu: daj(&[
                "album_artist",
                "albumartist",
                "album artist",
                "wm/albumartist",
            ]),
            album: daj(&["album", "wm/albumtitle"]),
            rok: rok.chars().take(10).collect(),
            zaner: daj(&["genre", "wm/genre"]),
            cislo,
            skladieb: skladieb.or_else(|| cislo_a_pocet(&daj(&["tracktotal", "totaltracks"])).0),
            disk,
            diskov: diskov.or_else(|| cislo_a_pocet(&daj(&["disctotal", "totaldiscs"])).0),
            nazov: daj(&["title"]),
        }
    }

    fn z_tagu(t: &Tag) -> Self {
        let text = |k: ItemKey| {
            t.get_string(k)
                .map(|x| x.trim().to_string())
                .unwrap_or_default()
        };
        let rok = [ItemKey::RecordingDate, ItemKey::Year, ItemKey::ReleaseDate]
            .into_iter()
            .map(text)
            .find(|x| !x.is_empty())
            .unwrap_or_default();
        Znacky {
            interpret: text(ItemKey::TrackArtist),
            interpret_albumu: text(ItemKey::AlbumArtist),
            album: text(ItemKey::AlbumTitle),
            rok: rok.chars().take(10).collect(),
            zaner: text(ItemKey::Genre),
            cislo: t.track().filter(|n| *n > 0),
            skladieb: t.track_total().filter(|n| *n > 0),
            disk: t.disk().filter(|n| *n > 0),
            diskov: t.disk_total().filter(|n| *n > 0),
            nazov: text(ItemKey::TrackTitle),
        }
    }

    /// Rok (prvé štyri číslice dátumu).
    pub fn rok_cislom(&self) -> Option<u32> {
        let r: String = self.rok.trim().chars().take(4).collect();
        (r.len() == 4).then(|| r.parse().ok()).flatten()
    }

    /// Značky pre FFmpeg (`-metadata kľúč=hodnota`) – zápis do WMA. Prázdna hodnota kľúč odstráni.
    pub fn pre_ffmpeg(&self) -> Vec<(String, String)> {
        let par = |a: Option<u32>, b: Option<u32>| match (a, b) {
            (Some(a), Some(b)) => format!("{a}/{b}"),
            (Some(a), None) => a.to_string(),
            _ => String::new(),
        };
        [
            ("title", self.nazov.clone()),
            ("artist", self.interpret.clone()),
            ("album_artist", self.interpret_albumu.clone()),
            ("album", self.album.clone()),
            ("date", self.rok.clone()),
            ("genre", self.zaner.clone()),
            ("track", par(self.cislo, self.skladieb)),
            ("disc", par(self.disk, self.diskov)),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.trim().to_string()))
        .collect()
    }
}

/// Hodnoty ReplayGain, ktoré súbor už má (zisky v dB voči −18 LUFS, špičky lineárne).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct HlasitostZnacky {
    pub skladba: Option<f64>,
    pub spicka_skladby: Option<f64>,
    pub album: Option<f64>,
    pub spicka_albumu: Option<f64>,
}

impl HlasitostZnacky {
    pub fn je(&self) -> bool {
        self.skladba.is_some() || self.album.is_some()
    }
}

/// „-6.48 dB“, „+1,2 dB“ → −6.48 / 1.2.
fn zisk_z_textu(t: &str) -> Option<f64> {
    let t = t
        .trim()
        .trim_end_matches(|c: char| c.is_alphabetic() || c == ' ');
    t.trim()
        .trim_start_matches('+')
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|x| x.is_finite() && x.abs() < 64.0)
}

fn spicka_z_textu(t: &str) -> Option<f64> {
    t.trim()
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|x| x.is_finite() && *x >= 0.0)
}

/// Hlasitosť zo značiek: ReplayGain, v Opus R128 (prevedené na ReplayGain).
fn hlasitost_z(daj: impl Fn(&str) -> Option<String>) -> HlasitostZnacky {
    let r128 = |k: &str| {
        daj(k)
            .and_then(|x| x.trim().parse::<i32>().ok())
            .map(hlasitost::rg_z_r128)
    };
    HlasitostZnacky {
        skladba: daj("replaygain_track_gain")
            .and_then(|x| zisk_z_textu(&x))
            .or_else(|| r128("r128_track_gain")),
        spicka_skladby: daj("replaygain_track_peak").and_then(|x| spicka_z_textu(&x)),
        album: daj("replaygain_album_gain")
            .and_then(|x| zisk_z_textu(&x))
            .or_else(|| r128("r128_album_gain")),
        spicka_albumu: daj("replaygain_album_peak").and_then(|x| spicka_z_textu(&x)),
    }
}

/// Hlasitosť zo značiek ffprobe.
pub fn hlasitost_z_ffprobe(m: &BTreeMap<String, String>) -> HlasitostZnacky {
    hlasitost_z(|k| m.get(k).cloned())
}

/// Obrázok obalu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Obal {
    pub data: Vec<u8>,
    /// „image/jpeg“ alebo „image/png“
    pub mime: &'static str,
}

impl Obal {
    /// Obal z bajtov obrázka (len JPEG a PNG – tie prečíta každý prehrávač).
    pub fn z_dat(data: Vec<u8>) -> Option<Self> {
        let mime = if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
            "image/jpeg"
        } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            "image/png"
        } else {
            return None;
        };
        Some(Obal { data, mime })
    }

    pub fn zo_suboru(p: &Path) -> Option<Self> {
        let m = std::fs::metadata(p).ok()?;
        if m.len() > 32 * 1024 * 1024 {
            return None;
        }
        Self::z_dat(std::fs::read(p).ok()?)
    }

    pub fn pripona(&self) -> &'static str {
        if self.mime == "image/png" {
            "png"
        } else {
            "jpg"
        }
    }

    fn obrazok(&self) -> Picture {
        Picture::unchecked(self.data.clone())
            .pic_type(PictureType::CoverFront)
            .mime_type(if self.mime == "image/png" {
                MimeType::Png
            } else {
                MimeType::Jpeg
            })
            .build()
    }
}

/// Mená obalov v priečinku albumu (bez ohľadu na veľké písmená), v poradí, ako sa hľadajú.
pub const OBALY_PRIECINKA: [&str; 6] = [
    "cover.jpg",
    "folder.jpg",
    "front.jpg",
    "cover.png",
    "folder.png",
    "front.png",
];

/// Obal v priečinku (`cover.jpg`, `folder.jpg`, `front.jpg`, aj PNG).
pub fn obal_v_priecinku(priecinok: &Path) -> Option<PathBuf> {
    let polozky: Vec<PathBuf> = std::fs::read_dir(priecinok)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    OBALY_PRIECINKA.iter().find_map(|meno| {
        polozky
            .iter()
            .find(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(meno))
            })
            .cloned()
    })
}

/// Čo sa prečítalo zo súboru.
#[derive(Debug, Clone, Default)]
pub struct Precitane {
    pub znacky: Znacky,
    pub obal: Option<Obal>,
    pub hlasitost: HlasitostZnacky,
}

/// Otvorí súbor pre lofty – formát podľa obsahu, nie podľa prípony (dočasné súbory výsledkov
/// majú vlastnú príponu a pôvodná prípona môže klamať).
fn otvor(subor: &Path) -> Result<lofty::file::TaggedFile, String> {
    lofty::probe::Probe::open(subor)
        .map_err(|e| e.to_string())?
        .guess_file_type()
        .map_err(|e| e.to_string())?
        .read()
        .map_err(|e| e.to_string())
}

/// Prečíta značky, obal a hodnoty ReplayGain (lofty). `None` = formát, ktorý lofty nepozná.
pub fn precitaj(subor: &Path) -> Option<Precitane> {
    let f = otvor(subor).ok()?;
    let tag = f.primary_tag().or_else(|| f.first_tag());
    let Some(tag) = tag else {
        return Some(Precitane::default());
    };
    // aj z ostatných značiek súboru (napr. ID3v1 popri prázdnom ID3v2)
    let mut z = Znacky::z_tagu(tag);
    for t in f.tags() {
        let d = Znacky::z_tagu(t);
        let dopln = |a: &mut String, b: String| {
            if a.is_empty() {
                *a = b
            }
        };
        dopln(&mut z.interpret, d.interpret);
        dopln(&mut z.interpret_albumu, d.interpret_albumu);
        dopln(&mut z.album, d.album);
        dopln(&mut z.rok, d.rok);
        dopln(&mut z.zaner, d.zaner);
        dopln(&mut z.nazov, d.nazov);
        z.cislo = z.cislo.or(d.cislo);
        z.skladieb = z.skladieb.or(d.skladieb);
        z.disk = z.disk.or(d.disk);
        z.diskov = z.diskov.or(d.diskov);
    }
    let obrazky = tag.pictures();
    let obal = obrazky
        .iter()
        .find(|p| p.pic_type() == PictureType::CoverFront)
        .or_else(|| obrazky.first())
        .and_then(|p| Obal::z_dat(p.data().to_vec()));
    let rg = |k: ItemKey| tag.get_string(k).map(str::to_string);
    let h = hlasitost_z(|k| match k {
        "replaygain_track_gain" => rg(ItemKey::ReplayGainTrackGain),
        "replaygain_track_peak" => rg(ItemKey::ReplayGainTrackPeak),
        "replaygain_album_gain" => rg(ItemKey::ReplayGainAlbumGain),
        "replaygain_album_peak" => rg(ItemKey::ReplayGainAlbumPeak),
        "r128_track_gain" => rg(ItemKey::R128TrackGain),
        "r128_album_gain" => rg(ItemKey::R128AlbumGain),
        _ => None,
    });
    Some(Precitane {
        znacky: z,
        obal,
        hlasitost: h,
    })
}

/// Dá sa do súboru zapisovať cez lofty?
pub fn zapisatelny(subor: &Path) -> bool {
    otvor(subor).is_ok()
}

/// Čo zapísať o hlasitosti.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ZapisHlasitosti {
    /// značky hlasitosti nechať tak, ako sú
    Nechat,
    /// staré značky odstrániť (zvuk sa zmenil, neplatia)
    Odstranit,
    /// zapísať ReplayGain (zisky v dB voči −18 LUFS, špičky lineárne); do Opus ako R128
    Zapisat(HlasitostZnacky),
}

/// Čo urobiť s obalom.
#[derive(Debug, Clone, PartialEq)]
pub enum ZapisObalu {
    Nechat,
    Odstranit,
    Nastavit(Obal),
}

fn daj_text(t: &mut Tag, k: ItemKey, x: &str) {
    let x = x.trim();
    if x.is_empty() {
        t.remove_key(k);
    } else {
        t.insert_text(k, x.to_string());
    }
}

fn daj_cislo(t: &mut Tag, x: Option<u32>, daj: fn(&mut Tag, u32), zmaz: fn(&mut Tag)) {
    match x.filter(|n| *n > 0) {
        Some(n) => daj(t, n),
        None => zmaz(t),
    }
}

/// Kľúče hlasitosti, ktoré sa zapisujú (alebo mažú).
const KLUCE_RG: [ItemKey; 4] = [
    ItemKey::ReplayGainTrackGain,
    ItemKey::ReplayGainTrackPeak,
    ItemKey::ReplayGainAlbumGain,
    ItemKey::ReplayGainAlbumPeak,
];
const KLUCE_R128: [ItemKey; 2] = [ItemKey::R128TrackGain, ItemKey::R128AlbumGain];

/// Hodnoty značiek hlasitosti pre formát: Opus → `R128_*` (celé čísla), ostatné → ReplayGain.
pub fn polozky_hlasitosti(h: &HlasitostZnacky, opus: bool) -> Vec<(ItemKey, String)> {
    let mut v = vec![];
    if opus {
        if let Some(z) = h.skladba {
            v.push((ItemKey::R128TrackGain, hlasitost::r128_z_rg(z).to_string()));
        }
        if let Some(z) = h.album {
            v.push((ItemKey::R128AlbumGain, hlasitost::r128_z_rg(z).to_string()));
        }
        return v;
    }
    let spicka = |x: f64| format!("{x:.6}");
    if let Some(z) = h.skladba {
        v.push((ItemKey::ReplayGainTrackGain, hlasitost::text_zisku_rg(z)));
    }
    if let Some(s) = h.spicka_skladby {
        v.push((ItemKey::ReplayGainTrackPeak, spicka(s)));
    }
    if let Some(z) = h.album {
        v.push((ItemKey::ReplayGainAlbumGain, hlasitost::text_zisku_rg(z)));
    }
    if let Some(s) = h.spicka_albumu {
        v.push((ItemKey::ReplayGainAlbumPeak, spicka(s)));
    }
    v
}

/// Kľúč značky hlasitosti pre WMA (atribúty ASF, ako ich čítajú prehrávače).
pub fn kluc_wma(k: &ItemKey) -> &'static str {
    match k {
        ItemKey::ReplayGainTrackGain => "replaygain_track_gain",
        ItemKey::ReplayGainTrackPeak => "replaygain_track_peak",
        ItemKey::ReplayGainAlbumGain => "replaygain_album_gain",
        ItemKey::ReplayGainAlbumPeak => "replaygain_album_peak",
        _ => "",
    }
}

/// Zapíše značky, obal a hlasitosť do súboru (lofty). MP3 a WAV dostanú ID3v2.3.
pub fn zapis(
    subor: &Path,
    z: &Znacky,
    obal: &ZapisObalu,
    h: &ZapisHlasitosti,
) -> Result<(), String> {
    let mut f = otvor(subor).map_err(|e| format!("značky sa nedajú zapísať ({e})"))?;
    let hlavny = f.primary_tag_type();
    if f.tag(hlavny).is_none() {
        f.insert_tag(Tag::new(hlavny));
    }
    let opus = f.file_type() == FileType::Opus;
    let typy: Vec<_> = f.tags().iter().map(|t| t.tag_type()).collect();
    for typ in typy {
        let Some(t) = f.tag_mut(typ) else { continue };
        daj_text(t, ItemKey::TrackArtist, &z.interpret);
        daj_text(t, ItemKey::AlbumArtist, &z.interpret_albumu);
        daj_text(t, ItemKey::AlbumTitle, &z.album);
        t.remove_key(ItemKey::Year);
        daj_text(t, ItemKey::RecordingDate, &z.rok);
        daj_text(t, ItemKey::Genre, &z.zaner);
        daj_text(t, ItemKey::TrackTitle, &z.nazov);
        daj_cislo(t, z.cislo, |t, n| t.set_track(n), |t| t.remove_track());
        daj_cislo(
            t,
            z.skladieb,
            |t, n| t.set_track_total(n),
            |t| t.remove_track_total(),
        );
        daj_cislo(t, z.disk, |t, n| t.set_disk(n), |t| t.remove_disk());
        daj_cislo(
            t,
            z.diskov,
            |t, n| t.set_disk_total(n),
            |t| t.remove_disk_total(),
        );
        // REPLAYGAIN_* do Opus nepatrí ani pri „nechať“ (mohol ho tam dať FFmpeg zo zdroja)
        if opus {
            for k in KLUCE_RG {
                t.remove_key(k);
            }
        }
        match h {
            ZapisHlasitosti::Nechat => {}
            ZapisHlasitosti::Odstranit | ZapisHlasitosti::Zapisat(_) => {
                for k in KLUCE_RG.into_iter().chain(KLUCE_R128) {
                    t.remove_key(k);
                }
            }
        }
        if let ZapisHlasitosti::Zapisat(x) = h {
            for (k, hodnota) in polozky_hlasitosti(x, opus) {
                t.insert_text(k, hodnota);
            }
        }
        match obal {
            ZapisObalu::Nechat => {}
            ZapisObalu::Odstranit => {
                t.remove_picture_type(PictureType::CoverFront);
                t.remove_picture_type(PictureType::Other);
            }
            ZapisObalu::Nastavit(o) => {
                t.remove_picture_type(PictureType::CoverFront);
                t.remove_picture_type(PictureType::Other);
                t.push_picture(o.obrazok());
            }
        }
    }
    let mut moznosti = WriteOptions::default();
    let moznosti = moznosti.use_id3v23(true);
    f.save_to_path(subor, moznosti)
        .map_err(|e| format!("značky sa nedajú zapísať ({e})"))
}

// ---------------------------------------------------------------------------------------------
// WMA (ASF): obal ako WM/Picture
// ---------------------------------------------------------------------------------------------

/// GUID objektov ASF tak, ako sú uložené v súbore.
const ASF_HLAVICKA: [u8; 16] = [
    0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE, 0x6C,
];
const ASF_VLASTNOSTI: [u8; 16] = [
    0xA1, 0xDC, 0xAB, 0x8C, 0x47, 0xA9, 0xCF, 0x11, 0x8E, 0xE4, 0x00, 0xC0, 0x0C, 0x20, 0x53, 0x65,
];
const ASF_ROZSIRENY_POPIS: [u8; 16] = [
    0x40, 0xA4, 0xD0, 0xD2, 0x07, 0xE3, 0xD2, 0x11, 0x97, 0xF0, 0x00, 0xA0, 0xC9, 0x5E, 0xA8, 0x50,
];

/// Najväčší obal, ktorý sa zmestí do WM/Picture v rozšírenom popise obsahu (dĺžka hodnoty je
/// 16-bitová); väčší treba vopred zmenšiť.
pub const NAJVIAC_OBAL_WMA: usize = 65_535 - 64;

fn u16le(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
fn u64le(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?))
}

fn utf16(t: &str) -> Vec<u8> {
    t.encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect()
}

fn meno_popisu(b: &[u8]) -> String {
    let jednotky: Vec<u16> = b
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|c| *c != 0)
        .collect();
    String::from_utf16_lossy(&jednotky)
}

/// Hodnota WM/Picture: typ obrázka, dĺžka, MIME, popis, dáta.
fn hodnota_obrazka(o: &Obal) -> Vec<u8> {
    let mut v = vec![3u8]; // predný obal
    v.extend((o.data.len() as u32).to_le_bytes());
    v.extend(utf16(o.mime));
    v.extend(utf16(""));
    v.extend(&o.data);
    v
}

/// Nová hlavička ASF s obalom: v rozšírenom popise obsahu sa starý WM/Picture nahradí novým
/// (rozšírený popis sa vytvorí, ak chýba). Vráti novú hlavičku; `zvysok` je dĺžka súboru za
/// pôvodnou hlavičkou (pre veľkosť súboru vo vlastnostiach).
fn hlavicka_s_obalom(h: &[u8], o: &Obal, zvysok: u64) -> Result<Vec<u8>, String> {
    let zle = || "súbor nie je platné WMA".to_string();
    if h.len() < 30 || h[..16] != ASF_HLAVICKA {
        return Err(zle());
    }
    let pocet = u32::from_le_bytes(h[24..28].try_into().unwrap()) as usize;
    let mut deti: Vec<Vec<u8>> = vec![];
    let mut poz = 30usize;
    for _ in 0..pocet {
        let velkost = u64le(h, poz + 16).ok_or_else(zle)? as usize;
        if velkost < 24 || poz + velkost > h.len() {
            return Err(zle());
        }
        deti.push(h[poz..poz + velkost].to_vec());
        poz += velkost;
    }
    let hodnota = hodnota_obrazka(o);
    if hodnota.len() > u16::MAX as usize {
        return Err("obal je pre WMA priveľký".into());
    }
    let mut popis = utf16("WM/Picture");
    let mut novy = (popis.len() as u16).to_le_bytes().to_vec();
    novy.append(&mut popis);
    novy.extend(1u16.to_le_bytes()); // pole bajtov
    novy.extend((hodnota.len() as u16).to_le_bytes());
    novy.extend(hodnota);
    // rozšírený popis: ponechať ostatné položky, WM/Picture nahradiť
    let mut polozky: Vec<Vec<u8>> = vec![];
    for d in deti.iter_mut().filter(|d| d[..16] == ASF_ROZSIRENY_POPIS) {
        let n = u16le(d, 24).ok_or_else(zle)? as usize;
        let mut p = 26usize;
        for _ in 0..n {
            let dm = u16le(d, p).ok_or_else(zle)? as usize;
            let dh = u16le(d, p + 4 + dm).ok_or_else(zle)? as usize;
            let koniec = p + 6 + dm + dh;
            if koniec > d.len() {
                return Err(zle());
            }
            let meno = meno_popisu(&d[p + 2..p + 2 + dm]);
            if !meno.eq_ignore_ascii_case("WM/Picture") {
                polozky.push(d[p..koniec].to_vec());
            }
            p = koniec;
        }
        d.clear();
    }
    deti.retain(|d| !d.is_empty());
    polozky.push(novy);
    if polozky.len() > u16::MAX as usize {
        return Err(zle());
    }
    let telo: Vec<u8> = polozky.concat();
    let mut popis_obj = ASF_ROZSIRENY_POPIS.to_vec();
    popis_obj.extend(((telo.len() + 26) as u64).to_le_bytes());
    popis_obj.extend((polozky.len() as u16).to_le_bytes());
    popis_obj.extend(telo);
    deti.push(popis_obj);
    let dlzka: usize = 30 + deti.iter().map(Vec::len).sum::<usize>();
    let subor = dlzka as u64 + zvysok;
    for d in deti.iter_mut().filter(|d| d[..16] == ASF_VLASTNOSTI) {
        if d.len() >= 48 {
            d[40..48].copy_from_slice(&subor.to_le_bytes());
        }
    }
    let mut out = ASF_HLAVICKA.to_vec();
    out.extend((dlzka as u64).to_le_bytes());
    out.extend((deti.len() as u32).to_le_bytes());
    out.extend(&h[28..30]);
    for d in deti {
        out.extend(d);
    }
    Ok(out)
}

/// Vloží obal do súboru WMA (WM/Picture). Obal musí byť menší ako [`NAJVIAC_OBAL_WMA`].
pub fn vloz_obal_asf(subor: &Path, o: &Obal) -> Result<(), String> {
    let chyba = |e: std::io::Error| format!("obal sa nedá zapísať: {e}");
    let mut f = std::fs::File::open(subor).map_err(chyba)?;
    let mut zaklad = [0u8; 30];
    f.read_exact(&mut zaklad).map_err(chyba)?;
    if zaklad[..16] != ASF_HLAVICKA {
        return Err("súbor nie je platné WMA".into());
    }
    let dlzka = u64le(&zaklad, 16).unwrap_or(0);
    let celkom = f.metadata().map_err(chyba)?.len();
    if !(30..=64 * 1024 * 1024).contains(&dlzka) || dlzka > celkom {
        return Err("súbor nie je platné WMA".into());
    }
    let mut h = vec![0u8; dlzka as usize];
    f.seek(SeekFrom::Start(0)).map_err(chyba)?;
    f.read_exact(&mut h).map_err(chyba)?;
    let nova = hlavicka_s_obalom(&h, o, celkom - dlzka)?;
    let docasny = subor.with_extension("kometa-obal");
    let mut zapis = || -> std::io::Result<()> {
        let mut w = std::io::BufWriter::new(std::fs::File::create(&docasny)?);
        w.write_all(&nova)?;
        f.seek(SeekFrom::Start(dlzka))?;
        std::io::copy(&mut f, &mut w)?;
        w.flush()?;
        Ok(())
    };
    if let Err(e) = zapis() {
        let _ = std::fs::remove_file(&docasny);
        return Err(chyba(e));
    }
    drop(f);
    std::fs::rename(&docasny, subor).map_err(chyba)
}

#[cfg(test)]
mod skusky {
    use super::*;

    #[test]
    fn znacky_z_ffprobe() {
        let m: BTreeMap<String, String> = [
            ("title", "Hviezdy nad Tatrami"),
            ("artist", "Zlatá Kométa"),
            ("album_artist", "Zlatá Kométa"),
            ("album", "Nočná obloha"),
            ("date", "2024-05-01"),
            ("genre", "Pop"),
            ("track", "3/12"),
            ("disc", "1"),
            ("replaygain_track_gain", "-6.48 dB"),
            ("replaygain_track_peak", "0.988553"),
            ("r128_album_gain", "-2939"),
        ]
        .into_iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
        let z = Znacky::z_ffprobe(&m);
        assert_eq!(
            (z.cislo, z.skladieb, z.disk, z.diskov),
            (Some(3), Some(12), Some(1), None)
        );
        assert_eq!((z.rok.as_str(), z.rok_cislom()), ("2024-05-01", Some(2024)));
        assert_eq!(z.interpret, "Zlatá Kométa");
        let h = hlasitost_z_ffprobe(&m);
        assert_eq!(h.skladba, Some(-6.48));
        assert_eq!(h.spicka_skladby, Some(0.988553));
        assert!((h.album.unwrap() - -6.48).abs() < 0.01);
        assert_eq!(zisk_z_textu("+1,5 dB"), Some(1.5));
        assert_eq!(zisk_z_textu("nič"), None);
        let f = z.pre_ffmpeg();
        assert!(f.contains(&("track".into(), "3/12".into())));
        assert!(f.contains(&("disc".into(), "1".into())));
    }

    #[test]
    fn hlasitost_podla_formatu() {
        let h = HlasitostZnacky {
            skladba: Some(-6.484),
            spicka_skladby: Some(0.98855),
            album: Some(-7.0),
            spicka_albumu: Some(1.0),
        };
        let rg = polozky_hlasitosti(&h, false);
        assert_eq!(
            rg,
            [
                (ItemKey::ReplayGainTrackGain, "-6.48 dB".to_string()),
                (ItemKey::ReplayGainTrackPeak, "0.988550".to_string()),
                (ItemKey::ReplayGainAlbumGain, "-7.00 dB".to_string()),
                (ItemKey::ReplayGainAlbumPeak, "1.000000".to_string()),
            ]
        );
        // Opus: len R128, celé čísla Q7.8 voči −23 LUFS, bez špičiek
        let opus = polozky_hlasitosti(&h, true);
        assert_eq!(
            opus,
            [
                (ItemKey::R128TrackGain, "-2940".to_string()),
                (ItemKey::R128AlbumGain, "-3072".to_string()),
            ]
        );
        assert_eq!(
            kluc_wma(&ItemKey::ReplayGainAlbumPeak),
            "replaygain_album_peak"
        );
    }

    #[test]
    fn obal_a_priecinok() {
        assert_eq!(
            Obal::z_dat(vec![0xFF, 0xD8, 0xFF, 0xE0]).unwrap().pripona(),
            "jpg"
        );
        assert_eq!(
            Obal::z_dat(b"\x89PNG\r\n\x1a\n...".to_vec()).unwrap().mime,
            "image/png"
        );
        assert!(Obal::z_dat(b"GIF89a".to_vec()).is_none());
        let d = std::env::temp_dir().join(format!("kometa-obal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(obal_v_priecinku(&d), None);
        std::fs::write(d.join("Front.JPG"), b"x").unwrap();
        assert_eq!(obal_v_priecinku(&d), Some(d.join("Front.JPG")));
        std::fs::write(d.join("folder.jpg"), b"x").unwrap();
        assert_eq!(obal_v_priecinku(&d), Some(d.join("folder.jpg")));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Najmenšie WMA: hlavička s vlastnosťami súboru, rozšíreným popisom (jedna značka a starý
    /// obrázok) a za ňou „dáta“.
    fn male_wma(s_popisom: bool) -> Vec<u8> {
        let mut vlastnosti = ASF_VLASTNOSTI.to_vec();
        vlastnosti.extend(104u64.to_le_bytes());
        vlastnosti.extend([0u8; 80]);
        let mut deti = vec![vlastnosti];
        if s_popisom {
            let mut polozky = vec![];
            for (meno, hodnota) in [
                ("WM/AlbumTitle", utf16("Album")),
                ("WM/Picture", vec![7u8; 9]),
            ] {
                let m = utf16(meno);
                let mut p = (m.len() as u16).to_le_bytes().to_vec();
                p.extend(m);
                p.extend(0u16.to_le_bytes());
                p.extend((hodnota.len() as u16).to_le_bytes());
                p.extend(hodnota);
                polozky.push(p);
            }
            let telo = polozky.concat();
            let mut d = ASF_ROZSIRENY_POPIS.to_vec();
            d.extend(((telo.len() + 26) as u64).to_le_bytes());
            d.extend(2u16.to_le_bytes());
            d.extend(telo);
            deti.push(d);
        }
        let dlzka = 30 + deti.iter().map(Vec::len).sum::<usize>();
        let mut h = ASF_HLAVICKA.to_vec();
        h.extend((dlzka as u64).to_le_bytes());
        h.extend((deti.len() as u32).to_le_bytes());
        h.extend([1, 2]);
        for d in deti {
            h.extend(d);
        }
        h.extend(b"DATA-OBJEKT");
        h
    }

    fn polozky_popisu(h: &[u8]) -> Vec<(String, Vec<u8>)> {
        let pocet = u32::from_le_bytes(h[24..28].try_into().unwrap());
        let mut o = 30;
        let mut out = vec![];
        for _ in 0..pocet {
            let v = u64le(h, o + 16).unwrap() as usize;
            if h[o..o + 16] == ASF_ROZSIRENY_POPIS {
                let n = u16le(h, o + 24).unwrap();
                let mut p = o + 26;
                for _ in 0..n {
                    let dm = u16le(h, p).unwrap() as usize;
                    let dh = u16le(h, p + 4 + dm).unwrap() as usize;
                    out.push((
                        meno_popisu(&h[p + 2..p + 2 + dm]),
                        h[p + 6 + dm..p + 6 + dm + dh].to_vec(),
                    ));
                    p += 6 + dm + dh;
                }
            }
            o += v;
        }
        out
    }

    #[test]
    fn obal_do_wma() {
        let o = Obal::z_dat(vec![0xFF, 0xD8, 0xFF, 1, 2, 3]).unwrap();
        for s_popisom in [true, false] {
            let d = std::env::temp_dir()
                .join(format!("kometa-wma-{}-{s_popisom}.wma", std::process::id()));
            std::fs::write(&d, male_wma(s_popisom)).unwrap();
            vloz_obal_asf(&d, &o).unwrap();
            let b = std::fs::read(&d).unwrap();
            let dlzka = u64le(&b, 16).unwrap() as usize;
            // dáta za hlavičkou ostali, veľkosť súboru vo vlastnostiach sedí
            assert_eq!(&b[dlzka..], b"DATA-OBJEKT");
            assert_eq!(u64le(&b, 30 + 40).unwrap(), b.len() as u64);
            let p = polozky_popisu(&b);
            let obrazky: Vec<_> = p.iter().filter(|(m, _)| m == "WM/Picture").collect();
            assert_eq!(obrazky.len(), 1, "{p:?}");
            let h = &obrazky[0].1;
            assert_eq!(h[0], 3);
            assert_eq!(u32::from_le_bytes(h[1..5].try_into().unwrap()), 6);
            assert!(h.ends_with(&[0xFF, 0xD8, 0xFF, 1, 2, 3]));
            assert_eq!(meno_popisu(&h[5..]), "image/jpeg");
            assert_eq!(
                p.iter().any(|(m, _)| m == "WM/AlbumTitle"),
                s_popisom,
                "ostatné značky ostali"
            );
            let _ = std::fs::remove_file(&d);
        }
        let zly = std::env::temp_dir().join(format!("kometa-zle-{}.wma", std::process::id()));
        std::fs::write(&zly, b"toto nie je ASF, ale nieco ine").unwrap();
        assert!(vloz_obal_asf(&zly, &o).is_err());
        let _ = std::fs::remove_file(&zly);
    }
}
