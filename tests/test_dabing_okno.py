#!/usr/bin/env python3
"""Skúška titulkov z dabingu v okne (`kometa okno --bez-okna`) – bez modelov a bez internetu.

Modely, rad, pauza, reštart, zrušenie, plný disk, chránené položky, vloženie do MKV aj MP4, existujúce
stopy, nahradenie a vrátenie. „Modely“ sú súbory s vopred danými slovami pre pomocníka zostaveného
s vlastnosťou `falosny` (ako v test_rec.py):

    cargo build -p kometa-jadro --features skusky && cargo build -p kometa-rec --features falosny
    python3 tests/test_dabing_okno.py [priečinok s programami]

Potrebuje ffmpeg a ffprobe. S Playwrightom (Chromium) vyskúša aj rozhranie.
"""

import hashlib
import http.server
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request
from pathlib import Path

KOREN = Path(__file__).resolve().parent.parent
PROGRAMY = Path(sys.argv[1] if len(sys.argv) > 1 else KOREN / "target" / "debug").resolve()
EXE = ".exe" if os.name == "nt" else ""
FF = os.environ.get("KOMETA_FFMPEG") or shutil.which("ffmpeg")
FP = shutil.which("ffprobe")
D = Path(tempfile.mkdtemp(prefix="kometa_dabing_")).resolve()
ZLE = []
op = urllib.request.build_opener(urllib.request.ProxyHandler({}))

MODELY = {"canary": "canary-1b-v2-Q8_0.gguf", "parakeet-ultra": "parakeet-ultra-Q8_0.gguf",
          "whisper-large-v3": "whisper-large-v3-Q8_0.gguf"}
VETY = ["Dobrý den, vítejte u nás doma.", "Dnes opravíme starou stodolu.", "A potom půjdeme na oběd."]
TAJNE = "stodolu"


def ok(co, podmienka, detail=""):
    print(("  ok      " if podmienka else "  ZLYHALO ") + co + ("" if podmienka else f": {str(detail)[:900]}"), flush=True)
    if not podmienka:
        ZLE.append(co)


def ffmpeg(*a):
    subprocess.run([FF, "-hide_banner", "-loglevel", "error", "-nostdin", "-y", *map(str, a)], check=True, timeout=120)


def slova():
    w, t = [], 1000
    for v in VETY:
        for s in v.split():
            w.append([t, t + 260, s])
            t += 300
        t += 2800
    return w


W = slova()
DLZKA = W[-1][1] / 1000 + 1
TONY = "0.5*sin(2*PI*440*t)*(" + "+".join(f"between(t,{a / 1000},{b / 1000})" for a, b, _ in W) + ")"


def model(**k):
    return json.dumps({"falosny": True, **k}, ensure_ascii=False).encode()


def obsahy(spomal=0):
    """Obsah troch českých „modelov“."""
    return {"canary": model(slova=W, bez_casov=True, spomal_ms=spomal), "parakeet-ultra": model(slova=W),
            "whisper-large-v3": model(slova=W, bez_casov=True, treti=1)}


SERVER = {}


class Server(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_GET(self):
        d = SERVER.get(self.path)
        if d is None:
            self.send_error(404)
            return
        od = 0
        r = self.headers.get("Range")
        if r:
            a, _, b = r.split("=")[1].partition("-")
            od, do = int(a), int(b) if b else len(d) - 1
            cast = d[od:do + 1]
            self.send_response(206)
            self.send_header("Content-Range", f"bytes {od}-{od + len(cast) - 1}/{len(d)}")
        else:
            cast = d
            self.send_response(200)
        self.send_header("Accept-Ranges", "bytes")
        self.send_header("Content-Length", str(len(cast)))
        self.end_headers()
        self.wfile.write(cast)

    do_HEAD = do_GET


class Okno:
    def __init__(self, domov, **env):
        self.domov = Path(domov)
        e = os.environ | {
            "KOMETA_PRIECINOK": str(domov), "KOMETA_BEZ_TREZORU": "1", "NO_PROXY": "127.0.0.1,localhost",
            "KOMETA_POMOCNICI": "nie", "KOMETA_FFMPEG": FF, "KOMETA_REC": str(PROGRAMY / f"kometa-rec{EXE}"),
            "KOMETA_AKTUALIZACIE_ZAKLAD": BASE + "/nie", "KOMETA_YTDLP_API": BASE + "/nie", "KOMETA_DENO_API": BASE + "/nie",
            "KOMETA_REC_KATALOG": str(D / "katalog.json"), "KOMETA_REC_FALOSNY_VAD": str(D / "vad.json"), **env}
        self.p = subprocess.Popen([str(PROGRAMY / f"kometa{EXE}"), "okno", "--bez-okna"], stdout=subprocess.PIPE,
                                  text=True, encoding="utf-8", env=e)
        for _ in range(20):
            r = self.p.stdout.readline()
            if r.startswith("KOMETA_ADRESA "):
                self.url = r.split()[1]
                break
        self.base, self.kluc = self.url.split("/#t=")

    def data(self, metoda, *args, chyba=False):
        r = urllib.request.Request(f"{self.base}/api/{metoda}", data=json.dumps(list(args)).encode(),
                                   headers={"X-Kometa": self.kluc, "Content-Type": "application/json"})
        o = json.loads(op.open(r, timeout=60).read())
        if chyba:
            return "" if o.get("ok") else json.dumps(o, ensure_ascii=False)
        if not o.get("ok"):
            raise AssertionError(f"{metoda}: {o}")
        return o.get("data")

    def cakaj(self, podmienka, sekund=60):
        koniec = time.time() + sekund
        while True:
            s = self.data("stav")
            if podmienka(s) or time.time() > koniec:
                return s
            time.sleep(0.1)

    def hotovo(self, sekund=90):
        """Počká, kým v rade nič nečaká, a vráti úlohy podľa názvu súboru a jazyka."""
        s = self.cakaj(lambda s: not s["dabing"]["bezi"] and not any(u["stav"] in ("caka", "bezi") for u in s["dabing"]["ulohy"]), sekund)
        return {u["nazov"]: u for u in s["dabing"]["ulohy"]}

    def videa(self, *cesty):
        return {v["nazov"]: v for v in self.data("dabing_nacitaj", [str(c) for c in cesty])["videa"]}

    def pridaj(self, *cesty, stopa=1, **k):
        return self.data("dabing_pridat", [{"cesta": str(c), "jazyk": "cs", "stopa": stopa, **k} for c in cesty])

    def zabi(self):
        self.p.kill()
        self.p.wait(20)


def sonda(p):
    r = subprocess.run([FP, "-v", "error", "-show_streams", "-of", "json", str(p)], capture_output=True, text=True, encoding="utf-8")
    return json.loads(r.stdout or "{}").get("streams", [])


def titulky(p):
    """(jazyk, názov, predvolené, vynútené) stôp titulkov."""
    return [(x.get("tags", {}).get("language"), x.get("tags", {}).get("title") or x.get("tags", {}).get("name", ""),
             x["disposition"]["default"], x["disposition"]["forced"]) for x in sonda(p) if x["codec_type"] == "subtitle"]


def text(p, i=None):
    a = [] if i is None else ["-map", f"0:s:{i}"]
    r = subprocess.run([FF, "-hide_banner", "-loglevel", "error", "-i", str(p), *a, "-f", "srt", "-"],
                       capture_output=True, text=True, encoding="utf-8")
    # FFmpeg obalí text z MP4 značkami písma
    return " ".join(" ".join(re.sub("<[^>]*>", "", b).split("\n")[2:]) for b in r.stdout.replace("\r", "").strip().split("\n\n"))


def obraz_zvuk(p):
    """Súčet skutočných paketov obrazu a zvuku."""
    r = subprocess.run([FF, "-hide_banner", "-loglevel", "error", "-i", str(p), "-map", "0:v?", "-map", "0:a", "-c", "copy",
                        "-f", "streamhash", "-"], capture_output=True, text=True)
    return r.stdout


def sucet(p):
    return hashlib.sha256(Path(p).read_bytes()).hexdigest()


def srt(p, riadky):
    Path(p).write_text("\n".join(f"{i + 1}\n00:00:0{i},100 --> 00:00:0{i},900\n{t}\n" for i, t in enumerate(riadky)), encoding="utf-8")
    return p


def video(p, jazyky=("cze",), stopy=(), kodek_titulkov=None):
    """Video s tónmi na miestach slov; `stopy` = [(jazyk, názov, text, vlastnosti)]."""
    p = Path(p)
    p.parent.mkdir(parents=True, exist_ok=True)
    a = ["-f", "lavfi", "-i", f"testsrc=s=128x96:r=10:d={DLZKA}", "-f", "lavfi", "-i", f"aevalsrc='{TONY}':s=16000:d={DLZKA}"]
    for i, (_, _, t, _) in enumerate(stopy):
        a += ["-i", srt(D / f"vstup{i}.srt", [t, "ďalší riadok"])]
    # Opus: kodér AAC sa v novšom FFmpeg na týchto čistých tónoch zasekol (Windows, macOS)
    a += ["-map", "0:v"]
    for i, j in enumerate(jazyky):
        a += ["-map", "1:a", *([f"-metadata:s:a:{i}", f"language={j}"] if j else [])]
    for i, (j, n, _, v) in enumerate(stopy):
        a += ["-map", f"{i + 2}:s", f"-metadata:s:s:{i}", f"language={j}", f"-metadata:s:s:{i}", f"title={n}", f"-disposition:s:{i}", v or "0"]
    ffmpeg(*a, "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "libopus", *(["-c:s", "mov_text" if p.suffix == ".mp4" else "srt"] if stopy else []), p)
    return p


def priprav_domov(meno, spomal=0):
    """Nastavenia s nainštalovanými „modelmi“ a katalógom, ktorý na ne sedí."""
    m = D / meno / "rec" / "modely"
    m.mkdir(parents=True)
    for i, d in obsahy(spomal).items():
        (m / MODELY[i]).write_bytes(d)
    katalog(obsahy(spomal))
    return D / meno


def katalog(o, **zmena):
    (D / "katalog.json").write_text(json.dumps({
        i: {"url": f"{BASE}/{MODELY[i]}", "bajty": len(d), "sha256": zmena.get(i.replace("-", "_").replace(".", "_")) or hashlib.sha256(d).hexdigest()}
        for i, d in o.items()}), encoding="utf-8")


def pripraveny(o):
    return o.cakaj(lambda s: s["rec"]["jazyky"][0]["pripraveny"], 20)["rec"]


REC = "Čeština – podľa dabingu"


def modely():
    print("Modely v Nastaveniach")
    obs = obsahy()
    obs["canary"] += b" " * 300_000
    for i, d in obs.items():
        SERVER["/" + MODELY[i]] = d
    katalog(obs, whisper_large_v3="0" * 64)
    o = Okno(D / "m")
    try:
        r = o.cakaj(lambda s: not any(m["overuje"] for m in s["rec"]["modely"]), 20)["rec"]
        cs, sk = r["jazyky"]
        ok("presný režim chce tri české modely", cs["chyba"] == ["parakeet-ultra", "canary", "whisper-large-v3"] and "stiahni" in cs["prekazka"], cs)
        ok("slovenčina povie, že modely ešte nie sú zverejnené", not sk["pripraveny"] and "bude dostupná" in sk["prekazka"]
           and not any(m["zverejneny"] for m in r["modely"] if m["jazyk"] == "sk"), sk)
        ok("nezverejnený model sa nedá stiahnuť", "bude dostupná" in o.data("rec_stiahnut", sk["chyba"], chyba=True))
        ok("modely majú veľkosť, licenciu a autorov", all(m["velkost"] and m["licencia"] and m["autori"] and m["stranka"] for m in r["modely"]), r["modely"])
        v = video(D / "m.mkv")
        r = o.pridaj(v)
        ok("bez modelov sa titulky nezačnú", r["pridane"] == 0 and "Chýbajú modely" in r["chyby"][0], r)
        o.data("rec_stiahnut", cs["chyba"])
        r = o.cakaj(lambda s: not s["rec"]["bezi"], 30)["rec"]
        m = {x["id"]: x for x in r["modely"]}
        ok("stiahnuté a overené modely sú nainštalované", m["canary"]["nainstalovany"] and m["parakeet-ultra"]["nainstalovany"], m)
        ok("model so zlým súčtom sa nepoužije", not m["whisper-large-v3"]["nainstalovany"] and m["whisper-large-v3"]["chyba"], m["whisper-large-v3"])
        o.data("ulozit_nastavenia", {"rec_rezim": "rychly"})
        ok("rýchlemu režimu stačí jeden model", o.data("stav")["rec"]["jazyky"][0]["pripraveny"], o.data("stav")["rec"]["jazyky"])
        o.data("ulozit_nastavenia", {"rec_rezim": "presny"})
        # súbor, ktorý človek vloží sám: platí len so správnym súčtom
        o.data("rec_odstranit", "canary")
        ok("zmazaný model zmizol", not (D / "m/rec/modely" / MODELY["canary"]).exists())
        katalog(obs)
        for zly, ma in ((True, False), (False, True)):
            (D / "m/rec/modely" / MODELY["canary"]).write_bytes(obs["canary"][:-1] + (b"x" if zly else b" "))
            (D / "m/rec/modely" / MODELY["whisper-large-v3"]).write_bytes(obs["whisper-large-v3"])
            time.sleep(0.05)
            o.data("rec_zistit")
            r = o.cakaj(lambda s: not any(m["overuje"] for m in s["rec"]["modely"]), 20)["rec"]
            ok(f"vlastný súbor {'s iným obsahom odmietne' if zly else 'so správnym súčtom prijme'}",
               next(x for x in r["modely"] if x["id"] == "canary")["nainstalovany"] == ma
               and ("nepoužije" in r["modely"][0]["chyba"]) == zly and (D / "m/rec/modely" / MODELY["canary"]).is_file(), r["modely"][0])
        ok("všetko pripravené", o.data("stav")["rec"]["jazyky"][0]["pripraveny"])
    finally:
        o.zabi()


def vlozenie():
    print("Nájdenie videí a vloženie na mieste (MKV, MP4, existujúce stopy)")
    k = D / "kanal"
    iris = "Čeština – strojový preklad IRIS (z ruštiny)"
    video(k / "01 mkv.mkv")
    video(k / "02 mp4.mp4")
    # zvuk ruský aj český: titulky autora (SK), strojový preklad (CZ, predvolený) a vynútené
    video(k / "03 stopy.mkv", ("rus", "cze"), [("cze", iris, "strojový preklad", "default"), ("rus", "Ruština – originál", "оригинал", ""),
                                             ("cze", "Nápisy", "nápis", "forced")])
    video(k / "04 autor.mkv", ("rus", "cze"), [("slo", "Slovenčina", "od autora", "default")])
    video(k / "05 bez jazyka.mkv", ("",))
    video(k / "06 ruske.mkv", ("rus",))
    (k / "07 zle.mkv").write_bytes(b"toto nie je video")
    dts = k / "08 avi.avi"
    ffmpeg("-i", k / "01 mkv.mkv", "-map", "0", "-c:v", "mpeg4", "-c:a", "libmp3lame", dts)
    o = Okno(priprav_domov("v"))
    try:
        pripraveny(o)
        v = o.videa(k)
        ok("istý jazyk sa ponúkne", v["01 mkv.mkv"]["ponuka"] == [["cs", 1]] and v["03 stopy.mkv"]["ponuka"] == [["cs", 2]], v)
        ok("bez jazyka sa nehádá", v["05 bez jazyka.mkv"]["ponuka"] == [] and not v["05 bez jazyka.mkv"]["preskocit"]
           and len(v["05 bez jazyka.mkv"]["stopy"]) == 1, v["05 bez jazyka.mkv"])
        ok("čo sa preskočí a prečo", "nemá český ani slovenský zvuk (ruština)" in v["06 ruske.mkv"]["preskocit"] and v["07 zle.mkv"]["preskocit"], v)
        ok("titulky autora sa spoznajú", v["04 autor.mkv"]["ma_autora"] == ["sk"], v["04 autor.mkv"])
        pred = {p.name: obraz_zvuk(p) for p in k.iterdir() if p.name[:2] not in ("07",)}
        r = o.pridaj(k / "01 mkv.mkv", k / "02 mp4.mp4", k / "05 bez jazyka.mkv", k / "08 avi.avi", trvanie_ms=int(DLZKA * 1000))
        r2 = o.pridaj(k / "03 stopy.mkv", k / "04 autor.mkv", stopa=2)
        ok("zaradené", r["pridane"] == 4 and r2["pridane"] == 2, (r, r2))
        u = o.hotovo()
        ok("MKV aj MP4: titulky sú vo videu", all(u[n]["stav"] == "hotovo" for n in ("01 mkv.mkv", "02 mp4.mp4", "05 bez jazyka.mkv")), u)
        t = titulky(k / "01 mkv.mkv")
        ok("MKV: názov, jazyk; pri českom zvuku sa titulky samy nezapnú", t == [("cze", REC, 0, 0)], t)
        ok("MKV: text podľa dabingu", text(k / "01 mkv.mkv", 0) == " ".join(VETY), text(k / "01 mkv.mkv", 0))
        t = titulky(k / "02 mp4.mp4")
        ok("MP4: stopa s textom", len(t) == 1 and t[0][0] in ("cze", "ces") and text(k / "02 mp4.mp4", 0) == " ".join(VETY), (t, text(k / "02 mp4.mp4", 0)))
        t = titulky(k / "03 stopy.mkv")
        ok("existujúce stopy ostali, dabing má prednosť pred strojovým prekladom, vynútené ostali",
           sorted(t) == sorted([("cze", iris, 0, 0), ("rus", "Ruština – originál", 0, 0), ("cze", "Nápisy", 0, 1), ("cze", REC, 1, 0)]), t)
        t = titulky(k / "04 autor.mkv")
        ok("titulky autora majú prednosť pred dabingom", ("slo", "Slovenčina", 1, 0) in t and ("cze", REC, 0, 0) in t, t)
        ok("obraz a zvuk sa nezmenili ani o bajt", all(obraz_zvuk(k / n) == x for n, x in pred.items()),
           [n for n, x in pred.items() if obraz_zvuk(k / n) != x])
        vedla = u["08 avi.avi"]
        ok("AVI: video bez zmeny a .srt vedľa", vedla["stav"] == "vedla" and vedla["dovod"] and Path(vedla["vysledok"]).parent == k
           and " ".join(VETY) == text(vedla["vysledok"]), vedla)
        ok("po práci neostal prepis ani dočasné súbory", not [p for p in (D / "v/rec").rglob("*") if p.suffix in (".raw", ".srt", ".jsonl")]
           and not [p.name for p in k.iterdir() if p.name.startswith(".") or "kometa" in p.name.lower()], list(k.iterdir()))
        z = json.dumps(o.data("stav"), ensure_ascii=False) + json.dumps(o.data("init"), ensure_ascii=False)
        subory = [p for p in (D / "v").rglob("*") if p.is_file() and p.parent.name != "modely" and TAJNE.encode() in p.read_bytes()]
        ok("text titulkov nie je v stave, zázname ani v súboroch Komety", TAJNE not in z and not subory, subory)

        # text z dabingu sa nikdy nestane zdrojom prekladu ani ponukou na výmenu
        n = {x["meno"]: x for x in o.data("preklady_nacitaj", [str(k / "01 mkv.mkv"), str(k / "03 stopy.mkv"), vedla["vysledok"]])["subory"]}
        ok("IRIS: titulky z dabingu sa na preklad neponúknu",
           n["01 mkv.mkv"]["chyba"] and not any("dabingu" in t["nazov"] for x in n.values() for t in x["titulky"]), n)
        ok("IRIS: ani .srt vedľa videa", n[Path(vedla["vysledok"]).name]["chyba"], n)
        s = o.data("preklady_starsie", [str(k / "01 mkv.mkv"), str(k / "03 stopy.mkv")])["subory"]
        ok("výmena starších prekladov ich nechá", not any("dabing" in p["cim"] for x in s for p in x["preklady"]), s)

        nahradenie(o, k)
    finally:
        o.zabi()


def nahradenie(o, k):
    print("Opakované vytvorenie, vrátenie, zmenené video")
    f = k / "03 stopy.mkv"
    v = o.videa(f)[f.name]
    ok("video už titulky z dabingu má", v["ma_dabing"] == ["cs"] and not v["vratit"], v)
    pred = sucet(f)
    o.pridaj(f, stopa=2)
    u = o.hotovo()[f.name]
    u = [x for x in o.data("stav")["dabing"]["ulohy"] if x["nazov"] == f.name][-1]
    ok("bez súhlasu sa nenahradí", u["stav"] == "vedla" and sucet(f) == pred, u)
    Path(u["vysledok"]).unlink()
    # iný prepis: nové slová
    nove = [[a, b, {"stodolu.": "chalupu."}.get(s, s)] for a, b, s in W]
    obs = {i: model(slova=nove, **({} if i == "parakeet-ultra" else {"bez_casov": True}), x=i) for i in MODELY}
    for i, d in obs.items():
        (D / "v/rec/modely" / MODELY[i]).write_bytes(d)
    o.pridaj(k / "01 mkv.mkv", nahradit=True)
    u = [x for x in o.hotovo().values() if x["nazov"] == "01 mkv.mkv"][-1]
    ok("model, ktorý sa medzitým zmenil, sa neotvorí", u["stav"] == "chyba" and "kontrolný súčet" in u["dovod"], u)
    o.data("dabing_zrusit", u["id"])
    katalog(obs)
    stare = titulky(f)
    o.pridaj(f, stopa=2, nahradit=True)
    o.hotovo()
    u = [x for x in o.data("stav")["dabing"]["ulohy"] if x["nazov"] == f.name][-1]
    kde = next(i for i, t in enumerate(titulky(f)) if t[1] == REC)
    ok("so súhlasom sa nahradí len vlastná stopa", u["stav"] == "hotovo" and u["vratit"] and titulky(f) == stare and "chalupu" in text(f, kde), (u, titulky(f)))
    v = o.videa(f)[f.name]
    ok("vrátenie sa ponúkne aj po novom načítaní", v["vratit"] and v["vratit"][0][0] == "cs", v)
    o.data("dabing_vratit", v["vratit"][0][1], str(f))
    ok("predošlé titulky sú späť", "stodolu" in text(f, kde) and titulky(f) == stare and not o.videa(f)[f.name]["vratit"], text(f, kde))


def rad():
    print("Rad: pauza, pád, pokračovanie, zrušenie, skúsiť znova, chránené položky")
    k = D / "rad"
    a, b, c = (video(k / f"{x}.mkv") for x in "abc")
    SERVER["/film.mkv"] = a.read_bytes()
    domov = priprav_domov("r", spomal=700)
    o = Okno(domov)
    try:
        pripraveny(o)
        o.data("ulozit_nastavenia", {"outdir": str(k / "von")})
        o.data("pridat", BASE + "/film.mkv", "video")
        s = o.cakaj(lambda s: s["polozky"] and s["polozky"][0]["stav"] == "hotovo", 30)
        ok("video z frontu", s["polozky"] and s["polozky"][0]["stav"] == "hotovo", s["polozky"])
        film = k / "von" / s["polozky"][0]["subor"]
        o.pridaj(film, a, b, c)
        s = o.data("stav")
        ok("po jednom", sum(u["stav"] == "bezi" for u in s["dabing"]["ulohy"]) <= 1 and s["polozky"][0]["dabing"], s["dabing"])
        idp = s["polozky"][0]["id"]
        r = [o.data("vycistit_hotove"), o.data("odstranit", [idp]), o.data("vycistit_front"), o.data("zmazat_subory", None), o.data("zmazat_subory", [idp])]
        ok("hromadné čistenie a mazanie video v rade nezoberie", film.is_file() and len(o.data("stav")["polozky"]) == 1, r)
        ok("to isté video sa nezaradí dvakrát", o.pridaj(a)["pridane"] == 0)
        ok("v rade sa preskočí", "v rade" in o.videa(a)["a.mkv"]["preskocit"])
        ok("na preklad sa nevezme", o.data("preklady_nacitaj", [str(a)])["subory"][0]["chyba"])

        def okien():
            return sum(len(p.read_bytes().splitlines()) for p in (domov / "rec/praca").rglob("canary*.jsonl"))
        o.cakaj(lambda s: okien() >= 1, 30)
        o.data("dabing_pozastavit")
        s = o.cakaj(lambda s: not s["dabing"]["bezi"], 15)
        bolo = okien()
        time.sleep(1.2)
        ok("pauza zastaví prácu a hotové okná ostanú", s["dabing"]["pauza"] and bolo >= 1 and okien() == bolo, (bolo, okien()))
        o.zabi()
        o = Okno(domov)
        pripraveny(o)
        s = o.data("stav")["dabing"]
        ok("po reštarte je rad celý a stále pozastavený", s["pauza"] and [u["stav"] for u in s["ulohy"]] == ["caka"] * 4, s)
        ok("aj po reštarte je položka chránená", o.data("vycistit_hotove")["chranene"] == 1)
        o.data("dabing_pokracovat")
        o.cakaj(lambda s: s["dabing"]["bezi"] and okien() > bolo, 30)
        zaciatok = okien()
        o.zabi()
        time.sleep(1.5)
        ok("po páde Komety pomocník sám skončí", okien() == zaciatok, (zaciatok, okien()))
        o = Okno(domov)
        s = o.data("stav")["dabing"]
        ids = {u["nazov"]: u["id"] for u in s["ulohy"]}
        o.data("dabing_zrusit", ids["b.mkv"])
        pred = sucet(b)
        o.cakaj(lambda s: s["dabing"]["bezi"] == ids["c.mkv"], 60)
        o.data("dabing_zrusit", ids["c.mkv"])
        u = o.hotovo()
        ok("po páde pokračuje sám až do konca", u[film.name]["stav"] == "hotovo" and u["a.mkv"]["stav"] == "hotovo" and titulky(a) == [("cze", REC, 0, 0)], u)
        ok("zrušené (čakajúce aj bežiace): video nedotknuté", u["b.mkv"]["stav"] == u["c.mkv"]["stav"] == "zrusene" and sucet(b) == pred and not titulky(c), u)
        ok("po zrušení nič rozpracované neostalo (text ani zvuk)", not list((domov / "rec/praca").iterdir()), list((domov / "rec/praca").rglob("*")))
        ok("rad na disku je prázdny", not list((domov / "rec/rad").glob("*.json")), list((domov / "rec/rad").iterdir()))
        o.data("dabing_vycistit")
        ok("vyčistiť skončené", not o.data("stav")["dabing"]["ulohy"])
        r = o.data("vycistit_hotove")
        ok("po skončení už položka chránená nie je", r["chranene"] == 0 and film.is_file(), r)

        # pád presne medzi prepisom a vložením: hotový prepis na disku, lístok „prepisane“
        o.pridaj(b)
        o.cakaj(lambda s: okien() >= 1, 30)
        o.zabi()
        l = next((domov / "rec/rad").glob("*.json"))
        d = json.loads(l.read_text(encoding="utf-8"))
        srt(domov / "rec/rad" / f"{d['id']}.srt", ["Hotový prepis."])
        l.write_text(json.dumps(d | {"stav": "prepisane"}), encoding="utf-8")
        o = Okno(domov)
        u = o.hotovo()
        ok("hotový prepis sa po páde len vloží", u["b.mkv"]["stav"] == "hotovo" and text(b, 0).startswith("Hotový prepis."), (u, text(b, 0)))
        # pád tesne po vložení: lístok ostal, video už titulky má – druhýkrát sa nevložia
        srt(domov / "rec/rad" / f"{d['id']}.srt", ["Hotový prepis."])
        l.write_text(json.dumps(d | {"stav": "prepisane"}), encoding="utf-8")
        o.zabi()
        pred = sucet(b)
        o = Okno(domov)
        u = o.hotovo()
        ok("po páde za vložením sa nič nezdvojí", u["b.mkv"]["stav"] == "hotovo" and sucet(b) == pred, u)
        # video sa počas práce zmenilo: nechá sa tak, titulky sú vedľa
        o.pridaj(c)
        o.cakaj(lambda s: okien() >= 1, 30)
        o.data("dabing_pozastavit")
        o.cakaj(lambda s: not s["dabing"]["bezi"], 15)
        o.zabi()
        l = next((domov / "rec/rad").glob("*.json"))
        d = json.loads(l.read_text(encoding="utf-8"))
        srt(domov / "rec/rad" / f"{d['id']}.srt", ["Hotový prepis."])
        l.write_text(json.dumps(d | {"stav": "prepisane"}), encoding="utf-8")
        with open(c, "ab") as f:
            f.write(b"\0" * 8)
        pred = sucet(c)
        o = Okno(domov)
        o.data("dabing_pokracovat")
        u = o.hotovo()
        ok("zmenené video ostane tak, titulky sú vedľa", u["c.mkv"]["stav"] == "vedla" and "zmenilo" in u["c.mkv"]["dovod"] and sucet(c) == pred
           and Path(u["c.mkv"]["vysledok"]).is_file(), u)
        # iné video pod tým istým menom: titulky k nemu nepatria
        iny = k / "iny"
        iny.mkdir()
        e = video(iny / "e.mkv")
        o.pridaj(e)
        o.cakaj(lambda s: okien() >= 1, 30)
        o.zabi()
        l = next((domov / "rec/rad").glob("*.json"))
        d = json.loads(l.read_text(encoding="utf-8"))
        srt(domov / "rec/rad" / f"{d['id']}.srt", ["Hotový prepis."])
        l.write_text(json.dumps(d | {"stav": "prepisane"}), encoding="utf-8")
        ffmpeg("-f", "lavfi", "-i", "testsrc=s=128x96:r=10:d=5", "-f", "lavfi", "-i", "sine=f=900:d=5", "-metadata:s:a:0", "language=cze",
               "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "libopus", e)
        pred = sucet(e)
        o = Okno(domov)
        u = o.hotovo()["e.mkv"]
        ok("iné video s tým istým menom: nič vedľa neho, úloha zastaví s vetou", u["stav"] == "chyba" and "iné video" in u["dovod"]
           and sucet(e) == pred and [x.name for x in iny.iterdir()] == ["e.mkv"], (u, list(iny.iterdir())))
        o.data("dabing_zrusit", u["id"])
        # pri štarte: práca a prepis bez lístka preč, práca príkazu „kometa prepis“ ostane
        praca = domov / "rec/praca"
        for meno, uloha in (("okno", "nieje1"), ("prikaz", None)):
            (praca / meno).mkdir(parents=True)
            (praca / meno / "model.jsonl").write_text("text", encoding="utf-8")
            if uloha:
                (praca / meno / "uloha.txt").write_text(uloha, encoding="utf-8")
        srt(domov / "rec/rad/nieje1.srt", ["zvyšok"])
        o.zabi()
        o = Okno(domov)
        o.data("stav")
        ok("pri štarte sa uprace práca bez lístka, nie práca príkazu", [x.name for x in praca.iterdir()] == ["prikaz"]
           and not list((domov / "rec/rad").glob("*.srt")), list(praca.iterdir()))
        # chyba prepisu a skúsiť znova
        d = video(k / "d.mkv")
        (D / "vad.json").write_bytes(model(useky=[]))
        o.pridaj(d)
        u = o.hotovo()["d.mkv"]
        ok("chyba sa povie a video ostane chránené", u["stav"] == "chyba" and "žiadna reč" in u["dovod"] and "v rade" in o.videa(d)["d.mkv"]["preskocit"], u)
        vad()
        o.data("dabing_znova", u["id"])
        u = o.hotovo()["d.mkv"]
        ok("skúsiť znova", u["stav"] == "hotovo", u)
    finally:
        o.zabi()


def dve_komety():
    print("Dve Komety nad jedným priečinkom")
    k = D / "dve"
    a, b, c, d = (video(k / f"{x}.mkv") for x in "abcd")
    domov = priprav_domov("dve-domov", spomal=900)
    o1 = Okno(domov)
    o2 = None
    try:
        pripraveny(o1)
        o1.pridaj(a, b, c, d)
        o1.cakaj(lambda s: s["dabing"]["bezi"], 20)
        o2 = Okno(domov)
        u = {x["nazov"]: x for x in o2.data("stav")["dabing"]["ulohy"]}
        ok("druhá vidí rad", sorted(u) == ["a.mkv", "b.mkv", "c.mkv", "d.mkv"], u)
        pred = {x: sucet(x) for x in (b, c)}
        # zrušenie čakajúcej z druhej Komety, potom pauza a pokračovanie
        o2.data("dabing_zrusit", u["b.mkv"]["id"])
        o2.data("dabing_pozastavit")
        s = o1.cakaj(lambda s: not s["dabing"]["bezi"], 15)["dabing"]
        ok("pauza z druhej Komety zastaví prvú", s["pauza"] and not s["bezi"], s)
        o1.data("dabing_pokracovat")
        o1.cakaj(lambda s: s["dabing"]["bezi"] == u["c.mkv"]["id"], 40)
        # zrušenie práve bežiacej z druhej Komety
        o2.data("dabing_zrusit", u["c.mkv"]["id"])
        o2.data("dabing_pokracovat")
        h1 = o1.hotovo()
        ok("zrušené v druhej prvá neurobí ani neobnoví", h1["b.mkv"]["stav"] == h1["c.mkv"]["stav"] == "zrusene"
           and all(sucet(x) == y for x, y in pred.items()), h1)
        ok("ostatné sa dokončia práve raz", titulky(a) == [("cze", REC, 0, 0)] and titulky(d) == [("cze", REC, 0, 0)], (titulky(a), titulky(d)))
        h2 = o2.hotovo()
        ok("druhá hotové neopakuje a nič nenechá vedľa", not any(x["stav"] in ("caka", "bezi", "chyba", "vedla") for x in h2.values())
           and sorted(x.name for x in k.iterdir()) == ["a.mkv", "b.mkv", "c.mkv", "d.mkv"], (h2, list(k.iterdir())))
        ok("rad aj práca sú prázdne", not list((domov / "rec/rad").glob("*.json")) and not list((domov / "rec/praca").iterdir()))
    finally:
        o1.zabi()
        if o2:
            o2.zabi()


def plny_disk():
    print("Plný disk")
    if not sys.platform.startswith("linux"):
        print("  (len v Linuxe)")
        return
    m = D / "maly"
    m.mkdir()
    sudo = [] if os.geteuid() == 0 else ["sudo", "-n"]
    if subprocess.run([*sudo, "mount", "-t", "tmpfs", "-o", "size=40m,mode=777", "tmpfs", str(m)], capture_output=True).returncode:
        print("  (preskočené – malý disk sa nedá pripojiť)")
        return
    o = None
    try:
        v = D / "velke.mkv"
        ffmpeg("-f", "lavfi", "-i", f"testsrc2=s=640x480:r=25:d={DLZKA}", "-f", "lavfi", "-i", f"aevalsrc='{TONY}':s=48000:d={DLZKA}",
               "-metadata:s:a:0", "language=cze", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "320k", v)
        v = Path(shutil.copy(v, m / "film.mkv"))
        zvysok = os.statvfs(m).f_bavail * os.statvfs(m).f_frsize
        (m / "vypln.bin").write_bytes(b"x" * max(0, zvysok - 200_000))
        o = Okno(priprav_domov("p"))
        pripraveny(o)
        pred = sucet(v)
        o.pridaj(v)
        u = o.hotovo()["film.mkv"]
        ok("plný disk: video bez zmeny, prepis uložený, žiadny zvyšok", u["stav"] == "chyba" and sucet(v) == pred
           and list((D / "p/rec/rad").glob("*.srt")) and sorted(x.name for x in m.iterdir()) == ["film.mkv", "vypln.bin"], (u, list(m.iterdir())))
        (m / "vypln.bin").unlink()
        o.data("dabing_znova", u["id"])
        u = o.hotovo(10)["film.mkv"]
        ok("po uvoľnení miesta sa len vloží", u["stav"] == "hotovo" and len(titulky(v)) == 1, u)
    finally:
        if o:
            o.zabi()
        subprocess.run([*sudo, "umount", str(m)], capture_output=True)


def rozhranie():
    print("Rozhranie")
    try:
        from playwright.sync_api import sync_playwright
    except ImportError:
        print("  (preskočené – chýba Playwright)")
        return
    k = D / "ui"
    video(k / "Prvé.mkv")
    video(k / "Druhé.mkv", ("",))
    video(k / "Tretie.mkv", ("rus",))
    o = Okno(priprav_domov("u", spomal=250))
    try:
        pripraveny(o)
        with sync_playwright() as p:
            b = p.chromium.launch()
            s = b.new_page(viewport={"width": 1100, "height": 1400}, color_scheme="dark")
            chyby = []
            s.on("pageerror", lambda e: chyby.append(str(e)))
            s.goto(o.url)
            s.get_by_role("button", name="Titulky a preklad").first.click()
            s.get_by_role("radio", name="Titulky z dabingu").click()
            s.get_by_text("nie preklad").first.wait_for(timeout=5000)
            ok("UI: slovenčina povie, že ešte nie je", s.get_by_text("Slovenčina bude dostupná").count() == 1)
            s.fill("#dabing-cesta", str(k))
            s.get_by_role("button", name="Načítať").click()
            s.get_by_text("Prvé.mkv").wait_for(timeout=20000)
            ok("UI: istý výber je predvolený, neistý nie", s.get_by_label("Čeština – Prvé.mkv").input_value() == "1"
               and s.get_by_label("Čeština – Druhé.mkv").input_value() == "0" and s.get_by_text("nebude hádať").count() == 1)
            ok("UI: preskočené s dôvodom", s.get_by_text("Preskočí sa (1)").count() == 1)
            s.get_by_label("Čeština – Druhé.mkv").select_option("1")
            ok("UI: odhad času a miesta", "Potrvá to asi" in s.inner_text("body") and "voľného miesta" in s.inner_text("body"))
            if os.environ.get("KOMETA_SNIMKY"):
                s.screenshot(path=os.environ["KOMETA_SNIMKY"] + "/dabing-vyber.png", full_page=True)
            s.get_by_role("button", name="Vytvoriť titulky (2 videá)").click()
            s.get_by_text("Rad titulkov z dabingu").wait_for(timeout=5000)
            s.get_by_role("button", name="Pozastaviť").click()
            s.get_by_role("button", name="Pokračovať").click()
            if os.environ.get("KOMETA_SNIMKY"):
                time.sleep(1)
                s.screenshot(path=os.environ["KOMETA_SNIMKY"] + "/dabing-rad.png", full_page=True)
            o.hotovo()
            s.get_by_text("Hotovo – titulky sú vo videu").nth(1).wait_for(timeout=10000)
            s.get_by_role("button", name="Nastavenia").first.click()
            s.get_by_role("heading", name="Titulky z dabingu").wait_for(timeout=5000)
            ok("UI: nastavenia ukážu režimy a licencie", s.get_by_role("radio", name="Presný (odporúčané)").count() == 1
               and "CC BY 4.0" in s.inner_text("section[aria-labelledby=h-rec]") and "Kempelen Institute" in s.inner_text("section[aria-labelledby=h-rec]") and "Zatiaľ nezverejnený" in s.inner_text("section[aria-labelledby=h-rec]"))
            if os.environ.get("KOMETA_SNIMKY"):
                s.locator("section[aria-labelledby=h-rec]").screenshot(path=os.environ["KOMETA_SNIMKY"] + "/dabing-nastavenia.png")
            ok("UI: žiadna chyba v stránke", not chyby, chyby)
            b.close()
    finally:
        o.zabi()


def vad():
    u = []
    for a, b, _ in W:
        if u and a - 200 - u[-1][1] < 300:
            u[-1][1] = b + 200
        else:
            u.append([a - 200, b + 200])
    (D / "vad.json").write_bytes(model(useky=u))


if __name__ == "__main__":
    if not FF or not FP:
        sys.exit("Chýba ffmpeg alebo ffprobe.")
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Server)
    BASE = f"http://127.0.0.1:{srv.server_address[1]}"
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    vad()
    try:
        for f in (modely, vlozenie, rad, dve_komety, plny_disk, rozhranie):
            f()
    finally:
        shutil.rmtree(D, ignore_errors=True)
    print(f"ZLYHALO {len(ZLE)}" if ZLE else "Všetko v poriadku.")
    sys.exit(bool(ZLE))
