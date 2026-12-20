//! Skúšky zhody s IRIS 0.6.2: zlaté súbory v `jadro/testdata/preklad` vyrobil generátor
//! (`testdata/preklad/generator`) priamo kódom IRIS; tokenizér SentencePiece sa porovnáva so
//! skutočným SentencePiece (`tokenizer/expected.json` z IRIS).

use std::collections::HashMap;
use std::path::PathBuf;

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::konfig::{Aktivacia, PredcasneUkoncenie};
use super::spm::{ModelSpm, TokenizerSpm, TypKusku};
use super::subor::TypPrvku;
use super::vety::{self, pre_skusky as znaky};
use super::{Id, KonfigMarian, SuborModelu, TokenizerMarian};

fn data(nazov: &str) -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/preklad")).join(nazov)
}

fn json(nazov: &str) -> Value {
    serde_json::from_slice(&std::fs::read(data(nazov)).expect("zlatý súbor")).expect("JSON")
}

fn cisla(hodnota: &Value) -> Vec<Id> {
    hodnota
        .as_array()
        .expect("pole")
        .iter()
        .map(|v| v.as_u64().expect("id") as Id)
        .collect()
}

fn bity(hodnoty: &[f32]) -> Value {
    hodnoty
        .iter()
        .map(|v| v.to_bits())
        .collect::<Vec<_>>()
        .into()
}

fn sha(bajty: &[u8]) -> String {
    Sha256::digest(bajty)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn text(hodnota: &Value) -> &str {
    hodnota.as_str().expect("text")
}

#[test]
fn spm_dava_rovnake_kusky_ako_sentencepiece() {
    let mut chyby = Vec::new();
    let mut pocet = 0;
    for (model, polozky) in json("tokenizer/expected.json").as_object().expect("objekt") {
        let tokenizer = TokenizerSpm::new(
            ModelSpm::nacitaj(&data(&format!("tokenizer/{model}.model"))).expect("model"),
        )
        .expect("tokenizér");
        for polozka in polozky.as_array().expect("pole") {
            let vstup = text(&polozka["text"]);
            let kusky: Vec<&str> = polozka["pieces"]
                .as_array()
                .expect("pole")
                .iter()
                .map(text)
                .collect();
            let ids = cisla(&polozka["ids"]);
            let vysledok = tokenizer.koduj(vstup);
            pocet += 1;
            let nase_kusky: Vec<&str> = vysledok.iter().map(|k| k.text.as_str()).collect();
            let nase_ids: Vec<Id> = vysledok.iter().map(|k| k.id).collect();
            if nase_kusky != kusky || nase_ids != ids {
                chyby.push(format!(
                    "{model} „{vstup}“: čaká sa {kusky:?} {ids:?}, je {nase_kusky:?} {nase_ids:?}"
                ));
            }
            let spat = tokenizer.dekoduj_id(&ids).expect("dekódovanie");
            if spat != text(&polozka["decoded"]) {
                chyby.push(format!(
                    "{model} dekódovanie „{vstup}“: čaká sa „{}“, je „{spat}“",
                    polozka["decoded"]
                ));
            }
        }
    }
    assert!(
        chyby.is_empty(),
        "{} z {pocet} sa líši:\n{}",
        chyby.len(),
        chyby.join("\n")
    );
    assert_eq!(pocet, 3 * 167);
}

#[test]
fn spm_model_sa_precita() {
    let model = ModelSpm::nacitaj(&data("tokenizer/nfkc.model")).expect("model");
    assert_eq!(model.kusky.len(), 200);
    assert_eq!(model.typ_modelu, 1);
    assert_eq!(model.nazov_normalizacie, "nmt_nfkc");
    assert!(model.pravidla.len() > 1000);
    assert_eq!(
        model.kusky[model.id_neznameho as usize].typ,
        TypKusku::Neznamy
    );
    assert!(
        ModelSpm::nacitaj(&data("tokenizer/bytes.model"))
            .expect("model")
            .bajtova_zaloha
    );
    let user = ModelSpm::nacitaj(&data("tokenizer/user.model")).expect("model");
    assert_eq!(
        user.kusky
            .iter()
            .filter(|k| k.typ == TypKusku::Pouzivatelsky)
            .count(),
        2
    );
    assert!(
        ModelSpm::z_bajtov(&[0x0A, 0xFF]).is_err(),
        "poškodený súbor"
    );
    assert!(ModelSpm::z_bajtov(&[]).is_err(), "model bez kúskov");
    let mut bpe = model.clone();
    bpe.typ_modelu = 2;
    assert!(TokenizerSpm::new(bpe).is_err(), "len unigram");
}

/// Nastavenia, ako ich zapísal generátor (KonfigJson): celé čísla, floaty ako bity.
fn porovnaj_konfig(k: &KonfigMarian, o: &Value, kde: &str) {
    let cele = |kluc: &str| o[kluc].as_u64().unwrap_or_else(|| panic!("{kde}: {kluc}")) as usize;
    let ids = |kluc: &str| cisla(&o[kluc]);
    assert_eq!(
        (
            k.d_model,
            k.vrstvy_kodera,
            k.vrstvy_dekodera,
            k.hlavy_kodera,
            k.hlavy_dekodera
        ),
        (
            cele("d_model"),
            cele("encoder_layers"),
            cele("decoder_layers"),
            cele("encoder_heads"),
            cele("decoder_heads")
        ),
        "{kde}"
    );
    assert_eq!(
        (
            k.ffn_kodera,
            k.ffn_dekodera,
            k.velkost_slovnika,
            k.max_pozicii
        ),
        (
            cele("encoder_ffn"),
            cele("decoder_ffn"),
            cele("vocab_size"),
            cele("max_positions")
        ),
        "{kde}"
    );
    let aktivacia = match text(&o["activation"]) {
        "relu" => Aktivacia::Relu,
        _ => Aktivacia::Swish,
    };
    assert_eq!(k.aktivacia, aktivacia, "{kde}");
    assert_eq!(
        Value::from(k.skalovat_vektory),
        o["scale_embedding"],
        "{kde}"
    );
    assert_eq!(
        Value::from(k.epsilon_normy.to_bits()),
        o["layer_norm_eps"],
        "{kde}"
    );
    assert_eq!(
        (
            k.id_vyplne as usize,
            k.id_konca as usize,
            k.id_neznameho as usize,
            k.id_zaciatku_dekodera as usize
        ),
        (
            cele("pad_id"),
            cele("eos_id"),
            cele("unk_id"),
            cele("decoder_start_id")
        ),
        "{kde}"
    );
    let specialne: HashMap<String, Id> = o["special_tokens"]
        .as_object()
        .expect("objekt")
        .iter()
        .map(|(t, id)| (t.clone(), id.as_u64().expect("id") as Id))
        .collect();
    assert_eq!(k.specialne_tokeny, specialne, "{kde}");
    assert_eq!(
        k.cielova_znacka.as_deref(),
        o["target_token"].as_str(),
        "{kde}"
    );
    assert_eq!(k.par.as_deref(), o["pair"].as_str(), "{kde}");
    let g = &k.hladanie;
    assert_eq!(
        (g.luce, g.max_dlzka),
        (cele("num_beams"), cele("max_length")),
        "{kde}"
    );
    assert_eq!(
        Value::from(g.penalizacia_dlzky.to_bits()),
        o["length_penalty"],
        "{kde}"
    );
    let ukoncenie = match text(&o["early_stopping"]) {
        "always" => PredcasneUkoncenie::Vzdy,
        "never" => PredcasneUkoncenie::Nikdy,
        _ => PredcasneUkoncenie::Heuristika,
    };
    assert_eq!(g.predcasne_ukoncenie, ukoncenie, "{kde}");
    assert_eq!(
        (g.zakazane.clone(), g.vynuteny_koniec.clone()),
        (ids("bad_tokens"), ids("forced_eos")),
        "{kde}"
    );
    assert_eq!(Value::from(g.renormalizovat), o["renormalize"], "{kde}");
    assert_eq!(
        (g.id_konca, g.id_zaciatku),
        (k.id_konca, k.id_zaciatku_dekodera),
        "{kde}"
    );
}

#[test]
fn konfiguracia_ako_v_iris() {
    for pripad in json("konfig.json").as_array().expect("pole") {
        let popis = text(&pripad["popis"]);
        let vysledok = KonfigMarian::z_json(pripad["konfig"].as_object().expect("objekt"));
        match (&pripad["vysledok"], vysledok) {
            (Value::Null, Err(_)) => {}
            (Value::Null, Ok(k)) => {
                panic!("{popis}: IRIS nastavenia odmietol, Kometa prijala {k:?}")
            }
            (_, Err(e)) => panic!("{popis}: IRIS nastavenia prijal, Kometa odmietla ({e})"),
            (o, Ok(k)) => porovnaj_konfig(&k, o, popis),
        }
    }
}

#[test]
fn subor_modelu_ako_v_iris() {
    for opis in json("modely.json").as_array().expect("pole") {
        let nazov = text(&opis["subor"]);
        let bajty = std::fs::read(data(nazov)).expect("malý model");
        assert_eq!(
            sha(&bajty),
            text(&opis["sha256"]),
            "{nazov}: súbor sa zmenil (.gitattributes: binary)"
        );
        for subor in [
            SuborModelu::otvor(&data(nazov)).expect("otvorenie"),
            SuborModelu::z_bajtov(bajty.clone()).expect("z pamäte"),
        ] {
            assert_eq!(subor.druh(), text(&opis["druh"]));
            assert_eq!(subor.hlavicka()["format"], 1);
            assert_eq!(
                Value::Object(subor.povod().expect("pôvod").clone()),
                opis["povod"]
            );
            porovnaj_konfig(
                &KonfigMarian::zo_suboru(&subor).expect("nastavenia"),
                &opis["konfig"],
                nazov,
            );

            let tenzory = opis["tenzory"].as_array().expect("pole");
            assert_eq!(
                subor.tenzory().len(),
                tenzory.len(),
                "{nazov}: počet tenzorov"
            );
            for (info, o) in subor.tenzory().iter().zip(tenzory) {
                let kde = format!("{nazov} {}", info.nazov);
                assert_eq!(info.nazov, text(&o["nazov"]), "{kde}: poradie");
                assert_eq!(info.typ.nazov(), text(&o["typ"]), "{kde}");
                let tvar: Vec<usize> = cisla(&o["tvar"]).into_iter().map(|d| d as usize).collect();
                assert_eq!(info.tvar, tvar, "{kde}");
                assert_eq!(
                    (Value::from(info.posun), Value::from(info.dlzka)),
                    (o["posun"].clone(), o["dlzka"].clone()),
                    "{kde}"
                );
                assert_eq!(
                    sha(&subor.surovy(&info.nazov).expect("tenzor")),
                    text(&o["sha256"]),
                    "{kde}"
                );
                let precitane: Vec<u8> = match info.typ {
                    TypPrvku::F32 => subor
                        .f32(&info.nazov, &info.tvar)
                        .expect("f32")
                        .iter()
                        .flat_map(|v| v.to_le_bytes())
                        .collect(),
                    TypPrvku::I8 => subor
                        .i8(&info.nazov, &tvar)
                        .expect("i8")
                        .iter()
                        .map(|&v| v as u8)
                        .collect(),
                    TypPrvku::U8 => panic!("{kde}: tenzor u8"),
                };
                assert_eq!(sha(&precitane), text(&o["sha256"]), "{kde}: hodnoty");
            }

            let bloby = opis["bloby"].as_array().expect("pole");
            assert_eq!(subor.bloby().len(), bloby.len());
            for (info, o) in subor.bloby().iter().zip(bloby) {
                assert_eq!(info.nazov, text(&o["nazov"]));
                let blob = subor.blob(&info.nazov).expect("blob");
                assert_eq!(
                    (Value::from(blob.len()), sha(&blob)),
                    (o["dlzka"].clone(), text(&o["sha256"]).to_string())
                );
            }

            for m in opis["matice"].as_array().expect("pole") {
                let (riadky, stlpce) = (
                    m["riadky"].as_u64().expect("riadky") as usize,
                    m["stlpce"].as_u64().expect("stĺpce") as usize,
                );
                let matica = subor
                    .matica(text(&m["nazov"]), riadky, stlpce)
                    .expect("matica");
                assert_eq!(Value::from(matica.je_int8()), m["int8"]);
                let mut riadok = vec![0f32; stlpce];
                matica.riadok(0, &mut riadok);
                assert_eq!(
                    bity(&riadok),
                    m["prvy"],
                    "{nazov} {}: prvý riadok",
                    m["nazov"]
                );
                matica.riadok(riadky - 1, &mut riadok);
                assert_eq!(
                    bity(&riadok),
                    m["posledny"],
                    "{nazov} {}: posledný riadok",
                    m["nazov"]
                );
            }
            assert!(subor.f32("embed", &[1, 2]).is_err(), "zlý tvar alebo typ");
            assert!(subor.f32("chyba", &[]).is_err(), "chýbajúci tenzor");
            assert!(subor.blob("chyba").is_err(), "chýbajúci blob");
        }
    }
}

/// Súbor modelu z hlavičky a dát (dáta od hranice 64 bajtov).
fn subor_z(hlavicka: &str, data: &[u8]) -> Vec<u8> {
    let mut bajty = b"IRISMDL1".to_vec();
    bajty.extend((hlavicka.len() as u64).to_le_bytes());
    bajty.extend(hlavicka.as_bytes());
    bajty.resize(bajty.len().div_ceil(64) * 64, 0);
    bajty.extend(data);
    bajty
}

#[test]
fn subor_modelu_odmietne_poskodeny() {
    let tenzory = r#""tensors":[{"name":"w","dtype":"f32","shape":[2,3],"offset":0,"length":24},
        {"name":"q","dtype":"i8","shape":[2,3],"offset":64,"length":6},{"name":"q.scale","dtype":"f32","shape":[2],"offset":128,"length":8}],
        "blobs":[{"name":"x","dtype":"u8","shape":[2],"offset":192,"length":2}]"#;
    let mut data = vec![0u8; 194];
    for (i, v) in [1.5f32, -2.0, 0.0, 3.25, 1e-7, f32::MAX].iter().enumerate() {
        data[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    data[64..70].copy_from_slice(&[1, 255, 127, 0x81, 2, 3]);
    data[128..132].copy_from_slice(&0.5f32.to_le_bytes());
    data[132..136].copy_from_slice(&2.0f32.to_le_bytes());
    data[192..194].copy_from_slice(&[7, 250]);
    let dobry = subor_z(
        &format!(r#"{{"format":1,"kind":"test","config":{{"d_model":3}},{tenzory}}}"#),
        &data,
    );
    let subor = SuborModelu::z_bajtov(dobry.clone()).expect("dobrý súbor");
    assert_eq!(subor.druh(), "test");
    assert_eq!(
        subor.f32("w", &[2, 3]).expect("w"),
        [1.5, -2.0, 0.0, 3.25, 1e-7, f32::MAX]
    );
    assert_eq!(subor.f32("w", &[]).expect("bez tvaru").len(), 6);
    assert!(subor.f32("w", &[3, 2]).is_err(), "zlý tvar");
    assert!(subor.i8("w", &[]).is_err(), "zlý typ");
    assert_eq!(subor.i8("q", &[2, 3]).expect("q"), [1, -1, 127, -127, 2, 3]);
    let q = subor.matica("q", 2, 3).expect("matica int8");
    let mut riadok = [0f32; 3];
    q.riadok(1, &mut riadok);
    assert_eq!(riadok, [-254.0, 4.0, 6.0]);
    assert!(!subor.matica("w", 2, 3).expect("matica f32").je_int8());
    assert_eq!(subor.blob("x").expect("blob"), [7, 250]);
    assert!(
        KonfigMarian::zo_suboru(&subor).is_err(),
        "nie je druh marian"
    );

    let zle = |hlavicka: String, data: &[u8], co: &str| {
        assert!(
            SuborModelu::z_bajtov(subor_z(&hlavicka, data)).is_err(),
            "{co}"
        );
    };
    zle(format!(r#"{{"format":2,{tenzory}}}"#), &data, "formát 2");
    zle(
        format!(r#"{{"format":1.0,{tenzory}}}"#),
        &data,
        "formát 1.0",
    );
    zle(format!(r#"{{{tenzory}}}"#), &data, "bez formátu");
    zle(
        format!(r#"{{"format":1,{tenzory}}}"#),
        &data[..193],
        "blob za koncom dát",
    );
    zle(r#"{"format":1,"tensors":[{"name":"w","dtype":"f32","shape":[2,3],"offset":0,"length":23}]}"#.into(), &data, "zlá dĺžka");
    zle(
        r#"{"format":1,"tensors":[{"name":"w","dtype":"f16","shape":[2],"offset":0,"length":4}]}"#
            .into(),
        &data,
        "neznámy typ",
    );
    zle(
        r#"{"format":1,"tensors":[{"name":"","dtype":"f32","shape":[1],"offset":0,"length":4}]}"#
            .into(),
        &data,
        "bez mena",
    );
    zle(
        r#"{"format":1,"tensors":[{"name":"w","dtype":"f32","shape":[-1],"offset":0,"length":4}]}"#
            .into(),
        &data,
        "záporný tvar",
    );
    zle(r#"[1,2]"#.into(), &data, "hlavička nie je objekt");
    zle(r#"{"format":1"#.into(), &data, "poškodený JSON");
    assert!(
        SuborModelu::z_bajtov(b"not a model file at all".to_vec()).is_err(),
        "iný súbor"
    );
    assert!(
        SuborModelu::z_bajtov(b"IRISMDL1".to_vec()).is_err(),
        "krátky súbor"
    );
    let mut dlha = dobry.clone();
    dlha[8..16].copy_from_slice(&(dobry.len() as u64).to_le_bytes());
    assert!(
        SuborModelu::z_bajtov(dlha).is_err(),
        "hlavička dlhšia ako súbor"
    );
    let mut nulova = dobry;
    nulova[8..16].copy_from_slice(&0u64.to_le_bytes());
    assert!(SuborModelu::z_bajtov(nulova).is_err(), "prázdna hlavička");
}

/// Tokenizér Marian podľa opisu v marian.json: zo súboru .iris, alebo z modelu SentencePiece a slovníka.
fn tokenizer_z(zdroj: &Value) -> TokenizerMarian {
    if let Some(nazov) = zdroj["iris"].as_str() {
        let subor = SuborModelu::otvor(&data(nazov)).expect("malý model");
        let konfig = KonfigMarian::zo_suboru(&subor).expect("nastavenia");
        return TokenizerMarian::zo_suboru(&subor, &konfig).expect("tokenizér");
    }
    let spm = ModelSpm::nacitaj(&data(text(&zdroj["spm"]))).expect("model");
    let slovnik = zdroj["slovnik"]
        .as_array()
        .expect("pole")
        .iter()
        .map(|p| (text(&p[0]).to_string(), p[1].as_u64().expect("id") as Id))
        .collect();
    let specialne: HashMap<String, Id> = zdroj["specialne"]
        .as_object()
        .expect("objekt")
        .iter()
        .map(|(t, id)| (t.clone(), id.as_u64().expect("id") as Id))
        .collect();
    let (unk, eos) = (
        zdroj["unk"].as_u64().expect("unk") as Id,
        zdroj["eos"].as_u64().expect("eos") as Id,
    );
    TokenizerMarian::new(
        spm.clone(),
        spm,
        slovnik,
        &specialne,
        unk,
        eos,
        zdroj["znacka"].as_str(),
    )
    .expect("tokenizér")
}

#[test]
fn tokenizer_marian_ako_v_iris() {
    let mut chyby = Vec::new();
    let mut pocet = 0;
    for t in json("marian.json").as_array().expect("pole") {
        let nazov = text(&t["nazov"]);
        let tokenizer = tokenizer_z(&t["zdroj"]);
        for p in t["texty"].as_array().expect("pole") {
            let vstup = text(&p["text"]);
            pocet += 1;
            let ids = tokenizer.koduj(vstup);
            if ids != cisla(&p["ids"]) {
                chyby.push(format!(
                    "{nazov} „{vstup}“: čaká sa {:?}, je {ids:?}",
                    cisla(&p["ids"])
                ));
            }
            let ciel = tokenizer.koduj_ciel(vstup);
            if ciel != cisla(&p["ciel"]) {
                chyby.push(format!(
                    "{nazov} cieľ „{vstup}“: čaká sa {:?}, je {ciel:?}",
                    cisla(&p["ciel"])
                ));
            }
            let spat = tokenizer.dekoduj(&cisla(&p["ciel"]));
            if spat != text(&p["spat"]) {
                chyby.push(format!(
                    "{nazov} späť „{vstup}“: čaká sa „{}“, je „{spat}“",
                    p["spat"]
                ));
            }
        }
        for d in t["dekoduj"].as_array().expect("pole") {
            pocet += 1;
            let spat = tokenizer.dekoduj(&cisla(&d["ids"]));
            if spat != text(&d["text"]) {
                chyby.push(format!(
                    "{nazov} dekódovanie {:?}: čaká sa „{}“, je „{spat}“",
                    cisla(&d["ids"]),
                    d["text"]
                ));
            }
        }
    }
    assert!(
        chyby.is_empty(),
        "{} z {pocet} sa líši:\n{}",
        chyby.len(),
        chyby.join("\n")
    );

    // zdrojové id zlatých prekladov (pre krok I2) dáva ten istý tokenizér
    for p in json("preklady.json").as_array().expect("pole") {
        let tokenizer = tokenizer_z(&serde_json::json!({ "iris": p["subor"] }));
        for v in p["vety"].as_array().expect("pole") {
            assert_eq!(
                tokenizer.koduj(text(&v["text"])),
                cisla(&v["zdroj"]),
                "{}",
                v["text"]
            );
        }
    }
}

#[test]
fn znacka_cielu_podla_iris_0_6_2() {
    let t = json("marian.json");
    let opis = t
        .as_array()
        .expect("pole")
        .iter()
        .find(|t| t["nazov"] == "nfkc-znacka")
        .expect("nfkc-znacka");
    let tokenizer = tokenizer_z(&opis["zdroj"]);
    assert_eq!(tokenizer.cielova_znacka(), Some(">>slk<<"));
    let slk = tokenizer.koduj(">>slk<<")[0];
    let ces = tokenizer.koduj(">>ces<< film")[0];
    assert_ne!(slk, ces);
    // „>>“ titulkov (hovorí iná osoba) je text: značka cieľa sa nestratí
    for titulok in [
        ">> film",
        ">>film",
        "  >> film",
        ">> film << night",
        ">>xx<< film",
        ">>",
        ">> Доброе утро.",
    ] {
        let ids = tokenizer.koduj(titulok);
        assert_eq!(ids[0], slk, "značka pred „{titulok}“");
        assert!(ids.len() > 2, "„{titulok}“ je text");
    }
    assert_eq!(tokenizer.koduj("film")[0], slk);
    assert_eq!(
        tokenizer.koduj(">>slk<< film"),
        tokenizer.koduj("film"),
        "vlastná značka nie dvakrát"
    );
    assert_eq!(
        tokenizer.koduj(""),
        [slk, tokenizer.id_konca()],
        "aj prázdny text dostane značku"
    );

    let spm = ModelSpm::nacitaj(&data("tokenizer/nfkc.model")).expect("model");
    let specialne = HashMap::from([("</s>".to_string(), 0), ("<unk>".to_string(), 1)]);
    let slovnik = vec![("</s>".to_string(), 0), ("<unk>".to_string(), 1)];
    assert!(
        TokenizerMarian::new(spm.clone(), spm, slovnik, &specialne, 1, 0, Some(">>ces<<")).is_err(),
        "neznáma značka"
    );
}

#[test]
fn slovnik_v_poradi_suboru() {
    use super::tokenizer::precitaj_slovnik;
    let slovnik = precitaj_slovnik(br#"{"b": 1, "a": 0, "b": 2}"#).expect("slovník");
    assert_eq!(
        slovnik,
        [
            ("b".to_string(), 1),
            ("a".to_string(), 0),
            ("b".to_string(), 2)
        ]
    );
    assert!(precitaj_slovnik(br#"{"a": -1}"#).is_err());
    assert!(precitaj_slovnik(br#"{"a": 1.5}"#).is_err());
    assert!(precitaj_slovnik(br#"[1]"#).is_err());
    assert!(precitaj_slovnik(br#"{"a": 1} x"#).is_err());
}

#[test]
fn vety_ako_v_iris() {
    let mut chyby = Vec::new();
    let vzorky = json("vety.json");
    for v in vzorky.as_array().expect("pole") {
        let vstup = text(&v["text"]);
        let ocakavane: Vec<(String, bool)> = v["useky"]
            .as_array()
            .expect("pole")
            .iter()
            .map(|u| (text(&u[0]).to_string(), u[1].as_bool().expect("bool")))
            .collect();
        let useky = vety::rozdel(vstup);
        let nase: Vec<(String, bool)> = useky.iter().map(|u| (u.text.clone(), u.veta)).collect();
        if nase != ocakavane {
            chyby.push(format!("„{vstup}“: čaká sa {ocakavane:?}, je {nase:?}"));
        }
        assert_eq!(
            useky.iter().map(|u| u.text.as_str()).collect::<String>(),
            vstup,
            "úseky dajú text späť"
        );
        let vety = vety::vety(vstup);
        assert_eq!(vety::spoj(&useky, &vety), vstup);
    }
    assert!(
        chyby.is_empty(),
        "{} z {} sa líši:\n{}",
        chyby.len(),
        vzorky.as_array().map_or(0, Vec::len),
        chyby.join("\n")
    );

    let useky = vety::rozdel("Ahoj. Ako sa máš?\nDobre.");
    assert_eq!(vety::spoj(&useky, &["A.", "B?", "C."]), "A. B?\nC.");
    assert_eq!(
        vety::spoj(&useky, &["A."]),
        "A. Ako sa máš?\nDobre.",
        "chýbajúci preklad = pôvodná veta"
    );
}

#[test]
fn triedy_znakov_ako_v_dotnet() {
    let vzorka = json("znaky.json");
    let mut chyby = Vec::new();
    for rozsah in vzorka["triedy"].as_array().expect("pole") {
        let od = rozsah["od"].as_u64().expect("od") as u32;
        for (i, trieda) in text(&rozsah["triedy"]).chars().enumerate() {
            let kod = od + i as u32;
            // náhradná jednotka UTF-16 v .NET = znak mimo BMP v Ruste (nie je medzerou, písmenom ani číslicou)
            let c = char::from_u32(kod).unwrap_or('\u{1D400}');
            let nasa = u32::from(znaky::medzera(c))
                | u32::from(znaky::velke(c)) << 1
                | u32::from(znaky::pismeno(c)) << 2
                | u32::from(znaky::cislica(c)) << 3;
            if nasa != trieda.to_digit(16).expect("hex") {
                chyby.push(format!("U+{kod:04X}: .NET {trieda}, Kometa {nasa:x}"));
            }
        }
    }
    assert!(chyby.is_empty(), "{}", chyby.join("\n"));
    for dvojica in vzorka["ignore_case"].as_array().expect("pole") {
        let (a, b) = (text(&dvojica[0]), text(&dvojica[1]));
        assert_eq!(
            Value::from(znaky::rovnake_bez_velkosti(a, b)),
            dvojica[2],
            "{a} = {b}"
        );
    }
}

/// Ručná skúška so skutočnými modelmi z vydania IRIS 0.6.2 (nie sú v repozitári, ~235 MB):
/// `KOMETA_MODELY_IRIS=/priečinok/s/modelmi cargo test --release -p kometa-jadro skutocne_modely -- --ignored`
#[test]
#[ignore = "potrebuje skutočné modely IRIS (premenná KOMETA_MODELY_IRIS)"]
fn skutocne_modely_ako_v_iris() {
    let priecinok = PathBuf::from(std::env::var("KOMETA_MODELY_IRIS").expect("KOMETA_MODELY_IRIS"));
    let mut chyby = Vec::new();
    for opis in json("skutocne.json").as_array().expect("pole") {
        let nazov = text(&opis["subor"]);
        let cesta = priecinok.join(nazov);
        let mut subor_na_disku = std::fs::File::open(&cesta).expect(nazov);
        let mut hash = Sha256::new();
        std::io::copy(&mut subor_na_disku, &mut hash).expect("čítanie");
        let sucet: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(sucet, text(&opis["sha256"]), "{nazov}: iný súbor");

        let subor = SuborModelu::otvor(&cesta).expect("otvorenie");
        let konfig = KonfigMarian::zo_suboru(&subor).expect("nastavenia");
        porovnaj_konfig(&konfig, &opis["konfig"], nazov);
        assert_eq!(Value::from(subor.tenzory().len()), opis["tenzory"]);
        assert_eq!(
            Value::from(subor.tenzory().iter().map(|t| t.pocet()).sum::<u64>()),
            opis["parametre"]
        );
        let zoznam: String = subor
            .tenzory()
            .iter()
            .map(|t| {
                let tvar: Vec<String> = t.tvar.iter().map(|d| d.to_string()).collect();
                format!(
                    "{}|{}|{}|{}|{}\n",
                    t.nazov,
                    t.typ.nazov(),
                    tvar.join(","),
                    t.posun,
                    t.dlzka
                )
            })
            .collect();
        assert_eq!(
            sha(zoznam.as_bytes()),
            text(&opis["zoznam_sha256"]),
            "{nazov}: tenzory"
        );
        let embed = subor
            .matica("embed", konfig.velkost_slovnika, konfig.d_model)
            .expect("embed");
        let mut riadok = vec![0f32; konfig.d_model];
        embed.riadok(konfig.id_konca as usize, &mut riadok);
        assert_eq!(
            bity(&riadok[..16]),
            opis["embed_eos"],
            "{nazov}: vektor konca vety"
        );

        let tokenizer = TokenizerMarian::zo_suboru(&subor, &konfig).expect("tokenizér");
        assert_eq!(Value::from(tokenizer.velkost_slovnika()), opis["slovnik"]);
        for p in opis["texty"].as_array().expect("pole") {
            let vstup = text(&p["text"]);
            let ids = tokenizer.koduj(vstup);
            if ids != cisla(&p["ids"]) {
                chyby.push(format!(
                    "{nazov} „{vstup}“: čaká sa {:?}, je {ids:?}",
                    cisla(&p["ids"])
                ));
            }
            let spat = tokenizer.dekoduj(&tokenizer.koduj_ciel(vstup));
            if spat != text(&p["spat"]) {
                chyby.push(format!(
                    "{nazov} späť „{vstup}“: čaká sa „{}“, je „{spat}“",
                    p["spat"]
                ));
            }
        }
        eprintln!(
            "{nazov}: {} viet zhodných s IRIS",
            opis["texty"].as_array().map_or(0, Vec::len)
        );
    }
    assert!(chyby.is_empty(), "{}", chyby.join("\n"));
}
