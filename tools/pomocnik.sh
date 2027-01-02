#!/usr/bin/env bash
# Zostaví pomocníka kometa-rec (titulky z dabingu) a pripraví ho pre Tauri (externalBin) do
# aplikacia/pomocnik/kometa-rec-<cieľ>. Balík s ním sa potom zostaví v priečinku aplikacia:
#   tauri build --config tauri.balik.conf.json
# Použitie: tools/pomocnik.sh [voľby pre cargo, napr. --features falosny]
set -euo pipefail
cd "$(dirname "$0")/.."
ciel="${CARGO_TARGET_DIR:-target}"
kam=aplikacia/pomocnik
mkdir -p "$kam"
case "$(uname -s)" in
  Darwin)
    # rovnaký najstarší systém ako v tauri.conf.json (minimumSystemVersion)
    export MACOSX_DEPLOYMENT_TARGET=11.0
    for t in aarch64-apple-darwin x86_64-apple-darwin; do
      cargo build --locked --release -p kometa-rec --target "$t" "$@"
      cp "$ciel/$t/release/kometa-rec" "$kam/kometa-rec-$t"
    done
    lipo -create -output "$kam/kometa-rec-universal-apple-darwin" \
      "$kam/kometa-rec-aarch64-apple-darwin" "$kam/kometa-rec-x86_64-apple-darwin"
    ;;
  *)
    e=""
    if [ "${OS:-}" = Windows_NT ]; then
      # knižnice Visual C++ priamo v programe – v čistom Windows nie sú a pomocník by sa nespustil
      e=.exe
      export RUSTFLAGS="${RUSTFLAGS:-} -C target-feature=+crt-static"
      TRANSCRIBE_CMAKE_ARGS="$(sed -n 's/^TRANSCRIBE_CMAKE_ARGS = "\(.*\)"/\1/p' .cargo/config.toml | tr -d '\r') -DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded"
      export TRANSCRIBE_CMAKE_ARGS
    fi
    cargo build --locked --release -p kometa-rec "$@"
    if [ -n "$e" ] && grep -aoiE '(vcruntime|msvcp|vcomp|concrt)[0-9_]*\.dll' "$ciel/release/kometa-rec.exe" | sort -u | grep .; then
      echo "::error::kometa-rec.exe potrebuje knižnice Visual C++, ktoré v čistom Windows chýbajú."; exit 1
    fi
    cp "$ciel/release/kometa-rec$e" "$kam/kometa-rec-$(rustc -vV | sed -n 's/^host: //p' | tr -d '\r')$e"
    ;;
esac
chmod +x "$kam"/*
ls -la "$kam"
