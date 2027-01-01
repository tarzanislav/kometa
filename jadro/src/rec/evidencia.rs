//! Evidencia titulkov z dabingu: taký text sa nikdy nesmie stať zdrojom prekladu IRIS.
//!
//! Vo videu ich spozná štítok stopy (`druh: "rec"`). Súbor .srt štítok nemá, preto si Kometa
//! pamätá **odtlačky** jeho titulkov (nie text) – spozná ho aj premenovaný, prečasovaný alebo
//! čiastočne upravený.

use crate::media::srt::Titulok;
use crate::media::InfoStopy;
use crate::sluzba::spracovanie::titulky::evidencia::zapis_json;
use crate::sluzba::spracovanie::titulky::povod::{Stitok, REC};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};

/// Hláška pri odmietnutí.
pub const ODMIETNUTE: &str =
    "titulky vznikli prepisom dabingu – z nich sa neprekladá (prekladá sa len z titulkov originálu)";

/// Podiel titulkov, od ktorého ide o ten istý prepis.
const PODIEL: f64 = 0.4;

fn priecinok() -> PathBuf {
    super::koren().join("evidencia")
}

/// Odtlačky titulkov, ktoré majú dosť slov na to, aby niečo dokazovali.
fn odtlacky(t: &[Titulok]) -> Vec<String> {
    t.iter()
        .filter_map(|t| {
            let s: Vec<String> = t
                .text
                .split_whitespace()
                .map(super::slova::norma)
                .filter(|s| !s.is_empty())
                .collect();
            (s.len() >= 3).then(|| {
                Sha256::digest(s.join(" ").as_bytes())[..8]
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect()
            })
        })
        .collect()
}

/// Zapamätá si titulky z prepisu.
pub fn zapis(t: &[Titulok]) -> io::Result<()> {
    zapis_do(&priecinok(), t)
}

fn zapis_do(dir: &Path, t: &[Titulok]) -> io::Result<()> {
    let o = odtlacky(t);
    let meno = crate::sluzba::spracovanie::titulky::evidencia::odtlacok_textu(t);
    zapis_json(&dir.join(format!("{meno}.json")), &o)
}

/// Sú to titulky, ktoré Kometa prepísala z dabingu?
pub fn je_z_reci(t: &[Titulok]) -> bool {
    je_v(&priecinok(), t)
}

/// Je súbor .srt prepis dabingu?
pub fn srt_z_reci(p: &Path) -> bool {
    std::fs::read(p).is_ok_and(|d| {
        let t = String::from_utf8_lossy(&d);
        je_z_reci(&crate::media::srt::z_vtt(t.trim_start_matches('\u{feff}')))
    })
}

fn je_v(dir: &Path, t: &[Titulok]) -> bool {
    // celkom krátky prepis: presný odtlačok celého textu
    let meno = crate::sluzba::spracovanie::titulky::evidencia::odtlacok_textu(t);
    if dir.join(format!("{meno}.json")).is_file() {
        return true;
    }
    let o = odtlacky(t);
    if o.is_empty() {
        return false;
    }
    let Ok(d) = std::fs::read_dir(dir) else {
        return false;
    };
    d.flatten().any(|f| {
        let Some(z) = std::fs::read(f.path())
            .ok()
            .and_then(|b| serde_json::from_slice::<HashSet<String>>(&b).ok())
        else {
            return false;
        };
        let n = o.iter().filter(|x| z.contains(*x)).count();
        n as f64 >= PODIEL * o.len() as f64
    })
}

/// Stopa vo videu je prepis dabingu (štítok alebo názov).
pub fn je_stopa_z_reci(s: &InfoStopy) -> bool {
    s.znacka
        .as_deref()
        .and_then(Stitok::z_textu)
        .is_some_and(|z| z.druh == REC)
        || s.nazov
            .as_deref()
            .is_some_and(|n| n.ends_with(crate::sluzba::titulky::PODLA_DABINGU))
}

#[cfg(test)]
mod testy {
    use super::*;

    fn t(v: &[&str]) -> Vec<Titulok> {
        v.iter()
            .enumerate()
            .map(|(i, x)| Titulok {
                od: i as i64 * 1000,
                do_: i as i64 * 1000 + 900,
                text: x.to_string(),
            })
            .collect()
    }

    #[test]
    fn spozna_aj_upraveny_prepis() {
        let dir = std::env::temp_dir().join(format!("kometa_rec_evid_{}", std::process::id()));
        let nas = t(&[
            "Dobrý deň, vitajte pri\nďalšej časti.",
            "Dnes vymeníme olej v motore.",
            "Áno.",
            "Najprv si pripravte kľúč.",
        ]);
        assert!(!je_v(&dir, &nas));
        zapis_do(&dir, &nas).unwrap();
        assert!(je_v(&dir, &nas));
        // iné časy, riadky, opravené slovo aj vynechaný titulok
        let mut upravene = t(&[
            "Dobrý deň, vitajte pri ďalšej časti.",
            "Dnes vymeníme olej v aute.",
            "najprv si pripravte kľúč",
        ]);
        upravene[0].od = 77;
        assert!(je_v(&dir, &upravene));
        // originál a cudzie titulky nie
        assert!(!je_v(
            &dir,
            &t(&["Добрый день, добро пожаловать", "Сегодня меняем масло"])
        ));
        assert!(!je_v(&dir, &t(&["Dobré ráno, milí diváci.", "Áno."])));
        assert!(!je_v(&dir, &[]));
        // v evidencii nie je text
        for f in std::fs::read_dir(&dir).unwrap().flatten() {
            let s = std::fs::read_to_string(f.path()).unwrap();
            assert!(!s.contains("olej"), "{s}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stopa_podla_stitku_aj_nazvu() {
        let s = |nazov: &str, znacka: Option<String>| InfoStopy {
            kodek: crate::media::Kodek::Srt,
            konfig: vec![],
            sirka: 0,
            vyska: 0,
            frekvencia: 0,
            kanaly: 0,
            jazyk: Some("cze".into()),
            nazov: Some(nazov.into()),
            znacka,
        };
        let z = Stitok::novy(
            REC,
            "cs",
            "cs",
            "prikaz",
            serde_json::Value::Null,
            &t(&["Ahoj"]),
        );
        assert!(je_stopa_z_reci(&s("Titulky", Some(z.znacka()))));
        let nazov =
            crate::sluzba::titulky::nazov_stopy("cs", crate::sluzba::titulky::Povod::Rec, false);
        assert_eq!(nazov, "Čeština – podľa dabingu");
        assert!(je_stopa_z_reci(&s(&nazov, None)));
        assert!(!je_stopa_z_reci(&s("Čeština", None)));
        // nikdy sa nevymieňa ako preklad
        use crate::sluzba::spracovanie::titulky::povod::{rozpoznaj, DruhStopy};
        assert_eq!(
            rozpoznaj("čokoľvek", Some(&z.znacka()), "cs"),
            DruhStopy::Rec
        );
        assert_eq!(rozpoznaj(&nazov, None, "cs"), DruhStopy::Rec);
    }
}
