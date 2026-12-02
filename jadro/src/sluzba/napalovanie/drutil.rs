//! macOS: napaľovanie systémovým programom `drutil` (rámec DiscRecording).
//!
//! - napaľovačky: `drutil list`, disk: `drutil -drive N status`;
//! - dáta: `drutil burn obraz.iso` (s overením systému), zvukové CD: `drutil burn cd.cue`
//!   (obraz CUE/BIN – presné medzery medzi skladbami);
//! - mazanie: `drutil erase quick|full`, vysunutie: `drutil eject`.
//!
//! CD-Text drutil nezapíše (príde neskôr cez DiscRecording).

use super::{
    zvuk_cd, InfoNapalovacky, Medium, Priebeh, PripraveneCd, VolbyZapisu, Zapisovac, ZRUSENE,
};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};

pub struct Drutil;

fn spusti(argumenty: &[&str]) -> Result<String, String> {
    let o = Command::new("drutil")
        .args(argumenty)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("drutil sa nedá spustiť ({e})."))?;
    Ok(format!(
        "{}\n{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    ))
}

fn index(cesta: &str) -> Result<&str, String> {
    cesta
        .strip_prefix("drutil:")
        .ok_or_else(|| "Neznáma napaľovačka.".to_string())
}

/// `drutil list` → (index, meno).
pub fn citaj_zoznam(t: &str) -> Vec<(String, String)> {
    t.lines()
        .filter_map(|r| {
            let r = r.trim();
            let (i, zvysok) = r.split_once(char::is_whitespace)?;
            i.parse::<u32>().ok()?;
            let casti: Vec<&str> = zvysok.split_whitespace().collect();
            // za menom: verzia, zbernica, podpora
            let zbernica = casti.iter().position(|c| {
                [
                    "usb",
                    "atapi",
                    "sata",
                    "firewire",
                    "scsi",
                    "thunderbolt",
                    "unknown",
                ]
                .contains(&c.to_ascii_lowercase().as_str())
            });
            let koniec = zbernica
                .map(|z| z.saturating_sub(1).max(1))
                .unwrap_or(casti.len().min(3));
            let meno = casti[..koniec].join(" ");
            Some((i.to_string(), meno))
        })
        .collect()
}

fn hodnota<'a>(t: &'a str, kluc: &str) -> Option<&'a str> {
    t.lines().find_map(|r| {
        let i = r.find(kluc)?;
        Some(r[i + kluc.len()..].trim())
    })
}

fn bloky(t: &str, kluc: &str) -> u64 {
    hodnota(t, kluc)
        .and_then(|r| {
            let i = r.find("blocks:")?;
            r[i + 7..].split_whitespace().next()?.parse().ok()
        })
        .unwrap_or(0)
}

/// `drutil status` → disk.
pub fn citaj_stav(t: &str) -> Medium {
    let typ = hodnota(t, "Type:")
        .map(|r| r.split("Name:").next().unwrap_or("").trim().to_string())
        .unwrap_or_default();
    if typ.is_empty() || typ.to_ascii_lowercase().contains("no media") {
        return Medium::bez_disku();
    }
    if typ.contains("ROM") {
        return Medium {
            stav: "nepodporovany".into(),
            druh: typ,
            ..Default::default()
        }
        .dopln();
    }
    let zapis = hodnota(t, "Writability:")
        .unwrap_or("")
        .to_ascii_lowercase();
    let prazdny = zapis.contains("blank");
    let volne = bloky(t, "Space Free:");
    let pouzite = bloky(t, "Space Used:");
    Medium {
        stav: if prazdny { "prazdny" } else { "data" }.into(),
        druh: typ,
        prepisovatelny: zapis.contains("erasable") || zapis.contains("overwritable"),
        kapacita: volne + pouzite,
        volne,
        ..Default::default()
    }
    .dopln()
}

/// BSD meno disku („disk4“) – pre čítanie obsahu CD na overenie.
fn bsd(t: &str) -> Option<String> {
    hodnota(t, "Name:").map(|r| r.trim().trim_start_matches("/dev/").to_string())
}

/// Spustí `drutil burn` a číta percentá priebehu; pri zrušení ho zastaví.
fn napal(argumenty: Vec<String>, p: &Priebeh, faza: &str) -> Result<(), String> {
    let mut c = Command::new("drutil")
        .args(&argumenty)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("drutil sa nedá spustiť ({e})."))?;
    let mut err = c.stderr.take().expect("stderr");
    let chyby = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = err.read_to_string(&mut s);
        s
    });
    let mut out = c.stdout.take().expect("stdout");
    let mut buf = [0u8; 4096];
    let mut text = String::new();
    loop {
        if p.zrusene() {
            let _ = c.kill();
            let _ = c.wait();
            return Err(ZRUSENE.into());
        }
        let n = out.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        text.push_str(&String::from_utf8_lossy(&buf[..n]));
        let posledny = text
            .rsplit(['\r', '\n'])
            .find(|r| !r.trim().is_empty())
            .unwrap_or("");
        let l = posledny.to_ascii_lowercase();
        let f = if l.contains("verif") {
            "overuje"
        } else if l.contains("clos") || l.contains("finish") {
            "uzatvara"
        } else {
            faza
        };
        if let Some(pr) = posledny
            .split('%')
            .next()
            .filter(|_| posledny.contains('%'))
            .and_then(|x| {
                x.split(|c: char| !(c.is_ascii_digit() || c == '.'))
                    .rfind(|s| !s.is_empty())
            })
            .and_then(|x| x.parse::<f64>().ok())
        {
            p.faza(f, pr / 100.0, None);
        }
        if text.len() > 1 << 16 {
            text = text[text.len() - 4096..].to_string();
        }
    }
    let s = c.wait().map_err(|e| e.to_string())?;
    let chyby = chyby.join().unwrap_or_default();
    let chyba_v_texte = text.to_ascii_lowercase().contains("burn failed")
        || text.to_ascii_lowercase().contains("error");
    if s.success() && !chyba_v_texte {
        return Ok(());
    }
    let dovod = format!("{chyby}\n{text}")
        .lines()
        .rev()
        .find(|r| !r.trim().is_empty())
        .unwrap_or("")
        .trim()
        .to_string();
    Err(format!("Napálenie sa nepodarilo – drutil hlási: {dovod}"))
}

fn volby(v: &VolbyZapisu, cd: bool) -> Vec<String> {
    let mut a = vec!["-noappendable".into(), "-noeject".into()];
    a.push(if v.overit { "-verify" } else { "-noverify" }.into());
    if v.pomaly {
        a.extend(["-speed".into(), if cd { "16" } else { "4" }.to_string()]);
    }
    a
}

impl Zapisovac for Drutil {
    fn mechaniky(&self) -> Result<Vec<InfoNapalovacky>, String> {
        let t = spusti(&["list"])?;
        Ok(citaj_zoznam(&t)
            .into_iter()
            .map(|(i, nazov)| {
                let medium = spusti(&["-drive", &i, "status"])
                    .map(|s| citaj_stav(&s))
                    .unwrap_or_else(Medium::chyba);
                InfoNapalovacky {
                    cesta: format!("drutil:{i}"),
                    nazov,
                    medium,
                }
            })
            .collect())
    }

    fn napal_obraz(
        &self,
        cesta: &str,
        obraz: &Path,
        v: &VolbyZapisu,
        p: &Priebeh,
    ) -> Result<(), String> {
        let i = index(cesta)?;
        let cd = citaj_stav(&spusti(&["-drive", i, "status"])?).cd;
        let mut a = vec!["-drive".to_string(), i.into(), "burn".into()];
        a.extend(volby(v, cd));
        a.push(obraz.to_string_lossy().into_owned());
        napal(a, p, "napaluje")
    }

    fn napal_zvuk(
        &self,
        cesta: &str,
        cd: &PripraveneCd,
        docasny: &Path,
        v: &VolbyZapisu,
        p: &Priebeh,
    ) -> Result<(), String> {
        let i = index(cesta)?;
        let cue = zvuk_cd::cue_bin(cd, docasny, true)?;
        let mut a = vec!["-drive".to_string(), i.into(), "burn".into()];
        a.extend(volby(
            &VolbyZapisu {
                overit: false,
                ..v.clone()
            },
            true,
        ));
        a.push(cue.to_string_lossy().into_owned());
        napal(a, p, "napaluje")
    }

    fn vymaz(&self, cesta: &str, uplne: bool, p: &Priebeh) -> Result<(), String> {
        let i = index(cesta)?;
        napal(
            vec![
                "-drive".into(),
                i.into(),
                "erase".into(),
                if uplne { "full" } else { "quick" }.into(),
            ],
            p,
            "maze",
        )?;
        // drutil po vymazaní disk vysunie – zasunie sa späť
        let _ = spusti(&["-drive", i, "tray", "close"]);
        std::thread::sleep(std::time::Duration::from_secs(5));
        Ok(())
    }

    fn vysun(&self, cesta: &str) -> bool {
        index(cesta).is_ok_and(|i| spusti(&["-drive", i, "eject"]).is_ok())
    }

    fn over_zvuk(&self, cesta: &str, cd: &PripraveneCd) -> Result<(), String> {
        let i = index(cesta)?;
        let s = spusti(&["-drive", i, "status"])?;
        match bsd(&s) {
            Some(d) => super::over_zvuk_cez_citanie(&d, cd),
            None => Err("Napálené CD sa nedá prečítať na overenie.".into()),
        }
    }
}

#[cfg(test)]
mod skusky {
    use super::*;

    #[test]
    fn zoznam_a_stav() {
        let z = citaj_zoznam(
            "   Vendor   Product           Rev   Bus       SupportLevel\n\
             1  HL-DT-ST DVDRW  GX40N      RQ00  USB       Apple Shipping\n",
        );
        assert_eq!(z, vec![("1".into(), "HL-DT-ST DVDRW GX40N".into())]);
        let m = citaj_stav(
            "           Type: CD-R                 Name: /dev/disk4\n\
             \x20    Space Free:   79:57:74         blocks:   359849 / 736.97MB / 702.86MiB\n\
             \x20    Space Used:   00:00:00         blocks:        0 /   0.00MB /   0.00MiB\n\
             \x20   Writability: appendable, blank, overwritable\n",
        );
        assert_eq!(
            (m.stav.as_str(), m.druh.as_str(), m.volne, m.cd),
            ("prazdny", "CD-R", 359849, true)
        );
        assert_eq!(
            bsd("Type: CD-R    Name: /dev/disk4").as_deref(),
            Some("disk4")
        );
        assert_eq!(citaj_stav("Type: No Media Inserted").stav, "ziadny");
    }
}
