//! Offline preklad titulkov vlastným prekladačom – prepis prekladača IRIS 0.6.2 z C# do Rustu.
//!
//! Pôvod: IRIS (<https://github.com/tarzanislav/iris>, značka v0.6.2), © 2026 tarzanislav. IRIS je
//! pod licenciou Apache-2.0; autor dovolil kód prevziať a prepísať do Komety pod licenciou MIT.
//!
//! Modely sú súbory `.iris` z vydaní IRIS (Marian / OPUS-MT, váhy int8 s mierkou na riadok), napr.
//! RU→CS, CS→SK a RU→EN; ich licencie (CC BY 4.0) sú v `NOTICE.txt` a `packs.json` vydania IRIS.
//! Modul nie je viazaný na YouTube ani front – poslúži titulkom z akéhokoľvek zdroja.
//!
//! Krok I1 – čítanie a tokenizácia, zhodné s IRIS 0.6.2 (overené zlatými súbormi z IRIS
//! v `jadro/testdata/preklad`):
//! - [`subor`] – súbor `.iris` (hlavička JSON, tenzory f32/i8, bloby), [`matica::Matica`] (int8 s mierkami),
//! - [`konfig`] – nastavenia modelu Marian a hľadania,
//! - [`spm`] – SentencePiece unigram (pravidlá `nmt_nfkc`, bajtová záloha, používateľské kúsky),
//! - [`tokenizer`] – tokenizér Marian (spoločný slovník, špeciálne tokeny, značka cieľového jazyka;
//!   „>>“ na začiatku titulku je text, nie značka),
//! - [`vety`] – delenie textu na vety a späť (aj ruské skratky ул., проф., т.е., г-н …).
//!
//! Krok I2 – preklad, na bit rovnaký ako IRIS 0.6.2 s AVX2 + FMA:
//! - [`jadra`] – výpočtové jadrá (aritmetika A cez AVX2 + FMA alebo NEON, referencia bez intrinsík,
//!   aritmetika B ako IRIS -compat), cesta podľa procesora alebo premennej `KOMETA_PREKLAD_JADRA`,
//! - [`marian`] – model Marian: kóder, dekodér s KV cache, relácia dekodéra s vlastným zdrojom pre
//!   každý riadok (lúče jednej vety alebo dávka viet),
//! - [`hladanie`] – greedy a lúč podľa transformers 5 (length_penalty, early_stopping, renormalize),
//! - [`prekladac`] – vety → tokenizér → model → text, delenie príliš dlhých viet, trasa cez iné
//!   jazyky (priamo, inak cez češtinu, potom cez angličtinu) a príkaz `kometa preloz`.
//!
//! Krok I4 – modely:
//! - [`katalog`] – modely vydania IRIS v0.6.2 (súbor, veľkosť, SHA-256, autori, licencia CC BY 4.0)
//!   a ktoré modely potrebuje jazyk titulkov (CS = RU→CS, SK = RU→CS + CS→SK, EN = RU→EN),
//! - [`modely`] – stiahnutie s pokračovaním a overením, zapamätané súčty, model z aplikácie IRIS
//!   použitý na mieste (len na čítanie).

pub mod hladanie;
pub mod jadra;
pub mod katalog;
pub mod konfig;
pub mod marian;
pub mod matica;
pub mod modely;
mod normalizator;
pub mod prekladac;
pub mod prikaz;
pub mod spm;
pub mod subor;
pub mod titulky;
pub mod tokenizer;
pub mod vety;
mod znaky;

#[cfg(test)]
mod skusky;
#[cfg(test)]
mod skusky_i2;

/// Id tokenu (kúsku slovníka).
pub type Id = u32;

pub use konfig::KonfigMarian;
pub use marian::Marian;
pub use prekladac::{Balicky, Par, PrekladTrasou, Prekladac};
pub use subor::SuborModelu;
pub use tokenizer::TokenizerMarian;
