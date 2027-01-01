#!/usr/bin/env python3
"""Meranie modelov na prepis reči (titulky z dabingu) – workflow rec-meranie.yml.

  rec_meranie.py zoznam [--vyber TEXT]
      úlohy merania ako JSON pre GitHub Actions (model × jazyk × časť viet); TEXT je výraz pre meno
      úlohy, so slovom „druhe“ sa merajú druhé nahrávky viet (väčšia vzorka pre tesné výsledky)
  rec_meranie.py model --model M --ciel DIR [--nastroje DIR]
      stiahne model s pripnutou revíziou a SHA-256; modely KInIT prevedie do GGUF a int8 (Q8_0)
      nástrojmi knižnice transcribe.cpp (pripnutá revízia, priečinok --nastroje)
  rec_meranie.py meraj --model M --subor GGUF --jazyk cs --vety 0:100 --dlhy --rec PROGRAM
                       --vad MODEL --data DIR --vysledok SUBOR
      prepíše verejné vety FLEURS a dlhý zvuk s tichom, šumom a hudbou, zapíše len čísla
  rec_meranie.py prikaz --jazyk cs --rezim presny --modely DIR --vety 0:300 --dlhy --kometa PROGRAM …
      zmeria celý príkaz `kometa prepis`: text, časy a delenie titulkov
  rec_meranie.py suhrn DIR
      spojí výsledky a vypíše tabuľky (aj do súhrnu behu)

Len verejné dáta: FLEURS (Google, CC BY 4.0) a dve nahrávky gitary z Wikimedia Commons (CC0).
Prepisy ani zvuk sa neukladajú, do výsledkov idú čísla a najviac dve krátke ukážky chýb na model.
"""

import argparse
import hashlib
import json
import math
import os
import platform
import random
import re
import subprocess
import sys
import tarfile
import time
import unicodedata
import urllib.request
from pathlib import Path

HF = "https://huggingface.co/"
TRANSCRIBE = "fcdf11ce393741db1bf7a84c9d3b6d74c6684866"  # transcribe.cpp v0.6.0
FREKVENCIA = 16_000

# hotové GGUF od autorov transcribe.cpp (int8); `zdroj` = pôvodný model s revíziou, licencia podľa kariet
MODELY = {
    "canary-1b-v2": {
        "repo": "handy-computer/canary-1b-v2-gguf", "rev": "692af661b140183b60e44f55ad03c59e1e77d078",
        "subory": {"canary-1b-v2-Q8_0.gguf": "224f83d1bc487b3303b495a7d6874912fdece93de19d1a04b550829c30a5d289"},
        "zdroj": "nvidia/canary-1b-v2@d455706", "licencia": "CC BY 4.0", "jazyky": ["cs", "sk"],
    },
    "parakeet-v3": {
        "repo": "handy-computer/parakeet-tdt-0.6b-v3-gguf", "rev": "d8d8c32cb2017c57e5307767343e97870f8a7f53",
        "subory": {"parakeet-tdt-0.6b-v3-Q8_0.gguf": "5859f77944efcd8eafa23a6350731960b2b55b2203df51f319665c807d802cc7"},
        "zdroj": "nvidia/parakeet-tdt-0.6b-v3@541d1f9", "licencia": "CC BY 4.0", "jazyky": ["cs", "sk"],
    },
    "parakeet-ultra": {
        "repo": "handy-computer/parakeet-ultra-gguf", "rev": "a1539be1b849ea7463b88343e5277b373d0c4ea9",
        "subory": {"parakeet-ultra-Q8_0.gguf": "007a59761e9258779f189df396b50d12b83bb5b79e66df4b955c230d2f2a0a59"},
        "zdroj": "moondream/parakeet-ultra@73175eb", "licencia": "CC BY 4.0", "jazyky": ["cs", "sk"],
    },
    "whisper-large-v3": {
        "repo": "handy-computer/whisper-large-v3-gguf", "rev": "274ad1d1cf680b7ee53cc70f78461394cd3a344b",
        "subory": {"whisper-large-v3-Q8_0.gguf": "2fa1a5f179f8a511a53e2108db270aa4af3ce08cd976af4180e2854666bb4ba3"},
        "zdroj": "openai/whisper-large-v3@06f233f", "licencia": "Apache 2.0", "jazyky": ["cs", "sk"], "pomaly": True,
    },
    "whisper-large-v3-turbo": {
        "repo": "handy-computer/whisper-large-v3-turbo-gguf", "rev": "18ada752005f5fddef499256f9a458d0b37a203a",
        "subory": {"whisper-large-v3-turbo-Q8_0.gguf": "257aa7ec9121c22c167d5e2c49e3e76b4ba0e6e27ebc13074eba0a80f8190220"},
        "zdroj": "openai/whisper-large-v3-turbo@41f01f3", "licencia": "MIT", "jazyky": ["cs", "sk"], "pomaly": True,
    },
    "kinit-whisper-large-v3-sk": {
        "repo": "kinit/whisper-large-v3-sk", "rev": "04de6adb2e4345a42a31c915bf1477f7acc91ef7", "prevod": "whisper",
        "subory": {
            "model-00001-of-00002.safetensors": "9501fc5e78761faf61c74ba6f6047cbb186428a12eb780364042dd85875e1583",
            "model-00002-of-00002.safetensors": "79c4b406d1c75ff526907706af48525862a4665407de611271c11bccf0d17b5e",
        },
        "drobne": ["model.safetensors.index.json"],
        "zdroj": "kinit/whisper-large-v3-sk@04de6ad", "licencia": "Apache 2.0", "jazyky": ["sk"], "pomaly": True,
    },
    "kinit-whisper-large-v3-turbo-sk": {
        "repo": "kinit/whisper-large-v3-turbo-sk", "rev": "edac471a34f3ab1fe68cf71ce9d534202df6e5b6", "prevod": "whisper",
        "subory": {"model.safetensors": "006299ca226fde58fc9dbcc7271c84aaf1de521cd8e78831ca29836e1fbd2440"},
        "zdroj": "kinit/whisper-large-v3-turbo-sk@edac471", "licencia": "MIT", "jazyky": ["sk"], "pomaly": True,
    },
    "kinit-whisper-small-sk": {
        "repo": "kinit/whisper-small-sk", "rev": "004b77c4a43880c5b38db72fdc0922ae16fea4f1", "prevod": "whisper",
        "subory": {"model.safetensors": "efee939fc2fd549ed2435254412106e6424c7f7583f343eb8dc0e8b1bb383a74"},
        "zdroj": "kinit/whisper-small-sk@004b77c", "licencia": "Apache 2.0", "jazyky": ["sk"], "pomaly": True,
    },
    "kinit-parakeet-v3-sk": {
        "repo": "kinit/parakeet-tdt-0.6b-v3-sk", "rev": "cd1ee3b325b9140abcba7b83048f20ebcfffffad", "prevod": "parakeet",
        "subory": {"parakeet-tdt-0.6b-v3-sk.nemo": "56c50df86bd75cb3cb9908836af038afc53ca8c724afeaac271fa958ad7cda34"},
        "zdroj": "kinit/parakeet-tdt-0.6b-v3-sk@cd1ee3b", "licencia": "CC BY 4.0", "jazyky": ["sk"],
    },
}
# malé súbory Whispera (nastavenia a slovník) – revízia repozitára ich pripína, súčet sa len vypíše
DROBNE_WHISPER = ["config.json", "generation_config.json", "preprocessor_config.json", "tokenizer.json",
                  "tokenizer_config.json", "vocab.json", "merges.txt", "added_tokens.json", "special_tokens_map.json"]

FLEURS = HF + "datasets/google/fleurs/resolve/70bb2e84b976b7e960aa89f1c648e09c59f894dd/data/"
FLEURS_SUBORY = {
    "cs": ("cs_cz", "51f38f46c8149f98ee8c491c3e90dac092e4f3148612b1381ba0935456d4f6c4",
           "52c6278419ec578089c19183185d082b3759029adda5538c279cf06a7e460bc1"),
    "sk": ("sk_sk", "aac63b04f2cb38a76dccd74e1b82e0392bb542a363bec09a20374704085d5fc0",
           "25c24d53d789e7b18dabc01eabeb1f7e12ed6ee0e6329de5adf47cfe31d343d8"),
}
COMMONS = "https://upload.wikimedia.org/wikipedia/commons/"
HUDBA = {  # CC0 1.0
    "gitara.ogg": (COMMONS + "b/b6/Wikipedia_guitar_solo.ogg",
                   "d6ff6cafd3025db2e2215b32e3e7e6411fa08a8d2e0fca7c3353b5a4a82523a5"),
    "akordy.wav": (COMMONS + "8/89/Audio_files_of_spanish_guitar_chords_11.wav",
                   "49eb7266d251bf860f4bfdf014fa23e59dc980341b8d70f0d3f91944d6242985"),
}
# presnejšie váhy (f16) tých istých modelov – kolo1
MODELY["canary-1b-v2-f16"] = MODELY["canary-1b-v2"] | {
    "subory": {"canary-1b-v2-F16.gguf": "eadda53cd1652d65cd12ff7ac4b7dc64cba1ce9837aae0c86e4222e8db89e320"}}
MODELY["kinit-whisper-large-v3-sk-f16"] = MODELY["kinit-whisper-large-v3-sk"] | {"vahy": "F16"}
MODELY["kinit-whisper-large-v3-sk-luc5"] = MODELY["kinit-whisper-large-v3-sk"] | {"prevod": "whispercpp"}
MIMO_BEZNEHO = ("-f16", "-luc5")
VIET_SPOLU = 300  # ďalšie vety FLEURS sú v dlhom zvuku
DRUHE = 1000  # od tohto čísla: tie isté vety v druhej nahrávke (iný hlas) – väčšia vzorka pre tesné výsledky


# ---------------------------------------------------------------------------------------------
# Sťahovanie a prevod
# ---------------------------------------------------------------------------------------------

def sha256(cesta):
    h = hashlib.sha256()
    with open(cesta, "rb") as f:
        for kus in iter(lambda: f.read(1 << 22), b""):
            h.update(kus)
    return h.hexdigest()


def stiahni(url, ciel, sucet=None):
    ciel = Path(ciel)
    if not (ciel.exists() and sucet and sha256(ciel) == sucet):
        for pokus in range(1, 5):
            try:
                ziadost = urllib.request.Request(url, headers={"User-Agent": "kometa-rec-meranie"})
                with urllib.request.urlopen(ziadost, timeout=120) as o, open(ciel, "wb") as f:
                    while kus := o.read(1 << 22):
                        f.write(kus)
                break
            except OSError as e:
                print(f"{ciel.name}: {e} (pokus {pokus})", flush=True)
                if pokus == 4:
                    raise
                time.sleep(15 * pokus)
    skutocny = sha256(ciel)
    if sucet and skutocny != sucet:
        ciel.unlink()
        sys.exit(f"{ciel.name}: SHA-256 {skutocny} nesedí (čaká sa {sucet})")
    print(f"{ciel.name}: {ciel.stat().st_size} B, SHA-256 {skutocny}", flush=True)
    return ciel


def model(meno, ciel, nastroje, kometa=False):
    m = MODELY[meno]
    ciel = Path(ciel)
    ciel.mkdir(parents=True, exist_ok=True)
    zaklad = f"{HF}{m['repo']}/resolve/{m['rev']}/"
    zdroj = ciel / "zdroj"
    zdroj.mkdir(exist_ok=True)
    subory = [stiahni(zaklad + s, zdroj / s, sucet) for s, sucet in m["subory"].items()]
    hotovy = ciel / (MENA[meno] if kometa else f"{meno}-Q8_0.gguf")
    if "prevod" not in m:
        os.replace(subory[0], hotovy)
        return
    skripty = Path(nastroje) / "scripts"
    # prevodník Parakeet pozná druh modelu podľa mena priečinka výsledku
    cely = ciel / ("parakeet-tdt-0.6b-v3" if m["prevod"] == "parakeet" else "whisper") / "cely.gguf"
    cely.parent.mkdir(exist_ok=True)
    if m["prevod"] in ("whisper", "whispercpp"):
        for s in DROBNE_WHISPER + m.get("drobne", []):
            stiahni(zaklad + s, zdroj / s)
        if len(subory) > 1:  # prevodník číta len jeden súbor váh
            from safetensors.numpy import load_file, save_file
            vahy = {}
            for s in subory:
                vahy |= load_file(s)
                s.unlink()
            save_file(vahy, zdroj / "model.safetensors", {"format": "pt"})
            del vahy
            subory = [zdroj / "model.safetensors"]
        povodny = "openai/" + m["repo"].split("/")[1].removesuffix("-sk")
        prikaz = [sys.executable, skripty / "convert-whisper.py", zdroj, cely, "--repo-id", povodny]
        if m["prevod"] == "whispercpp":  # hľadanie lúčom vie len whisper.cpp, má vlastný formát
            w = Path(nastroje) / "whispercpp"
            subprocess.run([sys.executable, w / "convert-h5-to-ggml.py", zdroj, w / "openai", ciel], check=True)
            for s in subory:
                s.unlink()
            subprocess.run([w / "whisper-quantize", ciel / "ggml-model.bin", hotovy, "q8_0"], check=True)
            (ciel / "ggml-model.bin").unlink()
            return
    else:
        # prevodník má inak povolený pickle s ľubovoľným kódom – tu smú z .nemo prísť len tenzory
        p = skripty / "convert-parakeet.py"
        t = p.read_text(encoding="utf-8")
        for stare, nove in (("weights_only=False", "weights_only=True"),
                            ("load_nemo_model(model_spec, prefer_direct=prefer_direct)",
                             "load_nemo_model(model_spec, prefer_direct=True)")):
            if stare in t:
                t = t.replace(stare, nove)
            elif nove not in t:
                sys.exit(f"Prevodník Parakeet sa zmenil: chýba „{stare}“.")
        p.write_text(t, encoding="utf-8")
        prikaz = [sys.executable, p, subory[0], cely, "--repo-id", "nvidia/parakeet-tdt-0.6b-v3"]
    subprocess.run(prikaz, check=True)
    for s in subory:
        s.unlink()
    kvantovac = next(p for p in Path(nastroje).rglob("transcribe-quantize") if p.is_file())
    subprocess.run([kvantovac, cely, hotovy, "--quant", m.get("vahy", "Q8_0")], check=True)
    cely.unlink()
    print(f"{hotovy.name}: {hotovy.stat().st_size} B, SHA-256 {sha256(hotovy)}")


# ---------------------------------------------------------------------------------------------
# Texty a chybovosť
# ---------------------------------------------------------------------------------------------

def uprav(text):
    """Rovnaká úprava pre vzor aj prepis: malé písmená, bez interpunkcie, tisíce spolu."""
    t = unicodedata.normalize("NFC", text).lower()
    t = re.sub(r"(?<=\d)[\s.\u00a0\u202f](?=\d{3}(?!\d))", "", t)
    t = "".join(c if c.isalnum() else " " for c in t)
    return t.split()


def chyby(vzor, prepis):
    """(zámeny, vynechané, pridané) medzi zoznamami alebo textami."""
    from rapidfuzz.distance import Levenshtein
    o = Levenshtein.editops(vzor, prepis)
    return tuple(sum(1 for x in o if x.tag == t) for t in ("replace", "delete", "insert"))


# ---------------------------------------------------------------------------------------------
# Dáta
# ---------------------------------------------------------------------------------------------

def vzorky(cesta):
    import numpy as np
    import soundfile as sf
    x, f = sf.read(cesta, dtype="float32", always_2d=True)
    x = x.mean(axis=1)
    if f != FREKVENCIA:
        import soxr
        x = soxr.resample(x, f, FREKVENCIA)
    return np.asarray(x, dtype="float32")


def fleurs(jazyk, data, nahravka=0):
    """Vety testovacej časti: každá raz (prvá alebo ďalšia nahrávka), v pevnom náhodnom poradí."""
    data = Path(data)
    data.mkdir(parents=True, exist_ok=True)
    priecinok, sucet_tsv, sucet_tar = FLEURS_SUBORY[jazyk]
    tsv = stiahni(f"{FLEURS}{priecinok}/test.tsv", data / f"{jazyk}.tsv", sucet_tsv)
    tar = stiahni(f"{FLEURS}{priecinok}/audio/test.tar.gz", data / f"{jazyk}.tar.gz", sucet_tar)
    kam = data / jazyk
    if not kam.exists():
        with tarfile.open(tar) as t:
            t.extractall(kam, filter="data")
    vety = {}
    for r in tsv.read_text(encoding="utf-8").splitlines():
        p = r.split("\t")
        vety.setdefault(p[0], []).append((p[1], p[2]))
    zoznam = sorted(vety.items())
    random.Random(29).shuffle(zoznam)
    return [(k, kam / "test" / n[nahravka][0], n[nahravka][1]) for k, n in zoznam if len(n) > nahravka]


def uloz(x, cesta):
    import numpy as np
    (np.clip(x, -1, 1) * 32767).astype("<i2").tofile(cesta)


def hlasitost(x, ciel_db):
    import numpy as np
    return x * (10 ** (ciel_db / 20) / (float(np.sqrt(np.mean(x * x))) + 1e-9))


def hranice_reci(x):
    """Začiatok a koniec reči a vnútorné pauzy (≥ 250 ms) podľa energie, v ms."""
    import numpy as np
    n = FREKVENCIA // 100
    e = np.sqrt(np.mean(x[: len(x) // n * n].reshape(-1, n) ** 2, axis=1)) + 1e-9
    db = 20 * np.log10(e)
    rec = db > np.percentile(db, 90) - 25
    # kliknutie na začiatku nahrávky nie je reč: okraj vety je prvý a posledný úsek aspoň 150 ms s krátkymi prestávkami
    huste = np.convolve(rec, np.ones(15), "valid") >= 12
    if huste.any():
        a, b = int(np.argmax(huste)), len(huste) - 1 - int(np.argmax(huste[::-1])) + 15
        rec[:a] = rec[b:] = False
    ix = np.flatnonzero(rec)
    pauzy = [(int(a) * 10 + 10, int(b) * 10) for a, b in zip(ix, ix[1:]) if b - a >= 26]
    return int(ix[0]) * 10, int(ix[-1]) * 10 + 10, pauzy


def synteticka_hudba(sekund):
    """Basa, akordy a rytmus – bez akejkoľvek predlohy."""
    import numpy as np
    g = np.random.default_rng(29)
    t = np.arange(int(sekund * FREKVENCIA)) / FREKVENCIA
    x = np.zeros_like(t)
    for i, zaklad in enumerate([110.0, 87.31, 130.81, 98.0] * math.ceil(sekund / 8)):
        m = (t >= 2 * i) & (t < 2 * i + 2)
        tt = t[m] - 2 * i
        for nas, sila in ((1, .5), (2, .25), (2.52, .2), (3, .2), (4, .1)):
            x[m] += sila * np.sin(2 * np.pi * zaklad * nas * tt) * np.exp(-tt * .8)
    for i in range(int(sekund * 2)):
        a = int(i * FREKVENCIA / 2)
        k = g.standard_normal(1600) * np.exp(-np.arange(1600) / 250)
        x[a:a + 1600] += .5 * k[: len(x[a:a + 1600])]
    return x.astype("float32")


def dlhy_zvuk(vety, data):
    """Dlhý zvuk: čistá reč s prestávkami, ticho, šum, hudba a reč nad hudbou (10 a 5 dB)."""
    import numpy as np
    g = np.random.default_rng(29)
    hudba = [hlasitost(vzorky(stiahni(u, Path(data) / m, s)), -23) for m, (u, s) in HUDBA.items()]
    hudba.append(hlasitost(synteticka_hudba(60), -23))
    sum_ = np.cumsum(g.standard_normal(40 * FREKVENCIA))
    sum_ = hlasitost((sum_ - np.convolve(sum_, np.ones(800) / 800, "same")).astype("float32"), -38)
    kusy, zony, dlzka = [], [], 0

    def pridaj(x):
        nonlocal dlzka
        kusy.append(x.astype("float32"))
        dlzka += len(x)

    def ticho(s):
        pridaj(np.zeros(int(s * FREKVENCIA)))

    def ms():
        return dlzka * 1000 // FREKVENCIA

    def rec(meno, vyber, podklad=None, odstup=0):
        od, texty, casy, usek = ms(), [], [], []
        for _, subor, text in vyber:
            x = hlasitost(vzorky(subor), -23)
            zaciatok = ms() + sum(map(len, usek)) * 1000 // FREKVENCIA
            a, b, pauzy = hranice_reci(x)
            casy.append([zaciatok + a, zaciatok + b, [[zaciatok + p, zaciatok + q] for p, q in pauzy]])
            texty.append(text)
            usek += [x, np.zeros(int(g.uniform(.5, 2.5) * FREKVENCIA))]
        x = np.concatenate(usek)
        if podklad is not None:
            x = x + np.resize(podklad, len(x)) * 10 ** (-odstup / 20)
        pridaj(x)
        zony.append({"meno": meno, "od": od, "do": ms(), "text": " ".join(texty), "casy": casy})
        ticho(5)

    def bez_reci(meno, x):
        od = ms()
        pridaj(x)
        zony.append({"meno": meno, "od": od, "do": ms()})
        ticho(5)

    rec("čistá reč", vety[:7])
    bez_reci("ticho", np.zeros(40 * FREKVENCIA))
    bez_reci("hudba", hudba[0])
    rec("čistá reč", vety[7:14])
    bez_reci("šum", sum_)
    bez_reci("hudba", hudba[1])
    rec("reč nad hudbou 10 dB", vety[14:22], np.concatenate(hudba[:2]), 10)
    bez_reci("hudba", hudba[2])
    rec("reč nad hudbou 5 dB", vety[22:30], hudba[2], 5)
    return np.concatenate(kusy), zony


# ---------------------------------------------------------------------------------------------
# Meranie
# ---------------------------------------------------------------------------------------------

def spusti(prikaz):
    """Riadky JSON z pomocníka a jeho najvyššia pamäť v MB."""
    p = subprocess.Popen([str(x) for x in prikaz], stdout=subprocess.PIPE, text=True, encoding="utf-8")
    riadky = [json.loads(r) for r in p.stdout]
    _, stav, zdroje = os.wait4(p.pid, 0)
    p.returncode = os.waitstatus_to_exitcode(stav)
    if p.returncode:
        sys.exit(f"{prikaz[1]} skončil kódom {p.returncode}")
    return riadky, zdroje.ru_maxrss / 1024


def prepis_lucom(a, x, okna, data):
    """Whisper s hľadaním lúčom (5) cez whisper.cpp – len na porovnanie."""
    import soundfile as sf
    kam = data / "luc"
    kam.mkdir(exist_ok=True)
    prikaz = [Path(a.rec).parent / "whispercpp" / "whisper-cli", "-m", a.subor, "-l", a.jazyk, "-t", 4, "-bs", 5, "-bo", 5,
              "-nt", "-np", "-otxt"]
    for o in okna:
        w = kam / f"{o['id']}.wav"
        sf.write(w, x[o["od_ms"] * 16:o["do_ms"] * 16], FREKVENCIA, subtype="PCM_16")
        prikaz += ["-f", w]
    t = time.time()
    subprocess.run([str(y) for y in prikaz], check=True, stdout=subprocess.DEVNULL)
    ms = (time.time() - t) * 1000 / len(okna)
    r = [{"typ": "okno", **o, "text": (kam / f"{o['id']}.wav.txt").read_text(encoding="utf-8").replace("\n", " "),
          "slova": [], "vypocet_ms": ms} for o in okna]
    return {"vypocet": "CPU, whisper.cpp"}, r, 0


def spoj_okna(useky, najviac=28_000, medzera=2_000):
    out = []
    for u in useky:
        if out and u["od_ms"] - out[-1][1] <= medzera and u["do_ms"] - out[-1][0] <= najviac:
            out[-1][1] = u["do_ms"]
        else:
            out.append([u["od_ms"], u["do_ms"]])
    return [{"id": str(i), "od_ms": a, "do_ms": b} for i, (a, b) in enumerate(out)]


def presnost_casov(zony, slova):
    """Odchýlky začiatkov a koncov (ms) proti energii: okraje viet a slová po vnútorných pauzách."""
    zac, kon, po_pauze, cez, pauz = [], [], [], 0, 0
    for z in zony:
        for a, b, pauzy in z.get("casy", []) if z["meno"] == "čistá reč" else []:
            s = [w for w in slova if a - 400 <= (w["od_ms"] + w["do_ms"]) / 2 <= b + 400]
            if not s:
                continue
            zac.append(s[0]["od_ms"] - a)
            kon.append(s[-1]["do_ms"] - b)
            for p, q in pauzy:
                pauz += 1
                stred = (p + q) / 2
                cez += any(w["od_ms"] + 60 < stred < w["do_ms"] - 60 for w in s)
                po = [w["od_ms"] - q for w in s if w["od_ms"] > stred - 60]
                if po:
                    po_pauze.append(min(po, key=abs))
    return {"zaciatky": zac, "konce": kon, "po_pauze": po_pauze, "slov_cez_pauzu": cez, "pauz": pauz}


def meraj(a):
    jazyk, data = a.jazyk, Path(a.data)
    vety = fleurs(jazyk, data)
    od, do_ = map(int, a.vety.split(":"))
    vyber = vety[od:min(do_, VIET_SPOLU)]
    if od >= DRUHE:
        vyber = fleurs(jazyk, data, 1)[od - DRUHE:min(do_ - DRUHE, VIET_SPOLU)]
    import numpy as np
    zvuk, okna, n = [], [], 0
    for i, (_, subor, _) in enumerate(vyber):
        x = vzorky(subor)
        okna.append({"id": str(i), "od_ms": n * 1000 // FREKVENCIA, "do_ms": (n + len(x)) * 1000 // FREKVENCIA})
        zvuk.append(np.pad(x, (0, -len(x) % 16)))  # okná na celé milisekundy
        n += len(zvuk[-1])
    raw, zoznam = data / "zvuk.raw", data / "okna.jsonl"

    def prepis(x, okna):
        if MODELY[a.model].get("prevod") == "whispercpp":
            return prepis_lucom(a, x, okna, data)
        uloz(x, raw)
        zoznam.write_text("\n".join(map(json.dumps, okna)), encoding="utf-8")
        r, pamat = spusti([a.rec, "prepis", "--model", a.subor, "--zvuk", raw, "--jazyk", jazyk,
                           "--okna", zoznam, "--vlakna", 4])
        return r[0], r[1:], pamat

    v = {"model": a.model, "jazyk": jazyk, "od": od, "pamat_mb": 0, "velkost": Path(a.subor).stat().st_size,
         "procesor": procesor(), "vety": [], "ukazky": [], "zvuk_ms": 0, "vypocet_ms": 0, "chyb_okien": 0}
    r = []
    if vyber:
        v["hlavicka"], r, v["pamat_mb"] = prepis(np.concatenate(zvuk), okna)
        v["zvuk_ms"] = sum(o["do_ms"] - o["od_ms"] for o in okna)
        v["vypocet_ms"] = sum(x["vypocet_ms"] for x in r)
        v["chyb_okien"] = sum(x["typ"] == "chyba_okna" for x in r)
    for (_, _, text), x in zip(vyber, r, strict=True):
        vzor, prep = uprav(text), uprav(x["text"])
        c = chyby(vzor, prep)
        v["vety"].append([len(vzor), *c, len(" ".join(vzor)), sum(chyby(" ".join(vzor), " ".join(prep)))])
        if x["typ"] == "chyba_okna":
            v["ukazky"].append([99, "chyba knižnice", x["chyba"][:120]])
        elif sum(c):
            v["ukazky"].append([sum(c) / len(vzor), " ".join(vzor)[:110], " ".join(prep)[:110]])
    v["ukazky"] = sorted(v["ukazky"], reverse=True)[:2]
    if a.prepisy and vyber:
        # medzivýsledok pre spojenie modelov v súhrnnej úlohe (verejná sada); nikam sa neukladá natrvalo
        Path(a.prepisy).write_text(json.dumps({"model": a.model, "jazyk": jazyk, "od": od, "vety": [
            [t, x["text"], [[w["text"], w.get("istota")] for w in x["slova"]]]
            for (_, _, t), x in zip(vyber, r, strict=True)]}, ensure_ascii=False), encoding="utf-8")
    if a.dlhy:
        x, zony = dlhy_zvuk(vety[VIET_SPOLU:], data)
        uloz(x, raw)
        useky, _ = spusti([a.rec, "vad", "--model", a.vad, "--zvuk", raw])
        okna = spoj_okna(useky)
        v["hlavicka"], r, pamat = prepis(x, okna)
        v["pamat_mb"] = max(v["pamat_mb"], pamat)
        slova = [w for o in r for w in o["slova"]]
        d = {"okien": len(okna), "zvuk_ms": len(x) * 1000 // FREKVENCIA,
             "okna_ms": sum(o["do_ms"] - o["od_ms"] for o in okna), "vypocet_ms": sum(o["vypocet_ms"] for o in r),
             "zony": [], "casy": presnost_casov(zony, slova)}
        for z in zony:
            patri = [o for o in r if z["od"] <= (o["od_ms"] + o["do_ms"]) / 2 < z["do"] + 5000]
            prep = [w for o in patri for w in uprav(o["text"])]
            vzor = uprav(z.get("text", ""))
            d["zony"].append([z["meno"], z["do"] - z["od"], len(vzor), *chyby(vzor, prep)])
        # bez VAD: čo si model vymyslí, keď dostane ticho, šum alebo hudbu
        slepe = [{"id": z["meno"], "od_ms": t, "do_ms": min(t + 20_000, z["do"])}
                 for z in zony if "text" not in z for t in range(z["od"], z["do"] - 3000, 20_000)]
        _, r, _ = prepis(x, slepe)
        d["bez_vad"] = [[o["id"], o["do_ms"] - o["od_ms"], len(uprav(o["text"]))] for o in r]
        v["dlhy"] = d
    Path(a.vysledok).write_text(json.dumps(v, ensure_ascii=False), encoding="utf-8")
    suhrn(Path(a.vysledok).parent)


def procesor():
    try:
        return re.search(r"model name\s*:\s*(.*)", Path("/proc/cpuinfo").read_text())[1]
    except (OSError, TypeError):
        return platform.processor()


# ---------------------------------------------------------------------------------------------
# Celý príkaz `kometa prepis`
# ---------------------------------------------------------------------------------------------

# mená súborov, ktoré hľadá Kometa (jadro/src/rec/katalog.rs)
MENA = {
    "canary-1b-v2": "canary-1b-v2-Q8_0.gguf", "parakeet-ultra": "parakeet-ultra-Q8_0.gguf",
    "kinit-parakeet-v3-sk": "parakeet-tdt-0.6b-v3-sk-Q8_0.gguf",
    "kinit-whisper-large-v3-sk": "whisper-large-v3-sk-Q8_0.gguf",
    "whisper-large-v3": "whisper-large-v3-Q8_0.gguf",
}
ZOSTAVY = {
    ("cs", "presny"): ["canary-1b-v2", "parakeet-ultra", "whisper-large-v3"],
    ("cs", "presny bez tretieho"): ["canary-1b-v2", "parakeet-ultra"], ("cs", "rychly"): ["parakeet-ultra"],
    ("sk", "presny"): ["kinit-whisper-large-v3-sk", "kinit-parakeet-v3-sk"], ("sk", "rychly"): ["kinit-parakeet-v3-sk"],
}


def citaj_srt(p):
    out = []
    for b in Path(p).read_text(encoding="utf-8").strip().split("\n\n"):
        r = b.split("\n")
        c = [int(h) * 3600000 + int(m) * 60000 + int(s) * 1000 + int(x)
             for h, m, s, x in re.findall(r"(\d+):(\d+):(\d+),(\d+)", r[1])]
        out.append((*c, r[2:]))
    return out


def prikaz(a):
    """Zmeria `kometa prepis` na verejnom zvuku: vety s prestávkami a dlhý zvuk s hudbou."""
    import numpy as np
    import soundfile as sf
    data = Path(a.data)
    vety = fleurs(a.jazyk, data)
    od, do_ = map(int, a.vety.split(":"))
    vyber = fleurs(a.jazyk, data, 1)[od - DRUHE:min(do_ - DRUHE, VIET_SPOLU)] if od >= DRUHE else vety[od:do_]
    vysledok = []
    for meno in ["vety"] + (["dlhý zvuk"] if a.dlhy else []):
        if meno == "vety":
            g, kusy, zony, n = np.random.default_rng(29), [], [], 0
            for _, subor, text in vyber:
                x = hlasitost(vzorky(subor), -23)
                z, k, _ = hranice_reci(x)
                t = n * 1000 // FREKVENCIA
                zony.append({"meno": "vety", "od": t, "do": t + len(x) // 16, "text": text, "casy": [[t + z, t + k, []]]})
                kusy += [x, np.zeros(int(g.uniform(1, 2.5) * FREKVENCIA), dtype="float32")]
                n += len(kusy[-2]) + len(kusy[-1])
            x = np.concatenate(kusy)
        else:
            x, zony = dlhy_zvuk(vety[VIET_SPOLU:], data)
        wav, srt = data / "prikaz.wav", data / "prikaz.srt"
        srt.unlink(missing_ok=True)
        sf.write(wav, x, FREKVENCIA, subtype="PCM_16")
        t = time.time()
        p = subprocess.run([a.kometa, "prepis", wav, "--jazyk", a.jazyk, "--rezim", a.rezim.split()[0],
                            *(["--bez-tretieho"] if "bez" in a.rezim else []), "--models", a.modely,
                            "--vystup", srt, "--vlakna", "4"], capture_output=True, text=True, encoding="utf-8")
        cas = time.time() - t
        print("\n".join(r for r in p.stderr.splitlines() if "%" not in r), flush=True)
        if p.returncode:
            sys.exit(f"kometa prepis skončil kódom {p.returncode}")
        tit = citaj_srt(srt)
        v = {"jazyk": a.jazyk, "rezim": a.rezim, "meno": meno, "od": od, "minut": len(x) / FREKVENCIA / 60, "cas": cas,
             "procesor": procesor(), "zony": [], "zaciatky": [], "konce": [], "titulkov": len(tit), "mimo": 0,
             "dlhe": sum(len(r) > 2 or any(len(y) > 42 for y in r) for _, _, r in tit),
             "rychle": sum(len(" ".join(r)) * 1000 > 21 * (k - z) for z, k, r in tit),
             "predlozky": sum(y.split()[-1].lower() in PREDLOZKY for _, _, r in tit for y in r if y.split()),
             "riadkov": sum(len(r) for _, _, r in tit)}
        pouzite = set()
        for z in zony:
            moje = [i for i, t in enumerate(tit) if z["od"] - 400 <= (t[0] + t[1]) / 2 < z["do"] + 400]
            pouzite |= set(moje)
            vzor, prep = uprav(z.get("text", "")), uprav(" ".join(" ".join(tit[i][2]) for i in moje))
            v["zony"].append([z["meno"], len(vzor), *chyby(vzor, prep)])
            for zac, kon, _ in z.get("casy", []):
                moje = [tit[i] for i in moje if tit[i][1] > zac - 300 and tit[i][0] < kon + 300] if meno == "vety" else \
                    [t for t in tit if t[1] > zac + 200 and t[0] < kon - 200]
                if moje:
                    v["zaciatky"].append(moje[0][0] - zac)
                    v["konce"].append(moje[-1][1] - kon)
        v["mimo"] = len(tit) - len(pouzite)
        vysledok.append(v)
    Path(a.vysledok).write_text(json.dumps(vysledok, ensure_ascii=False), encoding="utf-8")
    suhrn_prikazu(Path(a.vysledok).parent)


PREDLOZKY = {"a", "i", "k", "o", "s", "u", "v", "z", "do", "na", "od", "po", "pri", "při", "pre", "pro", "za", "sa", "se", "si",
             "vo", "zo", "ku", "ke", "ve", "ze"}


def suhrn_prikazu(dir_):
    v = [x for p in sorted(Path(dir_).rglob("prikaz-*.json")) for x in json.loads(p.read_text(encoding="utf-8"))]
    r = ["### kometa prepis – celý postup", "",
         "| jazyk, režim | zvuk | min | WER % (95 %) | vynechané / pridané | s na min zvuku | začiatok titulku, stredná / 90 %, ms "
         "| skôr / neskôr o viac než 300 ms | koniec | titulkov | dlhé / rýchle | riadok končí predložkou |", "|---|---|---|---|---|---|---|---|---|---|---|---|"]
    skupiny = {}
    for x in v:
        for z in x["zony"]:
            skupiny.setdefault((x["jazyk"], x["rezim"], z[0]), []).append(z[1:])
    for (j, rezim, zona), z in sorted(skupiny.items()):
        x = [y for y in v if (y["jazyk"], y["rezim"]) == (j, rezim) and (y["meno"] == "vety") == (zona == "vety")]
        if not sum(q[0] for q in z):
            r.append(f"| {j} {rezim} | {zona} | | | – / {sum(q[3] for q in z)} |" + " |" * 7)
            continue
        a, b = rozsah(z) if len(z) > 9 else (0, 0)
        spolu = [sum(y[k] for y in x) for k in ("minut", "cas", "titulkov", "dlhe", "rychle", "predlozky", "riadkov")]
        r.append(f"| {j} {rezim} | {zona} | {spolu[0]:.0f} | **{podiel(z):.1f}**" + (f" ({a:.1f}–{b:.1f})" if b else "")
                 + f" | {sum(q[2] for q in z)} / {sum(q[3] for q in z)} | {spolu[1] / spolu[0]:.0f} "
                 f"| {odchylka([q for y in x for q in y['zaciatky']])} "
                 f"| {sum(q < -300 for y in x for q in y['zaciatky'])} / {sum(q > 300 for y in x for q in y['zaciatky'])} z {sum(len(y['zaciatky']) for y in x)} | {odchylka([q for y in x for q in y['konce']])} "
                 f"| {spolu[2]} | {spolu[3]} / {spolu[4]} | {spolu[5]} z {spolu[6]} |")
    print("\n".join(r))


# ---------------------------------------------------------------------------------------------
# Súhrn
# ---------------------------------------------------------------------------------------------

def podiel(v, cit=(1, 2, 3), men=0):
    return 100 * sum(sum(x[c] for c in cit) for x in v) / max(1, sum(x[men] for x in v))


def rozsah(v, w=None, kol=2000):
    """95 % rozsah WER (bootstrap po vetách); s `w` rozsah rozdielu v − w na tých istých vetách."""
    g = random.Random(29)
    n, out = len(v), []
    for _ in range(kol):
        ix = [g.randrange(n) for _ in range(n)]
        out.append(podiel([v[i] for i in ix]) - (podiel([w[i] for i in ix]) if w else 0))
    out.sort()
    return out[int(kol * .025)], out[int(kol * .975)]


def odchylka(x):
    x = sorted(map(abs, x))
    return f"{x[len(x) // 2]} / {x[int(len(x) * .9)]}" if x else "–"


def suhrn(dir_):
    casti = [json.loads(p.read_text(encoding="utf-8")) for p in sorted(Path(dir_).rglob("rec-*.json"))]
    r = []
    for jazyk in ("cs", "sk"):
        modely = {}
        for c in sorted((c for c in casti if c["jazyk"] == jazyk), key=lambda c: c["od"]):
            modely.setdefault(c["model"], []).append(c)
        if not modely:
            continue
        vety = {m: {c["od"] + i: v for c in cs for i, v in enumerate(c["vety"])} for m, cs in modely.items()}
        bez_viet = [m for m in modely if not vety[m]]
        poradie = sorted((m for m in modely if vety[m]), key=lambda m: podiel(vety[m].values()))
        naj = vety[poradie[0]] if poradie else {}
        r += [f"### {jazyk.upper()} – vety FLEURS", "",
              "| model | viet | WER % | 95 % rozsah | horší než prvý o | CER % | s na min zvuku | pamäť MB | int8 MB | licencia |",
              "|---|---|---|---|---|---|---|---|---|---|"]
        for m in poradie:
            cs, v = modely[m], list(vety[m].values())
            a, b = rozsah(v)
            spolocne = sorted(set(naj) & set(vety[m]))
            rozdiel = "–"
            if m != poradie[0] and spolocne:
                x, y = rozsah([vety[m][i] for i in spolocne], [naj[i] for i in spolocne])
                rozdiel = f"{x:+.1f} až {y:+.1f}"
            cas = sum(c["vypocet_ms"] for c in cs) / sum(c["zvuk_ms"] for c in cs) * 60
            r.append(f"| {m} | {len(v)} | **{podiel(v):.1f}** | {a:.1f}–{b:.1f} | {rozdiel} | {podiel(v, (5,), 4):.1f} "
                     f"| {cas:.1f} | {max(c['pamat_mb'] for c in cs):.0f} | {cs[0]['velkost'] / 1e6:.0f} | {MODELY[m]['licencia']} |")
        dlhe = [(m, c["dlhy"]) for m in poradie + bez_viet for c in modely[m] if "dlhy" in c]
        if dlhe:
            zony = list(dict.fromkeys(z[0] for z in dlhe[0][1]["zony"] if z[2]))
            r += ["", f"**{jazyk.upper()} – dlhý zvuk** ({dlhe[0][1]['zvuk_ms'] / 60000:.1f} min, okná podľa VAD; "
                  "WER % / vynechané / pridané slová)", "",
                  f"| model | {' | '.join(zony)} | slov v tichu a hudbe s VAD | bez VAD (ticho / šum / hudba) "
                  "| s na min reči | odchýlka času, stredná / 90 %, ms: začiatok vety | po pauze | koniec vety | slovo cez pauzu |",
                  "|---|" + "---|" * (len(zony) + 7)]
            for m, d in dlhe:
                bunky = []
                for z in zony:
                    x = [q[2:] for q in d["zony"] if q[0] == z]
                    bunky.append(f"{podiel(x):.1f} / {sum(q[2] for q in x)} / {sum(q[3] for q in x)}")
                vym = sum(q[5] for q in d["zony"] if not q[2])
                bez = " / ".join(str(sum(q[2] for q in d["bez_vad"] if q[0] == z)) for z in ("ticho", "šum", "hudba"))
                c = d["casy"]
                if c["zaciatky"]:
                    casy = " | ".join(odchylka(c[k]) for k in ("zaciatky", "po_pauze", "konce"))
                    casy += f" | {c['slov_cez_pauzu']} z {c['pauz']}"
                else:
                    casy = "nedáva | – | – | –"
                r.append(f"| {m} | {' | '.join(bunky)} | {vym} | {bez} | {d['vypocet_ms'] / d['okna_ms'] * 60:.1f} | {casy} |")
        r.append("")
    r += ["<details><summary>Ukážky chýb (verejná sada FLEURS) a procesory</summary>", ""]
    for c in casti:
        r.append(f"- **{c['model']} {c['jazyk']} {c['od']}+** ({c['procesor']}; {c['hlavicka']['vypocet']}; "
                 f"chyby okien {c['chyb_okien']})")
        r += [f"  - „{v}“ → „{p}“" for _, v, p in c["ukazky"]]
    r += ["", "</details>", ""]
    text = "\n".join(r)
    print(text)
    if s := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(s, "a", encoding="utf-8") as f:
            f.write(text + "\n")


def zoznam(vyber):
    """Pomalé modely po 75 vetách a dlhý zvuk zvlášť (úloha do hodiny), rýchle naraz."""
    out = []
    if vyber.startswith("kolo2"):
        for (j, rezim), m in ZOSTAVY.items():
            # druhé nahrávky: na prvých sa vyberali pravidlá
            po = 75 if rezim == "presny" else 300
            out += [{"jazyk": j, "rezim": rezim, "modely": " ".join(m), "vety": f"{DRUHE + i}:{DRUHE + i + po}",
                     "dlhy": "--dlhy" if i == 0 else "", "prevod": "".join(MODELY[x].get("prevod", "") for x in m),
                     "meno": f"prikaz-{j}-{rezim.replace(' ', '-')}-{i}"} for i in range(0, VIET_SPOLU, po)]
        # napr. kolo2-rychly: len úlohy s takým menom
        out = [u for u in out if re.search(vyber.removeprefix("kolo2").removeprefix("-"), u["meno"])]
        print(json.dumps(out))
        return
    if vyber == "kolo1":
        kusy = [(0, 300), (1000, 1300)]
        for m, j, rozsahy, po in (
            ("canary-1b-v2", "cs", kusy, 300), ("canary-1b-v2-f16", "cs", kusy[:1], 300), ("parakeet-ultra", "cs", kusy, 300),
            ("parakeet-v3", "cs", kusy, 300), ("whisper-large-v3", "cs", kusy[:1], 75),
            ("kinit-whisper-large-v3-sk", "sk", kusy, 75), ("kinit-whisper-large-v3-sk-f16", "sk", kusy[:1], 75),
            ("kinit-whisper-large-v3-sk-luc5", "sk", kusy[:1], 50), ("kinit-parakeet-v3-sk", "sk", kusy, 300),
            ("canary-1b-v2", "sk", kusy, 300),
        ):
            for a, b in rozsahy:
                out += [{"model": m, "jazyk": j, "vety": f"{i}:{i + po}", "dlhy": "", "prevod": MODELY[m].get("prevod", ""),
                         "meno": f"{m}-{j}-{i}"} for i in range(a, b, po)]
        print(json.dumps(out))
        return
    for m, x in MODELY.items():
        if m.endswith(MIMO_BEZNEHO):
            continue
        for j in x["jazyky"]:
            casti = ["0:75", "75:150", "150:225", "225:300", "dlhy"] if x.get("pomaly") else ["0:300"]
            if "druhe" in vyber:
                casti = [f"{DRUHE + i}:{DRUHE + i + 75}" for i in range(0, VIET_SPOLU, 75)]
            for c in casti:
                u = {"model": m, "jazyk": j, "vety": "0:0" if c == "dlhy" else c,
                     "dlhy": "--dlhy" if c in ("dlhy", "0:300") else "",
                     "prevod": x.get("prevod", ""), "meno": f"{m}-{j}-{c.split(':')[0]}"}
                if re.search(vyber.replace("druhe", ""), u["meno"]):
                    out.append(u)
    print(json.dumps(out))


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    s = p.add_subparsers(dest="prikaz", required=True)
    s.add_parser("zoznam").add_argument("--vyber", default="")
    q = s.add_parser("model")
    q.add_argument("--model", required=True, choices=MODELY)
    q.add_argument("--ciel", required=True)
    q.add_argument("--nastroje")
    q.add_argument("--kometa", action="store_true", help="meno súboru, aké hľadá `kometa prepis`")
    q = s.add_parser("meraj")
    q.add_argument("--model", required=True, choices=MODELY)
    q.add_argument("--jazyk", required=True, choices=FLEURS_SUBORY)
    for x in ("subor", "vety", "rec", "vad", "data", "vysledok"):
        q.add_argument(f"--{x}", required=True)
    q.add_argument("--dlhy", action="store_true")
    q.add_argument("--prepisy")
    q = s.add_parser("prikaz")
    q.add_argument("--jazyk", required=True, choices=FLEURS_SUBORY)
    for x in ("rezim", "modely", "vety", "kometa", "data", "vysledok"):
        q.add_argument(f"--{x}", required=True)
    q.add_argument("--dlhy", action="store_true")
    s.add_parser("suhrn").add_argument("dir")
    s.add_parser("suhrn-prikazu").add_argument("dir")
    a = p.parse_args()
    if a.prikaz == "zoznam":
        zoznam(a.vyber)
    elif a.prikaz == "model":
        model(a.model, a.ciel, a.nastroje, a.kometa)
    elif a.prikaz == "meraj":
        meraj(a)
    elif a.prikaz == "prikaz":
        prikaz(a)
    elif a.prikaz == "suhrn-prikazu":
        suhrn_prikazu(a.dir)
    else:
        suhrn(a.dir)


if __name__ == "__main__":
    main()
