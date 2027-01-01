//! Procesor: výpočty sú zostavené pre AVX2 (pozri `.cargo/config.toml`), na staršom procesore by
//! program spadol. Overuje sa skôr, než sa knižnica vôbec použije.

/// Čo na tomto procesore chýba, prázdne = všetko je.
pub fn chyba() -> Vec<&'static str> {
    #[cfg(target_arch = "x86_64")]
    {
        let mut v = vec![];
        for (meno, ma) in [
            ("AVX2", std::arch::is_x86_feature_detected!("avx2")),
            ("FMA", std::arch::is_x86_feature_detected!("fma")),
            ("F16C", std::arch::is_x86_feature_detected!("f16c")),
            ("BMI2", std::arch::is_x86_feature_detected!("bmi2")),
        ] {
            if !ma {
                v.push(meno);
            }
        }
        v
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        vec![]
    }
}

/// Hláška pre človeka.
pub fn veta(chyba: &[&str]) -> String {
    format!(
        "Prepis reči na tomto počítači nepôjde: procesor nemá {} (majú ich procesory Intel približne od roku 2013 a AMD od roku 2015). Ostatné časti Komety fungujú ďalej.",
        chyba.join(", ")
    )
}

#[cfg(test)]
mod testy {
    #[test]
    fn veta_vymenuje_co_chyba() {
        assert!(super::veta(&["AVX2", "FMA"]).contains("procesor nemá AVX2, FMA"));
    }
}
