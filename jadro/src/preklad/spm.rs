//! SentencePiece: model (súbor `.model`, v modeli `.iris` bloby `source.spm` a `target.spm`) a
//! tokenizér unigram – najpravdepodobnejšie rozdelenie normalizovaného textu (Viterbi), neznáme
//! znaky ako neznámy kúsok (súvislé spojené do jedného) alebo ako bajtové kúsky, keď má model
//! bajtovú zálohu – a spájanie kúskov späť do textu. Dáva rovnaké kúsky ako SentencePiece.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;

use crate::chyba::Chyba;

use super::normalizator::{dlzka_utf8, Normalizator, MEDZERA};
use super::Id;

/// Druhy kúskov modelu SentencePiece.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypKusku {
    Normalny,
    Neznamy,
    Riadiaci,
    Pouzivatelsky,
    Nepouzity,
    Bajt,
    /// Číslo, ktoré SentencePiece nepozná (správa sa ako žiadny z druhov vyššie).
    Iny(i32),
}

impl TypKusku {
    fn z_cisla(cislo: i32) -> Self {
        match cislo {
            1 => Self::Normalny,
            2 => Self::Neznamy,
            3 => Self::Riadiaci,
            4 => Self::Pouzivatelsky,
            5 => Self::Nepouzity,
            6 => Self::Bajt,
            n => Self::Iny(n),
        }
    }
}

/// Kúsok slovníka: text, skóre (logaritmus pravdepodobnosti pri unigrame) a druh.
#[derive(Debug, Clone, PartialEq)]
pub struct Kusok {
    pub text: String,
    pub skore: f32,
    pub typ: TypKusku,
}

/// Model SentencePiece – kúsky, algoritmus a normalizácia textu; len to, čo tokenizér potrebuje.
#[derive(Debug, Clone)]
pub struct ModelSpm {
    pub kusky: Vec<Kusok>,
    /// 1 unigram, 2 BPE, 3 slová, 4 znaky (tokenizér vie len unigram).
    pub typ_modelu: i32,
    /// `byte_fallback`: neznáme znaky ako bajtové kúsky `<0xNN>`.
    pub bajtova_zaloha: bool,
    pub id_neznameho: i32,
    /// Ako sa pri dekódovaní zapíše neznámy kúsok (predvolene „ ⁇ “).
    pub neznamy_povrch: String,
    /// Meno normalizácie (len informácia, riadia ju `pravidla`).
    pub nazov_normalizacie: String,
    /// Skompilované pravidlá normalizácie (`precompiled_charsmap`); prázdne = žiadne.
    pub pravidla: Vec<u8>,
    /// `add_dummy_prefix`
    pub pridat_medzeru: bool,
    /// `remove_extra_whitespaces`
    pub odstranit_medzery: bool,
    /// `escape_whitespaces` (medzera ako „▁“)
    pub nahradit_medzery: bool,
    /// `treat_whitespace_as_suffix`
    pub medzera_za_slovom: bool,
}

impl ModelSpm {
    pub fn nacitaj(cesta: &Path) -> Result<Self, Chyba> {
        Self::z_bajtov(&std::fs::read(cesta)?)
    }

    /// Prečíta serializovaný `ModelProto` (vlastné čítanie protobuf, neznáme polia sa preskočia).
    pub fn z_bajtov(data: &[u8]) -> Result<Self, Chyba> {
        let mut model = ModelSpm {
            kusky: Vec::new(),
            typ_modelu: 1,
            bajtova_zaloha: false,
            id_neznameho: 0,
            neznamy_povrch: " \u{2047} ".into(),
            nazov_normalizacie: "nmt_nfkc".into(),
            pravidla: Vec::new(),
            pridat_medzeru: true,
            odstranit_medzery: true,
            nahradit_medzery: true,
            medzera_za_slovom: false,
        };
        let mut citac = Protobuf::new(data);
        while !citac.koniec() {
            match citac.znacka()? {
                (1, 2) => model.kusky.push(precitaj_kusok(citac.bajty()?)?),
                (2, 2) => {
                    let mut trener = Protobuf::new(citac.bajty()?);
                    while !trener.koniec() {
                        match trener.znacka()? {
                            (3, 0) => model.typ_modelu = trener.varint()? as i32,
                            (24, 0) => model.medzera_za_slovom = trener.varint()? != 0,
                            (35, 0) => model.bajtova_zaloha = trener.varint()? != 0,
                            (40, 0) => model.id_neznameho = trener.varint()? as i32,
                            (44, 2) => model.neznamy_povrch = trener.text()?,
                            (_, w) => trener.preskoc(w)?,
                        }
                    }
                }
                (3, 2) => {
                    let mut norm = Protobuf::new(citac.bajty()?);
                    while !norm.koniec() {
                        match norm.znacka()? {
                            (1, 2) => model.nazov_normalizacie = norm.text()?,
                            (2, 2) => model.pravidla = norm.bajty()?.to_vec(),
                            (3, 0) => model.pridat_medzeru = norm.varint()? != 0,
                            (4, 0) => model.odstranit_medzery = norm.varint()? != 0,
                            (5, 0) => model.nahradit_medzery = norm.varint()? != 0,
                            (_, w) => norm.preskoc(w)?,
                        }
                    }
                }
                (_, w) => citac.preskoc(w)?,
            }
        }
        if model.kusky.is_empty() {
            return Err(Chyba::Format("model SentencePiece nemá kúsky".into()));
        }
        Ok(model)
    }
}

fn precitaj_kusok(data: &[u8]) -> Result<Kusok, Chyba> {
    let mut citac = Protobuf::new(data);
    let mut kusok = Kusok {
        text: String::new(),
        skore: 0.0,
        typ: TypKusku::Normalny,
    };
    while !citac.koniec() {
        match citac.znacka()? {
            (1, 2) => kusok.text = citac.text()?,
            (2, 5) => {
                kusok.skore = f32::from_le_bytes(citac.vezmi(4)?.try_into().expect("4 bajty"))
            }
            (3, 0) => kusok.typ = TypKusku::z_cisla(citac.varint()? as i32),
            (_, w) => citac.preskoc(w)?,
        }
    }
    Ok(kusok)
}

/// Najmenšie čítanie formátu protocol buffers – varinty, pevné 32/64-bitové hodnoty a polia s dĺžkou.
struct Protobuf<'a> {
    data: &'a [u8],
    pozicia: usize,
}

impl<'a> Protobuf<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pozicia: 0 }
    }

    fn koniec(&self) -> bool {
        self.pozicia >= self.data.len()
    }

    /// Ďalšie pole: jeho číslo a druh zápisu (0 varint, 1 fixed64, 2 s dĺžkou, 5 fixed32).
    fn znacka(&mut self) -> Result<(i32, i32), Chyba> {
        let znacka = self.varint()?;
        Ok(((znacka >> 3) as i32, (znacka & 7) as i32))
    }

    fn varint(&mut self) -> Result<u64, Chyba> {
        let mut hodnota = 0u64;
        for posun in (0..64).step_by(7) {
            let Some(&b) = self.data.get(self.pozicia) else {
                return Err(chyba_protobuf("varint za koncom"));
            };
            self.pozicia += 1;
            hodnota |= u64::from(b & 0x7F) << posun;
            if b < 0x80 {
                return Ok(hodnota);
            }
        }
        Err(chyba_protobuf("príliš dlhý varint"))
    }

    fn bajty(&mut self) -> Result<&'a [u8], Chyba> {
        let dlzka = self.varint()?;
        if dlzka > (self.data.len() - self.pozicia) as u64 {
            return Err(chyba_protobuf("pole za koncom"));
        }
        self.vezmi(dlzka as usize)
    }

    fn text(&mut self) -> Result<String, Chyba> {
        Ok(String::from_utf8_lossy(self.bajty()?).into_owned())
    }

    fn preskoc(&mut self, druh: i32) -> Result<(), Chyba> {
        match druh {
            0 => self.varint().map(|_| ()),
            1 => self.vezmi(8).map(|_| ()),
            2 => self.bajty().map(|_| ()),
            5 => self.vezmi(4).map(|_| ()),
            _ => Err(chyba_protobuf(&format!(
                "druh zápisu {druh} nie je podporovaný"
            ))),
        }
    }

    fn vezmi(&mut self, dlzka: usize) -> Result<&'a [u8], Chyba> {
        let kus = self
            .data
            .get(self.pozicia..self.pozicia.saturating_add(dlzka))
            .ok_or_else(|| chyba_protobuf("hodnota za koncom"))?;
        self.pozicia += dlzka;
        Ok(kus)
    }
}

fn chyba_protobuf(co: &str) -> Chyba {
    Chyba::Format(format!("model SentencePiece (protobuf): {co}"))
}

/// Kúsok rozdeleného textu: text (normalizovaný, „▁“ za medzery) a id v modeli SentencePiece.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KusokTokenu {
    pub text: String,
    pub id: Id,
}

/// Trest neznámeho kúsku (pod najmenším skóre modelu), ako v SentencePiece.
const TREST_NEZNAMEHO: f32 = 10.0;

/// Tokenizér unigram modelu SentencePiece.
pub struct TokenizerSpm {
    model: ModelSpm,
    normalizator: Normalizator,
    /// Kúsky na hľadanie (normálne, používateľské, nepoužité); pri rovnakom texte prvý.
    hladanie: HashMap<Vec<u8>, Id>,
    /// Všetky kúsky podľa textu (na dekódovanie textov kúskov).
    vsetky: HashMap<String, Id>,
    bajty: HashMap<u8, Id>,
    max_bajtov: usize,
    min_skore: f32,
    max_skore: f32,
    id_neznameho: Id,
}

impl TokenizerSpm {
    pub fn new(model: ModelSpm) -> Result<Self, Chyba> {
        if model.typ_modelu != 1 {
            return Err(Chyba::Nepodporovane(format!(
                "SentencePiece: podporované sú len modely unigram (typ modelu {})",
                model.typ_modelu
            )));
        }
        let id_neznameho = Id::try_from(model.id_neznameho)
            .ok()
            .filter(|&id| (id as usize) < model.kusky.len())
            .ok_or_else(|| {
                Chyba::Format("SentencePiece: id neznámeho kúsku je mimo slovníka".into())
            })?;
        let normalizator = Normalizator::new(&model)?;
        let mut hladanie = HashMap::new();
        let mut vsetky = HashMap::new();
        let mut bajty = HashMap::new();
        let (mut max_bajtov, mut min_skore, mut max_skore) = (0, f32::MAX, f32::MIN);
        for (id, kusok) in model.kusky.iter().enumerate() {
            let id = id as Id;
            vsetky.entry(kusok.text.clone()).or_insert(id);
            match kusok.typ {
                TypKusku::Normalny | TypKusku::Pouzivatelsky | TypKusku::Nepouzity => {
                    hladanie.entry(kusok.text.as_bytes().to_vec()).or_insert(id);
                    max_bajtov = max_bajtov.max(kusok.text.len());
                }
                TypKusku::Bajt => {
                    let jednotky: Vec<u16> = kusok.text.encode_utf16().collect();
                    if jednotky.len() == 6 && kusok.text.starts_with("<0x") {
                        let bajt = bajt_kusku(&jednotky[3..5]).ok_or_else(|| {
                            Chyba::Format(format!(
                                "SentencePiece: zlý bajtový kúsok {}",
                                kusok.text
                            ))
                        })?;
                        bajty.insert(bajt, id);
                    }
                }
                _ => {}
            }
            if kusok.typ == TypKusku::Normalny {
                min_skore = min_skore.min(kusok.skore);
                max_skore = max_skore.max(kusok.skore);
            }
        }
        Ok(Self {
            model,
            normalizator,
            hladanie,
            vsetky,
            bajty,
            max_bajtov,
            min_skore,
            max_skore,
            id_neznameho,
        })
    }

    pub fn model(&self) -> &ModelSpm {
        &self.model
    }

    pub fn id_neznameho(&self) -> Id {
        self.id_neznameho
    }

    /// Kúsky textu.
    pub fn koduj(&self, text: &str) -> Vec<KusokTokenu> {
        let normalizovany = self.normalizator.normalizuj(text.as_bytes());
        let cesta = self.viterbi(&normalizovany);
        let bajtova_zaloha = self.model.bajtova_zaloha && self.bajty.len() == 256;
        let mut vysledok: Vec<KusokTokenu> = Vec::with_capacity(cesta.len());
        for (zaciatok, koniec, id) in cesta {
            let bajty = &normalizovany[zaciatok..koniec];
            if id == self.id_neznameho && bajtova_zaloha {
                for b in bajty {
                    let id = self.bajty[b];
                    vysledok.push(KusokTokenu {
                        text: self.model.kusky[id as usize].text.clone(),
                        id,
                    });
                }
                continue;
            }
            let povrch = String::from_utf8_lossy(bajty);
            match vysledok.last_mut() {
                // súvislé neznáme znaky sú jeden kúsok
                Some(posledny) if id == self.id_neznameho && posledny.id == self.id_neznameho => {
                    posledny.text.push_str(&povrch)
                }
                _ => vysledok.push(KusokTokenu {
                    text: povrch.into_owned(),
                    id,
                }),
            }
        }
        vysledok
    }

    /// Text z id kúskov, ako ho dekóduje SentencePiece; id mimo modelu je chyba.
    pub fn dekoduj_id(&self, ids: &[Id]) -> Result<String, Chyba> {
        let mut dvojice = Vec::with_capacity(ids.len());
        for &id in ids {
            let kusok = self.model.kusky.get(id as usize).ok_or_else(|| {
                Chyba::Format(format!("SentencePiece: kúsok {id} nie je v modeli"))
            })?;
            dvojice.push((kusok.text.as_str(), id));
        }
        Ok(self.dekoduj_dvojice(&dvojice))
    }

    /// Text z textov kúskov (kúsok, ktorý model nepozná, ostane, ako je napísaný).
    pub fn dekoduj_kusky(&self, kusky: &[&str]) -> String {
        let dvojice: Vec<(&str, Id)> = kusky.iter().map(|&k| (k, self.id_kusku(k))).collect();
        self.dekoduj_dvojice(&dvojice)
    }

    /// Id kúsku; id neznámeho kúsku, keď ho model nemá.
    pub fn id_kusku(&self, kusok: &str) -> Id {
        self.vsetky.get(kusok).copied().unwrap_or(self.id_neznameho)
    }

    /// Riadiace kúsky zmiznú, neznáme ukážu neznámy povrch, bajtové sa spoja do UTF-8, „▁“ je medzera
    /// a medzera, ktorú SentencePiece pridal pred text, sa znova odoberie.
    fn dekoduj_dvojice(&self, kusky: &[(&str, Id)]) -> String {
        let mut text = String::new();
        let mut bajty = Vec::new();
        let mut zaciatok = self.model.pridat_medzeru && !self.model.medzera_za_slovom;
        for &(kusok, id) in kusky {
            let v_modeli = &self.model.kusky[id as usize];
            if v_modeli.typ == TypKusku::Bajt {
                if let Some(b) = hodnota_bajtu(&v_modeli.text) {
                    bajty.push(b);
                    continue;
                }
            }
            if !bajty.is_empty() {
                text.push_str(&String::from_utf8_lossy(&bajty));
                bajty.clear();
                zaciatok = false;
            }
            let slovo: Cow<str> = match v_modeli.typ {
                TypKusku::Riadiaci => continue,
                TypKusku::Neznamy if kusok == v_modeli.text => {
                    Cow::Borrowed(&self.model.neznamy_povrch)
                }
                TypKusku::Neznamy => Cow::Borrowed(kusok),
                _ => {
                    let kusok = match kusok.strip_prefix(MEDZERA) {
                        Some(bez) if zaciatok => bez,
                        _ => kusok,
                    };
                    Cow::Owned(kusok.replace(MEDZERA, " "))
                }
            };
            text.push_str(&slovo);
            if !slovo.is_empty() {
                zaciatok = false;
            }
        }
        if !bajty.is_empty() {
            text.push_str(&String::from_utf8_lossy(&bajty));
        }
        text
    }

    fn hladaj(&self, bajty: &[u8]) -> Option<Id> {
        match std::str::from_utf8(bajty) {
            Ok(_) => self.hladanie.get(bajty).copied(),
            // neplatné UTF-8 sa hľadá s náhradnými znakmi, ako ho IRIS prevedie na znaky
            Err(_) => self
                .hladanie
                .get(String::from_utf8_lossy(bajty).as_bytes())
                .copied(),
        }
    }

    /// Najlepšie rozdelenie: pre každú koncovú pozíciu (v bajtoch) najlepší kúsok, ktorý tam končí.
    fn viterbi(&self, text: &[u8]) -> Vec<(usize, usize, Id)> {
        let n = text.len();
        let mut najlepsie_id = vec![0 as Id; n + 1];
        let mut najlepsie_skore = vec![0f32; n + 1];
        let mut najlepsi_zaciatok: Vec<Option<usize>> = vec![None; n + 1];
        let skore_neznameho = self.min_skore - TREST_NEZNAMEHO;
        let mut zaciatok = 0;
        while zaciatok < n {
            let tu = najlepsie_skore[zaciatok];
            let dlzka_znaku = dlzka_utf8(&text[zaciatok..]).min(n - zaciatok).max(1);
            let mut jeden_znak = false;
            let mut koniec = zaciatok + 1;
            while koniec <= n && koniec - zaciatok <= self.max_bajtov {
                if koniec < n && (text[koniec] & 0xC0) == 0x80 {
                    koniec += 1;
                    continue;
                }
                if let Some(id) = self.hladaj(&text[zaciatok..koniec]) {
                    let kusok = &self.model.kusky[id as usize];
                    if kusok.typ != TypKusku::Nepouzity {
                        let dlzka = koniec - zaciatok;
                        let kandidat = if kusok.typ == TypKusku::Pouzivatelsky {
                            (f64::from(dlzka as f32 * self.max_skore) - 0.1 + f64::from(tu)) as f32
                        } else {
                            kusok.skore + tu
                        };
                        if najlepsi_zaciatok[koniec].is_none() || kandidat > najlepsie_skore[koniec]
                        {
                            najlepsie_skore[koniec] = kandidat;
                            najlepsi_zaciatok[koniec] = Some(zaciatok);
                            najlepsie_id[koniec] = id;
                        }
                        if dlzka == dlzka_znaku {
                            jeden_znak = true;
                        }
                    }
                }
                koniec += 1;
            }

            if !jeden_znak {
                let koniec = zaciatok + dlzka_znaku;
                let kandidat = skore_neznameho + tu;
                if najlepsi_zaciatok[koniec].is_none() || kandidat > najlepsie_skore[koniec] {
                    najlepsie_skore[koniec] = kandidat;
                    najlepsi_zaciatok[koniec] = Some(zaciatok);
                    najlepsie_id[koniec] = self.id_neznameho;
                }
            }
            zaciatok += dlzka_znaku;
        }

        let mut cesta = Vec::new();
        let mut koniec = n;
        while koniec > 0 {
            // každý krok vyššie nastaví začiatok svojho konca, takže cesta je vždy úplná
            let Some(zaciatok) = najlepsi_zaciatok[koniec] else {
                break;
            };
            cesta.push((zaciatok, koniec, najlepsie_id[koniec]));
            koniec = zaciatok;
        }
        cesta.reverse();
        cesta
    }
}

/// Bajt kúsku `<0xNN>` pri čítaní modelu: dve hexadecimálne číslice (alebo `+` a jedna), ako Convert.ToByte v IRIS.
fn bajt_kusku(jednotky: &[u16]) -> Option<u8> {
    let text = String::from_utf16(jednotky).ok()?;
    let cislice = text.strip_prefix('+').unwrap_or(&text);
    if cislice.is_empty() || !cislice.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u8::from_str_radix(cislice, 16).ok()
}

/// Hodnota bajtového kúsku `<0xNN>` pri dekódovaní (medzery okolo číslic sa tolerujú ako v IRIS), inak nič.
fn hodnota_bajtu(text: &str) -> Option<u8> {
    let jednotky: Vec<u16> = text.encode_utf16().collect();
    if jednotky.len() != 6 || !text.starts_with("<0x") || jednotky[5] != u16::from(b'>') {
        return None;
    }
    // NumberStyles.HexNumber v .NET dovolí medzery (tabulátor až CR a medzeru) pred číslicami aj za nimi
    let cislice = String::from_utf16(&jednotky[3..5]).ok()?;
    let cislice = cislice.trim_matches(|c| matches!(c, '\u{9}'..='\u{d}' | ' '));
    if cislice.is_empty() || !cislice.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u8::from_str_radix(cislice, 16).ok()
}
