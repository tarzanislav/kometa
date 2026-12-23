//! Stiahnutie jednej položky frontu.
//!
//! Poradie: Webshare/Fastshare → účty; služby, ktoré pozná len yt-dlp (YouTube…) → yt-dlp;
//! všetko ostatné vlastným jadrom (stránka → skener, prehrávač, stream, súbor). Keď jadro na stránke
//! nič nenájde alebo službu nepozná a yt-dlp je po ruke, skúsi sa yt-dlp.

use super::fronta::{self, Nova, Polozka, Stav};
use super::ytdlp::{self, FormatNa, Spolocne};
use super::zdroje::{self, bezpecny_nazov};
use super::Vnutro;
use crate::chyba::{Chyba, Vysledok};
use crate::http::{self, Moznosti};
use crate::klient::{self, s_priponou, Nastavenia};
use crate::spajanie::{self, Vstup};
use crate::stream;
use crate::udalosti::{Hlasic, Udalost};
use crate::web::riesenie::{self, Ciel};
use crate::web::vzory;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio_util::sync::CancellationToken;

pub enum Koniec {
    Subor(PathBuf),
    /// stránka mala viac videí – pridali sa do frontu
    Rozbalene(usize),
}

/// Služby, ktoré jadro nesťahuje samo – idú rovno do yt-dlp.
fn len_ytdlp(url: &str) -> bool {
    if let Some(p) = vzory::prehravac(url) {
        return !matches!(
            p.poskytovatel,
            "Vimeo" | "JW Player" | "Wistia" | "Cloudflare Stream" | "Bunny Stream"
        );
    }
    matches!(
        zdroje::nazov_zdroja(url),
        "YouTube" | "TikTok" | "Instagram" | "Facebook" | "X/Twitter"
    )
}

/// Úloha jednej položky: stiahne ju a zapíše výsledok do frontu.
pub async fn prace(v: Arc<Vnutro>, id: String, zrusenie: CancellationToken) {
    let Some(p) = v.fronta.lock().unwrap().najdi(&id).cloned() else {
        return;
    };
    let h = hlasic_polozky(&v, &id);
    // šetrné sťahovanie: strop rýchlosti platí pre všetky spojenia tejto položky (zmena
    // v nastaveniach platí hneď); spoločný strop celej Komety (šetrenie linky) platí vždy
    let brzda = p.setrne.then(|| {
        crate::brzda::nastav_setrnu(setrna_rychlost(&v));
        crate::brzda::Brzda::setrna()
    });
    let mut vysledok = crate::brzda::s_brzdou(brzda, stiahni(&v, &p, &zrusenie, &h)).await;
    // bez prípony („.bin“): podľa obsahu súboru – MKV, MP4, RAR…
    if let Ok(Koniec::Subor(c)) = &vysledok {
        if let Some(novy) = oprav_priponu(c).await {
            v.zapis(format!(
                "Prípona podľa obsahu: {}",
                novy.file_name().unwrap_or_default().to_string_lossy()
            ));
            vysledok = Ok(Koniec::Subor(novy));
        }
    }
    // skutočná veľkosť výsledku (pri streamoch sa počas sťahovania len odhaduje)
    let velkost = match &vysledok {
        Ok(Koniec::Subor(c)) => tokio::fs::metadata(c).await.ok().map(|m| m.len()),
        _ => None,
    };
    {
        let mut f = v.fronta.lock().unwrap();
        f.behy.remove(&id);
        f.uprav(&id, |x| {
            x.rychlost = 0.0;
            match vysledok {
                Ok(Koniec::Subor(ref cesta)) => {
                    x.stav = Stav::Hotovo;
                    x.subor = cesta.to_string_lossy().into_owned();
                    x.hotovo =
                        velkost.unwrap_or_else(|| x.celkom.unwrap_or(x.hotovo).max(x.hotovo));
                    x.celkom = Some(x.hotovo);
                    x.docasne.clear();
                    x.podiel = None;
                    x.krok.clear();
                    // súbor z úložiska s názvom bez prípony (z odkazu): skutočný názov súboru
                    if x.nazov.is_empty()
                        || (x.zdroj == "Datoid" && !super::ucty::je_nazov_suboru(&x.nazov))
                    {
                        x.nazov = cesta
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                    }
                }
                Ok(Koniec::Rozbalene(n)) => {
                    x.stav = Stav::Rozbalene;
                    let stranka = if x.nazov.is_empty() {
                        x.url.clone()
                    } else {
                        x.nazov.clone()
                    };
                    x.nazov = format!("{stranka} – nájdené videá: {n}");
                }
                Err(Chyba::Pauza) => x.stav = Stav::Pauza,
                Err(Chyba::Heslo(ref t)) => {
                    x.stav = Stav::Chyba;
                    x.chyba = t.clone();
                    x.podrobnosti.clear();
                    x.treba_heslo = "subor".into();
                }
                Err(ref e) => {
                    let t = e.to_string();
                    let (kratka, podrobnosti) = match t.split_once("\n\nPodrobnosti: ") {
                        Some((a, b)) => (a.to_string(), b.to_string()),
                        None => (t, String::new()),
                    };
                    x.stav = Stav::Chyba;
                    x.chyba = kratka;
                    x.podrobnosti = podrobnosti;
                }
            }
        });
        f.uloz(true);
    }
    // video čaká na preklad titulkov IRIS: do radu prekladov až teraz (položka je hotová)
    let preklad = v
        .fronta
        .lock()
        .unwrap()
        .najdi(&id)
        .and_then(|x| x.preklad.clone())
        .filter(|x| x.stav == "caka" && !x.uloha.is_empty());
    if let (Ok(Koniec::Subor(_)), Some(x)) = (&vysledok, preklad) {
        super::preklady::spusti(&v, &x.uloha);
    }
    if let Ok(Koniec::Subor(c)) = &vysledok {
        if !p.lekcia.is_empty() {
            super::prehlad::po_stiahnuti(&p, c, dlzka_polozky(&v, &id));
        }
        skus_rozbalit(&v, &id, None, false);
    }
    if p.setrne && !matches!(vysledok, Err(Chyba::Pauza)) {
        prestavka(&v, velkost.unwrap_or(u64::MAX));
    }
    match &vysledok {
        Ok(Koniec::Subor(c)) => v.zapis(format!(
            "✔ Hotovo: {}",
            c.file_name().unwrap_or_default().to_string_lossy()
        )),
        Err(Chyba::Pauza) | Ok(_) => {}
        Err(e) => v.zapis(format!(
            "✖ {}: {}",
            if p.nazov.is_empty() { &p.url } else { &p.nazov },
            e.to_string().lines().next().unwrap_or("")
        )),
    }
    if !matches!(vysledok, Err(Chyba::Pauza)) {
        let p2 = v.fronta.lock().unwrap().najdi(&id).cloned();
        if let Some(p2) = p2 {
            super::jazyky::po_polozke(&v, &p2);
        }
    }
    v.naplanuj();
}

/// Strop rýchlosti šetrného sťahovania v bajtoch za sekundu (nastavenie v MB/s).
fn setrna_rychlost(v: &Vnutro) -> u64 {
    let mb = v
        .nastavenia
        .lock()
        .unwrap()
        .cislo("setrne_rychlost", 2)
        .clamp(1, 50) as u64;
    mb * 1024 * 1024
}

fn dlzka_polozky(v: &Vnutro, id: &str) -> Option<f64> {
    v.fronta.lock().unwrap().najdi(id).and_then(|p| p.dlzka)
}

/// Prestávka pred ďalšou šetrnou položkou: okolo nastavenej dĺžky (±⅓, aby požiadavky nechodili
/// v pravidelnom rytme), po malom súbore (materiál, < 5 MB) len krátka.
fn prestavka(v: &Arc<Vnutro>, velkost: u64) {
    let zaklad = v
        .nastavenia
        .lock()
        .unwrap()
        .cislo("setrne_pauza", 45)
        .clamp(0, 600) as f64;
    let nahoda = {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        // rozptýlenie bitov (nech nie je náhoda len z posledných číslic času)
        let x = (n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40;
        (x % 10_000) as f64 / 10_000.0
    };
    let mut s = zaklad * (2.0 / 3.0 + nahoda * 2.0 / 3.0);
    if velkost < 5 * 1024 * 1024 {
        s /= 6.0;
    }
    let d = std::time::Duration::from_secs_f64(s);
    let caka = {
        let mut f = v.fronta.lock().unwrap();
        f.setrne_od = Some(std::time::Instant::now() + d);
        f.polozky.iter().any(|p| p.setrne && p.stav == Stav::Caka)
    };
    if !caka || d.is_zero() {
        return;
    }
    v.zapis(format!(
        "🐢 Šetrné sťahovanie: ďalšie o {} s",
        s.round() as u64
    ));
    let v2 = Arc::downgrade(v);
    tokio::spawn(async move {
        tokio::time::sleep(d).await;
        if let Some(v) = v2.upgrade() {
            v.naplanuj();
        }
    });
}

/// Priebeh viacerých stôp (obraz, zvuky) ako jeden: stopy idú za sebou, celková veľkosť sa odhadne.
struct Sucet {
    stop: usize,
    index: usize,
    zaklad: u64,
    cast: Option<String>,
    posledne: u64,
}

fn hlasic_polozky(v: &Arc<Vnutro>, id: &str) -> (Hlasic, Arc<Mutex<Sucet>>) {
    let sucet = Arc::new(Mutex::new(Sucet {
        stop: 1,
        index: 0,
        zaklad: 0,
        cast: None,
        posledne: 0,
    }));
    let (v2, id2, s2) = (Arc::downgrade(v), id.to_string(), sucet.clone());
    let h: Hlasic = Arc::new(move |u| {
        let Some(v) = v2.upgrade() else { return };
        match u {
            Udalost::Priebeh {
                stiahnute,
                celkom,
                rychlost,
                cast,
            } => {
                let (hotovo, spolu) = {
                    let mut s = s2.lock().unwrap();
                    if s.cast.is_some() && cast.is_some() && s.cast != cast {
                        s.zaklad += s.posledne;
                        s.index += 1;
                    }
                    s.cast = cast;
                    s.posledne = stiahnute;
                    let hotovo = s.zaklad + stiahnute;
                    let spolu = celkom.map(|c| {
                        let tu = s.zaklad + c;
                        if s.stop <= 1 || s.index + 1 >= s.stop {
                            tu
                        } else {
                            (tu as f64 * s.stop as f64 / (s.index + 1) as f64) as u64
                        }
                    });
                    (hotovo, spolu)
                };
                let mut f = v.fronta.lock().unwrap();
                f.uprav(&id2, |x| {
                    x.hotovo = hotovo;
                    x.celkom = spolu.map(|c| c.max(hotovo));
                    x.rychlost = rychlost;
                });
                f.uloz(false);
            }
            Udalost::Info { sprava } => v.zapis(sprava),
            Udalost::Varovanie { sprava } => v.zapis(format!("⚠ {sprava}")),
            _ => {}
        }
    });
    (h, sucet)
}

fn uprav(v: &Vnutro, id: &str, f: impl FnOnce(&mut Polozka)) {
    v.fronta.lock().unwrap().uprav(id, f);
}

/// Cieľ položky: pri pokračovaní ten istý, inak nový súbor bez prepísania existujúceho.
fn ciel(v: &Vnutro, p: &Polozka, meno: &str, pripona: &str) -> PathBuf {
    if !p.ciel.is_empty() {
        return PathBuf::from(&p.ciel);
    }
    let priecinok = PathBuf::from(&p.priecinok);
    let kmen = bezpecny_nazov(meno, 180);
    let kmen = kmen
        .strip_suffix(&format!(".{pripona}"))
        .unwrap_or(&kmen)
        .to_string();
    // výber mena a jeho zápis pod jedným zámkom frontu: dve súbežné položky s rovnakým menom
    // (napr. dva odkazy na „Archiv.rar“) si nevyberú ten istý cieľ
    let mut f = v.fronta.lock().unwrap();
    let cudzie: Vec<PathBuf> = f
        .polozky
        .iter()
        .filter(|x| x.id != p.id && !x.ciel.is_empty())
        .map(|x| PathBuf::from(&x.ciel))
        .collect();
    let obsadene = |c: &Path| {
        c.exists()
            || s_priponou(c, ".part").exists()
            || s_priponou(c, ".kometa").exists()
            || cudzie.iter().any(|x| x == c)
    };
    let mut c = priecinok.join(format!("{kmen}.{pripona}"));
    // časť rozdeleného archívu nesmie dostať „(2)“ v mene (UnRAR by nenašiel ďalšie časti
    // a balík by sa rozpadol): pri zhode ide do podpriečinka „meno (2)“ – tam aj ďalšie časti
    if obsadene(&c) && super::archivy::je_delene(&c) {
        if let Some(a) = super::archivy::rozpoznaj(&c) {
            let subor = c.file_name().map(|n| n.to_os_string()).unwrap_or_default();
            if let Some(d) = (2..1000)
                .map(|i| priecinok.join(format!("{} ({i})", a.meno)))
                .find(|d| !obsadene(&d.join(&subor)))
            {
                let _ = std::fs::create_dir_all(&d);
                c = d.join(subor);
            }
        }
    }
    let mut n = 2;
    while obsadene(&c) {
        c = priecinok.join(format!("{kmen} ({n}).{pripona}"));
        n += 1;
    }
    let s = c.to_string_lossy().into_owned();
    f.uprav(&p.id, |x| x.ciel = s);
    c
}

/// Prípony, ktoré sa dajú poznať aj v názve „z odkazu“, kde sú bodky nahradené pomlčkami.
const ZNAME_PRIPONY: [&str; 26] = [
    "mkv", "mp4", "avi", "mov", "wmv", "m4v", "webm", "ts", "m2ts", "mpg", "mpeg", "flv", "mp3",
    "m4a", "flac", "wav", "ogg", "opus", "aac", "zip", "rar", "7z", "iso", "srt", "pdf", "epub",
];

/// Názov súboru z „slugu“ odkazu, kde sú bodky pomlčkami: „film-2025-1080p-mkv“ →
/// „film-2025-1080p.mkv“, „serial-part1-rar“ → „serial.part1.rar“ (aby sa časti archívu spoznali).
/// Názov, ktorý príponu už má, ostane.
pub(crate) fn nazov_zo_slugu(n: &str) -> String {
    if super::ucty::je_nazov_suboru(n) {
        return n.to_string();
    }
    let Some((a, b)) = n.rsplit_once(['-', '_']) else {
        return n.to_string();
    };
    if a.is_empty() || !ZNAME_PRIPONY.contains(&b.to_ascii_lowercase().as_str()) {
        return n.to_string();
    }
    // „…-part2“ pred príponou archívu je číslo časti
    if let Some((kmen, cast)) = a.rsplit_once(['-', '_']) {
        let cislo = cast.strip_prefix("part").unwrap_or("");
        if !kmen.is_empty() && !cislo.is_empty() && cislo.bytes().all(|c| c.is_ascii_digit()) {
            return format!("{kmen}.{cast}.{b}");
        }
    }
    format!("{a}.{b}")
}

/// Prípona podľa prvých bajtov súboru – keď ju nepovie ani server, ani názov.
pub(crate) fn pripona_podla_obsahu(b: &[u8]) -> Option<&'static str> {
    let zacina = |x: &[u8]| b.starts_with(x);
    let obsahuje = |x: &[u8]| b.windows(x.len()).any(|w| w == x);
    Some(if zacina(&[0x1A, 0x45, 0xDF, 0xA3]) {
        if obsahuje(b"webm") {
            "webm"
        } else {
            "mkv"
        }
    } else if b.len() >= 12 && &b[4..8] == b"ftyp" {
        match &b[8..12] {
            b"qt  " => "mov",
            b"M4A " | b"M4B " => "m4a",
            _ => "mp4",
        }
    } else if zacina(b"RIFF") && b.len() >= 12 && &b[8..12] == b"AVI " {
        "avi"
    } else if zacina(b"RIFF") && b.len() >= 12 && &b[8..12] == b"WAVE" {
        "wav"
    } else if zacina(b"Rar!\x1a\x07") {
        "rar"
    } else if zacina(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C]) {
        "7z"
    } else if zacina(b"PK\x03\x04") {
        "zip"
    } else if zacina(b"fLaC") {
        "flac"
    } else if zacina(b"OggS") {
        "ogg"
    } else if zacina(b"ID3") {
        "mp3"
    } else if zacina(b"FLV") {
        "flv"
    } else if zacina(b"%PDF") {
        "pdf"
    } else if zacina(&[0x30, 0x26, 0xB2, 0x75]) {
        "wmv"
    } else if zacina(&[0, 0, 1, 0xBA]) {
        "mpg"
    } else if b.len() > 376 && b[0] == 0x47 && b[188] == 0x47 && b[376] == 0x47 {
        "ts"
    } else {
        return None;
    })
}

/// Súbor stiahnutý s náhradnou príponou „.bin“ dostane správnu podľa obsahu (MKV, MP4, RAR…).
async fn oprav_priponu(c: &Path) -> Option<PathBuf> {
    if !c.extension().is_some_and(|e| e.eq_ignore_ascii_case("bin")) {
        return None;
    }
    let mut zaciatok = vec![0u8; 4096];
    let n = {
        use tokio::io::AsyncReadExt;
        let mut f = tokio::fs::File::open(c).await.ok()?;
        f.read(&mut zaciatok).await.ok()?
    };
    let pripona = pripona_podla_obsahu(&zaciatok[..n])?;
    let kmen = c.file_stem()?.to_string_lossy().into_owned();
    let dir = c.parent()?;
    let mut novy = dir.join(format!("{kmen}.{pripona}"));
    let mut i = 2;
    while novy.exists() {
        novy = dir.join(format!("{kmen} ({i}).{pripona}"));
        i += 1;
    }
    tokio::fs::rename(c, &novy).await.ok()?;
    Some(novy)
}

/// Cieľ pre súbor s názvom aj príponou (Webshare, Fastshare, priamy súbor).
pub fn ciel_suboru(v: &Vnutro, p: &Polozka, meno: &str) -> PathBuf {
    match meno.rsplit_once('.') {
        Some((a, b)) if (1..=5).contains(&b.len()) && !a.is_empty() => ciel(v, p, a, b),
        _ => ciel(v, p, meno, "bin"),
    }
}

pub(crate) fn nazov_z_adresy(url: &str) -> String {
    let cesta = url.split(['?', '#']).next().unwrap_or("");
    let posledny = cesta.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    let b = posledny.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(x) = u8::from_str_radix(&posledny[i + 1..i + 3], 16) {
                out.push(x);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    let s = String::from_utf8_lossy(&out).into_owned();
    if s.is_empty() || s.contains(':') {
        "kometa".into()
    } else {
        s
    }
}

async fn stiahni(
    v: &Arc<Vnutro>,
    p: &Polozka,
    z: &CancellationToken,
    h: &(Hlasic, Arc<Mutex<Sucet>>),
) -> Vysledok<Koniec> {
    if zdroje::ULOZISKA.contains(&p.zdroj.as_str()) {
        return super::ucty::stiahni(v, p, z, &h.0).await;
    }
    if let Some(o) = &p.jazyky {
        match super::jazyky::z_frontu(v, p, o, z).await {
            Err(Chyba::Nepodporovane(t)) => {
                v.zapis(format!(
                    "{}: {t} – sťahujem bežne",
                    if p.nazov.is_empty() { &p.url } else { &p.nazov }
                ));
            }
            r => return r.map(Koniec::Subor),
        }
    }
    let ytdlp = v.nastroje.ytdlp();
    if std::env::var("KOMETA_VZDY_YTDLP").is_ok_and(|x| x == "1") || len_ytdlp(&p.url) {
        let exe = ytdlp.ok_or_else(|| {
            Chyba::Ine(format!(
                "{} sťahuje pomocník yt-dlp, ktorý chýba – v Nastaveniach klikni na „Doinštalovať yt-dlp“.",
                zdroje::nazov_zdroja(&p.url).replace("Web", "Túto stránku")
            ))
        })?;
        return cez_ytdlp(v, p, z, h, &exe).await;
    }
    match nativne(v, p, z, h).await {
        Err(Chyba::Nepodporovane(t)) if !p.zo_skenu => match ytdlp {
            Some(exe) => {
                v.zapis(format!("Jadro: {t} – skúšam yt-dlp"));
                cez_ytdlp(v, p, z, h, &exe).await
            }
            None => Err(Chyba::Ine(format!(
                "{t}. Doinštaluj yt-dlp v Nastaveniach – pozná stovky ďalších služieb."
            ))),
        },
        Err(Chyba::Format(t)) if t.contains("nenašlo") && !p.zo_skenu => match ytdlp {
            Some(exe) => {
                v.zapis("Na stránke som nič nenašiel – skúšam yt-dlp");
                cez_ytdlp(v, p, z, h, &exe).await.map_err(|_| Chyba::Ine(t))
            }
            None => Err(Chyba::Ine(t)),
        },
        r => r,
    }
}

fn nastavenia_siete(v: &Vnutro, p: &Polozka) -> Nastavenia {
    let cookies = if p.prihlasenie {
        super::kurzy::cookies_pre(v, &p.url)
    } else {
        vec![]
    };
    let n = v.nastavenia.lock().unwrap();
    Nastavenia {
        cookies,
        referer: Some(p.referer.clone()).filter(|r| !r.is_empty()),
        hlavicky: vec![],
        spojenia: if p.setrne {
            1
        } else {
            n.cislo("connections", 4).clamp(1, 16) as usize
        },
        max_vyska: match p.format.as_str() {
            "1080" | "fhd" => Some(1080),
            "720" => Some(720),
            _ => None,
        },
        presna_vyska: p.format == "fhd",
        jazyky: n.jazyky(),
    }
}

fn zvukovy(format: &str) -> bool {
    matches!(format, "audio" | "mp3")
}

/// Vlastné jadro: stránka, prehrávač, stream alebo súbor.
async fn nativne(
    v: &Arc<Vnutro>,
    p: &Polozka,
    z: &CancellationToken,
    (h, sucet): &(Hlasic, Arc<Mutex<Sucet>>),
) -> Vysledok<Koniec> {
    if p.format == "mp3" && v.nastroje.ffmpeg().is_none() {
        return Err(Chyba::Ine("Prevod do MP3 potrebuje FFmpeg – vyber „Zvuk – pôvodná kvalita“ alebo nainštaluj FFmpeg.".into()));
    }
    let n = nastavenia_siete(v, p);
    let k = klient::klient(&n)?;
    // súbor (materiál kurzu – PDF, .txt s odkazom…): stiahne sa, ako je, bez hľadania videa
    if p.format == "subor" {
        let meno = Some(p.nazov.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| nazov_z_adresy(&p.url));
        let c = ciel_suboru(v, p, &meno);
        let m = Moznosti {
            spojenia: n.spojenia,
            ocakavana_velkost: None,
            zrusenie: z.clone(),
            hlasic: h.clone(),
        };
        return Ok(Koniec::Subor(
            http::stiahni(&k, http::pevna_url(p.url.clone()), &c, &m).await?,
        ));
    }
    let r = riesenie::vyries(&k, &p.url, n.referer.as_deref(), h).await?;
    if !p.zo_skenu && !r.dalsie.is_empty() {
        let vsetky: Vec<_> = r.nalez.iter().chain(r.dalsie.iter()).collect();
        let stranka = vsetky
            .first()
            .map(|x| x.nazov.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "Video".into());
        let nove: Vec<Nova> = vsetky
            .iter()
            .enumerate()
            .map(|(i, x)| Nova {
                url: x.url.clone(),
                format: p.format.clone(),
                priecinok: p.priecinok.clone(),
                nazov: format!(
                    "{} ({})",
                    if x.nazov.is_empty() {
                        &stranka
                    } else {
                        &x.nazov
                    },
                    i + 1
                ),
                zdroj: x.poskytovatel.clone(),
                referer: x.referer.clone(),
                heslo: p.heslo.clone(),
                zo_skenu: true,
                jazyky: None,
                nazvy: None,
                predpona: String::new(),
                prihlasenie: p.prihlasenie,
                setrne: p.setrne,
                // lekcia kurzu s viacerými videami: v prehľade kurzu bude prvé
                lekcia: if i == 0 {
                    p.lekcia.clone()
                } else {
                    String::new()
                },
            })
            .collect();
        let pocet = nove.len();
        v.fronta.lock().unwrap().pridaj(nove);
        v.zapis(format!(
            "✔ Na stránke je {pocet} videí – pridané do frontu."
        ));
        return Ok(Koniec::Rozbalene(pocet));
    }
    match r.ciel {
        Ciel::Stream {
            url,
            referer,
            nazov,
            poskytovatel,
        } => {
            let mut n2 = n.clone();
            if referer.is_some() {
                n2.referer = referer;
            }
            let k2 = klient::klient(&n2)?;
            let mut plan = stream::naplanuj(&k2, &url, &n2).await?;
            if zvukovy(&p.format) {
                let zvuky: Vec<_> = plan
                    .stopy
                    .iter()
                    .filter(|s| s.druh == "zvuk")
                    .cloned()
                    .collect();
                if !zvuky.is_empty() {
                    plan.stopy = zvuky.into_iter().take(1).collect();
                }
            }
            let len_zvuk = plan.stopy.iter().all(|s| s.druh == "zvuk");
            let meno = Some(p.nazov.clone())
                .filter(|t| !t.is_empty())
                .or(nazov.clone())
                .unwrap_or_else(|| {
                    let m = nazov_z_adresy(&url);
                    m.rsplit_once('.').map(|(a, _)| a.to_string()).unwrap_or(m)
                });
            uprav(v, &p.id, |x| {
                if x.nazov.is_empty() {
                    x.nazov = meno.clone();
                }
                if x.zdroj == "Web" {
                    x.zdroj = poskytovatel.clone();
                }
            });
            sucet.lock().unwrap().stop = plan.stopy.len().max(1);
            let pripona = if len_zvuk {
                "m4a"
            } else if p.format == "mp4" {
                "mp4"
            } else {
                "mkv"
            };
            let c = ciel(v, p, &meno, pripona);
            let vysledok = stream::stiahni(&k2, &plan, &c, &meno, n2.spojenia, z, h).await?;
            if p.format == "mp3" {
                return na_mp3(v, &vysledok).await.map(Koniec::Subor);
            }
            Ok(Koniec::Subor(vysledok))
        }
        Ciel::Subor {
            url,
            referer,
            nazov,
            pripona,
            poskytovatel,
        } => {
            let mut n2 = n.clone();
            if referer.is_some() {
                n2.referer = referer;
            }
            let k2 = klient::klient(&n2)?;
            let z_adresy = nazov_z_adresy(&url);
            let meno = match Some(p.nazov.clone()).filter(|t| !t.is_empty()).or(nazov) {
                Some(m) => match &pripona {
                    Some(x) if !m.to_ascii_lowercase().ends_with(&format!(".{x}")) => {
                        format!("{m}.{x}")
                    }
                    _ => m,
                },
                None => z_adresy,
            };
            uprav(v, &p.id, |x| {
                if x.nazov.is_empty() {
                    x.nazov = meno.clone();
                }
                if x.zdroj == "Web" && poskytovatel != "súbor" {
                    x.zdroj = poskytovatel.clone();
                }
            });
            let c = ciel_suboru(v, p, &meno);
            let m = Moznosti {
                spojenia: n2.spojenia,
                ocakavana_velkost: None,
                zrusenie: z.clone(),
                hlasic: h.clone(),
            };
            Ok(Koniec::Subor(
                http::stiahni(&k2, http::pevna_url(url), &c, &m).await?,
            ))
        }
    }
}

async fn na_mp3(v: &Vnutro, zdroj: &Path) -> Vysledok<PathBuf> {
    let ff = v
        .nastroje
        .ffmpeg()
        .ok_or_else(|| Chyba::Ine("Prevod do MP3 potrebuje FFmpeg.".into()))?;
    let ciel = zdroj.with_extension("mp3");
    let mut c = tokio::process::Command::new(ff);
    c.args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(zdroj)
        .args(["-vn", "-b:a", "192k"])
        .arg(&ciel);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000);
    let o = c.output().await?;
    if !o.status.success() {
        return Err(Chyba::Ine(format!(
            "Prevod do MP3 zlyhal: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        )));
    }
    let _ = tokio::fs::remove_file(zdroj).await;
    Ok(ciel)
}

fn pri_meta(v: &Arc<Vnutro>, id: &str) -> impl Fn(ytdlp::Meta) + Send + Sync {
    let (v, id) = (Arc::downgrade(v), id.to_string());
    move |m: ytdlp::Meta| {
        let Some(v) = v.upgrade() else { return };
        uprav(&v, &id, |x| {
            if x.nazov.is_empty() || x.zo_skenu {
                x.nazov = m.nazov.clone();
            }
            if !m.nahlad.is_empty() && x.nahlad.is_empty() {
                x.nahlad = m.nahlad.clone();
            }
            x.dlzka = m.dlzka.or(x.dlzka);
            if !m.autor.is_empty() {
                x.autor = m.autor.clone();
            }
        });
    }
}

/// yt-dlp len zistí formáty; vyberie, stiahne a spojí ich jadro vlastným kódom (bez FFmpeg).
/// Samotný yt-dlp s FFmpeg sťahuje len MP3 (treba prekódovať) a to, čo jadro nevie spojiť.
async fn cez_ytdlp(
    v: &Arc<Vnutro>,
    p: &Polozka,
    z: &CancellationToken,
    (h, sucet): &(Hlasic, Arc<Mutex<Sucet>>),
    exe: &Path,
) -> Vysledok<Koniec> {
    let ffmpeg = v.nastroje.ffmpeg();
    let (prehliadac, zvuk, spojenia, volby) = {
        let n = v.nastavenia.lock().unwrap();
        (
            n.text("cookies_browser"),
            n.text("audio_mode"),
            if p.setrne {
                1
            } else {
                n.cislo("connections", 4).clamp(1, 16) as usize
            },
            super::doplnky::Volby::z_nastaveni(&n),
        )
    };
    let spolocne = Spolocne {
        prehliadac,
        referer: p.referer.clone(),
        heslo: p.heslo.clone(),
    };
    let priecinok = PathBuf::from(&p.priecinok);
    let meta = pri_meta(v, &p.id);
    if p.format == "mp3" && ffmpeg.is_none() {
        return Err(Chyba::Ine("Prevod do MP3 potrebuje FFmpeg – vyber „Zvuk – pôvodná kvalita“ alebo nainštaluj FFmpeg.".into()));
    }
    let plny = std::env::var("KOMETA_YTDLP_PLNY").is_ok_and(|x| x == "1");
    let youtube = zdroje::nazov_zdroja(&p.url) == "YouTube";
    // vlastná cesta: formáty zistí yt-dlp, zvyšok jadro
    let (info, vyber) = if p.format == "mp3" || plny {
        (None, None)
    } else {
        let info = ytdlp::info(exe, &p.url, &spolocne, z).await?;
        let vyber = ytdlp::vyber_formaty(&info, &p.format, &zvuk);
        (Some(info), vyber)
    };
    // názov videa z YouTube podľa poradia jazykov (pôvodný názov z yt-dlp, preklady zo stránky)
    let volba = match (&info, youtube) {
        (Some(i), true) => {
            let st = super::jazyky::stopy(i);
            Some(super::jazyky::nazov_videa(v, &p.url, i, &st, p.nazvy.clone()).await)
        }
        (None, true) => {
            let poradie = v.nastavenia.lock().unwrap().jazyky_nazvov();
            let id = zdroje::id_youtube(&p.url).unwrap_or_default();
            let (n, vb) =
                super::nazvy_yt::pre_video(&id, p.nazvy.clone().unwrap_or_default(), &poradie)
                    .await;
            (!vb.nazov.is_empty()).then_some((n, vb))
        }
        _ => None,
    };
    if let Some((n, vb)) = &volba {
        uprav(v, &p.id, |x| {
            x.nazov = vb.nazov.clone();
            x.nazvy = Some(n.clone());
        });
    }
    // preložený názov (pri pôvodnom ostane názov z yt-dlp)
    let prelozeny = volba
        .as_ref()
        .filter(|(_, vb)| !vb.jazyk.is_empty())
        .map(|(n, vb)| (vb.nazov.clone(), n.povodny.clone()));
    if vyber.is_none() && (ffmpeg.is_some() || plny) {
        let (v2, id2) = (Arc::downgrade(v), p.id.clone());
        let docasny = move |t: String| {
            if let Some(v) = v2.upgrade() {
                uprav(&v, &id2, |x| {
                    if !x.docasne.contains(&t) {
                        x.docasne.push(t);
                    }
                });
            }
        };
        // yt-dlp sťahuje cez miestny proxy Komety: spoločný strop aj šetrná brzda platia hneď,
        // aj keď sa zmenia počas sťahovania; bez proxy (systémový proxy) aspoň pevný strop
        let pristup = if super::proxy::pouzit_pre_ytdlp() {
            super::proxy::globalny()
                .await
                .map(|x| x.pristup(crate::brzda::aktualna()))
        } else {
            None
        };
        let limit = match (
            p.setrne.then(|| setrna_rychlost(v)),
            crate::brzda::linka().strop(),
        ) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let u = ytdlp::Uloha {
            exe,
            ffmpeg: ffmpeg.as_deref(),
            url: &p.url,
            priecinok: &priecinok,
            format: &p.format,
            zvuk: &zvuk,
            spojenia,
            limit,
            proxy: pristup.as_ref().map(|x| x.adresa.clone()),
            spolocne,
            doplnky: super::doplnky::argumenty_ytdlp(volby, &p.format),
            nazov: prelozeny.as_ref().map(|x| x.0.clone()),
            predpona: p.predpona.clone(),
        };
        return ytdlp::stiahni(&u, z, h, &meta, &docasny)
            .await
            .map(Koniec::Subor);
    }
    let (Some(info), Some(vyber)) = (info, vyber) else {
        return Err(Chyba::Ine(
            "Pre toto video sa nenašiel formát, ktorý Kometa spojí sama. Vyber iný formát alebo nainštaluj FFmpeg."
                .into(),
        ));
    };
    meta(ytdlp::meta_z(&info));
    let formaty = vyber.formaty;
    let titul = match &prelozeny {
        Some((t, _)) => t.clone(),
        None => info
            .get("title")
            .and_then(|t| t.as_str())
            .unwrap_or("video")
            .to_string(),
    };
    let id_videa = info
        .get("id")
        .and_then(|t| t.as_str())
        .unwrap_or("")
        .to_string();
    let pripona = vyber.pripona.as_str();
    let meno = if id_videa.is_empty() {
        format!("{}{titul}", p.predpona)
    } else {
        format!(
            "{}{} [{id_videa}]",
            p.predpona,
            titul.chars().take(120).collect::<String>()
        )
    };
    let c = ciel(v, p, &meno, pripona);
    {
        let mut s = sucet.lock().unwrap();
        s.stop = formaty.len();
    }
    let mut vstupy = vec![];
    for f in &formaty {
        let cast = s_priponou(
            &c,
            &format!(
                ".f{}.{}",
                bezpecny_nazov(&f.id, 40),
                if f.hls { "mp4" } else { &f.pripona }
            ),
        );
        stiahni_format(v, p, f, &cast, z, h).await?;
        vstupy.push(Vstup {
            cesta: cast,
            druh: if f.druh == "video+zvuk" {
                "video".into()
            } else {
                f.druh.into()
            },
            jazyk: f.jazyk.clone(),
            // AAC aj Opus v jednom súbore: v prehrávači ich rozlíši názov
            nazov: (formaty.iter().filter(|x| x.druh == "zvuk").count() > 1 && f.druh == "zvuk")
                .then(|| if f.pripona == "webm" { "Opus" } else { "AAC" }.to_string()),
            povodny: None,
            predvolena: false,
            prepis: vec![],
            znacka: None,
        });
    }
    let mut doplnky = super::doplnky::z_info(&info, volby).await;
    if doplnky.titul.is_empty() || prelozeny.is_some() {
        doplnky.titul = titul.clone();
    }
    if let Some((_, povodny)) = prelozeny.as_ref().filter(|(t, p)| !p.is_empty() && p != t) {
        doplnky.povodny_titul = Some(povodny.clone());
    }
    if vstupy.len() == 1 && !formaty[0].hls && formaty[0].pripona == pripona {
        // jeden súbor: údaje, kapitoly a obrázok sa doňho vložia prebalením (ak to formát dovolí)
        let co_vlozit =
            doplnky.ma_udaje() || !doplnky.kapitoly.is_empty() || doplnky.obal.is_some();
        // priamy súbor z bežnej stránky (yt-dlp „Generic“) ostane presne taký, ako je na webe
        let genericky = info
            .get("extractor_key")
            .and_then(|e| e.as_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("generic"));
        let prebalit = co_vlozit && !genericky && matches!(pripona, "mp4" | "m4a");
        if prebalit && spajanie::spoj_s(&vstupy, &c, &doplnky).await.is_ok() {
            let _ = tokio::fs::remove_file(&vstupy[0].cesta).await;
            return Ok(Koniec::Subor(c));
        }
        tokio::fs::rename(&vstupy[0].cesta, &c).await?;
        return Ok(Koniec::Subor(c));
    }
    v.zapis("Spájam stopy…");
    let vysledok = spajanie::spoj_s(&vstupy, &c, &doplnky).await?;
    for x in &vstupy {
        let _ = tokio::fs::remove_file(&x.cesta).await;
    }
    Ok(Koniec::Subor(vysledok))
}

async fn stiahni_format(
    v: &Vnutro,
    p: &Polozka,
    f: &FormatNa,
    cast: &Path,
    z: &CancellationToken,
    h: &Hlasic,
) -> Vysledok<()> {
    if cast.exists() {
        return Ok(()); // stiahnutý pred pauzou
    }
    let id = f.id.clone();
    let h2 = h.clone();
    let hf: Hlasic = Arc::new(move |u| match u {
        Udalost::Priebeh {
            stiahnute,
            celkom,
            rychlost,
            ..
        } => h2(Udalost::Priebeh {
            stiahnute,
            celkom,
            rychlost,
            cast: Some(id.clone()),
        }),
        u => h2(u),
    });
    let mut n = nastavenia_siete(v, p);
    n.hlavicky = f.hlavicky.clone();
    n.referer = None;
    let k = klient::klient(&n)?;
    if f.hls {
        let plan = stream::naplanuj(&k, &f.url, &n).await?;
        stream::stiahni(&k, &plan, cast, &f.id, n.spojenia, z, &hf).await?;
    } else {
        let m = Moznosti {
            spojenia: n.spojenia,
            ocakavana_velkost: f.velkost,
            zrusenie: z.clone(),
            hlasic: hf,
        };
        http::stiahni(&k, http::pevna_url(f.url.clone()), cast, &m).await?;
    }
    Ok(())
}

/// Zmaže rozpracované súbory položky po tom, čo jej úloha skončí.
pub async fn uprac(p: Polozka, uloha: Option<tokio::task::JoinHandle<()>>) {
    if let Some(u) = uloha {
        let _ = tokio::time::timeout(std::time::Duration::from_secs(10), u).await;
    }
    if p.stav != Stav::Hotovo {
        let _ = tokio::task::spawn_blocking(move || fronta::zmaz_rozpracovane(&p)).await;
    }
}

/// Po dokončení: ak je výsledok archív a rozbaľovanie je zapnuté (alebo `rucne`), rozbalí ho vedľa
/// neho. Pri rozdelenom archíve sa čaká, kým sú hotové všetky jeho časti vo fronte; rozbaľuje
/// položka s najnižším číslom časti. `heslo` = nové heslo zadané pri položke.
/// Heslá zadané pri iných položkách frontu (najnovšie prvé, bez opakovania), ktoré sa skúsia,
/// keď archív zadané heslo neprijme. Nanajvýš osem – rozbalenie s cudzím heslom sa rýchlo vzdá.
fn zname_hesla(f: &super::fronta::Fronta, okrem: &str) -> Vec<String> {
    let mut polozky: Vec<&super::fronta::Polozka> =
        f.polozky.iter().filter(|p| !p.heslo.is_empty()).collect();
    polozky.sort_by(|a, b| b.pridane.total_cmp(&a.pridane));
    let mut out: Vec<String> = vec![];
    for p in polozky {
        if p.heslo != okrem && !out.contains(&p.heslo) {
            out.push(p.heslo.clone());
        }
        if out.len() == 8 {
            break;
        }
    }
    out
}

/// Po štarte: rozbaľovanie, ktoré prerušilo zatvorenie Komety, sa spustí znova. Rozpracovaný
/// dočasný priečinok sa najprv zmaže (výsledok sa do cieľa presúva až po úspechu).
pub fn obnov_prerusene(v: &Arc<Vnutro>) {
    use super::archivy;
    let ids = v.fronta.lock().unwrap().prerusene_rozbalenia();
    for id in ids {
        let (subor, docasny) = {
            let f = v.fronta.lock().unwrap();
            let Some(p) = f.najdi(&id) else {
                continue;
            };
            (
                PathBuf::from(&p.subor),
                p.rozbalenie
                    .as_ref()
                    .map(|r| r.docasny.clone())
                    .unwrap_or_default(),
            )
        };
        let docasny = if docasny.is_empty() {
            archivy::docasny_pri(&subor)
        } else {
            Some(PathBuf::from(docasny))
        };
        if let Some(d) = docasny {
            archivy::uprac_docasny(&d);
        }
        v.zapis(format!(
            "📦 {}: rozbaľovanie prerušené zatvorením Komety – rozbaľujem znova",
            subor.file_name().unwrap_or_default().to_string_lossy()
        ));
        skus_rozbalit(v, &id, None, true);
    }
}

pub fn skus_rozbalit(v: &Arc<Vnutro>, id: &str, heslo: Option<String>, rucne: bool) {
    use super::archivy::{self, ChybaRozbalenia};
    use super::fronta::Rozbalenie;
    let nastav = |v: &Vnutro, id: &str, stav: &str, text: String, ciel: String| {
        v.fronta.lock().unwrap().uprav(id, |x| {
            x.rozbalenie = Some(Rozbalenie {
                stav: stav.into(),
                text,
                ciel,
                ..Default::default()
            })
        });
    };
    let (vlastnik, archiv, heslo, zname) = {
        let mut f = v.fronta.lock().unwrap();
        let Some(p) = f.najdi(id).cloned() else {
            return;
        };
        let cesta = PathBuf::from(&p.subor);
        let Some(c) = archivy::rozpoznaj(&cesta) else {
            return;
        };
        if !rucne && heslo.is_none() && !v.nastavenia.lock().unwrap().ano("rozbalovat", true) {
            f.uprav(id, |x| {
                x.rozbalenie = Some(Rozbalenie {
                    stav: "vypnute".into(),
                    ..Default::default()
                })
            });
            return;
        }
        // ostatné časti toho istého archívu vo fronte (rovnaký priečinok, meno a druh)
        let dir = cesta.parent().map(Path::to_path_buf).unwrap_or_default();
        let skupina: Vec<(u32, String, Stav, String)> = f
            .polozky
            .iter()
            .filter_map(|x| {
                // ešte nespustená časť nemá cieľ – meno z názvu alebo z odkazu
                let c2 = if !x.subor.is_empty() {
                    PathBuf::from(&x.subor)
                } else if !x.ciel.is_empty() {
                    PathBuf::from(&x.ciel)
                } else {
                    PathBuf::from(&x.priecinok).join(super::baliky::nazov_polozky(x))
                };
                let r = archivy::rozpoznaj(&c2)?;
                // časti rozdeleného archívu; dva samostatné „Archiv.rar“ nie sú jeden archív
                let cast = x.id == id || archivy::je_delene(&c2) || archivy::je_delene(&cesta);
                (cast && r.druh == c.druh && r.meno == c.meno && c2.parent() == Some(dir.as_path()))
                    .then(|| (r.cislo, x.id.clone(), x.stav, x.heslo.clone()))
            })
            .collect();
        if skupina.iter().any(|x| x.2 != Stav::Hotovo) {
            let chyba = skupina.iter().filter(|x| x.2 != Stav::Hotovo).count();
            drop(f);
            nastav(
                v,
                id,
                "caka",
                format!("Rozbalí sa, keď budú stiahnuté všetky časti (chýba {chyba})."),
                String::new(),
            );
            return;
        }
        // medzi stiahnutými časťami chýba niektorá (napr. part2): rozbalí sa, keď príde
        let chyba_cast = super::baliky::chybajuce(&skupina.iter().map(|x| x.0).collect::<Vec<_>>());
        if let Some(n) = chyba_cast.first() {
            let ids: Vec<String> = skupina.iter().map(|x| x.1.clone()).collect();
            drop(f);
            let text = format!(
                "Chýba časť {n} – skopíruj jej odkaz, Kometa ju pridá do balíka a rozbalí ho."
            );
            for i in ids {
                nastav(v, &i, "caka", text.clone(), String::new());
            }
            return;
        }
        let vlastnik = skupina
            .iter()
            .min_by_key(|x| x.0)
            .map(|x| x.1.clone())
            .unwrap_or_else(|| id.to_string());
        let vp = f.najdi(&vlastnik).cloned().unwrap_or(p);
        if vp.rozbalenie.as_ref().is_some_and(|r| r.stav == "bezi") {
            return;
        }
        let heslo = heslo
            .or_else(|| skupina.iter().map(|x| x.3.clone()).find(|h| !h.is_empty()))
            .unwrap_or_default();
        for (_, i, _, _) in skupina.iter().filter(|x| x.1 != vlastnik) {
            f.uprav(i, |x| {
                x.rozbalenie = Some(Rozbalenie {
                    stav: "cast".into(),
                    text: format!("Časť archívu {} – rozbalí sa spolu s prvou časťou.", c.meno),
                    ..Default::default()
                })
            });
        }
        // priebeh je neurčitý, kým sa nedá zmerať (RAR hlási až po celom súbore)
        f.uprav(&vlastnik, |x| {
            x.heslo = heslo.clone();
            x.rozbalenie = Some(Rozbalenie {
                stav: "bezi".into(),
                text: "Rozbaľujem…".into(),
                ..Default::default()
            })
        });
        (
            vlastnik,
            PathBuf::from(vp.subor),
            heslo.clone(),
            zname_hesla(&f, &heslo),
        )
    };
    let v2 = v.clone();
    v.rt_spawn(async move {
        let v = v2;
        let (v3, vl) = (v.clone(), vlastnik.clone());
        // celé rozbalenie aj zápis výsledku bežia vo vlákne rozbaľovania: keď sa Kometa zavrie
        // a runtime na vlákno počká, výsledok sa aj tak zapíše (žiadne opakované rozbalenie)
        let r = tokio::task::spawn_blocking(move || {
            let v = v3;
            let posledne = std::cell::Cell::new(Instant::now());
            let priebeh = |hotovo: u64, celkom: u64| {
                if celkom > 0 && hotovo < celkom && posledne.get().elapsed().as_millis() >= 200 {
                    posledne.set(Instant::now());
                    v.fronta.lock().unwrap().uprav(&vl, |x| {
                        if let Some(r) = x.rozbalenie.as_mut() {
                            r.podiel = Some((hotovo as f64 / celkom as f64).min(1.0));
                        }
                    });
                }
            };
            // dočasný priečinok si zapamätať hneď – po prerušení sa podľa neho uprace
            let docasny = |d: &Path| {
                let mut f = v.fronta.lock().unwrap();
                f.uprav(&vl, |x| {
                    if let Some(r) = x.rozbalenie.as_mut() {
                        r.docasny = d.to_string_lossy().into_owned();
                    }
                });
                f.uloz(true);
            };
            // preskočené položky (odkazy, nebezpečné mená) do denníka
            let meno = archiv
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let hlas = |t: String| v.zapis(format!("📦 {meno}: {t}"));
            let mut r = archivy::rozbal_sh(&archiv, &heslo, &priebeh, &docasny, &hlas);
            // archív chce iné heslo: skúsiť tie, ktoré si zadal pri iných súboroch (často je
            // jedno heslo pre celú skupinu) – až potom sa opýtať
            let mut sedi = None;
            if matches!(r, Err(ChybaRozbalenia::Heslo(_))) {
                for h in &zname {
                    match archivy::rozbal_sh(&archiv, h, &priebeh, &docasny, &hlas) {
                        Err(ChybaRozbalenia::Heslo(_)) => continue,
                        x => {
                            if x.is_ok() {
                                sedi = Some(h.clone());
                            }
                            r = x;
                            break;
                        }
                    }
                }
            }
            zapis_vysledok(&v, &vl, &archiv, r, sedi);
        })
        .await;
        if let Err(e) = r {
            nastav(
                &v,
                &vlastnik,
                "chyba",
                format!("Rozbaľovanie zlyhalo: {e}"),
                String::new(),
            );
            v.fronta.lock().unwrap().uloz(true);
        }
    });
}

/// Zapíše výsledok rozbalenia k položke (vlastníkovi archívu) a hneď uloží front.
fn zapis_vysledok(
    v: &Vnutro,
    vlastnik: &str,
    archiv: &Path,
    r: Result<(PathBuf, usize), super::archivy::ChybaRozbalenia>,
    sedi: Option<String>,
) {
    use super::archivy::{self, ChybaRozbalenia};
    use super::fronta::Rozbalenie;
    let meno = archiv
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let (stav, text, ciel) = match r {
        Ok((ciel, n)) => {
            let mut text = format!(
                "Rozbalené: {n} {}",
                match n {
                    1 => "súbor",
                    2..=4 => "súbory",
                    _ => "súborov",
                }
            );
            if sedi.is_some() {
                text.push_str(" – sedelo heslo z iného súboru");
            }
            if v.nastavenia.lock().unwrap().text("po_rozbaleni") == "kos" {
                let zmazane = archivy::casti(archiv)
                    .iter()
                    .filter(|c| trash::delete(c).is_ok())
                    .count();
                if zmazane > 0 {
                    text.push_str(" – archív je v Koši");
                }
            }
            v.zapis(format!("📦 {meno}: {text}"));
            ("hotovo", text, ciel.to_string_lossy().into_owned())
        }
        Err(e @ ChybaRozbalenia::Heslo(_)) => {
            let t = e.to_string();
            v.zapis(format!("📦 {meno}: {t}"));
            ("heslo", t, String::new())
        }
        // rozdelený archív, ktorému chýba časť: počká na ďalšie časti vo fronte
        Err(ChybaRozbalenia::ChybaCast(_)) if archivy::je_delene(archiv) => (
            "caka",
            match archivy::casti(archiv)
                .iter()
                .filter_map(|c| archivy::rozpoznaj(c))
                .map(|c| c.cislo)
                .max()
            {
                Some(n) => format!(
                    "Chýba ďalšia časť (po časti {n}) – skopíruj jej odkaz, Kometa ju pridá do balíka a rozbalí ho."
                ),
                _ => "Rozbalí sa, keď budú stiahnuté všetky časti archívu.".into(),
            },
            String::new(),
        ),
        Err(e) => {
            v.zapis(format!("📦 {meno}: {e}"));
            ("chyba", e.to_string(), String::new())
        }
    };
    let mut f = v.fronta.lock().unwrap();
    f.uprav(vlastnik, |x| {
        if let Some(h) = &sedi {
            x.heslo = h.clone();
        }
        x.rozbalenie = Some(Rozbalenie {
            stav: stav.into(),
            text,
            ciel,
            ..Default::default()
        });
    });
    f.uloz(true);
}

/// Stiahnuté súbory položiek (všetkých, ak `ids` je None), ktoré ešte sú na disku, a ich veľkosť.
/// Položky, ktoré čakajú na preklad, a súbory v priečinku prekladov sa nemažú (ochrana prekladov).
pub fn stiahnute_subory(v: &Vnutro, ids: Option<&[String]>) -> (Vec<PathBuf>, u64) {
    let koren = super::preklady::koren(v);
    let f = v.fronta.lock().unwrap();
    let mut out: Vec<PathBuf> = vec![];
    let mut spolu = 0;
    for p in &f.polozky {
        if ids.is_some_and(|ids| !ids.contains(&p.id))
            || p.stav != Stav::Hotovo
            || p.subor.is_empty()
            || p.chranena()
        {
            continue;
        }
        let c = PathBuf::from(&p.subor);
        if super::preklady::v_prekladoch(&koren, &c) || super::vymena::vo_vymene(v, &c) {
            continue;
        }
        if let Ok(m) = std::fs::metadata(&c) {
            if m.is_file() && !out.contains(&c) {
                spolu += m.len();
                out.push(c);
            }
        }
    }
    (out, spolu)
}

/// Presunie stiahnuté súbory do Koša a položky odstráni z frontu (pri `ids` = None celý front).
/// Prázdne podpriečinky (kanál, playlist) v priečinku sťahovania sa zmažú. Iné súbory ostanú.
pub async fn zmaz_stiahnute(v: &Arc<Vnutro>, ids: Option<&[String]>) -> Value {
    let (subory, _) = stiahnute_subory(v, ids);
    let koren = PathBuf::from(v.priecinok_vystupu());
    let (zmazane, chyby) = tokio::task::spawn_blocking(move || {
        let mut zmazane = vec![];
        let mut chyby = vec![];
        for c in subory {
            match trash::delete(&c) {
                Ok(()) => zmazane.push(c),
                Err(e) => chyby.push(format!(
                    "{}: {e}",
                    c.file_name().unwrap_or_default().to_string_lossy()
                )),
            }
        }
        // prázdne priečinky kanálov a playlistov (len vnútri priečinka sťahovania)
        for c in &zmazane {
            let mut d = c.parent();
            while let Some(p) = d {
                if p == koren || !p.starts_with(&koren) || std::fs::remove_dir(p).is_err() {
                    break;
                }
                d = p.parent();
            }
        }
        (zmazane, chyby)
    })
    .await
    .unwrap_or_default();
    let pouzite: Vec<String> = {
        let f = v.fronta.lock().unwrap();
        f.polozky
            .iter()
            .filter(|p| ids.is_none_or(|ids| ids.contains(&p.id)))
            // položku, ktorej súbor sa nepodarilo presunúť, nechať – nech sa dá skúsiť znova
            .filter(|p| {
                p.stav != Stav::Hotovo
                    || p.subor.is_empty()
                    || zmazane.iter().any(|z| z == Path::new(&p.subor))
                    || !Path::new(&p.subor).exists()
            })
            .map(|p| p.id.clone())
            .collect()
    };
    let odstranene = v.fronta.lock().unwrap().odstran(&pouzite);
    for (p, uloha) in odstranene {
        v.rt.spawn(uprac(p, uloha));
    }
    v.naplanuj();
    if !zmazane.is_empty() {
        v.zapis(format!("🗑 Do Koša: {} súborov", zmazane.len()));
    }
    for c in &chyby {
        v.zapis(format!("Nepodarilo sa presunúť do Koša – {c}"));
    }
    // položky, ktoré čakajú na preklad, ostali (kľúč len vtedy, aby tvar ostal ako doteraz)
    let chranene = v.fronta.lock().unwrap().chranene(ids);
    let mut o = json!({"zmazane": zmazane.len(), "chyby": chyby});
    if chranene > 0 {
        o["chranene"] = json!(chranene);
    }
    o
}

#[cfg(test)]
mod testy {
    #[test]
    fn nazov_z_odkazu_s_pomlckami() {
        assert_eq!(
            nazov_zo_slugu("vylet-na-hory-cz-2025-1080p-mkv"),
            "vylet-na-hory-cz-2025-1080p.mkv"
        );
        assert_eq!(
            nazov_zo_slugu("serial-s01-part2-rar"),
            "serial-s01.part2.rar"
        );
        assert_eq!(nazov_zo_slugu("koncert_2024_flac"), "koncert_2024.flac");
        assert_eq!(nazov_zo_slugu("Film.2025.1080p.mkv"), "Film.2025.1080p.mkv");
        // bez známej prípony ostane, ako je
        assert_eq!(
            nazov_zo_slugu("nejaky-subor-bez-pripony"),
            "nejaky-subor-bez-pripony"
        );
        assert_eq!(nazov_zo_slugu("mkv"), "mkv");
    }

    #[test]
    fn pripona_z_obsahu() {
        let mut mkv = vec![0x1A, 0x45, 0xDF, 0xA3, 0x9F, 0x42, 0x82, 0x88];
        mkv.extend_from_slice(b"matroska");
        assert_eq!(pripona_podla_obsahu(&mkv), Some("mkv"));
        assert_eq!(
            pripona_podla_obsahu(b"\x1aE\xdf\xa3\x9fB\x82\x84webm"),
            Some("webm")
        );
        assert_eq!(
            pripona_podla_obsahu(b"\0\0\0\x20ftypisom\0\0\x02\0"),
            Some("mp4")
        );
        assert_eq!(pripona_podla_obsahu(b"\0\0\0\x14ftypqt  \0\0"), Some("mov"));
        assert_eq!(pripona_podla_obsahu(b"RIFF\x10\0\0\0AVI LIST"), Some("avi"));
        assert_eq!(pripona_podla_obsahu(b"Rar!\x1a\x07\x01\0"), Some("rar"));
        assert_eq!(
            pripona_podla_obsahu(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C, 0, 4]),
            Some("7z")
        );
        assert_eq!(pripona_podla_obsahu(b"PK\x03\x04\x14\0"), Some("zip"));
        assert_eq!(pripona_podla_obsahu(b"ID3\x04\0"), Some("mp3"));
        let mut ts = vec![0u8; 600];
        ts[0] = 0x47;
        ts[188] = 0x47;
        ts[376] = 0x47;
        assert_eq!(pripona_podla_obsahu(&ts), Some("ts"));
        assert_eq!(pripona_podla_obsahu(b"nic zname"), None);
    }

    use super::*;

    #[test]
    fn co_ide_do_ytdlp() {
        assert!(len_ytdlp("https://www.youtube.com/watch?v=skuska00001"));
        assert!(len_ytdlp("https://www.tiktok.com/@a/video/1"));
        assert!(!len_ytdlp("https://player.vimeo.com/video/1"));
        assert!(!len_ytdlp("https://example.sk/clanok"));
        assert_eq!(
            nazov_z_adresy("https://a.sk/videa/M%C3%B4j%20film.mp4?x=1"),
            "Môj film.mp4"
        );
        assert_eq!(nazov_z_adresy("https://a.sk/"), "a.sk");
    }
}
