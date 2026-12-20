//! Nastavenia → Preklad titulkov: stav prekladových modelov, ich stiahnutie, zrušenie a odstránenie,
//! priečinok prekladov a počet vlákien. Samotný preklad je vo vrstve titulkov
//! ([`super::spracovanie::titulky::iris`]) a v rade prekladov ([`super::preklady`]).
//!
//! Modely sa sťahujú po jednom (rad), cez spoločné HTTP s pokračovaním a so stropom linky. Stav
//! modelov (nainštalovaný / chýba / z aplikácie IRIS) sa zisťuje na pozadí – overenie súčtu veľkého
//! modelu trvá chvíľu a okno sa pýta na stav dvakrát za sekundu.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::nastavenia::{self, Nastavenia};
use super::Vnutro;
use crate::chyba::{Chyba, Vysledok};
use crate::http;
use crate::preklad::katalog::{self, Katalog};
use crate::preklad::modely::{self, Sklad, Zdroj};
use crate::udalosti::{Hlasic, Udalost};

/// Podpriečinok prekladov v priečinku sťahovania (predvolený priečinok prekladov).
pub const PRIECINOK_PREKLADOV: &str = "Preklady";

#[derive(Debug, Clone, Default, Serialize)]
pub struct StavModelu {
    pub par: String,
    /// „RU → CS“
    pub nazov: String,
    pub subor: String,
    pub velkost: u64,
    /// autor pre vetu v okne („Helsinki-NLP“, „Allegro“)
    pub od: String,
    pub licencia: String,
    /// veta s licenciou pri prvom stiahnutí
    pub veta: String,
    pub nainstalovany: bool,
    /// použitý na mieste z priečinka aplikácie IRIS (Kometa ho nemaže)
    pub z_iris: bool,
    pub cesta: String,
    pub stahuje: bool,
    /// čaká v rade na stiahnutie
    pub caka: bool,
    /// overuje sa súčet (po stiahnutí alebo pri zisťovaní)
    pub overuje: bool,
    pub stiahnute: u64,
    /// rozpracované sťahovanie (pokračuje sa od neho)
    pub rozpracovane: u64,
    pub chyba: String,
}

/// Stav prekladu pre okno.
#[derive(Default)]
pub struct StavPrekladu {
    pub modely: Vec<StavModelu>,
    rad: VecDeque<String>,
    bezi: bool,
    zrusenie: CancellationToken,
    /// stav modelov sa práve zisťuje
    zistuje: bool,
    /// posledná správa (hotovo, zrušené, chyba)
    pub text: String,
}

impl StavPrekladu {
    fn model_mut(&mut self, par: &str) -> Option<&mut StavModelu> {
        self.modely.iter_mut().find(|m| m.par == par)
    }

    fn je_pripraveny(&self, par: &str) -> bool {
        self.modely.iter().any(|m| m.par == par && m.nainstalovany)
    }
}

/// Je model nainštalovaný (podľa posledného zistenia)?
pub fn pripraveny(v: &Vnutro, par: &str) -> bool {
    v.preklad.lock().unwrap().je_pripraveny(par)
}

fn stav_z_katalogu(k: &Katalog) -> Vec<StavModelu> {
    k.modely
        .iter()
        .map(|m| StavModelu {
            par: m.par.clone(),
            nazov: m.nazov(),
            subor: m.subor.clone(),
            velkost: m.velkost,
            od: m.od.clone(),
            licencia: m.licencia.clone(),
            veta: m.veta_licencie(),
            ..Default::default()
        })
        .collect()
}

/// Po spustení Komety: zistí, ktoré modely sú (na pozadí).
pub fn spusti(v: &Arc<Vnutro>) {
    v.preklad.lock().unwrap().modely = stav_z_katalogu(&Katalog::aktualny());
    zisti(v, None);
}

/// Zistí stav modelov (všetkých alebo jedného) na pozadí – môže počítať súčet SHA-256.
fn zisti(v: &Arc<Vnutro>, len: Option<String>) {
    {
        let mut s = v.preklad.lock().unwrap();
        s.zistuje = true;
        for m in s.modely.iter_mut() {
            if len.as_ref().is_none_or(|p| *p == m.par) && !m.stahuje {
                m.overuje = true;
            }
        }
    }
    let v2 = v.clone();
    v.rt_spawn(async move {
        let v3 = v2.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let katalog = Katalog::aktualny();
            let sklad = Sklad::predvoleny();
            for m in &katalog.modely {
                if len.as_ref().is_some_and(|p| *p != m.par) {
                    continue;
                }
                if v3
                    .preklad
                    .lock()
                    .unwrap()
                    .model_mut(&m.par)
                    .is_some_and(|x| x.stahuje)
                {
                    continue;
                }
                let najdeny = sklad.najdi(m);
                let rozpracovane = sklad.rozpracovane_bajty(m);
                let mut s = v3.preklad.lock().unwrap();
                if let Some(x) = s.model_mut(&m.par) {
                    x.overuje = false;
                    x.nainstalovany = najdeny.is_some();
                    x.z_iris = najdeny.as_ref().is_some_and(|n| n.zdroj == Zdroj::Iris);
                    x.cesta = najdeny
                        .map(|n| n.cesta.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    x.rozpracovane = rozpracovane;
                }
            }
        })
        .await;
        let mut s = v2.preklad.lock().unwrap();
        s.zistuje = false;
        for m in s.modely.iter_mut() {
            m.overuje = m.overuje && m.stahuje;
        }
    });
}

/// Jazyky titulkov zapnuté v nastaveniach, pre ktoré Kometa prekladá (CS, SK, EN).
fn zapnute_jazyky(n: &Nastavenia) -> Vec<String> {
    n.jazyky_titulkov()
        .into_iter()
        .filter(|j| !katalog::pary_pre_jazyk(j).is_empty())
        .collect()
}

/// Stiahne modely: `pary` (napr. „ru-cs“) alebo jazyky („jazyk:sk“); prázdne = pre zapnuté jazyky
/// titulkov. Vráti, ktoré modely pribudli do radu, a vety s licenciou.
pub fn stiahni(v: &Arc<Vnutro>, ziadost: &[String]) -> Vysledok<Value> {
    let katalog = Katalog::aktualny();
    let mut pary: Vec<String> = vec![];
    let mut pridaj = |p: &str| {
        if !pary.iter().any(|x| x == p) {
            pary.push(p.to_string());
        }
    };
    if ziadost.is_empty() {
        let jazyky = zapnute_jazyky(&v.nastavenia.lock().unwrap());
        if jazyky.is_empty() {
            return Err(Chyba::Ine(
                "Prekladá sa do češtiny, slovenčiny a angličtiny – zapni titulky v niektorom z nich.".into(),
            ));
        }
        for p in katalog::pary_pre_jazyky(&jazyky) {
            pridaj(p);
        }
    }
    for z in ziadost {
        match z.strip_prefix("jazyk:") {
            Some(j) => katalog::pary_pre_jazyk(j).iter().for_each(|p| pridaj(p)),
            None => pridaj(z),
        }
    }
    let mut s = v.preklad.lock().unwrap();
    if s.modely.is_empty() {
        s.modely = stav_z_katalogu(&katalog);
    }
    let mut nove = vec![];
    let mut vety = vec![];
    for p in &pary {
        let Some(m) = katalog.model(p) else {
            return Err(Chyba::Ine(format!("Model {p} Kometa nepozná.")));
        };
        let Some(x) = s.model_mut(p) else { continue };
        if x.nainstalovany || x.stahuje || x.caka {
            continue;
        }
        x.caka = true;
        x.chyba.clear();
        s.rad.push_back(p.clone());
        nove.push(p.clone());
        vety.push(m.veta_licencie());
    }
    if !nove.is_empty() {
        s.text.clear();
    }
    let spustit = !s.bezi && !s.rad.is_empty();
    if spustit {
        s.bezi = true;
        s.zrusenie = CancellationToken::new();
    }
    drop(s);
    if spustit {
        let v2 = v.clone();
        v.rt_spawn(async move { rad(v2).await });
    }
    Ok(json!({"pridane": nove, "vety": vety}))
}

/// Zruší sťahovanie modelov (rozpracovaný súbor ostane – ďalšie stiahnutie pokračuje od neho).
pub fn zrus(v: &Vnutro) {
    let mut s = v.preklad.lock().unwrap();
    s.zrusenie.cancel();
    let rad: Vec<String> = s.rad.drain(..).collect();
    for p in rad {
        if let Some(x) = s.model_mut(&p) {
            x.caka = false;
        }
    }
}

/// Odstráni model stiahnutý Kometou (aj rozpracované sťahovanie). Model z aplikácie IRIS ostane.
pub fn odstran(v: &Arc<Vnutro>, par: &str) -> Vysledok<Value> {
    let katalog = Katalog::aktualny();
    let m = katalog
        .model(par)
        .ok_or_else(|| Chyba::Ine(format!("Model {par} Kometa nepozná.")))?;
    {
        let s = v.preklad.lock().unwrap();
        if s.modely
            .iter()
            .any(|x| x.par == par && (x.stahuje || x.caka))
        {
            return Err(Chyba::Ine(
                "Model sa práve sťahuje – najprv sťahovanie zruš.".into(),
            ));
        }
    }
    let zmazane = Sklad::predvoleny().odstran(m)?;
    {
        let mut s = v.preklad.lock().unwrap();
        if let Some(x) = s.model_mut(par) {
            x.chyba.clear();
            x.rozpracovane = 0;
            if !x.z_iris {
                x.nainstalovany = false;
                x.cesta.clear();
            }
        }
        s.text = if zmazane {
            format!("Model {} je odstránený.", m.nazov())
        } else if s.je_pripraveny(par) {
            format!(
                "Model {} je z aplikácie IRIS – Kometa ho len používa a nemaže.",
                m.nazov()
            )
        } else {
            String::new()
        };
    }
    v.zapis(format!("Preklad titulkov: model {} odstránený", m.nazov()));
    // mohol ostať model z aplikácie IRIS
    zisti(v, Some(par.to_string()));
    Ok(json!({"zmazane": zmazane}))
}

/// Sťahuje modely z radu po jednom.
async fn rad(v: Arc<Vnutro>) {
    let klient = crate::klient::klient(&crate::klient::Nastavenia::default());
    loop {
        let (par, zrusenie) = {
            let mut s = v.preklad.lock().unwrap();
            let Some(par) = s.rad.pop_front() else {
                s.bezi = false;
                break;
            };
            if let Some(x) = s.model_mut(&par) {
                x.caka = false;
                x.stahuje = true;
                x.stiahnute = x.rozpracovane;
                x.chyba.clear();
            }
            (par, s.zrusenie.clone())
        };
        let katalog = Katalog::aktualny();
        let vysledok = match (katalog.model(&par), &klient) {
            (None, _) => Err(Chyba::Ine(format!("Model {par} Kometa nepozná."))),
            (_, Err(e)) => Err(Chyba::Ine(e.to_string())),
            (Some(m), Ok(k)) => {
                v.zapis(format!(
                    "Preklad titulkov: sťahujem {} – {}",
                    m.nazov(),
                    m.veta_licencie()
                ));
                let spojenia = v
                    .nastavenia
                    .lock()
                    .unwrap()
                    .cislo("connections", 4)
                    .clamp(1, 16) as usize;
                let v2 = Arc::downgrade(&v);
                let p2 = par.clone();
                let hlasic: Hlasic = Arc::new(move |u| {
                    if let (Some(v), Udalost::Priebeh { stiahnute, .. }) = (v2.upgrade(), u) {
                        if let Some(x) = v.preklad.lock().unwrap().model_mut(&p2) {
                            x.stiahnute = stiahnute;
                            // celý súbor je stiahnutý – nasleduje overenie súčtu
                            x.overuje = stiahnute >= x.velkost;
                        }
                    }
                });
                let moz = http::Moznosti {
                    spojenia,
                    ocakavana_velkost: Some(m.velkost),
                    zrusenie: zrusenie.clone(),
                    hlasic,
                };
                Sklad::predvoleny()
                    .stiahni(k, m, &katalog.adresa(m), &moz)
                    .await
            }
        };
        let rozpracovane = katalog
            .model(&par)
            .map(|m| Sklad::predvoleny().rozpracovane_bajty(m))
            .unwrap_or(0);
        let nazov = par.to_uppercase().replace('-', " → ");
        let mut s = v.preklad.lock().unwrap();
        let text = match &vysledok {
            Ok(_) => format!("Model {nazov} je stiahnutý a overený."),
            Err(Chyba::Pauza) => {
                "Sťahovanie modelov je zrušené – ďalšie bude pokračovať, kde skončilo.".into()
            }
            Err(e) => e.to_string(),
        };
        if let Some(x) = s.model_mut(&par) {
            x.stahuje = false;
            x.overuje = false;
            x.rozpracovane = rozpracovane;
            match &vysledok {
                Ok(cesta) => {
                    x.nainstalovany = true;
                    x.z_iris = false;
                    x.cesta = cesta.to_string_lossy().into_owned();
                    x.stiahnute = x.velkost;
                }
                Err(Chyba::Pauza) => {}
                Err(e) => x.chyba = e.to_string(),
            }
        }
        s.text = text.clone();
        drop(s);
        v.zapis(format!("Preklad titulkov: {text}"));
    }
}

/// Priečinok prekladov: z nastavení, inak `<priečinok sťahovania>/Preklady`.
pub fn priecinok_prekladov(n: &Nastavenia) -> PathBuf {
    let vlastny = n.text("preklad_priecinok");
    if !vlastny.trim().is_empty() {
        return PathBuf::from(vlastny.trim());
    }
    let mut out = n.text("outdir");
    if out.trim().is_empty() {
        out = nastavenia::predvoleny_vystup()
            .to_string_lossy()
            .into_owned();
    }
    Path::new(out.trim()).join(PRIECINOK_PREKLADOV)
}

/// Počet jadier procesora.
pub fn jadra() -> usize {
    std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
}

/// Predvolený počet vlákien prekladu: polovica jadier (aspoň 1).
pub fn predvolene_vlakna() -> usize {
    (jadra() / 2).max(1)
}

/// Počet vlákien prekladu z nastavení (0 = predvolený).
pub fn vlakna(n: &Nastavenia) -> usize {
    match n.cislo("preklad_vlakna", 0) {
        x if x <= 0 => predvolene_vlakna(),
        x => (x as usize).min(jadra().max(1)),
    }
}

/// Údaje pre okno pri štarte (`init`).
pub fn pre_init() -> Value {
    json!({
        "vydanie": katalog::VYDANIE,
        "jadra": jadra(),
        "vlakna_predvolene": predvolene_vlakna(),
        "jazyky": katalog::JAZYKY.iter().map(|(k, n, p)| json!({"kod": k, "nazov": n, "modely": p})).collect::<Vec<_>>(),
        "upravy": katalog::UPRAVY,
    })
}

/// Stav pre okno (`stav`).
pub fn pre_okno(v: &Vnutro) -> Value {
    let (priecinok, vystup, zapnute, pocet_vlakien) = {
        let n = v.nastavenia.lock().unwrap();
        (
            priecinok_prekladov(&n),
            n.text("outdir"),
            zapnute_jazyky(&n),
            vlakna(&n),
        )
    };
    let s = v.preklad.lock().unwrap();
    let jazyky: Vec<Value> = katalog::JAZYKY
        .iter()
        .map(|(kod, nazov, pary)| {
            let chyba: Vec<&str> = pary.iter().copied().filter(|p| !s.je_pripraveny(p)).collect();
            let velkost: u64 = s
                .modely
                .iter()
                .filter(|m| chyba.contains(&m.par.as_str()))
                .map(|m| m.velkost)
                .sum();
            json!({
                "kod": kod, "nazov": nazov, "modely": pary,
                "pripraveny": chyba.is_empty() && !s.modely.is_empty(),
                "chyba": chyba, "velkost_chyba": velkost,
                "zapnuty": zapnute.iter().any(|z| z == kod),
                "stahuje": s.modely.iter().any(|m| pary.contains(&m.par.as_str()) && (m.stahuje || m.caka)),
            })
        })
        .collect();
    let iny_disk =
        !vystup.trim().is_empty() && modely::iny_disk(&priecinok, Path::new(vystup.trim()));
    json!({
        "modely": s.modely,
        "jazyky": jazyky,
        "bezi": s.bezi,
        "zistuje": s.zistuje,
        "text": s.text,
        "priecinok": priecinok.to_string_lossy(),
        "iny_disk": iny_disk,
        "vlakna": pocet_vlakien,
    })
}
