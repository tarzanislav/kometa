#!/usr/bin/env python3
"""Zhoda prekladača Komety s IRIS 0.6.2 na skutočných modeloch (workflow preklad-zhoda.yml).

  preklad_zhoda.py stiahni --ciel DIR --iris ARCHÍV
      stiahne tri modely z vydania IRIS 0.6.2 a program IRIS pre tento systém (SHA-256 pripnuté
      nižšie) do DIR/modely a DIR/iris; čo už je stiahnuté a sedí, nesťahuje znova
  preklad_zhoda.py porovnaj --iris PROGRAM --kometa PROGRAM --modely DIR [--brana 99] [--max-pomer 1.1]
      120 vymyslených ruských viet (preklad_zhoda_vety.json) RU→CS, RU→SK, RU→EN, greedy aj lúč:
      `iris lines --no-memory --no-glossary` proti `kometa preloz`; porovná texty a časy

Brána: v každom behu aspoň --brana % rovnakých riadkov a Kometa spolu najviac --max-pomer × čas IRIS.
Tabuľka ide na výstup a do súhrnu behu (GITHUB_STEP_SUMMARY).
"""

import argparse
import hashlib
import json
import os
import stat
import subprocess
import sys
import tarfile
import time
import urllib.request
import zipfile
from pathlib import Path

VYDANIE = "https://github.com/tarzanislav/IRIS/releases/download/v0.6.2/"

MODELY = {
    "opus-mt-tc-big-zle-zlw-ru-cs-int8.iris": "ae82f7b86dd770d544471e7504dd78783477496d7ab768f9a2d5bce454f8d1be",
    "multislav-bidi-ces-slk-cs-sk-int8.iris": "229240e7884cdea6ebe66ab730cd3d49b480644cb1f41ed91b2dd04fd9105ad2",
    "opus-mt-tc-big-zle-en-ru-en-int8.iris": "5036183290ad672a86c7d81d5ce913b5aec04e00a0a9104f0ec8b22b3221790f",
}

PROGRAMY_IRIS = {
    "iris-0.6.2-linux-x64.tar.gz": "36abae344fa89a5bfe0182714dd3eb4aab2a573370f3b899e318e081610d06f8",
    "iris-0.6.2-win-x64.zip": "7770e66ac32b5de6a1746f5181cdef2c8048cf29932d99ef27638ec1ccd04543",
    "iris-0.6.2-osx-arm64.tar.gz": "5c87eb4eb42ed3030d064fdc76bc839e05a672d0dd8f6270981314866d6d626d",
    "iris-0.6.2-osx-x64.tar.gz": "28c233f573c0ca758289d39d0f3a87afabe7a93aec5979a5f2db754abed958bc",
    "iris-0.6.2-linux-arm64.tar.gz": "edd92602022ae4251575b9cb7d367b750b09e69a717d04f43f7dc37c32081252",
}

SMERY = ["cs", "sk", "en"]


def sha256(cesta):
    h = hashlib.sha256()
    with open(cesta, "rb") as f:
        for kus in iter(lambda: f.read(1 << 20), b""):
            h.update(kus)
    return h.hexdigest()


def stiahni_subor(meno, sucet, ciel):
    cesta = ciel / meno
    if cesta.exists() and sha256(cesta) == sucet:
        print(f"{meno}: už stiahnutý", flush=True)
        return cesta
    cast = cesta.with_name(meno + ".part")
    for pokus in range(1, 4):
        try:
            print(f"{meno}: sťahujem (pokus {pokus})", flush=True)
            with urllib.request.urlopen(VYDANIE + meno, timeout=120) as odpoved, open(cast, "wb") as f:
                while True:
                    kus = odpoved.read(1 << 20)
                    if not kus:
                        break
                    f.write(kus)
            break
        except OSError as e:
            print(f"{meno}: {e}", flush=True)
            if pokus == 3:
                raise
            time.sleep(10 * pokus)
    skutocny = sha256(cast)
    if skutocny != sucet:
        cast.unlink()
        sys.exit(f"{meno}: SHA-256 {skutocny} nesedí (čaká sa {sucet})")
    os.replace(cast, cesta)
    return cesta


def stiahni(argumenty):
    ciel = Path(argumenty.ciel)
    modely = ciel / "modely"
    modely.mkdir(parents=True, exist_ok=True)
    for meno, sucet in MODELY.items():
        stiahni_subor(meno, sucet, modely)
    if argumenty.iris not in PROGRAMY_IRIS:
        sys.exit(f"neznámy program IRIS {argumenty.iris} (pozná: {', '.join(PROGRAMY_IRIS)})")
    archivy = ciel / "archivy"
    archivy.mkdir(exist_ok=True)
    archiv = stiahni_subor(argumenty.iris, PROGRAMY_IRIS[argumenty.iris], archivy)
    program = ciel / "iris"
    program.mkdir(exist_ok=True)
    if archiv.name.endswith(".zip"):
        with zipfile.ZipFile(archiv) as z:
            z.extractall(program)
    else:
        with tarfile.open(archiv) as t:
            t.extractall(program, filter="data")
    for meno in ("iris", "iris.exe"):
        subor = program / meno
        if subor.exists():
            subor.chmod(subor.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
            print(f"IRIS: {subor}")
            return
    sys.exit(f"v {archiv.name} nie je program iris")


def spusti(prikaz, vstup):
    """Spustí program so vstupom JSON; stdout aj stderr číta súčasne (communicate). Vráti JSON a čas."""
    zaciatok = time.perf_counter()
    p = subprocess.run(prikaz, input=vstup, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    cas = time.perf_counter() - zaciatok
    vystup = p.stdout.decode("utf-8", "replace")
    if p.returncode != 0:
        chyby = p.stderr.decode("utf-8", "replace")[-2000:]
        sys.exit(f"{' '.join(prikaz)}: návratový kód {p.returncode}\n{vystup}\n{chyby}")
    try:
        return json.loads(vystup), cas
    except json.JSONDecodeError:
        sys.exit(f"{' '.join(prikaz)}: výstup nie je JSON:\n{vystup[:2000]}")


def porovnaj(argumenty):
    vety = json.loads(Path(argumenty.vety).read_text(encoding="utf-8"))["lines"]
    vstup = json.dumps({"lines": vety}, ensure_ascii=False).encode("utf-8")
    riadky_tabulky = []
    zlyhania = []
    spolu_iris = spolu_kometa = 0.0
    for smer in argumenty.smery.split(","):
        for druh in ("greedy", "lúč"):
            spolocne = ["--models", argumenty.modely, "--from", "ru", "--to", smer]
            if druh == "greedy":
                spolocne.append("--greedy")
            iris, cas_iris = spusti([argumenty.iris, "lines", *spolocne, "--no-memory", "--no-glossary"], vstup)
            kometa, cas_kometa = spusti([argumenty.kometa, "preloz", *spolocne], vstup)
            for nazov, j in (("IRIS", iris), ("Kometa", kometa)):
                if "error" in j or len(j.get("lines", [])) != len(vety):
                    sys.exit(f"{nazov} ru→{smer} {druh}: {json.dumps(j, ensure_ascii=False)[:2000]}")
            if iris["route"] != kometa["route"]:
                zlyhania.append(f"ru→{smer}: trasa IRIS {iris['route']}, Kometa {kometa['route']}")
            rozdielne = [
                (r, a, b) for r, a, b in zip(vety, iris["lines"], kometa["lines"]) if a != b
            ]
            zhoda = 100.0 * (len(vety) - len(rozdielne)) / len(vety)
            pomer = cas_kometa / cas_iris if cas_iris > 0 else float("inf")
            spolu_iris += cas_iris
            spolu_kometa += cas_kometa
            riadky_tabulky.append(
                f"| ru→{smer} | {druh} | {' → '.join(kometa['route'])} | {zhoda:.1f} % "
                f"| {cas_iris:.1f} s | {cas_kometa:.1f} s | {pomer:.2f}× |"
            )
            for r, a, b in rozdielne[:10]:
                print(f"  ru→{smer} {druh} sa líši:\n    RU     {r}\n    IRIS   {a}\n    Kometa {b}")
            if zhoda < argumenty.brana:
                zlyhania.append(f"ru→{smer} {druh}: zhoda {zhoda:.1f} % < {argumenty.brana} %")
            print(f"ru→{smer} {druh}: zhoda {zhoda:.1f} %, IRIS {cas_iris:.1f} s, Kometa {cas_kometa:.1f} s", flush=True)
    pomer = spolu_kometa / spolu_iris if spolu_iris > 0 else float("inf")
    tabulka = "\n".join(
        [
            f"### Preklad Komety proti IRIS 0.6.2 ({len(vety)} viet, {sys.platform})",
            "",
            "| smer | hľadanie | trasa | zhoda textov | IRIS | Kometa | Kometa / IRIS |",
            "|---|---|---|---|---|---|---|",
            *riadky_tabulky,
            f"| spolu | | | | {spolu_iris:.1f} s | {spolu_kometa:.1f} s | {pomer:.2f}× |",
            "",
        ]
    )
    print(tabulka)
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as f:
            f.write(tabulka + "\n")
    if pomer > argumenty.max_pomer:
        zlyhania.append(f"Kometa spolu {pomer:.2f}× čas IRIS (najviac {argumenty.max_pomer}×)")
    if zlyhania:
        sys.exit("ZLYHALO:\n" + "\n".join(zlyhania))
    print("OK")


def main():
    # výpisy sú po slovensky aj v konzole Windows (inak cp1252)
    for prud in (sys.stdout, sys.stderr):
        prud.reconfigure(encoding="utf-8", errors="replace")
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    prikazy = parser.add_subparsers(dest="prikaz", required=True)
    s = prikazy.add_parser("stiahni")
    s.add_argument("--ciel", required=True)
    s.add_argument("--iris", required=True, help="archív programu IRIS, napr. iris-0.6.2-linux-x64.tar.gz")
    s.set_defaults(funkcia=stiahni)
    p = prikazy.add_parser("porovnaj")
    p.add_argument("--iris", required=True)
    p.add_argument("--kometa", required=True)
    p.add_argument("--modely", required=True)
    p.add_argument("--vety", default=str(Path(__file__).with_name("preklad_zhoda_vety.json")))
    p.add_argument("--smery", default=",".join(SMERY))
    p.add_argument("--brana", type=float, default=99.0)
    p.add_argument("--max-pomer", type=float, default=1.1)
    p.set_defaults(funkcia=porovnaj)
    argumenty = parser.parse_args()
    argumenty.funkcia(argumenty)


if __name__ == "__main__":
    main()
