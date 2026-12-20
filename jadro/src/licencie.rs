//! Licencie Komety a cudzích súčastí vložené priamo do programu – `kometa licencie` ich vypíše aj
//! tam, kde nie je inštalátor s priečinkom `licencie` (samostatný program `kometa`).

/// Licencia kódu Komety (MIT).
pub const KOMETA: &str = include_str!("../../LICENSE");
/// Prehľad cudzích súčastí a ich licencií.
pub const PREHLAD: &str = include_str!("../../THIRD-PARTY-LICENSES.md");
/// Licencia knižnice UnRAR (rozbaľovanie RAR) – plné znenie.
pub const UNRAR: &str = include_str!("../../licencie/UnRAR.txt");
/// Písmo textu rozhrania (SIL OFL 1.1).
pub const OFL_ATKINSON: &str = include_str!("../../licencie/OFL-AtkinsonHyperlegibleNext.txt");
/// Písmo nadpisov rozhrania (SIL OFL 1.1).
pub const OFL_BRICOLAGE: &str = include_str!("../../licencie/OFL-BricolageGrotesque.txt");
/// e^x prekladača – prepis z .NET (MIT) podľa AMD aocl-libm-ose (BSD-3-Clause).
pub const DOTNET_EXP: &str = include_str!("../../licencie/dotnet-ExpSingle.txt");
/// Knižnice v Ruste s textami licencií (HTML, generuje tools/licencie.sh).
pub const RUST_KNIZNICE_HTML: &str = include_str!("../../licencie/rust-crates.html");

/// Text pre `kometa licencie`: licencia Komety, prehľad a plné znenia (bez zoznamu knižníc v Ruste).
pub fn text() -> String {
    let casti = [
        ("Kometa (MIT)", KOMETA),
        ("Cudzie súčasti – THIRD-PARTY-LICENSES.md", PREHLAD),
        ("UnRAR – licencia UnRAR", UNRAR),
        ("Atkinson Hyperlegible Next – SIL OFL 1.1", OFL_ATKINSON),
        ("Bricolage Grotesque – SIL OFL 1.1", OFL_BRICOLAGE),
        (
            "Prekladač: e^x z .NET (MIT) a AMD aocl-libm-ose (BSD-3-Clause)",
            DOTNET_EXP,
        ),
    ];
    let mut o = String::new();
    for (nazov, t) in casti {
        o.push_str(&format!("===== {nazov} =====\n\n{}\n\n", t.trim_end()));
    }
    o.push_str(
        "Knižnice v Ruste s textami licencií: kometa licencie --rust > licencie-rust.html\n",
    );
    o
}

#[cfg(test)]
mod testy {
    #[test]
    fn licencie_su_vlozene() {
        let t = super::text();
        assert!(t.contains("Alexander Roshal") && t.contains("SIL Open Font License"));
        assert!(t.contains("MIT") && t.contains("unrar-ng-sys"));
        assert!(t.contains("Advanced Micro Devices") && t.contains(".NET Foundation"));
        assert!(super::RUST_KNIZNICE_HTML.contains("tokio"));
    }
}
