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

/// Odtlačok textu aj časov titulkov, ako budú uložené v .srt.
pub fn odtlacok_casov(t: &[Titulok]) -> String {
    let mut h = Sha256::new();
    for x in crate::media::srt::z_vtt(&crate::media::srt::na_srt(t)) {
        h.update(format!("{} {}", x.od, x.do_));
        for slovo in x.text.split_whitespace() {
            h.update(b" ");
            h.update(slovo.as_bytes());
        }
        h.update(b"\n");
    }
    hex(&h.finalize()[..16])
}

/// Odtlačok presného obsahu súboru.
pub fn odtlacok_bajtov(d: &[u8]) -> String {
    hex(&Sha256::digest(d)[..16])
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

/// Zapíše záznam priečinka na disk, aby premenovanie súboru v ňom prežilo výpadok prúdu (Windows
/// to pri NTFS robí sám).
pub fn sync_priecinok(subor: &Path) {
    #[cfg(unix)]
    if let Some(d) = subor.parent() {
        let d = if d.as_os_str().is_empty() {
            Path::new(".")
        } else {
            d
        };
        let _ = std::fs::File::open(d).and_then(|f| f.sync_all());
    }
    #[cfg(not(unix))]
    let _ = subor;
}

/// Zapíše súbor tak, aby po návrate prežil výpadok prúdu (nikdy nevznikne polovičný).
pub fn zapis_trvalo(cesta: &Path, data: &[u8]) -> io::Result<()> {
    use std::io::Write;
    if let Some(d) = cesta.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = cesta.with_extension("tmp");
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(data)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, cesta)?;
    sync_priecinok(cesta);
    Ok(())
}

/// Ako [`zapis_json`], ale prežije aj výpadok prúdu – pred každým nahradením súboru človeka.
pub fn zapis_json_trvalo<T: Serialize>(cesta: &Path, x: &T) -> io::Result<()> {
    zapis_trvalo(
        cesta,
        &serde_json::to_vec_pretty(x).map_err(io::Error::other)?,
    )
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

/// Štítok .srt súboru – len keď sedí text aj časy (prečasovaný súbor je práca človeka).
pub fn najdi_srt(p: &Path) -> Option<Stitok> {
    let t = std::fs::read_to_string(p).ok()?;
    let t = crate::media::srt::z_vtt(t.trim_start_matches('\u{feff}'));
    najdi(&t).filter(|s| s.casy.is_empty() || s.casy == odtlacok_casov(&t))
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
    /// odtlačok videa (veľkosť, čas a zoznam stôp)
    #[serde(default)]
    video: String,
    /// jazyk → štítok, ktorým by bol preklad označený
    stitky: BTreeMap<String, Stitok>,
}

fn cesta_overeneho(video: &Path) -> PathBuf {
    let h = Sha256::digest(video.to_string_lossy().as_bytes());
    koren()
        .join("overene")
        .join(format!("{}.json", hex(&h[..16])))
}

/// Zapamätá, že preklad videa je rovnaký, aký by urobil prekladač zo štítku. `odtlacok` videa
/// obsahuje aj zoznam stôp – výmena titulkov čas súboru nemení.
pub fn zapis_overene(video: &Path, odtlacok: &str, jazyk: &str, s: &Stitok) {
    let c = cesta_overeneho(video);
    let mut o: Overene = citaj_json(&c)
        .filter(|o: &Overene| o.video == odtlacok)
        .unwrap_or_default();
    o.video = odtlacok.to_string();
    o.stitky.insert(jazyk.to_string(), s.clone());
    let _ = zapis_json(&c, &o);
}

/// Štítky overených prekladov videa (len kým sa súbor nezmenil).
pub fn overene(video: &Path, odtlacok: &str) -> BTreeMap<String, Stitok> {
    citaj_json(&cesta_overeneho(video))
        .filter(|o: &Overene| !odtlacok.is_empty() && o.video == odtlacok)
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

/// Odložené .srt vedľa videa, ktoré sa vymenilo spolu so stopou.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KopiaSrt {
    /// meno súboru vedľa videa
    pub meno: String,
    /// presná kópia pôvodného obsahu v priečinku záznamu
    pub subor: String,
    /// odtlačok obsahu, ktorý je vedľa videa po výmene
    pub novy_obsah: String,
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
    /// odtlačok presného obsahu nového .srt (keď je preklad vedľa videa)
    #[serde(default)]
    pub novy_obsah: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kopie: Vec<KopiaSrt>,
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
    /// odtlačok titulkov originálu – rovnaké meno aj preklad môže mať iné video
    #[serde(default)]
    pub original: String,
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
    zapis_json_trvalo(&priecinok_odlozenych(&o.id).join("zaznam.json"), o)
}

pub fn zmaz_odlozene(id: &str) {
    if platne_id(id) {
        let _ = std::fs::remove_dir_all(priecinok_odlozenych(id));
    }
}

/// Všetky záznamy, najnovšie prvé (či k videu patrí, povie až jeho štítok).
pub fn odlozene() -> Vec<Odlozene> {
    let mut out: Vec<Odlozene> = std::fs::read_dir(priecinok_predoslych())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| citaj_json::<Odlozene>(&e.path().join("zaznam.json")))
        .collect();
    out.sort_by(|a, b| b.cas.total_cmp(&a.cas));
    out
}

pub fn nacitaj_odlozene(id: &str) -> Option<Odlozene> {
    platne_id(id)
        .then(|| citaj_json(&priecinok_odlozenych(id).join("zaznam.json")))
        .flatten()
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
    fn odtlacok_casov_spozna_precasovane_titulky() {
        let a = t(&[(0, "Dobrý deň,\nako sa máš?"), (1000, "Dobre.")]);
        let mut b = a.clone();
        b[0].text = "Dobrý deň, ako sa máš?".into();
        assert_eq!(odtlacok_casov(&a), odtlacok_casov(&b), "zalomenie nevadí");
        b[1].od += 40;
        assert_ne!(odtlacok_casov(&a), odtlacok_casov(&b));
        assert_eq!(odtlacok_ulozenych(&a), odtlacok_ulozenych(&b));
    }

    #[test]
    fn id_zaznamu_nie_je_cesta() {
        assert!(nacitaj_odlozene("../x").is_none());
        assert!(uloz_odlozene(&Odlozene {
            id: "../x".into(),
            ..Default::default()
        })
        .is_err());
    }
}
