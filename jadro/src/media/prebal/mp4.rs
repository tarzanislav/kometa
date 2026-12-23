//! Prebalenie MP4: zmení sa len hlavička `moov` – pribudnú stopy nových titulkov, posunú sa
//! odkazy na miesta vzoriek a prepočíta sa zapnutie titulkov. Všetko ostatné vrátane celého
//! `mdat` sa prevezme bajt po bajte. Texty nových titulkov idú do vlastného malého `mdat` hneď
//! za hlavičkou.

use super::{chyba, nesedi, vysledne_stopy, DoplnkySuboru, NovaStopa, StopaObsahu, Zmeny};
use crate::chyba::{Chyba, Vysledok};
use crate::media::bity::{be16, be32, be64};
use crate::media::mkv::StopaVystupu;
use crate::media::mp4::{
    deti, id_stopy, najdi, odkazy_chap, text_vzorky, vnorene, CitacMp4, ZaznamVzorky,
};
use crate::media::mp4zapis::{
    bx, opis, plny, tabulky, trak, tx3g_vzorka, VzorkaMeta, TX3G_PRAZDNA,
};
use crate::media::{na_ns, Citac, Druh, InfoStopy, Kapitola, Kodek, Obal};
use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

/// Najväčšia hlavička `moov`, ktorá sa drží v pamäti.
const NAJVIAC_MOOV: u64 = 512 << 20;

/// Box na najvyššej úrovni (pozície v súbore).
#[derive(Clone, Copy, Debug)]
struct Box0 {
    typ: [u8; 4],
    zac: u64,
    telo: u64,
    koniec: u64,
}

fn meno(typ: &[u8; 4]) -> String {
    typ.iter().map(|&b| b as char).collect()
}

/// Boxy najvyššej úrovne; box za koncom súboru = súbor je useknutý.
fn boxy(f: &mut File) -> Vysledok<Vec<Box0>> {
    let dlzka = f.metadata()?.len();
    let mut out = vec![];
    let mut poz = 0u64;
    while poz < dlzka {
        let mut h = [0u8; 16];
        f.seek(SeekFrom::Start(poz))?;
        let n = 16.min(dlzka - poz) as usize;
        f.read_exact(&mut h[..n])?;
        let mut velkost = be32(&h) as u64;
        let mut hl = 8;
        if velkost == 1 {
            velkost = be64(&h[8..]);
            hl = 16;
        } else if velkost == 0 {
            velkost = dlzka - poz;
        }
        if n < hl as usize || velkost < hl || velkost > dlzka - poz {
            return Err(chyba("súbor je neúplný (useknutý)"));
        }
        out.push(Box0 {
            typ: [h[4], h[5], h[6], h[7]],
            zac: poz,
            telo: poz + hl,
            koniec: poz + velkost,
        });
        poz += velkost;
    }
    Ok(out)
}

fn nacitaj(f: &mut File, od: u64, do_: u64) -> Vysledok<Vec<u8>> {
    if do_ - od > NAJVIAC_MOOV {
        return Err(chyba("nezvyčajne veľká hlavička MP4"));
    }
    let mut v = vec![0u8; (do_ - od) as usize];
    f.seek(SeekFrom::Start(od))?;
    f.read_exact(&mut v)?;
    Ok(v)
}

/// Jediná hlavička `moov` (jej obsah).
fn moov(f: &mut File, b: &[Box0]) -> Vysledok<Vec<u8>> {
    let mut m = b.iter().filter(|b| &b.typ == b"moov");
    let (Some(x), None) = (m.next(), m.next()) else {
        return Err(chyba("MP4 nemá práve jednu hlavičku moov"));
    };
    let v = nacitaj(f, x.telo, x.koniec)?;
    if deti(&v, 0, v.len()).last().map_or(0, |b| b.koniec) as usize + 8 <= v.len() {
        return Err(chyba("poškodená hlavička MP4"));
    }
    Ok(v)
}

fn cast(d: &[u8], b: &crate::media::mp4::BoxInfo) -> (usize, usize) {
    debug_assert!(b.koniec as usize <= d.len());
    (b.obsah as usize, b.koniec as usize)
}

/// (typ boxu, obsah) → nový celý box, alebo None = bez zmeny.
type Prepisovac<'a> = &'a mut dyn FnMut(&[u8; 4], &[u8]) -> Vysledok<Option<Vec<u8>>>;

/// Prepíše deti boxu: `f` vráti nový celý box (prázdny = vynechať) alebo None (bez zmeny).
fn prepis(d: &[u8], f: Prepisovac) -> Vysledok<Vec<u8>> {
    let mut out = Vec::with_capacity(d.len() + 64);
    let mut poz = 0;
    for b in deti(d, 0, d.len()) {
        let (telo, koniec) = cast(d, &b);
        match f(&b.typ, &d[telo..koniec])? {
            Some(n) => out.extend(n),
            None => out.extend(&d[poz..koniec]),
        }
        poz = koniec;
    }
    out.extend(&d[poz..]);
    Ok(out)
}

/// Prepíše jeden box na ceste (napr. mdia/minf/stbl).
fn prepis_na(d: &[u8], cesta: &[&[u8; 4]], f: Prepisovac) -> Vysledok<Vec<u8>> {
    let Some((prvy, zvysok)) = cesta.split_first() else {
        return prepis(d, f);
    };
    prepis(d, &mut |typ, telo| {
        if typ == *prvy {
            Ok(Some(bx(typ, &prepis_na(telo, zvysok, f)?)))
        } else {
            Ok(None)
        }
    })
}

/// Stopy `trak` hlavičky: (obsah, ID, je to kapitolová stopa).
fn traky(moov: &[u8]) -> Vec<(&[u8], u32, bool)> {
    let t: Vec<&[u8]> = deti(moov, 0, moov.len())
        .iter()
        .filter(|b| &b.typ == b"trak")
        .map(|b| &moov[b.obsah as usize..b.koniec as usize])
        .collect();
    let kap: Vec<u32> = t.iter().flat_map(|t| odkazy_chap(t)).collect();
    t.into_iter()
        .map(|t| {
            let id = id_stopy(najdi(t, 0, t.len(), b"tkhd").unwrap_or(&[]));
            (t, id, kap.contains(&id))
        })
        .collect()
}

fn vzorky(trak: &[u8]) -> Vysledok<Vec<ZaznamVzorky>> {
    let stbl = vnorene(trak, &[b"mdia", b"minf", b"stbl"])
        .ok_or_else(|| chyba("stopa MP4 bez zoznamu vzoriek"))?;
    Ok(CitacMp4::tabulky(stbl)?.0)
}

fn mierka_stopy(trak: &[u8]) -> u32 {
    match vnorene(trak, &[b"mdia", b"mdhd"]) {
        Some(m) if m.first() == Some(&1) && m.len() >= 24 => be32(&m[20..]),
        Some(m) if m.len() >= 16 => be32(&m[12..]),
        _ => 1000,
    }
}

pub(super) fn citaj(cesta: &Path) -> Vysledok<DoplnkySuboru> {
    let mut o = DoplnkySuboru::default();
    let mut f = File::open(cesta)?;
    match boxy(&mut f).and_then(|b| moov(&mut f, &b).map(|m| (b, m))) {
        Ok((b, m)) => {
            let druhy: Vec<Druh> = CitacMp4::otvor(cesta)?
                .stopy()
                .iter()
                .map(InfoStopy::druh)
                .collect();
            citaj_do(&mut f, &b, &m, &druhy, &mut o)?
        }
        Err(Chyba::Format(e)) => o.nejde(e),
        Err(e) => return Err(e),
    }
    Ok(o)
}

fn citaj_do(
    f: &mut File,
    b: &[Box0],
    m: &[u8],
    druhy: &[Druh],
    o: &mut DoplnkySuboru,
) -> Vysledok<()> {
    if b.iter().position(|b| &b.typ == b"ftyp").unwrap_or(0) != 0 {
        o.nejde("nezvyčajné poradie častí súboru (ftyp nie je prvý)");
    }
    if b.iter()
        .any(|b| matches!(&b.typ, b"moof" | b"sidx" | b"mfra" | b"styp" | b"ssix"))
        || najdi(m, 0, m.len(), b"mvex").is_some()
    {
        o.nejde("obsah rozdelený na časti (fragmentované MP4)");
    }
    for x in b {
        let znamy = matches!(
            &x.typ,
            b"ftyp"
                | b"moov"
                | b"mdat"
                | b"free"
                | b"skip"
                | b"wide"
                | b"uuid"
                | b"pdin"
                | b"udta"
                | b"meta"
        );
        if !znamy && !o.nepreniesie.iter().any(|n| n.starts_with("obsah")) {
            o.nejde(format!("neznáme časti súboru ({})", meno(&x.typ)));
        }
        // meta s odkazmi na miesta v súbore (iloc) by po posune neplatila
        if &x.typ == b"meta" && x.koniec - x.telo < NAJVIAC_MOOV {
            let t = nacitaj(f, x.telo, x.koniec)?;
            if t.windows(4).any(|w| w == b"iloc") {
                o.nejde("neznáme časti súboru (iloc)");
            }
        }
    }
    let mut stopy = traky(m);
    let mut druhy = druhy.iter();
    for (t, _, kapitolova) in &stopy {
        let stbl = vnorene(t, &[b"mdia", b"minf", b"stbl"]).unwrap_or(&[]);
        if najdi(stbl, 0, stbl.len(), b"saio").is_some()
            || najdi(t, 0, t.len(), b"meta").is_some_and(|x| x.windows(4).any(|w| w == b"iloc"))
        {
            o.nejde("neznáme údaje stôp");
        }
        if let Some(dref) = vnorene(t, &[b"mdia", b"minf", b"dinf", b"dref"]) {
            let von = deti(dref, 8, dref.len())
                .iter()
                .any(|b| dref.get(b.obsah as usize + 3).is_some_and(|p| p & 1 == 0));
            if von {
                o.nejde("údaje v iných súboroch");
            }
        }
        if *kapitolova {
            continue;
        }
        let Some(druh) = druhy.next() else { continue };
        let mut povodna = None;
        if let Some(udta) = najdi(t, 0, t.len(), b"udta") {
            for k in deti(udta, 0, udta.len())
                .iter()
                .filter(|b| &b.typ == b"kind")
            {
                let k = &udta[k.obsah as usize..k.koniec as usize];
                let mut c = k.get(4..).unwrap_or(&[]).split(|&b| b == 0);
                c.next();
                match c.next() {
                    Some(b"main") => povodna = Some(true),
                    Some(b"dub") => povodna = Some(false),
                    _ => {}
                }
            }
        }
        let elng = vnorene(t, &[b"mdia", b"elng"])
            .and_then(|e| e.get(4..))
            .map(|e| {
                String::from_utf8_lossy(e)
                    .trim_end_matches('\0')
                    .to_string()
            })
            .filter(|e| !e.is_empty());
        o.stopy.push(StopaObsahu {
            druh: *druh,
            jazyk: elng.or_else(|| jazyk(t)),
            predvolena: najdi(t, 0, t.len(), b"tkhd").is_some_and(|h| be32(h) & 1 == 1),
            vynutena: vynutena(t),
            povodna,
        });
    }
    // údaje, obrázok a kapitoly
    let d = &mut o.doplnky;
    let udta = najdi(m, 0, m.len(), b"udta").unwrap_or(&[]);
    let mut obrazkov = 0;
    if let Some(meta) = najdi(udta, 0, udta.len(), b"meta") {
        // ISO meta je „plný“ box (verzia a príznaky), starší QuickTime nie
        let od = if meta.get(4..8) == Some(b"hdlr") {
            0
        } else {
            4.min(meta.len())
        };
        let ilst = najdi(meta, od, meta.len(), b"ilst").unwrap_or(&[]);
        for p in deti(ilst, 0, ilst.len()) {
            let t = &ilst[p.obsah as usize..p.koniec as usize];
            let data: Vec<&[u8]> = deti(t, 0, t.len())
                .iter()
                .filter(|b| &b.typ == b"data" && b.koniec - b.obsah >= 8)
                .map(|b| &t[b.obsah as usize + 8..b.koniec as usize])
                .collect();
            let Some(prvy) = data.first() else { continue };
            let text = || {
                Some(String::from_utf8_lossy(prvy).into_owned()).filter(|t| !t.trim().is_empty())
            };
            match &p.typ {
                b"covr" => {
                    obrazkov += data.len();
                    d.obal = Obal::z_dat(prvy.to_vec());
                }
                b"\xA9nam" => d.titul = text().unwrap_or_default(),
                b"\xA9ART" => d.autor = text(),
                b"\xA9day" => d.datum = text(),
                b"\xA9cmt" => d.zdroj = text(),
                b"desc" => d.popis = d.popis.take().or_else(text),
                b"ldes" => d.popis = text(),
                b"----"
                    if najdi(t, 0, t.len(), b"name")
                        .is_some_and(|n| n.get(4..) == Some(b"ORIGINAL TITLE")) =>
                {
                    d.povodny_titul = text()
                }
                _ => {}
            }
        }
    }
    // kapitolová stopa má všetky kapitoly, zoznam chpl najviac 255
    stopy.retain(|s| s.2);
    for (t, ..) in &stopy {
        let mut k = vec![];
        for (ofset, velkost, cas, ..) in vzorky(t)? {
            // kapitoly ako obrázky (Apple) nemajú text
            if velkost > 4096 {
                k.clear();
                break;
            }
            let nazov = text_vzorky(&nacitaj(f, ofset, ofset + velkost as u64)?);
            k.push(Kapitola {
                od: na_ns(cas, mierka_stopy(t)),
                nazov: nazov.unwrap_or_default(),
            });
        }
        if !k.is_empty() {
            d.kapitoly = k;
            break;
        }
    }
    if d.kapitoly.is_empty() {
        if let Some(c) = najdi(udta, 0, udta.len(), b"chpl") {
            let mut i = if c.first() == Some(&1) { 8 } else { 4 };
            let n = c.get(i).copied().unwrap_or(0);
            i += 1;
            for _ in 0..n {
                let (Some(cas), Some(&dl)) = (c.get(i..i + 8), c.get(i + 8)) else {
                    break;
                };
                i += 9;
                d.kapitoly.push(Kapitola {
                    od: be64(cas) as i64 * 100,
                    nazov: String::from_utf8_lossy(c.get(i..i + dl as usize).unwrap_or(&[]))
                        .into_owned(),
                });
                i += dl as usize;
            }
        }
    }
    if obrazkov > 1 {
        o.nejde("viac obrázkov");
    }
    Ok(())
}

/// Kde sú v `stsd` príznaky zobrazenia titulkov tx3g.
const TX3G_PRIZNAKY: usize = 24;
/// Titulky tx3g: niektoré (0x4…) alebo všetky (0x8…) vzorky sú vynútené.
const TX3G_VYNUTENE: u32 = 0xC000_0000;

/// Príznaky zobrazenia stopy tx3g (0, keď ich stopa nemá).
fn priznaky_tx3g(trak: &[u8]) -> u32 {
    vnorene(trak, &[b"mdia", b"minf", b"stbl", b"stsd"])
        .filter(|s| s.get(12..16) == Some(b"tx3g"))
        .and_then(|s| s.get(TX3G_PRIZNAKY..TX3G_PRIZNAKY + 4))
        .map_or(0, be32)
}

/// Roly stopy (boxy `kind` v `udta`), celé.
fn roly(trak: &[u8]) -> Vec<&[u8]> {
    let udta = najdi(trak, 0, trak.len(), b"udta").unwrap_or(&[]);
    deti(udta, 0, udta.len())
        .iter()
        .filter(|b| &b.typ == b"kind")
        .map(|b| &udta[b.obsah as usize - 8..b.koniec as usize])
        .collect()
}

/// Vynútené titulky (forced): podľa roly alebo príznakov tx3g.
fn vynutena(trak: &[u8]) -> bool {
    priznaky_tx3g(trak) & TX3G_VYNUTENE != 0
        || roly(trak)
            .iter()
            .any(|k| k.windows(6).any(|w| w == b"forced"))
}

/// Nová stopa (`trak` s hlavičkou) s príznakmi, ktoré mala nahradená: zapnutie, roly, vynútené.
fn zdedit(nova: &[u8], stara: &[u8]) -> Vysledok<Vec<u8>> {
    let zapnutie = najdi(stara, 0, stara.len(), b"tkhd")
        .and_then(|h| h.get(3))
        .copied();
    let vynutene = priznaky_tx3g(stara) & TX3G_VYNUTENE;
    let roly = roly(stara).concat();
    let mut ma_udta = false;
    let t = prepis(&nova[8..], &mut |typ, telo| {
        Ok(match (typ, zapnutie) {
            (b"tkhd", Some(z)) => {
                let mut h = telo.to_vec();
                h[3] = z;
                Some(bx(b"tkhd", &h))
            }
            (b"udta", _) => {
                ma_udta = true;
                Some(bx(b"udta", &[telo, &roly[..]].concat()))
            }
            _ => None,
        })
    })?;
    let mut t = prepis_na(&t, &[b"mdia", b"minf", b"stbl"], &mut |typ, telo| {
        Ok(
            (typ == b"stsd" && telo.len() >= TX3G_PRIZNAKY + 4).then(|| {
                let mut s = telo.to_vec();
                let p = be32(&s[TX3G_PRIZNAKY..]) | vynutene;
                s[TX3G_PRIZNAKY..TX3G_PRIZNAKY + 4].copy_from_slice(&p.to_be_bytes());
                bx(b"stsd", &s)
            }),
        )
    })?;
    if !ma_udta && !roly.is_empty() {
        t.extend(bx(b"udta", &roly));
    }
    Ok(bx(b"trak", &t))
}

fn jazyk(trak: &[u8]) -> Option<String> {
    let m = vnorene(trak, &[b"mdia", b"mdhd"])?;
    let z = m.get(if m.first() == Some(&1) { 32 } else { 20 }..)?;
    (z.len() >= 2)
        .then(|| crate::media::mp4::jazyk_mdhd(be16(z)))
        .flatten()
}

/// Titulky ako vzorky tx3g: text platí po ďalšiu vzorku, preto medzery vyplnia prázdne vzorky
/// a prekryvy sa orežú.
fn vzorky_titulkov(n: &NovaStopa) -> Vec<(VzorkaMeta, Vec<u8>)> {
    let mut t: Vec<_> = n.titulky.iter().collect();
    t.sort_by_key(|t| t.od);
    let mut out = vec![];
    let mut koniec = 0i64;
    let mut pridaj = |od: i64, do_: i64, data: Vec<u8>| {
        out.push((
            VzorkaMeta {
                stopa: 0,
                velkost: data.len() as u32,
                dts: od * 1_000_000,
                pts: od * 1_000_000,
                trvanie: (do_ - od) * 1_000_000,
                kluc: true,
            },
            data,
        ));
    };
    for x in t {
        let od = x.od.max(koniec);
        if x.do_ <= od || x.text.trim().is_empty() {
            continue;
        }
        if od > koniec {
            pridaj(koniec, od, TX3G_PRAZDNA.to_vec());
        }
        pridaj(od, x.do_, tx3g_vzorka(&x.text));
        koniec = x.do_;
    }
    out
}

/// Nová stopa titulkov pripravená na zápis.
struct Nova<'a> {
    n: &'a NovaStopa,
    id: u32,
    predvolena: bool,
    vzorky: Vec<(VzorkaMeta, Vec<u8>)>,
    /// začiatok textov v novom `mdat`
    posun: u64,
    /// nahradená stopa, ktorej príznaky zdedí
    stara: Option<&'a [u8]>,
}

impl Nova<'_> {
    fn trak(
        &self,
        ramec: (u32, u32),
        zaklad: u64,
        co64: bool,
        mierka_filmu: u32,
    ) -> Vysledok<Vec<u8>> {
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
            jazyk: Some(self.n.jazyk.clone()),
            nazov: Some(self.n.nazov.clone()),
            predvolena: self.predvolena,
            povodna: self.n.povodna.filter(|&p| p),
            znacka: self.n.znacka.clone(),
        };
        let meta: Vec<VzorkaMeta> = self.vzorky.iter().map(|v| v.0).collect();
        let t = tabulky(&meta, 0, 1000, &[(meta.len(), zaklad + self.posun)]);
        let o = opis(&s, self.id, ramec, None)?;
        let t = trak(self.id, &o, &t, co64, mierka_filmu);
        match self.stara {
            Some(stara) => zdedit(&t, stara),
            None => Ok(t),
        }
    }
}

/// Miesta vzoriek stopy (stco alebo co64).
fn ofsety(trak: &[u8]) -> Vysledok<Vec<u64>> {
    let stbl = vnorene(trak, &[b"mdia", b"minf", b"stbl"]).unwrap_or(&[]);
    let zle = || chyba("poškodená tabuľka miest MP4");
    let (t, sirka) = if let Some(t) = najdi(stbl, 0, stbl.len(), b"stco") {
        (t, 4)
    } else if let Some(t) = najdi(stbl, 0, stbl.len(), b"co64") {
        (t, 8)
    } else {
        return Err(zle());
    };
    let n = be32(t.get(4..8).ok_or_else(zle)?) as usize;
    let telo = t.get(8..8 + n * sirka).ok_or_else(zle)?;
    Ok(telo
        .chunks_exact(sirka)
        .map(|c| if sirka == 4 { be32(c) as u64 } else { be64(c) })
        .collect())
}

/// Odkazy na iné stopy (celý box `tref`) bez vynechaných stôp.
fn tref_bez(telo: &[u8], vynechane: &[u32]) -> Vysledok<Vec<u8>> {
    let telo = prepis(telo, &mut |typ, ids| {
        let nech: Vec<u8> = ids
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|i| !vynechane.contains(&be32(&i[..])))
            .flatten()
            .copied()
            .collect();
        Ok(if nech.len() == ids.len() {
            None
        } else if nech.is_empty() {
            Some(vec![])
        } else {
            Some(bx(typ, &nech))
        })
    })?;
    Ok(if telo.is_empty() {
        vec![]
    } else {
        bx(b"tref", &telo)
    })
}

/// Pôvodná stopa s novými miestami vzoriek, zapnutím (titulky) a bez odkazov na vynechané stopy.
fn uprav_trak(
    t: &[u8],
    vynechane: &[u32],
    zapnuta: Option<bool>,
    co64: bool,
    posun: &dyn Fn(u64) -> Vysledok<u64>,
) -> Vysledok<Vec<u8>> {
    let mut miesta = vec![];
    for o in ofsety(t)? {
        miesta.push(posun(o)?);
    }
    let t = prepis(t, &mut |typ, telo| {
        Ok(match typ {
            b"tkhd" if telo.len() > 3 => zapnuta.map(|z| {
                let mut h = telo.to_vec();
                h[3] = h[3] & !1 | z as u8;
                bx(b"tkhd", &h)
            }),
            b"tref" => Some(tref_bez(telo, vynechane)?),
            _ => None,
        })
    })?;
    prepis_na(&t, &[b"mdia", b"minf", b"stbl"], &mut |typ, telo| {
        if typ != b"stco" && typ != b"co64" {
            return Ok(None);
        }
        let siroke = co64 || typ == b"co64";
        let mut x = telo[4..8].to_vec();
        for &o in &miesta {
            if siroke {
                x.extend(o.to_be_bytes());
            } else {
                let o = u32::try_from(o).map_err(|_| chyba("miesto vzorky nad 4 GB"))?;
                x.extend(o.to_be_bytes());
            }
        }
        Ok(Some(plny(if siroke { b"co64" } else { b"stco" }, 0, 0, &x)))
    })
}

/// mvhd: (mierka filmu, kde je trvanie, jeho šírka).
fn mvhd(m: &[u8]) -> Vysledok<(u32, usize, usize)> {
    let h = najdi(m, 0, m.len(), b"mvhd").unwrap_or(&[]);
    match h.first() {
        Some(0) if h.len() == 100 => Ok((be32(&h[12..]).max(1), 16, 4)),
        Some(1) if h.len() == 112 => Ok((be32(&h[20..]).max(1), 24, 8)),
        _ => Err(chyba("nezvyčajná hlavička MP4 (mvhd)")),
    }
}

/// Hlavička filmu (celý box): trvá aspoň `film` a ďalšia voľná stopa je za `posledna`.
/// Nepoznané trvanie (samé jednotky) ostane.
fn novy_mvhd(m: &[u8], film: u64, posledna: u32) -> Vysledok<Vec<u8>> {
    let (_, t, sirka) = mvhd(m)?;
    let mut h = najdi(m, 0, m.len(), b"mvhd").unwrap_or(&[]).to_vec();
    if sirka == 4 {
        let nove = be32(&h[t..]).max(film.min(u32::MAX as u64 - 1) as u32);
        h[t..t + 4].copy_from_slice(&nove.to_be_bytes());
    } else {
        let nove = be64(&h[t..]).max(film);
        h[t..t + 8].copy_from_slice(&nove.to_be_bytes());
    }
    let n = h.len() - 4;
    let id = be32(&h[n..]).max(posledna + 1);
    h[n..].copy_from_slice(&id.to_be_bytes());
    Ok(bx(b"mvhd", &h))
}

/// Kde titulky končia, v jednotkách filmu.
fn trvanie_titulkov(vzorky: &[(VzorkaMeta, Vec<u8>)], mierka_filmu: u32) -> u64 {
    let ms = vzorky.last().map_or(0, |v| v.0.dts + v.0.trvanie) / 1_000_000;
    ms as u64 * mierka_filmu as u64 / 1000
}

pub(super) fn zapis(
    zdroj: &Path,
    ciel: &Path,
    zmeny: &Zmeny,
    zrus: &dyn Fn() -> bool,
) -> Vysledok<()> {
    let info: Vec<InfoStopy> = CitacMp4::otvor(zdroj)?.stopy().to_vec();
    let ramec = info
        .iter()
        .find(|s| s.druh() == Druh::Video)
        .map_or((0, 0), |s| (s.sirka, s.vyska));
    let mut f = File::open(zdroj)?;
    let b = boxy(&mut f)?;
    let m = moov(&mut f, &b)?;
    let st = traky(&m);
    let (mierka_filmu, ..) = mvhd(&m)?;
    // stopy čítača (bez kapitolových) a výsledné poradie
    let vlastne: Vec<(usize, Druh)> = st
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.2)
        .map(|(i, _)| i)
        .zip(info.iter().map(InfoStopy::druh))
        .collect();
    let mut dalsie = st.iter().map(|s| s.1).max().unwrap_or(0);
    let mut nove: Vec<Nova> = vec![];
    // trak pôvodnej hlavičky → čo na jeho mieste bude: (pôvodný?, zapnutie), nové za ním
    let mut plan: Vec<(Option<Option<bool>>, Vec<usize>)> =
        st.iter().map(|_| (Some(None), vec![])).collect();
    let mut titulok = 0;
    let mut posledny = 0;
    let mut data_dlzka = 0u64;
    let mut vymena = zmeny.vymeny.iter().map(|v| v.0).collect::<Vec<_>>();
    vymena.sort_unstable();
    let mut vymena = vymena.into_iter();
    for x in vysledne_stopy(&vlastne, |s| s.1, zmeny) {
        let titulky = x.map_or(true, |s| s.1 == Druh::Titulky);
        let predvolena = titulky && zmeny.predvolene == Some(titulok);
        titulok += titulky as usize;
        match x {
            Ok(&(i, _)) => {
                let nastavit = titulky && zmeny.nastavuje(vynutena(st[i].0));
                plan[i].0 = Some(nastavit.then_some(predvolena));
                posledny = i;
            }
            Err(n) => {
                if zmeny.vymeny.iter().any(|(_, v)| std::ptr::eq(v, n)) {
                    let i = vymena.next().and_then(|i| vlastne.get(i));
                    posledny = i.ok_or_else(|| chyba("nesprávna stopa"))?.0;
                    plan[posledny].0 = None;
                }
                dalsie += 1;
                let vzorky = vzorky_titulkov(n);
                if vzorky.is_empty() {
                    return Err(chyba("nové titulky sú prázdne"));
                }
                let dlzka: u64 = vzorky.iter().map(|v| v.1.len() as u64).sum();
                plan[posledny].1.push(nove.len());
                nove.push(Nova {
                    n,
                    id: dalsie,
                    predvolena,
                    vzorky,
                    posun: data_dlzka,
                    stara: zmeny
                        .dedi(n)
                        .and_then(|i| vlastne.get(i))
                        .map(|v| st[v.0].0),
                });
                data_dlzka += dlzka;
            }
        }
    }
    let vynechane: Vec<u32> = st
        .iter()
        .zip(&plan)
        .filter(|(_, p)| p.0.is_none())
        .map(|(s, _)| s.1)
        .collect();
    // časti súboru: [ftyp] moov, texty nových titulkov, všetko ostatné v pôvodnom poradí; mdat,
    // v ktorom boli len texty vynechaných titulkov, sa vynechá
    let mut pouzite = vec![];
    let mut stare = vec![];
    for (s, p) in st.iter().zip(&plan) {
        if p.0.is_some() {
            pouzite.extend(ofsety(s.0)?);
        } else {
            stare.extend(ofsety(s.0)?);
        }
    }
    let ma = |z: &[u64], b: &Box0| z.iter().any(|&o| o >= b.zac && o < b.koniec);
    let ftyp = b.first().filter(|b| &b.typ == b"ftyp").copied();
    let ostatne: Vec<Box0> = b
        .iter()
        .skip(ftyp.is_some() as usize)
        .filter(|b| &b.typ != b"moov")
        .filter(|b| !(&b.typ == b"mdat" && ma(&stare, b) && !ma(&pouzite, b)))
        .copied()
        .collect();
    let ftyp_dlzka = ftyp.map_or(0, |b| b.koniec);
    let telo_dlzka: u64 = ostatne.iter().map(|b| b.koniec - b.zac).sum();
    let postav = |moov_dlzka: u64, co64: bool| -> Vysledok<Vec<u8>> {
        let texty = ftyp_dlzka + moov_dlzka + 8;
        let mut poz = texty + data_dlzka;
        let mut mapa = vec![];
        for b in &ostatne {
            mapa.push((b.zac, b.koniec, poz));
            poz += b.koniec - b.zac;
        }
        let posun = |o: u64| {
            mapa.iter()
                .find(|(a, b, _)| o >= *a && o < *b)
                .map(|(a, _, n)| o - a + n)
                .ok_or_else(|| chyba("vzorky mimo súboru"))
        };
        let film = nove
            .iter()
            .map(|n| trvanie_titulkov(&n.vzorky, mierka_filmu))
            .max()
            .unwrap_or(0);
        let mut k = 0;
        let telo = prepis(&m, &mut |typ, telo| {
            if typ == b"mvhd" {
                return novy_mvhd(&m, film, dalsie).map(Some);
            }
            if typ != b"trak" {
                return Ok(None);
            }
            let (ostane, za) = &plan[k];
            k += 1;
            let mut out = match ostane {
                Some(z) => bx(b"trak", &uprav_trak(telo, &vynechane, *z, co64, &posun)?),
                None => vec![],
            };
            for &n in za {
                out.extend(nove[n].trak(ramec, texty, co64, mierka_filmu)?);
            }
            Ok(Some(out))
        })?;
        Ok(bx(b"moov", &telo))
    };
    // dĺžka hlavičky nezávisí od posunu, len od šírky odkazov
    let odhad = postav(0, true)?.len() as u64;
    let co64 = ftyp_dlzka + odhad + 8 + data_dlzka + telo_dlzka > u32::MAX as u64;
    let moov_dlzka = if co64 {
        odhad
    } else {
        postav(0, false)?.len() as u64
    };
    let hlavicka = postav(moov_dlzka, co64)?;
    if hlavicka.len() as u64 != moov_dlzka {
        return Err(chyba("veľkosť hlavičky MP4 sa zmenila"));
    }
    let mut z = BufWriter::with_capacity(1 << 20, File::create(ciel)?);
    if let Some(b) = ftyp {
        z.write_all(&nacitaj(&mut f, b.zac, b.koniec)?)?;
    }
    z.write_all(&hlavicka)?;
    let n = u32::try_from(data_dlzka + 8).map_err(|_| chyba("priveľa titulkov"))?;
    z.write_all(&n.to_be_bytes())?;
    z.write_all(b"mdat")?;
    for v in nove.iter().flat_map(|n| &n.vzorky) {
        z.write_all(&v.1)?;
    }
    let mut buf = vec![0u8; 1 << 20];
    for b in &ostatne {
        f.seek(SeekFrom::Start(b.zac))?;
        let mut zostava = b.koniec - b.zac;
        while zostava > 0 {
            if zrus() {
                return Err(Chyba::Pauza);
            }
            let n = zostava.min(buf.len() as u64) as usize;
            f.read_exact(&mut buf[..n])?;
            z.write_all(&buf[..n])?;
            zostava -= n as u64;
        }
    }
    let f = z.into_inner().map_err(|e| Chyba::Io(e.into_error()))?;
    f.sync_all()?;
    Ok(())
}

/// Tabuľka miest vzoriek presne v tvare, v akom sa zapisuje (bez príznakov a zvyškov).
fn tabulka_miest_sedi(t: &[u8]) -> Vysledok<bool> {
    let n = ofsety(t)?.len();
    let stbl = vnorene(t, &[b"mdia", b"minf", b"stbl"]).unwrap_or(&[]);
    Ok([(b"stco", 4), (b"co64", 8)].iter().any(|(typ, sirka)| {
        najdi(stbl, 0, stbl.len(), typ)
            .is_some_and(|x| x[..4] == [0; 4] && x.len() == 8 + n * sirka)
    }))
}

/// Stopa bez toho, čo sa prebalením smie zmeniť: miesta vzoriek, zapnutie titulkov (keď sa
/// nastavuje) a odkazy na vynechané stopy.
fn bez_miest(t: &[u8], nastavuje: bool, vynechane: &[u32]) -> Vysledok<Vec<u8>> {
    let t = prepis(t, &mut |typ, telo| {
        Ok(match typ {
            b"tkhd" if nastavuje && telo.len() > 3 => {
                let mut h = telo.to_vec();
                h[3] &= !1;
                Some(bx(b"tkhd", &h))
            }
            b"tref" => Some(tref_bez(telo, vynechane)?),
            _ => None,
        })
    })?;
    prepis_na(&t, &[b"mdia", b"minf", b"stbl"], &mut |typ, _| {
        Ok((typ == b"stco" || typ == b"co64").then(Vec::new))
    })
}

/// Porovná nový súbor s pôvodným: hlavičku (okrem miest vzoriek), každú vzorku pôvodných stôp
/// bajt po bajte a nové titulky podľa času a textu.
pub(super) fn porovnaj(
    zdroj: &Path,
    ciel: &Path,
    zmeny: &Zmeny,
    zrus: &dyn Fn() -> bool,
) -> Vysledok<()> {
    let info: Vec<InfoStopy> = CitacMp4::otvor(zdroj)?.stopy().to_vec();
    let (mut fa, mut fb) = (File::open(zdroj)?, File::open(ciel)?);
    let (ba, bb) = (boxy(&mut fa)?, boxy(&mut fb)?);
    let (ma, mb) = (moov(&mut fa, &ba)?, moov(&mut fb, &bb)?);
    // časti súboru a hlavičky okrem stôp
    let ine = |f: &mut File, b: &[Box0]| -> Vysledok<Vec<Vec<u8>>> {
        b.iter()
            .filter(|b| &b.typ != b"moov" && &b.typ != b"mdat" && b.koniec > b.telo)
            .map(|b| nacitaj(f, b.zac, b.koniec))
            .collect()
    };
    if ine(&mut fa, &ba)? != ine(&mut fb, &bb)? {
        return Err(nesedi("časti súboru"));
    }
    let bez_stop = |m: &[u8]| {
        prepis(m, &mut |typ, _| {
            Ok(matches!(typ, b"trak" | b"mvhd").then(Vec::new))
        })
    };
    if bez_stop(&ma)? != bez_stop(&mb)? {
        return Err(nesedi("kapitoly, obrázok alebo údaje o videu"));
    }
    let (ta, tb) = (traky(&ma), traky(&mb));
    // dvojice pôvodná – nová stopa v rovnakom poradí; kapitolové zvlášť
    let vlastne: Vec<(&[u8], Druh)> = ta
        .iter()
        .filter(|t| !t.2)
        .map(|t| t.0)
        .zip(info.iter().map(InfoStopy::druh))
        .collect();
    let cakane = vysledne_stopy(&vlastne, |s| s.1, zmeny);
    let vynechane: Vec<u32> = zmeny
        .vymeny
        .iter()
        .filter_map(|(i, _)| ta.iter().filter(|t| !t.2).nth(*i))
        .map(|t| t.1)
        .collect();
    let maju: Vec<&[u8]> = tb.iter().filter(|t| !t.2).map(|t| t.0).collect();
    let kap = |t: &[(&[u8], u32, bool)]| t.iter().filter(|t| t.2).count();
    if cakane.len() != maju.len() || kap(&ta) != kap(&tb) {
        return Err(nesedi("počet stôp"));
    }
    let mut dvojice: Vec<(&[u8], &[u8], bool)> = ta
        .iter()
        .filter(|t| t.2)
        .zip(tb.iter().filter(|t| t.2))
        .map(|(a, b)| (a.0, b.0, false))
        .collect();
    let mut nove = vec![];
    let mut dalsie = ta.iter().map(|t| t.1).max().unwrap_or(0);
    let mut titulok = 0;
    for (c, m) in cakane.into_iter().zip(maju) {
        let predvolena = zmeny.predvolene == Some(titulok);
        titulok += usize::from(c.map_or(true, |s| s.1 == Druh::Titulky));
        match c {
            Ok((t, druh)) => {
                let nastavuje = *druh == Druh::Titulky && zmeny.nastavuje(vynutena(t));
                dvojice.push((t, m, nastavuje));
            }
            Err(n) => {
                dalsie += 1;
                let stara = zmeny.dedi(n).and_then(|i| vlastne.get(i)).map(|v| v.0);
                let nova = Nova {
                    n,
                    id: dalsie,
                    predvolena,
                    vzorky: vzorky_titulkov(n),
                    posun: 0,
                    stara,
                };
                nove.push((nova, m));
            }
        }
    }
    let mierka_filmu = mvhd(&ma)?.0;
    let film = nove
        .iter()
        .map(|(n, _)| trvanie_titulkov(&n.vzorky, mierka_filmu))
        .max()
        .unwrap_or(0);
    if najdi(&mb, 0, mb.len(), b"mvhd") != Some(&novy_mvhd(&ma, film, dalsie)?[8..]) {
        return Err(nesedi("hlavička filmu"));
    }
    let mut useky: Vec<(u64, u64, u64)> = vec![];
    for (a, b, nastavuje) in dvojice {
        if bez_miest(a, nastavuje, &vynechane)? != bez_miest(b, nastavuje, &[])?
            || !tabulka_miest_sedi(b)?
        {
            return Err(nesedi("stopa"));
        }
        let (va, vb) = (vzorky(a)?, vzorky(b)?);
        if va.len() != vb.len() {
            return Err(nesedi("počet vzoriek"));
        }
        for (x, y) in va.iter().zip(&vb) {
            if (x.1, x.2, x.3, x.4) != (y.1, y.2, y.3, y.4) {
                return Err(nesedi("vzorky stôp"));
            }
            useky.push((x.0, y.0, x.1 as u64));
        }
    }
    // obsah vzoriek po súvislých úsekoch v poradí súboru
    useky.sort_unstable();
    let mut spojene: Vec<(u64, u64, u64)> = vec![];
    for u in useky {
        match spojene.last_mut() {
            Some(p) if p.0 + p.2 == u.0 && p.1 + p.2 == u.1 => p.2 += u.2,
            _ => spojene.push(u),
        }
    }
    let (mut x, mut y) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    for (a, b, mut n) in spojene {
        fa.seek(SeekFrom::Start(a))?;
        fb.seek(SeekFrom::Start(b))?;
        while n > 0 {
            if zrus() {
                return Err(Chyba::Pauza);
            }
            let k = n.min(x.len() as u64) as usize;
            let zle = |_| nesedi("vzorky mimo súboru");
            fa.read_exact(&mut x[..k]).map_err(zle)?;
            fb.read_exact(&mut y[..k]).map_err(zle)?;
            if x[..k] != y[..k] {
                return Err(nesedi("obsah vzoriek"));
            }
            n -= k as u64;
        }
    }
    let ramec = info
        .iter()
        .find(|s| s.druh() == Druh::Video)
        .map_or((0, 0), |s| (s.sirka, s.vyska));
    for (n, t) in nove {
        let cakam = &n.vzorky;
        let mame = vzorky(t)?;
        // hlavičky, názov, značka a trvania novej stopy – celá musí byť, aká sa mala zapísať
        let zaklad = mame.first().map_or(0, |v| v.0);
        let co64 = vnorene(t, &[b"mdia", b"minf", b"stbl", b"co64"]).is_some();
        if n.trak(ramec, zaklad, co64, mierka_filmu)?[8..] != *t {
            return Err(nesedi("nová stopa"));
        }
        if cakam.len() != mame.len() || mierka_stopy(t) != 1000 {
            return Err(nesedi("nové titulky"));
        }
        for ((v, data), (ofset, velkost, dts, ..)) in cakam.iter().zip(mame) {
            if v.dts != dts * 1_000_000 || nacitaj(&mut fb, ofset, ofset + velkost as u64)? != *data
            {
                return Err(nesedi("nové titulky"));
            }
        }
    }
    Ok(())
}
