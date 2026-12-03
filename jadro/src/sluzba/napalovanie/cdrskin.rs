//! Linux: napaľovanie programom `cdrskin` (libburnia). Je to samostatný program (GPL), Kometa ho
//! len spúšťa – nič z neho neobsahuje. Treba ho doinštalovať balíkom systému.
//!
//! - napaľovačky: `cdrskin --devices`, disk: `cdrskin dev=… -minfo`;
//! - dáta: `cdrskin -data obraz.iso` (disk sa uzavrie), overenie: Kometa prečíta disk späť
//!   z /dev/srX a porovná ho s obrazom;
//! - zvukové CD: `cdrskin -sao cuefile=cd.cue` (Disc-At-Once, s `-text` aj CD-Text);
//! - mazanie: `blank=as_needed` (rýchlo) alebo `blank=all` (úplne).

use super::{
    zvuk_cd, InfoNapalovacky, Medium, Priebeh, PripraveneCd, VolbyZapisu, Zapisovac, ZRUSENE,
};
use std::io::{BufRead, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

pub struct Cdrskin;

fn program() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("KOMETA_CDRSKIN").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    std::env::var_os("PATH").and_then(|cesty| {
        std::env::split_paths(&cesty)
            .map(|d| d.join("cdrskin"))
            .find(|p| p.is_file())
    })
}

pub fn chyba_nastroja() -> Option<String> {
    program().is_none().then(|| {
        "Na napaľovanie v Linuxe treba program cdrskin. Nainštaluj ho v termináli: \
         sudo apt install cdrskin (Ubuntu, Debian, Mint), sudo dnf install cdrskin (Fedora) \
         alebo sudo pacman -S libburn (Arch). Potom klikni na Obnoviť."
            .to_string()
    })
}

fn spusti(argumenty: &[String]) -> Result<String, String> {
    let p = program().ok_or_else(|| chyba_nastroja().unwrap_or_default())?;
    let o = Command::new(p)
        .args(argumenty)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cdrskin sa nedá spustiť ({e})."))?;
    Ok(format!(
        "{}\n{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    ))
}

/// „0  dev='/dev/sr0'  rwrw-- :  'HL-DT-ST' 'DVDRAM GH24NSD1'“ → (cesta, meno, prístup).
pub fn citaj_zariadenia(t: &str) -> Vec<(String, String, bool)> {
    t.lines()
        .filter_map(|r| {
            let i = r.find("dev='")? + 5;
            let k = r[i..].find('\'')? + i;
            let cesta = r[i..k].to_string();
            let zvysok = &r[k + 1..];
            let pristup = zvysok.trim_start().starts_with("rw");
            let meno: Vec<&str> = zvysok
                .split('\'')
                .skip(1)
                .step_by(2)
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .collect();
            let meno = if meno.is_empty() {
                cesta.clone()
            } else {
                format!("{} ({cesta})", meno.join(" "))
            };
            Some((cesta, meno, pristup))
        })
        .collect()
}

fn cislo_za(t: &str, kluc: &str) -> Option<u64> {
    t.lines().find(|r| r.contains(kluc)).and_then(|r| {
        r[r.find(kluc)? + kluc.len()..]
            .split_whitespace()
            .next()?
            .trim_end_matches('s')
            .parse()
            .ok()
    })
}

/// Výstup `cdrskin -minfo` → disk.
pub fn citaj_minfo(t: &str) -> Medium {
    let n = t.to_ascii_lowercase();
    if n.contains("no media") || n.contains("medium not present") || n.contains("no disc") {
        return Medium::bez_disku();
    }
    let druh_text = t
        .lines()
        .find_map(|r| r.trim().strip_prefix("Mounted media type:"))
        .map(|x| x.trim().to_string())
        .unwrap_or_default();
    let u = druh_text.to_ascii_uppercase();
    let druh = if u.contains("DVD+R/DL") {
        "DVD+R DL".to_string()
    } else if u.contains("DVD-R/DL") {
        "DVD-R DL".to_string()
    } else {
        druh_text
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_string()
    };
    if druh.is_empty() {
        return Medium::chyba("Disk v napaľovačke sa nedá rozpoznať – vyber ho a vlož znova.");
    }
    if druh.contains("ROM") {
        return Medium {
            stav: "nepodporovany".into(),
            druh,
            ..Default::default()
        }
        .dopln();
    }
    let status = t
        .lines()
        .find_map(|r| r.trim().strip_prefix("disk status:"))
        .map(|x| x.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let prazdny = status.starts_with("empty") || status.starts_with("blank");
    let volne = cislo_za(t, "Remaining writable size:").unwrap_or(0);
    let kapacita = cislo_za(t, "start of lead out:")
        .or_else(|| cislo_za(t, "ATIP start of lead out:"))
        .unwrap_or(0);
    Medium {
        stav: if prazdny { "prazdny" } else { "data" }.into(),
        druh,
        prepisovatelny: n.contains("disk is erasable"),
        kapacita: kapacita.max(if prazdny { volne } else { 0 }),
        volne,
        ..Default::default()
    }
    .dopln()
}

/// Spustí cdrskin a číta jeho priebeh; pri zrušení ho zastaví.
fn zapis(argumenty: Vec<String>, p: &Priebeh, faza: &str) -> Result<(), String> {
    let prog = program().ok_or_else(|| chyba_nastroja().unwrap_or_default())?;
    let mut c = Command::new(prog)
        .args(&argumenty)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cdrskin sa nedá spustiť ({e})."))?;
    let mut err = c.stderr.take().expect("stderr");
    let chyby = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = err.read_to_string(&mut s);
        s
    });
    let out = c.stdout.take().expect("stdout");
    let mut citac = std::io::BufReader::new(out);
    let mut kus = vec![];
    let mut posledne = String::new();
    loop {
        if p.zrusene() {
            let _ = c.kill();
            let _ = c.wait();
            return Err(ZRUSENE.into());
        }
        kus.clear();
        // riadky priebehu končia „\r“
        let n = citac
            .read_until(b'\r', &mut kus)
            .map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        for r in String::from_utf8_lossy(&kus).split(['\r', '\n']) {
            let r = r.trim();
            if r.is_empty() {
                continue;
            }
            posledne = r.to_string();
            if let Some((hotovo, spolu)) = mb_zapisane(r) {
                let rychlost = r.split_whitespace().rev().find_map(|s| {
                    s.strip_suffix("x.")
                        .or_else(|| s.strip_suffix('x'))?
                        .parse()
                        .ok()
                });
                p.faza(faza, hotovo / spolu.max(1.0), rychlost);
            } else if let Some(pr) = percento(r) {
                p.faza(faza, pr / 100.0, None);
            } else if r.contains("Fixating") || r.contains("Closing") {
                p.faza("uzatvara", 0.5, None);
            }
        }
    }
    let s = c.wait().map_err(|e| e.to_string())?;
    let chyby = chyby.join().unwrap_or_default();
    if s.success() {
        return Ok(());
    }
    let dovod = chyby
        .lines()
        .rev()
        .find(|r| r.contains("FATAL") || r.contains("SORRY") || r.contains("FAILURE"))
        .map(|r| r.trim().to_string())
        .unwrap_or(posledne);
    Err(popis_chyby(&dovod))
}

fn popis_chyby(dovod: &str) -> String {
    let d = dovod.to_ascii_lowercase();
    if d.contains("permission") || d.contains("not permitted") {
        return "Kometa nemá prístup k napaľovačke. Pridaj svoj účet do skupiny cdrom \
                (sudo usermod -aG cdrom $USER), odhlás sa a prihlás znova."
            .into();
    }
    if d.contains("busy") {
        return "Napaľovačku práve používa iný program – zatvor ho a skús to znova.".into();
    }
    format!("Napálenie sa nepodarilo – cdrskin hlási: {dovod}")
}

/// „Track 01:  34 of 612 MB written …“ → (34, 612).
fn mb_zapisane(r: &str) -> Option<(f64, f64)> {
    let i = r.find(" MB written")?;
    let pred = &r[..i];
    let (a, b) = pred.rsplit_once(" of ")?;
    let hotovo = a.split_whitespace().last()?.parse().ok()?;
    let spolu = b.trim().parse().ok()?;
    Some((hotovo, spolu))
}

/// „Blanking ( 12.3% done in 5 seconds )“ → 12.3.
fn percento(r: &str) -> Option<f64> {
    let i = r.find('%')?;
    r[..i]
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .next_back()?
        .parse()
        .ok()
}

/// Výber zariadenia; „stdio:súbor“ je náhradná mechanika do súboru (pre skúšky).
fn zariadenie(cesta: &str) -> Vec<String> {
    let mut a = vec![];
    if cesta.starts_with("stdio:") {
        a.push("--allow_emulated_drives".to_string());
    }
    a.push(format!("dev={cesta}"));
    a
}

fn rychlost(cd: bool, v: &VolbyZapisu) -> Option<String> {
    v.pomaly
        .then(|| format!("speed={}", if cd { 16 } else { 4 }))
}

/// Overí disk: prečíta ho z mechaniky a porovná s obrazom.
fn over_disk(cesta: &str, obraz: &Path, p: &Priebeh) -> Result<(), String> {
    let n = std::fs::metadata(obraz).map_err(|e| e.to_string())?.len();
    let subor = cesta.strip_prefix("stdio:").unwrap_or(cesta);
    let mut disk = None;
    for _ in 0..20 {
        if let Ok(f) = std::fs::File::open(subor) {
            disk = Some(f);
            break;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    let mut disk = disk.ok_or("Napálený disk sa nedá otvoriť na overenie.")?;
    let mut obr = std::fs::File::open(obraz).map_err(|e| e.to_string())?;
    let (mut a, mut b) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    let mut hotovo = 0u64;
    while hotovo < n {
        if p.zrusene() {
            return Err(ZRUSENE.into());
        }
        let k = ((n - hotovo) as usize).min(a.len());
        obr.read_exact(&mut a[..k]).map_err(|e| e.to_string())?;
        disk.read_exact(&mut b[..k]).map_err(|_| {
            "Overenie zlyhalo – časť napáleného disku sa nedá prečítať.".to_string()
        })?;
        if a[..k] != b[..k] {
            return Err(
                "Overenie zlyhalo – napálené údaje sa líšia od obrazu. Disk je asi chybný.".into(),
            );
        }
        hotovo += k as u64;
        p.faza("overuje", hotovo as f64 / n as f64, None);
    }
    Ok(())
}

impl Zapisovac for Cdrskin {
    fn mechaniky(&self) -> Result<Vec<InfoNapalovacky>, String> {
        if let Some(c) = chyba_nastroja() {
            return Err(c);
        }
        let t = spusti(&["--devices".into()])?;
        let mut out = vec![];
        for (cesta, nazov, pristup) in citaj_zariadenia(&t) {
            let medium = if !pristup {
                Medium::chyba(popis_chyby("permission"))
            } else {
                citaj_minfo(&spusti(&[format!("dev={cesta}"), "-minfo".into()])?)
            };
            out.push(InfoNapalovacky {
                cesta,
                nazov,
                medium,
            });
        }
        Ok(out)
    }

    fn napal_obraz(
        &self,
        cesta: &str,
        obraz: &Path,
        v: &VolbyZapisu,
        p: &Priebeh,
    ) -> Result<(), String> {
        let mut info = zariadenie(cesta);
        info.push("-minfo".into());
        let cd = citaj_minfo(&spusti(&info)?).cd;
        let mut a = vec!["-v".to_string()];
        a.extend(zariadenie(cesta));
        a.extend(rychlost(cd, v));
        a.extend([
            "-pad".to_string(),
            "-data".into(),
            obraz.to_string_lossy().into_owned(),
        ]);
        zapis(a, p, "napaluje")?;
        if v.overit {
            p.faza("overuje", 0.0, None);
            over_disk(cesta, obraz, p)?;
        }
        Ok(())
    }

    fn napal_zvuk(
        &self,
        cesta: &str,
        cd: &PripraveneCd,
        docasny: &Path,
        v: &VolbyZapisu,
        p: &Priebeh,
    ) -> Result<(), String> {
        let cue = zvuk_cd::cue_bin(cd, docasny, true)?;
        let mut a = vec!["-v".to_string()];
        a.extend(zariadenie(cesta));
        a.push("-sao".into());
        a.extend(rychlost(true, v));
        if cd.cdtext {
            a.push("-text".into());
        }
        a.push(format!("cuefile={}", cue.to_string_lossy()));
        zapis(a, p, "napaluje")
    }

    fn vymaz(&self, cesta: &str, uplne: bool, p: &Priebeh) -> Result<(), String> {
        let mut a = vec!["-v".to_string()];
        a.extend(zariadenie(cesta));
        a.push(format!("blank={}", if uplne { "all" } else { "as_needed" }));
        zapis(a, p, "maze")
    }

    fn vysun(&self, cesta: &str) -> bool {
        super::super::cd::vysun(cesta)
    }
}

#[cfg(test)]
mod skusky {
    use super::*;

    #[test]
    fn zariadenia_a_disk() {
        let z = citaj_zariadenia(
            "cdrskin 1.5.4 : limited cdrecord compatibility wrapper for libburn\n\
             0  dev='/dev/sr0'  rwrw-- :  'HL-DT-ST' 'DVDRAM GH24NSD1'\n\
             1  dev='/dev/sr1'  ------ :  'ASUS' 'DRW-24D5MT'\n",
        );
        assert_eq!(
            z[0],
            (
                "/dev/sr0".into(),
                "HL-DT-ST DVDRAM GH24NSD1 (/dev/sr0)".into(),
                true
            )
        );
        assert!(!z[1].2);
        let m = citaj_minfo(
            "Mounted media class:      CD\nMounted media type:       CD-RW\nDisk Is erasable\n\
             disk status:              empty\nRemaining writable size:  359846\n",
        );
        assert_eq!(
            (
                m.stav.as_str(),
                m.druh.as_str(),
                m.cd,
                m.prepisovatelny,
                m.volne
            ),
            ("prazdny", "CD-RW", true, true, 359846)
        );
        let m =
            citaj_minfo("Mounted media type:       DVD+R/DL\ndisk status:              complete\n");
        assert_eq!(
            (m.stav.as_str(), m.druh.as_str(), m.prepisovatelny),
            ("data", "DVD+R DL", false)
        );
        assert_eq!(
            citaj_minfo("cdrskin: SORRY : No media detected").stav,
            "ziadny"
        );
        assert_eq!(
            citaj_minfo("Mounted media type:       DVD-ROM\n").stav,
            "nepodporovany"
        );
    }

    /// Skutočný cdrskin s náhradnou mechanikou do súboru (stdio:) – obraz sa zapíše a overí.
    #[test]
    fn napalenie_obrazu_cez_cdrskin_do_suboru() {
        if program().is_none() {
            eprintln!("cdrskin nie je – preskakujem");
            return;
        }
        let d = std::env::temp_dir().join(format!("kometa-cdrskin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a.txt"), vec![b'k'; 300_000]).unwrap();
        let plan = super::super::iso::Plan::naplanuj(&[d.join("a.txt")], "Skuska");
        let iso = d.join("x.iso");
        plan.zapis(&mut std::fs::File::create(&iso).unwrap(), &mut |_| true)
            .unwrap();
        let fazy = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
        let f2 = fazy.clone();
        let p = Priebeh::new(Default::default(), move |f, _, _| {
            f2.lock().unwrap().push(f.to_string())
        });
        let ciel = d.join("disk.img");
        let v = VolbyZapisu {
            overit: true,
            ..Default::default()
        };
        let r = Cdrskin.napal_obraz(&format!("stdio:{}", ciel.display()), &iso, &v, &p);
        if let Err(e) = &r {
            if e.contains("allow_emulated_drives") || e.contains("UID is 0") {
                eprintln!("cdrskin nedovolí náhradnú mechaniku (root) – preskakujem");
                return;
            }
        }
        r.unwrap();
        let a = std::fs::read(&iso).unwrap();
        let b = std::fs::read(&ciel).unwrap();
        assert_eq!(&b[..a.len()], &a[..]);
        assert!(fazy.lock().unwrap().iter().any(|f| f == "overuje"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn priebeh_zo_vystupu() {
        assert_eq!(
            mb_zapisane("Track 01:  34 of 612 MB written (fifo 100%) [buf  99%]  15.9x."),
            Some((34.0, 612.0))
        );
        assert_eq!(percento("Blanking ( 12.3% done in 5 seconds )"), Some(12.3));
    }
}
