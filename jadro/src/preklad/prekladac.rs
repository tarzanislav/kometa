//! Prekladač – prepis `Translator.cs` z IRIS 0.6.2 (tokenizér, model a hľadanie spolu; vety po
//! jednej, príliš dlhá veta po častiach) a trasy cez iné jazyky z `Iris.Assistant`
//! (`PackStore.Route`, `TranslationService`): priamy model, inak cez češtinu, potom cez angličtinu
//! (RU→SK = ru-cs + cs-sk). Pamäť prekladov a slovník pojmov IRIS tu (zatiaľ) nie sú – preklad je
//! ten, ktorý dá `iris lines --no-memory --no-glossary`.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};

use crate::chyba::Chyba;

use super::hladanie::{self, Hypoteza};
use super::marian::Marian;
use super::vety;
use super::{Id, KonfigMarian, SuborModelu, TokenizerMarian};

/// Najviac viet v jednej dávke greedy.
pub const DAVKA: usize = 16;

/// Preklad jednej vety holým modelom: text, id, ktoré model videl a dal, a skóre hľadania.
#[derive(Debug, Clone, PartialEq)]
pub struct VysledokModelu {
    pub text: String,
    pub zdroj: Vec<Id>,
    pub vystup: Vec<Id>,
    pub skore: f32,
}

/// Preložená veta a poznámka, keď sa musela rozdeliť.
#[derive(Debug, Clone, PartialEq)]
pub struct PrelozenaVeta {
    pub zdroj: String,
    pub preklad: String,
    pub poznamka: Option<String>,
}

/// Prekladač jedného modelu Marian. Po načítaní sa nemení, takže môže prekladať vo viacerých
/// vláknach naraz (každé vlákno má vlastnú reláciu dekodéra).
pub struct Prekladac {
    model: Marian,
    tokenizer: TokenizerMarian,
}

impl Prekladac {
    /// Načíta súbor modelu Marian (`.iris`).
    pub fn nacitaj(cesta: &Path) -> Result<Self, Chyba> {
        let subor = SuborModelu::otvor(cesta)?;
        Self::zo_suboru(&subor)
    }

    pub fn zo_suboru(subor: &SuborModelu) -> Result<Self, Chyba> {
        let konfig = KonfigMarian::zo_suboru(subor)?;
        let model = Marian::nacitaj(subor, &konfig)?;
        let tokenizer = TokenizerMarian::zo_suboru(subor, &konfig)?;
        Ok(Self { model, tokenizer })
    }

    pub fn model(&self) -> &Marian {
        &self.model
    }

    /// Model na zmenu cesty jadier (skúšky).
    pub fn model_mut(&mut self) -> &mut Marian {
        &mut self.model
    }

    pub fn tokenizer(&self) -> &TokenizerMarian {
        &self.tokenizer
    }

    /// Lúče modelu (predvolené hľadanie).
    pub fn luce_modelu(&self) -> usize {
        self.model.konfig().hladanie.luce
    }

    /// Text vetu po vete; riadky, odseky a medzery medzi vetami ostávajú. Veta príliš dlhá pre
    /// model sa preloží po častiach. `luce` = 1 je greedy, `None` = lúče modelu.
    pub fn preloz_text(
        &self,
        text: &str,
        luce: Option<usize>,
    ) -> Result<(String, Vec<PrelozenaVeta>), Chyba> {
        let useky = vety::rozdel(text);
        let mut prelozene = Vec::new();
        for usek in useky.iter().filter(|u| u.veta) {
            let (preklad, poznamka) = self.preloz_vetu(&usek.text, luce)?;
            prelozene.push(PrelozenaVeta {
                zdroj: usek.text.clone(),
                preklad,
                poznamka,
            });
        }
        let texty: Vec<&str> = prelozene.iter().map(|v| v.preklad.as_str()).collect();
        Ok((vety::spoj(&useky, &texty), prelozene))
    }

    /// Preklad vety modelom; veta príliš dlhá pre model sa rozdelí na časti, ktoré sa zmestia – pri
    /// „, ; :“ alebo medzi slovami, čo najbližšie k stredu – a ich preklady sa spoja medzerou.
    pub fn preloz_vetu(
        &self,
        veta: &str,
        luce: Option<usize>,
    ) -> Result<(String, Option<String>), Chyba> {
        if self.zmesti_sa(veta) {
            return Ok((self.spusti_model(veta, luce)?.text, None));
        }
        let mut casti = Vec::new();
        self.rozdel(&veta.encode_utf16().collect::<Vec<_>>(), &mut casti);
        let preklady = casti
            .iter()
            .map(|c| self.spusti_model(c, luce).map(|v| v.text))
            .collect::<Result<Vec<_>, _>>()?;
        Ok((
            preklady.join(" "),
            Some(format!(
                "the sentence was too long for the model and was translated in {} parts",
                casti.len()
            )),
        ))
    }

    /// Preklady viet (každá ako [`Prekladac::preloz_vetu`]). Greedy prekladá vety, ktoré sa
    /// zmestia, v dávkach po [`DAVKA`] (jedna relácia dekodéra, každá veta vlastný zdroj) – váhy
    /// modelu sa tak čítajú raz pre celú dávku; výsledok je na bit rovnaký ako po jednej.
    pub fn preloz_vety(&self, vety: &[String], luce: Option<usize>) -> Result<Vec<String>, Chyba> {
        let mut preklady: Vec<Option<String>> = vec![None; vety.len()];
        if luce.unwrap_or_else(|| self.luce_modelu()) == 1 {
            let max = self.model.konfig().max_pozicii;
            let zmestia: Vec<(usize, Vec<Id>)> = vety
                .iter()
                .enumerate()
                .map(|(i, v)| (i, self.tokenizer.koduj(v)))
                .filter(|(_, ids)| ids.len() <= max)
                .collect();
            for kus in zmestia.chunks(DAVKA) {
                let zdroje = kus
                    .iter()
                    .map(|(_, ids)| self.model.koduj(ids))
                    .collect::<Result<Vec<_>, _>>()?;
                let mut relacia = self.model.relacia(zdroje.iter().collect());
                let hypotezy = hladanie::greedy_davka(&mut relacia, &self.model.konfig().hladanie)?;
                for ((i, _), h) in kus.iter().zip(hypotezy) {
                    preklady[*i] = Some(self.tokenizer.dekoduj(&h.tokeny));
                }
            }
        }
        vety.iter()
            .zip(preklady)
            .map(|(veta, preklad)| match preklad {
                Some(p) => Ok(p),
                None => self.preloz_vetu(veta, luce).map(|(p, _)| p),
            })
            .collect()
    }

    /// Holý model: preloží jednu vetu tak, ako je (bez delenia); `luce` = 1 je greedy, `None` = lúče
    /// modelu. Veta dlhšia než pozície modelu sa odmietne.
    pub fn spusti_model(&self, veta: &str, luce: Option<usize>) -> Result<VysledokModelu, Chyba> {
        let zdroj = self.tokenizer.koduj(veta);
        let najlepsia = self.generuj(&zdroj, luce.unwrap_or_else(|| self.luce_modelu()))?;
        Ok(VysledokModelu {
            text: self.tokenizer.dekoduj(&najlepsia.tokeny),
            zdroj,
            vystup: najlepsia.tokeny,
            skore: najlepsia.skore,
        })
    }

    /// Hľadá preklad zdrojových id s daným počtom lúčov (1 = greedy).
    pub fn generuj(&self, zdroj: &[Id], luce: usize) -> Result<Hypoteza, Chyba> {
        if luce < 1 {
            return Err(Chyba::Ine("počet lúčov musí byť aspoň 1".into()));
        }
        let zakodovany = self.model.koduj(zdroj)?;
        let mut relacia = self.model.relacia_vety(&zakodovany, luce);
        let nastavenia = &self.model.konfig().hladanie;
        if luce == 1 {
            hladanie::greedy(&mut relacia, nastavenia)
        } else {
            hladanie::luc(&mut relacia, nastavenia)
        }
    }

    fn zmesti_sa(&self, text: &str) -> bool {
        self.tokenizer.koduj(text).len() <= self.model.konfig().max_pozicii
    }

    /// Delenie ako v IRIS: dĺžky a polohy v jednotkách UTF-16 (ako `string` v .NET).
    fn rozdel(&self, text: &[u16], casti: &mut Vec<String>) {
        let retazec = String::from_utf16_lossy(text);
        if text.len() < 2 || self.zmesti_sa(&retazec) {
            casti.push(retazec);
            return;
        }
        let stred = text.len() / 2;
        let mut miesto = hranica(text, stred, |c| matches!(c, ',' | ';' | ':'));
        if miesto.is_none() {
            miesto = hranica(text, stred, |_| true);
        }
        let miesto = miesto.unwrap_or(stred);
        self.rozdel(&orez(&text[..miesto]), casti);
        self.rozdel(&orez(&text[miesto..]), casti);
    }
}

/// Medzera ako `char.IsWhiteSpace` (náhradná polovica znaku nie je medzera).
fn medzera16(u: u16) -> bool {
    char::from_u32(u32::from(u)).is_some_and(char::is_whitespace)
}

/// Miesto za oddeľovačom, za ktorým je medzera, najbližšie k stredu (prvé pri rovnosti).
fn hranica(text: &[u16], stred: usize, oddelovac: impl Fn(char) -> bool) -> Option<usize> {
    let mut najlepsie: Option<usize> = None;
    for i in 1..text.len().saturating_sub(1) {
        let pred = char::from_u32(u32::from(text[i - 1])).is_some_and(&oddelovac);
        if medzera16(text[i])
            && pred
            && najlepsie.is_none_or(|b| i.abs_diff(stred) < b.abs_diff(stred))
        {
            najlepsie = Some(i);
        }
    }
    najlepsie
}

/// `string.Trim()` – medzery na oboch koncoch preč.
fn orez(text: &[u16]) -> Vec<u16> {
    let zaciatok = text
        .iter()
        .position(|&u| !medzera16(u))
        .unwrap_or(text.len());
    let koniec = text
        .iter()
        .rposition(|&u| !medzera16(u))
        .map_or(zaciatok, |k| k + 1);
    text[zaciatok..koniec].to_vec()
}

/// Smer prekladu, napr. ru → cs, zapísaný „ru-cs“ (kódy ISO 639-1, malé písmená).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Par {
    pub zdroj: String,
    pub ciel: String,
}

impl Par {
    pub fn new(zdroj: &str, ciel: &str) -> Self {
        Self {
            zdroj: zdroj.to_string(),
            ciel: ciel.to_string(),
        }
    }

    /// „en-sk“ → pár; dva rôzne kódy z dvoch malých písmen, inak nič.
    pub fn z_textu(text: &str) -> Option<Self> {
        let (zdroj, ciel) = text.split_once('-')?;
        (je_kod(zdroj) && je_kod(ciel) && zdroj != ciel && !ciel.contains('-'))
            .then(|| Self::new(zdroj, ciel))
    }
}

impl fmt::Display for Par {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.zdroj, self.ciel)
    }
}

/// Kód jazyka: dve malé písmená ASCII.
pub fn je_kod(kod: &str) -> bool {
    kod.len() == 2 && kod.bytes().all(|b| b.is_ascii_lowercase())
}

/// Jazyky, cez ktoré môže preklad ísť, keď priamy model nie je, v poradí prednosti: čeština
/// (najbližšie k slovenčine – RU→SK ide cez češtinu, nie cez angličtinu), potom angličtina.
pub const PRESTUPNE: [&str; 2] = ["cs", "en"];

/// Priečinok s modelmi: jeden súbor na smer – pomenovaný podľa páru („en-sk.iris“) alebo ako vo
/// vydaní IRIS, s párom na konci („opus-mt-tc-big-zle-zlw-ru-cs-int8.iris“).
pub struct Balicky {
    priecinok: PathBuf,
}

impl Balicky {
    pub fn new(priecinok: impl Into<PathBuf>) -> Self {
        Self {
            priecinok: priecinok.into(),
        }
    }

    /// Súbor modelu páru: vlastné meno („en-sk.iris“), inak prvý súbor vydania s týmto párom (podľa
    /// abecedy), inak miesto, kam by sa nainštaloval.
    pub fn cesta_paru(&self, par: &Par) -> PathBuf {
        let vlastny = self.priecinok.join(format!("{par}.iris"));
        if vlastny.is_file() {
            return vlastny;
        }
        let mut cesty: Vec<PathBuf> = self
            .subory()
            .into_iter()
            .filter(|(_, p)| p == par)
            .map(|(c, _)| c)
            .collect();
        cesty.sort();
        cesty.into_iter().next().unwrap_or(vlastny)
    }

    pub fn je_nainstalovany(&self, par: &Par) -> bool {
        self.cesta_paru(par).is_file()
    }

    /// Nainštalované páry v stálom poradí.
    pub fn nainstalovane(&self) -> Vec<Par> {
        let mut pary: Vec<Par> = self.subory().into_iter().map(|(_, p)| p).collect();
        pary.sort_by_key(|p| p.to_string());
        pary.dedup();
        pary
    }

    /// Súbory modelov v priečinku a ich páry (z mena: „en-sk.iris“, „…-en-sk.iris“, „…-en-sk-int8.iris“).
    fn subory(&self) -> Vec<(PathBuf, Par)> {
        let Ok(polozky) = std::fs::read_dir(&self.priecinok) else {
            return Vec::new();
        };
        let mut subory = Vec::new();
        for polozka in polozky.flatten() {
            let cesta = polozka.path();
            let pripona_iris = cesta.extension().and_then(|p| p.to_str()).is_some_and(|p| {
                if cfg!(windows) {
                    p.eq_ignore_ascii_case("iris")
                } else {
                    p == "iris"
                }
            });
            if !pripona_iris || !cesta.is_file() {
                continue;
            }
            let Some(meno) = cesta.file_stem().and_then(|m| m.to_str()) else {
                continue;
            };
            let meno = meno.strip_suffix("-int8").unwrap_or(meno);
            let casti: Vec<&str> = meno.split('-').collect();
            if casti.len() >= 2 {
                let text = format!("{}-{}", casti[casti.len() - 2], casti[casti.len() - 1]);
                if let Some(par) = Par::z_textu(&text) {
                    subory.push((cesta, par));
                }
            }
        }
        subory
    }

    /// Modely, ktoré prekladajú z jazyka do jazyka: priamy, inak najkratšia reťaz cez iné jazyky
    /// (najviac tri modely), jazyky [`PRESTUPNE`] v poradí prednosti – napr. ru-cs a cs-sk pre
    /// ru → sk; `None`, keď to nainštalované modely nedokážu.
    pub fn trasa(&self, zdroj: &str, ciel: &str) -> Option<Vec<Par>> {
        trasa_z(&self.nainstalovane().into_iter().collect(), zdroj, ciel)
    }
}

/// Trasa z dostupných párov: priamy model, inak najkratšia reťaz cez iné jazyky (najviac tri
/// modely), jazyky [`PRESTUPNE`] v poradí prednosti (pozri [`Balicky::trasa`]).
pub fn trasa_z(pary: &HashSet<Par>, zdroj: &str, ciel: &str) -> Option<Vec<Par>> {
    let priamy = Par::new(zdroj, ciel);
    if pary.contains(&priamy) {
        return Some(vec![priamy]);
    }
    let stredne: Vec<&str> = PRESTUPNE
        .iter()
        .copied()
        .filter(|&p| p != zdroj && p != ciel)
        .collect();
    for &stred in &stredne {
        let (a, b) = (Par::new(zdroj, stred), Par::new(stred, ciel));
        if pary.contains(&a) && pary.contains(&b) {
            return Some(vec![a, b]);
        }
    }
    for &prvy in &stredne {
        for &druhy in stredne.iter().filter(|&&m| m != prvy) {
            let retaz = vec![
                Par::new(zdroj, prvy),
                Par::new(prvy, druhy),
                Par::new(druhy, ciel),
            ];
            if retaz.iter().all(|p| pary.contains(p)) {
                return Some(retaz);
            }
        }
    }
    None
}

/// Prekladače trasy načítané naraz (každý model raz), pripravené prekladať vo viacerých vláknach.
pub struct PrekladTrasou {
    trasa: Vec<Par>,
    prekladace: HashMap<Par, Prekladac>,
}

impl PrekladTrasou {
    /// Načíta modely trasy (súbežne, každý vo vlastnom vlákne).
    pub fn nacitaj(balicky: &Balicky, trasa: Vec<Par>) -> Result<Self, Chyba> {
        let mut jedinecne: Vec<Par> = Vec::new();
        for p in &trasa {
            if !jedinecne.contains(p) {
                jedinecne.push(p.clone());
            }
        }
        let nacitane: Vec<Result<Prekladac, Chyba>> = std::thread::scope(|s| {
            let vlakna: Vec<_> = jedinecne
                .iter()
                .map(|p| {
                    let cesta = balicky.cesta_paru(p);
                    s.spawn(move || Prekladac::nacitaj(&cesta))
                })
                .collect();
            vlakna
                .into_iter()
                .map(|v| {
                    v.join()
                        .unwrap_or_else(|_| Err(Chyba::Ine("načítanie modelu zlyhalo".into())))
                })
                .collect()
        });
        let mut prekladace = HashMap::new();
        for (par, prekladac) in jedinecne.into_iter().zip(nacitane) {
            let prekladac = prekladac.map_err(|e| Chyba::Ine(format!("model {par}: {e}")))?;
            prekladace.insert(par, prekladac);
        }
        Ok(Self { trasa, prekladace })
    }

    /// Načíta modely trasy z daných súborov (napr. modely nájdené v úložisku Komety alebo IRIS).
    pub fn zo_suborov(trasa: Vec<Par>, cesty: &HashMap<Par, PathBuf>) -> Result<Self, Chyba> {
        let mut prekladace = HashMap::new();
        for par in &trasa {
            if prekladace.contains_key(par) {
                continue;
            }
            let cesta = cesty
                .get(par)
                .ok_or_else(|| Chyba::Ine(format!("chýba model {par}")))?;
            let p =
                Prekladac::nacitaj(cesta).map_err(|e| Chyba::Ine(format!("model {par}: {e}")))?;
            prekladace.insert(par.clone(), p);
        }
        Ok(Self { trasa, prekladace })
    }

    pub fn trasa(&self) -> &[Par] {
        &self.trasa
    }

    /// Prekladač páru trasy.
    pub fn prekladac(&self, par: &Par) -> Option<&Prekladac> {
        self.prekladace.get(par)
    }

    /// Prekladače trasy na úpravu (skúšky: cesta jadier).
    pub fn prekladace_mut(&mut self) -> impl Iterator<Item = &mut Prekladac> {
        self.prekladace.values_mut()
    }

    /// Text vetu po vete po celej trase; text jedného kroku je zdrojom ďalšieho (veta po vete, ako
    /// `TranslationService` v IRIS). `luce` = 1 je greedy, `None` = lúče každého modelu.
    pub fn preloz(&self, text: &str, luce: Option<usize>) -> Result<String, Chyba> {
        Ok(self.preloz_texty(&[text], luce)?.remove(0))
    }

    /// Viac textov naraz (každý ako [`PrekladTrasou::preloz`]); vety všetkých textov idú každým
    /// krokom trasy spolu, takže greedy ich prekladá v dávkach. Výsledok nezávisí od zoskupenia.
    pub fn preloz_texty(&self, texty: &[&str], luce: Option<usize>) -> Result<Vec<String>, Chyba> {
        let useky: Vec<Vec<vety::Usek>> = texty.iter().map(|t| vety::rozdel(t)).collect();
        let mut vety: Vec<String> = useky
            .iter()
            .flatten()
            .filter(|u| u.veta)
            .map(|u| u.text.clone())
            .collect();
        for par in &self.trasa {
            let prekladac = self
                .prekladace
                .get(par)
                .ok_or_else(|| Chyba::Ine(format!("chýba model {par}")))?;
            vety = prekladac.preloz_vety(&vety, luce)?;
        }
        let mut preklady = vety.into_iter();
        Ok(useky
            .iter()
            .map(|u| {
                let pocet = u.iter().filter(|x| x.veta).count();
                let text: Vec<String> = preklady.by_ref().take(pocet).collect();
                vety::spoj(u, &text)
            })
            .collect())
    }
}
