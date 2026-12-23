//! Doplnenie chýbajúcich titulkov do hotových súborov (MKV, MP4) bez nového sťahovania videa.
//!
//! Pri položke z Jazykových stôp, ktorej titulky chýbajú (napr. YouTube odmietol preklad), sa znova
//! načítajú údaje o videu (adresy titulkov platia len pár hodín), chýbajúce titulky v jazykoch
//! CZ, SK, EN a originál sa získajú vrstvou titulkov ([`ziskaj`] – rovnako šetrne ako pri
//! sťahovaní: spoločný rad, odstup, pauza po odmietnutí) a vložia sa do súboru ([`vloz`]): všetky
//! stopy sa skopírujú (nič sa neprekóduje), nové titulky sa pridajú za ostatné. Zapisuje sa do
//! dočasného súboru, ten sa po zápise skontroluje a až potom nahradí pôvodný (meno aj číslo
//! v názve ostanú).
//!
//! Doplnenia idú po jednom cez rad úloh spracovania ([`Rad`]); nijako neblokujú bežné sťahovanie.

use super::fronta::Stav;
use super::jazyky::stopy;
use super::spracovanie::titulky::vloz::{self, Vlozenie};
use super::spracovanie::titulky::ziskaj::{self, Ciele, Ziadost};
use super::spracovanie::titulky::{evidencia, iris};
use super::spracovanie::ulohy::Rad;
use super::titulky;
use super::{ytdlp, Vnutro};
use crate::chyba::{Chyba, Vysledok};
use crate::media::Druh;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Instant;
use tokio_util::sync::CancellationToken;

/// Rad doplnení; výsledok úlohy = titulky sú po nej úplné.
static RAD: LazyLock<Rad<bool>> = LazyLock::new(Rad::default);

const CAKA: &str = "Čaká na doplnenie titulkov";

/// Položky, pri ktorých sa dajú doplniť titulky: hotové, z Jazykových stôp, s chýbajúcimi
/// titulkami a so súborom MKV/MP4 na disku.
fn vhodna(p: &super::fronta::Polozka) -> bool {
    p.stav == Stav::Hotovo
        // video čaká na preklad v „2 Prekladá sa“ – súbor sa nesmie meniť
        && !p.chranena()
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
    let mut f = v.fronta.lock().unwrap();
    let vhodne: Vec<String> = ids
        .iter()
        .filter(|id| {
            f.najdi(id)
                .is_some_and(|p| vhodna(p) && !super::vymena::vo_vymene(v, Path::new(&p.subor)))
        })
        .cloned()
        .collect();
    for id in &vhodne {
        let (v1, v2, id2) = (v.clone(), v.clone(), id.clone());
        let pridane = RAD.pridaj(
            id,
            move |_zrus| async move { uloha(&v1, &id2).await },
            move |vysledky| suhrn(&v2, &vysledky),
            |p| v.rt_spawn(p),
        );
        if pridane {
            f.uprav(id, |x| x.krok = CAKA.into());
        }
    }
    vhodne.len()
}

/// Dopĺňajú sa práve (alebo čakajú na doplnenie) titulky do súboru `cesta`?
pub fn pracuje(v: &Vnutro, cesta: &Path) -> bool {
    let f = v.fronta.lock().unwrap();
    f.polozky
        .iter()
        .any(|p| RAD.obsahuje(&p.id) && super::preklady::rovnaka_cesta(Path::new(&p.subor), cesta))
}

/// Jedna úloha radu: doplní titulky položke a zapíše výsledok k nej aj do záznamu.
async fn uloha(v: &Arc<Vnutro>, id: &str) -> bool {
    let nazov = v
        .fronta
        .lock()
        .unwrap()
        .najdi(id)
        .map(|p| p.nazov.clone())
        .unwrap_or_default();
    v.fronta
        .lock()
        .unwrap()
        .uprav(id, |x| x.krok = "Dopĺňam titulky".into());
    let r = jedna(v, id).await;
    {
        let mut f = v.fronta.lock().unwrap();
        f.uprav(id, |x| {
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
            let pridane = d.pridane.join(", ");
            if let Some(dovod) = &d.vedla {
                v.zapis(format!(
                    "ℹ {nazov} – titulky {pridane} nie sú vložené do súboru: {dovod}"
                ));
            }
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
            d.chybaju.is_empty()
        }
        Err(e) => {
            v.zapis(format!(
                "✖ {nazov} – doplnenie titulkov: {}",
                e.to_string().lines().next().unwrap_or("")
            ));
            false
        }
    }
}

/// Súhrn po dávke doplnení (keď sa rad vyprázdni).
fn suhrn(v: &Vnutro, vysledky: &[bool]) {
    let spolu = vysledky.len();
    let uspech = vysledky.iter().filter(|x| **x).count();
    if spolu == 0 {
        return;
    }
    let t = if uspech == spolu {
        format!("Titulky sú doplnené pri všetkých videách ({spolu}).")
    } else {
        format!("Titulky sú úplné pri {uspech} z {spolu} videí.")
    };
    v.zapis(format!("🏁 Doplnenie titulkov: {t}"));
    v.prostredie
        .oznam_so_strankou("Kometa – titulky", &t, "stahovanie");
}

/// Dvojpísmenový kód jazyka zo stopy súboru (MKV „cze“, MP4 „ces“, BCP 47 „cs-CZ“…) – z registra.
pub use crate::jazyk::iso639_1 as dvojpismenovy;

/// Výsledok doplnenia jednej položky.
struct Doplnene {
    /// stále chýbajúce, napr. „SK, EN“
    chybaju: String,
    /// prečo chýbajú, napr. „SK, EN – YouTube odmietol preklad (HTTP 429)…“
    dovod: String,
    /// pridané kódy (veľkými písmenami)
    pridane: Vec<String>,
    /// titulky sa do súboru nevložili (sú vedľa ako .srt) – prečo
    vedla: Option<String>,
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
    // stopy súboru: titulky, ktoré už má, sa nepýtajú
    let povodne = vloz::stopy_suboru(&cesta).await?;
    let mame = povodne.jazyky(Druh::Titulky);
    let zvuky: Vec<(String, bool)> = povodne
        .jazyky(Druh::Zvuk)
        .into_iter()
        .map(|j| {
            let o = orig.as_deref() == Some(j.as_str());
            (j, o)
        })
        .collect();
    // strojový preklad IRIS (offline), keď je zapnutý a modely sú – preloží sa hneď (doplnenie
    // je samo úloha radu spracovania)
    let ciele: Vec<String> = if o.titulky == "vybrane" {
        o.titulky_jazyky.clone()
    } else {
        zvuky.iter().map(|(k, _)| k.clone()).collect()
    };
    let prekladac: Option<Arc<dyn ziskaj::Prekladac>> = if o.titulky_iris {
        let volby = iris::volby(&v.nastavenia.lock().unwrap());
        let orig2 = orig.clone();
        tokio::task::spawn_blocking(move || {
            iris::IrisPrekladac::z_volieb(volby, orig2.as_deref(), &ciele).ok()
        })
        .await
        .ok()
        .flatten()
        .map(|p| Arc::new(p) as Arc<dyn ziskaj::Prekladac>)
    } else {
        None
    };
    let (v2, id2) = (Arc::downgrade(v), id.to_string());
    let priebeh: ziskaj::Priebeh = Arc::new(move |t: &str| {
        if let Some(v) = v2.upgrade() {
            v.fronta
                .lock()
                .unwrap()
                .uprav(&id2, |x| x.krok = t.to_string());
        }
    });
    let ziadost = Ziadost {
        info: &info,
        nacitane,
        ciele: if o.titulky == "vybrane" {
            Ciele::Vybrane {
                jazyky: &o.titulky_jazyky,
                s_originalom: o.titulky_original,
            }
        } else {
            Ciele::KZvuku(&zvuky)
        },
        zvuk_originalu: orig_kod.as_deref(),
        auto: o.titulky_auto,
        uz_ma: &mame,
        prekladac,
        odlozit_iris: false,
        sposob: "doplnenie",
        priebeh: Some(priebeh),
    };
    let tmp = cesta
        .parent()
        .unwrap_or(Path::new("."))
        .join(format!(".kometa_titulky_{}", super::server::novy_kluc()));
    tokio::fs::create_dir_all(&tmp).await?;
    let vysledok = async {
        let mut z = ziskaj::ziskaj(&ziadost, &tmp, &CancellationToken::new()).await?;
        evidencia::zapis_ziskane(&z);
        // kódy dvojpísmenovo (ako jazyky stôp súboru)
        for s in &mut z.stopy {
            s.kod = dvojpismenovy(&s.kod);
        }
        for c in &mut z.chybaju {
            c.0 = dvojpismenovy(&c.0);
        }
        let mut vysledok = Doplnene {
            chybaju: z.kody().join(", "),
            dovod: z.dovod(),
            pridane: z.stopy.iter().map(|n| n.kod.to_uppercase()).collect(),
            vedla: None,
        };
        if z.stopy.is_empty() {
            return Ok(vysledok);
        }
        let doplnky = doplnky(v, &p.nazov, &info).await;
        if let Vlozenie::Vedla(dovod) = vloz::vloz(
            &cesta,
            &povodne,
            &z.stopy,
            orig.as_deref(),
            &doplnky,
            o.titulky_srt,
        )
        .await?
        {
            vysledok.vedla = Some(dovod);
        }
        Ok(vysledok)
    }
    .await;
    let _ = tokio::fs::remove_dir_all(&tmp).await;
    vysledok
}

/// Údaje o videu, kapitoly a obrázok, ktoré sa pri prebalení zapíšu do súboru znova (názov
/// podľa položky, pôvodný názov z YouTube, keď sa líši).
async fn doplnky(v: &Vnutro, nazov: &str, info: &serde_json::Value) -> crate::media::Doplnky {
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
    doplnky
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
