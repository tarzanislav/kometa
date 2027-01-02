//! Zvuk na prepis: výber zvukovej stopy podľa jazyka a jej prevod cez FFmpeg na 16 kHz mono.
//!
//! Časy titulkov sú od začiatku **videa**: neskorší začiatok zvukovej stopy a medzery v nej vyplní
//! ticho (`aresample=async=1:first_pts=0`), snímková frekvencia obrazu na ne nemá vplyv.

use crate::chyba::{Chyba, Vysledok};
use crate::jazyk::iso639_1;
use crate::sluzba::konverzia::{ffmpeg_prikaz, rozober, Rozbor, Stopa};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

/// Vybraná zvuková stopa.
#[derive(Clone, Debug)]
pub struct Vyber {
    /// poradie medzi zvukovými stopami (od 0)
    pub poradie: usize,
    /// má samostatný stredný kanál (5.1, 7.1…), kde býva reč
    pub stredny: bool,
    /// upozornenie pre človeka, keď výber nie je istý
    pub upozornenie: Option<String>,
}

pub struct Zdroj {
    pub vyber: Vyber,
    pub trvanie_ms: Option<i64>,
    pub nazov: String,
    pub popis: String,
}

pub fn popis_stopy(i: usize, s: &Stopa) -> String {
    let jazyk = match iso639_1(&s.jazyk) {
        j if s.jazyk.is_empty() || j == "und" => "jazyk neuvedený".to_string(),
        j => crate::jazyk::nazov(&j, ""),
    };
    let nazov = if s.nazov.is_empty() {
        String::new()
    } else {
        format!(", „{}“", s.nazov)
    };
    format!("{} – {jazyk}{nazov}", i + 1)
}

/// Stopa s komentárom alebo popisom pre nevidiacich – nie dabing.
fn vedlajsia(s: &Stopa) -> bool {
    let n = s.nazov.to_lowercase();
    [
        "koment",
        "comment",
        "popis pre",
        "nevidiac",
        "nevidom",
        "descri",
    ]
    .iter()
    .any(|x| n.contains(x))
}

/// Vyberie zvukovú stopu v jazyku `jazyk`; `stopa` = poradie od 1, ktoré zadal človek. Keď to nie je
/// isté, povie to (upozornenie) alebo si vyžiada voľbu (chyba so zoznamom stôp).
pub fn vyber(r: &Rozbor, jazyk: &str, stopa: Option<usize>) -> Result<Vyber, String> {
    let zvuk: Vec<&Stopa> = r.stopy.iter().filter(|s| s.druh == "zvuk").collect();
    if zvuk.is_empty() {
        return Err("Súbor nemá zvuk – nie je čo prepisovať.".into());
    }
    let zoznam = || {
        zvuk.iter()
            .enumerate()
            .map(|(i, s)| popis_stopy(i, s))
            .collect::<Vec<_>>()
            .join("; ")
    };
    let hotovo = |i: usize, upozornenie: Option<String>| {
        Ok(Vyber {
            poradie: i,
            stredny: zvuk[i].kanaly >= 5,
            upozornenie,
        })
    };
    let meno = crate::jazyk::nazov(jazyk, "").to_lowercase();
    let kod = |s: &Stopa| Some(iso639_1(&s.jazyk)).filter(|j| !j.is_empty() && j != "und");
    if let Some(n) = stopa {
        let Some(s) = n.checked_sub(1).and_then(|i| zvuk.get(i)) else {
            return Err(format!(
                "Zvuková stopa {n} v súbore nie je. Stopy: {}.",
                zoznam()
            ));
        };
        let iny = kod(s).filter(|k| k != jazyk).map(|k| {
            format!(
                "Stopa {n} má uvedený iný jazyk ({}), prepisuje sa ako {meno}.",
                crate::jazyk::nazov(&k, "").to_lowercase()
            )
        });
        return hotovo(n - 1, iny);
    }
    let sedi: Vec<usize> = (0..zvuk.len())
        .filter(|&i| kod(zvuk[i]).as_deref() == Some(jazyk))
        .collect();
    let hlavne: Vec<usize> = sedi
        .iter()
        .copied()
        .filter(|&i| !vedlajsia(zvuk[i]))
        .collect();
    let nezname: Vec<usize> = (0..zvuk.len())
        .filter(|&i| kod(zvuk[i]).is_none())
        .collect();
    match (sedi.as_slice(), hlavne.as_slice()) {
        ([i], _) | (_, [i]) => hotovo(*i, None),
        ([], _) if zvuk.len() == 1 && nezname.len() == 1 => hotovo(
            0,
            Some(format!(
                "Súbor neuvádza jazyk zvuku – prepisuje sa ako {meno}. Ak to nesedí, prepis bude zlý."
            )),
        ),
        ([], _) => Err(format!(
            "V súbore nie je zvuk označený ako {meno}. Stopy: {}. Vyber ju voľbou --stopa ČÍSLO.",
            zoznam()
        )),
        _ => Err(format!(
            "V jazyku {meno} je viac zvukových stôp. Stopy: {}. Vyber jednu voľbou --stopa ČÍSLO.",
            zoznam()
        )),
    }
}

/// Zistí stopu, trvanie a texty s menami.
pub async fn zdroj(ff: &Path, subor: &Path, jazyk: &str, stopa: Option<usize>) -> Vysledok<Zdroj> {
    let r = rozober(ff, subor).await.map_err(Chyba::Ine)?;
    let vyber = vyber(&r, jazyk, stopa).map_err(Chyba::Ine)?;
    let z = |k: &str| r.znacky.get(k).cloned().unwrap_or_default();
    let kmen = subor
        .file_stem()
        .map(|s| s.to_string_lossy().replace(['_', '.'], " "))
        .unwrap_or_default();
    Ok(Zdroj {
        vyber,
        trvanie_ms: r.trvanie.map(|t| (t * 1000.0) as i64),
        nazov: format!("{}\n{kmen}", z("title")),
        popis: ["description", "synopsis", "comment"]
            .map(z)
            .into_iter()
            .find(|x| !x.is_empty())
            .unwrap_or_default(),
    })
}

/// Stredný kanál sa použije, keď nie je oproti celému zvuku tichší o viac než toto (dB).
const TICHSI_DB: f64 = 20.0;

/// Pripraví zvuk do `priecinok/zvuk.raw` (s16le, 16 kHz, mono) a vráti jeho cestu a dĺžku v ms.
pub async fn priprav(
    ff: &Path,
    subor: &Path,
    v: &Vyber,
    priecinok: &Path,
    zrus: &CancellationToken,
) -> Vysledok<(PathBuf, i64)> {
    let ciel = priecinok.join("zvuk.raw");
    let stred = priecinok.join("stred.raw");
    let cas = "aresample=async=1:first_pts=0";
    let mono = "aresample=16000,aformat=sample_fmts=s16:channel_layouts=mono";
    let n = v.poradie;
    let mut c = ffmpeg_prikaz(ff);
    c.args(["-hide_banner", "-nostdin", "-loglevel", "error", "-y", "-i"])
        .arg(subor);
    if v.stredny {
        // `pan` najprv z pôvodného rozloženia: stredný kanál zvlášť, popri bežnom zmiešaní
        c.arg("-filter_complex").arg(format!(
            "[0:a:{n}]{cas},asplit=2[a][b];[a]{mono}[m];[b]pan=mono|c0=FC,{mono}[s]"
        ));
        c.args(["-map", "[m]", "-f", "s16le"]).arg(&ciel);
        c.args(["-map", "[s]", "-f", "s16le"]).arg(&stred);
    } else {
        c.args([
            "-map",
            &format!("0:a:{n}"),
            "-af",
            &format!("{cas},{mono}"),
            "-f",
            "s16le",
        ])
        .arg(&ciel);
    }
    c.stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    let p = c
        .spawn()
        .map_err(|e| Chyba::Ine(format!("FFmpeg sa nespustil: {e}")))?;
    let o = tokio::select! {
        o = p.wait_with_output() => o?,
        _ = zrus.cancelled() => return Err(Chyba::Pauza),
    };
    if !o.status.success() {
        let e = String::from_utf8_lossy(&o.stderr);
        if e.contains("No space left") || e.contains("not enough space") {
            return Err(Chyba::Ine(
                "Na disku nie je miesto na dočasný zvuk (asi 115 MB na hodinu videa).".into(),
            ));
        }
        return Err(Chyba::Ine(format!(
            "Zvuk sa nepodarilo pripraviť: {}",
            e.lines().last().unwrap_or("FFmpeg skončil chybou").trim()
        )));
    }
    if v.stredny {
        let (a, b) = (ciel.clone(), stred.clone());
        let pouzit = tokio::task::spawn_blocking(move || -> std::io::Result<bool> {
            let (cely, stred) = (hlasitost(&a)?, hlasitost(&b)?);
            Ok(stred > -60.0 && stred > cely - TICHSI_DB)
        })
        .await
        .map_err(|e| Chyba::Ine(e.to_string()))??;
        if pouzit {
            tokio::fs::rename(&stred, &ciel).await?;
        } else {
            tokio::fs::remove_file(&stred).await?;
        }
    }
    let ms = tokio::fs::metadata(&ciel).await?.len() as i64 / 32;
    if ms < 100 {
        return Err(Chyba::Ine("Zvuková stopa je prázdna.".into()));
    }
    Ok((ciel, ms))
}

/// Priemerná hlasitosť súboru s16le v dBFS.
fn hlasitost(p: &Path) -> std::io::Result<f64> {
    let mut f = std::io::BufReader::with_capacity(1 << 20, std::fs::File::open(p)?);
    let (mut s, mut n) = (0.0f64, 0u64);
    let mut b = vec![0u8; 1 << 16];
    loop {
        let mut k = 0;
        while k < b.len() {
            match f.read(&mut b[k..])? {
                0 => break,
                x => k += x,
            }
        }
        if k < 2 {
            break;
        }
        for x in b[..k].as_chunks::<2>().0 {
            s += (f64::from(i16::from_le_bytes(*x)) / 32768.0).powi(2);
        }
        n += (k / 2) as u64;
    }
    Ok(10.0 * (s / n.max(1) as f64 + 1e-12).log10())
}

/// Vzorky okna (ms) z pripraveného zvuku.
pub fn vzorky(p: &Path, od: i64, do_: i64) -> std::io::Result<Vec<i16>> {
    let mut f = std::fs::File::open(p)?;
    let dlzka = f.metadata()?.len() as i64;
    let (a, b) = ((od * 32).clamp(0, dlzka), (do_ * 32).clamp(0, dlzka));
    f.seek(SeekFrom::Start(a as u64))?;
    let mut d = vec![0u8; (b - a).max(0) as usize];
    f.read_exact(&mut d)?;
    Ok(d.as_chunks::<2>()
        .0
        .iter()
        .map(|x| i16::from_le_bytes(*x))
        .collect())
}

#[cfg(test)]
mod testy {
    use super::*;
    use serde_json::json;

    fn r(stopy: &[(&str, &str, u32)]) -> Rozbor {
        let s: Vec<_> = stopy
            .iter()
            .map(|(j, n, k)| json!({"codec_type": "audio", "channels": k, "tags": {"language": j, "title": n}}))
            .collect();
        crate::sluzba::konverzia::rozbor_z_ffprobe(&json!({"streams": s, "format": {}}))
    }

    #[test]
    fn stopa_podla_jazyka() {
        let x = r(&[("eng", "", 6), ("cze", "", 6), ("slo", "", 2)]);
        let v = vyber(&x, "cs", None).unwrap();
        assert_eq!((v.poradie, v.stredny, v.upozornenie), (1, true, None));
        assert!(!vyber(&x, "sk", None).unwrap().stredny);
        // komentár režiséra nie je dabing
        let x = r(&[("cze", "Komentář režiséra", 2), ("cze", "Dabing", 6)]);
        assert_eq!(vyber(&x, "cs", None).unwrap().poradie, 1);
    }

    #[test]
    fn neistotu_povie_a_nehada() {
        let v = vyber(&r(&[("und", "", 2)]), "sk", None).unwrap();
        assert!(v.upozornenie.unwrap().contains("neuvádza jazyk"));
        let e = vyber(&r(&[("eng", "", 2)]), "sk", None).unwrap_err();
        assert!(e.contains("1 – ") && e.contains("--stopa"), "{e}");
        assert!(vyber(&r(&[("und", "", 2), ("und", "", 2)]), "sk", None).is_err());
        assert!(vyber(&r(&[("cze", "a", 2), ("cze", "b", 2)]), "cs", None).is_err());
        // výslovná voľba platí, na iný jazyk upozorní
        let v = vyber(&r(&[("eng", "", 2), ("cze", "", 2)]), "sk", Some(2)).unwrap();
        assert!(v.poradie == 1 && v.upozornenie.is_some());
        assert!(vyber(&r(&[("eng", "", 2)]), "sk", Some(2)).is_err());
        assert!(vyber(&r(&[("eng", "", 2)]), "sk", Some(0)).is_err());
        assert!(vyber(&r(&[]), "sk", None).is_err());
    }
}
