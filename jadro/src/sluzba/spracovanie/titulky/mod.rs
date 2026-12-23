//! Vrstva titulkov: odkiaľ titulky sú ([`crate::sluzba::titulky::Povod`]), ako sa pre zvolené
//! jazyky získajú ([`ziskaj`]) a ako sa dostanú do súboru ([`vloz`]).
//!
//! Poradie zdrojov pre jeden jazyk: titulky autora → rozpoznaná reč v tom jazyku → strojový
//! preklad v Komete (IRIS, cez [`ziskaj::Prekladac`] – [`iris::IrisPrekladac`]) → preklad
//! YouTube. Sťahovanie z YouTube (šetrnosť, pauza po odmietnutí) je v
//! [`crate::sluzba::titulky`]; rad prekladov a priečinok prekladov v [`crate::sluzba::preklady`].

pub mod evidencia;
pub mod iris;
pub mod nahradenie;
pub mod porovnanie;
pub mod povod;
pub mod vloz;
pub mod ziskaj;
