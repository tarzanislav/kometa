//! Front sťahovania: položky, stavy, uloženie na disk a výber, čo sa má spustiť.
//!
//! Front má súbor `fronta-jadro.json`. Starý `fronta.json` z Kometa pre Python sa pri prvom
//! spustení raz prevezme (pozri `prevezmi_z_pythonu`).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stav {
    Caka,
    Stahuje,
    Pauza,
    Hotovo,
    Chyba,
    Rozbalene,
}

/// Jazykové stopy pre položku frontu (playlist, kanál, alebo video s voľbou „Video s jazykmi“).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct VolbyJazykov {
    /// želané jazyky v poradí (napr. cs, sk, en); video ich má len niektoré
    pub poradie: Vec<String>,
    /// pridať pôvodnú stopu na koniec
    #[serde(default)]
    pub original: bool,
    /// zvuk pre všetky jazyky: "oboje" | "aac" | "opus"
    #[serde(default)]
    pub zvuk: String,
    /// voľba pri jednotlivých jazykoch
    #[serde(default)]
    pub zvuky: HashMap<String, String>,
    /// "mkv" | "mp4"
    #[serde(default)]
    pub kontajner: String,
    /// "Najlepšia", "1080p", …
    #[serde(default)]
    pub kvalita: String,
    /// "video" | "audio"
    #[serde(default)]
    pub rezim: String,
    /// keď video nemá žiadny z jazykov: "povodny" (stiahnuť s pôvodným zvukom) | "preskocit"
    #[serde(default)]
    pub bez_jazykov: String,
    /// titulky: "vypnute" | "jazyky" (ku každému jazyku zvuku titulky v tom istom jazyku)
    #[serde(default)]
    pub titulky: String,
    /// keď video nemá titulky od autora, použiť automatické (strojové) titulky YouTube
    #[serde(default)]
    pub titulky_auto: bool,
    /// režim „vybrane“: jazyky titulkov (len cs, sk, en v tomto poradí)
    #[serde(default = "titulky_predvolene")]
    pub titulky_jazyky: Vec<String>,
    /// režim „vybrane“: aj titulky v pôvodnom jazyku videa
    #[serde(default = "ano")]
    pub titulky_original: bool,
    /// titulky aj ako .srt vedľa videa
    #[serde(default)]
    pub titulky_srt: bool,
    /// zdroj titulkov: strojový preklad IRIS (offline) – keď autor ani rozpoznaná reč titulky
    /// v jazyku nedali, pred prekladom YouTube
    #[serde(default = "ano")]
    pub titulky_iris: bool,
}

/// Preklad titulkov IRIS pri položke frontu (video čaká v „2 Prekladá sa“).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct PrekladPolozky {
    /// caka | bezi | hotovo | chyba | zastavene | zrusene
    pub stav: String,
    /// id úlohy (lístka) v rade prekladov
    #[serde(default)]
    pub uloha: String,
    /// cieľové jazyky
    #[serde(default)]
    pub jazyky: Vec<String>,
    /// výmena staršieho prekladu na mieste (video sa nikam nepresúva)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub vymena: bool,
    /// dôvod chyby alebo zastavenia
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub dovod: String,
    /// priebeh, napr. „Prekladám titulky IRIS: CS 132/310“
    #[serde(skip)]
    pub text: String,
    #[serde(skip)]
    pub podiel: Option<f64>,
}

impl PrekladPolozky {
    /// Položka čaká na preklad (alebo sa prekladá, alebo preklad zlyhal a dá sa skúsiť znova) –
    /// hromadné mazanie a čistenie frontu ju nezoberie, len „Zrušiť preklad“.
    pub fn chraneny(&self) -> bool {
        matches!(self.stav.as_str(), "caka" | "bezi" | "chyba")
    }
}

fn titulky_predvolene() -> Vec<String> {
    super::titulky::JAZYKY
        .iter()
        .map(|s| s.to_string())
        .collect()
}

fn ano() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Polozka {
    pub id: String,
    pub url: String,
    pub zdroj: String,
    pub format: String,
    pub priecinok: String,
    #[serde(default)]
    pub nazov: String,
    pub stav: Stav,
    #[serde(default)]
    pub hotovo: u64,
    #[serde(default)]
    pub celkom: Option<u64>,
    #[serde(skip)]
    pub rychlost: f64,
    /// výsledný súbor
    #[serde(default)]
    pub subor: String,
    /// cieľ – pri pokračovaní ten istý (kvôli rozpracovaným častiam)
    #[serde(default)]
    pub ciel: String,
    #[serde(default)]
    pub chyba: String,
    #[serde(default)]
    pub podrobnosti: String,
    #[serde(default)]
    pub pridane: f64,
    #[serde(default)]
    pub referer: String,
    #[serde(default)]
    pub heslo: String,
    #[serde(default)]
    pub zo_skenu: bool,
    #[serde(default)]
    pub nahlad: String,
    #[serde(default)]
    pub dlzka: Option<f64>,
    #[serde(default)]
    pub autor: String,
    /// rozpracované súbory yt-dlp (na zmazanie pri odstránení)
    #[serde(default)]
    pub docasne: Vec<String>,
    /// jazykové stopy (YouTube) – inak bežné sťahovanie
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jazyky: Option<VolbyJazykov>,
    /// podiel hotovej práce, keď sa nedá rátať v bajtoch (jazyky: viac súborov za sebou)
    #[serde(skip)]
    pub podiel: Option<f64>,
    /// čo sa práve robí (napr. „Sťahujem: Čeština (2/3)“)
    #[serde(skip)]
    pub krok: String,
    /// „subor“ = úložisko chce heslo k súboru (zadá sa pri položke)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub treba_heslo: String,
    /// rozbaľovanie archívu po stiahnutí
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rozbalenie: Option<Rozbalenie>,
    /// stránka po prihlásení (kurz) – pošlú sa cookies z prehliadača kurzov
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub prihlasenie: bool,
    /// šetrné sťahovanie (kurzy): jedno naraz, obmedzená rýchlosť, jedno spojenie, prestávky
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub setrne: bool,
    /// lekcia kurzu (kľúč v `kometa-kurz.json`) – po stiahnutí sa doplní prehľad kurzu
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lekcia: String,
    /// názvy videa z YouTube v jazykoch (z výberu kanála alebo zoznamu) – pozri `nazvy_yt`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nazvy: Option<super::nazvy_yt::NazvyVidea>,
    /// číslo pred menom súboru podľa poradia zverejnenia v kanáli (napr. „01_“)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub predpona: String,
    /// jazykové stopy: titulky, ktoré sa nepodarilo vložiť (napr. „CS, SK“)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub titulky_chybaju: String,
    /// prečo titulky chýbajú (napr. „CS, SK – YouTube odmietol preklad (HTTP 429)…“)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub titulky_dovod: String,
    /// preklad titulkov IRIS (video v priečinku prekladov)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preklad: Option<PrekladPolozky>,
    /// súbor položky čaká v rade titulkov z dabingu ([`super::dabing`]) – nastaví sa pri štarte
    /// z lístkov radu, neukladá sa
    #[serde(skip)]
    pub dabing: bool,
}

impl Polozka {
    /// Položka patrí do fronty YouTube (vlastné sloty súbežnosti).
    pub fn je_youtube(&self) -> bool {
        self.zdroj == "YouTube"
    }

    /// Čaká na preklad titulkov – chránená pred hromadným mazaním (pozri [`PrekladPolozky::chraneny`]).
    pub fn chranena(&self) -> bool {
        self.dabing || self.preklad.as_ref().is_some_and(PrekladPolozky::chraneny)
    }
}

/// Stav rozbaľovania: „caka“ (na ďalšie časti), „bezi“, „hotovo“, „heslo“, „chyba“, „cast“
/// (časť rozdeleného archívu – rozbaľuje sa pri prvej časti), „vypnute“ (dá sa spustiť ručne),
/// „prerusene“ (Kometa sa zavrela počas rozbaľovania – po štarte sa rozbalí znova).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Rozbalenie {
    pub stav: String,
    #[serde(default)]
    pub text: String,
    /// výsledný súbor alebo priečinok
    #[serde(default)]
    pub ciel: String,
    #[serde(skip)]
    pub podiel: Option<f64>,
    /// dočasný priečinok, do ktorého sa práve rozbaľuje (po prerušení sa zmaže)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub docasny: String,
}

/// Text, ktorý pri prerušenom rozbaľovaní nechávala Kometa 2.2.0 a staršia.
const PRERUSENE_STARE: &str = "Rozbaľovanie sa prerušilo – klikni na Rozbaliť.";

/// Čo pridať do frontu.
#[derive(Default, Clone)]
pub struct Nova {
    pub url: String,
    pub format: String,
    pub priecinok: String,
    pub nazov: String,
    pub zdroj: String,
    pub referer: String,
    pub heslo: String,
    pub zo_skenu: bool,
    pub jazyky: Option<VolbyJazykov>,
    pub prihlasenie: bool,
    pub setrne: bool,
    pub lekcia: String,
    pub nazvy: Option<super::nazvy_yt::NazvyVidea>,
    pub predpona: String,
}

/// Predpona mena súboru z okna: len číslice a „_“ na konci (napr. „007_“), inak nič.
pub fn cista_predpona(p: &str) -> String {
    let c = p.strip_suffix('_').unwrap_or("");
    if (1..=6).contains(&c.len()) && c.bytes().all(|b| b.is_ascii_digit()) {
        format!("{c}_")
    } else {
        String::new()
    }
}

pub struct Beh {
    pub zrusenie: CancellationToken,
    pub uloha: Option<JoinHandle<()>>,
}

pub struct Fronta {
    pub polozky: Vec<Polozka>,
    pub behy: HashMap<String, Beh>,
    subor: PathBuf,
    posledne_ulozenie: Instant,
    pub zatvara: bool,
    /// šetrné sťahovanie: ďalšia šetrná položka sa spustí až po tejto chvíli (prestávka)
    pub setrne_od: Option<Instant>,
}

pub fn teraz() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

pub fn nove_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static POCITADLO: AtomicU64 = AtomicU64::new(0);
    let n = POCITADLO.fetch_add(1, Ordering::Relaxed);
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0) as u64;
    // krátke, jedinečné v rámci frontu: čas + počítadlo + číslo procesu, premiešané
    let mut x = t ^ (n.wrapping_mul(0x9E37_79B9_7F4A_7C15)) ^ ((std::process::id() as u64) << 32);
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    format!("{:010x}", x & 0xff_ffff_ffff)
}

impl Fronta {
    pub fn nacitaj(priecinok: &Path, pokracovat: bool) -> Self {
        let subor = priecinok.join("fronta-jadro.json");
        let mut polozky: Vec<Polozka> = std::fs::read_to_string(&subor)
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .and_then(|v| serde_json::from_value(v.get("polozky")?.clone()).ok())
            .unwrap_or_default();
        for p in &mut polozky {
            if p.stav == Stav::Stahuje {
                p.stav = if pokracovat { Stav::Caka } else { Stav::Pauza };
            }
            // rozbaľovanie prerušené zatvorením Komety: po štarte sa spustí znova
            if let Some(r) = p
                .rozbalenie
                .as_mut()
                .filter(|r| r.stav == "bezi" || (r.stav == "chyba" && r.text == PRERUSENE_STARE))
            {
                r.stav = "prerusene".into();
                r.text = "Rozbaľovanie sa prerušilo – rozbaľujem znova…".into();
            }
        }
        let mut f = Fronta {
            polozky,
            behy: HashMap::new(),
            subor,
            posledne_ulozenie: Instant::now(),
            zatvara: false,
            setrne_od: None,
        };
        if f.prevezmi_z_pythonu(priecinok) > 0 {
            f.uloz(true);
        }
        f
    }

    /// Prechod z Kometa pre Python: jej nedokončené sťahovania (`fronta.json`) sa raz prevezmú
    /// do frontu aplikácie a súbor sa premenuje na `fronta.json.prevzate`. Vráti počet položiek.
    pub fn prevezmi_z_pythonu(&mut self, priecinok: &Path) -> usize {
        let stary = priecinok.join("fronta.json");
        let Some(data) = std::fs::read_to_string(&stary)
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        else {
            return 0;
        };
        let text = |it: &serde_json::Value, k: &str| {
            it.get(k)
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let nove: Vec<Nova> = data
            .get("items")
            .and_then(serde_json::Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .filter(|it| {
                matches!(
                    text(it, "status").as_str(),
                    "caka" | "stahuje" | "pauza" | "chyba"
                )
            })
            .map(|it| Nova {
                url: text(it, "url"),
                format: Some(text(it, "preset"))
                    .filter(|f| !f.is_empty())
                    .unwrap_or_else(|| "video".into()),
                priecinok: text(it, "outdir"),
                nazov: text(it, "title"),
                zdroj: text(it, "source"),
                referer: text(it, "referer"),
                heslo: text(it, "password"),
                zo_skenu: it
                    .get("from_scan")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false),
                jazyky: None,
                prihlasenie: false,
                setrne: false,
                lekcia: String::new(),
                nazvy: None,
                predpona: String::new(),
            })
            .collect();
        let pridane = self.pridaj(nove).len();
        let _ = std::fs::rename(&stary, priecinok.join("fronta.json.prevzate"));
        pridane
    }

    /// Uloží front; `vzdy = false` najviac raz za 3 s (počas sťahovania).
    pub fn uloz(&mut self, vzdy: bool) {
        if !vzdy && self.posledne_ulozenie.elapsed().as_secs_f64() < 3.0 {
            return;
        }
        self.posledne_ulozenie = Instant::now();
        if let Some(p) = self.subor.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let tmp = self.subor.with_extension("tmp");
        let data = serde_json::json!({ "polozky": self.polozky });
        if let Ok(t) = serde_json::to_string_pretty(&data) {
            if std::fs::write(&tmp, t).is_ok() {
                let _ = std::fs::rename(&tmp, &self.subor);
            }
        }
    }

    /// Položky, ktorých rozbaľovanie prerušilo zatvorenie Komety.
    pub fn prerusene_rozbalenia(&self) -> Vec<String> {
        self.polozky
            .iter()
            .filter(|p| p.rozbalenie.as_ref().is_some_and(|r| r.stav == "prerusene"))
            .map(|p| p.id.clone())
            .collect()
    }

    pub fn najdi(&self, id: &str) -> Option<&Polozka> {
        self.polozky.iter().find(|p| p.id == id)
    }

    pub fn uprav(&mut self, id: &str, f: impl FnOnce(&mut Polozka)) {
        if let Some(p) = self.polozky.iter_mut().find(|p| p.id == id) {
            f(p);
        }
    }

    /// Pridá nové položky; odkaz, ktorý už je vo fronte (a nie je hotový), sa vynechá.
    pub fn pridaj(&mut self, nove: Vec<Nova>) -> Vec<String> {
        let mut pridane = vec![];
        for n in nove {
            let url = n.url.trim().to_string();
            if url.is_empty()
                || self
                    .polozky
                    .iter()
                    .any(|p| p.url == url && p.stav != Stav::Hotovo)
            {
                continue;
            }
            let id = nove_id();
            let mut zdroj = super::zdroje::nazov_zdroja(&url).to_string();
            if zdroj == "Web" && !n.zdroj.is_empty() {
                zdroj = n.zdroj.clone();
            }
            self.polozky.push(Polozka {
                id: id.clone(),
                nahlad: super::zdroje::nahlad_youtube(&url),
                url,
                zdroj,
                format: n.format,
                priecinok: n.priecinok,
                nazov: n.nazov,
                stav: Stav::Caka,
                hotovo: 0,
                celkom: None,
                rychlost: 0.0,
                subor: String::new(),
                ciel: String::new(),
                chyba: String::new(),
                podrobnosti: String::new(),
                pridane: teraz(),
                referer: n.referer,
                heslo: n.heslo,
                zo_skenu: n.zo_skenu,
                dlzka: None,
                autor: String::new(),
                docasne: vec![],
                jazyky: n.jazyky,
                podiel: None,
                krok: String::new(),
                treba_heslo: String::new(),
                rozbalenie: None,
                prihlasenie: n.prihlasenie,
                setrne: n.setrne,
                lekcia: n.lekcia,
                nazvy: n.nazvy,
                predpona: n.predpona,
                titulky_chybaju: String::new(),
                titulky_dovod: String::new(),
                preklad: None,
                dabing: false,
            });
            pridane.push(id);
        }
        self.uloz(true);
        pridane
    }

    /// Presunie označené položky v rámci ich časti zoznamu (Sťahuje sa, V poradí, Nepodarilo sa,
    /// Hotové): „hore“ (úplne hore), „vyssie“ (o jedno), „nizsie“, „dole“. Poradie „V poradí“ je
    /// aj poradie sťahovania. Hotové okno ukazuje od najnovších, preto sa tam smer otočí.
    pub fn presun(&mut self, ids: &[String], kam: &str) -> bool {
        let cast = |p: &Polozka| match p.stav {
            Stav::Stahuje => 0,
            Stav::Caka | Stav::Pauza => 1,
            Stav::Chyba => 2,
            _ => 3,
        };
        let mut zmena = false;
        for c in 0..4 {
            let miesta: Vec<usize> = (0..self.polozky.len())
                .filter(|&i| cast(&self.polozky[i]) == c)
                .collect();
            let mut rad: Vec<Polozka> = miesta.iter().map(|&i| self.polozky[i].clone()).collect();
            if !rad.iter().any(|p| ids.contains(&p.id)) {
                continue;
            }
            let kam = match (c, kam) {
                (3, "hore") => "dole",
                (3, "dole") => "hore",
                (3, "vyssie") => "nizsie",
                (3, "nizsie") => "vyssie",
                (_, k) => k,
            };
            let pred: Vec<String> = rad.iter().map(|p| p.id.clone()).collect();
            presun_v_rade(&mut rad, |p| ids.contains(&p.id), kam);
            if rad.iter().map(|p| &p.id).ne(pred.iter()) {
                zmena = true;
                for (&i, p) in miesta.iter().zip(rad) {
                    self.polozky[i] = p;
                }
            }
        }
        if zmena {
            self.uloz(true);
        }
        zmena
    }

    /// Koľko sekúnd ešte trvá prestávka šetrného sťahovania (len keď nejaká šetrná položka čaká).
    pub fn setrna_prestavka(&self) -> Option<f64> {
        let t = self.setrne_od?;
        let zostava = t.saturating_duration_since(Instant::now()).as_secs_f64();
        (zostava > 0.0
            && self
                .polozky
                .iter()
                .any(|p| p.setrne && p.stav == Stav::Caka))
        .then_some(zostava)
    }

    /// Hotový súbor, ktorý sa stiahol mimo frontu (v prehliadači kurzov) – aby bol v zozname.
    pub fn pridaj_hotovy(&mut self, url: &str, nazov: &str, subor: &Path, velkost: u64) {
        let priecinok = subor
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Some(id) = self
            .pridaj(vec![Nova {
                url: url.to_string(),
                format: "subor".into(),
                priecinok,
                nazov: nazov.to_string(),
                zdroj: "Kurz".into(),
                ..Default::default()
            }])
            .pop()
        else {
            return;
        };
        let cesta = subor.to_string_lossy().into_owned();
        self.uprav(&id, |x| {
            x.stav = Stav::Hotovo;
            x.subor = cesta.clone();
            x.ciel = cesta;
            x.hotovo = velkost;
            x.celkom = Some(velkost);
        });
        self.uloz(true);
    }

    pub fn spusti(&mut self, ids: &[String]) {
        for p in self.polozky.iter_mut().filter(|p| ids.contains(&p.id)) {
            if matches!(p.stav, Stav::Pauza | Stav::Chyba) {
                p.stav = Stav::Caka;
                p.chyba.clear();
                p.podrobnosti.clear();
                p.treba_heslo.clear();
            }
        }
        self.uloz(true);
    }

    /// Bežiace sa zastavia (stav „pauza“ nastaví ich úloha), čakajúce sa hneď pozastavia.
    pub fn pozastav(&mut self, ids: &[String]) {
        for p in self.polozky.iter_mut().filter(|p| ids.contains(&p.id)) {
            match p.stav {
                Stav::Stahuje => {
                    if let Some(b) = self.behy.get(&p.id) {
                        b.zrusenie.cancel();
                    }
                }
                Stav::Caka => p.stav = Stav::Pauza,
                _ => {}
            }
        }
        self.uloz(true);
    }

    /// Odstráni položky z frontu; vráti ich spolu s úlohami, ktoré ešte bežia (na dobehnutie).
    /// Položky, ktoré čakajú na preklad ([`Polozka::chranena`]), ostanú – tie odstráni len
    /// „Zrušiť preklad“.
    pub fn odstran(&mut self, ids: &[String]) -> Vec<(Polozka, Option<JoinHandle<()>>)> {
        let mut out = vec![];
        for id in ids {
            let Some(i) = self
                .polozky
                .iter()
                .position(|p| &p.id == id && !p.chranena())
            else {
                continue;
            };
            let p = self.polozky.remove(i);
            let uloha = self.behy.remove(id).and_then(|b| {
                b.zrusenie.cancel();
                b.uloha
            });
            out.push((p, uloha));
        }
        self.uloz(true);
        out
    }

    /// Hotové preč; tie, čo čakajú na preklad, ostanú.
    pub fn vycisti_hotove(&mut self) {
        self.polozky
            .retain(|p| p.stav != Stav::Hotovo || p.chranena());
        self.uloz(true);
    }

    /// Koľko z položiek `ids` (všetkých pri None) čaká na preklad (hromadné mazanie ich nezoberie).
    pub fn chranene(&self, ids: Option<&[String]>) -> usize {
        self.polozky
            .iter()
            .filter(|p| ids.is_none_or(|i| i.contains(&p.id)) && p.chranena())
            .count()
    }

    pub fn ids(&self) -> Vec<String> {
        self.polozky.iter().map(|p| p.id.clone()).collect()
    }

    pub fn rychlost(&self) -> f64 {
        self.polozky
            .iter()
            .filter(|p| p.stav == Stav::Stahuje)
            .map(|p| p.rychlost)
            .sum()
    }

    /// Čakajúce položky, ktoré sa zmestia do limitu súbežných sťahovaní – označí ich „stahuje“.
    /// YouTube má vlastnú frontu (`limit_yt`), aby veľký kanál neblokoval ostatné sťahovania
    /// (Webshare, Fastshare, súbory, kurzy) a ostatné neblokovali YouTube.
    pub fn na_spustenie(
        &mut self,
        limit: usize,
        limit_yt: usize,
    ) -> Vec<(String, CancellationToken)> {
        if self.zatvara {
            return vec![];
        }
        let bezi_v = |yt: bool| {
            self.polozky
                .iter()
                .filter(|p| p.stav == Stav::Stahuje && p.je_youtube() == yt)
                .count()
        };
        let (mut bezi, mut bezi_yt) = (bezi_v(false), bezi_v(true));
        // šetrné položky (kurzy) idú po jednej a medzi nimi je prestávka; ostatné sa nezdržia
        let mut setrna_bezi = self
            .polozky
            .iter()
            .any(|p| p.stav == Stav::Stahuje && p.setrne);
        let prestavka = self.setrne_od.is_some_and(|t| Instant::now() < t);
        let mut out = vec![];
        for p in self.polozky.iter_mut() {
            if bezi >= limit && bezi_yt >= limit_yt {
                break;
            }
            let yt = p.je_youtube();
            if (yt && bezi_yt >= limit_yt) || (!yt && bezi >= limit) {
                continue;
            }
            if p.stav != Stav::Caka || (p.setrne && (setrna_bezi || prestavka)) {
                continue;
            }
            setrna_bezi |= p.setrne;
            p.stav = Stav::Stahuje;
            p.chyba.clear();
            p.podrobnosti.clear();
            let z = CancellationToken::new();
            self.behy.insert(
                p.id.clone(),
                Beh {
                    zrusenie: z.clone(),
                    uloha: None,
                },
            );
            out.push((p.id.clone(), z));
            if yt {
                bezi_yt += 1;
            } else {
                bezi += 1;
            }
        }
        out
    }
}

/// Presun označených prvkov radu; súvislý blok označených sa pri „o jedno“ posúva celý.
fn presun_v_rade<T>(rad: &mut Vec<T>, oznaceny: impl Fn(&T) -> bool, kam: &str) {
    match kam {
        "hore" | "dole" => {
            let (mut ozn, mut ine): (Vec<T>, Vec<T>) = rad.drain(..).partition(|x| oznaceny(x));
            if kam == "hore" {
                ozn.append(&mut ine);
                *rad = ozn;
            } else {
                ine.append(&mut ozn);
                *rad = ine;
            }
        }
        "vyssie" => {
            for i in 1..rad.len() {
                if oznaceny(&rad[i]) && !oznaceny(&rad[i - 1]) {
                    rad.swap(i - 1, i);
                }
            }
        }
        "nizsie" => {
            for i in (0..rad.len().saturating_sub(1)).rev() {
                if oznaceny(&rad[i]) && !oznaceny(&rad[i + 1]) {
                    rad.swap(i, i + 1);
                }
            }
        }
        _ => {}
    }
}

/// Zmaže rozpracované súbory položky (časti `.part`, stav úsekov, stopy streamov, kúsky, súbory yt-dlp).
pub fn zmaz_rozpracovane(p: &Polozka) {
    let mut kandidati: Vec<PathBuf> = p.docasne.iter().map(PathBuf::from).collect();
    if !p.ciel.is_empty() {
        let ciel = PathBuf::from(&p.ciel);
        if let (Some(dir), Some(meno)) = (ciel.parent(), ciel.file_name().and_then(|m| m.to_str()))
        {
            if let Ok(rd) = std::fs::read_dir(dir) {
                for e in rd.flatten() {
                    let n = e.file_name().to_string_lossy().into_owned();
                    if n.len() > meno.len() && n.starts_with(meno) {
                        let zvysok = &n[meno.len()..];
                        if [".part", ".kometa", ".tmp"].contains(&zvysok)
                            || zvysok.starts_with(".stopa")
                        {
                            kandidati.push(e.path());
                        }
                    }
                }
            }
        }
    }
    for k in kandidati {
        for c in [
            k.clone(),
            PathBuf::from(format!("{}.part", k.display())),
            PathBuf::from(format!("{}.ytdl", k.display())),
        ] {
            if c.is_dir() {
                let _ = std::fs::remove_dir_all(&c);
            } else if c.is_file() {
                let _ = std::fs::remove_file(&c);
            }
        }
    }
}

#[cfg(test)]
mod testy {

    #[test]
    fn presun_poradia() {
        let ozn = |x: &u8| matches!(x, 3 | 4 | 6);
        let r = |kam: &str| {
            let mut v: Vec<u8> = (1..=7).collect();
            super::presun_v_rade(&mut v, ozn, kam);
            v
        };
        assert_eq!(r("hore"), [3, 4, 6, 1, 2, 5, 7]);
        assert_eq!(r("dole"), [1, 2, 5, 7, 3, 4, 6]);
        assert_eq!(r("vyssie"), [1, 3, 4, 2, 6, 5, 7]);
        assert_eq!(r("nizsie"), [1, 2, 5, 3, 4, 7, 6]);
        // na okraji ostane, kde je
        let mut v = vec![1u8, 2, 3];
        super::presun_v_rade(&mut v, |x| *x == 1, "vyssie");
        assert_eq!(v, [1, 2, 3]);
        super::presun_v_rade(&mut v, |x| *x == 3, "nizsie");
        assert_eq!(v, [1, 2, 3]);
    }

    use super::*;

    fn nova(url: &str) -> Nova {
        Nova {
            url: url.into(),
            format: "video".into(),
            priecinok: "/tmp".into(),
            ..Default::default()
        }
    }

    #[test]
    fn youtube_ma_vlastnu_frontu() {
        let d = std::env::temp_dir().join(format!("kometa_fronta_yt_{}", std::process::id()));
        let mut f = Fronta::nacitaj(&d, true);
        let yt = f.pridaj(
            (1..=4)
                .map(|i| nova(&format!("https://www.youtube.com/watch?v=video{i:06}")))
                .collect(),
        );
        let ine = f.pridaj(vec![nova("https://a.sk/1.mp4"), nova("https://a.sk/2.mp4")]);
        assert!(f.najdi(&yt[0]).unwrap().je_youtube() && !f.najdi(&ine[0]).unwrap().je_youtube());
        // YouTube je vo fronte prvý, ale bežné sťahovanie nečaká, kým sa celý kanál stiahne
        let s: Vec<String> = f.na_spustenie(1, 2).into_iter().map(|x| x.0).collect();
        assert_eq!(s, vec![yt[0].clone(), yt[1].clone(), ine[0].clone()]);
        assert!(f.na_spustenie(1, 2).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn polozky_cakajuce_na_preklad_su_chranene() {
        let d = std::env::temp_dir().join(format!("kometa_fronta_ochrana_{}", std::process::id()));
        let mut f = Fronta::nacitaj(&d, true);
        let ids = f.pridaj(
            (1..=4)
                .map(|i| nova(&format!("https://a.sk/{i}.mp4")))
                .collect(),
        );
        for (id, stav) in ids.iter().zip(["caka", "chyba", "hotovo", "bezi"]) {
            f.uprav(id, |x| {
                x.stav = Stav::Hotovo;
                x.preklad = Some(PrekladPolozky {
                    stav: stav.into(),
                    uloha: "u1".into(),
                    ..Default::default()
                });
            });
        }
        assert_eq!(f.chranene(None), 3);
        f.vycisti_hotove();
        let zostali: Vec<String> = f.polozky.iter().map(|p| p.id.clone()).collect();
        assert_eq!(
            zostali,
            vec![ids[0].clone(), ids[1].clone(), ids[3].clone()]
        );
        let vsetky = f.ids();
        assert!(
            f.odstran(&vsetky).is_empty(),
            "vyčistiť front ich nezoberie"
        );
        assert_eq!(f.polozky.len(), 3);
        // po „Zrušiť preklad“ sa dá položka odstrániť
        f.uprav(&ids[0], |x| {
            x.preklad.as_mut().unwrap().stav = "zrusene".into()
        });
        assert_eq!(f.odstran(&vsetky).len(), 1);
        // uložené a znova načítané: ochrana trvá (aj starý front bez poľa sa načíta)
        f.uloz(true);
        let f2 = Fronta::nacitaj(&d, true);
        assert_eq!(f2.chranene(None), 2);
        std::fs::write(
            d.join("fronta-jadro.json"),
            r#"{"polozky":[{"id":"a","url":"https://a.sk/x","zdroj":"Web","format":"video","priecinok":"/tmp","stav":"hotovo"}]}"#,
        )
        .unwrap();
        let f3 = Fronta::nacitaj(&d, true);
        assert!(f3.polozky.len() == 1 && f3.polozky[0].preklad.is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn pridanie_planovanie_pauza() {
        let d = std::env::temp_dir().join(format!("kometa_fronta_{}", std::process::id()));
        let mut f = Fronta::nacitaj(&d, true);
        let ids = f.pridaj(vec![
            nova("https://a.sk/1.mp4"),
            nova("https://a.sk/2.mp4"),
            nova("https://a.sk/1.mp4"),
        ]);
        assert_eq!(ids.len(), 2);
        assert_eq!(f.pridaj(vec![nova("https://a.sk/2.mp4")]).len(), 0);
        let s = f.na_spustenie(1, 1);
        assert_eq!(s.len(), 1);
        assert_eq!(f.najdi(&ids[0]).unwrap().stav, Stav::Stahuje);
        f.pozastav(&ids);
        assert!(s[0].1.is_cancelled());
        assert_eq!(f.najdi(&ids[1]).unwrap().stav, Stav::Pauza);
        // po reštarte: rozbehnuté pokračuje, ak je zapnuté automatické pokračovanie
        let f2 = Fronta::nacitaj(&d, true);
        // prechod z Kometa pre Python: nedokončené položky sa prevezmú raz
        let py = d.join("py");
        std::fs::create_dir_all(&py).unwrap();
        std::fs::write(
            py.join("fronta.json"),
            r#"{"items": [
                {"id": "a", "url": "https://example.org/a.mp4", "preset": "mp4", "outdir": "/tmp/x",
                 "title": "A", "status": "pauza", "source": "Web", "password": "", "referer": ""},
                {"id": "b", "url": "https://example.org/b.mp4", "preset": "video", "status": "hotovo"},
                {"id": "c", "url": "https://webshare.cz/#/file/x", "preset": "subor", "status": "chyba",
                 "password": "tajne"}
            ]}"#,
        )
        .unwrap();
        let p = Fronta::nacitaj(&py, true);
        assert_eq!(
            p.polozky
                .iter()
                .map(|x| (x.url.as_str(), x.format.as_str(), x.heslo.as_str()))
                .collect::<Vec<_>>(),
            [
                ("https://example.org/a.mp4", "mp4", ""),
                ("https://webshare.cz/#/file/x", "subor", "tajne")
            ]
        );
        assert!(py.join("fronta.json.prevzate").exists() && py.join("fronta-jadro.json").exists());
        assert_eq!(Fronta::nacitaj(&py, true).polozky.len(), 2);
        assert_eq!(f2.najdi(&ids[0]).unwrap().stav, Stav::Caka);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn prerusene_rozbalenie_po_starte() {
        let d = std::env::temp_dir().join(format!("kometa_prerus_{}", std::process::id()));
        let mut f = Fronta::nacitaj(&d, true);
        let ids = f.pridaj(vec![
            nova("https://a.sk/a.part1.rar"),
            nova("https://a.sk/b.rar"),
            nova("https://a.sk/c.rar"),
            nova("https://a.sk/d.rar"),
        ]);
        let rozb = |stav: &str, text: &str| {
            Some(Rozbalenie {
                stav: stav.into(),
                text: text.into(),
                docasny: "/x/a.rozbaluje".into(),
                ..Default::default()
            })
        };
        f.uprav(&ids[0], |x| x.rozbalenie = rozb("bezi", "Rozbaľujem…"));
        // stav, ktorý po prerušení nechala Kometa 2.2.0
        f.uprav(&ids[1], |x| x.rozbalenie = rozb("chyba", PRERUSENE_STARE));
        f.uprav(&ids[2], |x| x.rozbalenie = rozb("chyba", "Heslo nesedí."));
        f.uprav(&ids[3], |x| {
            x.rozbalenie = rozb("hotovo", "Rozbalené: 1 súbor")
        });
        f.uloz(true);
        let f2 = Fronta::nacitaj(&d, true);
        assert_eq!(f2.prerusene_rozbalenia(), ids[..2].to_vec());
        let r = f2.najdi(&ids[0]).unwrap().rozbalenie.clone().unwrap();
        assert_eq!(
            (r.stav.as_str(), r.docasny.as_str()),
            ("prerusene", "/x/a.rozbaluje")
        );
        assert_eq!(
            f2.najdi(&ids[2]).unwrap().rozbalenie.as_ref().unwrap().stav,
            "chyba"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn zmazanie_rozpracovanych() {
        let d = std::env::temp_dir().join(format!("kometa_rozpr_{}", std::process::id()));
        std::fs::create_dir_all(d.join("film.mkv.stopa0.ts.kusky")).unwrap();
        for n in [
            "film.mkv.part",
            "film.mkv.kometa",
            "film.mkv.stopa0.ts",
            "film.mkv.stopa1.mp4",
            "film.mkv2",
            "iny.mkv.part",
        ] {
            std::fs::write(d.join(n), b"x").unwrap();
        }
        let mut p = Fronta::nacitaj(&d, true);
        let id = p.pridaj(vec![nova("https://a.sk/f")])[0].clone();
        p.uprav(&id, |x| {
            x.ciel = d.join("film.mkv").to_string_lossy().into_owned()
        });
        zmaz_rozpracovane(p.najdi(&id).unwrap());
        let mut ostalo: Vec<String> = std::fs::read_dir(&d)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        ostalo.sort();
        assert_eq!(
            ostalo,
            vec!["film.mkv2", "fronta-jadro.json", "iny.mkv.part"]
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}
