//! Skúšky kroku I2 – zhoda prekladu s IRIS 0.6.2 na bit: výpočtové jadrá (každá cesta, ktorá na
//! tomto procesore beží) proti `jadra-a.json` (IRIS s AVX2 + FMA) a `jadra-b.json` (IRIS s
//! `DOTNET_EnableAVX2=0`, ako IRIS -compat), logity, tokeny a skóre malých modelov proti
//! `preklady.json`, dávka = po jednom, 1 vlákno = N vlákien, trasa a príkaz `kometa preloz`.
//!
//! Čo nezávisí od knižnice libm (husté vrstvy, `Dot`, LayerNorm, e^x log-softmaxu), sa porovnáva na
//! bit všade. Čo volá `expf`, `log`, `sin`, `cos`, `pow` (softmax, log-softmax, pozície, a teda
//! logity a skóre modelu), na bit na Linuxe x64 (zlaté súbory vznikli tam, glibc); inde s
//! toleranciou 1e-5 – tokeny sa musia zhodovať všade.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::hladanie::{self, top};
use super::jadra::{self, exp_a, exp_b, Aritmetika, Cesta};
use super::matica::Matica;
use super::prekladac::{Balicky, Par, PrekladTrasou, Prekladac};
use super::prikaz::{self, VolbyPrekladu};
use super::Id;

fn data(nazov: &str) -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/preklad")).join(nazov)
}

fn json(nazov: &str) -> Value {
    serde_json::from_slice(&std::fs::read(data(nazov)).expect("zlatý súbor")).expect("JSON")
}

/// Zlatý súbor jadier pre aritmetiku cesty.
fn zlate_jadra(cesta: Cesta) -> Value {
    json(match cesta.aritmetika() {
        Aritmetika::A => "jadra-a.json",
        Aritmetika::B => "jadra-b.json",
    })
}

/// Na bit tam, kde vznikli zlaté súbory (Linux x64, glibc); inde iná libm → tolerancia.
const NA_BIT_AJ_LIBM: bool = cfg!(all(target_os = "linux", target_arch = "x86_64"));
const TOLERANCIA: f32 = 1e-5;

fn bity(hodnota: &Value) -> Vec<f32> {
    hodnota
        .as_array()
        .expect("pole")
        .iter()
        .map(|v| f32::from_bits(v.as_u64().expect("bity") as u32))
        .collect()
}

fn cisla(hodnota: &Value) -> Vec<Id> {
    hodnota
        .as_array()
        .expect("pole")
        .iter()
        .map(|v| v.as_u64().expect("id") as Id)
        .collect()
}

/// Celočíselný generátor ako v generátore (tie isté čísla v C# aj v Ruste, bez libm).
fn lcg(n: usize, seed: u32, mierka: f32) -> Vec<f32> {
    let mut s = seed;
    (0..n)
        .map(|_| {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((s >> 8) as i32 - (1 << 23)) as f32 / (1u32 << 23) as f32 * mierka
        })
        .collect()
}

fn matica(int8: bool, riadky: usize, stlpce: usize, seed: u32) -> Matica {
    if !int8 {
        return Matica::z_f32(lcg(riadky * stlpce, seed, 0.4), riadky, stlpce).expect("matica");
    }
    let mut s = seed;
    let hodnoty: Vec<i8> = (0..riadky * stlpce)
        .map(|_| {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (((s >> 8) % 255) as i32 - 127) as i8
        })
        .collect();
    let mierky = lcg(riadky, seed + 77, 0.01)
        .into_iter()
        .map(|v| v.abs() + 0.001)
        .collect();
    Matica::z_i8(hodnoty, mierky, riadky, stlpce).expect("matica")
}

/// Rozdiely na bit; `libm` = výsledok závisí od knižnice libm (inde než na Linuxe x64 tolerancia).
fn porovnaj(kde: &str, nase: &[f32], zlate: &[f32], libm: bool, chyby: &mut Vec<String>) {
    if nase.len() != zlate.len() {
        chyby.push(format!(
            "{kde}: {} hodnôt, čaká sa {}",
            nase.len(),
            zlate.len()
        ));
        return;
    }
    let rozdielne = nase
        .iter()
        .zip(zlate)
        .filter(|(a, b)| a.to_bits() != b.to_bits())
        .count();
    if rozdielne == 0 {
        return;
    }
    let najviac = nase
        .iter()
        .zip(zlate)
        .map(|(a, b)| match (a.is_nan(), b.is_nan()) {
            (true, true) => 0.0,
            (false, false) => (a - b).abs(),
            // NaN len na jednej strane (alebo nekonečno proti číslu) tolerancia neprepustí
            _ => f32::INFINITY,
        })
        .map(|r| if r.is_nan() { f32::INFINITY } else { r })
        .fold(0f32, f32::max);
    if !libm || NA_BIT_AJ_LIBM || najviac > TOLERANCIA {
        chyby.push(format!(
            "{kde}: {rozdielne} z {} hodnôt sa líši na bit (najviac o {najviac:e})",
            nase.len()
        ));
    }
}

#[test]
fn jadra_ako_v_iris() {
    let mut chyby = Vec::new();
    for cesta in Cesta::dostupne() {
        let z = zlate_jadra(cesta);
        let c = cesta.nazov();
        assert_eq!(
            z["info"]["aritmetika"].as_str(),
            Some(if cesta.aritmetika() == Aritmetika::A {
                "A"
            } else {
                "B"
            })
        );
        for p in z["linear"].as_array().expect("pole") {
            let (int8, vstupy, vystupy, n) = (
                p["int8"].as_bool().expect("int8"),
                p["vstupy"].as_u64().expect("vstupy") as usize,
                p["vystupy"].as_u64().expect("výstupy") as usize,
                p["n"].as_u64().expect("n") as usize,
            );
            let seed = p["seed"].as_u64().expect("seed") as u32;
            let m = matica(int8, vystupy, vstupy, seed);
            let x = lcg(n * vstupy, seed + 5000, 1.5);
            let b = p["bias"]
                .as_bool()
                .expect("bias")
                .then(|| lcg(vystupy, seed + 9000, 0.5));
            let mut y = vec![0f32; n * vystupy];
            m.linear(cesta, &x, n, b.as_deref(), &mut y);
            let kde = format!("{c}: linear int8 {int8} {vstupy}→{vystupy} n {n} seed {seed}");
            porovnaj(&kde, &y, &bity(&p["y"]), false, &mut chyby);
        }
        for p in z["dot"].as_array().expect("pole") {
            let n = p["dlzka"].as_u64().expect("dĺžka") as usize;
            let (a, b) = (lcg(n, 300 + n as u32, 2.0), lcg(n, 700 + n as u32, 2.0));
            let zlate = f32::from_bits(p["vysledok"].as_u64().expect("bity") as u32);
            porovnaj(
                &format!("{c}: dot {n}"),
                &[jadra::dot(cesta, &a, &b)],
                &[zlate],
                false,
                &mut chyby,
            );
        }
        for p in z["layer_norm"].as_array().expect("pole") {
            let sirka = p["sirka"].as_u64().expect("šírka") as usize;
            let eps = f32::from_bits(p["eps"].as_u64().expect("eps") as u32);
            let mut x = lcg(2 * sirka, 1100 + sirka as u32, 3.0);
            jadra::layer_norm(
                &mut x,
                2,
                sirka,
                &lcg(sirka, 1200, 1.0),
                &lcg(sirka, 1300, 0.1),
                eps,
            );
            porovnaj(
                &format!("{c}: layer_norm {sirka}"),
                &x,
                &bity(&p["y"]),
                false,
                &mut chyby,
            );
        }
        for (p, q) in z["softmax"]
            .as_array()
            .expect("pole")
            .iter()
            .zip(z["log_softmax"].as_array().expect("pole"))
        {
            let n = p["dlzka"].as_u64().expect("dĺžka") as usize;
            let mut x = lcg(n, 1500 + n as u32, 6.0);
            jadra::softmax(&mut x);
            porovnaj(
                &format!("{c}: softmax {n}"),
                &x,
                &bity(&p["y"]),
                true,
                &mut chyby,
            );
            let mut l = lcg(n, 1600 + n as u32, 12.0);
            let lse = jadra::log_sum_exp(cesta, &l);
            jadra::log_softmax(cesta, &mut l);
            porovnaj(
                &format!("{c}: log_softmax {n}"),
                &l,
                &bity(&q["y"]),
                true,
                &mut chyby,
            );
            let zlate: u64 = q["lse"].as_str().expect("lse").parse().expect("bity");
            let zlate = f64::from_bits(zlate);
            if lse.to_bits() != zlate.to_bits() && (NA_BIT_AJ_LIBM || (lse - zlate).abs() > 1e-9) {
                chyby.push(format!("{c}: log_sum_exp {n}: {lse} ≠ {zlate}"));
            }
        }
        let x = bity(&z["exp"]["x"]);
        let e: Vec<f32> = x
            .iter()
            .map(|&v| match cesta.aritmetika() {
                Aritmetika::A => exp_a(v),
                Aritmetika::B => exp_b(v),
            })
            .collect();
        porovnaj(
            &format!("{c}: e^x"),
            &e,
            &bity(&z["exp"]["y"]),
            false,
            &mut chyby,
        );
        let akt = bity(&z["aktivacie_x"]);
        let mut s = akt.clone();
        jadra::silu(&mut s);
        porovnaj(
            &format!("{c}: silu"),
            &s,
            &bity(&z["silu"]),
            true,
            &mut chyby,
        );
        let mut r = akt.clone();
        jadra::relu(&mut r);
        porovnaj(
            &format!("{c}: relu"),
            &r,
            &bity(&z["relu"]),
            false,
            &mut chyby,
        );
        porovnaj(
            &format!("{c}: pozície"),
            &jadra::pozicie(12, 44),
            &bity(&z["pozicie"]),
            true,
            &mut chyby,
        );
    }
    assert!(chyby.is_empty(), "{}", chyby.join("\n"));
}

fn prekladac(subor: &str, cesta: Cesta) -> Prekladac {
    let mut p = Prekladac::nacitaj(&data(subor)).expect("model");
    p.model_mut().nastav_cestu(cesta);
    p
}

/// Logity prvého kroku a kľúče krížovej pozornosti malých modelov (A: `preklady.json` a
/// `jadra-a.json`, B: `jadra-b.json`).
#[test]
fn logity_malych_modelov_ako_v_iris() {
    let mut chyby = Vec::new();
    for cesta in Cesta::dostupne() {
        let z = zlate_jadra(cesta);
        for (i, m) in z["modely"].as_array().expect("pole").iter().enumerate() {
            let nazov = m["subor"].as_str().expect("súbor");
            let p = prekladac(nazov, cesta);
            let zdroj = p.tokenizer().koduj("The film premiere is tonight.");
            let zakodovany = p.model().koduj(&zdroj).expect("kóder");
            let mut relacia = p.model().relacia(vec![&zakodovany]);
            let logity = relacia
                .krok(&[p.model().konfig().id_zaciatku_dekodera])
                .expect("krok")
                .to_vec();
            let kde = format!("{} {nazov}", cesta.nazov());
            porovnaj(
                &format!("{kde}: logity"),
                &logity,
                &bity(&m["logity"]),
                true,
                &mut chyby,
            );
            if cesta.aritmetika() == Aritmetika::A {
                let preklady = &json("preklady.json")[i];
                assert_eq!(preklady["subor"].as_str(), Some(nazov));
                assert_eq!(zdroj, cisla(&preklady["prvy_krok"]["zdroj"]));
                porovnaj(
                    &format!("{kde}: logity (preklady.json)"),
                    &logity,
                    &bity(&preklady["prvy_krok"]["logity"]),
                    true,
                    &mut chyby,
                );
            }
        }
    }
    assert!(chyby.is_empty(), "{}", chyby.join("\n"));
}

/// Greedy aj lúč: tokeny všade presne, skóre na bit na Linuxe x64; A aj B dávajú tie isté tokeny.
#[test]
fn preklady_malych_modelov_ako_v_iris() {
    let mut chyby = Vec::new();
    let preklady = json("preklady.json");
    for cesta in Cesta::dostupne() {
        let z = zlate_jadra(cesta);
        for (i, m) in z["modely"].as_array().expect("pole").iter().enumerate() {
            let nazov = m["subor"].as_str().expect("súbor");
            let p = prekladac(nazov, cesta);
            let iris = &preklady[i];
            for (veta, veta_iris) in m["vety"]
                .as_array()
                .expect("pole")
                .iter()
                .zip(iris["vety"].as_array().expect("pole"))
            {
                let text = veta["text"].as_str().expect("text");
                for (druh, luce) in [("greedy", Some(1)), ("luc", None)] {
                    let v = p.spusti_model(text, luce).expect("preklad");
                    let kde = format!("{} {nazov} {druh} „{text}“", cesta.nazov());
                    if v.vystup != cisla(&veta[druh]["ids"]) {
                        chyby.push(format!(
                            "{kde}: tokeny {:?}, čaká sa {}",
                            v.vystup, veta[druh]["ids"]
                        ));
                    }
                    // A aj B: tie isté tokeny ako IRIS s AVX2 (preklady.json)
                    if v.vystup != cisla(&veta_iris[druh]["ids"]) {
                        chyby.push(format!("{kde}: iné tokeny než IRIS A"));
                    }
                    if cesta.aritmetika() == Aritmetika::A
                        && v.text != veta_iris[druh]["text"].as_str().expect("text")
                    {
                        chyby.push(format!("{kde}: text „{}“", v.text));
                    }
                    let skore = f32::from_bits(veta[druh]["skore"].as_u64().expect("skóre") as u32);
                    porovnaj(
                        &format!("{kde}: skóre"),
                        &[v.skore],
                        &[skore],
                        true,
                        &mut chyby,
                    );
                }
            }
            // príliš dlhá veta sa preloží po častiach
            let (vystup, vety) = p
                .preloz_text(iris["text"]["vstup"].as_str().expect("vstup"), None)
                .expect("text");
            if cesta.aritmetika() == Aritmetika::A {
                assert_eq!(
                    vystup,
                    iris["text"]["vystup"].as_str().expect("výstup"),
                    "{nazov}"
                );
            }
            let poznamky: Vec<Value> = vety
                .iter()
                .map(|v| v.poznamka.clone().map_or(Value::Null, Value::from))
                .collect();
            assert_eq!(Value::from(poznamky), iris["text"]["poznamky"], "{nazov}");
        }
    }
    assert!(chyby.is_empty(), "{}", chyby.join("\n"));
}

/// Dávka viet v jednej relácii dáva na bit to isté ako každá veta zvlášť (logity aj greedy).
#[test]
fn davka_je_ako_po_jednom() {
    let vety = [
        "The film premiere is tonight.",
        "IRIS <film> festival",
        ">> Доброе утро.",
        "",
        "night night night",
    ];
    for cesta in Cesta::dostupne() {
        for nazov in ["mala-int8.iris", "mala-f32.iris"] {
            let p = prekladac(nazov, cesta);
            let m = p.model();
            let n = &m.konfig().hladanie;
            let zdroje: Vec<_> = vety
                .iter()
                .map(|v| m.koduj(&p.tokenizer().koduj(v)).expect("kóder"))
                .collect();
            let slovnik = m.konfig().velkost_slovnika;
            let start = vec![m.konfig().id_zaciatku_dekodera; vety.len()];
            let mut davka = m.relacia(zdroje.iter().collect());
            let logity_davky = davka.krok(&start).expect("krok").to_vec();
            for (i, z) in zdroje.iter().enumerate() {
                let mut sama = m.relacia(vec![z]);
                let logity = sama.krok(&start[..1]).expect("krok").to_vec();
                assert!(
                    logity
                        .iter()
                        .zip(&logity_davky[i * slovnik..(i + 1) * slovnik])
                        .all(|(a, b)| a.to_bits() == b.to_bits()),
                    "{} {nazov}: logity vety {i} v dávke",
                    cesta.nazov()
                );
            }
            let mut davka = m.relacia(zdroje.iter().collect());
            let spolu = hladanie::greedy_davka(&mut davka, n).expect("dávka");
            for (z, h) in zdroje.iter().zip(&spolu) {
                let mut sama = m.relacia(vec![z]);
                let jedna = hladanie::greedy(&mut sama, n).expect("greedy");
                assert_eq!(jedna.tokeny, h.tokeny, "{} {nazov}", cesta.nazov());
                assert_eq!(jedna.skore.to_bits(), h.skore.to_bits(), "{nazov}");
            }
        }
    }
}

/// Priečinok so skúšobnými súbormi (zmaže sa na konci skúšky).
struct Priecinok(PathBuf);

impl Priecinok {
    fn new(meno: &str) -> Self {
        let p = std::env::temp_dir().join(format!("kometa-preklad-{meno}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("priečinok");
        Self(p)
    }

    fn subor(&self, meno: &str, obsah: &[u8]) {
        std::fs::write(self.0.join(meno), obsah).expect("zápis");
    }
}

impl Drop for Priecinok {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn pary(trasa: Option<Vec<Par>>) -> Option<Vec<String>> {
    trasa.map(|t| t.iter().map(ToString::to_string).collect())
}

#[test]
fn trasa_ako_v_iris() {
    let d = Priecinok::new("trasa");
    for meno in [
        "opus-mt-tc-big-zle-zlw-ru-cs-int8.iris",
        "multislav-bidi-ces-slk-cs-sk-int8.iris",
        "opus-mt-tc-big-zle-en-ru-en-int8.iris",
        "nie-model.txt",
        "zly-xx-XX.iris",
    ] {
        d.subor(meno, b"");
    }
    let b = Balicky::new(&d.0);
    let s = |v: &[&str]| Some(v.iter().map(|x| x.to_string()).collect::<Vec<_>>());
    assert_eq!(
        b.nainstalovane()
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        ["cs-sk", "ru-cs", "ru-en"]
    );
    assert_eq!(pary(b.trasa("ru", "cs")), s(&["ru-cs"]));
    assert_eq!(pary(b.trasa("ru", "sk")), s(&["ru-cs", "cs-sk"]));
    assert_eq!(pary(b.trasa("ru", "en")), s(&["ru-en"]));
    assert_eq!(pary(b.trasa("en", "sk")), None);
    assert_eq!(pary(b.trasa("ru", "de")), None);
    // cez angličtinu, keď čeština nevedie; tri modely cez cs a en
    d.subor("en-de.iris", b"");
    assert_eq!(pary(b.trasa("ru", "de")), s(&["ru-en", "en-de"]));
    d.subor("sk-cs.iris", b"");
    d.subor("cs-en.iris", b"");
    assert_eq!(pary(b.trasa("sk", "de")), s(&["sk-cs", "cs-en", "en-de"]));
    // vlastné meno má prednosť pred menom z vydania
    d.subor("ru-cs.iris", b"");
    assert_eq!(b.cesta_paru(&Par::new("ru", "cs")), d.0.join("ru-cs.iris"));
    assert_eq!(
        b.cesta_paru(&Par::new("cs", "sk")),
        d.0.join("multislav-bidi-ces-slk-cs-sk-int8.iris")
    );
    assert!(Par::z_textu("en-sk").is_some());
    for zly in ["en", "en-en", "EN-sk", "en-sk-cs", "eng-sk", "e1-sk"] {
        assert!(Par::z_textu(zly).is_none(), "{zly}");
    }
}

/// Malé modely ako balíky: mala-int8 je cs → sk (značka >>slk<<), mala-f32 ako en → cs.
fn male_balicky(meno: &str) -> Priecinok {
    let d = Priecinok::new(meno);
    d.subor(
        "cs-sk.iris",
        &std::fs::read(data("mala-int8.iris")).expect("model"),
    );
    d.subor(
        "en-cs.iris",
        &std::fs::read(data("mala-f32.iris")).expect("model"),
    );
    d
}

#[test]
fn vlakna_nemenia_preklad() {
    let d = male_balicky("vlakna");
    let b = Balicky::new(&d.0);
    let trasa = b.trasa("en", "sk").expect("trasa");
    assert_eq!(
        pary(Some(trasa.clone())),
        Some(vec!["en-cs".into(), "cs-sk".into()])
    );
    let prekladac = PrekladTrasou::nacitaj(&b, trasa).expect("modely");
    let riadky: Vec<String> = [
        "The film premiere is tonight. IRIS festival!",
        "   ",
        "night night night",
        "",
        ">> Доброе утро.\nIRIS <film> festival",
        "Film film film.",
        "premiere",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let nic = |_: usize, _: usize| {};
    for luce in [Some(1), None] {
        let jedno = prikaz::preloz_riadky(&prekladac, &riadky, luce, 1, &nic).expect("1 vlákno");
        for vlakna in [2, 3, 8] {
            let viac =
                prikaz::preloz_riadky(&prekladac, &riadky, luce, vlakna, &nic).expect("vlákna");
            assert_eq!(jedno, viac, "{vlakna} vlákien");
        }
        assert_eq!(jedno[1], "   ");
        assert_eq!(jedno[3], "");
        // krok za krokom po trase: en-cs, potom cs-sk, veta po vete
        let en_cs = prekladac.prekladac(&Par::new("en", "cs")).expect("en-cs");
        let cs_sk = prekladac.prekladac(&Par::new("cs", "sk")).expect("cs-sk");
        let veta = cs_sk
            .preloz_vetu(
                &en_cs
                    .preloz_vetu("night night night", luce)
                    .expect("en-cs")
                    .0,
                luce,
            )
            .expect("cs-sk")
            .0;
        assert_eq!(jedno[2], veta);
    }
}

fn spusti_prikaz(volby: &VolbyPrekladu, vstup: &str) -> Result<Value, (String, i32)> {
    let priebeh = std::sync::Mutex::new(Vec::new());
    let zapis = |h: usize, s: usize| priebeh.lock().expect("priebeh").push((h, s));
    let vysledok = prikaz::spusti(volby, vstup.as_bytes(), &zapis)
        .map(|v| {
            let text = v.json();
            assert!(text.starts_with(r#"{"format":1,"from":"#), "{text}");
            serde_json::from_str::<Value>(&text).expect("JSON")
        })
        .map_err(|e| (e.kod.to_string(), e.navratovy_kod()));
    if let Ok(json) = &vysledok {
        let n = json["lines"].as_array().map_or(0, Vec::len);
        let priebeh = priebeh.into_inner().expect("priebeh");
        assert_eq!(priebeh, (1..=n).map(|h| (h, n)).collect::<Vec<_>>());
    }
    vysledok
}

#[test]
fn prikaz_preloz_ako_iris_lines() {
    let d = male_balicky("prikaz");
    let volby = |z: &str, do_jazyka: &str| VolbyPrekladu {
        modely: Some(d.0.clone()),
        z: Some(z.into()),
        do_jazyka: Some(do_jazyka.into()),
        greedy: true,
        ..Default::default()
    };
    let ok = spusti_prikaz(
        &volby("en", "sk"),
        r#"{"lines": ["night night night", "", "IRIS festival"]}"#,
    )
    .expect("preklad");
    assert_eq!(ok["format"], 1);
    assert_eq!(ok["from"], "en");
    assert_eq!(ok["to"], "sk");
    assert_eq!(ok["route"], serde_json::json!(["en-cs", "cs-sk"]));
    assert_eq!(ok["lines"].as_array().map(Vec::len), Some(3));
    assert_eq!(ok["lines"][1], "");
    // aj holý zoznam textov
    let zoznam = spusti_prikaz(
        &volby("en", "sk"),
        r#"["night night night", "", "IRIS festival"]"#,
    )
    .expect("zoznam");
    assert_eq!(zoznam, ok);

    let chyba = |v: &VolbyPrekladu, vstup: &str| spusti_prikaz(v, vstup).expect_err("chyba");
    let mut bez_modelov = volby("en", "sk");
    bez_modelov.modely = None;
    assert_eq!(chyba(&bez_modelov, "[]"), ("usage".into(), 2));
    assert_eq!(chyba(&volby("EN", "sk"), "[]"), ("usage".into(), 2));
    assert_eq!(chyba(&volby("en", "slk"), "[]"), ("usage".into(), 2));
    let mut nula = volby("en", "sk");
    nula.greedy = false;
    nula.luce = Some(0);
    assert_eq!(chyba(&nula, "[]"), ("usage".into(), 2));
    let mut zly_priecinok = volby("en", "sk");
    zly_priecinok.modely = Some(d.0.join("nie-je"));
    assert_eq!(chyba(&zly_priecinok, "[]"), ("models".into(), 1));
    assert_eq!(chyba(&volby("en", "sk"), "{nie json"), ("input".into(), 1));
    assert_eq!(
        chyba(&volby("en", "sk"), r#"{"riadky": []}"#),
        ("input".into(), 1)
    );
    assert_eq!(
        chyba(&volby("en", "sk"), r#"["a", 5]"#),
        ("input".into(), 1)
    );
    assert_eq!(chyba(&volby("ru", "sk"), "[]"), ("route".into(), 1));
    let json = prikaz::ChybaPrikazu {
        kod: "route",
        sprava: "x".into(),
    }
    .json();
    assert_eq!(
        json,
        r#"{"format":1,"error":{"code":"route","message":"x"}}"#
    );
}

#[test]
fn top_ako_v_iris() {
    assert_eq!(top(&[1.0, 3.0, 2.0, 3.0, 0.5], 3), [1, 3, 2]);
    assert_eq!(top(&[f32::NEG_INFINITY; 4], 2), [0, 1]);
    assert_eq!(top(&[1.0, 2.0], 4), [1, 0]);
    // NaN ako v C#: nič nie je väčšie než NaN, takže 6 sa už nedostane dnu
    assert_eq!(top(&[5.0, f32::NAN, 6.0], 2), [0, 1]);
    assert!(top(&[1.0], 0).is_empty());
}

/// Ručná skúška so skutočnými modelmi z vydania IRIS 0.6.2 (nie sú v repozitári):
/// `KOMETA_MODELY_IRIS=/priečinok/s/modelmi cargo test --release -p kometa-jadro skutocne_modely -- --ignored`
#[test]
#[ignore = "potrebuje skutočné modely IRIS (premenná KOMETA_MODELY_IRIS)"]
fn skutocne_modely_prekladaju_ako_iris() {
    let priecinok = PathBuf::from(std::env::var("KOMETA_MODELY_IRIS").expect("KOMETA_MODELY_IRIS"));
    let b = Balicky::new(Path::new(&priecinok));
    let ocakavane = [
        (
            "cs",
            None,
            "Фильм начинается в восемь часов.",
            "Film začíná v osm hodin.",
        ),
        (
            "sk",
            None,
            "Фильм начинается в восемь часов.",
            "Film sa začína o ôsmej.",
        ),
        (
            "en",
            None,
            "Фильм начинается в восемь часов.",
            "The film begins at eight o'clock.",
        ),
        ("cs", None, ">> Доброе утро.", ">> Dobré ráno."),
        ("sk", None, ">> Доброе утро.", ">> Dobré ráno."),
        (
            "sk",
            Some(1),
            "Фильм начинается в восемь часов.",
            "Film začína o ôsmej.",
        ),
    ];
    let mut chyby = Vec::new();
    for (ciel, luce, vstup, preklad) in ocakavane {
        let trasa = b.trasa("ru", ciel).expect("trasa");
        let prekladac = PrekladTrasou::nacitaj(&b, trasa).expect("modely");
        let vysledok = prekladac.preloz(vstup, luce).expect("preklad");
        eprintln!("ru → {ciel} ({}): {vysledok}", Cesta::predvolena().nazov());
        if vysledok != preklad {
            chyby.push(format!(
                "ru → {ciel} „{vstup}“: „{vysledok}“, čaká sa „{preklad}“"
            ));
        }
    }
    assert!(chyby.is_empty(), "{}", chyby.join("\n"));
}
