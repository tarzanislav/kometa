#!/usr/bin/env python3
"""Skúška príkazu `kometa prepis` od videa po .srt – bez modelov a bez internetu.

Zvuk je vymyslený (tóny na miestach slov), „modely“ sú súbory s vopred danými slovami, ktoré číta
pomocník zostavený s vlastnosťou `falosny`:

    cargo build -p kometa-jadro --features skusky && cargo build -p kometa-rec --features falosny
    python3 tests/test_rec.py [priečinok s programami]

Potrebuje ffmpeg a ffprobe (KOMETA_FFMPEG alebo PATH).
"""

import hashlib
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

KOREN = Path(__file__).resolve().parent.parent
PROGRAMY = Path(sys.argv[1] if len(sys.argv) > 1 else KOREN / "target" / "debug").resolve()
EXE = ".exe" if os.name == "nt" else ""
FF = os.environ.get("KOMETA_FFMPEG") or shutil.which("ffmpeg")
DIR = Path(tempfile.mkdtemp(prefix="kometa_rec_"))
ZLE = []

CASOVY = {"cs": "parakeet-ultra-Q8_0.gguf", "sk": "parakeet-tdt-0.6b-v3-sk-Q8_0.gguf"}
TRETI = "whisper-large-v3-Q8_0.gguf"
HLAVNY = {"cs": "canary-1b-v2-Q8_0.gguf", "sk": "whisper-large-v3-sk-Q8_0.gguf"}

IDS = {"parakeet-ultra": CASOVY["cs"], "canary": HLAVNY["cs"], "whisper-large-v3": TRETI, "parakeet-sk": CASOVY["sk"],
       "whisper-sk": HLAVNY["sk"]}


def ok(co, podmienka, detail=""):
    print(("  ok      " if podmienka else "  ZLYHALO ") + co + ("" if podmienka else f": {detail}"), flush=True)
    if not podmienka:
        ZLE.append(co)


def ffmpeg(*a):
    subprocess.run([FF, "-hide_banner", "-loglevel", "error", "-y", *map(str, a)], check=True)


# ---------------------------------------------------------------------------------------------
# Slová a zvuk: každé slovo je tón presne v čase slova
# ---------------------------------------------------------------------------------------------

def slova(vety, zaciatok=1000):
    """[(text, pauza za vetou)] → [[od, do, slovo]] a začiatky viet."""
    out, zac, t = [], [], zaciatok
    for text, pauza in vety:
        zac.append(t)
        for s in text.split():
            out.append([t, t + 260, s])
            t += 300
        t += pauza - 40
    return out, zac


def tony(w, posun=0, sila=0.5):
    """Výraz FFmpeg: tón 440 Hz v časoch slov (posunutých o `posun` ms)."""
    kedy = "+".join(f"between(t,{(a - posun) / 1000},{(b - posun) / 1000})" for a, b, _ in w)
    return f"{sila}*sin(2*PI*440*t)*({kedy})"


def model(modely, meno, **k):
    (modely / meno).write_text(json.dumps({"falosny": True, **k}, ensure_ascii=False), encoding="utf-8")


def useky(w, medzera=300):
    out = []
    for a, b, _ in w:
        if out and a - 200 - out[-1][1] < medzera:
            out[-1][1] = b + 200
        else:
            out.append([max(0, a - 200), b + 200])
    return out


class Priprava:
    """Priečinok s modelmi a nastaveniami pre jednu skúšku."""

    def __init__(self, meno, jazyk, w, hlavny=None, casovy=None, vad=None):
        self.dir = DIR / meno
        self.modely = self.dir / "modely"
        self.domov = self.dir / "domov"
        self.modely.mkdir(parents=True)
        self.domov.mkdir()
        self.jazyk = jazyk
        # časový model má časy nepresné (ako Parakeet) – spresniť ich musí Kometa podľa zvuku
        rozladene = [[a + 120, b + 30, s] for a, b, s in w]
        model(self.modely, CASOVY[jazyk], slova=rozladene, **(casovy or {}))
        model(self.modely, HLAVNY[jazyk], slova=w, bez_casov=True, **(hlavny or {}))
        if jazyk == "cs":
            model(self.modely, TRETI, slova=w, bez_casov=True)
        model(self.dir, "vad.json", useky=vad or useky(w))

    def katalog(self):
        """Súčty „modelov“ – Kometa iný súbor než z katalógu neotvorí."""
        k = {i: p for i, p in IDS.items() if (self.modely / p).is_file()}
        out = {i: {"url": "http://127.0.0.1:1/x", "bajty": (self.modely / p).stat().st_size,
                   "sha256": hashlib.sha256((self.modely / p).read_bytes()).hexdigest()} for i, p in k.items()}
        (self.dir / "katalog.json").write_text(json.dumps(out), encoding="utf-8")
        return str(self.dir / "katalog.json")

    def env(self):
        return os.environ | {"KOMETA_PRIECINOK": str(self.domov), "KOMETA_FFMPEG": FF,
                             "KOMETA_REC_KATALOG": self.katalog(),
                             "KOMETA_REC": str(PROGRAMY / f"kometa-rec{EXE}"),
                             "KOMETA_REC_FALOSNY_VAD": str(self.dir / "vad.json")}

    def prikaz(self, subor, *a):
        return [str(PROGRAMY / f"kometa{EXE}"), "prepis", str(subor), "--jazyk", self.jazyk, "--models",
                str(self.modely), *map(str, a)]

    def spusti(self, subor, *a, **env):
        return subprocess.run(self.prikaz(subor, *a), env=self.env() | env, capture_output=True, text=True,
                              encoding="utf-8", timeout=120)

    def zvysky(self):
        return [str(p.relative_to(self.domov)) for p in (self.domov / "rec").rglob("*")
                if p.is_file() and p.suffix in (".raw", ".bin", ".jsonl")]


def srt(p):
    out = []
    for b in Path(p).read_text(encoding="utf-8").strip().split("\n\n"):
        r = b.split("\n")
        c = [int(h) * 3600000 + int(m) * 60000 + int(s) * 1000 + int(x)
             for h, m, s, x in re.findall(r"(\d+):(\d+):(\d+),(\d+)", r[1])]
        out.append((*c, "\n".join(r[2:])))
    return out


def slova_srt(t):
    return " ".join(x[2].replace("\n", " ") for x in t)


VETY = [("Dobrý den, vítejte u dalšího dílu našeho pořadu.", 1200), ("Dnes si ukážeme, jak správně vyměnit olej v motoru a na co si dát při tom pozor.", 900),
        ("Máš to?", 800), ("Ano – mám.", 1500), ("Nejdřív si připravte klíč, nádobu na olej a čistý hadr, protože se vám bude hodit.", 1000)]


def celok():
    print("Celý postup: posun začiatku zvuku, premenlivá snímková frekvencia, medzera v zvuku")
    w, zac = slova(VETY)
    koniec = w[-1][1] + 1500
    p = Priprava("celok", "cs", w)
    # zvuk začína až o 0,7 s neskôr než obraz, v strede mu chýba 0,4 s dát a obraz má nepravidelné snímky
    rez = (zac[3] - 600 - 700) / 1000
    v = p.dir / "Můj film (2026).mkv"
    ffmpeg("-f", "lavfi", "-i", f"testsrc=s=64x36:r=25:d={koniec / 1000}",
           "-itsoffset", 0.7, "-f", "lavfi", "-i", f"aevalsrc='{tony(w, 700)}':s=48000:d={koniec / 1000 - 0.7}",
           "-filter_complex", "[0:v]select='not(mod(n,3))+lt(random(1),0.4)'[v];"
           f"[1:a]aselect='not(between(t-0.7,{rez},{rez + 0.4}))'[z]",
           "-map", "[v]", "-map", "[z]", "-fps_mode", "vfr", "-metadata:s:a:0", "language=cze", "-c:v", "mpeg4", "-c:a", "flac", v)
    vrch = subprocess.run([FF, "-hide_banner", "-i", v, "-map", "0:a", "-f", "s16le", "-ac", "1", "-ar", "16000", "-af", "anull", "-"],
                          capture_output=True).stdout
    ok("skúšobný zvuk má dieru a posun", len(vrch) / 32 < koniec - 1000, len(vrch) / 32)
    r = p.spusti(v)
    vysledok = p.dir / "Můj film (2026).cs.srt"
    ok("príkaz skončí dobre", r.returncode == 0, r.stderr[-600:])
    if r.returncode:
        return
    ok("vypíše cestu k titulkom", r.stdout.strip() == str(vysledok), r.stdout)
    t = srt(vysledok)
    ok("nechýba ani slovo", slova_srt(t) == " ".join(x for x, _ in VETY), slova_srt(t))
    for z, (text, _) in zip(zac, VETY):
        od = next((x[0] for x in t if x[2].replace("\n", " ").startswith(text[:6])), -9999)
        ok(f"začiatok „{text[:12]}…“ sedí s videom", abs(od - z) <= 60, f"{od} namiesto {z}")
    ok("2 × 42 znakov", all(x[2].count("\n") < 2 and all(len(y) <= 42 for y in x[2].split("\n")) for x in t), t)
    ok("otázka a odpoveď po pauze sú zvlášť", any(x[2] == "Máš to?" for x in t), t)
    ok("po „se“, „v“, „na“ titulok ani riadok nekončí",
       not any(y.split()[-1].lower() in ("se", "v", "na", "a", "si") for x in t for y in x[2].split("\n")), t)
    ok("titulky sa neprekrývajú", all(x[1] <= y[0] for x, y in zip(t, t[1:])), t)
    ok("po dokončení neostal zvuk ani rozpracovaný prepis", not p.zvysky(), p.zvysky())
    ok("text prepisu nie je vo výpise", "olej" not in r.stdout + r.stderr, r.stderr)

    povodne = vysledok.read_bytes()
    r = p.spusti(v)
    ok("existujúce titulky neprepíše", r.returncode == 1 and "už existuje" in r.stderr and vysledok.read_bytes() == povodne, r.stderr)
    r = p.spusti(v, "--vystup", p.dir / "ine.srt", "--rezim", "rychly")
    ok("rýchly režim do iného súboru", r.returncode == 0 and slova_srt(srt(p.dir / "ine.srt")) == slova_srt(t), r.stderr)
    vysledok.write_text("x", encoding="utf-8")
    r = p.spusti(v, "--prepisat")
    ok("s --prepisat ich nahradí", r.returncode == 0 and vysledok.read_bytes() == povodne, r.stderr)

    # z titulkov z dabingu sa neprekladá, ani keď ich niekto premenuje
    kopia = p.dir / "original.ru.srt"
    shutil.copy(vysledok, kopia)
    r = subprocess.run([str(PROGRAMY / f"kometa{EXE}"), "preloz", str(kopia), "--do", "sk"], env=p.env(),
                       capture_output=True, text=True, encoding="utf-8", timeout=60)
    ok("IRIS ich ako zdroj odmietne", r.returncode != 0 and "prepisom dabingu" in r.stderr + r.stdout, r.stderr + r.stdout)
    r = p.spusti(v, "--vystup", p.dir / "x.srt", "--stopa", 4)
    ok("neexistujúca stopa", r.returncode == 1 and "Zvuková stopa 4" in r.stderr, r.stderr)
    # z iného jazyka sa nehádá
    r = subprocess.run([x if x != "cs" else "sk" for x in p.prikaz(v)], env=p.env(), capture_output=True, text=True, encoding="utf-8", timeout=60)
    ok("chýbajúce modely vymenuje", r.returncode == 1 and "chýbajú modely" in r.stderr and "whisper-large-v3-sk" in r.stderr, r.stderr)


def kanaly():
    print("Zvuk 5.1: reč v strednom kanáli, prázdny stredný kanál")
    w, zac = slova([("Poď sem, rýchlo!", 1500), ("Už idem, počkaj na mňa.", 1000)])
    d = (w[-1][1] + 1000) / 1000
    hluk = "0.25*sin(2*PI*97*t)+0.2*sin(2*PI*613*t)"
    for meno, stred, bok in (("stred", tony(w), hluk), ("prazdny", "0", tony(w))):
        p = Priprava(f"kanaly-{meno}", "sk", w)
        v = p.dir / "film.mkv"
        ffmpeg("-f", "lavfi", "-i", f"aevalsrc='{bok}|{bok}|{stred}|0|{bok}|{bok}':c=5.1:s=48000:d={d}",
               "-metadata:s:a:0", "language=slo", "-c:a", "flac", v)
        r = p.spusti(v)
        t = srt(p.dir / "film.sk.srt") if r.returncode == 0 else []
        ok(f"{meno}: časy podľa reči, nie podľa hudby", len(t) == 2 and all(abs(x[0] - z) <= 60 for x, z in zip(t, zac)),
           f"{t} {zac} {r.stderr[-300:]}")


def vymysly():
    print("Vymyslený a opakovaný text, nezhoda modelov")
    w, _ = slova([("Skutočná veta číslo jedna je tu.", 4000), ("Druhá veta, ktorú počul len jeden model.", 4000), ("Tretia veta na koniec.", 1000)])
    useky_reci = useky(w)
    # štvrtý úsek: VAD sa pomýlil, hlavný model si vymyslel vetu, druhý nepočul nič
    falosny = [w[-1][1] + 5000, w[-1][1] + 7000]
    a, b = useky_reci[1]
    p = Priprava("vymysly", "sk", w, vad=useky_reci + [falosny],
                 hlavny={"vymysli": [[falosny[0] - 1, falosny[1] + 1, "Ďakujem za pozornosť."],
                                     [useky_reci[0][0] - 1, useky_reci[0][1] + 1, "Áno áno áno áno áno áno áno áno"]]})
    # druhú vetu časový model nepočul vôbec
    model(p.modely, CASOVY["sk"], slova=[x for x in w if not a <= x[0] <= b])
    v = p.dir / "zvuk.flac"
    ffmpeg("-f", "lavfi", "-i", f"aevalsrc='{tony(w)}':s=16000:d={falosny[1] / 1000 + 1}", v)
    r = p.spusti(v)
    t = slova_srt(srt(p.dir / "zvuk.sk.srt")) if r.returncode == 0 else r.stderr
    ok("vymyslená veta v tichu zmizla", "pozornosť" not in t, t)
    ok("opakovanie nahradil text druhého modelu", "Áno áno" not in t and "Skutočná veta číslo jedna je tu." in t, t)
    ok("skutočná reč, ktorú druhý model nepočul, ostala", "Druhá veta, ktorú počul len jeden model." in t, t)
    ok("neisté miesta povie časom", "nie je istý (3)" in r.stderr, r.stderr)
    ok("súbor bez jazyka: upozornenie", "neuvádza jazyk" in r.stderr, r.stderr)


def hlasovanie():
    print("Čeština: tri modely hlasujú")
    w, _ = slova([("Starý motor pálil olej, tak jsme ho vyměnili za nový.", 1000)])
    p = Priprava("hlasovanie", "cs", w)
    # hlavný model počul „balil“ a vynechal „nový“, druhý aj tretí majú pravdu; „jsme“ počul inak len jeden
    zle = [[a, b, {"pálil": "balil"}.get(s, s)] for a, b, s in w if s != "nový."]
    model(p.modely, HLAVNY["cs"], slova=zle, bez_casov=True)
    model(p.modely, TRETI, slova=[[a, b, {"jsme": "sme"}.get(s, s)] for a, b, s in w], bez_casov=True)
    v = p.dir / "a.flac"
    ffmpeg("-f", "lavfi", "-i", f"aevalsrc='{tony(w)}':s=16000:d={w[-1][1] / 1000 + 1}", v)
    r = p.spusti(v)
    t = slova_srt(srt(p.dir / "a.cs.srt")) if r.returncode == 0 else r.stderr
    ok("zhoda dvoch opraví hlavný model, jeden nesúhlas nie", t == "Starý motor pálil olej, tak jsme ho vyměnili za nový.", t)
    (p.modely / TRETI).unlink()
    r = p.spusti(v, "--bez-tretieho", "--prepisat")
    t = slova_srt(srt(p.dir / "a.cs.srt"))
    ok("--bez-tretieho tretí model nepotrebuje", r.returncode == 0 and "balil" in t, r.stderr + t)


def prerusenie():
    print("Prerušenie a pokračovanie")
    vety = [(f"Toto je veta číslo {i} v dlhšom videu.", 2600) for i in range(8)]
    w, _ = slova(vety)
    p = Priprava("prerusenie", "cs", w, hlavny={"spomal_ms": 400})
    v = p.dir / "film.mka"
    ffmpeg("-f", "lavfi", "-i", f"aevalsrc='{tony(w)}':s=16000:d={w[-1][1] / 1000 + 1}", "-metadata:s:a:0", "language=ces", "-c:a", "flac", v)
    nove = {"creationflags": subprocess.CREATE_NEW_PROCESS_GROUP} if os.name == "nt" else {}
    x = subprocess.Popen(p.prikaz(v), env=p.env(), stdout=subprocess.PIPE, stderr=subprocess.PIPE, **nove)
    praca = p.domov / "rec" / "praca"

    def hotovych():
        return sum(len([r for r in f.read_text(encoding="utf-8").splitlines() if r]) for f in praca.rglob("canary*.jsonl"))
    for _ in range(400):
        if hotovych() >= 2 or x.poll() is not None:
            break
        time.sleep(0.05)
    if os.name == "nt":
        x.kill()  # Ctrl+C sa vo Windows skúške poslať nedá – tvrdé ukončenie je horší prípad
    else:
        x.send_signal(signal.SIGINT)
    err = x.communicate(timeout=30)[1].decode("utf-8", "replace")
    stihlo = hotovych()
    ok("prerušené v strede", 2 <= stihlo < 8, f"{stihlo} {err}")
    if os.name != "nt":
        ok("kód 130 a veta o pokračovaní", x.returncode == 130 and "pokračovať" in err, f"{x.returncode} {err}")
        ok("zvuk sa po zrušení zmazal", not list(praca.rglob("*.raw")), p.zvysky())
        ok("text nie je vo výpise", "dlhšom" not in err, err)
    ok("titulky nevznikli", not (p.dir / "film.cs.srt").exists())
    # ďalší pokus: pomocník by pri tretom okne spadol – stačí mu však dorobiť zvyšok po častiach
    model(p.modely, HLAVNY["cs"], slova=w, bez_casov=True, spomal_ms=0, padni_po=2)
    zmena = p.spusti(v)
    ok("iný model = nezačaté znova z cudzej práce, pád povie zrozumiteľne",
       zmena.returncode == 1 and "nečakane skončil" in zmena.stderr and "pamäť" in zmena.stderr, zmena.stderr)
    r = p.spusti(v)
    for _ in range(4):
        if r.returncode == 0:
            break
        r = p.spusti(v)
    t = srt(p.dir / "film.cs.srt") if r.returncode == 0 else []
    ok("po páde pokračuje po oknách až do konca", slova_srt(t) == " ".join(a for a, _ in vety), r.stderr[-500:])
    r = subprocess.run([str(PROGRAMY / f"kometa{EXE}"), "prepis", "--zahodit"], env=p.env(), capture_output=True, text=True, encoding="utf-8")
    ok("--zahodit zmaže rozpracované", r.returncode == 0 and not any(praca.iterdir()), r.stderr)


def chyby():
    print("Zrozumiteľné chyby")
    w, _ = slova([("Ahoj.", 500)])
    p = Priprava("chyby", "cs", w)
    v = p.dir / "a.flac"
    ffmpeg("-f", "lavfi", "-i", "anullsrc=r=16000:cl=mono:d=2", v)
    r = p.spusti(v, KOMETA_FFMPEG="nie")
    ok("bez FFmpeg", r.returncode == 1 and "Chýba FFmpeg" in r.stderr, r.stderr)
    model(p.dir, "vad.json", useky=[])
    r = p.spusti(v)
    ok("bez reči", r.returncode == 1 and "nenašla žiadna reč" in r.stderr and not p.zvysky(), r.stderr)
    (p.dir / "b.mkv").write_text("nie je video", encoding="utf-8")
    r = p.spusti(p.dir / "b.mkv")
    ok("poškodený súbor", r.returncode == 1 and "nedá prečítať" in r.stderr, r.stderr)
    r = p.spusti(p.dir / "nie-je.mkv")
    ok("chýbajúci súbor", r.returncode == 1 and "neexistuje" in r.stderr, r.stderr)
    e = p.env()
    with open(p.modely / HLAVNY["cs"], "ab") as f:
        f.write(b" ")
    r = subprocess.run(p.prikaz(v), env=e, capture_output=True, text=True, encoding="utf-8")
    ok("model s iným súčtom sa nepoužije ani nezmaže", r.returncode == 1 and "kontrolný súčet" in r.stderr
       and (p.modely / HLAVNY["cs"]).is_file(), r.stderr)
    sam = p.dir / "sam"
    sam.mkdir()
    shutil.copy(PROGRAMY / f"kometa{EXE}", sam)
    e = p.env()
    del e["KOMETA_REC"]
    r = subprocess.run([str(sam / f"kometa{EXE}"), *p.prikaz(v)[1:]], env=e, capture_output=True, text=True, encoding="utf-8")
    ok("chýba pomocný program", r.returncode == 1 and "pomocný program kometa-rec" in r.stderr, r.stderr)
    # vedľa Komety platí len presné meno z vydania, nie hocičo s podobným začiatkom
    verzia = json.loads(subprocess.run([str(PROGRAMY / f"kometa-rec{EXE}"), "info"], capture_output=True, text=True).stdout)["verzia"]
    system = "windows-x64.exe" if os.name == "nt" else "macos" if sys.platform == "darwin" else "linux-x86_64"
    podvrh = sam / f"kometa-rec-{verzia}-aaa{EXE}"
    shutil.copy(PROGRAMY / f"kometa-rec{EXE}", podvrh)
    r = subprocess.run([str(sam / f"kometa{EXE}"), *p.prikaz(v)[1:]], env=e, capture_output=True, text=True, encoding="utf-8")
    ok("program s podobným menom sa nespustí", "pomocný program kometa-rec" in r.stderr, r.stderr)
    podvrh.rename(sam / f"kometa-rec-{verzia}-{system}")
    r = subprocess.run([str(sam / f"kometa{EXE}"), *p.prikaz(v)[1:]], env=e, capture_output=True, text=True, encoding="utf-8")
    ok("presné meno z vydania sa nájde", "nenašla žiadna reč" in r.stderr, r.stderr)
    if os.name != "nt":
        stary = p.dir / "stary-pomocnik"
        stary.write_text('#!/bin/sh\necho \'{"chyba":[],"pojde":true,"verzia":"2.8.0","veta":""}\'\n', encoding="utf-8")
        stary.chmod(0o755)
        r = p.spusti(v, KOMETA_REC=str(stary))
        ok("pomocník z inej verzie sa odmietne", r.returncode == 1 and "inej verzie" in r.stderr and "2.8.0" in r.stderr, r.stderr)


if __name__ == "__main__":
    if not FF:
        sys.exit("Chýba ffmpeg.")
    try:
        for f in (celok, kanaly, vymysly, hlasovanie, prerusenie, chyby):
            f()
    finally:
        shutil.rmtree(DIR, ignore_errors=True)
    print(f"ZLYHALO {len(ZLE)}" if ZLE else "Všetko v poriadku.")
    sys.exit(bool(ZLE))
