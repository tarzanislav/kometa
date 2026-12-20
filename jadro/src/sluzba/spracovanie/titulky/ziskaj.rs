//! Získanie titulkov: ciele jazykov → stiahnuté stopy (SRT v dočasnom priečinku) a dôvody, prečo
//! niektoré chýbajú. Jedna cesta pre kartu Jazykové stopy, frontu aj doplnenie titulkov.
//!
//! Poradie zdrojov pre jeden jazyk: titulky autora → rozpoznaná reč v tom jazyku → strojový
//! preklad IRIS ([`Prekladac`], zatiaľ ho nikto nedodáva – vtedy sa krok preskočí) → preklad
//! YouTube. Pri origináli sa nič neprekladá. Keď YouTube preklad odmietne, ďalší preklad
//! YouTube sa pri tom jazyku už nepýta (šetrnosť, pozri [`crate::sluzba::titulky`]).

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
    /// Preloží texty z `z` do `do_` celou cestou (počet a poradie textov zachová). Volá sa mimo
    /// vlákien async (`spawn_blocking`); `zrus` treba priebežne kontrolovať, `priebeh(hotovo,
    /// spolu)` hlási počet preložených textov.
    fn preloz(
        &self,
        z: &str,
        do_: &str,
        texty: &[String],
        zrus: &CancellationToken,
        priebeh: &dyn Fn(usize, usize),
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
}

/// Získaná stopa titulkov (súbor SRT v dočasnom priečinku).
#[derive(Clone, Debug, PartialEq)]
pub struct Stopa {
    /// kód jazyka stopy, ako ho dal cieľ (napr. „cs“ alebo kód zvukovej stopy)
    pub kod: String,
    pub cesta: PathBuf,
    pub povod: Povod,
    pub original: bool,
}

/// Výsledok: získané stopy a chýbajúce jazyky s dôvodom (v poradí CZ, SK, EN, ostatné).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ziskane {
    pub stopy: Vec<Stopa>,
    pub chybaju: Vec<(String, String)>,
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

/// Preloží titulky prekladačom (časy ostanú, prázdne preklady sa vynechajú).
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

    async fn preloz(
        &mut self,
        do_: &str,
        zrus: &CancellationToken,
    ) -> Vysledok<Result<Vec<Titulok>, Pokus>> {
        let Some((_, zdroj)) = self.zdroj(zrus).await? else {
            return Ok(Err(Pokus::Chyba(
                "strojový preklad IRIS nemá z čoho prekladať (titulky originálu chýbajú)".into(),
            )));
        };
        let (p, z, do_, zr) = (
            self.prekladac.clone(),
            self.z.to_string(),
            zaklad(do_),
            zrus.clone(),
        );
        let r = tokio::task::spawn_blocking(move || preloz_titulky(&*p, &z, &do_, &zdroj, &zr))
            .await
            .map_err(|e| Chyba::Ine(format!("preklad sa prerušil: {e}")))?;
        Ok(match r {
            _ if zrus.is_cancelled() => return Err(Chyba::Pauza),
            Ok(t) if !t.is_empty() => Ok(t),
            Ok(_) => Err(Pokus::Chyba("strojový preklad IRIS je prázdny".into())),
            Err(e) => Err(Pokus::Chyba(format!(
                "strojový preklad IRIS zlyhal: {}",
                e.to_string().lines().next().unwrap_or("")
            ))),
        })
    }
}

/// Získa titulky: pre každý cieľ skúša zdroje v poradí, uloží SRT do `tmp` a pri chýbajúcich
/// zistí dôvod. Zrušenie = `Chyba::Pauza`.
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
    let mut stopy = vec![];
    for (i, c) in ciele.iter().enumerate() {
        if zrus.is_cancelled() {
            return Err(Chyba::Pauza);
        }
        let cesta = tmp.join(format!("t{:02}_{}.srt", i + 1, bezpecny_nazov(&c.kod, 20)));
        let mut vysledok = None;
        let mut posledny: Option<Pokus> = None;
        let s_iris = iris.as_ref().is_some_and(|x| x.vie(&c.kod));
        for k in kroky(c, s_iris) {
            let (povod, pokus) = match k {
                Krok::Moznost(n) => {
                    let m = &c.moznosti[n];
                    // titulky originálu už stiahnuté pre IRIS sa nesťahujú znova
                    let uz = match (&iris, c.original) {
                        (
                            Some(Iris {
                                zdroj: Some(Some((p, t))),
                                ..
                            }),
                            true,
                        ) if *p == m.povod => Some(t.clone()),
                        _ => None,
                    };
                    let pokus = match uz {
                        Some(t) => Ok(t),
                        None => tokio::select! {
                            _ = zrus.cancelled() => return Err(Chyba::Pauza),
                            p = titulky::stiahni(m, z.nacitane) => p,
                        },
                    };
                    (m.povod, pokus)
                }
                Krok::Iris => {
                    let i = iris.as_mut().expect("krok IRIS len s prekladačom");
                    (Povod::PrekladIris { z: i.z }, i.preloz(&c.kod, zrus).await?)
                }
            };
            match pokus {
                Ok(t) => match titulky::uloz_srt(&t, &cesta).await {
                    Ok(()) => {
                        vysledok = Some(povod);
                        break;
                    }
                    Err(p) => posledny = Some(p),
                },
                // odmietnutý preklad: ďalší zdroj (tiež preklad) sa nepýta
                Err(p @ (Pokus::Odmietnute(_) | Pokus::Pozastavene)) => {
                    posledny = Some(p);
                    break;
                }
                Err(p) => posledny = Some(p),
            }
        }
        match vysledok {
            Some(povod) => stopy.push(Stopa {
                kod: c.kod.clone(),
                cesta,
                povod,
                original: c.original,
            }),
            None => chyba.push((
                c.kod.clone(),
                posledny.map(|p| p.dovod()).unwrap_or_default(),
            )),
        }
    }
    titulky::zorad(&mut chyba);
    Ok(Ziskane {
        stopy,
        chybaju: chyba,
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
            priebeh: &dyn Fn(usize, usize),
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
}
