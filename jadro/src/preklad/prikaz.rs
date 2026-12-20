//! Príkaz `kometa preloz` – preklad riadkov pre iné programy v tvare `iris lines` z IRIS 0.6.2: na
//! štandardnom vstupe JSON `{"lines": ["…", …]}` (alebo len zoznam textov), na štandardnom výstupe
//! `{"format":1,"from":…,"to":…,"route":[…],"lines":[…]}` v rovnakom poradí, priebeh na štandardný
//! chybový výstup ako riadky `{"done":n,"total":m}`. Chyba je jeden objekt
//! `{"format":1,"error":{"code":…,"message":…}}` na štandardnom výstupe; kódy ako IRIS: `usage`
//! (návratový kód 2), `input`, `models`, `route`, `failed` (1). Prázdny riadok ostane, ako je.
//! Riadky sa prekladajú súbežne (každé vlákno vlastná relácia dekodéra); výsledok nezávisí od počtu
//! vlákien.

use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

use serde::Serialize;
use serde_json::Value;

use crate::chyba::Chyba;

use super::prekladac::{je_kod, Balicky, PrekladTrasou, DAVKA};

/// Verzia JSON, ktorý príkaz číta a píše.
pub const FORMAT: i64 = 1;

/// Voľby príkazu (ako `iris lines --models … --from … --to … [--greedy] [--beams N]`).
#[derive(Debug, Clone, Default)]
pub struct VolbyPrekladu {
    pub modely: Option<PathBuf>,
    pub z: Option<String>,
    pub do_jazyka: Option<String>,
    pub greedy: bool,
    pub luce: Option<usize>,
    /// Počet vlákien (predvolene podľa procesora).
    pub vlakna: Option<usize>,
}

/// Chyba príkazu s kódom (usage, input, models, route, failed).
#[derive(Debug, Clone, PartialEq)]
pub struct ChybaPrikazu {
    pub kod: &'static str,
    pub sprava: String,
}

impl ChybaPrikazu {
    fn new(kod: &'static str, sprava: impl Into<String>) -> Self {
        Self {
            kod,
            sprava: sprava.into(),
        }
    }

    /// `{"format":1,"error":{"code":…,"message":…}}` (poradie kľúčov ako v IRIS)
    pub fn json(&self) -> String {
        #[derive(Serialize)]
        struct Chyba<'a> {
            code: &'a str,
            message: &'a str,
        }
        #[derive(Serialize)]
        struct Obal<'a> {
            format: i64,
            error: Chyba<'a>,
        }
        serde_json::to_string(&Obal {
            format: FORMAT,
            error: Chyba {
                code: self.kod,
                message: &self.sprava,
            },
        })
        .unwrap_or_default()
    }

    /// Návratový kód programu: 2 pri zlom použití, inak 1.
    pub fn navratovy_kod(&self) -> i32 {
        if self.kod == "usage" {
            2
        } else {
            1
        }
    }
}

/// Výsledok príkazu: `{"format":1,"from":…,"to":…,"route":[…],"lines":[…]}` (poradie ako v IRIS).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VystupPrekladu {
    pub format: i64,
    pub from: String,
    pub to: String,
    pub route: Vec<String>,
    pub lines: Vec<String>,
}

impl VystupPrekladu {
    pub fn json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// Spustí príkaz: overí voľby a modely, prečíta riadky zo `vstup`, preloží ich a vráti výsledok.
/// `priebeh(hotovo, spolu)` sa volá po každom riadku.
pub fn spusti(
    volby: &VolbyPrekladu,
    vstup: impl Read,
    priebeh: &(dyn Fn(usize, usize) + Sync),
) -> Result<VystupPrekladu, ChybaPrikazu> {
    let modely = volby
        .modely
        .clone()
        .ok_or_else(|| ChybaPrikazu::new("usage", "chýba --models <priečinok>"))?;
    let z = kod(volby.z.as_deref(), "--from")?;
    let do_jazyka = kod(volby.do_jazyka.as_deref(), "--to")?;
    let luce = if volby.greedy { Some(1) } else { volby.luce };
    if luce == Some(0) {
        return Err(ChybaPrikazu::new(
            "usage",
            "--beams potrebuje celé číslo aspoň 1",
        ));
    }
    if !modely.is_dir() {
        return Err(ChybaPrikazu::new(
            "models",
            format!("priečinok modelov neexistuje: {}", modely.display()),
        ));
    }
    let riadky = precitaj_riadky(vstup)?;
    let balicky = Balicky::new(&modely);
    let trasa = balicky.trasa(&z, &do_jazyka).ok_or_else(|| {
        let nainstalovane: Vec<String> = balicky
            .nainstalovane()
            .iter()
            .map(ToString::to_string)
            .collect();
        ChybaPrikazu::new(
            "route",
            format!(
                "žiadny model ani reťaz modelov neprekladá {z} → {do_jazyka} (nainštalované: {})",
                nainstalovane.join(", ")
            ),
        )
    })?;
    let zlyhalo = |e: Chyba| ChybaPrikazu::new("failed", e.to_string());
    let prekladac = PrekladTrasou::nacitaj(&balicky, trasa).map_err(zlyhalo)?;
    let vlakna = volby.vlakna.unwrap_or_else(|| {
        std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
    });
    let preklady = preloz_riadky(&prekladac, &riadky, luce, vlakna, priebeh).map_err(zlyhalo)?;
    Ok(VystupPrekladu {
        format: FORMAT,
        from: z,
        to: do_jazyka,
        route: prekladac.trasa().iter().map(ToString::to_string).collect(),
        lines: preklady,
    })
}

/// Kód jazyka: dve malé písmená.
fn kod(kod: Option<&str>, volba: &str) -> Result<String, ChybaPrikazu> {
    match kod {
        Some(k) if je_kod(k) => Ok(k.to_string()),
        _ => Err(ChybaPrikazu::new(
            "usage",
            format!("{volba} <jazyk> je potrebné (dve písmená, napr. ru, cs, sk, en)"),
        )),
    }
}

/// `{"lines": ["…", …]}` alebo len `["…", …]`; každá položka text.
pub fn precitaj_riadky(mut vstup: impl Read) -> Result<Vec<String>, ChybaPrikazu> {
    let mut bajty = Vec::new();
    vstup
        .read_to_end(&mut bajty)
        .map_err(|e| ChybaPrikazu::new("failed", e.to_string()))?;
    let json: Value = serde_json::from_slice(&bajty)
        .map_err(|e| ChybaPrikazu::new("input", format!("vstup nie je JSON: {e}")))?;
    let zoznam = match &json {
        Value::Array(pole) => pole,
        Value::Object(o) => match o.get("lines") {
            Some(Value::Array(pole)) => pole,
            _ => return Err(zly_vstup()),
        },
        _ => return Err(zly_vstup()),
    };
    zoznam
        .iter()
        .enumerate()
        .map(|(i, polozka)| {
            polozka.as_str().map(str::to_string).ok_or_else(|| {
                ChybaPrikazu::new("input", format!("položka {} riadkov nie je text", i + 1))
            })
        })
        .collect()
}

fn zly_vstup() -> ChybaPrikazu {
    ChybaPrikazu::new(
        "input",
        "vstup je {\"lines\": [\"…\", …]} alebo zoznam textov",
    )
}

/// Preloží riadky po trase v `vlakna` vláknach; prázdny riadok ostane. Lúč: jednotka práce je
/// riadok; greedy: skupina riadkov, ktorých vety sa prekladajú v dávke. Výsledok je v poradí
/// riadkov a nezávisí od počtu vlákien ani od zoskupenia.
pub fn preloz_riadky(
    prekladac: &PrekladTrasou,
    riadky: &[String],
    luce: Option<usize>,
    vlakna: usize,
    priebeh: &(dyn Fn(usize, usize) + Sync),
) -> Result<Vec<String>, Chyba> {
    let spolu = riadky.len();
    let vlakna = vlakna.clamp(1, spolu.max(1));
    let kus = if luce == Some(1) {
        spolu.div_ceil(vlakna).clamp(1, DAVKA)
    } else {
        1
    };
    let dalsi = AtomicUsize::new(0);
    let zastav = AtomicBool::new(false);
    let hotovo = Mutex::new(0usize);
    let vysledky: Vec<Mutex<Option<Result<String, Chyba>>>> =
        (0..spolu).map(|_| Mutex::new(None)).collect();
    let pracuj = || loop {
        let od = dalsi.fetch_add(kus, Ordering::Relaxed);
        if od >= spolu || zastav.load(Ordering::Relaxed) {
            break;
        }
        let po = (od + kus).min(spolu);
        let neprazdne: Vec<usize> = (od..po).filter(|&i| !riadky[i].trim().is_empty()).collect();
        let texty: Vec<&str> = neprazdne.iter().map(|&i| riadky[i].as_str()).collect();
        match prekladac.preloz_texty(&texty, luce) {
            Ok(preklady) => {
                for i in od..po {
                    *vysledky[i].lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(Ok(riadky[i].clone()));
                }
                for (i, p) in neprazdne.into_iter().zip(preklady) {
                    *vysledky[i].lock().unwrap_or_else(|e| e.into_inner()) = Some(Ok(p));
                }
            }
            Err(e) => {
                zastav.store(true, Ordering::Relaxed);
                *vysledky[od].lock().unwrap_or_else(|e| e.into_inner()) = Some(Err(e));
            }
        }
        let mut h = hotovo.lock().unwrap_or_else(|e| e.into_inner());
        for _ in od..po {
            *h += 1;
            priebeh(*h, spolu);
        }
    };
    if vlakna == 1 {
        pracuj();
    } else {
        std::thread::scope(|s| {
            for _ in 0..vlakna {
                s.spawn(pracuj);
            }
        });
    }
    let mut preklady = Vec::with_capacity(spolu);
    for v in vysledky {
        match v.into_inner().unwrap_or_else(|e| e.into_inner()) {
            Some(Ok(t)) => preklady.push(t),
            Some(Err(e)) => return Err(e),
            None => {}
        }
    }
    if preklady.len() != spolu {
        return Err(Chyba::Ine("preklad sa nedokončil".into()));
    }
    Ok(preklady)
}
