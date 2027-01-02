//! Titulky do súboru: vloženie alebo výmena stôp v hotovom MKV/MP4 ([`crate::media::prebal`] –
//! nič sa neprekóduje a všetko pôvodné sa prevezme bajt po bajte) alebo uloženie .srt vedľa
//! neho. Tu je aj jediné pravidlo, ktoré titulky sa zapnú ako predvolené ([`predvolene_titulky`]).
//!
//! Nezávisí od frontu ani od údajov yt-dlp: dostane cestu k súboru a nové stopy; kapitoly,
//! obrázok, údaje o videu a značky stôp si vezme z neho.
//!
//! **Poistka:** nový súbor vznikne vedľa, celý sa porovná s pôvodným a až potom ho nahradí. Keď
//! má súbor niečo, čo Kometa nevie preniesť (stopy DTS, PGS, ASS…, prílohy ako písma, vnorené
//! kapitoly – [`doplnky_suboru`]), ostane bez zmeny, titulky sa uložia vedľa ako .srt a výsledok
//! povie prečo.

use super::nahradenie;
use super::povod::{self, DruhStopy};
use super::ziskaj::Stopa;
use crate::chyba::{Chyba, Vysledok};
use crate::jazyk::{iso639_1 as dvojpismenovy, NASE};
pub use crate::media::prebal::DoplnkySuboru;
use crate::media::prebal::{self, NovaStopa, Zmeny};
use crate::media::{srt, Druh, InfoStopy};
use crate::sluzba::titulky;
use crate::spajanie::Vstup;
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

/// Ktoré titulky sa zapnú ako predvolené (index do `titulky`), alebo žiadne.
///
/// `zvuk` = jazyk predvolenej zvukovej stopy, `orig` = pôvodný jazyk videa (ak je známy),
/// `titulky` = (jazyk, sú v pôvodnom jazyku) v poradí stôp. **Samy sa smú zapnúť len titulky
/// v CZ, SK alebo EN** – cudzie nikdy, ani keď pôvodný jazyk videa nie je známy.
/// - Zvuku divák rozumie (CZ, SK, EN): zapnú sa len prvé titulky, a to keď nie je zvuk dabing
///   (známy originál v inom jazyku) a žiadne titulky nie sú prepisom zvuku (v jeho jazyku).
/// - Zvuku nerozumie (iný alebo neznámy jazyk): prvé české alebo slovenské titulky, inak
///   anglické – aj keď sú pred nimi titulky originálu alebo iné cudzie.
pub fn predvolene_titulky(
    zvuk: &str,
    orig: Option<&str>,
    titulky: &[(String, bool)],
) -> Option<usize> {
    let [cs, sk, _] = NASE;
    if !NASE.contains(&zvuk) {
        return titulky
            .iter()
            .position(|(j, _)| j == cs || j == sk)
            .or_else(|| titulky.iter().position(|(j, _)| NASE.contains(&j.as_str())));
    }
    let prve = titulky.first()?;
    if prve.0 == zvuk || titulky.iter().any(|(j, o)| !o && j == zvuk) {
        return None;
    }
    let dabing = orig.is_some_and(|o| !o.is_empty() && o != zvuk);
    (!dabing && NASE.contains(&prve.0.as_str())).then_some(0)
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
        let uz_je = s.cesta.parent() == video.parent()
            && s.cesta
                .file_name()
                .is_some_and(|m| m.to_string_lossy().starts_with(&format!("{kmen}.")));
        if uz_je {
            out.push(s.cesta.clone()); // už je vedľa videa (napr. „meno.cs (2).srt“)
            continue;
        }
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

/// Prečíta z hotového MKV/MP4 kapitoly, obrázok a údaje o videu a povie, čo sa pri prebalení
/// preniesť nedá (prázdne = prebalenie je bezo straty). Číta len hlavičky – volaj mimo vlákien
/// async.
pub fn doplnky_suboru(cesta: &Path) -> Vysledok<DoplnkySuboru> {
    prebal::citaj(cesta)
}

fn dovod_strat(d: &DoplnkySuboru) -> Option<String> {
    (!d.nepreniesie.is_empty()).then(|| {
        format!(
            "Kometa by pri vkladaní titulkov nevedela zachovať všetko ({}) – súbor ostal bez zmeny",
            d.nepreniesie.join(", ")
        )
    })
}

fn dovod_chyby(e: &Chyba) -> String {
    let t = match e {
        Chyba::Format(t) | Chyba::Nepodporovane(t) => t.clone(),
        e => e.to_string(),
    };
    format!(
        "{} – súbor ostal bez zmeny",
        t.lines().next().unwrap_or("").trim_end_matches('.')
    )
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

/// Vloží nové titulky do hotového súboru (za ostatné titulky; všetko ostatné ostane).
/// `Some(dôvod)` = nedá sa to bez straty, súbor ostal bez zmeny. `orig` = pôvodný jazyk videa, ak
/// ho súbor sám neuvádza. Chyba (napr. plný disk alebo súbor otvorený v prehrávači) = súbor
/// ostal bez zmeny a oplatí sa to skúsiť znova.
pub async fn skus_vlozit(
    cesta: &Path,
    povodne: &StopySuboru,
    nove: &[Stopa],
    orig: Option<&str>,
) -> Vysledok<Option<String>> {
    if let Err(dovod) = da_sa_vlozit(cesta, povodne) {
        return Ok(Some(dovod));
    }
    let stopy = odtlacok_stop(&povodne.stopy);
    match uprav(cesta, &stopy, vec![], nove, orig, &CancellationToken::new()).await {
        // súbor má nečakaný tvar alebo kontrola nesedí – opakovanie by nepomohlo
        Err(e @ (Chyba::Format(_) | Chyba::Nepodporovane(_))) => Ok(Some(dovod_chyby(&e))),
        r => r,
    }
}

/// Ako [`skus_vlozit`]; keď sa titulky do súboru nedostanú, uloží ich vedľa ako .srt.
/// `aj_srt` = titulky aj vedľa videa (existujúce .srt sa neprepíšu).
pub async fn vloz(
    cesta: &Path,
    povodne: &StopySuboru,
    nove: &[Stopa],
    orig: Option<&str>,
    aj_srt: bool,
) -> Vysledok<Vlozenie> {
    if let Some(dovod) = skus_vlozit(cesta, povodne, nove, orig).await? {
        uloz_vedla(cesta, nove, Existujuce::Vedla).await;
        return Ok(Vlozenie::Vedla(dovod));
    }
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
/// značky a príznaky), kapitoly, obrázok a údaje ostanú a nová stopa zdedí príznaky starej
/// (predvolená, vynútená…). Keď sa niečo nedá preniesť, kontrola nesedí, zápis zlyhá alebo príde
/// zrušenie, pôvodný súbor ostane bez zmeny a vráti sa [`Vlozenie::Vedla`] s dôvodom – .srt sa
/// neukladá. `stopy` = odtlačok stôp, ktoré volajúci čakal (iné = súbor medzitým niekto zmenil).
/// Neplatný index alebo stopa, ktorá nie je titulkami, je chyba.
pub async fn vymen(
    cesta: &Path,
    stopy: &str,
    vymeny: &[Vymena],
    zrus: &CancellationToken,
) -> Vysledok<Vlozenie> {
    let povodne = stopy_suboru(cesta).await?;
    for (k, v) in vymeny.iter().enumerate() {
        if povodne.stopy.get(v.stopa).map(|s| s.druh()) != Some(Druh::Titulky) {
            return Err(Chyba::Format(format!(
                "stopa {} súboru nie sú titulky",
                v.stopa
            )));
        }
        if vymeny[..k].iter().any(|x| x.stopa == v.stopa) {
            return Err(Chyba::Format(format!(
                "stopa {} sa má vymeniť dvakrát",
                v.stopa
            )));
        }
    }
    if vymeny.is_empty() {
        return Ok(Vlozenie::DoSuboru);
    }
    if let Err(dovod) = da_sa_vlozit(cesta, &povodne) {
        return Ok(Vlozenie::Vedla(dovod));
    }
    Ok(
        match uprav(cesta, stopy, vymeny.to_vec(), &[], None, zrus).await {
            Ok(None) => Vlozenie::DoSuboru,
            Ok(Some(dovod)) => Vlozenie::Vedla(dovod),
            Err(Chyba::Pauza) => Vlozenie::Vedla("zrušené – súbor ostal bez zmeny".into()),
            Err(e) => Vlozenie::Vedla(dovod_chyby(&e)),
        },
    )
}

/// Súbory sa prebaľujú po jednom (dva naraz by si na disku len prekážali a jeden súbor nesmú
/// meniť dve úlohy).
static PREBAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Prebalí súbor s vymenenými a novými titulkami. `stopy` = odtlačok stôp, s ktorými volajúci
/// počíta ([`odtlacok_stop`]) – keď sú iné, súbor medzitým niekto zmenil. `Ok(Some(dôvod))` = nedá sa to bez straty,
/// súbor je bez zmeny.
async fn uprav(
    cesta: &Path,
    stopy: &str,
    vymeny: Vec<Vymena>,
    nove: &[Stopa],
    orig: Option<&str>,
    zrus: &CancellationToken,
) -> Vysledok<Option<String>> {
    let _zamok = PREBAL.lock().await;
    let (cesta, nove, orig) = (cesta.to_path_buf(), nove.to_vec(), orig.map(str::to_string));
    let (zrus, stopy) = (zrus.clone(), stopy.to_string());
    tokio::task::spawn_blocking(move || {
        let zrus = || zrus.is_cancelled();
        // ani druhá spustená Kometa (napr. príkaz `kometa preloz`)
        let _zamok = nahradenie::zamkni(&zrus)?;
        uprav_blokujuco(&cesta, &stopy, &vymeny, &nove, orig.as_deref(), &zrus)
    })
    .await
    .map_err(|e| Chyba::Ine(format!("vkladanie titulkov sa prerušilo: {e}")))?
}

fn nova_stopa(s: &Stopa) -> Vysledok<NovaStopa> {
    let t = std::fs::read_to_string(&s.cesta)?;
    let titulky = srt::z_vtt(t.trim_start_matches('\u{feff}'));
    if titulky.is_empty() {
        return Err(Chyba::Format("nové titulky sú prázdne".into()));
    }
    let v = vstup(s, false);
    Ok(NovaStopa {
        jazyk: s.kod.clone(),
        nazov: v.nazov.unwrap_or_default(),
        povodna: v.povodny,
        znacka: v.znacka,
        titulky,
    })
}

/// Predvolené titulky výsledku podľa stôp súboru a zmien.
///
/// Keď sú medzi nimi titulky z dabingu, pri výbere platí poradie titulky autora → dabing → strojový
/// preklad (inak poradie stôp) a vynútené titulky sa nerátajú.
fn predvolene(
    d: &DoplnkySuboru,
    info: &[InfoStopy],
    vymeny: &[Vymena],
    nove: &[Stopa],
    orig: Option<&str>,
) -> Option<usize> {
    let kod = |s: &prebal::StopaObsahu| s.jazyk.as_deref().map(dvojpismenovy).unwrap_or_default();
    let zvuky = || d.stopy.iter().filter(|s| s.druh == Druh::Zvuk);
    let zvuk = zvuky()
        .find(|s| s.predvolena)
        .or(zvuky().next())
        .map(kod)
        .unwrap_or_default();
    // čo o pôvodnom jazyku hovorí súbor, platí viac než odhad volajúceho
    let zo_suboru = zvuky()
        .find(|s| s.povodna == Some(true))
        .map(kod)
        .filter(|k| !k.is_empty());
    let orig = zo_suboru.or(orig.map(dvojpismenovy));
    let nova = |s: &Stopa| (dvojpismenovy(&s.kod), s.original);
    let mut dolezitost: Vec<Option<u8>> = d
        .stopy
        .iter()
        .enumerate()
        .filter(|(_, s)| s.druh == Druh::Titulky)
        .map(|(i, s)| match vymeny.iter().find(|v| v.stopa == i) {
            _ if s.vynutena => None,
            Some(v) => Some(dolezitost_povodu(v.nova.povod)),
            None => Some(info.get(i).map_or(0, |x| {
                let j = x.jazyk.as_deref().map(dvojpismenovy).unwrap_or_default();
                match povod::rozpoznaj(x.nazov.as_deref().unwrap_or(""), x.znacka.as_deref(), &j) {
                    DruhStopy::Strojovy(_) => 2,
                    DruhStopy::Rec => 1,
                    DruhStopy::Original | DruhStopy::Ine => 0,
                }
            })),
        })
        .collect();
    dolezitost.extend(nove.iter().map(|s| Some(dolezitost_povodu(s.povod))));
    let mut vsetky: Vec<(String, bool)> = d
        .stopy
        .iter()
        .enumerate()
        .filter(|(_, s)| s.druh == Druh::Titulky)
        .map(|(i, s)| match vymeny.iter().find(|v| v.stopa == i) {
            Some(v) => nova(&v.nova),
            None => {
                let j = kod(s);
                let o = s.povodna.unwrap_or(orig.as_deref() == Some(j.as_str()));
                (j, o)
            }
        })
        .collect();
    vsetky.extend(nove.iter().map(nova));
    if !dolezitost.contains(&Some(1)) {
        return predvolene_titulky(&zvuk, orig.as_deref(), &vsetky);
    }
    let mut poradie: Vec<usize> = (0..vsetky.len())
        .filter(|&i| dolezitost[i].is_some())
        .collect();
    poradie.sort_by_key(|&i| dolezitost[i]);
    let zoradene: Vec<(String, bool)> = poradie.iter().map(|&i| vsetky[i].clone()).collect();
    predvolene_titulky(&zvuk, orig.as_deref(), &zoradene).map(|i| poradie[i])
}

/// Poradie pri výbere predvolených titulkov: 0 = autor a neznáme, 1 = dabing, 2 = strojový preklad.
fn dolezitost_povodu(p: titulky::Povod) -> u8 {
    use titulky::Povod;
    match p {
        Povod::Autor | Povod::Rozpoznane => 0,
        Povod::Rec => 1,
        Povod::PrekladZdroja | Povod::PrekladIris { .. } => 2,
    }
}

/// Odtlačok zoznamu stôp (kodek, jazyk, názov a značka). Zmenu titulkov ukáže, aj keď veľkosť
/// a čas súboru ostali.
pub fn odtlacok_stop(stopy: &[InfoStopy]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    for s in stopy {
        h.update(format!("{:?}\n", (s.kodek, &s.jazyk, &s.nazov, &s.znacka)));
    }
    h.finalize()[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// [`odtlacok_stop`] súboru; nečitateľný súbor = prázdny.
pub fn odtlacok_stop_suboru(cesta: &Path) -> String {
    crate::media::otvor(cesta)
        .map(|c| odtlacok_stop(c.stopy()))
        .unwrap_or_default()
}

fn uprav_blokujuco(
    cesta: &Path,
    stopy: &str,
    vymeny: &[Vymena],
    nove: &[Stopa],
    orig: Option<&str>,
    zrus: &dyn Fn() -> bool,
) -> Vysledok<Option<String>> {
    // odkaz ostane odkazom – mení sa súbor, na ktorý ukazuje
    let ciel = &nahradenie::skutocny(cesta)?;
    let vlastnosti = std::fs::metadata(ciel)?;
    let odtlacok = || -> Vysledok<_> {
        let m = std::fs::metadata(ciel)?;
        Ok((m.len(), m.modified().ok(), odtlacok_stop_suboru(ciel)))
    };
    let pred = odtlacok()?;
    if nahradenie::len_na_citanie(ciel) {
        return Ok(Some(
            "video je len na čítanie, preto sa neprepisuje – súbor ostal bez zmeny".into(),
        ));
    }
    let d = doplnky_suboru(ciel)?;
    if let Some(dovod) = dovod_strat(&d) {
        return Ok(Some(dovod));
    }
    let zmenene = || Chyba::Ine("video medzitým niekto zmenil".into());
    if !stopy.is_empty() && pred.2 != stopy {
        return Err(zmenene());
    }
    let zmeny = Zmeny {
        vymeny: vymeny
            .iter()
            .map(|v| Ok((v.stopa, nova_stopa(&v.nova)?)))
            .collect::<Vysledok<_>>()?,
        pridat: nove.iter().map(nova_stopa).collect::<Vysledok<_>>()?,
        predvolene: predvolene(&d, crate::media::otvor(ciel)?.stopy(), vymeny, nove, orig),
        ponechat_priznaky: !vymeny.is_empty(),
    };
    let potrebne = pred.0 + (32 << 20);
    if volne_miesto(ciel).is_some_and(|v| v < potrebne) {
        return Err(Chyba::Ine(format!(
            "na disku nie je dosť miesta na vloženie titulkov (treba {} MB, dočasne ešte raz toľko \
             ako video)",
            potrebne >> 20
        )));
    }
    let praca = nahradenie::Praca::zacni(ciel)?;
    prebal::zapis(ciel, praca.docasny(), &zmeny, zrus)?;
    if zrus() {
        return Err(Chyba::Pauza);
    }
    if odtlacok()? != pred {
        return Err(zmenene());
    }
    praca.nahrad(&vlastnosti)?;
    Ok(None)
}

/// Voľné miesto na disku, kde bude `cesta` (bajty); None = nedá sa zistiť.
#[cfg(unix)]
#[allow(clippy::unnecessary_cast)] // šírka polí statvfs sa v systémoch líši
pub(crate) fn volne_miesto(cesta: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let dir = cesta.parent().filter(|p| !p.as_os_str().is_empty());
    let c = std::ffi::CString::new(dir.unwrap_or(Path::new(".")).as_os_str().as_bytes()).ok()?;
    let mut s = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: cesta je ukončená nulou a statvfs pri úspechu naplní celú štruktúru
    let s = unsafe {
        if libc::statvfs(c.as_ptr(), s.as_mut_ptr()) != 0 {
            return None;
        }
        s.assume_init()
    };
    Some(s.f_bavail as u64 * s.f_frsize as u64)
}

/// Voľné miesto na disku, kde bude `cesta` (bajty); None = nedá sa zistiť.
#[cfg(windows)]
pub(crate) fn volne_miesto(cesta: &Path) -> Option<u64> {
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let dir = cesta.parent().filter(|p| !p.as_os_str().is_empty());
    let mut volne = 0u64;
    let dir = HSTRING::from(dir.unwrap_or(Path::new(".")).as_os_str());
    // SAFETY: ukazovateľ na výsledok platí počas celého volania
    unsafe { GetDiskFreeSpaceExW(&dir, Some(&mut volne), None, None) }.ok()?;
    Some(volne)
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn volne_miesto(_: &Path) -> Option<u64> {
    None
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
        // originál neznámy: naše titulky ako doteraz, cudzie nikdy
        assert_eq!(
            predvolene_titulky("cs", None, &t(&[("sk", false)])),
            Some(0)
        );
        assert_eq!(predvolene_titulky("", None, &t(&[("cs", false)])), Some(0));
        assert_eq!(predvolene_titulky("cs", None, &t(&[("ru", false)])), None);
        assert_eq!(predvolene_titulky("cs", None, &t(&[("ru", true)])), None);
        assert_eq!(predvolene_titulky("", None, &t(&[("de", false)])), None);
        assert_eq!(predvolene_titulky("und", None, &t(&[("ru", true)])), None);
        assert_eq!(predvolene_titulky("cs", Some("ru"), &[]), None);
        assert_eq!(predvolene_titulky("ru", Some("ru"), &[]), None);
    }

    #[test]
    fn predvolene_titulky_za_cudzimi() {
        // cudzí zvuk, preklad pridaný za titulky originálu: zapne sa preklad
        assert_eq!(
            predvolene_titulky("ru", Some("ru"), &t(&[("ru", true), ("cs", false)])),
            Some(1)
        );
        assert_eq!(
            predvolene_titulky(
                "ru",
                None,
                &t(&[("ru", false), ("de", false), ("sk", false)])
            ),
            Some(2)
        );
        // z našich prvé české alebo slovenské, anglické až keď iné nie sú
        assert_eq!(
            predvolene_titulky(
                "ja",
                None,
                &t(&[("en", false), ("sk", false), ("cs", false)])
            ),
            Some(1)
        );
        assert_eq!(
            predvolene_titulky("ja", None, &t(&[("ja", true), ("en", false)])),
            Some(1)
        );
        // zvuku divák rozumie: preklad za titulkami originálu sa sám nezapne
        assert_eq!(
            predvolene_titulky("en", Some("en"), &t(&[("en", true), ("cs", false)])),
            None
        );
        assert_eq!(
            predvolene_titulky("cs", None, &t(&[("ru", true), ("sk", false)])),
            None
        );
    }

    #[test]
    fn predvolene_autor_dabing_preklad() {
        use crate::media::prebal::StopaObsahu;
        let obsah = |druh, j: &str, vynutena| StopaObsahu {
            druh,
            jazyk: Some(j.into()),
            predvolena: druh == Druh::Zvuk,
            vynutena,
            povodna: None,
        };
        let info = |j: &str, nazov: &str| InfoStopy {
            kodek: crate::media::Kodek::Srt,
            konfig: vec![],
            sirka: 0,
            vyska: 0,
            frekvencia: 0,
            kanaly: 0,
            jazyk: Some(j.into()),
            nazov: Some(nazov.into()),
            znacka: None,
        };
        let iris = "Čeština – strojový preklad IRIS (z ruštiny)";
        let rec = Stopa {
            kod: "cs".into(),
            cesta: PathBuf::new(),
            povod: Povod::Rec,
            original: false,
            znacka: None,
        };
        let p = |zvuk: &str, stopy: &[(&str, &str, bool)]| {
            let mut d = DoplnkySuboru::default();
            d.stopy.push(obsah(Druh::Zvuk, zvuk, false));
            let mut i = vec![info(zvuk, "")];
            for (j, n, v) in stopy {
                d.stopy.push(obsah(Druh::Titulky, j, *v));
                i.push(info(j, n));
            }
            predvolene(&d, &i, &[], std::slice::from_ref(&rec), None)
        };
        // ruský zvuk: dabing pred strojovým prekladom, titulky autora pred dabingom
        assert_eq!(p("rus", &[("cze", iris, false)]), Some(1));
        assert_eq!(
            p("rus", &[("cze", iris, false), ("cze", "Čeština", false)]),
            Some(1)
        );
        assert_eq!(
            p("rus", &[("slo", "Slovenčina", false), ("cze", iris, false)]),
            Some(0)
        );
        // vynútené titulky sa nepočítajú a zmena ich nechá tak
        assert_eq!(p("rus", &[("cze", "Čeština", true)]), Some(1));
        // pri českom zvuku sa prepis dabingu sám nezapne
        assert_eq!(p("cze", &[("rus", "Ruština – originál", false)]), None);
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
        let r = vloz(&video, &povodne, &[s], None, false).await.unwrap();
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

    const SRT: &str = "1\n00:00:00,100 --> 00:00:00,900\nAhoj\n";

    fn stopa(d: &Path, kod: &str, original: bool, znacka: Option<&str>) -> Stopa {
        let cesta = d.join("zdroj").join(format!("{kod}.srt"));
        std::fs::create_dir_all(d.join("zdroj")).unwrap();
        std::fs::write(&cesta, SRT).unwrap();
        Stopa {
            kod: kod.into(),
            cesta,
            povod: if original {
                Povod::Autor
            } else {
                Povod::PrekladIris { z: "ru" }
            },
            original,
            znacka: znacka.map(str::to_string),
        }
    }

    /// Priečinok s videom z Komety: ruský zvuk, ruské titulky, kapitola a údaje.
    async fn film(meno: &str, pripona: &str) -> Option<(PathBuf, PathBuf)> {
        let d = std::env::temp_dir().join(format!("kometa-vloz-{meno}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let ff = std::process::Command::new("ffmpeg")
            .current_dir(&d)
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi"])
            .args([
                "-i",
                "sine=frequency=440",
                "-t",
                "1",
                "-c:a",
                "aac",
                "z.m4a",
            ])
            .status();
        if !ff.is_ok_and(|s| s.success()) {
            eprintln!("FFmpeg nie je – skúšku preskakujem");
            let _ = std::fs::remove_dir_all(&d);
            return None;
        }
        let video = d.join(format!("Film.{pripona}"));
        let zvuk = Vstup {
            cesta: d.join("z.m4a"),
            druh: "zvuk".into(),
            jazyk: Some("ru".into()),
            ..Default::default()
        };
        let ru = vstup(&stopa(&d, "ru", true, None), false);
        let doplnky = crate::media::Doplnky {
            titul: "Film".into(),
            kapitoly: vec![crate::media::Kapitola {
                od: 0,
                nazov: "Úvod".into(),
            }],
            autor: Some("Kanál".into()),
            ..Default::default()
        };
        crate::spajanie::spoj_s(&[zvuk, ru], &video, &doplnky)
            .await
            .unwrap();
        std::fs::remove_file(d.join("z.m4a")).unwrap();
        Some((d, video))
    }

    /// Mená súborov v priečinku (skryté dočasné nesmú ostať).
    fn mena(d: &Path) -> Vec<String> {
        let mut m: Vec<String> = std::fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|m| m != "zdroj")
            .collect();
        m.sort();
        m
    }

    fn predvolene_v(video: &Path) -> Vec<(String, bool)> {
        doplnky_suboru(video)
            .unwrap()
            .stopy
            .iter()
            .filter(|s| s.druh == Druh::Titulky)
            .map(|s| {
                (
                    dvojpismenovy(s.jazyk.as_deref().unwrap_or("")),
                    s.predvolena,
                )
            })
            .collect()
    }

    #[tokio::test]
    async fn preklad_do_suboru_a_vymena() {
        for pripona in ["mkv", "mp4"] {
            let Some((d, video)) = film("do", pripona).await else {
                return;
            };
            let subor = format!("Film.{pripona}");
            let pred = doplnky_suboru(&video).unwrap();
            assert_eq!(pred.doplnky.kapitoly.len(), 1);
            let st = stopy_suboru(&video).await.unwrap();
            let nove = [
                stopa(&d, "cs", false, Some("značka")),
                stopa(&d, "sk", false, None),
            ];
            let r = vloz(&video, &st, &nove, None, false).await.unwrap();
            assert_eq!(r, Vlozenie::DoSuboru, "{pripona}");
            assert_eq!(mena(&d), [subor.as_str()], "{pripona}: nič vedľa");
            assert_eq!(doplnky_suboru(&video).unwrap().doplnky, pred.doplnky);
            // preklad za ruskými titulkami je predvolený, ruské nie
            let p = |j: &str, o| (j.to_string(), o);
            assert_eq!(
                predvolene_v(&video),
                [p("ru", false), p("cs", true), p("sk", false)]
            );
            // výmena českých: rovnaké miesto, ostatné ostanú
            let zrus = CancellationToken::new();
            let vymena = |stopa_v: usize, znacka| Vymena {
                stopa: stopa_v,
                nova: stopa(&d, "cs", false, znacka),
            };
            let r = vymen(&video, "", &[vymena(2, Some("nová"))], &zrus)
                .await
                .unwrap();
            assert_eq!(r, Vlozenie::DoSuboru, "{pripona}");
            let st = stopy_suboru(&video).await.unwrap().stopy;
            assert_eq!(st.len(), 4);
            assert_eq!(st[2].znacka.as_deref(), Some("nová"));
            assert_eq!(
                st[2].nazov.as_deref(),
                Some("Čeština – strojový preklad IRIS (z ruštiny)")
            );
            assert_eq!(
                predvolene_v(&video),
                [p("ru", false), p("cs", true), p("sk", false)]
            );
            // človek si zapol ruské titulky: výmena slovenských to nezmení
            let inak = d.join("zdroj").join(format!("inak.{pripona}"));
            let zapni = Zmeny {
                predvolene: Some(0),
                ..Default::default()
            };
            prebal::zapis(&video, &inak, &zapni, &|| false).unwrap();
            std::fs::rename(&inak, &video).unwrap();
            let r = vymen(&video, "", &[vymena(3, None)], &zrus).await.unwrap();
            assert_eq!(r, Vlozenie::DoSuboru);
            assert_eq!(
                predvolene_v(&video),
                [p("ru", true), p("cs", false), p("cs", false)],
                "{pripona}: príznaky ostatných stôp"
            );
            // neplatná stopa = chyba, zrušenie = dôvod; súbor bez zmeny a nič navyše
            let bajty = std::fs::read(&video).unwrap();
            for i in [0, 9] {
                assert!(vymen(&video, "", &[vymena(i, None)], &zrus).await.is_err());
            }
            let dvakrat = [vymena(2, None), vymena(2, None)];
            assert!(vymen(&video, "", &dvakrat, &zrus).await.is_err());
            zrus.cancel();
            let r = vymen(&video, "", &[vymena(2, None)], &zrus).await.unwrap();
            assert!(matches!(&r, Vlozenie::Vedla(d) if d.starts_with("zrušené")));
            assert!(std::fs::read(&video).unwrap() == bajty, "{pripona}");
            assert_eq!(mena(&d), [subor.as_str()], "{pripona}");
            let _ = std::fs::remove_dir_all(&d);
        }
    }

    #[tokio::test]
    async fn ked_sa_neda_ostane_povodny() {
        let Some((d, video)) = film("neda", "mkv").await else {
            return;
        };
        let st = stopy_suboru(&video).await.unwrap();
        let nove = [stopa(&d, "cs", false, None)];
        // cudzí súbor s písmom: preklad vedľa, existujúci .srt sa neprepíše
        std::fs::write(d.join("zdroj/p.ttf"), b"pismo").unwrap();
        let cudzi = d.join("Cudzí.mkv");
        assert!(std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
            .arg(&video)
            .args(["-map", "0", "-c", "copy", "-attach"])
            .arg(d.join("zdroj/p.ttf"))
            .args(["-metadata:s:t:0", "mimetype=application/x-truetype-font"])
            .arg(&cudzi)
            .status()
            .unwrap()
            .success());
        std::fs::write(d.join("Cudzí.cs.srt"), "moje").unwrap();
        let pred = std::fs::read(&cudzi).unwrap();
        let r = vloz(&cudzi, &st, &nove, None, false).await.unwrap();
        assert!(
            matches!(&r, Vlozenie::Vedla(d) if d.contains("prílohy (p.ttf)")),
            "{r:?}"
        );
        assert!(std::fs::read(&cudzi).unwrap() == pred);
        assert_eq!(
            mena(&d),
            ["Cudzí.cs (2).srt", "Cudzí.cs.srt", "Cudzí.mkv", "Film.mkv"]
        );
        let v = Vymena {
            stopa: 1,
            nova: nove[0].clone(),
        };
        let r = vymen(&cudzi, "", &[v], &CancellationToken::new())
            .await
            .unwrap();
        assert!(matches!(r, Vlozenie::Vedla(_)));
        assert_eq!(mena(&d).len(), 4, "výmena .srt neukladá");
        assert!(volne_miesto(&video).is_none_or(|v| v > 0));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Čas a práva videa ostanú, odkaz ostane odkazom, súbor len na čítanie sa neprepíše a zmena
    /// titulkov v inej Komete sa spozná, hoci čas súboru ostal.
    #[tokio::test]
    async fn vlastnosti_videa_ostanu() {
        for pripona in ["mkv", "mp4"] {
            let Some((d, video)) = film("vlastnosti", pripona).await else {
                return;
            };
            let cas = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_500_000_000);
            let nastav = || {
                std::fs::File::options()
                    .write(true)
                    .open(&video)
                    .unwrap()
                    .set_times(std::fs::FileTimes::new().set_modified(cas))
                    .unwrap()
            };
            nastav();
            // video sa vkladá cez odkaz
            #[cfg(unix)]
            let cez = {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&video, std::fs::Permissions::from_mode(0o640)).unwrap();
                let c = d.join("zdroj").join(format!("odkaz.{pripona}"));
                let _ = std::fs::remove_file(&c);
                std::os::unix::fs::symlink(&video, &c).unwrap();
                c
            };
            #[cfg(not(unix))]
            let cez = video.clone();
            let st = stopy_suboru(&cez).await.unwrap();
            let nove = [stopa(&d, "cs", false, None)];
            let r = vloz(&cez, &st, &nove, None, false).await.unwrap();
            assert_eq!(r, Vlozenie::DoSuboru);
            let m = std::fs::metadata(&video).unwrap();
            assert_eq!(m.modified().unwrap(), cas, "{pripona}: čas zmeny");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(m.permissions().mode() & 0o777, 0o640);
                assert!(std::fs::symlink_metadata(&cez).unwrap().is_symlink());
            }
            assert_eq!(stopy_suboru(&video).await.unwrap().stopy.len(), 3);
            assert_eq!(nahradenie::pocet_zmien(&video), 1);
            // volajúci počíta so starými stopami
            let e = vloz(&video, &st, &nove, None, false).await;
            assert!(e.is_err_and(|e| e.to_string().contains("medzitým")));
            // len na čítanie
            let prava = m.permissions();
            let mut p = prava.clone();
            p.set_readonly(true);
            std::fs::set_permissions(&video, p).unwrap();
            let bajty = std::fs::read(&video).unwrap();
            let v = Vymena {
                stopa: 2,
                nova: nove[0].clone(),
            };
            let r = vymen(&video, "", &[v], &CancellationToken::new())
                .await
                .unwrap();
            assert!(
                matches!(&r, Vlozenie::Vedla(d) if d.contains("len na čítanie")),
                "{r:?}"
            );
            let st = stopy_suboru(&video).await.unwrap();
            let r = vloz(&video, &st, &nove, None, false).await.unwrap();
            assert!(matches!(r, Vlozenie::Vedla(_)));
            assert!(std::fs::read(&video).unwrap() == bajty);
            assert_eq!(mena(&d), ["Film.cs.srt", &format!("Film.{pripona}")]);
            std::fs::set_permissions(&video, prava).unwrap();
            let _ = std::fs::remove_dir_all(&d);
        }
    }
}
