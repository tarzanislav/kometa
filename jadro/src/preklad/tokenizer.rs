//! Tokenizér modelov Marian: zdrojový text rozdelí zdrojový model SentencePiece, kúsky sa zmenia
//! na id spoločného slovníka (neznáme na id neznámeho) a pridá sa koniec vety. Špeciálne tokeny
//! napísané v texte ostanú celé, značka jazyka „>>xxx<<“ na začiatku je jeden token. Preklad
//! poskladá cieľový model SentencePiece, bez špeciálnych tokenov. Dáva rovnaké id a text ako
//! IRIS 0.6.2 (a MarianTokenizer z Hugging Face transformers bez normalizácie interpunkcie Moses).

use std::collections::{HashMap, HashSet};

use serde::de::{Deserializer, MapAccess, Visitor};
use serde_json::Value;

use crate::chyba::Chyba;

use super::konfig::KonfigMarian;
use super::normalizator::MEDZERA;
use super::spm::{ModelSpm, TokenizerSpm};
use super::subor::SuborModelu;
use super::Id;

pub struct TokenizerMarian {
    zdroj: TokenizerSpm,
    ciel: TokenizerSpm,
    slovnik: HashMap<String, Id>,
    /// id → kúsok (pri id s viacerými kúskami platí posledný v poradí slovníka)
    kusky: HashMap<Id, String>,
    velkost_slovnika: usize,
    /// špeciálne tokeny (neprázdne)
    specialne: Vec<String>,
    specialne_id: HashSet<Id>,
    id_neznameho: Id,
    id_konca: Id,
    cielova_znacka: Option<String>,
    id_znacky: Option<Id>,
}

impl TokenizerMarian {
    /// Tokenizér modelu `.iris`: bloby `source.spm`, `target.spm`, `vocab.json` a nastavenia modelu.
    pub fn zo_suboru(subor: &SuborModelu, konfig: &KonfigMarian) -> Result<Self, Chyba> {
        let tokenizer = Self::new(
            ModelSpm::z_bajtov(&subor.blob("source.spm")?)?,
            ModelSpm::z_bajtov(&subor.blob("target.spm")?)?,
            precitaj_slovnik(&subor.blob("vocab.json")?)?,
            &konfig.specialne_tokeny,
            konfig.id_neznameho,
            konfig.id_konca,
            konfig.cielova_znacka.as_deref(),
        )?;
        if tokenizer.velkost_slovnika > konfig.velkost_slovnika {
            return Err(Chyba::Format(format!(
                "model Marian: slovník má {} id, model {}",
                tokenizer.velkost_slovnika, konfig.velkost_slovnika
            )));
        }
        Ok(tokenizer)
    }

    /// `slovnik`: dvojice kúsok → id v poradí súboru `vocab.json` (opakovaný kúsok: platí posledné id).
    pub fn new(
        zdroj: ModelSpm,
        ciel: ModelSpm,
        slovnik: Vec<(String, Id)>,
        specialne_tokeny: &HashMap<String, Id>,
        id_neznameho: Id,
        id_konca: Id,
        cielova_znacka: Option<&str>,
    ) -> Result<Self, Chyba> {
        // poradie ako v slovníku .NET: kúsok ostáva na mieste prvého výskytu, s posledným id
        let mut poradie: Vec<(String, Id)> = Vec::with_capacity(slovnik.len());
        let mut index: HashMap<String, usize> = HashMap::with_capacity(slovnik.len());
        for (kusok, id) in slovnik {
            match index.get(&kusok) {
                Some(&i) => poradie[i].1 = id,
                None => {
                    index.insert(kusok.clone(), poradie.len());
                    poradie.push((kusok, id));
                }
            }
        }
        let id_znacky = match cielova_znacka {
            None => None,
            Some(znacka) => Some(
                specialne_tokeny
                    .get(znacka)
                    .or_else(|| index.get(znacka).map(|&i| &poradie[i].1))
                    .copied()
                    .ok_or_else(|| {
                        Chyba::Format(format!("značka cieľa {znacka} nie je v slovníku"))
                    })?,
            ),
        };
        let velkost_slovnika = poradie
            .iter()
            .map(|&(_, id)| id as usize + 1)
            .max()
            .unwrap_or(0);
        let mut kusky = HashMap::with_capacity(poradie.len());
        for (kusok, id) in &poradie {
            kusky.insert(*id, kusok.clone());
        }
        let slovnik = poradie.into_iter().collect();
        let mut specialne: Vec<String> = specialne_tokeny
            .keys()
            .filter(|s| !s.is_empty())
            .cloned()
            .collect();
        specialne.sort();
        let mut specialne_id: HashSet<Id> = specialne_tokeny.values().copied().collect();
        specialne_id.extend([id_neznameho, id_konca]);
        Ok(Self {
            zdroj: TokenizerSpm::new(zdroj)?,
            ciel: TokenizerSpm::new(ciel)?,
            slovnik,
            kusky,
            velkost_slovnika,
            specialne,
            specialne_id,
            id_neznameho,
            id_konca,
            cielova_znacka: cielova_znacka.map(str::to_string),
            id_znacky,
        })
    }

    /// Značka cieľového jazyka pred každým zdrojovým textom (`None` pri modeli s jedným cieľom).
    pub fn cielova_znacka(&self) -> Option<&str> {
        self.cielova_znacka.as_deref()
    }

    pub fn id_neznameho(&self) -> Id {
        self.id_neznameho
    }

    pub fn id_konca(&self) -> Id {
        self.id_konca
    }

    /// Najväčšie id slovníka + 1.
    pub fn velkost_slovnika(&self) -> usize {
        self.velkost_slovnika
    }

    /// Id zdrojového textu vrátane konca vety. Viacjazyčný model dostane najprv značku cieľového
    /// jazyka, ibaže text začína značkou, ktorú model pozná (ako „>>ces<< text“ v Hugging Face).
    /// Samotné „>>“ – v titulkoch zmena hovoriaceho – je obyčajný text (IRIS 0.6.2).
    pub fn koduj(&self, text: &str) -> Vec<Id> {
        let mut ids = Vec::new();
        let vlastna_znacka = self.dlzka_znacky(text.trim_start()) > 0;
        if let Some(znacka) = self.id_znacky {
            if !vlastna_znacka {
                ids.push(znacka);
            }
        }
        for (cast, specialna) in self.rozdel(text) {
            if specialna {
                ids.push(self.id(cast));
                continue;
            }
            let mut zvysok = cast;
            // model s jedným cieľom nasleduje Hugging Face aj pri značke, ktorú nepozná (id neznámeho);
            // so značkou cieľa je značkou len známa, zvyšok je text na preklad
            if (self.id_znacky.is_none() || vlastna_znacka) && zvysok.starts_with(">>") {
                if let Some(koniec) = zvysok.find("<<") {
                    ids.push(self.id(&zvysok[..koniec + 2]));
                    zvysok = &zvysok[koniec + 2..];
                }
            }
            ids.extend(self.zdroj.koduj(zvysok).iter().map(|k| self.id(&k.text)));
        }
        ids.push(self.id_konca);
        ids
    }

    /// Id prekladu (cieľového textu): rozdelí ho cieľový model a pridá koniec vety; špeciálne tokeny
    /// v texte ostanú celé.
    pub fn koduj_ciel(&self, text: &str) -> Vec<Id> {
        let mut ids = Vec::new();
        for (cast, specialna) in self.rozdel(text) {
            if specialna {
                ids.push(self.id(cast));
            } else {
                ids.extend(self.ciel.koduj(cast).iter().map(|k| self.id(&k.text)));
            }
        }
        ids.push(self.id_konca);
        ids
    }

    /// Text prekladu: špeciálne tokeny sa vynechajú, kúsky spojí cieľový model.
    pub fn dekoduj(&self, ids: &[Id]) -> String {
        let kusky: Vec<&str> = ids
            .iter()
            .filter(|id| !self.specialne_id.contains(id))
            .map(|&id| self.kusok(id))
            .collect();
        self.ciel
            .dekoduj_kusky(&kusky)
            .replace(MEDZERA, " ")
            .trim()
            .to_string()
    }

    /// Dĺžka značky „>>xxx<<“ slovníka na začiatku textu, 0 keď tam nie je.
    fn dlzka_znacky(&self, text: &str) -> usize {
        if !text.starts_with(">>") {
            return 0;
        }
        match text.find("<<") {
            Some(koniec) if koniec > 2 && self.slovnik.contains_key(&text[..koniec + 2]) => {
                koniec + 2
            }
            _ => 0,
        }
    }

    fn id(&self, kusok: &str) -> Id {
        self.slovnik
            .get(kusok)
            .copied()
            .unwrap_or(self.id_neznameho)
    }

    fn kusok(&self, id: Id) -> &str {
        self.kusky
            .get(&id)
            .or_else(|| self.kusky.get(&self.id_neznameho))
            .map_or("<unk>", String::as_str)
    }

    /// Text rozdelený pri špeciálnych tokenoch (najľavejší, najdlhší); prázdne časti vypadnú.
    fn rozdel<'a>(&'a self, text: &'a str) -> Vec<(&'a str, bool)> {
        let mut casti = Vec::new();
        let mut zaciatok = 0;
        let mut i = 0;
        while i < text.len() {
            let zhoda = self
                .specialne
                .iter()
                .filter(|s| text[i..].starts_with(s.as_str()))
                .max_by_key(|s| s.len());
            match zhoda {
                None => i += text[i..].chars().next().map_or(1, char::len_utf8),
                Some(specialny) => {
                    if i > zaciatok {
                        casti.push((&text[zaciatok..i], false));
                    }
                    casti.push((specialny.as_str(), true));
                    i += specialny.len();
                    zaciatok = i;
                }
            }
        }
        if text.len() > zaciatok {
            casti.push((&text[zaciatok..], false));
        }
        casti
    }
}

/// Prečíta slovník (`vocab.json` modelu Marian: kúsok → id) v poradí súboru, aj s opakovanými kúskami.
pub fn precitaj_slovnik(json: &[u8]) -> Result<Vec<(String, Id)>, Chyba> {
    struct Navstevnik;

    impl<'de> Visitor<'de> for Navstevnik {
        type Value = Vec<(String, Value)>;

        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("objekt kúsok → id")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut mapa: A) -> Result<Self::Value, A::Error> {
            let mut dvojice = Vec::new();
            while let Some(dvojica) = mapa.next_entry::<String, Value>()? {
                dvojice.push(dvojica);
            }
            Ok(dvojice)
        }
    }

    let chyba = |co: String| Chyba::Format(format!("slovník modelu Marian: {co}"));
    let mut citac = serde_json::Deserializer::from_slice(json);
    let dvojice = citac
        .deserialize_map(Navstevnik)
        .map_err(|e| chyba(e.to_string()))?;
    citac.end().map_err(|e| chyba(e.to_string()))?;
    dvojice
        .into_iter()
        .map(|(kusok, id)| {
            // záporné id IRIS v slovníku nechá, ale model ho neprijme; tu sa odmietne hneď
            let id = id
                .as_i64()
                .and_then(|id| i32::try_from(id).ok())
                .and_then(|id| Id::try_from(id).ok())
                .ok_or_else(|| chyba(format!("id kúsku {kusok} nie je celé nezáporné číslo")))?;
            Ok((kusok, id))
        })
        .collect()
}
