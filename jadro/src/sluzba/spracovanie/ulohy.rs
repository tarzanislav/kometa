//! Úlohy spracovania: rad (jedna úloha naraz, zrušenie, súhrn po dávke) a kam úlohy hlásia
//! priebeh a záznam ([`Hlasenie`] – karta Jazykové stopy alebo položka frontu).
//!
//! Rad nijako neblokuje bežné sťahovanie; používa ho doplnenie titulkov a pripravuje sa naň
//! strojový preklad a rozpoznávanie reči (dlhé úlohy nad hotovými súbormi).

use crate::sluzba::Vnutro;
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Mutex, Weak};
use tokio_util::sync::CancellationToken;

/// Kam úloha hlási priebeh a záznam: karta Jazykové stopy alebo položka frontu.
pub trait Hlasenie: Send + Sync {
    fn priebeh(&self, podiel: f64, text: &str, rychlost: f64);
    fn zapis(&self, t: String);
    /// titulky, ktoré chýbajú (prázdne = všetky sú), a prečo (napr. „CS – YouTube odmietol…“)
    fn titulky_chybaju(&self, _kody: &[String], _dovod: &str) {}
    /// video čaká na preklad IRIS (úloha `uloha` v rade prekladov, cieľové jazyky)
    fn preklad_caka(&self, _uloha: &str, _jazyky: &[String]) {}
}

/// Karta Jazykové stopy.
pub struct DoKarty(pub Weak<Vnutro>);

impl Hlasenie for DoKarty {
    fn priebeh(&self, podiel: f64, text: &str, _rychlost: f64) {
        if let Some(v) = self.0.upgrade() {
            v.jazyky.priebeh(podiel, text);
        }
    }
    fn zapis(&self, t: String) {
        if let Some(v) = self.0.upgrade() {
            v.jazyky.zapis(t);
        }
    }
}

/// Položka frontu (playlist, kanál alebo bežné sťahovanie s jazykmi).
pub struct DoPolozky {
    pub v: Weak<Vnutro>,
    pub id: String,
    pub nazov: String,
}

impl Hlasenie for DoPolozky {
    fn priebeh(&self, podiel: f64, text: &str, rychlost: f64) {
        if let Some(v) = self.v.upgrade() {
            let mut f = v.fronta.lock().unwrap();
            f.uprav(&self.id, |x| {
                x.podiel = Some(podiel);
                x.krok = text.trim_end_matches('…').to_string();
                x.rychlost = rychlost;
            });
            f.uloz(false);
        }
    }
    fn preklad_caka(&self, uloha: &str, jazyky: &[String]) {
        if let Some(v) = self.v.upgrade() {
            let mut f = v.fronta.lock().unwrap();
            f.uprav(&self.id, |x| {
                x.preklad = Some(crate::sluzba::fronta::PrekladPolozky {
                    stav: "caka".into(),
                    uloha: uloha.to_string(),
                    jazyky: jazyky.to_vec(),
                    ..Default::default()
                });
            });
            f.uloz(true);
        }
    }
    fn titulky_chybaju(&self, kody: &[String], dovod: &str) {
        if let Some(v) = self.v.upgrade() {
            v.fronta.lock().unwrap().uprav(&self.id, |x| {
                x.titulky_chybaju = kody.join(", ");
                x.titulky_dovod = dovod.to_string();
            });
        }
    }
    fn zapis(&self, t: String) {
        if let Some(v) = self.v.upgrade() {
            if !t.starts_with('⬇') && !t.starts_with('⇒') {
                v.zapis(format!(
                    "{} – {}",
                    self.nazov,
                    t.trim_start_matches(['ℹ', '↻', ' '])
                ));
            }
        }
    }
}

/// Bežiaca práca úlohy.
pub type Praca<T> = Pin<Box<dyn Future<Output = T> + Send>>;
type Tvorca<T> = Box<dyn FnOnce(CancellationToken) -> Praca<T> + Send>;
type PoDavke<T> = Box<dyn FnOnce(Vec<T>) + Send>;

struct Stav<T> {
    cakajuce: VecDeque<(String, Tvorca<T>)>,
    /// práve bežiaca úloha a jej zrušenie
    bezi: Option<(String, CancellationToken)>,
    /// pracovník radu beží (spúšťa sa najviac jeden)
    pracovnik: bool,
    /// výsledky úloh od začiatku dávky (dávka = kým sa rad nevyprázdni)
    vysledky: Vec<T>,
    po_davke: Option<PoDavke<T>>,
}

/// Výpočet na celý procesor (preklad titulkov, prepis reči) robí naraz len jedna úloha – inak by sa
/// brzdili a prekročili pamäť. Poradie je podľa príchodu, takže sa rady striedajú po videách.
pub static TAZKA_PRACA: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Rad úloh spracovania: úlohy idú po jednej v poradí pridania; po vyprázdnení radu sa zavolá
/// súhrn dávky s výsledkami všetkých jej úloh.
pub struct Rad<T> {
    stav: Mutex<Stav<T>>,
}

impl<T: Send + 'static> Default for Rad<T> {
    fn default() -> Self {
        Rad {
            stav: Mutex::new(Stav {
                cakajuce: VecDeque::new(),
                bezi: None,
                pracovnik: false,
                vysledky: vec![],
                po_davke: None,
            }),
        }
    }
}

impl<T: Send + 'static> Rad<T> {
    /// Pridá úlohu `id`; `false` = úloha s týmto id už čaká alebo beží (nepridá sa znova).
    /// `po_davke` = súhrn, keď sa rad vyprázdni (platí posledný zadaný), `spusti` spustí
    /// pracovníka radu (napr. [`Vnutro::rt_spawn`]), ak ešte nebeží.
    pub fn pridaj<F>(
        &'static self,
        id: &str,
        praca: impl FnOnce(CancellationToken) -> F + Send + 'static,
        po_davke: impl FnOnce(Vec<T>) + Send + 'static,
        spusti: impl FnOnce(Praca<()>),
    ) -> bool
    where
        F: Future<Output = T> + Send + 'static,
    {
        let mut s = self.stav.lock().unwrap();
        if s.cakajuce.iter().any(|(i, _)| i == id) || s.bezi.as_ref().is_some_and(|(i, _)| i == id)
        {
            return false;
        }
        s.cakajuce
            .push_back((id.to_string(), Box::new(move |z| Box::pin(praca(z)))));
        s.po_davke = Some(Box::new(po_davke));
        if !std::mem::replace(&mut s.pracovnik, true) {
            spusti(Box::pin(self.pracuj()));
        }
        true
    }

    /// Zruší úlohu: čakajúca sa vyradí, bežiaca dostane zrušenie. `false` = taká úloha nie je.
    pub fn zrus(&self, id: &str) -> bool {
        let mut s = self.stav.lock().unwrap();
        if let Some(k) = s.cakajuce.iter().position(|(i, _)| i == id) {
            s.cakajuce.remove(k);
            return true;
        }
        match &s.bezi {
            Some((i, z)) if i == id => {
                z.cancel();
                true
            }
            _ => false,
        }
    }

    /// Úloha `id` čaká alebo beží.
    pub fn obsahuje(&self, id: &str) -> bool {
        let s = self.stav.lock().unwrap();
        s.cakajuce.iter().any(|(i, _)| i == id) || s.bezi.as_ref().is_some_and(|(i, _)| i == id)
    }

    /// Bežiaca úloha a počet čakajúcich.
    pub fn stav(&self) -> (Option<String>, usize) {
        let s = self.stav.lock().unwrap();
        (s.bezi.as_ref().map(|(i, _)| i.clone()), s.cakajuce.len())
    }

    async fn pracuj(&'static self) {
        loop {
            let dalsia = {
                let mut s = self.stav.lock().unwrap();
                match s.cakajuce.pop_front() {
                    Some((id, tvorca)) => {
                        let z = CancellationToken::new();
                        s.bezi = Some((id, z.clone()));
                        Some((tvorca, z))
                    }
                    None => {
                        // koniec dávky – pod tým istým zámkom, aby nová úloha spustila nového
                        // pracovníka
                        s.bezi = None;
                        s.pracovnik = false;
                        let v = std::mem::take(&mut s.vysledky);
                        let po = s.po_davke.take();
                        drop(s);
                        if let (Some(f), false) = (po, v.is_empty()) {
                            f(v);
                        }
                        return;
                    }
                }
            };
            let Some((tvorca, z)) = dalsia else { return };
            let r = tvorca(z).await;
            let mut s = self.stav.lock().unwrap();
            s.vysledky.push(r);
            s.bezi = None;
        }
    }
}

#[cfg(test)]
mod testy {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, LazyLock};

    static RAD: LazyLock<Rad<usize>> = LazyLock::new(Rad::default);

    #[tokio::test]
    async fn rad_po_jednej_zrusenie_a_suhrn() {
        let naraz = Arc::new(AtomicUsize::new(0));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Vec<usize>>();
        let (pusti, cakaj) = tokio::sync::watch::channel(false);
        let mut pridane = vec![];
        for n in 0..3usize {
            let (naraz, tx, mut cakaj) = (naraz.clone(), tx.clone(), cakaj.clone());
            pridane.push(RAD.pridaj(
                &format!("u{n}"),
                move |z: CancellationToken| async move {
                    assert_eq!(naraz.fetch_add(1, Ordering::SeqCst), 0, "len jedna naraz");
                    tokio::select! {
                        _ = z.cancelled() => {}
                        _ = cakaj.wait_for(|x| *x) => {}
                    }
                    naraz.fetch_sub(1, Ordering::SeqCst);
                    if z.is_cancelled() {
                        100
                    } else {
                        n
                    }
                },
                move |v| tx.send(v).unwrap(),
                |f| {
                    tokio::spawn(f);
                },
            ));
        }
        assert_eq!(pridane, vec![true; 3]);
        assert!(
            !RAD.pridaj("u1", |_| async { 9 }, |_| {}, |_| {}),
            "už čaká"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert_eq!(RAD.stav(), (Some("u0".into()), 2));
        assert!(RAD.zrus("u2"), "čakajúca sa vyradí");
        assert!(RAD.zrus("u0"), "bežiaca dostane zrušenie");
        assert!(!RAD.zrus("nie"));
        pusti.send(true).unwrap();
        let v = rx.recv().await.unwrap();
        assert_eq!(v, vec![100, 1], "súhrn dávky: zrušená a dokončená");
        assert_eq!(RAD.stav(), (None, 0));
        drop(cakaj);
    }
}
