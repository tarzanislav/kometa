//! Staršie preklady titulkov: čím je čo preložené, ukážka, **výmena za lepšie na mieste**
//! a „Vrátiť predošlý preklad“ (karta Titulky a preklad).
//!
//! - **Nájdenie** ([`najdi`]): v súbore, priečinku kanála alebo v celom „3 Preložené“ nájde strojové
//!   preklady (IRIS, automatický preklad YouTube) – vo videu podľa štítku alebo názvu stopy, .srt
//!   vedľa videa podľa evidencie – a povie, čo sa dá zlepšiť, čo len preložiť znova a čo sa
//!   preskočí a prečo.
//! - **Prekladá sa vždy z titulkov originálu** (stopa vo videu, .srt vedľa, inak originál odložený
//!   v evidencii), nikdy zo starého prekladu, a vždy v presnom režime. Titulky autora, originál,
//!   prepis dabingu a stopy s neznámym pôvodom sa nikdy nemenia – ani preklad, ktorý niekto upravil
//!   (odtlačok textu nesedí so štítkom).
//! - **Ukážka** ([`ukazka`]): pár viet z jedného videa – originál, starý a nový preklad. Nič sa
//!   nemení, kým človek výmenu nepotvrdí ([`vymen`]).
//! - **Výmena** ([`vykonaj`]) je úloha radu prekladov: preklad → porovnanie po úsekoch
//!   ([`porovnanie`]) → starý preklad do evidencie → [`vloz::vymen`] (nový súbor vedľa → kontrola →
//!   nahradenie). Video ostáva v svojom priečinku. Keď sa medzitým zmenilo alebo zmizlo, nemení sa.
//! - Po prerušení (zatvorenie Komety, výpadok) úloha pokračuje: hotový preklad sa nerobí znova
//!   a dokončená výmena sa spozná podľa štítku novej stopy ([`Stitok::vymena`]).
//! - Odložený preklad sa nezmaže, kým nie je isté, že video má ešte starý. K videu sa priradí podľa
//!   štítku stopy, nie podľa cesty či času – nájde sa aj po presune, obnove zo zálohy alebo pridaní
//!   ďalšej stopy ([`sediace`]).

use super::preklad;
use super::preklady::{
    self, citaj_srt, jazyk_z_mena, je_titulky, odtlacok, rovnaka_cesta, Koniec, Listok, Oznacene,
};
use super::spracovanie::titulky::evidencia::{self, KopiaSrt, Miesto, Odlozene, OdlozenyPreklad};
use super::spracovanie::titulky::iris::{self, IrisPrekladac};
use super::spracovanie::titulky::nahradenie;
use super::spracovanie::titulky::porovnanie::{self, Suhrn};
use super::spracovanie::titulky::povod::{self, DruhStopy, Ponuka, Stitok};
use super::spracovanie::titulky::vloz::{self, Vlozenie, Vymena};
use super::spracovanie::titulky::ziskaj::{self, Stopa};
use super::Vnutro;
use crate::chyba::{Chyba, Vysledok};
use crate::jazyk::{iso639_1, zaklad};
use crate::media::srt::{na_srt, Titulok};
use crate::media::Druh;
use crate::preklad::katalog::Katalog;
use crate::preklad::prekladac::{trasa_z, Par};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// Najviac súborov v jednom hľadaní (celé „3 Preložené“ môže mať tisíce videí).
const NAJVIAC_SUBOROV: usize = 20_000;
/// Koľko miest ukáže ukážka.
const VIET_UKAZKY: usize = 6;

/// Druh úlohy v lístku.
pub const VYMENA: &str = "vymena";
pub const VRATENIE: &str = "vratenie";

// ---------------------------------------------------------------------------------------------
// Rozbor súboru
// ---------------------------------------------------------------------------------------------

/// Strojový preklad v súbore (alebo .srt vedľa neho).
#[derive(Clone, Debug)]
struct Najdeny {
    /// základný kód jazyka („cs“)
    jazyk: String,
    miesto: Miesto,
    stitok: Stitok,
    /// .srt vedľa videa s tým istým textom aj časmi („Titulky aj ako .srt“) – vymenia sa so stopou,
    /// inak by ich prehrávač zapol namiesto nového prekladu
    kopie: Vec<String>,
}

/// Odkiaľ sú titulky originálu.
#[derive(Clone, Debug, PartialEq)]
enum Zdroj {
    Stopa(usize),
    Srt(PathBuf),
    /// odložené v evidencii (do videa sa nevkladali)
    Evidencia(String),
}

/// Čo sa o súbore zistilo z hlavičky a z .srt vedľa neho.
#[derive(Clone, Debug, Default)]
struct Rozobrate {
    preklady: Vec<Najdeny>,
    /// jazyk a miesto titulkov originálu
    original: Option<(String, Zdroj)>,
    /// id výmen zo štítkov stôp (kvôli „Vrátiť predošlý preklad“)
    zaznamy: Vec<String>,
    /// titulky, ktorých sa Kometa nedotkne („CS – titulky autora alebo neznámy pôvod“)
    ine: Vec<String>,
    titulky: usize,
}

/// Titulková stopa alebo .srt na posúdenie.
struct Kandidat {
    kod: String,
    miesto: Miesto,
    druh: DruhStopy,
}

/// Prekladá Kometa z jazyka `z` do `do_` (podľa katalógu modelov, nie podľa nainštalovaných)?
fn trasa(z: &str, do_: &str) -> bool {
    let pary: HashSet<Par> = Katalog::aktualny()
        .modely
        .iter()
        .filter_map(|m| Par::z_textu(&m.par))
        .collect();
    z != do_ && trasa_z(&pary, z, do_).is_some()
}

/// Vyberie z kandidátov strojové preklady a titulky originálu – čistá logika.
fn posud_stopy(
    dir: &Path,
    kandidati: Vec<Kandidat>,
    trasa: &dyn Fn(&str, &str) -> bool,
) -> Rozobrate {
    let mut out = Rozobrate {
        titulky: kandidati.len(),
        ..Default::default()
    };
    let mut povodne: Vec<(String, Miesto, bool)> = vec![];
    for k in kandidati {
        let jazyk = zaklad(&iso639_1(&k.kod));
        match k.druh {
            DruhStopy::Strojovy(s) if !jazyk.is_empty() && jazyk != "und" => {
                let n = Najdeny {
                    jazyk: jazyk.clone(),
                    miesto: k.miesto,
                    stitok: *s,
                    kopie: vec![],
                };
                let Some(p) = out.preklady.iter_mut().find(|p| p.jazyk == jazyk) else {
                    out.preklady.push(n);
                    continue;
                };
                if let (Miesto::Stopa(_), Miesto::Srt(m)) = (&p.miesto, &n.miesto) {
                    let rovnake = !n.stitok.casy.is_empty()
                        && n.stitok.casy == p.stitok.casy
                        && n.stitok.text == p.stitok.text;
                    if rovnake {
                        p.kopie.push(m.clone());
                        continue;
                    }
                }
                // viac strojových prekladov jazyka: platí najnovší, ostatné ostanú
                let iny = if n.stitok.datum > p.stitok.datum {
                    std::mem::replace(p, n)
                } else {
                    n
                };
                for m in iny.kopie.iter().chain(match &iny.miesto {
                    Miesto::Srt(m) => Some(m),
                    Miesto::Stopa(_) => None,
                }) {
                    out.ine.push(format!(
                        "{} – starší preklad vedľa videa ({m})",
                        jazyk.to_uppercase()
                    ));
                }
            }
            DruhStopy::Original => povodne.push((jazyk, k.miesto, true)),
            DruhStopy::Ine if !jazyk.is_empty() && jazyk != "und" => {
                povodne.push((jazyk, k.miesto, false))
            }
            DruhStopy::Rec => out
                .ine
                .push(format!("{} – rozpoznaná reč", jazyk.to_uppercase())),
            _ => out.ine.push("titulky bez známeho jazyka".into()),
        }
    }
    // jazyk originálu podľa štítkov; originál je označený názvom, inak sú to jediné titulky v jazyku,
    // z ktorého Kometa do jazykov prekladov prekladá
    let z = out
        .preklady
        .iter()
        .map(|p| p.stitok.z.clone())
        .find(|z| !z.is_empty())
        .unwrap_or_default();
    let vhodny = |j: &str| {
        if z.is_empty() {
            out.preklady.iter().any(|p| trasa(j, &p.jazyk))
        } else {
            j == z
        }
    };
    let i = povodne
        .iter()
        .position(|(j, _, o)| *o && vhodny(j))
        // označený originál v jazyku, z ktorého sa neprekladá – dôvod to povie
        .or_else(|| povodne.iter().position(|(_, _, o)| *o && z.is_empty()))
        .or_else(|| {
            let v: Vec<usize> = (0..povodne.len())
                .filter(|&i| {
                    let j = &povodne[i].0;
                    vhodny(j) && !out.preklady.iter().any(|p| p.jazyk == *j)
                })
                .collect();
            let jediny_jazyk = v.iter().all(|&i| povodne[i].0 == povodne[v[0]].0);
            v.first().copied().filter(|_| jediny_jazyk)
        });
    if let Some(i) = i {
        let (j, m, _) = povodne.remove(i);
        out.original = Some((
            j,
            match m {
                Miesto::Stopa(i) => Zdroj::Stopa(i),
                Miesto::Srt(s) => Zdroj::Srt(dir.join(s)),
            },
        ));
    } else if let Some(p) = out
        .preklady
        .iter()
        .find(|p| !p.stitok.original.is_empty() && !p.stitok.z.is_empty())
    {
        if evidencia::original(&p.stitok.original).is_some() {
            out.original = Some((
                p.stitok.z.clone(),
                Zdroj::Evidencia(p.stitok.original.clone()),
            ));
        }
    }
    out.ine.extend(povodne.into_iter().map(|(j, _, o)| {
        format!(
            "{} – {}",
            j.to_uppercase(),
            if o {
                "originál"
            } else {
                "titulky autora alebo neznámy pôvod"
            }
        )
    }));
    out
}

/// Titulky .srt, ktoré patria k súboru s kmeňom `kmen` („film.srt“, „film.cs.srt“).
fn srt_k_suboru(kmen: &str, srt: &[PathBuf]) -> Vec<PathBuf> {
    srt.iter()
        .filter(|s| {
            let k = s
                .file_stem()
                .map(|x| x.to_string_lossy().into_owned())
                .unwrap_or_default();
            k == kmen || k.rsplit_once('.').is_some_and(|(a, _)| a == kmen)
        })
        .cloned()
        .collect()
}

fn kandidat_srt(p: &Path) -> Kandidat {
    let stitok = evidencia::najdi_srt(p);
    Kandidat {
        kod: stitok
            .as_ref()
            .map(|s| s.do_.clone())
            .unwrap_or_else(|| jazyk_z_mena(p)),
        miesto: Miesto::Srt(
            p.file_name()
                .map(|x| x.to_string_lossy().into_owned())
                .unwrap_or_default(),
        ),
        druh: match stitok {
            Some(s) => DruhStopy::Strojovy(Box::new(s)),
            None if citaj_srt(p).is_ok_and(|t| crate::rec::evidencia::je_z_reci(&t)) => {
                DruhStopy::Rec
            }
            None => DruhStopy::Ine,
        },
    }
}

/// Rozoberie video (alebo pri samotných titulkoch .srt originálu) a .srt, ktoré k nemu patria.
/// Číta len hlavičku videa a malé .srt.
fn rozober(subor: &Path, srt: &[PathBuf]) -> Vysledok<Rozobrate> {
    let mut kandidati = vec![];
    let mut zaznamy = vec![];
    let mut stopy = String::new();
    if !je_titulky(subor) {
        let c = crate::media::otvor(subor)?;
        stopy = vloz::odtlacok_stop(c.stopy());
        for (i, t) in c.stopy().iter().enumerate() {
            if t.druh() != Druh::Titulky {
                continue;
            }
            if let Some(s) = t.znacka.as_deref().and_then(Stitok::z_textu) {
                zaznamy.extend([s.vymena, s.predtym].into_iter().filter(|x| !x.is_empty()));
            }
            let kod = t.jazyk.clone().unwrap_or_default();
            kandidati.push(Kandidat {
                druh: povod::rozpoznaj(
                    t.nazov.as_deref().unwrap_or(""),
                    t.znacka.as_deref(),
                    &iso639_1(&kod),
                ),
                kod,
                miesto: Miesto::Stopa(i),
            });
        }
    }
    kandidati.extend(srt.iter().map(|s| kandidat_srt(s)));
    let mut r = posud_stopy(subor.parent().unwrap_or(Path::new(".")), kandidati, &trasa);
    // nový preklad už raz vyšiel rovnaký – platí jeho štítok
    r.zaznamy = zaznamy;
    let overene = evidencia::overene(subor, &odtlacok_videa(subor, &stopy));
    for p in &mut r.preklady {
        if let Some(s) = overene.get(&p.jazyk) {
            p.stitok = s.clone();
        }
    }
    Ok(r)
}

/// Odtlačok videa na zapamätanie: veľkosť, čas a zoznam stôp (prázdny = súbor nie je).
fn odtlacok_videa(video: &Path, stopy: &str) -> String {
    odtlacok(video)
        .map(|(n, cas)| format!("{n}:{cas}:{stopy}"))
        .unwrap_or_default()
}

/// .srt v priečinku súboru, ktoré k nemu patria (aj samotné titulky originálu).
fn srt_vedla(subor: &Path) -> Vec<PathBuf> {
    let vsetky: Vec<PathBuf> = std::fs::read_dir(subor.parent().unwrap_or(Path::new(".")))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| je_titulky(p))
        .collect();
    let mut v = srt_k_suboru(&kmen_suboru(subor), &vsetky);
    v.sort();
    v
}

/// Kmeň, podľa ktorého sa k súboru hľadajú .srt: „film.mkv“ aj „film.ru.srt“ → „film“.
fn kmen_suboru(p: &Path) -> String {
    let k = p
        .file_stem()
        .map(|x| x.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !je_titulky(p) {
        return k;
    }
    match k.rsplit_once('.') {
        Some((a, j)) if crate::jazyk::podla_kodu(j.split(' ').next().unwrap_or(j)).is_some() => {
            a.to_string()
        }
        _ => k,
    }
}

// ---------------------------------------------------------------------------------------------
// Nájdenie starších prekladov
// ---------------------------------------------------------------------------------------------

/// Preklad v zozname okna.
#[derive(Clone, Debug, Serialize)]
pub struct StarsiPreklad {
    pub jazyk: String,
    /// čím je preložený, napr. „IRIS 0.6.2 · rýchly · 23. 12. 2026“
    pub cim: String,
    /// „zlepsit“ alebo „znova“ (lepší výsledok sa nečaká)
    pub ponuka: &'static str,
    pub dovod: String,
    /// .srt vedľa videa (nie stopa v ňom)
    pub vedla: bool,
    /// .srt vedľa videa s tými istými titulkami – vymenia sa tiež
    pub kopie: Vec<String>,
}

/// Odložený preklad, ktorý sa dá k súboru vrátiť.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Predosly {
    pub id: String,
    pub jazyky: Vec<String>,
}

/// Súbor v zozname okna.
#[derive(Clone, Debug, Default, Serialize)]
pub struct StarsiSubor {
    pub cesta: String,
    pub meno: String,
    /// priečinok, v ktorom je (relatívne k vybranému)
    pub priecinok: String,
    pub preklady: Vec<StarsiPreklad>,
    /// titulky, ktoré ostanú bez zmeny
    pub ine: Vec<String>,
    /// „zlepsit“, „znova“ alebo „preskocit“
    pub stav: &'static str,
    /// prečo sa preskočí
    pub dovod: String,
    /// odložené preklady, ktoré sa dajú vrátiť (najnovšie prvé)
    pub predosle: Vec<Predosly>,
}

/// Prečo sa súbor nedá preložiť znova; prázdne = dá sa.
fn dovod_preskocenia(r: &Rozobrate) -> String {
    if r.titulky == 0 {
        return "nemá titulky".into();
    }
    if r.preklady.is_empty() {
        return "nemá strojový preklad – titulky autora, originál a neznáme titulky Kometa nemení"
            .into();
    }
    match &r.original {
        None => "chýbajú titulky originálu, z ktorých by sa prekladalo".into(),
        Some((z, _)) if !r.preklady.iter().any(|p| trasa(z, &p.jazyk)) => format!(
            "z jazyka {} do {} Kometa neprekladá",
            z.to_uppercase(),
            r.preklady
                .iter()
                .map(|p| p.jazyk.to_uppercase())
                .collect::<Vec<_>>()
                .join(", ")
        ),
        _ => String::new(),
    }
}

fn starsi(
    subor: &Path,
    srt: &[PathBuf],
    zaklad_cesty: &Path,
    koren: &Path,
    odlozene: &Zaznamy,
) -> StarsiSubor {
    let mut out = StarsiSubor {
        cesta: subor.to_string_lossy().into_owned(),
        meno: subor
            .file_name()
            .map(|x| x.to_string_lossy().into_owned())
            .unwrap_or_default(),
        priecinok: subor
            .parent()
            .and_then(|d| d.strip_prefix(zaklad_cesty).ok())
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default(),
        stav: "preskocit",
        ..Default::default()
    };
    if preklady::chraneny_subor(koren, subor) {
        out.dovod = "ešte len čaká na preklad".into();
        return out;
    }
    let r = match rozober(subor, srt) {
        Ok(r) => r,
        Err(e) => {
            out.dovod = format!(
                "súbor sa nedá prečítať: {}",
                e.to_string().lines().next().unwrap_or("")
            );
            return out;
        }
    };
    out.predosle = odlozene.pre(subor, &r.zaznamy);
    out.dovod = dovod_preskocenia(&r);
    out.ine = r.ine.clone();
    let z = r.original.map(|(z, _)| z).unwrap_or_default();
    out.preklady = r
        .preklady
        .iter()
        .map(|p| {
            let (ponuka, dovod) = if out.dovod.is_empty() && !trasa(&z, &p.jazyk) {
                ("", format!("z {} sa neprekladá", z.to_uppercase()))
            } else {
                match povod::posud(&p.stitok) {
                    Ponuka::Zlepsit(d) => ("zlepsit", d),
                    Ponuka::Znova(d) => ("znova", d),
                }
            };
            StarsiPreklad {
                jazyk: p.jazyk.clone(),
                cim: p.stitok.popis(),
                ponuka,
                dovod,
                vedla: matches!(p.miesto, Miesto::Srt(_)),
                kopie: p.kopie.clone(),
            }
        })
        .collect();
    if out.dovod.is_empty() {
        out.stav = if out.preklady.iter().any(|p| p.ponuka == "zlepsit") {
            "zlepsit"
        } else {
            "znova"
        };
    }
    out
}

/// Nájde staršie preklady vo vybraných súboroch a priečinkoch.
pub async fn najdi(v: &Arc<Vnutro>, cesty: Vec<PathBuf>) -> Value {
    let koren = preklady::koren(v);
    let r = tokio::task::spawn_blocking(move || {
        let odlozene = Zaznamy::nacitaj();
        let mut out: Vec<StarsiSubor> = vec![];
        let mut videne: HashSet<PathBuf> = HashSet::new();
        for vybrane in &cesty {
            let mut subory = vec![];
            preklady::zoznam_suborov(vybrane, 0, NAJVIAC_SUBOROV, &mut subory);
            let zaklad_cesty = if vybrane.is_dir() {
                vybrane.clone()
            } else {
                vybrane.parent().map(Path::to_path_buf).unwrap_or_default()
            };
            // .srt po priečinkoch; pri vybranom jednom súbore tie, čo sú vedľa neho
            let mut srt: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
            for s in subory.iter().filter(|s| je_titulky(s)) {
                srt.entry(s.parent().map(Path::to_path_buf).unwrap_or_default())
                    .or_default()
                    .push(s.clone());
            }
            for s in subory.iter().filter(|s| !je_titulky(s)) {
                if !videne.insert(s.clone()) {
                    continue;
                }
                let k_nemu = if vybrane.is_dir() {
                    srt.get(s.parent().unwrap_or(Path::new("")))
                        .map(|v| srt_k_suboru(&kmen_suboru(s), v))
                        .unwrap_or_default()
                } else {
                    srt_vedla(s)
                };
                videne.extend(k_nemu.iter().cloned());
                out.push(starsi(s, &k_nemu, &zaklad_cesty, &koren, &odlozene));
            }
            // samotné titulky: „film.ru.srt“ s prekladmi „film.cs.srt“, „film.sk.srt“
            for s in subory.iter().filter(|s| je_titulky(s)) {
                if videne.contains(s) {
                    continue;
                }
                let skupina = srt_vedla(s);
                videne.extend(skupina.iter().cloned());
                videne.insert(s.clone());
                // hlavný je originál, ktorý patrí k prekladom
                let hlavny = match rozober(s, &skupina).ok().and_then(|r| r.original) {
                    Some((_, Zdroj::Srt(p))) => p,
                    _ => s.clone(),
                };
                out.push(starsi(&hlavny, &skupina, &zaklad_cesty, &koren, &odlozene));
            }
        }
        out
    })
    .await
    .unwrap_or_default();
    let mut r = r;
    for x in &mut r {
        if vo_vymene(v, Path::new(&x.cesta)) {
            x.stav = "preskocit";
            x.dovod = "už je v rade prekladov".into();
            x.predosle.clear();
        }
    }
    json!({ "subory": r })
}

// ---------------------------------------------------------------------------------------------
// Ku ktorému videu patrí odložený preklad
// ---------------------------------------------------------------------------------------------

fn bajty(p: &Path) -> String {
    std::fs::read(p)
        .map(|b| evidencia::odtlacok_bajtov(&b))
        .unwrap_or_default()
}

/// Odtlačok titulkov originálu súboru (prázdny = nemá ich). Pri videu číta celý súbor.
fn odtlacok_originalu(subor: &Path) -> String {
    let Ok(r) = rozober(subor, &srt_vedla(subor)) else {
        return String::new();
    };
    r.original
        .and_then(|(_, z)| nacitaj_titulky(subor, &z, &[], &CancellationToken::new()).ok())
        .map(|(t, _)| evidencia::odtlacok_ulozenych(&t))
        .unwrap_or_default()
}

/// Ktoré preklady záznamu `o` sú teraz naozaj v súbore a kde: (index v `o.preklady`, miesto).
/// Stopa sa spozná podľa id výmeny v štítku; keď ju iný program bez štítku prekopíroval, podľa
/// textu. .srt podľa presného obsahu. Kde štítok nie je, musí sedieť aj originál – rovnaké meno
/// môže mať iné video.
fn sediace(subor: &Path, o: &Odlozene) -> Vysledok<Vec<(usize, Miesto)>> {
    let mut out: Vec<(usize, Miesto)> = vec![];
    let to_iste_video = {
        let mut x = None;
        move || {
            *x.get_or_insert_with(|| {
                rovnaka_cesta(Path::new(&o.video), subor)
                    || !o.original.is_empty() && odtlacok_originalu(subor) == o.original
            })
        }
    };
    let mut to_iste_video = to_iste_video;
    if !je_titulky(subor) {
        let mut bez_stitku: Vec<(usize, usize)> = vec![];
        let c = crate::media::otvor(subor)?;
        for (i, t) in c.stopy().iter().enumerate() {
            if t.druh() != Druh::Titulky {
                continue;
            }
            let jazyk = zaklad(&iso639_1(t.jazyk.as_deref().unwrap_or("")));
            let Some(k) = o
                .preklady
                .iter()
                .position(|p| p.jazyk == jazyk && matches!(p.miesto, Miesto::Stopa(_)))
            else {
                continue;
            };
            match t.znacka.as_deref() {
                Some(z) => {
                    if Stitok::z_textu(z).is_some_and(|s| s.vymena == o.id || s.predtym == o.id) {
                        out.push((k, Miesto::Stopa(i)));
                    }
                }
                None => bez_stitku.push((k, i)),
            }
        }
        drop(c);
        let meno = |p: &Path| p.file_name().map(|n| n.to_owned());
        bez_stitku.retain(|(k, _)| !out.iter().any(|(j, _)| j == k));
        if !bez_stitku.is_empty() && meno(subor) == meno(Path::new(&o.video)) {
            let indexy: Vec<usize> = bez_stitku.iter().map(|x| x.1).collect();
            let texty = titulky_stop(subor, &indexy, &CancellationToken::new())?;
            for (k, i) in bez_stitku {
                let t = &texty[&i];
                let novy = &o.preklady[k].novy_text;
                if !t.is_empty()
                    && (evidencia::odtlacok_textu(t) == *novy
                        || evidencia::odtlacok_ulozenych(t) == *novy)
                    && !out.iter().any(|(j, _)| *j == k)
                    && to_iste_video()
                {
                    out.push((k, Miesto::Stopa(i)));
                }
            }
        }
    }
    for (k, p) in o.preklady.iter().enumerate() {
        let Miesto::Srt(meno) = &p.miesto else {
            continue;
        };
        if p.novy_obsah.is_empty() {
            continue;
        }
        let mut vedla = srt_vedla(subor);
        vedla.sort_by_key(|x| x.file_name().is_none_or(|n| *n != **meno));
        if let Some(n) = vedla
            .iter()
            .find(|x| bajty(x) == p.novy_obsah)
            .and_then(|x| x.file_name())
        {
            if to_iste_video() {
                out.push((k, Miesto::Srt(n.to_string_lossy().into_owned())));
            }
        }
    }
    Ok(out)
}

/// Odložené preklady pripravené na rýchle hľadanie pri tisícoch videí.
struct Zaznamy {
    /// najnovšie prvé
    vsetky: Vec<Odlozene>,
    podla_id: HashMap<String, usize>,
    podla_mena: HashMap<String, Vec<usize>>,
}

fn male_meno(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

impl Zaznamy {
    fn nacitaj() -> Self {
        let vsetky = evidencia::odlozene();
        let mut podla_mena: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, o) in vsetky.iter().enumerate() {
            podla_mena
                .entry(male_meno(Path::new(&o.video)))
                .or_default()
                .push(i);
        }
        Zaznamy {
            podla_id: vsetky
                .iter()
                .enumerate()
                .map(|(i, o)| (o.id.clone(), i))
                .collect(),
            podla_mena,
            vsetky,
        }
    }

    /// Čo sa dá k súboru vrátiť; `id` = výmeny zo štítkov jeho stôp.
    fn pre(&self, subor: &Path, id: &[String]) -> Vec<Predosly> {
        let mut kandidati: Vec<usize> = id
            .iter()
            .filter_map(|x| self.podla_id.get(x).copied())
            .chain(
                self.podla_mena
                    .get(&male_meno(subor))
                    .into_iter()
                    .flatten()
                    .copied(),
            )
            .collect();
        kandidati.sort_unstable();
        kandidati.dedup();
        kandidati
            .into_iter()
            .map(|i| &self.vsetky[i])
            .filter_map(|o| {
                let jazyky: Vec<String> = sediace(subor, o)
                    .ok()?
                    .iter()
                    .map(|(k, _)| o.preklady[*k].jazyk.clone())
                    .collect();
                (!jazyky.is_empty()).then(|| Predosly {
                    id: o.id.clone(),
                    jazyky,
                })
            })
            .collect()
    }
}

/// Čaká súbor na výmenu prekladu alebo na titulky z dabingu (alebo sa práve mení)?
pub fn vo_vymene(v: &Vnutro, cesta: &Path) -> bool {
    super::dabing::v_rade(v, cesta) || caka_na_vymenu(v, cesta)
}

fn caka_na_vymenu(v: &Vnutro, cesta: &Path) -> bool {
    let cesty: Vec<String> = v
        .preklady
        .lock()
        .unwrap()
        .ulohy
        .iter()
        .filter(|u| !u.cesta.is_empty() && matches!(u.stav.as_str(), "caka" | "bezi" | "chyba"))
        .map(|u| u.cesta.clone())
        .collect();
    cesty.iter().any(|c| rovnaka_cesta(Path::new(c), cesta))
}

// ---------------------------------------------------------------------------------------------
// Čítanie titulkov a preklad
// ---------------------------------------------------------------------------------------------

/// Titulky viacerých stôp súboru naraz – jedným prečítaním (video môže mať gigabajty). Počíta –
/// volaj mimo vlákien async.
fn titulky_stop(
    cesta: &Path,
    indexy: &[usize],
    zrus: &CancellationToken,
) -> Vysledok<HashMap<usize, Vec<Titulok>>> {
    let mut out: HashMap<usize, Vec<Titulok>> = indexy.iter().map(|i| (*i, vec![])).collect();
    if out.is_empty() {
        return Ok(out);
    }
    let mut c = crate::media::otvor(cesta)?;
    let mut n = 0usize;
    while let Some(x) = c.dalsia()? {
        n += 1;
        if n.is_multiple_of(4096) && zrus.is_cancelled() {
            return Err(Chyba::Pauza);
        }
        let Some(t) = out.get_mut(&x.stopa) else {
            continue;
        };
        let text = String::from_utf8_lossy(&x.data).trim().to_string();
        if text.is_empty() {
            continue;
        }
        let od = x.pts.max(0) / 1_000_000;
        t.push(Titulok {
            od,
            do_: od + (x.trvanie.max(0) / 1_000_000).max(1),
            text,
        });
    }
    for t in out.values_mut() {
        t.sort_by_key(|t| t.od);
    }
    Ok(out)
}

/// Titulky originálu a starých prekladov (v poradí `preklady`).
fn nacitaj_titulky(
    subor: &Path,
    zdroj: &Zdroj,
    miesta: &[&Miesto],
    zrus: &CancellationToken,
) -> Vysledok<(Vec<Titulok>, Vec<Vec<Titulok>>)> {
    let dir = subor.parent().unwrap_or(Path::new("."));
    let mut indexy: Vec<usize> = miesta
        .iter()
        .filter_map(|m| match m {
            Miesto::Stopa(i) => Some(*i),
            Miesto::Srt(_) => None,
        })
        .collect();
    if let Zdroj::Stopa(i) = zdroj {
        indexy.push(*i);
    }
    let mut stopy = titulky_stop(subor, &indexy, zrus)?;
    let original = match zdroj {
        Zdroj::Stopa(i) => stopy.remove(i).unwrap_or_default(),
        Zdroj::Srt(p) => citaj_srt(p)?,
        Zdroj::Evidencia(h) => evidencia::original(h).unwrap_or_default(),
    };
    if original.is_empty() {
        return Err(Chyba::Ine("titulky originálu sú prázdne".into()));
    }
    let stare = miesta
        .iter()
        .map(|m| match m {
            Miesto::Stopa(i) => Ok(stopy.remove(i).unwrap_or_default()),
            Miesto::Srt(s) => citaj_srt(&dir.join(s)),
        })
        .collect::<Vysledok<Vec<_>>>()?;
    Ok((original, stare))
}

/// Prekladač na výmenu: vždy presný režim, ostatné podľa nastavení. Blokuje (hľadá modely).
fn prekladac(
    (zapnuty, vlakna): (bool, usize),
    z: &str,
    ciele: &[String],
) -> Vysledok<IrisPrekladac> {
    IrisPrekladac::z_volieb((zapnuty, None, vlakna), Some(z), ciele).map_err(Chyba::Ine)
}

fn volby(v: &Vnutro) -> (bool, usize) {
    let n = v.nastavenia.lock().unwrap();
    (iris::volby(&n).0, preklad::vlakna(&n))
}

// ---------------------------------------------------------------------------------------------
// Ukážka
// ---------------------------------------------------------------------------------------------

/// Čo vymeniť: súbor a jazyky prekladov.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct NaVymenu {
    pub cesta: String,
    #[serde(default)]
    pub jazyky: Vec<String>,
}

/// Nový a starý text jedného miesta v jednom jazyku.
#[derive(Clone, Debug, Default, Serialize)]
pub struct UkazkaPrekladu {
    pub jazyk: String,
    pub stary: String,
    pub novy: String,
    /// nový má zjavnú chybu – pri výmene na tomto mieste ostane starý text
    pub ostane_stary: bool,
    pub chyby: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct MiestoUkazky {
    /// čas vo videu (ms)
    pub od: i64,
    pub original: String,
    pub preklady: Vec<UkazkaPrekladu>,
}

/// Stav ukážky pre okno.
#[derive(Default)]
pub struct StavUkazky {
    /// „“ | „bezi“ | „hotovo“ | „chyba“
    stav: &'static str,
    cesta: String,
    nazov: String,
    chyba: String,
    poznamka: String,
    miesta: Vec<MiestoUkazky>,
    zrus: Option<CancellationToken>,
}

impl StavUkazky {
    pub fn pre_okno(&self) -> Value {
        if self.stav.is_empty() {
            return Value::Null;
        }
        json!({
            "stav": self.stav,
            "cesta": self.cesta,
            "nazov": self.nazov,
            "chyba": self.chyba,
            "poznamka": self.poznamka,
            "miesta": self.miesta,
        })
    }
}

/// Pripraví ukážku na pozadí (výsledok je v `stav.preklady.ukazka`). Nič sa nemení.
pub fn ukazka(v: &Arc<Vnutro>, co: NaVymenu) {
    let zrus = CancellationToken::new();
    {
        let mut s = v.preklady.lock().unwrap();
        if let Some(z) = s.ukazka.zrus.take() {
            z.cancel();
        }
        s.ukazka = StavUkazky {
            stav: "bezi",
            cesta: co.cesta.clone(),
            nazov: Path::new(&co.cesta)
                .file_name()
                .map(|x| x.to_string_lossy().into_owned())
                .unwrap_or_default(),
            zrus: Some(zrus.clone()),
            ..Default::default()
        };
    }
    let (v2, volby) = (v.clone(), volby(v));
    v.rt_spawn(async move {
        let z2 = zrus.clone();
        let r = tokio::task::spawn_blocking(move || priprav_ukazku(&co, volby, &z2))
            .await
            .unwrap_or_else(|e| Err(Chyba::Ine(format!("ukážka sa prerušila: {e}"))));
        let mut s = v2.preklady.lock().unwrap();
        if zrus.is_cancelled() {
            return; // medzitým zavretá alebo nahradená inou
        }
        match r {
            Ok((poznamka, m)) => {
                s.ukazka.stav = "hotovo";
                s.ukazka.poznamka = poznamka;
                s.ukazka.miesta = m;
            }
            Err(e) => {
                s.ukazka.stav = "chyba";
                s.ukazka.chyba = e.to_string();
            }
        }
    });
}

/// Zavrie ukážku (rozpracovaná sa zruší).
pub fn zavri_ukazku(v: &Vnutro) {
    let mut s = v.preklady.lock().unwrap();
    if let Some(z) = s.ukazka.zrus.take() {
        z.cancel();
    }
    s.ukazka = StavUkazky::default();
}

/// Overí, čo sa dá v súbore vymeniť: jazyk originálu, jeho miesto a preklady v žiadaných jazykoch.
fn over_vymenu(co: &NaVymenu) -> Vysledok<(String, Zdroj, Vec<Najdeny>)> {
    let subor = Path::new(&co.cesta);
    if !subor.is_file() {
        return Err(Chyba::Ine("súbor už nie je".into()));
    }
    let r = rozober(subor, &srt_vedla(subor))?;
    let d = dovod_preskocenia(&r);
    let Some((z, zdroj)) = r.original.filter(|_| d.is_empty()) else {
        return Err(Chyba::Ine(d));
    };
    let vybrane: Vec<Najdeny> = r
        .preklady
        .into_iter()
        .filter(|p| co.jazyky.contains(&p.jazyk) && trasa(&z, &p.jazyk))
        .collect();
    if vybrane.is_empty() {
        return Err(Chyba::Ine("nie je v ňom preklad na výmenu".into()));
    }
    Ok((z, zdroj, vybrane))
}

fn priprav_ukazku(
    co: &NaVymenu,
    volby: (bool, usize),
    zrus: &CancellationToken,
) -> Vysledok<(String, Vec<MiestoUkazky>)> {
    let subor = Path::new(&co.cesta);
    let (z, zdroj, vybrane) = over_vymenu(co)?;
    let bez_stitku: Vec<String> = vybrane
        .iter()
        .filter(|p| p.stitok.text.is_empty())
        .map(|p| p.jazyk.to_uppercase())
        .collect();
    let poznamka = if bez_stitku.is_empty() {
        String::new()
    } else {
        format!(
            "Pri doterajšom preklade ({}) sa nedá zistiť, či si ho neupravoval ručne – prípadné \
             úpravy by nahradil nový text (predošlý preklad sa dá vrátiť).",
            bez_stitku.join(", ")
        )
    };
    let ciele: Vec<String> = vybrane.iter().map(|p| p.jazyk.clone()).collect();
    let p = prekladac(volby, &z, &ciele)?.bez_cakania();
    let miesta: Vec<&Miesto> = vybrane.iter().map(|p| &p.miesto).collect();
    let (original, stare) = nacitaj_titulky(subor, &zdroj, &miesta, zrus)?;
    let original = porovnanie::zoradene(original);
    // miesta podľa prvého jazyka; ostatné jazyky sa k nim priradia podľa času
    let useky = porovnanie::na_ukazku(&original, &stare[0], VIET_UKAZKY);
    let vzorka: Vec<Titulok> = useky
        .iter()
        .flat_map(|u| original[u.original.clone()].iter().cloned())
        .collect();
    let nove = ziskaj::preloz_iris(&p, &vzorka, &z, &ciele, zrus, &|_, _, _| {})?;
    let v_case = |t: &[Titulok], od: i64, do_: i64| -> Vec<Titulok> {
        t.iter()
            .filter(|x| x.od >= od - 60 && x.od < do_ - 60)
            .cloned()
            .collect()
    };
    let miesta = useky
        .iter()
        .map(|u| {
            let o = &original[u.original.clone()];
            let od = o.first().map(|t| t.od).unwrap_or(0);
            let do_ = original
                .get(u.original.end)
                .map(|t| t.od)
                .unwrap_or(i64::MAX);
            let preklady = vybrane
                .iter()
                .zip(&stare)
                .map(|(p, stary)| {
                    let novy = nove
                        .iter()
                        .find(|(k, _)| *k == p.jazyk)
                        .map(|(_, t)| v_case(t, od, do_))
                        .unwrap_or_default();
                    let stary = v_case(stary, od, do_);
                    let r = porovnanie::porovnaj(
                        o,
                        &stary,
                        &novy,
                        &z,
                        &p.jazyk,
                        p.stitok.druh == povod::IRIS,
                    );
                    UkazkaPrekladu {
                        jazyk: p.jazyk.clone(),
                        stary: porovnanie::text(&stary),
                        novy: porovnanie::text(&novy),
                        ostane_stary: r.suhrn.ponechane > 0,
                        chyby: r
                            .useky
                            .iter()
                            .flat_map(|u| u.chyby.iter().map(|c| c.to_string()))
                            .collect(),
                    }
                })
                .collect();
            MiestoUkazky {
                od,
                original: porovnanie::text(o),
                preklady,
            }
        })
        .collect();
    Ok((poznamka, miesta))
}

// ---------------------------------------------------------------------------------------------
// Úloha výmeny
// ---------------------------------------------------------------------------------------------

/// Jeden preklad, ktorý sa vymieňa.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StopaVymeny {
    pub jazyk: String,
    pub miesto: Miesto,
    /// štítok starého prekladu
    pub stary: Stitok,
    /// štítok nového prekladu (po preložení)
    #[serde(default)]
    pub novy: Option<Stitok>,
    /// nový text je iný než starý (inak sa v súbore nemení)
    #[serde(default)]
    pub zmeneny: bool,
    /// .srt vedľa videa s tými istými titulkami ako stopa – vymenia sa s ňou
    #[serde(default)]
    pub kopie: Vec<Kopia>,
}

/// .srt vedľa videa, ktoré sa vymieňa spolu so stopou: jeho meno a mená odloženého starého
/// a pripraveného nového obsahu v priečinku záznamu.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kopia {
    pub meno: String,
    pub stary: String,
    pub novy: String,
}

impl Kopia {
    fn nova(jazyk: &str, i: usize, meno: &str) -> Self {
        Kopia {
            meno: meno.to_string(),
            stary: format!("{jazyk}.kopia{i}.srt"),
            novy: format!("{jazyk}.kopia{i}.novy.srt"),
        }
    }
}

impl StopaVymeny {
    /// Všetky .srt vedľa videa, ktoré sa majú vymeniť.
    fn srt(&self) -> Vec<Kopia> {
        let hlavny = match &self.miesto {
            Miesto::Srt(m) => Some(Kopia {
                meno: m.clone(),
                stary: format!("{}.srt", self.jazyk),
                novy: format!("{}.novy.srt", self.jazyk),
            }),
            Miesto::Stopa(_) => None,
        };
        hlavny.into_iter().chain(self.kopie.clone()).collect()
    }
}

/// Údaje výmeny v lístku úlohy.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VymenaListka {
    /// [`VYMENA`] alebo [`VRATENIE`]
    pub druh: String,
    pub stopy: Vec<StopaVymeny>,
    /// pri vrátení: záznam, z ktorého sa berie predošlý preklad
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub zaznam: String,
    /// odtlačok stôp videa pri zaradení ([`vloz::odtlacok_stop`]) – výmena v inej Komete čas súboru
    /// nezmení
    #[serde(default)]
    pub stopy_videa: String,
    /// odtlačok titulkov originálu
    #[serde(default)]
    pub original: String,
    /// nové preklady sú pripravené v evidencii (po reštarte sa neprekladá znova)
    #[serde(default)]
    pub pripravene: bool,
    #[serde(default)]
    pub suhrn: Suhrn,
}

fn subor_stary(id: &str, jazyk: &str) -> PathBuf {
    evidencia::priecinok_odlozenych(id).join(format!("{jazyk}.srt"))
}

fn subor_novy(id: &str, jazyk: &str) -> PathBuf {
    evidencia::priecinok_odlozenych(id).join(format!("{jazyk}.novy.srt"))
}

fn novy_listok(v: &Vnutro, subor: &Path, z: &str, mut vymena: VymenaListka) -> Vysledok<Listok> {
    let (velkost, zmenene_ms) =
        odtlacok(subor).ok_or_else(|| Chyba::Ine("súbor už nie je".into()))?;
    if !je_titulky(subor) {
        vymena.stopy_videa = vloz::odtlacok_stop_suboru(subor);
    }
    // položka frontu, ktorej súbor to je – ochrana pred mazaním a stav pri nej
    let polozka = v
        .fronta
        .lock()
        .unwrap()
        .polozky
        .iter()
        .find(|p| !p.subor.is_empty() && !p.chranena() && rovnaka_cesta(Path::new(&p.subor), subor))
        .map(|p| p.id.clone())
        .unwrap_or_default();
    Ok(Listok {
        verzia: 1,
        id: super::fronta::nove_id(),
        polozka,
        nazov: subor
            .file_stem()
            .map(|x| x.to_string_lossy().into_owned())
            .unwrap_or_default(),
        video: subor.to_string_lossy().into_owned(),
        velkost,
        zmenene_ms,
        z: z.to_string(),
        ciele: vymena.stopy.iter().map(|s| s.jazyk.clone()).collect(),
        koren: preklady::koren(v).to_string_lossy().into_owned(),
        len_titulky: je_titulky(subor),
        vymena: Some(vymena),
        stav: "caka".into(),
        vytvorene: super::fronta::teraz(),
        ..Default::default()
    })
}

/// Zaradí výmeny do radu prekladov (po súhlase človeka v ukážke).
pub async fn vymen(v: &Arc<Vnutro>, polozky: Vec<NaVymenu>) -> Vysledok<Value> {
    let v2 = v.clone();
    tokio::task::spawn_blocking(move || {
        let (mut pridane, mut chyby, mut modely_ok) = (0usize, vec![], HashSet::new());
        for co in polozky {
            let subor = PathBuf::from(&co.cesta);
            let meno = subor
                .file_name()
                .map(|x| x.to_string_lossy().into_owned())
                .unwrap_or_default();
            let r = (|| {
                if vo_vymene(&v2, &subor) {
                    return Err(Chyba::Ine("už je v rade".into()));
                }
                if preklady::chraneny_subor(&preklady::koren(&v2), &subor) {
                    return Err(Chyba::Ine("ešte len čaká na preklad".into()));
                }
                let (z, _, vybrane) = over_vymenu(&co)?;
                for p in &vybrane {
                    if !modely_ok.contains(&(z.clone(), p.jazyk.clone())) {
                        prekladac(volby(&v2), &z, std::slice::from_ref(&p.jazyk))?;
                        modely_ok.insert((z.clone(), p.jazyk.clone()));
                    }
                }
                let l = novy_listok(
                    &v2,
                    &subor,
                    &z,
                    VymenaListka {
                        druh: VYMENA.into(),
                        stopy: vybrane
                            .into_iter()
                            .map(|p| StopaVymeny {
                                jazyk: p.jazyk,
                                miesto: p.miesto,
                                stary: p.stitok,
                                novy: None,
                                zmeneny: false,
                                kopie: vec![],
                            })
                            .collect(),
                        ..Default::default()
                    },
                )?;
                preklady::uloz_listok(&l)?;
                Ok(l)
            })();
            match r {
                Ok(l) => {
                    preklady::zarad(&v2, &l);
                    pridane += 1;
                }
                Err(e) => chyby.push(format!("{meno}: {e}")),
            }
        }
        if pridane > 0 {
            v2.zapis(format!(
                "🔁 Výmena starších prekladov: v rade {pridane} {}",
                match pridane {
                    1 => "súbor",
                    2..=4 => "súbory",
                    _ => "súborov",
                }
            ));
        }
        json!({"pridane": pridane, "chyby": chyby})
    })
    .await
    .map_err(|e| Chyba::Ine(e.to_string()))
}

/// „Vrátiť predošlý preklad“: zaradí vrátenie zo záznamu `id`. `cesta` = súbor, pri ktorom to
/// človek zvolil (mohol sa medzitým presunúť; prázdna = kde bol). Vráti id úlohy.
pub fn vrat(v: &Arc<Vnutro>, id: &str, cesta: &str) -> Vysledok<Value> {
    let o = evidencia::nacitaj_odlozene(id)
        .ok_or_else(|| Chyba::Ine("Predošlý preklad už v evidencii nie je.".into()))?;
    let (video, sediace) = najdi_video(v, &o, cesta).ok_or_else(|| {
        Chyba::Ine(
            "Vo videu už nie je preklad z tejto výmeny, alebo sa video nenašlo – vyber ho v časti \
             „Staršie preklady“ a skús to odtiaľ."
                .into(),
        )
    })?;
    if vo_vymene(v, &video) {
        return Err(Chyba::Ine("Video už je v rade prekladov.".into()));
    }
    let mut l = novy_listok(
        v,
        &video,
        o.preklady.first().map(|p| p.z.as_str()).unwrap_or(""),
        VymenaListka {
            druh: VRATENIE.into(),
            zaznam: o.id.clone(),
            original: o.original.clone(),
            ..Default::default()
        },
    )?;
    let mut stopy = vec![];
    for (k, miesto) in sediace {
        let p = &o.preklady[k];
        let mut stary_z = Stitok::z_textu(&p.znacka)
            .unwrap_or_else(|| Stitok::bez_stitku(&p.z, &zaklad(&p.jazyk)));
        stary_z.druh = p.druh.clone();
        // vrátený preklad vznikol výmenou, ktorá sa dá vrátiť tiež
        if !stary_z.vymena.is_empty() {
            stary_z.predtym = stary_z.vymena;
        }
        stary_z.vymena = l.id.clone();
        stopy.push(StopaVymeny {
            jazyk: zaklad(&p.jazyk),
            miesto,
            // to, čo je vo videu teraz (skontroluje sa podľa textu)
            stary: Stitok {
                text: p.novy_text.clone(),
                ..Default::default()
            },
            novy: Some(stary_z),
            zmeneny: true,
            kopie: vec![],
        });
    }
    l.ciele = stopy.iter().map(|s| s.jazyk.clone()).collect();
    if let Some(x) = l.vymena.as_mut() {
        x.stopy = stopy;
    }
    preklady::uloz_listok(&l)?;
    preklady::zarad(v, &l);
    Ok(json!(l.id))
}

/// Video záznamu a preklady, ktoré v ňom z neho sú: zvolené človekom, inak na pôvodnom mieste,
/// inak súbor frontu s rovnakým menom.
fn najdi_video(v: &Vnutro, o: &Odlozene, cesta: &str) -> Option<(PathBuf, Vec<(usize, Miesto)>)> {
    let skus = |p: PathBuf| {
        let s = sediace(&p, o).ok().filter(|s| !s.is_empty())?;
        Some((p, s))
    };
    if Path::new(cesta).is_file() {
        return skus(PathBuf::from(cesta));
    }
    let c = PathBuf::from(&o.video);
    let zname: Vec<String> = {
        let f = v.fronta.lock().unwrap();
        f.polozky.iter().map(|p| p.subor.clone()).collect()
    };
    std::iter::once(c.clone())
        .chain(
            zname
                .into_iter()
                .map(PathBuf::from)
                .filter(|p| p.file_name() == c.file_name()),
        )
        .filter(|p| p.is_file())
        .find_map(skus)
}

/// Zmaže pracovné súbory úlohy, ktorá nič nevymenila. Keď video (alebo .srt pri ňom) už nový
/// preklad má – alebo sa to nedá zistiť – odložený starý ostane. Vráti, či je niečo vymenené.
pub fn uprac(l: &Listok) -> bool {
    uprac_zaznam(&l.id)
}

fn uprac_zaznam(id: &str) -> bool {
    let Some(mut o) = evidencia::nacitaj_odlozene(id) else {
        // záznam, ktorý sa nedá prečítať, ostane (môže byť z novšej Komety)
        if !evidencia::priecinok_odlozenych(id)
            .join("zaznam.json")
            .exists()
        {
            evidencia::zmaz_odlozene(id);
        }
        return false;
    };
    if o.velkost > 0 {
        return true;
    }
    match sediace(Path::new(&o.video), &o) {
        Ok(s) if s.is_empty() => {
            evidencia::zmaz_odlozene(id);
            false
        }
        Ok(_) => {
            if let Some((n, cas)) = odtlacok(Path::new(&o.video)) {
                (o.velkost, o.zmenene_ms) = (n, cas);
                let _ = evidencia::uloz_odlozene(&o);
            }
            true
        }
        // odpojený disk alebo nečitateľný súbor: nemaže sa
        Err(_) => false,
    }
}

/// Po štarte Komety: pracovné súbory výmen, ktoré už v rade nie sú.
pub fn uprac_zvysky() {
    for e in std::fs::read_dir(evidencia::priecinok_predoslych())
        .into_iter()
        .flatten()
        .flatten()
    {
        let id = e.file_name().to_string_lossy().into_owned();
        let v_rade = preklady::priecinok_radu()
            .join(format!("{id}.json"))
            .is_file();
        if !v_rade {
            uprac_zaznam(&id);
        }
    }
}

/// Štítky stôp, ktoré do videa dala táto úloha, podľa jazyka (Kometa sa zatvorila tesne po
/// nahradení súboru, alebo sa potom nedalo prepísať .srt vedľa neho).
fn vymenene_stopy(l: &Listok) -> HashMap<String, Stitok> {
    let video = l.video();
    if je_titulky(&video) {
        return HashMap::new();
    }
    crate::media::otvor(&video)
        .map(|c| {
            c.stopy()
                .iter()
                .filter(|t| t.druh() == Druh::Titulky)
                .filter_map(|t| {
                    let s = Stitok::z_textu(t.znacka.as_deref()?)?;
                    let jazyk = zaklad(&iso639_1(t.jazyk.as_deref()?));
                    (s.vymena == l.id).then_some((jazyk, s))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn zastav(l: &Listok, dovod: impl Into<String>) -> Koniec {
    let dovod = dovod.into();
    let dovod = if uprac(l) {
        format!(
            "časť titulkov už je vymenená, zvyšok nie: {}",
            dovod.trim_end_matches(" – nič sa nevymenilo")
        )
    } else {
        dovod
    };
    Koniec::Zastavene(dovod, l.video())
}

/// Úloha radu: výmena alebo vrátenie prekladu v jednom súbore.
pub(super) async fn vykonaj(
    v: &Arc<Vnutro>,
    l: &mut Listok,
    zrus: &CancellationToken,
) -> Vysledok<Koniec> {
    let mut x = l.vymena.clone().unwrap_or_default();
    let video = l.video();
    // 1. video už nový preklad má: pred prerušením ho nahradila táto úloha (čas súboru ani lístok
    // to nemusia ukázať)
    let hotove = vymenene_stopy(l);
    if !hotove.is_empty() {
        let o = evidencia::nacitaj_odlozene(&l.id).unwrap_or_default();
        for s in &mut x.stopy {
            let Some(n) = hotove.get(&s.jazyk) else {
                continue;
            };
            s.novy = Some(n.clone());
            s.zmeneny = true;
            let p = o.preklady.iter().find(|p| p.jazyk == s.jazyk);
            if let Some(p) = p.filter(|_| s.kopie.is_empty()) {
                s.kopie = (p.kopie.iter().enumerate())
                    .map(|(i, k)| Kopia::nova(&s.jazyk, i, &k.meno))
                    .collect();
            }
        }
        return dorob(l, x, zrus).await;
    }
    // inak sa video nesmelo zmeniť
    let nedotknute = |l: &Listok, x: &VymenaListka| {
        odtlacok(&l.video()) == Some((l.velkost, l.zmenene_ms))
            && (x.stopy_videa.is_empty() || vloz::odtlacok_stop_suboru(&l.video()) == x.stopy_videa)
    };
    if !nedotknute(l, &x) {
        let d = if video.exists() {
            "video sa medzitým zmenilo – nič sa nevymenilo"
        } else {
            "video medzitým zmizlo – nič sa nevymenilo"
        };
        return Ok(zastav(l, d));
    }
    // 2. nový preklad a porovnanie (po reštarte sa pripravené nerobí znova)
    if !x.pripravene {
        l.stav = "bezi".into();
        let _ = preklady::uloz_listok(l);
        let r = if x.druh == VRATENIE {
            let l2 = l.clone();
            tokio::task::spawn_blocking(move || priprav_vratenie(&l2, x))
                .await
                .map_err(|e| Chyba::Ine(e.to_string()))?
        } else {
            priprav_vymenu(v, l, x, zrus).await
        };
        x = match r? {
            Ok(x) => x,
            Err(d) => return Ok(zastav(l, d)),
        };
        x.pripravene = true;
        l.vymena = Some(x.clone());
        l.stav = "prelozene".into();
        preklady::uloz_listok_trvalo(l)?;
    }
    if zrus.is_cancelled() {
        return Err(Chyba::Pauza);
    }
    if !x.stopy.iter().any(|s| s.zmeneny) {
        // rovnaký text: súbor sa nemení, len si Kometa zapamätá, že je preložený novým prekladačom
        let o = odtlacok_videa(&video, &x.stopy_videa);
        for s in &x.stopy {
            if let Some(n) = &s.novy {
                evidencia::zapis_overene(&video, &o, &s.jazyk, n);
            }
        }
        uprac(l);
        return Ok(Koniec::Vymenene {
            sprava: "nový preklad vyšiel rovnaký – súbor sa nemenil".into(),
            predosly: String::new(),
        });
    }
    preklady::hlas_priebeh(v, l, "Vymieňam titulky vo videu…", Some(1.0));
    // 3. do súboru práve nesmie zapisovať doplnenie titulkov
    while super::doplnenie::pracuje(v, &video) {
        tokio::select! {
            _ = zrus.cancelled() => return Err(Chyba::Pauza),
            _ = tokio::time::sleep(std::time::Duration::from_millis(500)) => {}
        }
    }
    if !nedotknute(l, &x) || !srt_nedotknute(l, &x) {
        return Ok(zastav(
            l,
            "video alebo titulky sa medzitým zmenili – nič sa nevymenilo",
        ));
    }
    // 4. starý preklad je odložený; záznam zatiaľ nedokončený (veľkosť 0). Lístok, záznam aj
    // odložené súbory sú na disku skôr, než sa čokoľvek nahradí.
    evidencia::uloz_odlozene(&zaznam(l, &x, (0, 0)))?;
    // 5. stopy vo videu: nový súbor vedľa → kontrola → nahradenie
    let vymeny: Vec<Vymena> = x
        .stopy
        .iter()
        .filter(|s| s.zmeneny)
        .filter_map(|s| match (&s.miesto, &s.novy) {
            (Miesto::Stopa(i), Some(n)) => Some(Vymena {
                stopa: *i,
                nova: Stopa {
                    kod: s.jazyk.clone(),
                    cesta: subor_novy(&l.id, &s.jazyk),
                    povod: n.povod_stopy(),
                    original: false,
                    znacka: Some(n.znacka()),
                },
            }),
            _ => None,
        })
        .collect();
    if !vymeny.is_empty() {
        match vloz::vymen(&video, &x.stopy_videa, &vymeny, zrus).await? {
            Vlozenie::DoSuboru => {}
            Vlozenie::Vedla(_) if zrus.is_cancelled() => return Err(Chyba::Pauza),
            Vlozenie::Vedla(d) => {
                let c = video.clone();
                let natrvalo = tokio::task::spawn_blocking(move || neda_sa_natrvalo(&c))
                    .await
                    .unwrap_or(false);
                // plný disk alebo súbor otvorený v prehrávači: pôvodný ostal, dá sa skúsiť znova
                if !natrvalo {
                    return Err(Chyba::Ine(d));
                }
                return if x.druh == VRATENIE {
                    Ok(zastav(l, format!("{d} – vo videu ostal terajší preklad")))
                } else {
                    uloz_vedla(l, &x, &d)
                };
            }
        }
    }
    dorob(l, x, zrus).await
}

/// Video je vymenené: záznam sa dokončí hneď, potom sa vymenia .srt vedľa neho a uprace sa.
async fn dorob(l: &Listok, x: VymenaListka, zrus: &CancellationToken) -> Vysledok<Koniec> {
    let (l, zrus) = (l.clone(), zrus.clone());
    tokio::task::spawn_blocking(move || {
        let o = odtlacok(&l.video()).ok_or_else(|| Chyba::Ine("video po výmene zmizlo".into()))?;
        // záznam spred nahradenia platí celý, len sa označí ako dokončený
        let mut z = evidencia::nacitaj_odlozene(&l.id).unwrap_or_else(|| zaznam(&l, &x, (0, 0)));
        if z.velkost == 0 {
            (z.velkost, z.zmenene_ms) = o;
            evidencia::uloz_odlozene(&z)?;
        }
        let poznamka = vymen_srt(&l, &x, &zrus)?;
        dokonci(&l, &x, &poznamka)
    })
    .await
    .map_err(|e| Chyba::Ine(e.to_string()))?
}

fn obsah(id: &str, meno: &str) -> Option<Vec<u8>> {
    std::fs::read(evidencia::priecinok_odlozenych(id).join(meno)).ok()
}

/// Sú .srt vedľa videa stále tie, ktoré sa porovnávali (alebo už nové – po prerušení)?
fn srt_nedotknute(l: &Listok, x: &VymenaListka) -> bool {
    x.stopy.iter().filter(|s| s.zmeneny).all(|s| {
        s.srt().iter().all(|k| {
            let teraz = std::fs::read(l.video().with_file_name(&k.meno)).ok();
            teraz.is_some() && (teraz == obsah(&l.id, &k.stary) || teraz == obsah(&l.id, &k.novy))
        })
    })
}

/// Vymení .srt vedľa videa (opakovanie po prerušení nevadí). Súbor, ktorý človek medzitým zmenil
/// alebo zmazal, ostane – vráti o tom poznámku. Čo sa nedá prepísať, je chyba (dá sa skúsiť znova).
fn vymen_srt(l: &Listok, x: &VymenaListka, zrus: &CancellationToken) -> Vysledok<String> {
    let mut zmenene = vec![];
    let mut nejde = vec![];
    let srt: Vec<Kopia> = (x.stopy.iter().filter(|s| s.zmeneny))
        .flat_map(StopaVymeny::srt)
        .collect();
    if srt.is_empty() {
        return Ok(String::new());
    }
    let _zamok = nahradenie::zamkni(&|| zrus.is_cancelled())?;
    for k in srt {
        let c = l.video().with_file_name(&k.meno);
        let (Some(novy), Ok(teraz)) = (obsah(&l.id, &k.novy), std::fs::read(&c)) else {
            continue;
        };
        if teraz == novy {
            continue;
        }
        if Some(&teraz) != obsah(&l.id, &k.stary).as_ref() {
            zmenene.push(k.meno);
        } else if let Err(e) = nahradenie::prepis(&c, &novy) {
            nejde.push(format!("{} – {e}", k.meno));
        }
    }
    if !nejde.is_empty() {
        let vo_videu = (x.stopy.iter()).any(|s| s.zmeneny && matches!(s.miesto, Miesto::Stopa(_)));
        return Err(Chyba::Ine(format!(
            "{}titulky vedľa videa sa nepodarilo prepísať ({}) – sprístupni ich a skús to znova",
            if vo_videu {
                "preklad vo videu už je vymenený, ale "
            } else {
                ""
            },
            nejde.join("; ")
        )));
    }
    Ok(if zmenene.is_empty() {
        String::new()
    } else {
        format!(
            "; {} si medzitým zmenil, ostal bez zmeny",
            zmenene.join(", ")
        )
    })
}

/// .srt z `mena`, ktoré majú naozaj text aj časy stopy.
fn over_kopie(video: &Path, jazyk: &str, mena: &[String], titulky: &[Titulok]) -> Vec<Kopia> {
    let h = evidencia::odtlacok_casov(titulky);
    mena.iter()
        .filter(|m| {
            citaj_srt(&video.with_file_name(m))
                .is_ok_and(|t| !t.is_empty() && evidencia::odtlacok_casov(&t) == h)
        })
        .enumerate()
        .map(|(i, m)| Kopia::nova(jazyk, i, m))
        .collect()
}

/// Má súbor niečo, čo sa prebalením preniesť nedá (stopy DTS, PGS…)? Inak bola prekážka dočasná.
fn neda_sa_natrvalo(video: &Path) -> bool {
    let nezname = crate::media::otvor(video).is_ok_and(|c| {
        vloz::da_sa_vlozit(
            video,
            &vloz::StopySuboru {
                stopy: c.stopy().to_vec(),
                nezname: c.nezname_stopy(),
            },
        )
        .is_err()
    });
    nezname
        || nahradenie::len_na_citanie(video)
        || vloz::doplnky_suboru(video).is_ok_and(|d| !d.nepreniesie.is_empty())
}

fn zaznam(l: &Listok, x: &VymenaListka, (velkost, zmenene_ms): (u64, u64)) -> Odlozene {
    Odlozene {
        id: l.id.clone(),
        video: l.video.clone(),
        velkost,
        zmenene_ms,
        original: x.original.clone(),
        kedy: povod::teraz(),
        cas: super::fronta::teraz(),
        preklady: x
            .stopy
            .iter()
            .filter(|s| s.zmeneny)
            .map(|s| OdlozenyPreklad {
                jazyk: s.jazyk.clone(),
                miesto: s.miesto.clone(),
                subor: format!("{}.srt", s.jazyk),
                znacka: s.stary.znacka(),
                druh: s.stary.druh.clone(),
                z: s.stary.z.clone(),
                popis: s.stary.popis(),
                novy_text: s.novy.as_ref().map(|n| n.text.clone()).unwrap_or_default(),
                novy_obsah: match s.miesto {
                    Miesto::Srt(_) => bajty(&subor_novy(&l.id, &s.jazyk)),
                    Miesto::Stopa(_) => String::new(),
                },
                kopie: (s.kopie.iter())
                    .map(|k| KopiaSrt {
                        meno: k.meno.clone(),
                        subor: k.stary.clone(),
                        novy_obsah: bajty(&evidencia::priecinok_odlozenych(&l.id).join(&k.novy)),
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Súbor je vymenený a záznam na vrátenie uložený: štítky do evidencie a upratanie.
fn dokonci(l: &Listok, x: &VymenaListka, poznamka: &str) -> Vysledok<Koniec> {
    let video = l.video();
    let o = odtlacok_videa(&video, &{
        if je_titulky(&video) {
            String::new()
        } else {
            vloz::odtlacok_stop_suboru(&video)
        }
    });
    for s in &x.stopy {
        let Some(n) = &s.novy else { continue };
        evidencia::zapis(n);
        if !s.zmeneny {
            evidencia::zapis_overene(&video, &o, &s.jazyk, n);
        }
        let dir = evidencia::priecinok_odlozenych(&l.id);
        let _ = std::fs::remove_file(subor_novy(&l.id, &s.jazyk));
        for k in &s.kopie {
            let _ = std::fs::remove_file(dir.join(&k.novy));
        }
    }
    if x.druh == VRATENIE {
        // vrátené jazyky zo záznamu preč; ostatné sa dajú vrátiť ďalej
        if let Some(mut o) = evidencia::nacitaj_odlozene(&x.zaznam) {
            o.preklady
                .retain(|p| !x.stopy.iter().any(|s| s.jazyk == p.jazyk));
            if o.preklady.is_empty() {
                evidencia::zmaz_odlozene(&x.zaznam);
            } else {
                evidencia::uloz_odlozene(&o)?;
            }
        }
    }
    let kody = l
        .ciele
        .iter()
        .map(|c| c.to_uppercase())
        .collect::<Vec<_>>()
        .join(", ");
    Ok(Koniec::Vymenene {
        sprava: if x.druh == VRATENIE {
            format!("vrátený predošlý preklad {kody}{poznamka}")
        } else if x.suhrn.useky == 0 {
            format!("preklad {kody} vymenený{poznamka}")
        } else {
            format!("preklad {kody} vymenený: {}{poznamka}", x.suhrn.popis())
        },
        predosly: l.id.clone(),
    })
}

/// Do videa sa nový preklad bez straty vložiť nedá: video ostáva bez zmeny a nový preklad je vedľa.
fn uloz_vedla(l: &Listok, x: &VymenaListka, dovod: &str) -> Vysledok<Koniec> {
    let video = l.video();
    let kmen = video
        .file_stem()
        .map(|k| k.to_string_lossy().into_owned())
        .unwrap_or_default();
    for s in x.stopy.iter().filter(|s| s.zmeneny) {
        let c = vloz::jedinecna(video.with_file_name(format!("{kmen}.{}.srt", s.jazyk)));
        std::fs::copy(subor_novy(&l.id, &s.jazyk), &c)?;
        if let Some(n) = &s.novy {
            evidencia::zapis(n);
        }
    }
    evidencia::zmaz_odlozene(&l.id);
    Ok(Koniec::Vymenene {
        sprava: format!("nový preklad je vedľa videa ako .srt, video ostalo bez zmeny – {dovod}"),
        predosly: String::new(),
    })
}

/// Preloží titulky originálu, porovná so starým prekladom a pripraví starý aj nový .srt.
/// Vnútorná chyba = dôvod, prečo sa nič nevymení.
async fn priprav_vymenu(
    v: &Arc<Vnutro>,
    l: &Listok,
    x: VymenaListka,
    zrus: &CancellationToken,
) -> Vysledok<Result<VymenaListka, String>> {
    let (v2, l2, zrus, volby) = (v.clone(), l.clone(), zrus.clone(), volby(v));
    tokio::task::spawn_blocking(move || {
        let hlas = |t: &str, p: Option<f64>| preklady::hlas_priebeh(&v2, &l2, t, p);
        priprav_vymenu_blokujuco(&l2, x, volby, &zrus, &hlas)
    })
    .await
    .map_err(|e| Chyba::Ine(format!("preklad sa prerušil: {e}")))?
}

fn priprav_vymenu_blokujuco(
    l: &Listok,
    mut x: VymenaListka,
    volby: (bool, usize),
    zrus: &CancellationToken,
    hlas: &(dyn Fn(&str, Option<f64>) + Sync),
) -> Vysledok<Result<VymenaListka, String>> {
    let video = l.video();
    // stopy sa hľadajú znova – v súbore musí byť na rovnakom mieste to, čo človek potvrdil
    let (z, zdroj, teraz) = match over_vymenu(&NaVymenu {
        cesta: l.video.clone(),
        jazyky: l.ciele.clone(),
    }) {
        Ok(r) => r,
        Err(e) => return Ok(Err(e.to_string())),
    };
    x.stopy.retain(|s| {
        teraz
            .iter()
            .any(|t| t.jazyk == s.jazyk && t.miesto == s.miesto)
    });
    if x.stopy.is_empty() {
        return Ok(Err("titulky vo videu sú medzitým iné".into()));
    }
    hlas("Čítam titulky z videa…", None);
    let miesta: Vec<&Miesto> = x.stopy.iter().map(|s| &s.miesto).collect();
    let (original, stare) = nacitaj_titulky(&video, &zdroj, &miesta, zrus)?;
    // preklad, ktorý niekto po Komete upravil, sa nemení
    x.original = evidencia::odtlacok_ulozenych(&original);
    let mut upravene = vec![];
    let mut s_textom: Vec<(StopaVymeny, Vec<Titulok>)> = vec![];
    for (s, t) in x.stopy.into_iter().zip(stare) {
        let podla_stitku = s.stary.text.is_empty() || {
            let h = evidencia::odtlacok_textu(&t);
            h == s.stary.text || evidencia::odtlacok_ulozenych(&t) == s.stary.text
        };
        if podla_stitku {
            s_textom.push((s, t));
        } else {
            upravene.push(s.jazyk.to_uppercase());
        }
    }
    if s_textom.is_empty() {
        return Ok(Err(format!(
            "preklad {} niekto upravil – ostal bez zmeny",
            upravene.join(", ")
        )));
    }
    let ciele: Vec<String> = s_textom.iter().map(|(s, _)| s.jazyk.clone()).collect();
    let p = prekladac(volby, &z, &ciele)?;
    let pocet = ciele.len().max(1) as f64;
    let hotove = ziskaj::preloz_iris(&p, &original, &z, &ciele, zrus, &|j, h, s| {
        let i = ciele.iter().position(|c| c == j).unwrap_or(0) as f64;
        hlas(
            &ziskaj::text_priebehu(j, h, s),
            Some((i + h as f64 / s.max(1) as f64) / pocet),
        );
    })
    .map_err(|e| match e {
        Chyba::Pauza => Chyba::Pauza,
        e => Chyba::Ine(format!(
            "strojový preklad IRIS zlyhal: {}",
            e.to_string().lines().next().unwrap_or("")
        )),
    })?;
    if zrus.is_cancelled() {
        return Err(Chyba::Pauza);
    }
    let hotove: Vec<Oznacene> = preklady::oznac(&p, hotove, &z, VYMENA, "");
    let dir = evidencia::priecinok_odlozenych(&l.id);
    std::fs::create_dir_all(&dir)?;
    let mut suhrn = Suhrn::default();
    let mut stopy = vec![];
    for (mut s, stary) in s_textom {
        let Some((_, novy, mut stitok)) = hotove
            .iter()
            .find(|(k, t, _)| *k == s.jazyk && !t.is_empty())
            .cloned()
        else {
            return Ok(Err(format!(
                "nový preklad {} je prázdny – ostal doterajší",
                s.jazyk.to_uppercase()
            )));
        };
        let r = porovnanie::porovnaj(
            &original,
            &stary,
            &novy,
            &z,
            &s.jazyk,
            s.stary.druh == povod::IRIS,
        );
        if r.suhrn.pokazeny() {
            return Ok(Err(format!(
                "nový preklad {} má priveľa zjavných chýb ({} z {} miest) – ostal doterajší",
                s.jazyk.to_uppercase(),
                r.suhrn.ponechane,
                r.suhrn.useky
            )));
        }
        suhrn.pridaj(&r.suhrn);
        // kópie vedľa videa: len tie, ktoré boli v zozname a majú naozaj aj časy stopy
        let mena = teraz
            .iter()
            .find(|t| t.jazyk == s.jazyk)
            .map(|t| t.kopie.as_slice())
            .unwrap_or_default();
        s.kopie = over_kopie(&video, &s.jazyk, mena, &stary);
        odloz_stary(l, &s, &stary)?;
        let novy = na_srt(&r.titulky);
        evidencia::zapis_trvalo(&subor_novy(&l.id, &s.jazyk), novy.as_bytes())?;
        for k in &s.kopie {
            evidencia::zapis_trvalo(&dir.join(&k.novy), novy.as_bytes())?;
        }
        // odtlačok výsledného textu (na niektorých miestach mohol ostať starý preklad)
        stitok.nastav_text(&r.titulky);
        stitok.vymena = l.id.clone();
        stitok.original = s.stary.original.clone();
        if r.suhrn.ponechane > 0 {
            stitok
                .ostatne
                .insert("zo_starsieho".into(), json!(r.suhrn.ponechane));
        }
        s.zmeneny = r.suhrn.zmena();
        s.novy = Some(stitok);
        stopy.push(s);
    }
    x.stopy = stopy;
    x.suhrn = suhrn;
    Ok(Ok(x))
}

/// Odloží doterajší preklad do evidencie: .srt vedľa videa ako presné kópie, stopu ako .srt.
fn odloz_stary(l: &Listok, s: &StopaVymeny, titulky: &[Titulok]) -> Vysledok<()> {
    if matches!(s.miesto, Miesto::Stopa(_)) {
        evidencia::zapis_trvalo(&subor_stary(&l.id, &s.jazyk), na_srt(titulky).as_bytes())?;
    }
    let dir = evidencia::priecinok_odlozenych(&l.id);
    for k in s.srt() {
        let obsah = std::fs::read(l.video().with_file_name(&k.meno))?;
        evidencia::zapis_trvalo(&dir.join(&k.stary), &obsah)?;
    }
    Ok(())
}

/// Vrátenie: vo videu musí byť presne ten preklad, ktorý tam dala výmena; ten sa odloží a späť ide
/// predošlý.
fn priprav_vratenie(l: &Listok, mut x: VymenaListka) -> Vysledok<Result<VymenaListka, String>> {
    let Some(o) = evidencia::nacitaj_odlozene(&x.zaznam) else {
        return Ok(Err("predošlý preklad už v evidencii nie je".into()));
    };
    let video = l.video();
    let c = (!je_titulky(&video))
        .then(|| crate::media::otvor(&video))
        .transpose()?;
    let zrus = CancellationToken::new();
    let indexy: Vec<usize> = x
        .stopy
        .iter()
        .filter_map(|s| match s.miesto {
            Miesto::Stopa(i) => Some(i),
            Miesto::Srt(_) => None,
        })
        .collect();
    let mut vo_videu = titulky_stop(&video, &indexy, &zrus)?;
    std::fs::create_dir_all(evidencia::priecinok_odlozenych(&l.id))?;
    for s in &mut x.stopy {
        let teraz = match &s.miesto {
            Miesto::Stopa(i) => vo_videu.remove(i).unwrap_or_default(),
            Miesto::Srt(m) => citaj_srt(&video.with_file_name(m)).unwrap_or_default(),
        };
        if evidencia::odtlacok_textu(&teraz) != s.stary.text
            && evidencia::odtlacok_ulozenych(&teraz) != s.stary.text
        {
            return Ok(Err(
                "titulky sa od výmeny zmenili – predošlý preklad sa nevrátil".into(),
            ));
        }
        // štítok toho, čo je vo videu teraz (kvôli ďalšiemu vráteniu)
        let stitok = match &s.miesto {
            Miesto::Stopa(i) => c
                .as_ref()
                .and_then(|c| c.stopy().get(*i))
                .and_then(|t| Stitok::z_textu(t.znacka.as_deref()?)),
            Miesto::Srt(_) => None,
        };
        s.stary = stitok
            .or_else(|| evidencia::najdi(&teraz))
            .unwrap_or_else(|| Stitok {
                text: s.stary.text.clone(),
                ..Stitok::bez_stitku(&l.z, &s.jazyk)
            });
        let Some(p) = o.preklady.iter().find(|p| p.jazyk == s.jazyk) else {
            return Ok(Err("predošlý preklad už v evidencii nie je".into()));
        };
        let zdroj = evidencia::priecinok_odlozenych(&o.id).join(
            Path::new(&p.subor)
                .file_name()
                .unwrap_or(std::ffi::OsStr::new("-")),
        );
        let povodny = citaj_srt(&zdroj)?;
        if povodny.is_empty() {
            return Ok(Err("odložený preklad je prázdny".into()));
        }
        if let Some(n) = s.novy.as_mut() {
            n.nastav_text(&povodny);
        }
        // .srt vedľa videa, ktoré výmena zmenila a človek odvtedy nie, sa vrátia presne
        let kopie: Vec<&KopiaSrt> = p
            .kopie
            .iter()
            .filter(|k| bajty(&video.with_file_name(&k.meno)) == k.novy_obsah)
            .collect();
        s.kopie = (kopie.iter().enumerate())
            .map(|(i, k)| Kopia::nova(&s.jazyk, i, &k.meno))
            .collect();
        odloz_stary(l, s, &teraz)?;
        let (dir, odkial) = (
            evidencia::priecinok_odlozenych(&l.id),
            evidencia::priecinok_odlozenych(&o.id),
        );
        evidencia::zapis_trvalo(&subor_novy(&l.id, &s.jazyk), &std::fs::read(&zdroj)?)?;
        for (k, n) in kopie.iter().zip(&s.kopie) {
            evidencia::zapis_trvalo(&dir.join(&n.novy), &std::fs::read(odkial.join(&k.subor))?)?;
        }
    }
    Ok(Ok(x))
}

#[cfg(test)]
mod testy {
    use super::*;
    use crate::sluzba::titulky::{nazov_stopy, Povod};

    fn ru(z: &str, do_: &str) -> bool {
        z == "ru" && ["cs", "sk", "en"].contains(&do_) || (z, do_) == ("cs", "sk")
    }

    fn k(kod: &str, i: usize, povod: Povod, original: bool) -> Kandidat {
        Kandidat {
            kod: kod.into(),
            miesto: Miesto::Stopa(i),
            druh: povod::rozpoznaj(&nazov_stopy(kod, povod, original), None, kod),
        }
    }

    fn jazyky(r: &Rozobrate) -> Vec<&str> {
        r.preklady.iter().map(|p| p.jazyk.as_str()).collect()
    }

    #[test]
    fn original_a_preklady_podla_stop() {
        let d = Path::new("/x");
        let iris = Povod::PrekladIris { z: "ru" };
        // bežné video z 2.8.0: CZ, SK (IRIS) a ruský originál
        let r = posud_stopy(
            d,
            vec![
                k("cs", 2, iris, false),
                k("sk", 3, iris, false),
                k("ru", 4, Povod::Rozpoznane, true),
            ],
            &ru,
        );
        assert_eq!(jazyky(&r), ["cs", "sk"]);
        assert_eq!(r.original, Some(("ru".into(), Zdroj::Stopa(4))));
        assert!(r.ine.is_empty() && dovod_preskocenia(&r).is_empty());
        // preklad YouTube, titulky autora v SK, prepis českého dabingu – mení sa len YouTube
        let r = posud_stopy(
            d,
            vec![
                k("cs", 2, Povod::Rozpoznane, false),
                k("sk", 3, Povod::Autor, false),
                k("en", 4, Povod::PrekladZdroja, false),
                k("ru", 5, Povod::Autor, true),
            ],
            &ru,
        );
        assert_eq!(jazyky(&r), ["en"]);
        assert_eq!(r.original, Some(("ru".into(), Zdroj::Stopa(5))));
        assert_eq!(r.ine.len(), 2);
        // vlastné video: ruské titulky bez názvu sú zdroj
        let bez_nazvu = |kod: &str, i| Kandidat {
            kod: kod.into(),
            miesto: Miesto::Stopa(i),
            druh: DruhStopy::Ine,
        };
        let r = posud_stopy(d, vec![bez_nazvu("rus", 1), k("cs", 2, iris, false)], &ru);
        assert_eq!(r.original, Some(("ru".into(), Zdroj::Stopa(1))));
        // prepis dabingu nikdy nie je zdroj ani sa nemení
        let r = posud_stopy(
            d,
            vec![
                k("ru", 1, Povod::Rozpoznane, false),
                k("cs", 2, iris, false),
            ],
            &ru,
        );
        assert_eq!(r.original, None);
        assert!(dovod_preskocenia(&r).starts_with("chýbajú titulky originálu"));
        // anglický originál: z angličtiny Kometa neprekladá
        let r = posud_stopy(
            d,
            vec![
                k("cs", 1, Povod::PrekladZdroja, false),
                k("en", 2, Povod::Autor, true),
            ],
            &ru,
        );
        assert_eq!(r.original, Some(("en".into(), Zdroj::Stopa(2))));
        assert_eq!(dovod_preskocenia(&r), "z jazyka EN do CS Kometa neprekladá");
        // len titulky autora: nie je čo vymeniť
        let r = posud_stopy(d, vec![bez_nazvu("cs", 1), bez_nazvu("ru", 2)], &ru);
        assert!(dovod_preskocenia(&r).starts_with("nemá strojový preklad"));
        assert_eq!(dovod_preskocenia(&Rozobrate::default()), "nemá titulky");
    }

    #[test]
    fn z_viacerych_strojovych_prekladov_plati_najnovsi() {
        let s = |datum: &str| {
            DruhStopy::Strojovy(Box::new(Stitok {
                datum: datum.into(),
                ..Stitok::bez_stitku("ru", "cs")
            }))
        };
        let r = posud_stopy(
            Path::new("/x"),
            vec![
                Kandidat {
                    kod: "cze".into(),
                    miesto: Miesto::Stopa(1),
                    druh: s("2026-12-01T10:00"),
                },
                Kandidat {
                    kod: "cs".into(),
                    miesto: Miesto::Srt("Film.cs.srt".into()),
                    druh: s("2026-12-20T10:00"),
                },
            ],
            &ru,
        );
        assert_eq!(r.preklady.len(), 1);
        assert_eq!(r.preklady[0].miesto, Miesto::Srt("Film.cs.srt".into()));
    }

    #[test]
    fn srt_patri_k_videu_podla_mena() {
        let s: Vec<PathBuf> = [
            "/x/Film.srt",
            "/x/Film.cs.srt",
            "/x/Film.sk (2).srt",
            "/x/Film 2.cs.srt",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        assert_eq!(srt_k_suboru("Film", &s), s[..3]);
        assert_eq!(kmen_suboru(Path::new("/x/Film.ru.srt")), "Film");
        assert_eq!(kmen_suboru(Path::new("/x/Film.sk (2).srt")), "Film");
        assert_eq!(kmen_suboru(Path::new("/x/Dr. House.srt")), "Dr. House");
        assert_eq!(kmen_suboru(Path::new("/x/Film.2026.mkv")), "Film.2026");
    }

    fn skusobny_stitok(text: &str, casy: &str) -> DruhStopy {
        DruhStopy::Strojovy(Box::new(Stitok {
            text: text.into(),
            casy: casy.into(),
            datum: "2026-12-20T10:00".into(),
            ..Stitok::bez_stitku("ru", "cs")
        }))
    }

    #[test]
    fn kopia_vedla_videa_len_s_rovnakymi_casmi() {
        let kandidati = |casy: &str| {
            vec![
                Kandidat {
                    kod: "cs".into(),
                    miesto: Miesto::Stopa(1),
                    druh: skusobny_stitok("t", "c"),
                },
                Kandidat {
                    kod: "cs".into(),
                    miesto: Miesto::Srt("Film.cs.srt".into()),
                    druh: skusobny_stitok("t", casy),
                },
            ]
        };
        let r = posud_stopy(Path::new("/x"), kandidati("c"), &ru);
        assert_eq!(r.preklady[0].miesto, Miesto::Stopa(1));
        assert_eq!(r.preklady[0].kopie, ["Film.cs.srt"]);
        assert!(r.ine.is_empty());
        let r = posud_stopy(Path::new("/x"), kandidati("iné časy"), &ru);
        assert!(r.preklady[0].kopie.is_empty());
        assert_eq!(r.ine.len(), 1, "v zozname ako nemenené: {:?}", r.ine);
    }
}
