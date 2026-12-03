//! Falošná napaľovačka pre skúšky (`KOMETA_SKUSKA_NAPALOVANIE` = cesta k JSON):
//!
//! ```json
//! {"vystup": "/tmp/napalene", "mechaniky": [
//!   {"druh": "CD-R", "stav": "prazdny", "sektorov": 360000, "pomaly_ms": 20},
//!   {"druh": "DVD+RW", "stav": "data", "sektorov": 2295104},
//!   {"stav": "ziadny"}, {"druh": "DVD-R", "stav": "prazdny", "chyba_pri": 0.5}]}
//! ```
//!
//! „Napálený“ obraz ISO sa skopíruje do `vystup/disk-N.iso`, zvukové CD do `vystup/cd-N/cd.cue`
//! a `cd.bin`. Stav diskov (napálený, vymazaný, vysunutý) si pamätá do konca behu.

use super::{
    zvuk_cd, InfoNapalovacky, Medium, Priebeh, PripraveneCd, VolbyZapisu, Zapisovac, ZRUSENE,
};
use serde::Deserialize;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct FalosnaMechanika {
    pub nazov: String,
    pub druh: String,
    /// „prazdny“, „data“, „ziadny“, „chyba“
    pub stav: String,
    pub sektorov: u64,
    /// pri akej časti zápisu mechanika zlyhá (0–1)
    pub chyba_pri: Option<f64>,
    /// spomalenie každého kúsku zápisu (ms)
    pub pomaly_ms: u64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Falosna {
    pub vystup: PathBuf,
    pub mechaniky: Vec<FalosnaMechanika>,
}

/// Zmenený stav diskov (index → stav).
static STAV: Mutex<Option<HashMap<usize, String>>> = Mutex::new(None);

fn stav(i: usize, m: &FalosnaMechanika) -> String {
    STAV.lock()
        .unwrap()
        .as_ref()
        .and_then(|s| s.get(&i).cloned())
        .unwrap_or_else(|| m.stav.clone())
}

fn nastav(i: usize, s: &str) {
    STAV.lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(i, s.into());
}

impl Falosna {
    pub fn nacitaj() -> Option<Falosna> {
        let p = std::env::var("KOMETA_SKUSKA_NAPALOVANIE")
            .ok()
            .filter(|x| !x.is_empty())?;
        serde_json::from_slice(&std::fs::read(p).ok()?).ok()
    }

    fn index(&self, cesta: &str) -> Result<usize, String> {
        cesta
            .strip_prefix("skuska-nap:")
            .and_then(|i| i.parse::<usize>().ok())
            .filter(|i| *i < self.mechaniky.len())
            .ok_or_else(|| "Skúšobná napaľovačka nie je.".to_string())
    }

    fn medium(&self, i: usize) -> Medium {
        let m = &self.mechaniky[i];
        match stav(i, m).as_str() {
            "ziadny" => Medium::bez_disku(),
            "chyba" => Medium::chyba("Mechanika hlási chybu (skúška)."),
            s => Medium {
                stav: s.into(),
                druh: m.druh.clone(),
                kapacita: m.sektorov,
                volne: if s == "prazdny" { m.sektorov } else { 0 },
                ..Default::default()
            }
            .dopln(),
        }
    }

    /// Simulovaný zápis `bajtov` po kúskoch s priebehom; zlyhá pri `chyba_pri`.
    fn zapisuj(
        &self,
        i: usize,
        bajtov: u64,
        p: &Priebeh,
        mut kusok: impl FnMut(u64) -> Result<(), String>,
    ) -> Result<(), String> {
        let m = &self.mechaniky[i];
        let krok = (bajtov / 40).max(1);
        let mut hotovo = 0u64;
        while hotovo < bajtov {
            if p.zrusene() {
                return Err(ZRUSENE.into());
            }
            let n = krok.min(bajtov - hotovo);
            kusok(n)?;
            hotovo += n;
            let podiel = hotovo as f64 / bajtov as f64;
            if m.chyba_pri.is_some_and(|c| podiel >= c) {
                return Err("Zápis sa nepodaril – mechanika hlási chybu zápisu (skúška). Disk je asi poškodený.".into());
            }
            p.faza("napaluje", podiel, Some(16.0));
            if m.pomaly_ms > 0 {
                std::thread::sleep(Duration::from_millis(m.pomaly_ms));
            }
        }
        p.faza("uzatvara", 0.5, None);
        Ok(())
    }
}

fn kopiruj_s_priebehom(
    z: &Path,
    ciel: &Path,
    f: &Falosna,
    i: usize,
    p: &Priebeh,
) -> Result<(), String> {
    let mut vstup = std::fs::File::open(z).map_err(|e| e.to_string())?;
    let mut von = std::fs::File::create(ciel).map_err(|e| e.to_string())?;
    let n = vstup.metadata().map(|m| m.len()).unwrap_or(0);
    let mut buf = vec![];
    f.zapisuj(i, n, p, |k| {
        buf.resize(k as usize, 0);
        vstup.read_exact(&mut buf).map_err(|e| e.to_string())?;
        von.write_all(&buf).map_err(|e| e.to_string())
    })
}

impl Zapisovac for Falosna {
    fn mechaniky(&self) -> Result<Vec<InfoNapalovacky>, String> {
        Ok((0..self.mechaniky.len())
            .map(|i| InfoNapalovacky {
                cesta: format!("skuska-nap:{i}"),
                nazov: if self.mechaniky[i].nazov.is_empty() {
                    format!("Skúšobná napaľovačka {}", i + 1)
                } else {
                    self.mechaniky[i].nazov.clone()
                },
                medium: self.medium(i),
            })
            .collect())
    }

    fn napal_obraz(
        &self,
        cesta: &str,
        obraz: &Path,
        v: &VolbyZapisu,
        p: &Priebeh,
    ) -> Result<(), String> {
        let i = self.index(cesta)?;
        std::fs::create_dir_all(&self.vystup).map_err(|e| e.to_string())?;
        let ciel = self.vystup.join(format!("disk-{i}.iso"));
        kopiruj_s_priebehom(obraz, &ciel, self, i, p)?;
        nastav(i, "data");
        if v.overit {
            p.faza("overuje", 0.0, None);
            let a = std::fs::read(obraz).map_err(|e| e.to_string())?;
            let b = std::fs::read(&ciel).map_err(|e| e.to_string())?;
            if a != b {
                return Err("Overenie zlyhalo – napálené údaje sa líšia od obrazu.".into());
            }
            p.faza("overuje", 1.0, None);
        }
        Ok(())
    }

    fn napal_zvuk(
        &self,
        cesta: &str,
        cd: &PripraveneCd,
        docasny: &Path,
        _v: &VolbyZapisu,
        p: &Priebeh,
    ) -> Result<(), String> {
        let i = self.index(cesta)?;
        let cue = zvuk_cd::cue_bin(cd, docasny, false)?;
        let ciel = self.vystup.join(format!("cd-{i}"));
        let _ = std::fs::remove_dir_all(&ciel);
        std::fs::create_dir_all(&ciel).map_err(|e| e.to_string())?;
        kopiruj_s_priebehom(&docasny.join("cd.bin"), &ciel.join("cd.bin"), self, i, p)?;
        std::fs::copy(&cue, ciel.join("cd.cue")).map_err(|e| e.to_string())?;
        nastav(i, "data");
        Ok(())
    }

    fn vymaz(&self, cesta: &str, _uplne: bool, p: &Priebeh) -> Result<(), String> {
        let i = self.index(cesta)?;
        for k in 0..=10 {
            if p.zrusene() {
                return Err(ZRUSENE.into());
            }
            p.faza("maze", k as f64 / 10.0, None);
            std::thread::sleep(Duration::from_millis(self.mechaniky[i].pomaly_ms.min(100)));
        }
        nastav(i, "prazdny");
        Ok(())
    }

    fn vysun(&self, cesta: &str) -> bool {
        match self.index(cesta) {
            Ok(i) => {
                nastav(i, "ziadny");
                true
            }
            Err(_) => false,
        }
    }

    fn over_zvuk(&self, cesta: &str, cd: &PripraveneCd) -> Result<(), String> {
        let i = self.index(cesta)?;
        let t = std::fs::read_to_string(self.vystup.join(format!("cd-{i}/cd.cue")))
            .map_err(|_| "Napálené CD sa nedá prečítať na overenie.".to_string())?;
        let s: Vec<(u32, u32)> = zvuk_cd::citaj_cue(&t)
            .iter()
            .map(|x| (x.1 as u32, 0))
            .collect();
        super::porovnaj_obsah(&s, cd)
    }
}
