//! Delenie textu na vety – model prekladá vetu po vete – s tým, čo je medzi nimi (medzery, konce
//! riadkov), aby preklad zachoval rozloženie. Veta končí znakom . ! ? alebo … (a zatváracími
//! úvodzovkami či zátvorkami) pred medzerou a veľkým písmenom, číslicou alebo otváracou úvodzovkou;
//! nie po skratke (Mr., Dr., napr., ул., т.е. …) ani po iniciále („J. K.“). Každý koniec riadka končí
//! vetu. Prepis `Segmenter` z IRIS 0.6.2 vrátane ruských skratiek; znaky sa posudzujú ako v .NET
//! (jednotky UTF-16), takže delenie je rovnaké aj pri zriedkavých znakoch.

use std::collections::HashSet;
use std::sync::OnceLock;

use super::znaky::{CISLICE, PISMENA};

/// Úsek textu: veta na preklad, alebo to, čo je medzi vetami (medzery, konce riadkov) a ostáva.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Usek {
    pub text: String,
    pub veta: bool,
}

/// Skratky, po ktorých veľké písmeno nezačína novú vetu („Mr. Hale“, „napr. Film“, „ул. Ленина“).
const SKRATKY: &[&str] = &[
    // angličtina
    "mr",
    "mrs",
    "ms",
    "dr",
    "prof",
    "st",
    "jr",
    "sr",
    "vs",
    "e.g",
    "i.e",
    "u.s",
    "u.k",
    "u.n",
    "inc",
    "ltd",
    "corp",
    "dept",
    "gen",
    "gov",
    "sen",
    "rep",
    "sgt",
    "capt",
    "lt",
    "col",
    "mt",
    "a.m",
    "p.m",
    // čeština a slovenčina
    "např",
    "napr",
    "tzv",
    "resp",
    "tj",
    "t.j",
    "mj",
    "pozn",
    "příp",
    "prip",
    "ing",
    "mgr",
    "bc",
    "doc",
    "phdr",
    "mudr",
    "judr",
    "rndr",
    "sv",
    "ul",
    "nám",
    // ruština: tituly a miesta pred menom, „t. j.“, „napr.“; nie „им.“ (aj „im“), „и др.“, „и пр.“
    "ул",
    "просп",
    "пр-т",
    "пер",
    "пл",
    "наб",
    "бул",
    "пос",
    "дер",
    "оз",
    "св",
    "гр",
    "г-н",
    "г-жа",
    "д-р",
    "проф",
    "акад",
    "доц",
    "тов",
    "ген",
    "полк",
    "адм",
    "т.е",
    "т.к",
    "т.н",
    "напр",
];

/// Skratky pred číslom („No. 5“, „č. 7“, „янв. 12“); pred slovom končia vetu.
const SKRATKY_PRED_CISLOM: &[&str] = &[
    "no", "nos", "vol", "fig", "est", "approx", "jan", "feb", "mar", "apr", "jun", "jul", "aug",
    "sep", "sept", "oct", "nov", "dec", "p", "pp", "ch", "č", "čís", "str", "obr", "kap", "tab",
    "tel", "min", "max", // ruština
    "янв", "фев", "февр", "апр", "авг", "сен", "сент", "окт", "ноя", "нояб", "дек", "стр", "гл",
    "рис", "табл", "см", "ст", "п", "пп", "кв", "корп", "тел", "доб", "мин", "макс", "ок", "прим",
    "руб", "тыс",
];

/// „a tak ďalej“, „a podobne“: pred veľkým písmenom končia vetu, hoci krátke slová s bodkami nie.
const KONCE: &[&str] = &["т.д", "т.п"];

const ZATVARACIE: &[char] = &['"', '\'', '\u{201D}', '\u{2019}', '\u{BB}', ')', ']'];
const OTVARACIE: &[char] = &['"', '\'', '\u{201C}', '\u{2018}', '\u{AB}', '(', '['];

/// Úseky textu; spojené za sebou dajú presne pôvodný text.
pub fn rozdel(text: &str) -> Vec<Usek> {
    let znaky: Vec<char> = text.chars().collect();
    let mut bajty = Vec::with_capacity(znaky.len() + 1);
    bajty.extend(text.char_indices().map(|(i, _)| i));
    bajty.push(text.len());
    let cast = |od: usize, po: usize| text[bajty[od]..bajty[po]].to_string();

    let mut useky = Vec::new();
    let mut i = 0;
    while i < znaky.len() {
        // medzi vetami: medzery
        let zaciatok = i;
        while i < znaky.len() && medzera(znaky[i]) {
            i += 1;
        }
        if i > zaciatok {
            useky.push(Usek {
                text: cast(zaciatok, i),
                veta: false,
            });
        }
        if i == znaky.len() {
            break;
        }
        // veta: po jej koniec, koniec riadka alebo koniec textu
        let koniec = koniec_vety(&znaky, i);
        useky.push(Usek {
            text: cast(i, koniec),
            veta: true,
        });
        i = koniec;
    }
    useky
}

/// Vety textu (bez toho, čo je medzi nimi).
pub fn vety(text: &str) -> Vec<String> {
    rozdel(text)
        .into_iter()
        .filter(|u| u.veta)
        .map(|u| u.text)
        .collect()
}

/// Dá preložené vety na miesto viet úsekov. Chýbajúci preklad nahradí pôvodná veta.
pub fn spoj<S: AsRef<str>>(useky: &[Usek], preklady: &[S]) -> String {
    let mut text = String::new();
    let mut preklady = preklady.iter();
    for usek in useky {
        let preklad = if usek.veta { preklady.next() } else { None };
        text.push_str(preklad.map_or(usek.text.as_str(), AsRef::as_ref));
    }
    text
}

/// Index hneď za vetou, ktorá začína na `zaciatok` (bez medzier na konci).
fn koniec_vety(z: &[char], zaciatok: usize) -> usize {
    let mut i = zaciatok;
    while i < z.len() {
        let c = z[i];
        if c == '\n' || c == '\r' {
            return orez_koniec(z, zaciatok, i);
        }
        if ukoncuje(c) {
            let mut stop = i + 1;
            while stop < z.len() && (ukoncuje(z[stop]) || ZATVARACIE.contains(&z[stop])) {
                stop += 1;
            }
            if stop == z.len() {
                return stop;
            }
            if medzera(z[stop]) {
                if let Some(dalsi) = zacina_vetu(z, stop) {
                    if !(c == '.' && skratka(z, zaciatok, i, dalsi)) {
                        return stop;
                    }
                }
            }
            i = stop;
            continue;
        }
        i += 1;
    }
    orez_koniec(z, zaciatok, z.len())
}

fn ukoncuje(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '\u{2026}')
}

fn orez_koniec(z: &[char], zaciatok: usize, mut koniec: usize) -> usize {
    while koniec > zaciatok && medzera(z[koniec - 1]) {
        koniec -= 1;
    }
    koniec
}

/// Po medzerách príde veľké písmeno alebo niečo, čo nie je písmeno (číslica, úvodzovka, zátvorka),
/// alebo koniec textu či riadka. Vráti znak, ktorý príde ('\0' na konci), alebo nič, keď veta nezačína.
fn zacina_vetu(z: &[char], mut i: usize) -> Option<char> {
    while i < z.len() && medzera(z[i]) {
        if z[i] == '\n' || z[i] == '\r' {
            return Some('\0');
        }
        i += 1;
    }
    let Some(&dalsi) = z.get(i) else {
        return Some('\0');
    };
    (velke(dalsi) || (!pismeno(dalsi) && !matches!(dalsi, ',' | ';' | ':'))).then_some(dalsi)
}

/// Slovo pred bodkou na `bodka` je skratka alebo iniciála („J. K.“).
fn skratka(z: &[char], zaciatok: usize, bodka: usize, dalsi: char) -> bool {
    let mut w = bodka;
    while w > zaciatok && !medzera(z[w - 1]) && !OTVARACIE.contains(&z[w - 1]) {
        w -= 1;
    }
    let slovo = &z[w..bodka];
    let velkymi: String = slovo.iter().map(|&c| velke_pismeno(c)).collect();
    if mnozina(&KONCE_VELKYMI, KONCE).contains(&velkymi) {
        return false;
    }
    let dlzka_utf16: usize = slovo.iter().map(|c| c.len_utf16()).sum();
    (dlzka_utf16 == 1 && pismeno(slovo[0]))
        || mnozina(&SKRATKY_VELKYMI, SKRATKY).contains(&velkymi)
        || (mnozina(&PRED_CISLOM_VELKYMI, SKRATKY_PRED_CISLOM).contains(&velkymi) && cislica(dalsi))
        || (dlzka_utf16 <= 4
            && slovo.contains(&'.')
            && slovo.iter().filter(|&&c| pismeno(c)).count() <= 3)
}

static SKRATKY_VELKYMI: OnceLock<HashSet<String>> = OnceLock::new();
static PRED_CISLOM_VELKYMI: OnceLock<HashSet<String>> = OnceLock::new();
static KONCE_VELKYMI: OnceLock<HashSet<String>> = OnceLock::new();

/// Zoznam ako množina veľkými písmenami (porovnanie bez ohľadu na veľkosť ako `OrdinalIgnoreCase`).
fn mnozina<'a>(bunka: &'a OnceLock<HashSet<String>>, zoznam: &[&str]) -> &'a HashSet<String> {
    bunka.get_or_init(|| {
        zoznam
            .iter()
            .map(|s| s.chars().map(velke_pismeno).collect())
            .collect()
    })
}

/// Veľké písmeno ako pri `OrdinalIgnoreCase` v .NET: jednoduché mapovanie znaku na znak; „ı“ a „ſ“
/// ostávajú (v .NET sa nerovnajú „i“ a „s“), znaky s viacznakovým veľkým tvarom tiež.
fn velke_pismeno(c: char) -> char {
    if c == '\u{131}' || c == '\u{17F}' {
        return c;
    }
    let mut velke = c.to_uppercase();
    match (velke.next(), velke.next()) {
        (Some(v), None) => v,
        _ => c,
    }
}

// Triedy znakov ako `char` v .NET (jednotka UTF-16): znak mimo BMP sú dve náhradné jednotky,
// ktoré nie sú medzerou, písmenom ani číslicou.

/// `char.IsWhiteSpace` – vlastnosť Unicode White_Space (všetky také znaky sú v BMP).
fn medzera(c: char) -> bool {
    c.is_whitespace()
}

/// `char.IsUpper` – kategória Lu: písmeno s vlastnosťou Uppercase (Other_Uppercase nie sú písmená).
/// Cez tabuľku písmen z .NET, aby novšie Unicode v Ruste nepridalo znaky, ktoré .NET 10 ešte nepozná.
fn velke(c: char) -> bool {
    pismeno(c) && c.is_uppercase()
}

/// `char.IsLetter` – kategórie Lu, Ll, Lt, Lm, Lo.
fn pismeno(c: char) -> bool {
    v_tabulke(PISMENA, c)
}

/// `char.IsDigit` – kategória Nd.
fn cislica(c: char) -> bool {
    v_tabulke(CISLICE, c)
}

fn v_tabulke(tabulka: &[(u16, u16)], c: char) -> bool {
    let Ok(c) = u16::try_from(u32::from(c)) else {
        return false;
    };
    tabulka
        .binary_search_by(|&(od, po)| {
            if po < c {
                std::cmp::Ordering::Less
            } else if od > c {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

#[cfg(test)]
pub(super) mod pre_skusky {
    //! Triedy znakov pre skúšku zhody s .NET.
    pub fn medzera(c: char) -> bool {
        super::medzera(c)
    }
    pub fn velke(c: char) -> bool {
        super::velke(c)
    }
    pub fn pismeno(c: char) -> bool {
        super::pismeno(c)
    }
    pub fn cislica(c: char) -> bool {
        super::cislica(c)
    }
    pub fn rovnake_bez_velkosti(a: &str, b: &str) -> bool {
        a.chars().count() == b.chars().count()
            && a.chars()
                .zip(b.chars())
                .all(|(x, y)| super::velke_pismeno(x) == super::velke_pismeno(y))
    }
}
