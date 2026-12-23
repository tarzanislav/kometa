//! Preklad titulkov po vetách – čistá logika bez modelu (krok I3).
//!
//! Prekladač prekladá vety, titulky však vety nie sú: veta autora často pokračuje v ďalšom titulku
//! a automatické titulky (rozpoznaná reč) nemajú interpunkciu vôbec. Preto sa titulky najprv
//! **očistia** (značky HTML/ASS, `{\an8}`, `</s>`, `<pad>`, `<unk>`, poznámky v hranatých
//! zátvorkách, medzery), potom sa z nich **postavia vety** – pri titulkoch s interpunkciou podľa
//! [`super::vety`] aj cez hranice titulkov, pri automatických podľa pauzy (≥ 0,6 s), najviac
//! 3 titulky alebo 20 slov na úsek; riadky dialógu („– …“) ostávajú zvlášť – a rovnaká veta sa
//! prekladá raz. Preklad vety sa **rozdelí späť** medzi jej titulky podľa ich trvania a zalomí sa
//! na 2 × 42 znakov.
//!
//! **Kde sa delí** (riadky aj titulky) určujú váhy, nie zákazy; pri konflikte vyhráva vyššie:
//! 1. text sa nikdy nekráti,
//! 2. dĺžka riadka (2 × 42 znakov),
//! 3. rýchlosť čítania (20 znakov za sekundu),
//! 4. zvratné zámeno pri svojom slovese, predložka a spojka pri ďalšom slove (čeština, slovenčina),
//! 5. číslo s jednotkou, meno a priezvisko, dátum a skratka spolu (čeština, slovenčina),
//! 6. rez za čiarkou alebo na konci vety,
//! 7. vyvážené riadky, pri titulkoch podiel podľa trvania.
//!
//! Keď sa pri delení vety medzi titulky nedá splniť všetko, ide sa po krokoch: (1) celá veta sa
//! rozloží nanovo cez všetky jej titulky, (2) dva veľmi krátke titulky bez pauzy sa spoja, ak sa ich
//! text zmestí do jedného riadka, (3) koniec titulku sa predĺži do voľnej medzery (najviac 0,5 s,
//! odstup 80 ms), (4) rýchlosť sa prekročí najviac o 10 %, (5) až potom ostane slovo na konci titulku.
//! Rýchlosť sa počíta za celý titulok; keď je v ňom aj iná veta, táto v ňom nemusí mať nič (namiesto
//! osamoteného „V“ na konci).
//! Titulok, ktorý je aj tak príliš rýchly, sa predĺži do celej voľnej medzery. **Časy titulkov sa inak
//! nemenia.** Kroky 2 a 3 vypínajú [`Volby::spajat`] a [`Volby::predlzit_ms`].
//! (Predĺženie príliš rýchleho titulku ostáva.)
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
    /// smú sa spojiť dva veľmi krátke titulky tej istej vety (mení počet titulkov)
    pub spajat: bool,
    /// o koľko (ms) sa pri delení vety smie rátať s predĺžením titulku do voľnej medzery
    pub predlzit_ms: i64,
}

/// Spájajú sa len titulky najviac takto dlhé (ms).
const SPOJIT_TRVANIE_MS: i64 = 1500;
/// Väčšia medzera medzi titulkami (ms) je pauza – cez ňu sa titulky nespájajú.
const SPOJIT_MEDZERA_MS: i64 = 100;
/// Odstup od ďalšieho titulku (ms), ktorý ostane pri predĺžení kvôli deleniu vety.
const ODSTUP_MS: i64 = 80;
/// O koľko sa smie prekročiť rýchlosť čítania, aby slovo neostalo na konci titulku.
const TOLERANCIA_RYCHLOSTI: f64 = 1.1;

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
            spajat: true,
            predlzit_ms: 500,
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
    /// dvojíc veľmi krátkych titulkov spojených do jedného
    pub spojene: usize,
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
            "{} titulkov → {} ({}), viet {} (na preklad {}), presuny {}, predĺženia {}, spojené {}, nad limit zn/s {}, dlhé {}, poznámky vynechané {} / ponechané {}, prázdne {}",
            self.vstup,
            self.titulky,
            if self.autor { "autor" } else { "automatické" },
            self.vety,
            self.preklady,
            self.presuny,
            self.predlzenia,
            self.spojene,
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
    /// (v češtine a slovenčine rozhoduje o predložkách, spojkách a zvratných zámenách). Titulkov môže
    /// byť menej než na vstupe: prázdne sa vynechajú a veľmi krátke sa môžu spojiť.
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
        let rec = Rec::podla(jazyk);
        let mut h = self.hlasenie();
        // koniec titulku po spojení s nasledujúcim
        let mut konce: Vec<i64> = self.titulky.iter().map(|t| t.do_).collect();

        let preklady: Vec<String> = self
            .vety
            .iter()
            .map(|v| {
                let preklad = ocisti_preklad(&preklady[v.kluc]);
                if v.poznamka {
                    uprav_poznamku(&preklad)
                } else {
                    preklad
                }
            })
            .collect();

        // preklad každej vety rozdelený na časti (jedna časť = jeden titulok)
        let mut casti: Vec<Vec<String>> = Vec::with_capacity(self.vety.len());
        for (v, preklad) in self.vety.iter().zip(&preklady) {
            if v.casti.len() == 1 {
                casti.push(vec![preklad.clone()]);
                continue;
            }
            let slova: Vec<&str> = preklad.split_whitespace().collect();
            let zlomy = zlomy(&slova, rec, false);
            let useky = self.useky(&preklady, &casti, volby);
            let (mut rezy, presuny) = rozdel_vetu(&slova, &zlomy, &useky);
            h.presuny += presuny;
            if volby.spajat && vazby_v_rozpore(&slova, &zlomy, &rezy, &useky) {
                if let Some((i, nove)) = self.spoj(v, &slova, &zlomy, &useky, volby) {
                    let (prvy, druhy) = (v.casti[i].titulok, v.casti[i + 1].titulok);
                    konce[prvy] = konce[prvy].max(konce[druhy]);
                    h.spojene += 1;
                    rezy = nove;
                }
            }
            casti.push(
                rezy.windows(2)
                    .map(|w| slova[w[0]..w[1]].join(" "))
                    .collect(),
            );
        }

        let mut out: Vec<Titulok> = Vec::with_capacity(self.titulky.len());
        for (t, &koniec) in self.titulky.iter().zip(&konce) {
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
                // prvé slovo titulku nemusí byť začiatok vety (veta pokračuje z predošlého)
                let pokracuje = t.kusy.first().is_some_and(|k| k.cast > 0);
                zalom(&riadky.join(" "), volby.znakov_na_riadok, rec, pokracuje)
            };
            if text.is_empty() {
                continue;
            }
            out.push(Titulok {
                od: t.od,
                do_: koniec,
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

    /// Titulky vety, ktorá je na rade (`casti.len()`), ako úseky na delenie: váha a koľko znakov sa
    /// v nich dá prečítať popri iných vetách toho istého titulku. `casti` = predošlé vety už rozdelené.
    fn useky(&self, preklady: &[String], casti: &[Vec<String>], volby: &Volby) -> Vec<Usek> {
        let tato = casti.len();
        let max = (volby.riadkov * volby.znakov_na_riadok) as f64;
        self.vety[tato]
            .casti
            .iter()
            .map(|c| {
                let t = &self.titulky[c.titulok];
                let volno = match self.titulky.get(c.titulok + 1) {
                    Some(d) => (d.od - ODSTUP_MS - t.do_).clamp(0, volby.predlzit_ms),
                    None => volby.predlzit_ms,
                };
                let trvanie = (t.do_ - t.od).max(1) as f64;
                let mut usek = Usek::novy(trvanie, volno as f64, volby.znakov_za_sekundu, max);
                usek.vaha = c.vaha;
                for kus in t.kusy.iter().filter(|k| k.veta != tato) {
                    let ina = &self.vety[kus.veta].casti;
                    let cely = preklady[kus.veta].chars().count() as f64;
                    let znakov = if let Some(hotova) = casti.get(kus.veta) {
                        hotova[kus.cast].chars().count() as f64
                    } else {
                        // ešte nerozdelená veta: odhad podľa trvania
                        let suma: f64 = ina.iter().map(|c| c.vaha).sum();
                        cely * ina[kus.cast].vaha / suma.max(1.0)
                    };
                    let isty = casti.get(kus.veta).is_some() || ina.len() == 1;
                    usek.moze_prazdny |= isty && znakov > 0.0;
                    usek.kapacita = (usek.kapacita - znakov - 1.0).max(0.0);
                    usek.najviac = (usek.najviac - znakov - 1.0).max(0.0);
                }
                usek
            })
            .collect()
    }

    /// Skúsi spojiť dva susedné veľmi krátke titulky vety (bez pauzy, len s touto vetou, spolu na
    /// jeden riadok) tak, aby bolo splnené všetko. Vráti index prvého z nich a hranice všetkých
    /// častí – druhý zo spojených ostane prázdny.
    fn spoj(
        &self,
        v: &Veta,
        slova: &[&str],
        zlomy: &[Zlom],
        useky: &[Usek],
        volby: &Volby,
    ) -> Option<(usize, Vec<usize>)> {
        let kratky = |c: &Cast| {
            let t = &self.titulky[c.titulok];
            t.kusy.len() == 1 && !t.riadky_zvlast && t.do_ - t.od <= SPOJIT_TRVANIE_MS
        };
        (0..v.casti.len() - 1).find_map(|i| {
            let (a, b) = (&v.casti[i], &v.casti[i + 1]);
            let (ta, tb) = (&self.titulky[a.titulok], &self.titulky[b.titulok]);
            if !kratky(a) || !kratky(b) || tb.od - ta.do_ > SPOJIT_MEDZERA_MS {
                return None;
            }
            let spolu = (tb.do_.max(ta.do_) - ta.od).max(1) as f64;
            let riadok = volby.znakov_na_riadok as f64;
            let mut nove = useky.to_vec();
            nove[i] = Usek::novy(spolu, 0.0, volby.znakov_za_sekundu, riadok);
            nove.remove(i + 1);
            let (mut rezy, _) = rozdel_vetu(slova, zlomy, &nove);
            if !v_poriadku(slova, zlomy, &rezy, &nove) {
                return None;
            }
            rezy.insert(i + 1, rezy[i + 1]);
            Some((i, rezy))
        })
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

/// Jazyk, pre ktorý platia pravidlá delenia (4) a (5) z úvodu súboru.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rec {
    Cs,
    Sk,
}

impl Rec {
    fn podla(jazyk: &str) -> Option<Self> {
        match zaklad(jazyk).as_str() {
            "cs" | "cz" | "ces" | "cze" => Some(Rec::Cs),
            "sk" | "slk" | "slo" => Some(Rec::Sk),
            _ => None,
        }
    }
}

/// Predložky a spojky, ktoré nesmú ostať na konci riadka ani titulku.
const VIAZE_OBE: &[&str] = &[
    "a", "i", "k", "o", "s", "u", "v", "z", "na", "do", "od", "po", "pod", "nad", "za", "bez",
    "že", "ale", "aby", "proti",
];
const VIAZE_SK: &[&str] = &[
    "pri", "pre", "pred", "zo", "so", "ku", "vo", "cez", "keď", "medzi", "okrem", "podľa", "počas",
    "vedľa", "kvôli",
];
const VIAZE_CS: &[&str] = &[
    "při", "pro", "před", "ze", "ke", "ve", "přes", "když", "mezi", "kromě", "podle", "během",
    "vedle", "kvůli",
];
/// Spojky, za ktorými už býva iné sloveso – hľadanie slovesa k zámenu sa pri nich zastaví.
const SPOJKY: &[&str] = &[
    "a", "i", "že", "ale", "aby", "keď", "když", "alebo", "nebo", "ani", "lebo",
];
/// Krátke slová, ktoré bývajú medzi slovesom a zvratným zámenom („vrátil som sa“).
const PRIKLONKY: &[&str] = &[
    "som", "si", "sme", "ste", "by", "jsem", "jsi", "jsme", "jste", "bych", "bys", "bychom",
    "byste",
];
/// Príslovky na s/z, pred ktorými je české „se“ zámeno, nie predložka („vrátil se zpět“).
const PRISLOVKY_CS: &[&str] = &[
    "zpět",
    "zpátky",
    "zase",
    "znovu",
    "zde",
    "sem",
    "spolu",
    "společně",
    "stále",
    "skoro",
    "snad",
];
/// Slová, pred ktorými je české „se“ vždy predložka (okrem slov na s/z/š/ž).
const PO_PREDLOZKE_SE: &[&str] = &[
    "mnou", "vším", "všemi", "všim", "psem", "psy", "lvem", "lvy", "dvěma", "třemi", "čtyřmi",
];
/// Skratky, ktoré patria k ďalšiemu slovu („r. 1961“, „napr. dnes“).
const SKRATKY: &[&str] = &[
    "r.", "č.", "str.", "sv.", "napr.", "např.", "tzv.", "tj.", "ing.", "mgr.", "bc.", "dr.",
    "prof.", "doc.", "mudr.", "judr.", "rndr.", "phdr.", "gen.", "plk.", "pplk.", "mjr.", "kpt.",
    "por.", "npor.", "ul.", "nám.", "obr.", "tab.", "kap.", "hl.", "max.", "min.", "mil.", "mld.",
    "tis.", "roč.", "odst.", "cca",
];
/// Začiatky titulov a povolaní, za ktorými býva iniciála („pán J. Novák“, „inžiniera J. Nováka“).
const TITULY: &[&str] = &[
    "pán",
    "pan",
    "slečn",
    "doktor",
    "profesor",
    "inžinier",
    "inžen",
    "docent",
    "generál",
    "plukovn",
    "major",
    "kapitán",
    "poručík",
    "prezident",
    "minist",
    "veliteľ",
    "velitel",
    "kozmonaut",
    "kosmonaut",
    "astronaut",
    "konštruktér",
    "konstruktér",
    "akademik",
    "spisovateľ",
    "spisovatel",
];
/// Slová, za ktorými je písmeno označením, nie iniciálou („vitamín C.“).
const OZNACENIA: &[&str] = &[
    "vitamín",
    "vitamin",
    "hepatit",
    "skupin",
    "tried",
    "třid",
    "tříd",
    "kategóri",
    "kategori",
    "typ",
    "bod",
    "blok",
    "sektor",
    "plán",
    "variant",
];
/// Značky jednotiek („s“ tu nie je – je to aj predložka: „v roku 1961 s posádkou“).
const ZNACKY_JEDNOTIEK: &[&str] = &[
    "%", "‰", "°", "°C", "°F", "€", "$", "£", "Kč", "Kčs", "Sk", "EUR", "USD", "km", "m", "cm",
    "mm", "µm", "nm", "km/h", "m/s", "km/s", "kg", "g", "mg", "t", "l", "ml", "hl", "h", "hod",
    "min", "ms", "ha", "m²", "m³", "km²", "V", "kV", "W", "kW", "MW", "GW", "kWh", "Hz", "kHz",
    "MHz", "GHz", "Pa", "hPa", "kPa", "MPa", "J", "kJ", "N", "kN", "K", "kB", "MB", "GB", "TB",
    "tis", "mil", "mld", "ks",
];
/// Začiatky vypísaných jednotiek a veličín („metrov“, „kilometrů“, „hodinách“).
const ZACIATKY_JEDNOTIEK: &[&str] = &[
    "metr", "metro", "meter", "kilomet", "centimet", "milimet", "kilogram", "gram", "liter",
    "litr", "ton", "stup", "sekund", "minút", "minut", "hodin", "hodín", "percent", "procent",
    "tisíc", "milión", "milion", "miliard", "miliárd", "eur", "korun", "korún", "dolár", "dolar",
    "wat", "kilowat", "megawat", "volt", "uzl", "uzol", "míľ", "mil", "mílí", "palc", "stôp",
    "stop", "ľud", "lid", "osob", "osôb",
];
/// Vypísané jednotky, ktorých začiatok by bol priveľmi všeobecný.
const CASOVE_JEDNOTKY: &[&str] = &[
    "deň",
    "dni",
    "dní",
    "dňoch",
    "dňami",
    "den",
    "dny",
    "dnů",
    "dnech",
    "týždne",
    "týždňov",
    "týždňoch",
    "týdny",
    "týdnů",
    "týdnech",
    "mesiac",
    "mesiace",
    "mesiacov",
    "mesiacoch",
    "měsíc",
    "měsíce",
    "měsíců",
    "měsících",
    "rok",
    "roky",
    "rokov",
    "rokoch",
    "roků",
    "let",
    "letech",
];
/// Podstatné mená a príslovky (bez koncového a/o/i/y), ktoré vyzerajú ako tvar slovesa na -l.
const NIE_SLOVESA: &[&str] = &[
    "škol",
    "sil",
    "síl",
    "skal",
    "vil",
    "čísl",
    "svetl",
    "světl",
    "skl",
    "mydl",
    "mýdl",
    "krídl",
    "křídl",
    "tel",
    "těl",
    "tiel",
    "čel",
    "kol",
    "okol",
    "chvíl",
    "jestl",
    "cel",
    "zcel",
    "cíl",
    "tabul",
    "hal",
    "stol",
    "stôl",
    "uhol",
    "úhl",
    "uhl",
    "kotol",
    "kotl",
    "sokol",
    "orol",
    "orl",
    "anjel",
    "anděl",
    "posl",
    "manžel",
    "titul",
    "modul",
    "konzul",
    "kúzl",
    "kouzl",
    "masl",
    "vesl",
    "hesl",
    "kresl",
    "křesl",
    "tepl",
    "rýchl",
    "skvel",
    "symbol",
    "alkohol",
    "futbal",
    "fotbal",
    "metal",
    "detail",
    "mail",
    "email",
    "profil",
    "štýl",
    "styl",
    "týl",
    "textil",
    "civil",
    "omyl",
    "mysl",
    "smysl",
    "zmysel",
    "zmysl",
    "priemysel",
    "priemysl",
    "průmysl",
    "úmysl",
    "úmysel",
    "panel",
    "tunel",
    "model",
    "hotel",
    "motel",
    "level",
    "úhel",
    "účel",
    "popel",
    "popol",
    "uhel",
    "kábel",
    "kabel",
    "kontrol",
    "konzol",
    "formul",
    "perl",
    "strel",
    "včel",
    "kobyl",
    "goril",
    "krystal",
    "bicykl",
    "cykl",
    "zdol",
    "díl",
    "míl",
    "april",
    "debakl",
];
/// Tvary na -ál, ktoré sú slovesá (ostatné sú mená: signál, kanál, generál).
const SLOVESA_AL: &[&str] = &[
    "stál", "bál", "smál", "zdál", "hrál", "přál", "hřál", "prál",
];

/// Slovo malými písmenami bez úvodzoviek a zátvoriek na začiatku.
fn holy(slovo: &str) -> String {
    bez_uvodzoviek(slovo).to_lowercase()
}

fn bez_uvodzoviek(slovo: &str) -> &str {
    slovo.trim_start_matches(['„', '“', '"', '\'', '‚', '«', '»', '('])
}

fn bez_konca(slovo: &str) -> &str {
    slovo.trim_end_matches(|c: char| !c.is_alphanumeric())
}

/// Predložka alebo spojka (malými aj veľkými písmenami), ktorá patrí k ďalšiemu slovu, a „>>“
/// (značka novej reči). Slovo s interpunkciou na konci („vitamín A,“) sa neráta.
fn viaze_dalsie(slovo: &str, rec: Option<Rec>) -> bool {
    if slovo == ">>" {
        return true;
    }
    let Some(rec) = rec else { return false };
    let s = holy(slovo);
    let zvlast = match rec {
        Rec::Cs => VIAZE_CS,
        Rec::Sk => VIAZE_SK,
    };
    VIAZE_OBE.contains(&s.as_str()) || zvlast.contains(&s.as_str())
}

/// Zjavné sloveso: tvar na -l, -la, -lo, -li (v češtine aj -ly) alebo neurčitok. `slovo` je malými
/// písmenami bez interpunkcie. Radšej nespoznané sloveso než podstatné meno.
fn sloveso(slovo: &str, rec: Rec) -> bool {
    let ma = |konce: &[&str]| konce.iter().any(|k| slovo.ends_with(k));
    let dlzka = slovo.chars().count();
    if dlzka < 3 {
        return false;
    }
    // neurčitok
    match rec {
        Rec::Sk if slovo.ends_with('ť') => {
            return ["byť", "mať", "ísť", "jesť", "biť", "piť", "žiť", "šiť"].contains(&slovo)
                || (dlzka >= 4
                    && ma(&[
                        "ať", "iť", "ieť", "úť", "nuť", "yť", "ýť", "cť", "ásť", "iesť",
                    ])
                    && !ma(&["desať", "dsať", "násť", "sieť", "pečať"]));
        }
        Rec::Cs if slovo.ends_with('t') => {
            return ["být", "mít", "jít", "žít", "pít"].contains(&slovo)
                || (dlzka >= 5
                    && ma(&[
                        "at", "it", "nout", "ýt", "ít", "oct", "éct", "íct", "idět", "ědět",
                        "htět", "umět", "etět", "edět",
                    ])
                    && !ma(&["štít", "limit", "kredit", "omat"]));
        }
        _ => {}
    }
    // minulý čas
    let kmen = if slovo.ends_with('l') {
        slovo
    } else {
        let bez = slovo.strip_suffix(['a', 'o', 'i']);
        let bez = bez.or_else(|| slovo.strip_suffix('y').filter(|_| rec == Rec::Cs));
        match bez {
            Some(k) if k.ends_with('l') => k,
            _ => return false,
        }
    };
    let konci = |konce: &[&str]| konce.iter().any(|k| kmen.ends_with(k));
    if kmen == "šl" {
        return true;
    }
    if kmen.chars().count() < 3 || NIE_SLOVESA.contains(&kmen) {
        return false;
    }
    if konci(&["ál"]) {
        return konci(SLOVESA_AL);
    }
    if konci(&["adl"]) {
        // divadlo, lietadlo, zrkadlo – ale padlo, ukradlo, kladlo
        return konci(&["padl", "kradl", "kladl", "sadl"]);
    }
    let meno = konci(&["idl", "ídl", "diel", "díl", "mobil"])
        || slovo.ends_with("koli")
        || (rec == Rec::Cs && konci(&["tel"]))
        || ["jedlo", "dielo", "dílo", "dělo"].contains(&slovo);
    !meno
}

/// Číslo zapísané číslicami („150“, „3,8“, „-5“), bez interpunkcie na konci.
fn cislo(slovo: &str) -> bool {
    let s = bez_uvodzoviek(slovo).trim_start_matches(['+', '-', '\u{2212}', '\u{2013}', '~']);
    s.starts_with(|c: char| c.is_ascii_digit())
        && s.ends_with(|c: char| c.is_ascii_digit())
        && s.chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | ':' | '/' | '-' | '\u{2013}'))
}

fn jednotka(slovo: &str) -> bool {
    let s = slovo.trim_end_matches(['.', ',', '!', '?', ';', ':', '\u{2026}', ')', '"', '“', '”']);
    let m = s.to_lowercase();
    ZNACKY_JEDNOTIEK.contains(&s)
        || CASOVE_JEDNOTKY.contains(&m.as_str())
        || (m.chars().count() >= 3 && ZACIATKY_JEDNOTIEK.iter().any(|z| m.starts_with(z)))
}

/// Slovo s veľkým začiatočným písmenom a ďalej malými („Peter“, nie „NASA“).
fn vlastne_meno(slovo: &str) -> bool {
    let mut z = slovo.chars();
    z.next().is_some_and(char::is_uppercase) && z.next().is_some_and(char::is_lowercase)
}

/// Pred písmenom s bodkou na mieste `i` je meno, iný začiatok mena, titul alebo predložka
/// („John F.“, „pán J.“, „s J.“) – vtedy je to iniciála, inak koniec vety („vitamín C. Potom“).
fn pred_inicialou(slova: &[&str], i: usize) -> bool {
    let Some(pred) = i.checked_sub(1).map(|k| bez_uvodzoviek(slova[k])) else {
        return true; // prvé slovo textu
    };
    let m = pred.to_lowercase();
    if OZNACENIA.iter().any(|z| m.starts_with(z)) {
        return false;
    }
    let ine_pismeno =
        pred.ends_with('.') && pred.chars().count() == 2 && pred.starts_with(char::is_uppercase);
    ine_pismeno
        || (vlastne_meno(pred) && pred.ends_with(char::is_alphabetic))
        || SKRATKY.contains(&m.as_str())
        || TITULY.iter().any(|z| m.starts_with(z))
        || (pred.starts_with(char::is_lowercase)
            && [Rec::Cs, Rec::Sk]
                .iter()
                .any(|&r| viaze_dalsie(pred, Some(r)) && !matches!(m.as_str(), "a" | "i")))
}

/// Slová `slova[i]` a `slova[i + 1]` tvoria celok: číslo a jednotka, dátum, skratka, meno
/// a priezvisko. `zaciatok` = `slova[i]` je začiatok vety (veľké písmeno tam nič neznamená).
fn celok(slova: &[&str], i: usize, zaciatok: bool) -> bool {
    let (a, b) = (bez_uvodzoviek(slova[i]), slova[i + 1]);
    let male = b.starts_with(char::is_lowercase);
    let cislica = b.starts_with(|c: char| c.is_ascii_digit());
    if a == "/" || b == "/" {
        return true; // „500 km / h“
    }
    if cislo(a) {
        // „3 800“: skupina troch číslic po najviac trojcifernom čísle
        let skupina = |s: &str| s.len() == 3 && s.bytes().all(|c| c.is_ascii_digit());
        let tisice = a.chars().filter(char::is_ascii_digit).count() <= 3
            && a.chars().all(|c| c.is_ascii_digit())
            && skupina(b.split(|c: char| !c.is_ascii_digit()).next().unwrap_or(""));
        return tisice || jednotka(b);
    }
    if let Some(s) = a.strip_suffix('.') {
        // „20. 12. 2026“, „20. decembra“
        if (1..=2).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_digit()) {
            return cislica || male;
        }
        // „t. j.“, „J. Novák“
        if s.chars().count() == 1 && s.chars().all(char::is_alphabetic) {
            let iniciala = s.chars().all(char::is_uppercase);
            return if iniciala {
                vlastne_meno(b) && (zaciatok || pred_inicialou(slova, i))
            } else {
                cislica || male
            };
        }
    }
    if SKRATKY.contains(&a.to_lowercase().as_str()) {
        // „5 min. Potom“ je koniec vety, „5 mil. eur“ nie
        return i == 0 || !cislo(slova[i - 1]) || male;
    }
    !zaciatok
        && vlastne_meno(a)
        && vlastne_meno(b)
        && a.ends_with(char::is_alphabetic)
        && !viaze_dalsie(a, Some(Rec::Sk))
        && !viaze_dalsie(a, Some(Rec::Cs))
}

/// Ako silno drží pohromade miesto medzi dvoma slovami.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Puto {
    #[default]
    Ziadne,
    /// číslo s jednotkou, meno a priezvisko, dátum, skratka
    Celok,
    /// slovo pred zvratným zámenom, keď nevieme, na ktorej strane je sloveso
    Zameno,
    /// predložka či spojka s ďalším slovom, zvratné zámeno so slovesom
    Viazane,
}

/// Miesto, kde sa dá text rozdeliť (medzera medzi slovami).
#[derive(Clone, Copy, Debug, Default)]
struct Zlom {
    puto: Puto,
    /// nevýhoda rezu v znakoch posunu (zámeno a sloveso ďalej od seba)
    nevyhoda: f64,
    /// interpunkcia pred rezom ([`interpunkcia`])
    interpunkcia: u8,
}

/// Posúdi všetky miesta rezu; `zlomy[c]` je rez za `c` slovami (0 a n sa nepoužívajú).
/// `pokracuje` = prvé slovo nie je začiatok vety.
fn zlomy(slova: &[&str], rec: Option<Rec>, pokracuje: bool) -> Vec<Zlom> {
    let n = slova.len();
    let mut z = vec![Zlom::default(); n + 1];
    let mut zaciatok = !pokracuje;
    for i in 0..n.saturating_sub(1) {
        let uvodna_pomlcka = i == 0 && matches!(slova[0], "-" | "\u{2013}" | "\u{2014}");
        let c = &mut z[i + 1];
        c.interpunkcia = interpunkcia(slova[i]);
        if uvodna_pomlcka || viaze_dalsie(slova[i], rec) {
            c.puto = Puto::Viazane;
        } else if rec.is_some() && celok(slova, i, zaciatok) {
            c.puto = Puto::Celok;
            c.interpunkcia = 0; // bodka v dátume či skratke nie je koniec vety
        }
        zaciatok = uvodna_pomlcka || slova[i] == ">>" || c.interpunkcia == 2;
    }
    if let Some(rec) = rec {
        for p in 0..n {
            zvratne_zameno(slova, p, rec, &mut z);
        }
    }
    z
}

/// Doplní do `zlomy` väzby zvratného zámena na mieste `p` (sa/si, se/si). Sloveso spoľahlivo
/// nepoznáme a môže stáť pred zámenom aj za ním („vracia sa“, „sa vracia“):
/// - zjavné sloveso hneď pred zámenom: zámeno ostáva pri ňom (aj na konci riadka),
/// - zjavné sloveso až za zámenom a žiadne pred ním: dá sa rezať pred zámenom, ale radšej až za
///   slovesom („Teprve po třech dnech / se počasí nad horami umoudřilo.“),
/// - inak sa nereže pred zámenom ani za ním; za ním je to vždy horšie.
fn zvratne_zameno(slova: &[&str], p: usize, rec: Rec, zlomy: &mut [Zlom]) {
    let n = slova.len();
    let zameno = holy(slova[p]);
    let cele = bez_konca(&zameno);
    if cele != "si" && cele != if rec == Rec::Cs { "se" } else { "sa" } {
        return;
    }
    let posledne = cele.len() < zameno.len(); // interpunkcia za zámenom: „vracia sa.“
    let male = |i: usize| holy(slova[i]);
    // sloveso vnútri vety nemá veľké písmeno (Michal, Karola)
    let je_sloveso = |i: usize| {
        let velke = bez_uvodzoviek(slova[i]).starts_with(char::is_uppercase);
        let vnutri = i > 0 && interpunkcia(slova[i - 1]) != 2;
        !(velke && vnutri) && sloveso(bez_konca(&male(i)), rec)
    };
    if cele == "se" && !posledne && p + 1 < n {
        let dalsie = male(p + 1);
        let d = bez_konca(&dalsie);
        // druhé „se“ v tej istej časti vety: „vrátila se na základnu se vzorky“
        let druhe = (0..p)
            .rev()
            .take_while(|&i| interpunkcia(slova[i]) == 0 && !SPOJKY.contains(&male(i).as_str()))
            .any(|i| male(i) == "se");
        let predlozka = druhe
            || PO_PREDLOZKE_SE.contains(&d)
            || (d.starts_with(['s', 'z', 'š', 'ž'])
                && !viaze_dalsie(d, Some(rec))
                && !PRISLOVKY_CS.contains(&d)
                && d != "se"
                && d != "si"
                && !je_sloveso(p + 1));
        if predlozka {
            zlomy[p + 1].puto = Puto::Viazane;
            return;
        }
    }
    // sloveso hneď pred zámenom, medzi nimi najviac dve príklonky („bál jsem se“)
    let mut v = p;
    while v > 0 && p - v < 2 && PRIKLONKY.contains(&male(v - 1).as_str()) {
        v -= 1;
    }
    if v > 0 && interpunkcia(slova[v - 1]) == 0 && je_sloveso(v - 1) {
        for z in &mut zlomy[v..=p] {
            z.puto = Puto::Viazane;
        }
        return;
    }
    // príklonky sa od zámena neodtrhnú („by se“); ďalej ide o rez pred celou skupinou
    if v > 0 {
        for z in &mut zlomy[v + 1..=p] {
            z.puto = Puto::Viazane;
        }
    } else {
        v = p;
    }
    if posledne {
        if p > 0 && zlomy[p].interpunkcia == 0 {
            zlomy[p].puto = Puto::Viazane;
        }
        return;
    }
    if p + 1 >= n {
        return;
    }
    zlomy[p + 1].puto = Puto::Viazane;
    // najbližšie zjavné sloveso za zámenom v tej istej časti vety
    let mut neskor = None;
    for (i, slovo) in slova.iter().enumerate().take(p + 9).skip(p + 1) {
        if SPOJKY.contains(&holy(slovo).as_str()) {
            break;
        }
        if je_sloveso(i) {
            neskor = Some(i);
            break;
        }
        if interpunkcia(slovo) > 0 {
            break;
        }
    }
    if let Some(s) = neskor {
        for z in &mut zlomy[p + 2..=s] {
            z.nevyhoda += 15.0;
        }
    }
    if v == 0 || interpunkcia(slova[v - 1]) > 0 {
        return;
    }
    let pred: Vec<usize> = (0..v)
        .rev()
        .take_while(|&i| interpunkcia(slova[i]) == 0 && !SPOJKY.contains(&male(i).as_str()))
        .collect();
    if neskor.is_some() && !pred.iter().any(|&i| je_sloveso(i)) {
        // po jednom či dvoch slovách („v ktorom / sa“) je rez pred zámenom menej prirodzený
        zlomy[v].nevyhoda += if pred.len() > 2 { 1.0 } else { 5.0 };
    } else {
        zlomy[v].puto = zlomy[v].puto.max(Puto::Zameno);
    }
}

/// Interpunkcia na konci slova: 2 = koniec vety či „; :“, 1 = čiarka, 0 = nič.
fn interpunkcia(slovo: &str) -> u8 {
    match slovo.chars().last() {
        Some('.' | '!' | '?' | '\u{2026}' | ';' | ':') => 2,
        Some(',') => 1,
        _ => 0,
    }
}

/// Bonus za rez za interpunkciou ([`interpunkcia`]) v znakoch posunu: za bodkou až 10 znakov (najviac 30 %
/// vety), za čiarkou až 6 (najviac 20 %).
fn bonus(interpunkcia: u8, spolu: f64) -> f64 {
    match interpunkcia {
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

/// Titulok ako miesto pre časť vety.
#[derive(Clone, Copy, Debug)]
struct Usek {
    /// trvanie pripadajúce na vetu (ms)
    vaha: f64,
    /// najviac znakov podľa rýchlosti čítania (a miesta v titulku)
    kapacita: f64,
    /// to isté s predĺžením do voľnej medzery a prekročením rýchlosti o 10 %
    najviac: f64,
    /// v titulku je aj iná veta, takže z tejto v ňom nemusí byť nič (namiesto osamoteného „V“)
    moze_prazdny: bool,
}

impl Usek {
    fn novy(vaha: f64, volno: f64, rychlost: f64, max: f64) -> Self {
        Usek {
            vaha,
            kapacita: (rychlost * vaha / 1000.0).min(max),
            najviac: (TOLERANCIA_RYCHLOSTI * rychlost * (vaha + volno) / 1000.0).min(max),
            moze_prazdny: false,
        }
    }
}

/// O koľko znakov spolu sú časti dlhšie než ich kapacita.
fn navyse(slova: &[&str], rezy: &[usize], useky: &[Usek]) -> f64 {
    let dlzky: Vec<usize> = slova.iter().map(|s| s.chars().count()).collect();
    rezy.windows(2)
        .zip(useky)
        .map(|(w, u)| (dlzka_slov(&dlzky, w[0], w[1]) as f64 - u.kapacita).max(0.0))
        .sum()
}

/// Niektorá časť je dlhšia než jej kapacita.
fn pretecie(slova: &[&str], rezy: &[usize], useky: &[Usek]) -> bool {
    navyse(slova, rezy, useky) > 1e-9
}

/// Rozdelenie spĺňa všetko: rýchlosť čítania a žiadny rez netrhá slová, ktoré patria k sebe.
fn v_poriadku(slova: &[&str], zlomy: &[Zlom], rezy: &[usize], useky: &[Usek]) -> bool {
    let n = slova.len();
    rezy.iter()
        .all(|&c| c == 0 || c == n || zlomy[c].puto == Puto::Ziadne)
        && !pretecie(slova, rezy, useky)
}

/// Rozdelenie nesplnilo naraz väzby slov aj rýchlosť čítania: niektorý rez trhá slová, ktoré patria
/// k sebe, alebo by bez väzieb bola veta pomalšia. (Vetu, ktorá je rýchla tak či tak, to nemení.)
fn vazby_v_rozpore(slova: &[&str], zlomy: &[Zlom], rezy: &[usize], useky: &[Usek]) -> bool {
    if v_poriadku(slova, zlomy, rezy, useky) {
        return false;
    }
    if !pretecie(slova, rezy, useky) {
        return true;
    }
    let volne: Vec<Zlom> = zlomy
        .iter()
        .map(|z| Zlom {
            puto: Puto::Ziadne,
            ..*z
        })
        .collect();
    let (bez_vazieb, _) = rozdel_vetu(slova, &volne, useky);
    v_poriadku(slova, &volne, &bez_vazieb, useky)
        || navyse(slova, &bez_vazieb, useky) + 0.5 < navyse(slova, rezy, useky)
}

/// Rozdelí vetu medzi titulky; druhá hodnota je počet rezov posunutých kvôli rýchlosti čítania.
fn rozdel_vetu(slova: &[&str], zlomy: &[Zlom], useky: &[Usek]) -> (Vec<usize>, usize) {
    let rezy = rozdel_slova(slova, zlomy, useky, false);
    if !pretecie(slova, &rezy, useky) {
        return (rezy, 0);
    }
    let nove = rozdel_slova(slova, zlomy, useky, true);
    let presuny = rezy.iter().zip(&nove).filter(|(a, b)| a != b).count();
    (nove, presuny)
}

/// Rozdelí slová prekladu na `useky.len()` častí podľa váh (podiel trvania): vráti hranice
/// `[0, r1, …, n]`. Rez je čo najbližšie k cieľu, radšej za interpunkciou, nie (ak sa dá) medzi
/// slovami, ktoré patria k sebe, ani do prázdnej časti. S `rychlost` sa navyše trestá prekročenie
/// rýchlosti čítania – slová sa tak presunú do susednej časti tej istej vety. Do hranice
/// [`Usek::najviac`] je dôležitejšie nechať slová spolu, nad ňou rýchlosť.
fn rozdel_slova(slova: &[&str], zlomy: &[Zlom], useky: &[Usek], rychlost: bool) -> Vec<usize> {
    let k = useky.len();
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
    let suma: f64 = useky.iter().map(|u| u.vaha).sum();
    let ciele: Vec<f64> = {
        let mut kum = 0.0;
        useky
            .iter()
            .map(|u| {
                kum += if suma > 0.0 {
                    u.vaha / suma
                } else {
                    1.0 / k as f64
                };
                kum * spolu
            })
            .collect()
    };
    let cena_rezu = |j: usize, c: usize| -> f64 {
        // j = 0..k-1 je index rezu (za časťou j)
        let poz = dlzka_slov(&dlzky, 0, c) as f64 + if c > 0 && c < n { 0.5 } else { 0.0 };
        let mut cena = (poz - ciele[j]).abs() / spolu;
        if c > 0 && c < n {
            let z = &zlomy[c];
            cena -= bonus(z.interpunkcia, spolu) / spolu;
            cena += z.nevyhoda.min(0.4 * spolu) / spolu;
            cena += match z.puto {
                Puto::Ziadne => 0.0,
                Puto::Celok => 200.0,
                Puto::Zameno => 400.0,
                Puto::Viazane => 500.0,
            };
        }
        cena
    };
    let cena_casti = |j: usize, a: usize, b: usize| -> f64 {
        if b == a {
            return if useky[j].moze_prazdny { 100.0 } else { 1e7 };
        }
        if !rychlost {
            return 0.0;
        }
        let znakov = dlzka_slov(&dlzky, a, b) as f64;
        20.0 * (znakov - useky[j].kapacita).max(0.0) / spolu
            + 5000.0 * (znakov - useky[j].najviac).max(0.0).ceil()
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

/// Zalomí text na dva riadky, keď je dlhší než `max`: predovšetkým tak, aby sa oba riadky zmestili,
/// potom nie medzi slovami, ktoré patria k sebe, radšej za interpunkciou a čo najbližšie k stredu.
/// Text sa nekráti; keď je dlhší než dva riadky, riadky ostanú dlhšie (započíta sa v hlásení).
/// `pokracuje` = text nezačína začiatkom vety.
fn zalom(text: &str, max: usize, rec: Option<Rec>, pokracuje: bool) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let slova: Vec<&str> = text.split(' ').filter(|s| !s.is_empty()).collect();
    if slova.len() < 2 {
        return text.to_string();
    }
    let dlzky: Vec<usize> = slova.iter().map(|s| s.chars().count()).collect();
    let n = slova.len();
    let zlomy = zlomy(&slova, rec, pokracuje);
    let mut najlepsi = (f64::INFINITY, 1);
    for (b, z) in zlomy.iter().enumerate().take(n).skip(1) {
        let l1 = dlzka_slov(&dlzky, 0, b);
        let l2 = dlzka_slov(&dlzky, b, n);
        let mut cena = (l1 as f64 - l2 as f64).abs() + 2.0 * z.nevyhoda;
        if l1.max(l2) > max {
            cena += 10_000.0;
        } else {
            cena -= [0.0, 18.0, 24.0][usize::from(z.interpunkcia)];
        }
        cena += match z.puto {
            Puto::Ziadne => 0.0,
            Puto::Celok => 1000.0,
            Puto::Zameno => 2000.0,
            Puto::Viazane => 3000.0,
        };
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
            assert!(!viaze_dalsie(posledne, Some(Rec::Cs)), "{riadky:?}");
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
        let slova = [">>", "Dobré", "ráno"];
        let useky = [1.0, 9.0].map(|v| Usek::novy(v, 0.0, 20.0, 84.0));
        let r = rozdel_slova(&slova, &zlomy(&slova, None, false), &useky, false);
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

    /// Jedna veta cez titulky s časmi `casy` (ms), preložená ako `preklad`.
    fn veta_cez(casy: &[(i64, i64)], preklad: &str, jazyk: &str) -> (Vec<Titulok>, Hlasenie) {
        let n = casy.len();
        let vstup: Vec<Titulok> = casy
            .iter()
            .enumerate()
            .map(|(i, &(od, do_))| {
                t(
                    od,
                    do_,
                    if i + 1 == n {
                        "слово."
                    } else {
                        "слово"
                    },
                )
            })
            .collect();
        let rozbor = Rozbor::new(&vstup, &autor());
        assert_eq!(rozbor.vety().len(), 1);
        rozbor
            .poskladaj(&[preklad.into()], jazyk, &autor())
            .unwrap()
    }

    /// Zalomí text „prvý riadok / druhý riadok“ a porovná s očakávaným miestom zlomu.
    fn zalomi_sa(jazyk: &str, ocakavane: &str) {
        let text = ocakavane.replace(" / ", " ");
        assert_eq!(
            zalom(&text, 42, Rec::podla(jazyk), false).replace('\n', " / "),
            ocakavane
        );
    }

    /// Príklady schválené spolu s projektom IRIS (jeden titulok, dva riadky).
    #[test]
    fn schvalene_zalomenia() {
        for v in [
            "Posádka sa po dlhom lete vrátila / na Zem a okamžite začala s výskumom.",
            "Veliteľ letu po spojení oznámil, / že všetky motory pracujú normálne.",
            "Ponorka klesla do hĺbky / 150 metrov a zamierila k vraku.",
            "Na stanicu priletel inžinier / Peter Novák so svojím tímom.",
            "Signál bol slabý a zašumený, / ale operátor ho napokon zachytil.",
            "Technici pracovali celú noc, / aby loď mohla ráno vyplávať.",
            "Výprava sa vrátila po šiestich mesiacoch, / unavená, ale bez strát.",
        ] {
            zalomi_sa("sk", v);
        }
        for v in [
            "Kosmonauti se připravovali na start / při teplotě minus dvacet stupňů.",
            "Posádka se vrátila na základnu / se vzorky hornin z měsíčního povrchu.",
            "Teprve po třech dnech / se počasí nad horami umoudřilo.",
            "Spojení se přerušilo ve chvíli, / když loď vstupovala do atmosféry.",
        ] {
            zalomi_sa("cs", v);
        }
        // schválený príklad delil pred „20 kilometrů“ (27 a 42 znakov); podľa poradia váh vyhráva
        // čiarka, ktorá je aj vyváženejšia (41 a 28) – číslo ostáva s jednotkou tak či tak
        zalomi_sa(
            "cs",
            "Trosečníci urazili na člunu 20 kilometrů, / než je našla hlídková loď.",
        );
    }

    /// Príklady schválené spolu s projektom IRIS (jedna veta cez dva titulky).
    #[test]
    fn schvalene_delenia_medzi_titulky() {
        let casy = [(70_000, 73_000), (73_200, 76_000)];
        let (out, h) = veta_cez(
            &casy,
            "Raketa odštartovala skoro ráno pred východom slnka z kozmodrómu.",
            "sk",
        );
        assert_eq!(
            out,
            [
                t(70_000, 73_000, "Raketa odštartovala skoro ráno"),
                t(73_200, 76_000, "pred východom slnka z kozmodrómu.")
            ]
        );
        assert_eq!((h.presuny, h.predlzenia, h.spojene), (0, 0, 0));

        let casy = [(125_000, 128_000), (128_100, 130_600)];
        let (out, _) = veta_cez(
            &casy,
            "Signál z majáku prošel bez rušení přes celé pohoří až k táboru.",
            "cs",
        );
        assert_eq!(
            out,
            [
                t(125_000, 128_000, "Signál z majáku prošel bez rušení"),
                t(128_100, 130_600, "přes celé pohoří až k táboru.")
            ]
        );
    }

    #[test]
    fn kratke_titulky_sa_spoja() {
        let veta = "Pilot hlásil, že pristátie je isté.";
        let casy = [(180_000, 181_000), (181_000, 182_000)];
        let (out, h) = veta_cez(&casy, veta, "sk");
        assert_eq!(out, [t(180_000, 182_000, veta)]);
        assert_eq!((h.titulky, h.spojene, h.rychle), (1, 1, 0));

        // cez pauzu sa nespája a vypnuté spájanie zachová počet titulkov aj časy
        let (out, h) = veta_cez(&[(0, 1000), (1400, 2400)], veta, "sk");
        assert_eq!((out.len(), h.spojene), (2, 0));
        let presne = Volby {
            spajat: false,
            predlzit_ms: 0,
            ..autor()
        };
        let vstup = [t(0, 1000, "слово"), t(1000, 2000, "слово.")];
        let (out, h) = Rozbor::new(&vstup, &presne)
            .poskladaj(&[veta.into()], "sk", &presne)
            .unwrap();
        // slovo „že“ neostane na konci – radšej 21 znakov za sekundu (do 10 %)
        assert_eq!(texty(&out), ["Pilot hlásil,", "že pristátie je isté."]);
        assert_eq!((out[0].do_, out[1].od), (1000, 1000));
        assert_eq!(h.spojene, 0);

        // tri titulky: spoja sa len dva krátke, tretí ostane
        let (out, h) = veta_cez(
            &[(0, 900), (900, 1800), (1800, 4300)],
            "Maják svietil a neprehliadnuteľne volal rybárov domov z rozbúreného mora.",
            "sk",
        );
        assert_eq!((out.len(), h.spojene), (2, 1), "{out:?}");
        assert_eq!((out[0].od, out[0].do_, out[1].od), (0, 1800, 1800));
    }

    #[test]
    fn predlzenie_a_tolerancia_pred_slovom_na_konci() {
        // prvý titulok unesie 20 znakov, „v prístave“ by bolo rýchle; je za ním voľná medzera
        let veta = "Rybárske lode stáli v prístave, more bolo rozbúrené a studené až do rána.";
        let (out, h) = veta_cez(&[(0, 1300), (1900, 4000)], veta, "sk");
        assert_eq!(out[0].text, "Rybárske lode stáli v prístave,");
        assert_eq!((out[0].od, out[0].do_), (0, 1550));
        assert_eq!((h.predlzenia, h.rychle), (1, 0));
        // bez medzery sa slová presunú do druhého titulku
        let (out, _) = veta_cez(&[(0, 1300), (1300, 3400)], veta, "sk");
        assert_eq!(out[0].text, "Rybárske lode stáli");
        assert_eq!(slova(&out), veta);
        assert_eq!((out[0].do_, out[1].od), (1300, 1300));
    }

    #[test]
    fn zvratne_zameno_pri_slovese() {
        zalomi_sa("sk", "Po dlhom lete vrátila sa / na Zem celá posádka.");
        zalomi_sa("cs", "Po dlouhém letu vrátila se / na Zemi celá posádka.");
        // príklonka medzi slovesom a zámenom
        zalomi_sa(
            "sk",
            "Po dlhej ceste vrátil som sa / domov k rodičom na večeru.",
        );
        // sloveso ďaleko od zámena: láme sa až za slovesom
        let v = "Posádka sa po dlhom lete vrátila na Zem.";
        assert_eq!(
            zalom(v, 35, Some(Rec::Sk), false),
            "Posádka sa po dlhom lete vrátila\nna Zem."
        );
        let (out, _) = veta_cez(&[(0, 2000), (2000, 4000)], v, "sk");
        assert_eq!(texty(&out), ["Posádka sa po dlhom lete vrátila", "na Zem."]);
        // nespoznané sloveso: zámeno neostane na konci titulku
        let (out, _) = veta_cez(&[(0, 2000), (2000, 4000)], "Zajtra ráno sa vraciame", "sk");
        assert_eq!(texty(&out), ["Zajtra", "ráno sa vraciame"]);
        zalomi_sa(
            "sk",
            "Unavená posádka vracia sa domov / cez rozbúrené a studené more.",
        );
        zalomi_sa(
            "sk",
            "Unavená posádka starej lode / vracia sa domov cez studené more.",
        );
        // české „se“ ako predložka ide na ďalší riadok aj po slovese, ako zámeno nie
        let z = |v: &str| {
            let s: Vec<&str> = v.split(' ').collect();
            zlomy(&s, Some(Rec::Cs), false)
                .iter()
                .map(|z| z.puto == Puto::Viazane)
                .collect::<Vec<_>>()
        };
        // pred zámenom sa smie rezať, len keď je zjavné sloveso až za ním; za ním je to horšie
        let v = |v: &str| {
            let s: Vec<&str> = v.split(' ').collect();
            let z = zlomy(&s, Some(Rec::Sk), false);
            let i = s.iter().position(|x| *x == "sa").unwrap();
            (z[i].puto, z[i + 1].puto)
        };
        assert_eq!(v("Loď vracia sa domov"), (Puto::Zameno, Puto::Viazane));
        assert_eq!(v("Loď sa vracia domov"), (Puto::Zameno, Puto::Viazane));
        assert_eq!(v("Loď sa včera vrátila"), (Puto::Ziadne, Puto::Viazane));
        assert_eq!(v("Vrátila loď sa vrátiť"), (Puto::Zameno, Puto::Viazane));
        assert_eq!(v("Vie, že loď sa vrátila"), (Puto::Ziadne, Puto::Viazane));
        assert_eq!(v("Kto prežil, sa vrátil"), (Puto::Ziadne, Puto::Viazane));
        // príklonka pred zámenom ostáva s ním
        assert_eq!(v("Loď by sa vrátila"), (Puto::Viazane, Puto::Viazane));
        assert_eq!(z("Přišla se starostou"), [false, false, true, false]);
        assert_eq!(z("Počítal se mnou"), [false, false, true, false]);
        assert_eq!(z("Vrátila se domů"), [false, true, false, false]);
        assert_eq!(z("Vrátila se zpět"), [false, true, false, false]);
        assert_eq!(z("Bál se psem"), [false, false, true, false]);
        assert_eq!(z("Loď se zastavila"), [false, false, true, false]);
        assert_eq!(
            z("Vrátila se ze stanice"),
            [false, true, false, true, false]
        );
    }

    #[test]
    fn zjavne_slovesa() {
        for s in [
            "vrátila", "bol", "začali", "otvorilo", "bál", "vrátiť", "niesť", "letel", "padlo",
        ] {
            assert!(sloveso(s, Rec::Sk), "{s}");
        }
        for s in [
            "signál",
            "divadlo",
            "lietadlo",
            "číslo",
            "škola",
            "päť",
            "desať",
            "dvanásť",
            "chvíli",
            "podiel",
            "rýchly",
            "sa",
            "loď",
            "radosť",
        ] {
            assert!(!sloveso(s, Rec::Sk), "{s}");
        }
        for s in ["byly", "šla", "umoudřilo", "vrátit", "být", "vědět", "smál"] {
            assert!(sloveso(s, Rec::Cs), "{s}");
        }
        for s in [
            "velitel", "zpět", "svět", "jestli", "ačkoli", "rozdíl", "chvíli", "dál",
        ] {
            assert!(!sloveso(s, Rec::Cs), "{s}");
        }
    }

    #[test]
    fn predlozky_spojky_a_celky() {
        let puto = |jazyk: &str, v: &str| {
            let s: Vec<&str> = v.split(' ').collect();
            zlomy(&s, Rec::podla(jazyk), true)[1].puto
        };
        for v in [
            "že prišiel",
            "Medzi nimi",
            "POČAS noci",
            "„na Zemi",
            "keď prší",
            "so psom",
        ] {
            assert_eq!(puto("sk", v), Puto::Viazane, "{v}");
        }
        for v in ["když prší", "Přes most", "kvůli tomu", "ve vodě"] {
            assert_eq!(puto("cs", v), Puto::Viazane, "{v}");
            assert_eq!(puto("de", v), Puto::Ziadne, "{v}");
        }
        assert_eq!(puto("cs", "keď prší"), Puto::Ziadne);
        for v in [
            "150 metrov",
            "20 km",
            "3 800",
            "5 %",
            "3,5 milióna",
            "-20 °C",
            "Peter Novák",
            "20. 12.",
            "12. 2026",
            "20. decembra",
            "r. 1961",
            "t. j.",
            "J. Novák",
            "napr. dnes",
        ] {
            assert_eq!(puto("sk", v), Puto::Celok, "{v}");
        }
        for v in [
            "A, potom",
            "2026. Potom",
            "1961 posádka",
            "1961 300",
            "Peter, Pavol",
            "NASA Peter",
            "peter Novák",
            "Novák prišiel",
        ] {
            assert_eq!(puto("sk", v), Puto::Ziadne, "{v}");
        }
        // písmeno s bodkou: iniciála po mene, titule či predložke, inak koniec vety
        let pred_dalsim = |v: &str, i: usize| {
            let s: Vec<&str> = v.split(' ').collect();
            let z = zlomy(&s, Some(Rec::Sk), false)[i];
            (z.puto, z.interpunkcia)
        };
        for (v, i) in [
            ("Vedúci letu bol pán J. Novák", 5),
            ("List podpísal inžinier J. Novák", 4),
            ("Stretli sme sa s J. Novákom", 5),
            ("Prehovoril John F. Kennedy", 3),
            ("Potom vystúpil Ing. J. R. Novák", 5),
            ("J. Novák prišiel neskoro", 1),
        ] {
            assert_eq!(pred_dalsim(v, i), (Puto::Celok, 0), "{v}");
        }
        for (v, i) in [
            ("Chýbal im vitamín C. Potom ochoreli", 4),
            ("Vitamín C. Potom voda", 2),
            ("Loď zakotvila v bode A. Posádka čakala", 5),
            ("Vybrali možnosť B. Potom odleteli", 3),
        ] {
            assert_eq!(pred_dalsim(v, i), (Puto::Ziadne, 2), "{v}");
        }
        // na začiatku vety veľké písmeno neznamená meno
        let s = ["Potom", "Peter", "Novák"];
        let p: Vec<Puto> = zlomy(&s, Some(Rec::Sk), false)
            .iter()
            .map(|z| z.puto)
            .collect();
        assert_eq!(p[1..3], [Puto::Ziadne, Puto::Celok]);

        // spojka „a“ neostane na konci, písmeno s čiarkou áno
        zalomi_sa(
            "sk",
            "Námorníkom chýbal hlavne vitamín A, / čerstvá voda a teplé oblečenie.",
        );
        zalomi_sa(
            "sk",
            "Do prístavu sa loď vrátila / 20. 12. 2026 krátko po polnoci.",
        );
        zalomi_sa(
            "sk",
            "Prvý človek letel do vesmíru / r. 1961 na palube malej lode.",
        );
        zalomi_sa(
            "sk",
            "Najvyšší vrch v okolí meria / 3 800 m a je stále zasnežený.",
        );
        zalomi_sa(
            "sk",
            "POSÁDKA CELÚ NOC ČAKALA / NA SIGNÁL Z RIADIACEHO STREDISKA.",
        );
    }

    #[test]
    fn dialog_sa_neodtrhne_od_pomlcky() {
        let rozbor = Rozbor::new(&[t(0, 5000, "– Да.")], &autor());
        let dlhy = "Neviem, či sa posádka stihne vrátiť na základňu pred búrkou.";
        let (out, _) = rozbor.poskladaj(&[dlhy.into()], "sk", &autor()).unwrap();
        assert_eq!(
            out[0].text,
            "– Neviem, či sa posádka stihne vrátiť\nna základňu pred búrkou."
        );
        let s = ["–", "Neviem,", "kde"];
        assert_eq!(zlomy(&s, None, false)[1].puto, Puto::Viazane);
        // dva hlasy ostanú každý na svojom riadku
        let rozbor = Rozbor::new(&[t(0, 3000, "– Да?\n– Нет.")], &autor());
        let (out, _) = rozbor
            .poskladaj(&["Vrátili sa?".into(), "Nie.".into()], "sk", &autor())
            .unwrap();
        assert_eq!(out[0].text, "– Vrátili sa?\n– Nie.");
    }

    /// Titulok s koncom jednej a začiatkom druhej vety: prvé slovo vety v ňom neostane osamotené
    /// a posledné neodíde od svojej predložky, keď je v titulku miesto.
    #[test]
    fn viac_viet_v_titulku() {
        let vstup = [
            t(0, 3000, "Слово слово слово слово. В"),
            t(3000, 6000, "слово слово слово слово."),
        ];
        let rozbor = Rozbor::new(&vstup, &autor());
        let preklady = [
            "Maják svietil celú noc.".to_string(),
            "V prístave čakali rybári.".into(),
        ];
        let (out, _) = rozbor.poskladaj(&preklady, "sk", &autor()).unwrap();
        assert_eq!(
            texty(&out),
            ["Maják svietil celú noc. V prístave", "čakali rybári."]
        );
        // niet kde rezať: celá veta ide do druhého titulku
        let preklady = ["Maják svietil celú noc.".into(), "Loď sa vracia.".into()];
        let (out, _) = rozbor.poskladaj(&preklady, "sk", &autor()).unwrap();
        assert_eq!(texty(&out), preklady);

        let vstup = [
            t(0, 3000, "Слово слово слово слово"),
            t(3000, 6000, "слово. Потом слово слово слово."),
        ];
        let rozbor = Rozbor::new(&vstup, &autor());
        let preklady = [
            "Vlna zahnala rybárov na pevninu.".to_string(),
            "Maják svietil celú noc.".into(),
        ];
        let (out, _) = rozbor.poskladaj(&preklady, "sk", &autor()).unwrap();
        assert_eq!(
            texty(&out),
            [
                "Vlna zahnala rybárov",
                "na pevninu. Maják svietil celú noc."
            ]
        );
    }

    /// Viac náhodných viet v spoločných titulkoch: text sa nestratí a žiadny titulok nezmizne.
    #[test]
    fn nahodne_vety_v_spolocnych_titulkoch() {
        const SLOVA: &[&str] = &[
            "V",
            "na",
            "sa",
            "loď",
            "vrátila",
            "medzi",
            "neprehliadnuteľný",
            "20",
        ];
        let mut stav = 777u64;
        let mut nahoda = |do_: usize| {
            stav = stav
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (stav >> 33) as usize % do_
        };
        for _ in 0..2000 {
            let k = 2 + nahoda(5);
            let mut cas = 0i64;
            let vstup: Vec<Titulok> = (0..k)
                .map(|i| {
                    let text =
                        ["слово слово", "слово. Слово", "слово.", "Б. слово слово. В"][nahoda(4)];
                    let text = if i + 1 == k { "слово." } else { text };
                    let od = cas;
                    cas += 400 + nahoda(3000) as i64;
                    t(od, cas, text)
                })
                .collect();
            let rozbor = Rozbor::new(&vstup, &autor());
            let preklady: Vec<String> = rozbor
                .vety()
                .iter()
                .enumerate()
                .map(|(i, _)| {
                    let n = k + nahoda(12);
                    let s: Vec<&str> = (0..n).map(|_| SLOVA[nahoda(SLOVA.len())]).collect();
                    format!("{} v{i}.", s.join(" "))
                })
                .collect();
            let (out, h) = rozbor.poskladaj(&preklady, "sk", &autor()).unwrap();
            assert_eq!(out.len() + h.spojene, k, "{vstup:?} {out:?}");
            let ocakavane: Vec<&str> = rozbor
                .vety
                .iter()
                .map(|v| preklady[v.kluc].as_str())
                .collect();
            assert_eq!(slova(&out), ocakavane.join(" "));
            assert!(out.windows(2).all(|w| w[0].do_ <= w[1].od));
        }
    }

    /// Náhodné vety z vymyslených slov: text ani poradie slov sa nestratí, časy sa neprekrývajú,
    /// riadok je dlhý len vtedy, keď sa to nedá zalomiť inak.
    #[test]
    fn nahodne_vety_zachovaju_text_a_casy() {
        const SLOVA: &[&str] = &[
            "a",
            "v",
            "na",
            "že",
            "aby",
            "keď",
            "se",
            "sa",
            "si",
            "som",
            "loď",
            "vrátila",
            "vrátiť",
            "posádka",
            "Peter",
            "Novák",
            "150",
            "metrov",
            "20.",
            "12.",
            "r.",
            "1961",
            "medzi",
            "najneuveriteľnejšieho",
            "spojenie,",
            "potom,",
            "signál",
            "mnou",
            "stále",
            "ticho",
            "–",
            "5",
            "%",
            "umoudřilo",
            "„na",
            "strediska“",
        ];
        let mut stav = 12_345u64;
        let mut nahoda = |do_: usize| {
            stav = stav
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (stav >> 33) as usize % do_
        };
        for kolo in 0..3000 {
            let jazyk = ["sk", "cs", "en"][kolo % 3];
            let k = 1 + nahoda(5);
            let mut cas = 0i64;
            let casy: Vec<(i64, i64)> = (0..k)
                .map(|_| {
                    let od = cas + [0, 40, 100, 700][nahoda(4)];
                    cas = od + 300 + nahoda(3500) as i64;
                    (od, cas)
                })
                .collect();
            let n = 1 + nahoda(28);
            let preklad = (0..n)
                .map(|_| SLOVA[nahoda(SLOVA.len())])
                .collect::<Vec<_>>()
                .join(" ");
            let (out, h) = veta_cez(&casy, &preklad, jazyk);
            assert_eq!(slova(&out), preklad, "{casy:?}");
            assert_eq!(out.len(), k.min(n) - h.spojene, "{preklad} {casy:?}");
            for x in &out {
                assert!(x.od < x.do_ && casy.iter().any(|c| c.0 == x.od));
                let riadky: Vec<&str> = x.text.split('\n').collect();
                assert!(riadky.len() <= 2);
                if riadky.iter().any(|r| r.chars().count() > 42) {
                    let s: Vec<&str> = x.text.split_whitespace().collect();
                    let da_sa = (1..s.len()).any(|b| {
                        [&s[..b], &s[b..]]
                            .iter()
                            .all(|r| r.join(" ").chars().count() <= 42)
                    });
                    assert!(!da_sa, "{}", x.text);
                }
            }
            assert!(out.windows(2).all(|w| w[0].do_ <= w[1].od), "{out:?}");
        }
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
