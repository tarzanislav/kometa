//! Nastavenia modelu Marian (MarianMT z OPUS-MT) a hľadania prekladu – časť „config“ hlavičky
//! súboru `.iris` druhu „marian“. Poškodené alebo nepodporované nastavenia sa odmietnu už pri
//! čítaní modelu, nie uprostred prekladu.

use std::collections::HashMap;

use serde_json::{Map, Value};

use crate::chyba::Chyba;

use super::subor::SuborModelu;
use super::Id;

/// Aktivačná funkcia vrstiev ffn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aktivacia {
    /// „swish“ alebo „silu“: x · σ(x)
    Swish,
    /// „relu“: max(0, x)
    Relu,
}

/// Kedy môže hľadanie lúčom skončiť („early_stopping“ v Hugging Face transformers).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PredcasneUkoncenie {
    /// false: keď žiadny bežiaci lúč nemôže pri súčasnej dĺžke prekonať najhorší hotový.
    Heuristika,
    /// true: hneď, ako je hotových toľko hypotéz, koľko je lúčov.
    Vzdy,
    /// „never“: až keď žiadny lúč nemôže byť lepší ani pri najdlhšej možnej dĺžke.
    Nikdy,
}

/// Ako sa hľadá preklad: lúče, dĺžka, zakázané a vynútené tokeny.
#[derive(Debug, Clone, PartialEq)]
pub struct NastaveniaHladania {
    /// Počet lúčov; 1 = greedy.
    pub luce: usize,
    /// Najdlhší výstup vrátane začiatočného tokenu dekodéra.
    pub max_dlzka: usize,
    /// Skóre hotovej hypotézy sa delí dĺžka^penalizácia.
    pub penalizacia_dlzky: f32,
    pub predcasne_ukoncenie: PredcasneUkoncenie,
    /// Tokeny, ktoré sa nikdy nevygenerujú (výplň pri Mariane).
    pub zakazane: Vec<Id>,
    /// Tokeny vynútené na poslednom možnom mieste (koniec vety); prázdne = žiadne.
    pub vynuteny_koniec: Vec<Id>,
    /// Po zakázaní alebo vynútení tokenov znova normalizovať logaritmy pravdepodobností.
    pub renormalizovat: bool,
    pub id_konca: Id,
    pub id_zaciatku: Id,
}

/// Tvar a špeciálne tokeny modelu Marian.
#[derive(Debug, Clone, PartialEq)]
pub struct KonfigMarian {
    pub d_model: usize,
    pub vrstvy_kodera: usize,
    pub vrstvy_dekodera: usize,
    pub hlavy_kodera: usize,
    pub hlavy_dekodera: usize,
    pub ffn_kodera: usize,
    pub ffn_dekodera: usize,
    pub velkost_slovnika: usize,
    pub max_pozicii: usize,
    pub aktivacia: Aktivacia,
    /// Vektory tokenov sa násobia √d_model.
    pub skalovat_vektory: bool,
    pub epsilon_normy: f32,
    pub id_vyplne: Id,
    pub id_konca: Id,
    pub id_neznameho: Id,
    pub id_zaciatku_dekodera: Id,
    /// Špeciálne tokeny: v zdrojovom texte ostávajú celé a z prekladu sa vynechajú.
    pub specialne_tokeny: HashMap<String, Id>,
    /// Značka cieľového jazyka, ktorú viacjazyčný model potrebuje ako prvý token zdroja
    /// (napr. „>>ces<<“); `None` pri modeli s jedným cieľovým jazykom.
    pub cielova_znacka: Option<String>,
    /// Smer balíka (napr. „ru-cs“), ak ho prevodník zapísal.
    pub par: Option<String>,
    pub hladanie: NastaveniaHladania,
}

impl KonfigMarian {
    /// Nastavenia zo súboru modelu druhu „marian“.
    pub fn zo_suboru(subor: &SuborModelu) -> Result<Self, Chyba> {
        if subor.druh() != "marian" {
            return Err(Chyba::Format(format!(
                "nie je model Marian (druh „{}“)",
                subor.druh()
            )));
        }
        Self::z_json(subor.konfig().unwrap_or(&Map::new()))
    }

    /// Prečíta „config“ hlavičky; poškodené nastavenia sú chyba formátu.
    pub fn z_json(konfig: &Map<String, Value>) -> Result<Self, Chyba> {
        let povinne = |kluc: &str| match konfig.get(kluc) {
            None | Some(Value::Null) => Err(chyba(&format!("chýba config.{kluc}"))),
            Some(v) => cele(v, kluc),
        };
        let mut specialne = HashMap::new();
        if let Some(Value::Object(tokeny)) = konfig.get("special_tokens") {
            for (text, id) in tokeny {
                specialne.insert(text.clone(), cele(id, "special_tokens")?);
            }
        }
        let koniec = povinne("eos_id")?;
        let zaciatok = povinne("decoder_start_id")?;
        let prazdne = Map::new();
        let g = match konfig.get("generation") {
            Some(Value::Object(g)) => g,
            _ => &prazdne,
        };
        let hladanie = Hladanie {
            luce: volitelne(g, "num_beams", cele)?.unwrap_or(4),
            max_dlzka: volitelne(g, "max_length", cele)?.unwrap_or(512),
            penalizacia_dlzky: volitelne(g, "length_penalty", desatinne)?.unwrap_or(1.0),
            predcasne_ukoncenie: match g.get("early_stopping") {
                None | Some(Value::Null) => PredcasneUkoncenie::Heuristika,
                Some(Value::Bool(true)) => PredcasneUkoncenie::Vzdy,
                Some(Value::Bool(false)) => PredcasneUkoncenie::Heuristika,
                Some(Value::String(s)) if s == "never" => PredcasneUkoncenie::Nikdy,
                Some(ine) => {
                    return Err(chyba(&format!("early_stopping {ine} nie je podporované")))
                }
            },
            zakazane: zoznam(g.get("bad_tokens"), "bad_tokens")?,
            vynuteny_koniec: zoznam(g.get("forced_eos"), "forced_eos")?,
            renormalizovat: volitelne(g, "renormalize", logicke)?.unwrap_or(false),
        };
        let aktivacia = volitelne(konfig, "activation", text)?.unwrap_or_else(|| "swish".into());
        let surove = Surove {
            d_model: povinne("d_model")?,
            vrstvy_kodera: povinne("encoder_layers")?,
            vrstvy_dekodera: povinne("decoder_layers")?,
            hlavy_kodera: povinne("encoder_heads")?,
            hlavy_dekodera: povinne("decoder_heads")?,
            ffn_kodera: povinne("encoder_ffn")?,
            ffn_dekodera: povinne("decoder_ffn")?,
            velkost_slovnika: povinne("vocab_size")?,
            max_pozicii: povinne("max_positions")?,
            skalovat_vektory: volitelne(konfig, "scale_embedding", logicke)?.unwrap_or(true),
            epsilon_normy: volitelne(konfig, "layer_norm_eps", desatinne)?.unwrap_or(1e-5),
            id_vyplne: povinne("pad_id")?,
            id_konca: koniec,
            id_neznameho: povinne("unk_id")?,
            id_zaciatku_dekodera: zaciatok,
            cielova_znacka: volitelne(konfig, "target_token", text)?,
            par: volitelne(konfig, "pair", text)?,
        };
        over(surove, aktivacia, specialne, hladanie)
    }
}

/// Hodnoty, ako sú v JSON (pred overením rozsahov).
struct Surove {
    d_model: i32,
    vrstvy_kodera: i32,
    vrstvy_dekodera: i32,
    hlavy_kodera: i32,
    hlavy_dekodera: i32,
    ffn_kodera: i32,
    ffn_dekodera: i32,
    velkost_slovnika: i32,
    max_pozicii: i32,
    skalovat_vektory: bool,
    epsilon_normy: f32,
    id_vyplne: i32,
    id_konca: i32,
    id_neznameho: i32,
    id_zaciatku_dekodera: i32,
    cielova_znacka: Option<String>,
    par: Option<String>,
}

struct Hladanie {
    luce: i32,
    max_dlzka: i32,
    penalizacia_dlzky: f32,
    predcasne_ukoncenie: PredcasneUkoncenie,
    zakazane: Vec<i32>,
    vynuteny_koniec: Vec<i32>,
    renormalizovat: bool,
}

// rovnaké podmienky ako MarianConfig.Validate v IRIS
fn over(
    s: Surove,
    aktivacia: String,
    specialne: HashMap<String, i32>,
    g: Hladanie,
) -> Result<KonfigMarian, Chyba> {
    let poziadaj = |podmienka: bool, co: &str| if podmienka { Ok(()) } else { Err(chyba(co)) };
    poziadaj(
        s.d_model > 0
            && s.vrstvy_kodera > 0
            && s.vrstvy_dekodera > 0
            && s.ffn_kodera > 0
            && s.ffn_dekodera > 0,
        "rozmery musia byť kladné",
    )?;
    poziadaj(
        s.hlavy_kodera > 0
            && s.hlavy_dekodera > 0
            && s.d_model % s.hlavy_kodera == 0
            && s.d_model % s.hlavy_dekodera == 0,
        "d_model musí byť deliteľný počtom hláv",
    )?;
    poziadaj(
        s.velkost_slovnika > 0 && s.max_pozicii > 0,
        "slovník a pozície nesmú byť prázdne",
    )?;
    let aktivacia = match aktivacia.as_str() {
        "swish" | "silu" => Aktivacia::Swish,
        "relu" => Aktivacia::Relu,
        ine => {
            return Err(chyba(&format!(
                "aktivácia {ine} nie je podporovaná (swish, silu, relu)"
            )))
        }
    };
    let token = |id: i32| {
        u32::try_from(id)
            .ok()
            .filter(|&id| id < s.velkost_slovnika as u32)
    };
    let (Some(vypln), Some(koniec), Some(neznamy), Some(zaciatok)) = (
        token(s.id_vyplne),
        token(s.id_konca),
        token(s.id_neznameho),
        token(s.id_zaciatku_dekodera),
    ) else {
        return Err(chyba("špeciálne tokeny musia ležať v slovníku"));
    };
    let specialne = specialne
        .into_iter()
        .map(|(text, id)| token(id).map(|id| (text, id)))
        .collect::<Option<HashMap<_, _>>>()
        .ok_or_else(|| chyba("špeciálne tokeny musia ležať v slovníku"))?;
    if let Some(znacka) = &s.cielova_znacka {
        poziadaj(
            znacka.starts_with(">>") && znacka.ends_with("<<") && specialne.contains_key(znacka),
            &format!(
                "značka cieľa {znacka} musí vyzerať ako >>xxx<< a byť špeciálnym tokenom modelu"
            ),
        )?;
    }
    let zoznam_tokenov = |ids: &[i32]| ids.iter().map(|&id| token(id)).collect::<Option<Vec<_>>>();
    let (Some(zakazane), Some(vynuteny_koniec)) = (
        zoznam_tokenov(&g.zakazane),
        zoznam_tokenov(&g.vynuteny_koniec),
    ) else {
        return Err(chyba("zakázané a vynútené tokeny musia ležať v slovníku"));
    };
    poziadaj(g.luce >= 1, "num_beams musí byť aspoň 1")?;
    poziadaj(
        g.max_dlzka >= 2 && g.max_dlzka - 1 <= s.max_pozicii,
        &format!("max_length musí byť 2 až {}", i64::from(s.max_pozicii) + 1),
    )?;
    poziadaj(
        g.penalizacia_dlzky.is_finite(),
        "length_penalty musí byť číslo",
    )?;
    Ok(KonfigMarian {
        d_model: s.d_model as usize,
        vrstvy_kodera: s.vrstvy_kodera as usize,
        vrstvy_dekodera: s.vrstvy_dekodera as usize,
        hlavy_kodera: s.hlavy_kodera as usize,
        hlavy_dekodera: s.hlavy_dekodera as usize,
        ffn_kodera: s.ffn_kodera as usize,
        ffn_dekodera: s.ffn_dekodera as usize,
        velkost_slovnika: s.velkost_slovnika as usize,
        max_pozicii: s.max_pozicii as usize,
        aktivacia,
        skalovat_vektory: s.skalovat_vektory,
        epsilon_normy: s.epsilon_normy,
        id_vyplne: vypln,
        id_konca: koniec,
        id_neznameho: neznamy,
        id_zaciatku_dekodera: zaciatok,
        specialne_tokeny: specialne,
        cielova_znacka: s.cielova_znacka,
        par: s.par,
        hladanie: NastaveniaHladania {
            luce: g.luce as usize,
            max_dlzka: g.max_dlzka as usize,
            penalizacia_dlzky: g.penalizacia_dlzky,
            predcasne_ukoncenie: g.predcasne_ukoncenie,
            zakazane,
            vynuteny_koniec,
            renormalizovat: g.renormalizovat,
            id_konca: koniec,
            id_zaciatku: zaciatok,
        },
    })
}

fn chyba(co: &str) -> Chyba {
    Chyba::Format(format!("model Marian: {co}"))
}

/// Celé číslo v rozsahu int32 (1.0, „9“ ani 3e9 nie sú).
fn cele(hodnota: &Value, kluc: &str) -> Result<i32, Chyba> {
    hodnota
        .as_i64()
        .and_then(|v| i32::try_from(v).ok())
        .ok_or_else(|| chyba(&format!("config.{kluc} nie je celé číslo")))
}

/// Číslo float32 (konečné, ako ho číta System.Text.Json); text nie je číslo.
fn desatinne(hodnota: &Value, kluc: &str) -> Result<f32, Chyba> {
    hodnota
        .as_f64()
        .map(|v| v as f32)
        .filter(|v| v.is_finite())
        .ok_or_else(|| chyba(&format!("config.{kluc} nie je číslo")))
}

fn logicke(hodnota: &Value, kluc: &str) -> Result<bool, Chyba> {
    hodnota
        .as_bool()
        .ok_or_else(|| chyba(&format!("config.{kluc} nie je true ani false")))
}

fn text(hodnota: &Value, kluc: &str) -> Result<String, Chyba> {
    hodnota
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| chyba(&format!("config.{kluc} nie je text")))
}

/// Hodnota, ktorá môže chýbať (aj `null` = chýba).
fn volitelne<T>(
    objekt: &Map<String, Value>,
    kluc: &str,
    citaj: fn(&Value, &str) -> Result<T, Chyba>,
) -> Result<Option<T>, Chyba> {
    match objekt.get(kluc) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => citaj(v, kluc).map(Some),
    }
}

/// Pole celých čísel; iná hodnota než pole = prázdne (ako v IRIS), `null` v poli je chyba.
fn zoznam(hodnota: Option<&Value>, kluc: &str) -> Result<Vec<i32>, Chyba> {
    match hodnota {
        Some(Value::Array(pole)) => pole.iter().map(|v| cele(v, kluc)).collect(),
        _ => Ok(Vec::new()),
    }
}
