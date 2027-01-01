//! Mená a pojmy z názvu a popisu videa: opraví sa len slovo, na ktorom sa modely nezhodli a ktoré sa
//! na meno z názvu veľmi podobá. Radšej neopraviť než pokaziť.

use super::slova::{norma, vzdialenost};
use std::collections::BTreeSet;

/// Najkratšie meno, ktoré sa opravuje (krátke sa podobajú na bežné slová).
const NAJKRATSIE: usize = 5;
/// Pádové koncovky, ktoré sa smú pri oprave zachovať.
const KONCOVKY: [&str; 16] = [
    "a", "u", "e", "y", "i", "om", "em", "ovi", "ou", "ov", "ho", "mu", "ého", "emu", "ech", "ami",
];

/// Vyberie mená z názvu a popisu: slová s veľkým písmenom, ktoré sa tam nevyskytujú aj s malým.
pub fn z_textov(nazov: &str, popis: &str) -> Vec<String> {
    let popis: String = popis.chars().take(3000).collect();
    let text = format!("{nazov}\n{popis}");
    let slova: Vec<&str> = text
        .split_whitespace()
        // adresy, značky a účty nie sú slová
        .filter(|s| !s.contains("://") && !s.contains("www.") && !s.contains(['#', '@', '_', '/']))
        .map(|s| s.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|s| !s.is_empty())
        .collect();
    let male: BTreeSet<String> = slova
        .iter()
        .filter(|s| s.chars().next().is_some_and(char::is_lowercase))
        .map(|s| norma(s))
        .collect();
    let mut out: Vec<String> = vec![];
    for s in slova {
        let pismena = s.chars().all(char::is_alphabetic);
        // „NOVINKA“ je krik, nie meno
        let meno = s.chars().next().is_some_and(char::is_uppercase)
            && s.chars().skip(1).any(char::is_lowercase);
        if pismena
            && meno
            && s.chars().count() >= NAJKRATSIE
            && !male.contains(&norma(s))
            && !out.iter().any(|x| x == s)
        {
            out.push(s.to_string());
        }
    }
    out.truncate(200);
    out
}

fn bez_diakritiky(s: &str) -> Vec<char> {
    s.chars()
        .map(|c| match c {
            'á' | 'ä' => 'a',
            'č' => 'c',
            'ď' => 'd',
            'é' | 'ě' => 'e',
            'í' => 'i',
            'ĺ' | 'ľ' => 'l',
            'ň' => 'n',
            'ó' | 'ô' | 'ö' => 'o',
            'ŕ' | 'ř' => 'r',
            'š' => 's',
            'ť' => 't',
            'ú' | 'ů' | 'ü' => 'u',
            'ý' => 'y',
            'ž' => 'z',
            x => x,
        })
        .collect()
}

/// Meno, ako vyzerá pred pádovou koncovkou: celé, bez poslednej samohlásky, bez pohyblivého „e/o“.
fn kmene(n: &str) -> Vec<String> {
    let c: Vec<char> = n.chars().collect();
    let samohlaska = |c: char| "aáeéěiíoóuúůyý".contains(c);
    let mut out = vec![n.to_string()];
    if let [zac @ .., a, b] = c.as_slice() {
        if samohlaska(*b) {
            out.push(zac.iter().chain([a]).collect());
        } else if matches!(a, 'e' | 'o') {
            out.push(zac.iter().chain([b]).collect());
        }
    }
    out
}

/// Oprava slova podľa mien, alebo `None`. `slovo` je z prepisu (aj s interpunkciou).
fn oprava(slovo: &str, mena: &[String]) -> Option<String> {
    let jadro = slovo.trim_matches(|c: char| !c.is_alphanumeric());
    if !jadro.chars().next().is_some_and(char::is_uppercase)
        || !jadro.chars().all(char::is_alphabetic)
    {
        return None;
    }
    let s = norma(jadro);
    let mut naj: Option<(usize, String)> = None;
    for m in mena {
        let n = norma(m);
        // už správne, aj v inom páde („Jelínek“ → „Jelínka“, „Praha“ → „Prahe“)
        if s == n
            || kmene(&n).iter().any(|m| {
                s.strip_prefix(m.as_str())
                    .is_some_and(|k| KONCOVKY.contains(&k))
            })
        {
            return None;
        }
        for k in std::iter::once("").chain(KONCOVKY) {
            let Some(kmen) = s.strip_suffix(k) else {
                continue;
            };
            let (a, b) = (bez_diakritiky(kmen), bez_diakritiky(&n));
            let povolene = match b.len() {
                0..=7 => 1,
                _ => 2,
            };
            let d = vzdialenost(&a, &b);
            if a.first() != b.first() || d > povolene || a.len() < NAJKRATSIE - 1 {
                continue;
            }
            // koncovka mena samotného („Praha“) nesmie vzniknúť dvakrát
            let d = d * 10 + k.len();
            if naj.as_ref().is_none_or(|x| d < x.0) {
                naj = Some((d, slovo.replacen(jadro, &format!("{m}{k}"), 1)));
            }
        }
    }
    naj.map(|x| x.1).filter(|x| x != slovo)
}

/// Opraví mená v prepise; `sporne[i]` = na slove `i` sa modely nezhodli. Vráti počet opráv.
pub fn oprav(slova: &mut [String], sporne: &[bool], mena: &[String]) -> usize {
    let mut n = 0;
    for (s, sporne) in slova.iter_mut().zip(sporne) {
        if *sporne {
            if let Some(o) = oprava(s, mena) {
                *s = o;
                n += 1;
            }
        }
    }
    n
}

#[cfg(test)]
mod testy {
    use super::*;

    #[test]
    fn mena_z_nazvu() {
        let m = z_textov(
            "Oldřich Jelínek opravuje Fabiu – NOVINKA 2026",
            "Dnes Jelínek ukáže olej. Motor je starý, motor beží. https://Priklad.sk/Abcdef #Dielna",
        );
        assert_eq!(m, ["Oldřich", "Jelínek", "Fabiu"]);
    }

    #[test]
    fn opravi_len_velmi_podobne_a_sporne() {
        let m: Vec<String> = ["Jelínek", "Khandelwal", "Praha"].map(String::from).into();
        assert_eq!(oprava("Jelinek,", &m).as_deref(), Some("Jelínek,"));
        assert_eq!(oprava("Kandelwalovi", &m).as_deref(), Some("Khandelwalovi"));
        for s in [
            "Jelínka",
            "Jelínkovi",
            "Jeleň",
            "Prahe",
            "Prachy",
            "jelinek",
            "Karol",
            "Jelínekovi",
        ] {
            assert_eq!(oprava(s, &m), None, "{s}");
        }
        let mut s: Vec<String> = ["Jelinek", "a", "Jelinek"].map(String::from).into();
        assert_eq!(oprav(&mut s, &[true, true, false], &m), 1);
        assert_eq!(s, ["Jelínek", "a", "Jelinek"]);
    }
}
