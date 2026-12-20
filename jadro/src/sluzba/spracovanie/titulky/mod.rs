//! Vrstva titulkov: odkiaľ titulky sú ([`crate::sluzba::titulky::Povod`]), ako sa pre zvolené
//! jazyky získajú ([`ziskaj`]) a ako sa dostanú do súboru ([`vloz`]).
//!
//! Poradie zdrojov pre jeden jazyk: titulky autora → rozpoznaná reč v tom jazyku → strojový
//! preklad v Komete (IRIS, cez [`ziskaj::Prekladac`] – zatiaľ ho nikto nedodáva) → preklad
//! YouTube. Sťahovanie z YouTube (šetrnosť, pauza po odmietnutí) je v
//! [`crate::sluzba::titulky`].

pub mod vloz;
pub mod ziskaj;
