//! Obraz dátového disku: ISO 9660 + Joliet – vlastný zapisovač, rovnaký vo Windows, macOS aj Linuxe.
//!
//! - **ISO 9660 úrovne 1** (mená 8.3 veľkými písmenami) – prečíta ho aj starý prehrávač či autorádio;
//! - **Joliet** – pôvodné dlhé mená s diakritikou (najviac 64 znakov; dlhšie sa skrátia a okno to
//!   povie). Windows, macOS aj Linux ukážu mená z Joliet;
//! - súbor väčší ako 4 GB ISO 9660 nevie zapísať – plán ho slušne odmietne (UDF príde neskôr);
//! - veľkosť obrazu sa spočíta presne v sektoroch **pred** zápisom, obsah súborov sa potom len
//!   prúdi do výstupu (súbory sa nenačítajú do pamäte).

use serde::Serialize;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Sektor dátového disku (bajtov).
pub const SEKTOR: u64 = 2048;
/// Najväčší súbor, ktorý ISO 9660 unesie v jednom kuse (4 GiB − 1 bajt).
pub const NAJVIAC_SUBOR: u64 = u32::MAX as u64;
/// Najdlhšie meno v Joliet (znakov UCS-2).
pub const JOLIET_ZNAKOV: usize = 64;
/// Prvý sektor za systémovou oblasťou.
const PVD: u32 = 16;

/// Súbory, ktoré na disk nepatria (pomocné súbory systémov).
const VYNECHAT: [&str; 3] = [".DS_Store", "Thumbs.db", "ehthumbs.db"];

#[derive(Debug, Clone)]
struct Polozka {
    meno: String,
    zdroj: Option<PathBuf>,
    priecinok: bool,
    velkost: u64,
    cas: SystemTime,
    rodic: usize,
    deti: Vec<usize>,
    /// identifikátor v ISO 9660 (d-znaky, pri súboroch s „;1“)
    prim: Vec<u8>,
    /// identifikátor v Joliet (UCS-2, big-endian)
    jol: Vec<u8>,
    /// začiatok obsahu súboru
    lba: u32,
    /// priečinok: začiatok a dĺžka zápisu priečinka v oboch stromoch
    lba_prim: u32,
    dlzka_prim: u32,
    lba_jol: u32,
    dlzka_jol: u32,
}

/// Plán obrazu: strom, rozloženie a čo treba povedať človeku.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    polozky: Vec<Polozka>,
    /// názov disku v ISO 9660 (32 d-znakov) a v Joliet (16 znakov)
    nazov_prim: String,
    nazov_jol: Vec<u8>,
    /// tabuľky ciest: (L, M) pre ISO 9660 a Joliet
    tabulky: [(u32, u32); 2],
    dlzky_tabuliek: [u32; 2],
    /// sektorov celého obrazu
    pub sektorov: u64,
    pub suborov: usize,
    pub priecinkov: usize,
    /// bajtov v súboroch
    pub dat: u64,
    /// skrátené či premenované mená, vynechané položky
    pub upozornenia: Vec<String>,
    /// prečo sa obraz nedá vytvoriť (napr. súbor nad 4 GB)
    pub chyby: Vec<String>,
}

/// Prehľad plánu pre okno.
#[derive(Debug, Clone, Serialize)]
pub struct PrehladPlanu {
    pub sektorov: u64,
    pub bajtov: u64,
    pub suborov: usize,
    pub priecinkov: usize,
    pub upozornenia: Vec<String>,
    pub chyby: Vec<String>,
}

impl Plan {
    pub fn prehlad(&self) -> PrehladPlanu {
        PrehladPlanu {
            sektorov: self.sektorov,
            bajtov: self.sektorov * SEKTOR,
            suborov: self.suborov,
            priecinkov: self.priecinkov,
            upozornenia: self.upozornenia.iter().take(200).cloned().collect(),
            chyby: self.chyby.iter().take(50).cloned().collect(),
        }
    }

    /// Bajtov celého obrazu.
    pub fn bajtov(&self) -> u64 {
        self.sektorov * SEKTOR
    }
}

// ---------------------------------------------------------------------------------------------
// Mená
// ---------------------------------------------------------------------------------------------

/// d-znaky ISO 9660: A–Z, 0–9, „_“; ostatné sa nahradia (diakritika sa odstráni).
fn d_znaky(t: &str) -> String {
    super::super::nazvy::bez_diakritiky(t)
        .chars()
        .map(|c| {
            let c = c.to_ascii_uppercase();
            if c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Meno 8.3 (priečinok 8 znakov bez prípony).
fn meno_83(meno: &str, priecinok: bool) -> (String, String) {
    let (kmen, pripona) = match meno.rfind('.') {
        Some(i) if i > 0 && !priecinok => (&meno[..i], &meno[i + 1..]),
        _ => (meno, ""),
    };
    let mut k: String = d_znaky(kmen).chars().take(8).collect();
    if k.is_empty() {
        k = "_".into();
    }
    let p: String = d_znaky(pripona).chars().take(3).collect();
    (k, p)
}

/// Joliet nedovolí `* / : ; ? \` ani riadiace znaky.
fn joliet_text(meno: &str) -> String {
    meno.chars()
        .map(|c| {
            if matches!(c, '*' | '/' | ':' | ';' | '?' | '\\') || (c as u32) < 0x20 {
                '_'
            } else {
                c
            }
        })
        .collect()
}

fn utf16_dlzka(t: &str) -> usize {
    t.encode_utf16().count()
}

/// Skráti meno na `n` znakov UTF-16; prípona (do 10 znakov) ostane.
fn skrat(meno: &str, n: usize) -> String {
    if utf16_dlzka(meno) <= n {
        return meno.to_string();
    }
    let (kmen, pripona) = match meno.rfind('.') {
        Some(i) if i > 0 && meno.len() - i <= 11 => (&meno[..i], &meno[i..]),
        _ => (meno, ""),
    };
    let miesto = n.saturating_sub(utf16_dlzka(pripona));
    let mut k = String::new();
    for c in kmen.chars() {
        if utf16_dlzka(&k) + c.len_utf16() > miesto {
            break;
        }
        k.push(c);
    }
    format!("{}{}", k.trim_end(), pripona)
}

/// S číslom pred príponou: „meno (2).txt“.
fn s_cislom(meno: &str, i: usize, priecinok: bool) -> String {
    let (kmen, pripona) = match meno.rfind('.') {
        Some(j) if j > 0 && !priecinok => (&meno[..j], &meno[j..]),
        _ => (meno, ""),
    };
    let doplnok = format!(" ({i})");
    let kmen = skrat(
        kmen,
        JOLIET_ZNAKOV - utf16_dlzka(&doplnok) - utf16_dlzka(pripona),
    );
    format!("{kmen}{doplnok}{pripona}")
}

fn ucs2(t: &str) -> Vec<u8> {
    t.encode_utf16().flat_map(|u| u.to_be_bytes()).collect()
}

// ---------------------------------------------------------------------------------------------
// Čas
// ---------------------------------------------------------------------------------------------

/// Sekundy od 1970 → (rok, mesiac, deň, hodina, minúta, sekunda) v UTC.
fn kalendar(cas: SystemTime) -> (i64, u32, u32, u32, u32, u32) {
    let s = match cas.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(_) => 0,
    };
    let dni = s.div_euclid(86_400);
    let zvysok = s.rem_euclid(86_400);
    // civil_from_days (Howard Hinnant)
    let z = dni + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = if m <= 2 { y + 1 } else { y };
    (
        y,
        m,
        d,
        (zvysok / 3600) as u32,
        (zvysok % 3600 / 60) as u32,
        (zvysok % 60) as u32,
    )
}

/// Dátum v zázname priečinka (7 bajtov).
fn datum_zaznamu(cas: SystemTime) -> [u8; 7] {
    let (y, m, d, h, mi, s) = kalendar(cas);
    let y = (y - 1900).clamp(0, 255) as u8;
    [y, m as u8, d as u8, h as u8, mi as u8, s as u8, 0]
}

/// Dátum v popisovači zväzku (17 bajtov: „RRRRMMDDHHMMSScc“ + posun).
fn datum_zvazku(cas: Option<SystemTime>) -> [u8; 17] {
    let mut o = [b'0'; 17];
    o[16] = 0;
    if let Some(c) = cas {
        let (y, m, d, h, mi, s) = kalendar(c);
        let t = format!("{:04}{m:02}{d:02}{h:02}{mi:02}{s:02}00", y.clamp(1, 9999));
        o[..16].copy_from_slice(t.as_bytes());
    }
    o
}

// ---------------------------------------------------------------------------------------------
// Plán
// ---------------------------------------------------------------------------------------------

fn nova(meno: &str, zdroj: Option<PathBuf>, priecinok: bool, rodic: usize) -> Polozka {
    Polozka {
        meno: meno.to_string(),
        zdroj,
        priecinok,
        velkost: 0,
        cas: SystemTime::now(),
        rodic,
        deti: vec![],
        prim: vec![],
        jol: vec![],
        lba: 0,
        lba_prim: 0,
        dlzka_prim: 0,
        lba_jol: 0,
        dlzka_jol: 0,
    }
}

fn meno_zdroja(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| {
            // koreň disku („D:\“, „/“) – pomenuje sa podľa cesty
            let t = p.to_string_lossy();
            let t: String = t.chars().filter(|c| c.is_alphanumeric()).collect();
            if t.is_empty() {
                "disk".into()
            } else {
                t
            }
        })
}

impl Plan {
    /// Plán obrazu z vybraných súborov a priečinkov (priečinok sa na disk dostane aj so svojím
    /// menom). `nazov` – názov disku.
    pub fn naplanuj(zdroje: &[PathBuf], nazov: &str) -> Plan {
        let mut p = Plan {
            polozky: vec![nova("", None, true, 0)],
            ..Default::default()
        };
        let mut navstivene = HashSet::new();
        for z in zdroje {
            p.pridaj(z, 0, &mut navstivene);
        }
        p.pomenuj();
        p.nazov_disku(nazov);
        p.rozloz();
        p.suborov = p.polozky.iter().filter(|x| !x.priecinok).count();
        p.priecinkov = p.polozky.len() - p.suborov - 1;
        p.dat = p
            .polozky
            .iter()
            .filter(|x| !x.priecinok)
            .map(|x| x.velkost)
            .sum();
        p
    }

    fn pridaj(&mut self, zdroj: &Path, rodic: usize, navstivene: &mut HashSet<PathBuf>) {
        let meno = meno_zdroja(zdroj);
        let m = match std::fs::metadata(zdroj) {
            Ok(m) => m,
            Err(e) => {
                self.chyby
                    .push(format!("{} sa nedá prečítať ({e}).", zdroj.display()));
                return;
            }
        };
        let i = self.polozky.len();
        let mut x = nova(&meno, Some(zdroj.to_path_buf()), m.is_dir(), rodic);
        x.cas = m.modified().unwrap_or_else(|_| SystemTime::now());
        if m.is_file() {
            x.velkost = m.len();
            if m.len() > NAJVIAC_SUBOR {
                self.chyby.push(format!(
                    "{} má viac ako 4 GB – taký veľký súbor sa na disk ISO 9660 nedá zapísať. \
                     Rozdeľ ho, alebo ho zmenši (napríklad konverziou videa).",
                    zdroj.display()
                ));
                return;
            }
        } else if !m.is_dir() {
            self.upozornenia.push(format!(
                "{} nie je súbor ani priečinok – vynechá sa.",
                zdroj.display()
            ));
            return;
        }
        self.polozky.push(x);
        self.polozky[rodic].deti.push(i);
        if !m.is_dir() {
            return;
        }
        // priečinok, na ktorý ukazuje odkaz, sa nezacyklí
        let kanon = std::fs::canonicalize(zdroj).unwrap_or_else(|_| zdroj.to_path_buf());
        if !navstivene.insert(kanon) {
            self.upozornenia.push(format!(
                "{} sa opakuje (odkaz na priečinok) – vynechá sa.",
                zdroj.display()
            ));
            return;
        }
        let mut obsah: Vec<PathBuf> = match std::fs::read_dir(zdroj) {
            Ok(r) => r.filter_map(|e| e.ok()).map(|e| e.path()).collect(),
            Err(e) => {
                self.chyby.push(format!(
                    "Priečinok {} sa nedá prečítať ({e}).",
                    zdroj.display()
                ));
                return;
            }
        };
        obsah.sort();
        for c in obsah {
            let n = meno_zdroja(&c);
            if VYNECHAT.contains(&n.as_str()) {
                continue;
            }
            // odkaz na priečinok sa nesleduje (mohol by viesť kamkoľvek)
            if std::fs::symlink_metadata(&c).is_ok_and(|m| m.file_type().is_symlink()) && c.is_dir()
            {
                self.upozornenia.push(format!(
                    "{} je odkaz na priečinok – vynechá sa.",
                    c.display()
                ));
                continue;
            }
            self.pridaj(&c, i, navstivene);
        }
    }

    /// Mená v ISO 9660 (8.3) a Joliet – v každom priečinku jedinečné.
    fn pomenuj(&mut self) {
        for d in 0..self.polozky.len() {
            if !self.polozky[d].priecinok {
                continue;
            }
            let deti = self.polozky[d].deti.clone();
            let mut jol_mena: HashSet<String> = HashSet::new();
            let mut prim_mena: HashSet<String> = HashSet::new();
            for &c in &deti {
                let (meno, priecinok) = (self.polozky[c].meno.clone(), self.polozky[c].priecinok);
                // Joliet
                let cista = joliet_text(&meno);
                let mut j = skrat(&cista, JOLIET_ZNAKOV);
                let mut i = 2;
                while jol_mena.contains(&j.to_lowercase()) {
                    j = s_cislom(&cista, i, priecinok);
                    i += 1;
                }
                if j != meno {
                    let cesta = self.cesta(d);
                    self.upozornenia.push(format!(
                        "{cesta}{meno} → na disku „{j}“ ({})",
                        if utf16_dlzka(&cista) > JOLIET_ZNAKOV {
                            "meno je dlhšie ako 64 znakov"
                        } else if cista != meno {
                            "znaky * / : ; ? \\ disk nedovolí"
                        } else {
                            "rovnaké meno už v priečinku je"
                        }
                    ));
                }
                jol_mena.insert(j.to_lowercase());
                self.polozky[c].jol = ucs2(&j);
                // ISO 9660 úrovne 1
                let (k, p) = meno_83(&meno, priecinok);
                let spoj = |k: &str| {
                    if priecinok {
                        k.to_string()
                    } else if p.is_empty() {
                        format!("{k}.")
                    } else {
                        format!("{k}.{p}")
                    }
                };
                let mut m = spoj(&k);
                let mut i = 1;
                while prim_mena.contains(&m) {
                    let doplnok = format!("~{i}");
                    let kmen: String = k.chars().take(8 - doplnok.len()).collect();
                    m = spoj(&format!("{kmen}{doplnok}"));
                    i += 1;
                }
                prim_mena.insert(m.clone());
                let mut b = m.into_bytes();
                if !priecinok {
                    b.extend_from_slice(b";1");
                }
                self.polozky[c].prim = b;
            }
        }
    }

    /// Cesta priečinka pre človeka („Fotky/Leto/“).
    fn cesta(&self, mut d: usize) -> String {
        let mut casti = vec![];
        while d != 0 {
            casti.push(self.polozky[d].meno.clone());
            d = self.polozky[d].rodic;
        }
        casti.reverse();
        casti.iter().map(|c| format!("{c}/")).collect()
    }

    fn nazov_disku(&mut self, nazov: &str) {
        let n = nazov.trim();
        let n = if n.is_empty() { "Kometa" } else { n };
        self.nazov_prim = d_znaky(n).chars().take(32).collect();
        let jol: String = joliet_text(n).chars().take(16).collect();
        let mut j = ucs2(&jol);
        j.truncate(32);
        self.nazov_jol = j;
    }

    /// Deti priečinka v poradí záznamov (podľa identifikátora).
    fn zoradene(&self, d: usize, joliet: bool) -> Vec<usize> {
        let mut deti = self.polozky[d].deti.clone();
        deti.sort_by(|&a, &b| {
            let (x, y) = if joliet {
                (&self.polozky[a].jol, &self.polozky[b].jol)
            } else {
                (&self.polozky[a].prim, &self.polozky[b].prim)
            };
            x.cmp(y)
        });
        deti
    }

    /// Priečinky v poradí tabuľky ciest: po úrovniach, podľa čísla rodiča a mena.
    fn poradie_priecinkov(&self, joliet: bool) -> Vec<usize> {
        let mut out = vec![0usize];
        let mut fronta = VecDeque::from([0usize]);
        while let Some(d) = fronta.pop_front() {
            for c in self.zoradene(d, joliet) {
                if self.polozky[c].priecinok {
                    out.push(c);
                    fronta.push_back(c);
                }
            }
        }
        out
    }

    /// Bajtov zápisu priečinka (záznamy neprekročia hranicu sektora).
    fn dlzka_priecinka(&self, d: usize, joliet: bool) -> u32 {
        let mut dlzky = vec![34usize, 34];
        for c in self.zoradene(d, joliet) {
            let id = if joliet {
                self.polozky[c].jol.len()
            } else {
                self.polozky[c].prim.len()
            };
            dlzky.push(dlzka_zaznamu(id));
        }
        let mut pozicia = 0usize;
        for l in dlzky {
            let v_sektore = pozicia % SEKTOR as usize;
            if v_sektore + l > SEKTOR as usize {
                pozicia += SEKTOR as usize - v_sektore;
            }
            pozicia += l;
        }
        pozicia.div_ceil(SEKTOR as usize) as u32 * SEKTOR as u32
    }

    fn dlzka_tabulky(&self, joliet: bool) -> u32 {
        self.poradie_priecinkov(joliet)
            .iter()
            .map(|&d| {
                let id = if d == 0 {
                    1
                } else if joliet {
                    self.polozky[d].jol.len()
                } else {
                    self.polozky[d].prim.len()
                };
                (8 + id + id % 2) as u32
            })
            .sum()
    }

    /// Rozloženie: popisovače, tabuľky ciest, priečinky oboch stromov, obsah súborov.
    fn rozloz(&mut self) {
        let mut lba = PVD + 3;
        for (k, joliet) in [false, true].into_iter().enumerate() {
            let dlzka = self.dlzka_tabulky(joliet);
            let sektorov = (dlzka as u64).div_ceil(SEKTOR) as u32;
            self.dlzky_tabuliek[k] = dlzka;
            self.tabulky[k] = (lba, lba + sektorov);
            lba += 2 * sektorov;
        }
        for joliet in [false, true] {
            for d in self.poradie_priecinkov(joliet) {
                let dlzka = self.dlzka_priecinka(d, joliet);
                let x = &mut self.polozky[d];
                if joliet {
                    x.lba_jol = lba;
                    x.dlzka_jol = dlzka;
                } else {
                    x.lba_prim = lba;
                    x.dlzka_prim = dlzka;
                }
                lba += dlzka / SEKTOR as u32;
            }
        }
        // obsah súborov v poradí stromu (priečinok po priečinku)
        let mut zasobnik = vec![0usize];
        let mut subory = vec![];
        while let Some(d) = zasobnik.pop() {
            let deti = self.zoradene(d, false);
            for &c in &deti {
                if !self.polozky[c].priecinok {
                    subory.push(c);
                }
            }
            for &c in deti.iter().rev() {
                if self.polozky[c].priecinok {
                    zasobnik.push(c);
                }
            }
        }
        let mut lba = lba as u64;
        for c in subory {
            let x = &mut self.polozky[c];
            x.lba = lba.min(u32::MAX as u64) as u32;
            lba += x.velkost.div_ceil(SEKTOR);
        }
        // malý disk má aspoň 300 sektorov – niektoré mechaniky menšiu stopu nezapíšu
        self.sektorov = lba.max(300);
    }

    /// Súbory v poradí, v akom idú na disk: (cesta, začiatok, veľkosť).
    fn subory_na_disku(&self) -> Vec<(&Path, u64, u64)> {
        let mut v: Vec<_> = self
            .polozky
            .iter()
            .filter(|x| !x.priecinok)
            .filter_map(|x| Some((x.zdroj.as_deref()?, x.lba as u64, x.velkost)))
            .collect();
        v.sort_by_key(|x| x.1);
        v
    }
}

fn dlzka_zaznamu(id: usize) -> usize {
    33 + id + (id + 1) % 2
}

// ---------------------------------------------------------------------------------------------
// Zápis
// ---------------------------------------------------------------------------------------------

fn obe_u32(o: &mut [u8], x: u32) {
    o[..4].copy_from_slice(&x.to_le_bytes());
    o[4..8].copy_from_slice(&x.to_be_bytes());
}

fn obe_u16(o: &mut [u8], x: u16) {
    o[..2].copy_from_slice(&x.to_le_bytes());
    o[2..4].copy_from_slice(&x.to_be_bytes());
}

fn zaznam(id: &[u8], lba: u32, dlzka: u32, priecinok: bool, cas: SystemTime) -> Vec<u8> {
    let l = dlzka_zaznamu(id.len());
    let mut r = vec![0u8; l];
    r[0] = l as u8;
    obe_u32(&mut r[2..10], lba);
    obe_u32(&mut r[10..18], dlzka);
    r[18..25].copy_from_slice(&datum_zaznamu(cas));
    r[25] = if priecinok { 2 } else { 0 };
    obe_u16(&mut r[28..32], 1);
    r[32] = id.len() as u8;
    r[33..33 + id.len()].copy_from_slice(id);
    r
}

/// Text doplnený medzerami (a-znaky).
fn pole(o: &mut [u8], t: &str) {
    o.fill(b' ');
    let b = t.as_bytes();
    let n = b.len().min(o.len());
    o[..n].copy_from_slice(&b[..n]);
}

/// Text v UCS-2 doplnený medzerami (Joliet).
fn pole_ucs2(o: &mut [u8], t: &[u8]) {
    for ch in o.chunks_mut(2) {
        ch.copy_from_slice(&[0, b' '][..ch.len()]);
    }
    let n = t.len().min(o.len()) & !1;
    o[..n].copy_from_slice(&t[..n]);
}

impl Plan {
    fn popisovac(&self, joliet: bool) -> Vec<u8> {
        let k = joliet as usize;
        let mut s = vec![0u8; SEKTOR as usize];
        s[0] = if joliet { 2 } else { 1 };
        s[1..6].copy_from_slice(b"CD001");
        s[6] = 1;
        if joliet {
            pole_ucs2(&mut s[8..40], &[]);
            pole_ucs2(&mut s[40..72], &self.nazov_jol);
            // UCS-2 úrovne 3
            s[88..91].copy_from_slice(b"%/E");
        } else {
            pole(&mut s[8..40], "");
            pole(&mut s[40..72], &self.nazov_prim);
        }
        obe_u32(&mut s[80..88], self.sektorov.min(u32::MAX as u64) as u32);
        obe_u16(&mut s[120..124], 1);
        obe_u16(&mut s[124..128], 1);
        obe_u16(&mut s[128..132], SEKTOR as u16);
        obe_u32(&mut s[132..140], self.dlzky_tabuliek[k]);
        let (l, m) = self.tabulky[k];
        s[140..144].copy_from_slice(&l.to_le_bytes());
        s[148..152].copy_from_slice(&m.to_be_bytes());
        let koren = &self.polozky[0];
        let (lba, dlzka) = if joliet {
            (koren.lba_jol, koren.dlzka_jol)
        } else {
            (koren.lba_prim, koren.dlzka_prim)
        };
        s[156..190].copy_from_slice(&zaznam(&[0], lba, dlzka, true, koren.cas));
        let aplikacia = format!("KOMETA {}", super::super::VERZIA);
        for (od, do_, t) in [
            (190, 318, ""),
            (318, 446, ""),
            (446, 574, ""),
            (574, 702, aplikacia.as_str()),
            (702, 739, ""),
            (739, 776, ""),
            (776, 813, ""),
        ] {
            if joliet {
                pole_ucs2(&mut s[od..do_], &ucs2(t));
            } else {
                pole(&mut s[od..do_], t);
            }
        }
        let teraz = Some(koren.cas);
        s[813..830].copy_from_slice(&datum_zvazku(teraz));
        s[830..847].copy_from_slice(&datum_zvazku(teraz));
        s[847..864].copy_from_slice(&datum_zvazku(None));
        s[864..881].copy_from_slice(&datum_zvazku(None));
        s[881] = 1;
        s
    }

    fn tabulka(&self, joliet: bool, m: bool) -> Vec<u8> {
        let poradie = self.poradie_priecinkov(joliet);
        let cislo: HashMap<usize, u16> = poradie
            .iter()
            .enumerate()
            .map(|(i, &d)| (d, (i + 1).min(u16::MAX as usize) as u16))
            .collect();
        let mut o = vec![];
        for &d in &poradie {
            let x = &self.polozky[d];
            let id: &[u8] = if d == 0 {
                &[0]
            } else if joliet {
                &x.jol
            } else {
                &x.prim
            };
            let lba = if joliet { x.lba_jol } else { x.lba_prim };
            let rodic = cislo[&x.rodic];
            o.push(id.len() as u8);
            o.push(0);
            if m {
                o.extend_from_slice(&lba.to_be_bytes());
                o.extend_from_slice(&rodic.to_be_bytes());
            } else {
                o.extend_from_slice(&lba.to_le_bytes());
                o.extend_from_slice(&rodic.to_le_bytes());
            }
            o.extend_from_slice(id);
            if id.len() % 2 == 1 {
                o.push(0);
            }
        }
        o.resize(
            (o.len() as u64).div_ceil(SEKTOR).max(1) as usize * SEKTOR as usize,
            0,
        );
        o
    }

    fn priecinok(&self, d: usize, joliet: bool) -> Vec<u8> {
        let x = &self.polozky[d];
        let r = &self.polozky[x.rodic];
        let (lba, dlzka, rlba, rdlzka) = if joliet {
            (x.lba_jol, x.dlzka_jol, r.lba_jol, r.dlzka_jol)
        } else {
            (x.lba_prim, x.dlzka_prim, r.lba_prim, r.dlzka_prim)
        };
        let mut zaznamy = vec![
            zaznam(&[0], lba, dlzka, true, x.cas),
            zaznam(&[1], rlba, rdlzka, true, r.cas),
        ];
        for c in self.zoradene(d, joliet) {
            let y = &self.polozky[c];
            let id = if joliet { &y.jol } else { &y.prim };
            zaznamy.push(if y.priecinok {
                let (l, n) = if joliet {
                    (y.lba_jol, y.dlzka_jol)
                } else {
                    (y.lba_prim, y.dlzka_prim)
                };
                zaznam(id, l, n, true, y.cas)
            } else {
                zaznam(id, y.lba, y.velkost as u32, false, y.cas)
            });
        }
        let mut o: Vec<u8> = vec![];
        for z in zaznamy {
            let v_sektore = o.len() % SEKTOR as usize;
            if v_sektore + z.len() > SEKTOR as usize {
                o.resize(o.len() + SEKTOR as usize - v_sektore, 0);
            }
            o.extend_from_slice(&z);
        }
        o.resize(dlzka as usize, 0);
        o
    }

    /// Všetko pred obsahom súborov: systémová oblasť, popisovače, tabuľky ciest a priečinky.
    pub fn hlavicka(&self) -> Vec<u8> {
        let mut o = vec![0u8; PVD as usize * SEKTOR as usize];
        o.extend(self.popisovac(false));
        o.extend(self.popisovac(true));
        let mut t = vec![0u8; SEKTOR as usize];
        t[0] = 255;
        t[1..6].copy_from_slice(b"CD001");
        t[6] = 1;
        o.extend(t);
        for joliet in [false, true] {
            o.extend(self.tabulka(joliet, false));
            o.extend(self.tabulka(joliet, true));
        }
        for joliet in [false, true] {
            for d in self.poradie_priecinkov(joliet) {
                o.extend(self.priecinok(d, joliet));
            }
        }
        o
    }

    /// Zapíše celý obraz. `priebeh(bajtov)` dostane, koľko je zapísané; keď vráti `false`, zápis
    /// sa zastaví (zrušenie).
    pub fn zapis(
        &self,
        out: &mut dyn Write,
        priebeh: &mut dyn FnMut(u64) -> bool,
    ) -> Result<(), String> {
        if let Some(c) = self.chyby.first() {
            return Err(c.clone());
        }
        let zrusene = || "Zrušené".to_string();
        let chyba_zapisu = |e: std::io::Error| format!("Obraz sa nedá zapísať: {e}");
        let h = self.hlavicka();
        out.write_all(&h).map_err(chyba_zapisu)?;
        let mut zapisane = h.len() as u64;
        if !priebeh(zapisane) {
            return Err(zrusene());
        }
        let nuly = vec![0u8; SEKTOR as usize];
        let mut buf = vec![0u8; 1 << 20];
        for (cesta, lba, velkost) in self.subory_na_disku() {
            // medzera pred súborom (nemala by byť – súbory idú za sebou)
            while zapisane < lba * SEKTOR {
                let n = (lba * SEKTOR - zapisane).min(SEKTOR) as usize;
                out.write_all(&nuly[..n]).map_err(chyba_zapisu)?;
                zapisane += n as u64;
            }
            let mut f = std::fs::File::open(cesta)
                .map_err(|e| format!("{} sa nedá otvoriť ({e}).", cesta.display()))?;
            let mut zostava = velkost;
            while zostava > 0 {
                let k = zostava.min(buf.len() as u64) as usize;
                let n = f
                    .read(&mut buf[..k])
                    .map_err(|e| format!("{} sa nedá prečítať ({e}).", cesta.display()))?;
                if n == 0 {
                    return Err(format!(
                        "{} sa medzitým zmenil (je kratší) – pridaj ho znova.",
                        cesta.display()
                    ));
                }
                out.write_all(&buf[..n]).map_err(chyba_zapisu)?;
                zostava -= n as u64;
                zapisane += n as u64;
                if !priebeh(zapisane) {
                    return Err(zrusene());
                }
            }
            let doplnok = (SEKTOR - velkost % SEKTOR) % SEKTOR;
            out.write_all(&nuly[..doplnok as usize])
                .map_err(chyba_zapisu)?;
            zapisane += doplnok;
        }
        while zapisane < self.bajtov() {
            let n = (self.bajtov() - zapisane).min(SEKTOR) as usize;
            out.write_all(&nuly[..n]).map_err(chyba_zapisu)?;
            zapisane += n as u64;
        }
        out.flush().map_err(chyba_zapisu)?;
        priebeh(zapisane);
        Ok(())
    }
}

/// Veľkosť hotového obrazu ISO v sektoroch; skontroluje, že to je obraz dátového disku.
pub fn over_obraz(cesta: &Path) -> Result<u64, String> {
    let m = std::fs::metadata(cesta).map_err(|e| format!("Obraz sa nedá otvoriť ({e})."))?;
    if !m.is_file() {
        return Err("Vyber súbor obrazu ISO.".into());
    }
    let mut f = std::fs::File::open(cesta).map_err(|e| format!("Obraz sa nedá otvoriť ({e})."))?;
    let mut s = vec![0u8; SEKTOR as usize];
    use std::io::Seek;
    let ok = f
        .seek(std::io::SeekFrom::Start(PVD as u64 * SEKTOR))
        .is_ok()
        && f.read_exact(&mut s).is_ok()
        && &s[1..6] == b"CD001";
    // UDF bez ISO 9660 má na začiatku „BEA01“
    let udf = !ok && {
        let mut t = vec![0u8; SEKTOR as usize];
        f.seek(std::io::SeekFrom::Start(PVD as u64 * SEKTOR))
            .is_ok()
            && f.read_exact(&mut t).is_ok()
            && &t[1..6] == b"BEA01"
    };
    if !ok && !udf {
        return Err("Súbor nie je obraz dátového disku ISO (chýba v ňom ISO 9660 aj UDF).".into());
    }
    if m.len() % SEKTOR != 0 {
        return Err("Obraz nemá celé sektory (2048 B) – je poškodený alebo neúplný.".into());
    }
    Ok(m.len() / SEKTOR)
}

#[cfg(test)]
mod skusky {
    use super::*;

    fn docasny(meno: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("kometa-iso-{meno}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Jednoduchá čítačka obrazu pre skúšky: Joliet strom → (cesta, obsah).
    fn precitaj(obraz: &[u8], joliet: bool) -> Vec<(String, Vec<u8>)> {
        let s = |lba: u32| &obraz[lba as usize * 2048..];
        let pvd = s(if joliet { 17 } else { 16 });
        let koren = &pvd[156..190];
        let mut out = vec![];
        fn prejdi(
            obraz: &[u8],
            lba: u32,
            dlzka: u32,
            cesta: &str,
            joliet: bool,
            out: &mut Vec<(String, Vec<u8>)>,
        ) {
            let data = &obraz[lba as usize * 2048..(lba + dlzka.div_ceil(2048)) as usize * 2048];
            let mut i = 0;
            while i < dlzka as usize {
                let l = data[i] as usize;
                if l == 0 {
                    i = (i / 2048 + 1) * 2048;
                    continue;
                }
                let r = &data[i..i + l];
                let id = &r[33..33 + r[32] as usize];
                let elba = u32::from_le_bytes(r[2..6].try_into().unwrap());
                let edl = u32::from_le_bytes(r[10..14].try_into().unwrap());
                assert_eq!(u32::from_be_bytes(r[6..10].try_into().unwrap()), elba);
                if id != [0] && id != [1] {
                    let meno = if joliet {
                        let u: Vec<u16> = id
                            .chunks(2)
                            .map(|c| u16::from_be_bytes([c[0], c[1]]))
                            .collect();
                        String::from_utf16(&u).unwrap()
                    } else {
                        String::from_utf8(id.to_vec()).unwrap()
                    };
                    let c = format!("{cesta}{meno}");
                    if r[25] & 2 != 0 {
                        out.push((format!("{c}/"), vec![]));
                        prejdi(obraz, elba, edl, &format!("{c}/"), joliet, out);
                    } else {
                        let o = elba as usize * 2048;
                        out.push((c, obraz[o..o + edl as usize].to_vec()));
                    }
                }
                i += l;
            }
        }
        let lba = u32::from_le_bytes(koren[2..6].try_into().unwrap());
        let dl = u32::from_le_bytes(koren[10..14].try_into().unwrap());
        prejdi(obraz, lba, dl, "", joliet, &mut out);
        out.sort();
        out
    }

    fn strom(d: &Path) -> PathBuf {
        let z = d.join("zdroj");
        std::fs::create_dir_all(z.join("Fotky z leta/Žilina")).unwrap();
        std::fs::create_dir_all(z.join("Prázdny")).unwrap();
        std::fs::write(z.join("Fotky z leta/Žilina/ťava.jpg"), vec![7u8; 5000]).unwrap();
        std::fs::write(z.join("Fotky z leta/čítaj ma.txt"), b"Ahoj, svet!").unwrap();
        std::fs::write(z.join("Fotky z leta/prázdny.txt"), b"").unwrap();
        let dlhe = format!("{}.mp3", "Veľmi dlhý názov skladby ".repeat(4));
        std::fs::write(z.join("Fotky z leta").join(&dlhe), vec![1u8; 2048]).unwrap();
        std::fs::write(z.join("Fotky z leta/.DS_Store"), b"x").unwrap();
        z
    }

    #[test]
    fn joliet_a_iso9660_so_spravnym_obsahom() {
        let d = docasny("strom");
        let z = strom(&d);
        let plan = Plan::naplanuj(
            &[z.join("Fotky z leta"), z.join("Prázdny")],
            "Leto 2026 – Žilina",
        );
        assert!(plan.chyby.is_empty(), "{:?}", plan.chyby);
        let mut obraz = vec![];
        let mut posledne = 0;
        plan.zapis(&mut obraz, &mut |n| {
            posledne = n;
            true
        })
        .unwrap();
        assert_eq!(obraz.len() as u64, plan.bajtov(), "veľkosť sedí s plánom");
        assert_eq!(posledne, plan.bajtov());
        assert_eq!(plan.suborov, 4);
        assert_eq!(plan.priecinkov, 3);
        let j = precitaj(&obraz, true);
        let mena: Vec<&str> = j.iter().map(|x| x.0.as_str()).collect();
        assert!(mena.contains(&"Fotky z leta/Žilina/ťava.jpg"), "{mena:?}");
        assert!(mena.contains(&"Prázdny/"), "{mena:?}");
        assert!(!mena.iter().any(|m| m.contains("DS_Store")));
        let txt = j
            .iter()
            .find(|x| x.0 == "Fotky z leta/čítaj ma.txt")
            .unwrap();
        assert_eq!(txt.1, b"Ahoj, svet!");
        assert_eq!(
            j.iter().find(|x| x.0.ends_with("ťava.jpg")).unwrap().1,
            vec![7u8; 5000]
        );
        let dlhe = j.iter().find(|x| x.0.ends_with(".mp3")).unwrap();
        let meno = dlhe.0.rsplit('/').next().unwrap();
        assert!(
            meno.encode_utf16().count() <= 64 && meno.ends_with(".mp3"),
            "{meno}"
        );
        assert!(
            plan.upozornenia.iter().any(|u| u.contains("dlhšie ako 64")),
            "{:?}",
            plan.upozornenia
        );
        // ISO 9660: mená 8.3 veľkými písmenami
        let p = precitaj(&obraz, false);
        for (c, _) in &p {
            for cast in c.trim_end_matches('/').split('/') {
                let cast = cast.trim_end_matches(";1");
                let (k, e) = cast.split_once('.').unwrap_or((cast, ""));
                assert!(k.len() <= 8 && e.len() <= 3, "{cast}");
                assert!(
                    cast.chars().all(|c| c.is_ascii_uppercase()
                        || c.is_ascii_digit()
                        || c == '_'
                        || c == '.'
                        || c == '~'),
                    "{cast}"
                );
            }
        }
        assert!(
            p.iter().any(|x| x.0 == "FOTKY_Z_/ZILINA/TAVA.JPG;1"),
            "{p:?}"
        );
        // názov disku
        assert_eq!(&obraz[16 * 2048 + 40..16 * 2048 + 52], b"LETO_2026___");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn rovnake_mena_a_vela_suborov() {
        let d = docasny("mena");
        let a = d.join("a");
        let b = d.join("b");
        std::fs::create_dir_all(a.join("Hudba")).unwrap();
        std::fs::create_dir_all(b.join("Hudba")).unwrap();
        for i in 0..150 {
            std::fs::write(
                a.join("Hudba")
                    .join(format!("skladba s dlhým menom {i:03}.mp3")),
                [i as u8],
            )
            .unwrap();
        }
        std::fs::write(b.join("Hudba/x.txt"), b"b").unwrap();
        let plan = Plan::naplanuj(&[a.join("Hudba"), b.join("Hudba")], "");
        let mut obraz = vec![];
        plan.zapis(&mut obraz, &mut |_| true).unwrap();
        let j = precitaj(&obraz, true);
        assert!(
            j.iter().any(|x| x.0 == "Hudba (2)/x.txt"),
            "druhý priečinok s rovnakým menom dostane číslo"
        );
        assert_eq!(
            j.iter()
                .filter(|x| x.0.starts_with("Hudba/") && x.0.ends_with(".mp3"))
                .count(),
            150
        );
        let p = precitaj(&obraz, false);
        let mut mena: Vec<&String> = p.iter().map(|x| &x.0).collect();
        let n = mena.len();
        mena.dedup();
        assert_eq!(n, mena.len(), "mená 8.3 sú jedinečné");
        // obsah súborov sedí aj cez ISO 9660 (priečinok má viac sektorov)
        assert_eq!(p.iter().filter(|x| !x.0.ends_with('/')).count(), 151);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn velky_subor_sa_odmietne_a_zrusenie() {
        let d = docasny("velky");
        let f = std::fs::File::create(d.join("film.mkv")).unwrap();
        f.set_len(NAJVIAC_SUBOR + 1).unwrap();
        let plan = Plan::naplanuj(&[d.join("film.mkv")], "x");
        assert!(plan.chyby[0].contains("viac ako 4 GB"), "{:?}", plan.chyby);
        assert!(plan.zapis(&mut std::io::sink(), &mut |_| true).is_err());
        std::fs::remove_file(d.join("film.mkv")).unwrap();
        std::fs::write(d.join("a.bin"), vec![0u8; 3 << 20]).unwrap();
        let plan = Plan::naplanuj(&[d.join("a.bin")], "x");
        let r = plan.zapis(&mut std::io::sink(), &mut |n| n < 2 << 20);
        assert_eq!(r.unwrap_err(), "Zrušené");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn hotovy_obraz_sa_rozpozna() {
        let d = docasny("obraz");
        std::fs::write(d.join("a.txt"), b"a").unwrap();
        let plan = Plan::naplanuj(&[d.join("a.txt")], "x");
        let mut f = std::fs::File::create(d.join("x.iso")).unwrap();
        plan.zapis(&mut f, &mut |_| true).unwrap();
        drop(f);
        assert_eq!(over_obraz(&d.join("x.iso")).unwrap(), plan.sektorov);
        std::fs::write(d.join("zly.iso"), vec![0u8; 40 * 2048]).unwrap();
        assert!(over_obraz(&d.join("zly.iso"))
            .unwrap_err()
            .contains("nie je obraz"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn kalendar_sedi() {
        let c = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_772_000_000);
        // 2026-02-25 06:13:20 UTC
        assert_eq!(kalendar(c), (2026, 2, 25, 6, 13, 20));
        assert_eq!(kalendar(SystemTime::UNIX_EPOCH), (1970, 1, 1, 0, 0, 0));
        assert_eq!(&datum_zvazku(Some(c))[..16], b"2026022506132000");
    }

    /// Nezávislá kontrola: obraz rozbalí bsdtar (libarchive) – Windows ho má ako tar.exe, macOS
    /// ako tar, v Linuxe balík libarchive-tools. Bez bsdtar sa skúška preskočí.
    #[test]
    fn obraz_rozbali_bsdtar() {
        let tar = ["bsdtar", "tar"].into_iter().find(|t| {
            std::process::Command::new(t)
                .arg("--version")
                .output()
                .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("bsdtar"))
        });
        let Some(tar) = tar else {
            eprintln!("bsdtar nie je – preskakujem");
            return;
        };
        let d = docasny("bsdtar");
        let z = strom(&d);
        let plan = Plan::naplanuj(&[z.join("Fotky z leta"), z.join("Prázdny")], "Skúška");
        let mut f = std::fs::File::create(d.join("x.iso")).unwrap();
        plan.zapis(&mut f, &mut |_| true).unwrap();
        drop(f);
        let von = d.join("von");
        std::fs::create_dir_all(&von).unwrap();
        let mut c = std::process::Command::new(tar);
        // mená z Joliet (UTF-16) vie bsdtar zapísať len v jazykovom prostredí s UTF-8
        if cfg!(target_os = "macos") {
            c.env("LC_ALL", "en_US.UTF-8");
        } else if cfg!(unix) {
            c.env("LC_ALL", "C.UTF-8");
        }
        let o = c
            .arg("-xf")
            .arg(d.join("x.iso"))
            .arg("-C")
            .arg(&von)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(
            std::fs::read(von.join("Fotky z leta/Žilina/ťava.jpg")).unwrap(),
            vec![7u8; 5000]
        );
        assert_eq!(
            std::fs::read(von.join("Fotky z leta/čítaj ma.txt")).unwrap(),
            b"Ahoj, svet!"
        );
        assert!(von.join("Prázdny").is_dir());
        let _ = std::fs::remove_dir_all(&d);
    }
}
