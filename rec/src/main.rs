//! `kometa-rec` – pomocník Komety na prepis reči (titulky z dabingu).
//!
//! Beží ako samostatný program: pád knižnice ani jej pamäť neohrozia Kometu a zrušenie je ukončenie
//! procesu. Nemá žiadny sieťový kód – zvuk ani prepis počítač neopustia. Výpočty robí knižnica
//! [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) (MIT, nad ggml), len na procesore.
//!
//! Zvuk na vstupe sú surové vzorky s16le, 16 kHz, mono. Výstup sú riadky JSON, každý hneď, ako je
//! hotový (volajúci ich priebežne ukladá, aby sa po prerušení dalo pokračovať):
//! - `info`   – verzie a či procesor stačí,
//! - `vad`    – `{"od_ms","do_ms"}` pre každý úsek reči,
//! - `prepis` – `{"typ":"model",…}` a potom pre každé okno `{"typ":"okno",…}` alebo
//!   `{"typ":"chyba_okna",…}`; časy sú od začiatku celého zvuku.
//!
//! Návratový kód: 0 hotovo, 1 chyba (veta na stderr), 3 procesor nestačí.

#[cfg(feature = "falosny")]
mod falosny;
mod procesor;
mod zvuk;

use clap::{Parser, Subcommand};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;
use transcribe_cpp::{
    Backend, Model, ModelOptions, RunOptions, SessionOptions, VadOptions, VadSessionOptions,
};
use zvuk::{na_ms, na_vzorky, Zvuk};

#[derive(Parser)]
#[command(
    name = "kometa-rec",
    version,
    about = "Kometa – prepis reči (pomocný program)"
)]
struct Argumenty {
    #[command(subcommand)]
    prikaz: Prikaz,
}

#[derive(Subcommand)]
enum Prikaz {
    /// Verzie a či na tomto počítači prepis pôjde
    Info,
    /// Nájde v zvuku úseky s rečou
    Vad {
        /// model Silero VAD
        #[arg(long)]
        model: PathBuf,
        /// zvuk: s16le, 16 kHz, mono
        #[arg(long)]
        zvuk: PathBuf,
        /// najdlhší úsek v milisekundách (dlhší sa rozdelí v najtichšom mieste)
        #[arg(long, default_value_t = 28_000)]
        najviac_ms: i32,
    },
    /// Prepíše okná zvuku na text
    Prepis {
        /// model (GGUF)
        #[arg(long)]
        model: PathBuf,
        /// zvuk: s16le, 16 kHz, mono
        #[arg(long)]
        zvuk: PathBuf,
        /// jazyk reči, napr. cs alebo sk
        #[arg(long)]
        jazyk: String,
        /// okná: riadky JSON {"id","od_ms","do_ms"}
        #[arg(long)]
        okna: PathBuf,
        /// vlákna (0 = podľa počítača)
        #[arg(long, default_value_t = 0)]
        vlakna: i32,
    },
}

#[derive(Debug, Serialize, Deserialize)]
struct Okno {
    #[serde(default)]
    id: String,
    od_ms: i64,
    do_ms: i64,
}

#[derive(Debug, Serialize, PartialEq)]
struct Slovo {
    od_ms: i64,
    do_ms: i64,
    text: String,
    /// najnižšia istota časti slova (0–1), keď ju model dáva
    #[serde(skip_serializing_if = "Option::is_none")]
    istota: Option<f32>,
}

type Vysledok<T> = Result<T, String>;

fn vypis(v: &impl Serialize) -> Vysledok<()> {
    let mut o = std::io::stdout().lock();
    serde_json::to_writer(&mut o, v).map_err(|e| e.to_string())?;
    writeln!(o)
        .and_then(|()| o.flush())
        .map_err(|e| e.to_string())
}

fn otvor_model(cesta: &Path) -> Vysledok<Model> {
    let m = ModelOptions {
        backend: Backend::Cpu,
        ..Default::default()
    };
    Model::load_with(cesta, &m)
        .map_err(|e| format!("Model {} sa nedá načítať: {e}", cesta.display()))
}

fn otvor_zvuk(cesta: &Path) -> Vysledok<Zvuk> {
    Zvuk::otvor(cesta).map_err(|e| format!("Zvuk {} sa nedá otvoriť: {e}", cesta.display()))
}

fn citaj_okna(cesta: &Path) -> Vysledok<Vec<Okno>> {
    let f = std::fs::File::open(cesta)
        .map_err(|e| format!("Zoznam okien {} sa nedá otvoriť: {e}", cesta.display()))?;
    let mut out = vec![];
    for (i, r) in std::io::BufReader::new(f).lines().enumerate() {
        let r = r.map_err(|e| e.to_string())?;
        if r.trim().is_empty() {
            continue;
        }
        let o: Okno = serde_json::from_str(&r).map_err(|e| format!("Okno {}: {e}", i + 1))?;
        if o.od_ms < 0 || o.do_ms <= o.od_ms {
            return Err(format!(
                "Okno {}: zlý rozsah {}–{} ms",
                i + 1,
                o.od_ms,
                o.do_ms
            ));
        }
        out.push(o);
    }
    Ok(out)
}

/// Po koľkých vzorkách sa zvuk posiela do VAD (minúta) – film nie je celý v pamäti.
const KUS_VAD: u64 = 60 * zvuk::FREKVENCIA;

fn vad(model: &Path, cesta: &Path, najviac_ms: i32) -> Vysledok<()> {
    let m = otvor_model(model)?;
    let mut z = otvor_zvuk(cesta)?;
    let mut s = m
        .vad_session_with(&VadSessionOptions { n_threads: 1 })
        .map_err(|e| format!("Model {} nie je na hľadanie reči: {e}", model.display()))?;
    let volby = VadOptions {
        min_silence_ms: 300,
        speech_pad_ms: 200,
        max_speech_ms: najviac_ms,
        ..Default::default()
    };
    // kusy na seba nadväzujú: úsek, ktorý siaha po koniec kusa, sa dopočíta s ďalším
    let mut od = 0;
    while od < z.vzoriek() {
        let koniec = (od + KUS_VAD).min(z.vzoriek());
        let posledny = koniec == z.vzoriek();
        let pcm = z.citaj(od, koniec).map_err(|e| e.to_string())?;
        let useky = s.run(&pcm, &volby).map_err(|e| e.to_string())?.segments;
        let mut dalej = koniec;
        for u in &useky {
            let (a, b) = (od + u.start_sample as u64, od + u.end_sample as u64);
            if !posledny && a > od && b + zvuk::FREKVENCIA > koniec {
                dalej = a;
                break;
            }
            vypis(&json!({"od_ms": na_ms(a), "do_ms": na_ms(b)}))?;
        }
        od = dalej;
    }
    Ok(())
}

fn prepis(model: &Path, cesta: &Path, jazyk: &str, okna: &Path, vlakna: i32) -> Vysledok<()> {
    let okna = citaj_okna(okna)?;
    let mut z = otvor_zvuk(cesta)?;
    let t = Instant::now();
    let m = otvor_model(model)?;
    let schopnosti = m
        .capabilities()
        .map_err(|e| format!("Model {} nie je na prepis reči: {e}", model.display()))?;
    let mut s = m
        .session_with(&SessionOptions {
            n_threads: vlakna.max(0),
            ..Default::default()
        })
        .map_err(|e| format!("Model {} nie je na prepis reči: {e}", model.display()))?;
    vypis(&json!({
        "typ": "model", "druh": m.arch(), "variant": m.variant(), "vypocet": m.backend(),
        "casy": format!("{:?}", schopnosti.max_timestamp_kind).to_lowercase(),
        "nacitanie_ms": t.elapsed().as_millis() as u64,
    }))?;
    let volby = RunOptions {
        language: Some(jazyk.into()),
        ..Default::default()
    };
    for o in okna {
        let t = Instant::now();
        let pcm = z
            .citaj(na_vzorky(o.od_ms), na_vzorky(o.do_ms))
            .map_err(|e| format!("Čítanie zvuku: {e}"))?;
        // jedno zlé okno nesmie zahodiť celý film – chyba sa ohlási a pokračuje sa
        let (chyba, r) = match s.run(&pcm, &volby) {
            Ok(r) => (None, r),
            Err(e) => (
                Some(e.to_string()),
                e.partial().cloned().unwrap_or_default(),
            ),
        };
        let istota = |i: usize| {
            r.tokens
                .iter()
                .filter(|t| t.word_index == i as i32 && t.p.is_finite())
                .map(|t| t.p)
                .reduce(f32::min)
        };
        let slova: Vec<Slovo> = r
            .words
            .iter()
            .enumerate()
            .filter(|(_, w)| !w.text.trim().is_empty())
            .map(|(i, w)| Slovo {
                istota: istota(i),
                od_ms: o.od_ms + w.t0_ms,
                do_ms: o.od_ms + w.t1_ms,
                text: w.text.trim().into(),
            })
            .collect();
        let mut v = json!({
            "typ": "okno", "id": o.id, "od_ms": o.od_ms, "do_ms": o.do_ms,
            "text": r.text.trim(), "slova": slova, "vypocet_ms": t.elapsed().as_millis() as u64,
        });
        if let Some(e) = chyba {
            v["typ"] = "chyba_okna".into();
            v["chyba"] = e.into();
        }
        vypis(&v)?;
    }
    Ok(())
}

/// Skončí spolu s Kometou: tá drží jeho štandardný vstup otvorený, a keď zanikne (aj pádom), vstup sa
/// zavrie. Bez toho by po zatvorení Komety dorábal okno a inštalátor by ho nevedel nahradiť.
fn straz_rodica() {
    if std::env::var_os("KOMETA_REC_STRAZ").is_none() {
        return;
    }
    std::thread::spawn(|| {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        std::process::exit(4);
    });
}

fn main() -> ExitCode {
    let a = Argumenty::parse();
    let chyba = procesor::chyba();
    if let Prikaz::Info = a.prikaz {
        // bez volania knižnice: odpoveď musí prísť aj na procesore, ktorý nestačí
        let _ = vypis(&json!({
            "verzia": env!("CARGO_PKG_VERSION"), "pojde": chyba.is_empty(), "chyba": chyba,
            "veta": if chyba.is_empty() { String::new() } else { procesor::veta(&chyba) },
        }));
        return ExitCode::SUCCESS;
    }
    if !chyba.is_empty() {
        eprintln!("{}", procesor::veta(&chyba));
        return ExitCode::from(3);
    }
    straz_rodica();
    #[cfg(feature = "falosny")]
    if let Some(r) = falosny::skus(&a.prikaz) {
        return r;
    }
    transcribe_cpp::disable_logging();
    let r = match &a.prikaz {
        Prikaz::Info => Ok(()),
        Prikaz::Vad {
            model,
            zvuk,
            najviac_ms,
        } => vad(model, zvuk, *najviac_ms),
        Prikaz::Prepis {
            model,
            zvuk,
            jazyk,
            okna,
            vlakna,
        } => prepis(model, zvuk, jazyk, okna, *vlakna),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
