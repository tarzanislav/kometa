//! Hľadanie prekladu – prepis `Search.cs` z IRIS 0.6.2: greedy (vždy najpravdepodobnejší ďalší
//! token) a hľadanie lúčom. Ide krok za krokom podľa referencie (Hugging Face transformers 5), aby
//! ten istý model dal tie isté tokeny: lúč drží 2 × lúče kandidátov na krok, hotové lúče majú skóre
//! súčet logaritmov pravdepodobností / dĺžka^penalizácia (koniec vety sa počíta) a hľadanie skončí,
//! keď sa žiadny bežiaci lúč nemôže zlepšiť (`early_stopping`, `length_penalty`, `renormalize`).

use std::cmp::Ordering;

use crate::chyba::Chyba;

use super::jadra::{self, Cesta};
use super::konfig::{NastaveniaHladania, PredcasneUkoncenie};
use super::marian::RelaciaDekodera;
use super::Id;

/// „Veľmi veľké záporné číslo“, ktorým referencia vylučuje hypotézy.
const VYLUC: f32 = -1.0e9;

/// Preklad, ktorý hľadanie našlo: vygenerované tokeny (s koncom vety, ak ho dosiahol) a skóre –
/// súčet logaritmov pravdepodobností / dĺžka^penalizácia (pri greedy aj pri lúči).
#[derive(Debug, Clone, PartialEq)]
pub struct Hypoteza {
    pub tokeny: Vec<Id>,
    pub skore: f32,
}

/// Dekodér, ktorý dáva logity ďalšieho tokenu pre niekoľko hypotéz (riadkov) vedľa seba.
pub trait Dekoder {
    fn riadky(&self) -> usize;
    fn velkost_slovnika(&self) -> usize;
    /// Cesta jadier (log-softmax počíta tou istou aritmetikou ako model).
    fn cesta(&self) -> Cesta;
    /// Posledný token každého riadku → logity ďalšieho tokenu `[riadky, slovník]`.
    fn krok(&mut self, tokeny: &[Id]) -> Result<&mut [f32], Chyba>;
    /// Riadok r pokračuje hypotézou riadku `rodicia[r]`.
    fn preusporiadaj(&mut self, rodicia: &[usize]);
}

impl Dekoder for RelaciaDekodera<'_> {
    fn riadky(&self) -> usize {
        RelaciaDekodera::riadky(self)
    }
    fn velkost_slovnika(&self) -> usize {
        RelaciaDekodera::velkost_slovnika(self)
    }
    fn cesta(&self) -> Cesta {
        RelaciaDekodera::cesta(self)
    }
    fn krok(&mut self, tokeny: &[Id]) -> Result<&mut [f32], Chyba> {
        RelaciaDekodera::krok(self, tokeny)
    }
    fn preusporiadaj(&mut self, rodicia: &[usize]) {
        RelaciaDekodera::preusporiadaj(self, rodicia)
    }
}

/// Greedy: o voľbe rozhodujú samotné logity (ako v referencii), skóre je logaritmus pravdepodobnosti.
pub fn greedy(d: &mut impl Dekoder, n: &NastaveniaHladania) -> Result<Hypoteza, Chyba> {
    if d.riadky() != 1 {
        return Err(Chyba::Ine("greedy dekóduje jeden riadok".into()));
    }
    let cesta = d.cesta();
    let mut tokeny = Vec::new();
    let mut posledny = n.id_zaciatku;
    let mut dlzka = 1;
    let mut skore = 0f32;
    loop {
        let logity = d.krok(&[posledny])?;
        if let Some(h) = krok_greedy(cesta, logity, n, &mut tokeny, &mut skore, &mut dlzka) {
            return Ok(h);
        }
        posledny = *tokeny.last().expect("token");
    }
}

/// Jeden krok greedy pre riadok logitov; hotová hypotéza, keď prišiel koniec vety alebo najdlhší výstup.
fn krok_greedy(
    cesta: Cesta,
    logity: &mut [f32],
    n: &NastaveniaHladania,
    tokeny: &mut Vec<Id>,
    skore: &mut f32,
    dlzka: &mut usize,
) -> Option<Hypoteza> {
    let normalizator = jadra::log_sum_exp(cesta, logity);
    obmedz(logity, *dlzka, n);
    let dalsi = jadra::argmax(logity);
    *skore += (f64::from(logity[dalsi]) - normalizator) as f32;
    tokeny.push(dalsi as Id);
    *dlzka += 1;
    if dalsi as Id == n.id_konca || *dlzka >= n.max_dlzka {
        let delitel = (tokeny.len() as f64).powf(f64::from(n.penalizacia_dlzky)) as f32;
        return Some(Hypoteza {
            tokeny: tokeny.clone(),
            skore: *skore / delitel,
        });
    }
    None
}

/// Greedy pre dávku viet naraz: riadok relácie = jedna veta s vlastným zdrojom. Hotové vety z
/// relácie vypadnú; každá veta dostane to isté, ako keby sa prekladala sama.
pub fn greedy_davka(
    relacia: &mut RelaciaDekodera,
    n: &NastaveniaHladania,
) -> Result<Vec<Hypoteza>, Chyba> {
    let pocet = relacia.riadky();
    let cesta = relacia.cesta();
    let slovnik = relacia.velkost_slovnika();
    let mut aktivne: Vec<usize> = (0..pocet).collect();
    let mut tokeny = vec![Vec::new(); pocet];
    let mut skore = vec![0f32; pocet];
    let mut vysledky: Vec<Option<Hypoteza>> = vec![None; pocet];
    let mut dlzka = 1;
    while !aktivne.is_empty() {
        let vstup: Vec<Id> = aktivne
            .iter()
            .map(|&i| tokeny[i].last().copied().unwrap_or(n.id_zaciatku))
            .collect();
        let logity = relacia.krok(&vstup)?;
        let (mut ponechaj, mut ostava) = (Vec::new(), Vec::new());
        for (r, &i) in aktivne.iter().enumerate() {
            let mut d = dlzka;
            let riadok = &mut logity[r * slovnik..(r + 1) * slovnik];
            match krok_greedy(cesta, riadok, n, &mut tokeny[i], &mut skore[i], &mut d) {
                Some(h) => vysledky[i] = Some(h),
                None => {
                    ponechaj.push(r);
                    ostava.push(i);
                }
            }
        }
        dlzka += 1;
        if ponechaj.len() != aktivne.len() {
            relacia.ponechaj(&ponechaj);
        }
        aktivne = ostava;
    }
    Ok(vysledky
        .into_iter()
        .map(|h| h.expect("každá veta skončila"))
        .collect())
}

/// Hľadanie lúčom (počet lúčov = riadky dekodéra).
pub fn luc(d: &mut impl Dekoder, n: &NastaveniaHladania) -> Result<Hypoteza, Chyba> {
    let (luce, slovnik) = (d.riadky(), d.velkost_slovnika());
    let cesta = d.cesta();
    let drz = 2 * luce;
    if luce as u64 * slovnik as u64 > i32::MAX as u64 {
        return Err(Chyba::Ine("priveľa lúčov pre tento slovník".into()));
    }
    let mut bezi: Vec<Vec<Id>> = vec![Vec::new(); luce];
    let mut skore_bezi: Vec<f32> = (0..luce)
        .map(|b| if b == 0 { 0.0 } else { VYLUC })
        .collect();
    let mut posledne: Vec<Id> = vec![n.id_zaciatku; luce];
    let mut hotove: Vec<Vec<Id>> = vec![Vec::new(); luce];
    let mut skore_hotove = vec![VYLUC; luce];
    let mut dokoncene = vec![false; luce];
    let mut zlepsitelne = true;
    let mut dlzka = 1usize;
    let mut vsetky = vec![0f32; luce * slovnik];
    loop {
        // logaritmy pravdepodobností každého pokračovania každého lúča plus skóre lúča
        let logity = d.krok(&posledne)?;
        for b in 0..luce {
            // s renormalizáciou referencia normalizuje znova po obmedzení – to je jedna
            // normalizácia obmedzených logitov
            let riadok = &mut logity[b * slovnik..(b + 1) * slovnik];
            if n.renormalizovat {
                obmedz(riadok, dlzka, n);
                jadra::log_softmax(cesta, riadok);
            } else {
                jadra::log_softmax(cesta, riadok);
                obmedz(riadok, dlzka, n);
            }
            let sb = skore_bezi[b];
            for (a, &v) in vsetky[b * slovnik..(b + 1) * slovnik]
                .iter_mut()
                .zip(riadok.iter())
            {
                *a = v + sb;
            }
        }

        // najlepších 2 × lúče pokračovaní
        let najlepsie = top(&vsetky, drz);
        let mut rodic = vec![0usize; drz];
        let mut token = vec![0 as Id; drz];
        let mut skore = vec![0f32; drz];
        let mut konci = vec![false; drz];
        let mut vsetky_koncia = true;
        for c in 0..drz {
            rodic[c] = najlepsie[c] / slovnik;
            token[c] = (najlepsie[c] % slovnik) as Id;
            skore[c] = vsetky[najlepsie[c]];
            konci[c] = token[c] == n.id_konca || dlzka + 1 >= n.max_dlzka;
            vsetky_koncia &= konci[c];
        }

        // lúče, ktoré idú ďalej: najlepšie pokračovania, ktoré neskončili
        let ide: Vec<f32> = (0..drz)
            .map(|c| skore[c] + if konci[c] { VYLUC } else { 0.0 })
            .collect();
        let dalej = top(&ide, luce);

        // hotové hypotézy: staré a pokračovania medzi najlepšími `luce`, ktoré skončili
        let delitel = (dlzka as f64).powf(f64::from(n.penalizacia_dlzky)) as f32;
        let plne =
            n.predcasne_ukoncenie == PredcasneUkoncenie::Vzdy && dokoncene.iter().all(|&f| f);
        let mut spojene = vec![0f32; luce + drz];
        spojene[..luce].copy_from_slice(&skore_hotove);
        for c in 0..drz {
            let mut s = skore[c] / delitel;
            if plne {
                s += VYLUC;
            }
            if !zlepsitelne {
                s += VYLUC;
            }
            if !(konci[c] && c < luce) {
                s += VYLUC;
            }
            spojene[luce + c] = s;
        }
        let najlepsie_hotove = top(&spojene, luce);
        let mut nove_hotove = Vec::with_capacity(luce);
        let mut nove_skore = vec![0f32; luce];
        let mut nove_dokoncene = vec![false; luce];
        for (j, &m) in najlepsie_hotove.iter().enumerate() {
            nove_skore[j] = spojene[m];
            if m < luce {
                nove_hotove.push(std::mem::take(&mut hotove[m]));
                nove_dokoncene[j] = dokoncene[m];
            } else {
                let c = m - luce;
                let mut h = bezi[rodic[c]].clone();
                h.push(token[c]);
                nove_hotove.push(h);
                nove_dokoncene[j] = konci[c] && c < luce;
            }
        }
        hotove = nove_hotove;
        skore_hotove = nove_skore;
        dokoncene = nove_dokoncene;

        let mut rodicia = vec![0usize; luce];
        let mut nove_bezi = Vec::with_capacity(luce);
        for b in 0..luce {
            let c = dalej[b];
            rodicia[b] = rodic[c];
            let mut h = bezi[rodic[c]].clone();
            h.push(token[c]);
            nove_bezi.push(h);
            skore_bezi[b] = ide[c];
            posledne[b] = token[c];
        }
        bezi = nove_bezi;
        d.preusporiadaj(&rodicia);
        dlzka += 1;

        // môže ešte bežiaci lúč prekonať najhorší hotový?
        let dlzka_nadeje =
            if n.predcasne_ukoncenie == PredcasneUkoncenie::Nikdy && n.penalizacia_dlzky > 0.0 {
                n.max_dlzka - 1
            } else {
                dlzka - 1
            };
        let nadej =
            skore_bezi[0] / (dlzka_nadeje as f64).powf(f64::from(n.penalizacia_dlzky)) as f32;
        let najhorsi = skore_hotove.iter().copied().fold(f32::INFINITY, min_net);
        let mut lepsi = false;
        for &f in &dokoncene {
            lepsi |= nadej > if f { najhorsi } else { VYLUC };
        }
        zlepsitelne &= lepsi;
        let otvorene =
            !(dokoncene.iter().all(|&f| f) && n.predcasne_ukoncenie == PredcasneUkoncenie::Vzdy);
        if !(zlepsitelne && otvorene && !vsetky_koncia) {
            return Ok(Hypoteza {
                tokeny: std::mem::take(&mut hotove[0]),
                skore: skore_hotove[0],
            });
        }
    }
}

/// `Enumerable.Min` nad float v .NET: NaN vyhráva.
fn min_net(a: f32, b: f32) -> f32 {
    if a.is_nan() {
        a
    } else if b.is_nan() || b < a {
        b
    } else {
        a
    }
}

/// Zakázané tokeny neprídu nikdy; na poslednom možnom mieste smie prísť len koniec vety.
fn obmedz(riadok: &mut [f32], dlzka: usize, n: &NastaveniaHladania) {
    for &zly in &n.zakazane {
        riadok[zly as usize] = f32::NEG_INFINITY;
    }
    if !n.vynuteny_koniec.is_empty() && dlzka == n.max_dlzka - 1 {
        riadok.fill(f32::NEG_INFINITY);
        for &koniec in &n.vynuteny_koniec {
            riadok[koniec as usize] = 0.0;
        }
    }
}

/// Indexy `k` najväčších hodnôt, najväčšia prvá; rovnaké hodnoty si držia poradie.
pub(crate) fn top(hodnoty: &[f32], k: usize) -> Vec<usize> {
    if k == 0 {
        return Vec::new();
    }
    let mut index = vec![0usize; k];
    let mut hodnota = vec![0f32; k];
    let mut pocet = 0;
    for (i, &v) in hodnoty.iter().enumerate() {
        // nie väčšia (aj NaN) → nevojde, ako `!(v > value[k - 1])` v IRIS
        if pocet == k && v.partial_cmp(&hodnota[k - 1]) != Some(Ordering::Greater) {
            continue;
        }
        let mut p = if pocet < k {
            pocet += 1;
            pocet - 1
        } else {
            k - 1
        };
        while p > 0 && v > hodnota[p - 1] {
            hodnota[p] = hodnota[p - 1];
            index[p] = index[p - 1];
            p -= 1;
        }
        hodnota[p] = v;
        index[p] = i;
    }
    index.truncate(pocet);
    index
}
