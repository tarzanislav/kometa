//! Hlasitosť zvukových stôp podľa EBU R128 – meranie a presná úprava v dvoch prechodoch.
//!
//! Ako to Kometa robí:
//! 1. **meranie** – filter `ebur128` (meradlo EBU R128 / ITU-R BS.1770) zmeria celú stopu: celkovú
//!    hlasitosť s bránou (ticho sa nepočíta), rozsah hlasitosti (LRA) a skutočnú špičku (true peak,
//!    so 4× zhusteným zvukom). Dekóduje sa len zvuk, obraz sa ani nečíta;
//! 2. **úprava** – zvuk sa zosilní či zoslabí presne o rozdiel k cieľu. Keď by najhlasnejšie miesta
//!    prerazili strop −1 dBTP, zapne sa obmedzovač špičiek (pracuje so 4× zhusteným zvukom, aby
//!    stiahol aj špičky medzi vzorkami, a s vyrovnaním oneskorenia, takže zvuk ostane presne s obrazom);
//! 3. pri obmedzovači sa celý reťazec ešte raz premeria a zisk sa doladí, lebo obmedzené špičky
//!    o kúsok znížia celkovú hlasitosť.
//!
//! Dynamický režim `loudnorm` (jednoprechodová úprava za pochodu) sa nepoužíva: nedosiahne cieľ
//! presne a dynamiku mení nepredvídateľne. Zjemnenie dynamiky na noc je samostatná, vedomá voľba.

use serde::Serialize;
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::Path;

/// Strop skutočných špičiek (dBTP).
pub const SPICKA: f64 = -1.0;
/// Najviac, o koľko smie obmedzovač stiahnuť špičky; inak sa cieľ radšej mierne zníži.
pub const NAJVIAC_OBMEDZENIE: f64 = 10.0;
/// Najväčšie zosilnenie či zoslabenie (dB) – tichá stopa by inak vytiahla šum.
const NAJVIAC_ZISK: f64 = 24.0;
/// Stopa tichšia ako toto (LUFS) je ticho alebo takmer ticho – nemení sa.
pub const TICHO: f64 = -60.0;
/// Stopa bližšie k cieľu ako toto (LU) už sedí.
pub const TOLERANCIA: f64 = 0.5;
/// Hlasitosť, na ktorú sa stopa nastaví pred zjemnením dynamiky (aby kompresor pracoval rovnako
/// pri tichom aj hlasnom zdroji).
const PRED_NOCOU: f64 = -23.0;
/// Doladenie po obmedzovači, keď obmedzí aspoň toľko dB.
const DOLADIT_OD: f64 = 1.5;
/// Doladená hlasitosť je presná, keď je od cieľa nanajvýš toľko (LU).
const PRESNOST: f64 = 0.3;
/// Najviac kôl doladenia (každé je jedno premeranie zvuku).
pub const KOL_DOLADENIA: usize = 2;
/// Najmenší a najväčší cieľ, ktorý dáva zmysel (LUFS).
pub const CIEL_OD: f64 = -31.0;
pub const CIEL_DO: f64 = -9.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Meranie {
    /// celková hlasitosť (LUFS)
    pub i: f64,
    /// rozsah hlasitosti (LU)
    pub lra: f64,
    /// skutočná špička (dBTP)
    pub tp: f64,
}

// ---------------------------------------------------------------------------------------------
// Meranie
// ---------------------------------------------------------------------------------------------

/// Graf filtrov na meranie: každá stopa `(index, reťazec pred meraním)` dostane vlastné meradlo
/// `ebur128@kN`, podľa ktorého sa výsledok nájde vo výpise.
pub fn graf_merania(stopy: &[(usize, String)]) -> String {
    graf_merania_s(stopy, false)
}

/// [`graf_merania`]; s `bloky` meradlo vypíše aj hlasitosť každého 400 ms úseku (pre presnú
/// hlasitosť albumu, [`hlasitost_albumu`]).
pub fn graf_merania_s(stopy: &[(usize, String)], bloky: bool) -> String {
    let log = if bloky { "verbose" } else { "quiet" };
    stopy
        .iter()
        .enumerate()
        .map(|(n, (index, pred))| {
            let pred = if pred.is_empty() {
                String::new()
            } else {
                format!("{pred},")
            };
            format!("[0:{index}]{pred}ebur128@k{n}=peak=true:framelog={log}[k{n}]")
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// Argumenty FFmpeg pre meranie (bez cesty k programu). Obraz, titulky a dáta sa ani nečítajú.
pub fn argumenty_merania(zdroj: &Path, stopy: &[(usize, String)]) -> Vec<OsString> {
    argumenty_merania_s(zdroj, stopy, false)
}

/// [`argumenty_merania`]; s `bloky` aj s hlasitosťou úsekov ([`bloky_merania`]).
pub fn argumenty_merania_s(zdroj: &Path, stopy: &[(usize, String)], bloky: bool) -> Vec<OsString> {
    let mut v: Vec<OsString> = [
        "-hide_banner",
        "-nostdin",
        "-nostats",
        "-loglevel",
        if bloky { "verbose" } else { "info" },
        "-vn",
        "-sn",
        "-dn",
        "-i",
    ]
    .iter()
    .map(OsString::from)
    .collect();
    v.push(zdroj.as_os_str().to_owned());
    v.push("-filter_complex".into());
    v.push(graf_merania_s(stopy, bloky).into());
    for n in 0..stopy.len() {
        for x in ["-map", &format!("[k{n}]"), "-f", "null", "-"] {
            v.push(x.into());
        }
    }
    for x in ["-progress", "pipe:1"] {
        v.push(x.into());
    }
    v
}

fn hodnota(riadok: &str, kluc: &str) -> Option<f64> {
    let r = riadok.trim();
    let x = r.strip_prefix(kluc)?.trim();
    let cislo = x.split_whitespace().next()?;
    cislo.parse::<f64>().ok()
}

/// Výsledky meradiel `ebur128@kN` z výpisu FFmpeg: poradie meradla → meranie.
pub fn rozbor_merania(vypis: &str) -> HashMap<usize, Meranie> {
    let mut out = HashMap::new();
    let mut aktualne: Option<(usize, Meranie)> = None;
    let mut uloz = |a: &mut Option<(usize, Meranie)>| {
        if let Some((n, m)) = a.take() {
            if !m.i.is_nan() {
                out.insert(n, m);
            }
        }
    };
    for riadok in vypis.lines() {
        if let Some(poz) = riadok.find("ebur128@k") {
            uloz(&mut aktualne);
            if riadok.contains("Summary") {
                let cislo: String = riadok[poz + "ebur128@k".len()..]
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(n) = cislo.parse() {
                    aktualne = Some((
                        n,
                        Meranie {
                            i: f64::NAN,
                            lra: 0.0,
                            tp: f64::NEG_INFINITY,
                        },
                    ));
                }
            }
            continue;
        }
        if riadok.trim_start().starts_with('[') {
            // výpis iného filtra – súhrn meradla skončil
            uloz(&mut aktualne);
            continue;
        }
        if let Some((_, m)) = aktualne.as_mut() {
            if let Some(x) = hodnota(riadok, "I:") {
                m.i = x;
            } else if let Some(x) = hodnota(riadok, "LRA:") {
                m.lra = x;
            } else if let Some(x) = hodnota(riadok, "Peak:") {
                m.tp = x;
            }
        }
    }
    uloz(&mut aktualne);
    out
}

/// Hlasitosť 400 ms úsekov z výpisu meradiel `ebur128@kN` (`framelog=verbose`): poradie meradla →
/// hodnoty M v poradí, ako idú za sebou. Meradlo ich hlási každých 100 ms – sú to presne úseky,
/// z ktorých norma počíta celkovú hlasitosť (400 ms, prekrytie 75 %). Prvé hodnoty, kým sa úsek
/// nenaplní, sú −120,7 a bránu neprejdú.
pub fn bloky_merania(vypis: &str) -> HashMap<usize, Vec<f64>> {
    let mut out: HashMap<usize, Vec<f64>> = HashMap::new();
    for riadok in vypis.lines() {
        let Some(poz) = riadok.find("ebur128@k") else {
            continue;
        };
        let zvysok = &riadok[poz + "ebur128@k".len()..];
        let cislo: String = zvysok.chars().take_while(|c| c.is_ascii_digit()).collect();
        let Ok(n) = cislo.parse::<usize>() else {
            continue;
        };
        let Some(m) = zvysok.find(" M:") else {
            continue;
        };
        if !zvysok.contains(" t:") {
            continue;
        }
        let hodnota = zvysok[m + 3..].split_whitespace().next().unwrap_or("");
        if let Ok(x) = hodnota.parse::<f64>() {
            out.entry(n).or_default().push(x);
        }
    }
    out
}

/// Absolútna brána normy EBU R128 / ITU-R BS.1770 (LUFS).
pub const BRANA_ABSOLUTNA: f64 = -70.0;
/// Relatívna brána: o toľko LU pod hlasitosťou úsekov nad absolútnou bránou.
pub const BRANA_RELATIVNA: f64 = 10.0;

fn energia(lufs: f64) -> f64 {
    10f64.powf(lufs / 10.0)
}

/// Celková hlasitosť (LUFS) z hlasitostí 400 ms úsekov – dvojitá brána presne podľa normy:
/// úseky tichšie ako −70 LUFS sa vynechajú, z ostatných sa vypočíta energetický priemer a
/// vynechajú sa aj úseky o viac ako 10 LU tichšie; výsledok je energetický priemer zvyšku.
/// Posun −0,691 dB v definícii LUFS sa pri priemere energií vyruší, preto stačia hodnoty M.
pub fn brana(bloky: impl IntoIterator<Item = f64> + Clone) -> Option<f64> {
    let nad = |prah: f64| {
        let (mut sucet, mut n) = (0.0, 0usize);
        for b in bloky.clone() {
            if b.is_finite() && b > prah {
                sucet += energia(b);
                n += 1;
            }
        }
        (n > 0).then(|| 10.0 * (sucet / n as f64).log10())
    };
    let absolutna = nad(BRANA_ABSOLUTNA)?;
    nad((absolutna - BRANA_RELATIVNA).max(BRANA_ABSOLUTNA))
}

/// Hlasitosť celého albumu: brána nad **zjednotenými** úsekmi všetkých skladieb – akoby album hral
/// bez prestávky. Nie je to priemer hlasitostí skladieb: tichá pasáž, ktorá v hlasnom albume
/// neprejde relatívnou bránou, sa nepočíta, hoci v tichej skladbe samotnej by sa počítala.
pub fn hlasitost_albumu(skladby: &[&[f64]]) -> Option<f64> {
    brana(skladby.iter().flat_map(|s| s.iter().copied()))
}

// ---------------------------------------------------------------------------------------------
// ReplayGain 2.0 a R128 (Opus)
// ---------------------------------------------------------------------------------------------

/// Referenčná hlasitosť ReplayGain 2.0 (LUFS).
pub const REFERENCIA_RG: f64 = -18.0;
/// Referenčná hlasitosť značiek R128 v Opus (LUFS, RFC 7845).
pub const REFERENCIA_R128: f64 = -23.0;

/// Zisk ReplayGain (dB) pre hlasitosť `i`.
pub fn zisk_rg(i: f64) -> f64 {
    REFERENCIA_RG - i
}

/// Zisk ReplayGain do značky: „-6.48 dB“ (bodka, dve desatinné miesta – ako to čítajú prehrávače).
pub fn text_zisku_rg(zisk: f64) -> String {
    let z = (zisk * 100.0).round() / 100.0;
    let z = if z == 0.0 { 0.0 } else { z };
    format!("{z:.2} dB")
}

/// Skutočná špička (dBTP) ako lineárna hodnota pre značku ReplayGain („0.988553“).
pub fn text_spicky_rg(tp: f64) -> String {
    let lin = if tp.is_finite() {
        10f64.powf(tp / 20.0)
    } else {
        0.0
    };
    format!("{lin:.6}")
}

/// Zisk R128 do Opus: celé číslo v Q7.8 (dB × 256) voči −23 LUFS, v rozsahu 16-bitového čísla.
pub fn zisk_r128(i: f64) -> i32 {
    ((REFERENCIA_R128 - i) * 256.0)
        .round()
        .clamp(i16::MIN as f64, i16::MAX as f64) as i32
}

/// Zisk ReplayGain zo zisku R128 (Opus) a naopak – líšia sa referenciou (−18 a −23 LUFS).
pub fn rg_z_r128(q78: i32) -> f64 {
    q78 as f64 / 256.0 + (REFERENCIA_RG - REFERENCIA_R128)
}

/// Zisk ReplayGain prevedený na R128 (Q7.8).
pub fn r128_z_rg(zisk: f64) -> i32 {
    zisk_r128(REFERENCIA_RG - zisk)
}

/// Spoločná hlasitosť viacerých stôp (napr. celej série) – energetický priemer vážený dĺžkou,
/// ako keby boli za sebou v jednom súbore. Ticho sa nepočíta.
pub fn spolocna(merania: &[(f64, f64)]) -> Option<f64> {
    let (mut energia, mut dlzka) = (0.0, 0.0);
    for (i, d) in merania {
        if *i > TICHO && i.is_finite() {
            let d = if *d > 0.0 { *d } else { 1.0 };
            energia += d * 10f64.powf(i / 10.0);
            dlzka += d;
        }
    }
    (dlzka > 0.0).then(|| 10.0 * (energia / dlzka).log10())
}

// ---------------------------------------------------------------------------------------------
// Zjemnenie dynamiky na noc
// ---------------------------------------------------------------------------------------------

/// Kanály známych rozložení v poradí FFmpeg (pre filter `pan`).
fn kanaly_rozlozenia(r: &str) -> Option<&'static [&'static str]> {
    Some(match r {
        "2.1" => &["FL", "FR", "LFE"],
        "3.0" => &["FL", "FR", "FC"],
        "3.1" => &["FL", "FR", "FC", "LFE"],
        "4.0" => &["FL", "FR", "FC", "BC"],
        "4.1" => &["FL", "FR", "FC", "LFE", "BC"],
        "5.0" => &["FL", "FR", "FC", "BL", "BR"],
        "5.0(side)" => &["FL", "FR", "FC", "SL", "SR"],
        "5.1" => &["FL", "FR", "FC", "LFE", "BL", "BR"],
        "5.1(side)" => &["FL", "FR", "FC", "LFE", "SL", "SR"],
        "6.1" => &["FL", "FR", "FC", "LFE", "BC", "SL", "SR"],
        "7.1" => &["FL", "FR", "FC", "LFE", "BL", "BR", "SL", "SR"],
        "7.1(wide)" => &["FL", "FR", "FC", "LFE", "BL", "BR", "FLC", "FRC"],
        "7.1(wide-side)" => &["FL", "FR", "FC", "LFE", "FLC", "FRC", "SL", "SR"],
        _ => return None,
    })
}

fn nasobok(db: f64) -> String {
    format!("{:.4}", 10f64.powf(db / 20.0))
}

/// Filtre zjemnenia dynamiky („mierne“, „silne“) pre stopu s daným rozložením kanálov.
/// - kompresor stíši hlasné pasáže (dialógy sú potom v pomere k výbuchom hlasnejšie; celok sa
///   potom nastaví na cieľ);
/// - pri priestorovom zvuku zdvihne stredový kanál, kde sú dialógy;
/// - silné zjemnenie stíši aj basový kanál LFE – dunenie, ktoré prechádza stenami.
pub fn filter_noci(noc: &str, rozlozenie: &str) -> Option<String> {
    let (stred, basy, kompresor) = match noc {
        "mierne" => (
            2.0,
            0.0,
            "threshold=-26dB:ratio=2.5:attack=20:release=300:knee=6",
        ),
        "silne" => (
            4.0,
            -6.0,
            "threshold=-32dB:ratio=4:attack=10:release=250:knee=8",
        ),
        _ => return None,
    };
    let mut f: Vec<String> = vec![];
    if let Some(kanaly) = kanaly_rozlozenia(rozlozenie) {
        if kanaly.contains(&"FC") {
            let mapa: Vec<String> = kanaly
                .iter()
                .map(|k| match *k {
                    "FC" => format!("FC={}*FC", nasobok(stred)),
                    "LFE" if basy != 0.0 => format!("LFE={}*LFE", nasobok(basy)),
                    k => format!("{k}={k}"),
                })
                .collect();
            f.push(format!("pan={rozlozenie}|{}", mapa.join("|")));
        }
    }
    f.push(format!(
        "acompressor={kompresor}:detection=rms:link=maximum"
    ));
    Some(f.join(","))
}

// ---------------------------------------------------------------------------------------------
// Úprava stopy
// ---------------------------------------------------------------------------------------------

/// Rezerva pod stropom špičiek podľa kodéra výsledku: stratové kodeky pri kódovaní špičky mierne
/// zdvihnú (AC-3 a E-AC-3 najviac), preto obmedzovač drží špičky o toľko nižšie.
pub fn rezerva_kodera(koder: &str) -> f64 {
    match koder {
        "ac3" | "eac3" => 1.5,
        "flac" | "alac" => 0.1,
        k if k.starts_with("pcm_") => 0.1,
        _ => 0.5,
    }
}

/// Čo sa stane s hlasitosťou jednej zvukovej stopy.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Uprava {
    /// poradie stopy v pôvodnom súbore
    pub index: usize,
    /// pre prehľad: jazyk alebo „stopa N“
    pub nazov: String,
    /// vzorkovacia frekvencia (Hz) – výsledok ju zachová
    pub frekvencia: u32,
    /// pôvodná hlasitosť
    pub pred: Meranie,
    /// prečo ostane bez zmeny („sedí“, „ticho“); inak sa upraví
    pub bez_zmeny: Option<&'static str>,
    /// filtre zjemnenia dynamiky
    pub noc: Option<String>,
    /// zosilnenie pred zjemnením dynamiky (dB)
    pub predzosilnenie: f64,
    /// zosilnenie na cieľ (dB)
    pub zisk: f64,
    /// strop, na ktorom obmedzovač drží špičky (dBTP, pod −1 o rezervu kodéra)
    pub strop: f64,
    /// špička pred konečným ziskom (po zjemnení dynamiky, ak je)
    pub spicka_pred: f64,
    /// o koľko dB obmedzovač stiahne najvyššie špičky (0 = bez obmedzovača)
    pub obmedzenie: f64,
    /// očakávaná hlasitosť výsledku (LUFS)
    pub ciel: f64,
    /// cieľ sa znížil, aby sa zvuk neskreslil (alebo by tichú stopu bolo treba zosilniť priveľa)
    pub znizeny: bool,
    /// hlasitosť je overená premeraním celého reťazca (po doladení)
    pub presne: bool,
    /// predchádzajúci pokus doladenia: (zisk, nameraná hlasitosť)
    pub pokus: Option<(f64, f64)>,
}

/// Zisk a obmedzovač: o koľko zosilniť (`ziadany`, dB) stopu so špičkou `tp`, aby špičky ostali
/// pod `strop`. Vráti `(zisk, obmedzenie, znizeny)`.
pub fn rozhodni(ziadany: f64, tp: f64, strop: f64) -> (f64, f64, bool) {
    let mut znizeny = ziadany > NAJVIAC_ZISK;
    let mut zisk = ziadany.clamp(-NAJVIAC_ZISK, NAJVIAC_ZISK);
    let tp = if tp.is_finite() { tp } else { -99.0 };
    let presah = tp + zisk - strop;
    if presah <= 0.0 {
        return (zisk, 0.0, znizeny);
    }
    if presah > NAJVIAC_OBMEDZENIE {
        zisk -= presah - NAJVIAC_OBMEDZENIE;
        znizeny = true;
        return (zisk, NAJVIAC_OBMEDZENIE, znizeny);
    }
    (zisk, presah, znizeny)
}

fn db(x: f64) -> String {
    format!("{x:.2}dB")
}

impl Uprava {
    /// Nová úprava zmeranej stopy s výsledkom z kodéra `koder`. Zisk sa určí cez [`Uprava::urci`].
    pub fn nova(index: usize, nazov: String, frekvencia: u32, pred: Meranie, koder: &str) -> Self {
        Uprava {
            index,
            nazov,
            frekvencia,
            pred,
            bez_zmeny: Self::je_ticho(&pred).then_some("ticho"),
            noc: None,
            predzosilnenie: 0.0,
            zisk: 0.0,
            strop: SPICKA - rezerva_kodera(koder),
            spicka_pred: pred.tp,
            obmedzenie: 0.0,
            ciel: pred.i,
            znizeny: false,
            presne: false,
            pokus: None,
        }
    }

    /// Ticho (alebo takmer ticho) sa nemení.
    pub fn je_ticho(m: &Meranie) -> bool {
        !m.i.is_finite() || m.i <= TICHO
    }

    /// Zjemnenie dynamiky: najprv na referenčnú hlasitosť, potom filtre noci.
    pub fn zjemnit(&mut self, filtre: String, predzosilnenie: f64) {
        self.predzosilnenie = predzosilnenie.clamp(-NAJVIAC_ZISK, NAJVIAC_ZISK);
        self.noc = Some(filtre);
    }

    /// Predzosilnenie pre noc pri zmeranej hlasitosti `i` (jedna stopa alebo celá séria).
    pub fn predzosilnenie_noci(i: f64) -> f64 {
        PRED_NOCOU - i
    }

    /// Reťazec, ktorý sa meria pred konečným ziskom (zjemnenie dynamiky), alebo prázdny.
    pub fn retazec_pred_ziskom(&self) -> String {
        match &self.noc {
            Some(n) => format!("volume={}:precision=float,{n}", db(self.predzosilnenie)),
            None => String::new(),
        }
    }

    /// Nastaví zisk: `ziadany` dB k stope s meraním `m` (po zjemnení dynamiky, ak je).
    pub fn nastav(&mut self, ziadany: f64, m: &Meranie) {
        let (zisk, obmedzenie, znizeny) = rozhodni(ziadany, m.tp, self.strop);
        self.zisk = zisk;
        self.obmedzenie = obmedzenie;
        self.znizeny = znizeny;
        self.spicka_pred = m.tp;
        self.ciel = m.i + zisk;
        self.presne = obmedzenie == 0.0;
        self.pokus = None;
    }

    /// Určí zisk (`ziadany` dB). Stopa, ktorá už sedí na cieli, má špičky pod stropom a nič iné
    /// sa s ňou nerobí, ostane bez zmeny – netreba ju prekódovať.
    pub fn urci(&mut self, ziadany: f64, m: &Meranie) {
        if self.bez_zmeny.is_some() {
            return;
        }
        let spicky_ok = !m.tp.is_finite() || m.tp <= SPICKA + 0.5;
        if self.noc.is_none() && ziadany.abs() <= TOLERANCIA && spicky_ok {
            self.bez_zmeny = Some("sedí");
            return;
        }
        self.nastav(ziadany, m);
    }

    /// Treba po obmedzovači doladiť (premerať celý reťazec)? Obmedzené špičky znížia celkovú
    /// hlasitosť – v bežnom filme o desatinu, pri hlasnej akcii aj o niekoľko LU.
    pub fn doladit(&self) -> bool {
        self.bez_zmeny.is_none() && !self.presne && !self.znizeny && self.obmedzenie >= DOLADIT_OD
    }

    /// Doladenie po premeraní celého reťazca. Prvý krok predpokladá, že hlasitosť rastie so
    /// ziskom 1 : 1; ďalší krok vychádza zo skutočného sklonu (obmedzovač ho zmenšuje).
    pub fn dolad(&mut self, namerane: &Meranie) {
        if Self::je_ticho(namerane) {
            self.presne = true;
            return;
        }
        let chyba = self.ciel - namerane.i;
        if chyba.abs() <= PRESNOST {
            self.presne = true;
            return;
        }
        let sklon = match self.pokus {
            Some((z0, i0)) if (self.zisk - z0).abs() > 0.05 => {
                ((namerane.i - i0) / (self.zisk - z0)).clamp(0.25, 1.0)
            }
            _ => 1.0,
        };
        let pred = self.zisk;
        self.pokus = Some((pred, namerane.i));
        let novy = pred + (chyba / sklon).clamp(-6.0, 6.0);
        let (zisk, obmedzenie, znizeny) = rozhodni(novy, self.spicka_pred, self.strop);
        self.zisk = zisk;
        self.obmedzenie = obmedzenie;
        if znizeny {
            // viac by skreslilo: očakávaná hlasitosť podľa sklonu (overí sa na výsledku)
            self.znizeny = true;
            self.ciel = namerane.i + sklon * (zisk - pred);
        }
    }

    /// Celý reťazec filtrov úpravy (pre `-filter:N`).
    pub fn filter(&self) -> String {
        let mut f: Vec<String> = vec![];
        let pred = self.retazec_pred_ziskom();
        if !pred.is_empty() {
            f.push(pred);
        }
        f.push(format!("volume={}:precision=float", db(self.zisk)));
        if self.obmedzenie > 0.0 {
            let frekvencia = if self.frekvencia > 0 {
                self.frekvencia
            } else {
                48_000
            };
            // 4× zhustený zvuk zachytí aj špičky medzi vzorkami (true peak)
            let hustejsie = if frekvencia >= 88_200 {
                frekvencia * 2
            } else {
                frekvencia * 4
            };
            f.push(format!("aresample={hustejsie}"));
            f.push(format!(
                "alimiter=limit={}:attack=5:release=80:level=0:latency=1:asc=0",
                db(self.strop)
            ));
            f.push(format!("aresample={frekvencia}"));
        }
        f.join(",")
    }
}

/// Text priebehu doladenia (`kolo` od 1).
pub fn text_doladenia(kolo: usize) -> String {
    if kolo == 1 {
        "Dolaďujem hlasitosť po obmedzení špičiek…".to_string()
    } else {
        format!("Dolaďujem hlasitosť po obmedzení špičiek ({kolo}. kolo)…")
    }
}

/// Doladenie úprav po obmedzovači: najviac [`KOL_DOLADENIA`] kôl. V každom sa premerajú celé
/// reťazce úprav, ktoré to potrebujú – `zmeraj` dostane `(poradie stopy, reťazec filtrov)` a číslo
/// kola a vráti merania podľa poradia stopy.
pub async fn dolad_upravy<F, Fut>(upravy: &mut [Uprava], mut zmeraj: F) -> Result<(), String>
where
    F: FnMut(Vec<(usize, String)>, usize) -> Fut,
    Fut: std::future::Future<Output = Result<HashMap<usize, Meranie>, String>>,
{
    for kolo in 1..=KOL_DOLADENIA {
        let vyber: Vec<(usize, String)> = upravy
            .iter()
            .filter(|u| u.doladit())
            .map(|u| (u.index, u.filter()))
            .collect();
        if vyber.is_empty() {
            break;
        }
        let namerane = zmeraj(vyber, kolo).await?;
        if namerane.is_empty() {
            break;
        }
        for u in upravy.iter_mut() {
            if let Some(m) = namerane.get(&u.index) {
                u.dolad(m);
            }
        }
    }
    Ok(())
}

/// Hlasitosť pre človeka: „−16“, „−24,3“.
pub fn lufs(x: f64) -> String {
    if !x.is_finite() {
        return "−∞".into();
    }
    let t = if (x - x.round()).abs() < 0.05 {
        format!("{}", x.round() as i64)
    } else {
        format!("{x:.1}").replace('.', ",")
    };
    t.replace('-', "−")
}

/// Či výsledok sedí s očakávaním: hlasitosť ±1 LU (bez overeného doladenia obmedzovača môže
/// byť o kúsok tichšia) a špička nanajvýš o 1 dB nad stropom −1 dBTP (stratové kódovanie ju môže
/// mierne zdvihnúť).
pub fn vysledok_sedi(u: &Uprava, m: &Meranie) -> Result<(), String> {
    let (dole, hore) = if u.presne { (1.0, 1.0) } else { (2.5, 1.5) };
    if !(m.i <= u.ciel + hore && m.i >= u.ciel - dole) {
        return Err(format!(
            "stopa {} má hlasitosť {} LUFS, čakalo sa {} LUFS",
            u.nazov,
            lufs(m.i),
            lufs(u.ciel)
        ));
    }
    if m.tp.is_finite() && m.tp > SPICKA + 1.0 {
        return Err(format!("stopa {} má špičky {} dBTP", u.nazov, lufs(m.tp)));
    }
    Ok(())
}

#[cfg(test)]
mod skusky {
    use super::*;

    const VYPIS: &str = "  Stream #0:1 (ac3) -> ebur128:default\n\
[ebur128@k0 @ 0x55b88ced2d40] Summary:\r\n\
\r\n\
  Integrated loudness:\r\n\
    I:         -24.3 LUFS\r\n\
    Threshold: -34.7 LUFS\r\n\
\r\n\
  Loudness range:\r\n\
    LRA:        15.5 LU\r\n\
    Threshold: -45.5 LUFS\r\n\
\r\n\
  True peak:\r\n\
    Peak:       -0.4 dBFS\r\n\
[ebur128@k1 @ 0x55b88d145540] Summary:\n\
\n\
  Integrated loudness:\n\
    I:         -70.0 LUFS\n\
    Threshold:   0.0 LUFS\n\
\n\
  Loudness range:\n\
    LRA:         0.0 LU\n\
\n\
  True peak:\n\
    Peak:       -inf dBFS\n\
[out#0/null @ 0x55] video:0kB audio:12kB\n\
[ebur128@k2 @ 0x5] neúplný výpis bez súhrnu\n";

    #[test]
    fn rozbor_vypisu() {
        let m = rozbor_merania(VYPIS);
        assert_eq!(m.len(), 2, "{m:?}");
        assert_eq!(
            m[&0],
            Meranie {
                i: -24.3,
                lra: 15.5,
                tp: -0.4
            }
        );
        assert_eq!(m[&1].i, -70.0);
        assert!(m[&1].tp.is_infinite());
        assert!(Uprava::je_ticho(&m[&1]));
    }

    #[test]
    fn graf_a_argumenty() {
        let g = graf_merania(&[(1, String::new()), (3, "volume=2.00dB".into())]);
        assert_eq!(
            g,
            "[0:1]ebur128@k0=peak=true:framelog=quiet[k0];[0:3]volume=2.00dB,ebur128@k1=peak=true:framelog=quiet[k1]"
        );
        let a = argumenty_merania(
            Path::new("/v/film.mkv"),
            &[(1, String::new()), (2, String::new())],
        );
        let t: Vec<String> = a.iter().map(|x| x.to_string_lossy().into_owned()).collect();
        let t = t.join(" ");
        assert!(
            t.contains("-vn -sn -dn -i /v/film.mkv -filter_complex [0:1]"),
            "{t}"
        );
        assert!(
            t.ends_with("-map [k0] -f null - -map [k1] -f null - -progress pipe:1"),
            "{t}"
        );
    }

    #[test]
    fn zisk_a_obmedzovac() {
        // tichý dialógový film: zosilniť o 8 dB, špičky by prerazili strop → obmedzovač
        let (z, o, n) = rozhodni(-16.0 - -24.0, -0.5, -1.5);
        assert_eq!((z, n), (8.0, false));
        assert!((o - 9.0).abs() < 1e-9, "{o}");
        // stačí zoslabiť – bez obmedzovača
        assert_eq!(rozhodni(-16.0 - -12.0, -0.1, -1.5), (-4.0, 0.0, false));
        // špičky sa zmestia
        assert_eq!(rozhodni(3.0, -6.0, -1.5), (3.0, 0.0, false));
        // priveľa obmedzovania: cieľ sa radšej zníži
        let (z, o, n) = rozhodni(16.0, 0.0, -1.5);
        assert!(
            n && (z - 8.5).abs() < 1e-9 && (o - 10.0).abs() < 1e-9,
            "{z} {o}"
        );
        // zisk má hranicu – a povie sa to
        assert_eq!(rozhodni(40.0, -80.0, -1.5), (24.0, 0.0, true));
        assert_eq!(rozhodni(-30.0, -1.0, -1.5), (-24.0, 0.0, false));
        // rezerva podľa kodeku
        assert_eq!(
            (
                rezerva_kodera("ac3"),
                rezerva_kodera("aac"),
                rezerva_kodera("pcm_s16le")
            ),
            (1.5, 0.5, 0.1)
        );
    }

    #[test]
    fn uprava_a_filtre() {
        let m = Meranie {
            i: -24.0,
            lra: 15.0,
            tp: -4.5,
        };
        let mut u = Uprava::nova(1, "slk".into(), 48_000, m, "ac3");
        assert_eq!(u.strop, -2.5);
        u.urci(-16.0 - m.i, &m);
        assert_eq!((u.ciel, u.presne), (-16.0, false));
        assert!(u.doladit());
        assert_eq!(
            u.filter(),
            "volume=8.00dB:precision=float,aresample=192000,alimiter=limit=-2.50dB:attack=5:release=80:level=0:latency=1:asc=0,aresample=48000"
        );
        // 1. doladenie: obmedzovač zobral 2 LU → o 2 dB viac (sklon zatiaľ 1 : 1)
        u.dolad(&Meranie {
            i: -18.0,
            lra: 12.0,
            tp: -2.0,
        });
        assert!(
            (u.zisk - 10.0).abs() < 1e-9 && !u.presne && u.doladit(),
            "{u:?}"
        );
        // 2. doladenie: hlasitosť sa pohla len o 1 LU na 2 dB → sklon 0,5, krok 2 dB
        u.dolad(&Meranie {
            i: -17.0,
            lra: 11.0,
            tp: -2.0,
        });
        assert!((u.zisk - 12.0).abs() < 1e-9 && !u.znizeny, "{u:?}");
        // presne na cieli → hotovo
        u.dolad(&Meranie {
            i: -16.2,
            lra: 11.0,
            tp: -2.0,
        });
        assert!(u.presne && !u.doladit());
        assert!(vysledok_sedi(
            &u,
            &Meranie {
                i: -16.4,
                lra: 11.0,
                tp: -1.3
            }
        )
        .is_ok());
        assert!(vysledok_sedi(
            &u,
            &Meranie {
                i: -17.5,
                lra: 11.0,
                tp: -1.3
            }
        )
        .is_err());
        assert!(vysledok_sedi(
            &u,
            &Meranie {
                i: -16.0,
                lra: 11.0,
                tp: 0.5
            }
        )
        .is_err());
        // doladenie narazí na hranicu obmedzovača: cieľ sa zníži a odhadne
        let m = Meranie {
            i: -24.0,
            lra: 15.0,
            tp: -0.5,
        };
        let mut u = Uprava::nova(1, "slk".into(), 48_000, m, "aac");
        u.urci(8.0, &m);
        u.dolad(&Meranie {
            i: -20.0,
            lra: 9.0,
            tp: -1.5,
        });
        assert!(u.znizeny && (u.obmedzenie - 10.0).abs() < 1e-9, "{u:?}");
        assert!((u.ciel - -19.0).abs() < 1e-9, "{u:?}"); // zisk 9 dB (o 1 dB viac pri sklone 1)
        assert!(!u.doladit());
        // bez obmedzovača, 44,1 kHz: len zisk, presné bez premerania
        let m = Meranie {
            i: -14.0,
            lra: 6.0,
            tp: -3.0,
        };
        let mut u = Uprava::nova(2, "eng".into(), 44_100, m, "flac");
        u.urci(-16.0 - m.i, &m);
        assert_eq!(u.filter(), "volume=-2.00dB:precision=float");
        assert!(u.presne && !u.doladit());
        // obmedzovač pri 44,1 kHz zhustí 4× na 176,4 kHz
        u.urci(10.0, &m);
        assert_eq!(u.bez_zmeny, None);
        u.nastav(10.0, &m);
        assert!(
            u.filter().contains("aresample=176400,") && u.filter().ends_with("aresample=44100")
        );
        // už sedí: bez zmeny; ticho tiež
        let mut u = Uprava::nova(
            3,
            "x".into(),
            48_000,
            Meranie {
                i: -16.3,
                lra: 6.0,
                tp: -0.8,
            },
            "aac",
        );
        u.urci(0.3, &u.pred.clone());
        assert_eq!(u.bez_zmeny, Some("sedí"));
        let u = Uprava::nova(
            4,
            "y".into(),
            48_000,
            Meranie {
                i: -70.0,
                lra: 0.0,
                tp: f64::NEG_INFINITY,
            },
            "aac",
        );
        assert_eq!(u.bez_zmeny, Some("ticho"));
    }

    #[test]
    fn noc() {
        assert_eq!(filter_noci("", "5.1"), None);
        assert_eq!(
            filter_noci("mierne", "stereo").unwrap(),
            "acompressor=threshold=-26dB:ratio=2.5:attack=20:release=300:knee=6:detection=rms:link=maximum"
        );
        let f = filter_noci("silne", "5.1(side)").unwrap();
        assert!(
            f.starts_with("pan=5.1(side)|FL=FL|FR=FR|FC=1.5849*FC|LFE=0.5012*LFE|SL=SL|SR=SR,acompressor=threshold=-32dB:ratio=4"),
            "{f}"
        );
        let f = filter_noci("mierne", "7.1").unwrap();
        assert!(
            f.starts_with("pan=7.1|FL=FL|FR=FR|FC=1.2589*FC|LFE=LFE|BL=BL"),
            "{f}"
        );
        // neznáme rozloženie: len kompresor
        assert!(filter_noci("silne", "22.2")
            .unwrap()
            .starts_with("acompressor="));
        let mut u = Uprava::nova(
            1,
            "slk".into(),
            48_000,
            Meranie {
                i: -30.0,
                lra: 18.0,
                tp: -2.0,
            },
            "aac",
        );
        u.zjemnit(
            filter_noci("mierne", "stereo").unwrap(),
            Uprava::predzosilnenie_noci(-30.0),
        );
        assert_eq!(
            u.retazec_pred_ziskom(),
            "volume=7.00dB:precision=float,acompressor=threshold=-26dB:ratio=2.5:attack=20:release=300:knee=6:detection=rms:link=maximum"
        );
        u.nastav(
            2.0,
            &Meranie {
                i: -18.0,
                lra: 9.0,
                tp: -12.0,
            },
        );
        assert!(
            u.filter()
                .starts_with("volume=7.00dB:precision=float,acompressor=")
                && u.filter().ends_with(",volume=2.00dB:precision=float")
        );
    }

    #[test]
    fn spolocna_hlasitost() {
        // rovnaká dĺžka: energetický priemer, nie priemer čísel
        let s = spolocna(&[(-20.0, 100.0), (-30.0, 100.0)]).unwrap();
        assert!((s - -22.596).abs() < 0.01, "{s}");
        // dlhší diel váži viac, ticho sa nepočíta
        let s = spolocna(&[(-20.0, 300.0), (-26.0, 100.0), (-70.0, 500.0)]).unwrap();
        assert!((s - -20.90).abs() < 0.01, "{s}");
        assert_eq!(spolocna(&[(-70.0, 10.0)]), None);
    }

    #[test]
    fn bloky_z_vypisu() {
        let vypis = "[ebur128@k0 @ 0x55e67dffb880] EBU +9 scale\n\
[ebur128@k0 @ 0x55e6] t: 0.0999773  TARGET:-23 LUFS    M:-120.7 S:-120.7     I: -70.0 LUFS       LRA:   0.0 LU  FTPK: -22.5 -22.5 dBFS  TPK: -22.5 -22.5 dBFS\n\
[ebur128@k1 @ 0x55e7] t: 0.1  TARGET:-23 LUFS    M: -18.0 S:-120.7     I: -70.0 LUFS\n\
[ebur128@k0 @ 0x55e6] t: 0.399977   TARGET:-23 LUFS    M: -31.7 S:-120.7     I: -31.7 LUFS       LRA:   0.0 LU\n\
[ebur128@k0 @ 0x55e6] Summary:\n\
    I:         -31.7 LUFS\n";
        let b = bloky_merania(vypis);
        assert_eq!(b[&0], vec![-120.7, -31.7]);
        assert_eq!(b[&1], vec![-18.0]);
        assert_eq!(rozbor_merania(vypis)[&0].i, -31.7);
    }

    #[test]
    fn brana_podla_normy() {
        // rovnaké úseky: výsledok je ich hlasitosť; ticho (−120,7) a úseky pod −70 sa nepočítajú
        let b = [-120.7, -120.7, -20.0, -20.0, -75.0];
        assert!((brana(b).unwrap() - -20.0).abs() < 1e-9);
        assert_eq!(brana([-120.7, -80.0]), None);
        // relatívna brána: úsek o viac ako 10 LU pod priemerom (−20 a −35 → priemer ≈ −23,0)
        // vypadne, takže výsledok je −20, nie energetický priemer všetkých úsekov
        let b = [-20.0, -35.0];
        assert!((brana(b).unwrap() - -20.0).abs() < 1e-9);
        // úsek tesne nad relatívnou bránou sa počíta
        let b = [-20.0, -28.0];
        let s = 10.0 * ((energia(-20.0) + energia(-28.0)) / 2.0).log10();
        assert!((brana(b).unwrap() - s).abs() < 1e-9);
    }

    #[test]
    fn album_brana_nie_priemer() {
        // hlasná skladba (−10 LUFS) a tichá (−24 LUFS), rovnako dlhé
        let hlasna = vec![-10.0; 40];
        let ticha = vec![-24.0; 40];
        let a = hlasitost_albumu(&[&hlasna, &ticha]).unwrap();
        // tichá skladba je o 14 LU tichšia ako hlasitosť nad absolútnou bránou (≈ −12,9) –
        // v albume ju relatívna brána vynechá, album má hlasitosť hlasnej skladby
        assert!((a - -10.0).abs() < 1e-9, "{a}");
        let priemer_cisel = (-10.0 + -24.0) / 2.0;
        let energeticky = spolocna(&[(-10.0, 1.0), (-24.0, 1.0)]).unwrap();
        assert!((a - priemer_cisel).abs() > 5.0 && (a - energeticky).abs() > 2.0);
        // skladby bližšie k sebe: brána ich nechá obe – výsledok je priemer energií úsekov
        let ticha = vec![-16.0; 20];
        let a = hlasitost_albumu(&[&hlasna, &ticha]).unwrap();
        let ocakavane = 10.0 * ((40.0 * energia(-10.0) + 20.0 * energia(-16.0)) / 60.0).log10();
        assert!((a - ocakavane).abs() < 1e-9, "{a}");
        // v rámci skladby: dlhé ticho v strede sa nepočíta ani pri albume
        let s_tichom: Vec<f64> = [vec![-14.0; 30], vec![-120.7; 30]].concat();
        assert!((hlasitost_albumu(&[&s_tichom]).unwrap() - -14.0).abs() < 1e-9);
    }

    #[test]
    fn replaygain_a_r128() {
        assert_eq!(text_zisku_rg(zisk_rg(-11.52)), "-6.48 dB");
        assert_eq!(text_zisku_rg(zisk_rg(-24.0)), "6.00 dB");
        assert_eq!(text_zisku_rg(zisk_rg(-18.001)), "0.00 dB");
        assert_eq!(text_spicky_rg(-0.1), "0.988553");
        assert_eq!(text_spicky_rg(0.0), "1.000000");
        assert_eq!(text_spicky_rg(f64::NEG_INFINITY), "0.000000");
        // Opus: Q7.8 voči −23 LUFS
        assert_eq!(zisk_r128(-23.0), 0);
        assert_eq!(zisk_r128(-11.52), -2939); // −11,48 dB × 256
        assert_eq!(zisk_r128(-30.0), 1792);
        assert_eq!(zisk_r128(200.0), -32768);
        // prevod medzi ReplayGain a R128 (rozdiel referencií 5 dB)
        assert!((rg_z_r128(-2939) - -6.48).abs() < 0.01);
        assert_eq!(r128_z_rg(-6.48), -2939);
    }

    #[tokio::test]
    async fn doladenie_upravy() {
        let m = Meranie {
            i: -24.0,
            lra: 10.0,
            tp: -0.5,
        };
        let mut upravy = vec![Uprava::nova(1, "x".into(), 48_000, m, "aac")];
        upravy[0].urci(8.0, &m);
        let mut kola = vec![];
        dolad_upravy(&mut upravy, |vyber, kolo| {
            kola.push((kolo, vyber.len()));
            async move {
                // obmedzovač zoberie 1 LU, potom sedí
                let i = if kolo == 1 { -17.0 } else { -16.1 };
                Ok(vyber
                    .into_iter()
                    .map(|(n, _)| {
                        (
                            n,
                            Meranie {
                                i,
                                lra: 9.0,
                                tp: -1.5,
                            },
                        )
                    })
                    .collect())
            }
        })
        .await
        .unwrap();
        assert_eq!(kola, [(1, 1), (2, 1)]);
        assert!(upravy[0].presne && (upravy[0].zisk - 9.0).abs() < 1e-9);
    }

    #[test]
    fn zapis_hlasitosti() {
        assert_eq!(lufs(-16.0), "−16");
        assert_eq!(lufs(-24.31), "−24,3");
        assert_eq!(lufs(-0.96), "−1");
        assert_eq!(lufs(2.5), "2,5");
    }
}
