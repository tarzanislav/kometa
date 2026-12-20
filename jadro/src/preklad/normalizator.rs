//! Normalizácia textu modelu SentencePiece tak, ako ju model opisuje: pravidlá náhrad skompilované
//! do dvojitého poľa (trie, napr. NFKC v `nmt_nfkc`), odstránenie medzier na začiatku, na konci a
//! opakovaných, medzera vpredu a medzery zapísané ako „▁“. Pracuje s bajtmi UTF-8 presne ako
//! SentencePiece (a IRIS), takže rovnaký text dá rovnaké kúsky.

use crate::chyba::Chyba;

use super::spm::{ModelSpm, TypKusku};

/// „▁“ (U+2581) – tak SentencePiece zapisuje medzeru.
pub(super) const MEDZERA: &str = "\u{2581}";

/// Náhradný znak U+FFFD v UTF-8 (za bajty, ktoré nie sú platné UTF-8).
const NAHRADA: &[u8] = &[0xEF, 0xBF, 0xBD];

pub(super) struct Normalizator {
    trie: Vec<u32>,
    nahrady: Vec<u8>,
    pridat_medzeru: bool,
    odstranit_medzery: bool,
    nahradit_medzery: bool,
    medzera_za_slovom: bool,
    /// Používateľské kúsky sa nikdy nenormalizujú (najdlhšie prvé).
    pouzivatelske: Vec<Vec<u8>>,
}

impl Normalizator {
    pub(super) fn new(model: &ModelSpm) -> Result<Self, Chyba> {
        let (trie, nahrady) = rozbal_pravidla(&model.pravidla)?;
        let mut pouzivatelske: Vec<Vec<u8>> = model
            .kusky
            .iter()
            .filter(|k| k.typ == TypKusku::Pouzivatelsky && !k.text.is_empty())
            .map(|k| k.text.as_bytes().to_vec())
            .collect();
        // stabilné triedenie: pri rovnakej dĺžke ostáva poradie z modelu (ako OrderByDescending v IRIS)
        pouzivatelske.sort_by_key(|k| std::cmp::Reverse(k.len()));
        Ok(Self {
            trie,
            nahrady,
            pridat_medzeru: model.pridat_medzeru,
            odstranit_medzery: model.odstranit_medzery,
            nahradit_medzery: model.nahradit_medzery,
            medzera_za_slovom: model.medzera_za_slovom,
            pouzivatelske,
        })
    }

    /// Normalizovaný text (UTF-8).
    pub(super) fn normalizuj(&self, mut vstup: &[u8]) -> Vec<u8> {
        let mut vystup = Vec::with_capacity(vstup.len() + 8);
        if vstup.is_empty() {
            return vystup;
        }

        // medzery na začiatku
        if self.odstranit_medzery {
            while !vstup.is_empty() {
                let (kus, spotreba) = self.predpona(vstup);
                if kus != b" " {
                    break;
                }
                vstup = &vstup[spotreba..];
            }
        }
        if vstup.is_empty() {
            return vystup;
        }

        if !self.medzera_za_slovom && self.pridat_medzeru {
            self.pridaj_medzeru(&mut vystup);
        }

        let mut predosla_medzera = self.odstranit_medzery;
        while !vstup.is_empty() {
            let (kus, spotreba) = self.predpona(vstup);
            let mut kus = kus;
            while predosla_medzera && kus.first() == Some(&b' ') {
                kus = &kus[1..];
            }
            if let Some(&posledny) = kus.last() {
                for &b in kus {
                    if self.nahradit_medzery && b == b' ' {
                        vystup.extend_from_slice(MEDZERA.as_bytes());
                    } else {
                        vystup.push(b);
                    }
                }
                predosla_medzera = posledny == b' ';
            }
            vstup = &vstup[spotreba..];
            if !self.odstranit_medzery {
                predosla_medzera = false;
            }
        }

        // medzery na konci
        if self.odstranit_medzery {
            let medzera: &[u8] = if self.nahradit_medzery {
                MEDZERA.as_bytes()
            } else {
                b" "
            };
            while vystup.ends_with(medzera) {
                vystup.truncate(vystup.len() - medzera.len());
            }
        }

        if self.medzera_za_slovom && self.pridat_medzeru {
            self.pridaj_medzeru(&mut vystup);
        }
        vystup
    }

    fn pridaj_medzeru(&self, vystup: &mut Vec<u8>) {
        if self.nahradit_medzery {
            vystup.extend_from_slice(MEDZERA.as_bytes());
        } else {
            vystup.push(b' ');
        }
    }

    /// Náhrada najdlhšieho pravidla, ktorým začína vstup, alebo jeho prvý znak, ako je; a koľko bajtov spotrebuje.
    fn predpona<'a>(&'a self, vstup: &'a [u8]) -> (&'a [u8], usize) {
        for kusok in &self.pouzivatelske {
            if vstup.starts_with(kusok) {
                return (kusok, kusok.len());
            }
        }

        let (dlzka, hodnota) = self.najdlhsie_pravidlo(vstup);
        if dlzka > 0 {
            let zvysok = self.nahrady.get(hodnota..).unwrap_or(&[]);
            let koniec = zvysok.iter().position(|&b| b == 0).unwrap_or(zvysok.len());
            return (&zvysok[..koniec], dlzka);
        }

        match dlzka_utf8(vstup) {
            0 => (NAHRADA, 1),
            n => (&vstup[..n], n),
        }
    }

    /// Najdlhší kľúč trie, ktorým začína vstup: jeho dĺžka v bajtoch a hodnota (posun náhrady).
    fn najdlhsie_pravidlo(&self, kluc: &[u8]) -> (usize, usize) {
        let Some(&koren) = self.trie.first() else {
            return (0, 0);
        };
        let (mut najdlhsie, mut hodnota) = (0, 0);
        let mut uzol = posun(koren) as usize;
        for (i, &b) in kluc.iter().enumerate() {
            uzol ^= b as usize;
            let Some(&jednotka) = self.trie.get(uzol) else {
                break;
            };
            if (jednotka & ((1 << 31) | 0xFF)) != u32::from(b) {
                break;
            }
            uzol ^= posun(jednotka) as usize;
            if (jednotka >> 8) & 1 != 0 {
                // poškodené pravidlá (hodnota mimo poľa) sa ďalej nečítajú
                let Some(&v) = self.trie.get(uzol) else {
                    break;
                };
                najdlhsie = i + 1;
                hodnota = (v & 0x7FFF_FFFF) as usize;
            }
        }
        (najdlhsie, hodnota)
    }
}

fn posun(jednotka: u32) -> u32 {
    (jednotka >> 10) << ((jednotka & (1 << 9)) >> 6)
}

/// Dĺžka platného znaku UTF-8 na začiatku, 0 keď bajty nie sú platné UTF-8 (aj príliš dlhé zápisy,
/// náhradné body UTF-16 a hodnoty nad U+10FFFF).
pub(super) fn dlzka_utf8(s: &[u8]) -> usize {
    let Some(&b) = s.first() else {
        return 0;
    };
    let dlzka = if b < 0x80 {
        1
    } else if b & 0xE0 == 0xC0 {
        2
    } else if b & 0xF0 == 0xE0 {
        3
    } else if b & 0xF8 == 0xF0 {
        4
    } else {
        0
    };
    if dlzka == 0 || dlzka > s.len() || s[1..dlzka].iter().any(|&c| c & 0xC0 != 0x80) {
        return 0;
    }
    let c = |i: usize| u32::from(s[i] & 0x3F);
    let b = u32::from(b);
    let platny = match dlzka {
        1 => true,
        2 => (((b & 0x1F) << 6) | c(1)) >= 0x80,
        3 => {
            let r = ((b & 0x0F) << 12) | (c(1) << 6) | c(2);
            r >= 0x800 && !(0xD800..=0xDFFF).contains(&r)
        }
        _ => {
            (0x10000..=0x10FFFF).contains(&(((b & 0x07) << 18) | (c(1) << 12) | (c(2) << 6) | c(3)))
        }
    };
    if platny {
        dlzka
    } else {
        0
    }
}

/// Blob pravidiel: veľkosť trie v bajtoch (little endian), trie, potom náhrady oddelené nulovými bajtmi.
fn rozbal_pravidla(blob: &[u8]) -> Result<(Vec<u32>, Vec<u8>), Chyba> {
    if blob.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let chyba = || Chyba::Format("SentencePiece: poškodené pravidlá normalizácie".into());
    let hlavicka: [u8; 4] = blob
        .get(..4)
        .ok_or_else(chyba)?
        .try_into()
        .map_err(|_| chyba())?;
    let velkost = u32::from_le_bytes(hlavicka) as usize;
    if !velkost.is_multiple_of(4) || velkost > blob.len() - 4 {
        return Err(chyba());
    }
    let trie = blob[4..4 + velkost]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&b| u32::from_le_bytes(b))
        .collect();
    Ok((trie, blob[4 + velkost..].to_vec()))
}
