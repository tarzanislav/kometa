//! Modely na prepis reči: ktoré treba pre jazyk a režim a ako sa volajú ich súbory.
//!
//! Výber je podľa merania na verejnej sade FLEURS (workflow `rec-meranie.yml`): čeština Canary 1B v2,
//! slovenčina KInIT Whisper large-v3-sk, časy slov a kontrola Parakeet. Hľadanie lúčom ani presnejšie
//! váhy (f16) chybovosť neznížili, preto stačí int8. Kometa ich zatiaľ nesťahuje,
//! súbory sa dávajú do priečinka modelov ručne.

use super::Rezim;

/// Súbor modelu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Model {
    pub subor: &'static str,
    pub nazov: &'static str,
    /// približná veľkosť v MB (váhy int8)
    pub mb: u32,
    pub licencia: &'static str,
    pub autori: &'static str,
    /// približný čas výpočtu na minútu reči oproti ostatným (na odhad priebehu)
    pub vaha: f64,
}

/// Hľadanie reči – model je súčasťou Komety.
pub const VAD: &[u8] = include_bytes!("../../../rec/testdata/ggml-silero-v6.2.0.bin");

pub const CANARY: Model = Model {
    subor: "canary-1b-v2-Q8_0.gguf",
    nazov: "Canary 1B v2",
    mb: 1144,
    licencia: "CC BY 4.0",
    autori: "NVIDIA",
    vaha: 12.0,
};
pub const PARAKEET_ULTRA: Model = Model {
    subor: "parakeet-ultra-Q8_0.gguf",
    nazov: "Parakeet Ultra",
    mb: 740,
    licencia: "CC BY 4.0",
    autori: "NVIDIA, Moondream",
    vaha: 7.0,
};
pub const KINIT_PARAKEET: Model = Model {
    subor: "parakeet-tdt-0.6b-v3-sk-Q8_0.gguf",
    nazov: "Parakeet TDT 0.6B v3 SK",
    mb: 740,
    licencia: "CC BY 4.0",
    autori: "NVIDIA, KInIT",
    vaha: 8.0,
};
pub const KINIT_LARGE: Model = Model {
    subor: "whisper-large-v3-sk-Q8_0.gguf",
    nazov: "Whisper large-v3 SK",
    mb: 1669,
    licencia: "Apache 2.0",
    autori: "OpenAI, KInIT",
    vaha: 130.0,
};
/// Náhrada za [`KINIT_LARGE`] na počítači s málo pamäte.
pub const KINIT_TURBO: Model = Model {
    subor: "whisper-large-v3-turbo-sk-Q8_0.gguf",
    nazov: "Whisper large-v3-turbo SK",
    mb: 886,
    licencia: "MIT",
    autori: "OpenAI, KInIT",
    vaha: 110.0,
};

/// Ďalší hlas pre češtinu.
pub const WHISPER_LARGE: Model = Model {
    subor: "whisper-large-v3-Q8_0.gguf",
    nazov: "Whisper large-v3",
    mb: 1669,
    licencia: "Apache 2.0",
    autori: "OpenAI",
    vaha: 110.0,
};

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

/// Zostava pre jazyk (`cs`, `sk`) a režim.
pub fn zostava(jazyk: &str, rezim: Rezim) -> Option<Zostava> {
    let (casovy, hlavny, treti) = match jazyk {
        "cs" => (PARAKEET_ULTRA, CANARY, Some(WHISPER_LARGE)),
        "sk" => (KINIT_PARAKEET, KINIT_LARGE, None),
        _ => return None,
    };
    Some(match rezim {
        Rezim::Presny => Zostava {
            casovy,
            hlavny: Some(hlavny),
            treti,
        },
        Rezim::Rychly => Zostava {
            casovy,
            hlavny: None,
            treti: None,
        },
    })
}
