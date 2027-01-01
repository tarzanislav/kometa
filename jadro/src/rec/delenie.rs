//! Slová s časmi → titulky: najviac 2 × 42 znakov, 20 znakov za sekundu, rezy na konci vety,
//! v pauze a za čiarkou.
//!
//! Hrubé rezy robí tento modul podľa páuz a viet. Predložky, zvratné „sa/se“, čísla s jednotkou
//! a zalomenie riadkov rieši [`Rozbor`] z prekladu titulkov (rovnaké pravidlá ako pri prekladoch,
//! bez zmeny): dostane vetu rozdelenú na hrubé titulky a vráti ich s presunutými slovami; časy sa
//! potom vezmú zo slov, ktoré v titulku naozaj sú.

use super::slova::Slovo;
use crate::media::srt::Titulok;
use crate::preklad::titulky::{Druh, Rozbor, Volby};

/// Po takej pauze začína nový titulok vždy (často hovorí niekto iný).
const PAUZA_MS: i64 = 700;
/// Po konci vety stačí kratšia pauza.
const PAUZA_VETY_MS: i64 = 250;
/// Najdlhší titulok.
const NAJDLHSI_MS: i64 = 6_000;
/// Najkratší titulok, keď je za ním voľno.
const NAJKRATSI_MS: i64 = 1_000;
/// Koľko titulok ostane po poslednom slove.
const DOZNENIE_MS: i64 = 250;
/// Odstup medzi titulkami.
const ODSTUP_MS: i64 = 80;
const RIADOK: usize = 42;
/// Menej než dva plné riadky – aby sa dalo zalomiť na dobrom mieste.
const ZNAKOV: usize = 76;

fn dlzka(s: &[Slovo]) -> usize {
    s.iter()
        .map(|x| x.text.chars().count() + 1)
        .sum::<usize>()
        .saturating_sub(1)
}

/// Skratky, po ktorých veta nekončí.
const SKRATKY: [&str; 20] = [
    "napr.", "tzv.", "resp.", "atď.", "apod.", "a pod.", "č.", "str.", "dr.", "mgr.", "ing.",
    "prof.", "sv.", "p.", "r.", "st.", "tj.", "t.j.", "tzn.", "cca.",
];

fn koniec_vety(s: &Slovo, dalsie: Option<&Slovo>) -> bool {
    let t = s.text.trim_end_matches(['"', '“', '”', '»', '\'', ')']);
    if !t.ends_with(['.', '!', '?', '…']) {
        return false;
    }
    if t.ends_with('.') {
        let m = t.to_lowercase();
        let cislo = m.trim_end_matches('.').chars().all(|c| c.is_ascii_digit());
        let velke = dalsie.is_none_or(|d| {
            d.text
                .chars()
                .find(|c| c.is_alphanumeric())
                .is_some_and(|c| c.is_uppercase() || c.is_numeric())
        });
        // „napr.“, „5. mája“, iniciála „J.“
        if SKRATKY.contains(&m.as_str()) || !velke || cislo || m.chars().count() == 2 {
            return false;
        }
    }
    true
}

/// Rozdelí dlhú vetu na `n` častí: podobne dlhé, radšej za čiarkou a v pauze.
fn rozdel_vetu(s: &[Slovo], n: usize) -> Vec<usize> {
    let spolu = dlzka(s) as f64;
    let ciel = spolu / n as f64;
    let mut sucet = vec![0usize];
    for x in s {
        sucet.push(sucet[sucet.len() - 1] + x.text.chars().count() + 1);
    }
    // najlepsie[k][i] = cena prvých i slov v k častiach
    let mut naj = vec![vec![(f64::INFINITY, 0usize); s.len() + 1]; n + 1];
    naj[0][0] = (0.0, 0);
    for k in 1..=n {
        for i in k..=s.len() {
            let bonus = if i == s.len() {
                0.0
            } else {
                let pauza = (s[i].od - s[i - 1].do_).clamp(0, 400) as f64;
                let ciarka = s[i - 1].text.ends_with([',', ';', ':', '–']);
                0.25 * pauza / 400.0 + if ciarka { 0.3 } else { 0.0 }
            };
            for j in k - 1..i {
                let d = (sucet[i] - sucet[j] - 1) as f64;
                let ms = s[i - 1].do_ - s[j].od;
                let mut c = ((d - ciel) / ciel).powi(2) - bonus;
                if d > ZNAKOV as f64 {
                    c += 5.0 + (d - ZNAKOV as f64) / 10.0;
                }
                if ms > NAJDLHSI_MS {
                    c += 2.0;
                }
                let c = naj[k - 1][j].0 + c;
                if c < naj[k][i].0 {
                    naj[k][i] = (c, j);
                }
            }
        }
    }
    let mut rezy = vec![s.len()];
    for k in (1..=n).rev() {
        rezy.push(naj[k][rezy[rezy.len() - 1]].1);
    }
    rezy.reverse();
    rezy
}

/// Veta (súvislá reč bez dlhej pauzy) na titulky: (text so zalomením, počet slov).
fn titulky_vety(s: &[Slovo], jazyk: &str) -> Vec<(String, usize)> {
    let trvanie = s[s.len() - 1].do_ - s[0].od;
    let n = dlzka(s)
        .div_ceil(ZNAKOV)
        .max((trvanie as f64 / NAJDLHSI_MS as f64).ceil() as usize)
        .min(s.len());
    // dlhé slová sa nemusia dať zalomiť – vtedy o titulok viac
    let mut t = vec![];
    for n in n..=(n + 3).min(s.len()) {
        t = rozdelena(s, n, jazyk);
        if t.iter().all(|(x, _)| v_riadkoch(x)) {
            break;
        }
    }
    t
}

fn v_riadkoch(t: &str) -> bool {
    t.lines().count() <= 2 && t.lines().all(|r| r.chars().count() <= RIADOK)
}

fn rozdelena(s: &[Slovo], n: usize, jazyk: &str) -> Vec<(String, usize)> {
    let rezy = rozdel_vetu(s, n);
    let hrube: Vec<Titulok> = rezy
        .windows(2)
        .filter(|w| w[1] > w[0])
        .map(|w| {
            let c = &s[w[0]..w[1]];
            Titulok {
                od: c[0].od,
                do_: c[c.len() - 1].do_.max(c[0].od + 1),
                text: c
                    .iter()
                    .map(|x| x.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
            }
        })
        .collect();
    let slov = |t: &str| t.split_whitespace().count();
    // `Rozbor` čistí aj značky a zátvorky – keby sa text čo i len trochu zmenil, platia hrubé rezy
    if let Some(t) = cez_rozbor(&hrube, jazyk) {
        return t
            .into_iter()
            .map(|t| (t.text.clone(), slov(&t.text)))
            .collect();
    }
    hrube
        .iter()
        .map(|t| {
            let z = cez_rozbor(std::slice::from_ref(t), jazyk)
                .and_then(|mut x| x.pop())
                .map_or_else(|| t.text.clone(), |x| x.text);
            (z, slov(&t.text))
        })
        .collect()
}

fn cez_rozbor(t: &[Titulok], jazyk: &str) -> Option<Vec<Titulok>> {
    let v = Volby {
        druh: Druh::Autor,
        // dlhšie pauzy rieši tento modul
        pauza_autor_ms: i64::MAX,
        najviac_titulkov_autor: usize::MAX,
        ..Volby::default()
    };
    let r = Rozbor::new(t, &v);
    let vety = r.vety().to_vec();
    let (out, h) = r.poskladaj(&vety, jazyk, &v).ok()?;
    let slova = |t: &[Titulok]| -> Vec<String> {
        t.iter()
            .flat_map(|x| x.text.split_whitespace())
            .map(str::to_string)
            .collect()
    };
    (slova(t) == slova(&out) && h.dlhe == 0).then_some(out)
}

/// Slovo s medzerou („svet –“) na samostatné časti: počet slov musí sedieť s textom titulku.
fn jednotlivo(slova: &[Slovo]) -> Vec<Slovo> {
    let mut out = Vec::with_capacity(slova.len());
    for s in slova {
        let casti: Vec<&str> = s.text.split_whitespace().collect();
        let n = casti.len() as i64;
        for (i, c) in casti.into_iter().enumerate() {
            let cas = |k: i64| s.od + (s.do_ - s.od) * k / n;
            out.push(Slovo {
                od: cas(i as i64),
                do_: cas(i as i64 + 1).max(cas(i as i64) + 1),
                text: c.into(),
                istota: s.istota,
            });
        }
    }
    out
}

/// Poskladá titulky zo slov celého videa.
pub fn titulky(slova: &[Slovo], jazyk: &str) -> Vec<Titulok> {
    let slova = &jednotlivo(slova)[..];
    // úseky: koniec vety alebo dlhá pauza
    let mut useky: Vec<(usize, usize)> = vec![];
    let mut zac = 0;
    for i in 0..slova.len() {
        let dalsie = slova.get(i + 1);
        let pauza = dalsie.map_or(i64::MAX, |d| d.od - slova[i].do_);
        if pauza >= PAUZA_MS || koniec_vety(&slova[i], dalsie) {
            useky.push((zac, i + 1));
            zac = i + 1;
        }
    }
    // krátke vety bez pauzy do jedného titulku
    let mut spojene: Vec<(usize, usize)> = vec![];
    for (a, b) in useky {
        if let Some(p) = spojene.last_mut() {
            let pauza = slova[a].od - slova[a - 1].do_;
            let kratke = slova[b - 1].do_ - slova[p.0].od <= NAJDLHSI_MS * 2 / 3;
            if pauza < PAUZA_VETY_MS && kratke && dlzka(&slova[p.0..b]) <= ZNAKOV {
                p.1 = b;
                continue;
            }
        }
        spojene.push((a, b));
    }
    let mut out: Vec<Titulok> = vec![];
    for (a, b) in spojene {
        let mut i = a;
        for (text, n) in titulky_vety(&slova[a..b], jazyk) {
            let c = &slova[i..i + n];
            i += n;
            out.push(Titulok {
                od: c[0].od,
                do_: c[n - 1].do_,
                text,
            });
        }
    }
    dopln_casy(&mut out);
    out
}

/// Doznenie, najkratšie trvanie a rýchlosť čítania – len do voľného miesta pred ďalším titulkom.
fn dopln_casy(t: &mut [Titulok]) {
    for i in 0..t.len() {
        let hranica = t.get(i + 1).map_or(i64::MAX, |d| d.od - ODSTUP_MS);
        let x = &mut t[i];
        let znakov = x.text.chars().filter(|c| *c != '\n').count() as i64;
        let chce = (x.do_ + DOZNENIE_MS)
            .max(x.od + NAJKRATSI_MS)
            .max(x.od + znakov * 1000 / 20);
        x.do_ = chce.min(hranica).max(x.od + 1).max(x.do_.min(hranica));
    }
}

/// Koľko titulkov sa za ich čas nedá pohodlne prečítať (viac než 20 znakov za sekundu).
pub fn prirychle(t: &[Titulok]) -> usize {
    t.iter()
        .filter(|x| x.text.chars().count() as i64 * 1000 > 21 * (x.do_ - x.od).max(1))
        .count()
}

/// Najdlhší riadok v znakoch (kontrola v skúškach a meraní).
pub fn dlhe_riadky(t: &[Titulok]) -> usize {
    t.iter()
        .filter(|x| {
            x.text.lines().count() > 2 || x.text.lines().any(|r| r.chars().count() > RIADOK)
        })
        .count()
}

#[cfg(test)]
mod testy {
    use super::*;

    /// Slová po 300 ms, po čiarke 100 ms, po „|“ v texte pauza 1 s.
    fn slova(t: &str) -> Vec<Slovo> {
        let mut od = 0;
        let mut out = vec![];
        for s in t.split_whitespace() {
            if s == "|" {
                od += 1000;
                continue;
            }
            out.push(Slovo {
                od,
                do_: od + 280,
                text: s.into(),
                istota: None,
            });
            od += 300 + if s.ends_with(',') { 100 } else { 0 };
        }
        out
    }

    fn vsetko(t: &[Titulok]) -> String {
        t.iter()
            .flat_map(|x| x.text.split_whitespace())
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn dlha_veta() {
        let text = "Keď prídete do dielne, najprv si pripravte kľúč a nádobu na olej, pretože sa motor ochladí a potom sa skrutka otáča oveľa ťažšie. Potom povoľte skrutku.";
        let s = slova(text);
        let t = titulky(&s, "sk");
        assert_eq!(vsetko(&t), text);
        assert_eq!(dlhe_riadky(&t), 0, "{t:?}");
        for x in &t {
            let p = x.text.split_whitespace().next_back().unwrap();
            assert!(!["a", "na", "do", "sa", "si"].contains(&p), "{t:?}");
            for r in x.text.lines() {
                assert!(
                    !["a", "na", "do", "sa"].contains(&r.split(' ').next_back().unwrap()),
                    "{t:?}"
                );
            }
        }
        for w in t.windows(2) {
            assert!(w[0].do_ <= w[1].od, "{t:?}");
        }
        assert_eq!(t.last().unwrap().text, "Potom povoľte skrutku.");
    }

    #[test]
    fn pauza_a_otazka_s_odpovedou() {
        let t = titulky(&slova("Kde si bol? | V obchode, mama. | tak dobre"), "sk");
        let r: Vec<&str> = t.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(r, ["Kde si bol?", "V obchode, mama.", "tak dobre"]);
        // krátky titulok ostane aspoň sekundu, keď je za ním voľno
        assert!(t.iter().all(|x| x.do_ - x.od >= NAJKRATSI_MS));
        // krátke vety bez pauzy spolu
        assert_eq!(titulky(&slova("Áno. Viem to."), "sk").len(), 1);
    }

    #[test]
    fn skratky_a_cisla_vetu_nekoncia() {
        let s = slova("Prišiel napr. Peter 5. mája s p. Novákom.");
        let n = (0..s.len())
            .filter(|&i| koniec_vety(&s[i], s.get(i + 1)))
            .count();
        assert_eq!(n, 1);
    }

    #[test]
    fn zvlastne_znaky_text_nemenia() {
        for text in ["[hudba] Tak poďme <b>na</b> to {x} a potom ešte ďalej, kým sa dá, lebo čas beží a nikto nečaká na nikoho.", ">> Áno - nie", "- Ahoj."] {
            assert_eq!(vsetko(&titulky(&slova(text), "sk")), text);
        }
        assert!(titulky(&[], "sk").is_empty());
    }

    #[test]
    fn nahodne_texty_nic_nestratia() {
        let zaklad = [
            "a",
            "sa",
            "v",
            "dielni",
            "pretože",
            "skrutka,",
            "motor",
            "je",
            "na",
            "dvore.",
            "Potom",
            "nezabudnuteľný",
            "kľúč!",
            "5",
            "km",
        ];
        let mut x = 7u64;
        for n in 1..150 {
            let mut s = vec![];
            let mut od = 0i64;
            for _ in 0..n {
                x = x
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                let r = x >> 33;
                let d = 60 + (r % 500) as i64;
                s.push(Slovo {
                    od,
                    do_: od + d,
                    text: zaklad[(r / 512) as usize % zaklad.len()].into(),
                    istota: None,
                });
                od += d
                    + 1
                    + if r.is_multiple_of(11) {
                        900
                    } else {
                        (r % 90) as i64
                    };
            }
            let t = titulky(&s, "sk");
            assert_eq!(
                vsetko(&t),
                s.iter()
                    .map(|x| x.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            assert_eq!(dlhe_riadky(&t), 0);
            for w in t.windows(2) {
                assert!(w[0].od < w[0].do_ && w[0].do_ <= w[1].od, "{w:?}");
            }
        }
    }
}
