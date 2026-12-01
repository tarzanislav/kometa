//! MusicBrainz: Disc ID hudobného CD, vyhľadanie albumu, názvov skladieb a obalu
//! (Cover Art Archive).
//!
//! - **Disc ID** sa počíta z obsahu disku (TOC) presne podľa
//!   <https://musicbrainz.org/doc/Disc_ID_Calculation> – SHA-1 a upravené base64, bez knižnice.
//! - Dopyt ide na `musicbrainz.org/ws/2/discid` (JSON) s TOC, takže keď disk v MusicBrainz ešte
//!   nemá svoje Disc ID, nájde sa aspoň podobný disk podľa dĺžok skladieb.
//! - MusicBrainz chce najviac jeden dopyt za sekundu a zrozumiteľného klienta (User-Agent).
//! - Posiela sa len obsah disku (počet skladieb a ich začiatky) – nič o používateľovi.

use super::znacky::{Obal, Znacky};
use serde::Serialize;
use serde_json::Value;
use sha1::{Digest, Sha1};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Obsah disku tak, ako ho chce MusicBrainz: len zvukové skladby, posuny vrátane 150 sektorov
/// úvodu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocDisku {
    pub prva: u8,
    pub posledna: u8,
    /// koniec poslednej zvukovej skladby (lead-out; pri CD-Extra bez medzery pred dátami)
    pub koniec: u32,
    /// začiatky skladieb `prva..=posledna`
    pub zaciatky: Vec<u32>,
}

impl TocDisku {
    /// Disc ID: SHA-1 z hexadecimálneho zápisu prvej a poslednej skladby, lead-outu a 99 posunov,
    /// v base64 s `.`, `_` a `-` namiesto `+`, `/` a `=`.
    pub fn disc_id(&self) -> String {
        let mut h = Sha1::new();
        h.update(format!("{:02X}", self.prva));
        h.update(format!("{:02X}", self.posledna));
        h.update(format!("{:08X}", self.koniec));
        for i in 0..99 {
            h.update(format!(
                "{:08X}",
                self.zaciatky.get(i).copied().unwrap_or(0)
            ));
        }
        super::zvuk::base64(&h.finalize())
            .replace('+', ".")
            .replace('/', "_")
            .replace('=', "-")
    }

    /// TOC pre dopyt a pre pridanie disku: „1 12 267257 150 22767 …“ (oddelené `+`).
    pub fn toc(&self) -> String {
        let mut c = vec![
            self.prva.to_string(),
            self.posledna.to_string(),
            self.koniec.to_string(),
        ];
        c.extend(self.zaciatky.iter().map(|z| z.to_string()));
        c.join("+")
    }

    /// Stránka MusicBrainz, kde sa disk dá priradiť k albumu (alebo album pridať).
    pub fn odkaz_pridat(&self) -> String {
        format!(
            "https://musicbrainz.org/cdtoc/attach?id={}&tracks={}&toc={}",
            self.disc_id(),
            self.zaciatky.len(),
            self.toc()
        )
    }
}

/// Skladba vydania z MusicBrainz.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SkladbaMb {
    pub cislo: u32,
    pub nazov: String,
    pub interpret: String,
    /// dĺžka v sekundách
    pub dlzka: Option<f64>,
}

/// Vydanie albumu, ktoré zodpovedá disku.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Vydanie {
    /// MBID vydania (pre obal z Cover Art Archive)
    pub id: String,
    pub album: String,
    pub interpret_albumu: String,
    /// dátum vydania („2004-05-17“ alebo „2004“), inak prvé vydanie albumu
    pub rok: String,
    pub krajina: String,
    pub zaner: String,
    /// číslo disku vo vydaní a počet diskov (CD 2 z 3)
    pub disk: u32,
    pub diskov: u32,
    /// MusicBrainz má k vydaniu obal
    pub obal: bool,
    /// disk sa našiel presne podľa Disc ID (nie len podľa podobných dĺžok)
    pub presne: bool,
    pub skladby: Vec<SkladbaMb>,
}

impl Vydanie {
    /// Značky skladby `i` (poradie na disku od 0) pre konverziu zvuku.
    pub fn znacky(&self, i: usize) -> Znacky {
        let s = self.skladby.get(i);
        Znacky {
            interpret: s
                .map(|s| s.interpret.clone())
                .filter(|x| !x.is_empty())
                .unwrap_or_else(|| self.interpret_albumu.clone()),
            interpret_albumu: self.interpret_albumu.clone(),
            album: self.album.clone(),
            rok: self.rok.clone(),
            zaner: self.zaner.clone(),
            cislo: Some(s.map(|s| s.cislo).unwrap_or(i as u32 + 1)),
            skladieb: Some(self.skladby.len() as u32),
            disk: (self.diskov > 1).then_some(self.disk),
            diskov: (self.diskov > 1).then_some(self.diskov),
            nazov: s.map(|s| s.nazov.clone()).unwrap_or_default(),
        }
    }
}

fn text(v: &Value, k: &str) -> String {
    v.get(k)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// „Interpret feat. Iný“ z `artist-credit`.
fn interpret(v: &Value) -> String {
    v.get("artist-credit")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|x| {
                    let meno = x
                        .get("name")
                        .and_then(Value::as_str)
                        .or_else(|| x.pointer("/artist/name").and_then(Value::as_str))
                        .unwrap_or_default();
                    format!(
                        "{meno}{}",
                        x.get("joinphrase")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                    )
                })
                .collect::<String>()
                .trim()
                .to_string()
        })
        .unwrap_or_default()
}

/// Najčastejší žáner (podľa počtu hlasov) – z vydania, inak zo skupiny vydaní. Prvé písmeno veľké.
fn zaner(r: &Value) -> String {
    let z = |v: Option<&Value>| -> Option<String> {
        v?.as_array()?
            .iter()
            .max_by_key(|g| g.get("count").and_then(Value::as_u64).unwrap_or(0))
            .map(|g| text(g, "name"))
            .filter(|x| !x.is_empty())
    };
    let g = z(r.get("genres"))
        .or_else(|| z(r.pointer("/release-group/genres")))
        .unwrap_or_default();
    let mut c = g.chars();
    match c.next() {
        Some(p) => p.to_uppercase().chain(c).collect(),
        None => g,
    }
}

/// Vydania z odpovede MusicBrainz. Z každého vydania sa vezme disk (médium) s rovnakým Disc ID,
/// inak CD s rovnakým počtom skladieb.
pub fn rozober(odpoved: &Value, disc_id: &str, skladieb: usize) -> Vec<Vydanie> {
    let Some(vydania) = odpoved.get("releases").and_then(Value::as_array) else {
        return vec![];
    };
    let mut out = vec![];
    for r in vydania {
        let media = r
            .get("media")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let ma_id = |m: &Value| {
            m.get("discs")
                .and_then(Value::as_array)
                .is_some_and(|d| d.iter().any(|d| text(d, "id") == disc_id))
        };
        let pocet = |m: &Value| {
            m.get("tracks")
                .and_then(Value::as_array)
                .map(|t| t.len())
                .unwrap_or(0)
        };
        let (m, presne) = match media.iter().find(|m| ma_id(m)) {
            Some(m) => (m, true),
            None => match media.iter().find(|m| pocet(m) == skladieb) {
                Some(m) => (m, false),
                None => continue,
            },
        };
        let skladby: Vec<SkladbaMb> = m
            .get("tracks")
            .and_then(Value::as_array)
            .map(|t| {
                t.iter()
                    .enumerate()
                    .map(|(i, s)| {
                        let nazov = match text(s, "title") {
                            x if x.is_empty() => s
                                .get("recording")
                                .map(|r| text(r, "title"))
                                .unwrap_or_default(),
                            x => x,
                        };
                        let mut interpret_skladby = interpret(s);
                        if interpret_skladby.is_empty() {
                            interpret_skladby =
                                s.get("recording").map(interpret).unwrap_or_default();
                        }
                        SkladbaMb {
                            cislo: s
                                .get("position")
                                .and_then(Value::as_u64)
                                .map(|x| x as u32)
                                .unwrap_or(i as u32 + 1),
                            nazov,
                            interpret: interpret_skladby,
                            dlzka: s
                                .get("length")
                                .and_then(Value::as_f64)
                                .map(|ms| (ms / 1000.0).round()),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut rok = text(r, "date");
        if rok.is_empty() {
            rok = r
                .get("release-group")
                .map(|g| text(g, "first-release-date"))
                .unwrap_or_default();
        }
        out.push(Vydanie {
            id: text(r, "id"),
            album: text(r, "title"),
            interpret_albumu: interpret(r),
            rok,
            krajina: text(r, "country"),
            zaner: zaner(r),
            disk: m
                .get("position")
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .max(1) as u32,
            diskov: media.len().max(1) as u32,
            obal: r
                .pointer("/cover-art-archive/front")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            presne,
            skladby,
        });
    }
    // presné nálezy prvé
    out.sort_by_key(|v| !v.presne);
    out
}

fn zaklad_mb() -> String {
    std::env::var("KOMETA_MUSICBRAINZ_ZAKLAD")
        .ok()
        .filter(|x| !x.is_empty())
        .unwrap_or_else(|| "https://musicbrainz.org".into())
        .trim_end_matches('/')
        .to_string()
}

fn zaklad_obalov() -> String {
    std::env::var("KOMETA_COVERART_ZAKLAD")
        .ok()
        .filter(|x| !x.is_empty())
        .unwrap_or_else(|| "https://coverartarchive.org".into())
        .trim_end_matches('/')
        .to_string()
}

fn klient() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(concat!(
            "Kometa/",
            env!("CARGO_PKG_VERSION"),
            " ( https://github.com/tarzanislav/kometa )"
        ))
        .timeout(Duration::from_secs(25))
        .build()
        .map_err(|e| e.to_string())
}

/// MusicBrainz chce najviac jeden dopyt za sekundu.
async fn pockaj_na_rad() {
    static POSLEDNY: Mutex<Option<Instant>> = Mutex::new(None);
    let cakat = {
        let mut p = POSLEDNY.lock().unwrap();
        let teraz = Instant::now();
        let dalsi = p.map(|t| t + Duration::from_millis(1100)).unwrap_or(teraz);
        let zaciatok = dalsi.max(teraz);
        *p = Some(zaciatok);
        zaciatok - teraz
    };
    if !cakat.is_zero() {
        tokio::time::sleep(cakat).await;
    }
}

/// Vydania, ktoré zodpovedajú disku. Prázdny zoznam = MusicBrainz disk nepozná.
pub async fn vyhladaj(t: &TocDisku) -> Result<Vec<Vydanie>, String> {
    let k = klient()?;
    let id = t.disc_id();
    let url = format!(
        "{}/ws/2/discid/{id}?toc={}&inc=artist-credits+recordings+release-groups+genres&cdstubs=no&fmt=json",
        zaklad_mb(),
        t.toc()
    );
    pockaj_na_rad().await;
    let r = k
        .get(&url)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(|_| "MusicBrainz sa nedá spojiť – skontroluj internet.".to_string())?;
    let stav = r.status();
    if stav == reqwest::StatusCode::NOT_FOUND {
        return Ok(vec![]);
    }
    if stav == reqwest::StatusCode::SERVICE_UNAVAILABLE
        || stav == reqwest::StatusCode::TOO_MANY_REQUESTS
    {
        return Err("MusicBrainz je práve preťažený – skús to o chvíľu znova.".into());
    }
    if !stav.is_success() {
        return Err(format!("MusicBrainz odpovedal chybou {}.", stav.as_u16()));
    }
    let telo = r
        .bytes()
        .await
        .map_err(|_| "MusicBrainz sa nedá spojiť – skontroluj internet.".to_string())?;
    let v: Value = serde_json::from_slice(&telo)
        .map_err(|_| "MusicBrainz poslal nečitateľnú odpoveď.".to_string())?;
    Ok(rozober(&v, &id, t.zaciatky.len()))
}

/// Obal vydania z Cover Art Archive (500 px). `None` = obal nie je alebo sa nedá stiahnuť.
pub async fn obal(id: &str) -> Option<Obal> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    let k = klient().ok()?;
    let r = k
        .get(format!("{}/release/{id}/front-500", zaklad_obalov()))
        .send()
        .await
        .ok()?;
    if !r.status().is_success() {
        return None;
    }
    let data = r.bytes().await.ok()?;
    if data.len() > 8_000_000 {
        return None;
    }
    Obal::z_dat(data.to_vec())
}

#[cfg(test)]
mod skusky {
    use super::*;
    use serde_json::json;

    #[test]
    fn disc_id_podla_dokumentacie() {
        // príklad z https://musicbrainz.org/doc/Disc_ID_Calculation
        let t = TocDisku {
            prva: 1,
            posledna: 6,
            koniec: 95462,
            zaciatky: vec![150, 15363, 32314, 46592, 63414, 80489],
        };
        assert_eq!(t.disc_id(), "49HHV7Eb8UKF3aQiNmu1GR8vKTY-");
        assert_eq!(t.toc(), "1+6+95462+150+15363+32314+46592+63414+80489");
        assert!(t
            .odkaz_pridat()
            .starts_with("https://musicbrainz.org/cdtoc/attach?id=49HHV7Eb8UKF3aQiNmu1GR8vKTY-&tracks=6&toc=1+6+95462+150"));
    }

    #[test]
    fn disc_id_cd_extra() {
        // CD-Extra z dokumentácie: 7 zvukových skladieb, lead-out pred medzerou k dátam
        let t = TocDisku {
            prva: 1,
            posledna: 7,
            koniec: 114574,
            zaciatky: vec![150, 14109, 33586, 53077, 65781, 77892, 99174],
        };
        assert_eq!(t.disc_id(), "BPnh1KU.hea1C.KMYWLGZkHJr0w-");
    }

    fn skladba(n: u64, nazov: &str, interpret: &str) -> Value {
        json!({"position": n, "number": n.to_string(), "title": nazov, "length": 201_400 + n,
               "artist-credit": [{"name": interpret, "joinphrase": "", "artist": {"name": interpret}}],
               "recording": {"title": nazov}})
    }

    #[test]
    fn vydanie_jeden_disk() {
        let v = json!({"id": "ID", "releases": [{
            "id": "r1", "title": "Nočná obloha", "date": "2004-05-17", "country": "SK",
            "artist-credit": [{"name": "Zlatá Kométa", "joinphrase": " & "}, {"name": "Hviezdy", "joinphrase": ""}],
            "release-group": {"first-release-date": "2003", "genres": [{"name": "pop", "count": 3}, {"name": "rock", "count": 5}]},
            "cover-art-archive": {"front": false},
            "media": [{"position": 1, "format": "CD", "discs": [{"id": "ID"}],
                       "tracks": [skladba(1, "Úsvit", "Zlatá Kométa & Hviezdy"), skladba(2, "Polnoc", "")]}]
        }]});
        let r = rozober(&v, "ID", 2);
        assert_eq!(r.len(), 1);
        let a = &r[0];
        assert_eq!(a.album, "Nočná obloha");
        assert_eq!(a.interpret_albumu, "Zlatá Kométa & Hviezdy");
        assert_eq!(a.zaner, "Rock");
        assert_eq!((a.disk, a.diskov, a.obal, a.presne), (1, 1, false, true));
        let z = a.znacky(1);
        assert_eq!(z.nazov, "Polnoc");
        // skladba bez vlastného interpreta dostane interpreta albumu
        assert_eq!(z.interpret, "Zlatá Kométa & Hviezdy");
        assert_eq!(
            (z.cislo, z.skladieb, z.disk, z.diskov),
            (Some(2), Some(2), None, None)
        );
        assert_eq!(z.rok, "2004-05-17");
        assert_eq!(a.skladby[0].dlzka, Some(201.0));
    }

    #[test]
    fn vydanie_viac_diskov_a_roznych_interpretov() {
        let v = json!({"releases": [
            {"id": "x", "title": "Iný", "media": [{"position": 1, "tracks": [skladba(1, "a", "b")]}]},
            {"id": "r2", "title": "Výber", "artist-credit": [{"name": "Rôzni interpreti"}],
             "release-group": {"first-release-date": "1999-01-01"},
             "media": [
                {"position": 1, "discs": [{"id": "INY"}], "tracks": [skladba(1, "A", "X"), skladba(2, "B", "Y")]},
                {"position": 2, "discs": [{"id": "ID2"}], "tracks": [skladba(1, "C", "Z"), skladba(2, "D", "W")]}]}
        ]});
        let r = rozober(&v, "ID2", 2);
        // vydanie s iným počtom skladieb sa vynechá, presný nález je prvý
        assert_eq!(r.len(), 1);
        let a = &r[0];
        assert_eq!((a.disk, a.diskov, a.presne), (2, 2, true));
        assert_eq!(a.rok, "1999-01-01");
        let z = a.znacky(0);
        assert_eq!((z.nazov.as_str(), z.interpret.as_str()), ("C", "Z"));
        assert_eq!(z.interpret_albumu, "Rôzni interpreti");
        assert_eq!((z.disk, z.diskov), (Some(2), Some(2)));
        // podobný disk (bez Disc ID) sa nájde podľa počtu skladieb
        let r = rozober(&v, "NEZNAME", 2);
        assert_eq!(r.len(), 1);
        assert!(!r[0].presne);
        assert_eq!(r[0].disk, 1);
    }

    #[test]
    fn nic_sa_nenaslo() {
        assert!(rozober(&json!({"error": "Not Found"}), "ID", 3).is_empty());
        assert!(rozober(&json!({"releases": []}), "ID", 3).is_empty());
    }
}
