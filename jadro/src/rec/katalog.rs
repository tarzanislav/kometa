//! Modely na prepis reči: ktoré treba pre jazyk a režim a ako sa volajú ich súbory.
//!
//! Výber je podľa merania na verejnej sade FLEURS (workflow `rec-meranie.yml`): čeština Canary 1B v2,
//! slovenčina KInIT Whisper large-v3-sk, časy slov a kontrola Parakeet. Hľadanie lúčom ani presnejšie
//! váhy (f16) chybovosť neznížili, preto stačí int8.
//!
//! **Odkiaľ sa sťahujú, je len tu** ([`MODELY`]). Model bez adresy ešte nie je zverejnený: po zverejnení
//! stačí doplniť `url`, `bajty`, `sha256` a `revizia`. Adresa musí mať pevnú revíziu alebo značku
//! (`https://github.com/<vlastník>/<repozitár>/releases/download/<značka>/<súbor>`), nikdy „najnovšie
//! vydanie“; súčet sa nikdy neberie z internetu. Skúšky katalóg nahradia súborom JSON
//! (`KOMETA_REC_KATALOG`, len so zapnutou vlastnosťou `skusky`), na internet nikdy nejdú.

use super::Rezim;

/// Súbor modelu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Model {
    pub id: &'static str,
    pub subor: &'static str,
    pub nazov: &'static str,
    /// približná veľkosť v MB (váhy int8)
    pub mb: u32,
    pub licencia: &'static str,
    /// všetky vrstvy: autor pôvodného modelu aj toho, kto ho doučil
    pub autori: &'static str,
    /// čo sa so súborom stalo oproti pôvodnému modelu
    pub uprava: &'static str,
    /// približný čas výpočtu na minútu reči oproti ostatným (na odhad priebehu)
    pub vaha: f64,
    /// adresa s pripnutou revíziou; prázdna = model ešte nie je zverejnený
    pub url: &'static str,
    /// presná veľkosť
    pub bajty: u64,
    pub sha256: &'static str,
    /// pôvodný model a jeho revízia
    pub revizia: &'static str,
    /// stránka pôvodného modelu
    pub stranka: &'static str,
}

/// Hľadanie reči – model je súčasťou Komety.
pub const VAD: &[u8] = include_bytes!("../../../rec/testdata/ggml-silero-v6.2.0.bin");

pub const CANARY: Model = Model {
    id: "canary",
    subor: "canary-1b-v2-Q8_0.gguf",
    nazov: "Canary 1B v2",
    mb: 1144,
    licencia: "CC BY 4.0",
    autori: "NVIDIA",
    uprava: "prevod do GGUF Q8_0: handy-computer",
    vaha: 12.0,
    url: "https://huggingface.co/handy-computer/canary-1b-v2-gguf/resolve/692af661b140183b60e44f55ad03c59e1e77d078/canary-1b-v2-Q8_0.gguf",
    bajty: 1144290016,
    sha256: "224f83d1bc487b3303b495a7d6874912fdece93de19d1a04b550829c30a5d289",
    revizia: "nvidia/canary-1b-v2@d455706",
    stranka: "https://huggingface.co/nvidia/canary-1b-v2",
};
pub const PARAKEET_ULTRA: Model = Model {
    id: "parakeet-ultra",
    subor: "parakeet-ultra-Q8_0.gguf",
    nazov: "Parakeet Ultra",
    mb: 740,
    licencia: "CC BY 4.0",
    autori: "NVIDIA (Parakeet), Moondream",
    uprava: "prevod do GGUF Q8_0: handy-computer",
    vaha: 7.0,
    url: "https://huggingface.co/handy-computer/parakeet-ultra-gguf/resolve/a1539be1b849ea7463b88343e5277b373d0c4ea9/parakeet-ultra-Q8_0.gguf",
    bajty: 740363168,
    sha256: "007a59761e9258779f189df396b50d12b83bb5b79e66df4b955c230d2f2a0a59",
    revizia: "moondream/parakeet-ultra@73175eb",
    stranka: "https://huggingface.co/moondream/parakeet-ultra",
};
/// Ďalší hlas pre češtinu.
pub const WHISPER_LARGE: Model = Model {
    id: "whisper-large-v3",
    subor: "whisper-large-v3-Q8_0.gguf",
    nazov: "Whisper large-v3",
    mb: 1669,
    licencia: "Apache 2.0",
    autori: "OpenAI",
    uprava: "prevod do GGUF Q8_0: handy-computer",
    vaha: 110.0,
    url: "https://huggingface.co/handy-computer/whisper-large-v3-gguf/resolve/274ad1d1cf680b7ee53cc70f78461394cd3a344b/whisper-large-v3-Q8_0.gguf",
    bajty: 1668741440,
    sha256: "2fa1a5f179f8a511a53e2108db270aa4af3ce08cd976af4180e2854666bb4ba3",
    revizia: "openai/whisper-large-v3@06f233f",
    stranka: "https://huggingface.co/openai/whisper-large-v3",
};
pub const KINIT_PARAKEET: Model = Model {
    id: "parakeet-sk",
    subor: "parakeet-tdt-0.6b-v3-sk-Q8_0.gguf",
    nazov: "Parakeet TDT 0.6B v3 SK",
    mb: 740,
    licencia: "CC BY 4.0",
    autori:
        "NVIDIA (Parakeet), Kempelen Institute of Intelligent Technologies – KInIT (slovenčina)",
    uprava: "prevod do GGUF Q8_0",
    vaha: 8.0,
    url: "",
    bajty: 0,
    sha256: "",
    revizia: "kinit/parakeet-tdt-0.6b-v3-sk@cd1ee3b",
    stranka: "https://huggingface.co/kinit/parakeet-tdt-0.6b-v3-sk",
};
pub const KINIT_LARGE: Model = Model {
    id: "whisper-sk",
    subor: "whisper-large-v3-sk-Q8_0.gguf",
    nazov: "Whisper large-v3 SK",
    mb: 1669,
    licencia: "Apache 2.0",
    autori: "OpenAI (Whisper), Kempelen Institute of Intelligent Technologies – KInIT (slovenčina)",
    uprava: "prevod do GGUF Q8_0",
    vaha: 130.0,
    url: "",
    bajty: 0,
    sha256: "",
    revizia: "kinit/whisper-large-v3-sk@04de6ad",
    stranka: "https://huggingface.co/kinit/whisper-large-v3-sk",
};
/// Náhrada za [`KINIT_LARGE`] na počítači s málo pamäte.
pub const KINIT_TURBO: Model = Model {
    id: "whisper-turbo-sk",
    subor: "whisper-large-v3-turbo-sk-Q8_0.gguf",
    nazov: "Whisper large-v3-turbo SK",
    mb: 886,
    licencia: "MIT",
    autori: "OpenAI (Whisper), Kempelen Institute of Intelligent Technologies – KInIT (slovenčina)",
    uprava: "prevod do GGUF Q8_0",
    vaha: 110.0,
    url: "",
    bajty: 0,
    sha256: "",
    revizia: "kinit/whisper-large-v3-turbo-sk@edac471",
    stranka: "https://huggingface.co/kinit/whisper-large-v3-turbo-sk",
};

/// Všetky modely prepisu v poradí, v akom ich ukazuje okno.
pub const MODELY: [Model; 6] = [
    CANARY,
    PARAKEET_ULTRA,
    WHISPER_LARGE,
    KINIT_LARGE,
    KINIT_PARAKEET,
    KINIT_TURBO,
];

/// Odkiaľ sa model sťahuje a čím sa overí.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
pub struct Zdroj {
    pub url: String,
    pub bajty: u64,
    pub sha256: String,
}

/// Zdroj modelu, alebo `None`, keď ešte nie je zverejnený.
pub fn zdroj(m: &Model) -> Option<Zdroj> {
    let z = match crate::skusky::premenna!("KOMETA_REC_KATALOG") {
        Some(p) => {
            let k: std::collections::HashMap<String, Zdroj> =
                serde_json::from_slice(&std::fs::read(p).ok()?).ok()?;
            k.get(m.id).cloned().unwrap_or_default()
        }
        None => Zdroj {
            url: m.url.into(),
            bajty: m.bajty,
            sha256: m.sha256.into(),
        },
    };
    (!z.url.is_empty()).then_some(z)
}

/// Modely, ktoré sa používajú pre jazyk (bez ohľadu na režim).
pub fn jazyk_modelu(id: &str) -> &'static str {
    if id.ends_with("-sk") {
        "sk"
    } else {
        "cs"
    }
}

/// Modely prepisu v poradí, v akom bežia.
#[derive(Clone, Debug, PartialEq)]
pub struct Zostava {
    /// dáva časy slov; v rýchlom režime aj text
    pub casovy: Model,
    /// dáva text (presný režim)
    pub hlavny: Option<Model>,
    /// Ďalší hlas: slovo hlavného modelu sa vymení, keď sa na inom zhodne tretí aj časový model.
    /// V češtine to znížilo chybovosť z 8,8 na 7,4 %, v slovenčine sa prínos nepotvrdil.
    pub treti: Option<Model>,
}

impl Zostava {
    pub fn modely(&self) -> impl Iterator<Item = &Model> {
        [
            Some(&self.casovy),
            self.hlavny.as_ref(),
            self.treti.as_ref(),
        ]
        .into_iter()
        .flatten()
    }
}

/// Zostava pre jazyk (`cs`, `sk`) a režim. `malo_pamate` = menšie modely, `bez_tretieho` = bez
/// ďalšieho hlasu.
pub fn zostava(
    jazyk: &str,
    rezim: Rezim,
    malo_pamate: bool,
    bez_tretieho: bool,
) -> Option<Zostava> {
    let (casovy, hlavny, treti) = match jazyk {
        "cs" => (PARAKEET_ULTRA, CANARY, Some(WHISPER_LARGE)),
        "sk" if malo_pamate => (KINIT_PARAKEET, KINIT_TURBO, None),
        "sk" => (KINIT_PARAKEET, KINIT_LARGE, None),
        _ => return None,
    };
    Some(match rezim {
        Rezim::Presny => Zostava {
            casovy,
            hlavny: Some(hlavny),
            treti: treti.filter(|_| !malo_pamate && !bez_tretieho),
        },
        Rezim::Rychly => Zostava {
            casovy,
            hlavny: None,
            treti: None,
        },
    })
}

#[cfg(test)]
mod testy {
    use super::*;

    /// Dodaná Kometa (bez vlastnosti `skusky`) iný katalóg nezoberie.
    #[cfg(not(feature = "skusky"))]
    #[test]
    fn katalog_sa_zvonka_nezmeni() {
        let p = std::env::temp_dir().join(format!("kometa_katalog_{}.json", std::process::id()));
        let podvrh = r#"{"canary":{"url":"http://127.0.0.1:1/x","bajty":1,"sha256":"00"}}"#;
        std::fs::write(&p, podvrh).unwrap();
        std::env::set_var("KOMETA_REC_KATALOG", &p);
        let z = zdroj(&CANARY).unwrap();
        let _ = std::fs::remove_file(&p);
        assert_eq!(
            (z.url.as_str(), z.sha256.as_str()),
            (CANARY.url, CANARY.sha256)
        );
    }

    #[test]
    fn katalog_je_uplny() {
        for m in MODELY {
            assert!(!m.autori.is_empty() && !m.licencia.is_empty() && !m.revizia.is_empty());
            assert!(m.stranka.starts_with("https://"));
            if m.url.is_empty() {
                // nezverejnený: nič z toho sa netvári ako overené
                assert!(m.bajty == 0 && m.sha256.is_empty(), "{}", m.id);
            } else {
                assert!(
                    m.url.starts_with("https://") && m.url.ends_with(m.subor),
                    "{}",
                    m.id
                );
                // revízia je pripnutá (40 znakov), nie „main“
                assert!(m.url.split('/').any(|x| x.len() == 40), "{}", m.id);
                assert_eq!(m.sha256.len(), 64);
                assert_eq!((m.bajty + 500_000) / 1_000_000, u64::from(m.mb), "{}", m.id);
            }
        }
    }

    #[test]
    fn zostavy() {
        let z = |j, r, m, b| -> Vec<&str> {
            zostava(j, r, m, b)
                .unwrap()
                .modely()
                .map(|m| m.id)
                .collect()
        };
        use Rezim::*;
        assert_eq!(
            z("cs", Presny, false, false),
            ["parakeet-ultra", "canary", "whisper-large-v3"]
        );
        assert_eq!(z("cs", Presny, true, false), ["parakeet-ultra", "canary"]);
        assert_eq!(z("cs", Rychly, false, false), ["parakeet-ultra"]);
        assert_eq!(z("sk", Presny, false, false), ["parakeet-sk", "whisper-sk"]);
        assert_eq!(
            z("sk", Presny, true, false),
            ["parakeet-sk", "whisper-turbo-sk"]
        );
        assert!(zostava("en", Presny, false, false).is_none());
        for (j, r) in [("cs", Presny), ("sk", Presny), ("sk", Rychly)] {
            assert!(zostava(j, r, false, false)
                .unwrap()
                .modely()
                .all(|m| jazyk_modelu(m.id) == j));
        }
    }
}
