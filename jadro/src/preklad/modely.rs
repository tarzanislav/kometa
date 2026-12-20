//! Modely na disku: vlastný priečinok Komety `~/.kometa/preklad/modely/` a priečinok aplikácie IRIS.
//!
//! - Model platí, len keď sedí veľkosť aj SHA-256 z katalógu. Súčet sa počíta raz a pamätá sa
//!   v `~/.kometa/preklad/overene.json` (cesta, veľkosť, čas zmeny) – znova len pri zmene veľkosti
//!   alebo času.
//! - Sťahuje sa cez [`crate::http`] (pokračovanie po prerušení, strop linky) do
//!   `modely/rozpracovane/<súbor>.part`; až po overení sa súbor presunie do `modely/`. Zlá veľkosť
//!   alebo súčet = rozpracovaný súbor sa zmaže a vráti sa chyba – v `modely/` je vždy len overený model.
//! - Model z aplikácie IRIS (rovnaký SHA-256) sa použije na mieste, len na čítanie: do priečinka
//!   IRIS Kometa nikdy nezapisuje ani z neho nič nemaže.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::katalog::{mena_v_iris, Model};
use crate::chyba::{Chyba, Vysledok};
use crate::http;

/// Odkiaľ je nájdený model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Zdroj {
    /// stiahnutý Kometou (`~/.kometa/preklad/modely`)
    Kometa,
    /// z priečinka aplikácie IRIS (len na čítanie)
    Iris,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Najdeny {
    pub cesta: PathBuf,
    pub zdroj: Zdroj,
}

/// Prečo súbor nie je platný model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Neplatny {
    Velkost { ocakavana: u64, skutocna: u64 },
    Sucet,
}

impl Neplatny {
    pub fn veta(&self, m: &Model) -> String {
        match self {
            Neplatny::Velkost { ocakavana, skutocna } => format!(
                "Model {} má inú veľkosť ({skutocna} B namiesto {ocakavana} B) – rozpracovaný súbor som zmazal, skús to znova.",
                m.nazov()
            ),
            Neplatny::Sucet => format!(
                "Model {} nesedí s kontrolným súčtom SHA-256 – rozpracovaný súbor som zmazal, skús to znova.",
                m.nazov()
            ),
        }
    }
}

/// SHA-256 súboru (malé písmená).
pub fn sha256_suboru(p: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Zaznam {
    velkost: u64,
    cas_s: u64,
    cas_ns: u32,
    sha256: String,
}

/// Zapamätané súčty súborov (cesta → veľkosť, čas zmeny, súčet).
#[derive(Debug, Default, Serialize, Deserialize)]
struct Pamat {
    subory: BTreeMap<String, Zaznam>,
}

/// Súbor pamäte čítajú a píšu viaceré vlákna (zisťovanie stavu, sťahovanie).
static ZAMOK_PAMATE: Mutex<()> = Mutex::new(());

fn velkost_a_cas(p: &Path) -> Option<(u64, u64, u32)> {
    let m = std::fs::metadata(p).ok()?;
    if !m.is_file() {
        return None;
    }
    let cas = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .unwrap_or_default();
    Some((m.len(), cas.as_secs(), cas.subsec_nanos()))
}

/// Úložisko modelov.
#[derive(Debug, Clone)]
pub struct Sklad {
    /// vlastné modely Komety
    pub priecinok: PathBuf,
    /// modely aplikácie IRIS (len čítanie)
    pub iris: Option<PathBuf>,
    pamat: PathBuf,
}

impl Sklad {
    /// `koren` = priečinok Komety (`~/.kometa`), `iris` = priečinok `models` aplikácie IRIS.
    pub fn new(koren: &Path, iris: Option<PathBuf>) -> Self {
        let preklad = koren.join("preklad");
        Sklad {
            priecinok: preklad.join("modely"),
            iris,
            pamat: preklad.join("overene.json"),
        }
    }

    /// Úložisko podľa nastavení Komety a priečinka IRIS v tomto počítači.
    pub fn predvoleny() -> Self {
        Sklad::new(
            &crate::sluzba::nastavenia::priecinok_nastaveni(),
            super::katalog::priecinok_iris(),
        )
    }

    /// Kde je (bude) vlastný model.
    pub fn cesta(&self, m: &Model) -> PathBuf {
        self.priecinok.join(&m.subor)
    }

    /// Rozpracované sťahovanie (`<súbor>.part` vedľa neho).
    pub fn rozpracovany(&self, m: &Model) -> PathBuf {
        self.priecinok.join("rozpracovane").join(&m.subor)
    }

    /// Bajty už stiahnuté v rozpracovanom súbore (pokračovanie po prerušení).
    pub fn rozpracovane_bajty(&self, m: &Model) -> u64 {
        std::fs::metadata(http::part_cesta(&self.rozpracovany(m)))
            .map(|x| x.len())
            .unwrap_or(0)
    }

    fn citaj_pamat(&self) -> Pamat {
        std::fs::read(&self.pamat)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn zapis_pamat(&self, p: &Pamat) {
        if let Some(d) = self.pamat.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let tmp = self.pamat.with_extension("tmp");
        if let Ok(t) = serde_json::to_vec_pretty(p) {
            if std::fs::write(&tmp, t).is_ok() {
                let _ = std::fs::rename(&tmp, &self.pamat);
            }
        }
    }

    /// SHA-256 súboru – zo pamäte, ak sa súbor odvtedy nezmenil (veľkosť a čas), inak spočíta a zapamätá.
    pub fn sucet(&self, p: &Path) -> std::io::Result<String> {
        let (velkost, cas_s, cas_ns) = velkost_a_cas(p).ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotFound, "súbor modelu chýba")
        })?;
        let kluc = p.to_string_lossy().into_owned();
        {
            let _z = ZAMOK_PAMATE.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(z) = self.citaj_pamat().subory.get(&kluc) {
                if z.velkost == velkost && z.cas_s == cas_s && z.cas_ns == cas_ns {
                    return Ok(z.sha256.clone());
                }
            }
        }
        let sha256 = sha256_suboru(p)?;
        self.zapamataj(p, &sha256);
        Ok(sha256)
    }

    fn zapamataj(&self, p: &Path, sha256: &str) {
        let Some((velkost, cas_s, cas_ns)) = velkost_a_cas(p) else {
            return;
        };
        let _z = ZAMOK_PAMATE.lock().unwrap_or_else(|e| e.into_inner());
        let mut pamat = self.citaj_pamat();
        // zabudnúť súbory, ktoré už nie sú
        pamat.subory.retain(|k, _| Path::new(k).is_file());
        pamat.subory.insert(
            p.to_string_lossy().into_owned(),
            Zaznam {
                velkost,
                cas_s,
                cas_ns,
                sha256: sha256.to_string(),
            },
        );
        self.zapis_pamat(&pamat);
    }

    fn zabudni(&self, p: &Path) {
        let _z = ZAMOK_PAMATE.lock().unwrap_or_else(|e| e.into_inner());
        let mut pamat = self.citaj_pamat();
        if pamat.subory.remove(&*p.to_string_lossy()).is_some() {
            self.zapis_pamat(&pamat);
        }
    }

    /// Overí súbor: najprv veľkosť (lacno), potom SHA-256.
    pub fn over(&self, p: &Path, m: &Model) -> Result<(), Neplatny> {
        let skutocna = velkost_a_cas(p).map(|x| x.0).unwrap_or(0);
        if skutocna != m.velkost {
            return Err(Neplatny::Velkost {
                ocakavana: m.velkost,
                skutocna,
            });
        }
        match self.sucet(p) {
            Ok(s) if s.eq_ignore_ascii_case(&m.sha256) => Ok(()),
            _ => Err(Neplatny::Sucet),
        }
    }

    /// Nájde platný model: najprv vlastný, potom v priečinku IRIS (krátke meno „ru-cs.iris“ aj meno
    /// z vydania) – len súbor s presne rovnakou veľkosťou a súčtom. Môže chvíľu počítať súčet.
    pub fn najdi(&self, m: &Model) -> Option<Najdeny> {
        let vlastny = self.cesta(m);
        if vlastny.is_file() && self.over(&vlastny, m).is_ok() {
            return Some(Najdeny {
                cesta: vlastny,
                zdroj: Zdroj::Kometa,
            });
        }
        let iris = self.iris.as_ref()?;
        mena_v_iris(m, iris)
            .into_iter()
            .find(|c| velkost_a_cas(c).is_some_and(|x| x.0 == m.velkost) && self.over(c, m).is_ok())
            .map(|cesta| Najdeny {
                cesta,
                zdroj: Zdroj::Iris,
            })
    }

    /// Zmaže vlastný model a rozpracované sťahovanie; priečinok IRIS nechá tak. Vráti, či niečo zmazal.
    pub fn odstran(&self, m: &Model) -> std::io::Result<bool> {
        let rozpracovany = self.rozpracovany(m);
        let mut zmazane = false;
        for p in [
            self.cesta(m),
            http::part_cesta(&rozpracovany),
            http::stav_cesta(&rozpracovany),
            rozpracovany,
        ] {
            if self.v_priecinku_iris(&p) {
                continue;
            }
            match std::fs::remove_file(&p) {
                Ok(()) => {
                    zmazane = true;
                    self.zabudni(&p);
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        let _ = std::fs::remove_dir(self.priecinok.join("rozpracovane"));
        Ok(zmazane)
    }

    /// Poistka: cesta v priečinku IRIS (ak by vlastný priečinok bol omylom v ňom).
    fn v_priecinku_iris(&self, p: &Path) -> bool {
        self.iris.as_ref().is_some_and(|i| {
            p.parent()
                .is_some_and(|r| r == i.as_path() && self.priecinok.as_path() != i.as_path())
        })
    }

    /// Stiahne model z `url`, overí veľkosť a súčet a presunie ho do `modely/`. `moznosti` = spojenia,
    /// zrušenie a priebeh; očakávaná veľkosť sa doplní z katalógu.
    pub async fn stiahni(
        &self,
        k: &reqwest::Client,
        m: &Model,
        url: &str,
        moznosti: &http::Moznosti,
    ) -> Vysledok<PathBuf> {
        let ciel = self.rozpracovany(m);
        // stiahnutý, ale neoverený súbor (prerušené po stiahnutí) – nový pokus od .part
        let _ = tokio::fs::remove_file(&ciel).await;
        let mut moz = moznosti.clone();
        moz.ocakavana_velkost = Some(m.velkost);
        let hotovy = http::stiahni(k, http::pevna_url(url), &ciel, &moz).await?;
        let (sklad, model, subor) = (self.clone(), m.clone(), hotovy.clone());
        let overenie = tokio::task::spawn_blocking(move || {
            let v = sklad.over(&subor, &model);
            // súčet rozpracovaného súboru netreba pamätať – súbor sa hneď presunie alebo zmaže
            sklad.zabudni(&subor);
            v
        })
        .await
        .map_err(|e| Chyba::Ine(format!("overenie modelu: {e}")))?;
        if let Err(n) = overenie {
            let _ = tokio::fs::remove_file(&hotovy).await;
            let _ = tokio::fs::remove_file(http::part_cesta(&ciel)).await;
            let _ = tokio::fs::remove_file(http::stav_cesta(&ciel)).await;
            return Err(Chyba::Ine(n.veta(m)));
        }
        let finalny = self.cesta(m);
        tokio::fs::create_dir_all(&self.priecinok).await?;
        let _ = tokio::fs::remove_file(&finalny).await;
        tokio::fs::rename(&hotovy, &finalny).await?;
        let _ = tokio::fs::remove_dir(self.priecinok.join("rozpracovane")).await;
        // súčet je overený – zapamätá sa pre novú cestu (pri ďalšom spustení sa nepočíta znova)
        self.zapamataj(&finalny, &m.sha256.to_ascii_lowercase());
        Ok(finalny)
    }
}

/// Je priečinok `a` na inom disku než `b`? (presun prekladov medzi diskami je kopírovanie)
/// Neexistujúce priečinky sa posudzujú podľa najbližšieho existujúceho nadradeného.
pub fn iny_disk(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let zariadenie = |p: &Path| {
            p.ancestors()
                .find_map(|x| std::fs::metadata(x).ok())
                .map(|m| m.dev())
        };
        matches!((zariadenie(a), zariadenie(b)), (Some(x), Some(y)) if x != y)
    }
    #[cfg(not(unix))]
    {
        match (
            koren_windows(&a.to_string_lossy()),
            koren_windows(&b.to_string_lossy()),
        ) {
            (Some(x), Some(y)) => x != y,
            _ => false,
        }
    }
}

/// Koreň cesty vo Windows: „c:“ alebo „\\server\share“ (malé písmená); inak None.
pub fn koren_windows(cesta: &str) -> Option<String> {
    let c = cesta.replace('/', "\\");
    // predpona dlhých ciest: \\?\C:\… a \\?\UNC\server\share\…
    let bez = c.strip_prefix("\\\\?\\").unwrap_or(&c);
    let s = match bez.strip_prefix("UNC\\") {
        Some(z) => format!("\\\\{z}"),
        None => bez.to_string(),
    };
    let b = s.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        return Some(s[..2].to_ascii_lowercase());
    }
    let z = s.strip_prefix("\\\\")?;
    let mut casti = z.split('\\').filter(|x| !x.is_empty());
    let (server, share) = (casti.next()?, casti.next()?);
    Some(format!("\\\\{server}\\{share}").to_lowercase())
}

#[cfg(test)]
mod testy {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_util::sync::CancellationToken;

    fn docasny(meno: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "kometa_modely_{meno}_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn model(obsah: &[u8]) -> Model {
        Model {
            par: "ru-cs".into(),
            subor: "skuska-ru-cs-int8.iris".into(),
            velkost: obsah.len() as u64,
            sha256: sha256_hex(obsah),
            model: "OPUS-MT skuska".into(),
            revizia: String::new(),
            autori: String::new(),
            od: "Helsinki-NLP".into(),
            licencia: "CC BY 4.0".into(),
            licencia_url: String::new(),
        }
    }

    fn sha256_hex(b: &[u8]) -> String {
        Sha256::digest(b)
            .iter()
            .map(|x| format!("{x:02x}"))
            .collect()
    }

    fn obsah() -> Vec<u8> {
        (0..70_000u32).map(|i| (i * 31 + (i >> 7)) as u8).collect()
    }

    #[test]
    fn sucet_suboru_a_overenie() {
        let d = docasny("over");
        let data = obsah();
        let m = model(&data);
        let s = Sklad::new(&d, None);
        let p = d.join("m.iris");
        std::fs::write(&p, &data).unwrap();
        assert_eq!(sha256_suboru(&p).unwrap(), m.sha256);
        assert_eq!(s.over(&p, &m), Ok(()));
        // iná veľkosť – súčet sa ani nepočíta
        std::fs::write(&p, &data[1..]).unwrap();
        assert!(matches!(s.over(&p, &m), Err(Neplatny::Velkost { .. })));
        // rovnaká veľkosť, iný obsah
        let mut zly = data.clone();
        zly[100] ^= 1;
        std::fs::write(&p, &zly).unwrap();
        assert_eq!(s.over(&p, &m), Err(Neplatny::Sucet));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn sucet_sa_pamata_kym_sa_subor_nezmeni() {
        let d = docasny("pamat");
        let s = Sklad::new(&d, None);
        let p = d.join("m.iris");
        std::fs::write(&p, b"abc").unwrap();
        let prvy = s.sucet(&p).unwrap();
        assert_eq!(prvy, sha256_hex(b"abc"));
        // podvrhnutý záznam v pamäti platí, kým sa nezmení veľkosť ani čas
        let mut pamat = s.citaj_pamat();
        pamat.subory.get_mut(&*p.to_string_lossy()).unwrap().sha256 = "zapamatany".into();
        s.zapis_pamat(&pamat);
        assert_eq!(s.sucet(&p).unwrap(), "zapamatany");
        // zmena veľkosti → počíta znova
        std::fs::write(&p, b"abcd").unwrap();
        assert_eq!(s.sucet(&p).unwrap(), sha256_hex(b"abcd"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn model_z_priecinka_iris_len_so_zhodnym_suctom() {
        let d = docasny("iris");
        let iris = d.join("IRIS").join("models");
        std::fs::create_dir_all(&iris).unwrap();
        let data = obsah();
        let m = model(&data);
        let s = Sklad::new(&d.join("kometa"), Some(iris.clone()));
        assert_eq!(s.najdi(&m), None);
        // rovnaká veľkosť, iný obsah – nepoužije sa
        let mut zly = data.clone();
        zly[0] ^= 0xff;
        std::fs::write(iris.join("ru-cs.iris"), &zly).unwrap();
        assert_eq!(s.najdi(&m), None);
        // meno z vydania so správnym súčtom – použije sa na mieste
        std::fs::write(iris.join(&m.subor), &data).unwrap();
        assert_eq!(
            s.najdi(&m),
            Some(Najdeny {
                cesta: iris.join(&m.subor),
                zdroj: Zdroj::Iris
            })
        );
        // krátke meno ako v aplikácii IRIS
        std::fs::remove_file(iris.join(&m.subor)).unwrap();
        std::fs::write(iris.join("ru-cs.iris"), &data).unwrap();
        assert_eq!(s.najdi(&m).unwrap().cesta, iris.join("ru-cs.iris"));
        // odstránenie nikdy nesiahne do priečinka IRIS
        assert!(!s.odstran(&m).unwrap());
        assert!(iris.join("ru-cs.iris").is_file());
        // vlastný model má prednosť
        std::fs::create_dir_all(&s.priecinok).unwrap();
        std::fs::write(s.cesta(&m), &data).unwrap();
        assert_eq!(s.najdi(&m).unwrap().zdroj, Zdroj::Kometa);
        assert!(s.odstran(&m).unwrap());
        assert!(!s.cesta(&m).exists());
        assert_eq!(s.najdi(&m).unwrap().zdroj, Zdroj::Iris);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Napodobený server: na každú požiadavku pošle `telo` (bez Range).
    async fn server(telo: Vec<u8>) -> String {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let adresa = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                let telo = telo.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let mut prijate = vec![];
                    while !prijate.windows(4).any(|w| w == b"\r\n\r\n") {
                        match s.read(&mut buf).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => prijate.extend_from_slice(&buf[..n]),
                        }
                    }
                    let hlava = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        telo.len()
                    );
                    let _ = s.write_all(hlava.as_bytes()).await;
                    let _ = s.write_all(&telo).await;
                    let _ = s.shutdown().await;
                });
            }
        });
        adresa
    }

    fn moznosti() -> http::Moznosti {
        http::Moznosti {
            spojenia: 1,
            ocakavana_velkost: None,
            zrusenie: CancellationToken::new(),
            hlasic: crate::udalosti::tichy(),
        }
    }

    fn klient() -> reqwest::Client {
        reqwest::Client::builder().no_proxy().build().unwrap()
    }

    #[tokio::test]
    async fn stiahnutie_overi_a_presunie() {
        let d = docasny("stiahni");
        let data = obsah();
        let m = model(&data);
        let s = Sklad::new(&d, None);
        let url = format!("{}/{}", server(data.clone()).await, m.subor);
        let p = s.stiahni(&klient(), &m, &url, &moznosti()).await.unwrap();
        assert_eq!(p, s.cesta(&m));
        assert_eq!(std::fs::read(&p).unwrap(), data);
        assert!(!s.priecinok.join("rozpracovane").exists());
        // súčet je zapamätaný – najdi ho nepočíta znova
        assert!(s.citaj_pamat().subory.contains_key(&*p.to_string_lossy()));
        assert_eq!(s.najdi(&m).unwrap().zdroj, Zdroj::Kometa);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[tokio::test]
    async fn zly_sucet_alebo_velkost_zmaze_rozpracovany_subor() {
        let d = docasny("zly");
        let data = obsah();
        let m = model(&data);
        let s = Sklad::new(&d, None);
        // rovnaká veľkosť, iný obsah
        let mut zly = data.clone();
        zly[5] ^= 1;
        let url = format!("{}/{}", server(zly).await, m.subor);
        let e = s
            .stiahni(&klient(), &m, &url, &moznosti())
            .await
            .unwrap_err();
        assert!(e.to_string().contains("SHA-256"), "{e}");
        assert!(!s.cesta(&m).exists());
        assert!(!http::part_cesta(&s.rozpracovany(&m)).exists());
        assert!(!s.rozpracovany(&m).exists());
        // iná veľkosť
        let url = format!("{}/{}", server(data[..1000].to_vec()).await, m.subor);
        let e = s
            .stiahni(&klient(), &m, &url, &moznosti())
            .await
            .unwrap_err();
        assert!(e.to_string().contains("inú veľkosť"), "{e}");
        assert!(!s.cesta(&m).exists());
        assert!(!http::part_cesta(&s.rozpracovany(&m)).exists());
        assert!(!s.rozpracovany(&m).exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[tokio::test]
    async fn zrusenie_necha_part_na_pokracovanie() {
        let d = docasny("zrus");
        let data = obsah();
        let m = model(&data);
        let s = Sklad::new(&d, None);
        let url = format!("{}/{}", server(data.clone()).await, m.subor);
        let moz = moznosti();
        moz.zrusenie.cancel();
        let e = s.stiahni(&klient(), &m, &url, &moz).await.unwrap_err();
        assert!(matches!(e, Chyba::Pauza), "{e}");
        assert!(!s.cesta(&m).exists());
        s.odstran(&m).unwrap();
        assert!(!s.priecinok.join("rozpracovane").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn iny_disk_a_korene_windows() {
        let t = std::env::temp_dir();
        assert!(!iny_disk(&t, &t));
        // neexistujúci podpriečinok sa posúdi podľa nadradeného
        assert!(!iny_disk(&t.join("nie/je/tu"), &t));
        #[cfg(target_os = "linux")]
        assert!(iny_disk(Path::new("/proc/self"), &t));
        assert_eq!(koren_windows(r"C:\Videá\Kometa").as_deref(), Some("c:"));
        assert_eq!(koren_windows("d:/Preklady").as_deref(), Some("d:"));
        assert_eq!(koren_windows(r"\\?\E:\x").as_deref(), Some("e:"));
        assert_eq!(
            koren_windows(r"\\NAS\Filmy\Kometa").as_deref(),
            Some(r"\\nas\filmy")
        );
        assert_eq!(
            koren_windows(r"\\?\UNC\nas\filmy\a").as_deref(),
            Some(r"\\nas\filmy")
        );
        assert_eq!(koren_windows("/home/jano"), None);
        assert_ne!(koren_windows(r"C:\a"), koren_windows(r"D:\a"));
    }
}
