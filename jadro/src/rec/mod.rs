//! Prepis reči: titulky z českého alebo slovenského dabingu, celé na tomto počítači.
//!
//! Postup ([`prepis`]): zvuková stopa na 16 kHz mono ([`zvuk`]) → úseky reči a okná ([`okna`]) →
//! prepis pomocníkom `kometa-rec` ([`pomocnik`]) → overenie podozrivých miest ([`kontrola`]) → časy
//! slov ([`slova`], [`casy`]) → mená z názvu ([`mena`]) → titulky ([`delenie`]).
//!
//! **Presný režim** berie text z presnejšieho modelu a časy slov z Parakeetu, **rýchly** berie všetko
//! z Parakeetu ([`katalog`]).
//!
//! **Súkromie:** nič neodchádza z počítača a text prepisu nejde do denníka ani do chybových hlásení.
//! Dočasný zvuk sa zmaže po skončení, zrušení aj (pri ďalšom prepise) po páde. Rozpracovaný prepis
//! okien ostane po prerušení v `~/.kometa/rec/praca`, aby sa dalo pokračovať; po dokončení, na
//! požiadanie ([`zahod`]) a po [`STARE`] sa zmaže.
//!
//! **Nikdy sa z neho neprekladá:** titulky sú prepis dabingu, nie originál – pozri [`evidencia`].

pub mod casy;
pub mod delenie;
pub mod evidencia;
pub mod katalog;
pub mod kontrola;
pub mod mena;
pub mod okna;
pub mod pomocnik;
pub mod slova;
pub mod zvuk;

use crate::chyba::{Chyba, Vysledok};
use crate::media::srt::{na_srt, Titulok};
use crate::sluzba::spracovanie::titulky::evidencia::zapis_json;
use okna::Okno;
use pomocnik::{Pomocnik, Prepis};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use slova::Slovo;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// Zmena postupu, po ktorej sa nedá nadviazať na rozpracovaný prepis.
const VERZIA_PRACE: u32 = 1;
/// Po takom čase sa nedokončený prepis zmaže.
pub const STARE: Duration = Duration::from_secs(30 * 24 * 3600);

/// `~/.kometa/rec`
pub fn koren() -> PathBuf {
    crate::sluzba::nastavenia::priecinok_nastaveni().join("rec")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rezim {
    Presny,
    Rychly,
}

/// Čo prepísať.
#[derive(Clone, Debug)]
pub struct Ziadost {
    pub subor: PathBuf,
    /// „cs“ alebo „sk“
    pub jazyk: String,
    pub rezim: Rezim,
    /// zvuková stopa (od 1); `None` = podľa jazyka
    pub stopa: Option<usize>,
    /// priečinok modelov; `None` = `~/.kometa/rec/modely`
    pub modely: Option<PathBuf>,
    /// výsledok; `None` = `<video>.<jazyk>.srt`
    pub vystup: Option<PathBuf>,
    /// existujúci súbor sa smie prepísať
    pub prepisat: bool,
    /// málo pamäte: menší model slovenčiny, čeština bez tretieho modelu
    pub malo_pamate: bool,
    /// presný režim bez tretieho modelu (čeština niekoľkonásobne rýchlejšie, o niečo menej presne)
    pub bez_tretieho: bool,
    pub vlakna: Option<usize>,
    /// id úlohy okna: jej rozpracovaná práca sa po zrušení zmaže ([`zmaz_pracu`])
    pub uloha: Option<String>,
}

/// Priebeh pre človeka: čo sa robí a podiel 0–1.
pub type Priebeh<'a> = &'a (dyn Fn(&str, f64) + Send + Sync);

/// Hotový prepis.
#[derive(Clone, Debug, Default)]
pub struct Vysledny {
    pub subor: PathBuf,
    pub titulkov: usize,
    /// časy (ms) miest, kde si prepis nebol istý
    pub neiste: Vec<i64>,
    pub opravene_mena: usize,
    pub prirychle: usize,
    pub upozornenia: Vec<String>,
}

/// Priečinok rozpracovaného prepisu. Zvuk sa zmaže vždy, aj pri chybe.
struct Praca {
    dir: PathBuf,
    _zamok: Option<std::fs::File>,
}

impl Drop for Praca {
    fn drop(&mut self) {
        zmaz_zvuk(&self.dir);
    }
}

fn zmaz_zvuk(dir: &Path) {
    for m in ["zvuk.raw", "stred.raw", "okna.jsonl", "vad.bin"] {
        let _ = std::fs::remove_file(dir.join(m));
    }
}

fn kluc(z: &Ziadost, stopa: usize, modely: &[(PathBuf, u64)]) -> Vysledok<String> {
    let s = std::fs::metadata(&z.subor)?;
    let cas = s
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis());
    let cesta = std::fs::canonicalize(&z.subor).unwrap_or_else(|_| z.subor.clone());
    let t = format!(
        "{VERZIA_PRACE}|{}|{}|{cas}|{stopa}|{}|{modely:?}",
        cesta.display(),
        s.len(),
        z.jazyk
    );
    Ok(Sha256::digest(t.as_bytes())[..12]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

impl Praca {
    /// Otvorí prácu `kluc`; naraz beží jeden prepis. Uprace zvyšky po páde a staré nedokončené prepisy.
    async fn otvor(kluc: &str, zrus: &CancellationToken, priebeh: Priebeh<'_>) -> Vysledok<Self> {
        let vsetky = koren().join("praca");
        std::fs::create_dir_all(&vsetky)?;
        let f = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(koren().join("zamok"))?;
        let mut povedane = false;
        let zamok = loop {
            match f.try_lock() {
                Ok(()) => break Some(f),
                // disk zámky nepozná – pokračuje sa bez neho
                Err(std::fs::TryLockError::Error(_)) => break None,
                Err(std::fs::TryLockError::WouldBlock) => {
                    if !std::mem::replace(&mut povedane, true) {
                        priebeh("Čakám, kým skončí iný prepis…", 0.0);
                    }
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_millis(500)) => {}
                        _ = zrus.cancelled() => return Err(Chyba::Pauza),
                    }
                }
            }
        };
        if zamok.is_some() {
            for d in std::fs::read_dir(&vsetky)?.flatten() {
                zmaz_zvuk(&d.path());
                let stare = d
                    .metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .is_some_and(|t| t > STARE);
                if stare && d.file_name() != kluc {
                    let _ = std::fs::remove_dir_all(d.path());
                }
            }
        }
        let dir = vsetky.join(kluc);
        std::fs::create_dir_all(&dir)?;
        Ok(Self { dir, _zamok: zamok })
    }

    fn citaj<T: for<'a> Deserialize<'a>>(&self, meno: &str) -> Option<T> {
        serde_json::from_slice(&std::fs::read(self.dir.join(meno)).ok()?).ok()
    }
}

/// Súbor v priečinku práce s id úlohy okna. Práca bez neho patrí príkazu `kometa prepis`.
const ULOHA: &str = "uloha.txt";

fn prace_uloh() -> Vec<(PathBuf, String)> {
    std::fs::read_dir(koren().join("praca"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|d| {
            let id = std::fs::read_to_string(d.path().join(ULOHA)).ok()?;
            Some((d.path(), id))
        })
        .collect()
}

/// Zmaže rozpracovaný text aj zvuk úloh okna, pre ktoré `ma_zmiznut` povie áno (podľa id).
pub fn zmaz_pracu(ma_zmiznut: impl Fn(&str) -> bool) {
    for (dir, id) in prace_uloh() {
        if ma_zmiznut(&id) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Zmaže rozpracované prepisy (text, ktorý po prerušení ostal na disku).
pub fn zahod() -> std::io::Result<usize> {
    let Ok(d) = std::fs::read_dir(koren().join("praca")) else {
        return Ok(0);
    };
    let mut n = 0;
    for x in d.flatten() {
        std::fs::remove_dir_all(x.path())?;
        n += 1;
    }
    Ok(n)
}

/// Hotové okná modelu uložené na disku: riadky `[index, prepis]`, každý hneď po prepísaní.
struct Hotove {
    cesta: PathBuf,
    okna: BTreeMap<usize, Prepis>,
}

impl Hotove {
    fn nacitaj(dir: &Path, model: &str) -> Self {
        let cesta = dir.join(format!("{model}.jsonl"));
        let okna = std::fs::read_to_string(&cesta)
            .unwrap_or_default()
            .lines()
            // posledný riadok mohol po výpadku ostať nedopísaný
            .filter_map(|r| serde_json::from_str::<(usize, Prepis)>(r).ok())
            .collect();
        Self { cesta, okna }
    }

    fn pridaj(&mut self, i: usize, p: Prepis) -> Vysledok<()> {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.cesta)?;
        // nedopísaný riadok po výpadku nesmie pokaziť nový
        let r = format!("\n{}", serde_json::to_string(&(i, &p)).unwrap_or_default());
        f.write_all(r.as_bytes())?;
        self.okna.insert(i, p);
        Ok(())
    }
}

/// Cesta výsledku; existujúci súbor bez dovolenia je chyba.
fn ciel(z: &Ziadost) -> Vysledok<PathBuf> {
    let c = z
        .vystup
        .clone()
        .unwrap_or_else(|| z.subor.with_extension(format!("{}.srt", z.jazyk)));
    let rovnaky = std::fs::canonicalize(&c)
        .ok()
        .is_some_and(|a| std::fs::canonicalize(&z.subor).is_ok_and(|b| a == b));
    if rovnaky {
        return Err(Chyba::Ine("Výsledok nemôže prepísať samotné video.".into()));
    }
    if c.exists() && !z.prepisat {
        return Err(Chyba::Ine(format!(
            "Súbor {} už existuje a nič sa neprepísalo. Premenuj ho, zadaj iný voľbou --vystup, alebo ho nahraď voľbou --prepisat.",
            c.display()
        )));
    }
    Ok(c)
}

fn uloz(c: &Path, t: &[Titulok], prepisat: bool) -> Vysledok<()> {
    let text = na_srt(t);
    if prepisat {
        return Ok(
            crate::sluzba::spracovanie::titulky::evidencia::zapis_trvalo(c, text.as_bytes())?,
        );
    }
    // `create_new`: súbor, ktorý medzitým vznikol, sa neprepíše
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(c)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => Chyba::Ine(format!(
                "Súbor {} medzitým vznikol – nič sa neprepísalo.",
                c.display()
            )),
            _ => e.into(),
        })?;
    if let Err(e) = f.write_all(text.as_bytes()).and_then(|()| f.sync_all()) {
        drop(f);
        let _ = std::fs::remove_file(c);
        return Err(e.into());
    }
    Ok(())
}

/// Pred otvorením: súbor musí mať veľkosť a SHA-256 zapísané v programe (výsledok sa pamätá, kým sa
/// veľkosť a čas súboru nezmenia). Nesprávny súbor sa odmietne, nie zmaže – mohol ho vložiť človek.
/// Model bez súčtu (nezverejnený) sa dá použiť len z priečinka, ktorý človek zadal sám.
fn over_model(dir: &Path, m: &katalog::Model, c: &Path, zadany: bool) -> Vysledok<()> {
    use crate::sluzba::rec_modely::{sklad, skladovy, NEZVEREJNENE};
    let Some((s, _)) = skladovy(m) else {
        return if zadany {
            Ok(())
        } else {
            Err(Chyba::Ine(NEZVEREJNENE.into()))
        };
    };
    sklad(Some(dir)).over(c, &s).map_err(|_| {
        Chyba::Ine(format!(
            "Súbor {} nie je model, ktorý Kometa pozná (nesedí veľkosť alebo kontrolný súčet), preto ho nepoužijem. Zmaž ho a stiahni model znova.",
            c.display()
        ))
    })
}

fn najdi_modely(z: &Ziadost, zostava: &katalog::Zostava) -> Vysledok<Vec<(PathBuf, u64)>> {
    let dir = z.modely.clone().unwrap_or_else(|| koren().join("modely"));
    let mut out = vec![];
    let mut chyba = vec![];
    for m in zostava.modely() {
        let c = dir.join(m.subor);
        match std::fs::metadata(&c) {
            Ok(s) if s.is_file() => {
                over_model(&dir, m, &c, z.modely.is_some())?;
                out.push((c, s.len()));
            }
            _ => chyba.push(format!("{} (asi {} MB)", m.subor, m.mb)),
        }
    }
    if chyba.is_empty() {
        return Ok(out);
    }
    Err(Chyba::Ine(format!(
        "V priečinku {} chýbajú modely na prepis: {}.",
        dir.display(),
        chyba.join(", ")
    )))
}

fn vlakna(z: &Ziadost) -> usize {
    z.vlakna.unwrap_or_else(|| {
        let n = std::thread::available_parallelism().map_or(4, std::num::NonZeroUsize::get);
        // výpočet brzdí pamäť: druhé vlákno jadra nepomáha
        if n >= 8 {
            (n / 2).min(8)
        } else {
            n
        }
    })
}

/// Podiel priebehu, ktorý zaberie príprava zvuku a hľadanie reči.
const PRIPRAVA: f64 = 0.04;

/// Prepíše reč a uloží titulky. Zrušenie vráti [`Chyba::Pauza`], ďalšie spustenie pokračuje.
pub async fn prepis(
    z: &Ziadost,
    ff: &Path,
    zrus: &CancellationToken,
    priebeh: Priebeh<'_>,
) -> Vysledok<Vysledny> {
    if !z.subor.is_file() {
        return Err(Chyba::Ine(format!(
            "Súbor neexistuje: {}",
            z.subor.display()
        )));
    }
    let zostava = katalog::zostava(&z.jazyk, z.rezim, z.malo_pamate, z.bez_tretieho)
        .ok_or_else(|| Chyba::Ine("Prepis vie češtinu (cs) a slovenčinu (sk).".into()))?;
    let c = ciel(z)?;
    priebeh("Overujem modely…", 0.0);
    let modely = {
        let (z, zostava) = (z.clone(), zostava.clone());
        tokio::task::spawn_blocking(move || najdi_modely(&z, &zostava))
            .await
            .map_err(|e| Chyba::Ine(format!("overenie modelov: {e}")))??
    };
    let p = Pomocnik::najdi(vlakna(z))?;
    p.over().await?;
    let zdroj = zvuk::zdroj(ff, &z.subor, &z.jazyk, z.stopa).await?;
    let k = kluc(z, zdroj.vyber.poradie, &modely)?;
    let praca = Praca::otvor(&k, zrus, priebeh).await?;
    if let Some(id) = &z.uloha {
        // prácu, ktorú začal príkaz `kometa prepis`, si okno neprivlastní
        let dir = &praca.dir;
        if dir.join(ULOHA).is_file() || std::fs::read_dir(dir)?.next().is_none() {
            std::fs::write(dir.join(ULOHA), id)?;
        }
    }

    priebeh("Pripravujem zvuk…", 0.0);
    let (raw, ms) = zvuk::priprav(ff, &z.subor, &zdroj.vyber, &praca.dir, zrus).await?;
    let mut upozornenia: Vec<String> = zdroj.vyber.upozornenie.iter().cloned().collect();
    if let Some(t) = zdroj
        .trvanie_ms
        .filter(|t| (t - ms).abs() > 5_000.max(t / 20))
    {
        upozornenia.push(format!(
            "Zvuk má {} a súbor {} – časti bez zvuku ostanú bez titulkov.",
            cas(ms),
            cas(t)
        ));
    }
    priebeh("Hľadám reč…", PRIPRAVA / 2.0);
    let useky: Vec<(i64, i64)> = match praca.citaj("useky.json") {
        Some(u) => u,
        None => {
            let m = praca.dir.join("vad.bin");
            tokio::fs::write(&m, katalog::VAD).await?;
            let u = p.vad(&m, &raw, zrus).await?;
            zapis_json(&praca.dir.join("useky.json"), &u)?;
            u
        }
    };
    let okna = okna::spoj(&useky);
    if okna.is_empty() {
        let _ = std::fs::remove_dir_all(&praca.dir);
        return Err(Chyba::Ine(
            "V zvuku sa nenašla žiadna reč – titulky nevznikli.".into(),
        ));
    }

    // prepis všetkými modelmi zostavy po oknách
    let spolu: f64 = zostava.modely().map(|m| m.vaha).sum();
    let mut hotovo = 0.0;
    let mut prepisy: Vec<Vec<Prepis>> = vec![];
    let posledny = zostava.modely().count();
    for (n, (m, (cesta, _))) in zostava.modely().zip(&modely).enumerate() {
        let mut h = Hotove::nacitaj(&praca.dir, m.subor);
        let zvysok: Vec<(usize, i64, i64)> = okna
            .iter()
            .enumerate()
            .filter(|(i, _)| !h.okna.contains_key(i))
            .map(|(i, o)| (i, o.od, o.do_))
            .collect();
        let co = if posledny == 1 {
            "Prepisujem".to_string()
        } else {
            format!("Prepisujem ({}/{posledny})", n + 1)
        };
        let hlas = |hotovych: usize| {
            let podiel = (hotovo + m.vaha * hotovych as f64 / okna.len() as f64) / spolu;
            let kde = okna.get(hotovych).map_or(ms, |o| o.od);
            priebeh(
                &format!("{co}: {} z {}", cas(kde), cas(ms)),
                PRIPRAVA + (0.97 - PRIPRAVA) * podiel,
            );
        };
        hlas(h.okna.len());
        p.prepis(
            cesta,
            m.mb,
            &raw,
            &z.jazyk,
            &zvysok,
            &praca.dir.join("okna.jsonl"),
            zrus,
            |i, r| {
                h.pridaj(i, r)?;
                hlas(h.okna.len());
                Ok(())
            },
        )
        .await?;
        hotovo += m.vaha;
        prepisy.push(
            (0..okna.len())
                .map(|i| h.okna.remove(&i).unwrap_or_default())
                .collect(),
        );
    }

    let mut casti = posklad(&zostava, &okna, &prepisy);
    if zostava.hlavny.is_some() {
        priebeh("Overujem miesta, ktorými si nie som istý…", 0.97);
        over_znova(&mut casti, &p, &zostava, &modely, &raw, z, &praca, zrus).await?;
    }
    priebeh("Skladám titulky…", 0.99);
    let mena = mena::z_textov(&zdroj.nazov, &zdroj.popis);
    let jazyk = z.jazyk.clone();
    let (t, neiste, opravene_mena) = tokio::task::spawn_blocking(move || -> Vysledok<_> {
        let mut neiste = vec![];
        let mut opravene = 0;
        let mut vsetky: Vec<Slovo> = vec![];
        for c in casti {
            let (s, neiste_tu, mien) = c.hotove_slova(&raw, &mena)?;
            if neiste_tu {
                neiste.push(c.okno.od);
            }
            opravene += mien;
            vsetky.extend(s);
        }
        Ok((delenie::titulky(&vsetky, &jazyk), neiste, opravene))
    })
    .await
    .map_err(|e| Chyba::Ine(format!("skladanie titulkov: {e}")))??;
    if t.is_empty() {
        let _ = std::fs::remove_dir_all(&praca.dir);
        return Err(Chyba::Ine(
            "Z reči sa nepodarilo nič prepísať – titulky nevznikli.".into(),
        ));
    }
    // evidencia skôr než súbor: titulky z dabingu nesmú ani na chvíľu vyzerať ako originál
    evidencia::zapis(&t)?;
    uloz(&c, &t, z.prepisat)?;
    let _ = std::fs::remove_dir_all(&praca.dir);
    priebeh("Hotovo", 1.0);
    Ok(Vysledny {
        subor: c,
        titulkov: t.len(),
        prirychle: delenie::prirychle(&t),
        neiste,
        opravene_mena,
        upozornenia,
    })
}

/// „1:02:03“ alebo „2:03“
pub fn cas(ms: i64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Časť zvuku s prepismi modelov.
struct Cast {
    okno: Okno,
    casovy: Vec<Slovo>,
    /// text hlavného modelu po slovách (v rýchlom režime prázdny)
    hlavny: Option<Vec<String>>,
    treti: Option<Vec<String>>,
    /// výsledok už raz overeného miesta
    overene: bool,
}

impl Cast {
    fn rec_ms(&self) -> i64 {
        self.okno.rec.iter().map(|r| r.1 - r.0).sum()
    }

    fn casove_slova(&self) -> Vec<String> {
        self.casovy.iter().map(|s| s.text.clone()).collect()
    }

    fn podozriva(&self) -> bool {
        self.hlavny
            .as_ref()
            .is_some_and(|h| kontrola::posud(h, &self.casove_slova(), self.rec_ms()).is_some())
    }

    /// Slová s časmi, či je miesto neisté a koľko mien sa opravilo.
    fn hotove_slova(&self, raw: &Path, mena: &[String]) -> Vysledok<(Vec<Slovo>, bool, usize)> {
        let druhy = self.casove_slova();
        let (mut text, neiste) = match &self.hlavny {
            Some(h) => kontrola::rozhodni(h.clone(), &druhy, self.rec_ms()),
            None => (druhy.clone(), false),
        };
        let mut mien = 0;
        if self.hlavny.is_some() && !neiste {
            if let Some(t) = &self.treti {
                text = slova::spoj(&text, &[druhy.clone(), t.clone()], true);
            }
            let a: Vec<String> = text.iter().map(|s| slova::norma(s)).collect();
            let b: Vec<String> = druhy.iter().map(|s| slova::norma(s)).collect();
            let sporne: Vec<bool> = slova::zarovnaj(&a, &b)
                .par
                .iter()
                .zip(&a)
                .map(|(p, a)| p.is_none_or(|j| b[j] != *a))
                .collect();
            mien = mena::oprav(&mut text, &sporne, mena);
        }
        let mut s = match &self.hlavny {
            Some(_) => slova::casy(&text, &self.casovy, &self.okno.rec),
            None => self.casovy.clone(),
        };
        let pcm = zvuk::vzorky(raw, self.okno.od, self.okno.do_)?;
        let mut pauzy = casy::pauzy(&pcm, self.okno.od);
        if pauzy.is_empty() {
            // pod hudbou: medzery medzi úsekmi reči
            pauzy = self.okno.rec.windows(2).map(|w| (w[0].1, w[1].0)).collect();
        }
        casy::sprav(&mut s, &pauzy);
        Ok((s, neiste, mien))
    }
}

fn posklad(zostava: &katalog::Zostava, okna: &[Okno], prepisy: &[Vec<Prepis>]) -> Vec<Cast> {
    let text = |n: usize, i: usize| slova::rozdel(&prepisy[n][i].text);
    okna.iter()
        .enumerate()
        .map(|(i, o)| Cast {
            okno: o.clone(),
            casovy: prepisy[0][i].slova.clone(),
            hlavny: zostava.hlavny.map(|_| text(1, i)),
            treti: zostava.treti.map(|_| text(prepisy.len() - 1, i)),
            overene: false,
        })
        .collect()
}

/// Podozrivé okná sa rozdelia v pauze na polovice a hlavný model ich prepíše znova.
#[allow(clippy::too_many_arguments)]
async fn over_znova(
    casti: &mut Vec<Cast>,
    p: &Pomocnik,
    zostava: &katalog::Zostava,
    modely: &[(PathBuf, u64)],
    raw: &Path,
    z: &Ziadost,
    praca: &Praca,
    zrus: &CancellationToken,
) -> Vysledok<()> {
    let Some(m) = zostava.hlavny else {
        return Ok(());
    };
    let mut nove: Vec<Cast> = vec![];
    for c in std::mem::take(casti) {
        let polovice = if c.podozriva() {
            okna::rozpol(&c.okno, &c.casovy)
        } else {
            None
        };
        let Some(dve) = polovice else {
            nove.push(c);
            continue;
        };
        for o in dve {
            let casovy = c
                .casovy
                .iter()
                .filter(|s| (o.od..o.do_).contains(&((s.od + s.do_) / 2)))
                .cloned()
                .collect();
            nove.push(Cast {
                okno: o,
                casovy,
                hlavny: Some(vec![]),
                treti: None,
                overene: true,
            });
        }
    }
    let mut h = Hotove::nacitaj(&praca.dir, "overenie");
    let treba: Vec<(usize, i64, i64)> = nove
        .iter()
        .enumerate()
        .filter(|(_, c)| c.overene)
        .map(|(i, c)| (i, c.okno.od, c.okno.do_))
        .collect();
    let zvysok: Vec<_> = treba
        .iter()
        .filter(|(i, _, _)| !h.okna.contains_key(i))
        .copied()
        .collect();
    p.prepis(
        &modely[1].0,
        m.mb,
        raw,
        &z.jazyk,
        &zvysok,
        &praca.dir.join("okna.jsonl"),
        zrus,
        |i, r| h.pridaj(i, r),
    )
    .await?;
    for (i, _, _) in treba {
        nove[i].hlavny = Some(slova::rozdel(&h.okna.remove(&i).unwrap_or_default().text));
    }
    *casti = nove;
    Ok(())
}
