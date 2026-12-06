//! Brzda: strop rýchlosti sťahovania, aby sa nevyťažila domáca sieť ani server.
//!
//! - Šetrné sťahovanie (kurzy): strop pre jednu úlohu (`s_brzdou`) aj pre jej spojenia spustené
//!   zvlášť (`aktualna` + `s_brzdou`).
//! - Šetrenie linky: jeden spoločný strop pre celú Kometu ([`linka`]) – platí pre všetky sťahovania
//!   naraz a dá sa zmeniť kedykoľvek, aj počas sťahovania: čakajúce spojenia sa hneď zobudia
//!   a pokračujú podľa novej hodnoty, nič sa nespúšťa znova.
//!
//! Obe sú vedro tokenov: krátky náraz, priemer pod stropom. Keď platia obe, rozhodne nižšia.

use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

/// Najnižší strop (pod ním by sťahovanie prakticky stálo).
const NAJMENEJ: u64 = 16 * 1024;
/// Šetrná rýchlosť pre brzdy z [`Brzda::setrna`] – mení ju nastavenie, platí aj počas sťahovania.
static SETRNA: AtomicU64 = AtomicU64::new(2 * 1024 * 1024);

/// Nová šetrná rýchlosť v bajtoch za sekundu (pre všetky šetrné položky, aj bežiace).
pub fn nastav_setrnu(bajtov_za_s: u64) {
    SETRNA.store(bajtov_za_s.max(NAJMENEJ), Ordering::Relaxed);
}

pub struct Brzda {
    /// pevný strop; `None` = šetrná rýchlosť z nastavení ([`nastav_setrnu`])
    pevny: Option<u64>,
    /// (posledná zmena, bajty „na dlh“ – kladné = sťahuje sa rýchlejšie, než smie)
    stav: Mutex<(Instant, f64)>,
}

impl Brzda {
    pub fn new(bajtov_za_s: u64) -> Arc<Brzda> {
        Arc::new(Brzda {
            pevny: Some(bajtov_za_s.max(NAJMENEJ)),
            stav: Mutex::new((Instant::now(), 0.0)),
        })
    }

    /// Brzda šetrného sťahovania: rýchlosť podľa nastavení, zmena platí hneď.
    pub fn setrna() -> Arc<Brzda> {
        Arc::new(Brzda {
            pevny: None,
            stav: Mutex::new((Instant::now(), 0.0)),
        })
    }

    fn bajtov_za_s(&self) -> f64 {
        self.pevny
            .unwrap_or_else(|| SETRNA.load(Ordering::Relaxed))
            .max(NAJMENEJ) as f64
    }

    /// Koľko počkať po prijatí `n` bajtov.
    fn kolko(&self, n: u64) -> Duration {
        let r = self.bajtov_za_s();
        let mut s = self.stav.lock().unwrap();
        let teraz = Instant::now();
        let uplynulo = teraz.duration_since(s.0).as_secs_f64();
        // za uplynulý čas sa dlh splatí; náraz najviac jedna sekunda
        let dlh = (s.1 - uplynulo * r).max(-r) + n as f64;
        *s = (teraz, dlh);
        if dlh > 0.0 {
            Duration::from_secs_f64(dlh / r)
        } else {
            Duration::ZERO
        }
    }
}

tokio::task_local! {
    static BRZDA: Arc<Brzda>;
}

/// Spustí sťahovanie s brzdou (bez brzdy = bez obmedzenia).
pub async fn s_brzdou<F: Future>(b: Option<Arc<Brzda>>, f: F) -> F::Output {
    match b {
        Some(b) => BRZDA.scope(b, f).await,
        None => f.await,
    }
}

/// Brzda tejto úlohy (na prenesenie do spojení spustených cez `tokio::spawn`).
pub fn aktualna() -> Option<Arc<Brzda>> {
    BRZDA.try_with(|b| b.clone()).ok()
}

/// Najväčší náraz spoločného stropu v sekundách – menší než pri šetrnej brzde, aby sťahovanie
/// nezahlcovalo linku ani na chvíľu (ostatným doma neskáče oneskorenie).
const NARAZ_S: f64 = 0.25;

/// Spoločný strop celej Komety (šetrenie linky). Počíta aj všetky prijaté bajty.
pub struct Linka {
    /// strop v bajtoch za sekundu, 0 = bez obmedzenia
    strop: AtomicU64,
    /// počas merania linky sťahovania Komety čakajú
    zastavene: AtomicBool,
    /// (posledná zmena, bajty „na dlh“)
    dlh: Mutex<(Instant, f64)>,
    /// zmena stropu alebo zastavenia – zobudí čakajúce spojenia
    zmena: Notify,
    /// všetky bajty, ktoré Kometa prijala (rýchlosť celej Komety)
    prijate: AtomicU64,
    /// celková rýchlosť za posledné sekundy (počíta ju služba) – či strop práve brzdí
    rychlost: AtomicU64,
}

static LINKA: LazyLock<Linka> = LazyLock::new(Linka::new);

/// Spoločný strop celej Komety.
pub fn linka() -> &'static Linka {
    &LINKA
}

impl Default for Linka {
    fn default() -> Self {
        Self::new()
    }
}

impl Linka {
    pub fn new() -> Linka {
        Linka {
            strop: AtomicU64::new(0),
            zastavene: AtomicBool::new(false),
            dlh: Mutex::new((Instant::now(), 0.0)),
            zmena: Notify::new(),
            prijate: AtomicU64::new(0),
            rychlost: AtomicU64::new(0),
        }
    }

    /// Aktuálny strop v bajtoch za sekundu (`None` = bez obmedzenia).
    pub fn strop(&self) -> Option<u64> {
        Some(self.strop.load(Ordering::Relaxed)).filter(|s| *s > 0)
    }

    /// Nový strop – platí hneď, aj pre spojenia, ktoré práve čakajú.
    pub fn nastav(&self, strop: Option<u64>) {
        let novy = strop.map(|s| s.max(NAJMENEJ)).unwrap_or(0);
        let mut d = self.dlh.lock().unwrap();
        let stary = self.strop.swap(novy, Ordering::Relaxed);
        if stary == novy {
            return;
        }
        let teraz = Instant::now();
        // dlh splatený starou rýchlosťou do teraz, potom najviac sekunda novej rýchlosti
        let mut dlh = d.1 - teraz.duration_since(d.0).as_secs_f64() * stary as f64;
        dlh = if novy == 0 {
            0.0
        } else {
            dlh.clamp(-(novy as f64) * NARAZ_S, novy as f64)
        };
        *d = (teraz, dlh);
        drop(d);
        self.zmena.notify_waiters();
    }

    /// Zastaví (počas merania linky) alebo znova pustí všetky sťahovania – bez ich reštartu.
    pub fn zastav(&self, ano: bool) {
        self.zastavene.store(ano, Ordering::Relaxed);
        self.zmena.notify_waiters();
    }

    pub fn zastavene(&self) -> bool {
        self.zastavene.load(Ordering::Relaxed)
    }

    /// Všetky bajty, ktoré Kometa doteraz prijala.
    pub fn prijate(&self) -> u64 {
        self.prijate.load(Ordering::Relaxed)
    }

    /// Celková rýchlosť (nastavuje služba raz za sekundu).
    pub fn nastav_rychlost(&self, bajtov_za_s: u64) {
        self.rychlost.store(bajtov_za_s, Ordering::Relaxed);
    }

    pub fn rychlost(&self) -> u64 {
        self.rychlost.load(Ordering::Relaxed)
    }

    /// Strop práve brzdí (Kometa sťahuje takmer stropom) – ďalšie spojenia by nepomohli.
    pub fn brzdi(&self) -> bool {
        self.strop()
            .is_some_and(|s| self.rychlost() as f64 >= s as f64 * 0.85)
    }

    /// Zapíše prijatie `n` bajtov; vráti, koľko čakať a pri akom strope.
    fn rezervuj(&self, n: u64) -> Option<(Duration, u64)> {
        let mut d = self.dlh.lock().unwrap();
        let r = self.strop.load(Ordering::Relaxed);
        if r == 0 {
            return None;
        }
        let rf = r as f64;
        let teraz = Instant::now();
        let dlh =
            (d.1 - teraz.duration_since(d.0).as_secs_f64() * rf).max(-rf * NARAZ_S) + n as f64;
        *d = (teraz, dlh);
        Some((Duration::from_secs_f64(dlh.max(0.0) / rf), r))
    }

    /// Počká, kým trvá meranie linky (sťahovania medzitým len stoja).
    async fn pockaj_na_pustenie(&self) {
        while self.zastavene() {
            let oznam = self.zmena.notified();
            tokio::pin!(oznam);
            oznam.as_mut().enable();
            if !self.zastavene() {
                break;
            }
            // poistka: aj bez oznámenia sa po chvíli pozrie znova
            let _ = tokio::time::timeout(Duration::from_millis(500), oznam).await;
        }
    }

    /// Po prijatí `n` bajtov počká podľa spoločného stropu. Keď sa strop medzitým zmení,
    /// zvyšok čakania sa prepočíta hneď (pri vypnutí sa nečaká vôbec).
    pub async fn pockaj(&self, n: u64) {
        self.prijate.fetch_add(n, Ordering::Relaxed);
        self.pockaj_na_pustenie().await;
        let Some((mut cakaj, mut rychlost)) = self.rezervuj(n) else {
            return;
        };
        while !cakaj.is_zero() {
            let oznam = self.zmena.notified();
            tokio::pin!(oznam);
            oznam.as_mut().enable();
            let koniec = Instant::now() + cakaj;
            tokio::select! {
                _ = tokio::time::sleep(cakaj) => return,
                _ = oznam => {
                    let novy = self.strop.load(Ordering::Relaxed);
                    if novy == 0 {
                        return;
                    }
                    let zvysok = koniec.saturating_duration_since(Instant::now()).as_secs_f64();
                    cakaj = Duration::from_secs_f64((zvysok * rychlost as f64 / novy as f64).min(1.0));
                    rychlost = novy;
                }
            }
        }
    }
}

/// Po prijatí `n` bajtov počká, ak sa sťahuje rýchlejšie, než dovolí šetrná brzda úlohy alebo
/// spoločný strop Komety (rozhodne pomalší z nich).
pub async fn pockaj(n: u64) {
    pockaj_s(linka(), n).await
}

async fn pockaj_s(l: &Linka, n: u64) {
    let zaciatok = Instant::now();
    let setrna = aktualna().map(|b| b.kolko(n));
    l.pockaj(n).await;
    if let Some(d) = setrna {
        let zvysok = d.saturating_sub(zaciatok.elapsed());
        if !zvysok.is_zero() {
            tokio::time::sleep(zvysok).await;
        }
    }
}

#[cfg(test)]
mod skusky {
    use super::*;

    #[tokio::test]
    async fn priemer_pod_stropom() {
        // 1 MB/s: 3 MB po kúskoch 256 kB trvá aspoň ~2 s (prvá sekunda je náraz)
        let b = Brzda::new(1024 * 1024);
        let l = Linka::new();
        let start = Instant::now();
        s_brzdou(Some(b), async {
            for _ in 0..12 {
                pockaj_s(&l, 256 * 1024).await;
            }
        })
        .await;
        let t = start.elapsed().as_secs_f64();
        assert!((1.8..3.5).contains(&t), "{t}");
        // bez brzdy sa nečaká
        let start = Instant::now();
        for _ in 0..12 {
            pockaj_s(&l, 256 * 1024).await;
        }
        assert!(start.elapsed() < Duration::from_millis(50));
        assert_eq!(l.prijate(), 24 * 256 * 1024);
    }

    #[tokio::test]
    async fn brzda_prejde_do_spojenia() {
        let b = Brzda::new(64 * 1024);
        s_brzdou(Some(b), async {
            let prenesena = aktualna();
            let h = tokio::spawn(s_brzdou(prenesena, async { aktualna().is_some() }));
            assert!(h.await.unwrap());
        })
        .await;
    }

    /// Spoločný strop pre viac spojení naraz: priemer v rozmedzí ±10 %.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn spolocny_strop_presne() {
        let l = Arc::new(Linka::new());
        let strop = 2 * 1024 * 1024;
        l.nastav(Some(strop));
        // 8 spojení × 640 kB po 32 kB = 5 MB → 2,5 s (vedro začína prázdne, náraz sa naberie
        // len počas nečinnosti)
        let start = Instant::now();
        let ulohy: Vec<_> = (0..8)
            .map(|_| {
                let l = l.clone();
                tokio::spawn(async move {
                    for _ in 0..20 {
                        l.pockaj(32 * 1024).await;
                    }
                })
            })
            .collect();
        for u in ulohy {
            u.await.unwrap();
        }
        let t = start.elapsed().as_secs_f64();
        let cakane = 5.0 * 1024.0 * 1024.0 / strop as f64;
        assert!((cakane * 0.9..cakane * 1.1).contains(&t), "{t} vs {cakane}");
    }

    /// Zmena stropu platí hneď aj pre spojenie, ktoré práve čaká.
    #[tokio::test]
    async fn zmena_plati_hned() {
        let l = Arc::new(Linka::new());
        l.nastav(Some(64 * 1024));
        let start = Instant::now();
        let l2 = l.clone();
        // 1 MB pri 64 kB/s by trval 16 s
        let h = tokio::spawn(async move {
            for _ in 0..16 {
                l2.pockaj(64 * 1024).await;
            }
        });
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!h.is_finished());
        l.nastav(None);
        h.await.unwrap();
        assert!(
            start.elapsed() < Duration::from_millis(900),
            "{:?}",
            start.elapsed()
        );
        // zvýšenie stropu: zvyšok čakania sa skráti
        l.nastav(Some(32 * 1024));
        let start = Instant::now();
        let l2 = l.clone();
        let h = tokio::spawn(async move {
            for _ in 0..8 {
                l2.pockaj(32 * 1024).await;
            }
        });
        tokio::time::sleep(Duration::from_millis(300)).await;
        l.nastav(Some(64 * 1024 * 1024));
        h.await.unwrap();
        assert!(
            start.elapsed() < Duration::from_millis(1500),
            "{:?}",
            start.elapsed()
        );
    }

    /// Počas merania linky sťahovania stoja, potom pokračujú – bez reštartu.
    #[tokio::test]
    async fn zastavenie_a_pustenie() {
        let l = Arc::new(Linka::new());
        l.zastav(true);
        let l2 = l.clone();
        let h = tokio::spawn(async move { l2.pockaj(1000).await });
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!h.is_finished());
        let start = Instant::now();
        l.zastav(false);
        h.await.unwrap();
        assert!(start.elapsed() < Duration::from_millis(200));
    }

    /// Šetrná brzda úlohy aj spoločný strop: rozhodne pomalší.
    #[tokio::test]
    async fn nizsi_strop_vyhra() {
        let l = Linka::new();
        l.nastav(Some(512 * 1024));
        let start = Instant::now();
        // šetrná 4 MB/s, spoločný 512 kB/s: 1 MB trvá ~2 s
        s_brzdou(Some(Brzda::new(4 * 1024 * 1024)), async {
            for _ in 0..16 {
                pockaj_s(&l, 64 * 1024).await;
            }
        })
        .await;
        let t = start.elapsed().as_secs_f64();
        assert!((1.8..2.6).contains(&t), "{t}");
    }

    #[test]
    fn setrna_rychlost_z_nastaveni() {
        let b = Brzda::setrna();
        nastav_setrnu(3 * 1024 * 1024);
        assert_eq!(b.bajtov_za_s(), 3.0 * 1024.0 * 1024.0);
        nastav_setrnu(1);
        assert_eq!(b.bajtov_za_s(), NAJMENEJ as f64);
        nastav_setrnu(2 * 1024 * 1024);
    }
}
