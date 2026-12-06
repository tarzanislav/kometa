//! Šetrenie linky: Kometa nevyťaží celú linku – ostatní doma môžu pracovať aj pozerať.
//!
//! - Jeden strop pre všetky sťahovania naraz ([`crate::brzda::linka`]): HTTP po úsekoch, HLS,
//!   DASH, Jazykové stopy, Webshare a iné účty, kurzy, balíky, yt-dlp (cez miestny proxy,
//!   pozri [`super::proxy`]), aktualizácie Komety aj pomocníci.
//! - Režimy: časť linky (% z kapacity), pevná rýchlosť (MB/s), podľa času (deň / noc).
//! - Zmena nastavenia platí hneď, aj počas sťahovania – nič sa nespúšťa znova.
//! - Kapacita linky: zadaná ručne, zmeraná (verejný testovací súbor, asi 10 s – sťahovania Komety
//!   medzitým stoja), alebo odhadnutá z bežného sťahovania (najvyššie rýchlosti, keď strop
//!   nebrzdil). Na odhad sa nič navyše nesťahuje.
//! - Údaje: `linka.json` v priečinku nastavení – maximá po hodinách za 14 dní a posledné merania.

use super::fronta::Stav;
use super::nastavenia::Nastavenia;
use super::Vnutro;
use crate::brzda;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio_util::sync::CancellationToken;

const MB: f64 = 1024.0 * 1024.0;
/// Verejné testovacie súbory na meranie rýchlosti (poskytovatelia ich dávajú práve na tento účel).
/// `KOMETA_LINKA_TEST_URL` (adresy oddelené čiarkou) ich nahradí – skúšky nejdú na internet.
const TESTOVACIE: [&str; 3] = [
    "https://nbg1-speed.hetzner.com/1GB.bin",
    "https://fsn1-speed.hetzner.com/1GB.bin",
    "https://proof.ovh.net/files/1Gb.dat",
];
/// Súbežné spojenia pri meraní (jedno spojenie rýchlu linku nezaplní).
const SPOJENI: usize = 6;
/// Meranie trvá najviac toľko sekúnd; keď sa rýchlosť ustáli, skončí skôr.
const MERANIE_NAJDLHSIE: f64 = 10.0;
/// Prvé sekundy merania sa nepočítajú (spojenia sa rozbiehajú).
const MERANIE_ROZBEH: f64 = 2.0;
/// Najviac dát na jedno meranie (pri rýchlej linke skončí meranie skôr).
const MERANIE_STROP: u64 = 400 * 1000 * 1000;
/// Koľko dní sa pamätajú rýchlosti z bežného sťahovania.
const DNI: usize = 14;
/// Meranie sa započíta do kapacity linky najviac toľko dní.
const PLATNOST_MERANIA: u64 = 30 * 86_400;

/// Zapamätané rýchlosti (súbor `linka.json`).
#[derive(Default, Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Data {
    /// deň „RRRR-MM-DD“ → najvyššia rýchlosť v každej hodine (B/s, 0 = nič sa nesťahovalo)
    #[serde(default)]
    pub pasivne: BTreeMap<String, Vec<f64>>,
    /// posledné merania (najviac 30)
    #[serde(default)]
    pub merania: Vec<Meranie>,
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Meranie {
    /// sekundy od 1970
    pub cas: u64,
    /// miestna hodina merania (noc / deň)
    pub hodina: u32,
    /// B/s
    pub bps: f64,
    /// „rucne“ (tlačidlo) alebo „noc“ (samo v noci)
    pub zdroj: String,
    /// spotrebované MB
    pub mb: f64,
}

/// Voľby šetrenia linky z nastavení.
#[derive(Clone, Debug, PartialEq)]
pub struct Volby {
    pub zapnute: bool,
    /// „podiel“, „pevna“ alebo „rozvrh“
    pub rezim: String,
    pub podiel: u32,
    pub mbs: f64,
    /// začiatok a koniec denného pásma v minútach dňa
    pub den_od: u32,
    pub den_do: u32,
    pub den: u32,
    pub noc: u32,
    /// kapacita zadaná ručne (B/s)
    pub kapacita: Option<f64>,
    pub merat_v_noci: bool,
}

fn minuty(t: &str, inak: u32) -> u32 {
    super::nastavenia::cas_dna(&json!(t))
        .and_then(|s| {
            let (h, m) = s.split_once(':')?;
            Some(h.parse::<u32>().ok()? * 60 + m.parse::<u32>().ok()?)
        })
        .unwrap_or(inak)
}

impl Volby {
    pub fn z(n: &Nastavenia) -> Volby {
        let p = |k: &str, d: i64| n.cislo(k, d).clamp(5, 100) as u32;
        Volby {
            zapnute: n.ano("linka_zapnute", false),
            rezim: n.text("linka_rezim"),
            podiel: p("linka_podiel", 50),
            mbs: n.realne("linka_mbs", 5.0).clamp(0.1, 1000.0),
            den_od: minuty(&n.text("linka_den_od"), 7 * 60),
            den_do: minuty(&n.text("linka_den_do"), 23 * 60),
            den: p("linka_den", 50),
            noc: p("linka_noc", 100),
            kapacita: Some(n.realne("linka_kapacita", 0.0))
                .filter(|k| *k > 0.0)
                .map(|k| k * 1e6 / 8.0),
            merat_v_noci: n.ano("linka_merat_v_noci", false),
        }
    }

    /// Patrí minúta dňa do denného pásma? Rovnaký začiatok a koniec = celý deň.
    pub fn je_den(&self, minuta: u32) -> bool {
        let (od, po) = (self.den_od, self.den_do);
        if od == po {
            true
        } else if od < po {
            (od..po).contains(&minuta)
        } else {
            minuta >= od || minuta < po
        }
    }
}

/// Výsledok nastavení v tejto chvíli.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Vypocet {
    /// strop v B/s (`None` = bez obmedzenia)
    pub strop: Option<u64>,
    /// platné percento linky (režim časť linky a podľa času)
    pub podiel: Option<u32>,
    /// „den“ / „noc“ v režime podľa času
    pub pasmo: Option<&'static str>,
    /// percentá sa nedajú použiť – kapacita linky nie je známa
    pub chyba_kapacity: bool,
}

pub fn vypocitaj(vo: &Volby, kapacita: Option<f64>, minuta: u32) -> Vypocet {
    let mut v = Vypocet::default();
    if !vo.zapnute {
        return v;
    }
    let podiel = match vo.rezim.as_str() {
        "pevna" => {
            v.strop = Some((vo.mbs * MB) as u64);
            return v;
        }
        "rozvrh" => {
            let den = vo.je_den(minuta);
            v.pasmo = Some(if den { "den" } else { "noc" });
            if den {
                vo.den
            } else {
                vo.noc
            }
        }
        _ => vo.podiel,
    };
    v.podiel = Some(podiel);
    if podiel >= 100 {
        return v; // celá linka
    }
    match kapacita {
        Some(k) => v.strop = Some((k * podiel as f64 / 100.0) as u64),
        None => v.chyba_kapacity = true,
    }
    v
}

/// Odhad kapacity linky a odkiaľ je.
#[derive(Clone, Debug, PartialEq)]
pub struct Odhad {
    pub bps: f64,
    /// „rucne“, „meranie“ alebo „pasivne“ (z bežného sťahovania)
    pub zdroj: &'static str,
    /// čas merania (sekundy od 1970)
    pub cas: Option<u64>,
}

/// Kapacita linky: ručne zadaná; inak vyššia z merania (30 dní) a z bežného sťahovania (14 dní).
pub fn odhad(d: &Data, rucne: Option<f64>, teraz: u64) -> Option<Odhad> {
    if let Some(k) = rucne {
        return Some(Odhad {
            bps: k,
            zdroj: "rucne",
            cas: None,
        });
    }
    let meranie = d
        .merania
        .iter()
        .filter(|m| teraz.saturating_sub(m.cas) <= PLATNOST_MERANIA && m.bps > 0.0)
        .max_by(|a, b| a.bps.total_cmp(&b.bps))
        .map(|m| Odhad {
            bps: m.bps,
            zdroj: "meranie",
            cas: Some(m.cas),
        });
    let pasivne = pasivny_odhad(d).map(|bps| Odhad {
        bps,
        zdroj: "pasivne",
        cas: None,
    });
    match (meranie, pasivne) {
        (Some(m), Some(p)) => Some(if p.bps > m.bps { p } else { m }),
        (m, p) => m.or(p),
    }
}

/// 90. percentil denných maxím (jeden výnimočný deň odhad nepokazí, bežné maximum áno).
fn pasivny_odhad(d: &Data) -> Option<f64> {
    let mut maxima: Vec<f64> = d
        .pasivne
        .values()
        .map(|h| h.iter().copied().fold(0.0, f64::max))
        .filter(|x| *x > 0.0)
        .collect();
    if maxima.is_empty() {
        return None;
    }
    maxima.sort_by(f64::total_cmp);
    let i = ((maxima.len() as f64 * 0.9).ceil() as usize).clamp(1, maxima.len()) - 1;
    Some(maxima[i])
}

/// Najvyššia rýchlosť v každej hodine dňa (bežné sťahovanie aj merania).
pub fn hodiny(d: &Data, teraz: u64) -> [f64; 24] {
    let mut h = [0.0f64; 24];
    for den in d.pasivne.values() {
        for (i, b) in den.iter().take(24).enumerate() {
            h[i] = h[i].max(*b);
        }
    }
    for m in d
        .merania
        .iter()
        .filter(|m| teraz.saturating_sub(m.cas) <= PLATNOST_MERANIA)
    {
        let i = (m.hodina as usize).min(23);
        h[i] = h[i].max(m.bps);
    }
    h
}

/// Linka v noci a cez deň (podľa pásiem z nastavení) a odporúčaný podiel cez deň.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Vyhodnotenie {
    pub noc: Option<f64>,
    pub den: Option<f64>,
    pub odporucanie: Option<u32>,
}

fn median(mut x: Vec<f64>) -> Option<f64> {
    if x.is_empty() {
        return None;
    }
    x.sort_by(f64::total_cmp);
    let n = x.len();
    Some(if n % 2 == 1 {
        x[n / 2]
    } else {
        (x[n / 2 - 1] + x[n / 2]) / 2.0
    })
}

pub fn vyhodnot(d: &Data, vo: &Volby, teraz: u64) -> Vyhodnotenie {
    let (mut noc, mut den) = (vec![], vec![]);
    for hodiny in d.pasivne.values() {
        let (mut n, mut dn) = (0.0f64, 0.0f64);
        for (h, b) in hodiny.iter().take(24).enumerate() {
            if vo.je_den(h as u32 * 60 + 30) {
                dn = dn.max(*b);
            } else {
                n = n.max(*b);
            }
        }
        if n > 0.0 {
            noc.push(n);
        }
        if dn > 0.0 {
            den.push(dn);
        }
    }
    for m in d
        .merania
        .iter()
        .filter(|m| teraz.saturating_sub(m.cas) <= PLATNOST_MERANIA && m.bps > 0.0)
    {
        if vo.je_den(m.hodina * 60 + 30) {
            den.push(m.bps);
        } else {
            noc.push(m.bps);
        }
    }
    let (noc, den) = (median(noc), median(den));
    // cez deň dá linka menej, lebo ju používajú aj ostatní → Komete nechať menej (s rezervou)
    let odporucanie = match (noc, den) {
        (Some(n), Some(d)) if n > 0.0 => {
            let p = (d / n).min(1.0) * 100.0 - 15.0;
            Some(((p / 25.0).floor() as i64 * 25).clamp(25, 75) as u32)
        }
        _ => None,
    };
    Vyhodnotenie {
        noc,
        den,
        odporucanie,
    }
}

/// Miestny dátum a čas (rozvrh deň / noc, rýchlosti po hodinách).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cas {
    pub rok: i32,
    pub mesiac: u32,
    pub den: u32,
    pub hodina: u32,
    pub minuta: u32,
}

impl Cas {
    pub fn minuta_dna(&self) -> u32 {
        self.hodina * 60 + self.minuta
    }

    pub fn datum(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.rok, self.mesiac, self.den)
    }
}

#[cfg(unix)]
pub fn miestny_cas() -> Cas {
    // SAFETY: localtime_r zapíše len do štruktúry, ktorú mu dáme
    let tm = unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        tm
    };
    Cas {
        rok: tm.tm_year + 1900,
        mesiac: (tm.tm_mon + 1).clamp(1, 12) as u32,
        den: tm.tm_mday.clamp(1, 31) as u32,
        hodina: tm.tm_hour.clamp(0, 23) as u32,
        minuta: tm.tm_min.clamp(0, 59) as u32,
    }
}

#[cfg(windows)]
pub fn miestny_cas() -> Cas {
    #[repr(C)]
    #[derive(Default)]
    struct Systemovy {
        rok: u16,
        mesiac: u16,
        den_v_tyzdni: u16,
        den: u16,
        hodina: u16,
        minuta: u16,
        sekunda: u16,
        ms: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(t: *mut Systemovy);
    }
    let mut s = Systemovy::default();
    // SAFETY: GetLocalTime zapíše len do štruktúry SYSTEMTIME, ktorú mu dáme
    unsafe { GetLocalTime(&mut s) };
    Cas {
        rok: s.rok as i32,
        mesiac: (s.mesiac as u32).clamp(1, 12),
        den: (s.den as u32).clamp(1, 31),
        hodina: (s.hodina as u32).min(23),
        minuta: (s.minuta as u32).min(59),
    }
}

#[cfg(not(any(unix, windows)))]
pub fn miestny_cas() -> Cas {
    let s = teraz_s();
    Cas {
        rok: 1970,
        mesiac: 1,
        den: 1,
        hodina: ((s / 3600) % 24) as u32,
        minuta: ((s / 60) % 60) as u32,
    }
}

fn teraz_s() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// „11,2 MB/s“
pub fn mbs_text(b: f64) -> String {
    let m = b / MB;
    let t = if m < 10.0 {
        format!("{m:.1}")
    } else {
        format!("{m:.0}")
    };
    format!("{} MB/s", t.replace('.', ","))
}

/// „94 Mbit/s“ (ako v zmluve s poskytovateľom)
pub fn mbit_text(b: f64) -> String {
    let m = b * 8.0 / 1e6;
    let t = if m < 10.0 {
        format!("{m:.1}")
    } else {
        format!("{m:.0}")
    };
    format!("{} Mbit/s", t.replace('.', ","))
}

/// Stav šetrenia linky v službe.
pub struct Linka {
    subor: PathBuf,
    s: Mutex<Vnutorny>,
}

struct Vnutorny {
    data: Data,
    zmenene: bool,
    ulozene: Instant,
    /// (čas, všetky prijaté bajty) raz za sekundu, posledných 10 s
    okno: VecDeque<(Instant, u64)>,
    /// meranie beží: (podiel 0–1, aktuálna rýchlosť B/s)
    meria: Option<(f64, f64)>,
    /// výsledok posledného merania (veta pre okno)
    sprava: String,
    /// odkedy Kometa nič nesťahuje (meranie v noci)
    pokoj_od: Instant,
    /// posledný pokus o meranie v noci
    pokus_noc: Option<Instant>,
    vypocet: Vypocet,
    odhad: Option<Odhad>,
}

impl Linka {
    pub fn nacitaj(priecinok: &Path) -> Linka {
        let subor = priecinok.join("linka.json");
        let data = std::fs::read_to_string(&subor)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Linka {
            subor,
            s: Mutex::new(Vnutorny {
                data,
                zmenene: false,
                ulozene: Instant::now(),
                okno: VecDeque::new(),
                meria: None,
                sprava: String::new(),
                pokoj_od: Instant::now(),
                pokus_noc: None,
                vypocet: Vypocet::default(),
                odhad: None,
            }),
        }
    }

    fn zapis(&self, s: &mut Vnutorny) {
        if let Some(p) = self.subor.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let tmp = self.subor.with_extension("tmp");
        if let Ok(t) = serde_json::to_string(&s.data) {
            if std::fs::write(&tmp, t).is_ok() {
                let _ = std::fs::rename(&tmp, &self.subor);
            }
        }
        s.zmenene = false;
        s.ulozene = Instant::now();
    }
}

/// Uloží zapamätané rýchlosti (pri zatváraní Komety).
pub fn uloz(v: &Vnutro) {
    let mut s = v.linka.s.lock().unwrap();
    if s.zmenene {
        v.linka.zapis(&mut s);
    }
}

/// Prepočíta strop podľa nastavení, kapacity linky a času. Volá sa po zmene nastavení, po meraní
/// a raz za pár sekúnd (hranica pásma deň / noc, nový odhad kapacity).
pub fn pouzi(v: &Vnutro) {
    let (vo, setrna) = {
        let n = v.nastavenia.lock().unwrap();
        (
            Volby::z(&n),
            n.cislo("setrne_rychlost", 2).clamp(1, 50) as u64 * 1024 * 1024,
        )
    };
    brzda::nastav_setrnu(setrna);
    let cas = miestny_cas();
    let (vy, zmena) = {
        let mut s = v.linka.s.lock().unwrap();
        let o = odhad(&s.data, vo.kapacita, teraz_s());
        let vy = vypocitaj(&vo, o.as_ref().map(|o| o.bps), cas.minuta_dna());
        let zmena = vy != s.vypocet;
        s.odhad = o;
        s.vypocet = vy.clone();
        (vy, zmena)
    };
    brzda::linka().nastav(vy.strop);
    if zmena {
        v.zapis(veta(&vo, &vy));
    }
}

fn veta(vo: &Volby, vy: &Vypocet) -> String {
    if !vo.zapnute {
        return "Šetrenie linky je vypnuté – Kometa sťahuje naplno.".into();
    }
    let pasmo = match vy.pasmo {
        Some("den") => " cez deň",
        Some(_) => " v noci",
        None => "",
    };
    match (vy.strop, vy.podiel) {
        (Some(s), Some(p)) => format!(
            "Šetrenie linky{pasmo}: najviac {} ({p} % linky).",
            mbs_text(s as f64)
        ),
        (Some(s), None) => format!("Šetrenie linky: najviac {}.", mbs_text(s as f64)),
        (None, _) if vy.chyba_kapacity => {
            "Šetrenie linky: linka ešte nie je zmeraná – zmeraj ju v Nastaveniach alebo zadaj jej rýchlosť.".into()
        }
        (None, _) => format!("Šetrenie linky{pasmo}: bez obmedzenia."),
    }
}

/// Spustí sledovanie rýchlosti (raz za sekundu) a nastaví strop.
pub fn spusti(v: &Arc<Vnutro>) {
    pouzi(v);
    let w = Arc::downgrade(v);
    v.rt_spawn(async move {
        let mut i: u64 = 0;
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let Some(v) = w.upgrade() else { break };
            tik(&v, i);
            i += 1;
        }
    });
}

/// Rýchlosť z okna za posledných `sekund` (úplné okno pri `uplne`).
fn rychlost_okna(okno: &VecDeque<(Instant, u64)>, sekund: usize, uplne: bool) -> Option<f64> {
    let n = okno.len();
    if n < 2 || (uplne && n < sekund + 1) {
        return None;
    }
    let (t0, b0) = okno[n.saturating_sub(sekund + 1)];
    let (t1, b1) = okno[n - 1];
    let dt = t1.duration_since(t0).as_secs_f64();
    (dt >= 0.5).then(|| b1.saturating_sub(b0) as f64 / dt)
}

fn tik(v: &Arc<Vnutro>, i: u64) {
    let l = brzda::linka();
    let teraz = Instant::now();
    let cas = miestny_cas();
    {
        let mut s = v.linka.s.lock().unwrap();
        s.okno.push_back((teraz, l.prijate()));
        while s.okno.len() > 11 {
            s.okno.pop_front();
        }
        let r5 = rychlost_okna(&s.okno, 5, false).unwrap_or(0.0);
        l.nastav_rychlost(r5 as u64);
        if r5 > 20.0 * 1024.0 {
            s.pokoj_od = teraz;
        }
        // bežné sťahovanie: najvyššia rýchlosť za 10 s, keď strop nebrzdil (odhad kapacity)
        if let Some(r10) = rychlost_okna(&s.okno, 10, true) {
            let nebrzdene = l.strop().is_none_or(|st| r10 < st as f64 * 0.85);
            if s.meria.is_none() && !l.zastavene() && r10 >= 256.0 * 1024.0 && nebrzdene {
                let den = s
                    .data
                    .pasivne
                    .entry(cas.datum())
                    .or_insert_with(|| vec![0.0; 24]);
                den.resize(24, 0.0);
                let h = cas.hodina as usize;
                if r10 > den[h] * 1.01 {
                    den[h] = r10;
                    s.zmenene = true;
                }
                while s.data.pasivne.len() > DNI {
                    let Some(k) = s.data.pasivne.keys().next().cloned() else {
                        break;
                    };
                    s.data.pasivne.remove(&k);
                }
            }
        }
        if s.zmenene && s.ulozene.elapsed() > Duration::from_secs(300) {
            v.linka.zapis(&mut s);
        }
    }
    if i.is_multiple_of(5) {
        pouzi(v);
    }
    if i % 30 == 15 {
        skus_merat_v_noci(v, &cas);
    }
}

/// Meranie v noci (voliteľné): 2:00–5:00, keď Kometa beží a nič nesťahuje, najviac raz za 3 noci.
fn skus_merat_v_noci(v: &Arc<Vnutro>, cas: &Cas) {
    let zapnute = v
        .nastavenia
        .lock()
        .unwrap()
        .ano("linka_merat_v_noci", false);
    if !zapnute || !(2..5).contains(&cas.hodina) {
        return;
    }
    let stahuje = v
        .fronta
        .lock()
        .unwrap()
        .polozky
        .iter()
        .any(|p| p.stav == Stav::Stahuje);
    if stahuje {
        return;
    }
    {
        let mut s = v.linka.s.lock().unwrap();
        let teraz = teraz_s();
        let nedavno = s
            .data
            .merania
            .iter()
            .any(|m| m.zdroj == "noc" && teraz.saturating_sub(m.cas) < 3 * 86_400 - 6 * 3600);
        if s.meria.is_some()
            || nedavno
            || s.pokoj_od.elapsed() < Duration::from_secs(120)
            || s.pokus_noc
                .is_some_and(|t| t.elapsed() < Duration::from_secs(6 * 3600))
        {
            return;
        }
        s.pokus_noc = Some(Instant::now());
    }
    zmeraj_na_pozadi(v, "noc");
}

/// Sťahovania Komety stoja, kým existuje (aj keď meranie zlyhá).
struct Zastavenie;

impl Zastavenie {
    fn new() -> Zastavenie {
        brzda::linka().zastav(true);
        Zastavenie
    }
}

impl Drop for Zastavenie {
    fn drop(&mut self) {
        brzda::linka().zastav(false);
    }
}

/// Spustí meranie linky na pozadí; `false`, ak už beží.
pub fn zmeraj_na_pozadi(v: &Arc<Vnutro>, zdroj: &'static str) -> bool {
    {
        let mut s = v.linka.s.lock().unwrap();
        if s.meria.is_some() {
            return false;
        }
        s.meria = Some((0.0, 0.0));
        s.sprava = "Meriam linku…".into();
    }
    v.zapis("Meriam linku – sťahovania Komety chvíľu počkajú…");
    let v2 = v.clone();
    v.rt_spawn(async move {
        let zastavenie = Zastavenie::new();
        let vysledok = zmeraj(&v2).await;
        let sprava = match vysledok {
            Ok((bps, bajty)) => {
                let m = Meranie {
                    cas: teraz_s(),
                    hodina: miestny_cas().hodina,
                    bps,
                    zdroj: zdroj.into(),
                    mb: (bajty as f64 / 1e5).round() / 10.0,
                };
                let sprava = format!(
                    "Linka: {} ({}) – spotrebovaných {} MB.",
                    mbit_text(bps),
                    mbs_text(bps),
                    m.mb.round()
                );
                let mut s = v2.linka.s.lock().unwrap();
                s.data.merania.push(m);
                let n = s.data.merania.len();
                if n > 30 {
                    s.data.merania.drain(..n - 30);
                }
                v2.linka.zapis(&mut s);
                sprava
            }
            Err(e) => format!("Meranie linky sa nepodarilo: {e}."),
        };
        {
            let mut s = v2.linka.s.lock().unwrap();
            s.meria = None;
            s.sprava = sprava.clone();
        }
        v2.zapis(sprava);
        pouzi(&v2);
        drop(zastavenie);
    });
    true
}

/// Zabudne zmerané aj odhadnuté rýchlosti (napr. po zmene poskytovateľa).
pub fn zabudni(v: &Vnutro) {
    {
        let mut s = v.linka.s.lock().unwrap();
        s.data = Data::default();
        s.sprava.clear();
        v.linka.zapis(&mut s);
    }
    pouzi(v);
}

/// Odmeria linku: viac spojení naraz na testovací súbor, najviac 10 s. Vráti (B/s, bajty).
async fn zmeraj(v: &Arc<Vnutro>) -> Result<(f64, u64), String> {
    let adresy: Vec<String> = match std::env::var("KOMETA_LINKA_TEST_URL") {
        Ok(x) if !x.trim().is_empty() => x
            .split(',')
            .map(|a| a.trim().to_string())
            .filter(|a| !a.is_empty())
            .collect(),
        _ => TESTOVACIE.iter().map(|a| a.to_string()).collect(),
    };
    // HTTP/1.1: každá požiadavka vlastným spojením (HTTP/2 by ich spojil do jedného)
    let k = reqwest::Client::builder()
        .user_agent(crate::klient::USER_AGENT)
        .http1_only()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;
    // dobehnú kúsky, ktoré už boli na ceste
    tokio::time::sleep(Duration::from_millis(400)).await;
    let pocitadlo = Arc::new(AtomicU64::new(0));
    let stop = CancellationToken::new();
    let adresy = Arc::new(adresy);
    let ulohy: Vec<_> = (0..SPOJENI)
        .map(|i| {
            tokio::spawn(pracovnik(
                k.clone(),
                adresy.clone(),
                i,
                pocitadlo.clone(),
                stop.clone(),
            ))
        })
        .collect();
    let zaciatok = Instant::now();
    let mut body: Vec<(f64, u64)> = vec![(0.0, 0)];
    loop {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let t = zaciatok.elapsed().as_secs_f64();
        let b = pocitadlo.load(Ordering::Relaxed);
        body.push((t, b));
        let aktualna = rychlost_bodov(&body, 1.0);
        v.linka.s.lock().unwrap().meria = Some(((t / MERANIE_NAJDLHSIE).min(1.0), aktualna));
        if b >= MERANIE_STROP
            || t >= MERANIE_NAJDLHSIE
            || (t >= 4.0 && b == 0)
            || (t >= 6.0 && ustalene(&body))
            || ulohy.iter().all(|u| u.is_finished())
        {
            break;
        }
    }
    stop.cancel();
    for u in ulohy {
        let _ = tokio::time::timeout(Duration::from_secs(2), u).await;
    }
    vysledok_merania(&body)
}

/// Rýchlosť z bodov merania: od konca rozbehu po koniec.
fn vysledok_merania(body: &[(f64, u64)]) -> Result<(f64, u64), String> {
    let (t1, b1) = *body.last().ok_or("nič sa nezmeralo")?;
    let rozbeh = MERANIE_ROZBEH.min(t1 / 3.0);
    let (t0, b0) = body
        .iter()
        .find(|(t, _)| *t >= rozbeh)
        .copied()
        .unwrap_or((0.0, 0));
    if b1 < 256 * 1024 || t1 - t0 < 0.5 {
        return Err("testovací server nie je dostupný".into());
    }
    Ok((b1.saturating_sub(b0) as f64 / (t1 - t0), b1))
}

/// Posledný bod s časom najviac `t`.
fn bod_v(body: &[(f64, u64)], t: f64) -> (f64, u64) {
    body.iter()
        .rev()
        .find(|(x, _)| *x <= t + 1e-9)
        .copied()
        .unwrap_or(body[0])
}

fn rychlost_bodov(body: &[(f64, u64)], sekund: f64) -> f64 {
    let Some(&(t1, b1)) = body.last() else {
        return 0.0;
    };
    let (t0, b0) = bod_v(body, t1 - sekund);
    if t1 - t0 <= 0.0 {
        0.0
    } else {
        b1.saturating_sub(b0) as f64 / (t1 - t0)
    }
}

/// Posledné štyri sekundy po rozbehu: rýchlosť v každej sa líši od priemeru najviac o 5 %.
fn ustalene(body: &[(f64, u64)]) -> bool {
    let Some(&(t1, _)) = body.last() else {
        return false;
    };
    let mut r = vec![];
    for k in 0..4 {
        let koniec = bod_v(body, t1 - k as f64);
        let zaciatok = bod_v(body, koniec.0 - 1.0);
        if zaciatok.0 < MERANIE_ROZBEH || koniec.0 - zaciatok.0 < 0.5 {
            return false;
        }
        r.push(koniec.1.saturating_sub(zaciatok.1) as f64 / (koniec.0 - zaciatok.0));
    }
    let priemer = r.iter().sum::<f64>() / r.len() as f64;
    priemer > 0.0 && r.iter().all(|x| (x - priemer).abs() <= priemer * 0.05)
}

/// Jedno spojenie merania: sťahuje testovací súbor (a ďalší, keď sa skončí), kým meranie beží.
async fn pracovnik(
    k: reqwest::Client,
    adresy: Arc<Vec<String>>,
    i: usize,
    pocitadlo: Arc<AtomicU64>,
    stop: CancellationToken,
) {
    let mut j = i;
    let mut chyby = 0;
    while !stop.is_cancelled() && chyby < 2 * adresy.len() {
        let url = &adresy[j % adresy.len()];
        let odp = tokio::select! {
            _ = stop.cancelled() => return,
            r = k.get(url).header(reqwest::header::ACCEPT_ENCODING, "identity").send() => r,
        };
        let mut r = match odp.and_then(|r| r.error_for_status()) {
            Ok(r) => r,
            Err(_) => {
                chyby += 1;
                j += 1;
                tokio::select! {
                    _ = stop.cancelled() => return,
                    _ = tokio::time::sleep(Duration::from_millis(200)) => {}
                }
                continue;
            }
        };
        loop {
            let c = tokio::select! {
                _ = stop.cancelled() => return,
                c = r.chunk() => c,
            };
            match c {
                Ok(Some(b)) => {
                    pocitadlo.fetch_add(b.len() as u64, Ordering::Relaxed);
                }
                Ok(None) => break,
                Err(_) => {
                    chyby += 1;
                    j += 1;
                    break;
                }
            }
        }
    }
}

/// Stav šetrenia linky pre okno.
pub fn pre_okno(v: &Vnutro) -> Value {
    let vo = Volby::z(&v.nastavenia.lock().unwrap());
    let s = v.linka.s.lock().unwrap();
    let teraz = teraz_s();
    let vy = vyhodnot(&s.data, &vo, teraz);
    json!({
        "zapnute": vo.zapnute,
        "strop": s.vypocet.strop,
        "podiel": s.vypocet.podiel,
        "pasmo": s.vypocet.pasmo,
        "chyba_kapacity": s.vypocet.chyba_kapacity,
        "kapacita": s.odhad.as_ref().map(|o| o.bps),
        "zdroj": s.odhad.as_ref().map(|o| o.zdroj),
        "kapacita_cas": s.odhad.as_ref().and_then(|o| o.cas),
        "rychlost": brzda::linka().rychlost(),
        "meria": s.meria.map(|(p, r)| json!({"podiel": p, "rychlost": r})),
        "sprava": s.sprava,
        "hodiny": hodiny(&s.data, teraz),
        "noc": vy.noc,
        "den": vy.den,
        "odporucanie": vy.odporucanie,
        "merania": s.data.merania.iter().rev().take(5).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod skusky {
    use super::*;

    fn volby() -> Volby {
        Volby {
            zapnute: true,
            rezim: "podiel".into(),
            podiel: 50,
            mbs: 5.0,
            den_od: 7 * 60,
            den_do: 23 * 60,
            den: 50,
            noc: 100,
            kapacita: None,
            merat_v_noci: false,
        }
    }

    #[test]
    fn strop_podla_rezimu() {
        let mut vo = volby();
        // 80 Mbit/s = 10 000 000 B/s
        let k = Some(10_000_000.0);
        assert_eq!(vypocitaj(&vo, k, 600).strop, Some(5_000_000));
        vo.podiel = 25;
        assert_eq!(vypocitaj(&vo, k, 600).strop, Some(2_500_000));
        // bez kapacity sa percentá nedajú použiť
        let v = vypocitaj(&vo, None, 600);
        assert!(v.strop.is_none() && v.chyba_kapacity);
        vo.podiel = 100;
        assert_eq!(
            vypocitaj(&vo, None, 600),
            Vypocet {
                podiel: Some(100),
                ..Default::default()
            }
        );
        vo.rezim = "pevna".into();
        vo.mbs = 2.5;
        assert_eq!(vypocitaj(&vo, None, 600).strop, Some(2_621_440));
        vo.zapnute = false;
        assert_eq!(vypocitaj(&vo, k, 600), Vypocet::default());
    }

    #[test]
    fn rozvrh_den_a_noc_aj_cez_polnoc() {
        let mut vo = volby();
        vo.rezim = "rozvrh".into();
        let k = Some(8_000_000.0);
        let den = vypocitaj(&vo, k, 12 * 60);
        assert_eq!(
            (den.strop, den.pasmo, den.podiel),
            (Some(4_000_000), Some("den"), Some(50))
        );
        let noc = vypocitaj(&vo, k, 23 * 60 + 30);
        assert_eq!((noc.strop, noc.pasmo), (None, Some("noc")));
        assert_eq!(vypocitaj(&vo, k, 6 * 60 + 59).pasmo, Some("noc"));
        assert_eq!(vypocitaj(&vo, k, 7 * 60).pasmo, Some("den"));
        // denné pásmo cez polnoc (napr. nočná zmena): 22:00–06:00
        vo.den_od = 22 * 60;
        vo.den_do = 6 * 60;
        assert!(vo.je_den(23 * 60) && vo.je_den(60) && !vo.je_den(12 * 60) && !vo.je_den(6 * 60));
        // rovnaký začiatok a koniec = celý deň
        vo.den_do = 22 * 60;
        assert!(vo.je_den(0) && vo.je_den(22 * 60) && vo.je_den(12 * 60));
    }

    #[test]
    fn kapacita_rucne_meranie_a_bezne_stahovanie() {
        let teraz = 100 * 86_400;
        let mut d = Data::default();
        assert_eq!(odhad(&d, None, teraz), None);
        // bežné sťahovanie: 10 dní, jeden výnimočný → 90. percentil ho nevezme
        for i in 0..10 {
            let mut h = vec![0.0; 24];
            h[20] = if i == 3 { 50e6 } else { 10e6 + i as f64 };
            d.pasivne.insert(format!("2026-11-{:02}", i + 1), h);
        }
        let o = odhad(&d, None, teraz).unwrap();
        assert_eq!((o.zdroj, o.bps), ("pasivne", 10e6 + 9.0));
        // meranie (vyššie) vyhrá, staré meranie sa nepočíta
        let m = |cas, bps| Meranie {
            cas,
            hodina: 3,
            bps,
            zdroj: "rucne".into(),
            mb: 100.0,
        };
        d.merania.push(m(teraz - 40 * 86_400, 90e6));
        d.merania.push(m(teraz - 86_400, 12e6));
        let o = odhad(&d, None, teraz).unwrap();
        assert_eq!(
            (o.zdroj, o.bps, o.cas),
            ("meranie", 12e6, Some(teraz - 86_400))
        );
        // ručne zadaná má prednosť
        assert_eq!(odhad(&d, Some(1e6), teraz).unwrap().zdroj, "rucne");
        // profil po hodinách
        let h = hodiny(&d, teraz);
        assert_eq!((h[20], h[3], h[10]), (50e6, 12e6, 0.0));
    }

    #[test]
    fn noc_den_a_odporucanie() {
        let vo = volby();
        let mut d = Data::default();
        let mut h = vec![0.0; 24];
        h[2] = 100e6; // v noci 100
        h[18] = 70e6; // cez deň 70 → 70 % − rezerva → 50 %
        d.pasivne.insert("2026-12-01".into(), h);
        let v = vyhodnot(&d, &vo, 0);
        assert_eq!(
            (v.noc, v.den, v.odporucanie),
            (Some(100e6), Some(70e6), Some(50))
        );
        let mut h = vec![0.0; 24];
        h[2] = 100e6;
        h[12] = 98e6; // cez deň skoro celá linka voľná
        d.pasivne.insert("2026-12-01".into(), h);
        assert_eq!(vyhodnot(&d, &vo, 0).odporucanie, Some(75));
        let mut h = vec![0.0; 24];
        h[2] = 100e6;
        h[12] = 30e6;
        d.pasivne.insert("2026-12-01".into(), h);
        assert_eq!(vyhodnot(&d, &vo, 0).odporucanie, Some(25));
        assert_eq!(vyhodnot(&Data::default(), &vo, 0), Vyhodnotenie::default());
    }

    #[test]
    fn vysledok_a_ustalenie_merania() {
        // 4 MB/s rovnomerne, prvá sekunda pomalšia (rozbeh)
        let mut body = vec![(0.0, 0u64)];
        let mut b = 0u64;
        for i in 1..=32 {
            let t = i as f64 * 0.25;
            b += if t <= 1.0 { 250_000 } else { 1_000_000 };
            body.push((t, b));
        }
        let (bps, spolu) = vysledok_merania(&body).unwrap();
        assert!((bps - 4e6).abs() < 1.0, "{bps}");
        assert_eq!(spolu, b);
        assert!(ustalene(&body));
        // kolísanie ±30 % → nie je ustálené
        let mut nerovne = body.clone();
        for (i, x) in nerovne.iter_mut().enumerate().skip(20) {
            x.1 += if i % 8 < 4 { 600_000 } else { 0 };
        }
        assert!(!ustalene(&nerovne));
        assert!(vysledok_merania(&[(0.0, 0), (4.0, 0)]).is_err());
    }

    #[test]
    fn texty_a_cas() {
        assert_eq!(mbs_text(5.9 * MB), "5,9 MB/s");
        assert_eq!(mbit_text(11_750_000.0), "94 Mbit/s");
        assert_eq!(mbit_text(1_000_000.0), "8,0 Mbit/s");
        let c = miestny_cas();
        assert!(
            c.rok >= 2024 && c.minuta_dna() < 24 * 60 && c.datum().len() == 10,
            "{c:?}"
        );
        let vo = volby();
        let vy = vypocitaj(&vo, Some(10_000_000.0), 600);
        assert_eq!(
            veta(&vo, &vy),
            "Šetrenie linky: najviac 4,8 MB/s (50 % linky)."
        );
    }

    #[test]
    fn udaje_sa_ulozia_a_nacitaju() {
        let d = std::env::temp_dir().join(format!("kometa_linka_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let l = Linka::nacitaj(&d);
        {
            let mut s = l.s.lock().unwrap();
            s.data.pasivne.insert("2026-12-05".into(), vec![1.0; 24]);
            l.zapis(&mut s);
        }
        let l2 = Linka::nacitaj(&d);
        assert_eq!(l2.s.lock().unwrap().data.pasivne["2026-12-05"][5], 1.0);
        // poškodený súbor = prázdne údaje
        std::fs::write(d.join("linka.json"), "{x").unwrap();
        assert_eq!(Linka::nacitaj(&d).s.lock().unwrap().data, Data::default());
        let _ = std::fs::remove_dir_all(&d);
    }
}
