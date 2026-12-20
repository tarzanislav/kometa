//! Offline preklad titulkov vlastným prekladačom – prepis prekladača IRIS 0.6.2 z C# do Rustu.
//!
//! Pôvod: IRIS (<https://github.com/tarzanislav/iris>, značka v0.6.2), © 2026 tarzanislav. IRIS je
//! pod licenciou Apache-2.0; autor dovolil kód prevziať a prepísať do Komety pod licenciou MIT.
//!
//! Modely sú súbory `.iris` z vydaní IRIS (Marian / OPUS-MT, váhy int8 s mierkou na riadok), napr.
//! RU→CS, CS→SK a RU→EN; ich licencie (CC BY 4.0) sú v `NOTICE.txt` a `packs.json` vydania IRIS.
//! Modul nie je viazaný na YouTube ani front – poslúži titulkom z akéhokoľvek zdroja.
//!
//! Krok I1 (tu): čítanie a tokenizácia, zhodné s IRIS 0.6.2 (overené zlatými súbormi z IRIS
//! v `jadro/testdata/preklad`):
//! - [`subor`] – súbor `.iris` (hlavička JSON, tenzory f32/i8, bloby), [`matica::Matica`] (int8 s mierkami),
//! - [`konfig`] – nastavenia modelu Marian a hľadania,
//! - [`spm`] – SentencePiece unigram (pravidlá `nmt_nfkc`, bajtová záloha, používateľské kúsky),
//! - [`tokenizer`] – tokenizér Marian (spoločný slovník, špeciálne tokeny, značka cieľového jazyka;
//!   „>>“ na začiatku titulku je text, nie značka),
//! - [`vety`] – delenie textu na vety a späť (aj ruské skratky ул., проф., т.е., г-н …).
//!
//! Krok I2 nadviaže: výpočtové jadrá nad [`matica::Matica`], model Marian
//! (`Marian::nacitaj(&SuborModelu, &KonfigMarian)`, kóder → zakódovaný zdroj, relácia dekodéra, v ktorej
//! môže mať každý riadok vlastný zdroj – viac riadkov titulkov naraz), hľadanie (greedy a lúč podľa
//! [`konfig::NastaveniaHladania`]) a prekladač (vety → tokenizér → model → text, delenie príliš
//! dlhých viet). Zlaté výstupy IRIS pre malé modely sú pripravené v `testdata/preklad/preklady.json`.

pub mod konfig;
pub mod matica;
mod normalizator;
pub mod spm;
pub mod subor;
pub mod tokenizer;
pub mod vety;
mod znaky;

#[cfg(test)]
mod skusky;

/// Id tokenu (kúsku slovníka).
pub type Id = u32;

pub use konfig::KonfigMarian;
pub use subor::SuborModelu;
pub use tokenizer::TokenizerMarian;
