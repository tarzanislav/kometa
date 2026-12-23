//! Prebalenie hotového MKV alebo MP4 kvôli titulkom: pridá nové stopy titulkov alebo nimi nahradí
//! staré – **bezo straty**. Na rozdiel od spájania ([`super::spajac`]) sa súbor neskladá znova zo
//! vzoriek: všetko pôvodné (obraz, zvuk, titulky, kapitoly, obrázok, údaje, značky, nastavenia
//! stôp aj časy) sa prevezme bajt po bajte, mení sa len to, čo sa zmeniť musí – zoznam stôp,
//! príznak predvolených titulkov a odkazy na miesta v súbore.
//!
//! [`citaj`] povie, čo v súbore je a čo sa preniesť nedá; [`zapis`] vytvorí nový súbor a pred
//! návratom ho celý porovná s pôvodným. Pôvodný súbor sa tu nikdy nemení – nahradiť ho smie až
//! volajúci po úspechu.

mod mkv;
mod mp4;
#[cfg(test)]
mod testy;

use super::srt::Titulok;
use super::{Doplnky, Druh, InfoStopy};
use crate::chyba::{Chyba, Vysledok};
use std::path::Path;

/// Nová stopa titulkov.
#[derive(Clone, Debug, PartialEq)]
pub struct NovaStopa {
    pub jazyk: String,
    pub nazov: String,
    pub povodna: Option<bool>,
    pub znacka: Option<String>,
    pub titulky: Vec<Titulok>,
}

/// Čo sa má v súbore zmeniť.
#[derive(Clone, Debug, Default)]
pub struct Zmeny {
    /// (index stopy titulkov v čítači, čo príde na jej miesto)
    pub vymeny: Vec<(usize, NovaStopa)>,
    /// nové stopy za posledné titulky
    pub pridat: Vec<NovaStopa>,
    /// ktoré titulky výsledku (poradie medzi titulkami) sú predvolené; ostatné nie sú
    pub predvolene: Option<usize>,
}

/// Čo o stope súboru treba vedieť navyše k [`InfoStopy`].
#[derive(Clone, Debug, PartialEq)]
pub struct StopaObsahu {
    pub druh: Druh,
    pub jazyk: Option<String>,
    /// zapnutá v prehrávači (MKV FlagDefault, MP4 príznak „enabled“)
    pub predvolena: bool,
    /// v pôvodnom jazyku videa (MKV FlagOriginal, MP4 rola main/dub)
    pub povodna: Option<bool>,
}

/// Obsah hotového súboru: kapitoly, obrázok a údaje o videu a to, čo sa pri prebalení preniesť
/// nedá (prázdne = prebalenie je bezo straty).
#[derive(Clone, Debug, Default)]
pub struct DoplnkySuboru {
    pub doplnky: Doplnky,
    pub nepreniesie: Vec<String>,
    /// stopy v poradí čítača
    pub stopy: Vec<StopaObsahu>,
}

impl DoplnkySuboru {
    fn nejde(&mut self, co: impl Into<String>) {
        let co = co.into();
        if !self.nepreniesie.contains(&co) {
            self.nepreniesie.push(co);
        }
    }
}

fn chyba(t: impl std::fmt::Display) -> Chyba {
    Chyba::Format(t.to_string())
}

fn nesedi(t: impl std::fmt::Display) -> Chyba {
    Chyba::Format(format!("kontrola nového súboru nesedí ({t})"))
}

/// Je to Matroska (podľa obsahu)?
fn je_mkv(cesta: &Path) -> Vysledok<bool> {
    use std::io::Read;
    let mut h = vec![];
    std::fs::File::open(cesta)?.take(4).read_to_end(&mut h)?;
    Ok(h == [0x1A, 0x45, 0xDF, 0xA3])
}

/// Prečíta z hotového MKV alebo MP4 kapitoly, obrázok, údaje a stopy (nie vzorky).
pub fn citaj(cesta: &Path) -> Vysledok<DoplnkySuboru> {
    let mut o = if je_mkv(cesta)? {
        mkv::citaj(cesta)?
    } else {
        mp4::citaj(cesta)?
    };
    let c = super::otvor(cesta)?;
    if c.nezname_stopy() > 0 {
        o.nejde(format!(
            "stopy, ktoré Kometa nepozná ({}, napr. DTS, TrueHD, PGS, ASS)",
            c.nezname_stopy()
        ));
    } else if c.stopy().len() != o.stopy.len() {
        o.nejde("nezvyčajný zoznam stôp");
    }
    Ok(o)
}

/// Zapíše `ciel` = `zdroj` so zmenami a celý ho porovná so zdrojom. Pri chybe (aj pri zrušení –
/// [`Chyba::Pauza`]) môže `ciel` ostať nedokončený; zmaže ho volajúci.
pub fn zapis(zdroj: &Path, ciel: &Path, zmeny: &Zmeny, zrus: &dyn Fn() -> bool) -> Vysledok<()> {
    let pred = citaj(zdroj)?;
    if !pred.nepreniesie.is_empty() {
        return Err(chyba(format!(
            "nevie sa zachovať: {}",
            pred.nepreniesie.join(", ")
        )));
    }
    let nove = || zmeny.vymeny.iter().map(|v| &v.1).chain(&zmeny.pridat);
    if nove().any(|n| n.titulky.is_empty()) {
        return Err(chyba("nové titulky sú prázdne"));
    }
    for (k, (i, _)) in zmeny.vymeny.iter().enumerate() {
        if pred.stopy.get(*i).map(|s| s.druh) != Some(Druh::Titulky)
            || zmeny.vymeny[..k].iter().any(|(j, _)| j == i)
        {
            return Err(chyba(format!("stopa {i} sa nedá vymeniť")));
        }
    }
    let mkv = je_mkv(zdroj)?;
    if mkv {
        mkv::zapis(zdroj, ciel, zmeny, zrus)?;
        mkv::porovnaj(zdroj, ciel, zmeny, zrus)?;
    } else {
        mp4::zapis(zdroj, ciel, zmeny, zrus)?;
        mp4::porovnaj(zdroj, ciel, zmeny, zrus)?;
    }
    porovnaj_opis(zdroj, &pred, ciel, zmeny)
}

/// Poradie stôp výsledku: (pôvodná stopa, alebo nová stopa).
fn vysledne_stopy<'a, T>(
    povodne: &'a [T],
    druh: impl Fn(&T) -> Druh,
    zmeny: &'a Zmeny,
) -> Vec<Result<&'a T, &'a NovaStopa>> {
    let mut out: Vec<Result<&T, &NovaStopa>> = povodne
        .iter()
        .enumerate()
        .map(|(i, s)| match zmeny.vymeny.iter().find(|(j, _)| *j == i) {
            Some((_, n)) => Err(n),
            None => Ok(s),
        })
        .collect();
    // nové za posledné titulky (bez titulkov na koniec)
    let kam = povodne
        .iter()
        .rposition(|s| druh(s) == Druh::Titulky)
        .map_or(povodne.len(), |i| i + 1);
    out.splice(kam..kam, zmeny.pridat.iter().map(Err));
    out
}

/// Nový súbor tak, ako ho uvidí Kometa: stopy (druh, kodek, nastavenia, jazyk, názov, značka,
/// predvolené titulky), kapitoly, obrázok a údaje o videu.
fn porovnaj_opis(zdroj: &Path, pred: &DoplnkySuboru, ciel: &Path, zmeny: &Zmeny) -> Vysledok<()> {
    let po = citaj(ciel)?;
    if !po.nepreniesie.is_empty() {
        return Err(nesedi(po.nepreniesie.join(", ")));
    }
    if po.doplnky != pred.doplnky {
        return Err(nesedi("kapitoly, obrázok alebo údaje o videu"));
    }
    let (a, b) = (super::otvor(zdroj)?, super::otvor(ciel)?);
    let cakane = vysledne_stopy(a.stopy(), |s| s.druh(), zmeny);
    if cakane.len() != b.stopy().len() || po.stopy.len() != b.stopy().len() {
        return Err(nesedi("počet stôp"));
    }
    let mut titulok = 0;
    let povodne = vysledne_stopy(&pred.stopy, |s| s.druh, zmeny);
    for (((c, n), p), o) in cakane.iter().zip(b.stopy()).zip(&po.stopy).zip(povodne) {
        let zhoda = match c {
            Ok(s) => rovnaka(s, n),
            Err(x) => {
                n.druh() == Druh::Titulky
                    && n.jazyk.as_deref().map(crate::jazyk::iso639_1)
                        == Some(crate::jazyk::iso639_1(&crate::jazyk::iso639_2(&x.jazyk)))
                            .filter(|j| j != "und")
                    && n.nazov.as_deref() == Some(x.nazov.as_str())
                    && n.znacka.as_deref() == super::znacka_na_zapis(x.znacka.as_deref())
            }
        };
        if !zhoda {
            return Err(nesedi(format!(
                "stopa {}",
                n.nazov.as_deref().unwrap_or("?")
            )));
        }
        let predvolena = if n.druh() == Druh::Titulky {
            titulok += 1;
            zmeny.predvolene == Some(titulok - 1)
        } else {
            o.is_ok_and(|o| o.predvolena)
        };
        if p.predvolena != predvolena || o.is_ok_and(|o| o.povodna != p.povodna) {
            return Err(nesedi("príznaky stôp"));
        }
    }
    Ok(())
}

fn rovnaka(a: &InfoStopy, b: &InfoStopy) -> bool {
    a.kodek == b.kodek
        && a.konfig == b.konfig
        && (a.sirka, a.vyska, a.frekvencia, a.kanaly) == (b.sirka, b.vyska, b.frekvencia, b.kanaly)
        && (&a.jazyk, &a.nazov, &a.znacka) == (&b.jazyk, &b.nazov, &b.znacka)
}
