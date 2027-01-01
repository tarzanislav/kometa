//! Falošný prepis na skúšky bez modelov a internetu (len so zapnutou vlastnosťou `falosny`, vo vydaní
//! nie je). Súbor modelu je JSON:
//! `{"falosny":true, "useky":[[od,do]], "slova":[[od,do,"slovo"]], "bez_casov":false,
//!   "vymysli":[[od,do,"text"]], "spomal_ms":0, "padni_po":null}` – časy od začiatku zvuku v ms.

use crate::{citaj_okna, vypis, Prikaz, Slovo};
use serde::Deserialize;
use serde_json::json;
use std::path::Path;
use std::process::ExitCode;

#[derive(Deserialize)]
struct Falosny {
    #[allow(dead_code)]
    falosny: bool,
    #[serde(default)]
    useky: Vec<(i64, i64)>,
    #[serde(default)]
    slova: Vec<(i64, i64, String)>,
    #[serde(default)]
    bez_casov: bool,
    /// okno v tomto rozsahu dostane tento text (okno väčšie než rozsah nie)
    #[serde(default)]
    vymysli: Vec<(i64, i64, String)>,
    #[serde(default)]
    spomal_ms: u64,
    #[serde(default)]
    padni_po: Option<usize>,
}

fn nacitaj(p: &Path) -> Option<Falosny> {
    serde_json::from_slice(&std::fs::read(p).ok()?).ok()
}

pub fn skus(p: &Prikaz) -> Option<ExitCode> {
    match p {
        Prikaz::Info => None,
        Prikaz::Vad { zvuk, .. } => {
            // VAD je zabudovaný v Komete – náhradu povie súbor v premennej
            let f = nacitaj(Path::new(&std::env::var_os("KOMETA_REC_FALOSNY_VAD")?))?;
            std::fs::metadata(zvuk).ok()?;
            for (a, b) in f.useky {
                vypis(&json!({"od_ms": a, "do_ms": b})).ok()?;
            }
            Some(ExitCode::SUCCESS)
        }
        Prikaz::Prepis { model, okna, .. } => {
            let f = nacitaj(model)?;
            vypis(&json!({"typ": "model"})).ok()?;
            for (n, o) in citaj_okna(okna).ok()?.into_iter().enumerate() {
                if f.padni_po == Some(n) {
                    std::process::abort();
                }
                std::thread::sleep(std::time::Duration::from_millis(f.spomal_ms));
                let slova: Vec<Slovo> = f
                    .slova
                    .iter()
                    .filter(|s| (o.od_ms..o.do_ms).contains(&((s.0 + s.1) / 2)))
                    .map(|s| Slovo {
                        od_ms: s.0,
                        do_ms: s.1,
                        text: s.2.clone(),
                        istota: None,
                    })
                    .collect();
                let text = f
                    .vymysli
                    .iter()
                    .find(|v| v.0 <= o.od_ms && o.do_ms <= v.1)
                    .map(|v| v.2.clone())
                    .unwrap_or_else(|| {
                        let t: Vec<&str> = slova.iter().map(|s| s.text.as_str()).collect();
                        t.join(" ")
                    });
                let slova = if f.bez_casov { vec![] } else { slova };
                vypis(&json!({
                    "typ": "okno", "id": o.id, "od_ms": o.od_ms, "do_ms": o.do_ms,
                    "text": text, "slova": slova, "vypocet_ms": f.spomal_ms,
                }))
                .ok()?;
            }
            Some(ExitCode::SUCCESS)
        }
    }
}
