//! Čím preklad titulkov vznikol: **štítok prekladu** (vo videu ako značka stopy, kópia v evidencii
//! Komety – [`super::evidencia`]), rozpoznanie stôp bez štítku podľa názvu a malá tabuľka vydaní
//! prekladača, podľa ktorej Kometa povie, či sa preklad dá zlepšiť.
//!
//! Kometa sama neposudzuje, ktorá veta je krajšia. Ktorý model je lepší, meria projekt IRIS a dodá
//! to s každým vydaním pre každý smer: **lepší / rovnaký / horší** než predošlé vydanie („rovnaký“
//! = rozdiel v šume merania). Výmena sa ponúka len pri „lepší“ a len v smeroch, ktorými preklad
//! išiel (slovenčina vzniká z češtiny, preto ju ovplyvní RU → CS aj CS → SK).
//!
//! Pôvod prekladu je **jeden záznam**, ktorý raz vráti spoločné jadro prekladača; Kometa si ho uloží
//! celý, aj s poľami, ktoré nepozná ([`Stitok::povod`]). Kým spoločné jadro nie je, záznam sa skladá
//! tu ([`zostav`]) z toho, čo Kometa vie. Stály údaj o modeli je jeho **názov a revízia** – rovnaké
//! váhy môžu mať v rôznych balíkoch iný súčet SHA-256.

use crate::media::srt::Titulok;
use crate::preklad::katalog;
use crate::sluzba::titulky::Povod;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// Verzia tvaru štítku.
pub const FORMAT: u32 = 1;
/// Verzia záznamu o pôvode, ktorý si Kometa skladá sama.
const FORMAT_POVODU: u32 = 1;
/// Najviac bajtov značky stopy vo videu.
pub const NAJVIAC_ZNACKA: usize = 8 * 1024;
/// Vydanie IRIS, z ktorého sú preklady Komety 2.8.0 (tie ešte štítok nemali).
const VYDANIE_BEZ_STITKU: &str = "0.6.2";

/// Druh strojového prekladu v štítku.
pub const IRIS: &str = "iris";
pub const YOUTUBE: &str = "youtube";
/// Prepis reči (titulky z dabingu) – nie je to preklad: nikdy sa nevymieňa a nikdy sa z neho
/// neprekladá.
pub const REC: &str = "rec";

// ---------------------------------------------------------------------------------------------
// Štítok
// ---------------------------------------------------------------------------------------------

/// Štítok strojového prekladu: kto, kedy, akou cestou a celý záznam o pôvode z prekladača.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stitok {
    #[serde(default)]
    pub format: u32,
    /// „iris“ alebo „youtube“
    #[serde(default)]
    pub druh: String,
    /// kedy preklad vznikol (miestny čas, „2026-12-23T17:40“)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub datum: String,
    /// akou cestou: „rad“, „jazykove_stopy“, „doplnenie“, „prikaz“, „vymena“
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sposob: String,
    /// verzia Komety, ktorá štítok zapísala
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kometa: String,
    /// jazyk zdroja a cieľa prekladu
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub z: String,
    #[serde(default, rename = "do", skip_serializing_if = "String::is_empty")]
    pub do_: String,
    /// id výmeny, ktorá stopu zapísala (po prerušení sa podľa neho spozná hotová výmena)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub vymena: String,
    /// id výmeny pred ňou, keď je to vrátený predošlý preklad – aj tú možno vrátiť ďalej
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub predtym: String,
    /// odtlačok textu aj časov – podľa neho sa spozná .srt vedľa videa s tými istými titulkami
    /// (prečasované titulky už sú práca človeka)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub casy: String,
    /// odtlačok textu titulkov – keď nesedí, titulky niekto upravil a Kometa sa ich nedotkne
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// odtlačok titulkov originálu, z ktorých sa prekladalo (keď nie sú vo videu, evidencia ich má)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub original: String,
    /// záznam o pôvode, ako ho dal prekladač – celý a bez zmeny
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub povod: Value,
    /// polia z novšej Komety, ktoré táto nepozná – zachovajú sa
    #[serde(flatten)]
    pub ostatne: Map<String, Value>,
}

/// Teraz ako „RRRR-MM-DDThh:mm“ (miestny čas).
pub fn teraz() -> String {
    let c = crate::sluzba::linka::miestny_cas();
    format!("{}T{:02}:{:02}", c.datum(), c.hodina, c.minuta)
}

impl Stitok {
    /// Štítok nového prekladu. `povod` = záznam z prekladača (pri preklade YouTube `Null`).
    pub fn novy(druh: &str, z: &str, do_: &str, sposob: &str, povod: Value, t: &[Titulok]) -> Self {
        let mut s = Stitok {
            format: FORMAT,
            druh: druh.into(),
            datum: teraz(),
            sposob: sposob.into(),
            kometa: env!("CARGO_PKG_VERSION").into(),
            z: crate::jazyk::zaklad(z),
            do_: crate::jazyk::zaklad(do_),
            povod,
            ..Default::default()
        };
        s.nastav_text(t);
        s
    }

    /// Zapamätá odtlačky titulkov, ku ktorým štítok patrí.
    pub fn nastav_text(&mut self, t: &[Titulok]) {
        self.text = super::evidencia::odtlacok_ulozenych(t);
        self.casy = super::evidencia::odtlacok_casov(t);
    }

    /// Štítok pre stopu IRIS z Komety 2.8.0 (vtedy sa ešte nezapisoval): vydanie sa vie, režim nie.
    pub fn bez_stitku(z: &str, do_: &str) -> Self {
        Stitok {
            druh: IRIS.into(),
            z: z.into(),
            do_: do_.into(),
            povod: json!({ "jadro": VYDANIE_BEZ_STITKU }),
            ..Default::default()
        }
    }

    /// Pôvod titulkov pre názov stopy.
    pub fn povod_stopy(&self) -> Povod {
        if self.druh == YOUTUBE {
            Povod::PrekladZdroja
        } else if self.druh == REC {
            Povod::Rec
        } else {
            Povod::PrekladIris {
                z: crate::jazyk::podla_kodu(&self.z)
                    .map(|j| j.kod)
                    .unwrap_or("und"),
            }
        }
    }

    pub fn z_textu(t: &str) -> Option<Self> {
        serde_json::from_str::<Stitok>(t)
            .ok()
            .filter(|s| !s.druh.is_empty())
    }

    /// Text značky stopy. Keby bol záznam o pôvode priveľký, do videa ide len to, podľa čoho sa
    /// posudzuje zlepšenie (celý ostane v evidencii).
    pub fn znacka(&self) -> String {
        let cely = serde_json::to_string(self).unwrap_or_default();
        if cely.len() <= NAJVIAC_ZNACKA {
            return cely;
        }
        let mut s = self.clone();
        s.ostatne.clear();
        s.povod = json!({
            "jadro": self.vydanie(),
            "spravanie": self.povod.get("spravanie"),
            "kroky": self.kroky().iter().map(|k| json!({
                "par": k.par, "model": k.model, "revizia": k.revizia,
            })).collect::<Vec<_>>(),
            "nastavenia": { "hladanie": self.povod.pointer("/nastavenia/hladanie") },
            "skratene": true,
        });
        let kratky = serde_json::to_string(&s).unwrap_or_default();
        if kratky.len() <= NAJVIAC_ZNACKA {
            kratky
        } else {
            s.povod = json!({ "jadro": self.vydanie(), "skratene": true });
            serde_json::to_string(&s).unwrap_or_default()
        }
    }

    /// Verzia jadra (vydanie) prekladača, napr. „0.6.2“; prázdna = nevie sa.
    pub fn vydanie(&self) -> String {
        self.povod
            .get("jadro")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim_start_matches('v')
            .to_string()
    }

    pub fn kroky(&self) -> Vec<Krok> {
        self.povod
            .get("kroky")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|k| serde_json::from_value(k.clone()).ok())
            .collect()
    }

    /// Smery, ktorými preklad išiel („ru-cs“, „cs-sk“); bez záznamu podľa jazyka cieľa.
    pub fn smery(&self) -> Vec<String> {
        let k: Vec<String> = self.kroky().into_iter().map(|k| k.par).collect();
        if !k.is_empty() {
            return k;
        }
        katalog::pary_pre_jazyk(&self.do_)
            .iter()
            .map(|p| p.to_string())
            .collect()
    }

    /// Presný (hľadanie lúčom) alebo rýchly (greedy) preklad; `None` = nevie sa.
    pub fn rezim(&self) -> Option<Rezim> {
        match self
            .povod
            .pointer("/nastavenia/hladanie")
            .and_then(Value::as_str)
        {
            Some("luc") => Some(Rezim::Presny),
            Some("greedy") => Some(Rezim::Rychly),
            _ => None,
        }
    }

    /// Popis pre človeka: „IRIS 0.6.2 · presný · 23. 12. 2026“, „automatický preklad YouTube“.
    pub fn popis(&self) -> String {
        let mut casti = vec![];
        if self.druh == YOUTUBE {
            casti.push("automatický preklad YouTube".to_string());
        } else {
            let v = self.vydanie();
            casti.push(if v.is_empty() {
                "IRIS".to_string()
            } else {
                format!("IRIS {v}")
            });
            match self.rezim() {
                Some(Rezim::Presny) => casti.push("presný".into()),
                Some(Rezim::Rychly) => casti.push("rýchly".into()),
                None => {}
            }
        }
        let d: Vec<&str> = self.datum.get(..10).unwrap_or("").split('-').collect();
        if let [r, m, d] = d[..] {
            casti.push(format!(
                "{}. {}. {r}",
                d.trim_start_matches('0'),
                m.trim_start_matches('0')
            ));
        }
        casti.join(" · ")
    }
}

/// Režim prekladu IRIS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rezim {
    Presny,
    Rychly,
}

/// Jeden krok reťaze prekladu: model, jeho revízia a súčet súboru.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Krok {
    /// smer, napr. „ru-cs“
    #[serde(default)]
    pub par: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub revizia: String,
    #[serde(default)]
    pub sha256: String,
    /// počet lúčov, s ktorým sa prekladalo (1 = greedy)
    #[serde(default)]
    pub luce: usize,
}

impl Krok {
    /// Rovnaký model: názov a revízia (súčet súboru sa môže medzi balíkmi líšiť).
    pub fn rovnaky(&self, i: &Krok) -> bool {
        self.par == i.par && self.model == i.model && self.revizia == i.revizia
    }
}

/// Záznam o pôvode prekladu, ako ho raz vráti spoločné jadro: modely reťaze, verzia jadra, číslo
/// správania prekladu a nastavenia, ktoré menia text.
pub fn zostav(kroky: &[Krok], rezim: Rezim) -> Value {
    let v = vydania();
    let teraz = v.last();
    json!({
        "verzia": FORMAT_POVODU,
        "jadro": teraz.map(|v| v.verzia.clone()).unwrap_or_default(),
        "spravanie": teraz.map(|v| v.spravanie).unwrap_or(0),
        "kroky": kroky,
        "nastavenia": {
            "hladanie": match rezim {
                Rezim::Presny => "luc",
                Rezim::Rychly => "greedy",
            },
            // súbory pojmov, slovníka, zakázaných slov a adaptéra Kometa zatiaľ nepoužíva
            "pojmy": null,
            "slovnik": null,
            "zakazane": null,
            "adapter": null,
        },
    })
}

// ---------------------------------------------------------------------------------------------
// Rozpoznanie stopy
// ---------------------------------------------------------------------------------------------

/// Čo je titulková stopa zač – podľa štítku, inak podľa názvu, ktorý jej dala Kometa.
#[derive(Clone, Debug, PartialEq)]
pub enum DruhStopy {
    /// strojový preklad (IRIS alebo YouTube) – jediné, čo sa smie vymeniť
    Strojovy(Box<Stitok>),
    /// titulky v pôvodnom jazyku videa (autora alebo rozpoznaná reč originálu)
    Original,
    /// rozpoznaná reč v inom jazyku než originál (prepis dabingu)
    Rec,
    /// titulky autora alebo neznámy pôvod – nikdy sa nemenia
    Ine,
}

/// Jazyk z názvu stopy „… – strojový preklad IRIS (z ruštiny)“.
fn zdroj_z_nazvu(nazov: &str) -> String {
    let Some(x) = nazov
        .rsplit_once("(z ")
        .and_then(|(_, x)| x.strip_suffix(')'))
    else {
        return String::new();
    };
    if let Some(k) = x.strip_prefix("jazyka ") {
        return crate::jazyk::zaklad(k);
    }
    ["ru", "cs", "en", "sk", "uk", "pl", "de"]
        .into_iter()
        .find(|k| {
            crate::sluzba::titulky::nazov_stopy("cs", Povod::PrekladIris { z: k }, false)
                .ends_with(&format!("(z {x})"))
        })
        .unwrap_or("")
        .to_string()
}

/// Rozpozná stopu titulkov. `jazyk` = dvojpísmenový jazyk stopy.
pub fn rozpoznaj(nazov: &str, znacka: Option<&str>, jazyk: &str) -> DruhStopy {
    if let Some(z) = znacka.map(str::trim).filter(|z| !z.is_empty()) {
        // štítok, ktorému táto Kometa nerozumie, patrí novšej – stopa sa nemení
        return match Stitok::z_textu(z) {
            Some(s) if s.druh == IRIS || s.druh == YOUTUBE => DruhStopy::Strojovy(Box::new(s)),
            Some(s) if s.druh == REC => DruhStopy::Rec,
            _ => DruhStopy::Ine,
        };
    }
    if nazov.contains(" – strojový preklad IRIS") {
        return DruhStopy::Strojovy(Box::new(Stitok::bez_stitku(&zdroj_z_nazvu(nazov), jazyk)));
    }
    if nazov.ends_with(" – automatický preklad YouTube") {
        return DruhStopy::Strojovy(Box::new(Stitok {
            druh: YOUTUBE.into(),
            do_: jazyk.into(),
            ..Default::default()
        }));
    }
    if nazov.ends_with(" – originál") || nazov.ends_with("(originál)") {
        return DruhStopy::Original;
    }
    if nazov.ends_with(" – automaticky rozpoznané")
        || nazov.ends_with(" – rozpoznaná reč")
        || nazov.ends_with(crate::sluzba::titulky::PODLA_DABINGU)
    {
        return DruhStopy::Rec;
    }
    DruhStopy::Ine
}

// ---------------------------------------------------------------------------------------------
// Vydania prekladača: lepší / rovnaký / horší
// ---------------------------------------------------------------------------------------------

/// Kvalita smeru oproti predošlému vydaniu, ako ju nameral projekt IRIS.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kvalita {
    Lepsi,
    Rovnaky,
    Horsi,
}

/// Jedno vydanie prekladača v tabuľke.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Vydanie {
    pub verzia: String,
    /// číslo správania prekladu – zvýši sa, len keď sa môže zmeniť text
    #[serde(default)]
    pub spravanie: u32,
    /// smer („ru-cs“) → kvalita oproti predošlému vydaniu; smer, ktorý tu nie je, sa nezmenil
    #[serde(default)]
    pub smery: BTreeMap<String, Kvalita>,
}

/// Tabuľka vydaní od najstaršieho; posledné je to, ktorým Kometa prekladá. **Pri prechode na nové
/// vydanie IRIS sem pribudne riadok** s údajom lepší / rovnaký / horší z jeho poznámok, napr.
/// `("0.7.0", 2, &[("ru-cs", Lepsi), ("cs-sk", Rovnaky), ("ru-en", Rovnaky)])`.
const VYDANIA: &[(&str, u32, SmeryVydania)] = &[("0.6.2", 1, &[])];
type SmeryVydania = &'static [(&'static str, Kvalita)];

/// Tabuľka vydaní (pre skúšky ju nahradí JSON v súbore z `KOMETA_PREKLAD_VYDANIA`).
pub fn vydania() -> Vec<Vydanie> {
    if let Some(f) = std::env::var_os("KOMETA_PREKLAD_VYDANIA") {
        if let Some(v) = std::fs::read(f)
            .ok()
            .and_then(|b| serde_json::from_slice::<Vec<Vydanie>>(&b).ok())
        {
            return v;
        }
    }
    VYDANIA
        .iter()
        .map(|(v, s, smery)| Vydanie {
            verzia: v.to_string(),
            spravanie: *s,
            smery: smery.iter().map(|(p, k)| (p.to_string(), *k)).collect(),
        })
        .collect()
}

/// Smery, ktoré sú od vydania `od` lepšie – prázdne, keď zlepšenie nie je, keď sa vydanie nepozná
/// alebo keď sa niektorý smer medzitým zhoršil (vtedy sa nič neponúka).
fn lepsie_smery(tabulka: &[Vydanie], od: &str, smery: &[String]) -> Vec<String> {
    let Some(i) = tabulka.iter().position(|v| v.verzia == od) else {
        return vec![];
    };
    let mut out = vec![];
    for s in smery {
        let sucet: i32 = tabulka[i + 1..]
            .iter()
            .filter_map(|v| v.smery.get(s))
            .map(|k| match k {
                Kvalita::Lepsi => 1,
                Kvalita::Rovnaky => 0,
                Kvalita::Horsi => -1,
            })
            .sum();
        match sucet {
            x if x > 0 => out.push(s.clone()),
            x if x < 0 => return vec![],
            _ => {}
        }
    }
    out
}

/// Čo sa dá so starším prekladom urobiť.
#[derive(Clone, Debug, PartialEq)]
pub enum Ponuka {
    /// dá sa zlepšiť – dôvod pre človeka
    Zlepsit(String),
    /// lepší preklad sa nečaká; preloží sa znova len na výslovnú žiadosť
    Znova(String),
}

/// Posúdi preklad podľa štítku. Výmena prekladá vždy v presnom režime.
pub fn posud(s: &Stitok) -> Ponuka {
    posud_podla(&vydania(), s)
}

fn posud_podla(tabulka: &[Vydanie], s: &Stitok) -> Ponuka {
    if s.druh == YOUTUBE {
        return Ponuka::Znova("dá sa preložiť znova prekladačom IRIS".into());
    }
    let lepsie = lepsie_smery(tabulka, &s.vydanie(), &s.smery());
    if !lepsie.is_empty() {
        return Ponuka::Zlepsit(format!(
            "novší prekladač je lepší ({})",
            lepsie
                .iter()
                .map(|p| p.to_uppercase().replace('-', " → "))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    match s.rezim() {
        Some(Rezim::Rychly) => Ponuka::Zlepsit("rýchly preklad sa nahradí presným".into()),
        Some(Rezim::Presny) => Ponuka::Znova("preložené rovnako dobrým prekladačom".into()),
        None => Ponuka::Znova("zo staršej Komety, režim sa nevie".into()),
    }
}

#[cfg(test)]
mod testy {
    use super::*;

    fn t(text: &str) -> Vec<Titulok> {
        vec![Titulok {
            od: 0,
            do_: 1000,
            text: text.into(),
        }]
    }

    fn krok(par: &str) -> Krok {
        Krok {
            par: par.into(),
            model: format!("skúšobný {par}"),
            revizia: "r1".into(),
            sha256: "ab".repeat(32),
            luce: 4,
        }
    }

    fn iris(jadro: &str, do_: &str, hladanie: &str) -> Stitok {
        let kroky: Vec<Krok> = katalog::pary_pre_jazyk(do_)
            .iter()
            .map(|p| krok(p))
            .collect();
        let mut p = zostav(
            &kroky,
            if hladanie == "greedy" {
                Rezim::Rychly
            } else {
                Rezim::Presny
            },
        );
        p["jadro"] = json!(jadro);
        Stitok::novy(IRIS, "ru", do_, "rad", p, &t("Ahoj"))
    }

    #[test]
    fn stitok_zachova_cely_zaznam_aj_nezname_polia() {
        // záznam budúceho spoločného jadra: polia, ktoré Kometa nepozná, na všetkých úrovniach
        let povod = json!({
            "verzia": 3, "jadro": "0.9.0", "spravanie": 7, "nove_pole": [1, {"x": null}],
            "kroky": [{"par": "ru-cs", "model": "M", "revizia": "r", "sha256": "s", "teplota": 0.5}],
            "nastavenia": {"hladanie": "luc", "luce": 6, "pojmy": "sha…", "ine": true},
        });
        let mut s = Stitok::novy(IRIS, "ru-RU", "cs", "rad", povod.clone(), &t("Ahoj"));
        s.ostatne.insert("z_buducnosti".into(), json!("ostane"));
        let z = Stitok::z_textu(&s.znacka()).unwrap();
        assert_eq!(z, s);
        assert_eq!(z.povod, povod);
        assert_eq!(z.ostatne["z_buducnosti"], "ostane");
        assert_eq!((z.z.as_str(), z.do_.as_str()), ("ru", "cs"));
        assert_eq!(z.vydanie(), "0.9.0");
        assert_eq!(z.rezim(), Some(Rezim::Presny));
        assert_eq!(z.kroky()[0].revizia, "r");
        assert!(Stitok::z_textu("{}").is_none() && Stitok::z_textu("nie json").is_none());
    }

    #[test]
    fn privelky_zaznam_sa_do_videa_skrati() {
        let mut s = iris("0.6.2", "sk", "luc");
        s.povod["poznamka"] = json!("x".repeat(NAJVIAC_ZNACKA));
        let z = s.znacka();
        assert!(z.len() <= NAJVIAC_ZNACKA, "{}", z.len());
        let z = Stitok::z_textu(&z).unwrap();
        assert_eq!(z.smery(), ["ru-cs", "cs-sk"]);
        assert_eq!(z.rezim(), Some(Rezim::Presny));
        assert_eq!(z.vydanie(), "0.6.2");
        assert_eq!(z.text, s.text);
    }

    #[test]
    fn model_je_rovnaky_podla_nazvu_a_revizie() {
        let a = krok("ru-cs");
        let b = Krok {
            sha256: "iný súčet, rovnaké váhy".into(),
            ..a.clone()
        };
        assert!(a.rovnaky(&b));
        assert!(!a.rovnaky(&Krok {
            revizia: "r2".into(),
            ..a.clone()
        }));
    }

    #[test]
    fn rozpoznanie_stopy_podla_nazvu_a_stitku() {
        use crate::sluzba::titulky::nazov_stopy;
        let r = |kod: &str, p, o| rozpoznaj(&nazov_stopy(kod, p, o), None, kod);
        for z in ["ru", "uk", "en"] {
            let DruhStopy::Strojovy(s) = r("sk", Povod::PrekladIris { z }, false) else {
                panic!("IRIS z {z}");
            };
            assert_eq!((s.z.as_str(), s.do_.as_str()), (z, "sk"));
            assert_eq!(s.vydanie(), "0.6.2");
            assert_eq!(s.rezim(), None, "režim sa pri 2.8.0 nevie");
            assert_eq!(s.popis(), "IRIS 0.6.2");
        }
        let DruhStopy::Strojovy(s) = r("cs", Povod::PrekladZdroja, false) else {
            panic!("YouTube");
        };
        assert_eq!(s.druh, YOUTUBE);
        assert_eq!(r("ru", Povod::Autor, true), DruhStopy::Original);
        assert_eq!(r("ru", Povod::Rozpoznane, true), DruhStopy::Original);
        assert_eq!(
            r("cs", Povod::Rozpoznane, false),
            DruhStopy::Rec,
            "prepis dabingu"
        );
        assert_eq!(r("cs", Povod::Rec, false), DruhStopy::Rec);
        assert_eq!(r("cs", Povod::Autor, false), DruhStopy::Ine);
        assert_eq!(rozpoznaj("", None, "cs"), DruhStopy::Ine);
        // štítok má prednosť pred názvom; neznámy štítok = nedotknuteľné
        let s = iris("0.6.2", "cs", "luc");
        assert!(matches!(
            rozpoznaj("premenovaná", Some(&s.znacka()), "cs"),
            DruhStopy::Strojovy(x) if *x == s
        ));
        assert_eq!(
            rozpoznaj(
                "Čeština – strojový preklad IRIS (z ruštiny)",
                Some("{\"druh\":\"iný\"}"),
                "cs"
            ),
            DruhStopy::Ine
        );
    }

    #[test]
    fn ponuka_len_pri_lepsom_modeli_a_v_dotknutych_smeroch() {
        let tab = |v: &[(&str, &[(&str, Kvalita)])]| -> Vec<Vydanie> {
            v.iter()
                .enumerate()
                .map(|(i, (v, s))| Vydanie {
                    verzia: v.to_string(),
                    spravanie: i as u32 + 1,
                    smery: s.iter().map(|(p, k)| (p.to_string(), *k)).collect(),
                })
                .collect()
        };
        use Kvalita::*;
        let zlepsi = |t: &[Vydanie], s: &Stitok| matches!(posud_podla(t, s), Ponuka::Zlepsit(_));
        let (cs, sk, en) = (
            iris("0.6.2", "cs", "luc"),
            iris("0.6.2", "sk", "luc"),
            iris("0.6.2", "en", "luc"),
        );
        // dnešná tabuľka: jediné vydanie – nie je čo ponúknuť
        let dnes = tab(&[("0.6.2", &[])]);
        assert!(!zlepsi(&dnes, &cs) && !zlepsi(&dnes, &sk) && !zlepsi(&dnes, &en));
        // „rovnaký“ sa neponúka ani pri zmenenom čísle správania
        let r = tab(&[("0.6.2", &[]), ("0.6.3", &[("ru-cs", Rovnaky)])]);
        assert!(!zlepsi(&r, &cs) && !zlepsi(&r, &sk));
        // lepšie RU → CS ovplyvní češtinu aj slovenčinu, angličtinu nie
        let l = tab(&[("0.6.2", &[]), ("0.7.0", &[("ru-cs", Lepsi)])]);
        assert!(zlepsi(&l, &cs) && zlepsi(&l, &sk) && !zlepsi(&l, &en));
        // lepšie CS → SK len slovenčinu
        let l = tab(&[("0.6.2", &[]), ("0.7.0", &[("cs-sk", Lepsi)])]);
        assert!(!zlepsi(&l, &cs) && zlepsi(&l, &sk));
        // preklad z najnovšieho vydania; vydanie, ktoré Kometa nepozná; zhoršený krok reťaze
        assert!(!zlepsi(&l, &iris("0.7.0", "sk", "luc")));
        assert!(!zlepsi(&l, &iris("9.0", "sk", "luc")));
        let h = tab(&[
            ("0.6.2", &[]),
            ("0.7.0", &[("ru-cs", Horsi), ("cs-sk", Lepsi)]),
        ]);
        assert!(!zlepsi(&h, &sk));
        // rýchly → presný aj bez nového vydania; bez štítku a YouTube len na žiadosť
        assert!(zlepsi(&dnes, &iris("0.6.2", "cs", "greedy")));
        assert!(!zlepsi(&dnes, &Stitok::bez_stitku("ru", "cs")));
        assert!(zlepsi(&l, &Stitok::bez_stitku("ru", "sk")));
        let yt = Stitok {
            druh: YOUTUBE.into(),
            do_: "cs".into(),
            ..Default::default()
        };
        assert!(!zlepsi(&l, &yt));
    }

    #[test]
    fn popis_pre_cloveka() {
        let mut s = iris("0.6.2", "cs", "greedy");
        s.datum = "2026-12-03T07:05".into();
        assert_eq!(s.popis(), "IRIS 0.6.2 · rýchly · 3. 12. 2026");
        s.druh = YOUTUBE.into();
        assert_eq!(s.popis(), "automatický preklad YouTube · 3. 12. 2026");
    }
}
