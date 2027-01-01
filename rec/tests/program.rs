//! Skúšky hotového programu – bez internetu. Model Silero VAD (MIT, 885 kB) je v `rec/testdata`.

use serde_json::Value;
use std::path::PathBuf;
use std::process::{Command, Output};

fn spusti(a: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kometa-rec"))
        .args(a)
        .output()
        .expect("spustenie kometa-rec")
}

fn vad_model() -> String {
    format!(
        "{}/testdata/ggml-silero-v6.2.0.bin",
        env!("CARGO_MANIFEST_DIR")
    )
}

struct Docasny(PathBuf);
impl Docasny {
    fn novy(meno: &str, d: &[u8]) -> Self {
        let p = std::env::temp_dir().join(format!("kometa_rec_{}_{meno}", std::process::id()));
        std::fs::write(&p, d).unwrap();
        Self(p)
    }
    fn cesta(&self) -> &str {
        self.0.to_str().unwrap()
    }
}
impl Drop for Docasny {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn info_povie_verziu_a_procesor() {
    let o = spusti(&["info"]);
    assert!(o.status.success());
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["verzia"], env!("CARGO_PKG_VERSION"));
    assert_eq!(v["pojde"], true);
}

#[test]
fn v_tichu_a_tone_nie_je_rec() {
    // 70 s (viac než jeden kus VAD): ticho a potom akord
    let mut d = vec![];
    for i in 0..70 * 16_000u32 {
        let t = f64::from(i) / 16_000.0;
        let x = if t < 35.0 {
            0.0
        } else {
            [220.0, 277.0, 330.0]
                .iter()
                .map(|f| (t * f * std::f64::consts::TAU).sin())
                .sum::<f64>()
                * 4000.0
        };
        d.extend((x as i16).to_le_bytes());
    }
    let z = Docasny::novy("ticho", &d);
    let o = spusti(&["vad", "--model", &vad_model(), "--zvuk", z.cesta()]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8_lossy(&o.stdout), "");
}

#[test]
fn zly_vstup_je_veta_nie_pad() {
    let z = Docasny::novy("zvuk", &[0; 3200]);
    let zly = Docasny::novy("model", b"toto nie je model");
    let okna = Docasny::novy("okna", b"{\"od_ms\":0,\"do_ms\":100}\n");
    let zle_okna = Docasny::novy("zle_okna", b"{\"od_ms\":500,\"do_ms\":100}\n");
    let prepis = |m: &str, o: &str| {
        spusti(&[
            "prepis",
            "--model",
            m,
            "--zvuk",
            z.cesta(),
            "--jazyk",
            "cs",
            "--okna",
            o,
        ])
    };
    for (o, veta) in [
        (prepis(zly.cesta(), okna.cesta()), "sa nedá načítať"),
        (prepis("/nie/je.gguf", okna.cesta()), "sa nedá načítať"),
        (prepis(&vad_model(), okna.cesta()), "nie je na prepis"),
        (prepis(zly.cesta(), zle_okna.cesta()), "zlý rozsah"),
    ] {
        assert_eq!(o.status.code(), Some(1));
        let e = String::from_utf8_lossy(&o.stderr);
        assert!(e.contains(veta), "{e}");
    }
}
