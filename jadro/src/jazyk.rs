//! Register jazykov – jediný zdroj pravdy o jazykoch v Komete.
//!
//! Každý jazyk má kód ISO 639-1 (alebo základ BCP 47, napr. „fil“), kódy ISO 639-2/B
//! (ako ich čakajú MKV a prehrávače, napr. „cze“) a 639-2/T (MP4 `mdhd`, napr. „ces“),
//! slovenský názov a písmo. Používajú ho jazykové stopy, titulky, názvy videí z YouTube,
//! spájanie (MKV/MP4), doplnenie titulkov aj okno (zoznam jazykov v odpovedi `init`).
//! Pripravuje sa naň aj prekladač titulkov a vrstva titulkov.
//!
//! Register zachováva správanie Komety 2.7: jazyky s `v_suboroch: false` sa zatiaľ do súborov
//! zapisujú ako „und“ a z kódov v súbore sa nerozpoznávajú (ich kódy 639-2 sú tu pre budúce
//! použitie). Zapnúť ich je samostatná zmena, lebo zmení značky jazykov v uložených súboroch.

/// Písmo jazyka (napr. na kontrolu, či názov od YouTube je naozaj v danom jazyku).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pismo {
    Latinka,
    Cyrilika,
    /// iné písmo (grécke, arabské, hebrejské, indické, čínske…)
    Ine,
}

/// Jeden jazyk registra.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Jazyk {
    /// ISO 639-1 (malými písmenami), pri jazykoch bez neho základ BCP 47 (napr. „fil“)
    pub kod: &'static str,
    /// ISO 639-2/B – tvar pre MKV, FFmpeg a väčšinu prehrávačov
    pub b: &'static str,
    /// ISO 639-2/T – tvar pre MP4 (`mdhd`); pri väčšine jazykov rovnaký ako /B
    pub t: &'static str,
    /// slovenský názov (None = Kometa ho zatiaľ neukazuje, použije sa názov zo zdroja)
    pub nazov: Option<&'static str>,
    pub pismo: Pismo,
    /// Kometa jazyk zapisuje do súborov kódom 639-2/B a rozpoznáva ho z kódu v súbore
    pub v_suboroch: bool,
}

const fn j(
    kod: &'static str,
    b: &'static str,
    t: &'static str,
    nazov: &'static str,
    pismo: Pismo,
    v_suboroch: bool,
) -> Jazyk {
    Jazyk {
        kod,
        b,
        t,
        nazov: Some(nazov),
        pismo,
        v_suboroch,
    }
}

/// Jazyk len s kódmi (bez slovenského názvu) – Kometa ho pozná len pri prevode 639-2/T ↔ /B.
const fn k(kod: &'static str, b: &'static str, t: &'static str, pismo: Pismo) -> Jazyk {
    Jazyk {
        kod,
        b,
        t,
        nazov: None,
        pismo,
        v_suboroch: false,
    }
}

use Pismo::{Cyrilika as C, Ine as I, Latinka as L};

/// Všetky jazyky. Na poradí záleží pri spätnom hľadaní kódu (napr. „nor“ → „no“, nie „nb“).
pub const JAZYKY: &[Jazyk] = &[
    j("cs", "cze", "ces", "Čeština", L, true),
    j("sk", "slo", "slk", "Slovenčina", L, true),
    j("en", "eng", "eng", "Angličtina", L, true),
    j("pl", "pol", "pol", "Poľština", L, true),
    j("hu", "hun", "hun", "Maďarčina", L, true),
    j("ru", "rus", "rus", "Ruština", C, true),
    j("uk", "ukr", "ukr", "Ukrajinčina", C, true),
    j("be", "bel", "bel", "Bieloruština", C, false),
    j("de", "ger", "deu", "Nemčina", L, true),
    j("fr", "fre", "fra", "Francúzština", L, true),
    j("es", "spa", "spa", "Španielčina", L, true),
    j("it", "ita", "ita", "Taliančina", L, true),
    j("pt", "por", "por", "Portugalčina", L, true),
    j("nl", "dut", "nld", "Holandčina", L, true),
    j("ro", "rum", "ron", "Rumunčina", L, true),
    j("bg", "bul", "bul", "Bulharčina", C, true),
    j("hr", "hrv", "hrv", "Chorvátčina", L, true),
    j("sr", "srp", "srp", "Srbčina", C, true),
    j("sl", "slv", "slv", "Slovinčina", L, true),
    j("el", "gre", "ell", "Gréčtina", I, true),
    j("tr", "tur", "tur", "Turečtina", L, true),
    j("ar", "ara", "ara", "Arabčina", I, true),
    j("he", "heb", "heb", "Hebrejčina", I, true),
    j("fa", "per", "fas", "Perzština", I, true),
    j("hi", "hin", "hin", "Hindčina", I, true),
    j("bn", "ben", "ben", "Bengálčina", I, false),
    j("ur", "urd", "urd", "Urdčina", I, false),
    j("ta", "tam", "tam", "Tamilčina", I, false),
    j("te", "tel", "tel", "Telugčina", I, false),
    j("ml", "mal", "mal", "Malajálamčina", I, false),
    j("mr", "mar", "mar", "Maráthčina", I, false),
    j("id", "ind", "ind", "Indonézština", L, true),
    j("ms", "may", "msa", "Malajčina", L, false),
    j("fil", "fil", "fil", "Filipínčina", L, false),
    j("th", "tha", "tha", "Thajčina", I, true),
    j("vi", "vie", "vie", "Vietnamčina", L, true),
    j("ja", "jpn", "jpn", "Japončina", I, true),
    j("ko", "kor", "kor", "Kórejčina", I, true),
    j("zh", "chi", "zho", "Čínština", I, true),
    j("sv", "swe", "swe", "Švédčina", L, true),
    j("da", "dan", "dan", "Dánčina", L, true),
    j("no", "nor", "nor", "Nórčina", L, true),
    // bokmål sa zapisuje ako všeobecná nórčina (nor) – tak ho poznajú prehrávače
    j("nb", "nor", "nor", "Nórčina", L, true),
    j("fi", "fin", "fin", "Fínčina", L, true),
    j("lt", "lit", "lit", "Litovčina", L, false),
    j("lv", "lav", "lav", "Lotyština", L, false),
    j("et", "est", "est", "Estónčina", L, false),
    j("kk", "kaz", "kaz", "Kazaština", C, false),
    k("sq", "alb", "sqi", L),
    k("hy", "arm", "hye", I),
    k("eu", "baq", "eus", L),
    k("my", "bur", "mya", I),
    k("ka", "geo", "kat", I),
    k("is", "ice", "isl", L),
    k("mk", "mac", "mkd", C),
    k("cy", "wel", "cym", L),
    k("bo", "tib", "bod", I),
];

/// Slovenské názvy jazykov s regiónom alebo písmom (BCP 47 malými písmenami).
const VARIANTY: &[(&str, &str)] = &[
    ("en-us", "Angličtina (USA)"),
    ("en-gb", "Angličtina (Británia)"),
    ("en-in", "Angličtina (India)"),
    ("en-au", "Angličtina (Austrália)"),
    ("en-ca", "Angličtina (Kanada)"),
    ("fr-ca", "Francúzština (Kanada)"),
    ("es-419", "Španielčina (Latinská Amerika)"),
    ("es-us", "Španielčina (USA)"),
    ("es-es", "Španielčina (Španielsko)"),
    ("es-mx", "Španielčina (Mexiko)"),
    ("pt-br", "Portugalčina (Brazília)"),
    ("pt-pt", "Portugalčina (Portugalsko)"),
    ("zh-hans", "Čínština (zjednodušená)"),
    ("zh-hant", "Čínština (tradičná)"),
    ("zh-cn", "Čínština (Čína)"),
    ("zh-tw", "Čínština (Taiwan)"),
];

/// Naše jazyky v poradí CZ → SK → EN (titulky, predvolené poradie názvov videí).
pub const NASE: [&str; 3] = ["cs", "sk", "en"];

/// Predvolené poradie jazykových stôp: CZ, SK, EN, PL, HU, RU – ostatné vybrané idú za nimi.
pub const PRIORITA: [&str; 6] = [NASE[0], NASE[1], NASE[2], "pl", "hu", "ru"];

/// Jazyky, v ktorých YouTube najčastejšie dabuje (a naše) – ponuka v okne (karta Jazyky).
pub const BEZNE: [&str; 36] = [
    "cs", "sk", "en", "en-US", "en-GB", "pl", "hu", "ru", "uk", "de", "fr", "es", "it", "pt",
    "pt-BR", "nl", "ro", "hr", "sl", "sr", "bg", "el", "tr", "ar", "he", "hi", "id", "vi", "th",
    "ja", "ko", "zh", "sv", "da", "no", "fi",
];

/// Základ kódu jazyka: malými písmenami, bez regiónu (napr. „en-US“, „en_us“ → „en“).
pub fn zaklad(kod: &str) -> String {
    kod.trim()
        .split(['-', '_'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// Jazyk podľa kódu ISO 639-1 (alebo BCP 47 – rozhoduje základ, napr. „cs-CZ“ → čeština).
pub fn podla_kodu(kod: &str) -> Option<&'static Jazyk> {
    let z = zaklad(kod);
    JAZYKY.iter().find(|x| x.kod == z)
}

/// Písmo jazyka (None = jazyk register nepozná).
pub fn pismo(kod: &str) -> Option<Pismo> {
    podla_kodu(kod).map(|x| x.pismo)
}

/// Jazyk ISO 639-1 (alebo s regiónom, napr. „en-US“) → ISO 639-2/B, ako ho čakajú prehrávače
/// v MKV/MP4. Kód 639-2/T sa prevedie na /B (napr. „ces“ → „cze“), iný trojpísmenový kód ostane,
/// neznámy jazyk je „und“.
pub fn iso639_2(kod: &str) -> String {
    let z = zaklad(kod);
    if let Some(x) = JAZYKY.iter().find(|x| x.v_suboroch && x.kod == z) {
        return x.b.to_string();
    }
    if let Some(x) = JAZYKY.iter().find(|x| x.t != x.b && x.t == z) {
        return x.b.to_string();
    }
    if z.len() == 3 {
        z
    } else {
        "und".into()
    }
}

/// ISO 639-2/B → /T pre MP4 `mdhd` (napr. „cze“ → „ces“); ostatné kódy ostanú.
pub fn iso639_2t(b: &str) -> String {
    JAZYKY
        .iter()
        .find(|x| x.t != x.b && x.b == b)
        .map_or(b, |x| x.t)
        .to_string()
}

/// Dvojpísmenový kód jazyka zo stopy súboru (MKV „cze“, MP4 „ces“, BCP 47 „cs-CZ“…).
/// Neznámy trojpísmenový kód (aj „und“) ostane, ako je.
pub fn iso639_1(kod: &str) -> String {
    let z = zaklad(kod);
    if z.len() == 2 || z.is_empty() {
        return z;
    }
    JAZYKY
        .iter()
        .find(|x| x.v_suboroch && x.kod.len() == 2 && (x.b == z || x.t == z))
        .map_or(z.clone(), |x| x.kod.to_string())
}

fn nazov_kodu(k: &str) -> Option<&'static str> {
    VARIANTY
        .iter()
        .find(|(x, _)| *x == k)
        .map(|(_, n)| *n)
        .or_else(|| JAZYKY.iter().find(|x| x.kod == k).and_then(|x| x.nazov))
}

/// Pekný slovenský názov jazyka (napr. „en-US“ → „Angličtina (USA)“, „cs-CZ“ → „Čeština (CZ)“,
/// „en-desc“ → „Angličtina – zvukový popis“). Neznámy jazyk dostane názov zo zdroja, inak kód.
pub fn nazov(kod: &str, zo_zdroja: &str) -> String {
    if kod.is_empty() {
        return if zo_zdroja.is_empty() {
            "Pôvodná stopa".into()
        } else {
            zo_zdroja.into()
        };
    }
    let mut c = kod.to_lowercase();
    let mut pripona = "";
    if let Some(z) = c.strip_suffix("-desc") {
        c = z.to_string();
        pripona = " – zvukový popis";
    }
    let meno = nazov_kodu(&c).map(str::to_string).or_else(|| {
        let (zaklad, region) = c.split_once('-')?;
        Some(format!(
            "{} ({})",
            nazov_kodu(zaklad)?,
            region.to_uppercase()
        ))
    });
    meno.unwrap_or_else(|| {
        if zo_zdroja.is_empty() {
            kod.to_string()
        } else {
            zo_zdroja.to_string()
        }
    }) + pripona
}

/// Ponuka jazykov pre okno: [kód, slovenský názov] v poradí [`BEZNE`].
pub fn bezne() -> Vec<(&'static str, String)> {
    BEZNE.iter().map(|k| (*k, nazov(k, ""))).collect()
}

#[cfg(test)]
mod testy {
    use super::*;

    #[test]
    fn kody_su_jedinecne_a_spravne() {
        for (i, x) in JAZYKY.iter().enumerate() {
            assert!(
                x.kod.len() == 2 || x.kod.len() == 3,
                "{}: kód musí mať 2–3 písmená",
                x.kod
            );
            assert!(x.kod.bytes().all(|c| c.is_ascii_lowercase()), "{}", x.kod);
            for c in [x.b, x.t] {
                assert!(
                    c.len() == 3 && c.bytes().all(|c| c.is_ascii_lowercase()),
                    "{}: {c}",
                    x.kod
                );
            }
            assert!(
                JAZYKY[..i].iter().all(|y| y.kod != x.kod),
                "{} je dvakrát",
                x.kod
            );
        }
        for (v, _) in VARIANTY {
            let z = v.split('-').next().unwrap();
            assert!(podla_kodu(z).is_some_and(|x| x.nazov.is_some()), "{v}");
        }
    }

    #[test]
    fn prevody_kodov() {
        assert_eq!(iso639_2("cs"), "cze");
        assert_eq!(iso639_2("cs-CZ"), "cze");
        assert_eq!(iso639_2("SK"), "slo");
        assert_eq!(iso639_2("nb"), "nor");
        assert_eq!(iso639_2("fa"), "per");
        assert_eq!(iso639_2("deu"), "ger");
        assert_eq!(iso639_2("sqi"), "alb");
        assert_eq!(iso639_2("fil"), "fil");
        assert_eq!(iso639_2("kk"), "und"); // zatiaľ nie v súboroch (správanie 2.7)
        assert_eq!(iso639_2("xx"), "und");
        assert_eq!(iso639_2t("cze"), "ces");
        assert_eq!(iso639_2t("per"), "fas");
        assert_eq!(iso639_2t("eng"), "eng");
        assert_eq!(iso639_2t("und"), "und");
        assert_eq!(iso639_1("ger"), "de");
        assert_eq!(iso639_1("deu"), "de");
        assert_eq!(iso639_1("nor"), "no");
        assert_eq!(iso639_1("chi"), "zh");
        assert_eq!(iso639_1("fas"), "fa");
        assert_eq!(iso639_1("kaz"), "kaz");
        assert_eq!(iso639_1("msa"), "msa");
        assert_eq!(iso639_1(""), "");
        // tam a späť pre všetky jazyky zapisované do súborov
        for x in JAZYKY.iter().filter(|x| x.v_suboroch && x.kod.len() == 2) {
            let b = iso639_2(x.kod);
            assert_eq!(b, x.b);
            let spat = iso639_1(&b);
            assert!(spat == x.kod || x.kod == "nb" && spat == "no", "{}", x.kod);
            assert_eq!(iso639_1(&iso639_2t(&b)), spat);
        }
    }

    #[test]
    fn zaklad_a_pismo() {
        assert_eq!(zaklad(" en-US "), "en");
        assert_eq!(zaklad("pt_BR"), "pt");
        assert_eq!(zaklad("ZH-Hans"), "zh");
        assert_eq!(pismo("ru"), Some(Pismo::Cyrilika));
        assert_eq!(pismo("cs-CZ"), Some(Pismo::Latinka));
        assert_eq!(pismo("ja"), Some(Pismo::Ine));
        assert_eq!(pismo("xx"), None);
        assert_eq!(podla_kodu("cs").and_then(|x| x.nazov), Some("Čeština"));
    }

    #[test]
    fn nazvy() {
        assert_eq!(nazov("cs", ""), "Čeština");
        assert_eq!(nazov("en-GB", ""), "Angličtina (Británia)");
        assert_eq!(nazov("de-AT", ""), "Nemčina (AT)");
        assert_eq!(nazov("en-us-desc", ""), "Angličtina (USA) – zvukový popis");
        assert_eq!(nazov("sq", "Albanian"), "Albanian");
        assert_eq!(nazov("xx", ""), "xx");
        // ponuka okna – rovnaké názvy ako mala tabuľka v ui/src/lib/jazyky.ts (2.7)
        let b = bezne();
        assert_eq!(b.len(), 36);
        assert_eq!(b[0], ("cs", "Čeština".to_string()));
        assert_eq!(b[3], ("en-US", "Angličtina (USA)".to_string()));
        assert_eq!(b[14], ("pt-BR", "Portugalčina (Brazília)".to_string()));
        assert!(b
            .iter()
            .all(|(k, n)| n != k && !n.contains('(') || k.contains('-')));
        assert_eq!(PRIORITA, ["cs", "sk", "en", "pl", "hu", "ru"]);
        assert_eq!(NASE, ["cs", "sk", "en"]);
    }
}
