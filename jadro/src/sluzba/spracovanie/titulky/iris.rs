//! Strojový prekladač IRIS pre vrstvu titulkov ([`Prekladac`] nad [`crate::preklad::prekladac`]).
//!
//! - Modely z úložiska Komety alebo z aplikácie IRIS cez [`Sklad::najdi`] (len so zhodným súčtom),
//!   nie z jedného priečinka.
//! - Režim (presný = hľadanie lúčom, rýchly = greedy) a počet vlákien z nastavení.
//! - Počíta sa mimo vlákien tokio (volajúci ho púšťa cez `spawn_blocking`); naraz prekladá len
//!   jedna úloha (preklad zaberie procesor – doplnenie titulkov, rad prekladov aj sťahovanie
//!   z karty Jazykové stopy čakajú na seba).
//! - Zrušenie sa kontroluje medzi dávkami viet ([`DAVKA_VIET`]), priebeh sa hlási po vetách.
//! - Ku každému prekladu dá záznam o pôvode ([`Prekladac::povod`]): modely reťaze (názov, revízia,
//!   SHA-256), verzia jadra a nastavenia – z neho je štítok stopy ([`super::povod`]).

use super::povod::{self, Krok, Rezim};
use super::ziskaj::Prekladac;
use crate::chyba::{Chyba, Vysledok};
use crate::preklad::katalog::{self, Katalog};
use crate::preklad::konfig::KonfigMarian;
use crate::preklad::modely::{sha256_suboru, Sklad};
use crate::preklad::prekladac::{trasa_z, Par, PrekladTrasou};
use crate::preklad::prikaz::preloz_riadky;
use crate::preklad::subor::SuborModelu;
use crate::sluzba::nastavenia::Nastavenia;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// Dôvod, keď modely pre cieľ nie sú nainštalované.
pub const CHYBA_MODEL: &str = "Chýba model IRIS – Nastavenia → Preklad titulkov";
/// Dôvod, keď je offline preklad v nastaveniach vypnutý.
pub const VYPNUTY: &str =
    "Offline preklad titulkov (IRIS) je vypnutý – Nastavenia → Preklad titulkov";

/// Koľko viet sa prekladá medzi dvoma kontrolami zrušenia.
pub const DAVKA_VIET: usize = 150;

/// Naraz prekladá len jedna úloha.
static ZAMOK: Mutex<()> = Mutex::new(());

/// Prekladač IRIS s modelmi nájdenými v úložisku.
pub struct IrisPrekladac {
    modely: HashMap<Par, PathBuf>,
    /// `Some(1)` = greedy (rýchly), `None` = lúče modelu (presný)
    luce: Option<usize>,
    vlakna: usize,
    /// modely, ktoré sú overené z katalógu (o ostatných sa údaje zistia zo súboru)
    z_katalogu: HashSet<Par>,
    /// čakať na iný práve bežiaci preklad (krátka ukážka nečaká)
    cakat: bool,
}

/// Voľby prekladu z nastavení: (zapnutý, lúče, vlákna).
pub fn volby(n: &Nastavenia) -> (bool, Option<usize>, usize) {
    let luce = (n.text("preklad_rezim") == "rychly").then_some(1);
    (
        n.ano("preklad_zapnute", true),
        luce,
        crate::sluzba::preklad::vlakna(n),
    )
}

impl IrisPrekladac {
    /// Prekladač z daných modelov (skúšky, príkaz `kometa preloz`).
    pub fn new(modely: HashMap<Par, PathBuf>, luce: Option<usize>, vlakna: usize) -> Self {
        IrisPrekladac {
            modely,
            luce,
            vlakna: vlakna.max(1),
            z_katalogu: HashSet::new(),
            cakat: true,
        }
    }

    /// Prekladač na ukážku pár viet: nečaká, kým dobehne bežiaci preklad celého videa.
    pub fn bez_cakania(mut self) -> Self {
        self.cakat = false;
        self
    }

    /// Nájde nainštalované modely katalógu (vlastné alebo z aplikácie IRIS). Môže chvíľu počítať
    /// súčet SHA-256 (zapamätá sa), preto ho volaj mimo vlákien async.
    pub fn najdi(luce: Option<usize>, vlakna: usize) -> Self {
        let katalog = Katalog::aktualny();
        let sklad = Sklad::predvoleny();
        let modely: HashMap<Par, PathBuf> = katalog
            .modely
            .iter()
            .filter_map(|m| {
                let par = Par::z_textu(&m.par)?;
                sklad.najdi(m).map(|n| (par, n.cesta))
            })
            .collect();
        let z_katalogu = modely.keys().cloned().collect();
        IrisPrekladac {
            z_katalogu,
            ..Self::new(modely, luce, vlakna)
        }
    }

    /// Prekladač podľa nastavení, ak je offline preklad zapnutý a modely aspoň pre jeden z cieľov
    /// sú nainštalované; inak dôvod ([`VYPNUTY`], [`CHYBA_MODEL`]). `z` = jazyk zdroja (originálu),
    /// ak je známy.
    pub fn z_nastaveni(n: &Nastavenia, z: Option<&str>, ciele: &[String]) -> Result<Self, String> {
        Self::z_volieb(volby(n), z, ciele)
    }

    /// Ako [`IrisPrekladac::z_nastaveni`], s voľbami z [`volby`] (bez zámku nastavení).
    pub fn z_volieb(
        (zapnuty, luce, vlakna): (bool, Option<usize>, usize),
        z: Option<&str>,
        ciele: &[String],
    ) -> Result<Self, String> {
        if !zapnuty {
            return Err(VYPNUTY.into());
        }
        let p = Self::najdi(luce, vlakna);
        let z = z.map(crate::jazyk::zaklad);
        let vie = ciele.iter().any(|c| {
            let c = crate::jazyk::zaklad(c);
            match &z {
                Some(z) => *z != c && p.cesta(z, &c).is_some(),
                // pôvodný jazyk zatiaľ neznámy: aspoň model, ktorý do cieľa prekladá
                None => p.modely.keys().any(|k| k.ciel == c),
            }
        });
        if vie {
            Ok(p)
        } else {
            Err(CHYBA_MODEL.into())
        }
    }

    /// Je to jazyk, do ktorého Kometa prekladá (CS, SK, EN)?
    pub fn prekladany_jazyk(kod: &str) -> bool {
        !katalog::pary_pre_jazyk(&crate::jazyk::zaklad(kod)).is_empty()
    }

    fn pary(&self) -> HashSet<Par> {
        self.modely.keys().cloned().collect()
    }

    /// Údaje o modeli smeru: z katalógu (súbor je overený súčtom), inak zo samotného súboru.
    fn krok(&self, par: &Par, cesta: &Path) -> Krok {
        let subor = SuborModelu::otvor(cesta).ok();
        let luce = self.luce.unwrap_or_else(|| {
            subor
                .as_ref()
                .and_then(|s| KonfigMarian::zo_suboru(s).ok())
                .map(|k| k.hladanie.luce)
                .unwrap_or(0)
        });
        let par_text = par.to_string();
        let katalog = Katalog::aktualny();
        let sha256 = if self.z_katalogu.contains(par) {
            katalog
                .model(&par_text)
                .map(|m| m.sha256.clone())
                .unwrap_or_default()
        } else {
            sha256_suboru(cesta).unwrap_or_default()
        };
        if let Some(m) = katalog
            .modely
            .iter()
            .find(|m| m.par == par_text && !sha256.is_empty() && m.sha256 == sha256)
        {
            return Krok {
                par: par_text,
                model: m.model.clone(),
                revizia: m.revizia.clone(),
                sha256,
                luce,
            };
        }
        let udaj = |k: &[&str]| {
            let p = subor.as_ref()?.povod()?;
            k.iter()
                .find_map(|k| p.get(*k)?.as_str().map(str::to_string))
        };
        Krok {
            par: par_text,
            model: udaj(&["repo", "source"]).unwrap_or_else(|| {
                cesta
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default()
            }),
            revizia: udaj(&["revision"]).unwrap_or_default(),
            sha256,
            luce,
        }
    }
}

impl Prekladac for IrisPrekladac {
    fn cesta(&self, z: &str, do_: &str) -> Option<Vec<(String, String)>> {
        trasa_z(&self.pary(), z, do_).map(|t| t.into_iter().map(|p| (p.zdroj, p.ciel)).collect())
    }

    fn povod(&self, z: &str, do_: &str) -> Option<Value> {
        let kroky: Vec<Krok> = trasa_z(&self.pary(), z, do_)?
            .iter()
            .map(|p| self.krok(p, &self.modely[p]))
            .collect();
        Some(povod::zostav(
            &kroky,
            if self.luce == Some(1) {
                Rezim::Rychly
            } else {
                Rezim::Presny
            },
        ))
    }

    fn preloz(
        &self,
        z: &str,
        do_: &str,
        texty: &[String],
        zrus: &CancellationToken,
        priebeh: &(dyn Fn(usize, usize) + Sync),
    ) -> Vysledok<Vec<String>> {
        let trasa = trasa_z(&self.pary(), z, do_).ok_or_else(|| Chyba::Ine(CHYBA_MODEL.into()))?;
        // naraz prekladá len jedna úloha – čakanie sa dá zrušiť
        let _zamok = loop {
            if zrus.is_cancelled() {
                return Err(Chyba::Pauza);
            }
            if !self.cakat {
                break None;
            }
            match ZAMOK.try_lock() {
                Ok(z) => break Some(z),
                Err(std::sync::TryLockError::Poisoned(e)) => break Some(e.into_inner()),
                Err(std::sync::TryLockError::WouldBlock) => {
                    std::thread::sleep(Duration::from_millis(100))
                }
            }
        };
        let prekladac = PrekladTrasou::zo_suborov(trasa, &self.modely)?;
        let spolu = texty.len();
        let mut out = Vec::with_capacity(spolu);
        priebeh(0, spolu);
        for kus in texty.chunks(DAVKA_VIET) {
            if zrus.is_cancelled() {
                return Err(Chyba::Pauza);
            }
            let hotovo = out.len();
            let p = preloz_riadky(&prekladac, kus, self.luce, self.vlakna, &|h, _| {
                priebeh(hotovo + h, spolu)
            })?;
            out.extend(p);
        }
        if zrus.is_cancelled() {
            return Err(Chyba::Pauza);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod testy {
    use super::*;

    fn data(meno: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("testdata/preklad")
            .join(meno)
    }

    fn male() -> IrisPrekladac {
        let mut m = HashMap::new();
        m.insert(Par::new("ru", "cs"), data("mala-int8.iris"));
        m.insert(Par::new("cs", "sk"), data("mala-f32.iris"));
        IrisPrekladac::new(m, Some(1), 2)
    }

    #[test]
    fn trasa_cez_cestinu_a_preklad_po_davkach_so_zrusenim() {
        let p = male();
        assert_eq!(
            p.cesta("ru", "sk"),
            Some(vec![
                ("ru".to_string(), "cs".to_string()),
                ("cs".to_string(), "sk".to_string())
            ])
        );
        assert_eq!(p.cesta("ru", "en"), None);
        let texty: Vec<String> = (0..(DAVKA_VIET + 7)).map(|i| format!("film {i}")).collect();
        let posledny = Mutex::new((0, 0));
        let out = p
            .preloz("ru", "cs", &texty, &CancellationToken::new(), &|h, s| {
                *posledny.lock().unwrap() = (h, s)
            })
            .unwrap();
        assert_eq!(out.len(), texty.len());
        assert_eq!(*posledny.lock().unwrap(), (texty.len(), texty.len()));
        // rovnaký výsledok ako jedna dávka bez delenia (dávky nemenia preklad)
        let jeden = p
            .preloz(
                "ru",
                "cs",
                &texty[..3],
                &CancellationToken::new(),
                &|_, _| {},
            )
            .unwrap();
        assert_eq!(jeden[..], out[..3]);
        let z = CancellationToken::new();
        z.cancel();
        assert!(matches!(
            p.preloz("ru", "cs", &texty, &z, &|_, _| {}),
            Err(Chyba::Pauza)
        ));
        assert!(matches!(
            p.preloz("ru", "en", &texty, &CancellationToken::new(), &|_, _| {}),
            Err(Chyba::Ine(t)) if t == CHYBA_MODEL
        ));
    }
}
