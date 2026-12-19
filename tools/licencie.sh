#!/bin/sh
# Zoznam licencií knižníc v Ruste: licencie/rust-crates.html (cargo-about, šablóna tools/licencie.hbs,
# nastavenia about.toml). Spusti po každej zmene Cargo.lock a výsledok pridaj do commitu.
#
#   tools/licencie.sh             vygeneruje licencie/rust-crates.html
#   tools/licencie.sh --kontrola  len overí, že súbor zodpovedá Cargo.lock (CI)
#
# Potrebuje cargo-about 0.9.3: cargo install cargo-about --locked --version 0.9.3 --features cli
set -eu
cd "$(dirname "$0")/.."
ciel=licencie/rust-crates.html
cargo fetch --locked --quiet
if [ "${1:-}" = "--kontrola" ]; then
    novy=$(mktemp)
    trap 'rm -f "$novy"' EXIT
    cargo about generate --locked --offline -o "$novy" tools/licencie.hbs
    if ! cmp -s "$novy" "$ciel"; then
        diff -u "$ciel" "$novy" | head -40 || true
        echo "::error::$ciel nezodpovedá Cargo.lock – spusti tools/licencie.sh a zmenu pridaj do commitu."
        exit 1
    fi
    echo "$ciel je aktuálny."
else
    cargo about generate --locked --offline -o "$ciel" tools/licencie.hbs
    echo "Vygenerovaný $ciel."
fi
