//! Nastavenia → Titulky z dabingu: modely na prepis reči – stav, stiahnutie s pokračovaním
//! a overením, zrušenie, odstránenie.
//!
//! Súbory sú v `~/.kometa/rec/modely`. Platí len súbor s presnou veľkosťou a SHA-256 z katalógu
//! ([`crate::rec::katalog`]) – aj taký, ktorý tam človek vložil sám. Sťahuje sa po jednom cez spoločné
//! úložisko modelov ([`Sklad`]).

use super::Vnutro;
use crate::chyba::{Chyba, Vysledok};
use crate::http;
use crate::preklad::katalog::Model as SkladovyModel;
use crate::preklad::modely::Sklad;
use crate::rec::{self, katalog, Rezim};
use crate::udalosti::{Hlasic, Udalost};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Default, Serialize)]
pub struct StavModelu {
    pub id: String,
    pub nazov: String,
    pub subor: String,
    pub velkost: u64,
    pub licencia: String,
    pub autori: String,
    /// prevod súboru a pôvodný model s revíziou
    pub uprava: String,
    pub povod: String,
    pub stranka: String,
    /// jazyk, pre ktorý sa používa
    pub jazyk: String,
    /// dá sa stiahnuť (má adresu)
    pub zverejneny: bool,
    pub nainstalovany: bool,
    pub stahuje: bool,
    pub caka: bool,
    pub overuje: bool,
    pub stiahnute: u64,
    pub rozpracovane: u64,
    pub chyba: String,
}

#[derive(Default)]
pub struct StavRecModelov {
    pub modely: Vec<StavModelu>,
    rad: VecDeque<String>,
    bezi: bool,
    zrusenie: CancellationToken,
    pub text: String,
}

impl StavRecModelov {
    fn model(&mut self, id: &str) -> Option<&mut StavModelu> {
        self.modely.iter_mut().find(|m| m.id == id)
    }
}

/// Úložisko modelov; `dir` = iný priečinok než vlastný.
pub(crate) fn sklad(dir: Option<&Path>) -> Sklad {
    let mut s = Sklad::new(&super::nastavenia::priecinok_nastaveni(), None);
    s.priecinok = dir.map_or_else(|| rec::koren().join("modely"), Path::to_path_buf);
    s
}

fn podla_id(id: &str) -> Option<katalog::Model> {
    katalog::MODELY.into_iter().find(|m| m.id == id)
}

/// Model v tvare spoločného úložiska; `None` = ešte nie je zverejnený.
pub(crate) fn skladovy(m: &katalog::Model) -> Option<(SkladovyModel, String)> {
    let z = katalog::zdroj(m)?;
    Some((
        SkladovyModel {
            par: m.nazov.into(),
            subor: m.subor.into(),
            velkost: z.bajty,
            sha256: z.sha256,
            model: m.revizia.into(),
            revizia: m.revizia.into(),
            autori: m.autori.into(),
            od: m.autori.into(),
            licencia: m.licencia.into(),
            licencia_url: String::new(),
        },
        z.url,
    ))
}

/// Modely, ktoré treba pre jazyk a režim a ktoré nie sú nainštalované.
pub fn chybaju(v: &Vnutro, jazyk: &str, rezim: Rezim, malo_pamate: bool) -> Vec<katalog::Model> {
    let s = v.rec_modely.lock().unwrap();
    katalog::zostava(jazyk, rezim, malo_pamate, false)
        .iter()
        .flat_map(|z| z.modely().copied().collect::<Vec<_>>())
        .filter(|m| !s.modely.iter().any(|x| x.id == m.id && x.nainstalovany))
        .collect()
}

/// To isté overuje pomocník pred prácou; okno to má povedať skôr, než sa stiahnu gigabajty.
fn procesor_staci() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        is_x86_feature_detected!("avx2")
            && is_x86_feature_detected!("fma")
            && is_x86_feature_detected!("f16c")
            && is_x86_feature_detected!("bmi2")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        true
    }
}

/// Veta, prečo sa v jazyku prepis nedá spustiť (prázdna = dá sa).
pub fn prekazka(v: &Vnutro, jazyk: &str, rezim: Rezim, malo_pamate: bool) -> String {
    if !procesor_staci() {
        return "Procesor tohto počítača prepis reči nezvládne – treba AVX2 (Intel od r. 2013, AMD od r. 2015). Modely nesťahuj.".into();
    }
    let c = chybaju(v, jazyk, rezim, malo_pamate);
    if c.is_empty() {
        return String::new();
    }
    if c.iter().any(|m| katalog::zdroj(m).is_none()) {
        return NEZVEREJNENE.into();
    }
    format!(
        "Chýbajú modely (spolu {:.1} GB) – stiahni ich v Nastaveniach.",
        c.iter().map(|m| f64::from(m.mb)).sum::<f64>() / 1000.0
    )
}

pub const NEZVEREJNENE: &str =
    "Slovenčina bude dostupná, keď budú zverejnené slovenské modely. Čeština je dostupná už teraz.";

const CUDZI: &str = "V priečinku modelov je súbor s týmto názvom, ale nesedí jeho veľkosť alebo kontrolný súčet – Kometa ho nepoužije.";

/// Po spustení Komety: zoznam modelov a na pozadí ich stav.
pub fn spusti(v: &Arc<Vnutro>) {
    v.rec_modely.lock().unwrap().modely = katalog::MODELY
        .iter()
        .map(|m| {
            let z = katalog::zdroj(m);
            StavModelu {
                id: m.id.into(),
                nazov: m.nazov.into(),
                subor: m.subor.into(),
                velkost: z.as_ref().map_or(u64::from(m.mb) * 1_000_000, |z| z.bajty),
                licencia: m.licencia.into(),
                autori: m.autori.into(),
                uprava: m.uprava.into(),
                povod: m.revizia.into(),
                stranka: m.stranka.into(),
                jazyk: katalog::jazyk_modelu(m.id).into(),
                zverejneny: z.is_some(),
                ..Default::default()
            }
        })
        .collect();
    zisti(v);
}

/// Zistí, ktoré modely sú na disku a v poriadku (súčet veľkého súboru chvíľu trvá, potom sa pamätá).
pub fn zisti(v: &Arc<Vnutro>) {
    for m in v.rec_modely.lock().unwrap().modely.iter_mut() {
        m.overuje = m.zverejneny && !m.stahuje;
    }
    let v2 = v.clone();
    v.rt_spawn(async move {
        let _ = tokio::task::spawn_blocking(move || {
            let sklad = sklad(None);
            for m in &katalog::MODELY {
                let Some((s, _)) = skladovy(m) else { continue };
                let (je, cast) = (sklad.najdi(&s).is_some(), sklad.rozpracovane_bajty(&s));
                let cudzi = !je && sklad.cesta(&s).is_file();
                if let Some(x) = v2.rec_modely.lock().unwrap().model(m.id) {
                    if !x.stahuje {
                        x.overuje = false;
                        x.nainstalovany = je;
                        x.rozpracovane = cast;
                        if cudzi {
                            x.chyba = CUDZI.into();
                        } else if je || x.chyba == CUDZI {
                            x.chyba.clear();
                        }
                    }
                }
            }
        })
        .await;
    });
}

/// Zaradí modely na stiahnutie.
pub fn stiahni(v: &Arc<Vnutro>, ids: &[String]) -> Vysledok<Value> {
    let mut nove = vec![];
    for id in ids {
        let m = podla_id(id).ok_or_else(|| Chyba::Ine("Taký model Kometa nepozná.".into()))?;
        if katalog::zdroj(&m).is_none() {
            return Err(Chyba::Ine(NEZVEREJNENE.into()));
        }
    }
    let mut s = v.rec_modely.lock().unwrap();
    for id in ids {
        let Some(x) = s.model(id) else { continue };
        if x.nainstalovany || x.stahuje || x.caka {
            continue;
        }
        x.caka = true;
        x.chyba.clear();
        s.rad.push_back(id.clone());
        nove.push(id.clone());
    }
    if !nove.is_empty() {
        s.text.clear();
    }
    if !s.bezi && !s.rad.is_empty() {
        s.bezi = true;
        s.zrusenie = CancellationToken::new();
        let v2 = v.clone();
        v.rt_spawn(async move { stahuj(v2).await });
    }
    Ok(json!({ "pridane": nove }))
}

/// Zruší sťahovanie; stiahnutá časť ostane a nabudúce sa pokračuje.
pub fn zrus(v: &Vnutro) {
    let mut s = v.rec_modely.lock().unwrap();
    s.zrusenie.cancel();
    s.rad.clear();
    s.modely.iter_mut().for_each(|m| m.caka = false);
}

/// Zmaže model aj jeho stiahnutú časť.
pub fn odstran(v: &Arc<Vnutro>, id: &str) -> Vysledok<Value> {
    let m = podla_id(id).ok_or_else(|| Chyba::Ine("Taký model Kometa nepozná.".into()))?;
    if super::dabing::bezi(v) {
        return Err(Chyba::Ine(
            "Práve sa vytvárajú titulky – najprv ich pozastav alebo počkaj.".into(),
        ));
    }
    let Some((s, _)) = skladovy(&m) else {
        return Ok(json!({ "zmazane": false }));
    };
    {
        let mut st = v.rec_modely.lock().unwrap();
        if st.model(id).is_some_and(|x| x.stahuje || x.caka) {
            return Err(Chyba::Ine(
                "Model sa práve sťahuje – najprv sťahovanie zruš.".into(),
            ));
        }
    }
    let zmazane = sklad(None).odstran(&s)?;
    let mut st = v.rec_modely.lock().unwrap();
    if let Some(x) = st.model(id) {
        x.nainstalovany = false;
        x.rozpracovane = 0;
        x.chyba.clear();
    }
    st.text = format!("Model {} je zmazaný.", m.nazov);
    Ok(json!({ "zmazane": zmazane }))
}

async fn stahuj(v: Arc<Vnutro>) {
    let klient = crate::klient::klient(&crate::klient::Nastavenia::default());
    loop {
        let (id, zrusenie) = {
            let mut s = v.rec_modely.lock().unwrap();
            let Some(id) = s.rad.pop_front() else {
                s.bezi = false;
                break;
            };
            if let Some(x) = s.model(&id) {
                x.caka = false;
                x.stahuje = true;
                x.stiahnute = x.rozpracovane;
            }
            (id, s.zrusenie.clone())
        };
        let Some((m, (sm, url))) = podla_id(&id).and_then(|m| Some((m, skladovy(&m)?))) else {
            continue;
        };
        v.zapis(format!(
            "Titulky z dabingu: sťahujem model {} ({}, {})",
            m.nazov, m.autori, m.licencia
        ));
        let r = match &klient {
            Err(e) => Err(Chyba::Ine(e.to_string())),
            Ok(k) => {
                let spojenia = v
                    .nastavenia
                    .lock()
                    .unwrap()
                    .cislo("connections", 4)
                    .clamp(1, 16) as usize;
                let (v2, id2) = (Arc::downgrade(&v), id.clone());
                let hlasic: Hlasic = Arc::new(move |u| {
                    if let (Some(v), Udalost::Priebeh { stiahnute, .. }) = (v2.upgrade(), u) {
                        if let Some(x) = v.rec_modely.lock().unwrap().model(&id2) {
                            x.stiahnute = stiahnute;
                            x.overuje = stiahnute >= x.velkost;
                        }
                    }
                });
                let moz = http::Moznosti {
                    spojenia,
                    ocakavana_velkost: Some(sm.velkost),
                    zrusenie,
                    hlasic,
                };
                sklad(None).stiahni(k, &sm, &url, &moz).await
            }
        };
        let cast = sklad(None).rozpracovane_bajty(&sm);
        let text = match &r {
            Ok(_) => format!("Model {} je stiahnutý a overený.", m.nazov),
            Err(Chyba::Pauza) => {
                "Sťahovanie je zastavené – nabudúce bude pokračovať, kde skončilo.".into()
            }
            Err(e) => format!("Model {} sa nepodarilo stiahnuť: {e}", m.nazov),
        };
        let mut s = v.rec_modely.lock().unwrap();
        if let Some(x) = s.model(&id) {
            x.stahuje = false;
            x.overuje = false;
            x.rozpracovane = cast;
            x.nainstalovany = r.is_ok();
            if let Err(e) = &r {
                if !matches!(e, Chyba::Pauza) {
                    x.chyba = e.to_string();
                }
            }
        }
        s.text = text.clone();
        drop(s);
        v.zapis(format!("Titulky z dabingu: {text}"));
    }
}

/// Celková pamäť počítača v bajtoch (`None` = nedá sa zistiť).
pub fn pamat() -> Option<u64> {
    #[cfg(unix)]
    {
        // SAFETY: sysconf len číta nastavenie systému
        let (n, v) = unsafe {
            (
                libc::sysconf(libc::_SC_PHYS_PAGES),
                libc::sysconf(libc::_SC_PAGESIZE),
            )
        };
        (n > 0 && v > 0).then(|| n as u64 * v as u64)
    }
    #[cfg(windows)]
    {
        use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut m = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: štruktúra má správnu dĺžku a žije počas celého volania
        unsafe { GlobalMemoryStatusEx(&mut m) }.ok()?;
        Some(m.ullTotalPhys)
    }
}

/// Pod touto pamäťou okno ponúkne úsporný režim (presný potrebuje asi 2,5 GB voľnej).
const MALO_PAMATE: u64 = 7_500_000_000;

/// Stav pre okno.
pub fn pre_okno(v: &Vnutro) -> Value {
    let (rezim, usporny) = super::dabing::volby(&v.nastavenia.lock().unwrap());
    let jazyky: Vec<Value> = [("cs", "Čeština"), ("sk", "Slovenčina")]
        .iter()
        .map(|(j, n)| {
            let c = chybaju(v, j, rezim, usporny);
            json!({
                "kod": j, "nazov": n,
                "potrebne": katalog::zostava(j, rezim, usporny, false).iter()
                    .flat_map(|z| z.modely().map(|m| m.id).collect::<Vec<_>>()).collect::<Vec<_>>(),
                "chyba": c.iter().map(|m| m.id).collect::<Vec<_>>(),
                "pripraveny": c.is_empty(),
                "prekazka": prekazka(v, j, rezim, usporny),
            })
        })
        .collect();
    let s = v.rec_modely.lock().unwrap();
    json!({
        "modely": s.modely, "jazyky": jazyky, "bezi": s.bezi, "text": s.text,
        "priecinok": rec::koren().join("modely").to_string_lossy(),
        "procesor": procesor_staci(),
        "malo_pamate": pamat().is_some_and(|p| p < MALO_PAMATE),
    })
}
