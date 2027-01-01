//! Získanie titulkov: ciele jazykov → stiahnuté stopy (SRT v dočasnom priečinku) a dôvody, prečo
//! niektoré chýbajú. Jedna cesta pre kartu Jazykové stopy, frontu aj doplnenie titulkov.
//!
//! Poradie zdrojov pre jeden jazyk: titulky autora → rozpoznaná reč v tom jazyku → strojový
//! preklad IRIS ([`Prekladac`]; bez neho sa krok preskočí) → preklad YouTube. Pri origináli sa
//! nič neprekladá. Keď YouTube preklad odmietne, ďalší preklad YouTube sa pri tom jazyku už
//! nepýta (šetrnosť, pozri [`crate::sluzba::titulky`]).
//!
//! IRIS prekladá všetky jazyky, ktoré naň čakajú, naraz po vetách
//! ([`crate::preklad::titulky::preloz_titulky_viac`] – slovenčina z celých českých viet).
//! Podkladom sú titulky originálu (autora, inak rozpoznaná reč – nikdy preklad YouTube), stiahnuté
//! raz. Pri sťahovaní z frontu sa preklad **odloží** ([`Ziadost::odlozit_iris`]): výsledok povie,
//! čo a z čoho preložiť ([`Odlozene`]), a preloží to rad prekladov – sťahovanie na výpočet nečaká.

use super::povod::{self, Stitok};
use crate::chyba::{Chyba, Vysledok};
use crate::jazyk::zaklad;
use crate::media::srt::Titulok;
use crate::sluzba::titulky::{self, Ciel, Pokus, Povod};
use crate::sluzba::zdroje::bezpecny_nazov;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use tokio_util::sync::CancellationToken;

/// Strojový prekladač titulkov (IRIS v [`crate::preklad`]). Kódy jazykov sú ISO 639-1 („ru“).
pub trait Prekladac: Send + Sync {
    /// Cesta prekladu z `z` do `do_` po krokoch, napr. RU→SK = `[("ru","cs"), ("cs","sk")]`;
    /// `None` = tento smer prekladač nevie.
    fn cesta(&self, z: &str, do_: &str) -> Option<Vec<(String, String)>>;
    /// Záznam o pôvode prekladu z `z` do `do_` (modely reťaze, verzia, nastavenia) – uloží sa celý
    /// do štítku stopy. Číta súbory modelov, volaj mimo vlákien async.
    fn povod(&self, _z: &str, _do: &str) -> Option<Value> {
        None
    }
    /// Preloží texty z `z` do `do_` celou cestou (počet a poradie textov zachová). Volá sa mimo
    /// vlákien async (`spawn_blocking`); `zrus` treba priebežne kontrolovať, `priebeh(hotovo,
    /// spolu)` hlási počet preložených textov.
    fn preloz(
        &self,
        z: &str,
        do_: &str,
        texty: &[String],
        zrus: &CancellationToken,
        priebeh: &(dyn Fn(usize, usize) + Sync),
    ) -> Vysledok<Vec<String>>;
}

/// Ktoré jazyky titulkov sa chcú.
#[derive(Clone, Copy, Debug)]
pub enum Ciele<'a> {
    /// „Vybrané jazyky“: CZ, SK, EN (podľa voľby) a originál na konci
    Vybrane {
        jazyky: &'a [String],
        s_originalom: bool,
    },
    /// „K jazykom zvuku“: (kód, je originál) pre každú zvukovú stopu – len CZ, SK, EN a originál
    KZvuku(&'a [(String, bool)]),
}

/// Čo a odkiaľ získať.
pub struct Ziadost<'a> {
    /// údaje o videu z yt-dlp (adresy titulkov)
    pub info: &'a Value,
    /// kedy sa údaje načítali (preklad YouTube sa pýta najskôr minútu potom)
    pub nacitane: Instant,
    pub ciele: Ciele<'a>,
    /// kód pôvodnej zvukovej stopy videa, ak je známy
    pub zvuk_originalu: Option<&'a str>,
    /// aj automatické titulky (rozpoznané a preložené), keď autor nedal vlastné
    pub auto: bool,
    /// jazyky (ISO 639-1), ktoré súbor už má – nepýtajú sa a nechýbajú
    pub uz_ma: &'a [String],
    /// strojový prekladač (IRIS); `None` = krok sa preskočí
    pub prekladac: Option<Arc<dyn Prekladac>>,
    /// preklad IRIS neprekladať hneď, len povedať čo a z čoho ([`Ziskane::odlozene`])
    pub odlozit_iris: bool,
    /// akou cestou sa titulky získavajú (do štítku prekladu), napr. „doplnenie“
    pub sposob: &'static str,
    /// priebeh prekladu IRIS (text, napr. „Prekladám titulky IRIS: CS 132/310“)
    pub priebeh: Option<Priebeh>,
}

/// Kam hlásiť priebeh prekladu IRIS.
pub type Priebeh = Arc<dyn Fn(&str) + Send + Sync>;

/// Text priebehu prekladu: „Prekladám titulky IRIS: CS 132/310“.
pub fn text_priebehu(jazyk: &str, hotovo: usize, spolu: usize) -> String {
    format!(
        "Prekladám titulky IRIS: {} {hotovo}/{spolu}",
        zaklad(jazyk).to_uppercase()
    )
}

/// Preklad IRIS odložený do radu prekladov: z čoho a do ktorých jazykov.
#[derive(Clone, Debug, PartialEq)]
pub struct Odlozene {
    /// jazyk zdroja (originálu), napr. „ru“
    pub z: &'static str,
    /// ciele (kódy ako v cieľoch) v poradí CZ, SK, EN
    pub ciele: Vec<String>,
    /// titulky originálu – podklad prekladu
    pub zdroj: Vec<Titulok>,
    pub povod: Povod,
}

/// Získaná stopa titulkov (súbor SRT v dočasnom priečinku).
#[derive(Clone, Debug, PartialEq)]
pub struct Stopa {
    /// kód jazyka stopy, ako ho dal cieľ (napr. „cs“ alebo kód zvukovej stopy)
    pub kod: String,
    pub cesta: PathBuf,
    pub povod: Povod,
    pub original: bool,
    /// vlastná značka stopy v súbore (pozri [`crate::media::znacka_na_zapis`])
    pub znacka: Option<String>,
}

/// Výsledok: získané stopy a chýbajúce jazyky s dôvodom (v poradí CZ, SK, EN, ostatné).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ziskane {
    pub stopy: Vec<Stopa>,
    pub chybaju: Vec<(String, String)>,
    /// preklad IRIS na neskôr (len pri [`Ziadost::odlozit_iris`])
    pub odlozene: Option<Odlozene>,
    /// titulky originálu, z ktorých sa prekladalo, keď nie sú medzi stopami („Originál“ nie je
    /// zvolený) – odložia sa do evidencie, aby sa video dalo preložiť znova
    pub podklad: Option<Vec<Titulok>>,
}

impl Ziskane {
    /// Kódy chýbajúcich jazykov veľkými písmenami, bez opakovaní (napr. `["SK", "EN"]`).
    pub fn kody(&self) -> Vec<String> {
        let mut kody: Vec<String> = vec![];
        for k in self.chybaju.iter().map(|x| x.0.to_uppercase()) {
            if !kody.contains(&k) {
                kody.push(k);
            }
        }
        kody
    }

    /// Zhrnutie dôvodov, napr. „SK, EN – YouTube automatický preklad odmietol (HTTP 429)“.
    pub fn dovod(&self) -> String {
        titulky::zhrn(&self.chybaju)
    }
}

fn uz_ma(z: &Ziadost, kod: &str) -> bool {
    z.uz_ma.contains(&crate::jazyk::iso639_1(kod))
}

/// Ciele s možnosťami stiahnutia a jazyky bez zdroja (kód, dôvod) – bez sťahovania.
pub fn ciele(z: &Ziadost) -> (Vec<Ciel>, Vec<(String, String)>) {
    let (c, ch) = match z.ciele {
        Ciele::Vybrane {
            jazyky,
            s_originalom,
        } => titulky::vyber(z.info, jazyky, s_originalom, z.zvuk_originalu, z.auto),
        Ciele::KZvuku(zvuky) => {
            let (mut c, mut ch) = (vec![], vec![]);
            for (kod, original) in zvuky {
                if kod.is_empty() {
                    continue;
                }
                match titulky::k_zvuku(z.info, kod, *original, z.zvuk_originalu, z.auto) {
                    Some(Ok(x)) => c.push(x),
                    Some(Err(d)) => ch.push((kod.clone(), d)),
                    // k tomuto jazyku sa titulky nevkladajú (len CZ, SK, EN a originál)
                    None => {}
                }
            }
            (c, ch)
        }
    };
    (
        c.into_iter().filter(|c| !uz_ma(z, &c.kod)).collect(),
        ch.into_iter().filter(|(k, _)| !uz_ma(z, k)).collect(),
    )
}

/// Jeden krok pri jazyku: možnosť zo zdroja (index do `Ciel::moznosti`) alebo preklad IRIS.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Krok {
    Moznost(usize),
    Iris,
}

/// Poradie krokov: autor → rozpoznaná reč → IRIS (ak sa dá) → preklad YouTube.
fn kroky(c: &Ciel, iris: bool) -> Vec<Krok> {
    let mut iris = iris && !c.original;
    let mut out = vec![];
    for (i, m) in c.moznosti.iter().enumerate() {
        if iris && m.povod.je_preklad_zdroja() {
            out.push(Krok::Iris);
            iris = false;
        }
        out.push(Krok::Moznost(i));
    }
    if iris {
        out.push(Krok::Iris);
    }
    out
}

/// Preloží titulky prekladačom po titulkoch (časy ostanú, prázdne preklady sa vynechajú). Pre
/// titulky videí sa používa preklad po vetách [`preloz_iris`]; toto je pre krátke texty.
pub fn preloz_titulky(
    p: &dyn Prekladac,
    z: &str,
    do_: &str,
    zdroj: &[Titulok],
    zrus: &CancellationToken,
) -> Vysledok<Vec<Titulok>> {
    let texty: Vec<String> = zdroj.iter().map(|t| t.text.clone()).collect();
    let preklad = p.preloz(z, do_, &texty, zrus, &|_, _| {})?;
    if preklad.len() != texty.len() {
        return Err(Chyba::Ine(format!(
            "prekladač vrátil {} textov namiesto {}",
            preklad.len(),
            texty.len()
        )));
    }
    Ok(zdroj
        .iter()
        .zip(preklad)
        .map(|(t, text)| Titulok {
            od: t.od,
            do_: t.do_,
            text: text.trim().to_string(),
        })
        .filter(|t| !t.text.is_empty())
        .collect())
}

/// Preloží titulky originálu `zdroj` (jazyk `z`) naraz do všetkých `ciele` po vetách
/// ([`crate::preklad::titulky::preloz_titulky_viac`]: vety sa stavajú raz, slovenčina z celých
/// českých viet, 2 × 42 znakov, časy sa nemenia). Vráti (kód cieľa, titulky) v poradí `ciele`.
/// Počíta – volaj mimo vlákien async. `priebeh(jazyk, hotovo, spolu)` po vetách.
pub fn preloz_iris(
    p: &dyn Prekladac,
    zdroj: &[Titulok],
    z: &str,
    ciele: &[String],
    zrus: &CancellationToken,
    priebeh: &(dyn Fn(&str, usize, usize) + Sync),
) -> Vysledok<Vec<(String, Vec<Titulok>)>> {
    use crate::preklad::titulky::{preloz_titulky_viac, Volby};
    // jediná cesta k prekladaču: text z dabingu do neho nikdy nesmie
    if crate::rec::evidencia::je_z_reci(zdroj) {
        return Err(Chyba::Ine(crate::rec::evidencia::ODMIETNUTE.into()));
    }
    let z = zaklad(z);
    let mut zaklady: Vec<String> = vec![];
    for c in ciele {
        let c = zaklad(c);
        if !zaklady.contains(&c) {
            zaklady.push(c);
        }
    }
    let odkazy: Vec<&str> = zaklady.iter().map(String::as_str).collect();
    let mut preloz = |zo: &str, do_: &str, vety: &[String]| -> Vysledok<Vec<String>> {
        if zrus.is_cancelled() {
            return Err(Chyba::Pauza);
        }
        p.preloz(zo, do_, vety, zrus, &|h, s| priebeh(do_, h, s))
    };
    let hotove = preloz_titulky_viac(zdroj, &z, &odkazy, &mut preloz, &Volby::default())?;
    Ok(ciele
        .iter()
        .filter_map(|c| {
            let t = hotove.iter().find(|h| h.jazyk == zaklad(c))?;
            Some((c.clone(), t.titulky.clone()))
        })
        .collect())
}

/// Preložené titulky jedného jazyka so záznamom o pôvode prekladu.
struct Prelozene {
    kod: String,
    titulky: Vec<Titulok>,
    povod: Value,
}

/// Miesto pre IRIS: prekladač, jazyk originálu (zdroj prekladu) a raz stiahnuté titulky
/// originálu.
struct Iris<'a> {
    prekladac: Arc<dyn Prekladac>,
    /// jazyk originálu z registra (kvôli názvu stopy)
    z: &'static str,
    /// titulky originálu: `None` = ešte sa nesťahovali, `Some(None)` = nie sú
    zdroj: Option<Option<(Povod, Vec<Titulok>)>>,
    ziadost: &'a Ziadost<'a>,
}

impl Iris<'_> {
    fn vie(&self, do_: &str) -> bool {
        let do_ = zaklad(do_);
        do_ != self.z && self.prekladac.cesta(self.z, &do_).is_some()
    }

    /// Titulky originálu (autor, inak rozpoznaná reč) – stiahnu sa najviac raz.
    async fn zdroj(&mut self, zrus: &CancellationToken) -> Vysledok<Option<(Povod, Vec<Titulok>)>> {
        if let Some(z) = &self.zdroj {
            return Ok(z.clone());
        }
        let z = self.ziadost;
        let mut out = None;
        for m in titulky::moznosti(z.info, self.z, true, z.zvuk_originalu, z.auto) {
            let pokus = tokio::select! {
                _ = zrus.cancelled() => return Err(Chyba::Pauza),
                p = titulky::stiahni(&m, z.nacitane) => p,
            };
            if let Ok(t) = pokus {
                out = Some((m.povod, t));
                break;
            }
        }
        self.zdroj = Some(out.clone());
        Ok(out)
    }

    /// Preloží zdroj do jazykov `ciele` naraz. Vonkajšia chyba = zrušenie; vnútorná = dôvod
    /// (platí pre všetky ciele).
    async fn preloz(
        &mut self,
        ciele: &[String],
        zrus: &CancellationToken,
    ) -> Vysledok<Result<Vec<Prelozene>, Pokus>> {
        let Some((_, zdroj)) = self.zdroj(zrus).await? else {
            return Ok(Err(bez_zdroja_iris()));
        };
        let (p, z, ciele2, zr) = (
            self.prekladac.clone(),
            self.z.to_string(),
            ciele.to_vec(),
            zrus.clone(),
        );
        let hlas = self.ziadost.priebeh.clone();
        let r = tokio::task::spawn_blocking(move || {
            let hotove = preloz_iris(&*p, &zdroj, &z, &ciele2, &zr, &|j, h, s| {
                if let Some(f) = &hlas {
                    f(&text_priebehu(j, h, s));
                }
            })?;
            Ok(hotove
                .into_iter()
                .map(|(kod, titulky)| Prelozene {
                    povod: p.povod(&z, &zaklad(&kod)).unwrap_or_default(),
                    kod,
                    titulky,
                })
                .collect())
        })
        .await
        .map_err(|e| Chyba::Ine(format!("preklad sa prerušil: {e}")))?;
        Ok(match r {
            _ if zrus.is_cancelled() => return Err(Chyba::Pauza),
            Err(Chyba::Pauza) => return Err(Chyba::Pauza),
            Ok(t) => Ok(t),
            Err(e) => Err(Pokus::Chyba(format!(
                "strojový preklad IRIS zlyhal: {}",
                e.to_string().lines().next().unwrap_or("")
            ))),
        })
    }
}

fn bez_zdroja_iris() -> Pokus {
    Pokus::Chyba("strojový preklad IRIS nemá z čoho prekladať (titulky originálu chýbajú)".into())
}

/// Stav jedného cieľa počas získavania.
struct Rozpracovany {
    vysledok: Option<Povod>,
    posledny: Option<Pokus>,
    /// kroky po IRIS (preklad YouTube) – záloha, keď IRIS nevyjde
    po_iris: Vec<Krok>,
    caka_na_iris: bool,
    /// štítok strojového prekladu (IRIS aj YouTube)
    znacka: Option<String>,
}

/// Skúša kroky (možnosti zo zdroja) cieľa `c`, kým jeden nevyjde; pri kroku IRIS zastaví a vráti
/// zvyšné kroky. Výsledok uloží do `cesta`.
async fn skusaj(
    z: &Ziadost<'_>,
    c: &Ciel,
    kroky: &[Krok],
    cesta: &Path,
    orig_uz: Option<&(Povod, Vec<Titulok>)>,
    zrus: &CancellationToken,
    r: &mut Rozpracovany,
) -> Vysledok<Option<Vec<Titulok>>> {
    for (n, k) in kroky.iter().enumerate() {
        let m = match k {
            Krok::Iris => {
                r.caka_na_iris = true;
                r.po_iris = kroky[n + 1..].to_vec();
                return Ok(None);
            }
            Krok::Moznost(i) => &c.moznosti[*i],
        };
        // titulky originálu už stiahnuté pre IRIS sa nesťahujú znova
        let pokus = match orig_uz {
            Some((p, t)) if c.original && *p == m.povod => Ok(t.clone()),
            _ => tokio::select! {
                _ = zrus.cancelled() => return Err(Chyba::Pauza),
                p = titulky::stiahni(m, z.nacitane) => p,
            },
        };
        match pokus {
            Ok(t) => match titulky::uloz_srt(&t, cesta).await {
                Ok(()) => {
                    r.vysledok = Some(m.povod);
                    r.znacka = m.povod.je_preklad_zdroja().then(|| {
                        let orig = titulky::jazyk_originalu(z.info, z.zvuk_originalu);
                        Stitok::novy(
                            povod::YOUTUBE,
                            orig.as_deref().unwrap_or(""),
                            &c.kod,
                            z.sposob,
                            Value::Null,
                            &t,
                        )
                        .znacka()
                    });
                    return Ok(Some(t));
                }
                Err(p) => r.posledny = Some(p),
            },
            // odmietnutý preklad: ďalší zdroj (tiež preklad) sa nepýta
            Err(p @ (Pokus::Odmietnute(_) | Pokus::Pozastavene)) => {
                r.posledny = Some(p);
                return Ok(None);
            }
            Err(p) => r.posledny = Some(p),
        }
    }
    Ok(None)
}

/// Získa titulky: pre každý cieľ skúša zdroje v poradí, uloží SRT do `tmp` a pri chýbajúcich
/// zistí dôvod. Jazyky, ktoré prídu na rad pri IRIS, sa preložia naraz (alebo sa odložia,
/// [`Ziadost::odlozit_iris`]); keď IRIS nevyjde, skúsi sa preklad YouTube. Zrušenie =
/// `Chyba::Pauza`.
pub async fn ziskaj(z: &Ziadost<'_>, tmp: &Path, zrus: &CancellationToken) -> Vysledok<Ziskane> {
    let (mut ciele, mut chyba) = ciele(z);
    let orig = titulky::jazyk_originalu(z.info, z.zvuk_originalu);
    let mut iris = match (
        &z.prekladac,
        orig.as_deref().and_then(crate::jazyk::podla_kodu),
    ) {
        (Some(p), Some(j)) => Some(Iris {
            prekladac: p.clone(),
            z: j.kod,
            zdroj: None,
            ziadost: z,
        }),
        _ => None,
    };
    if let Some(i) = &iris {
        // jazyky bez zdroja na YouTube, ktoré vie preložiť IRIS – na svoje miesto v poradí
        let (iris_ano, ostatne): (Vec<_>, Vec<_>) = chyba
            .into_iter()
            .partition(|(k, _)| Some(zaklad(k)) != orig && i.vie(k));
        chyba = ostatne;
        if !iris_ano.is_empty() {
            ciele.extend(iris_ano.into_iter().map(|(kod, _)| Ciel {
                kod,
                original: false,
                moznosti: vec![],
            }));
            ciele.sort_by_key(|c| {
                (
                    c.original,
                    titulky::JAZYKY
                        .iter()
                        .position(|j| zaklad(&c.kod) == *j)
                        .unwrap_or(titulky::JAZYKY.len()),
                )
            });
        }
    }
    let cesty: Vec<PathBuf> = ciele
        .iter()
        .enumerate()
        .map(|(i, c)| tmp.join(format!("t{:02}_{}.srt", i + 1, bezpecny_nazov(&c.kod, 20))))
        .collect();
    // 1. zdroje pred IRIS (autor, rozpoznaná reč); originál – aby sa pre IRIS nesťahoval znova
    let mut stav: Vec<Rozpracovany> = vec![];
    for (i, c) in ciele.iter().enumerate() {
        if zrus.is_cancelled() {
            return Err(Chyba::Pauza);
        }
        let s_iris = iris.as_ref().is_some_and(|x| x.vie(&c.kod));
        let mut r = Rozpracovany {
            vysledok: None,
            posledny: None,
            po_iris: vec![],
            caka_na_iris: false,
            znacka: None,
        };
        let uz = iris.as_ref().and_then(|x| x.zdroj.clone().flatten());
        let t = skusaj(
            z,
            c,
            &kroky(c, s_iris),
            &cesty[i],
            uz.as_ref(),
            zrus,
            &mut r,
        )
        .await?;
        if let (Some(i), Some(t), Some(p)) = (iris.as_mut(), t, r.vysledok) {
            if c.original && zaklad(&c.kod) == i.z && i.zdroj.is_none() {
                i.zdroj = Some(Some((p, t)));
            }
        }
        stav.push(r);
    }
    // 2. IRIS: všetky čakajúce jazyky naraz (alebo odložiť)
    let cakaju: Vec<usize> = (0..ciele.len()).filter(|&i| stav[i].caka_na_iris).collect();
    let mut odlozene = None;
    let mut podklad = None;
    let s_originalom = ciele
        .iter()
        .zip(&stav)
        .any(|(c, r)| c.original && r.vysledok.is_some());
    if let (false, Some(i)) = (cakaju.is_empty(), iris.as_mut()) {
        let kody: Vec<String> = cakaju.iter().map(|&k| ciele[k].kod.clone()).collect();
        if z.odlozit_iris {
            match i.zdroj(zrus).await? {
                Some((povod, zdroj)) => {
                    odlozene = Some(Odlozene {
                        z: i.z,
                        ciele: kody,
                        zdroj,
                        povod,
                    });
                    for &k in &cakaju {
                        stav[k].caka_na_iris = false;
                        stav[k].po_iris.clear();
                    }
                }
                None => {
                    for &k in &cakaju {
                        stav[k].posledny = Some(bez_zdroja_iris());
                    }
                }
            }
        } else {
            match i.preloz(&kody, zrus).await? {
                Ok(hotove) => {
                    if !s_originalom {
                        podklad = i.zdroj.clone().flatten().map(|(_, t)| t);
                    }
                    let original = podklad
                        .as_deref()
                        .map(super::evidencia::odtlacok_textu)
                        .unwrap_or_default();
                    for &k in &cakaju {
                        let Some(p) = hotove
                            .iter()
                            .find(|p| p.kod == ciele[k].kod && !p.titulky.is_empty())
                        else {
                            stav[k].posledny =
                                Some(Pokus::Chyba("strojový preklad IRIS je prázdny".into()));
                            continue;
                        };
                        match titulky::uloz_srt(&p.titulky, &cesty[k]).await {
                            Ok(()) => {
                                stav[k].vysledok = Some(Povod::PrekladIris { z: i.z });
                                let mut s = Stitok::novy(
                                    povod::IRIS,
                                    i.z,
                                    &p.kod,
                                    z.sposob,
                                    p.povod.clone(),
                                    &p.titulky,
                                );
                                s.original = original.clone();
                                stav[k].znacka = Some(s.znacka());
                            }
                            Err(p) => stav[k].posledny = Some(p),
                        }
                    }
                }
                Err(p) => {
                    for &k in &cakaju {
                        stav[k].posledny = Some(p.clone());
                    }
                }
            }
        }
    }
    // 3. kde IRIS nevyšiel: preklad YouTube (zvyšné kroky)
    for &k in &cakaju {
        if stav[k].vysledok.is_some() || stav[k].po_iris.is_empty() {
            continue;
        }
        let kroky = std::mem::take(&mut stav[k].po_iris);
        let mut r = Rozpracovany {
            vysledok: None,
            posledny: stav[k].posledny.take(),
            po_iris: vec![],
            caka_na_iris: false,
            znacka: None,
        };
        skusaj(z, &ciele[k], &kroky, &cesty[k], None, zrus, &mut r).await?;
        stav[k].vysledok = r.vysledok;
        stav[k].posledny = r.posledny;
        stav[k].znacka = r.znacka;
    }
    let mut stopy = vec![];
    let odlozene_kody: Vec<String> = odlozene
        .as_ref()
        .map(|o: &Odlozene| o.ciele.clone())
        .unwrap_or_default();
    for ((c, r), cesta) in ciele.iter().zip(stav).zip(cesty) {
        match r.vysledok {
            Some(povod) => stopy.push(Stopa {
                kod: c.kod.clone(),
                cesta,
                povod,
                original: c.original,
                znacka: r.znacka,
            }),
            None if odlozene_kody.contains(&c.kod) => {}
            None => chyba.push((
                c.kod.clone(),
                r.posledny.map(|p| p.dovod()).unwrap_or_default(),
            )),
        }
    }
    titulky::zorad(&mut chyba);
    Ok(Ziskane {
        stopy,
        chybaju: chyba,
        odlozene,
        podklad,
    })
}

#[cfg(test)]
mod testy {
    use super::*;
    use crate::sluzba::titulky::Moznost;
    use serde_json::json;

    fn m(povod: Povod) -> Moznost {
        Moznost {
            url: "https://www.youtube.com/api/timedtext?v=x".into(),
            pripona: "json3".into(),
            povod,
        }
    }

    #[test]
    fn poradie_zdrojov_s_miestom_pre_iris() {
        let c = |moznosti, original| Ciel {
            kod: "sk".into(),
            original,
            moznosti,
        };
        let rec_a_preklad = c(vec![m(Povod::Rozpoznane), m(Povod::PrekladZdroja)], false);
        assert_eq!(
            kroky(&rec_a_preklad, true),
            vec![Krok::Moznost(0), Krok::Iris, Krok::Moznost(1)],
            "rozpoznaná reč → IRIS → preklad YouTube"
        );
        assert_eq!(
            kroky(&rec_a_preklad, false),
            vec![Krok::Moznost(0), Krok::Moznost(1)],
            "bez prekladača ako doteraz"
        );
        assert_eq!(
            kroky(&c(vec![m(Povod::Autor)], false), true),
            vec![Krok::Moznost(0), Krok::Iris]
        );
        assert_eq!(kroky(&c(vec![], false), true), vec![Krok::Iris]);
        assert_eq!(
            kroky(&c(vec![m(Povod::Rozpoznane)], true), true),
            vec![Krok::Moznost(0)],
            "originál sa neprekladá"
        );
    }

    struct Velke;
    impl Prekladac for Velke {
        fn cesta(&self, z: &str, do_: &str) -> Option<Vec<(String, String)>> {
            (z == "ru").then(|| vec![(z.into(), do_.into())])
        }
        fn preloz(
            &self,
            _z: &str,
            do_: &str,
            texty: &[String],
            _zrus: &CancellationToken,
            priebeh: &(dyn Fn(usize, usize) + Sync),
        ) -> Vysledok<Vec<String>> {
            priebeh(texty.len(), texty.len());
            Ok(texty
                .iter()
                .map(|t| {
                    if t == "-" {
                        String::new()
                    } else {
                        format!("[{do_}] {}", t.to_uppercase())
                    }
                })
                .collect())
        }
    }

    #[test]
    fn preklad_titulkov_zachova_casy() {
        let t = |od, text: &str| Titulok {
            od,
            do_: od + 900,
            text: text.into(),
        };
        let p = preloz_titulky(
            &Velke,
            "ru",
            "sk",
            &[t(0, "привет"), t(1000, "-"), t(2000, "мир")],
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(p, vec![t(0, "[sk] ПРИВЕТ"), t(2000, "[sk] МИР")]);
    }

    #[tokio::test]
    async fn bez_prekladaca_a_bez_zdroja_len_dovody() {
        // video bez titulkov: nič sa nesťahuje, dôvody v poradí CZ, SK, EN, originál
        let info = json!({});
        let jazyky: Vec<String> = titulky::JAZYKY.iter().map(|s| s.to_string()).collect();
        let tmp = std::env::temp_dir();
        let z = Ziadost {
            info: &info,
            nacitane: Instant::now(),
            ciele: Ciele::Vybrane {
                jazyky: &jazyky,
                s_originalom: true,
            },
            zvuk_originalu: Some("ru"),
            auto: true,
            uz_ma: &["sk".to_string()],
            prekladac: None,
            odlozit_iris: false,
            sposob: "skuska",
            priebeh: None,
        };
        let r = ziskaj(&z, &tmp, &CancellationToken::new()).await.unwrap();
        assert!(r.stopy.is_empty());
        assert_eq!(r.kody(), vec!["CS", "EN", "RU"], "SK súbor už má");
        assert_eq!(
            r.dovod(),
            "CS, EN, RU – video nemá titulky (ani automatické)"
        );
        // s prekladačom, ale bez titulkov originálu: IRIS nemá z čoho – dôvod povie prečo
        let z = Ziadost {
            prekladac: Some(Arc::new(Velke)),
            uz_ma: &[],
            ..z
        };
        let r = ziskaj(&z, &tmp, &CancellationToken::new()).await.unwrap();
        assert!(r.stopy.is_empty());
        assert_eq!(
            r.dovod(),
            "CS, SK, EN – strojový preklad IRIS nemá z čoho prekladať (titulky originálu chýbajú); \
             RU – video nemá titulky (ani automatické)"
        );
        // k jazykom zvuku: poľština sa nevkladá, čeština chýba
        let zvuky = vec![("pl".to_string(), false), ("cs".to_string(), false)];
        let z = Ziadost {
            ciele: Ciele::KZvuku(&zvuky),
            prekladac: None,
            ..z
        };
        let (c, ch) = ciele(&z);
        assert!(c.is_empty());
        assert_eq!(
            ch,
            vec![(
                "cs".to_string(),
                "video nemá titulky (ani automatické)".to_string()
            )]
        );
    }

    /// Napodobený server titulkov: na každú požiadavku vráti `telo` (json3) a zapíše cestu.
    async fn server(telo: &'static str, cesty: Arc<std::sync::Mutex<Vec<String>>>) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let adresa = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                let cesty = cesty.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let mut prijate = vec![];
                    while !prijate.windows(4).any(|w| w == b"\r\n\r\n") {
                        match s.read(&mut buf).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => prijate.extend_from_slice(&buf[..n]),
                        }
                    }
                    let riadok = String::from_utf8_lossy(&prijate);
                    let cesta = riadok.split_whitespace().nth(1).unwrap_or("").to_string();
                    cesty.lock().unwrap().push(cesta);
                    let hlava = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        telo.len()
                    );
                    let _ = s.write_all(hlava.as_bytes()).await;
                    let _ = s.write_all(telo.as_bytes()).await;
                    let _ = s.shutdown().await;
                });
            }
        });
        adresa
    }

    const RU: &str = r#"{"events":[{"tStartMs":0,"dDurationMs":1500,"segs":[{"utf8":"привет мир"}]},
        {"tStartMs":3500,"dDurationMs":1500,"segs":[{"utf8":"как дела"}]}]}"#;

    #[tokio::test]
    async fn iris_naraz_pre_vsetky_jazyky_aj_odlozene() {
        let cesty = Arc::new(std::sync::Mutex::new(vec![]));
        let a = server(RU, cesty.clone()).await;
        // ruské video: rozpoznaná reč RU, preklad YouTube do CS (tlang) – IRIS ide pred ním
        let info = json!({"automatic_captions": {
            "ru-orig": [{"ext": "json3", "url": format!("{a}/tt?lang=ru&fmt=json3")}],
            "cs": [{"ext": "json3", "url": format!("{a}/tt?lang=ru&fmt=json3&tlang=cs")}]}});
        let jazyky: Vec<String> = vec!["cs".into(), "sk".into()];
        let tmp = std::env::temp_dir().join(format!("kometa-ziskaj-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let hlasene = Arc::new(std::sync::Mutex::new(vec![]));
        let h2 = hlasene.clone();
        let z = Ziadost {
            info: &info,
            nacitane: Instant::now(),
            ciele: Ciele::Vybrane {
                jazyky: &jazyky,
                s_originalom: true,
            },
            zvuk_originalu: Some("ru"),
            auto: true,
            uz_ma: &[],
            prekladac: Some(Arc::new(Velke)),
            odlozit_iris: false,
            sposob: "skuska",
            priebeh: Some(Arc::new(move |t: &str| {
                h2.lock().unwrap().push(t.to_string())
            })),
        };
        let r = ziskaj(&z, &tmp, &CancellationToken::new()).await.unwrap();
        let povody: Vec<(String, Povod)> =
            r.stopy.iter().map(|s| (s.kod.clone(), s.povod)).collect();
        assert_eq!(
            povody,
            vec![
                ("cs".into(), Povod::PrekladIris { z: "ru" }),
                ("sk".into(), Povod::PrekladIris { z: "ru" }),
                ("ru".into(), Povod::Rozpoznane),
            ]
        );
        assert!(r.chybaju.is_empty() && r.odlozene.is_none());
        let c = cesty.lock().unwrap().clone();
        assert_eq!(
            c.len(),
            1,
            "originál sa stiahne raz, preklad YouTube sa nepýta: {c:?}"
        );
        assert!(!c[0].contains("tlang"));
        let srt = std::fs::read_to_string(&r.stopy[1].cesta).unwrap();
        // SK sa prekladá z českých viet (reťaz RU → CS → SK)
        assert!(srt.contains("[sk] [CS] ПРИВЕТ МИР"), "{srt}");
        assert!(hlasene
            .lock()
            .unwrap()
            .iter()
            .any(|t| t == "Prekladám titulky IRIS: CS 2/2"));
        // odložené: nič sa neprekladá, výsledok povie z čoho a do čoho
        cesty.lock().unwrap().clear();
        let z = Ziadost {
            odlozit_iris: true,
            sposob: "skuska",
            ciele: Ciele::Vybrane {
                jazyky: &jazyky,
                s_originalom: false,
            },
            ..z
        };
        let r = ziskaj(&z, &tmp, &CancellationToken::new()).await.unwrap();
        assert!(r.stopy.is_empty() && r.chybaju.is_empty());
        let o = r.odlozene.expect("odložené");
        assert_eq!(
            (o.z, o.ciele.clone(), o.povod),
            ("ru", jazyky.clone(), Povod::Rozpoznane)
        );
        assert_eq!(o.zdroj.len(), 2);
        assert_eq!(
            cesty.lock().unwrap().len(),
            1,
            "titulky originálu ako podklad (bez tlang)"
        );
        // IRIS zlyhá → záloha preklad YouTube
        struct Zly;
        impl Prekladac for Zly {
            fn cesta(&self, _z: &str, _do: &str) -> Option<Vec<(String, String)>> {
                Some(vec![])
            }
            fn preloz(
                &self,
                _z: &str,
                _do: &str,
                _t: &[String],
                _zr: &CancellationToken,
                _p: &(dyn Fn(usize, usize) + Sync),
            ) -> Vysledok<Vec<String>> {
                Err(Chyba::Ine("model sa nedá načítať".into()))
            }
        }
        let z = Ziadost {
            odlozit_iris: false,
            sposob: "skuska",
            prekladac: Some(Arc::new(Zly)),
            priebeh: None,
            ..z
        };
        crate::sluzba::titulky::vynuluj_pauzu();
        let r = ziskaj(&z, &tmp, &CancellationToken::new()).await.unwrap();
        let povody: Vec<(String, Povod)> =
            r.stopy.iter().map(|s| (s.kod.clone(), s.povod)).collect();
        assert_eq!(
            povody,
            vec![
                ("cs".into(), Povod::PrekladZdroja),
                ("sk".into(), Povod::PrekladZdroja)
            ],
            "SK odvodené z reči originálu (tlang)"
        );
        assert!(r.chybaju.is_empty());
        assert!(cesty.lock().unwrap().iter().any(|c| c.contains("tlang=sk")));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
