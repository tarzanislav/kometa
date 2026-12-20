//! Súbor modelu IRIS (`.iris`) – jeden súbor nesie všetko, čo model potrebuje: nastavenia, tenzory
//! (váhy), bloby (modely SentencePiece, slovník) a pôvod (zdroj, licencia). Rozloženie: „IRISMDL1“,
//! dĺžka hlavičky (8 bajtov, little endian), hlavička v JSON (formát 1), potom dáta – každá položka
//! na hranici 64 bajtov od začiatku dát. Súbor sa nečíta celý: pri otvorení len hlavička, každý
//! tenzor až na požiadanie priamo do vlastného poľa (`Vec`), takže načítanie modelu potrebuje asi
//! toľko pamäte ako model sám. Tu sa súbory len čítajú; zapisuje ich IRIS.

use std::collections::HashMap;
use std::fs::File;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Mutex;

use serde_json::{Map, Value};

use crate::chyba::Chyba;

use super::matica::Matica;

/// Verzia formátu, ktorú Kometa číta.
pub const FORMAT: i64 = 1;
const MAGIA: &[u8; 8] = b"IRISMDL1";
const ZAROVNANIE: u64 = 64;

/// Typ prvkov tenzora.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypPrvku {
    F32,
    I8,
    U8,
}

impl TypPrvku {
    fn z_textu(text: &str) -> Option<Self> {
        match text {
            "f32" => Some(Self::F32),
            "i8" => Some(Self::I8),
            "u8" => Some(Self::U8),
            _ => None,
        }
    }

    /// Meno v hlavičke („f32“, „i8“, „u8“).
    pub fn nazov(self) -> &'static str {
        match self {
            Self::F32 => "f32",
            Self::I8 => "i8",
            Self::U8 => "u8",
        }
    }

    pub fn velkost(self) -> u64 {
        match self {
            Self::F32 => 4,
            Self::I8 | Self::U8 => 1,
        }
    }
}

/// Kde v dátach leží tenzor alebo blob.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InfoTenzora {
    pub nazov: String,
    pub typ: TypPrvku,
    pub tvar: Vec<usize>,
    /// Posun od začiatku dát (bajty).
    pub posun: u64,
    /// Dĺžka v bajtoch.
    pub dlzka: u64,
}

impl InfoTenzora {
    /// Počet prvkov (súčin tvaru).
    pub fn pocet(&self) -> u64 {
        self.tvar.iter().map(|&d| d as u64).product()
    }
}

enum Zdroj {
    Subor(Mutex<File>),
    Pamat(Vec<u8>),
}

/// Otvorený súbor modelu IRIS.
pub struct SuborModelu {
    hlavicka: Map<String, Value>,
    zdroj: Zdroj,
    zaciatok_dat: u64,
    tenzory: Polozky,
    bloby: Polozky,
}

/// Tenzory alebo bloby v poradí hlavičky (meno, ktoré sa opakuje, platí naposledy uvedené na prvom mieste).
#[derive(Default)]
struct Polozky {
    zoznam: Vec<InfoTenzora>,
    index: HashMap<String, usize>,
}

impl Polozky {
    fn pridaj(&mut self, info: InfoTenzora) {
        match self.index.get(&info.nazov) {
            Some(&i) => self.zoznam[i] = info,
            None => {
                self.index.insert(info.nazov.clone(), self.zoznam.len());
                self.zoznam.push(info);
            }
        }
    }

    fn daj(&self, nazov: &str) -> Option<&InfoTenzora> {
        self.index.get(nazov).map(|&i| &self.zoznam[i])
    }
}

impl SuborModelu {
    /// Otvorí súbor modelu a prečíta jeho hlavičku (tenzory sa čítajú až na požiadanie).
    pub fn otvor(cesta: &Path) -> Result<Self, Chyba> {
        let mut subor = File::open(cesta)?;
        let dlzka = subor.metadata()?.len();
        let mut zaciatok = [0u8; 16];
        if dlzka < 16 {
            return Err(nie_je_model());
        }
        citaj_presne(&mut subor, &mut zaciatok)?;
        let dlzka_hlavicky = dlzka_hlavicky(&zaciatok, dlzka)?;
        let mut hlavicka = vec![0u8; dlzka_hlavicky];
        citaj_presne(&mut subor, &mut hlavicka)?;
        let zaciatok_dat = zarovnaj(16 + dlzka_hlavicky as u64);
        Self::zostav(
            &hlavicka,
            Zdroj::Subor(Mutex::new(subor)),
            zaciatok_dat,
            dlzka.saturating_sub(zaciatok_dat),
        )
    }

    /// Súbor modelu, ktorý je už v pamäti.
    pub fn z_bajtov(bajty: Vec<u8>) -> Result<Self, Chyba> {
        let Some(zaciatok) = bajty.first_chunk::<16>() else {
            return Err(nie_je_model());
        };
        let dlzka = bajty.len() as u64;
        let dlzka_hlavicky = dlzka_hlavicky(zaciatok, dlzka)?;
        let zaciatok_dat = zarovnaj(16 + dlzka_hlavicky as u64);
        let hlavicka = bajty[16..16 + dlzka_hlavicky].to_vec();
        Self::zostav(
            &hlavicka,
            Zdroj::Pamat(bajty),
            zaciatok_dat,
            dlzka.saturating_sub(zaciatok_dat),
        )
    }

    fn zostav(json: &[u8], zdroj: Zdroj, zaciatok_dat: u64, dlzka_dat: u64) -> Result<Self, Chyba> {
        let hlavicka = precitaj_hlavicku(json)?;
        let tenzory = polozky(&hlavicka, "tensors", dlzka_dat)?;
        let bloby = polozky(&hlavicka, "blobs", dlzka_dat)?;
        Ok(Self {
            hlavicka,
            zdroj,
            zaciatok_dat,
            tenzory,
            bloby,
        })
    }

    /// Celá hlavička (druh, nastavenia, pôvod …).
    pub fn hlavicka(&self) -> &Map<String, Value> {
        &self.hlavicka
    }

    /// Druh modelu („marian“), prázdny, keď ho hlavička neuvádza.
    pub fn druh(&self) -> &str {
        self.hlavicka
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("")
    }

    /// Nastavenia modelu („config“), ak sú objektom.
    pub fn konfig(&self) -> Option<&Map<String, Value>> {
        self.hlavicka.get("config").and_then(Value::as_object)
    }

    /// Pôvod modelu („provenance“: zdroj, revízia, licencia, súčty), ak je objektom.
    pub fn povod(&self) -> Option<&Map<String, Value>> {
        self.hlavicka.get("provenance").and_then(Value::as_object)
    }

    /// Tenzory v poradí hlavičky.
    pub fn tenzory(&self) -> &[InfoTenzora] {
        &self.tenzory.zoznam
    }

    pub fn tenzor(&self, nazov: &str) -> Option<&InfoTenzora> {
        self.tenzory.daj(nazov)
    }

    /// Bloby v poradí hlavičky.
    pub fn bloby(&self) -> &[InfoTenzora] {
        &self.bloby.zoznam
    }

    /// Tenzor float32; s neprázdnym `tvar` sa overí aj tvar.
    pub fn f32(&self, nazov: &str, tvar: &[usize]) -> Result<Vec<f32>, Chyba> {
        let info = self.info(nazov, TypPrvku::F32, tvar)?;
        let mut hodnoty = Vec::with_capacity(info.pocet() as usize);
        // po kúskoch, aby sa veľký tenzor nedržal v pamäti dvakrát (bajty aj čísla)
        let mut posun = info.posun;
        let mut zostava = info.dlzka;
        let mut kus = vec![0u8; 1 << 16];
        while zostava > 0 {
            let n = zostava.min(kus.len() as u64) as usize;
            self.citaj(posun, &mut kus[..n])?;
            hodnoty.extend(
                kus[..n]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|&b| f32::from_le_bytes(b)),
            );
            posun += n as u64;
            zostava -= n as u64;
        }
        Ok(hodnoty)
    }

    /// Tenzor int8; s neprázdnym `tvar` sa overí aj tvar.
    pub fn i8(&self, nazov: &str, tvar: &[usize]) -> Result<Vec<i8>, Chyba> {
        let info = self.info(nazov, TypPrvku::I8, tvar)?;
        let mut bajty = vec![0u8; info.dlzka as usize];
        self.citaj(info.posun, &mut bajty)?;
        Ok(bajty.into_iter().map(|b| b as i8).collect())
    }

    /// Tenzor tak, ako je uložený (bajty, little endian).
    pub fn surovy(&self, nazov: &str) -> Result<Vec<u8>, Chyba> {
        let info = self
            .tenzory
            .daj(nazov)
            .ok_or_else(|| Chyba::Format(format!("model IRIS: chýba tenzor {nazov}")))?;
        let mut bajty = vec![0u8; info.dlzka as usize];
        self.citaj(info.posun, &mut bajty)?;
        Ok(bajty)
    }

    pub fn blob(&self, nazov: &str) -> Result<Vec<u8>, Chyba> {
        let info = self
            .bloby
            .daj(nazov)
            .ok_or_else(|| Chyba::Format(format!("model IRIS: chýba blob {nazov}")))?;
        let mut bajty = vec![0u8; info.dlzka as usize];
        self.citaj(info.posun, &mut bajty)?;
        Ok(bajty)
    }

    /// Matica váh: float32, alebo int8 s mierkami v „meno.scale“ (jedna na riadok).
    pub fn matica(&self, nazov: &str, riadky: usize, stlpce: usize) -> Result<Matica, Chyba> {
        if self.tenzory.daj(nazov).map(|t| t.typ) == Some(TypPrvku::I8) {
            let hodnoty = self.i8(nazov, &[riadky, stlpce])?;
            let mierky = self.f32(&format!("{nazov}.scale"), &[riadky])?;
            return Matica::z_i8(hodnoty, mierky, riadky, stlpce);
        }
        Matica::z_f32(self.f32(nazov, &[riadky, stlpce])?, riadky, stlpce)
    }

    fn info(&self, nazov: &str, typ: TypPrvku, tvar: &[usize]) -> Result<&InfoTenzora, Chyba> {
        let info = self
            .tenzory
            .daj(nazov)
            .ok_or_else(|| Chyba::Format(format!("model IRIS: chýba tenzor {nazov}")))?;
        if info.typ != typ {
            return Err(Chyba::Format(format!(
                "model IRIS: {nazov} je {}, očakáva sa {}",
                info.typ.nazov(),
                typ.nazov()
            )));
        }
        if !tvar.is_empty() && tvar != info.tvar.as_slice() {
            return Err(Chyba::Format(format!(
                "model IRIS: {nazov} má tvar {:?}, očakáva sa {tvar:?}",
                info.tvar
            )));
        }
        Ok(info)
    }

    fn citaj(&self, posun: u64, ciel: &mut [u8]) -> Result<(), Chyba> {
        if ciel.is_empty() {
            return Ok(());
        }
        let od = self.zaciatok_dat + posun;
        match &self.zdroj {
            Zdroj::Pamat(bajty) => {
                // polohy overila hlavička (všetko leží v dátach)
                let od = od as usize;
                ciel.copy_from_slice(&bajty[od..od + ciel.len()]);
                Ok(())
            }
            Zdroj::Subor(subor) => {
                let mut subor = subor.lock().unwrap_or_else(|e| e.into_inner());
                subor.seek(SeekFrom::Start(od))?;
                citaj_presne(&mut subor, ciel)
            }
        }
    }
}

fn nie_je_model() -> Chyba {
    Chyba::Format("nie je súbor modelu IRIS".into())
}

fn citaj_presne(subor: &mut File, ciel: &mut [u8]) -> Result<(), Chyba> {
    subor.read_exact(ciel).map_err(|e| match e.kind() {
        ErrorKind::UnexpectedEof => Chyba::Format("model IRIS: súbor končí priskoro".into()),
        _ => Chyba::Io(e),
    })
}

fn dlzka_hlavicky(zaciatok: &[u8; 16], dlzka_suboru: u64) -> Result<usize, Chyba> {
    if &zaciatok[..8] != MAGIA {
        return Err(nie_je_model());
    }
    let dlzka = i64::from_le_bytes(zaciatok[8..].try_into().expect("8 bajtov"));
    if dlzka <= 0 || dlzka > i64::from(i32::MAX) || dlzka as u64 > dlzka_suboru - 16 {
        return Err(Chyba::Format("model IRIS: poškodená hlavička".into()));
    }
    Ok(dlzka as usize)
}

fn zarovnaj(hodnota: u64) -> u64 {
    hodnota.div_ceil(ZAROVNANIE) * ZAROVNANIE
}

fn precitaj_hlavicku(json: &[u8]) -> Result<Map<String, Value>, Chyba> {
    let hlavicka: Value = serde_json::from_slice(json)
        .map_err(|e| Chyba::Format(format!("model IRIS: poškodená hlavička ({e})")))?;
    let Value::Object(hlavicka) = hlavicka else {
        return Err(Chyba::Format("model IRIS: hlavička nie je objekt".into()));
    };
    let format = hlavicka.get("format");
    // len celé číslo (1.0 nie je formát 1, ako v IRIS)
    if format.and_then(Value::as_i64) != Some(FORMAT) {
        return Err(Chyba::Nepodporovane(format!(
            "model IRIS: formát {} nie je podporovaný (Kometa číta formát {FORMAT})",
            format.map_or("?".into(), Value::to_string)
        )));
    }
    Ok(hlavicka)
}

/// Tenzory alebo bloby hlavičky, každý overený, že leží v dátach.
fn polozky(hlavicka: &Map<String, Value>, kluc: &str, dlzka_dat: u64) -> Result<Polozky, Chyba> {
    let mut polozky = Polozky::default();
    let Some(Value::Array(zoznam)) = hlavicka.get(kluc) else {
        return Ok(polozky);
    };
    for hodnota in zoznam {
        let info = info_z_json(hodnota)
            .ok_or_else(|| Chyba::Format(format!("model IRIS: poškodené {kluc}")))?;
        if info.dlzka > dlzka_dat || info.posun > dlzka_dat - info.dlzka {
            return Err(Chyba::Format(format!(
                "model IRIS: {} leží mimo dát",
                info.nazov
            )));
        }
        polozky.pridaj(info);
    }
    Ok(polozky)
}

/// Tenzor alebo blob hlavičky, alebo nič, keď nie je úplný a súdržný.
fn info_z_json(hodnota: &Value) -> Option<InfoTenzora> {
    let o = hodnota.as_object()?;
    let nazov = o.get("name")?.as_str().filter(|n| !n.is_empty())?;
    let typ = TypPrvku::z_textu(o.get("dtype")?.as_str()?)?;
    let tvar = o
        .get("shape")?
        .as_array()?
        .iter()
        .map(|d| {
            d.as_i64()
                .filter(|&d| (0..=i64::from(i32::MAX)).contains(&d))
                .map(|d| d as usize)
        })
        .collect::<Option<Vec<_>>>()?;
    let posun = u64::try_from(o.get("offset")?.as_i64()?).ok()?;
    let dlzka = u64::try_from(o.get("length")?.as_i64()?).ok()?;
    let pocet = tvar
        .iter()
        .try_fold(1i64, |a, &d| a.checked_mul(d as i64))?;
    if pocet.checked_mul(typ.velkost() as i64)? != dlzka as i64 {
        return None;
    }
    Some(InfoTenzora {
        nazov: nazov.to_string(),
        typ,
        tvar,
        posun,
        dlzka,
    })
}
