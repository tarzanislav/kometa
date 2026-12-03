//! Zvukové CD: skladby po prevode (WAV 16 bit / 44,1 kHz / stereo) → surový zvuk po celých
//! sektoroch, rozloženie disku (Disc-At-Once) a súbor CUE/BIN pre zapisovače, ktoré ho chcú.
//!
//! - pred prvou skladbou je povinná 2 s medzera (zapíše ju mechanika sama);
//! - medzi skladbami 2 s ticha (bežné CD) alebo nič (živý koncert, mix);
//! - každá skladba sa doplní tichom na celé sektory (1/75 s) a má aspoň 4 s (Red Book);
//! - najviac 99 skladieb.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Sektor zvukového CD (bajtov).
pub const SEKTOR: u64 = 2352;
/// Sektorov za sekundu.
pub const ZA_SEKUNDU: u32 = 75;
/// Medzera 2 s (sektorov).
pub const MEDZERA: u32 = 150;
/// Najkratšia skladba (4 s).
pub const NAJKRATSIA: u32 = 4 * ZA_SEKUNDU;
pub const NAJVIAC_SKLADIEB: usize = 99;

/// Skladba pripravená na zápis.
#[derive(Debug, Clone)]
pub struct Stopa {
    /// surový zvuk (16 bit, little-endian, stereo) – celé sektory
    pub pcm: PathBuf,
    pub sektorov: u32,
    pub nazov: String,
    pub interpret: String,
}

/// Celé CD pripravené na zápis.
#[derive(Debug, Clone, Default)]
pub struct PripraveneCd {
    pub stopy: Vec<Stopa>,
    /// 2 s ticha medzi skladbami
    pub medzery: bool,
    /// zapísať názvy (CD-Text)
    pub cdtext: bool,
    pub album: String,
    pub interpret: String,
}

impl PripraveneCd {
    /// Medzera pred skladbou `i` (od 0) – pred prvou ju dáva mechanika, tu sa nepočíta.
    pub fn medzera_pred(&self, i: usize) -> u32 {
        if i > 0 && self.medzery {
            MEDZERA
        } else {
            0
        }
    }

    /// Sektorov programu (bez úvodnej 2 s medzery).
    pub fn sektorov(&self) -> u64 {
        self.stopy
            .iter()
            .enumerate()
            .map(|(i, s)| (s.sektorov + self.medzera_pred(i)) as u64)
            .sum()
    }

    /// Začiatky skladieb (LBA indexu 1), ako ich ukáže obsah disku.
    pub fn zaciatky(&self) -> Vec<u32> {
        let mut z = vec![];
        let mut lba = 0u32;
        for (i, s) in self.stopy.iter().enumerate() {
            lba += self.medzera_pred(i);
            z.push(lba);
            lba += s.sektorov;
        }
        z
    }
}

/// Dĺžka pre človeka z počtu sektorov.
pub fn cas(sektorov: u64) -> String {
    let s = sektorov / ZA_SEKUNDU as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// MSF pre CUE („mm:ss:ff“).
fn msf(sektorov: u64) -> String {
    let f = sektorov % ZA_SEKUNDU as u64;
    let s = sektorov / ZA_SEKUNDU as u64;
    format!("{:02}:{:02}:{:02}", s / 60, s % 60, f)
}

/// Text pre CD-Text v CUE: bez diakritiky (CD-Text slovenské písmená nemá), bez úvodzoviek,
/// najviac 80 znakov.
pub fn text_cd(t: &str) -> String {
    super::super::nazvy::bez_diakritiky(t)
        .chars()
        .filter(|c| c.is_ascii() && !c.is_ascii_control())
        .map(|c| if c == '"' { '\'' } else { c })
        .take(80)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Údaje zvuku vo WAV: (začiatok, bajtov). Zvuk musí byť 16 bit, 44,1 kHz, stereo.
fn data_wav(f: &mut std::fs::File) -> Result<(u64, u64), String> {
    let dlzka = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut h = [0u8; 12];
    f.read_exact(&mut h)
        .map_err(|_| "Prevedená skladba nie je WAV.".to_string())?;
    if &h[..4] != b"RIFF" || &h[8..12] != b"WAVE" {
        return Err("Prevedená skladba nie je WAV.".into());
    }
    let mut format_ok = false;
    let mut pos = 12u64;
    loop {
        let mut c = [0u8; 8];
        f.seek(SeekFrom::Start(pos)).map_err(|e| e.to_string())?;
        if f.read_exact(&mut c).is_err() {
            return Err("Vo WAV chýba zvuk.".into());
        }
        let n = u32::from_le_bytes([c[4], c[5], c[6], c[7]]) as u64;
        match &c[..4] {
            b"fmt " => {
                let mut fm = [0u8; 16];
                f.read_exact(&mut fm).map_err(|e| e.to_string())?;
                let tag = u16::from_le_bytes([fm[0], fm[1]]);
                let kanaly = u16::from_le_bytes([fm[2], fm[3]]);
                let frekv = u32::from_le_bytes([fm[4], fm[5], fm[6], fm[7]]);
                let bity = u16::from_le_bytes([fm[14], fm[15]]);
                format_ok =
                    (tag == 1 || tag == 0xFFFE) && kanaly == 2 && frekv == 44_100 && bity == 16;
                if !format_ok {
                    return Err(format!(
                        "Prevedená skladba má zlý formát ({kanaly} kanály, {frekv} Hz, {bity} bit) – \
                         CD potrebuje stereo, 44,1 kHz a 16 bitov."
                    ));
                }
            }
            b"data" => {
                if !format_ok {
                    return Err("Vo WAV chýba popis formátu.".into());
                }
                let zac = pos + 8;
                // FFmpeg pri prúdení môže nechať dĺžku 0 alebo 0xFFFFFFFF
                let n = if n == 0 || n == u32::MAX as u64 || zac + n > dlzka {
                    dlzka.saturating_sub(zac)
                } else {
                    n
                };
                return Ok((zac, n & !3));
            }
            _ => {}
        }
        pos += 8 + n + n % 2;
        if pos >= dlzka {
            return Err("Vo WAV chýba zvuk.".into());
        }
    }
}

/// Z WAV urobí surový zvuk po celých sektoroch (doplní tichom, najmenej 4 s). Vráti počet sektorov.
pub fn wav_na_pcm(wav: &Path, pcm: &Path) -> Result<u32, String> {
    let mut f = std::fs::File::open(wav).map_err(|e| format!("Prevedená skladba chýba ({e})."))?;
    let (zac, n) = data_wav(&mut f)?;
    f.seek(SeekFrom::Start(zac)).map_err(|e| e.to_string())?;
    let mut o = std::io::BufWriter::new(
        std::fs::File::create(pcm).map_err(|e| format!("Dočasný súbor sa nedá vytvoriť ({e})."))?,
    );
    let skopirovane = std::io::copy(&mut (&mut f).take(n), &mut o).map_err(|e| e.to_string())?;
    let sektorov = (skopirovane.div_ceil(SEKTOR) as u32).max(NAJKRATSIA);
    let doplnok = sektorov as u64 * SEKTOR - skopirovane;
    std::io::copy(&mut std::io::repeat(0).take(doplnok), &mut o).map_err(|e| e.to_string())?;
    o.flush().map_err(|e| e.to_string())?;
    Ok(sektorov)
}

/// CUE + jeden BIN (zvuk little-endian, medzery ako ticho v indexe 00). Surové súbory skladieb
/// sa po pripojení zmažú, aby sa nezaberalo dvakrát toľko miesta.
pub fn cue_bin(cd: &PripraveneCd, priecinok: &Path, zmazat_pcm: bool) -> Result<PathBuf, String> {
    let bin = priecinok.join("cd.bin");
    let cue = priecinok.join("cd.cue");
    let chyba = |e: std::io::Error| format!("Obraz CD sa nedá zapísať ({e}).");
    let mut o = std::io::BufWriter::new(std::fs::File::create(&bin).map_err(chyba)?);
    let mut t = String::from("REM Kometa – zvukové CD\n");
    if cd.cdtext {
        if !cd.interpret.trim().is_empty() {
            t.push_str(&format!("PERFORMER \"{}\"\n", text_cd(&cd.interpret)));
        }
        if !cd.album.trim().is_empty() {
            t.push_str(&format!("TITLE \"{}\"\n", text_cd(&cd.album)));
        }
    }
    t.push_str("FILE \"cd.bin\" BINARY\n");
    let mut lba = 0u64;
    for (i, s) in cd.stopy.iter().enumerate() {
        t.push_str(&format!("  TRACK {:02} AUDIO\n", i + 1));
        if cd.cdtext {
            if !s.nazov.trim().is_empty() {
                t.push_str(&format!("    TITLE \"{}\"\n", text_cd(&s.nazov)));
            }
            if !s.interpret.trim().is_empty() {
                t.push_str(&format!("    PERFORMER \"{}\"\n", text_cd(&s.interpret)));
            }
        }
        let medzera = cd.medzera_pred(i) as u64;
        if medzera > 0 {
            t.push_str(&format!("    INDEX 00 {}\n", msf(lba)));
            std::io::copy(&mut std::io::repeat(0).take(medzera * SEKTOR), &mut o).map_err(chyba)?;
            lba += medzera;
        }
        t.push_str(&format!("    INDEX 01 {}\n", msf(lba)));
        let mut f = std::fs::File::open(&s.pcm).map_err(chyba)?;
        let n = std::io::copy(&mut f, &mut o).map_err(chyba)?;
        if n != s.sektorov as u64 * SEKTOR {
            return Err("Pripravená skladba má inú dĺžku, ako sa čakalo.".into());
        }
        lba += s.sektorov as u64;
        drop(f);
        if zmazat_pcm {
            let _ = std::fs::remove_file(&s.pcm);
        }
    }
    o.flush().map_err(chyba)?;
    std::fs::write(&cue, t).map_err(chyba)?;
    Ok(cue)
}

/// Prečíta CUE (pre skúšky a overenie): (číslo skladby, začiatok INDEX 01 v sektoroch, TITLE).
pub fn citaj_cue(cue: &str) -> Vec<(u32, u64, String)> {
    let mut out: Vec<(u32, u64, String)> = vec![];
    for r in cue.lines().map(str::trim) {
        if let Some(c) = r.strip_prefix("TRACK ") {
            let n = c
                .split_whitespace()
                .next()
                .and_then(|x| x.parse().ok())
                .unwrap_or(0);
            out.push((n, 0, String::new()));
        } else if let Some(t) = r.strip_prefix("TITLE ") {
            if let Some(x) = out.last_mut() {
                x.2 = t.trim_matches('"').to_string();
            }
        } else if let Some(i) = r.strip_prefix("INDEX 01 ") {
            let c: Vec<u64> = i.split(':').filter_map(|x| x.parse().ok()).collect();
            if let (Some(x), [m, s, f]) = (out.last_mut(), c.as_slice()) {
                x.1 = (m * 60 + s) * ZA_SEKUNDU as u64 + f;
            }
        }
    }
    out
}

#[cfg(test)]
mod skusky {
    use super::*;

    fn docasny(meno: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("kometa-zcd-{meno}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn wav(p: &Path, vzoriek: u32, kanaly: u16, frekv: u32) {
        let data = vzoriek * kanaly as u32 * 2;
        let mut h = vec![];
        h.extend_from_slice(b"RIFF");
        h.extend_from_slice(&(36 + data + 12).to_le_bytes());
        h.extend_from_slice(b"WAVE");
        // iný blok pred fmt (FFmpeg niekedy pridá LIST)
        h.extend_from_slice(b"LIST");
        h.extend_from_slice(&4u32.to_le_bytes());
        h.extend_from_slice(b"INFO");
        h.extend_from_slice(b"fmt ");
        h.extend_from_slice(&16u32.to_le_bytes());
        h.extend_from_slice(&1u16.to_le_bytes());
        h.extend_from_slice(&kanaly.to_le_bytes());
        h.extend_from_slice(&frekv.to_le_bytes());
        h.extend_from_slice(&(frekv * kanaly as u32 * 2).to_le_bytes());
        h.extend_from_slice(&(kanaly * 2).to_le_bytes());
        h.extend_from_slice(&16u16.to_le_bytes());
        h.extend_from_slice(b"data");
        h.extend_from_slice(&data.to_le_bytes());
        h.extend((0..data).map(|i| (i % 251) as u8));
        std::fs::write(p, h).unwrap();
    }

    #[test]
    fn wav_na_cele_sektory_a_najmenej_4_s() {
        let d = docasny("pcm");
        wav(&d.join("a.wav"), 44_100 * 10 + 100, 2, 44_100);
        let n = wav_na_pcm(&d.join("a.wav"), &d.join("a.pcm")).unwrap();
        assert_eq!(n, 751, "10 s + 100 vzoriek = 750 sektorov a kúsok");
        let pcm = std::fs::read(d.join("a.pcm")).unwrap();
        assert_eq!(pcm.len() as u64, 751 * SEKTOR);
        assert_eq!(pcm[1], 1);
        assert!(
            pcm[(44_100 * 10 + 100) * 4..].iter().all(|&b| b == 0),
            "doplnené tichom"
        );
        wav(&d.join("b.wav"), 44_100, 2, 44_100);
        assert_eq!(
            wav_na_pcm(&d.join("b.wav"), &d.join("b.pcm")).unwrap(),
            NAJKRATSIA
        );
        wav(&d.join("c.wav"), 44_100, 1, 44_100);
        assert!(wav_na_pcm(&d.join("c.wav"), &d.join("c.pcm"))
            .unwrap_err()
            .contains("stereo"));
        wav(&d.join("e.wav"), 48_000, 2, 48_000);
        assert!(wav_na_pcm(&d.join("e.wav"), &d.join("e.pcm"))
            .unwrap_err()
            .contains("44,1 kHz"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn cue_s_medzerami_a_bez_nich() {
        for medzery in [true, false] {
            let d = docasny(if medzery { "cue1" } else { "cue0" });
            let mut cd = PripraveneCd {
                medzery,
                cdtext: true,
                album: "Nočná obloha".into(),
                interpret: "Zlatá \"Kométa\"".into(),
                ..Default::default()
            };
            for (i, s) in [300u32, 451, 302].into_iter().enumerate() {
                let p = d.join(format!("{i}.pcm"));
                std::fs::write(&p, vec![i as u8 + 1; (s as u64 * SEKTOR) as usize]).unwrap();
                cd.stopy.push(Stopa {
                    pcm: p,
                    sektorov: s,
                    nazov: format!("Ťažká {i}"),
                    interpret: String::new(),
                });
            }
            let cue = cue_bin(&cd, &d, true).unwrap();
            let t = std::fs::read_to_string(&cue).unwrap();
            let skladby = citaj_cue(&t);
            let zac: Vec<u64> = skladby.iter().map(|x| x.1).collect();
            let ocakavane: Vec<u64> = cd.zaciatky().iter().map(|&x| x as u64).collect();
            assert_eq!(zac, ocakavane);
            if medzery {
                assert_eq!(ocakavane, vec![0, 450, 1051]);
                assert!(
                    t.contains("INDEX 00 00:04:00") && t.contains("INDEX 01 00:06:00"),
                    "{t}"
                );
            } else {
                assert_eq!(ocakavane, vec![0, 300, 751]);
                assert!(!t.contains("INDEX 00"));
            }
            assert!(
                t.contains("PERFORMER \"Zlata 'Kometa'\"") && t.contains("TITLE \"Nocna obloha\""),
                "{t}"
            );
            assert_eq!(skladby[1].2, "Tazka 1");
            let bin = std::fs::read(d.join("cd.bin")).unwrap();
            assert_eq!(bin.len() as u64, cd.sektorov() * SEKTOR);
            let z1 = (ocakavane[1] * SEKTOR) as usize;
            assert_eq!(bin[z1], 2);
            assert_eq!(bin[z1 - 1], if medzery { 0 } else { 1 });
            assert!(!d.join("0.pcm").exists(), "surové súbory sa zmazali");
            let _ = std::fs::remove_dir_all(&d);
        }
    }
}
