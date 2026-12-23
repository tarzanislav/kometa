//! Prebalenie Matroska: hlavičky, prílohy, kapitoly a bloky sa preberú bajt po bajte, nové
//! titulky sa vložia do zhlukov podľa času. Prepíše sa len Tracks (nové stopy, FlagDefault
//! titulkov), Tags (značky nových stôp), SeekHead a Cues (miesta v súbore).

use super::{chyba, nesedi, vysledne_stopy, DoplnkySuboru, NovaStopa, StopaObsahu, Zmeny};
use crate::chyba::{Chyba, Vysledok};
use crate::media::mkv::{
    id_bajty, prvok, stopa_prvok, text, uid, uint, vint, vint8, void, znacka_stopy, StopaVystupu,
    ATTACHMENTS, CHAPTERS, CLUSTER, CUES, EBML, INFO, REZERVA_SEEKHEAD, SEEK, SEEKHEAD, SEEKID,
    SEEKPOS, SEGMENT, SIMPLEBLOCK, TAGS, TIMESTAMP, TRACKS, VOID,
};
use crate::media::{Druh, InfoStopy, Kapitola, Kodek, Obal};
use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

const CRC: u32 = 0xBF;
const BLOCK_GROUP: u32 = 0xA0;
const BLOCK: u32 = 0xA1;
const ENCRYPTED_BLOCK: u32 = 0xAF;
const TRACK_ENTRY: u32 = 0xAE;
const TAG: u32 = 0x7373;
const ATTACHED_FILE: u32 = 0x61A7;
const EDITION: u32 = 0x45B9;
const CHAPTER_ATOM: u32 = 0xB6;
/// Prvky, ktoré ukončia zhluk s nepoznanou dĺžkou.
const UROVEN1: [u32; 8] = [
    SEEKHEAD,
    INFO,
    TRACKS,
    CLUSTER,
    CUES,
    CHAPTERS,
    ATTACHMENTS,
    TAGS,
];
/// Najväčší prvok, ktorý sa drží v pamäti (zhluk, prílohy…).
const NAJVIAC: u64 = 256 << 20;

/// Prvok na úrovni Segmentu (pozície v súbore).
#[derive(Clone, Copy, Debug)]
struct Prvok {
    id: u32,
    zac: u64,
    telo: u64,
    koniec: u64,
}

struct Subor {
    f: BufReader<File>,
    poz: u64,
    dlzka: u64,
    /// začiatok obsahu Segmentu
    segment: u64,
    prvky: Vec<Prvok>,
}

/// Číslo premennej dĺžky na začiatku `d`: (hodnota, dĺžka, samé jednotky).
fn citaj_vint(d: &[u8], s_znackou: bool) -> Option<(u64, usize, bool)> {
    let b = *d.first()?;
    let n = b.leading_zeros() as usize + 1;
    if n > 8 || d.len() < n {
        return None;
    }
    let maska = 0xFFu64 >> n;
    let mut v = if s_znackou {
        b as u64
    } else {
        b as u64 & maska
    };
    let mut jednotky = b as u64 & maska == maska;
    for x in &d[1..n] {
        v = v << 8 | *x as u64;
        jednotky &= *x == 0xFF;
    }
    Some((v, n, jednotky))
}

/// Podprvok v pamäti: celý (s hlavičkou) aj jeho obsah.
#[derive(Clone, Copy)]
struct Dieta<'a> {
    id: u32,
    cele: &'a [u8],
    telo: &'a [u8],
}

impl Dieta<'_> {
    fn cislo(&self) -> u64 {
        self.telo.iter().take(8).fold(0, |a, &b| a << 8 | b as u64)
    }
    fn text(&self) -> String {
        String::from_utf8_lossy(self.telo)
            .trim_end_matches('\0')
            .to_string()
    }
}

/// Podprvky v pamäti; čokoľvek, čo presahuje, je chyba (nič sa potichu nevynechá).
fn deti(d: &[u8]) -> Vysledok<Vec<Dieta<'_>>> {
    let zle = || chyba("poškodený prvok MKV");
    let mut out = vec![];
    let mut i = 0;
    while i < d.len() {
        let (id, a, _) = citaj_vint(&d[i..], true).ok_or_else(zle)?;
        let (n, b, neznama) = citaj_vint(&d[i + a..], false).ok_or_else(zle)?;
        let telo = i + a + b;
        if a > 4 || neznama || n > (d.len() - telo) as u64 {
            return Err(zle());
        }
        let koniec = telo + n as usize;
        out.push(Dieta {
            id: id as u32,
            cele: &d[i..koniec],
            telo: &d[telo..koniec],
        });
        i = koniec;
    }
    Ok(out)
}

fn najdi<'a>(d: &[Dieta<'a>], id: u32) -> Option<Dieta<'a>> {
    d.iter().find(|x| x.id == id).copied()
}

impl Subor {
    fn otvor(cesta: &Path) -> Vysledok<Self> {
        let f = File::open(cesta)?;
        let dlzka = f.metadata()?.len();
        let mut s = Subor {
            f: BufReader::with_capacity(1 << 18, f),
            poz: 0,
            dlzka,
            segment: 0,
            prvky: vec![],
        };
        let (id, telo, koniec) = s.hlavicka(0)?;
        if id != EBML {
            return Err(chyba("súbor nezačína hlavičkou EBML"));
        }
        let zac = koniec.ok_or_else(|| chyba("poškodená hlavička EBML"))?;
        debug_assert!(telo <= zac);
        let (id, telo, koniec) = s.hlavicka(zac)?;
        if id != SEGMENT {
            return Err(chyba("chýba Segment"));
        }
        s.segment = telo;
        let koniec = koniec.unwrap_or(dlzka);
        if koniec > dlzka {
            return Err(chyba("súbor je neúplný (useknutý)"));
        }
        if koniec < dlzka {
            return Err(chyba("za koncom videa sú ďalšie údaje"));
        }
        let mut poz = telo;
        while poz < dlzka {
            let (id, telo, koniec) = s.hlavicka(poz)?;
            let koniec = match koniec {
                Some(k) if k > dlzka => return Err(chyba("súbor je neúplný (useknutý)")),
                Some(k) => k,
                // živé nahrávky: zhluk bez dĺžky trvá po ďalší prvok najvyššej úrovne
                None if id == CLUSTER => {
                    let mut p = telo;
                    while p < dlzka {
                        let (id, _, k) = s.hlavicka(p)?;
                        if UROVEN1.contains(&id) {
                            break;
                        }
                        p = k
                            .filter(|&k| k <= dlzka)
                            .ok_or_else(|| chyba("súbor je neúplný (useknutý)"))?;
                    }
                    p
                }
                None => return Err(chyba("prvok bez dĺžky")),
            };
            s.prvky.push(Prvok {
                id,
                zac: poz,
                telo,
                koniec,
            });
            poz = koniec;
        }
        Ok(s)
    }

    fn na(&mut self, poz: u64) -> Vysledok<()> {
        self.f.seek_relative(poz as i64 - self.poz as i64)?;
        self.poz = poz;
        Ok(())
    }

    /// (ID, začiatok obsahu, koniec – None = nepoznaná dĺžka).
    fn hlavicka(&mut self, poz: u64) -> Vysledok<(u32, u64, Option<u64>)> {
        let zle = || chyba("poškodený prvok MKV");
        let b = self.bajty(poz, 12.min(self.dlzka.saturating_sub(poz)))?;
        let (id, a, _) = citaj_vint(&b, true).ok_or_else(zle)?;
        let (n, c, neznama) = citaj_vint(&b[a..], false).ok_or_else(zle)?;
        if a > 4 {
            return Err(zle());
        }
        let telo = poz + (a + c) as u64;
        Ok((id as u32, telo, (!neznama).then(|| telo.saturating_add(n))))
    }

    fn bajty(&mut self, od: u64, n: u64) -> Vysledok<Vec<u8>> {
        if n > NAJVIAC {
            return Err(chyba("nezvyčajne veľká časť súboru"));
        }
        self.na(od)?;
        let mut v = vec![0u8; n as usize];
        self.f.read_exact(&mut v)?;
        self.poz += n;
        Ok(v)
    }

    fn telo(&mut self, p: &Prvok) -> Vysledok<Vec<u8>> {
        self.bajty(p.telo, p.koniec - p.telo)
    }

    /// Obsahy všetkých prvkov daného druhu za sebou (Tags môže byť v súbore viackrát).
    fn spolu(&mut self, id: u32) -> Vysledok<Vec<u8>> {
        let mut out = vec![];
        for p in self.prvky.clone().iter().filter(|p| p.id == id) {
            out.extend(self.telo(p)?);
        }
        Ok(out)
    }

    /// Jediný prvok daného druhu.
    fn jediny(&mut self, id: u32, meno: &str) -> Vysledok<Vec<u8>> {
        if self.prvky.iter().filter(|p| p.id == id).count() != 1 {
            return Err(chyba(format!("časť {meno} nie je v súbore práve raz")));
        }
        self.spolu(id)
    }
}

/// Pôvodná stopa (TrackEntry).
struct Stopa<'a> {
    cislo: u64,
    uid: u64,
    druh: Druh,
    zapis: &'a [u8],
    predvolena: bool,
    vynutena: bool,
}

const FLAG_DEFAULT: u32 = 0x88;
const FLAG_ORIGINAL: u32 = 0x55AE;
/// Príznaky stopy, ktoré pri výmene nová stopa zdedí (zapnutá, predvolená, vynútená, pre
/// nepočujúcich, pre nevidiacich, s opisom, originál, komentár).
const PRIZNAKY: [u32; 8] = [
    0xB9,
    FLAG_DEFAULT,
    0x55AA,
    0x55AB,
    0x55AC,
    0x55AD,
    FLAG_ORIGINAL,
    0x55AF,
];

fn stopy(tracks: &[u8]) -> Vysledok<Vec<Stopa<'_>>> {
    let mut out: Vec<Stopa> = vec![];
    for t in deti(tracks)? {
        if t.id != TRACK_ENTRY {
            if matches!(t.id, CRC | VOID) {
                continue;
            }
            return Err(chyba("neznámy údaj v zozname stôp"));
        }
        let p = deti(t.telo)?;
        let cislo = najdi(&p, 0xD7).map(|x| x.cislo()).unwrap_or(0);
        if cislo == 0 || out.iter().any(|s| s.cislo == cislo) {
            return Err(chyba("nesprávne čísla stôp"));
        }
        out.push(Stopa {
            cislo,
            uid: najdi(&p, 0x73C5).map(|x| x.cislo()).unwrap_or(0),
            druh: match najdi(&p, 0x83).map(|x| x.cislo()) {
                Some(1) => Druh::Video,
                Some(2) => Druh::Zvuk,
                _ => Druh::Titulky,
            },
            zapis: t.telo,
            predvolena: najdi(&p, FLAG_DEFAULT).is_none_or(|x| x.cislo() != 0),
            vynutena: najdi(&p, 0x55AA).is_some_and(|x| x.cislo() != 0),
        });
    }
    Ok(out)
}

/// Rozdelí Tags na jednotlivé značky; `true` = patrí len vynechaným stopám.
fn znacky<'a>(tags: &'a [u8], vynechane: &[u64]) -> Vysledok<Vec<(bool, Dieta<'a>)>> {
    let mut out = vec![];
    for t in deti(tags)?.into_iter().filter(|t| t.id == TAG) {
        let mut ciele = vec![];
        for c in deti(t.telo)?.into_iter().filter(|x| x.id == 0x63C0) {
            ciele.extend(
                deti(c.telo)?
                    .into_iter()
                    .filter(|x| x.id == 0x63C5)
                    .map(|x| x.cislo())
                    .filter(|&u| u != 0),
            );
        }
        let prec = !ciele.is_empty() && ciele.iter().all(|u| vynechane.contains(u));
        out.push((prec, t));
    }
    Ok(out)
}

pub(super) fn citaj(cesta: &Path) -> Vysledok<DoplnkySuboru> {
    let mut o = DoplnkySuboru::default();
    let mut s = match Subor::otvor(cesta) {
        Ok(s) => s,
        Err(Chyba::Format(e)) => {
            o.nejde(e);
            return Ok(o);
        }
        Err(e) => return Err(e),
    };
    if s.prvky
        .iter()
        .any(|p| !UROVEN1.contains(&p.id) && !matches!(p.id, VOID | CRC))
    {
        o.nejde("neznáme časti súboru");
    }
    if let Err(e) = citaj_do(&mut s, &mut o) {
        match e {
            Chyba::Format(e) => o.nejde(e),
            e => return Err(e),
        }
    }
    Ok(o)
}

fn citaj_do(s: &mut Subor, o: &mut DoplnkySuboru) -> Vysledok<()> {
    let info = s.jediny(INFO, "Info")?;
    let tracks = s.jediny(TRACKS, "Tracks")?;
    let d = &mut o.doplnky;
    d.titul = najdi(&deti(&info)?, 0x7BA9)
        .map(|x| x.text())
        .unwrap_or_default();
    let mut zbalene = false;
    for t in stopy(&tracks)? {
        let p = deti(t.zapis)?;
        // ContentEncodings: zbalené alebo šifrované bloky
        zbalene |= najdi(&p, 0x6D80).is_some();
        o.stopy.push(StopaObsahu {
            druh: t.druh,
            jazyk: najdi(&p, 0x22B59D)
                .or_else(|| najdi(&p, 0x22B59C))
                .map(|x| x.text())
                .filter(|j| !j.is_empty() && j != "und"),
            predvolena: t.predvolena,
            vynutena: t.vynutena,
            povodna: najdi(&p, 0x55AE).map(|x| x.cislo() != 0),
        });
    }
    // údaje o videu: značky bez cieľa na stopu, kapitolu alebo prílohu
    let tags = s.spolu(TAGS)?;
    let mut udaje: HashMap<String, String> = HashMap::new();
    for (_, t) in znacky(&tags, &[])? {
        let p = deti(t.telo)?;
        let mut cudzi = false;
        for c in p.iter().filter(|x| x.id == 0x63C0) {
            for x in deti(c.telo)? {
                cudzi |= matches!(x.id, 0x63C5 | 0x63C9 | 0x63C4 | 0x63C6) && x.cislo() != 0;
                cudzi |= x.id == 0x68CA && x.cislo() != 50;
            }
        }
        if cudzi {
            continue;
        }
        for st in p.iter().filter(|x| x.id == 0x67C8) {
            let q = deti(st.telo)?;
            let meno = najdi(&q, 0x45A3).map(|x| x.text()).unwrap_or_default();
            if meno == "ORIGINAL" {
                for v in q.iter().filter(|x| x.id == 0x67C8) {
                    let v = deti(v.telo)?;
                    if najdi(&v, 0x45A3).is_some_and(|x| x.text() == "TITLE") {
                        if let Some(h) = najdi(&v, 0x4487) {
                            udaje.insert("ORIGINAL/TITLE".into(), h.text());
                        }
                    }
                }
            } else if let Some(h) = najdi(&q, 0x4487) {
                udaje.entry(meno.to_uppercase()).or_insert(h.text());
            }
        }
    }
    let prvy = |mena: &[&str]| {
        mena.iter()
            .find_map(|m| udaje.get(*m))
            .filter(|h| !h.trim().is_empty())
            .cloned()
    };
    if d.titul.is_empty() {
        d.titul = prvy(&["TITLE"]).unwrap_or_default();
    }
    d.povodny_titul = prvy(&["ORIGINAL/TITLE"]);
    d.autor = prvy(&["ARTIST"]);
    d.datum = prvy(&["DATE_RELEASED", "DATE"]);
    d.zdroj = prvy(&["URL", "PURL", "COMMENT"]);
    d.popis = prvy(&["DESCRIPTION", "SYNOPSIS"]);
    // obrázok a cudzie prílohy
    let prilohy = s.spolu(ATTACHMENTS)?;
    let mut obrazkov = 0;
    let mut cudzie = vec![];
    for a in deti(&prilohy)?
        .into_iter()
        .filter(|a| a.id == ATTACHED_FILE)
    {
        let p = deti(a.telo)?;
        let mime = najdi(&p, 0x4660).map(|x| x.text()).unwrap_or_default();
        if mime.to_ascii_lowercase().starts_with("image/") {
            obrazkov += 1;
            d.obal = najdi(&p, 0x465C).and_then(|x| Obal::z_dat(x.telo.to_vec()));
        } else {
            cudzie.push(najdi(&p, 0x466E).map(|x| x.text()).unwrap_or_default());
        }
    }
    // kapitoly
    let kap = s.spolu(CHAPTERS)?;
    let vydania: Vec<Dieta> = deti(&kap)?
        .into_iter()
        .filter(|e| e.id == EDITION)
        .collect();
    let mut vnorene = false;
    if let Some(v) = vydania.first() {
        for a in deti(v.telo)?.into_iter().filter(|a| a.id == CHAPTER_ATOM) {
            let p = deti(a.telo)?;
            vnorene |= najdi(&p, CHAPTER_ATOM).is_some();
            let nazov = match najdi(&p, 0x80) {
                Some(z) => najdi(&deti(z.telo)?, 0x85).map(|x| x.text()),
                None => None,
            };
            d.kapitoly.push(Kapitola {
                od: najdi(&p, 0x91).map(|x| x.cislo()).unwrap_or(0) as i64,
                nazov: nazov.unwrap_or_default(),
            });
        }
    }
    let viac_vydani = vydania.len() > 1;
    if zbalene {
        o.nejde("šifrované alebo zbalené stopy");
    }
    if !cudzie.is_empty() {
        o.nejde(format!("prílohy ({})", cudzie.join(", ")));
    }
    if obrazkov > 1 {
        o.nejde("viac obrázkov");
    }
    if viac_vydani {
        o.nejde("viac zoznamov kapitol");
    }
    if vnorene {
        o.nejde("vnorené kapitoly");
    }
    Ok(())
}

/// Hlavička bloku: (číslo stopy, čas voči zhluku, kde v bloku čas je).
fn blok(d: &[u8]) -> Vysledok<(u64, i64, usize)> {
    let (cislo, n, _) = citaj_vint(d, false).ok_or_else(|| chyba("poškodený blok"))?;
    let c = d.get(n..n + 3).ok_or_else(|| chyba("poškodený blok"))?;
    Ok((cislo, i16::from_be_bytes([c[0], c[1]]) as i64, n))
}

/// Časť zhluku: bloky majú stopu a čas (od začiatku súboru), ostatné prvky nie.
struct Cast<'a> {
    stopa: Option<(u64, i64)>,
    cele: &'a [u8],
    kluc: bool,
}

/// Rozloží obsah zhluku: (čas zhluku, časti). Miesta v súbore (Position, PrevSize), kontrolný
/// súčet a výplň sa vynechajú – po prebalení by neplatili.
fn zhluk(telo: &[u8]) -> Vysledok<(i64, Vec<Cast<'_>>)> {
    let d = deti(telo)?;
    let cas = najdi(&d, TIMESTAMP)
        .ok_or_else(|| chyba("zhluk bez času"))?
        .cislo() as i64;
    let mut out = vec![];
    for x in d {
        let (stopa, kluc) = match x.id {
            TIMESTAMP | CRC | VOID | 0xA7 | 0xAB => continue,
            ENCRYPTED_BLOCK => return Err(chyba("súbor má šifrované bloky")),
            SIMPLEBLOCK => {
                let (s, rel, n) = blok(x.telo)?;
                (Some((s, cas + rel)), x.telo[n + 2] & 0x80 != 0)
            }
            BLOCK_GROUP => {
                let g = deti(x.telo)?;
                let b = najdi(&g, BLOCK).ok_or_else(|| chyba("skupina bez bloku"))?;
                let (s, rel, _) = blok(b.telo)?;
                (Some((s, cas + rel)), najdi(&g, 0xFB).is_none())
            }
            _ => (None, false),
        };
        out.push(Cast {
            stopa,
            cele: x.cele,
            kluc,
        });
    }
    Ok((cas, out))
}

/// Titulok na vloženie: čas (v mierke súboru), číslo stopy, trvanie a text.
struct Cue {
    cas: i64,
    stopa: u64,
    trvanie: u64,
    text: String,
}

/// ms → jednotky času súboru.
fn na_mierku(ms: i64, mierka: u64) -> i64 {
    ((ms.max(0) as i128 * 1_000_000 + mierka as i128 / 2) / mierka as i128) as i64
}

fn cue_blok(c: &Cue, rel: i16) -> Vec<u8> {
    let mut b = vint(c.stopa);
    b.extend(rel.to_be_bytes());
    b.push(0);
    b.extend(c.text.as_bytes());
    let mut g = prvok(BLOCK, &b);
    g.extend(uint(0x9B, c.trvanie));
    prvok(BLOCK_GROUP, &g)
}

struct Zapisovac<'a> {
    f: BufWriter<File>,
    poz: u64,
    segment: u64,
    vynechane: &'a [u64],
    cues: VecDeque<Cue>,
    /// pôvodná → nová pozícia zhluku (od začiatku Segmentu)
    zhluky: HashMap<u64, u64>,
    /// prvá stopa obrazu (inak prvá stopa) – pre Cues, keď ich súbor nemá
    hlavna: u64,
    kluce: Vec<(i64, u64)>,
}

impl Zapisovac<'_> {
    fn pis(&mut self, d: &[u8]) -> Vysledok<()> {
        self.f.write_all(d)?;
        self.poz += d.len() as u64;
        Ok(())
    }

    fn rel(&self) -> u64 {
        self.poz - self.segment
    }

    /// Ďalší titulok s časom pred `do_`.
    fn cue_pred(&mut self, do_: i64) -> Option<Cue> {
        if self.cues.front()?.cas < do_ {
            self.cues.pop_front()
        } else {
            None
        }
    }

    /// Zhluky len z titulkov s časom pred `do_` (kde pôvodný zhluk čas nepokryje).
    fn samostatne(&mut self, do_: i64) -> Vysledok<()> {
        while self.cues.front().is_some_and(|c| c.cas < do_) {
            let zac = self.cues[0].cas;
            let mut t = uint(TIMESTAMP, zac.max(0) as u64);
            while let Some(c) = self.cue_pred(do_.min(zac + i16::MAX as i64 + 1)) {
                t.extend(cue_blok(&c, (c.cas - zac) as i16));
            }
            self.pis(&prvok(CLUSTER, &t))?;
        }
        Ok(())
    }

    /// Zapíše pôvodný zhluk s titulkami, ktoré patria pred čas `dalsi` ďalšieho zhluku.
    fn zhluk(&mut self, stary: u64, telo: &[u8], dalsi: Option<i64>) -> Vysledok<()> {
        let (cas, casti) = zhluk(telo)?;
        let dalsi = dalsi.unwrap_or(i64::MAX);
        self.samostatne(dalsi.min(cas + i16::MIN as i64))?;
        let patri = dalsi.min(cas + i16::MAX as i64 + 1);
        let mut t = uint(TIMESTAMP, cas as u64);
        let mut kluc = None;
        for c in &casti {
            let Some((stopa, cb)) = c.stopa else {
                t.extend(c.cele);
                continue;
            };
            if self.vynechane.contains(&stopa) {
                continue;
            }
            while let Some(q) = self.cue_pred(patri.min(cb.saturating_add(1))) {
                t.extend(cue_blok(&q, (q.cas - cas) as i16));
            }
            if stopa == self.hlavna && c.kluc && kluc.is_none() {
                kluc = Some(cb);
            }
            t.extend(c.cele);
        }
        while let Some(q) = self.cue_pred(patri) {
            t.extend(cue_blok(&q, (q.cas - cas) as i16));
        }
        let tu = self.rel();
        self.zhluky.insert(stary, tu);
        if let Some(k) = kluc {
            self.kluce.push((k, tu));
        }
        self.pis(&prvok(CLUSTER, &t))?;
        self.samostatne(dalsi)
    }

    /// Cues s novými miestami zhlukov; keď ich súbor nemal, z kľúčových snímok.
    fn odkazy(&self, stare: &[u8]) -> Vysledok<Vec<u8>> {
        let mut out = vec![];
        for b in deti(stare)?.into_iter().filter(|b| b.id == 0xBB) {
            let p = deti(b.telo)?;
            let Some(cas) = najdi(&p, 0xB3) else { continue };
            let mut c = cas.cele.to_vec();
            for m in p.iter().filter(|x| x.id == 0xB7) {
                let q = deti(m.telo)?;
                let (Some(s), Some(z)) = (najdi(&q, 0xF7), najdi(&q, 0xF1)) else {
                    continue;
                };
                let Some(novy) = self.zhluky.get(&z.cislo()) else {
                    continue;
                };
                if self.vynechane.contains(&s.cislo()) {
                    continue;
                }
                let mut t = s.cele.to_vec();
                t.extend(uint(0xF1, *novy));
                if let Some(trvanie) = najdi(&q, 0xB2) {
                    t.extend(trvanie.cele);
                }
                c.extend(prvok(0xB7, &t));
            }
            if c.len() > cas.cele.len() {
                out.extend(prvok(0xBB, &c));
            }
        }
        if out.is_empty() {
            for (cas, z) in &self.kluce {
                let t = [uint(0xF7, self.hlavna), uint(0xF1, *z)].concat();
                let c = [uint(0xB3, (*cas).max(0) as u64), prvok(0xB7, &t)].concat();
                out.extend(prvok(0xBB, &c));
            }
        }
        Ok(out)
    }
}

fn mierka(info: &[u8]) -> Vysledok<u64> {
    Ok(najdi(&deti(info)?, 0x2AD7B1)
        .map(|x| x.cislo())
        .filter(|&m| m > 0)
        .unwrap_or(1_000_000))
}

/// Nová stopa titulkov ako TrackEntry.
fn nova_stopa(n: &NovaStopa, cislo: u64, uid_stopy: u64, predvolena: bool) -> Vysledok<Vec<u8>> {
    let s = StopaVystupu {
        info: InfoStopy {
            kodek: Kodek::Srt,
            konfig: vec![],
            sirka: 0,
            vyska: 0,
            frekvencia: 0,
            kanaly: 0,
            jazyk: None,
            nazov: None,
            znacka: None,
        },
        jazyk: Some(n.jazyk.clone()),
        nazov: Some(n.nazov.clone()),
        predvolena,
        povodna: n.povodna.filter(|&p| p),
        znacka: None,
    };
    stopa_prvok(cislo, uid_stopy, &s)
}

/// TrackEntry pôvodných titulkov s novým príznakom FlagDefault.
fn s_predvolenou(zapis: &[u8], predvolena: bool) -> Vysledok<Vec<u8>> {
    let mut t = vec![];
    let mut mam = false;
    for x in deti(zapis)? {
        if x.id == 0x88 {
            if !mam {
                t.extend(uint(0x88, predvolena as u64));
            }
            mam = true;
        } else {
            t.extend(x.cele);
        }
    }
    if !mam {
        t.extend(uint(0x88, predvolena as u64));
    }
    Ok(prvok(TRACK_ENTRY, &t))
}

/// Celý zápis novej stopy; `stara` = zápis nahradenej, ktorej príznaky zdedí.
fn zapis_novej(
    n: &NovaStopa,
    (cislo, uid_stopy): (u64, u64),
    predvolena: bool,
    stara: Option<&[u8]>,
) -> Vysledok<Vec<u8>> {
    let t = nova_stopa(n, cislo, uid_stopy, predvolena)?;
    let Some(stara) = stara else { return Ok(t) };
    let dedi = |id: u32| PRIZNAKY.contains(&id) && !(id == FLAG_ORIGINAL && n.povodna.is_some());
    let vnutro = deti(&t)?[0].telo;
    let mut out = vec![];
    for x in deti(vnutro)?.iter().filter(|x| !dedi(x.id)) {
        out.extend(x.cele);
    }
    for x in deti(stara)?.iter().filter(|x| dedi(x.id)) {
        out.extend(x.cele);
    }
    Ok(prvok(TRACK_ENTRY, &out))
}

/// Najväčšia odchýlka času titulku v súbore (jednotka času súboru, aspoň 1 ms).
pub(super) fn presnost(cesta: &Path) -> Vysledok<i64> {
    let info = Subor::otvor(cesta)?.jediny(INFO, "Info")?;
    Ok(mierka(&info)?.max(1_000_000) as i64)
}

fn vynechane(st: &[Stopa], zmeny: &Zmeny) -> (Vec<u64>, Vec<u64>) {
    let v = || zmeny.vymeny.iter().filter_map(|(i, _)| st.get(*i));
    (
        v().map(|s| s.cislo).collect(),
        v().map(|s| s.uid).filter(|&u| u != 0).collect(),
    )
}

pub(super) fn zapis(
    zdroj: &Path,
    ciel: &Path,
    zmeny: &Zmeny,
    zrus: &dyn Fn() -> bool,
) -> Vysledok<()> {
    let mut s = Subor::otvor(zdroj)?;
    let info = s.jediny(INFO, "Info")?;
    let mierka = mierka(&info)?;
    let tracks = s.jediny(TRACKS, "Tracks")?;
    let st = stopy(&tracks)?;
    let (vyn, vyn_uid) = vynechane(&st, zmeny);
    let stare_tags = s.spolu(TAGS)?;
    let mut tags: Vec<u8> = znacky(&stare_tags, &vyn_uid)?
        .into_iter()
        .filter(|(prec, _)| !prec)
        .flat_map(|(_, t)| t.cele.to_vec())
        .collect();
    // stopy
    let mut dalsie = st.iter().map(|s| s.cislo).max().unwrap_or(0);
    let mut nove_tracks = vec![];
    let mut cues = vec![];
    let mut titulok = 0;
    for x in vysledne_stopy(&st, |s| s.druh, zmeny) {
        let titulky = x.map_or(true, |s| s.druh == Druh::Titulky);
        let predvolena = titulky && zmeny.predvolene == Some(titulok);
        titulok += titulky as usize;
        match x {
            Ok(s) if titulky && zmeny.nastavuje(s.vynutena) => {
                nove_tracks.extend(s_predvolenou(s.zapis, predvolena)?)
            }
            Ok(s) => nove_tracks.extend(prvok(TRACK_ENTRY, s.zapis)),
            Err(n) => {
                dalsie += 1;
                let uid_stopy = uid(dalsie + 7);
                let stara = zmeny.dedi(n).and_then(|i| st.get(i)).map(|s| s.zapis);
                nove_tracks.extend(zapis_novej(n, (dalsie, uid_stopy), predvolena, stara)?);
                if let Some(z) = crate::media::znacka_na_zapis(n.znacka.as_deref()) {
                    tags.extend(znacka_stopy(uid_stopy, z));
                }
                cues.extend(n.titulky.iter().map(|t| {
                    let cas = na_mierku(t.od, mierka);
                    Cue {
                        cas,
                        stopa: dalsie,
                        trvanie: (na_mierku(t.do_, mierka) - cas).max(1) as u64,
                        text: t.text.clone(),
                    }
                }));
            }
        }
    }
    cues.sort_by_key(|c| c.cas);
    let hlavna = st
        .iter()
        .find(|s| s.druh == Druh::Video)
        .or(st.first())
        .map_or(1, |s| s.cislo);
    // hlavička
    let mut h = vec![];
    for (id, v) in [(0x4286, 1), (0x42F7, 1), (0x42F2, 4), (0x42F3, 8)] {
        h.extend(uint(id, v));
    }
    h.extend(text(0x4282, "matroska"));
    h.extend(uint(0x4287, 4));
    h.extend(uint(0x4285, 2));
    let mut z = Zapisovac {
        f: BufWriter::with_capacity(1 << 20, File::create(ciel)?),
        poz: 0,
        segment: 0,
        vynechane: &vyn,
        cues: cues.into(),
        zhluky: HashMap::new(),
        hlavna,
        kluce: vec![],
    };
    z.pis(&prvok(EBML, &h))?;
    z.pis(&id_bajty(SEGMENT))?;
    z.pis(&vint8(0))?;
    z.segment = z.poz;
    z.pis(&void(REZERVA_SEEKHEAD))?;
    let mut ciele = vec![];
    let kapitoly = s.spolu(CHAPTERS)?;
    let prilohy = s.spolu(ATTACHMENTS)?;
    for (id, telo) in [
        (INFO, info),
        (TRACKS, nove_tracks),
        (CHAPTERS, kapitoly),
        (TAGS, tags),
        (ATTACHMENTS, prilohy),
    ] {
        if !telo.is_empty() {
            ciele.push((id, z.rel()));
            z.pis(&prvok(id, &telo))?;
        }
    }
    // zhluky: jeden dopredu, aby sa vedelo, po ktorý čas doň titulky patria
    let mut predosly: Option<(u64, Vec<u8>)> = None;
    for p in s.prvky.clone().iter().filter(|p| p.id == CLUSTER) {
        if zrus() {
            return Err(Chyba::Pauza);
        }
        let telo = s.telo(p)?;
        if let Some((stary, t)) = predosly.take() {
            let cas = zhluk(&telo)?.0;
            z.zhluk(stary, &t, Some(cas))?;
        }
        predosly = Some((p.zac - s.segment, telo));
    }
    let (stary, t) = predosly.ok_or_else(|| chyba("súbor je prázdny"))?;
    z.zhluk(stary, &t, None)?;
    let odkazy = z.odkazy(&s.spolu(CUES)?)?;
    if !odkazy.is_empty() {
        ciele.push((CUES, z.rel()));
        z.pis(&prvok(CUES, &odkazy))?;
    }
    let koniec = z.poz;
    let mut sh = vec![];
    for (id, poz) in ciele {
        let t = [prvok(SEEKID, &id_bajty(id)), uint(SEEKPOS, poz)].concat();
        sh.extend(prvok(SEEK, &t));
    }
    let mut sh = prvok(SEEKHEAD, &sh);
    sh.extend(void(REZERVA_SEEKHEAD - sh.len()));
    z.f.seek(SeekFrom::Start(z.segment))?;
    z.f.write_all(&sh)?;
    z.f.seek(SeekFrom::Start(z.segment - 8))?;
    z.f.write_all(&vint8(koniec - z.segment))?;
    let f = z.f.into_inner().map_err(|e| Chyba::Io(e.into_error()))?;
    f.sync_all()?;
    Ok(())
}

/// Bloky súboru v poradí, ako sú zapísané.
struct Bloky {
    s: Subor,
    dalsi: usize,
    pripravene: VecDeque<Blok>,
}

#[derive(PartialEq)]
struct Blok {
    stopa: u64,
    cas: i64,
    /// celý prvok aj s hlavičkou bloku
    cele: Vec<u8>,
}

impl Bloky {
    fn dalsi(&mut self, preskoc: &[u64]) -> Vysledok<Option<Blok>> {
        loop {
            while let Some(b) = self.pripravene.pop_front() {
                if !preskoc.contains(&b.stopa) {
                    return Ok(Some(b));
                }
            }
            let Some(p) = self.s.prvky.get(self.dalsi).copied() else {
                return Ok(None);
            };
            self.dalsi += 1;
            if p.id != CLUSTER {
                continue;
            }
            let telo = self.s.telo(&p)?;
            for c in zhluk(&telo)?.1 {
                // prvky zhluku mimo blokov (stopa 0) sa porovnajú tiež
                let (stopa, cas) = c.stopa.unwrap_or((0, 0));
                self.pripravene.push_back(Blok {
                    stopa,
                    cas,
                    cele: c.cele.to_vec(),
                });
            }
        }
    }
}

/// Porovná nový súbor s pôvodným: hlavičky, stopy, značky, kapitoly, prílohy a každý blok
/// pôvodných stôp bajt po bajte; nové titulky podľa času a textu; odkazy Cues.
pub(super) fn porovnaj(
    zdroj: &Path,
    ciel: &Path,
    zmeny: &Zmeny,
    zrus: &dyn Fn() -> bool,
) -> Vysledok<()> {
    let mut a = Subor::otvor(zdroj)?;
    let mut b = Subor::otvor(ciel)?;
    for (id, meno) in [
        (INFO, "údaje súboru"),
        (CHAPTERS, "kapitoly"),
        (ATTACHMENTS, "obrázok"),
    ] {
        if a.spolu(id)? != b.spolu(id)? {
            return Err(nesedi(meno));
        }
    }
    let (ta, tb) = (a.spolu(TRACKS)?, b.spolu(TRACKS)?);
    let (sa, sb) = (stopy(&ta)?, stopy(&tb)?);
    let (vyn, vyn_uid) = vynechane(&sa, zmeny);
    let cakane = vysledne_stopy(&sa, |s| s.druh, zmeny);
    if cakane.len() != sb.len() {
        return Err(nesedi("počet stôp"));
    }
    let bez_predvolenej = |z: &[u8]| -> Vysledok<Vec<u8>> {
        Ok(deti(z)?
            .into_iter()
            .filter(|x| x.id != 0x88)
            .flat_map(|x| x.cele.to_vec())
            .collect())
    };
    let mut nove = vec![];
    let mut nove_znacky: Vec<Vec<u8>> = vec![];
    let mut dalsie = sa.iter().map(|s| s.cislo).max().unwrap_or(0);
    let mut titulok = 0;
    for (c, n) in cakane.iter().zip(&sb) {
        let predvolena = zmeny.predvolene == Some(titulok);
        titulok += usize::from(c.map_or(true, |s| s.druh == Druh::Titulky));
        match c {
            Ok(s) if s.druh == Druh::Titulky && zmeny.nastavuje(s.vynutena) => {
                if bez_predvolenej(s.zapis)? != bez_predvolenej(n.zapis)? {
                    return Err(nesedi("stopa titulkov"));
                }
            }
            Ok(s) if s.zapis != n.zapis => return Err(nesedi("stopa")),
            Ok(_) => {}
            Err(x) => {
                dalsie += 1;
                let stara = zmeny.dedi(x).and_then(|i| sa.get(i)).map(|s| s.zapis);
                let cakany = zapis_novej(x, (dalsie, n.uid), predvolena, stara)?;
                let cudzi_uid = n.uid == 0 || sb.iter().filter(|s| s.uid == n.uid).count() > 1;
                if cudzi_uid || deti(&cakany)?[0].telo != n.zapis {
                    return Err(nesedi("nová stopa"));
                }
                if let Some(z) = crate::media::znacka_na_zapis(x.znacka.as_deref()) {
                    nove_znacky.push(znacka_stopy(n.uid, z));
                }
                nove.push((n.cislo, *x));
            }
        }
    }
    let (za, zb) = (a.spolu(TAGS)?, b.spolu(TAGS)?);
    let mut ostatne = znacky(&zb, &[])?.into_iter();
    for (_, t) in znacky(&za, &vyn_uid)?.iter().filter(|(prec, _)| !prec) {
        if ostatne.next().map(|x| x.1.cele) != Some(t.cele) {
            return Err(nesedi("značky"));
        }
    }
    if !ostatne.map(|x| x.1.cele).eq(nove_znacky.iter()) {
        return Err(nesedi("značky nových stôp"));
    }
    // odkazy na pretáčanie musia ukazovať na zhluky
    let zhluky: Vec<u64> = b
        .prvky
        .iter()
        .filter(|p| p.id == CLUSTER)
        .map(|p| p.zac - b.segment)
        .collect();
    let cues = b.spolu(CUES)?;
    for p in deti(&cues)? {
        for m in deti(p.telo)?.into_iter().filter(|x| x.id == 0xB7) {
            let z = najdi(&deti(m.telo)?, 0xF1).map(|x| x.cislo());
            if !z.is_some_and(|z| zhluky.binary_search(&z).is_ok()) {
                return Err(nesedi("miesta na pretáčanie"));
            }
        }
    }
    let mierka = mierka(&b.spolu(INFO)?)?;
    let cisla: Vec<u64> = nove.iter().map(|(c, _)| *c).collect();
    let nove_b = |s| Bloky {
        s,
        dalsi: 0,
        pripravene: VecDeque::new(),
    };
    let (mut ba, mut bb) = (nove_b(a), nove_b(b));
    let mut titulky: HashMap<u64, Vec<(i64, Vec<u8>)>> = HashMap::new();
    let mut n = 0u64;
    loop {
        n += 1;
        if n.is_multiple_of(512) && zrus() {
            return Err(Chyba::Pauza);
        }
        let x = ba.dalsi(&vyn)?;
        let mut y = bb.dalsi(&[])?;
        while let Some(t) = y.take_if(|t| cisla.contains(&t.stopa)) {
            titulky.entry(t.stopa).or_default().push((t.cas, t.cele));
            y = bb.dalsi(&[])?;
        }
        if x != y {
            return Err(nesedi("vzorky stôp"));
        }
        if x.is_none() {
            break;
        }
    }
    for (cislo, x) in nove {
        let su = titulky.remove(&cislo).unwrap_or_default();
        let mut maju: Vec<(i64, i64, &str)> = x
            .titulky
            .iter()
            .map(|t| {
                let od = na_mierku(t.od, mierka);
                (od, (na_mierku(t.do_, mierka) - od).max(1), t.text.as_str())
            })
            .collect();
        maju.sort_by_key(|t| t.0);
        let mut mame = vec![];
        for (cas, cele) in &su {
            let g = deti(deti(cele)?[0].telo)?;
            let (Some(b), Some(d)) = (najdi(&g, BLOCK), najdi(&g, 0x9B)) else {
                return Err(nesedi("nové titulky"));
            };
            let (_, _, k) = blok(b.telo)?;
            let t = std::str::from_utf8(&b.telo[k + 3..]).map_err(|_| nesedi("nové titulky"))?;
            mame.push((*cas, d.cislo() as i64, t));
        }
        if mame != maju {
            return Err(nesedi("nové titulky"));
        }
    }
    Ok(())
}
