//! Katalóg prekladových modelov: súbory `.iris` z vydania IRIS **v0.6.2**, ktoré si Kometa stiahne.
//!
//! Mená, veľkosti, súčty SHA-256, autori a licencie sú prevzaté z `packs.json` a `NOTICE.txt` toho
//! vydania (<https://github.com/tarzanislav/IRIS/releases/tag/v0.6.2>). Modely nie sú súčasťou
//! Komety (repozitár ani inštalátory ich neobsahujú) – sťahujú sa až na požiadanie.
//!
//! Smer prekladu titulkov je z ruštiny: čeština = RU→CS, slovenčina = RU→CS + CS→SK (cez češtinu),
//! angličtina = RU→EN.
//!
//! Skúšky nikdy nejdú na internet: `KOMETA_PREKLAD_KATALOG` (súbor JSON s náhradným katalógom)
//! a `KOMETA_PREKLAD_ZAKLAD` (adresa napodobeného servera) katalóg nahradia.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Vydanie IRIS, na ktoré je katalóg pripnutý.
pub const VYDANIE: &str = "v0.6.2";
/// Priečinok súborov vydania (adresa modelu = `ZAKLAD/<súbor>`).
pub const ZAKLAD: &str = "https://github.com/tarzanislav/IRIS/releases/download/v0.6.2";
/// Spoločná poznámka k úpravám modelov (podľa `NOTICE.txt`).
pub const UPRAVY: &str = "upravené: prevod do formátu IRIS, kvantovanie int8";

/// Jeden model katalógu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Model {
    /// smer, napr. „ru-cs“
    pub par: String,
    /// meno súboru vo vydaní IRIS
    pub subor: String,
    /// veľkosť v bajtoch
    pub velkost: u64,
    /// SHA-256 celého súboru (malé písmená)
    pub sha256: String,
    /// pôvodný model, napr. „OPUS-MT Helsinki-NLP/opus-mt-tc-big-zle-zlw“
    #[serde(default)]
    pub model: String,
    /// revízia pôvodného modelu
    #[serde(default)]
    pub revizia: String,
    /// autori (plné znenie z `NOTICE.txt`)
    #[serde(default)]
    pub autori: String,
    /// krátke meno autora pre vetu v okne („Helsinki-NLP“, „Allegro“)
    #[serde(default)]
    pub od: String,
    /// licencia, napr. „CC BY 4.0“
    #[serde(default)]
    pub licencia: String,
    #[serde(default)]
    pub licencia_url: String,
}

impl Model {
    /// „RU → CS“
    pub fn nazov(&self) -> String {
        self.par.to_uppercase().replace('-', " → ")
    }

    /// Veta s licenciou pri prvom stiahnutí: „Model RU → CS od Helsinki-NLP (OPUS-MT), licencia CC BY 4.0.“
    pub fn veta_licencie(&self) -> String {
        let rodina = self
            .model
            .split_whitespace()
            .next()
            .filter(|r| !r.contains('/'))
            .map(|r| format!(" ({r})"))
            .unwrap_or_default();
        let od = if self.od.is_empty() {
            String::new()
        } else {
            format!(" od {}{rodina}", self.od)
        };
        let licencia = if self.licencia.is_empty() {
            String::new()
        } else {
            format!(", licencia {}", self.licencia)
        };
        format!("Model {}{od}{licencia}.", self.nazov())
    }
}

/// Jazyky titulkov, pre ktoré Kometa prekladá: (kód, názov, potrebné modely v poradí trasy).
pub const JAZYKY: [(&str, &str, &[&str]); 3] = [
    ("cs", "Čeština", &["ru-cs"]),
    ("sk", "Slovenčina", &["ru-cs", "cs-sk"]),
    ("en", "Angličtina", &["ru-en"]),
];

/// Modely potrebné pre jazyk titulkov (prázdne pre jazyk, ktorý Kometa neprekladá).
pub fn pary_pre_jazyk(kod: &str) -> &'static [&'static str] {
    JAZYKY
        .iter()
        .find(|(k, _, _)| *k == kod)
        .map(|(_, _, p)| *p)
        .unwrap_or(&[])
}

/// Modely pre viac jazykov naraz, bez opakovania (napr. CZ + SK → ru-cs, cs-sk).
pub fn pary_pre_jazyky(kody: &[String]) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = vec![];
    for k in kody {
        for p in pary_pre_jazyk(k) {
            if !out.contains(p) {
                out.push(p);
            }
        }
    }
    out
}

const HELSINKI: &str =
    "Jörg Tiedemann and the Language Technology Research Group at the University of Helsinki (Helsinki-NLP)";
const ALLEGRO: &str = "Machine Learning Research at Allegro.com (Artur Kot, Mikołaj Koszowski, Wojciech Chojnowski, Mieszko Rutkowski) and Laniqo.com (Artur Nowakowski, Kamil Guttmann, Mikołaj Pokrywka)";
const CC_BY: &str = "https://creativecommons.org/licenses/by/4.0/";

/// Katalóg: kde sú súbory a ktoré modely.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Katalog {
    pub zaklad: String,
    pub modely: Vec<Model>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum NahradnyKatalog {
    Zoznam(Vec<Model>),
    Objekt {
        #[serde(default)]
        zaklad: Option<String>,
        modely: Vec<Model>,
    },
}

impl Katalog {
    /// Katalóg vydania IRIS v0.6.2.
    pub fn vstavany() -> Self {
        let m = |par: &str,
                 subor: &str,
                 velkost: u64,
                 sha256: &str,
                 model: &str,
                 revizia: &str,
                 autori: &str,
                 od: &str| Model {
            par: par.into(),
            subor: subor.into(),
            velkost,
            sha256: sha256.into(),
            model: model.into(),
            revizia: revizia.into(),
            autori: autori.into(),
            od: od.into(),
            licencia: "CC BY 4.0".into(),
            licencia_url: CC_BY.into(),
        };
        Katalog {
            zaklad: ZAKLAD.into(),
            modely: vec![
                m(
                    "ru-cs",
                    "opus-mt-tc-big-zle-zlw-ru-cs-int8.iris",
                    245_468_687,
                    "ae82f7b86dd770d544471e7504dd78783477496d7ab768f9a2d5bce454f8d1be",
                    "OPUS-MT Helsinki-NLP/opus-mt-tc-big-zle-zlw",
                    "e14020b99526d830084be270a1051dca51090eeb",
                    HELSINKI,
                    "Helsinki-NLP",
                ),
                m(
                    "cs-sk",
                    "multislav-bidi-ces-slk-cs-sk-int8.iris",
                    213_122_452,
                    "229240e7884cdea6ebe66ab730cd3d49b480644cb1f41ed91b2dd04fd9105ad2",
                    "MultiSlav allegro/BiDi-ces-slk",
                    "5589b9319b612f1875fd82a18d4474e1def186e4",
                    ALLEGRO,
                    "Allegro",
                ),
                m(
                    "ru-en",
                    "opus-mt-tc-big-zle-en-ru-en-int8.iris",
                    244_803_590,
                    "5036183290ad672a86c7d81d5ce913b5aec04e00a0a9104f0ec8b22b3221790f",
                    "OPUS-MT Helsinki-NLP/opus-mt-tc-big-zle-en",
                    "09a40f722d6d8b76aaad6fe51a06c914622a13d1",
                    HELSINKI,
                    "Helsinki-NLP",
                ),
            ],
        }
    }

    /// Náhradný katalóg z textu JSON: zoznam modelov alebo `{"zaklad": …, "modely": […]}`.
    pub fn z_json(text: &str, zaklad: &str) -> Result<Self, String> {
        let k: NahradnyKatalog =
            serde_json::from_str(text).map_err(|e| format!("katalóg modelov: {e}"))?;
        let (z, mut modely) = match k {
            NahradnyKatalog::Zoznam(m) => (None, m),
            NahradnyKatalog::Objekt { zaklad, modely } => (zaklad, modely),
        };
        for m in &mut modely {
            m.sha256 = m.sha256.to_ascii_lowercase();
            if m.subor.contains(['/', '\\']) || m.subor.starts_with('.') || m.subor.is_empty() {
                return Err(format!("katalóg modelov: zlé meno súboru „{}“", m.subor));
            }
        }
        Ok(Katalog {
            zaklad: z.unwrap_or_else(|| zaklad.to_string()),
            modely,
        })
    }

    /// Platný katalóg: vstavaný, alebo náhradný z `KOMETA_PREKLAD_KATALOG` / `KOMETA_PREKLAD_ZAKLAD`
    /// (len pre skúšky; zlý náhradný katalóg = prázdny, nikdy nie skutočné vydanie).
    pub fn aktualny() -> Self {
        let zaklad = std::env::var("KOMETA_PREKLAD_ZAKLAD")
            .ok()
            .filter(|z| !z.trim().is_empty());
        match std::env::var_os("KOMETA_PREKLAD_KATALOG") {
            Some(cesta) => {
                let text = std::fs::read_to_string(&cesta).unwrap_or_default();
                Katalog::z_json(&text, zaklad.as_deref().unwrap_or("")).unwrap_or(Katalog {
                    zaklad: String::new(),
                    modely: vec![],
                })
            }
            None => {
                let mut k = Katalog::vstavany();
                if let Some(z) = zaklad {
                    k.zaklad = z;
                }
                k
            }
        }
    }

    pub fn model(&self, par: &str) -> Option<&Model> {
        self.modely.iter().find(|m| m.par == par)
    }

    /// Adresa súboru modelu.
    pub fn adresa(&self, m: &Model) -> String {
        format!("{}/{}", self.zaklad.trim_end_matches('/'), m.subor)
    }
}

/// Priečinok modelov aplikácie IRIS (`IRIS_HOME`, inak `%LOCALAPPDATA%\IRIS`, `~/.local/share/IRIS`,
/// `~/Library/Application Support/IRIS`; podpriečinok `models`). Kometa z neho len číta.
pub fn priecinok_iris() -> Option<PathBuf> {
    let premenna = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty());
    let domov = || {
        premenna("HOME")
            .or_else(|| premenna("USERPROFILE"))
            .map(PathBuf::from)
    };
    let home = match premenna("IRIS_HOME") {
        Some(h) => PathBuf::from(h),
        None => {
            let data = if cfg!(windows) {
                premenna("LOCALAPPDATA").map(PathBuf::from)
            } else if cfg!(target_os = "macos") {
                domov().map(|d| d.join("Library").join("Application Support"))
            } else {
                premenna("XDG_DATA_HOME")
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute())
                    .or_else(|| domov().map(|d| d.join(".local").join("share")))
            };
            data?.join("IRIS")
        }
    };
    Some(home.join("models"))
}

/// Mená, pod ktorými môže byť model v priečinku IRIS: krátke („ru-cs.iris“, tak ho ukladá aplikácia
/// IRIS) aj meno z vydania.
pub fn mena_v_iris(m: &Model, priecinok: &Path) -> Vec<PathBuf> {
    let mut out = vec![priecinok.join(format!("{}.iris", m.par))];
    let plne = priecinok.join(&m.subor);
    if !out.contains(&plne) {
        out.push(plne);
    }
    out
}

#[cfg(test)]
mod testy {
    use super::*;

    #[test]
    fn vstavany_katalog_podla_vydania() {
        let k = Katalog::vstavany();
        assert_eq!(k.modely.len(), 3);
        assert!(k.zaklad.ends_with("/releases/download/v0.6.2"));
        let ru_cs = k.model("ru-cs").unwrap();
        assert_eq!(ru_cs.subor, "opus-mt-tc-big-zle-zlw-ru-cs-int8.iris");
        assert_eq!(ru_cs.velkost, 245_468_687);
        assert_eq!(
            k.adresa(ru_cs),
            "https://github.com/tarzanislav/IRIS/releases/download/v0.6.2/opus-mt-tc-big-zle-zlw-ru-cs-int8.iris"
        );
        let cs_sk = k.model("cs-sk").unwrap();
        assert_eq!(cs_sk.velkost, 213_122_452);
        assert_eq!(cs_sk.od, "Allegro");
        assert_eq!(k.model("ru-en").unwrap().velkost, 244_803_590);
        for m in &k.modely {
            assert_eq!(m.sha256.len(), 64);
            assert!(m
                .sha256
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
            assert_eq!(m.licencia, "CC BY 4.0");
            assert!(m.subor.contains(&m.par), "{}", m.subor);
            assert!(!m.autori.is_empty() && !m.revizia.is_empty());
        }
        assert_eq!(
            cs_sk.veta_licencie(),
            "Model CS → SK od Allegro (MultiSlav), licencia CC BY 4.0."
        );
        assert_eq!(
            ru_cs.veta_licencie(),
            "Model RU → CS od Helsinki-NLP (OPUS-MT), licencia CC BY 4.0."
        );
    }

    #[test]
    fn jazyky_a_modely() {
        assert_eq!(pary_pre_jazyk("cs"), ["ru-cs"]);
        assert_eq!(pary_pre_jazyk("sk"), ["ru-cs", "cs-sk"]);
        assert_eq!(pary_pre_jazyk("en"), ["ru-en"]);
        assert!(pary_pre_jazyk("pl").is_empty());
        let j = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(pary_pre_jazyky(&j(&["sk", "cs"])), ["ru-cs", "cs-sk"]);
        assert_eq!(pary_pre_jazyky(&j(&["en", "pl"])), ["ru-en"]);
        assert!(pary_pre_jazyky(&j(&["hu"])).is_empty());
        // každý potrebný model je v katalógu
        let k = Katalog::vstavany();
        for (_, _, pary) in JAZYKY {
            assert!(pary.iter().all(|p| k.model(p).is_some()));
        }
    }

    #[test]
    fn nahradny_katalog() {
        let t = r#"[{"par":"ru-cs","subor":"mala-ru-cs.iris","velkost":10,"sha256":"AB"}]"#;
        let k = Katalog::z_json(t, "http://127.0.0.1:9/m/").unwrap();
        assert_eq!(k.modely[0].sha256, "ab");
        assert_eq!(
            k.adresa(&k.modely[0]),
            "http://127.0.0.1:9/m/mala-ru-cs.iris"
        );
        let t = r#"{"zaklad":"http://x.example","modely":[]}"#;
        assert_eq!(Katalog::z_json(t, "").unwrap().zaklad, "http://x.example");
        let zly = r#"[{"par":"ru-cs","subor":"../von.iris","velkost":1,"sha256":"a"}]"#;
        assert!(Katalog::z_json(zly, "").is_err());
        assert!(Katalog::z_json("nie", "").is_err());
    }

    #[test]
    fn mena_v_priecinku_iris() {
        let k = Katalog::vstavany();
        let m = k.model("cs-sk").unwrap();
        let p = Path::new("/iris/models");
        assert_eq!(
            mena_v_iris(m, p),
            [
                p.join("cs-sk.iris"),
                p.join("multislav-bidi-ces-slk-cs-sk-int8.iris")
            ]
        );
    }
}
