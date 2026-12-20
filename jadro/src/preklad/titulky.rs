//! Preklad titulkov po vetách – čistá logika bez modelu (krok I3).
//!
//! Prekladač prekladá vety, titulky však vety nie sú: veta autora často pokračuje v ďalšom titulku
//! a automatické titulky (rozpoznaná reč) nemajú interpunkciu vôbec. Preto sa titulky najprv
//! **očistia** (značky HTML/ASS, `{\an8}`, `</s>`, `<pad>`, `<unk>`, poznámky v hranatých
//! zátvorkách, medzery), potom sa z nich **postavia vety** – pri titulkoch s interpunkciou podľa
//! [`super::vety`] aj cez hranice titulkov, pri automatických podľa pauzy (≥ 0,6 s), najviac
//! 3 titulky alebo 20 slov na úsek; riadky dialógu („– …“) ostávajú zvlášť – a rovnaká veta sa
//! prekladá raz. Preklad vety sa **rozdelí späť** medzi jej titulky podľa ich trvania (rez na
//! medzere, radšej za čiarkou či bodkou; v češtine a slovenčine nie za jednopísmenovou predložkou),
//! zalomí sa na 2 × 42 znakov a pri rýchlosti nad 20 znakov za sekundu sa najprv presunú slová
//! do susedného titulku tej istej vety, potom sa predĺži koniec do voľnej medzery. **Časy
//! titulkov sa inak nemenia a text sa nikdy nekráti.**
//!
//! Dve fázy, aby sa slovenčina robila z celých českých viet, nie z rozdelených českých titulkov:
//! [`Rozbor::new`] → [`Rozbor::vety`] (preložiť) → [`Rozbor::poskladaj`] (pre každý jazyk zvlášť).
//! [`preloz_titulky_viac`] to spraví naraz pre viac cieľov s reťazou RU → CS → SK
//! ([`retaz`]); [`preloz_titulky`] je skratka pre jeden cieľ.

use std::collections::HashMap;
use std::fmt;

use crate::chyba::{Chyba, Vysledok};
use crate::jazyk::zaklad;
use crate::media::srt::Titulok;

use super::vety;

/// Ako sa z titulkov stavajú vety.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Druh {
    /// Podľa obsahu: aspoň 30 % titulkov s interpunkciou (. ! ? …) = titulky autora.
    Zisti,
    /// Titulky autora – vety podľa interpunkcie, aj cez hranice titulkov.
    Autor,
    /// Automatické titulky bez interpunkcie – úseky podľa pauzy a dĺžky.
    Automaticke,
}

/// Čo s titulkami, ktoré sú len poznámkou v hranatých zátvorkách („[музыка]“).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Poznamky {
    /// Vynechať (predvolené – pri automatických titulkoch je to väčšinou šum).
    Vynechat,
    /// Ponechať ako samostatný titulok s preloženým textom v zátvorkách („[hudba]“); nikdy sa
    /// nespája s rečou okolo.
    Samostatne,
}

/// Voľby prekladu titulkov.
#[derive(Clone, Debug)]
pub struct Volby {
    pub druh: Druh,
    pub poznamky: Poznamky,
    /// automatické titulky: pauza, od ktorej začína nový úsek (ms)
    pub pauza_ms: i64,
    /// automatické titulky: najviac titulkov v jednom úseku
    pub najviac_titulkov: usize,
    /// automatické titulky: najviac slov v jednom úseku
    pub najviac_slov: usize,
    /// titulky autora: cez dlhšiu pauzu (ms) veta nepokračuje
    pub pauza_autor_ms: i64,
    /// titulky autora: veta cez viac titulkov sa delí ako automatické titulky (chýba interpunkcia)
    pub najviac_titulkov_autor: usize,
    pub riadkov: usize,
    pub znakov_na_riadok: usize,
    pub znakov_za_sekundu: f64,
}

impl Default for Volby {
    fn default() -> Self {
        Self {
            druh: Druh::Zisti,
            poznamky: Poznamky::Vynechat,
            pauza_ms: 600,
            najviac_titulkov: 3,
            najviac_slov: 20,
            pauza_autor_ms: 2000,
            najviac_titulkov_autor: 5,
            riadkov: 2,
            znakov_na_riadok: 42,
            znakov_za_sekundu: 20.0,
        }
    }
}

/// Čo sa pri preklade stalo (pre záznam a okno).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hlasenie {
    /// titulky autora (podľa interpunkcie), inak automatické
    pub autor: bool,
    /// titulkov na vstupe
    pub vstup: usize,
    /// titulkov na výstupe
    pub titulky: usize,
    /// viet (úsekov na preklad) bez poznámok
    pub vety: usize,
    /// rôznych textov poslaných prekladaču (rovnaká veta raz)
    pub preklady: usize,
    /// rezov medzi titulkami vety posunutých kvôli rýchlosti čítania
    pub presuny: usize,
    /// titulkov s koncom predĺženým do voľnej medzery
    pub predlzenia: usize,
    /// titulkov rýchlejších než limit (zn/s) aj po úpravách
    pub rychle: usize,
    /// titulkov s riadkom dlhším než limit alebo s viac riadkami
    pub dlhe: usize,
    /// vynechané poznámky v hranatých zátvorkách (samostatné aj v texte)
    pub poznamky_vynechane: usize,
    /// poznámky ponechané ako samostatný titulok
    pub poznamky_zachovane: usize,
    /// titulky bez textu (aj po očistení) – vynechané
    pub prazdne: usize,
}

impl fmt::Display for Hlasenie {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} titulkov → {} ({}), viet {} (na preklad {}), presuny {}, predĺženia {}, nad limit zn/s {}, dlhé {}, poznámky vynechané {} / ponechané {}, prázdne {}",
            self.vstup,
            self.titulky,
            if self.autor { "autor" } else { "automatické" },
            self.vety,
            self.preklady,
            self.presuny,
            self.predlzenia,
            self.rychle,
            self.dlhe,
            self.poznamky_vynechane,
            self.poznamky_zachovane,
            self.prazdne
        )
    }
}

/// Časť vety v jednom titulku.
#[derive(Clone, Debug)]
struct Cast {
    titulok: usize,
    text: String,
    /// váha pri delení prekladu: trvanie titulku pripadajúce na túto časť (ms)
    vaha: f64,
}

#[derive(Clone, Debug)]
struct Veta {
    /// index do [`Rozbor::texty`]
    kluc: usize,
    casti: Vec<Cast>,
    poznamka: bool,
}

/// Kúsok textu titulku: časť vety s predponou (pomlčka dialógu, „[“) a príponou („]“).
#[derive(Clone, Debug)]
struct Kus {
    veta: usize,
    cast: usize,
    predpona: String,
    pripona: String,
    novy_riadok: bool,
}

#[derive(Clone, Debug)]
struct Tit {
    od: i64,
    do_: i64,
    kusy: Vec<Kus>,
    /// riadky sa nezalamujú znova (dialóg s viacerými riadkami)
    riadky_zvlast: bool,
}

/// Očistený titulok pred stavaním viet.
struct Ocisteny {
    od: i64,
    do_: i64,
    riadky: Vec<String>,
    poznamky: Vec<String>,
}

/// Titulky rozobraté na vety: čo preložiť ([`Rozbor::vety`]) a ako preklad poskladať späť.
#[derive(Clone, Debug)]
pub struct Rozbor {
    titulky: Vec<Tit>,
    vety: Vec<Veta>,
    texty: Vec<String>,
    cache: HashMap<String, usize>,
    zaklad: Hlasenie,
}

impl Rozbor {
    /// Očistí titulky a postaví z nich vety.
    pub fn new(titulky: &[Titulok], volby: &Volby) -> Self {
        let mut r = Rozbor {
            titulky: Vec::new(),
            vety: Vec::new(),
            texty: Vec::new(),
            cache: HashMap::new(),
            zaklad: Hlasenie {
                vstup: titulky.len(),
                ..Hlasenie::default()
            },
        };
        let ocistene: Vec<Ocisteny> = titulky
            .iter()
            .map(|t| {
                let (riadky, poznamky) = ocisti(&t.text);
                Ocisteny {
                    od: t.od,
                    do_: t.do_,
                    riadky,
                    poznamky,
                }
            })
            .collect();
        let autor = match volby.druh {
            Druh::Autor => true,
            Druh::Automaticke => false,
            Druh::Zisti => ma_interpunkciu(&ocistene),
        };
        r.zaklad.autor = autor;

        // blok = súvislé bežné titulky (nie dialóg, nie poznámka), v ktorom môže veta pokračovať
        let mut blok: Vec<usize> = Vec::new();
        let mut texty_bloku: HashMap<usize, String> = HashMap::new();
        for o in ocistene {
            let samostatna_poznamka = o.riadky.is_empty() && !o.poznamky.is_empty();
            if o.riadky.is_empty() && o.poznamky.is_empty() {
                r.zaklad.prazdne += 1;
                continue;
            }
            if !samostatna_poznamka {
                // poznámky uprostred reči sa vynechajú vždy (rozbili by vetu)
                r.zaklad.poznamky_vynechane += o.poznamky.len();
            }
            if samostatna_poznamka && volby.poznamky == Poznamky::Vynechat {
                r.zaklad.poznamky_vynechane += o.poznamky.len();
                continue;
            }
            let dialog = o.riadky.iter().any(|l| riadok_dialogu(l).is_some());
            let i = r.titulky.len();
            r.titulky.push(Tit {
                od: o.od,
                do_: o.do_,
                kusy: Vec::new(),
                riadky_zvlast: dialog && o.riadky.len() > 1,
            });
            let zacina_rec = o.riadky.first().is_some_and(|l| l.starts_with(">>"));
            let medzera = blok.last().map(|&p| o.od - r.titulky[p].do_).unwrap_or(0);
            let pauza = if autor {
                volby.pauza_autor_ms
            } else {
                i64::MAX
            };
            if samostatna_poznamka || dialog || zacina_rec || medzera >= pauza {
                r.uzavri_blok(&mut blok, &mut texty_bloku, autor, volby);
            }
            if samostatna_poznamka {
                for (k, p) in o.poznamky.into_iter().enumerate() {
                    r.pridaj_vetu(vec![cela_cast(&r.titulky, i, p)], true);
                    let kus = r.titulky[i].kusy.last_mut().expect("kus");
                    kus.predpona = if k == 0 { "[".into() } else { " [".into() };
                    kus.pripona = "]".into();
                }
                r.zaklad.poznamky_zachovane += r.titulky[i].kusy.len();
            } else if dialog {
                for (riadok, l) in o.riadky.iter().enumerate() {
                    let (pomlcka, text) = match riadok_dialogu(l) {
                        Some((p, t)) => (format!("{p} "), t),
                        None => (String::new(), l.as_str()),
                    };
                    for (k, veta) in vety::vety(text).into_iter().enumerate() {
                        r.pridaj_vetu(vec![cela_cast(&r.titulky, i, veta)], false);
                        let kus = r.titulky[i].kusy.last_mut().expect("kus");
                        if k == 0 {
                            kus.predpona = pomlcka.clone();
                            kus.novy_riadok = riadok > 0;
                        }
                    }
                }
            } else {
                blok.push(i);
                texty_bloku.insert(i, o.riadky.join(" "));
            }
        }
        r.uzavri_blok(&mut blok, &mut texty_bloku, autor, volby);
        r
    }

    /// Rôzne texty na preklad (rovnaká veta raz), v poradí prvého výskytu.
    pub fn vety(&self) -> &[String] {
        &self.texty
    }

    /// Hlásenie pred poskladaním (vety, poznámky, prázdne titulky).
    pub fn hlasenie(&self) -> Hlasenie {
        let mut h = self.zaklad.clone();
        h.vety = self.vety.iter().filter(|v| !v.poznamka).count();
        h.preklady = self.texty.len();
        h
    }

    /// Poskladá titulky z prekladov [`Rozbor::vety`] (rovnaký počet a poradie) do jazyka `jazyk`
    /// (rozhoduje o pravidle jednopísmenových predložiek v češtine a slovenčine).
    pub fn poskladaj(
        &self,
        preklady: &[String],
        jazyk: &str,
        volby: &Volby,
    ) -> Vysledok<(Vec<Titulok>, Hlasenie)> {
        if preklady.len() != self.texty.len() {
            return Err(Chyba::Ine(format!(
                "prekladač vrátil {} viet namiesto {}",
                preklady.len(),
                self.texty.len()
            )));
        }
        let cs_sk = cs_alebo_sk(jazyk);
        let mut h = self.hlasenie();
        let max_titulku = (volby.riadkov * volby.znakov_na_riadok) as f64;

        // preklad každej vety rozdelený na časti (jedna časť = jeden titulok)
        let mut casti: Vec<Vec<String>> = Vec::with_capacity(self.vety.len());
        for v in &self.vety {
            let mut preklad = ocisti_preklad(&preklady[v.kluc]);
            if v.poznamka {
                preklad = uprav_poznamku(&preklad);
            }
            if v.casti.len() == 1 {
                casti.push(vec![preklad]);
                continue;
            }
            let slova: Vec<&str> = preklad.split_whitespace().collect();
            let vahy: Vec<f64> = v.casti.iter().map(|c| c.vaha).collect();
            let kapacity: Vec<f64> = vahy
                .iter()
                .map(|ms| (volby.znakov_za_sekundu * ms / 1000.0).min(max_titulku))
                .collect();
            let rezy = rozdel_slova(&slova, &vahy, None, cs_sk);
            let rezy = if pretecie(&slova, &rezy, &kapacity) {
                let nove = rozdel_slova(&slova, &vahy, Some(&kapacity), cs_sk);
                h.presuny += rezy.iter().zip(&nove).filter(|(a, b)| a != b).count();
                nove
            } else {
                rezy
            };
            casti.push(
                rezy.windows(2)
                    .map(|w| slova[w[0]..w[1]].join(" "))
                    .collect(),
            );
        }

        let mut out: Vec<Titulok> = Vec::with_capacity(self.titulky.len());
        for t in &self.titulky {
            let mut riadky: Vec<String> = Vec::new();
            for kus in &t.kusy {
                let text = &casti[kus.veta][kus.cast];
                if text.is_empty() {
                    continue;
                }
                let s = format!("{}{}{}", kus.predpona, text, kus.pripona);
                match riadky.last_mut() {
                    Some(r) if !kus.novy_riadok => {
                        if !r.is_empty() && !s.starts_with(' ') {
                            r.push(' ');
                        }
                        r.push_str(&s);
                    }
                    _ => riadky.push(s.trim_start().to_string()),
                }
            }
            let text = if t.riadky_zvlast {
                riadky.join("\n")
            } else {
                zalom(&riadky.join(" "), volby.znakov_na_riadok, cs_sk)
            };
            if text.is_empty() {
                continue;
            }
            out.push(Titulok {
                od: t.od,
                do_: t.do_,
                text,
            });
        }

        // rýchlosť čítania: predĺžiť koniec do voľnej medzery pred ďalším titulkom
        for i in 0..out.len() {
            let znaky = dlzka_bez_riadkov(&out[i].text);
            let rychlost = |od: i64, do_: i64| {
                if do_ <= od {
                    f64::INFINITY
                } else {
                    znaky as f64 * 1000.0 / (do_ - od) as f64
                }
            };
            if rychlost(out[i].od, out[i].do_) <= volby.znakov_za_sekundu + 1e-9 {
                continue;
            }
            let treba = out[i].od + (znaky as f64 * 1000.0 / volby.znakov_za_sekundu).ceil() as i64;
            let hranica = out.get(i + 1).map_or(treba, |d| d.od);
            let novy = treba.min(hranica);
            if novy > out[i].do_ {
                out[i].do_ = novy;
                h.predlzenia += 1;
            }
            if rychlost(out[i].od, out[i].do_) > volby.znakov_za_sekundu + 1e-9 {
                h.rychle += 1;
            }
        }
        h.dlhe = out
            .iter()
            .filter(|t| {
                let riadky: Vec<&str> = t.text.split('\n').collect();
                riadky.len() > volby.riadkov
                    || riadky
                        .iter()
                        .any(|r| r.chars().count() > volby.znakov_na_riadok)
            })
            .count();
        h.titulky = out.len();
        Ok((out, h))
    }

    fn pridaj_vetu(&mut self, casti: Vec<Cast>, poznamka: bool) {
        let text = casti
            .iter()
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let kluc = match self.cache.get(&text) {
            Some(&k) => k,
            None => {
                self.texty.push(text.clone());
                self.cache.insert(text, self.texty.len() - 1);
                self.texty.len() - 1
            }
        };
        let veta = self.vety.len();
        for (cast, c) in casti.iter().enumerate() {
            self.titulky[c.titulok].kusy.push(Kus {
                veta,
                cast,
                predpona: String::new(),
                pripona: String::new(),
                novy_riadok: false,
            });
        }
        self.vety.push(Veta {
            kluc,
            casti,
            poznamka,
        });
    }

    /// Postaví vety z bloku bežných titulkov a blok vyprázdni.
    fn uzavri_blok(
        &mut self,
        blok: &mut Vec<usize>,
        texty_bloku: &mut HashMap<usize, String>,
        autor: bool,
        volby: &Volby,
    ) {
        if blok.is_empty() {
            return;
        }
        let indexy = std::mem::take(blok);
        let texty: Vec<String> = indexy
            .iter()
            .map(|i| texty_bloku.remove(i).unwrap_or_default())
            .collect();
        if !autor {
            let casti = indexy
                .iter()
                .zip(texty)
                .map(|(&i, text)| cela_cast(&self.titulky, i, text))
                .collect();
            for skupina in self.zoskup(casti, volby) {
                self.pridaj_vetu(skupina, false);
            }
            return;
        }
        // text bloku a rozsah každého titulku v ňom (v znakoch)
        let mut cely = String::new();
        let mut rozsahy = Vec::with_capacity(texty.len());
        let mut poz = 0usize;
        for (k, t) in texty.iter().enumerate() {
            if k > 0 {
                cely.push(' ');
                poz += 1;
            }
            let n = t.chars().count();
            rozsahy.push((poz, poz + n));
            cely.push_str(t);
            poz += n;
        }
        let znaky: Vec<char> = cely.chars().collect();
        let mut poz = 0usize;
        for usek in vety::rozdel(&cely) {
            let n = usek.text.chars().count();
            let (a, b) = (poz, poz + n);
            poz = b;
            if !usek.veta {
                continue;
            }
            let mut casti = Vec::new();
            for (k, &(od, po)) in rozsahy.iter().enumerate() {
                let (x, y) = (a.max(od), b.min(po));
                if x >= y {
                    continue;
                }
                let text: String = znaky[x..y].iter().collect::<String>().trim().to_string();
                if text.is_empty() {
                    continue;
                }
                let i = indexy[k];
                let t = &self.titulky[i];
                let trvanie = (t.do_ - t.od).max(1) as f64;
                let podiel = (y - x) as f64 / (po - od).max(1) as f64;
                casti.push(Cast {
                    titulok: i,
                    text,
                    vaha: trvanie * podiel,
                });
            }
            if casti.is_empty() {
                continue;
            }
            if casti.len() > volby.najviac_titulkov_autor {
                for skupina in self.zoskup(casti, volby) {
                    self.pridaj_vetu(skupina, false);
                }
            } else {
                self.pridaj_vetu(casti, false);
            }
        }
    }

    /// Úseky ako pri automatických titulkoch: nový pri pauze, po N titulkoch alebo nad M slov.
    fn zoskup(&self, casti: Vec<Cast>, volby: &Volby) -> Vec<Vec<Cast>> {
        let mut out: Vec<Vec<Cast>> = Vec::new();
        let mut slov = 0usize;
        for c in casti {
            let n = c.text.split_whitespace().count();
            let novy = match out.last().and_then(|s| s.last()) {
                None => true,
                Some(p) => {
                    let medzera = self.titulky[c.titulok].od - self.titulky[p.titulok].do_;
                    medzera >= volby.pauza_ms
                        || out.last().map_or(0, Vec::len) >= volby.najviac_titulkov
                        || slov + n > volby.najviac_slov
                }
            };
            if novy {
                out.push(Vec::new());
                slov = 0;
            }
            slov += n;
            out.last_mut().expect("skupina").push(c);
        }
        out
    }
}

fn cela_cast(titulky: &[Tit], i: usize, text: String) -> Cast {
    let t = &titulky[i];
    Cast {
        titulok: i,
        text,
        vaha: (t.do_ - t.od).max(1) as f64,
    }
}

/// Preloží titulky z `z` do `do_`. `preloz_vety` dostane rôzne vety (každú raz) a vráti ich
/// preklady v rovnakom počte a poradí.
pub fn preloz_titulky(
    titulky: &[Titulok],
    z: &str,
    do_: &str,
    preloz_vety: &mut dyn FnMut(&[String]) -> Vysledok<Vec<String>>,
    volby: &Volby,
) -> Vysledok<(Vec<Titulok>, Hlasenie)> {
    let mut preloz = |_: &str, _: &str, vety: &[String]| preloz_vety(vety);
    let mut vysledok = preloz_titulky_viac(titulky, z, &[do_], &mut preloz, volby)?;
    let p = vysledok.remove(0);
    Ok((p.titulky, p.hlasenie))
}

/// Preklad viet z jazyka do jazyka: `preloz(z, do_, vety)` vráti preklady v rovnakom počte
/// a poradí (napr. cez [`super::PrekladTrasou::preloz_texty`] alebo `titulky::ziskaj::Prekladac`).
pub type PrelozVety<'a> = dyn FnMut(&str, &str, &[String]) -> Vysledok<Vec<String>> + 'a;

/// Titulky preložené do jedného jazyka.
#[derive(Clone, Debug, PartialEq)]
pub struct PrekladJazyka {
    pub jazyk: String,
    /// jazyk viet, z ktorých sa prekladalo (pri reťazi RU → CS → SK je pri SK „cs“)
    pub zdroj: String,
    pub titulky: Vec<Titulok>,
    pub hlasenie: Hlasenie,
}

/// Odkiaľ prekladať každý cieľ: slovenčina z českých viet, ak sa čeština prekladá tiež (a zdroj
/// nie je čeština ani slovenčina). Vráti (cieľ, zdroj) v poradí prekladu – čeština pred
/// slovenčinou, inak poradie `ciele`.
pub fn retaz(z: &str, ciele: &[&str]) -> Vec<(String, String)> {
    let z0 = zaklad(z);
    let cs = ciele
        .iter()
        .find(|c| zaklad(c) == "cs")
        .map(|c| c.to_string());
    let cez_cs = cs.is_some() && z0 != "cs" && z0 != "sk";
    let mut out: Vec<(String, String)> = Vec::new();
    if cez_cs {
        if let Some(cs) = &cs {
            out.push((cs.clone(), z.to_string()));
        }
    }
    for c in ciele {
        if out.iter().any(|(x, _)| x == c) {
            continue;
        }
        let zdroj = match (&cs, cez_cs && zaklad(c) == "sk") {
            (Some(cs), true) => cs.clone(),
            _ => z.to_string(),
        };
        out.push((c.to_string(), zdroj));
    }
    out
}

/// Preloží titulky naraz do viacerých jazykov; vety sa stavajú raz. `preloz(z, do_, vety)` dostane
/// rôzne vety a vráti ich preklady v rovnakom počte a poradí. Slovenčina sa pri cieľoch CS aj SK
/// prekladá z celých českých viet (pred rozdelením do titulkov), pozri [`retaz`]. Výsledok je
/// v poradí `ciele`; cieľ rovnaký ako zdroj dá len očistené titulky.
pub fn preloz_titulky_viac(
    titulky: &[Titulok],
    z: &str,
    ciele: &[&str],
    preloz: &mut PrelozVety<'_>,
    volby: &Volby,
) -> Vysledok<Vec<PrekladJazyka>> {
    let rozbor = Rozbor::new(titulky, volby);
    let mut vety: HashMap<String, Vec<String>> = HashMap::new();
    vety.insert(z.to_string(), rozbor.vety().to_vec());
    let mut hotove: Vec<PrekladJazyka> = Vec::new();
    for (ciel, zdroj) in retaz(z, ciele) {
        let preklad = if zaklad(&ciel) == zaklad(&zdroj) {
            vety[&zdroj].clone()
        } else if vety[&zdroj].is_empty() {
            Vec::new()
        } else {
            let p = preloz(&zdroj, &ciel, &vety[&zdroj])?;
            if p.len() != vety[&zdroj].len() {
                return Err(Chyba::Ine(format!(
                    "prekladač {zdroj}→{ciel} vrátil {} viet namiesto {}",
                    p.len(),
                    vety[&zdroj].len()
                )));
            }
            p
        };
        let (t, h) = rozbor.poskladaj(&preklad, &ciel, volby)?;
        vety.insert(ciel.clone(), preklad);
        hotove.push(PrekladJazyka {
            jazyk: ciel,
            zdroj,
            titulky: t,
            hlasenie: h,
        });
    }
    let mut out = Vec::with_capacity(ciele.len());
    for c in ciele {
        if let Some(k) = hotove.iter().position(|p| p.jazyk == *c) {
            out.push(hotove.remove(k));
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// Očistenie textu

/// Očistí text titulku: riadky bez značiek a nadbytočných medzier, a zvlášť obsah poznámok
/// v hranatých zátvorkách.
fn ocisti(text: &str) -> (Vec<String>, Vec<String>) {
    let text = bez_znaciek(text);
    let mut riadky = Vec::new();
    let mut poznamky = Vec::new();
    for riadok in text.split('\n') {
        let mut zvysok = String::new();
        let mut znaky = riadok.chars().peekable();
        while let Some(c) = znaky.next() {
            if c == '[' {
                let mut vnutri = String::new();
                let mut zavreta = false;
                for d in znaky.by_ref() {
                    if d == ']' {
                        zavreta = true;
                        break;
                    }
                    vnutri.push(d);
                }
                if zavreta {
                    let v = medzery(&vnutri);
                    if !v.is_empty() {
                        poznamky.push(v);
                    }
                    zvysok.push(' ');
                } else {
                    zvysok.push('[');
                    zvysok.push_str(&vnutri);
                }
            } else {
                zvysok.push(c);
            }
        }
        let r = medzery(&zvysok);
        if !r.is_empty() {
            riadky.push(r);
        }
    }
    (riadky, poznamky)
}

/// Očistí preklad (model môže dať `<unk>` a pod.) – jeden riadok bez nadbytočných medzier.
fn ocisti_preklad(text: &str) -> String {
    medzery(&bez_znaciek(text))
}

/// Odstráni značky HTML (`<i>`, `<font …>`, `</s>`, `<pad>`, `<unk>`, časy VTT `<00:01.000>`),
/// bloky ASS (`{\an8}`), prevedie `\N` na koniec riadka a základné entity HTML na znaky.
fn bez_znaciek(text: &str) -> String {
    let text = text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace("\\N", "\n")
        .replace("\\n", "\n")
        .replace("\\h", " ");
    let z: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < z.len() {
        let c = z[i];
        if c == '{' && z.get(i + 1) == Some(&'\\') {
            if let Some(k) = z[i..].iter().position(|&d| d == '}') {
                i += k + 1;
                continue;
            }
        }
        if c == '<' {
            let dalsi = z.get(i + 1).copied().unwrap_or(' ');
            if dalsi == '/' || dalsi.is_ascii_alphanumeric() {
                let koniec = z[i + 1..]
                    .iter()
                    .take(200)
                    .position(|&d| d == '>' || d == '<' || d == '\n');
                if let Some(k) = koniec {
                    if z[i + 1 + k] == '>' {
                        i += k + 2;
                        continue;
                    }
                }
            }
        }
        out.push(c);
        i += 1;
    }
    for (entita, znak) in [
        ("&nbsp;", " "),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&apos;", "'"),
        ("&#39;", "'"),
        ("&amp;", "&"),
    ] {
        if out.contains(entita) {
            out = out.replace(entita, znak);
        }
    }
    out
}

/// Zlúči medzery (aj nezalomiteľné) do jednej a oreže okraje.
fn medzery(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Preložená poznámka: bez bodky na konci, malým začiatočným písmenom („Hudba.“ → „hudba“).
fn uprav_poznamku(text: &str) -> String {
    let t = text.trim().trim_end_matches('.').trim_end();
    let mut z = t.chars();
    match z.next() {
        Some(prvy) => prvy.to_lowercase().chain(z).collect(),
        None => String::new(),
    }
}

/// Riadok dialógu: pomlčka (-, –, —) a za ňou medzera alebo písmeno. Vráti pomlčku a text za ňou.
fn riadok_dialogu(riadok: &str) -> Option<(char, &str)> {
    let mut z = riadok.chars();
    let p = z.next()?;
    if !matches!(p, '-' | '\u{2013}' | '\u{2014}') {
        return None;
    }
    let dalsi = z.next()?;
    if dalsi.is_whitespace() || dalsi.is_alphabetic() {
        Some((p, riadok[p.len_utf8()..].trim_start()))
    } else {
        None
    }
}

/// Aspoň 30 % titulkov s rečou obsahuje koncovú interpunkciu (. ! ? …).
fn ma_interpunkciu(titulky: &[Ocisteny]) -> bool {
    let s_recou: Vec<&Ocisteny> = titulky.iter().filter(|t| !t.riadky.is_empty()).collect();
    if s_recou.is_empty() {
        return false;
    }
    let s_interpunkciou = s_recou
        .iter()
        .filter(|t| {
            t.riadky
                .iter()
                .any(|r| r.contains(['.', '!', '?', '\u{2026}']))
        })
        .count();
    s_interpunkciou * 10 >= s_recou.len() * 3
}

// ---------------------------------------------------------------------------------------------
// Delenie prekladu a zalamovanie

fn cs_alebo_sk(jazyk: &str) -> bool {
    matches!(
        zaklad(jazyk).as_str(),
        "cs" | "sk" | "cz" | "ces" | "cze" | "slk" | "slo"
    )
}

/// Za týmto slovom sa nereže (nesmie ostať na konci riadku či titulku): jednopísmenová predložka
/// alebo spojka v češtine a slovenčine, a „>>“ (značka novej reči).
fn nerezat_za(slovo: &str, cs_sk: bool) -> bool {
    slovo == ">>"
        || (cs_sk
            && matches!(
                slovo,
                "a" | "i"
                    | "k"
                    | "o"
                    | "s"
                    | "u"
                    | "v"
                    | "z"
                    | "A"
                    | "I"
                    | "K"
                    | "O"
                    | "S"
                    | "U"
                    | "V"
                    | "Z"
            ))
}

/// Interpunkcia na konci slova: 2 = koniec vety či „; :“, 1 = čiarka, 0 = nič.
fn interpunkcia(slovo: &str) -> u8 {
    match slovo.chars().last() {
        Some('.' | '!' | '?' | '\u{2026}' | ';' | ':') => 2,
        Some(',') => 1,
        _ => 0,
    }
}

/// Bonus za rez za slovom s interpunkciou v znakoch posunu: za bodkou až 10 znakov (najviac 30 %
/// vety), za čiarkou až 6 (najviac 20 %).
fn bonus(slovo: &str, spolu: f64) -> f64 {
    match interpunkcia(slovo) {
        2 => (0.3 * spolu).min(10.0),
        1 => (0.2 * spolu).min(6.0),
        _ => 0.0,
    }
}

fn dlzka_bez_riadkov(text: &str) -> usize {
    text.chars().filter(|&c| c != '\n').count()
}

/// Dĺžka slov `a..b` spojených medzerou (v znakoch).
fn dlzka_slov(dlzky: &[usize], a: usize, b: usize) -> usize {
    if b <= a {
        0
    } else {
        dlzky[a..b].iter().sum::<usize>() + (b - a - 1)
    }
}

/// Niektorá časť je dlhšia než jej kapacita.
fn pretecie(slova: &[&str], rezy: &[usize], kapacity: &[f64]) -> bool {
    let dlzky: Vec<usize> = slova.iter().map(|s| s.chars().count()).collect();
    rezy.windows(2)
        .zip(kapacity)
        .any(|(w, &k)| dlzka_slov(&dlzky, w[0], w[1]) as f64 > k + 1e-9)
}

/// Rozdelí slová prekladu na `vahy.len()` častí podľa váh (podiel trvania): vráti hranice
/// `[0, r1, …, n]`. Rez je čo najbližšie k cieľu, radšej za interpunkciou, nikdy (ak sa dá) za
/// jednopísmenovou predložkou ani do prázdnej časti. S `kapacity` sa navyše trestá prekročenie
/// rýchlosti čítania – slová sa tak presunú do susednej časti tej istej vety.
fn rozdel_slova(slova: &[&str], vahy: &[f64], kapacity: Option<&[f64]>, cs_sk: bool) -> Vec<usize> {
    let k = vahy.len();
    let n = slova.len();
    if k <= 1 || n == 0 {
        let mut r = vec![0; k + 1];
        if k > 0 {
            r[k] = n;
        }
        return r;
    }
    let dlzky: Vec<usize> = slova.iter().map(|s| s.chars().count()).collect();
    let spolu = dlzka_slov(&dlzky, 0, n).max(1) as f64;
    let suma: f64 = vahy.iter().sum();
    let ciele: Vec<f64> = {
        let mut kum = 0.0;
        vahy.iter()
            .map(|v| {
                kum += if suma > 0.0 { v / suma } else { 1.0 / k as f64 };
                kum * spolu
            })
            .collect()
    };
    let cena_rezu = |j: usize, c: usize| -> f64 {
        // j = 0..k-1 je index rezu (za časťou j)
        let poz = dlzka_slov(&dlzky, 0, c) as f64 + if c > 0 && c < n { 0.5 } else { 0.0 };
        let mut cena = (poz - ciele[j]).abs() / spolu;
        if c > 0 && c < n {
            cena -= bonus(slova[c - 1], spolu) / spolu;
            if nerezat_za(slova[c - 1], cs_sk) {
                cena += 50.0;
            }
        }
        cena
    };
    let cena_casti = |j: usize, a: usize, b: usize| -> f64 {
        if b == a {
            return 100.0;
        }
        match kapacity {
            Some(kap) => {
                let navyse = dlzka_slov(&dlzky, a, b) as f64 - kap[j];
                if navyse > 0.0 {
                    3.0 * navyse / spolu
                } else {
                    0.0
                }
            }
            None => 0.0,
        }
    };
    // najlepsia[j][c] = najnižšia cena, keď prvých j častí končí za slovom c
    let mut najlepsia = vec![vec![f64::INFINITY; n + 1]; k + 1];
    let mut odkial = vec![vec![0usize; n + 1]; k + 1];
    najlepsia[0][0] = 0.0;
    for j in 1..=k {
        let rozsah: Vec<usize> = if j == k { vec![n] } else { (0..=n).collect() };
        for c in rozsah {
            let rez = if j < k { cena_rezu(j - 1, c) } else { 0.0 };
            for a in 0..=c {
                let pred = najlepsia[j - 1][a];
                if !pred.is_finite() {
                    continue;
                }
                let cena = pred + cena_casti(j - 1, a, c) + rez;
                if cena < najlepsia[j][c] {
                    najlepsia[j][c] = cena;
                    odkial[j][c] = a;
                }
            }
        }
    }
    let mut rezy = vec![0; k + 1];
    rezy[k] = n;
    let mut c = n;
    for j in (1..=k).rev() {
        c = odkial[j][c];
        rezy[j - 1] = c;
    }
    rezy
}

/// Zalomí text na dva riadky, keď je dlhší než `max` – rez na medzere čo najbližšie k stredu,
/// radšej za interpunkciou, nie za jednopísmenovou predložkou. Text sa nekráti; keď je dlhší než
/// dva riadky, riadky ostanú dlhšie (započíta sa v hlásení).
fn zalom(text: &str, max: usize, cs_sk: bool) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let slova: Vec<&str> = text.split(' ').filter(|s| !s.is_empty()).collect();
    if slova.len() < 2 {
        return text.to_string();
    }
    let dlzky: Vec<usize> = slova.iter().map(|s| s.chars().count()).collect();
    let n = slova.len();
    let mut najlepsi = (f64::INFINITY, 1);
    for b in 1..n {
        let l1 = dlzka_slov(&dlzky, 0, b);
        let l2 = dlzka_slov(&dlzky, b, n);
        let mut cena = (l1 as f64 - l2 as f64).abs();
        if l1.max(l2) > max {
            cena += 1000.0;
        } else {
            cena -= [0.0, 4.0, 6.0][usize::from(interpunkcia(slova[b - 1]))];
        }
        if nerezat_za(slova[b - 1], cs_sk) {
            cena += 500.0;
        }
        if cena < najlepsi.0 {
            najlepsi = (cena, b);
        }
    }
    let b = najlepsi.1;
    format!("{}\n{}", slova[..b].join(" "), slova[b..].join(" "))
}

#[cfg(test)]
mod skusky {
    use super::*;

    fn t(od: i64, do_: i64, text: &str) -> Titulok {
        Titulok {
            od,
            do_,
            text: text.into(),
        }
    }

    /// Falošný prekladač: zaznamená vety a vráti ich nezmenené.
    fn rovnaky(zaznam: &mut Vec<String>) -> impl FnMut(&[String]) -> Vysledok<Vec<String>> + '_ {
        move |v: &[String]| {
            zaznam.extend(v.iter().cloned());
            Ok(v.to_vec())
        }
    }

    fn autor() -> Volby {
        Volby {
            druh: Druh::Autor,
            ..Volby::default()
        }
    }

    fn auto() -> Volby {
        Volby {
            druh: Druh::Automaticke,
            ..Volby::default()
        }
    }

    fn texty(t: &[Titulok]) -> Vec<String> {
        t.iter().map(|x| x.text.clone()).collect()
    }

    fn slova(t: &[Titulok]) -> String {
        medzery(
            &t.iter()
                .map(|x| x.text.as_str())
                .collect::<Vec<_>>()
                .join(" "),
        )
    }

    #[test]
    fn interpunkcia_cez_hranice_titulkov() {
        let vstup = [
            t(0, 1500, "Вчера я пошёл"),
            t(1600, 3500, "в магазин за хлебом."),
            t(3600, 5000, "Там было много людей. А ты"),
            t(5100, 6000, "куда идёшь?"),
        ];
        let mut zaznam = Vec::new();
        let (out, h) =
            preloz_titulky(&vstup, "ru", "cs", &mut rovnaky(&mut zaznam), &autor()).unwrap();
        assert_eq!(
            zaznam,
            [
                "Вчера я пошёл в магазин за хлебом.",
                "Там было много людей.",
                "А ты куда идёшь?"
            ]
        );
        assert!(h.autor);
        assert_eq!((h.vety, h.titulky), (3, 4));
        // časy sa nezmenili a text sa nestratil
        for (a, b) in vstup.iter().zip(&out) {
            assert_eq!((a.od, a.do_), (b.od, b.do_));
        }
        assert_eq!(slova(&out), slova(&vstup));
        assert_eq!(out[2].text, "Там было много людей. А ты");
    }

    #[test]
    fn zistenie_druhu() {
        let s = [t(0, 1000, "Привет."), t(1100, 2000, "Как дела?")];
        assert!(Rozbor::new(&s, &Volby::default()).hlasenie().autor);
        let bez = [t(0, 1000, "привет как"), t(1100, 2000, "дела у тебя")];
        assert!(!Rozbor::new(&bez, &Volby::default()).hlasenie().autor);
    }

    #[test]
    fn automaticke_titulky_podla_pauzy_a_dlzky() {
        // pauza 0,8 s pred tretím titulkom; potom štyri titulky tesne za sebou (najviac 3)
        let vstup = [
            t(0, 1000, "ну вот мы и"),
            t(1100, 2000, "приехали домой"),
            t(2800, 3500, "сейчас будем"),
            t(3600, 4200, "готовить ужин"),
            t(4300, 5000, "из картошки"),
            t(5100, 6000, "и грибов"),
        ];
        let mut zaznam = Vec::new();
        let (out, h) =
            preloz_titulky(&vstup, "ru", "cs", &mut rovnaky(&mut zaznam), &auto()).unwrap();
        assert_eq!(
            zaznam,
            [
                "ну вот мы и приехали домой",
                "сейчас будем готовить ужин из картошки",
                "и грибов"
            ]
        );
        assert!(!h.autor);
        assert_eq!(out.len(), 6);
        assert_eq!(slova(&out), slova(&vstup));

        // 20 slov: tretí titulok by úsek predĺžil na 21 slov
        let desat = "раз два три четыре пять шесть семь восемь девять десять";
        let vstup = [
            t(0, 3000, desat),
            t(3100, 6000, desat),
            t(6100, 7000, "одиннадцать"),
        ];
        let mut zaznam = Vec::new();
        preloz_titulky(&vstup, "ru", "en", &mut rovnaky(&mut zaznam), &auto()).unwrap();
        assert_eq!(zaznam, [format!("{desat} {desat}"), "одиннадцать".into()]);
    }

    #[test]
    fn titulky_autora_bez_interpunkcie_sa_delia_ako_automaticke() {
        let vstup: Vec<Titulok> = (0..7)
            .map(|i| t(i * 1000, i * 1000 + 900, &format!("слово{i} ещё")))
            .collect();
        let mut zaznam = Vec::new();
        preloz_titulky(&vstup, "ru", "cs", &mut rovnaky(&mut zaznam), &autor()).unwrap();
        assert_eq!(zaznam.len(), 3, "{zaznam:?}");
    }

    #[test]
    fn dialog_ostava_zvlast() {
        let vstup = [
            t(0, 1000, "Он сказал, что"),
            t(1100, 3000, "- Ты идёшь?\n– Да, иду. Сейчас."),
            t(3100, 4000, "придёт позже."),
        ];
        let mut zaznam = Vec::new();
        let mut predpona = |v: &[String]| -> Vysledok<Vec<String>> {
            zaznam.extend(v.iter().cloned());
            Ok(v.iter().map(|s| format!("CS {s}")).collect())
        };
        let (out, _) = preloz_titulky(&vstup, "ru", "cs", &mut predpona, &autor()).unwrap();
        assert_eq!(
            zaznam,
            [
                "Он сказал, что",
                "Ты идёшь?",
                "Да, иду.",
                "Сейчас.",
                "придёт позже."
            ]
        );
        assert_eq!(out[1].text, "- CS Ты идёшь?\n– CS Да, иду. CS Сейчас.");
        assert_eq!(out[0].text, "CS Он сказал, что");
    }

    #[test]
    fn rovnaka_veta_sa_preklada_raz() {
        let vstup = [
            t(0, 1000, "Спасибо."),
            t(2000, 3000, "Пожалуйста."),
            t(4000, 5000, "Спасибо."),
            t(6000, 7000, "<i>Спасибо.</i>"),
        ];
        let mut zaznam = Vec::new();
        let (out, h) =
            preloz_titulky(&vstup, "ru", "cs", &mut rovnaky(&mut zaznam), &autor()).unwrap();
        assert_eq!(zaznam, ["Спасибо.", "Пожалуйста."]);
        assert_eq!((h.vety, h.preklady, h.titulky), (4, 2, 4));
        assert_eq!(out[3].text, "Спасибо.");
    }

    #[test]
    fn preklad_sa_deli_podla_trvania() {
        // veta cez dva titulky: 1 s a 3 s → prvý dostane asi štvrtinu slov
        let vstup = [t(0, 1000, "Мы долго"), t(1000, 4000, "шли по лесу.")];
        let mut pevny = |v: &[String]| -> Vysledok<Vec<String>> {
            Ok(v.iter()
                .map(|_| "aa bb cc dd ee ff gg hh".to_string())
                .collect())
        };
        let (out, h) = preloz_titulky(&vstup, "ru", "en", &mut pevny, &autor()).unwrap();
        assert_eq!(texty(&out), ["aa bb", "cc dd ee ff gg hh"]);
        assert_eq!(h.presuny, 0);
        // rez radšej za čiarkou, keď je blízko
        let mut s_ciarkou = |v: &[String]| -> Vysledok<Vec<String>> {
            Ok(v.iter()
                .map(|_| "aa bb cc, dd ee ff gg hh".to_string())
                .collect())
        };
        let (out, _) = preloz_titulky(&vstup, "ru", "en", &mut s_ciarkou, &autor()).unwrap();
        assert_eq!(texty(&out), ["aa bb cc,", "dd ee ff gg hh"]);
    }

    #[test]
    fn jednopismenova_predlozka_neostava_na_konci() {
        let vstup = [t(0, 2000, "Мы шли"), t(2000, 4000, "ночью домой.")];
        let mut pevny = |v: &[String]| -> Vysledok<Vec<String>> {
            Ok(v.iter()
                .map(|_| "Šli jsme v noci domů".to_string())
                .collect())
        };
        let (out, _) = preloz_titulky(&vstup, "ru", "cs", &mut pevny, &autor()).unwrap();
        assert_eq!(texty(&out), ["Šli jsme", "v noci domů"]);
        // v angličtine pravidlo neplatí
        let rozbor = Rozbor::new(&vstup, &autor());
        let (out, _) = rozbor
            .poskladaj(&["aaaa bbbb c dddddddddd".into()], "en", &autor())
            .unwrap();
        assert_eq!(texty(&out), ["aaaa bbbb c", "dddddddddd"]);
        let (out, _) = rozbor
            .poskladaj(&["aaaa bbbb v dddddddddd".into()], "sk", &autor())
            .unwrap();
        assert_eq!(texty(&out), ["aaaa bbbb", "v dddddddddd"]);
    }

    #[test]
    fn zalomenie_na_dva_riadky() {
        let vstup = [t(0, 5000, "Длинная фраза.")];
        let rozbor = Rozbor::new(&vstup, &autor());
        let dlhy = "Včera večer jsme šli s kamarády do kina a potom k nám domů";
        let (out, h) = rozbor.poskladaj(&[dlhy.into()], "cs", &autor()).unwrap();
        let riadky: Vec<&str> = out[0].text.split('\n').collect();
        assert_eq!(riadky.len(), 2, "{}", out[0].text);
        assert!(riadky.iter().all(|r| r.chars().count() <= 42));
        let (a, b) = (riadky[0].chars().count(), riadky[1].chars().count());
        assert!(a.abs_diff(b) <= 12, "{riadky:?}");
        for r in &riadky {
            let posledne = r.split(' ').next_back().unwrap();
            assert!(!nerezat_za(posledne, true), "{riadky:?}");
        }
        assert_eq!(out[0].text.replace('\n', " "), dlhy);
        assert_eq!(h.dlhe, 0);
        // krátky text ostane v jednom riadku
        let (out, _) = rozbor
            .poskladaj(&["Dobrý večer.".into()], "cs", &autor())
            .unwrap();
        assert_eq!(out[0].text, "Dobrý večer.");
        // príliš dlhý text sa nekráti, len započíta
        let (out, h) = rozbor
            .poskladaj(&[format!("{dlhy} {dlhy}")], "cs", &autor())
            .unwrap();
        assert_eq!(out[0].text.replace('\n', " "), format!("{dlhy} {dlhy}"));
        assert_eq!(h.dlhe, 1);
    }

    #[test]
    fn rychlost_citania_presun_a_predlzenie() {
        // veta cez dva titulky (1 s → najviac 20 znakov, a 3 s): rez za čiarkou by dal prvému
        // 24 znakov (24 zn/s), preto sa slovo presunie do druhého titulku tej istej vety
        let vstup = [
            t(0, 1000, "Мы пойдём"),
            t(1000, 4000, "домой, ещё сегодня вечером."),
        ];
        let preklad = "aaaa bbbb cccc dddd eeee, ffff gggg hhhh iiii jjjj kkkk llll mmmm nnnn oooo";
        let (out, h) = Rozbor::new(&vstup, &autor())
            .poskladaj(&[preklad.into()], "en", &autor())
            .unwrap();
        assert_eq!(out[0].text, "aaaa bbbb cccc dddd");
        assert_eq!(slova(&out), preklad);
        assert_eq!((out[0].od, out[0].do_), (0, 1000));
        assert_eq!((out[1].od, out[1].do_), (1000, 4000));
        assert_eq!((h.presuny, h.predlzenia, h.rychle), (1, 0, 0));
        // s dlhším prvým titulkom (1,25 s → 25 znakov) ostane rez za čiarkou
        let vstup = [
            t(0, 1250, "Мы пойдём"),
            t(1250, 4250, "домой, ещё сегодня вечером."),
        ];
        let (out, h) = Rozbor::new(&vstup, &autor())
            .poskladaj(&[preklad.into()], "en", &autor())
            .unwrap();
        assert_eq!(out[0].text, "aaaa bbbb cccc dddd eeee,");
        assert_eq!(h.presuny, 0);

        // jeden rýchly titulok s voľnou medzerou: koniec sa predĺži, nie cez ďalší titulok
        let vstup = [
            t(0, 1000, "Быстро."),
            t(3000, 4000, "Медленно."),
            t(4000, 4500, "Конец."),
        ];
        let rozbor = Rozbor::new(&vstup, &autor());
        let tridsat = "Toto je dosť dlhý text na 1 s"; // 29 znakov
        let (out, h) = rozbor
            .poskladaj(
                &[
                    tridsat.into(),
                    "Pomaly.".into(),
                    "Toto je dlhý koniec.".into(),
                ],
                "sk",
                &autor(),
            )
            .unwrap();
        assert_eq!((out[0].od, out[0].do_), (0, 1450));
        assert_eq!((out[1].od, out[1].do_), (3000, 4000));
        // posledný titulok: medzera za ním je voľná
        assert_eq!((out[2].od, out[2].do_), (4000, 5000));
        assert_eq!((h.predlzenia, h.rychle), (2, 0));
        assert_eq!(out[0].text, tridsat);

        // bez medzery (ďalší titulok hneď nasleduje) sa len započíta
        let vstup = [t(0, 1000, "Быстро."), t(1000, 2000, "Дальше.")];
        let rozbor = Rozbor::new(&vstup, &autor());
        let (out, h) = rozbor
            .poskladaj(&[tridsat.into(), "Ďalej.".into()], "sk", &autor())
            .unwrap();
        assert_eq!((out[0].od, out[0].do_), (0, 1000));
        assert_eq!((h.predlzenia, h.rychle), (0, 1));
        assert_eq!(out[0].text, tridsat);
    }

    #[test]
    fn ocistenie_a_prazdne_titulky() {
        let vstup = [
            t(
                0,
                1000,
                "{\\an8}<i>Привет</i>,   <font color=\"#fff\">мир</font>!</s>",
            ),
            t(1100, 2000, "   "),
            t(2100, 3000, "<i></i><pad>"),
            t(3100, 4000, "Ну &amp; что<unk>?\\NДа."),
        ];
        let mut zaznam = Vec::new();
        let (out, h) =
            preloz_titulky(&vstup, "ru", "cs", &mut rovnaky(&mut zaznam), &autor()).unwrap();
        assert_eq!(zaznam, ["Привет, мир!", "Ну & что?", "Да."]);
        assert_eq!(h.prazdne, 2);
        assert_eq!((h.vstup, h.titulky), (4, 2));
        assert_eq!(texty(&out), ["Привет, мир!", "Ну & что? Да."]);
        assert_eq!((out[1].od, out[1].do_), (3100, 4000));
        // aj z prekladu zmiznú značky modelu
        let rozbor = Rozbor::new(&[t(0, 2000, "Привет.")], &autor());
        let (out, _) = rozbor
            .poskladaj(&["Ahoj <unk> světe</s>".into()], "cs", &autor())
            .unwrap();
        assert_eq!(out[0].text, "Ahoj světe");
    }

    #[test]
    fn znacka_novej_reci_ostava() {
        let vstup = [
            t(0, 1000, "привет как дела"),
            t(1100, 2000, ">> нормально спасибо"),
        ];
        let mut zaznam = Vec::new();
        let (out, _) =
            preloz_titulky(&vstup, "ru", "cs", &mut rovnaky(&mut zaznam), &auto()).unwrap();
        assert_eq!(zaznam, ["привет как дела", ">> нормально спасибо"]);
        assert!(out[1].text.starts_with(">> "));
        // za „>>“ sa nereže ani pri delení vety
        let r = rozdel_slova(&[">>", "Dobré", "ráno"], &[1.0, 9.0], None, false);
        assert_eq!(r, [0, 2, 3]);
    }

    #[test]
    fn poznamky_v_hranatych_zatvorkach() {
        let vstup = [
            t(0, 2000, "[музыка]"),
            t(2100, 3000, "[смех] ну и шутка"),
            t(3100, 4000, "[аплодисменты]"),
        ];
        let mut zaznam = Vec::new();
        let (out, h) =
            preloz_titulky(&vstup, "ru", "cs", &mut rovnaky(&mut zaznam), &auto()).unwrap();
        assert_eq!(zaznam, ["ну и шутка"]);
        assert_eq!(texty(&out), ["ну и шутка"]);
        assert_eq!((h.poznamky_vynechane, h.poznamky_zachovane), (3, 0));

        let volby = Volby {
            poznamky: Poznamky::Samostatne,
            ..auto()
        };
        let mut slovnik = |v: &[String]| -> Vysledok<Vec<String>> {
            Ok(v.iter()
                .map(|s| match s.as_str() {
                    "музыка" => "Hudba.".to_string(),
                    "аплодисменты" => "Potlesk".to_string(),
                    _ => format!("CS {s}"),
                })
                .collect())
        };
        let (out, h) = preloz_titulky(&vstup, "ru", "cs", &mut slovnik, &volby).unwrap();
        assert_eq!(texty(&out), ["[hudba]", "CS ну и шутка", "[potlesk]"]);
        assert_eq!((h.poznamky_vynechane, h.poznamky_zachovane), (1, 2));
        assert_eq!(h.vety, 1);
        assert_eq!((out[0].od, out[0].do_), (0, 2000));
    }

    #[test]
    fn slovencina_z_ceskych_viet() {
        let vstup = [
            t(0, 1500, "Вчера мы ходили"),
            t(1600, 3000, "в кино."),
            t(3100, 5000, "Было здорово."),
        ];
        let mut volania: Vec<(String, String, Vec<String>)> = Vec::new();
        let mut preloz = |z: &str, do_: &str, v: &[String]| -> Vysledok<Vec<String>> {
            volania.push((z.into(), do_.into(), v.to_vec()));
            Ok(v.iter()
                .map(|s| format!("{} {s}", do_.to_uppercase()))
                .collect())
        };
        let out = preloz_titulky_viac(&vstup, "ru", &["sk", "cs"], &mut preloz, &autor()).unwrap();
        let vety_ru = vec![
            "Вчера мы ходили в кино.".to_string(),
            "Было здорово.".into(),
        ];
        let vety_cs: Vec<String> = vety_ru.iter().map(|s| format!("CS {s}")).collect();
        assert_eq!(
            volania,
            [
                ("ru".into(), "cs".into(), vety_ru),
                ("cs".into(), "sk".into(), vety_cs)
            ]
        );
        // výsledok v poradí cieľov, SK z celých českých viet rozdelených do pôvodných titulkov
        assert_eq!((out[0].jazyk.as_str(), out[0].zdroj.as_str()), ("sk", "cs"));
        assert_eq!((out[1].jazyk.as_str(), out[1].zdroj.as_str()), ("cs", "ru"));
        assert_eq!(out[0].titulky.len(), 3);
        assert_eq!(
            slova(&out[0].titulky),
            "SK CS Вчера мы ходили в кино. SK CS Было здорово."
        );
        for p in &out {
            for (a, b) in vstup.iter().zip(&p.titulky) {
                assert_eq!((a.od, a.do_), (b.od, b.do_));
            }
        }

        // len SK: priamo z ruštiny (trasu cez češtinu si spraví prekladač)
        assert_eq!(retaz("ru", &["sk"]), [("sk".into(), "ru".into())]);
        assert_eq!(
            retaz("ru", &["en", "sk", "cs"]),
            [
                ("cs".to_string(), "ru".to_string()),
                ("en".into(), "ru".into()),
                ("sk".into(), "cs".into())
            ]
        );
        // z češtiny: SK priamo, CS sa neprekladá
        assert_eq!(
            retaz("cs", &["cs", "sk"]),
            [
                ("cs".to_string(), "cs".to_string()),
                ("sk".into(), "cs".into())
            ]
        );
    }

    #[test]
    fn zly_pocet_prekladov_je_chyba() {
        let mut zly = |_: &[String]| -> Vysledok<Vec<String>> { Ok(vec![]) };
        let vstup = [t(0, 1000, "Привет.")];
        assert!(preloz_titulky(&vstup, "ru", "cs", &mut zly, &autor()).is_err());
        // prázdne titulky sa neprekladajú vôbec
        let mut nikdy = |_: &[String]| -> Vysledok<Vec<String>> { panic!("nemá sa volať") };
        let (out, h) =
            preloz_titulky(&[t(0, 1000, " ")], "ru", "cs", &mut nikdy, &autor()).unwrap();
        assert!(out.is_empty());
        assert_eq!(h.prazdne, 1);
    }

    /// Ručná skúška so skutočnými modelmi z vydania IRIS 0.6.2 (nie sú v repozitári):
    /// `KOMETA_MODELY_IRIS=/priečinok/s/modelmi cargo test --release -p kometa-jadro titulky_skutocne -- --ignored --nocapture`
    #[test]
    #[ignore = "potrebuje skutočné modely IRIS (premenná KOMETA_MODELY_IRIS)"]
    fn titulky_skutocne_modely() {
        use super::super::prekladac::{Balicky, PrekladTrasou};
        let priecinok = std::env::var("KOMETA_MODELY_IRIS").expect("KOMETA_MODELY_IRIS");
        let b = Balicky::new(std::path::Path::new(&priecinok));
        let vstup = [
            t(0, 1800, "Вчера вечером мы с друзьями"),
            t(1900, 3600, "ходили в новый кинотеатр."),
            t(3700, 5200, "Фильм начинается в восемь часов."),
            t(5300, 7000, "- Ты пойдёшь с нами?\n- Да, конечно."),
            t(7100, 8000, "[музыка]"),
            t(8100, 9500, ">> Доброе утро."),
        ];
        let mut preloz = |z: &str, do_: &str, v: &[String]| -> Vysledok<Vec<String>> {
            let trasa = b
                .trasa(z, do_)
                .ok_or_else(|| Chyba::Ine(format!("chýba model {z}→{do_}")))?;
            let p = PrekladTrasou::nacitaj(&b, trasa)?;
            let texty: Vec<&str> = v.iter().map(String::as_str).collect();
            p.preloz_texty(&texty, None)
        };
        let out = preloz_titulky_viac(&vstup, "ru", &["cs", "sk"], &mut preloz, &Volby::default())
            .unwrap();
        for p in &out {
            eprintln!("== {} (z {}) – {}", p.jazyk, p.zdroj, p.hlasenie);
            for x in &p.titulky {
                eprintln!("{}–{}: {}", x.od, x.do_, x.text.replace('\n', " | "));
            }
            assert_eq!(p.titulky.len(), 5);
            assert!(p.titulky.iter().all(|x| !x.text.trim().is_empty()));
            assert!(p.titulky[4].text.starts_with(">>"));
        }
    }
}
