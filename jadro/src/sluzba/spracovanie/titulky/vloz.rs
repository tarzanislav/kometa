//! Titulky do súboru: vloženie stôp do hotového MKV/MP4 (prebalenie vlastným spájaním jadra –
//! nič sa neprekóduje) alebo uloženie .srt vedľa neho. Tu je aj jediné pravidlo, ktoré titulky
//! sa zapnú ako predvolené ([`predvolene_titulky`]).
//!
//! Nezávisí od frontu ani od údajov yt-dlp: dostane cestu k súboru, nové stopy a doplnky (údaje
//! o videu, kapitoly, obrázok), ktoré sa do súboru zapíšu znova.
//!
//! **Poistka pre cudzie súbory:** čítač kontajnera stopy s kodekom, ktorý nepozná (DTS, TrueHD,
//! PGS, ASS…), ticho vynechá – prebalenie by ich zahodilo a kontrola počtu stôp by to neodhalila.
//! Keď súbor takú stopu má, titulky sa do neho nevkladajú, ale uložia sa vedľa ako .srt
//! a výsledok povie prečo.

use super::ziskaj::Stopa;
use crate::chyba::{Chyba, Vysledok};
use crate::jazyk::{iso639_1 as dvojpismenovy, NASE};
use crate::media::spajac::PrepisStopy;
use crate::media::{Doplnky, Druh, InfoStopy};
use crate::sluzba::titulky;
use crate::spajanie::{self, Vstup};
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

/// Ktoré titulky sa zapnú ako predvolené (index do `titulky`), alebo žiadne.
///
/// `zvuk` = jazyk predvolenej (prvej) zvukovej stopy, `orig` = pôvodný jazyk videa (ak je známy),
/// `titulky` = (jazyk, sú v pôvodnom jazyku) v poradí stôp. Do úvahy prichádzajú len prvé titulky:
/// - nie, keď sú prvé titulky v jazyku zvuku alebo keď sú titulky v jazyku zvuku (nie originálu),
/// - nie, keď je zvuk **dabing** (známy originál v inom jazyku) v jazyku, ktorému divák rozumie
///   (CZ, SK, EN) – napr. český dabing ruského videa,
/// - nie, keď je zvuk dabing a prvé titulky sú v pôvodnom jazyku (pri dabingu sa titulky
///   originálu nezapínajú),
/// - inak áno: zvuk je originál (napr. ruský alebo anglický) alebo jazyk, ktorému divák nerozumie.
pub fn predvolene_titulky(
    zvuk: &str,
    orig: Option<&str>,
    titulky: &[(String, bool)],
) -> Option<usize> {
    let prve = titulky.first()?;
    if prve.0 == zvuk || titulky.iter().any(|(j, o)| !o && j == zvuk) {
        return None;
    }
    let dabing = !zvuk.is_empty() && orig.is_some_and(|o| !o.is_empty() && o != zvuk);
    if dabing && (NASE.contains(&zvuk) || prve.1) {
        return None;
    }
    Some(0)
}

/// Stopa titulkov ako vstup spájania (jazyk, názov podľa pôvodu, rola originálu).
pub fn vstup(s: &Stopa, predvolena: bool) -> Vstup {
    Vstup {
        cesta: s.cesta.clone(),
        druh: "titulky".into(),
        jazyk: Some(s.kod.clone()),
        nazov: Some(titulky::nazov_stopy(&s.kod, s.povod, s.original)),
        povodny: s.original.then_some(true),
        predvolena,
        prepis: vec![],
        znacka: s.znacka.clone(),
    }
}

/// Voľný názov súboru: „meno.cs.srt“, inak „meno.cs (2).srt“…
pub fn jedinecna(p: PathBuf) -> PathBuf {
    if !p.exists() {
        return p;
    }
    let kmen = p
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let pr = p
        .extension()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    (2..)
        .map(|i| p.with_file_name(format!("{kmen} ({i}).{pr}")))
        .find(|c| !c.exists())
        .unwrap_or(p)
}

/// Čo robiť, keď .srt vedľa videa už existuje.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Existujuce {
    /// uložiť pod voľným menom („meno.cs (2).srt“)
    Vedla,
    /// nechať pôvodný súbor, nové neukladať
    Nechat,
}

/// Uloží titulky vedľa videa ako „meno videa.kód.srt“; vráti uložené súbory.
pub async fn uloz_vedla(video: &Path, stopy: &[Stopa], existujuce: Existujuce) -> Vec<PathBuf> {
    let kmen = video
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut out = vec![];
    for s in stopy {
        let c = video.with_file_name(format!("{kmen}.{}.srt", crate::jazyk::zaklad(&s.kod)));
        let c = match existujuce {
            Existujuce::Vedla => jedinecna(c),
            Existujuce::Nechat if c.exists() => continue,
            Existujuce::Nechat => c,
        };
        if tokio::fs::copy(&s.cesta, &c).await.is_ok() {
            out.push(c);
        }
    }
    out
}

/// Stopy hotového súboru: tie, ktoré čítač pozná, a počet ostatných (tie by prebalenie zahodilo).
#[derive(Clone, Debug, Default)]
pub struct StopySuboru {
    pub stopy: Vec<InfoStopy>,
    pub nezname: usize,
}

impl StopySuboru {
    /// Jazyky (ISO 639-1) stôp daného druhu v poradí, bez opakovaní.
    pub fn jazyky(&self, druh: Druh) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for j in self.stopy.iter().filter(|s| s.druh() == druh).map(jazyk) {
            if !j.is_empty() && !out.contains(&j) {
                out.push(j);
            }
        }
        out
    }
}

fn jazyk(i: &InfoStopy) -> String {
    i.jazyk.as_deref().map(dvojpismenovy).unwrap_or_default()
}

/// Prečíta stopy súboru (len hlavičku).
pub async fn stopy_suboru(cesta: &Path) -> Vysledok<StopySuboru> {
    let c = cesta.to_path_buf();
    tokio::task::spawn_blocking(move || {
        crate::media::otvor(&c).map(|c| StopySuboru {
            stopy: c.stopy().to_vec(),
            nezname: c.nezname_stopy(),
        })
    })
    .await
    .map_err(|e| Chyba::Ine(format!("čítanie súboru sa prerušilo: {e}")))?
}

/// Titulky zo stopy `index` hotového súboru (MKV S_TEXT/UTF8, MP4 tx3g, SRT). Číta celý súbor –
/// volaj mimo vlákien async.
pub fn titulky_zo_stopy(cesta: &Path, index: usize) -> Vysledok<Vec<crate::media::srt::Titulok>> {
    use crate::media::srt::Titulok;
    let mut c = crate::media::otvor(cesta)?;
    if c.stopy().get(index).map(|s| s.druh()) != Some(Druh::Titulky) {
        return Err(Chyba::Format("stopa nie sú titulky".into()));
    }
    let mut out = vec![];
    while let Some(v) = c.dalsia()? {
        if v.stopa != index {
            continue;
        }
        let text = String::from_utf8_lossy(&v.data).trim().to_string();
        if text.is_empty() {
            continue;
        }
        let od = v.pts.max(0) / 1_000_000;
        out.push(Titulok {
            od,
            do_: od + (v.trvanie.max(0) / 1_000_000).max(1),
            text,
        });
    }
    out.sort_by_key(|t| t.od);
    Ok(out)
}

/// Stratil by súbor prebalením niečo, čo Kometa nevie preniesť (kapitoly, prílohy a obrázok MKV;
/// kapitoly, obrázok a údaje MP4)? Pri súboroch odinakiaľ (údaje o videu Kometa nepozná) sa vtedy
/// titulky nevkladajú, ale uložia vedľa ako .srt. Vráti dôvod pre človeka.
pub fn straty_pri_prebaleni(cesta: &Path) -> Option<String> {
    let pripona = cesta
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let co = match pripona.as_str() {
        "mkv" | "mka" => mkv_kapitoly_prilohy(cesta),
        "mp4" | "m4a" | "m4v" => crate::media::mp4::prehlad(cesta).ok().and_then(|p| {
            let mut co = vec![];
            if !p.kapitoly.is_empty() || p.kapitolova_stopa {
                co.push("kapitoly");
            }
            if p.obal.is_some() {
                co.push("obrázok");
            }
            if p.udaje.keys().any(|k| k != "©too") {
                co.push("údaje o videu");
            }
            (!co.is_empty()).then(|| co.join(", "))
        }),
        _ => None,
    }?;
    Some(format!(
        "súbor má {co}, ktoré by sa vložením titulkov stratili – titulky sú vedľa ako .srt, súbor ostal bez zmeny"
    ))
}

/// MKV: kapitoly alebo prílohy (obrázok) v segmente – priamo alebo podľa SeekHead.
fn mkv_kapitoly_prilohy(cesta: &Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    const SEGMENT: u64 = 0x1853_8067;
    const SEEKHEAD: u64 = 0x114D_9B74;
    const KAPITOLY: u64 = 0x1043_A770;
    const PRILOHY: u64 = 0x1941_A469;
    const ZHLUK: u64 = 0x1F43_B675;
    let mut f = std::fs::File::open(cesta).ok()?;
    let dlzka = f.metadata().ok()?.len();
    // vint: (hodnota, dĺžka); pri ID sa značka nechá
    fn vint(f: &mut std::fs::File, id: bool) -> Option<(u64, u8)> {
        let mut b = [0u8; 1];
        f.read_exact(&mut b).ok()?;
        let n = b[0].leading_zeros() as u8 + 1;
        if n > 8 {
            return None;
        }
        let mut x = if id {
            b[0] as u64
        } else {
            (b[0] as u64) & (0xFF >> n)
        };
        let mut neznama = x == (0xFF >> n) as u64 && !id;
        for _ in 1..n {
            f.read_exact(&mut b).ok()?;
            x = (x << 8) | b[0] as u64;
            neznama &= b[0] == 0xFF;
        }
        Some((if neznama { u64::MAX } else { x }, n))
    }
    // hlavička EBML
    let (id, _) = vint(&mut f, true)?;
    if id != 0x1A45_DFA3 {
        return None;
    }
    let (n, _) = vint(&mut f, false)?;
    f.seek(SeekFrom::Current(n as i64)).ok()?;
    let (id, _) = vint(&mut f, true)?;
    if id != SEGMENT {
        return None;
    }
    let (n, _) = vint(&mut f, false)?;
    let start = f.stream_position().ok()?;
    let koniec = if n == u64::MAX {
        dlzka
    } else {
        (start + n).min(dlzka)
    };
    let mut co: Vec<&str> = vec![];
    let pridaj = |x: &'static str, co: &mut Vec<&str>| {
        if !co.contains(&x) {
            co.push(x);
        }
    };
    let mut poz = start;
    while poz + 2 < koniec {
        f.seek(SeekFrom::Start(poz)).ok()?;
        let Some((id, _)) = vint(&mut f, true) else {
            break;
        };
        let Some((n, _)) = vint(&mut f, false) else {
            break;
        };
        let obsah = f.stream_position().ok()?;
        match id {
            KAPITOLY => pridaj("kapitoly", &mut co),
            PRILOHY => pridaj("prílohy (obrázok)", &mut co),
            SEEKHEAD if n < 1 << 16 => {
                let mut b = vec![0u8; n as usize];
                if f.read_exact(&mut b).is_ok() {
                    // SeekID (0x53AB) s ID kapitol alebo príloh
                    for w in b.windows(7) {
                        if w[0] == 0x53 && w[1] == 0xAB && w[2] == 0x84 {
                            let x = u32::from_be_bytes([w[3], w[4], w[5], w[6]]) as u64;
                            if x == KAPITOLY {
                                pridaj("kapitoly", &mut co);
                            } else if x == PRILOHY {
                                pridaj("prílohy (obrázok)", &mut co);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        if n == u64::MAX || id == ZHLUK && n == u64::MAX {
            break;
        }
        poz = obsah.saturating_add(n);
    }
    (!co.is_empty()).then(|| co.join(", "))
}

/// Ako titulky skončili.
#[derive(Clone, Debug, PartialEq)]
pub enum Vlozenie {
    /// vložené do súboru (a prípadne aj vedľa, keď sa to chcelo)
    DoSuboru,
    /// do súboru sa nevložili, sú vedľa ako .srt – dôvod pre človeka
    Vedla(String),
}

/// Súbor, do ktorého sa titulky dajú vložiť bez straty: MKV/MP4 (aj len zvuk) a len stopy,
/// ktoré čítač pozná. Inak dôvod, prečo nie.
pub fn da_sa_vlozit(cesta: &Path, stopy: &StopySuboru) -> Result<(), String> {
    let pripona = cesta
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !matches!(pripona.as_str(), "mkv" | "mp4" | "mka" | "m4a") {
        return Err(format!(
            "do súboru .{pripona} sa titulky nevkladajú – sú uložené vedľa ako .srt"
        ));
    }
    if stopy.nezname > 0 {
        return Err(format!(
            "súbor má stopy, ktoré Kometa nevie skopírovať ({}, napr. DTS, TrueHD, PGS, ASS) – \
             titulky sú uložené vedľa ako .srt, súbor ostal bez zmeny",
            stopy.nezname
        ));
    }
    Ok(())
}

/// Vloží nové titulky do hotového súboru (za ostatné titulky; ostatné stopy sa skopírujú) alebo,
/// keď sa to nedá bez straty, uloží ich vedľa ako .srt. `aj_srt` = titulky aj vedľa videa
/// (existujúce .srt sa neprepíšu). `orig` = pôvodný jazyk videa, `doplnky` = údaje o videu,
/// kapitoly a obrázok, ktoré sa do súboru zapíšu.
pub async fn vloz(
    cesta: &Path,
    povodne: &StopySuboru,
    nove: &[Stopa],
    orig: Option<&str>,
    doplnky: &Doplnky,
    aj_srt: bool,
) -> Vysledok<Vlozenie> {
    if let Err(dovod) = da_sa_vlozit(cesta, povodne) {
        uloz_vedla(cesta, nove, Existujuce::Nechat).await;
        return Ok(Vlozenie::Vedla(dovod));
    }
    prebal(cesta, &povodne.stopy, nove, orig, doplnky).await?;
    if aj_srt {
        uloz_vedla(cesta, nove, Existujuce::Nechat).await;
    }
    Ok(Vlozenie::DoSuboru)
}

/// Výmena jednej stopy titulkov za novú na tom istom mieste.
#[derive(Clone, Debug)]
pub struct Vymena {
    /// index stopy v súbore podľa [`stopy_suboru`]
    pub stopa: usize,
    pub nova: Stopa,
}

/// Vymení stopy titulkov za nové – každá nová príde na miesto starej; ostatné stopy (aj ich
/// značky), kapitoly, obrázok a údaje ostanú a predvolené titulky sa prepočítajú
/// ([`predvolene_titulky`]). Keď sa niečo nedá preniesť, kontrola nesedí alebo príde zrušenie,
/// pôvodný súbor ostane bez zmeny a vráti sa [`Vlozenie::Vedla`] s dôvodom – .srt sa neukladá.
/// Neplatný index alebo stopa, ktorá nie je titulkami, je chyba.
pub async fn vymen(
    cesta: &Path,
    vymeny: &[Vymena],
    _zrus: &CancellationToken,
) -> Vysledok<Vlozenie> {
    let povodne = stopy_suboru(cesta).await?;
    for v in vymeny {
        if povodne.stopy.get(v.stopa).map(|s| s.druh()) != Some(Druh::Titulky) {
            return Err(Chyba::Format(format!(
                "stopa {} súboru nie sú titulky",
                v.stopa
            )));
        }
    }
    // TODO 2.8.1: samotná výmena príde ďalším commitom tejto vetvy; dovtedy sa súbor nemení
    Ok(Vlozenie::Vedla(
        "výmena titulkov v súbore ešte nie je hotová".into(),
    ))
}

/// Prebalí súbor s novými titulkami (všetky pôvodné stopy sa skopírujú) cez dočasný súbor, ktorý
/// sa po zápise skontroluje a až potom nahradí pôvodný (meno ostane).
async fn prebal(
    cesta: &Path,
    povodne: &[InfoStopy],
    nove: &[Stopa],
    orig: Option<&str>,
    doplnky: &Doplnky,
) -> Vysledok<()> {
    let zvuk = povodne
        .iter()
        .find(|s| s.druh() == Druh::Zvuk)
        .map(jazyk)
        .unwrap_or_default();
    // titulky v poradí: pôvodné, potom nové; (jazyk, originál)
    let mut vsetky: Vec<(String, bool)> = povodne
        .iter()
        .filter(|s| s.druh() == Druh::Titulky)
        .map(|s| {
            let j = jazyk(s);
            let o = orig == Some(j.as_str());
            (j, o)
        })
        .collect();
    vsetky.extend(nove.iter().map(|n| (n.kod.clone(), n.original)));
    let predvolena = predvolene_titulky(&zvuk, orig, &vsetky);
    let mut prepis = vec![];
    let mut titulky = 0usize;
    for (k, s) in povodne.iter().enumerate() {
        let j = jazyk(s);
        let povodny = match (s.druh(), orig) {
            (Druh::Video, _) | (_, None) => None,
            (_, Some(o)) => Some(j == o),
        };
        let mut zapnut = false;
        if s.druh() == Druh::Titulky {
            zapnut = predvolena == Some(titulky);
            titulky += 1;
        }
        prepis.push(PrepisStopy {
            stopa: k,
            jazyk: s.jazyk.clone(),
            nazov: s.nazov.clone(),
            povodny,
            predvolena: zapnut,
            znacka: s.znacka.clone(),
        });
    }
    let mut vstupy = vec![Vstup {
        cesta: cesta.to_path_buf(),
        druh: "video+zvuk+titulky".into(),
        prepis,
        ..Default::default()
    }];
    for (i, n) in nove.iter().enumerate() {
        vstupy.push(vstup(n, predvolena == Some(titulky + i)));
    }
    let pripona = cesta
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_else(|| "mkv".into());
    let kmen = cesta
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let docasny = cesta.with_file_name(format!(".{kmen}.kometa-titulky.{pripona}"));
    let _ = tokio::fs::remove_file(&docasny).await;
    if let Err(e) = spajanie::spoj_s(&vstupy, &docasny, doplnky).await {
        let _ = tokio::fs::remove_file(&docasny).await;
        return Err(e);
    }
    // kontrola: rovnaký obraz a zvuk, titulky navyše
    let vysledne = stopy_suboru(&docasny).await;
    let pocet = |s: &[InfoStopy], d: Druh| s.iter().filter(|x| x.druh() == d).count();
    let v_poriadku = vysledne.as_ref().is_ok_and(|s| {
        let s = &s.stopy;
        pocet(s, Druh::Video) == pocet(povodne, Druh::Video)
            && pocet(s, Druh::Zvuk) == pocet(povodne, Druh::Zvuk)
            && pocet(s, Druh::Titulky) == pocet(povodne, Druh::Titulky) + nove.len()
    });
    if !v_poriadku {
        let _ = tokio::fs::remove_file(&docasny).await;
        return Err(Chyba::Format(
            "prebalený súbor nesedí – pôvodný ostal bez zmeny".into(),
        ));
    }
    tokio::fs::rename(&docasny, cesta).await?;
    Ok(())
}

#[cfg(test)]
mod testy {
    use super::*;
    use crate::sluzba::titulky::Povod;

    fn t(v: &[(&str, bool)]) -> Vec<(String, bool)> {
        v.iter().map(|(j, o)| (j.to_string(), *o)).collect()
    }

    #[test]
    fn predvolene_titulky_podla_zvuku() {
        // zvuk je originál (RU): zapnú sa prvé (české) titulky – ako doteraz
        assert_eq!(
            predvolene_titulky(
                "ru",
                Some("ru"),
                &t(&[("cs", false), ("sk", false), ("ru", true)])
            ),
            Some(0)
        );
        // anglický originál: české titulky zapnuté (originál, aj keď angličtine divák rozumie)
        assert_eq!(
            predvolene_titulky("en", Some("en"), &t(&[("cs", false), ("en", true)])),
            Some(0)
        );
        // titulky v jazyku zvuku: žiadne (ako doteraz)
        assert_eq!(
            predvolene_titulky("cs", Some("ru"), &t(&[("cs", false), ("ru", true)])),
            None
        );
        assert_eq!(
            predvolene_titulky("ru", Some("ru"), &t(&[("ru", true)])),
            None
        );
        // NOVÉ: český dabing ruského videa – ruské titulky originálu sa nezapnú (doteraz áno)
        assert_eq!(
            predvolene_titulky("cs", Some("ru"), &t(&[("ru", true)])),
            None
        );
        // NOVÉ: dabing v jazyku, ktorému divák rozumie – ani preklad do iného nášho jazyka
        assert_eq!(
            predvolene_titulky("cs", Some("ru"), &t(&[("en", false), ("ru", true)])),
            None
        );
        // dabing, ktorému divák nerozumie (nemecký): české titulky áno, titulky originálu nie
        assert_eq!(
            predvolene_titulky("de", Some("ru"), &t(&[("cs", false), ("ru", true)])),
            Some(0)
        );
        assert_eq!(
            predvolene_titulky("de", Some("ru"), &t(&[("ru", true)])),
            None
        );
        // originál neznámy: ako doteraz – zapnú sa, keď zvuk nie je v ich jazyku
        assert_eq!(
            predvolene_titulky("cs", None, &t(&[("sk", false)])),
            Some(0)
        );
        assert_eq!(predvolene_titulky("", None, &t(&[("cs", false)])), Some(0));
        assert_eq!(predvolene_titulky("cs", Some("ru"), &[]), None);
    }

    #[test]
    fn poistka_pre_cudzie_subory() {
        let ok = StopySuboru::default();
        assert!(da_sa_vlozit(Path::new("a.mkv"), &ok).is_ok());
        assert!(da_sa_vlozit(Path::new("a.M4A"), &ok).is_ok());
        assert!(da_sa_vlozit(Path::new("a.webm"), &ok)
            .unwrap_err()
            .starts_with("do súboru .webm sa titulky nevkladajú"));
        let dts = StopySuboru {
            stopy: vec![],
            nezname: 2,
        };
        assert!(da_sa_vlozit(Path::new("film.mkv"), &dts)
            .unwrap_err()
            .starts_with("súbor má stopy, ktoré Kometa nevie skopírovať (2, napr. DTS"));
    }

    #[tokio::test]
    async fn srt_vedla_videa() {
        let d = std::env::temp_dir().join(format!("kometa-vloz-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let srt = d.join("t01_cs.srt");
        std::fs::write(&srt, "1\n00:00:00,000 --> 00:00:01,000\nAhoj\n").unwrap();
        let s = Stopa {
            kod: "cs-CZ".into(),
            cesta: srt,
            povod: Povod::Autor,
            original: false,
            znacka: None,
        };
        let video = d.join("Film.mkv");
        assert_eq!(
            uloz_vedla(&video, std::slice::from_ref(&s), Existujuce::Nechat).await,
            vec![d.join("Film.cs.srt")]
        );
        assert!(
            uloz_vedla(&video, std::slice::from_ref(&s), Existujuce::Nechat)
                .await
                .is_empty(),
            "existujúci .srt sa neprepíše"
        );
        assert_eq!(
            uloz_vedla(&video, std::slice::from_ref(&s), Existujuce::Vedla).await,
            vec![d.join("Film.cs (2).srt")]
        );
        assert_eq!(vstup(&s, true).nazov.as_deref(), Some("Čeština (CZ)"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[tokio::test]
    async fn cudzi_subor_s_neznamou_stopou_ostane_bez_zmeny() {
        // MKV s titulkami ASS (čítač ich nepozná): titulky sa nevložia, ale uložia vedľa
        let d = std::env::temp_dir().join(format!("kometa-vloz-ass-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a.srt"), "1\n00:00:00,000 --> 00:00:00,500\nAhoj\n").unwrap();
        let video = d.join("Cudzí.mkv");
        let ff = std::process::Command::new("ffmpeg")
            .current_dir(&d)
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-t",
                "1",
                "-f",
                "lavfi",
            ])
            .args([
                "-i",
                "sine=frequency=440:sample_rate=48000",
                "-i",
                "a.srt",
                "-i",
                "a.srt",
            ])
            .args(["-map", "0:a", "-map", "1:s", "-map", "2:s", "-c:a", "aac"])
            .args(["-c:s:0", "srt", "-c:s:1", "ass"])
            .arg(&video)
            .status();
        if !ff.is_ok_and(|s| s.success()) {
            eprintln!("FFmpeg nie je – skúšku preskakujem");
            let _ = std::fs::remove_dir_all(&d);
            return;
        }
        let povodne = stopy_suboru(&video).await.unwrap();
        assert_eq!(povodne.nezname, 1, "ASS čítač nepozná");
        assert_eq!(povodne.stopy.len(), 2, "zvuk a titulky SRT");
        let pred = std::fs::read(&video).unwrap();
        let s = Stopa {
            kod: "sk".into(),
            cesta: d.join("a.srt"),
            povod: Povod::PrekladZdroja,
            original: false,
            znacka: None,
        };
        let r = vloz(&video, &povodne, &[s], None, &Doplnky::default(), false)
            .await
            .unwrap();
        assert!(
            matches!(&r, Vlozenie::Vedla(d) if d.starts_with("súbor má stopy, ktoré Kometa nevie skopírovať")),
            "{r:?}"
        );
        assert_eq!(
            std::fs::read(&video).unwrap(),
            pred,
            "súbor ostal bez zmeny"
        );
        assert!(d.join("Cudzí.sk.srt").is_file(), "titulky vedľa");
        let _ = std::fs::remove_dir_all(&d);
    }
}
