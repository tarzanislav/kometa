//! Balíky archívov: časti jedného rozdeleného archívu (`.partN.rar`, `.rar` + `.r00`, `.7z.001`,
//! `.zip.001`, `.z01` …) zoskupené do jednej položky – v karte Zo schránky aj v Sťahovaní.
//!
//! Balík sa nikde neukladá: odvodí sa z mena súboru (druh archívu a meno bez čísla časti, bez
//! ohľadu na veľké a malé písmená) a z priečinka. Preto časti padnú do toho istého balíka
//! v hocijakom poradí aj z rôznych vložení či kópií schránky. Dve rôzne časti s tým istým číslom
//! (napr. dve „part1“) sú dva balíky.

use super::archivy::{self, Druh};
use super::fronta::{Fronta, Polozka};
use super::strazca::Zachyteny;
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Balik {
    /// jednoznačný kľúč balíka (na obnovu okna)
    pub kluc: String,
    /// meno archívu bez čísla časti
    pub meno: String,
    /// „RAR“, „7z“ alebo „ZIP“
    pub druh: &'static str,
    /// id častí v poradí čísel
    pub casti: Vec<String>,
    /// čísla častí (1 = prvá) v tom istom poradí
    pub cisla: Vec<u32>,
    /// čísla, ktoré medzi známymi časťami chýbajú
    pub chybajuce: Vec<u32>,
    /// ZIP delený na disky (`.z01`) – Kometa ho zatiaľ nerozbalí
    pub disky: bool,
}

/// Položka, ktorá môže byť časťou balíka.
pub struct Kandidat<'a> {
    pub id: &'a str,
    /// meno súboru (aj odhadnuté z odkazu)
    pub nazov: String,
    /// priečinok, kam súbor patrí (časti balíka ležia v jednom priečinku)
    pub priecinok: String,
}

fn druh_text(d: Druh) -> &'static str {
    match d {
        Druh::Rar => "RAR",
        Druh::SedemZ => "7z",
        Druh::Zip => "ZIP",
    }
}

/// Meno súboru z odkazu bez siete: Webshare `#/file/ID/slug`, inak koniec adresy; „slug“
/// s pomlčkami namiesto bodiek (`film-part2-rar`) sa prevedie na `film.part2.rar`.
pub fn nazov_z_odkazu(url: &str) -> String {
    use super::stahovanie::{nazov_z_adresy, nazov_zo_slugu};
    if super::ucty::id_webshare(url).is_some() {
        let slug = url
            .split_once("/file/")
            .and_then(|(_, z)| z.split_once('/'))
            .map(|(_, s)| s.split(['?', '#', '/']).next().unwrap_or(""))
            .unwrap_or("");
        if slug.is_empty() {
            return String::new();
        }
        return nazov_zo_slugu(&nazov_z_adresy(&format!("x/{slug}")));
    }
    let n = nazov_z_adresy(url);
    if n == "kometa" {
        String::new()
    } else {
        nazov_zo_slugu(&n)
    }
}

/// Meno súboru položky frontu: skutočný súbor, cieľ, názov zo služby, inak odhad z odkazu.
pub fn nazov_polozky(p: &Polozka) -> String {
    let meno = |c: &str| {
        Path::new(c)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    for n in [meno(&p.subor), meno(&p.ciel), p.nazov.clone()] {
        if !n.is_empty() && archivy::rozpoznaj(Path::new(&n)).is_some() {
            return n;
        }
    }
    nazov_z_odkazu(&p.url)
}

/// Priečinok položky frontu (kam sa súbor stiahol alebo stiahne).
fn priecinok_polozky(p: &Polozka) -> String {
    let c = if !p.subor.is_empty() {
        &p.subor
    } else {
        &p.ciel
    };
    Path::new(c)
        .parent()
        .filter(|_| !c.is_empty())
        .map(|d| d.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.priecinok.clone())
}

/// Čísla častí, ktoré medzi 1 a najvyšším známym chýbajú.
pub fn chybajuce(cisla: &[u32]) -> Vec<u32> {
    let max = cisla.iter().copied().max().unwrap_or(0);
    (1..=max).filter(|c| !cisla.contains(c)).collect()
}

/// Čísla častí s ohľadom na ZIP delený na disky: `.zip` je tam posledná časť (za `.zNN`).
pub fn cisla_casti(casti: &[archivy::Cast]) -> Vec<u32> {
    let disky = casti.iter().filter(|c| c.disky).map(|c| c.cislo).max();
    casti
        .iter()
        .map(|c| match disky {
            Some(m) if !c.disky => m + 1,
            _ => c.cislo,
        })
        .collect()
}

/// Zoskupí kandidátov do balíkov. Balík je len tam, kde je aspoň jedna časť rozdeleného
/// archívu (samotný `Film.rar` alebo `Film.zip` balík nie je).
pub fn zoskup(kandidati: &[Kandidat]) -> Vec<Balik> {
    struct Skupina {
        zaklad: String,
        meno: String,
        druh: Druh,
        casti: Vec<(archivy::Cast, String, bool)>,
    }
    let mut skupiny: Vec<Skupina> = vec![];
    for k in kandidati {
        if k.nazov.is_empty() {
            continue;
        }
        let cesta = Path::new(&k.nazov);
        let Some(c) = archivy::rozpoznaj(cesta) else {
            continue;
        };
        let delene = archivy::je_delene(cesta);
        let zaklad = format!(
            "{}:{}|{}",
            druh_text(c.druh),
            c.meno.to_lowercase(),
            k.priecinok
        );
        // tá istá časť už v skupine je → ďalší balík s tým istým menom
        let i = skupiny.iter().position(|s| {
            s.zaklad == zaklad
                && !s
                    .casti
                    .iter()
                    .any(|(x, _, _)| x.cislo == c.cislo && x.disky == c.disky)
        });
        match i {
            Some(i) => skupiny[i].casti.push((c, k.id.to_string(), delene)),
            None => skupiny.push(Skupina {
                zaklad,
                meno: c.meno.clone(),
                druh: c.druh,
                casti: vec![(c, k.id.to_string(), delene)],
            }),
        }
    }
    let mut poradie: std::collections::HashMap<String, u32> = Default::default();
    skupiny
        .into_iter()
        .filter(|s| s.casti.iter().any(|x| x.2))
        .map(|s| {
            let n = poradie.entry(s.zaklad.clone()).or_insert(0);
            *n += 1;
            let kluc = if *n == 1 {
                s.zaklad.clone()
            } else {
                format!("{}#{n}", s.zaklad)
            };
            let cast: Vec<archivy::Cast> = s.casti.iter().map(|x| x.0.clone()).collect();
            let mut v: Vec<(u32, String)> = cisla_casti(&cast)
                .into_iter()
                .zip(s.casti.iter().map(|x| x.1.clone()))
                .collect();
            v.sort();
            let cisla: Vec<u32> = v.iter().map(|x| x.0).collect();
            Balik {
                kluc,
                meno: s.meno,
                druh: druh_text(s.druh),
                chybajuce: chybajuce(&cisla),
                disky: cast.iter().any(|c| c.disky),
                casti: v.into_iter().map(|x| x.1).collect(),
                cisla,
            }
        })
        .collect()
}

/// Balíky vo fronte sťahovania.
pub fn fronty(f: &Fronta) -> Vec<Balik> {
    let k: Vec<Kandidat> = f
        .polozky
        .iter()
        .map(|p| Kandidat {
            id: &p.id,
            nazov: nazov_polozky(p),
            priecinok: priecinok_polozky(p),
        })
        .collect();
    zoskup(&k)
}

/// Balíky medzi odkazmi zachytenými zo schránky.
pub fn schranky(zoznam: &[Zachyteny]) -> Vec<Balik> {
    let k: Vec<Kandidat> = zoznam
        .iter()
        .filter(|z| !z.kolekcia)
        .map(|z| Kandidat {
            id: &z.id,
            nazov: nazov_zachyteneho(z),
            priecinok: String::new(),
        })
        .collect();
    zoskup(&k)
}

/// Meno súboru zachyteného odkazu (zo služby, inak z odkazu).
pub fn nazov_zachyteneho(z: &Zachyteny) -> String {
    if !z.nazov.is_empty() && archivy::rozpoznaj(Path::new(&z.nazov)).is_some() {
        z.nazov.clone()
    } else {
        nazov_z_odkazu(&z.url)
    }
}

/// Heslo balíka: časť bez hesla dostane heslo inej časti toho istého balíka (heslo sa zadá raz).
/// `heslo` a `nastav` sprístupnia heslo položky podľa id. Vráti počet doplnených hesiel.
fn zdedit(
    baliky: &[Balik],
    heslo: impl Fn(&str) -> String,
    mut nastav: impl FnMut(&str, &str),
) -> usize {
    let mut n = 0;
    for b in baliky {
        let Some(h) = b.casti.iter().map(|i| heslo(i)).find(|h| !h.is_empty()) else {
            continue;
        };
        for i in &b.casti {
            if heslo(i).is_empty() {
                nastav(i, &h);
                n += 1;
            }
        }
    }
    n
}

pub fn zdedit_hesla_fronty(f: &mut Fronta) -> usize {
    let b = fronty(f);
    let hesla: std::collections::HashMap<String, String> = f
        .polozky
        .iter()
        .map(|p| (p.id.clone(), p.heslo.clone()))
        .collect();
    let mut zmeny = vec![];
    let n = zdedit(
        &b,
        |i| hesla.get(i).cloned().unwrap_or_default(),
        |i, h| zmeny.push((i.to_string(), h.to_string())),
    );
    for (i, h) in zmeny {
        f.uprav(&i, |x| x.heslo = h);
    }
    n
}

pub fn zdedit_hesla_schranky(zoznam: &mut [Zachyteny]) -> usize {
    let b = schranky(zoznam);
    let hesla: std::collections::HashMap<String, String> = zoznam
        .iter()
        .map(|z| (z.id.clone(), z.heslo.clone()))
        .collect();
    let mut zmeny = vec![];
    let n = zdedit(
        &b,
        |i| hesla.get(i).cloned().unwrap_or_default(),
        |i, h| zmeny.push((i.to_string(), h.to_string())),
    );
    for (i, h) in zmeny {
        if let Some(z) = zoznam.iter_mut().find(|z| z.id == i) {
            z.heslo = h;
            z.heslo_zo_schranky = false;
        }
    }
    n
}

#[cfg(test)]
mod testy {
    use super::*;

    fn k<'a>(id: &'a str, nazov: &str) -> Kandidat<'a> {
        Kandidat {
            id,
            nazov: nazov.into(),
            priecinok: "/stiahnute".into(),
        }
    }

    #[test]
    fn mena_z_odkazov() {
        assert_eq!(
            nazov_z_odkazu("https://webshare.cz/#/file/4Jz8Y3Pv9b/strk7apt-part2-rar"),
            "strk7apt.part2.rar"
        );
        assert_eq!(
            nazov_z_odkazu("https://webshare.cz/#/file/okno1/Diel.1.rar"),
            "Diel.1.rar"
        );
        assert_eq!(nazov_z_odkazu("https://webshare.cz/#/file/abc"), "");
        assert_eq!(
            nazov_z_odkazu("https://datoid.cz/AbCd/film-7z-001"),
            "film-7z-001"
        );
        assert_eq!(
            nazov_z_odkazu("https://example.com/f/Film.7z.002?x=1"),
            "Film.7z.002"
        );
    }

    #[test]
    fn zoskupenie() {
        let b = zoskup(&[
            k("c2", "strk7aPt.part2.rar"),
            k("x", "Iny film.mkv"),
            k("c1", "strk7apt.part1.rar"),
            k("s", "Samotny.rar"),
            k("z2", "Seria.7z.002"),
            k("z1", "Seria.7z.001"),
            k("z4", "Seria.7z.004"),
            k("d1", "Disky.z01"),
            k("dz", "Disky.zip"),
            k("d2", "Disky.z02"),
            k("o", "Stary.rar"),
            k("o1", "Stary.r00"),
            // druhá „part1“ s tým istým menom = iný balík
            k("c1b", "STRK7APT.part1.rar"),
        ]);
        let p = |kl: &str| b.iter().find(|x| x.kluc.starts_with(kl)).unwrap();
        assert_eq!(b.len(), 5, "{b:#?}");
        let r = p("RAR:strk7apt|");
        assert_eq!(
            (r.casti.clone(), r.cisla.clone()),
            (vec!["c1".into(), "c2".into()], vec![1, 2])
        );
        assert_eq!((r.meno.as_str(), r.druh), ("strk7aPt", "RAR"));
        let r2 = p("RAR:strk7apt|/stiahnute#2");
        assert_eq!(r2.casti, vec!["c1b".to_string()]);
        let z = p("7z:seria");
        assert_eq!(
            (z.cisla.clone(), z.chybajuce.clone()),
            (vec![1, 2, 4], vec![3])
        );
        let d = p("ZIP:disky");
        assert_eq!(
            (d.casti.clone(), d.cisla.clone(), d.disky),
            (
                vec!["d1".into(), "d2".into(), "dz".into()],
                vec![1, 2, 3],
                true
            )
        );
        let o = p("RAR:stary");
        assert_eq!(o.casti, vec!["o".to_string(), "o1".to_string()]);
        // iný priečinok = iný balík
        let b = zoskup(&[
            k("a", "A.part1.rar"),
            Kandidat {
                id: "b",
                nazov: "A.part2.rar".into(),
                priecinok: "/inde".into(),
            },
        ]);
        assert_eq!(b.len(), 2);
    }

    #[test]
    fn heslo_sa_zdedi() {
        let b = zoskup(&[
            k("1", "A.part1.rar"),
            k("2", "A.part2.rar"),
            k("3", "A.part3.rar"),
            k("x", "B.part1.rar"),
        ]);
        let hesla: std::collections::HashMap<&str, &str> =
            [("1", ""), ("2", "tajne"), ("3", "ine"), ("x", "")].into();
        let mut zmeny = vec![];
        let n = zdedit(
            &b,
            |i| hesla[i].to_string(),
            |i, h| zmeny.push((i.to_string(), h.to_string())),
        );
        assert_eq!(
            (n, zmeny),
            (1, vec![("1".to_string(), "tajne".to_string())])
        );
    }
}
