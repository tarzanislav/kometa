//! Porovnanie starého a nového strojového prekladu titulkov – čistá logika bez súborov a modelov.
//!
//! Kometa neposudzuje, ktorá veta je krajšia (to meria projekt IRIS). Nový preklad platí; stráži sa
//! len to, čo sa dá spoznať spoľahlivo – **zjavné chyby** ([`skontroluj`]): chýbajúci preklad,
//! azbuka, chýbajúce alebo zmenené číslo, stratený zápor, slová dokola, nápadná dĺžka. Keď nový
//! preklad kontrolou neprejde a starý áno, ostane na tom mieste starý.
//!
//! **Titulky nie sú vety**: veta ide často cez viac titulkov a starý a nový preklad ju medzi ne
//! delia inde. Preto sa nevymieňajú jednotlivé titulky, ale celé **úseky** ([`useky`]) medzi dvoma
//! miestami, kde v origináli končí veta (alebo je pauza) a kde žiadny titulok originálu, starého ani
//! nového prekladu neprechádza cez rez. Z každého úseku sa vezme buď celý nový, alebo celý starý
//! text – nikdy nie zmes, ktorá by slová zdvojila alebo vynechala. Kde sa rez spoľahlivo nájsť
//! nedá, úseky sa spoja; v príliš dlhom úseku ostáva vždy nový preklad (len s upozornením).
//!
//! Kontroly sú naschvál zhovievavé: radšej chybu prehliadnuť než robiť poplach. Aj falošný poplach
//! však znamená len to, že na mieste ostane doterajší (celý) text.

use crate::jazyk::zaklad;
use crate::media::srt::Titulok;
use crate::preklad::titulky::{Rozbor, Volby};
use crate::preklad::vety;
use std::fmt;
use std::ops::Range;

/// O koľko ms môže titulok presahovať cez rez (zaokrúhlenie časov v MP4 a pod.).
const TOLERANCIA_MS: i64 = 60;
/// Úsek s viac titulkami originálu je pridlhý na to, aby sa celý vracal k starému prekladu.
const NAJVIAC_TITULKOV: usize = 10;

// ---------------------------------------------------------------------------------------------
// Úseky
// ---------------------------------------------------------------------------------------------

/// Úsek titulkov: rozsahy indexov v origináli, v starom a v novom preklade.
#[derive(Clone, Debug, PartialEq)]
pub struct Usek {
    pub original: Range<usize>,
    pub stary: Range<usize>,
    pub novy: Range<usize>,
}

/// Text titulku očistený rovnako ako pred prekladom (bez značiek a poznámok v zátvorkách).
fn ocisteny(t: &Titulok) -> String {
    Rozbor::new(std::slice::from_ref(t), &Volby::default())
        .vety()
        .join(" ")
}

/// Titulok začína novú reč: pomlčka dialógu alebo „>>“.
fn nova_rec(t: &Titulok) -> bool {
    t.text.lines().any(|r| {
        let mut z = r.trim_start().chars();
        match z.next() {
            Some('-' | '\u{2013}' | '\u{2014}') => {
                z.next().is_some_and(|c| c == ' ' || c.is_alphabetic())
            }
            Some('>') => z.next() == Some('>'),
            _ => false,
        }
    })
}

/// Končí veta presne medzi textami `a` a `b`? Rovnaké delenie viet ako pri preklade.
fn veta_konci(a: &str, b: &str) -> bool {
    let spolu = format!("{a} {b}");
    let mut poz = 0;
    for u in vety::rozdel(&spolu) {
        if u.veta && poz == a.len() + 1 {
            return true;
        }
        poz += u.text.len();
    }
    false
}

/// Prechádza niektorý titulok cez čas `cas`?
fn prechadza(t: &[Titulok], cas: i64) -> bool {
    let k = t.partition_point(|x| x.od < cas - TOLERANCIA_MS);
    // titulky sú zoradené podľa začiatku; presah môže mať aj skorší než posledný
    t[k.saturating_sub(3)..k]
        .iter()
        .any(|x| x.do_ > cas + TOLERANCIA_MS)
}

/// Končí aj v staršom preklade veta presne pri čase `cas`? Mohol pôvodné vety deliť inak (napr.
/// „vitamín C. Potom“ vzal ako jednu) – slovo by potom na hranici chýbalo alebo bolo dvakrát. Nový
/// preklad delí vety rovnako ako tento modul, jeho sa to netýka.
fn stary_konci(t: &[Titulok], cas: i64) -> bool {
    let k = t.partition_point(|x| x.od < cas - TOLERANCIA_MS);
    let pred = t[..k].iter().rev().find(|x| !x.text.trim().is_empty());
    let po = t[k..].iter().find(|x| !x.text.trim().is_empty());
    match (pred, po) {
        (Some(a), Some(b)) => {
            nova_rec(b)
                || veta_konci(
                    &text(std::slice::from_ref(a)),
                    &text(std::slice::from_ref(b)),
                )
        }
        _ => true,
    }
}

/// Rozdelí titulky na úseky, ktoré sa dajú vymeniť nezávisle od seba. Zoznamy musia byť zoradené
/// podľa začiatku ([`zoradene`]). Úseky idú za sebou a spolu pokryjú všetky titulky.
pub fn useky(original: &[Titulok], stary: &[Titulok], novy: &[Titulok]) -> Vec<Usek> {
    // titulky s rečou (poznámky „[hudba]“ sa neprekladajú a vetu neprerušia)
    let rec: Vec<(usize, String)> = original
        .iter()
        .enumerate()
        .map(|(i, t)| (i, ocisteny(t)))
        .filter(|(_, t)| !t.is_empty())
        .collect();
    let s_koncom = rec
        .iter()
        .filter(|(_, t)| t.contains(['.', '!', '?', '\u{2026}']))
        .count();
    // titulky autora majú interpunkciu; okolo hranice 30 %, od ktorej tak prekladač titulky berie,
    // sa neverí ani jednému spôsobu a platia len dlhé pauzy
    let autor = s_koncom * 100 >= rec.len() * 35;
    let automaticke = s_koncom * 100 < rec.len() * 25;
    let v = Volby::default();
    let mut rezy: Vec<i64> = vec![];
    for w in rec.windows(2) {
        let ((i, a), (j, b)) = (&w[0], &w[1]);
        let (ta, tb) = (&original[*i], &original[*j]);
        let pauza = tb.od - ta.do_;
        let cas = tb.od;
        // cez pauzu prekladač vetu nikdy nespája; inde musí veta končiť aj v staršom preklade
        let koniec = pauza >= v.pauza_autor_ms
            || (automaticke && pauza >= v.pauza_ms.max(600))
            || (autor
                && (nova_rec(ta) || nova_rec(tb) || veta_konci(a, b))
                && stary_konci(stary, cas));
        if koniec && !prechadza(original, cas) && !prechadza(stary, cas) && !prechadza(novy, cas) {
            rezy.push(cas);
        }
    }
    let po = |t: &[Titulok], cas: i64| t.partition_point(|x| x.od < cas - TOLERANCIA_MS);
    let mut out = vec![];
    let mut od = (0, 0, 0);
    for cas in rezy.into_iter().map(Some).chain(std::iter::once(None)) {
        let do_ = match cas {
            Some(c) => (po(original, c), po(stary, c), po(novy, c)),
            None => (original.len(), stary.len(), novy.len()),
        };
        if do_ != od {
            out.push(Usek {
                original: od.0..do_.0,
                stary: od.1..do_.1,
                novy: od.2..do_.2,
            });
        }
        od = do_;
    }
    out
}

/// Najviac titulkov, ktoré prekladač berie ako jednu vetu autora ([`Volby::najviac_titulkov_autor`]) –
/// ďalej sa posun slov medzi úsekmi dostať nemôže.
const DOSAH_VETY: usize = 5;

/// Pri ktorých úsekoch nie je isté, že starý text je preklad práve ich viet: počet viet sa líši od
/// originálu a rozdiel sa ešte nevyrovnal (starý preklad mohol celú vetu posunúť do susedného
/// úseku). V takom úseku sa starý text nenecháva.
fn neiste(original: &[Titulok], stary: &[Titulok], u: &[Usek]) -> Vec<bool> {
    let viet = |t: &str| vety::vety(t).len() as i64;
    let (mut rozdiel, mut od_zmeny) = (0i64, 0usize);
    let mut out = Vec::with_capacity(u.len());
    for (k, x) in u.iter().enumerate() {
        let o = &original[x.original.clone()];
        let pauza = k > 0
            && o.first()
                .zip(original[u[k - 1].original.clone()].last())
                .is_some_and(|(b, a)| b.od - a.do_ >= Volby::default().pauza_autor_ms);
        if pauza || od_zmeny > DOSAH_VETY {
            rozdiel = 0;
        }
        let povodny: Vec<String> = o.iter().map(ocisteny).collect();
        let zmena = viet(&text(&stary[x.stary.clone()])) - viet(povodny.join(" ").trim());
        let pred = rozdiel;
        rozdiel += zmena;
        od_zmeny = if zmena != 0 { 0 } else { od_zmeny + o.len() };
        out.push(pred != 0 || rozdiel != 0 || zmena != 0);
    }
    out
}

/// Titulky zoradené podľa začiatku.
pub fn zoradene(mut t: Vec<Titulok>) -> Vec<Titulok> {
    t.sort_by_key(|x| x.od);
    t
}

/// Text titulkov za sebou, na jednom riadku.
pub fn text(t: &[Titulok]) -> String {
    t.iter()
        .flat_map(|x| x.text.split_whitespace())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Rovnaké titulky: text aj riadky presne, časy na 60 ms.
fn rovnake(a: &[Titulok], b: &[Titulok]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.text.trim() == b.text.trim()
                && (a.od - b.od).abs() <= TOLERANCIA_MS
                && (a.do_ - b.do_).abs() <= TOLERANCIA_MS
        })
}

// ---------------------------------------------------------------------------------------------
// Zjavné chyby
// ---------------------------------------------------------------------------------------------

/// Zjavná chyba prekladu.
#[derive(Clone, Debug, PartialEq)]
pub enum Chyba {
    Prazdny,
    Azbuka,
    /// číslo z originálu, ktoré v preklade nie je
    Cislo(String),
    Zapor,
    Opakovanie,
    Kratky,
    Dlhy,
}

impl fmt::Display for Chyba {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Chyba::Prazdny => f.write_str("preklad chýba"),
            Chyba::Azbuka => f.write_str("ostala azbuka"),
            Chyba::Cislo(c) => write!(f, "chýba alebo nesedí číslo {c}"),
            Chyba::Zapor => f.write_str("možno sa stratil zápor"),
            Chyba::Opakovanie => f.write_str("slová sa opakujú dokola"),
            Chyba::Kratky => f.write_str("nápadne krátky preklad"),
            Chyba::Dlhy => f.write_str("nápadne dlhý preklad"),
        }
    }
}

/// Skontroluje preklad úseku. `original` je očistený text originálu, jazyky sú základné kódy.
pub fn skontroluj(original: &str, preklad: &str, z: &str, do_: &str) -> Vec<Chyba> {
    let pismen = |t: &str| t.chars().filter(|c| c.is_alphanumeric()).count();
    let (o, p) = (pismen(original), pismen(preklad));
    if o == 0 {
        return vec![];
    }
    if p == 0 {
        return vec![Chyba::Prazdny];
    }
    let mut chyby = vec![];
    if latinka(do_) && slova(preklad).iter().any(|s| je_azbuka(s)) {
        chyby.push(Chyba::Azbuka);
    }
    if let Some(c) = chybajuce_cislo(original, preklad, do_) {
        chyby.push(Chyba::Cislo(c));
    }
    if z == "ru" && strateny_zapor(original, preklad, do_) {
        chyby.push(Chyba::Zapor);
    }
    let (ro, rp) = (opakovanie(original), opakovanie(preklad));
    if rp.0 >= 4 && rp.0 > ro.0 || rp.1 >= 3 && rp.1 > ro.1 {
        chyby.push(Chyba::Opakovanie);
    }
    if o >= 25 && p * 100 < o * 35 {
        chyby.push(Chyba::Kratky);
    } else if p >= 60 && p * 10 > o * 30 {
        chyby.push(Chyba::Dlhy);
    }
    chyby
}

/// Jazyky, do ktorých Kometa prekladá, sa píšu latinkou.
fn latinka(kod: &str) -> bool {
    crate::jazyk::podla_kodu(kod).is_some_and(|j| j.pismo == crate::jazyk::Pismo::Latinka)
}

/// Slová malými písmenami (aj čísla), bez interpunkcie okolo; „ё“ ako „е“.
fn slova(t: &str) -> Vec<String> {
    t.to_lowercase()
        .replace('ё', "е")
        .replace('\u{2019}', "'")
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .map(|s| s.trim_matches('\'').to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Slovo s azbukou – aspoň dve písmená (jedno písmeno môže byť zámer: „písmeno Ы“).
fn je_azbuka(s: &str) -> bool {
    s.chars()
        .filter(|c| ('\u{0400}'..='\u{04FF}').contains(c))
        .count()
        >= 2
}

fn zacina(s: &str, zaciatky: &[&str]) -> bool {
    zaciatky.iter().any(|z| s.starts_with(z))
}

// --- čísla ---

/// Číslo v texte: spojené („1 000 000“ → „1000000“) a jeho časti („10:30“ → 10, 30).
#[derive(Debug, PartialEq)]
struct Cislo {
    spolu: String,
    casti: Vec<String>,
    zapis: String,
}

/// Čísla v texte. Skupiny po troch čísliciach za oddeľovačom (medzera, bodka, čiarka) patria
/// k jednému číslu; oddeľovač bez medzery („3,5“, „10:30“, „1941-1945“) spája časti zápisu.
fn cisla(t: &str) -> Vec<Cislo> {
    let z: Vec<char> = t.chars().collect();
    let beh = |i: usize| {
        z[i..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
    };
    let mut out = vec![];
    let mut i = 0;
    while i < z.len() {
        if !z[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let zaciatok = i;
        let mut casti = vec![beh(i)];
        i += casti[0].len();
        while i + 1 < z.len() && z[i + 1].is_ascii_digit() {
            let dalsia = beh(i + 1);
            let medzera = matches!(z[i], ' ' | '\u{a0}' | '\u{202f}' | '\u{2009}');
            let tisice = dalsia.len() == 3 && casti[0].len() <= 3;
            if !(matches!(z[i], '.' | ',' | ':') || medzera && tisice) {
                break;
            }
            i += 1 + dalsia.len();
            casti.push(dalsia);
        }
        out.push(Cislo {
            spolu: casti.concat(),
            zapis: z[zaciatok..i].iter().collect(),
            casti,
        });
    }
    out
}

/// Slovo, ktorým sa dá povedať malé číslo alebo násobok („päť“, „prvý“, „dvakrát“, „nineties“).
fn cislo_slovom(s: &str, do_: &str) -> bool {
    if do_ == "en" {
        return ["one", "two", "ten", "six", "pair", "noon", "o'clock"].contains(&s)
            || s.ends_with("teen")
            || zacina(
                s,
                &[
                    "zero", "once", "first", "single", "twic", "second", "doubl", "both", "couple",
                    "half", "halv", "three", "third", "thirt", "tripl", "four", "fort", "quart",
                    "five", "fift", "sixt", "seven", "eight", "nine", "ninth", "tens", "tenth",
                    "eleven", "twel", "twent", "dozen", "decad", "midnig",
                ],
            )
            || velke_slovom(s, do_);
    }
    ["raz", "pol", "půl", "pár"].contains(&s)
        || s.ends_with("krát")
        || zacina(
            s,
            &[
                "nul", "jedn", "jeden", "jedin", "prvn", "prvý", "prvá", "prvé", "prvo", "prvej",
                "dva", "dve", "dvě", "dvo", "druh", "oba", "obe", "obě", "oboj", "obid", "tři",
                "tri", "troj", "treť", "tret", "třet", "třic", "čtyř", "čtvr", "štvr", "štyr",
                "pět", "patnác", "pades", "pát", "päť", "pätn", "päťd", "piat", "šest", "šesť",
                "šies", "šede", "sedm", "sedem", "sied", "osm", "osem", "ôsm", "devět", "deväť",
                "deviat", "devat", "devát", "devad", "desať", "desat", "desia", "desát", "deset",
                "desít", "půld", "polovi", "poldru", "tucet", "tucty", "násob",
            ],
        )
        || velke_slovom(s, do_)
}

/// Slovo pre číslo od sto („dvesto“, „tisíce“, „million“).
fn velke_slovom(s: &str, do_: &str) -> bool {
    if do_ == "en" {
        return s == "grand" || zacina(s, &["hundred", "thousand", "million", "billion"]);
    }
    ["sto", "sta", "stě", "set", "stom"].contains(&s)
        || zacina(s, &["stov", "stot", "stok", "milió", "milion", "miliar"])
        || s.contains("tisíc")
        || s.contains("tisic")
        || s.ends_with("sto")
            && zacina(
                s,
                &[
                    "dve", "tri", "štyri", "päť", "šesť", "sedem", "osem", "deväť",
                ],
            )
}

/// Názvy mesiacov (dátum „5.12.“ → „5. prosince“, „December 5“).
const MESIACE: [&str; 34] = [
    "led", "úno", "bře", "dub", "kvě", "červ", "srp", "září", "řík", "říj", "list", "pros", "jan",
    "feb", "mar", "apr", "máj", "jún", "júl", "aug", "sept", "okt", "nov", "dec", "may", "june",
    "july", "oct", "sep", "júna", "júla", "mája", "jun", "jul",
];

/// Číslo z originálu, ktoré v preklade nie je ani číslicami, ani slovom.
fn chybajuce_cislo(original: &str, preklad: &str, do_: &str) -> Option<String> {
    let povodne = cisla(original);
    if povodne.is_empty() {
        return None;
    }
    let nove = cisla(preklad);
    let w = slova(preklad);
    let slovom = w.iter().any(|s| cislo_slovom(s, do_));
    let velke = w.iter().any(|s| velke_slovom(s, do_));
    let mesiac = w.iter().any(|s| zacina(s, &MESIACE));
    let bez_nul = |s: &str| {
        let t = s.trim_start_matches('0');
        if t.is_empty() { "0" } else { t }.to_string()
    };
    let ma = |c: &str| {
        let c = bez_nul(c);
        nove.iter().any(|n| {
            n.casti
                .iter()
                .chain(std::iter::once(&n.spolu))
                .map(|x| bez_nul(x))
                .any(|x| {
                    // „в 41-м“ ↔ „1941“
                    x == c
                        || c.len() == 2 && x.len() == 4 && x.ends_with(&c)
                        || x.len() == 2 && c.len() == 4 && c.ends_with(&x)
                })
        })
    };
    let cast_sedi = |c: &str| {
        let n: u64 = c.parse().unwrap_or(u64::MAX);
        ma(c)
            || (n <= 100 && slovom)
            || (n > 100 && velke)
            || ((1..=12).contains(&n) && mesiac)
            // 15:00 → 3 p.m.
            || (do_ == "en" && (13..=23).contains(&n) && ma(&(n - 12).to_string()))
            // „,00“ a „:00“ sa v preklade často vynechá
            || (n == 0 && c.len() > 1)
    };
    povodne
        .iter()
        .find(|c| !(ma(&c.spolu) || c.casti.iter().all(|x| cast_sedi(x))))
        .map(|c| c.zapis.clone())
}

// --- zápor ---

/// Slová, ktoré v ruštine jasne popierajú.
const ZAPORY_RU: [&str; 21] = [
    "не",
    "нет",
    "нету",
    "ни",
    "никогда",
    "нельзя",
    "невозможно",
    "никто",
    "никого",
    "никому",
    "ничего",
    "ничто",
    "нигде",
    "никуда",
    "никак",
    "никакой",
    "никакая",
    "никакое",
    "никакие",
    "никаких",
    "никакого",
];

/// Slovné spojenia, pri ktorých preklad zápor mať nemusí („не только“, „чуть не“, „не забудь“…).
const BEZ_ZAPORU_RU: [&str; 47] = [
    "не только",
    "не раз",
    "не один",
    "не одна",
    "не одно",
    "не просто",
    "чуть не",
    "чуть ли",
    "едва не",
    "пока не",
    "не менее",
    "не более",
    "не меньше",
    "не больше",
    "не позднее",
    "не позже",
    "не раньше",
    "не успе",
    "не хуже",
    "не что ин",
    "не кто ин",
    "ли",
    "почему бы",
    "не бы",
    "не был бы",
    "не забу",
    "не забы",
    "не волну",
    "не беспоко",
    "не пережив",
    "не молч",
    "не спеш",
    "не отста",
    "да нет",
    "нет нет",
    "разве",
    "не против",
    "не мешало",
    "не помеш",
    "не зря",
    "не дай",
    "не за что",
    "ничего страш",
    "ничего себе",
    "ничего так",
    "так не",
    "как бы ни",
];

fn strateny_zapor(original: &str, preklad: &str, do_: &str) -> bool {
    // otázka („Не хотите чаю?“) sa často prekladá bez záporu
    if original.contains('?') {
        return false;
    }
    let o = slova(original);
    if !o.iter().any(|s| ZAPORY_RU.contains(&s.as_str())) {
        return false;
    }
    let veta = format!(" {}", o.join(" "));
    if BEZ_ZAPORU_RU
        .iter()
        .any(|x| veta.contains(&format!(" {x}")))
    {
        return false;
    }
    let p = slova(preklad);
    !match do_ {
        "cs" | "sk" => p.iter().any(|s| zapor_cs_sk(s)),
        "en" => p.iter().any(|s| zapor_en(s)),
        _ => true,
    }
}

fn zapor_cs_sk(s: &str) -> bool {
    // slová na „ne-“ a „ni-“, ktoré zápor nie sú
    if ["nebo", "než", "nech", "nebe", "nebi", "neba"].contains(&s)
        || zacina(
            s,
            &[
                "nežli", "nechť", "nebes", "neděl", "nedeľ", "nedel", "niek", "nieč", "nejak",
                "neskôr", "neskor",
            ],
        )
    {
        return false;
    }
    // „nejlepší“ zápor nie je, „nejsem“, „nejde“ áno
    if s.starts_with("nej") {
        return zacina(
            s,
            &["nejs", "nejd", "nejed", "nejez", "nejí", "nejis", "nejev"],
        );
    }
    zacina(
        s,
        &[
            "ne", "ni", "žiad", "žád", "bez", "ani", "zak", "zabr", "odmie", "odmí", "málo",
            "sotv", "stěží", "ťažko", "těžko", "vyhn", "vylúč", "vylouč", "chýb", "chyb",
            "postrád", "mimo", "marn", "prest", "přest", "stop", "dosť", "dost", "pozor",
        ],
    )
}

fn zapor_en(s: &str) -> bool {
    s.ends_with("n't")
        || s.ends_with("less")
        || (s.len() > 4 && s.starts_with("un"))
        || [
            "not", "no", "never", "none", "nobody", "nothing", "nor", "neither", "without",
            "cannot", "nowhere", "hardly", "barely", "stop", "but", "only", "cant", "dont", "nope",
        ]
        .contains(&s)
        || zacina(
            s,
            &[
                "avoid", "refus", "fail", "lack", "impossib", "forbid", "prohib", "miss", "enough",
                "careful",
            ],
        )
}

// --- opakovanie ---

/// Najviac opakovaní za sebou: (toho istého slova, tej istej skupiny 2 – 6 slov).
fn opakovanie(t: &str) -> (usize, usize) {
    let w = slova(t);
    let mut naj = (1, 1);
    for n in 1..=6usize {
        let mut i = 0;
        while i + 2 * n <= w.len() {
            let mut k = 1;
            while i + (k + 1) * n <= w.len() && w[i..i + n] == w[i + k * n..i + (k + 1) * n] {
                k += 1;
            }
            if n == 1 {
                naj.0 = naj.0.max(k);
            } else if w[i..i + n].iter().any(|x| *x != w[i]) {
                // „nie nie nie nie“ je opakovanie jedného slova, nie skupiny
                naj.1 = naj.1.max(k);
            }
            i += if k > 1 { (k - 1) * n } else { 1 };
        }
    }
    naj
}

// ---------------------------------------------------------------------------------------------
// Porovnanie
// ---------------------------------------------------------------------------------------------

/// Čo z úseku ostalo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vyber {
    /// starý a nový text sú rovnaké
    Rovnaky,
    Novy,
    /// nový má zjavnú chybu, starý nie
    Stary,
}

/// Výsledok jedného úseku.
#[derive(Clone, Debug)]
pub struct VysledokUseku {
    /// začiatok v ms
    pub od: i64,
    pub original: String,
    pub stary: String,
    pub novy: String,
    pub vyber: Vyber,
    /// zjavné chyby nového prekladu
    pub chyby: Vec<Chyba>,
}

/// Koľko úsekov sa zmenilo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Suhrn {
    pub useky: usize,
    pub zmenene: usize,
    pub rovnake: usize,
    /// ostal starý preklad (nový mal zjavnú chybu)
    pub ponechane: usize,
    /// nový preklad s možnou chybou (starý ju mal tiež alebo sa nedal použiť)
    pub upozornenia: usize,
    /// rovnaký text, len inak rozdelený do titulkov a riadkov
    #[serde(default)]
    pub delenie: usize,
}

impl Suhrn {
    pub fn pridaj(&mut self, s: &Suhrn) {
        self.useky += s.useky;
        self.zmenene += s.zmenene;
        self.rovnake += s.rovnake;
        self.ponechane += s.ponechane;
        self.upozornenia += s.upozornenia;
        self.delenie += s.delenie;
    }

    /// Je v titulkoch niečo inak než v starom preklade?
    pub fn zmena(&self) -> bool {
        self.zmenene > 0 || self.delenie > 0
    }

    /// Nový preklad je celkovo pokazený – veľká časť úsekov by musela ostať po starom.
    pub fn pokazeny(&self) -> bool {
        self.useky >= 10 && self.ponechane * 3 > self.useky
    }

    /// „zmenené 120 z 310 miest, na 3 ostal starší text, možná chyba na 2“
    pub fn popis(&self) -> String {
        let mut o = format!(
            "zmenené {} z {} {}",
            self.zmenene,
            self.useky,
            if self.useky == 1 { "miesta" } else { "miest" }
        );
        if self.delenie > 0 {
            o.push_str(&format!(
                ", na {} je len iné rozdelenie do titulkov",
                self.delenie
            ));
        }
        if self.ponechane > 0 {
            o.push_str(&format!(", na {} ostal starší text", self.ponechane));
        }
        if self.upozornenia > 0 {
            o.push_str(&format!(", možná chyba na {}", self.upozornenia));
        }
        o
    }
}

/// Výsledné titulky a čo sa kde vybralo.
#[derive(Clone, Debug, Default)]
pub struct Porovnanie {
    pub titulky: Vec<Titulok>,
    pub useky: Vec<VysledokUseku>,
    pub suhrn: Suhrn,
}

/// Porovná starý a nový preklad titulkov `original` (jazyk `z`) do jazyka `do_`.
/// `po_vetach` = starý preklad vznikol po celých vetách (IRIS). Automatický preklad YouTube
/// presúva pri titulkoch bez interpunkcie slová cez pauzy, preto sa z neho vtedy neberie nič.
pub fn porovnaj(
    original: &[Titulok],
    stary: &[Titulok],
    novy: &[Titulok],
    z: &str,
    do_: &str,
    po_vetach: bool,
) -> Porovnanie {
    let (z, do_) = (zaklad(z), zaklad(do_));
    let (original, stary, novy) = (
        zoradene(original.to_vec()),
        zoradene(stary.to_vec()),
        zoradene(novy.to_vec()),
    );
    let interpunkcia = original
        .iter()
        .filter(|t| t.text.contains(['.', '!', '?', '\u{2026}']))
        .count()
        * 100
        >= original.len() * 35;
    let mozno_stary = po_vetach || interpunkcia;
    let mut out = Porovnanie::default();
    let useky = useky(&original, &stary, &novy);
    // automatické titulky sa delia len v pauzách, cez ktoré sa veta nikdy neprekladá
    let neiste = if interpunkcia {
        neiste(&original, &stary, &useky)
    } else {
        vec![false; useky.len()]
    };
    for (u, neisty) in useky.into_iter().zip(neiste) {
        let o = original[u.original.clone()]
            .iter()
            .map(ocisteny)
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let (ts, tn) = (&stary[u.stary.clone()], &novy[u.novy.clone()]);
        let (s, n) = (text(ts), text(tn));
        if o.is_empty() && s.is_empty() && n.is_empty() {
            continue; // len poznámka „[hudba]“
        }
        let chyby = skontroluj(&o, &n, &z, &do_);
        let vyber = if s == n {
            Vyber::Rovnaky
        } else if !chyby.is_empty()
            && !neisty
            && mozno_stary
            && u.original.len() <= NAJVIAC_TITULKOV
            && !s.is_empty()
            && skontroluj(&o, &s, &z, &do_).is_empty()
        {
            Vyber::Stary
        } else {
            Vyber::Novy
        };
        out.suhrn.useky += 1;
        match vyber {
            Vyber::Rovnaky => {
                out.suhrn.rovnake += 1;
                out.suhrn.delenie += usize::from(!rovnake(ts, tn));
            }
            Vyber::Novy => out.suhrn.zmenene += 1,
            Vyber::Stary => out.suhrn.ponechane += 1,
        }
        if vyber != Vyber::Stary && !chyby.is_empty() {
            out.suhrn.upozornenia += 1;
        }
        out.titulky
            .extend_from_slice(if vyber == Vyber::Stary { ts } else { tn });
        out.useky.push(VysledokUseku {
            od: original
                .get(u.original.start)
                .or(ts.first())
                .or(tn.first())
                .map(|t| t.od)
                .unwrap_or(0),
            original: o,
            stary: s,
            novy: n,
            vyber,
            chyby,
        });
    }
    // na hranici starého a nového textu sa titulky nesmú prekrývať (najviac o toleranciu)
    for i in 1..out.titulky.len() {
        let dalsi = out.titulky[i].od;
        let t = &mut out.titulky[i - 1];
        if t.do_ > dalsi && dalsi > t.od {
            t.do_ = dalsi;
        }
    }
    out
}

/// Vyberie najviac `pocet` úsekov na ukážku, rovnomerne z celého videa: s rečou, radšej dlhšie
/// než pár slov a nie dlhšie než pár titulkov. Dlhé úseky bez spoľahlivých hraníc sa skrátia na
/// tri titulky (ukážka je len na pozretie).
pub fn na_ukazku(original: &[Titulok], stary: &[Titulok], pocet: usize) -> Vec<Usek> {
    let vhodny = |u: &Usek| {
        let o = &original[u.original.clone()];
        !u.stary.is_empty()
            && o.iter()
                .map(ocisteny)
                .map(|t| t.chars().filter(|c| c.is_alphabetic()).count())
                .sum::<usize>()
                >= 8
    };
    let mut kratke: Vec<Usek> = vec![];
    for u in useky(original, stary, &[]) {
        if u.original.len() <= 4 {
            kratke.push(u);
            continue;
        }
        let mut i = u.original.start;
        while i < u.original.end {
            let k = (i + 3).min(u.original.end);
            let (od, do_) = (
                original[i].od,
                original.get(k).map(|t| t.od).unwrap_or(i64::MAX),
            );
            let a = stary.partition_point(|x| x.od < od - TOLERANCIA_MS);
            let b = stary.partition_point(|x| x.od < do_.saturating_sub(TOLERANCIA_MS));
            kratke.push(Usek {
                original: i..k,
                stary: a..b.max(a),
                novy: 0..0,
            });
            i = k;
        }
    }
    let dobre: Vec<Usek> = kratke.iter().filter(|u| vhodny(u)).cloned().collect();
    let z = if dobre.is_empty() {
        kratke
            .into_iter()
            .filter(|u| !u.original.is_empty())
            .collect()
    } else {
        dobre
    };
    let n = pocet.min(z.len());
    (0..n)
        .map(|i| z[(2 * i + 1) * z.len() / (2 * n)].clone())
        .collect()
}

#[cfg(test)]
mod testy {
    use super::*;

    /// (začiatok v ms, koniec, text)
    fn t(v: &[(i64, i64, &str)]) -> Vec<Titulok> {
        v.iter()
            .map(|(od, do_, x)| Titulok {
                od: *od,
                do_: *do_,
                text: x.to_string(),
            })
            .collect()
    }

    fn slov(t: &[Titulok]) -> Vec<String> {
        text(t).split(' ').map(str::to_string).collect()
    }

    /// Štyri vety: druhá ide cez dva titulky a preklady ju delia inde.
    fn original() -> Vec<Titulok> {
        t(&[
            (0, 1000, "Привет, друзья!"),
            (1000, 2000, "Сегодня мы поедем"),
            (2000, 3000, "в город на 15 дней."),
            (3000, 4000, "Я не хочу спать."),
            (4000, 5000, "Пойдем."),
        ])
    }
    fn stary() -> Vec<Titulok> {
        t(&[
            (0, 1000, "Ahojte, priatelia!"),
            (1000, 2000, "Dnes pôjdeme do mesta"),
            (2000, 3000, "na 15 dní."),
            (3000, 4000, "Nechce sa mi spať."),
            (4000, 5000, "Poďme."),
        ])
    }

    #[test]
    fn useky_koncia_s_vetou_a_nedelia_ju() {
        let o = original();
        let u = useky(&o, &stary(), &stary());
        let r: Vec<_> = u.iter().map(|u| u.original.clone()).collect();
        assert_eq!(r, [0..1, 1..3, 3..4, 4..5]);
        assert!(u
            .iter()
            .all(|u| u.stary == u.original && u.novy == u.original));
        // nový preklad spojil dva krátke titulky – cez ich hranicu sa nereže
        let spojene = t(&[
            (0, 1000, "Ahoj, priatelia!"),
            (1000, 3000, "Dnes ideme do mesta na 15 dní."),
            (3000, 5000, "Nechcem spať. Poďme."),
        ]);
        let u = useky(&o, &stary(), &spojene);
        assert_eq!(
            u.iter()
                .map(|u| (u.original.clone(), u.novy.clone()))
                .collect::<Vec<_>>(),
            [(0..1, 0..1), (1..3, 1..2), (3..5, 2..3)]
        );
        // posun časov do 60 ms (MP4) nevadí, väčší presah rez zruší
        let mut posun = stary();
        posun[0].do_ = 1040;
        posun[1].od = 1001;
        assert_eq!(useky(&o, &posun, &stary()).len(), 4);
        posun[0].do_ = 1200;
        assert_eq!(useky(&o, &posun, &stary()).len(), 3);
        // skratka na konci titulku vetu nekončí
        let o = t(&[(0, 900, "Это на ул."), (1000, 1900, "Ленина, дом 5.")]);
        assert_eq!(useky(&o, &[], &[]).len(), 1);
    }

    #[test]
    fn automaticke_titulky_len_podla_pauzy() {
        let o = t(&[
            (0, 1000, "сегодня мы"),
            (1000, 2000, "едем домой"),
            (2700, 3500, "завтра на работу"),
        ]);
        let u = useky(&o, &[], &[]);
        assert_eq!(
            u.iter().map(|u| u.original.clone()).collect::<Vec<_>>(),
            [0..2, 2..3]
        );
        // poznámka vetu nepreruší a sama sa neprekladá
        let o = t(&[
            (0, 1000, "Сегодня мы"),
            (1000, 1500, "[музыка]"),
            (1500, 2000, "едем домой."),
        ]);
        assert_eq!(useky(&o, &[], &[]).len(), 1);
    }

    #[test]
    fn novy_plati_a_pri_zjavnej_chybe_ostane_stary_cely_usek() {
        let novy = t(&[
            (0, 1000, "Ahoj, kamaráti!"),
            // iné delenie vety a zlé číslo
            (1000, 2000, "Dnes pôjdeme do"),
            (2000, 3000, "mesta na 50 dní."),
            (3000, 4000, "Chcem spať."),
            (4000, 5000, "Poďme."),
        ]);
        let p = porovnaj(&original(), &stary(), &novy, "ru", "sk", true);
        assert_eq!(
            text(&p.titulky),
            "Ahoj, kamaráti! Dnes pôjdeme do mesta na 15 dní. Nechce sa mi spať. Poďme.",
            "žiadne slovo z vety sa nezdvojilo ani nevynechalo"
        );
        assert_eq!(
            p.suhrn,
            Suhrn {
                useky: 4,
                zmenene: 1,
                rovnake: 1,
                ponechane: 2,
                ..Default::default()
            }
        );
        assert_eq!(p.useky[1].chyby, [Chyba::Cislo("15".into())]);
        assert_eq!(p.useky[2].chyby, [Chyba::Zapor]);
        assert_eq!(p.useky[1].vyber, Vyber::Stary);
        assert_eq!(
            p.suhrn.popis(),
            "zmenené 1 z 4 miest, na 2 ostal starší text"
        );
    }

    #[test]
    fn rovnaky_text_inak_rozdeleny_je_zmena() {
        let mut novy = stary();
        novy[1].text = "Dnes pôjdeme".into();
        novy[2].text = "do mesta na 15 dní.".into();
        let p = porovnaj(&original(), &stary(), &novy, "ru", "sk", true);
        assert_eq!((p.suhrn.rovnake, p.suhrn.delenie), (4, 1));
        assert!(p.suhrn.zmena());
        assert_eq!(p.titulky, novy, "platí nové delenie");
        let p = porovnaj(&original(), &stary(), &stary(), "ru", "sk", true);
        assert!(!p.suhrn.zmena());
    }

    #[test]
    fn chyba_v_oboch_necha_novy_s_upozornenim() {
        let mut zly = stary();
        zly[2].text = "na veľa dní.".into();
        let mut novy = stary();
        novy[2].text = "na mnoho dní.".into();
        let p = porovnaj(&original(), &zly, &novy, "ru", "sk", true);
        assert_eq!(text(&p.titulky), text(&novy));
        assert_eq!((p.suhrn.ponechane, p.suhrn.upozornenia), (0, 1));
        // starý na tom mieste nie je: ostane nový
        let p = porovnaj(&original(), &zly[..1], &novy, "ru", "sk", true);
        assert_eq!(text(&p.titulky), text(&novy));
    }

    #[test]
    fn vysledok_je_vzdy_z_celych_usekov() {
        // náhodné rozdelenie titulkov starého a nového prekladu: každé slovo výsledku je z jedného
        // z prekladov, žiadny úsek nie je zmesou a nič sa nestratí
        let mut stav = 12345u64;
        let mut nahoda = move |n: usize| {
            stav = stav
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (stav >> 33) as usize % n
        };
        for _ in 0..300 {
            let mut original = vec![];
            let (mut a, mut b) = (vec![], vec![]);
            let mut cas = 0i64;
            for veta in 0..12 {
                let titulkov = 1 + nahoda(3);
                let zaciatok = cas;
                for k in 0..titulkov {
                    let konci = k + 1 == titulkov;
                    original.push(Titulok {
                        od: cas,
                        do_: cas + 1000,
                        text: format!(
                            "{}ова сл{}",
                            if k == 0 { "Сл" } else { "сл" },
                            if konci { "ово 777." } else { "ово" }
                        ),
                    });
                    cas += 1000;
                }
                for (co, kam) in [("s", &mut a), ("n", &mut b)] {
                    // veta má 6 slov; rozdelí sa medzi titulky náhodne (aj menej titulkov)
                    let n = 1 + nahoda(titulkov);
                    let mut hranice: Vec<usize> = (1..n).map(|_| 1 + nahoda(5)).collect();
                    hranice.extend([0, 6]);
                    hranice.sort();
                    hranice.dedup();
                    let casti = hranice.len() - 1;
                    for (i, h) in hranice.windows(2).enumerate() {
                        let mut x: Vec<String> =
                            (h[0]..h[1]).map(|w| format!("{co}{veta}x{w}")).collect();
                        // nový preklad má občas chýbajúce číslo
                        if i + 1 == casti && !(co == "n" && nahoda(3) == 0) {
                            x.push("777.".into());
                        }
                        kam.push(Titulok {
                            od: zaciatok + i as i64 * 1000,
                            do_: if i + 1 == casti {
                                cas
                            } else {
                                zaciatok + (i as i64 + 1) * 1000
                            },
                            text: x.join(" "),
                        });
                    }
                }
            }
            let p = porovnaj(&original, &a, &b, "ru", "sk", true);
            let w: Vec<String> = slov(&p.titulky)
                .into_iter()
                .filter(|x| x != "777.")
                .collect();
            assert_eq!(w.len(), 12 * 6);
            for (veta, v) in w.chunks(6).enumerate() {
                let co = &v[0][..1];
                for (i, x) in v.iter().enumerate() {
                    assert_eq!(*x, format!("{co}{veta}x{i}"), "{w:?}");
                }
            }
            assert!(p.suhrn.ponechane + p.suhrn.zmenene == p.suhrn.useky);
            assert!(p.titulky.windows(2).all(|x| x[0].do_ <= x[1].od));
        }
    }

    #[test]
    fn stary_preklad_delil_vety_inak() {
        // starší preklad vzal dve vety ako jednu a slová rozdelil cez ich hranicu
        let o = t(&[
            (0, 1000, "Это витамин C."),
            (1000, 2000, "Потом 15 минут отдыха."),
        ]);
        let s = t(&[
            (0, 1000, "To je vitamín C. Potom"),
            (1000, 2000, "15 minút oddychu."),
        ]);
        let n = t(&[
            (0, 1000, "Je to vitamín C."),
            (1000, 2000, "Potom si oddýchnite."),
        ]);
        let p = porovnaj(&o, &s, &n, "ru", "sk", true);
        assert_eq!(p.useky.len(), 1);
        assert_eq!(
            text(&p.titulky),
            text(&s),
            "celý širší úsek z jednej verzie"
        );

        let mut stav = 99u64;
        let mut nahoda = move |n: usize| {
            stav = stav
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (stav >> 33) as usize % n
        };
        let (mut ponechane, mut spojene) = (0, 0);
        for _ in 0..500 {
            const VIET: usize = 10;
            let titulok = |i: usize, text: String| Titulok {
                od: i as i64 * 1000,
                do_: i as i64 * 1000 + 1000,
                text,
            };
            // každá veta má dva titulky; preklad vety má 5 slov, posledné s bodkou
            let original: Vec<Titulok> = (0..VIET * 2)
                .map(|i| {
                    let x = if i % 2 == 0 {
                        "Слово и"
                    } else {
                        "ещё 777."
                    };
                    titulok(i, x.into())
                })
                .collect();
            let mut verzie = vec![];
            for co in ["S", "N"] {
                let mut out: Vec<Titulok> = vec![];
                let mut veta = 0;
                while veta < VIET {
                    // starý občas spojí dve vety (štyri titulky) do jednej
                    let n = if co == "S" { 1 + nahoda(2) } else { 1 }.min(VIET - veta);
                    spojene += usize::from(n > 1);
                    let mut slova: Vec<String> = vec![];
                    for v in veta..veta + n {
                        let cislo = co == "S" || nahoda(3) > 0;
                        for w in 0..5 {
                            let c = if w == 0 {
                                co.to_string()
                            } else {
                                co.to_lowercase()
                            };
                            slova.push(match (w, cislo) {
                                (4, true) => format!("{c}{v}x{w} 777."),
                                (4, false) => format!("{c}{v}x{w}."),
                                _ => format!("{c}{v}x{w}"),
                            });
                        }
                    }
                    let casti = n * 2;
                    let mut rezy: Vec<usize> =
                        (1..casti).map(|_| 1 + nahoda(slova.len() - 1)).collect();
                    rezy.extend([0, slova.len()]);
                    rezy.sort();
                    for (i, h) in rezy.windows(2).enumerate() {
                        if h[0] < h[1] {
                            out.push(titulok(veta * 2 + i, slova[h[0]..h[1]].join(" ")));
                        }
                    }
                    veta += n;
                }
                verzie.push(out);
            }
            let p = porovnaj(&original, &verzie[0], &verzie[1], "ru", "sk", true);
            ponechane += p.suhrn.ponechane;
            let slova: Vec<String> = slov(&p.titulky)
                .into_iter()
                .filter(|x| x != "777.")
                .map(|x| x.trim_end_matches('.').to_lowercase())
                .collect();
            let ocakavane = slova
                .chunks(5)
                .enumerate()
                .flat_map(|(v, c)| {
                    let co = c[0][..1].to_string();
                    (0..5).map(move |w| format!("{co}{v}x{w}"))
                })
                .collect::<Vec<_>>();
            assert_eq!(slova, ocakavane, "{:#?}", p.useky);
            assert_eq!(slova.len(), VIET * 5);
        }
        assert!(ponechane > 100 && spojene > 100, "{ponechane} {spojene}");
    }

    #[test]
    fn youtube_bez_interpunkcie_sa_nemiesa() {
        let o = t(&[(0, 1000, "нас 15 человек"), (2000, 3000, "пойдем домой")]);
        let s = t(&[(0, 1000, "je nás 15"), (2000, 3000, "ľudí poďme domov")]);
        let n = t(&[(0, 1000, "sme viacerí ľudia"), (2000, 3000, "poďme domov")]);
        let p = porovnaj(&o, &s, &n, "ru", "sk", false);
        assert_eq!(text(&p.titulky), text(&n));
        assert_eq!(p.suhrn.upozornenia, 1);
        let p = porovnaj(&o, &s, &n, "ru", "sk", true);
        assert_eq!(p.suhrn.ponechane, 1, "IRIS prekladá po celých úsekoch");
    }

    #[test]
    fn cisla_bez_falosneho_poplachu() {
        let ok =
            |o: &str, p: &str, j: &str| assert_eq!(chybajuce_cislo(o, p, j), None, "{o} → {p}");
        ok("У меня 5 минут", "Mám päť minút", "sk");
        ok("У меня 5 минут", "Mám 5 minút", "sk");
        ok("В 2 раза больше", "Dvakrát viac", "sk");
        ok("1 000 000 рублей", "milión rubľov", "sk");
        ok("1 000 000 рублей", "1,000,000 rubles", "en");
        ok("1000000 рублей", "1 000 000 rublů", "cs");
        ok("2 000 человек", "dvě tisíce lidí", "cs");
        ok("Цена 3,5 млн", "The price is 3.5 million", "en");
        ok("в 10:30 утра", "v 10.30 ráno", "cs");
        ok("в 15:00", "at 3 p.m.", "en");
        ok("в 9:00", "o 9 ráno", "sk");
        ok("в 41-м году", "v roku 1941", "sk");
        ok("в 1941-м году", "v 41. roce", "cs");
        ok("в 90-х годах", "v deväťdesiatych rokoch", "sk");
        ok("в 90-х", "in the nineties", "en");
        ok("5.12.1941", "5. prosince 1941", "cs");
        ok("1-й этап", "První etapa", "cs");
        ok("Т-34 и МиГ-29", "T-34 a MiG-29", "sk");
        ok("на 100%", "na sto percent", "sk");
        ok("07 минут", "7 minút", "sk");
        ok("без чисел", "bez čísel", "sk");
        let zle = |o: &str, p: &str, c: &str| {
            assert_eq!(chybajuce_cislo(o, p, "sk").as_deref(), Some(c), "{o} → {p}")
        };
        zle("на 15 дней", "na 50 dní", "15");
        zle("в 1941 году", "v tom roku", "1941");
        zle("в 1941 году", "v roku 1914", "1941");
        zle("ровно 3 500 штук", "presne 3 600 kusov", "3 500");
        zle("осталось 7 человек", "ostali ľudia", "7");
    }

    #[test]
    fn zapor_len_v_jasnych_pripadoch() {
        let zle = |o: &str, p: &str, j: &str| assert!(strateny_zapor(o, p, j), "{o} → {p}");
        zle("Я не хочу спать.", "Chcem spať.", "sk");
        zle("Сюда нельзя.", "Sem se smí.", "cs");
        zle("Он никогда туда ходил.", "Vždy tam chodil.", "sk");
        zle("Я не знаю.", "I know.", "en");
        zle("Это не лучший день.", "To je nejlepší den.", "cs");
        let ok = |o: &str, p: &str, j: &str| assert!(!strateny_zapor(o, p, j), "{o} → {p}");
        ok("Я не хочу спать.", "Nechce sa mi spať.", "sk");
        ok("Я не знаю.", "Nevím.", "cs");
        ok("Я не знаю.", "I don’t know.", "en");
        ok("У меня нет денег.", "Som bez peňazí.", "sk");
        ok("Здесь никого нет.", "Nikto tu nie je.", "sk");
        ok("Не только ты.", "Aj ty.", "sk");
        ok("Не хотите чаю?", "Dáte si čaj?", "sk");
        ok("Я чуть не упал.", "Skoro som spadol.", "sk");
        ok("Не забудь ключи.", "Pamätaj na kľúče.", "sk");
        ok("Я не против.", "Súhlasím.", "sk");
        ok("Небо синее.", "Obloha je modrá.", "sk");
        ok("Он дома.", "Je doma.", "sk");
        assert!(!zapor_cs_sk("nebo") && !zapor_cs_sk("nejlepší") && !zapor_cs_sk("niekto"));
        assert!(!zapor_cs_sk("nejaký") && !zapor_cs_sk("nedeľa"));
        assert!(zapor_cs_sk("nejsem") && zapor_cs_sk("není") && zapor_cs_sk("nie"));
        assert!(zapor_cs_sk("nechcem") && zapor_cs_sk("nikdy") && zapor_cs_sk("nemá"));
    }

    #[test]
    fn ostatne_zjavne_chyby() {
        let k = |o: &str, p: &str| skontroluj(o, p, "ru", "sk");
        assert_eq!(k("Привет, друзья!", " … "), [Chyba::Prazdny]);
        assert_eq!(k("Привет, друзья!", "Ahoj, друзья!"), [Chyba::Azbuka]);
        assert!(k("Это буква Ы.", "To je písmeno Ы.").is_empty());
        assert!(k("Ну, да.", "No, áno.").is_empty());
        assert_eq!(
            k("Мы идем домой вместе.", "Ideme ideme ideme ideme domov."),
            [Chyba::Opakovanie]
        );
        assert_eq!(
            k(
                "Мы идем домой вместе.",
                "ideme domov ideme domov ideme domov"
            ),
            [Chyba::Opakovanie]
        );
        assert!(
            k("Да, да, да, да, да!", "Áno, áno, áno, áno, áno!").is_empty(),
            "opakuje sa aj originál"
        );
        assert_eq!(
            k(
                "Сегодня мы поговорим о том, как правильно выбирать инструменты.",
                "Dnes."
            ),
            [Chyba::Kratky]
        );
        assert_eq!(
            k("Привет.", "Vitajte pri ďalšom diele nášho kanála, kde sa dnes pozrieme na mnoho zaujímavých vecí."),
            [Chyba::Dlhy]
        );
        assert!(k("[музыка]", "").iter().all(|c| *c == Chyba::Prazdny));
        assert!(k("...", "").is_empty(), "bez písmen nie je čo prekladať");
    }

    #[test]
    fn poznamka_bez_prekladu_nie_je_chyba() {
        let o = t(&[(0, 1000, "[музыка]"), (1000, 2000, "Привет, друзья!")]);
        let n = t(&[(1000, 2000, "Ahojte, priatelia!")]);
        let p = porovnaj(&o, &n, &n, "ru", "sk", true);
        assert_eq!(p.suhrn.upozornenia, 0);
        assert_eq!(p.suhrn.rovnake, 1);
        assert_eq!(p.titulky, n);
    }

    #[test]
    fn ukazka_rovnomerne_z_celeho_videa() {
        let o: Vec<Titulok> = (0..100)
            .map(|i| Titulok {
                od: i * 1000,
                do_: i * 1000 + 900,
                text: format!("Это предложение номер {i}."),
            })
            .collect();
        let u = na_ukazku(&o, &o, 5);
        assert_eq!(
            u.iter().map(|u| u.original.start).collect::<Vec<_>>(),
            [10, 30, 50, 70, 90]
        );
        assert!(u.iter().all(|u| u.stary == u.original));
        // dlhá reč bez interpunkcie a páuz: po troch titulkoch
        let o: Vec<Titulok> = (0..30)
            .map(|i| Titulok {
                od: i * 1000,
                do_: i * 1000 + 1000,
                text: "слова без точки".into(),
            })
            .collect();
        let u = na_ukazku(&o, &o, 4);
        assert_eq!(u.len(), 4);
        assert!(u
            .iter()
            .all(|u| u.original.len() == 3 && u.stary == u.original));
        assert!(na_ukazku(&[], &[], 4).is_empty());
    }
}
