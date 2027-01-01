//! Služba pre okno Komety: metódy a tvary dát, ktoré volá rozhranie. Používa ju aplikácia Tauri
//! aj `kometa okno`.
//!
//! Každé volanie vráti `{"ok": true, "data": …}` alebo `{"ok": false, "chyba": "…", "podrobnosti": "…"}`.

pub mod aktualizacie;
pub mod archivy;
pub mod baliky;
pub mod cd;
pub mod dabing;
pub mod doplnenie;
pub mod doplnky;
pub mod fronta;
pub mod hlasitost;
pub mod jazyky;
pub mod konverzia;
pub mod kurzy;
pub mod linka;
pub mod musicbrainz;
pub mod napalovanie;
pub mod nastavenia;
pub mod nastroje;
pub mod nazvy;
pub mod nazvy_yt;
pub mod osnova;
pub mod pomocnici;
pub mod prehlad;
pub mod preklad;
pub mod preklady;
pub mod prostredie;
pub mod proxy;
pub mod rec_modely;
pub mod server;
pub mod spracovanie;
pub mod stahovanie;
pub mod strazca;
pub mod titulky;
pub mod ucty;
pub mod vymena;
pub mod ytdlp;
pub mod zdroje;
pub mod znacky;
pub mod zvuk;

use crate::chyba::{Chyba, Vysledok};
use crate::udalosti;
use crate::web::{skener::Skener, vzory};
use fronta::{Fronta, Nova, Polozka, Stav};
use nastavenia::Nastavenia;
use nastroje::Nastroje;
use prostredie::Prostredie;
use serde::de::DeserializeOwned;
use serde_json::{json, Map, Value};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub const VERZIA: &str = env!("CARGO_PKG_VERSION");

/// Metódy, ktoré smie volať okno.
pub const METODY: &[&str] = &[
    "init",
    "stav",
    "aktualizacia_skontroluj",
    "aktualizacia_instaluj",
    "aktualizacia_pri_starte",
    "pridat",
    "rozpoznat",
    "kolekcia",
    "pridat_vybrane",
    "skenovat",
    "pridat_zo_skenu",
    "pozastavit",
    "spustit",
    "presunut",
    "odstranit",
    "vycistit_hotove",
    "vycistit_front",
    "zadat_heslo",
    "nastavit_heslo",
    "rozbalit",
    "titulky_doplnit",
    "schranka_stiahnut",
    "schranka_zahodit",
    "schranka_heslo",
    "kurz_otvorit",
    "kurz_nacitat",
    "kurz_stiahnut",
    "kurz_zalozky",
    "kurz_zalozka_ulozit",
    "kurz_zalozka_zmazat",
    "kurz_prihlasit",
    "kurz_prejst",
    "kurz_prechod",
    "kurz_prechod_zastavit",
    "kurz_vybrane",
    "kurz_vybrany_ulozit",
    "kurz_vybrane_zmazat",
    "kurzy_stiahnute",
    "kurz_prehlad_otvorit",
    "kurz_odkazy_materialov",
    "konverzia_info",
    "konverzia_vybrat",
    "konverzia_nacitaj",
    "konverzia_plan",
    "konverzia_spustit",
    "konverzia_zrusit",
    "konverzia_vycistit",
    "konverzia_priecinok_vybrat",
    "konverzia_priecinok_otvorit",
    "zvuk_info",
    "zvuk_vybrat",
    "zvuk_nacitaj",
    "zvuk_plan",
    "zvuk_obal",
    "zvuk_obal_vybrat",
    "zvuk_znacky_z_nazvu",
    "zvuk_spustit",
    "zvuk_zrusit",
    "zvuk_vycistit",
    "zvuk_ulozit_znacky",
    "cd_mechaniky",
    "cd_nacitaj",
    "cd_obal",
    "cd_spustit",
    "cd_zrusit",
    "cd_vycistit",
    "cd_vysunut",
    "cd_pridat_do_musicbrainz",
    "nap_info",
    "nap_mechaniky",
    "nap_vybrat",
    "nap_data_plan",
    "nap_obraz_info",
    "nap_spustit",
    "nap_zrusit",
    "nap_vycistit",
    "nap_vysunut",
    "subory_na_zmazanie",
    "zmazat_subory",
    "pozastavit_vsetko",
    "spustit_vsetko",
    "otvorit",
    "otvorit_subor",
    "schranka",
    "jazyky_nacitat",
    "jazyky_zistit",
    "jazyky_stiahnut",
    "jazyky_zrusit",
    "nazvy_videi",
    "vybrat_priecinok",
    "vybrat_video",
    "prihlasit",
    "odhlasit",
    "ulozit_nastavenia",
    "linka_zmerat",
    "linka_zabudnut",
    "doinstalovat_ytdlp",
    "doinstalovat_ffmpeg",
    "doinstalovat_deno",
    "preklad_stiahnut",
    "preklad_zrusit",
    "preklad_odstranit",
    "preklad_priecinok_vybrat",
    "preklad_uloha_zrusit",
    "preklad_uloha_znova",
    "preklady_vycistit",
    "preklady_priecinok_otvorit",
    "preklady_vybrat",
    "preklady_nacitaj",
    "preklady_pridat",
    "preklady_starsie",
    "preklady_ukazka",
    "preklady_ukazka_zavriet",
    "preklady_vymenit",
    "preklady_vratit",
    "rec_stiahnut",
    "rec_zrusit",
    "rec_odstranit",
    "rec_zistit",
    "rec_priecinok_otvorit",
    "dabing_vybrat",
    "dabing_nacitaj",
    "dabing_pridat",
    "dabing_pozastavit",
    "dabing_pokracovat",
    "dabing_zrusit",
    "dabing_znova",
    "dabing_vycistit",
    "dabing_vratit",
];

/// Graf rýchlosti: jeden bod za sekundu, posledných 90 s.
struct Graf {
    body: VecDeque<f64>,
    posledny: Instant,
}

#[derive(Default, Clone)]
struct Instalacia {
    /// čo sa inštaluje: „yt-dlp“, „Deno“ alebo „FFmpeg“
    co: &'static str,
    bezi: bool,
    text: String,
    podiel: f64,
}

pub struct Vnutro {
    pub priecinok: PathBuf,
    pub nastavenia: Mutex<Nastavenia>,
    pub fronta: Mutex<Fronta>,
    pub prostredie: Box<dyn Prostredie>,
    pub nastroje: Nastroje,
    pub ucty: ucty::Ucty,
    pub jazyky: jazyky::Jazyky,
    zaznam: Mutex<VecDeque<String>>,
    graf: Mutex<Graf>,
    posledne_volanie: Mutex<Instant>,
    instalacia: Mutex<Instalacia>,
    /// strážca schránky: zachytené odkazy
    pub strazca: Mutex<strazca::Strazca>,
    /// prihlásenie z prehliadača kurzov (cookies) – len v pamäti
    pub prihlasenia: Mutex<Vec<(String, String)>>,
    /// priečinok kurzu, ktorý je práve otvorený – súbory stiahnuté v prehliadači kurzov idú
    /// do jeho MATERIALY
    pub kurz_aktivny: Mutex<Option<PathBuf>>,
    /// súbory, ktoré sa práve sťahujú v prehliadači kurzov (aby rovnaký názov dostal číslo)
    z_prehliadaca: Mutex<std::collections::HashSet<PathBuf>>,
    /// nová verzia Komety: kontrola, stiahnutie, inštalácia
    pub aktualizacia: Mutex<aktualizacie::StavAktualizacie>,
    /// konverzia videí a zvuku (FFmpeg)
    pub konverzia: Mutex<konverzia::Konverzie>,
    /// konverzia zvuku (FFmpeg, značky, ReplayGain)
    pub zvuk: Mutex<zvuk::KonverzieZvuku>,
    /// hudobné CD: čítanie a uloženie
    pub cd: Mutex<cd::StavCd>,
    /// napaľovanie diskov
    pub napalovanie: Mutex<napalovanie::StavNapalovania>,
    /// šetrenie linky: strop pre všetky sťahovania, kapacita linky, meranie
    pub linka: linka::Linka,
    /// offline preklad titulkov: modely (stav, sťahovanie)
    pub preklad: Mutex<preklad::StavPrekladu>,
    /// rad prekladov titulkov IRIS (úlohy pre okno)
    pub preklady: Mutex<preklady::StavPrekladov>,
    /// titulky z dabingu: modely na prepis reči a rad
    pub rec_modely: Mutex<rec_modely::StavRecModelov>,
    pub dabing: Mutex<dabing::StavDabingu>,
    /// karta, ktorú má okno ukázať (po kliknutí na oznámenie) – okno si ju vezme pri ďalšom stave
    ukaz_stranku: Mutex<Option<String>>,
    rt: tokio::runtime::Handle,
    /// prostredie okna pre UI: "aplikacia" (Tauri) alebo "prehliadac"
    pub okno: &'static str,
    /// verzia programu, ktorú ukáže okno (aplikácia má vlastnú, `kometa okno` verziu jadra)
    verzia: &'static str,
}

impl Vnutro {
    pub fn zapis(&self, s: impl Into<String>) {
        let mut z = self.zaznam.lock().unwrap();
        if z.len() >= 300 {
            z.pop_front();
        }
        z.push_back(s.into());
    }

    pub fn rt_spawn<F>(&self, f: F)
    where
        F: std::future::Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.rt.spawn(f);
    }

    /// Spustí čakajúce položky do limitu súbežných sťahovaní.
    pub fn naplanuj(self: &Arc<Self>) {
        let (limit, limit_yt) = {
            let n = self.nastavenia.lock().unwrap();
            (
                n.cislo("parallel", 2).clamp(1, 6) as usize,
                n.cislo("parallel_yt", 2).clamp(1, 4) as usize,
            )
        };
        let mut f = self.fronta.lock().unwrap();
        for (id, z) in f.na_spustenie(limit, limit_yt) {
            let uloha = self
                .rt
                .spawn(stahovanie::prace(self.clone(), id.clone(), z));
            if let Some(b) = f.behy.get_mut(&id) {
                b.uloha = Some(uloha);
            }
        }
        f.uloz(true);
    }

    /// Priečinok pre konverzie (vlastný, inak predvolený) – nezávislý od priečinka na sťahovanie.
    pub fn priecinok_konverzie(&self) -> PathBuf {
        let p = self.nastavenia.lock().unwrap().text("konverzia_priecinok");
        if p.trim().is_empty() {
            nastavenia::predvolene_konverzie()
        } else {
            PathBuf::from(p.trim())
        }
    }

    fn priecinok_vystupu(&self) -> String {
        let n = self.nastavenia.lock().unwrap();
        let mut o = n.text("outdir");
        if o.is_empty() {
            o = nastavenia::predvoleny_vystup()
                .to_string_lossy()
                .into_owned();
        }
        let _ = std::fs::create_dir_all(&o);
        o
    }
}

/// Formát položky podľa stránky: z úložiska sa stiahne hotový súbor („subor“),
/// „Video s jazykmi“ ide len pri YouTube – ostatné stránky dostanú bežné video.
fn format_pre(url: &str, preset: &str) -> String {
    if zdroje::je_ulozisko(url) {
        "subor".into()
    } else if preset == "jazyky" && zdroje::nazov_zdroja(url) != "YouTube" {
        "video".into()
    } else {
        preset.into()
    }
}

#[derive(Clone)]
pub struct Sluzba {
    v: Arc<Vnutro>,
}

impl From<Arc<Vnutro>> for Sluzba {
    fn from(v: Arc<Vnutro>) -> Self {
        Sluzba { v }
    }
}

fn chyba(t: impl Into<String>) -> Chyba {
    Chyba::Ine(t.into())
}

/// Argument `i` z poľa argumentov okna; chýbajúci = predvolená hodnota typu.
fn arg<T: DeserializeOwned + Default>(args: &[Value], i: usize) -> Vysledok<T> {
    match args.get(i) {
        None | Some(Value::Null) => Ok(T::default()),
        Some(v) => serde_json::from_value(v.clone()).map_err(|_| chyba("Neplatné údaje z okna.")),
    }
}

impl Sluzba {
    /// `rt` = runtime, na ktorom bežia sťahovania. `okno` = "aplikacia" alebo "prehliadac".
    pub fn new(
        prostredie: Box<dyn Prostredie>,
        rt: tokio::runtime::Handle,
        okno: &'static str,
        verzia: &'static str,
    ) -> Self {
        let priecinok = nastavenia::priecinok_nastaveni();
        let n = Nastavenia::nacitaj(&priecinok);
        let pokracovat = n.ano("autoresume", true);
        let v = Arc::new(Vnutro {
            fronta: Mutex::new(Fronta::nacitaj(&priecinok, pokracovat)),
            linka: linka::Linka::nacitaj(&priecinok),
            nastroje: Nastroje::new(&priecinok),
            ucty: ucty::Ucty::new(),
            jazyky: jazyky::Jazyky::default(),
            nastavenia: Mutex::new(n),
            priecinok,
            prostredie,
            zaznam: Mutex::new(VecDeque::new()),
            graf: Mutex::new(Graf {
                body: VecDeque::from(vec![0.0; 90]),
                posledny: Instant::now(),
            }),
            posledne_volanie: Mutex::new(Instant::now()),
            instalacia: Mutex::new(Instalacia::default()),
            strazca: Mutex::new(strazca::Strazca::default()),
            prihlasenia: Mutex::new(vec![]),
            kurz_aktivny: Mutex::new(None),
            konverzia: Mutex::new(Default::default()),
            zvuk: Mutex::new(Default::default()),
            cd: Mutex::new(Default::default()),
            napalovanie: Mutex::new(Default::default()),
            preklad: Mutex::new(Default::default()),
            preklady: Mutex::new(Default::default()),
            rec_modely: Mutex::new(Default::default()),
            dabing: Mutex::new(Default::default()),
            ukaz_stranku: Mutex::new(None),
            z_prehliadaca: Mutex::new(Default::default()),
            aktualizacia: Mutex::new(aktualizacie::StavAktualizacie::default()),
            rt,
            okno,
            verzia,
        });
        let s = Sluzba { v };
        let oprava = s.v.nastavenia.lock().unwrap().opraveny_priecinok.clone();
        if let Some((stary, novy)) = oprava {
            s.v.zapis(format!(
                "Sťahujem do {novy} (systémový priečinok Videá). Skôr stiahnuté súbory ostali v {stary}."
            ));
        }
        // strop linky platí skôr, než sa rozbehnú sťahovania
        linka::spusti(&s.v);
        s.v.naplanuj();
        stahovanie::obnov_prerusene(&s.v);
        ucty::over_pri_starte(&s.v);
        strazca::spusti(&s.v);
        pomocnici::spusti(&s.v);
        aktualizacie::spusti(&s.v);
        preklad::spusti(&s.v);
        preklady::obnov(&s.v);
        rec_modely::spusti(&s.v);
        dabing::obnov(&s.v);
        s
    }

    pub fn vnutro(&self) -> &Arc<Vnutro> {
        &self.v
    }

    /// Koľko sekúnd sa okno neozvalo (okno v prehliadači sa pýta na stav každú pol sekundu).
    pub fn ticho_sekund(&self) -> f64 {
        self.v
            .posledne_volanie
            .lock()
            .unwrap()
            .elapsed()
            .as_secs_f64()
    }

    /// Pri zatváraní: zastaví sťahovania tak, aby sa pri ďalšom spustení pokračovalo.
    /// Okno sa má ukázať na karte `stranka` (klik na oznámenie): „schranka“, „stahovanie“…
    /// Okno kartu prepne pri najbližšom stave.
    pub fn ukaz_stranku(&self, stranka: &str) {
        *self.v.ukaz_stranku.lock().unwrap() = Some(stranka.to_string());
    }

    /// Priečinok MATERIALY práve otvoreného kurzu – sem sa ukladá, čo sa stiahne v prehliadači
    /// kurzov (bez otvoreného kurzu `KURZY/Z prehliadača kurzov/MATERIALY`).
    pub fn priecinok_z_prehliadaca(&self) -> PathBuf {
        let v = &self.v;
        v.kurz_aktivny
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(|| {
                Path::new(&v.priecinok_vystupu())
                    .join(kurzy::PRIECINOK_KURZOV)
                    .join("Z prehliadača kurzov")
            })
            .join(kurzy::PRIECINOK_MATERIALOV)
    }

    /// Prehliadač kurzov začína sťahovať súbor (napr. ZIP z odkazu v materiáloch): kam ho uložiť –
    /// do MATERIALY otvoreného kurzu, s číslom na konci, keď už súbor s tým názvom je.
    pub fn ciel_z_prehliadaca(&self, navrh: &Path) -> PathBuf {
        let priecinok = self.priecinok_z_prehliadaca();
        let _ = std::fs::create_dir_all(&priecinok);
        let meno = navrh
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut rezervovane = self.v.z_prehliadaca.lock().unwrap();
        let c = kurzy::volny_subor(&priecinok, &meno, &|c| rezervovane.contains(c));
        rezervovane.insert(c.clone());
        c
    }

    /// Sťahovanie v prehliadači kurzov skončilo: súbor pribudne do zoznamu (Hotové) a do
    /// prehľadu kurzu.
    pub fn stiahnute_z_prehliadaca(&self, url: &str, cesta: &Path, ok: bool) {
        let v = &self.v;
        v.z_prehliadaca.lock().unwrap().remove(cesta);
        let meno = cesta
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !ok || !cesta.is_file() {
            v.zapis(format!(
                "✖ Prehliadač kurzov: „{meno}“ sa nepodarilo stiahnuť"
            ));
            return;
        }
        let velkost = std::fs::metadata(cesta).map(|m| m.len()).unwrap_or(0);
        v.fronta
            .lock()
            .unwrap()
            .pridaj_hotovy(url, &meno, cesta, velkost);
        let kde = cesta
            .parent()
            .and_then(Path::parent)
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        v.zapis(format!(
            "📎 Z prehliadača kurzov: {meno} → {kde}/{}",
            kurzy::PRIECINOK_MATERIALOV
        ));
        if let Some(koren) = cesta.parent().and_then(Path::parent) {
            prehlad::obnov(koren);
        }
        v.prostredie.oznam(
            "Kometa – materiál stiahnutý",
            &format!(
                "{meno} je v priečinku {kde}/{}",
                kurzy::PRIECINOK_MATERIALOV
            ),
        );
    }

    pub async fn zatvor(&self) {
        let v = &self.v;
        // zapamätané rýchlosti linky; prípadné meranie linky už sťahovania nedrží
        linka::uloz(v);
        crate::brzda::linka().zastav(false);
        // konverzie a čítanie CD: zrušiť, aby ich FFmpeg po zatvorení nebežal ďalej (vo Windows
        // by prežil Kometu) a rozpracované súbory sa upratali; napaľovanie sa nepreruší
        // (aktualizácia sa počas neho nespustí – aktualizacie::prekazka_instalacie)
        konverzia::zastav_vsetko(v);
        zvuk::zastav_vsetko(v);
        if v.cd.lock().unwrap().cita() {
            cd::zrus(v);
        }
        let (ulohy, bezalo) = {
            let mut f = v.fronta.lock().unwrap();
            f.zatvara = true;
            let bezalo: Vec<String> = f
                .polozky
                .iter()
                .filter(|p| p.stav == Stav::Stahuje)
                .map(|p| p.id.clone())
                .collect();
            let ulohy: Vec<_> = f
                .behy
                .values_mut()
                .filter_map(|b| {
                    b.zrusenie.cancel();
                    b.uloha.take()
                })
                .collect();
            (ulohy, bezalo)
        };
        // sťahovania sa zastavujú naraz (nie každé zvlášť po 8 s) – Kometa sa zatvorí rýchlo
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(8),
            futures_util::future::join_all(ulohy),
        )
        .await;
        let koniec = Instant::now() + std::time::Duration::from_secs(5);
        while (konverzia::pracuje(v) || zvuk::pracuje(v) || v.cd.lock().unwrap().cita())
            && Instant::now() < koniec
        {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let pokracovat = v.nastavenia.lock().unwrap().ano("autoresume", true);
        let mut f = v.fronta.lock().unwrap();
        for id in bezalo {
            f.uprav(&id, |p| {
                if matches!(p.stav, Stav::Pauza | Stav::Stahuje) {
                    p.stav = if pokracovat { Stav::Caka } else { Stav::Pauza };
                }
            });
        }
        f.uloz(true);
    }

    /// Jednotná odpoveď pre okno.
    pub async fn volaj(&self, metoda: &str, args: Vec<Value>) -> Value {
        *self.v.posledne_volanie.lock().unwrap() = Instant::now();
        if !METODY.contains(&metoda) {
            return json!({"ok": false, "chyba": "Neznáma akcia."});
        }
        match self.vykonaj(metoda, &args).await {
            Ok(data) => json!({"ok": true, "data": data}),
            Err(e) => {
                let t = e.to_string();
                let (veta, podrobnosti) = match t.split_once("\n\nPodrobnosti: ") {
                    Some((a, b)) => (a.to_string(), b.to_string()),
                    None => (t, String::new()),
                };
                json!({"ok": false, "chyba": veta, "podrobnosti": podrobnosti})
            }
        }
    }

    async fn vykonaj(&self, m: &str, a: &[Value]) -> Vysledok<Value> {
        let v = &self.v;
        Ok(match m {
            "init" => self.init(),
            "stav" => self.stav(),
            "pridat" => self.pridat(&arg::<String>(a, 0)?, &arg::<String>(a, 1)?, &arg::<String>(a, 2)?)?,
            "zadat_heslo" => {
                let (id, heslo) = (arg::<String>(a, 0)?, arg::<String>(a, 1)?);
                let rozbalit = {
                    let mut f = v.fronta.lock().unwrap();
                    let Some(p) = f.najdi(&id).cloned() else {
                        return Err(chyba("Položka už nie je vo fronte."));
                    };
                    let archiv = p.stav == Stav::Hotovo;
                    f.uprav(&id, |x| x.heslo = heslo.clone());
                    if !archiv {
                        f.spusti(std::slice::from_ref(&id));
                    }
                    archiv
                };
                if rozbalit {
                    stahovanie::skus_rozbalit(v, &id, Some(heslo), true);
                } else {
                    v.naplanuj();
                }
                Value::Null
            }
            "nastavit_heslo" => {
                let (ids, heslo) = (arg::<Vec<String>>(a, 0)?, arg::<String>(a, 1)?);
                json!(self.nastavit_heslo(&ids, heslo.trim()))
            }
            "titulky_doplnit" => json!(doplnenie::doplnit(v, &arg::<Vec<String>>(a, 0)?)),
            "rozbalit" => {
                stahovanie::skus_rozbalit(v, &arg::<String>(a, 0)?, None, true);
                Value::Null
            }
            "schranka_heslo" => {
                let (ids, heslo) = (arg::<Option<Vec<String>>>(a, 0)?, arg::<String>(a, 1)?);
                json!(strazca::nastav_heslo(v, ids.as_deref(), &heslo))
            }
            "schranka_stiahnut" => {
                let ids = arg::<Option<Vec<String>>>(a, 0)?;
                let preset = self.preset(&arg::<String>(a, 1)?);
                let vybrane = strazca::vyber(v, ids.as_deref());
                let (kolekcie, ostatne): (Vec<_>, Vec<_>) = vybrane.into_iter().partition(|z| z.kolekcia);
                let ostatne_mena: Vec<(String, String)> = ostatne
                    .iter()
                    .filter(|z| archivy::rozpoznaj(Path::new(&z.nazov)).is_some())
                    .map(|z| (z.url.clone(), z.nazov.clone()))
                    .collect();
                // každé heslo ide so svojimi odkazmi (rôzne skupiny môžu mať rôzne heslá)
                let mut podla_hesla: Vec<(String, Vec<String>)> = vec![];
                for z in ostatne {
                    match podla_hesla.iter_mut().find(|(h, _)| *h == z.heslo) {
                        Some((_, u)) => u.push(z.url),
                        None => podla_hesla.push((z.heslo, vec![z.url])),
                    }
                }
                let mena: Vec<(String, String)> = ostatne_mena;
                let n: usize = podla_hesla
                    .iter()
                    .map(|(heslo, urls)| self.pridat_odkazy(urls, &preset, heslo))
                    .sum();
                // názvy súborov zo schránky (aj od Webshare) – časti balíka sa zoskupia hneď
                {
                    let mut f = v.fronta.lock().unwrap();
                    for (url, nazov) in &mena {
                        let ids: Vec<String> = f
                            .polozky
                            .iter()
                            .filter(|p| p.url == *url && p.nazov.is_empty() && p.stav != Stav::Hotovo)
                            .map(|p| p.id.clone())
                            .collect();
                        for i in ids {
                            f.uprav(&i, |x| x.nazov = nazov.clone());
                        }
                    }
                    baliky::zdedit_hesla_fronty(&mut f);
                }
                json!({"pridane": n, "kolekcie": kolekcie.into_iter().map(|z| z.url).collect::<Vec<_>>()})
            }
            "schranka_zahodit" => {
                strazca::vyber(v, arg::<Option<Vec<String>>>(a, 0)?.as_deref());
                Value::Null
            }
            "kurz_otvorit" => {
                let url = arg::<String>(a, 0)?;
                let url = url.trim();
                let url = if url.starts_with("http://") || url.starts_with("https://") {
                    url.to_string()
                } else {
                    format!("https://{url}")
                };
                if url::Url::parse(&url).is_err() {
                    return Err(chyba("Zadaj adresu stránky, napríklad https://kurzy.example.com"));
                }
                // ktorý kurz sa otvára (Vybrané kurzy, odkaz z materiálov) – tam pôjdu súbory
                // stiahnuté v prehliadači
                let kurz = arg::<Value>(a, 1)?;
                let vystup = v.priecinok_vystupu();
                let kurzy_dir = Path::new(&vystup).join(kurzy::PRIECINOK_KURZOV);
                if let Some(p) = kurz["priecinok"].as_str().map(PathBuf::from) {
                    if p.parent() == Some(kurzy_dir.as_path()) {
                        *v.kurz_aktivny.lock().unwrap() = Some(p);
                    }
                } else if let Some(n) = kurz["nazov"].as_str().filter(|n| !n.trim().is_empty()) {
                    let k = kurzy::Kurz { nazov: n.into(), adresa: url.clone(), ..Default::default() };
                    *v.kurz_aktivny.lock().unwrap() = Some(kurzy::koren_kurzu(&k, &vystup));
                }
                v.prostredie.prehliadac_otvor(&url).map_err(chyba)?;
                Value::Null
            }
            "kurz_odkazy_materialov" => {
                // odkazy v .txt materiáloch stiahnutého kurzu (len priečinky v KURZY)
                let p = PathBuf::from(arg::<String>(a, 0)?);
                let kurzy_dir = Path::new(&v.priecinok_vystupu()).join(kurzy::PRIECINOK_KURZOV);
                if p.parent() != Some(kurzy_dir.as_path()) {
                    return Err(chyba("Kurz sa nenašiel."));
                }
                let mut out = vec![];
                let mut subory: Vec<PathBuf> = std::fs::read_dir(p.join(kurzy::PRIECINOK_MATERIALOV))
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|e| e.path())
                    .filter(|c| c.extension().is_some_and(|x| x.eq_ignore_ascii_case("txt")))
                    .collect();
                subory.sort();
                for c in subory.into_iter().take(100) {
                    let Ok(t) = std::fs::read(&c) else { continue };
                    if t.len() > 64 * 1024 {
                        continue;
                    }
                    for odkaz in kurzy::odkazy_v_texte(&String::from_utf8_lossy(&t)).into_iter().take(5) {
                        out.push(json!({
                            "subor": c.file_name().map(|n| n.to_string_lossy().into_owned()),
                            "host": kurzy::hostitel(&odkaz), "odkaz": odkaz,
                        }));
                    }
                }
                Value::Array(out)
            }
            "kurz_prejst" => {
                if !v.prostredie.ma_prehliadac() {
                    return Err(chyba("Prechod osnovy je len v aplikácii (okno prehliadača kurzov)."));
                }
                if v.prostredie.prehliadac_stranka().is_none() {
                    return Err(chyba("Prehliadač kurzov nie je otvorený – otvor stránku kurzu."));
                }
                if !osnova::zacni() {
                    return Err(chyba("Prechod osnovy už beží."));
                }
                let nazov = arg::<String>(a, 0).unwrap_or_default();
                let v2 = v.clone();
                tokio::task::spawn_blocking(move || {
                    let r = osnova::prejdi(
                        &|js| v2.prostredie.prehliadac_skript(js),
                        &std::thread::sleep,
                        if nazov.trim().is_empty() { "Kurz" } else { nazov.trim() },
                    );
                    if let Ok(k) = &r {
                        let lekcii: usize = k.kapitoly.iter().map(|x| x.lekcie.len()).sum();
                        v2.zapis(format!("🎓 Prechod osnovy: {lekcii} lekcií a materiálov"));
                    }
                    osnova::skonci(r);
                });
                Value::Null
            }
            "kurz_prechod" => {
                let kurz = osnova::vysledok();
                if let Some(k) = &kurz {
                    *v.kurz_aktivny.lock().unwrap() = Some(kurzy::koren_kurzu(k, &v.priecinok_vystupu()));
                }
                json!({"stav": osnova::stav(), "kurz": kurz})
            }
            "kurz_prechod_zastavit" => {
                osnova::zastav();
                Value::Null
            }
            "kurz_zalozky" => kurzy::zalozky_pre_okno(),
            "kurz_vybrane" => kurzy::vybrane_pre_okno(),
            "kurz_vybrany_ulozit" => {
                kurzy::uloz_vybrany(&arg::<String>(a, 0)?, &arg::<String>(a, 1)?).map_err(chyba)?;
                kurzy::vybrane_pre_okno()
            }
            "kurz_vybrane_zmazat" => {
                // bez zoznamu (null) = všetky
                kurzy::zmaz_vybrane(arg::<Option<Vec<String>>>(a, 0)?.as_deref()).map_err(chyba)?;
                kurzy::vybrane_pre_okno()
            }
            "kurzy_stiahnute" => kurzy::stiahnute(&v.priecinok_vystupu()),
            "konverzia_info" => {
                let ff = v.nastroje.ffmpeg();
                let akc = v.konverzia.lock().unwrap().akcelerator;
                // grafická karta sa zisťuje raz, na pozadí
                if let (Some(ff), None) = (ff.clone(), akc) {
                    let v2 = v.clone();
                    v.rt_spawn(async move {
                        let a = konverzia::zisti_akcelerator(&ff).await;
                        v2.konverzia.lock().unwrap().akcelerator = Some(a);
                    });
                }
                json!({
                    "ffmpeg": ff.is_some(),
                    "priecinok": v.priecinok_konverzie(),
                    "ffmpeg_doinstalovatelny": nastroje::ffmpeg_doinstalovatelny(),
                    "akcelerator": akc.map(|a| a.nazov),
                    "graficka": akc.map(|a| a.druh != "procesor"),
                })
            }
            "konverzia_vybrat" => {
                let priecinky = arg::<bool>(a, 0)?;
                let start = v.priecinok_vystupu();
                json!(self.blokujuco(move |v| v.prostredie.vyber_na_konverziu(priecinky, &start)).await)
            }
            "konverzia_nacitaj" => {
                let cesty: Vec<PathBuf> = arg::<Vec<String>>(a, 0)?
                    .into_iter()
                    .map(|c| PathBuf::from(c.trim().trim_matches('"')))
                    .filter(|c| !c.as_os_str().is_empty())
                    .collect();
                let rekurzivne = arg::<Option<bool>>(a, 1)?.unwrap_or(true);
                let volby: konverzia::Volby = arg::<Option<konverzia::Volby>>(a, 2)?.unwrap_or_default();
                if let Some(c) = cesty.iter().find(|c| !c.exists()) {
                    return Err(chyba(format!("Nenašiel som: {}", c.display())));
                }
                let subory = tokio::task::spawn_blocking(move || konverzia::najdi_subory(&cesty, rekurzivne))
                    .await
                    .unwrap_or_default();
                konverzia::pre_okno(v, subory, &volby).await
            }
            "konverzia_plan" => {
                let volby: konverzia::Volby = arg::<Option<konverzia::Volby>>(a, 1)?.unwrap_or_default();
                konverzia::pre_okno(v, subory_konverzie(&arg::<Vec<Value>>(a, 0)?), &volby).await
            }
            "konverzia_spustit" => {
                let volby: konverzia::Volby = arg::<Option<konverzia::Volby>>(a, 1)?.unwrap_or_default();
                if v.nastroje.ffmpeg().is_none() {
                    return Err(chyba("Na konverziu treba FFmpeg – doinštaluj ho tlačidlom v karte Konverzia."));
                }
                json!(konverzia::pridaj(v, subory_konverzie(&arg::<Vec<Value>>(a, 0)?), &volby))
            }
            "konverzia_zrusit" => {
                konverzia::zrus(v, &arg::<Vec<String>>(a, 0)?);
                Value::Null
            }
            "konverzia_vycistit" => {
                konverzia::vycisti(v);
                Value::Null
            }
            "konverzia_priecinok_vybrat" => {
                let start = v.priecinok_konverzie().to_string_lossy().into_owned();
                let cesta = self.blokujuco(move |v| v.prostredie.vyber_priecinok_konverzie(&start)).await;
                if !cesta.is_empty() {
                    let mut z = Map::new();
                    z.insert("konverzia_priecinok".into(), json!(cesta));
                    v.nastavenia.lock().unwrap().zmen(&z);
                }
                json!(v.priecinok_konverzie())
            }
            "konverzia_priecinok_otvorit" => {
                let p = v.priecinok_konverzie();
                std::fs::create_dir_all(&p).map_err(|e| chyba(format!("Priečinok sa nedá vytvoriť: {e}")))?;
                self.blokujuco(move |v| v.prostredie.otvor(&p, None)).await;
                Value::Null
            }
            "zvuk_info" => {
                let ff = v.nastroje.ffmpeg();
                let kodery = match &ff {
                    Some(ff) => Some(konverzia::kodery(v, ff).await),
                    None => None,
                };
                json!({
                    "ffmpeg": ff.is_some(),
                    "priecinok": v.priecinok_konverzie(),
                    "ffmpeg_doinstalovatelny": nastroje::ffmpeg_doinstalovatelny(),
                    "kodery": kodery.map(|k| json!({"mp3": k.mp3, "opus": k.opus, "vorbis": k.vorbis})),
                    "jadra": zvuk::naraz_podla_jadier(),
                    "vzor": nazvy::VZOR_PREDVOLENY,
                })
            }
            "zvuk_vybrat" => {
                let priecinky = arg::<bool>(a, 0)?;
                let start = v.priecinok_vystupu();
                json!(self.blokujuco(move |v| v.prostredie.vyber_zvuk(priecinky, &start)).await)
            }
            "zvuk_nacitaj" => {
                let cesty: Vec<PathBuf> = arg::<Vec<String>>(a, 0)?
                    .into_iter()
                    .map(|c| PathBuf::from(c.trim().trim_matches('"')))
                    .filter(|c| !c.as_os_str().is_empty())
                    .collect();
                let rekurzivne = arg::<Option<bool>>(a, 1)?.unwrap_or(true);
                if let Some(c) = cesty.iter().find(|c| !c.exists()) {
                    return Err(chyba(format!("Nenašiel som: {}", c.display())));
                }
                let subory = tokio::task::spawn_blocking(move || {
                    konverzia::najdi_subory_podla(&cesty, rekurzivne, zvuk::je_zvuk)
                })
                .await
                .unwrap_or_default();
                zvuk::nacitaj(v, subory).await
            }
            "zvuk_plan" => {
                let volby: zvuk::VolbyZvuku = arg::<Option<zvuk::VolbyZvuku>>(a, 1)?.unwrap_or_default();
                zvuk::plan(v, arg::<Vec<zvuk::SuborZOkna>>(a, 0)?, &volby).await
            }
            "zvuk_obal" => zvuk::nahlad_suboru(v, Path::new(&arg::<String>(a, 0)?)).await,
            "zvuk_obal_vybrat" => {
                let start = v.priecinok_vystupu();
                let p = self.blokujuco(move |v| v.prostredie.vyber_obrazok(&start)).await;
                if p.is_empty() {
                    Value::Null
                } else {
                    zvuk::nahlad_obrazka(v, Path::new(&p)).await.map_err(chyba)?
                }
            }
            "zvuk_znacky_z_nazvu" => {
                let vzor = arg::<String>(a, 1)?;
                let cesty = arg::<Vec<String>>(a, 0)?;
                json!(cesty
                    .iter()
                    .map(|c| nazvy::znacky_z_nazvu(Path::new(c), &vzor))
                    .collect::<Vec<_>>())
            }
            "zvuk_spustit" => {
                let volby: zvuk::VolbyZvuku = arg::<Option<zvuk::VolbyZvuku>>(a, 1)?.unwrap_or_default();
                if v.nastroje.ffmpeg().is_none() {
                    return Err(chyba("Na konverziu treba FFmpeg – doinštaluj ho tlačidlom v karte Konverzia zvuku."));
                }
                let subory: Vec<zvuk::SuborZOkna> = arg::<Vec<zvuk::SuborZOkna>>(a, 0)?
                    .into_iter()
                    .filter(|s| s.cesta.is_file())
                    .collect();
                json!(zvuk::pridaj(v, subory, &volby).len())
            }
            "zvuk_zrusit" => {
                zvuk::zrus(v, &arg::<Vec<String>>(a, 0)?);
                Value::Null
            }
            "zvuk_vycistit" => {
                zvuk::vycisti(v);
                Value::Null
            }
            "zvuk_ulozit_znacky" => {
                if !arg::<bool>(a, 1)? {
                    return Err(chyba("Značky sa do originálov uložia až po potvrdení v okne."));
                }
                let subory: Vec<zvuk::SuborZOkna> = arg::<Vec<zvuk::SuborZOkna>>(a, 0)?
                    .into_iter()
                    .filter(|s| s.cesta.is_file())
                    .collect();
                let (n, chyby) = zvuk::uloz_do_originalov(v, subory).await;
                json!({
                    "ulozene": n,
                    "chyby": chyby.iter().map(|(n, e)| json!({"nazov": n, "chyba": e})).collect::<Vec<_>>(),
                })
            }
            "cd_mechaniky" => {
                // počas napaľovania sa mechaniky neotvárajú
                if v.cd.lock().unwrap().cita() || v.napalovanie.lock().unwrap().bezi() {
                    json!({"mechaniky": v.cd.lock().unwrap().mechaniky, "cita": true})
                } else {
                    let m = tokio::task::spawn_blocking(cd::mechaniky).await.unwrap_or_default();
                    v.cd.lock().unwrap().mechaniky = m.clone();
                    json!({"mechaniky": m, "cita": false})
                }
            }
            "cd_nacitaj" => cd::nacitaj(v, arg::<String>(a, 0)?).await.map_err(chyba)?,
            "cd_obal" => {
                let o = cd::obal_vydania(v, &arg::<String>(a, 0)?).await;
                let ff = v.nastroje.ffmpeg();
                match o {
                    Some(o) => json!({"nahlad": zvuk::nahlad(ff.as_deref(), &o).await}),
                    None => json!({"nahlad": null}),
                }
            }
            "cd_spustit" => {
                if v.napalovanie.lock().unwrap().bezi() {
                    return Err(chyba("Práve sa napaľuje – počkaj, kým napaľovanie skončí."));
                }
                let volby: zvuk::VolbyZvuku = arg::<Option<zvuk::VolbyZvuku>>(a, 3)?.unwrap_or_default();
                cd::spusti(
                    v,
                    arg::<String>(a, 0)?,
                    arg::<Vec<cd::SkladbaZOkna>>(a, 1)?,
                    arg::<cd::ObalCd>(a, 2)?,
                    volby,
                    arg::<Option<bool>>(a, 4)?.unwrap_or(true),
                    arg::<bool>(a, 5)?,
                )
                .map_err(chyba)?;
                Value::Null
            }
            "cd_zrusit" => {
                cd::zrus(v);
                Value::Null
            }
            "cd_vycistit" => {
                cd::vycisti(v);
                Value::Null
            }
            "cd_vysunut" => {
                let c = arg::<String>(a, 0)?;
                json!(tokio::task::spawn_blocking(move || cd::vysun(&c)).await.unwrap_or(false))
            }
            "nap_info" => json!({
                "system": if cfg!(windows) { "windows" } else if cfg!(target_os = "macos") { "macos" } else { "linux" },
                "skusobne": !cfg!(windows),
                "nastroj": napalovanie::chyba_nastroja(),
                "ffmpeg": v.nastroje.ffmpeg().is_some(),
                "ffmpeg_doinstalovatelny": nastroje::ffmpeg_doinstalovatelny(),
                "priecinok": v.priecinok_konverzie(),
            }),
            "nap_mechaniky" => {
                let bezi = v.napalovanie.lock().unwrap().bezi();
                match self.blokujuco(napalovanie::mechaniky).await {
                    Ok(m) => json!({"mechaniky": m, "chyba": null, "bezi": bezi}),
                    Err(e) => json!({"mechaniky": [], "chyba": e, "bezi": bezi}),
                }
            }
            "nap_vybrat" => {
                let druh = arg::<String>(a, 0)?;
                let start = v.priecinok_vystupu();
                json!(self.blokujuco(move |v| v.prostredie.vyber_na_disk(&druh, &start)).await)
            }
            "nap_data_plan" => {
                let cesty: Vec<PathBuf> = arg::<Vec<String>>(a, 0)?.into_iter().map(PathBuf::from).collect();
                let nazov = arg::<String>(a, 1)?;
                tokio::task::spawn_blocking(move || napalovanie::plan_dat(&cesty, &nazov))
                    .await
                    .map_err(|e| chyba(e.to_string()))?
            }
            "nap_obraz_info" => {
                let c = PathBuf::from(arg::<String>(a, 0)?);
                let sektorov = napalovanie::iso::over_obraz(&c).map_err(chyba)?;
                json!({"sektorov": sektorov, "bajtov": sektorov * napalovanie::iso::SEKTOR})
            }
            "nap_spustit" => {
                let druh = arg::<String>(a, 0)?;
                let mechanika = arg::<String>(a, 1)?;
                let d = a.get(2).cloned().unwrap_or(Value::Null);
                let volby: napalovanie::VolbyOkna = arg::<Option<napalovanie::VolbyOkna>>(a, 3)?.unwrap_or_default();
                let cesty = || -> Vec<PathBuf> {
                    d.get("cesty")
                        .and_then(|x| serde_json::from_value::<Vec<String>>(x.clone()).ok())
                        .unwrap_or_default()
                        .into_iter()
                        .map(PathBuf::from)
                        .collect()
                };
                let text = |k: &str| d.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                let zadanie = match druh.as_str() {
                    "zvuk" => napalovanie::Zadanie::Zvuk {
                        skladby: d
                            .get("skladby")
                            .and_then(|x| serde_json::from_value(x.clone()).ok())
                            .unwrap_or_default(),
                        album: d
                            .get("album")
                            .and_then(|x| serde_json::from_value(x.clone()).ok())
                            .unwrap_or_default(),
                    },
                    "data" => napalovanie::Zadanie::Data { cesty: cesty(), nazov: text("nazov") },
                    "iso" => napalovanie::Zadanie::UlozitIso {
                        cesty: cesty(),
                        nazov: text("nazov"),
                        priecinok: v.priecinok_konverzie(),
                    },
                    "obraz" => napalovanie::Zadanie::Obraz { cesta: PathBuf::from(text("cesta")) },
                    "mazanie" => napalovanie::Zadanie::Mazanie {
                        uplne: d.get("uplne").and_then(Value::as_bool).unwrap_or(false),
                    },
                    _ => return Err(chyba("Neznáma úloha napaľovania.")),
                };
                napalovanie::spusti(v, mechanika, zadanie, volby).map_err(chyba)?;
                Value::Null
            }
            "nap_zrusit" => {
                napalovanie::zrus(v);
                Value::Null
            }
            "nap_vycistit" => {
                napalovanie::vycisti(v);
                Value::Null
            }
            "nap_vysunut" => {
                if v.napalovanie.lock().unwrap().bezi() {
                    return Err(chyba("Počas napaľovania sa disk vysunúť nedá."));
                }
                let c = arg::<String>(a, 0)?;
                json!(tokio::task::spawn_blocking(move || napalovanie::zapisovac().vysun(&c))
                    .await
                    .unwrap_or(false))
            }
            "cd_pridat_do_musicbrainz" => {
                let odkaz = arg::<String>(a, 0)?;
                if !odkaz.starts_with("https://musicbrainz.org/cdtoc/attach?") {
                    return Err(chyba("Neplatný odkaz."));
                }
                self.blokujuco(move |v| v.prostredie.spusti_subor(Path::new(&odkaz))).await;
                Value::Null
            }
            "kurz_prehlad_otvorit" => {
                let c = PathBuf::from(arg::<String>(a, 0)?);
                // len stránka prehľadu kurzu, nič iné
                if c.file_name().is_some_and(|n| n == prehlad::STRANKA) && c.is_file() {
                    self.blokujuco(move |v| v.prostredie.spusti_subor(&c)).await;
                } else {
                    return Err(chyba("Prehľad kurzu sa nenašiel – stiahni kurz znova."));
                }
                Value::Null
            }
            "kurz_zalozka_ulozit" => {
                let z: kurzy::Zalozka = arg(a, 0)?;
                let heslo = arg::<Option<String>>(a, 1)?;
                kurzy::uloz_zalozku(z, heslo.as_deref()).map_err(chyba)?;
                kurzy::zalozky_pre_okno()
            }
            "kurz_zalozka_zmazat" => {
                kurzy::zmaz_zalozku(&arg::<String>(a, 0)?).map_err(chyba)?;
                kurzy::zalozky_pre_okno()
            }
            "kurz_prihlasit" => {
                let (adresa, _) = v
                    .prostredie
                    .prehliadac_stranka()
                    .ok_or_else(|| chyba("Prehliadač kurzov nie je otvorený – otvor stránku zo záložky."))?;
                let z = kurzy::zalozka_pre_stranku(&adresa)
                    .ok_or_else(|| chyba("Pre túto stránku nemáš uložené prihlásenie."))?;
                let host = kurzy::hostitel(&z.adresa).unwrap_or_default();
                let heslo = ucty::heslo(&kurzy::sluzba_hesla(&host), &z.meno)
                    .ok_or_else(|| chyba("Pre túto stránku nemáš uložené heslo."))?;
                let js = kurzy::skript_prihlasenia(&host, &z.meno, &heslo);
                let v2 = v.clone();
                let t = tokio::task::spawn_blocking(move || v2.prostredie.prehliadac_skript(&js))
                    .await
                    .map_err(|_| chyba("Stránka neodpovedá."))?
                    .map_err(chyba)?;
                let r: Value = serde_json::from_str(&t)
                    .ok()
                    .map(|x: Value| match x {
                        Value::String(s) => serde_json::from_str(&s).unwrap_or(Value::Null),
                        x => x,
                    })
                    .unwrap_or(Value::Null);
                json!({"meno": r["meno"] == true, "heslo": r["heslo"] == true, "ina_stranka": r["chyba"] == "ina-stranka"})
            }
            "kurz_nacitat" => {
                let v2 = v.clone();
                let t = tokio::task::spawn_blocking(move || v2.prostredie.prehliadac_skript(kurzy::ZBER_JS))
                    .await
                    .map_err(|_| chyba("Stránku sa nepodarilo prečítať."))?
                    .map_err(chyba)?;
                let z = kurzy::precitaj_zber(&t)
                    .ok_or_else(|| chyba("Stránku sa nepodarilo prečítať – počkaj, kým sa načíta, a skús znova."))?;
                let k = kurzy::kurz_zo_zberu(&z);
                if k.kapitoly.is_empty() {
                    return Err(chyba(
                        "Na tejto stránke som nenašiel lekcie ani video. Prejdi na stránku s obsahom kurzu (zoznam lekcií).",
                    ));
                }
                *v.kurz_aktivny.lock().unwrap() = Some(kurzy::koren_kurzu(&k, &v.priecinok_vystupu()));
                json!(k)
            }
            "kurz_stiahnut" => {
                let k: kurzy::Kurz = arg(a, 0)?;
                let preset = self.preset(&arg::<String>(a, 1)?);
                let setrne = arg::<Value>(a, 2)?["setrne"].as_bool().unwrap_or(false);
                let v2 = v.clone();
                let adresy: Vec<String> = std::iter::once(k.adresa.clone())
                    .chain(k.kapitoly.iter().flat_map(|x| x.lekcie.iter().map(|l| l.url.clone())))
                    .collect();
                // prihlásenie z okna prehliadača (pre každú doménu lekcií)
                let cookies = tokio::task::spawn_blocking(move || {
                    let mut hosty = std::collections::HashSet::new();
                    let mut out = vec![];
                    for u in adresy {
                        let h = url::Url::parse(&u).ok().and_then(|x| x.host_str().map(str::to_string));
                        if h.is_some_and(|h| hosty.insert(h)) {
                            out.extend(v2.prostredie.prehliadac_cookies(&u));
                        }
                    }
                    out
                })
                .await
                .unwrap_or_default();
                if !cookies.is_empty() {
                    *v.prihlasenia.lock().unwrap() = cookies;
                }
                let vystup = v.priecinok_vystupu();
                let (koren, miesta) = kurzy::plan(&k, &vystup);
                *v.kurz_aktivny.lock().unwrap() = Some(koren.clone());
                let texty = kurzy::uloz_texty(&miesta);
                let nove = kurzy::polozky(&miesta, &k, &preset, setrne);
                // prehľad kurzu (stránka HTML) hneď – stiahnuté lekcie v ňom pribúdajú
                let prehlad = match prehlad::zapis_kurz(&k, &koren, &miesta, &texty) {
                    Ok(c) => Some(c),
                    Err(e) => {
                        v.zapis(format!("Prehľad kurzu sa nepodarilo zapísať: {e}"));
                        None
                    }
                };
                let pocet = nove.len();
                let n = v.fronta.lock().unwrap().pridaj(nove).len();
                v.naplanuj();
                let nazov = koren.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                v.zapis(format!(
                    "🎓 Kurz „{nazov}“: {n} lekcií do sťahovania{}",
                    if setrne { " (šetrne)" } else { "" }
                ));
                if !texty.is_empty() {
                    v.zapis(format!("🎓 Kurz „{nazov}“: uložené texty a testy lekcií: {}", texty.len()));
                }
                json!({
                    "pridane": n, "uz_vo_fronte": pocet - n, "texty": texty.len(),
                    "priecinok": koren, "prehlad": prehlad,
                })
            }
            "rozpoznat" => Value::Array(
                zdroje::odkazy(&arg::<String>(a, 0)?)
                    .into_iter()
                    .take(50)
                    .map(|u| json!({"zdroj": zdroje::nazov_zdroja(&u), "kolekcia": zdroje::je_kolekcia(&u), "ulozisko": zdroje::je_ulozisko(&u), "url": u}))
                    .collect(),
            ),
            "kolekcia" => self.kolekcia(&arg::<String>(a, 0)?, &arg::<String>(a, 1)?).await?,
            "pridat_vybrane" => self.pridat_vybrane(
                &arg::<Vec<Value>>(a, 0)?,
                &arg::<String>(a, 1)?,
                &arg::<String>(a, 2)?,
                arg::<Option<fronta::VolbyJazykov>>(a, 3)?,
            )?,
            "skenovat" => self.skenovat(&arg::<String>(a, 0)?).await?,
            "pridat_zo_skenu" => self.pridat_zo_skenu(&arg::<Vec<Value>>(a, 0)?, &arg::<String>(a, 1)?, &arg::<String>(a, 2)?),
            "pozastavit" => {
                v.fronta.lock().unwrap().pozastav(&arg::<Vec<String>>(a, 0)?);
                Value::Null
            }
            "spustit" => {
                v.fronta.lock().unwrap().spusti(&arg::<Vec<String>>(a, 0)?);
                v.naplanuj();
                Value::Null
            }
            "presunut" => {
                let kam = arg::<String>(a, 1)?;
                if !matches!(kam.as_str(), "hore" | "vyssie" | "nizsie" | "dole") {
                    return Err(chyba("Neplatný smer presunu."));
                }
                json!(v.fronta.lock().unwrap().presun(&arg::<Vec<String>>(a, 0)?, &kam))
            }
            "odstranit" => {
                // položky, ktoré čakajú na preklad, ostanú (len „Zrušiť preklad“)
                let ids = arg::<Vec<String>>(a, 0)?;
                let (odstranene, chranene) = {
                    let mut f = v.fronta.lock().unwrap();
                    let chranene = f.chranene(Some(&ids));
                    (f.odstran(&ids), chranene)
                };
                let n = odstranene.len();
                for (p, uloha) in odstranene {
                    v.rt.spawn(stahovanie::uprac(p, uloha));
                }
                v.naplanuj();
                json!({"odstranene": n, "chranene": chranene})
            }
            "vycistit_hotove" => {
                let mut f = v.fronta.lock().unwrap();
                f.vycisti_hotove();
                json!({"chranene": f.chranene(None)})
            }
            "vycistit_front" => {
                // všetko z frontu preč (okrem položiek, ktoré čakajú na preklad); stiahnuté
                // súbory ostanú, rozpracované sa uprace
                let mut f = v.fronta.lock().unwrap();
                let ids = f.ids();
                for (p, uloha) in f.odstran(&ids) {
                    v.rt.spawn(stahovanie::uprac(p, uloha));
                }
                json!({"chranene": f.chranene(None)})
            }
            "subory_na_zmazanie" => {
                let ids = arg::<Option<Vec<String>>>(a, 0)?;
                let (subory, velkost) = stahovanie::stiahnute_subory(v, ids.as_deref());
                let chranene = v.fronta.lock().unwrap().chranene(ids.as_deref());
                let mut o = json!({"pocet": subory.len(), "velkost": velkost});
                if chranene > 0 {
                    o["chranene"] = json!(chranene);
                }
                o
            }
            "zmazat_subory" => {
                let ids = arg::<Option<Vec<String>>>(a, 0)?;
                stahovanie::zmaz_stiahnute(v, ids.as_deref()).await
            }
            "pozastavit_vsetko" => {
                let mut f = v.fronta.lock().unwrap();
                let ids = f.ids();
                f.pozastav(&ids);
                Value::Null
            }
            "spustit_vsetko" => {
                {
                    let mut f = v.fronta.lock().unwrap();
                    let ids = f.ids();
                    f.spusti(&ids);
                }
                v.naplanuj();
                Value::Null
            }
            "otvorit" => {
                let id = arg::<String>(a, 0)?;
                let p = v.fronta.lock().unwrap().najdi(&id).cloned();
                let (priecinok, oznac) = match p {
                    Some(p) if !p.subor.is_empty() && Path::new(&p.subor).exists() => {
                        let s = PathBuf::from(&p.subor);
                        (s.parent().map(Path::to_path_buf).unwrap_or_default(), Some(s))
                    }
                    Some(p) => (PathBuf::from(&p.priecinok), None),
                    None => (PathBuf::from(v.priecinok_vystupu()), None),
                };
                self.blokujuco(move |v| v.prostredie.otvor(&priecinok, oznac.as_deref())).await;
                Value::Null
            }
            "otvorit_subor" => {
                let s = PathBuf::from(arg::<String>(a, 0)?);
                if s.exists() {
                    let dir = s.parent().map(Path::to_path_buf).unwrap_or_default();
                    self.blokujuco(move |v| v.prostredie.otvor(&dir, Some(&s))).await;
                }
                Value::Null
            }
            "schranka" => json!(self.blokujuco(|v| v.prostredie.schranka()).await),
            "jazyky_zistit" => jazyky::zisti(v, arg::<Vec<String>>(a, 0)?).await?,
            "aktualizacia_skontroluj" => aktualizacie::skontroluj(v).await,
            "aktualizacia_instaluj" => aktualizacie::instaluj(v)?,
            "aktualizacia_pri_starte" => {
                aktualizacie::pri_starte(v, a.first().and_then(Value::as_bool).unwrap_or(true))
            }
            "jazyky_nacitat" => jazyky::nacitaj(v, &arg::<String>(a, 0)?).await?,
            "nazvy_videi" => {
                jazyky::nazvy_videi(
                    v,
                    arg::<Vec<Value>>(a, 0)?,
                    &arg::<Option<String>>(a, 1)?.unwrap_or_default(),
                )
                .await
            }
            "jazyky_stiahnut" => {
                jazyky::stiahni(v, &arg::<Map<String, Value>>(a, 0)?)?;
                Value::Null
            }
            "jazyky_zrusit" => {
                v.jazyky.zrus();
                Value::Null
            }
            "vybrat_priecinok" => {
                let start = v.priecinok_vystupu();
                let cesta = self.blokujuco(move |v| v.prostredie.vyber_priecinok(&start)).await;
                if !cesta.is_empty() {
                    let mut z = Map::new();
                    z.insert("outdir".into(), json!(cesta));
                    v.nastavenia.lock().unwrap().zmen(&z);
                }
                json!(cesta)
            }
            "vybrat_video" => {
                let start = v.priecinok_vystupu();
                json!(self.blokujuco(move |v| v.prostredie.vyber_video(&start)).await)
            }
            "prihlasit" => ucty::prihlas(v, &arg::<String>(a, 0)?, &arg::<String>(a, 1)?, &arg::<String>(a, 2)?).await?,
            "odhlasit" => {
                ucty::odhlas(v, &arg::<String>(a, 0)?);
                Value::Null
            }
            "ulozit_nastavenia" => {
                let z = arg::<Map<String, Value>>(a, 0)?;
                let mut n = v.nastavenia.lock().unwrap();
                n.zmen(&z);
                let out = n.pre_okno();
                drop(n);
                // šetrenie linky: nový strop platí hneď, aj pre bežiace sťahovania
                linka::pouzi(v);
                v.naplanuj();
                out
            }
            "linka_zmerat" => json!(linka::zmeraj_na_pozadi(v, "rucne")),
            "linka_zabudnut" => {
                linka::zabudni(v);
                Value::Null
            }
            "doinstalovat_ffmpeg" => {
                self.doinstalovat("FFmpeg");
                Value::Null
            }
            "doinstalovat_ytdlp" => {
                self.doinstalovat("yt-dlp");
                Value::Null
            }
            "doinstalovat_deno" => {
                self.doinstalovat("Deno");
                Value::Null
            }
            "preklad_stiahnut" => preklad::stiahni(v, &arg::<Vec<String>>(a, 0)?)?,
            "preklad_zrusit" => {
                preklad::zrus(v);
                Value::Null
            }
            "preklad_odstranit" => preklad::odstran(v, &arg::<String>(a, 0)?)?,
            // rad prekladov titulkov IRIS: „Zrušiť preklad“ (id úlohy alebo položky frontu),
            // skúsiť znova, vyčistiť skončené, otvoriť priečinok prekladov
            "preklad_uloha_zrusit" => {
                let id = self.id_ulohy_prekladu(&arg::<String>(a, 0)?);
                json!(preklady::zrus(v, &id))
            }
            "preklad_uloha_znova" => {
                let id = self.id_ulohy_prekladu(&arg::<String>(a, 0)?);
                json!(preklady::znova(v, &id))
            }
            "preklady_vycistit" => {
                preklady::vycisti(v);
                Value::Null
            }
            // karta Titulky a preklad: výber súborov či priečinkov (predvolene „1 Na preklad“),
            // nájdenie titulkov, zaradenie do radu
            "preklady_vybrat" => {
                let priecinky = arg::<bool>(a, 0)?;
                // staršie preklady sa hľadajú od „3 Preložené“, nové súbory od „1 Na preklad“
                let kde = if arg::<bool>(a, 1).unwrap_or(false) { 2 } else { 0 };
                let start = preklady::priprav(&preklady::koren(v))
                    .map(|p| p[kde].to_string_lossy().into_owned())
                    .unwrap_or_else(|_| v.priecinok_vystupu());
                json!(self.blokujuco(move |v| v.prostredie.vyber_na_preklad(priecinky, &start)).await)
            }
            "preklady_nacitaj" => {
                let cesty: Vec<PathBuf> = arg::<Vec<String>>(a, 0)?.into_iter().map(PathBuf::from).collect();
                preklady::nacitaj(v, cesty).await
            }
            "preklady_pridat" => {
                preklady::pridaj(v, arg::<Vec<preklady::NaPreklad>>(a, 0)?, arg::<Vec<String>>(a, 1)?).await?
            }
            // staršie preklady: čím sú preložené a čo sa dá zlepšiť, ukážka, výmena, vrátenie
            "preklady_starsie" => {
                let cesty: Vec<PathBuf> = arg::<Vec<String>>(a, 0)?.into_iter().map(PathBuf::from).collect();
                vymena::najdi(v, cesty).await
            }
            "preklady_ukazka" => {
                vymena::ukazka(v, arg::<vymena::NaVymenu>(a, 0)?);
                Value::Null
            }
            "preklady_ukazka_zavriet" => {
                vymena::zavri_ukazku(v);
                Value::Null
            }
            "preklady_vymenit" => vymena::vymen(v, arg::<Vec<vymena::NaVymenu>>(a, 0)?).await?,
            "preklady_vratit" => vymena::vrat(v, &arg::<String>(a, 0)?, &arg::<String>(a, 1)?)?,
            "preklady_priecinok_otvorit" => {
                let koren = preklady::koren(v);
                let p = preklady::priprav(&koren).map_err(|e| chyba(format!("Priečinok prekladov sa nedá vytvoriť: {e}")))?;
                let d = match arg::<String>(a, 0)?.as_str() {
                    "1" => p[0].clone(),
                    "2" => p[1].clone(),
                    "3" => p[2].clone(),
                    _ => koren,
                };
                self.blokujuco(move |v| v.prostredie.otvor(&d, None)).await;
                Value::Null
            }
            // titulky z dabingu: modely, nájdenie videí, rad
            "rec_stiahnut" => rec_modely::stiahni(v, &arg::<Vec<String>>(a, 0)?)?,
            "rec_zrusit" => {
                rec_modely::zrus(v);
                Value::Null
            }
            "rec_odstranit" => rec_modely::odstran(v, &arg::<String>(a, 0)?)?,
            "rec_zistit" => {
                rec_modely::zisti(v);
                Value::Null
            }
            "rec_priecinok_otvorit" => {
                let d = crate::rec::koren().join("modely");
                std::fs::create_dir_all(&d)?;
                self.blokujuco(move |v| v.prostredie.otvor(&d, None)).await;
                Value::Null
            }
            "dabing_vybrat" => {
                let priecinky = arg::<bool>(a, 0)?;
                let start = v.priecinok_vystupu();
                json!(self.blokujuco(move |v| v.prostredie.vyber_na_konverziu(priecinky, &start)).await)
            }
            "dabing_nacitaj" => {
                let cesty: Vec<PathBuf> = arg::<Vec<String>>(a, 0)?.into_iter().map(PathBuf::from).collect();
                dabing::nacitaj(v, cesty).await?
            }
            "dabing_pridat" => dabing::pridaj(v, arg::<Vec<dabing::NaDabing>>(a, 0)?)?,
            "dabing_pozastavit" => {
                dabing::pozastav(v);
                Value::Null
            }
            "dabing_pokracovat" => {
                dabing::pokracuj(v);
                Value::Null
            }
            "dabing_zrusit" => json!(dabing::zrus(v, &arg::<String>(a, 0)?)),
            "dabing_znova" => json!(dabing::znova(v, &arg::<String>(a, 0)?)?),
            "dabing_vycistit" => {
                dabing::vycisti(v);
                Value::Null
            }
            "dabing_vratit" => dabing::vrat(v, &arg::<String>(a, 0)?, &arg::<String>(a, 1)?).await?,
            "preklad_priecinok_vybrat" => {
                let start = preklad::priecinok_prekladov(&v.nastavenia.lock().unwrap());
                // dialóg začne v priečinku prekladov, ak už je, inak v priečinku sťahovania
                let start = if start.is_dir() { start.to_string_lossy().into_owned() } else { v.priecinok_vystupu() };
                let cesta = self.blokujuco(move |v| v.prostredie.vyber_priecinok(&start)).await;
                if !cesta.is_empty() {
                    let mut z = Map::new();
                    z.insert("preklad_priecinok".into(), json!(cesta));
                    v.nastavenia.lock().unwrap().zmen(&z);
                }
                json!(cesta)
            }
            _ => return Err(chyba("Neznáma akcia.")),
        })
    }

    /// Volanie systému (dialóg, schránka), ktoré blokuje – mimo vlákien sťahovania.
    async fn blokujuco<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Vnutro) -> T + Send + 'static,
    ) -> T {
        let v = self.v.clone();
        tokio::task::spawn_blocking(move || f(&v))
            .await
            .expect("úloha okna")
    }

    fn init(&self) -> Value {
        let n = self.v.nastavenia.lock().unwrap();
        let ytdlp = self.v.nastroje.ytdlp().is_some();
        json!({
            "verzia": self.v.verzia,
            "verzia_jadra": VERZIA,
            "platforma": if cfg!(windows) { "win32" } else if cfg!(target_os = "macos") { "darwin" } else { "linux" },
            "nastavenia": n.pre_okno(),
            "jazyky_poradie": n.jazyky(),
            "nazvy_podporovane": nazvy_yt::podporovane(),
            "nazvy_predvolene": nazvy_yt::PREDVOLENE,
            // register jazykov: poradie CZ, SK, EN, PL, HU, RU a ponuka jazykov [kód, názov]
            "jazyky_priorita": crate::jazyk::PRIORITA,
            "jazyky_bezne": crate::jazyk::bezne(),
            "formaty": nastavenia::FORMATY.iter().map(|(id, nazov)| json!({"id": id, "nazov": nazov})).collect::<Vec<_>>(),
            "prehliadace": nastavenia::PREHLIADACE,
            "zvuk": nastavenia::ZVUK.iter().map(|(k, t)| (k.to_string(), json!(t))).collect::<Map<String, Value>>(),
            "chyba_ffmpeg": self.v.nastroje.ffmpeg().is_none(),
            "chyba_ytdlp": !ytdlp,
            "jadro": "rust",
            "okno": self.v.okno,
            "funkcie": {
                "jazyky": true,
                "ucty": true,
                "kolekcie": ytdlp,
                "doinstalovat_ytdlp": true,
                "doinstalovat_ffmpeg": nastroje::ffmpeg_doinstalovatelny(),
                "archivy": true,
                "strazca": self.v.prostredie.sleduje_schranku(),
                "kurzy": self.v.prostredie.ma_prehliadac(),
                "ffmpeg_volitelny": true,
                "napalovanie": true,
                "preklad": true,
                "dabing": true,
            },
            // offline preklad titulkov: jazyky a ich modely, počet jadier
            "preklad": preklad::pre_init(),
        })
    }

    fn stav(&self) -> Value {
        let (polozky, baliky_fronty, rychlost, prestavka) = {
            let f = self.v.fronta.lock().unwrap();
            (
                f.polozky.iter().map(polozka_pre_okno).collect::<Vec<_>>(),
                baliky::fronty(&f),
                // celá Kometa (aj Jazykové stopy, yt-dlp cez proxy, pomocníci) – aspoň súčet frontu
                f.rychlost().max(crate::brzda::linka().rychlost() as f64),
                f.setrna_prestavka(),
            )
        };
        let graf = {
            let mut g = self.v.graf.lock().unwrap();
            if g.posledny.elapsed().as_secs_f64() >= 1.0 {
                if g.body.len() >= 90 {
                    g.body.pop_front();
                }
                g.body.push_back(rychlost);
                g.posledny = Instant::now();
            }
            g.body.iter().copied().collect::<Vec<_>>()
        };
        let i = self.v.instalacia.lock().unwrap().clone();
        json!({
            "polozky": polozky,
            "baliky": baliky_fronty,
            "rychlost": rychlost,
            "setrne_prestavka": prestavka,
            "prehliadac_materialy": self.priecinok_z_prehliadaca().to_string_lossy(),
            "konverzia": self.v.konverzia.lock().unwrap().pre_okno(),
            "zvuk": self.v.zvuk.lock().unwrap().pre_okno(),
            "cd": self.v.cd.lock().unwrap().pre_okno(),
            "napalovanie": self.v.napalovanie.lock().unwrap().pre_okno(),
            "graf": graf,
            "linka": linka::pre_okno(&self.v),
            "preklad": preklad::pre_okno(&self.v),
            "preklady": preklady::pre_okno(&self.v),
            "rec": rec_modely::pre_okno(&self.v),
            "dabing": dabing::pre_okno(&self.v),
            "jazyky": self.v.jazyky.stav(),
            "ucty": self.v.ucty.stav(),
            "aktualizacia": *self.v.aktualizacia.lock().unwrap(),
            "nastroje": {
                "ytdlp": self.v.nastroje.ytdlp().is_some(),
                "ytdlp_verzia": self.v.nastroje.verzia("yt-dlp"),
                "deno": self.v.nastroje.deno().is_some(),
                "deno_vlastne": self.v.nastroje.ma_vlastne_deno(),
                "ffmpeg": self.v.nastroje.ffmpeg().is_some(),
                "instaluje": i.bezi,
                "co": i.co,
                "text": i.text,
                "podiel": i.podiel,
            },
            "zaznam": self.v.zaznam.lock().unwrap().iter().rev().take(40).rev().cloned().collect::<Vec<_>>(),
            "zachytene": strazca::stav(&self.v),
            "baliky_schranky": baliky::schranky(&self.v.strazca.lock().unwrap().zoznam),
            "ukaz_stranku": self.v.ukaz_stranku.lock().unwrap().take(),
            "prehliadac": self.v.prostredie.prehliadac_stranka().map(|(adresa, titulok)| json!({"adresa": adresa, "titulok": titulok})),
        })
    }

    fn pridat(&self, text: &str, preset: &str, heslo: &str) -> Vysledok<Value> {
        let urls = zdroje::odkazy(text);
        if urls.is_empty() {
            return Err(chyba(
                "Vlož aspoň jeden odkaz – začína na http:// alebo https://.",
            ));
        }
        let preset = self.preset(preset);
        let mut z = Map::new();
        z.insert("dl_preset".into(), json!(preset));
        self.v.nastavenia.lock().unwrap().zmen(&z);
        let (kolekcie, jednotlive): (Vec<String>, Vec<String>) =
            urls.into_iter().partition(|u| zdroje::je_kolekcia(u));
        let pocet = jednotlive.len();
        let n = self.pridat_odkazy(&jednotlive, &preset, heslo);
        Ok(json!({"pridane": n, "uz_vo_fronte": pocet - n, "kolekcie": kolekcie}))
    }

    /// Heslo vopred pre položky frontu (prázdne = zrušiť). Čakajúce a sťahované ho použijú, keď
    /// príde na rad (úložisko alebo archív); tie, čo už na heslo čakajú, hneď pokračujú – archív
    /// sa rozbalí, súbor z úložiska sa stiahne. Vráti počet položiek.
    fn nastavit_heslo(&self, ids: &[String], heslo: &str) -> usize {
        let v = &self.v;
        let (n, rozbalit) = {
            let mut f = v.fronta.lock().unwrap();
            let mut rozbalit = vec![];
            let mut znova = vec![];
            let mut n = 0;
            for id in ids {
                let Some(p) = f.najdi(id).cloned() else {
                    continue;
                };
                n += 1;
                f.uprav(id, |x| x.heslo = heslo.to_string());
                if heslo.is_empty() {
                    continue;
                }
                match p.stav {
                    Stav::Hotovo if p.rozbalenie.as_ref().is_some_and(|r| r.stav == "heslo") => {
                        rozbalit.push(id.clone())
                    }
                    Stav::Chyba if !p.treba_heslo.is_empty() => znova.push(id.clone()),
                    _ => {}
                }
            }
            if !znova.is_empty() {
                f.spusti(&znova);
            }
            (n, rozbalit)
        };
        for id in &rozbalit {
            stahovanie::skus_rozbalit(v, id, Some(heslo.to_string()), true);
        }
        v.naplanuj();
        n
    }

    /// Pridá jednotlivé odkazy (nie playlisty) do frontu; vráti počet nových položiek.
    pub fn pridat_odkazy(&self, jednotlive: &[String], preset: &str, heslo: &str) -> usize {
        let priecinok = self.v.priecinok_vystupu();
        let preset = preset.to_string();
        let jazyky = (preset == "jazyky").then(|| self.jazyky_z_nastaveni());
        let mut f = self.v.fronta.lock().unwrap();
        let nove = f.pridaj(
            jednotlive
                .iter()
                .cloned()
                .map(|url| Nova {
                    format: format_pre(&url, &preset),
                    jazyky: jazyky
                        .clone()
                        .filter(|_| zdroje::nazov_zdroja(&url) == "YouTube"),
                    nazov: ucty::nazov_z_odkazu_fastshare(&url)
                        .filter(|_| zdroje::nazov_zdroja(&url) == "Fastshare")
                        .unwrap_or_default(),
                    url,
                    priecinok: priecinok.clone(),
                    heslo: heslo.trim().to_string(),
                    ..Default::default()
                })
                .collect(),
        );
        // nová časť balíka dostane heslo, ktoré už majú ostatné jeho časti
        baliky::zdedit_hesla_fronty(&mut f);
        drop(f);
        self.v.naplanuj();
        nove.len()
    }

    /// Id úlohy prekladu: priamo id úlohy, alebo id položky frontu, ktorá na preklad čaká.
    fn id_ulohy_prekladu(&self, id: &str) -> String {
        self.v
            .fronta
            .lock()
            .unwrap()
            .najdi(id)
            .and_then(|p| p.preklad.as_ref())
            .map(|p| p.uloha.clone())
            .filter(|u| !u.is_empty())
            .unwrap_or_else(|| id.to_string())
    }

    /// Jazyky podľa nastavení (karta Jazykové stopy si ich pamätá).
    fn jazyky_z_nastaveni(&self) -> fronta::VolbyJazykov {
        let n = self.v.nastavenia.lock().unwrap();
        fronta::VolbyJazykov {
            poradie: n.jazyky(),
            original: n.ano("include_original", true),
            zvuk: n.text("audio_mode"),
            zvuky: Default::default(),
            kontajner: n.text("kontajner"),
            kvalita: n.text("max_height"),
            rezim: "video".into(),
            bez_jazykov: "povodny".into(),
            titulky: n.text("titulky"),
            titulky_auto: n.ano("titulky_auto", false),
            titulky_jazyky: n.jazyky_titulkov(),
            titulky_original: n.ano("titulky_original", true),
            titulky_srt: n.ano("titulky_srt", false),
            titulky_iris: n.ano("titulky_iris", true),
        }
    }

    fn preset(&self, p: &str) -> String {
        if nastavenia::FORMATY.iter().any(|(k, _)| *k == p) {
            p.to_string()
        } else {
            Some(self.v.nastavenia.lock().unwrap().text("dl_preset"))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "video".into())
        }
    }

    async fn kolekcia(&self, url: &str, karta: &str) -> Vysledok<Value> {
        let url = url.trim();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err(chyba("Zadaj odkaz na playlist alebo kanál."));
        }
        let exe = self.v.nastroje.ytdlp().ok_or_else(|| chyba("Playlisty a kanály načíta pomocník yt-dlp – v Nastaveniach klikni na „Doinštalovať yt-dlp“."))?;
        let karta = if karta.is_empty() { "videos" } else { karta };
        let (spol, jazyky_nazvov) = {
            let n = self.v.nastavenia.lock().unwrap();
            (
                ytdlp::Spolocne {
                    prehliadac: n.text("cookies_browser"),
                    ..Default::default()
                },
                n.jazyky_nazvov(),
            )
        };
        let mut d = ytdlp::zoznam(
            &exe,
            &zdroje::adresa_kolekcie(url, karta),
            &spol,
            &jazyky_nazvov,
        )
        .await?;
        if let Some(e) = d.get_mut("entries").and_then(Value::as_array_mut) {
            for x in e {
                let n = zdroje::nahlad_youtube(x["url"].as_str().unwrap_or(""));
                x["nahlad"] = json!(n);
            }
        }
        d["kanal"] = json!(zdroje::je_kanal(url));
        // názov kanála (priečinok) podľa poradia jazykov názvov: hlavička stránky kanála v jazyku
        if let (Some((adresa, _)), false) = (zdroje::kanal_youtube(url), jazyky_nazvov.is_empty()) {
            let zo_zoznamu: std::collections::BTreeMap<String, String> =
                serde_json::from_value(d["tituly"].clone()).unwrap_or_default();
            let (n, volba) = nazvy_yt::nazov_kanala(&adresa, &jazyky_nazvov, &zo_zoznamu).await;
            if !volba.nazov.is_empty() {
                d["title"] = json!(volba.nazov);
            }
            d["title_jazyk"] = json!(volba.jazyk);
            d["title_povodny"] = json!(n.povodny);
        }
        if let Some(dovod) = d.pointer("/cislovanie/dovod").and_then(Value::as_str) {
            self.v.zapis(format!(
                "{}: číslovanie podľa poradia sa nedá – {dovod}; súbory budú bez čísla",
                d["title"].as_str().unwrap_or("Playlist")
            ));
        }
        Ok(d)
    }

    fn pridat_vybrane(
        &self,
        polozky: &[Value],
        preset: &str,
        priecinok: &str,
        jazyky: Option<fronta::VolbyJazykov>,
    ) -> Vysledok<Value> {
        if let Some(o) = &jazyky {
            if o.poradie.is_empty() && !o.original {
                return Err(chyba("Vyber aspoň jeden jazyk."));
            }
        }
        let preset = if jazyky.is_some() {
            "jazyky".to_string()
        } else {
            self.preset(preset)
        };
        let mut out = PathBuf::from(self.v.priecinok_vystupu());
        if !priecinok.trim().is_empty() {
            out = out.join(zdroje::bezpecny_nazov(priecinok, 100));
        }
        let out = out.to_string_lossy().into_owned();
        let nove: Vec<Nova> = polozky
            .iter()
            .filter_map(|p| {
                let url = p.get("url")?.as_str()?.to_string();
                let youtube = zdroje::nazov_zdroja(&url) == "YouTube";
                Some(Nova {
                    nazov: p
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    nazvy: p
                        .get("nazvy")
                        .filter(|_| youtube)
                        .and_then(|n| serde_json::from_value(n.clone()).ok()),
                    predpona: fronta::cista_predpona(
                        p.get("predpona").and_then(Value::as_str).unwrap_or(""),
                    ),
                    format: format_pre(&url, &preset),
                    jazyky: jazyky.clone().filter(|_| youtube),
                    url,
                    priecinok: out.clone(),
                    ..Default::default()
                })
            })
            .collect();
        let pocet = nove.len();
        let pridane = self.v.fronta.lock().unwrap().pridaj(nove).len();
        self.v.naplanuj();
        Ok(json!({"pridane": pridane, "uz_vo_fronte": pocet - pridane}))
    }

    async fn skenovat(&self, url: &str) -> Vysledok<Value> {
        let url = url.trim();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err(chyba(
                "Zadaj adresu stránky – začína na http:// alebo https://.",
            ));
        }
        let k = crate::klient::klient(&crate::klient::Nastavenia::default())?;
        let h = udalosti::tichy();
        let nalezy = Skener::new(&k, &h).prehladaj(url, None).await?;
        let ytdlp = self.v.nastroje.ytdlp().is_some();
        Ok(Value::Array(
            nalezy
                .iter()
                .map(|n| {
                    let druh = match n.druh {
                        vzory::Druh::Prehravac => "embed",
                        vzory::Druh::Zvuk => "audio",
                        vzory::Druh::Stream => "stream",
                        vzory::Druh::Video => "video",
                        vzory::Druh::Subor => "subor",
                        vzory::Druh::Titulky => "titulky",
                    };
                    let nativny = matches!(n.poskytovatel.as_str(), "Vimeo" | "JW Player" | "Wistia" | "Cloudflare Stream" | "Bunny Stream");
                    let da_sa = n.druh.da_sa_stiahnut() && (n.druh != vzory::Druh::Prehravac || nativny || ytdlp);
                    json!({"url": n.url, "druh": druh, "druh_text": n.druh_text, "poskytovatel": n.poskytovatel,
                           "nazov": n.nazov, "poznamka": n.poznamka, "skore": n.skore, "referer": n.referer,
                           "odporucane": n.odporucane && da_sa, "da_sa": da_sa})
                })
                .collect(),
        ))
    }

    fn pridat_zo_skenu(&self, polozky: &[Value], preset: &str, heslo: &str) -> Value {
        let preset = self.preset(preset);
        let priecinok = self.v.priecinok_vystupu();
        let s = |p: &Value, k: &str| p.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let nove: Vec<Nova> = polozky
            .iter()
            .filter(|p| !s(p, "url").is_empty())
            .map(|p| Nova {
                url: s(p, "url"),
                format: preset.clone(),
                priecinok: priecinok.clone(),
                nazov: s(p, "nazov"),
                zdroj: s(p, "poskytovatel"),
                referer: s(p, "referer"),
                heslo: heslo.to_string(),
                zo_skenu: true,
                jazyky: None,
                prihlasenie: false,
                setrne: false,
                lekcia: String::new(),
                nazvy: None,
                predpona: String::new(),
            })
            .collect();
        let n = self.v.fronta.lock().unwrap().pridaj(nove).len();
        self.v.naplanuj();
        json!({"pridane": n})
    }

    /// Doinštaluje pomocníka („yt-dlp“, „Deno“ alebo „FFmpeg“) na pozadí; naraz beží len jedna.
    fn doinstalovat(&self, co: &'static str) {
        let v = self.v.clone();
        self.v.rt.spawn(async move {
            let _ = pomocnici::instaluj(&v, co).await;
        });
    }
}

/// Súbory na konverziu z okna: `[{cesta, koren}]` (len existujúce súbory).
fn subory_konverzie(a: &[Value]) -> Vec<(PathBuf, PathBuf)> {
    a.iter()
        .filter_map(|x| {
            let c = PathBuf::from(x["cesta"].as_str()?);
            let k = x["koren"]
                .as_str()
                .map(PathBuf::from)
                .or_else(|| c.parent().map(Path::to_path_buf))?;
            c.is_file().then_some((c, k))
        })
        .collect()
}

fn polozka_pre_okno(p: &Polozka) -> Value {
    let zostava = match (p.celkom, p.rychlost) {
        (Some(c), r) if r > 0.0 && c > p.hotovo => Some((c - p.hotovo) as f64 / r),
        _ => None,
    };
    json!({
        "id": p.id, "url": p.url, "zdroj": p.zdroj, "format": p.format, "nazov": p.nazov, "stav": p.stav,
        "hotovo": p.hotovo, "celkom": p.celkom, "rychlost": p.rychlost, "zostava": zostava,
        "subor": Path::new(&p.subor).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        "chyba": p.chyba, "podrobnosti": p.podrobnosti, "nahlad": p.nahlad, "dlzka": p.dlzka,
        "autor": p.autor, "pridane": p.pridane,
        "podiel": p.podiel, "krok": p.krok,
        "jazyky": p.jazyky.as_ref().map(jazyky::popis_volieb),
        "youtube": p.je_youtube(),
        "titulky": p.jazyky.as_ref().is_some_and(|j| matches!(j.titulky.as_str(), "jazyky" | "vybrane")),
        "titulky_chybaju": p.titulky_chybaju,
        "titulky_dovod": p.titulky_dovod,
        "preklad": p.preklad.as_ref().map(|x| json!({
            "stav": x.stav, "uloha": x.uloha, "jazyky": x.jazyky, "dovod": x.dovod,
            "text": x.text, "podiel": x.podiel, "chraneny": x.chraneny(), "vymena": x.vymena,
        })),
        "dabing": p.dabing,
        "davka": p.priecinok,
        "treba_heslo": p.treba_heslo,
        "s_heslom": !p.heslo.is_empty(),
        "setrne": p.setrne,
        "rozbalenie": p.rozbalenie.as_ref().map(|r| json!({
            "stav": r.stav, "text": r.text, "podiel": r.podiel,
            "ciel": Path::new(&r.ciel).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        })),
    })
}
