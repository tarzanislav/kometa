//! Mená súborov podľa značiek – vzor ako `{interpret}/{album} ({rok})/{cislo} - {nazov}` – a
//! opačne značky z názvu súboru.
//!
//! Výsledné mená sú bezpečné v každom systéme: znaky zakázané vo Windows (`\ / : * ? " < > |`)
//! sa nahradia, rezervované mená (`CON`, `NUL`, `COM1`…) dostanú podčiarkovník, bodky a medzery
//! na konci zmiznú (Windows by ich potichu odrezal) a každá časť cesty má rozumnú dĺžku.

use super::znacky::Znacky;
use std::path::PathBuf;

/// Predvolený vzor triedenia.
pub const VZOR_PREDVOLENY: &str = "{interpret_albumu}/{album} ({rok})/{cislo} - {nazov}";

/// Zástupné mená vo vzore.
pub const ZASTUPNE: [&str; 9] = [
    "interpret",
    "interpret_albumu",
    "album",
    "rok",
    "zaner",
    "cislo",
    "disk",
    "nazov",
    "subor",
];

/// Najviac znakov jednej časti cesty (priečinka alebo mena súboru bez prípony).
pub const NAJVIAC_ZNAKOV: usize = 120;

/// Rezervované mená zariadení vo Windows – nesmú byť menom súboru ani s príponou.
fn rezervovane(meno: &str) -> bool {
    let kmen = meno.split('.').next().unwrap_or("").trim_end();
    let k = kmen.to_ascii_uppercase();
    if matches!(
        k.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    let mut z = kmen.chars();
    let pred: String = z.by_ref().take(3).collect::<String>().to_ascii_uppercase();
    let cislo: String = z.collect();
    (pred == "COM" || pred == "LPT")
        && matches!(
            cislo.as_str(),
            "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
        )
}

/// Hodnota značky do mena: zakázané znaky sa nahradia (lomka je oddeľovač priečinkov, preto
/// „AC/DC“ → „AC-DC“), riadiace znaky zmiznú.
pub fn bezpecna_hodnota(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    for c in t.chars() {
        match c {
            '/' | '\\' | '|' => out.push('-'),
            ':' => out.push_str(" -"),
            '"' => out.push('\''),
            '*' | '?' | '<' | '>' => {}
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    zluc_medzery(&out)
}

fn zluc_medzery(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Jedna časť cesty: bez prázdnych zátvoriek a visiacich oddeľovačov, bez bodiek a medzier na
/// konci, nie rezervované meno, nanajvýš [`NAJVIAC_ZNAKOV`] znakov.
pub fn bezpecna_cast(t: &str) -> String {
    let mut s = zluc_medzery(&bezpecna_hodnota(t));
    // prázdne zátvorky po chýbajúcej značke: „Album ()“ → „Album“
    loop {
        let pred = s.clone();
        for z in ["()", "[]", "( )", "[ ]"] {
            s = s.replace(z, "");
        }
        s = zluc_medzery(&s);
        if s == pred {
            break;
        }
    }
    // visiace oddeľovače po chýbajúcej značke: „ - Názov“, „01 - “
    let okraj = |c: char| c == '-' || c == '_' || c == ',' || c == ';' || c.is_whitespace();
    s = s.trim_matches(okraj).to_string();
    while s.contains(" - - ") {
        s = s.replace(" - - ", " - ");
    }
    if s.chars().count() > NAJVIAC_ZNAKOV {
        s = s.chars().take(NAJVIAC_ZNAKOV).collect();
    }
    s = s
        .trim_end_matches(|c: char| c == '.' || c.is_whitespace())
        .trim_start()
        .to_string();
    if s.is_empty() || s == "." || s == ".." {
        s = "_".into();
    }
    if rezervovane(&s) {
        s.push('_');
    }
    s
}

/// Text bez diakritiky (pre autorádiá a staré prehrávače): „Ťažká Ľúbosť“ → „Tazka Lubost“.
/// Typografické znaky sa nahradia obyčajnými; písmená iných abecied ostanú.
pub fn bez_diakritiky(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    for c in t.chars() {
        if c.is_ascii() {
            out.push(c);
            continue;
        }
        let n: &str = match c {
            'á' | 'ä' | 'à' | 'â' | 'ã' | 'å' | 'ā' | 'ă' | 'ą' => "a",
            'Á' | 'Ä' | 'À' | 'Â' | 'Ã' | 'Å' | 'Ā' | 'Ă' | 'Ą' => "A",
            'č' | 'ć' | 'ç' | 'ĉ' | 'ċ' => "c",
            'Č' | 'Ć' | 'Ç' | 'Ĉ' | 'Ċ' => "C",
            'ď' | 'đ' => "d",
            'Ď' | 'Đ' => "D",
            'é' | 'ě' | 'è' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' => "e",
            'É' | 'Ě' | 'È' | 'Ê' | 'Ë' | 'Ē' | 'Ė' | 'Ę' => "E",
            'ğ' | 'ĝ' | 'ġ' | 'ģ' => "g",
            'Ğ' | 'Ĝ' | 'Ġ' | 'Ģ' => "G",
            'í' | 'ì' | 'î' | 'ï' | 'ī' | 'į' | 'ı' => "i",
            'Í' | 'Ì' | 'Î' | 'Ï' | 'Ī' | 'Į' | 'İ' => "I",
            'ĺ' | 'ľ' | 'ł' | 'ļ' => "l",
            'Ĺ' | 'Ľ' | 'Ł' | 'Ļ' => "L",
            'ň' | 'ń' | 'ñ' | 'ņ' => "n",
            'Ň' | 'Ń' | 'Ñ' | 'Ņ' => "N",
            'ó' | 'ô' | 'ö' | 'ő' | 'ò' | 'õ' | 'ø' | 'ō' => "o",
            'Ó' | 'Ô' | 'Ö' | 'Ő' | 'Ò' | 'Õ' | 'Ø' | 'Ō' => "O",
            'ŕ' | 'ř' => "r",
            'Ŕ' | 'Ř' => "R",
            'š' | 'ś' | 'ş' | 'ș' | 'ŝ' => "s",
            'Š' | 'Ś' | 'Ş' | 'Ș' | 'Ŝ' => "S",
            'ť' | 'ţ' | 'ț' => "t",
            'Ť' | 'Ţ' | 'Ț' => "T",
            'ú' | 'ů' | 'ü' | 'ű' | 'ù' | 'û' | 'ū' | 'ų' => "u",
            'Ú' | 'Ů' | 'Ü' | 'Ű' | 'Ù' | 'Û' | 'Ū' | 'Ų' => "U",
            'ý' | 'ÿ' => "y",
            'Ý' | 'Ÿ' => "Y",
            'ž' | 'ź' | 'ż' => "z",
            'Ž' | 'Ź' | 'Ż' => "Z",
            'ß' => "ss",
            'æ' => "ae",
            'Æ' => "AE",
            'œ' => "oe",
            'Œ' => "OE",
            'þ' => "th",
            'Þ' => "Th",
            'ð' => "d",
            'Ð' => "D",
            '–' | '—' | '‒' | '−' => "-",
            '‘' | '’' | '‚' | '´' | '`' => "'",
            '“' | '”' | '„' | '«' | '»' => "\"",
            '…' => "...",
            '\u{a0}' => " ",
            c => {
                out.push(c);
                continue;
            }
        };
        out.push_str(n);
    }
    out
}

/// Hodnota zástupného mena. `subor` je pôvodný názov súboru bez prípony.
fn hodnota(meno: &str, z: &Znacky, subor: &str) -> Option<String> {
    let alebo = |x: &str, nahrada: &str| {
        if x.trim().is_empty() {
            nahrada.to_string()
        } else {
            x.trim().to_string()
        }
    };
    Some(match meno {
        "interpret" => alebo(
            &z.interpret,
            &alebo(&z.interpret_albumu, "Neznámy interpret"),
        ),
        "interpret_albumu" => alebo(
            &z.interpret_albumu,
            &alebo(&z.interpret, "Neznámy interpret"),
        ),
        "album" => alebo(&z.album, "Neznámy album"),
        "rok" => z
            .rok_cislom()
            .map(|r| r.to_string())
            .unwrap_or_else(|| z.rok.trim().to_string()),
        "zaner" => alebo(&z.zaner, "Neznámy žáner"),
        "cislo" => z.cislo.map(|c| format!("{c:02}")).unwrap_or_default(),
        "disk" => z.disk.map(|d| d.to_string()).unwrap_or_default(),
        "nazov" => alebo(&z.nazov, subor),
        "subor" => subor.to_string(),
        _ => return None,
    })
}

/// Chyba vo vzore pre človeka, alebo `None`, keď je vzor v poriadku.
pub fn chyba_vzoru(vzor: &str) -> Option<String> {
    if vzor.trim().is_empty() {
        return Some("Vzor je prázdny.".into());
    }
    let mut zvysok = vzor;
    while let Some(z) = zvysok.find('{') {
        let Some(k) = zvysok[z..].find('}') else {
            return Some("Vo vzore chýba zatváracia zátvorka }.".into());
        };
        let meno = &zvysok[z + 1..z + k];
        if !ZASTUPNE.contains(&meno) {
            return Some(format!("Neznáme zástupné meno {{{meno}}}."));
        }
        zvysok = &zvysok[z + k + 1..];
    }
    if !vzor.contains("{nazov}") && !vzor.contains("{subor}") && !vzor.contains("{cislo}") {
        return Some("Do mena súboru patrí aspoň {nazov}, {cislo} alebo {subor}.".into());
    }
    None
}

/// Relatívna cesta výsledku (bez prípony) podľa vzoru a značiek. Chýbajúce značky dostanú
/// náhradu („Neznámy interpret“), prázdne zátvorky a visiace pomlčky zmiznú.
pub fn podla_vzoru(vzor: &str, z: &Znacky, subor: &str, bez_diakr: bool) -> PathBuf {
    let mut cesta = PathBuf::new();
    let casti: Vec<&str> = vzor
        .split(['/', '\\'])
        .filter(|c| !c.trim().is_empty())
        .collect();
    for cast in &casti {
        let mut t = String::new();
        let mut zvysok = *cast;
        while let Some(zac) = zvysok.find('{') {
            t.push_str(&zvysok[..zac]);
            match zvysok[zac..].find('}') {
                Some(k) => {
                    let meno = &zvysok[zac + 1..zac + k];
                    match hodnota(meno, z, subor) {
                        Some(h) => t.push_str(&bezpecna_hodnota(&h)),
                        None => t.push_str(&zvysok[zac..zac + k + 1]),
                    }
                    zvysok = &zvysok[zac + k + 1..];
                }
                None => {
                    t.push_str(&zvysok[zac..]);
                    zvysok = "";
                }
            }
        }
        t.push_str(zvysok);
        if bez_diakr {
            t = bez_diakritiky(&t);
        }
        cesta.push(bezpecna_cast(&t));
    }
    if cesta.as_os_str().is_empty() {
        cesta.push(bezpecna_cast(subor));
    }
    cesta
}

/// Mená pre porovnanie bez ohľadu na veľkosť písmen (Windows aj macOS ich nerozlišujú).
pub fn kluc_mena(p: &std::path::Path) -> String {
    p.to_string_lossy().to_lowercase()
}

/// Časť vzoru: text alebo zástupné meno.
#[derive(Debug, PartialEq)]
enum Kus<'a> {
    Text(&'a str),
    Meno(&'a str),
}

fn kusy(vzor: &str) -> Vec<Kus<'_>> {
    let mut v = vec![];
    let mut zvysok = vzor;
    while let Some(z) = zvysok.find('{') {
        let Some(k) = zvysok[z..].find('}') else {
            break;
        };
        if z > 0 {
            v.push(Kus::Text(&zvysok[..z]));
        }
        v.push(Kus::Meno(&zvysok[z + 1..z + k]));
        zvysok = &zvysok[z + k + 1..];
    }
    if !zvysok.is_empty() {
        v.push(Kus::Text(zvysok));
    }
    v
}

/// Priradí jednu časť vzoru k textu: zástupné meno zoberie text po najbližší ďalší text vzoru
/// (číslo len číslice). Bez zhody `None`.
fn prirad(kusy: &[Kus<'_>], text: &str, out: &mut Vec<(String, String)>) -> bool {
    let Some((prvy, zvysok)) = kusy.split_first() else {
        return text.trim().is_empty();
    };
    match prvy {
        Kus::Text(t) => {
            // text vzoru sa porovná bez ohľadu na medzery okolo
            let t = t.trim();
            let x = text.trim_start();
            if t.is_empty() {
                return prirad(zvysok, x, out);
            }
            match x.strip_prefix(t) {
                Some(r) => prirad(zvysok, r, out),
                None => false,
            }
        }
        Kus::Meno(m) => {
            let ciselne = matches!(*m, "cislo" | "disk" | "rok");
            let kandidati: Vec<usize> = match zvysok.first() {
                None => vec![text.len()],
                Some(Kus::Text(t)) if !t.trim().is_empty() => {
                    text.match_indices(t.trim()).map(|(i, _)| i).collect()
                }
                // dve zástupné mená za sebou: číslo zoberie číslice, inak sa nedá rozhodnúť
                _ => text
                    .char_indices()
                    .find(|(_, c)| !c.is_ascii_digit())
                    .map(|(i, _)| vec![i])
                    .unwrap_or_else(|| vec![text.len()]),
            };
            for k in kandidati {
                let h = text[..k].trim();
                if h.is_empty() || (ciselne && !h.chars().all(|c| c.is_ascii_digit())) {
                    continue;
                }
                let n = out.len();
                out.push((m.to_string(), h.to_string()));
                if prirad(zvysok, &text[k..], out) {
                    return true;
                }
                out.truncate(n);
            }
            false
        }
    }
}

/// Značky z cesty súboru podľa vzoru, napríklad `{cislo} - {interpret} - {nazov}` pre
/// „03 - Zlatá Kométa - Hviezdy.flac“. Vzor s lomkami sa priradí aj k priečinkom nad súborom
/// (`{interpret}/{album}/{cislo} {nazov}`). Vráti len značky, ktoré vzor obsahuje; bez zhody
/// `None`.
pub fn znacky_z_nazvu(cesta: &std::path::Path, vzor: &str) -> Option<Znacky> {
    let casti_vzoru: Vec<&str> = vzor
        .split(['/', '\\'])
        .filter(|c| !c.trim().is_empty())
        .collect();
    let mut casti_cesty: Vec<String> = vec![cesta.file_stem()?.to_string_lossy().into_owned()];
    let mut p = cesta.parent();
    while casti_cesty.len() < casti_vzoru.len() {
        let d = p?;
        casti_cesty.push(d.file_name()?.to_string_lossy().into_owned());
        p = d.parent();
    }
    casti_cesty.reverse();
    let mut z = Znacky::default();
    let mut nasiel = false;
    for (v, c) in casti_vzoru.iter().zip(&casti_cesty) {
        let mut out = vec![];
        if !prirad(&kusy(v), c, &mut out) {
            return None;
        }
        for (k, h) in out {
            nasiel = true;
            let cislo = || h.parse::<u32>().ok().filter(|n| *n > 0);
            match k.as_str() {
                "interpret" => z.interpret = h,
                "interpret_albumu" => z.interpret_albumu = h,
                "album" => z.album = h,
                "rok" => z.rok = h,
                "zaner" => z.zaner = h,
                "cislo" => z.cislo = cislo(),
                "disk" => z.disk = cislo(),
                "nazov" => z.nazov = h,
                _ => {}
            }
        }
    }
    nasiel.then_some(z)
}

/// Zástupné mená, ktoré vzor obsahuje (aby sa pri značkách z názvu prepísali len tie).
pub fn mena_vo_vzore(vzor: &str) -> Vec<String> {
    kusy(vzor)
        .into_iter()
        .filter_map(|k| match k {
            Kus::Meno(m) => Some(m.to_string()),
            Kus::Text(_) => None,
        })
        .collect()
}

#[cfg(test)]
mod skusky {
    use super::*;
    use std::path::Path;

    fn album() -> Znacky {
        Znacky {
            interpret: "Zlatá Kométa".into(),
            interpret_albumu: "Zlatá Kométa".into(),
            album: "Nočná obloha".into(),
            rok: "2024-05-01".into(),
            zaner: "Pop".into(),
            cislo: Some(3),
            skladieb: Some(9),
            disk: Some(1),
            diskov: None,
            nazov: "Hviezdy: nad Tatrami?".into(),
        }
    }

    fn t(p: PathBuf) -> String {
        p.to_string_lossy().replace('\\', "/")
    }

    #[test]
    fn vzor_a_nahrady() {
        let z = album();
        assert_eq!(
            t(podla_vzoru(
                "{interpret}/{album} ({rok})/{cislo} - {nazov}",
                &z,
                "stopa03",
                false
            )),
            "Zlatá Kométa/Nočná obloha (2024)/03 - Hviezdy - nad Tatrami"
        );
        assert_eq!(
            t(podla_vzoru(VZOR_PREDVOLENY, &z, "x", true)),
            "Zlata Kometa/Nocna obloha (2024)/03 - Hviezdy - nad Tatrami"
        );
        // chýbajúce značky: náhrada, bez prázdnych zátvoriek a visiacich pomlčiek
        let prazdne = Znacky::default();
        assert_eq!(
            t(podla_vzoru(
                "{interpret}/{album} ({rok})/{cislo} - {nazov}",
                &prazdne,
                "nahravka 7",
                false
            )),
            "Neznámy interpret/Neznámy album/nahravka 7"
        );
        assert_eq!(
            t(podla_vzoru(
                "{zaner}/{disk}-{cislo} {subor}",
                &prazdne,
                "a",
                false
            )),
            "Neznámy žáner/a"
        );
        // interpret albumu chýba → interpret skladby
        let z = Znacky {
            interpret_albumu: String::new(),
            ..album()
        };
        assert!(t(podla_vzoru(VZOR_PREDVOLENY, &z, "x", false)).starts_with("Zlatá Kométa/"));
        // „AC/DC“ nie je priečinok
        let z = Znacky {
            interpret: "AC/DC".into(),
            ..album()
        };
        assert!(t(podla_vzoru("{interpret}/{nazov}", &z, "x", false)).starts_with("AC-DC/"));
        // neznáme zástupné meno ostane, chyba vzoru sa povie
        assert_eq!(chyba_vzoru("{interpret}/{nazov}"), None);
        assert!(chyba_vzoru("{autor}/{nazov}").unwrap().contains("{autor}"));
        assert!(chyba_vzoru("{interpret}").is_some());
        assert!(chyba_vzoru("{nazov").is_some());
    }

    #[test]
    fn mena_vo_windows() {
        assert_eq!(bezpecna_cast("CON"), "CON_");
        assert_eq!(bezpecna_cast("nul.txt"), "nul.txt_");
        assert_eq!(bezpecna_cast("com1"), "com1_");
        assert_eq!(bezpecna_cast("COM¹"), "COM¹_");
        assert_eq!(bezpecna_cast("Console"), "Console");
        assert_eq!(bezpecna_cast("Koniec..."), "Koniec");
        assert_eq!(bezpecna_cast("  . "), "_");
        assert_eq!(bezpecna_cast("a<b>c|d\"e*f?g"), "abc-d'efg");
        assert_eq!(bezpecna_cast("riadok\nnový\t"), "riadoknový");
        assert_eq!(bezpecna_cast("Album [] ()"), "Album");
        assert_eq!(bezpecna_cast("01 - "), "01");
        let dlhe = "á".repeat(300);
        assert_eq!(bezpecna_cast(&dlhe).chars().count(), NAJVIAC_ZNAKOV);
        // bodka na konci po skrátení
        let s = format!("{}.x", "b".repeat(NAJVIAC_ZNAKOV - 1));
        assert_eq!(bezpecna_cast(&s), "b".repeat(NAJVIAC_ZNAKOV - 1));
    }

    #[test]
    fn diakritika() {
        assert_eq!(
            bez_diakritiky("Ťažká Ľúbosť – Čučoriedky „Ôsmeho“ dňa…"),
            "Tazka Lubost - Cucoriedky \"Osmeho\" dna..."
        );
        assert_eq!(bez_diakritiky("Größe Øre Łódź"), "Grosse Ore Lodz");
        assert_eq!(bez_diakritiky("Звезда"), "Звезда");
    }

    #[test]
    fn znacky_z_mena_suboru() {
        let z = znacky_z_nazvu(
            Path::new("/hudba/03 - Zlatá Kométa - Hviezdy - nad Tatrami.flac"),
            "{cislo} - {interpret} - {nazov}",
        )
        .unwrap();
        assert_eq!(z.cislo, Some(3));
        assert_eq!(z.interpret, "Zlatá Kométa");
        assert_eq!(z.nazov, "Hviezdy - nad Tatrami");
        // s priečinkami nad súborom
        let z = znacky_z_nazvu(
            Path::new("/hudba/Zlatá Kométa/Nočná obloha (2024)/07 Polnoc.mp3"),
            "{interpret}/{album} ({rok})/{cislo} {nazov}",
        )
        .unwrap();
        assert_eq!(
            (z.interpret.as_str(), z.album.as_str(), z.rok.as_str()),
            ("Zlatá Kométa", "Nočná obloha", "2024")
        );
        assert_eq!((z.cislo, z.nazov.as_str()), (Some(7), "Polnoc"));
        // číslo musí byť číslo; bez zhody nič
        assert!(znacky_z_nazvu(Path::new("Intro - Úvod.mp3"), "{cislo} - {nazov}").is_none());
        assert!(znacky_z_nazvu(Path::new("bez pomlcky.mp3"), "{interpret} - {nazov}").is_none());
        // číslo hneď pri názve
        let z = znacky_z_nazvu(Path::new("12Ranné hmly.wav"), "{cislo}{nazov}").unwrap();
        assert_eq!((z.cislo, z.nazov.as_str()), (Some(12), "Ranné hmly"));
        assert_eq!(mena_vo_vzore("{cislo} - {nazov}"), ["cislo", "nazov"]);
    }
}
