//! Doplnenie chýbajúcich titulkov do hotových súborov (MKV, MP4) bez nového sťahovania videa.
//!
//! Pri položke z Jazykových stôp, ktorej titulky chýbajú (napr. YouTube odmietol preklad), sa znova
//! načítajú údaje o videu (adresy titulkov platia len pár hodín), stiahnu sa chýbajúce titulky
//! v jazykoch CZ, SK, EN a originál – rovnako šetrne ako pri sťahovaní (spoločný rad, odstup,
//! pauza po odmietnutí) – a súbor sa prebalí vlastným spájaním jadra: všetky stopy sa skopírujú
//! (nič sa neprekóduje), nové titulky sa pridajú za ostatné. Zapisuje sa do dočasného súboru, ten
//! sa po zápise skontroluje a až potom nahradí pôvodný (meno aj číslo v názve ostanú).
//!
//! Doplnenia idú po jednom (rad); nijako neblokujú bežné sťahovanie.

use super::fronta::Stav;
use super::jazyky::{nazov_jazyka, stopy};
use super::titulky::{self, Pokus};
use super::zdroje::bezpecny_nazov;
use super::{ytdlp, Vnutro};
use crate::chyba::{Chyba, Vysledok};
use crate::media::spajac::PrepisStopy;
use crate::media::Druh;
use crate::spajanie::{self, iso639_2, Vstup};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;
use tokio_util::sync::CancellationToken;

static RAD: LazyLock<Mutex<VecDeque<String>>> = LazyLock::new(Default::default);
static BEZI: AtomicBool = AtomicBool::new(false);

const CAKA: &str = "Čaká na doplnenie titulkov";

/// Položky, pri ktorých sa dajú doplniť titulky: hotové, z Jazykových stôp, s chýbajúcimi
/// titulkami a so súborom MKV/MP4 na disku.
fn vhodna(p: &super::fronta::Polozka) -> bool {
    p.stav == Stav::Hotovo
        && p.jazyky.is_some()
        && !p.titulky_chybaju.is_empty()
        && Path::new(&p.subor).is_file()
        && matches!(
            Path::new(&p.subor)
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase)
                .as_deref(),
            Some("mkv" | "mp4" | "mka" | "m4a")
        )
}

/// Zaradí položky na doplnenie titulkov; vráti, koľko z nich sa dá doplniť.
pub fn doplnit(v: &Arc<Vnutro>, ids: &[String]) -> usize {
    let vhodne: Vec<String> = {
        let mut f = v.fronta.lock().unwrap();
        let vhodne: Vec<String> = ids
            .iter()
            .filter(|id| f.najdi(id).is_some_and(vhodna))
            .cloned()
            .collect();
        let mut rad = RAD.lock().unwrap();
        for id in &vhodne {
            if !rad.contains(id) {
                rad.push_back(id.clone());
                f.uprav(id, |x| x.krok = CAKA.into());
            }
        }
        vhodne
    };
    if !vhodne.is_empty() && !BEZI.swap(true, Ordering::SeqCst) {
        let v2 = v.clone();
        v.rt_spawn(async move { pracovnik(v2).await });
    }
    vhodne.len()
}

async fn pracovnik(v: Arc<Vnutro>) {
    let (mut uspech, mut spolu) = (0usize, 0usize);
    loop {
        let dalsi = RAD.lock().unwrap().pop_front();
        let Some(id) = dalsi else {
            BEZI.store(false, Ordering::SeqCst);
            // medzitým pribudlo niečo nové – pokračovať (ak už nebeží iný pracovník)
            if RAD.lock().unwrap().is_empty() || BEZI.swap(true, Ordering::SeqCst) {
                break;
            }
            continue;
        };
        let nazov = v
            .fronta
            .lock()
            .unwrap()
            .najdi(&id)
            .map(|p| p.nazov.clone())
            .unwrap_or_default();
        v.fronta
            .lock()
            .unwrap()
            .uprav(&id, |x| x.krok = "Dopĺňam titulky".into());
        spolu += 1;
        let r = jedna(&v, &id).await;
        {
            let mut f = v.fronta.lock().unwrap();
            f.uprav(&id, |x| {
                x.krok.clear();
                match &r {
                    Ok(d) => {
                        x.titulky_chybaju = d.chybaju.clone();
                        x.titulky_dovod = d.dovod.clone();
                    }
                    // titulky ostali, ako boli – dôvod je chyba doplnenia
                    Err(e) => {
                        x.titulky_dovod = format!(
                            "doplnenie zlyhalo: {}",
                            e.to_string().lines().next().unwrap_or("")
                        )
                    }
                }
            });
            f.uloz(true);
        }
        match r {
            Ok(d) => {
                if d.chybaju.is_empty() {
                    uspech += 1;
                }
                let pridane = d.pridane.join(", ");
                v.zapis(match (d.pridane.is_empty(), d.chybaju.is_empty()) {
                    (false, true) => format!("💬 {nazov} – doplnené titulky: {pridane}"),
                    (false, false) => format!(
                        "💬 {nazov} – doplnené titulky: {pridane}; stále chýbajú {}",
                        d.dovod
                    ),
                    (true, true) => format!("💬 {nazov} – titulky sú úplné"),
                    (true, false) => {
                        format!("ℹ {nazov} – titulky sa nepodarilo doplniť: {}", d.dovod)
                    }
                });
            }
            Err(e) => v.zapis(format!(
                "✖ {nazov} – doplnenie titulkov: {}",
                e.to_string().lines().next().unwrap_or("")
            )),
        }
    }
    if spolu > 0 {
        let t = if uspech == spolu {
            format!("Titulky sú doplnené pri všetkých videách ({spolu}).")
        } else {
            format!("Titulky sú úplné pri {uspech} z {spolu} videí.")
        };
        v.zapis(format!("🏁 Doplnenie titulkov: {t}"));
        v.prostredie
            .oznam_so_strankou("Kometa – titulky", &t, "stahovanie");
    }
}

/// Dvojpísmenový kód jazyka zo stopy súboru (MKV „cze“, MP4 „ces“, BCP 47 „cs-CZ“…).
pub fn dvojpismenovy(kod: &str) -> String {
    let k = kod.trim().to_ascii_lowercase();
    let k = k.split(['-', '_']).next().unwrap_or("").to_string();
    if k.len() == 2 || k.is_empty() {
        return k;
    }
    const T: &[(&str, &str)] = &[
        ("ces", "cs"),
        ("slk", "sk"),
        ("deu", "de"),
        ("fra", "fr"),
        ("nld", "nl"),
        ("ron", "ro"),
        ("ell", "el"),
        ("zho", "zh"),
        ("fas", "fa"),
    ];
    if let Some((_, d)) = T.iter().find(|(t, _)| *t == k) {
        return d.to_string();
    }
    const DVA: &[&str] = &[
        "cs", "sk", "en", "ru", "uk", "pl", "hu", "de", "fr", "es", "it", "pt", "nl", "sv", "da",
        "fi", "no", "ro", "bg", "hr", "sr", "sl", "el", "tr", "ar", "he", "hi", "ja", "ko", "zh",
        "fa", "id", "vi", "th", "be", "kk", "lt", "lv", "et",
    ];
    DVA.iter()
        .find(|d| k != "und" && iso639_2(d) == k)
        .map(|d| d.to_string())
        .unwrap_or(k)
}

/// Výsledok doplnenia jednej položky.
struct Doplnene {
    /// stále chýbajúce, napr. „SK, EN“
    chybaju: String,
    /// prečo chýbajú, napr. „SK, EN – YouTube odmietol preklad (HTTP 429)…“
    dovod: String,
    /// pridané kódy (veľkými písmenami)
    pridane: Vec<String>,
}

/// Doplní titulky jednej položke.
async fn jedna(v: &Arc<Vnutro>, id: &str) -> Vysledok<Doplnene> {
    let p = v
        .fronta
        .lock()
        .unwrap()
        .najdi(id)
        .cloned()
        .ok_or_else(|| Chyba::Ine("položka už nie je vo fronte".into()))?;
    let o = p
        .jazyky
        .clone()
        .ok_or_else(|| Chyba::Ine("položka nie je z Jazykových stôp".into()))?;
    let cesta = PathBuf::from(&p.subor);
    let exe = v.nastroje.ytdlp().ok_or_else(|| {
        Chyba::Ine(
            "Titulky zistí pomocník yt-dlp – v Nastaveniach klikni na „Doinštalovať yt-dlp“."
                .into(),
        )
    })?;
    let sp = ytdlp::Spolocne {
        prehliadac: v.nastavenia.lock().unwrap().text("cookies_browser"),
        ..Default::default()
    };
    let info = ytdlp::info(&exe, &p.url, &sp, &CancellationToken::new()).await?;
    let nacitane = Instant::now();
    let st = stopy(&info);
    let orig_kod = st
        .iter()
        .find(|s| s.original && !s.kod.is_empty())
        .map(|s| s.kod.clone());
    let orig = titulky::jazyk_originalu(&info, orig_kod.as_deref());
    // stopy súboru
    let c2 = cesta.clone();
    let povodne =
        tokio::task::spawn_blocking(move || crate::media::otvor(&c2).map(|c| c.stopy().to_vec()))
            .await
            .map_err(|e| Chyba::Ine(format!("čítanie súboru sa prerušilo: {e}")))??;
    let jazyk_stopy =
        |i: &crate::media::InfoStopy| i.jazyk.as_deref().map(dvojpismenovy).unwrap_or_default();
    let mame: Vec<String> = povodne
        .iter()
        .filter(|s| s.druh() == Druh::Titulky)
        .map(jazyk_stopy)
        .collect();
    // čo do súboru patrí podľa volieb položky; bez zdroja: (kód, dôvod)
    let (ciele, bez_zdroja): (Vec<titulky::Ciel>, Vec<(String, String)>) = if o.titulky == "vybrane"
    {
        titulky::vyber(
            &info,
            &o.titulky_jazyky,
            o.titulky_original,
            orig_kod.as_deref(),
            o.titulky_auto,
        )
    } else {
        let mut zvuky: Vec<String> = vec![];
        for s in povodne.iter().filter(|s| s.druh() == Druh::Zvuk) {
            let j = jazyk_stopy(s);
            if !j.is_empty() && !zvuky.contains(&j) {
                zvuky.push(j);
            }
        }
        let (mut c, mut ch) = (vec![], vec![]);
        for j in &zvuky {
            match titulky::k_zvuku(
                &info,
                j,
                orig.as_deref() == Some(j),
                orig.as_deref(),
                o.titulky_auto,
            ) {
                Some(Ok(x)) => c.push(x),
                Some(Err(d)) => ch.push((j.clone(), d)),
                None => {}
            }
        }
        (c, ch)
    };
    // dôvody chýbajúcich (kód dvojpísmenovo, dôvod)
    let mut dovody: Vec<(String, String)> = bez_zdroja
        .into_iter()
        .map(|(k, d)| (dvojpismenovy(&k), d))
        .filter(|(k, _)| !mame.contains(k))
        .collect();
    let ciele: Vec<titulky::Ciel> = ciele
        .into_iter()
        .filter(|c| !mame.contains(&dvojpismenovy(&c.kod)))
        .collect();
    let tmp = cesta
        .parent()
        .unwrap_or(Path::new("."))
        .join(format!(".kometa_titulky_{}", super::server::novy_kluc()));
    tokio::fs::create_dir_all(&tmp).await?;
    let vysledok = async {
        let mut nove: Vec<(String, PathBuf, titulky::Zdroj, bool)> = vec![];
        for (i, c) in ciele.iter().enumerate() {
            let subor = tmp.join(format!("t{:02}_{}.srt", i + 1, bezpecny_nazov(&c.kod, 20)));
            let mut posledny: Option<Pokus> = None;
            for m in &c.moznosti {
                match titulky::stiahni(m, &subor, nacitane).await {
                    Pokus::Ok(_) => {
                        nove.push((dvojpismenovy(&c.kod), subor.clone(), m.zdroj, c.original));
                        posledny = None;
                        break;
                    }
                    p @ (Pokus::Odmietnute(_) | Pokus::Pozastavene) => {
                        posledny = Some(p);
                        break;
                    }
                    p => posledny = Some(p),
                }
            }
            if let Some(p) = posledny {
                dovody.push((dvojpismenovy(&c.kod), p.dovod()));
            }
        }
        titulky::zorad(&mut dovody);
        let mut chybaju: Vec<String> = vec![];
        for (k, _) in &dovody {
            if !chybaju.contains(&k.to_uppercase()) {
                chybaju.push(k.to_uppercase());
            }
        }
        let vysledok = Doplnene {
            chybaju: chybaju.join(", "),
            dovod: titulky::zhrn(&dovody),
            pridane: nove.iter().map(|n| n.0.to_uppercase()).collect(),
        };
        if nove.is_empty() {
            return Ok(vysledok);
        }
        prebal(v, &p.nazov, &info, &cesta, &povodne, &nove, orig.as_deref()).await?;
        if o.titulky_srt {
            let kmen = cesta
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            for (kod, s, _, _) in &nove {
                let c = cesta.with_file_name(format!("{kmen}.{kod}.srt"));
                if !c.exists() {
                    let _ = tokio::fs::copy(s, &c).await;
                }
            }
        }
        Ok(vysledok)
    }
    .await;
    let _ = tokio::fs::remove_dir_all(&tmp).await;
    vysledok
}

/// Prebalí súbor s novými titulkami (všetky pôvodné stopy sa skopírujú) cez dočasný súbor.
async fn prebal(
    v: &Vnutro,
    nazov: &str,
    info: &serde_json::Value,
    cesta: &Path,
    povodne: &[crate::media::InfoStopy],
    nove: &[(String, PathBuf, titulky::Zdroj, bool)],
    orig: Option<&str>,
) -> Vysledok<()> {
    let jazyk =
        |i: &crate::media::InfoStopy| i.jazyk.as_deref().map(dvojpismenovy).unwrap_or_default();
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
    vsetky.extend(nove.iter().map(|n| (n.0.clone(), n.3)));
    // rovnaké pravidlo ako pri sťahovaní: prvé titulky sa zapnú, keď zvuk nie je v ich jazyku
    let zapnut =
        vsetky.first().is_some_and(|t| t.0 != zvuk) && !vsetky.iter().any(|t| !t.1 && t.0 == zvuk);
    let mut prepis = vec![];
    let mut prve_titulky = true;
    for (k, s) in povodne.iter().enumerate() {
        let j = jazyk(s);
        let povodny = match (s.druh(), orig) {
            (Druh::Video, _) | (_, None) => None,
            (_, Some(o)) => Some(j == o),
        };
        let predvolena = s.druh() == Druh::Titulky && std::mem::take(&mut prve_titulky) && zapnut;
        prepis.push(PrepisStopy {
            stopa: k,
            jazyk: s.jazyk.clone(),
            nazov: s.nazov.clone(),
            povodny,
            predvolena,
        });
    }
    let mut vstupy = vec![Vstup {
        cesta: cesta.to_path_buf(),
        druh: "video+zvuk+titulky".into(),
        prepis,
        ..Default::default()
    }];
    for (kod, s, zdroj, original) in nove {
        vstupy.push(Vstup {
            cesta: s.clone(),
            druh: "titulky".into(),
            jazyk: Some(kod.clone()),
            nazov: Some(titulky::nazov_stopy(
                &nazov_jazyka(kod, ""),
                *zdroj,
                *original,
            )),
            povodny: original.then_some(true),
            predvolena: prve_titulky && zapnut,
            prepis: vec![],
        });
        prve_titulky = false;
    }
    let volby = super::doplnky::Volby::z_nastaveni(&v.nastavenia.lock().unwrap());
    let mut doplnky = super::doplnky::z_info(info, volby).await;
    let povodny_titul = info
        .get("title")
        .and_then(|t| t.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    doplnky.titul = Some(nazov.trim())
        .filter(|n| !n.is_empty())
        .unwrap_or(&povodny_titul)
        .to_string();
    if !povodny_titul.is_empty() && povodny_titul != doplnky.titul {
        doplnky.povodny_titul = Some(povodny_titul);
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
    if let Err(e) = spajanie::spoj_s(&vstupy, &docasny, &doplnky).await {
        let _ = tokio::fs::remove_file(&docasny).await;
        return Err(e);
    }
    // kontrola: rovnaký obraz a zvuk, titulky navyše
    let d2 = docasny.clone();
    let vysledne =
        tokio::task::spawn_blocking(move || crate::media::otvor(&d2).map(|c| c.stopy().to_vec()))
            .await
            .map_err(|e| Chyba::Ine(format!("kontrola sa prerušila: {e}")))?;
    let pocet = |s: &[crate::media::InfoStopy], d: Druh| s.iter().filter(|x| x.druh() == d).count();
    let v_poriadku = vysledne.as_ref().is_ok_and(|s| {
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

    #[test]
    fn kody_jazykov_zo_suboru() {
        assert_eq!(dvojpismenovy("cze"), "cs");
        assert_eq!(dvojpismenovy("ces"), "cs");
        assert_eq!(dvojpismenovy("slo"), "sk");
        assert_eq!(dvojpismenovy("slk"), "sk");
        assert_eq!(dvojpismenovy("eng"), "en");
        assert_eq!(dvojpismenovy("rus"), "ru");
        assert_eq!(dvojpismenovy("cs-CZ"), "cs");
        assert_eq!(dvojpismenovy("und"), "und");
    }
}
