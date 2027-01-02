//! Premenné prostredia len pre skúšky (falošné modely, pomocník, server aktualizácií).
//!
//! V dodanej Komete neplatia: bez vlastnosti `skusky` sa premenná vôbec nečíta a jej názov v programe
//! nie je (kontroluje to `balicky.yml`).

/// Hodnota skúšobnej premennej; bez vlastnosti `skusky` vždy `None`.
macro_rules! premenna {
    ($meno:literal) => {{
        #[cfg(feature = "skusky")]
        {
            std::env::var_os($meno)
        }
        #[cfg(not(feature = "skusky"))]
        {
            None::<std::ffi::OsString>
        }
    }};
}
pub(crate) use premenna;
