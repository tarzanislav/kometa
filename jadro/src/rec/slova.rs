//! Slová prepisu: zarovnanie prepisov dvoch modelov, spojenie podľa zhody a časy zo zarovnania.
//!
//! Text vedie **hlavný** model (presnejší, časy slov nedáva), časy dáva **časový** model (Parakeet).
//! Slovo hlavného modelu sa vymení, len keď sa na inom zhodnú všetky ostatné modely – jeden
//! nesúhlasný hlas nič nemení.

use serde::{Deserialize, Serialize};

/// Slovo s časom v ms od začiatku zvuku.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Slovo {
    #[serde(rename = "od_ms")]
    pub od: i64,
    #[serde(rename = "do_ms")]
    pub do_: i64,
    pub text: String,
    /// najnižšia istota časti slova (len niektoré modely)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub istota: Option<f32>,
}

impl Slovo {
    pub fn norma(&self) -> String {
        norma(&self.text)
    }
}

/// Slovo na porovnanie: malé písmená bez interpunkcie.
pub fn norma(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Text na slová (osamotená interpunkcia sa pripojí k predošlému slovu).
pub fn rozdel(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for s in text.split_whitespace() {
        // samotná pomlčka ostáva slovom len medzi slovami – v titulkoch patrí k predošlému
        match out.last_mut() {
            Some(p) if norma(s).is_empty() => {
                if s.chars().all(|c| matches!(c, '-' | '–' | '—')) {
                    p.push(' ');
                }
                p.push_str(s);
            }
            _ => out.push(s.to_string()),
        }
    }
    out
}

/// Vzdialenosť úprav (Levenshtein).
pub fn vzdialenost<T: PartialEq>(a: &[T], b: &[T]) -> usize {
    let mut r: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut vlavo_hore = r[0];
        r[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let n = (vlavo_hore + usize::from(x != y))
                .min(r[j] + 1)
                .min(r[j + 1] + 1);
            vlavo_hore = std::mem::replace(&mut r[j + 1], n);
        }
    }
    r[b.len()]
}

/// Podobnosť slov 0–1.
pub fn podobnost(a: &str, b: &str) -> f64 {
    if a == b {
        return 1.0;
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let n = a.len().max(b.len());
    if n == 0 {
        return 1.0;
    }
    1.0 - vzdialenost(&a, &b) as f64 / n as f64
}

/// Zarovnanie slov `b` na slová `a`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Zarovnanie {
    /// index slova z `b` pre každé slovo z `a`
    pub par: Vec<Option<usize>>,
    /// slová z `b` navyše pred každým slovom z `a` (posledné = na konci)
    pub navyse: Vec<Vec<usize>>,
}

/// Najlacnejšie zarovnanie dvoch zoznamov slov (porovnávajú sa [`norma`]).
pub fn zarovnaj(a: &[String], b: &[String]) -> Zarovnanie {
    let (n, m) = (a.len(), b.len());
    let cena: Vec<Vec<f64>> = a
        .iter()
        .map(|x| {
            b.iter()
                .map(|y| {
                    if x == y {
                        0.0
                    } else {
                        2.0 - 1.2 * podobnost(x, y)
                    }
                })
                .collect()
        })
        .collect();
    let mut d = vec![vec![0.0f64; m + 1]; n + 1];
    for (i, r) in d.iter_mut().enumerate() {
        r[0] = i as f64;
    }
    for (j, x) in d[0].iter_mut().enumerate() {
        *x = j as f64;
    }
    for i in 1..=n {
        for j in 1..=m {
            d[i][j] = (d[i - 1][j - 1] + cena[i - 1][j - 1])
                .min(d[i - 1][j] + 1.0)
                .min(d[i][j - 1] + 1.0);
        }
    }
    let mut z = Zarovnanie {
        par: vec![None; n],
        navyse: vec![vec![]; n + 1],
    };
    let (mut i, mut j) = (n, m);
    while i > 0 || j > 0 {
        if i > 0 && j > 0 && d[i][j] == d[i - 1][j - 1] + cena[i - 1][j - 1] {
            i -= 1;
            j -= 1;
            z.par[i] = Some(j);
        } else if i > 0 && d[i][j] == d[i - 1][j] + 1.0 {
            i -= 1;
        } else {
            j -= 1;
            z.navyse[i].insert(0, j);
        }
    }
    z
}

/// Nové slovo s interpunkciou a veľkým písmenom pôvodného (nové prišlo z iného modelu).
fn v_tvare(povodne: &str, nove: &str) -> String {
    let jadro = nove.trim_matches(|c: char| !c.is_alphanumeric());
    let pred: String = povodne
        .chars()
        .take_while(|c| !c.is_alphanumeric())
        .collect();
    let mut za: Vec<char> = povodne
        .chars()
        .rev()
        .take_while(|c| !c.is_alphanumeric())
        .collect();
    za.reverse();
    let velke = |s: &str| {
        s.chars()
            .find(|c| c.is_alphabetic())
            .is_some_and(char::is_uppercase)
    };
    let mut jadro = jadro.to_string();
    if velke(povodne) && !velke(&jadro) {
        let mut c = jadro.chars();
        if let Some(p) = c.next() {
            jadro = p.to_uppercase().chain(c).collect();
        }
    }
    format!("{pred}{jadro}{}", za.into_iter().collect::<String>())
}

/// Spojí prepisy: kde sa všetky `ine` (aspoň dva) zhodnú na slove inom než `hlavny`, platí ich
/// slovo; `vloz` = aj slovo, ktoré majú všetky navyše. Nič sa nevynecháva.
pub fn spoj(hlavny: &[String], ine: &[Vec<String>], vloz: bool) -> Vec<String> {
    if ine.len() < 2 {
        return hlavny.to_vec();
    }
    let h: Vec<String> = hlavny.iter().map(|s| norma(s)).collect();
    let n: Vec<Vec<String>> = ine
        .iter()
        .map(|x| x.iter().map(|s| norma(s)).collect())
        .collect();
    let z: Vec<Zarovnanie> = n.iter().map(|x| zarovnaj(&h, x)).collect();
    let mut out = vec![];
    for (i, povodne) in hlavny.iter().map(Some).chain([None]).enumerate() {
        if vloz {
            let navyse = |k: usize| z[k].navyse[i].iter().map(move |&j| (k, j));
            let prve: Vec<&String> = navyse(0).map(|(k, j)| &n[k][j]).collect();
            let zhoda = !prve.is_empty()
                && (1..ine.len())
                    .all(|k| navyse(k).map(|(k, j)| &n[k][j]).eq(prve.iter().copied()));
            if zhoda {
                out.extend(navyse(0).map(|(k, j)| ine[k][j].clone()));
            }
        }
        let Some(povodne) = povodne else { break };
        let nove = z[0].par[i].filter(|&j| {
            let s = &n[0][j];
            !s.is_empty()
                && *s != h[i]
                && (1..ine.len()).all(|k| z[k].par[i].is_some_and(|j| n[k][j] == *s))
        });
        out.push(match nove {
            Some(j) => v_tvare(povodne, &ine[0][j]),
            None => povodne.clone(),
        });
    }
    out
}

/// Od akej podobnosti slovo časového modelu dáva čas slovu hlavného modelu.
const PODOBNE: f64 = 0.5;

/// Dá slovám hlavného modelu časy: rovnaké a podobné slová ich prevezmú, slová medzi nimi si podľa
/// dĺžky rozdelia čas, ktorý medzi susedmi ostal, len v úsekoch reči `rec` (ms).
pub fn casy(text: &[String], casovy: &[Slovo], rec: &[(i64, i64)]) -> Vec<Slovo> {
    let a: Vec<String> = text.iter().map(|s| norma(s)).collect();
    let b: Vec<String> = casovy.iter().map(Slovo::norma).collect();
    let z = zarovnaj(&a, &b);
    let mut out: Vec<Slovo> = text
        .iter()
        .map(|t| Slovo {
            od: -1,
            text: t.clone(),
            ..Default::default()
        })
        .collect();
    for (i, p) in z.par.iter().enumerate() {
        if let Some(j) = p.filter(|&j| podobnost(&a[i], &b[j]) >= PODOBNE) {
            out[i].od = casovy[j].od;
            out[i].do_ = casovy[j].do_.max(casovy[j].od + 1);
        }
    }
    let (zac, kon) = (
        rec.first().map_or(0, |r| r.0),
        rec.last().map_or(0, |r| r.1),
    );
    let mut i = 0;
    while i < out.len() {
        if out[i].od >= 0 {
            i += 1;
            continue;
        }
        let k = (i..out.len())
            .find(|&k| out[k].od >= 0)
            .unwrap_or(out.len());
        let pred = if i > 0 { out[i - 1].do_ } else { zac };
        let za = if k < out.len() { out[k].od } else { kon };
        // málo miesta: požičia sa od susedov, aby slová nemali nulové trvanie
        let treba = (k - i) as i64 * 80;
        let (mut od, mut do_) = (pred, za);
        if do_ - od < treba {
            let chyba = treba - (do_ - od);
            if i > 0 {
                let p = &mut out[i - 1];
                let n = (p.do_ - chyba / 2 - 1).max(p.od + (p.do_ - p.od) / 2);
                p.do_ = n;
                od = n;
            }
            do_ = do_.max(od + 1);
            if k < out.len() {
                let p = &mut out[k];
                let n = (p.od + chyba / 2 + 1).min(p.od + (p.do_ - p.od) / 2);
                p.od = n;
                do_ = n;
            }
        }
        rozloz(&mut out[i..k], od, do_, rec);
        i = k;
    }
    // poradie musí sedieť aj po zarovnaní
    for i in 1..out.len() {
        let pred = out[i - 1].od;
        out[i].od = out[i].od.max(pred);
        out[i].do_ = out[i].do_.max(out[i].od + 1);
        let od = out[i].od;
        out[i - 1].do_ = out[i - 1].do_.min(od.max(pred + 1));
    }
    out
}

/// Rozloží slová podľa dĺžky do času od–do, ktorý je zároveň v úsekoch reči.
fn rozloz(slova: &mut [Slovo], od: i64, do_: i64, rec: &[(i64, i64)]) {
    let mut useky: Vec<(i64, i64)> = rec
        .iter()
        .map(|r| (r.0.max(od), r.1.min(do_)))
        .filter(|r| r.1 > r.0)
        .collect();
    if useky.is_empty() {
        useky.push((od, do_.max(od + 1)));
    }
    let spolu: i64 = useky.iter().map(|r| r.1 - r.0).sum();
    let vaha = |s: &Slovo| s.text.chars().count() as i64 + 1;
    let vahy: i64 = slova.iter().map(vaha).sum::<i64>().max(1);
    let kde = |x: i64| {
        let mut x = x;
        for r in &useky {
            if x <= r.1 - r.0 {
                return r.0 + x;
            }
            x -= r.1 - r.0;
        }
        useky[useky.len() - 1].1
    };
    let mut v = 0;
    for s in slova {
        s.od = kde(spolu * v / vahy);
        v += vaha(s);
        s.do_ = kde(spolu * v / vahy).max(s.od + 1);
    }
}

#[cfg(test)]
mod testy {
    use super::*;

    fn s(t: &str) -> Vec<String> {
        rozdel(t)
    }

    #[test]
    fn delenie_na_slova() {
        assert_eq!(s("Ahoj , svet – áno"), ["Ahoj,", "svet –", "áno"]);
        assert_eq!(norma("„Kľúč“,"), "kľúč");
        assert_eq!(vzdialenost(b"kitten", b"sitting"), 3);
    }

    #[test]
    fn spaja_len_zhodu_vsetkych() {
        let h = s("Ja mám pes, doma.");
        assert_eq!(
            spoj(&h, &[s("ja mám psa doma"), s("Ja mám psa doma")], false).join(" "),
            "Ja mám psa, doma."
        );
        // nezhoda ostatných, alebo len jeden ďalší model: platí hlavný
        assert_eq!(
            spoj(&h, &[s("ja mám psa doma"), s("ja mám psy doma")], true),
            h
        );
        assert_eq!(spoj(&h, &[s("ja mám psa doma")], true), h);
        // vynechané slovo ostatnými ostáva, slovo navyše len pri zhode
        assert_eq!(spoj(&h, &[s("ja mám doma"), s("ja mám doma")], true), h);
        assert_eq!(
            spoj(
                &s("ja mám doma"),
                &[s("ja mám psa doma"), s("ja mám psa doma")],
                true
            )
            .join(" "),
            "ja mám psa doma"
        );
        assert_eq!(
            spoj(
                &s("ja mám doma"),
                &[s("ja mám psa doma"), s("ja mám psa doma")],
                false
            )
            .join(" "),
            "ja mám doma"
        );
    }

    #[test]
    fn nove_slovo_ma_povodnu_interpunkciu() {
        assert_eq!(v_tvare("„Brada,", "prahe"), "„Prahe,");
        assert_eq!(v_tvare("pes.", "psa"), "psa.");
    }

    #[test]
    fn casy_zo_zarovnania() {
        let c = |od, do_, t: &str| Slovo {
            od,
            do_,
            text: t.into(),
            istota: None,
        };
        let p = [
            c(100, 400, "ahoj"),
            c(500, 900, "svte"),
            c(3000, 3300, "koniec"),
        ];
        let r = casy(
            &s("Ahoj, svet, tu je koniec."),
            &p,
            &[(0, 1500), (2800, 3500)],
        );
        assert_eq!((r[0].od, r[0].do_), (100, 400));
        assert_eq!((r[1].od, r[1].do_), (500, 900));
        // „tu je“ je v reči medzi svetom a koncom, nie v tichu 1500–2800
        assert!(r[2].od >= 900 && r[3].do_ <= 3000, "{r:?}");
        assert!(r[2].do_ <= 1500 || r[2].od >= 2800 || r[2].do_ >= 2800);
        assert_eq!(r[4].od, 3000);
        // bez časového modelu: rozloženie po reči
        let r = casy(&s("jeden dva"), &[], &[(1000, 2000)]);
        assert_eq!((r[0].od, r[1].do_), (1000, 2000));
    }

    #[test]
    fn casy_rastu_aj_bez_miesta() {
        let c = |od, do_, t: &str| Slovo {
            od,
            do_,
            text: t.into(),
            istota: None,
        };
        let r = casy(
            &s("jeden celkom nový text dva"),
            &[c(0, 200, "jeden"), c(200, 400, "dva")],
            &[(0, 400)],
        );
        for w in r.windows(2) {
            assert!(w[0].do_ <= w[1].od && w[0].od < w[0].do_, "{r:?}");
        }
    }
}
