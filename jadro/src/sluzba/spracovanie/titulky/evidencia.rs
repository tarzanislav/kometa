//! Evidencia prekladov Komety v `~/.kometa/preklad/`:
//!
//! - `evidencia/` – kópia štítku každého prekladu ([`Stitok`]) podľa **odtlačku textu** titulkov.
//!   Vďaka nej sa spozná aj .srt vedľa videa (štítok nemá kam zapísať) – premenovaný či presunutý –
//!   a zároveň sa spozná, že titulky niekto upravil (odtlačok nesedí = pôvod je neznámy).
//! - `originaly/` – titulky originálu videí, do ktorých sa nevkladali („Originál“ nebol zvolený): bez
//!   nich by sa video už nikdy nedalo preložiť znova.
//! - `overene/` – video, pri ktorom nový preklad vyšiel rovnaký ako starý: súbor sa nemenil, len sa
//!   vie, že je preložený novým prekladačom.
//! - `predosle/` – preklady odložené pri výmene (.srt) a záznam, z ktorého sa dajú vrátiť.
//!
//! Nikdy nič neposiela von; zmazanie priečinka neublíži videám (len sa zabudne, čo tu bolo).

use super::povod::Stitok;
use crate::media::srt::Titulok;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// `~/.kometa/preklad`
fn koren() -> PathBuf {
    crate::sluzba::nastavenia::priecinok_nastaveni().join("preklad")
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Odtlačok textu titulkov: slová v poradí, bez časov a zalomenia – nezmení ho prebalenie MKV ↔ MP4
/// ani iné delenie na riadky, zmení ho každá oprava textu.
pub fn odtlacok_textu(t: &[Titulok]) -> String {
    let mut h = Sha256::new();
    for slovo in t.iter().flat_map(|t| t.text.split_whitespace()) {
        h.update(slovo.as_bytes());
        h.update(b" ");
    }
    hex(&h.finalize()[..16])
}

/// Odtlačok titulkov, aký budú mať po uložení ako .srt a vložení do videa (čítač .srt vynechá
/// značky a zopakované riadky).
pub fn odtlacok_ulozenych(t: &[Titulok]) -> String {
    odtlacok_textu(&crate::media::srt::z_vtt(&crate::media::srt::na_srt(t)))
}

/// Zapíše JSON cez dočasný súbor (nikdy nevznikne polovičný).
pub fn zapis_json<T: Serialize>(cesta: &Path, x: &T) -> io::Result<()> {
    if let Some(d) = cesta.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = cesta.with_extension("tmp");
    std::fs::write(
        &tmp,
        serde_json::to_vec_pretty(x).map_err(io::Error::other)?,
    )?;
    std::fs::rename(&tmp, cesta)
}

fn citaj_json<T: for<'a> Deserialize<'a>>(cesta: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(cesta).ok()?).ok()
}

// ---------------------------------------------------------------------------------------------
// Štítky podľa textu
// ---------------------------------------------------------------------------------------------

fn cesta_stitku(odtlacok: &str) -> PathBuf {
    koren()
        .join("evidencia")
        .join(odtlacok.get(..2).unwrap_or("00"))
        .join(format!("{odtlacok}.json"))
}

/// Zapíše kópiu štítku (chyba zápisu preklad nezastaví – štítok je aj vo videu).
pub fn zapis(s: &Stitok) {
    if !s.text.is_empty() {
        let _ = zapis_json(&cesta_stitku(&s.text), s);
    }
}

/// Zapíše kópie štítkov získaných stôp (tých, ktoré sú strojovým prekladom) a odloží titulky
/// originálu, keď medzi stopami nie sú.
pub fn zapis_ziskane(z: &super::ziskaj::Ziskane) {
    if let Some(t) = &z.podklad {
        odloz_original(t);
    }
    z.stopy
        .iter()
        .filter_map(|s| Stitok::z_textu(s.znacka.as_deref()?))
        .for_each(|s| zapis(&s));
}

/// Štítok titulkov podľa ich textu (titulky, ktoré Kometa nepozná alebo ich niekto upravil: None).
pub fn najdi(t: &[Titulok]) -> Option<Stitok> {
    if t.is_empty() {
        return None;
    }
    citaj_json(&cesta_stitku(&odtlacok_textu(t)))
}

/// Štítok .srt súboru podľa textu.
pub fn najdi_srt(p: &Path) -> Option<Stitok> {
    let t = std::fs::read_to_string(p).ok()?;
    najdi(&crate::media::srt::z_vtt(t.trim_start_matches('\u{feff}')))
}

/// Odloží titulky originálu, ktoré nebudú vo videu ani vedľa neho; vráti ich odtlačok.
pub fn odloz_original(t: &[Titulok]) -> String {
    let h = odtlacok_textu(t);
    let c = koren().join("originaly").join(format!("{h}.srt"));
    if !c.exists() {
        let _ = std::fs::create_dir_all(c.parent().unwrap_or(&c));
        let _ = std::fs::write(&c, crate::media::srt::na_srt(t));
    }
    h
}

/// Odložené titulky originálu podľa odtlačku.
pub fn original(odtlacok: &str) -> Option<Vec<Titulok>> {
    if !platne_id(odtlacok) {
        return None;
    }
    let c = koren().join("originaly").join(format!("{odtlacok}.srt"));
    let t = crate::media::srt::z_vtt(&std::fs::read_to_string(c).ok()?);
    (!t.is_empty()).then_some(t)
}

// ---------------------------------------------------------------------------------------------
// Overené videá (nový preklad bol rovnaký)
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Overene {
    velkost: u64,
    zmenene_ms: u64,
    /// jazyk → štítok, ktorým by bol preklad označený
    stitky: BTreeMap<String, Stitok>,
}

fn cesta_overeneho(video: &Path) -> PathBuf {
    let h = Sha256::digest(video.to_string_lossy().as_bytes());
    koren()
        .join("overene")
        .join(format!("{}.json", hex(&h[..16])))
}

/// Zapamätá, že preklad videa je rovnaký, aký by urobil prekladač zo štítku.
pub fn zapis_overene(video: &Path, (velkost, zmenene_ms): (u64, u64), jazyk: &str, s: &Stitok) {
    let c = cesta_overeneho(video);
    let mut o: Overene = citaj_json(&c)
        .filter(|o: &Overene| (o.velkost, o.zmenene_ms) == (velkost, zmenene_ms))
        .unwrap_or_default();
    (o.velkost, o.zmenene_ms) = (velkost, zmenene_ms);
    o.stitky.insert(jazyk.to_string(), s.clone());
    let _ = zapis_json(&c, &o);
}

/// Štítky overených prekladov videa (len kým sa súbor nezmenil).
pub fn overene(video: &Path, odtlacok: (u64, u64)) -> BTreeMap<String, Stitok> {
    citaj_json(&cesta_overeneho(video))
        .filter(|o: &Overene| (o.velkost, o.zmenene_ms) == odtlacok)
        .map(|o| o.stitky)
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------
// Odložené (predošlé) preklady
// ---------------------------------------------------------------------------------------------

/// Kde preklad je: stopa vo videu alebo .srt vedľa neho.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Miesto {
    /// index stopy v súbore (podľa čítača)
    Stopa(usize),
    /// meno .srt vedľa videa
    Srt(String),
}

/// Jeden odložený preklad.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OdlozenyPreklad {
    /// kód jazyka („cs“)
    pub jazyk: String,
    pub miesto: Miesto,
    /// meno .srt v priečinku záznamu
    pub subor: String,
    /// štítok odloženého prekladu, ako bol vo videu (prázdny = stopa štítok nemala)
    #[serde(default)]
    pub znacka: String,
    /// „iris“ / „youtube“ a jazyk zdroja (podľa nich sa po vrátení poskladá názov stopy)
    #[serde(default)]
    pub druh: String,
    #[serde(default)]
    pub z: String,
    /// popis pre človeka („IRIS 0.6.2 · rýchly“)
    #[serde(default)]
    pub popis: String,
    /// odtlačok textu, ktorý je vo videu po výmene (vráti sa len, keď tam stále je)
    #[serde(default)]
    pub novy_text: String,
}

/// Záznam jednej výmeny.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Odlozene {
    pub id: String,
    pub video: String,
    /// veľkosť a čas zmeny videa po výmene (0 = výmena sa nedokončila)
    #[serde(default)]
    pub velkost: u64,
    #[serde(default)]
    pub zmenene_ms: u64,
    pub kedy: String,
    /// sekundy od 1970 (poradie)
    #[serde(default)]
    pub cas: f64,
    pub preklady: Vec<OdlozenyPreklad>,
}

pub fn priecinok_predoslych() -> PathBuf {
    koren().join("predosle")
}

/// Id záznamu je meno priečinka – nikdy nie cesta.
fn platne_id(id: &str) -> bool {
    !id.is_empty() && !id.contains(['/', '\\', '.'])
}

/// Priečinok jedného záznamu.
pub fn priecinok_odlozenych(id: &str) -> PathBuf {
    priecinok_predoslych().join(id)
}

pub fn uloz_odlozene(o: &Odlozene) -> io::Result<()> {
    if !platne_id(&o.id) {
        return Err(io::Error::other("neplatné id záznamu výmeny"));
    }
    zapis_json(&priecinok_odlozenych(&o.id).join("zaznam.json"), o)
}

pub fn zmaz_odlozene(id: &str) {
    if platne_id(id) {
        let _ = std::fs::remove_dir_all(priecinok_odlozenych(id));
    }
}

/// Dokončené záznamy, najnovšie prvé.
pub fn odlozene() -> Vec<Odlozene> {
    let mut out: Vec<Odlozene> = std::fs::read_dir(priecinok_predoslych())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| citaj_json(&e.path().join("zaznam.json")))
        .filter(|o: &Odlozene| o.velkost > 0)
        .collect();
    out.sort_by(|a, b| b.cas.total_cmp(&a.cas));
    out
}

pub fn nacitaj_odlozene(id: &str) -> Option<Odlozene> {
    platne_id(id)
        .then(|| citaj_json(&priecinok_odlozenych(id).join("zaznam.json")))
        .flatten()
}

/// Posledný odložený preklad videa: rovnaká cesta, inak (súbor sa presunul) rovnaké meno, veľkosť
/// a čas zmeny.
pub fn pre_video<'a>(
    zoznam: &'a [Odlozene],
    video: &Path,
    odtlacok: (u64, u64),
) -> Option<&'a Odlozene> {
    let sediace = || {
        zoznam
            .iter()
            .filter(move |o| (o.velkost, o.zmenene_ms) == odtlacok)
    };
    sediace()
        .find(|o| Path::new(&o.video) == video)
        .or_else(|| sediace().find(|o| Path::new(&o.video).file_name() == video.file_name()))
}

#[cfg(test)]
mod testy {
    use super::*;

    fn t(v: &[(i64, &str)]) -> Vec<Titulok> {
        v.iter()
            .map(|(od, x)| Titulok {
                od: *od,
                do_: od + 900,
                text: x.to_string(),
            })
            .collect()
    }

    #[test]
    fn odtlacok_je_o_texte_nie_o_casoch_a_riadkoch() {
        let a = odtlacok_textu(&t(&[(0, "Dobrý deň,\nako sa máš?"), (1000, "Dobre.")]));
        assert_eq!(
            a,
            odtlacok_textu(&t(&[(3, "Dobrý deň, ako sa máš?"), (999, " Dobre. ")]))
        );
        assert_ne!(
            a,
            odtlacok_textu(&t(&[(0, "Dobrý deň, ako sa máte?"), (1000, "Dobre.")]))
        );
        assert_ne!(
            odtlacok_textu(&t(&[(0, "ab c")])),
            odtlacok_textu(&t(&[(0, "a bc")]))
        );
        assert_eq!(a.len(), 32);
    }

    #[test]
    fn odlozeny_preklad_podla_cesty_aj_po_presune() {
        let o = |id: &str, video: &str, velkost| Odlozene {
            id: id.into(),
            video: video.into(),
            velkost,
            zmenene_ms: 7,
            ..Default::default()
        };
        let z = vec![o("a", "/x/Film.mkv", 10), o("b", "/y/Film.mkv", 10)];
        let id = |p: &str, v| pre_video(&z, Path::new(p), (v, 7)).map(|o| o.id.as_str());
        assert_eq!(id("/y/Film.mkv", 10), Some("b"));
        assert_eq!(id("/inde/Film.mkv", 10), Some("a"), "presunutý súbor");
        assert_eq!(id("/x/Film.mkv", 11), None, "súbor sa zmenil");
        assert_eq!(id("/x/Iny.mkv", 10), None);
        assert!(nacitaj_odlozene("../x").is_none());
        assert!(uloz_odlozene(&o("../x", "", 1)).is_err());
    }
}
