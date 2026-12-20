//! Transformer Marian (MarianMT, modely OPUS-MT) – prepis `MarianModel.cs` z IRIS 0.6.2: kóder a
//! dekodér s LayerNorm za reziduálnym spojením, sínusové pozície, vektory tokenov × √d_model a jeden
//! spoločný slovník, ktorého vektory sú aj výstupnou vrstvou. Počíta presne to, čo IRIS (a
//! referencia Hugging Face transformers); dekodér si pamätá kľúče a hodnoty skorších tokenov (KV
//! cache), takže každý ďalší token stojí len svoj krok.
//!
//! Relácia dekodéra ([`RelaciaDekodera`]) má niekoľko riadkov vedľa seba a každý riadok vlastný
//! zakódovaný zdroj: lúče jednej vety (všetky riadky ten istý zdroj) alebo dávka rôznych viet.
//! Výsledok riadku nezávisí od toho, čo sa počíta vedľa neho.

use crate::chyba::Chyba;

use super::jadra::{self, Cesta};
use super::konfig::{Aktivacia, KonfigMarian};
use super::matica::Matica;
use super::subor::SuborModelu;
use super::Id;

/// Hustá vrstva y = x · Wᵀ + b (W `[výstupy, vstupy]`, float32 alebo int8).
struct Husta {
    vahy: Matica,
    bias: Vec<f32>,
}

impl Husta {
    fn pouzi(&self, cesta: Cesta, x: &[f32], riadky: usize, y: &mut Vec<f32>) {
        y.resize(riadky * self.vahy.riadky(), 0.0);
        self.vahy.linear(cesta, x, riadky, Some(&self.bias), y);
    }
}

struct Norma {
    zisk: Vec<f32>,
    bias: Vec<f32>,
}

struct Pozornost {
    q: Husta,
    k: Husta,
    v: Husta,
    o: Husta,
    norma: Norma,
}

struct Ffn {
    hore: Husta,
    dole: Husta,
    norma: Norma,
}

struct VrstvaKodera {
    pozornost: Pozornost,
    ffn: Ffn,
}

struct VrstvaDekodera {
    vlastna: Pozornost,
    krizova: Pozornost,
    ffn: Ffn,
}

/// Zdrojová veta po kódere: pre každú vrstvu dekodéra kľúče a hodnoty krížovej pozornosti.
pub struct ZakodovanyZdroj {
    dlzka: usize,
    kluce: Vec<Vec<f32>>,
    hodnoty: Vec<Vec<f32>>,
}

impl ZakodovanyZdroj {
    /// Tokeny zdrojovej vety (vrátane konca vety).
    pub fn dlzka(&self) -> usize {
        self.dlzka
    }
}

/// Model Marian načítaný zo súboru `.iris`.
pub struct Marian {
    konfig: KonfigMarian,
    vektory: Matica,
    bias_vystupu: Vec<f32>,
    pozicie: Vec<f32>,
    koder: Vec<VrstvaKodera>,
    dekoder: Vec<VrstvaDekodera>,
    mierka_vektorov: f32,
    cesta: Cesta,
}

impl Marian {
    /// Načíta model druhu „marian“ (tenzory embed, out.bias, enc.N.*, dec.N.*), váhy float32 aj int8.
    /// Počíta cestou jadier pre tento procesor ([`Cesta::predvolena`]).
    pub fn nacitaj(subor: &SuborModelu, konfig: &KonfigMarian) -> Result<Self, Chyba> {
        let c = konfig;
        let (d, v) = (c.d_model, c.velkost_slovnika);
        let husta = |meno: &str, vstupy: usize, vystupy: usize| -> Result<Husta, Chyba> {
            Ok(Husta {
                vahy: subor.matica(&format!("{meno}.w"), vystupy, vstupy)?,
                bias: subor.f32(&format!("{meno}.b"), &[vystupy])?,
            })
        };
        let norma = |meno: &str| -> Result<Norma, Chyba> {
            Ok(Norma {
                zisk: subor.f32(&format!("{meno}.g"), &[d])?,
                bias: subor.f32(&format!("{meno}.b"), &[d])?,
            })
        };
        let pozornost = |meno: &str| -> Result<Pozornost, Chyba> {
            Ok(Pozornost {
                q: husta(&format!("{meno}.q"), d, d)?,
                k: husta(&format!("{meno}.k"), d, d)?,
                v: husta(&format!("{meno}.v"), d, d)?,
                o: husta(&format!("{meno}.o"), d, d)?,
                norma: norma(&format!("{meno}.ln"))?,
            })
        };
        let ffn = |meno: &str, sirka: usize| -> Result<Ffn, Chyba> {
            Ok(Ffn {
                hore: husta(&format!("{meno}.1"), d, sirka)?,
                dole: husta(&format!("{meno}.2"), sirka, d)?,
                norma: norma(&format!("{meno}.ln"))?,
            })
        };
        let koder = (0..c.vrstvy_kodera)
            .map(|i| {
                Ok(VrstvaKodera {
                    pozornost: pozornost(&format!("enc.{i}.attn"))?,
                    ffn: ffn(&format!("enc.{i}.ffn"), c.ffn_kodera)?,
                })
            })
            .collect::<Result<Vec<_>, Chyba>>()?;
        let dekoder = (0..c.vrstvy_dekodera)
            .map(|i| {
                Ok(VrstvaDekodera {
                    vlastna: pozornost(&format!("dec.{i}.self"))?,
                    krizova: pozornost(&format!("dec.{i}.cross"))?,
                    ffn: ffn(&format!("dec.{i}.ffn"), c.ffn_dekodera)?,
                })
            })
            .collect::<Result<Vec<_>, Chyba>>()?;
        Ok(Self {
            vektory: subor.matica("embed", v, d)?,
            bias_vystupu: subor.f32("out.bias", &[v])?,
            pozicie: jadra::pozicie(c.max_pozicii, d),
            koder,
            dekoder,
            mierka_vektorov: if c.skalovat_vektory {
                (d as f64).sqrt() as f32
            } else {
                1.0
            },
            konfig: konfig.clone(),
            cesta: Cesta::predvolena(),
        })
    }

    pub fn konfig(&self) -> &KonfigMarian {
        &self.konfig
    }

    /// Cesta výpočtových jadier.
    pub fn cesta(&self) -> Cesta {
        self.cesta
    }

    /// Ten istý model s inou cestou jadier (skúšky, porovnanie aritmetík).
    pub fn nastav_cestu(&mut self, cesta: Cesta) {
        self.cesta = cesta;
    }

    /// Kóder nad id zdrojovej vety (ako ich dá tokenizér, s koncom vety).
    pub fn koduj(&self, ids: &[Id]) -> Result<ZakodovanyZdroj, Chyba> {
        let (n, d) = (ids.len(), self.konfig.d_model);
        if n == 0 || n > self.konfig.max_pozicii {
            return Err(Chyba::Format(format!(
                "zdrojová veta musí mať 1 až {} tokenov, má {n}",
                self.konfig.max_pozicii
            )));
        }
        let mut x = vec![0f32; n * d];
        for (t, (&id, riadok)) in ids.iter().zip(x.chunks_exact_mut(d)).enumerate() {
            self.vektor(id, t, riadok)?;
        }
        let mut p = Pracovne::default();
        let mut skore = vec![0f32; n];
        let mut kontext = vec![0f32; n * d];
        for vrstva in &self.koder {
            let a = &vrstva.pozornost;
            a.q.pouzi(self.cesta, &x, n, &mut p.q);
            a.k.pouzi(self.cesta, &x, n, &mut p.k);
            a.v.pouzi(self.cesta, &x, n, &mut p.v);
            for (q, ciel) in p.q.chunks_exact(d).zip(kontext.chunks_exact_mut(d)) {
                self.pozornost(q, &p.k, &p.v, n, self.konfig.hlavy_kodera, ciel, &mut skore);
            }
            a.o.pouzi(self.cesta, &kontext, n, &mut p.y);
            self.rezidualne(&mut x, &p.y, n, &a.norma);
            self.ffn(&vrstva.ffn, &x, n, &mut p);
            self.rezidualne(&mut x, &p.y, n, &vrstva.ffn.norma);
        }
        let mut kluce = Vec::with_capacity(self.dekoder.len());
        let mut hodnoty = Vec::with_capacity(self.dekoder.len());
        for vrstva in &self.dekoder {
            let (mut k, mut v) = (Vec::new(), Vec::new());
            vrstva.krizova.k.pouzi(self.cesta, &x, n, &mut k);
            vrstva.krizova.v.pouzi(self.cesta, &x, n, &mut v);
            kluce.push(k);
            hodnoty.push(v);
        }
        Ok(ZakodovanyZdroj {
            dlzka: n,
            kluce,
            hodnoty,
        })
    }

    /// Relácia dekodéra s jedným riadkom na zdroj (dávka viet, alebo jedna veta).
    pub fn relacia<'a>(&'a self, zdroje: Vec<&'a ZakodovanyZdroj>) -> RelaciaDekodera<'a> {
        RelaciaDekodera::new(self, zdroje)
    }

    /// Relácia dekodéra s `riadky` hypotézami jednej zdrojovej vety (lúče).
    pub fn relacia_vety<'a>(
        &'a self,
        zdroj: &'a ZakodovanyZdroj,
        riadky: usize,
    ) -> RelaciaDekodera<'a> {
        RelaciaDekodera::new(self, vec![zdroj; riadky])
    }

    /// Vektor tokenu × mierka + pozícia.
    fn vektor(&self, id: Id, pozicia: usize, vystup: &mut [f32]) -> Result<(), Chyba> {
        if id as usize >= self.konfig.velkost_slovnika {
            return Err(Chyba::Format(format!("token {id} je mimo slovníka")));
        }
        let d = self.konfig.d_model;
        self.vektory.riadok(id as usize, vystup);
        let p = &self.pozicie[pozicia * d..(pozicia + 1) * d];
        for (v, &p) in vystup.iter_mut().zip(p) {
            *v = *v * self.mierka_vektorov + p;
        }
        Ok(())
    }

    /// x = LayerNorm(x + y) – LayerNorm za reziduálnym spojením ako v Mariane.
    fn rezidualne(&self, x: &mut [f32], y: &[f32], riadky: usize, norma: &Norma) {
        jadra::pripocitaj(x, y);
        jadra::layer_norm(
            x,
            riadky,
            self.konfig.d_model,
            &norma.zisk,
            &norma.bias,
            self.konfig.epsilon_normy,
        );
    }

    /// Vrstva ffn do `p.y` (skrytá vrstva v `p.h`).
    fn ffn(&self, f: &Ffn, x: &[f32], riadky: usize, p: &mut Pracovne) {
        f.hore.pouzi(self.cesta, x, riadky, &mut p.h);
        match self.konfig.aktivacia {
            Aktivacia::Swish => jadra::silu(&mut p.h),
            Aktivacia::Relu => jadra::relu(&mut p.h),
        }
        f.dole.pouzi(self.cesta, &p.h, riadky, &mut p.y);
    }

    /// Pozornosť jedného dotazu nad `pocet` kľúčmi a hodnotami (riadky d_model), hlava po hlave:
    /// softmax(q·k × veľkosť_hlavy^-½) · v.
    #[allow(clippy::too_many_arguments)]
    fn pozornost(
        &self,
        dotaz: &[f32],
        kluce: &[f32],
        hodnoty: &[f32],
        pocet: usize,
        hlavy: usize,
        vystup: &mut [f32],
        skore: &mut [f32],
    ) {
        let d = self.konfig.d_model;
        let velkost = d / hlavy;
        let mierka = (1.0 / (velkost as f64).sqrt()) as f32;
        let s = &mut skore[..pocet];
        vystup.fill(0.0);
        for h in 0..hlavy {
            let q = &dotaz[h * velkost..(h + 1) * velkost];
            for (j, sj) in s.iter_mut().enumerate() {
                let k = &kluce[j * d + h * velkost..j * d + (h + 1) * velkost];
                *sj = jadra::dot(self.cesta, q, k) * mierka;
            }
            jadra::softmax(s);
            let o = &mut vystup[h * velkost..(h + 1) * velkost];
            for (j, &sj) in s.iter().enumerate() {
                let v = &hodnoty[j * d + h * velkost..j * d + (h + 1) * velkost];
                jadra::pripocitaj_nasobok(o, v, sj);
            }
        }
    }
}

/// Pracovné polia výpočtu (aby sa každý krok nealokoval nanovo).
#[derive(Default)]
struct Pracovne {
    q: Vec<f32>,
    k: Vec<f32>,
    v: Vec<f32>,
    y: Vec<f32>,
    h: Vec<f32>,
}

/// Dekódovanie: hypotézy (riadky), každá so svojím zdrojom a s kľúčmi a hodnotami svojich tokenov.
/// Logity kroku platia do ďalšieho kroku (jedno pole na reláciu).
pub struct RelaciaDekodera<'a> {
    model: &'a Marian,
    zdroje: Vec<&'a ZakodovanyZdroj>,
    /// tokeny dekódované doteraz (vrátane začiatočného)
    dlzka: usize,
    /// \[vrstva\]\[riadok\] → \[dlzka, d_model\]
    kluce: Vec<Vec<Vec<f32>>>,
    hodnoty: Vec<Vec<Vec<f32>>>,
    logity: Vec<f32>,
    x: Vec<f32>,
    kontext: Vec<f32>,
    skore: Vec<f32>,
    p: Pracovne,
}

impl<'a> RelaciaDekodera<'a> {
    fn new(model: &'a Marian, zdroje: Vec<&'a ZakodovanyZdroj>) -> Self {
        let riadky = zdroje.len();
        let vrstvy = model.dekoder.len();
        Self {
            model,
            zdroje,
            dlzka: 0,
            kluce: (0..vrstvy).map(|_| vec![Vec::new(); riadky]).collect(),
            hodnoty: (0..vrstvy).map(|_| vec![Vec::new(); riadky]).collect(),
            logity: Vec::new(),
            x: Vec::new(),
            kontext: Vec::new(),
            skore: Vec::new(),
            p: Pracovne::default(),
        }
    }

    pub fn riadky(&self) -> usize {
        self.zdroje.len()
    }

    pub fn velkost_slovnika(&self) -> usize {
        self.model.konfig.velkost_slovnika
    }

    /// Cesta jadier modelu.
    pub fn cesta(&self) -> Cesta {
        self.model.cesta
    }

    /// Tokeny dekódované doteraz (vrátane začiatočného tokenu dekodéra).
    pub fn dlzka(&self) -> usize {
        self.dlzka
    }

    /// Jeden krok dekodéra pre každý riadok: posledný token riadku → logity ďalšieho tokenu
    /// `[riadky, slovník]`.
    pub fn krok(&mut self, tokeny: &[Id]) -> Result<&mut [f32], Chyba> {
        let m = self.model;
        let (riadky, d, t) = (self.riadky(), m.konfig.d_model, self.dlzka);
        let cesta = m.cesta;
        if tokeny.len() != riadky {
            return Err(Chyba::Ine(format!(
                "dekodér čaká {riadky} tokenov, dostal {}",
                tokeny.len()
            )));
        }
        if t >= m.konfig.max_pozicii {
            return Err(Chyba::Format(format!(
                "preklad je dlhší než {} tokenov",
                m.konfig.max_pozicii
            )));
        }
        self.x.resize(riadky * d, 0.0);
        for (r, &token) in tokeny.iter().enumerate() {
            m.vektor(token, t, &mut self.x[r * d..(r + 1) * d])?;
        }
        let najdlhsi = self.zdroje.iter().map(|z| z.dlzka).max().unwrap_or(0);
        self.skore.resize((t + 1).max(najdlhsi), 0.0);
        self.kontext.resize(riadky * d, 0.0);
        let p = &mut self.p;
        for (l, vrstva) in m.dekoder.iter().enumerate() {
            let a = &vrstva.vlastna;
            a.q.pouzi(cesta, &self.x, riadky, &mut p.q);
            a.k.pouzi(cesta, &self.x, riadky, &mut p.k);
            a.v.pouzi(cesta, &self.x, riadky, &mut p.v);
            for r in 0..riadky {
                let (kluce, hodnoty) = (&mut self.kluce[l][r], &mut self.hodnoty[l][r]);
                kluce.truncate(t * d);
                hodnoty.truncate(t * d);
                kluce.extend_from_slice(&p.k[r * d..(r + 1) * d]);
                hodnoty.extend_from_slice(&p.v[r * d..(r + 1) * d]);
                m.pozornost(
                    &p.q[r * d..(r + 1) * d],
                    kluce,
                    hodnoty,
                    t + 1,
                    m.konfig.hlavy_dekodera,
                    &mut self.kontext[r * d..(r + 1) * d],
                    &mut self.skore,
                );
            }
            a.o.pouzi(cesta, &self.kontext, riadky, &mut p.y);
            m.rezidualne(&mut self.x, &p.y, riadky, &a.norma);

            let c = &vrstva.krizova;
            c.q.pouzi(cesta, &self.x, riadky, &mut p.q);
            for (r, zdroj) in self.zdroje.iter().enumerate() {
                m.pozornost(
                    &p.q[r * d..(r + 1) * d],
                    &zdroj.kluce[l],
                    &zdroj.hodnoty[l],
                    zdroj.dlzka,
                    m.konfig.hlavy_dekodera,
                    &mut self.kontext[r * d..(r + 1) * d],
                    &mut self.skore,
                );
            }
            c.o.pouzi(cesta, &self.kontext, riadky, &mut p.y);
            m.rezidualne(&mut self.x, &p.y, riadky, &c.norma);
            m.ffn(&vrstva.ffn, &self.x, riadky, p);
            m.rezidualne(&mut self.x, &p.y, riadky, &vrstva.ffn.norma);
        }
        self.dlzka = t + 1;
        let v = m.konfig.velkost_slovnika;
        self.logity.resize(riadky * v, 0.0);
        m.vektory.linear(
            cesta,
            &self.x,
            riadky,
            Some(&m.bias_vystupu),
            &mut self.logity,
        );
        Ok(&mut self.logity)
    }

    /// Riadok r pokračuje hypotézou riadku `rodicia[r]` (lúč): kľúče a hodnoty idú s ňou. Pole
    /// rodiča, ktorého pokračuje viac riadkov, dostane prvý z nich, ďalším sa skopíruje do polí
    /// riadkov, ktoré nikto nepokračuje – nič nové sa nealokuje.
    pub fn preusporiadaj(&mut self, rodicia: &[usize]) {
        assert_eq!(rodicia.len(), self.riadky(), "rodičia relácie");
        if rodicia.iter().enumerate().all(|(r, &p)| r == p) {
            return;
        }
        let riadky = self.riadky();
        let mut pokracuje = vec![false; riadky];
        for &p in rodicia {
            pokracuje[p] = true;
        }
        self.zdroje = rodicia.iter().map(|&p| self.zdroje[p]).collect();
        for cache in [&mut self.kluce, &mut self.hodnoty] {
            for vrstva in cache.iter_mut() {
                let mut stare: Vec<Option<Vec<f32>>> = vrstva.drain(..).map(Some).collect();
                let mut volne: Vec<Vec<f32>> = (0..riadky)
                    .filter(|&r| !pokracuje[r])
                    .map(|r| stare[r].take().unwrap_or_default())
                    .collect();
                // najprv kópie (rodič ešte na mieste), potom presuny
                let mut nove: Vec<Option<Vec<f32>>> = vec![None; riadky];
                let mut prvy = vec![usize::MAX; riadky];
                for (r, &p) in rodicia.iter().enumerate() {
                    if prvy[p] == usize::MAX {
                        prvy[p] = r;
                    } else {
                        let mut kopia = volne.pop().unwrap_or_default();
                        kopia.clear();
                        kopia.extend_from_slice(stare[p].as_deref().unwrap_or_default());
                        nove[r] = Some(kopia);
                    }
                }
                for (p, &r) in prvy.iter().enumerate() {
                    if r != usize::MAX {
                        nove[r] = stare[p].take();
                    }
                }
                vrstva.extend(nove.into_iter().map(Option::unwrap_or_default));
            }
        }
    }

    /// Ponechá len riadky `ponechaj` (v tomto poradí) – dávka, v ktorej niektoré vety skončili.
    pub fn ponechaj(&mut self, ponechaj: &[usize]) {
        self.zdroje = ponechaj.iter().map(|&r| self.zdroje[r]).collect();
        for cache in [&mut self.kluce, &mut self.hodnoty] {
            for vrstva in cache.iter_mut() {
                let mut stare: Vec<Option<Vec<f32>>> = vrstva.drain(..).map(Some).collect();
                vrstva.extend(
                    ponechaj
                        .iter()
                        .map(|&r| stare[r].take().expect("riadok relácie len raz")),
                );
            }
        }
    }
}
