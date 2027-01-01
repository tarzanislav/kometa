//! Spúšťanie pomocníka `kometa-rec`: nájdenie programu, kontrola procesora, riadky JSON, zrušenie.

use super::slova::Slovo;
use crate::chyba::{Chyba, Vysledok};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio_util::sync::CancellationToken;

pub struct Pomocnik {
    program: PathBuf,
    vlakna: usize,
}

/// Prepis jedného okna.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Prepis {
    #[serde(rename = "od_ms")]
    pub od: i64,
    #[serde(rename = "do_ms")]
    pub do_: i64,
    pub text: String,
    #[serde(default)]
    pub slova: Vec<Slovo>,
}

#[derive(Deserialize)]
struct Info {
    pojde: bool,
    #[serde(default)]
    verzia: String,
    #[serde(default)]
    veta: String,
}

/// Meno programu pre tento systém.
fn meno() -> &'static str {
    if cfg!(windows) {
        "kometa-rec.exe"
    } else {
        "kometa-rec"
    }
}

/// Presné meno pomocníka vo vydaní tejto verzie pre tento systém (ako v `balicky.yml`).
fn meno_vydania() -> String {
    let system = if cfg!(windows) {
        "windows-x64.exe"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux-x86_64"
    };
    format!("kometa-rec-{}-{system}", crate::VERZIA)
}

impl Pomocnik {
    /// Nájde program vedľa Komety alebo v `~/.kometa/rec` – len pod presným menom.
    pub fn najdi(vlakna: usize) -> Vysledok<Self> {
        let vedla = std::env::current_exe()
            .ok()
            .and_then(|p| Some(p.parent()?.to_path_buf()));
        let program = crate::skusky::premenna!("KOMETA_REC")
            .map(PathBuf::from)
            .into_iter()
            .chain(
                vedla
                    .iter()
                    .flat_map(|d| [d.join(meno()), d.join(meno_vydania())]),
            )
            .chain([super::koren().join(meno())])
            .find(|p| p.is_file())
            .ok_or_else(|| {
                Chyba::Ine(format!(
                    "Chýba pomocný program {} (v aplikácii Kometa je). K programu noGUI stiahni z vydania súbor {} a daj ho do toho istého priečinka ako program kometa.",
                    meno(),
                    meno_vydania()
                ))
            })?;
        Ok(Self { program, vlakna })
    }

    fn prikaz(&self) -> tokio::process::Command {
        let mut c = tokio::process::Command::new(&self.program);
        // bez okna konzoly a s nižšou prednosťou – počítač ostane použiteľný
        #[cfg(windows)]
        c.creation_flags(0x0800_0000 | 0x0000_4000);
        c.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        c
    }

    /// Overí, že pomocník je z tejto verzie a na tomto počítači pôjde (AVX2).
    pub async fn over(&self) -> Vysledok<()> {
        let o = self.prikaz().arg("info").output().await.map_err(|e| {
            let rada = if e.kind() == std::io::ErrorKind::PermissionDenied && cfg!(unix) {
                " – povoľ jeho spustenie (chmod +x)"
            } else {
                ""
            };
            Chyba::Ine(format!(
                "Pomocný program {} sa nespustil: {e}{rada}",
                self.program.display()
            ))
        })?;
        let i: Info = serde_json::from_slice(&o.stdout).map_err(|_| {
            Chyba::Ine(format!(
                "Pomocný program {} nefunguje.",
                self.program.display()
            ))
        })?;
        if i.verzia != crate::VERZIA {
            return Err(Chyba::Ine(format!(
                "Pomocný program {} je z inej verzie Komety ({}), treba {}. Stiahni ho z toho istého vydania ako Kometu.",
                self.program.display(),
                if i.verzia.is_empty() { "neznámej" } else { &i.verzia },
                crate::VERZIA
            )));
        }
        if i.pojde {
            Ok(())
        } else {
            Err(Chyba::Ine(i.veta))
        }
    }

    /// Spustí príkaz a podá volajúcemu každý riadok JSON hneď, ako príde.
    async fn riadky(
        &self,
        argumenty: &[&std::ffi::OsStr],
        mb: u32,
        zrus: &CancellationToken,
        mut kazdy: impl FnMut(&str) -> Vysledok<()>,
    ) -> Vysledok<()> {
        let mut p = self
            .prikaz()
            .args(argumenty)
            // otvorený vstup = Kometa žije; keď zanikne, pomocník skončí s ňou
            .stdin(Stdio::piped())
            .env("KOMETA_REC_STRAZ", "1")
            .spawn()
            .map_err(|e| Chyba::Ine(format!("Pomocný program sa nespustil: {e}")))?;
        let _drzi = p.stdin.take();
        let mut out = BufReader::new(p.stdout.take().expect("stdout")).lines();
        let mut err = p.stderr.take().expect("stderr");
        let chyba = tokio::spawn(async move {
            let mut s = Vec::new();
            let _ = (&mut err).take(64 * 1024).read_to_end(&mut s).await;
            // zvyšok sa dočíta, aby sa program nezasekol
            let _ = tokio::io::copy(&mut err, &mut tokio::io::sink()).await;
            String::from_utf8_lossy(&s).trim().to_string()
        });
        loop {
            let r = tokio::select! {
                r = out.next_line() => r?,
                _ = zrus.cancelled() => {
                    let _ = p.kill().await;
                    return Err(Chyba::Pauza);
                }
            };
            match r {
                Some(r) => kazdy(&r)?,
                None => break,
            }
        }
        let stav = p.wait().await?;
        let veta = chyba.await.unwrap_or_default();
        if stav.success() {
            return Ok(());
        }
        if stav.code().is_some_and(|k| k == 1 || k == 3) && !veta.is_empty() {
            return Err(Chyba::Ine(veta));
        }
        Err(Chyba::Ine(format!(
            "Pomocný program na prepis nečakane skončil ({stav}). Najčastejšie chýba voľná pamäť – tento model jej potrebuje asi {:.1} GB. Zatvor iné programy alebo použi --rezim rychly; prepis bude pokračovať tam, kde skončil.",
            f64::from(mb) * 1.3 / 1000.0 + 0.3
        )))
    }

    /// Úseky reči (ms).
    pub async fn vad(
        &self,
        model: &Path,
        zvuk: &Path,
        zrus: &CancellationToken,
    ) -> Vysledok<Vec<(i64, i64)>> {
        #[derive(Deserialize)]
        struct U {
            od_ms: i64,
            do_ms: i64,
        }
        let mut out = vec![];
        let a = ["vad", "--model"].map(std::ffi::OsStr::new);
        self.riadky(
            &[
                a[0],
                a[1],
                model.as_os_str(),
                "--zvuk".as_ref(),
                zvuk.as_os_str(),
            ],
            100,
            zrus,
            |r| {
                let u: U = serde_json::from_str(r).map_err(zly_vystup)?;
                out.push((u.od_ms, u.do_ms));
                Ok(())
            },
        )
        .await?;
        Ok(out)
    }

    /// Prepíše okná; `hotove(index, prepis)` po každom.
    #[allow(clippy::too_many_arguments)]
    pub async fn prepis(
        &self,
        model: &Path,
        mb: u32,
        zvuk: &Path,
        jazyk: &str,
        okna: &[(usize, i64, i64)],
        zoznam: &Path,
        zrus: &CancellationToken,
        mut hotove: impl FnMut(usize, Prepis) -> Vysledok<()>,
    ) -> Vysledok<()> {
        if okna.is_empty() {
            return Ok(());
        }
        let t: String = okna
            .iter()
            .map(|(i, od, do_)| format!("{{\"id\":\"{i}\",\"od_ms\":{od},\"do_ms\":{do_}}}\n"))
            .collect();
        tokio::fs::write(zoznam, t).await?;
        #[derive(Deserialize)]
        struct R {
            typ: String,
            #[serde(default)]
            id: String,
            #[serde(flatten)]
            prepis: Option<Prepis>,
        }
        let vlakna = self.vlakna.to_string();
        let mut prislo = 0;
        let a: Vec<&std::ffi::OsStr> = vec![
            "prepis".as_ref(),
            "--model".as_ref(),
            model.as_os_str(),
            "--zvuk".as_ref(),
            zvuk.as_os_str(),
            "--jazyk".as_ref(),
            jazyk.as_ref(),
            "--okna".as_ref(),
            zoznam.as_os_str(),
            "--vlakna".as_ref(),
            vlakna.as_ref(),
        ];
        let v = self
            .riadky(&a, mb, zrus, |r| {
                let r: R = serde_json::from_str(r).map_err(zly_vystup)?;
                // chyba okna nesie, čo sa stihlo – posúdi sa ako každý iný prepis
                if r.typ == "okno" || r.typ == "chyba_okna" {
                    let i = r.id.parse().map_err(|_| zly_vystup("id"))?;
                    prislo += 1;
                    hotove(i, r.prepis.unwrap_or_default())?;
                }
                Ok(())
            })
            .await;
        let _ = tokio::fs::remove_file(zoznam).await;
        v?;
        if prislo != okna.len() {
            return Err(Chyba::Ine(
                "Pomocný program neprepísal všetky časti zvuku.".into(),
            ));
        }
        Ok(())
    }
}

fn zly_vystup(e: impl std::fmt::Display) -> Chyba {
    // obsah riadka sa do hlášky nedáva – je v ňom prepis
    Chyba::Ine(format!(
        "Pomocný program poslal nečitateľný výsledok ({e})."
    ))
}
