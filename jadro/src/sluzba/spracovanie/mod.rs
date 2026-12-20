//! Spracovanie hotových súborov a stiahnutých stôp – samostatné vrstvy nezávislé od toho,
//! odkiaľ sa video stiahlo.
//!
//! - [`titulky`]: získanie titulkov (ciele jazykov → stopy + dôvody) a ich vloženie do súboru
//!   alebo uloženie vedľa neho,
//! - [`ulohy`]: rad úloh spracovania (jedna naraz, zrušenie) a kam úlohy hlásia priebeh.

pub mod titulky;
pub mod ulohy;
