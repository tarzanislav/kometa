//! Ochrana proti vymyslenému a opakovanému textu.
//!
//! Podozrivé okno sa prepíše znova po menších častiach. Keď pochybnosť ostane a v okne je reč, platí
//! text hlavného modelu – skutočná reč sa nikdy potichu nevynechá. Zahodí sa len známa veta
//! z tréningových titulkov („Ďakujem za pozornosť.“), ktorú druhý model vôbec nepočul,
//! a opakovanie, ktoré druhý model nepotvrdil.

use super::slova::{norma, zarovnaj};

/// Prečo je prepis okna podozrivý.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Podozrenie {
    /// hlavný model nedal nič, druhý áno
    Prazdne,
    /// dookola to isté
    Opakovanie,
    /// druhý model nepočul nič
    NikInyNepocul,
    /// modely sa takmer v ničom nezhodli
    Nezhoda,
    /// viac textu, než sa dá za ten čas povedať
    Prirychle,
}

/// Vety, ktoré si Whisper vymýšľa v tichu a hudbe (naučil sa ich z titulkov).
const VYMYSLENE: [&str; 9] = [
    "ďakujem za pozornosť",
    "ďakujem za sledovanie",
    "ďakujem vám za pozornosť",
    "děkuji za pozornost",
    "děkuji za sledování",
    "děkujeme za pozornost",
    "titulky vytvořil johnyx",
    "titulky vytvoril",
    "www hradeckesluzby cz",
];

/// Najviac slov opakovanej časti, ktorá sa hľadá.
const NAJDLHSIA: usize = 6;

/// Opakovanie za sebou: (začiatok, dĺžka časti, koľkokrát) – najdlhší taký úsek.
fn opakovanie(s: &[String]) -> Option<(usize, usize, usize)> {
    let mut naj: Option<(usize, usize, usize)> = None;
    for d in 1..=NAJDLHSIA {
        let mut i = 0;
        while i + 2 * d <= s.len() {
            let mut n = 1;
            while i + (n + 1) * d <= s.len() && s[i..i + d] == s[i + n * d..i + (n + 1) * d] {
                n += 1;
            }
            // jedno slovo sa bežne zopakuje („nie, nie, nie“), dlhšia časť menej
            let prah = if d == 1 { 4 } else { 3 };
            if n >= prah && naj.is_none_or(|x| n * d > x.1 * x.2) {
                naj = Some((i, d, n));
            }
            i += if n > 1 { (n - 1) * d } else { 1 };
        }
    }
    naj
}

/// Podiel slov, na ktorých sa oba prepisy zhodli (0–1, k dlhšiemu).
pub fn zhoda(a: &[String], b: &[String]) -> f64 {
    let (a, b): (Vec<String>, Vec<String>) = (
        a.iter().map(|s| norma(s)).collect(),
        b.iter().map(|s| norma(s)).collect(),
    );
    let z = zarovnaj(&a, &b);
    let n = z
        .par
        .iter()
        .enumerate()
        .filter(|(i, p)| p.is_some_and(|j| super::slova::podobnost(&a[*i], &b[j]) >= 0.6))
        .count();
    n as f64 / a.len().max(b.len()).max(1) as f64
}

/// Posúdi prepis okna. `druhy` = slová časového modelu, `rec_ms` = koľko reči v okne je.
pub fn posud(hlavny: &[String], druhy: &[String], rec_ms: i64) -> Option<Podozrenie> {
    if hlavny.is_empty() {
        return (druhy.len() >= 2).then_some(Podozrenie::Prazdne);
    }
    let h: Vec<String> = hlavny.iter().map(|s| norma(s)).collect();
    if let Some((_, d, n)) = opakovanie(&h) {
        let b: Vec<String> = druhy.iter().map(|s| norma(s)).collect();
        if opakovanie(&b).is_none_or(|(_, d2, n2)| d2 * n2 * 2 < d * n) {
            return Some(Podozrenie::Opakovanie);
        }
    }
    if druhy.is_empty() {
        return Some(Podozrenie::NikInyNepocul);
    }
    let znakov: usize = hlavny.iter().map(|s| s.chars().count() + 1).sum();
    if znakov as f64 > 30.0 * (rec_ms.max(300) as f64 / 1000.0) {
        return Some(Podozrenie::Prirychle);
    }
    (hlavny.len().max(druhy.len()) >= 4 && zhoda(hlavny, druhy) < 0.3)
        .then_some(Podozrenie::Nezhoda)
}

/// Posledné slovo po novom pokuse: text, ktorý sa použije, a či ostala pochybnosť.
pub fn rozhodni(hlavny: Vec<String>, druhy: &[String], rec_ms: i64) -> (Vec<String>, bool) {
    match posud(&hlavny, druhy, rec_ms) {
        None => (hlavny, false),
        Some(Podozrenie::Prazdne) => (druhy.to_vec(), true),
        Some(Podozrenie::Opakovanie) => {
            // druhý model opakovanie nepočul: keď má vlastný text, platí jeho, inak jedno opakovanie
            if druhy.len() >= 2 {
                return (druhy.to_vec(), true);
            }
            let mut s = hlavny;
            while let Some((i, d, n)) = opakovanie(&s.iter().map(|x| norma(x)).collect::<Vec<_>>())
            {
                s.drain(i + d..i + n * d);
            }
            if druhy.is_empty() && vymyslene(&s) {
                s.clear();
            }
            (s, true)
        }
        Some(Podozrenie::NikInyNepocul) if vymyslene(&hlavny) => (vec![], true),
        Some(_) => (hlavny, true),
    }
}

fn vymyslene(s: &[String]) -> bool {
    let t = s
        .iter()
        .flat_map(|x| x.split(|c: char| !c.is_alphanumeric()))
        .filter(|x| !x.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ");
    VYMYSLENE.contains(&t.as_str()) || t.starts_with("titulky vytvo")
}

#[cfg(test)]
mod testy {
    use super::*;
    use crate::rec::slova::rozdel as s;

    #[test]
    fn bezny_prepis_prejde() {
        let a = s("Dobrý deň, vitajte pri ďalšej časti.");
        assert_eq!(
            posud(&a, &s("dobrý deň vitajte pri dalšej časti"), 3000),
            None
        );
        // skutočné opakovanie počuli oba
        let n = s("Nie, nie, nie, nie, nie!");
        assert_eq!(posud(&n, &s("nie nie nie nie nie"), 3000), None);
        assert_eq!(posud(&s("Nie, nie, nie."), &s("nie nie nie"), 2000), None);
    }

    #[test]
    fn vymyslene_a_opakovane() {
        let d = s("Ďakujem za pozornosť.");
        assert_eq!(posud(&d, &[], 3000), Some(Podozrenie::NikInyNepocul));
        assert_eq!(rozhodni(d.clone(), &[], 3000), (vec![], true));
        // keď to druhý model počul, je to skutočná veta
        assert_eq!(
            rozhodni(d.clone(), &s("ďakujem za pozornosť"), 3000),
            (d, false)
        );
        let o = s("Ďakujem pekne. Ďakujem pekne. Ďakujem pekne. Ďakujem pekne.");
        assert_eq!(
            posud(&o, &s("vonku prší"), 5000),
            Some(Podozrenie::Opakovanie)
        );
        assert_eq!(
            rozhodni(o.clone(), &s("vonku prší"), 5000).0,
            s("vonku prší")
        );
        assert_eq!(rozhodni(o, &[], 5000).0, s("Ďakujem pekne."));
        let r = s("pôjdeme domov pôjdeme domov pôjdeme domov a hotovo");
        assert_eq!(rozhodni(r, &[], 9000).0, s("pôjdeme domov a hotovo"));
    }

    #[test]
    fn skutocna_rec_sa_nevynecha() {
        // druhý model nepočul nič alebo niečo celkom iné: text ostáva, len je označený
        let a = s("Hej, počkaj na mňa pri dverách!");
        assert_eq!(rozhodni(a.clone(), &[], 3000), (a.clone(), true));
        assert_eq!(rozhodni(a.clone(), &s("x y z q w"), 3000), (a, true));
        // hlavný model nedal nič: platí druhý
        assert_eq!(
            rozhodni(vec![], &s("tak poď sem"), 2000),
            (s("tak poď sem"), true)
        );
        assert_eq!(rozhodni(vec![], &[], 2000), (vec![], false));
    }
}
