"""Skúška služby jadra v Ruste cez `kometa okno --bez-okna` – rovnaké volania, aké posiela rozhranie.

Overí: ochranu servera (kľúč, Host), nastavenia (súbor z Kometa pre Python ostane platný), front (súbor, HLS,
pauza a pokračovanie s rovnakým výsledkom, odstránenie s upratovaním, ukončenie a pokračovanie po
reštarte), skener a stránku s viacerými videami, yt-dlp (vlastnou cestou bez FFmpeg aj samotným
yt-dlp), doinštalovanie yt-dlp s kontrolou SHA-256, Webshare a Fastshare na simulovaných serveroch
a – ak je nainštalovaný Playwright – aj rozhranie v Chromiu.

    python tests/test_jadro_okno.py          (po `cargo build --release -p kometa-jadro --features skusky`)
"""
import hashlib
import http.server
import json
import math
import re
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

KOREN = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(KOREN))

EXE = KOREN / "target" / "release" / ("kometa.exe" if os.name == "nt" else "kometa")
FF, FP, YT = shutil.which("ffmpeg"), shutil.which("ffprobe"), shutil.which("yt-dlp")

# referenčný výpočet hesla Webshare (MD5-crypt, ako `openssl passwd -1`)
_ITOA64 = "./0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz"


def md5_crypt(password: str, salt: str) -> str:
    """Klasický algoritmus MD5-crypt (rovnaký ako `openssl passwd -1`)."""
    pw = password.encode("utf-8")
    salt = salt[:8]
    sb = salt.encode("ascii")
    magic = b"$1$"

    alt = hashlib.md5(pw + sb + pw).digest()
    ctx = hashlib.md5(pw + magic + sb)
    n = len(pw)
    while n > 0:
        ctx.update(alt[:min(16, n)])
        n -= 16
    n = len(pw)
    while n:
        ctx.update(b"\x00" if n & 1 else pw[:1])
        n >>= 1
    final = ctx.digest()

    for i in range(1000):
        c = hashlib.md5()
        c.update(pw if i & 1 else final)
        if i % 3:
            c.update(sb)
        if i % 7:
            c.update(pw)
        c.update(final if i & 1 else pw)
        final = c.digest()

    def to64(v: int, count: int) -> str:
        out = ""
        for _ in range(count):
            out += _ITOA64[v & 0x3F]
            v >>= 6
        return out

    f = final
    encoded = (to64((f[0] << 16) | (f[6] << 8) | f[12], 4) + to64((f[1] << 16) | (f[7] << 8) | f[13], 4)
               + to64((f[2] << 16) | (f[8] << 8) | f[14], 4) + to64((f[3] << 16) | (f[9] << 8) | f[15], 4)
               + to64((f[4] << 16) | (f[10] << 8) | f[5], 4) + to64(f[11], 2))
    return f"$1${salt}${encoded}"

D = Path(tempfile.mkdtemp(prefix="kometa_okno_"))
CHYBY: list[str] = []
BASE = ""
# falošný YouTube pre názvy videí: id → {"orig": pôvodný názov, "hl": {jazyk: názov pre hl}, "bot": overenie}
NAZVY_YT: dict = {}
# falošné stránky kanálov: cesta → {"orig": pôvodný názov, "hl": {jazyk: názov v hlavičke}}
KANALY_YT: dict = {}
VELKY = bytes((i * 7 + (i >> 9)) & 0xFF for i in range(24 << 20))
# šetrenie linky: súbor na plnej rýchlosti servera (strop určuje Kometa) a rýchlosť jedného
# spojenia falošného testovacieho servera na meranie linky
LINKA_SUBOR = VELKY + VELKY
LINKA_TEST_RYCHLOST = 1 << 20
MB = 1 << 20
FALOSNY_YTDLP = b"#!/bin/sh\necho 2099.01.01\n" + b"#" * 4096
FALOSNE_DENO = b"#!/bin/sh\necho deno 2.5.6\n"
# yt-dlp bez siete: video nedostupné (ako skutočný yt-dlp pri vymyslenom ID), verzia áno
NEDOSTUPNY_YTDLP = ("#!/bin/sh\ncase \"$*\" in *--version*) echo 2099.01.01;; "
                    "*) echo 'ERROR: [youtube] skuska00001: Video unavailable' >&2; exit 1;; esac\n")
# vydania pomocníkov na „GitHube“: verzie a Deno v ZIP (súčet vo formáte PowerShellu)
GH = {"ytdlp": "2099.01.01", "deno": "v2.5.6"}
LMS_STRANKA = """<html><head><title>Kurz fotografie | Akadémia</title></head><body>
<header><nav class="main-menu"><a href="/">Home</a><a href="/moje-bonusy">Moje bonusy</a>
<a href="/kategoria/kurzy/">Ďalšie kurzy</a><a href="/kategoria/archiv/">Archív</a></nav></header>
<main><h1>Kurz fotografie pre začiatočníkov</h1>
<iframe src="https://player.vimeo.com/video/1"></iframe>
<a class="tl" href="/portal/lms/svetlo">Pokračovať na ďalšiu časť</a>
<div class="taby"><a href="/portal/lms/prehlad">Prehľad</a><a href="/portal/lms/materialy">Materiály</a><a href="/portal/lms/ulohy">Domáce úlohy</a></div>
<h2>Materiály</h2><p><a href="/kurz/material/skratky.pdf">Klávesové skratky (PDF)</a></p></main>
<aside class="osnova">
<section><h3>I. Základy fotografie</h3><ul>
<li><a href="/portal/lms/ako-funguje">Ako funguje fotoaparát?</a> <span>23:10</span></li>
<li><a href="/portal/lms/svetlo">Svetlo a expozícia</a> <span>20 minút</span></li>
<li><a href="/portal/lms/kompozicia">Kompozícia záberu</a> <span>02:14:15</span></li></ul></section>
<section><h3>II. Prax</h3><ul>
<li><a href="/portal/lms/zorientovat">Ako sa zorientovať</a> <span>01:03:14</span></li>
<li><a href="/portal/lms/uprava">Úprava fotiek</a> <span>35:57</span></li></ul></section></aside>
<footer><a href="/o-nas">O nás</a><a href="/kontakt">Kontakt</a><a href="/subory/vop.pdf">Obchodné podmienky</a></footer>
</body></html>"""
PRIHLASENIE_STRANKA = """<html><body><form action="/portal/hotovo" method="post">
<input id="hladat" type="search" name="q"><label>E-mail <input id="email" type="text" name="email" autocomplete="username"></label>
<label>Heslo <input id="pass" type="password" name="password"></label><button>Prihlásiť</button></form></body></html>"""
SPA_STRANKA = """<html><head><title>Kurz – priebeh | Akadémia</title></head><body>
<header><nav class="menu"><a href="/">Home</a><a href="/moje-kurzy">Moje kurzy</a></nav></header>
<main><h1>Kurz varenia v praxi</h1><div id="obsah" class="lesson-content"></div></main>
<aside class="sidebar">
<h3>I. Prehľad kuchyne a jej praktické využitie</h3>
<table><tr class="riadok" data-l="0"><td><i class="icon-video"></i> Ako používať nože a dosky?</td><td>26:40</td><td>Videné</td></tr>
<tr class="riadok" data-l="1"><td><i class="icon-text"></i> Ktoré hrnce a panvice patria medzi najpoužívanejšie</td><td>20<br>minút</td></tr></table>
<h3>II. Polievky, omáčky a pokročilé techniky</h3>
<table><tr class="riadok" data-l="2"><td><i class="icon-video"></i> Ako uvariť vývar?</td><td>44:11</td></tr>
<tr class="riadok" data-l="3"><td><i class="icon-test"></i> Priebežný test</td><td>20 minút</td></tr></table>
</aside>
<footer><a href="/o-nas">O nás</a></footer>
<script>
const lekcie = [
  '<iframe src="https://player.vimeo.com/video/111?h=aa" width="640" height="360"></iframe><p>Úvod do kuchyne.</p>',
  '<h2>Hrnce a panvice</h2><p>Liatina, nerez a smalt – porovnanie.</p><p><a href="/kurz/material/skratky.pdf">Prehľad nástrojov (PDF)</a></p>',
  '<iframe src="https://player.vimeo.com/video/222?h=bb" width="640" height="360"></iframe>',
  '<h2>Priebežný test</h2><form><p>Otázka 1: Čo je vývar?</p><label><input type="radio" name="q1"> Polievkový základ</label></form>',
];
const ukaz = (i) => {
  document.getElementById('obsah').innerHTML = lekcie[i];
  document.querySelectorAll('[data-l]').forEach((r) => r.classList.toggle('active', +r.dataset.l === i));
};
document.querySelectorAll('[data-l]').forEach((r) => r.addEventListener('click', () => setTimeout(() => ukaz(+r.dataset.l), 300)));
ukaz(0);
</script></body></html>"""
MATERIAL_PDF = b"%PDF-1.4\n% material kurzu\n" + bytes(range(256)) * 40


def deno_zip() -> bytes:
    import io
    import zipfile
    b = io.BytesIO()
    with zipfile.ZipFile(b, "w") as z:
        i = zipfile.ZipInfo("deno")
        i.external_attr = 0o755 << 16
        z.writestr(i, FALOSNE_DENO)
    return b.getvalue()
WS_SUBOR = os.urandom(3 << 20)
# súbor z Datoidu bez názvu so službou: začiatok MKV, aby sa prípona dala určiť z obsahu
DT_MKV = bytes([0x1A, 0x45, 0xDF, 0xA3, 0x9F, 0x42, 0x82, 0x88]) + b"matroska" + os.urandom(200_000)
FF_ARCHIV: list[bytes] = []
ARCHIVY: dict[str, bytes] = {}
UNIKY: list[str] = []            # cookies kurzu, ktoré by odišli na cudziu doménu
TIMEDTEXT = {"en": 429}          # falošný YouTube: odpoveď na preklad do EN (429, 500, 200 alebo „prazdne“)
CESTY: list[str] = []            # požiadavky GET na server (ktorá kvalita streamu sa stiahla)
# materiály šetrného kurzu: dosť veľké, aby bolo vidieť strop rýchlosti a prestávku po nich
SETRNE = {n: os.urandom(5_500_000) for n in ("cast-1.pdf", "cast-2.pdf")}
# materiál „odkaz vo vnútri súboru“ (vymyslený zdieľaný priečinok)
ODKAZ_TXT = "Materiály kurzu (Odkaz vo vnútri súboru)\r\nhttps://zdielane.example.com/:f:/g/priecinok?e=abc\r\n".encode()
WS_SOL, WS_HESLO = "AbCd1234", "tajné heslo"
# prekladové modely na napodobenom „vydaní IRIS“: malé modely z jadro/testdata/preklad, väčší
# vymyslený súbor (pomalý server – priebeh a zrušenie) a súbor so zlým súčtom v katalógu
TESTDATA_PREKLAD = KOREN / "jadro" / "testdata" / "preklad"
MODELY_IRIS: dict[str, bytes] = {}
op = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def skontroluj(nazov, podmienka, detail=""):
    if podmienka:
        print(f"  OK  {nazov}")
    else:
        CHYBY.append(f"{nazov}: {detail}")
        print(f"  ZLYHALO  {nazov}: {str(detail)[:600]}")


class Server(http.server.SimpleHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def __init__(self, *a, **k):
        super().__init__(*a, directory=str(D / "web"), **k)

    def log_message(self, *a):
        pass

    def posli(self, kod, telo, typ="text/html; charset=utf-8", hlavicky=()):
        b = telo.encode() if isinstance(telo, str) else telo
        self.send_response(kod)
        self.send_header("Content-Type", typ)
        self.send_header("Content-Length", str(len(b)))
        for k, v in hlavicky:
            self.send_header(k, v)
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(b)

    def rozsah(self, data, pomaly=False):
        """Súbor s podporou Range; `pomaly` = ~6 MB/s, aby sa dalo pozastaviť uprostred."""
        r = self.headers.get("Range")
        zac, kon = 0, len(data) - 1
        if r and r.startswith("bytes="):
            a, _, b = r[6:].partition("-")
            zac, kon = int(a or 0), int(b) if b else len(data) - 1
            self.send_response(206)
            self.send_header("Content-Range", f"bytes {zac}-{kon}/{len(data)}")
        else:
            self.send_response(200)
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("Accept-Ranges", "bytes")
        self.send_header("Content-Length", str(kon - zac + 1))
        self.end_headers()
        try:
            for i in range(zac, kon + 1, 64 << 10):
                self.wfile.write(data[i:min(i + (64 << 10), kon + 1)])
                if pomaly:
                    time.sleep(0.01 if pomaly is True else pomaly)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def test_linky(self):
        """Falošný testovací súbor na meranie linky: každé spojenie najviac LINKA_TEST_RYCHLOST."""
        dlzka = 256 << 20
        self.send_response(200)
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("Content-Length", str(dlzka))
        self.end_headers()
        kus = b"\0" * (64 << 10)
        zaciatok, poslane = time.time(), 0
        try:
            while poslane < dlzka:
                self.wfile.write(kus)
                poslane += len(kus)
                cakaj = zaciatok + poslane / LINKA_TEST_RYCHLOST - time.time()
                if cakaj > 0:
                    time.sleep(cakaj)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def do_HEAD(self):  # noqa: N802
        self.do_GET()

    def do_GET(self):  # noqa: N802
        u = urllib.parse.urlparse(self.path)
        CESTY.append(self.path)
        if u.path == "/velky.bin":
            return self.rozsah(VELKY, pomaly=True)
        if u.path.startswith("/iris-vydanie/"):
            # napodobené vydanie IRIS: modely s Range (pokračovanie), väčší pomaly
            data = MODELY_IRIS.get(u.path.rsplit("/", 1)[1])
            if data is None:
                return self.posli(404, "")
            return self.rozsah(data, pomaly=0.04 if len(data) > (1 << 20) else False)
        if u.path == "/api/timedtext":
            # falošné titulky YouTube: rozpoznaná reč RU, preklad podľa tlang; preklad do EN odmietne
            tl = urllib.parse.parse_qs(u.query).get("tlang", ["ru"])[0]
            if tl == "en" and TIMEDTEXT["en"] == "prazdne":
                # ako YouTube bez PO tokenu: HTTP 200 bez obsahu (2.7.0 to brala ako „chýba“ bez dôvodu)
                return self.posli(200, "", "application/json")
            if tl == "en" and TIMEDTEXT["en"] != 200:
                return self.posli(TIMEDTEXT["en"], "Too Many Requests", "text/plain", [("Retry-After", "1")])
            return self.posli(200, json.dumps({"events": [
                {"tStartMs": 300, "dDurationMs": 1200, "segs": [{"utf8": f"[{tl}] prvý titulok"}]},
                {"tStartMs": 1600, "dDurationMs": 1000, "segs": [{"utf8": f"[{tl}] druhý"}]}]}), "application/json")
        if u.path == "/ws/subor.bin":
            return self.rozsah(WS_SUBOR)
        if u.path == "/linka/subor.bin":
            return self.rozsah(LINKA_SUBOR)
        if u.path == "/linka/test.bin":
            return self.test_linky()
        if u.path == "/stranka-viac":
            return self.posli(200, f"""<html><head><title>Dve videá</title></head><body>
                <video src="{BASE}/media/a.mp4"></video><video src="{BASE}/media/b.mp4"></video></body></html>""")
        if u.path.startswith("/aktualizacia/"):
            meno = u.path.rsplit("/", 1)[1]
            if meno == "latest":
                return self.posli(200, (D / "akt" / "latest.json").read_text(encoding="utf-8"), "application/json")
            f = D / "akt" / meno
            return self.posli(200, f.read_bytes(), "application/octet-stream") if f.is_file() else self.posli(404, "")
        if u.path.startswith("/mb/ws/2/discid/"):
            # falošný MusicBrainz: disk s 3 skladbami pozná, iné nie
            toc = urllib.parse.parse_qs(u.query).get("toc", [""])[0].replace(" ", "+").split("+")
            if len(toc) > 1 and toc[1] == "3":
                return self.posli(200, json.dumps(MB_ODPOVED), "application/json")
            return self.posli(404, json.dumps({"error": "Not Found"}), "application/json")
        if u.path == "/caa/release/rel-1/front-500":
            return self.posli(200, (D / "cd-obal.png").read_bytes(), "image/png")
        if u.path == "/gh/ytdlp-latest":
            return self.posli(200, json.dumps({"tag_name": GH["ytdlp"]}), "application/json")
        if u.path == "/gh/kometa-latest":
            # posledné vydanie Komety nie je novšie – nič sa nesťahuje (ako na GitHube pri aktuálnej verzii)
            return self.posli(200, json.dumps({"tag_name": "v0.0.1", "assets": []}), "application/json")
        if u.path == "/gh/deno-latest":
            return self.posli(200, json.dumps({"tag_name": GH["deno"]}), "application/json")
        if u.path == "/deno/deno-x86_64-unknown-linux-gnu.zip":
            return self.posli(200, deno_zip(), "application/zip")
        if u.path == "/deno/deno-x86_64-unknown-linux-gnu.zip.sha256sum":
            h = hashlib.sha256(deno_zip()).hexdigest().upper()
            return self.posli(200, f"\r\nAlgorithm : SHA256\r\nHash      : {h}\r\nPath      : C:\\a\\deno.zip\r\n")
        if u.path == "/vydania/SHA2-256SUMS":
            return self.posli(200, f"{hashlib.sha256(FALOSNY_YTDLP).hexdigest()}  yt-dlp_linux\n"
                              f"{'0' * 64}  yt-dlp.exe\n", "text/plain")
        if u.path == "/vydania/yt-dlp_linux":
            return self.posli(200, FALOSNY_YTDLP, "application/octet-stream")
        if u.path == "/zle-vydania/SHA2-256SUMS":
            return self.posli(200, f"{'1' * 64}  yt-dlp_linux\n", "text/plain")
        if u.path == "/zle-vydania/yt-dlp_linux":
            return self.posli(200, FALOSNY_YTDLP, "application/octet-stream")
        # Fastshare: stránka súboru rovno presmeruje na súbor (s kreditom) – s názvom v hlavičke aj bez neho
        if u.path == "/fastshare/1/nocna.obloha.cz.5.1.es.5.1.2024.1080p.mkv":
            return self.posli(302, "", hlavicky=[("Location", "/fastshare/dl/1")])
        if u.path == "/fastshare/2/druhy.film.2024.mkv":
            return self.posli(302, "", hlavicky=[("Location", "/fastshare/download.php?id=2")])
        if u.path == "/fastshare/dl/1":
            self.send_response(200)
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("Content-Disposition", 'attachment; filename="Nocna.Obloha.2024.1080p.mkv"')
            self.send_header("Content-Length", str(len(WS_SUBOR)))
            self.end_headers()
            if self.command != "HEAD":
                self.wfile.write(WS_SUBOR)
            return
        if u.path == "/fastshare/download.php":
            return self.rozsah(WS_SUBOR)
        if u.path.startswith("/datoid/"):
            q = {k: v[0] for k, v in urllib.parse.parse_qs(u.query).items()}
            m = u.path[len("/datoid/"):]
            j = lambda x: self.posli(200, json.dumps(x), "application/json")  # noqa: E731
            if m == "login":
                ok = q.get("email") == "ja@example.sk" and q.get("password") == "dt-heslo"
                return j({"success": True, "token": "dt-tok"} if ok else {"success": False})
            if m == "get-user-details":
                return j({"credits": 2048} if q.get("token") == "dt-tok" else {"error": "Bad token"})
            zamknuty = "zamknuty" in q.get("url", "")
            if zamknuty and q.get("password") != "dt-subor":
                return j({"error": "File is password protected"})
            bezmena = "bezmena" in q.get("url", "")
            if m == "get-file-details":
                if bezmena:  # služba názov nepovie
                    return j({"filesize_bytes": len(DT_MKV)})
                return j({"filename": "Datoid súbor.mkv" if not zamknuty else "Datoid zamknutý.mkv",
                          "filesize_bytes": len(WS_SUBOR)})
            if m == "get-download-link":
                if q.get("token") != "dt-tok":
                    return j({"error": "Bad token"})
                if bezmena:
                    return j({"download_link": f"{BASE}/datoid-subor/stiahni".replace("/", "\\/")})
                return j({"download_link": f"{BASE}/ws/subor.bin".replace("/", "\\/")})
        if u.path == "/datoid-subor/stiahni":
            return self.rozsah(DT_MKV)
        if u.path == "/media/Archiv.rar":
            return self.posli(200, (KOREN / "jadro/testdata/zaheslovany.rar").read_bytes(), "application/octet-stream")
        if u.path.startswith("/archivy/"):
            return self.posli(200, ARCHIVY[u.path.rsplit("/", 1)[1]], "application/octet-stream")
        if u.path == "/oembed":
            q = urllib.parse.parse_qs(u.query).get("url", [""])[0]
            vid = q.rsplit("v=", 1)[-1]
            if vid in NAZVY_YT:
                return self.posli(200, json.dumps({"title": NAZVY_YT[vid]["orig"]}), "application/json")
            return self.posli(200, json.dumps({"title": "Pieseň o kométe", "author_name": "Kanál"}), "application/json")
        if u.path in KANALY_YT:
            k = KANALY_YT[u.path]
            hl = urllib.parse.parse_qs(u.query).get("hl", [""])[0]
            t = k["orig"] if hl == "lo" else k["hl"].get(hl, k["orig"])
            data = {"metadata": {"channelMetadataRenderer": {"title": t}},
                    "header": {"pageHeaderRenderer": {"pageTitle": t}}}
            return self.posli(200, f"<html><script>var ytInitialData = {json.dumps(data)};</script></html>")
        if u.path == "/watch":
            q = urllib.parse.parse_qs(u.query)
            v = NAZVY_YT.get(q.get("v", [""])[0])
            hl = q.get("hl", [""])[0]
            if not v:
                return self.posli(404, "")
            if v.get("bot"):
                return self.posli(200, "<html>Sign in to confirm you’re not a bot</html>")
            pr = {"videoDetails": {"title": v["orig"]},
                  "microformat": {"playerMicroformatRenderer": {"title": {"simpleText": v["hl"].get(hl, v["orig"])}}}}
            return self.posli(200, f"<html><script>var ytInitialPlayerResponse = {json.dumps(pr)};var x=1;</script></html>")
        if u.path == "/verejne/odkaz.txt":
            return self.posli(200, f"Materiály (Odkaz vo vnútri súboru)\r\n{BASE}/portal/prihlasenie\r\n",
                              "text/plain; charset=utf-8")
        if u.path == "/verejne/s-ramcom":
            return self.posli(200, f'<html><body><h1>S rámom</h1><iframe src="{BASE}/verejne/odkaz.txt"></iframe></body></html>')
        if u.path == "/portal/spa/course-progress":
            return self.posli(200, SPA_STRANKA)
        if u.path.startswith("/portal/lms/"):
            return self.posli(200, LMS_STRANKA)
        if u.path == "/portal/prihlasenie":
            return self.posli(200, PRIHLASENIE_STRANKA)
        if u.path.startswith("/kurz/"):
            prihlaseny = "sid=tajne" in (self.headers.get("Cookie") or "")
            if not prihlaseny:
                return self.posli(403, "<p>Prihlás sa</p>")
            if u.path == "/kurz/material/skratky.pdf":
                return self.posli(200, MATERIAL_PDF, "application/pdf")
            if u.path == "/kurz/material/odkaz.txt":
                return self.posli(200, ODKAZ_TXT, "text/plain; charset=utf-8")
            if u.path.startswith("/kurz/subory/") and u.path.rsplit("/", 1)[1] in SETRNE:
                return self.posli(200, SETRNE[u.path.rsplit("/", 1)[1]], "application/pdf")
            if u.path == "/kurz/lekcia-1":
                return self.posli(200, f'<html><h1>Úvod</h1><video src="{BASE}/media/a.mp4"></video></html>')
            if u.path == "/kurz/lekcia-2":
                cudzi = BASE.replace("127.0.0.1", "localhost") + "/cudzie/b.mp4"
                return self.posli(200, f'<html><h1>Ďalej</h1><video src="{cudzi}"></video></html>')
        if u.path == "/cudzie/b.mp4":
            if "sid=" in (self.headers.get("Cookie") or ""):
                UNIKY.append(self.headers.get("Cookie"))
            return self.rozsah((D / "web/media/b.mp4").read_bytes())
        if u.path == "/ff-vydanie":
            return self.posli(200, json.dumps({"assets": [
                {"name": n, "browser_download_url": f"{BASE}/ff/{n}"}
                for n in ("checksums.sha256", "ffmpeg-master-latest-linux64-gpl-shared.tar.xz",
                          "ffmpeg-master-latest-linux64-gpl.tar.xz")]}), "application/json")
        if u.path == "/ff/checksums.sha256":
            return self.posli(200, f"{hashlib.sha256(FF_ARCHIV[0]).hexdigest()}  ffmpeg-master-latest-linux64-gpl.tar.xz\n",
                              "text/plain")
        if u.path == "/ff/ffmpeg-master-latest-linux64-gpl.tar.xz":
            return self.posli(200, FF_ARCHIV[0], "application/octet-stream")
        if u.path == "/fastshare/user":
            prihlaseny = "fs=ok" in (self.headers.get("Cookie") or "")
            telo = '<a href="/logout.php">x</a><table><td>12,5 GB</td></table>' if prihlaseny else "<form></form>"
            return self.posli(200, telo)
        return super().do_GET()

    def do_POST(self):  # noqa: N802
        u = urllib.parse.urlparse(self.path)
        n = int(self.headers.get("Content-Length") or 0)
        f = {k: v[0] for k, v in urllib.parse.parse_qs(self.rfile.read(n).decode()).items()}
        if u.path.startswith("/ws/api/"):
            m = u.path[8:].strip("/")
            ok = lambda x="": f"<?xml version='1.0'?><response><status>OK</status>{x}</response>"  # noqa: E731
            if m == "salt":
                return self.posli(200, ok(f"<salt>{WS_SOL}</salt>"), "text/xml")
            if m == "login":
                cakane = hashlib.sha1(md5_crypt(WS_HESLO, WS_SOL).encode()).hexdigest()
                if f.get("password") != cakane or f.get("username_or_email") != "ja":
                    return self.posli(200, "<response><status>FATAL</status><message>Bad login</message></response>",
                                      "text/xml")
                return self.posli(200, ok("<token>tok-123</token>"), "text/xml")
            if f.get("wst") != "tok-123":
                return self.posli(200, "<response><status>FATAL</status><code>BAD_TOKEN</code></response>", "text/xml")
            if m == "user_data":
                return self.posli(200, ok("<username>ja</username><vip>1</vip><vip_days>30</vip_days>"
                                          "<vip_until>2027-01-01 10:00:00</vip_until>"), "text/xml")
            if m == "file_info":
                if f.get("ident") == "zamok1":
                    return self.posli(200, ok(f"<name>Zamknutý film.mkv</name><size>{len(WS_SUBOR)}</size>"
                                              "<password>1</password>"), "text/xml")
                return self.posli(200, ok(f"<name>Film &amp; titulky.mkv</name><size>{len(WS_SUBOR)}</size>"), "text/xml")
            if m == "file_password_salt":
                return self.posli(200, ok("<salt>SoLsUbOr</salt>"), "text/xml")
            if m == "file_link":
                if f.get("ident") == "zamok1":
                    spravne = hashlib.sha1(md5_crypt("tajné heslo", "SoLsUbOr").encode()).hexdigest()
                    if f.get("password") != spravne:
                        return self.posli(200, "<response><status>FATAL</status><code>FILE_LINK_FATAL_5</code>"
                                               "<message>Bad password</message></response>", "text/xml")
                return self.posli(200, ok(f"<link>{BASE}/ws/subor.bin</link>"), "text/xml")
        if u.path == "/fastshare/sql.php":
            if f.get("login") == "ja" and f.get("heslo") == "fs-heslo":
                return self.posli(200, '<a href="/logout.php">x</a>', hlavicky=[("Set-Cookie", "fs=ok; Path=/")])
            return self.posli(200, "<p>Zlé meno</p>")
        self.posli(404, "")


class Tichy(http.server.ThreadingHTTPServer):
    daemon_threads = True

    def handle_error(self, request, client_address):
        if not isinstance(sys.exc_info()[1], (BrokenPipeError, ConnectionResetError)):
            super().handle_error(request, client_address)


class Okno:
    """Spustená `kometa okno --bez-okna` s vlastným priečinkom nastavení."""

    def __init__(self, priecinok: Path, **env):
        self.priecinok = priecinok
        self.env = env
        zaklad = dict(KOMETA_PRIECINOK=str(priecinok), KOMETA_BEZ_TREZORU="1", NO_PROXY="127.0.0.1,localhost",
                      KOMETA_POMOCNICI="nie", KOMETA_YTDLP_API=BASE + "/gh/ytdlp-latest",
                      KOMETA_DENO_API=BASE + "/gh/deno-latest", KOMETA_DENO_ZAKLAD=BASE + "/deno",
                      KOMETA_WEBSHARE_ZAKLAD=BASE + "/ws/api", KOMETA_FASTSHARE_ZAKLAD=BASE + "/fastshare",
                      KOMETA_DATOID_ZAKLAD=BASE + "/datoid", KOMETA_YOUTUBE_ZAKLAD=BASE,
                      # nikdy nie skutočné služby: kontrola aktualizácií, prehrávač Vimeo a oEmbed YouTube
                      KOMETA_AKTUALIZACIE_ZAKLAD=BASE + "/gh/kometa-latest", KOMETA_VIMEO_ZAKLAD=BASE + "/vimeo",
                      KOMETA_OEMBED_ZAKLAD=BASE + "/oembed",
                      # prekladové modely: napodobené vydanie IRIS, prázdny priečinok aplikácie IRIS
                      KOMETA_PREKLAD_ZAKLAD=BASE + "/iris-vydanie", IRIS_HOME=str(D / "iris-ziadny"))
        e = dict(os.environ, **dict(zaklad, **env))
        self.p = subprocess.Popen([str(EXE), "okno", "--bez-okna"], stdout=subprocess.PIPE, text=True, env=e)
        self.url = ""
        for _ in range(20):
            r = self.p.stdout.readline()
            if r.startswith("KOMETA_ADRESA "):
                self.url = r.split()[1]
                break
        self.base, self.kluc = self.url.split("/#t=")

    def volaj(self, metoda, *args, kluc=None, host=None):
        h = {"X-Kometa": self.kluc if kluc is None else kluc, "Content-Type": "application/json"}
        if host:
            h["Host"] = host
        r = urllib.request.Request(f"{self.base}/api/{metoda}", data=json.dumps(list(args)).encode(), headers=h)
        return json.loads(op.open(r, timeout=60).read())

    def data(self, metoda, *args):
        o = self.volaj(metoda, *args)
        if not o.get("ok"):
            raise AssertionError(f"{metoda}: {o}")
        return o.get("data")

    def cakaj(self, podmienka, sekund=60):
        koniec = time.time() + sekund
        while time.time() < koniec:
            s = self.data("stav")
            if podmienka(s):
                return s
            time.sleep(0.25)
        return self.data("stav")

    def zatvor(self):
        if self.p.poll() is None:
            self.p.send_signal(signal.SIGINT)
            try:
                return self.p.wait(timeout=20)
            except subprocess.TimeoutExpired:
                self.p.kill()
        return self.p.returncode


def procesy_s_argumentom(argument: str) -> list:
    """Bežiace procesy (Linux, /proc), ktoré majú v príkazovom riadku daný argument."""
    najdene = []
    for p in Path("/proc").glob("[0-9]*"):
        try:
            if argument.encode() in (p / "cmdline").read_bytes().split(b"\0"):
                najdene.append(int(p.name))
        except OSError:
            pass
    return najdene


def polozka(s, url):
    return next((x for x in s["polozky"] if x["url"] == url), None)


def stopy(p: Path):
    r = subprocess.run([FP, "-v", "error", "-show_entries", "stream=codec_type", "-of", "csv=p=0", str(p)],
                       capture_output=True, text=True)
    return r.stdout.split()


def priprav_ffmpeg():
    """Archív ako zo zostavení BtbN: ffmpeg-master-latest-linux64-gpl/bin/{ffmpeg,ffprobe}."""
    import io
    import tarfile
    program = b"#!/bin/sh\necho falosny ffmpeg\n"
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w:xz") as t:
        for meno in ("ffmpeg", "ffprobe", "ffplay"):
            ti = tarfile.TarInfo(f"ffmpeg-master-latest-linux64-gpl/bin/{meno}")
            ti.size, ti.mode = len(program), 0o755
            t.addfile(ti, io.BytesIO(program))
        ti = tarfile.TarInfo("ffmpeg-master-latest-linux64-gpl/LICENSE.txt")
        ti.size = 3
        t.addfile(ti, io.BytesIO(b"GPL"))
    FF_ARCHIV[:] = [buf.getvalue(), program]


def priprav_archivy():
    """ZIP s viacerými súbormi a ZIP rozdelený na .zip.001 + .zip.002 (ako ho delí 7-Zip)."""
    import io
    import zipfile
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("Kurz/01 Úvod.txt", "úvod")
        z.writestr("Kurz/02 Druhá.txt", "druhá" * 1000)
        z.writestr("../mimo.txt", "nesmie von")
    ARCHIVY["Balik.zip"] = buf.getvalue()
    film = os.urandom(200_000)
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_STORED) as z:
        z.writestr("Film.mkv", film)
    d = buf.getvalue()
    ARCHIVY["Velky.zip.001"], ARCHIVY["Velky.zip.002"] = d[:120_000], d[120_000:]
    ARCHIVY["film-obsah"] = film
    # RAR 5 rozdelený na 3 časti, šifrované hlavičky, heslo „kometa“ (Balik/video.mkv 45 000 B + info.txt)
    for i in (1, 2, 3):
        ARCHIVY[f"Seria.part{i}.rar"] = (KOREN / f"jadro/testdata/delene.part{i}.rar").read_bytes()
        ARCHIVY[f"Zly.part{i}.rar"] = ARCHIVY[f"Seria.part{i}.rar"]
    ARCHIVY["Zly.part3.rar"] = ARCHIVY["Zly.part3.rar"][: len(ARCHIVY["Zly.part3.rar"]) // 2]


def priprav():
    priprav_ffmpeg()
    priprav_archivy()
    m = D / "web" / "media"
    m.mkdir(parents=True)
    ff = lambda *a: subprocess.run([FF, "-hide_banner", "-loglevel", "error", "-y", *a], cwd=m, check=True)  # noqa: E731
    src = ["-f", "lavfi", "-i", "testsrc2=size=320x240:rate=25", "-f", "lavfi", "-i", "sine=frequency=400"]
    for meno, t in (("a.mp4", 2), ("b.mp4", 1)):
        ff(*src, "-t", str(t), "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-movflags", "+faststart", meno)
    vod = ["-f", "hls", "-hls_time", "1", "-hls_playlist_type", "vod"]
    ff("-f", "lavfi", "-i", "testsrc2=size=320x240:rate=25", "-t", "2", "-c:v", "libx264", "-pix_fmt", "yuv420p",
       *vod, "-hls_segment_filename", "v_%03d.ts", "v.m3u8")
    ff("-f", "lavfi", "-i", "sine=frequency=600", "-t", "2", "-c:a", "aac", *vod, "-hls_segment_filename", "z_%03d.ts",
       "z.m3u8")
    (m / "master.m3u8").write_text(
        '#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="a",LANGUAGE="sk",NAME="Slovenčina",DEFAULT=YES,URI="z.m3u8"\n'
        '#EXT-X-STREAM-INF:BANDWIDTH=600000,RESOLUTION=320x240,AUDIO="a"\nv.m3u8\n', encoding="utf-8")
    # tri kvality (ten istý obsah): Full HD presne vs. najlepšia
    (m / "master-kvality.m3u8").write_text(
        '#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="a",LANGUAGE="sk",NAME="Slovenčina",DEFAULT=YES,URI="z.m3u8"\n'
        + "".join(f'#EXT-X-STREAM-INF:BANDWIDTH={b},RESOLUTION={r},AUDIO="a"\nv.m3u8?q={q}\n'
                  for b, r, q in ((2500000, "1280x720", 720), (5000000, "1920x1080", 1080), (16000000, "3840x2160", 2160))),
        encoding="utf-8")


def zakladne(o: Okno, out: Path):
    print("Server a nastavenia")
    r = op.open(o.base + "/", timeout=10)
    skontroluj("rozhranie je vložené v programe", r.status == 200 and b"<html" in r.read().lower()
               and "default-src 'self'" in (r.headers.get("Content-Security-Policy") or ""))
    for nazov, kw in (("bez kľúča", {"kluc": ""}), ("zlý kľúč", {"kluc": "0" * 32}), ("cudzí Host", {"host": "zly.sk"})):
        try:
            o.volaj("init", **kw)
            skontroluj(f"API odmietne volanie – {nazov}", False, "prešlo")
        except urllib.error.HTTPError as e:
            skontroluj(f"API odmietne volanie – {nazov}", e.code == 403, e.code)
    skontroluj("neznáma akcia", o.volaj("zmaz_disk") == {"ok": False, "chyba": "Neznáma akcia."})
    i = o.data("init")
    skontroluj("init: jadro v Ruste a čo vie", i["jadro"] == "rust" and i["funkcie"]["jazyky"] is True
               and i["funkcie"]["ucty"] and len(i["formaty"]) == 8
               and i["formaty"][1] == {"id": "fhd", "nazov": "Video – Full HD 1080p (presne)"} and i["nastavenia"]["tema"] == "les", i)
    n = o.data("ulozit_nastavenia", {"outdir": str(out), "parallel": 99, "connections": "3", "heslo": "x"})
    ulozene = json.loads((o.priecinok / "nastavenia.json").read_text(encoding="utf-8"))
    skontroluj("nastavenia: kontrola hodnôt, neznáme kľúče okna zahodené, vlastné ostanú",
               n["parallel"] == 6 and n["connections"] == 3 and "heslo" not in ulozene
               and ulozene.get("vlastny") == "z Pythonu" and ulozene["outdir"] == str(out), ulozene)
    r = o.data("rozpoznat", "https://youtu.be/skuska00001 a https://www.youtube.com/@ucitel a https://webshare.cz/#/file/x")
    skontroluj("rozpoznanie odkazov", [(x["zdroj"], x["kolekcia"]) for x in r]
               == [("YouTube", False), ("YouTube", True), ("Webshare", False)], r)
    chyba = o.volaj("pridat", "bez odkazu")
    skontroluj("pridanie bez odkazu: jasná veta", not chyba["ok"] and "http" in chyba["chyba"], chyba)


def front(o: Okno, out: Path):
    print("Front")
    u1, u2 = BASE + "/media/a.mp4", BASE + "/media/master.m3u8"
    p = o.data("pridat", f"{u1}\n{u2}\n{u1}", "video")
    skontroluj("pridanie: opakovaný odkaz sa vynechá", p == {"pridane": 2, "uz_vo_fronte": 0, "kolekcie": []}, p)
    s = o.cakaj(lambda s: all(x["stav"] in ("hotovo", "chyba") for x in s["polozky"]))
    a, h = polozka(s, u1), polozka(s, u2)
    skontroluj("priamy súbor stiahnutý bez zmeny", a["stav"] == "hotovo"
               and (out / "a.mp4").read_bytes() == (D / "web/media/a.mp4").read_bytes(), a)
    skontroluj("HLS → MKV s obrazom aj zvukom", h["stav"] == "hotovo" and h["subor"].endswith(".mkv")
               and stopy(out / h["subor"]) == ["video", "audio"], h)

    # pauza uprostred a pokračovanie – výsledok musí byť bajt po bajte rovnaký
    uv = BASE + "/velky.bin"
    o.data("pridat", uv, "video")
    s = o.cakaj(lambda s: (polozka(s, uv) or {}).get("hotovo", 0) > (3 << 20), 30)
    iid = polozka(s, uv)["id"]
    o.data("pozastavit", [iid])
    s = o.cakaj(lambda s: polozka(s, uv)["stav"] == "pauza", 15)
    rozpracovane = [x.name for x in out.iterdir() if x.name.startswith("velky.bin.")]
    skontroluj("pauza uprostred: rozpracované časti ostali", polozka(s, uv)["stav"] == "pauza" and rozpracovane,
               (polozka(s, uv), rozpracovane))
    o.data("spustit", [iid])
    s = o.cakaj(lambda s: polozka(s, uv)["stav"] in ("hotovo", "chyba"), 60)
    f = out / "velky.bin"
    skontroluj("pokračovanie po pauze: súbor je celý a správny", polozka(s, uv)["stav"] == "hotovo" and f.exists()
               and hashlib.sha256(f.read_bytes()).digest() == hashlib.sha256(VELKY).digest(), polozka(s, uv))
    skontroluj("po dokončení žiadne pomocné súbory", not [x for x in out.iterdir() if x.name.startswith("velky.bin.")])

    # odstránenie počas sťahovania uprace rozpracované časti
    f.unlink()
    o.data("vycistit_hotove")
    o.data("pridat", uv, "video")
    s = o.cakaj(lambda s: (polozka(s, uv) or {}).get("hotovo", 0) > (2 << 20), 30)
    o.data("odstranit", [polozka(s, uv)["id"]])
    time.sleep(2)
    zvysky = [x.name for x in out.iterdir() if x.name.startswith("velky.bin")]
    skontroluj("odstránenie počas sťahovania: nič nezostalo", not zvysky and polozka(o.data("stav"), uv) is None, zvysky)

    # stránka s dvoma videami: skener a rozbalenie do frontu
    us = BASE + "/stranka-viac"
    n = o.data("skenovat", us)
    skontroluj("skener: dve odporúčané videá", sum(1 for x in n if x["odporucane"] and x["da_sa"]) == 2
               and {x["druh"] for x in n} == {"video"}, n)
    o.data("pridat", us, "video")
    s = o.cakaj(lambda s: polozka(s, us) and polozka(s, us)["stav"] in ("rozbalene", "chyba")
                and all(x["stav"] in ("hotovo", "chyba", "rozbalene") for x in s["polozky"]), 40)
    nove = [x for x in s["polozky"] if x["url"].endswith(("/a.mp4", "/b.mp4")) and x["nazov"].startswith("Dve videá")]
    skontroluj("stránka s viacerými videami sa rozbalí do frontu", polozka(s, us)["stav"] == "rozbalene"
               and len(nove) == 2 and all(x["stav"] == "hotovo" for x in nove), [(x["nazov"], x["stav"]) for x in s["polozky"]])


def kvalita_a_poradie(o: Okno, out: Path):
    print("Full HD presne a poradie vo fronte")
    uq = BASE + "/media/master-kvality.m3u8"
    for preset, q in (("fhd", "q=1080"), ("video", "q=2160")):
        CESTY.clear()
        u = f"{uq}?{preset}"
        o.data("pridat", u, preset)
        s = o.cakaj(lambda s: (polozka(s, u) or {}).get("stav") in ("hotovo", "chyba"), 40)
        kvality = sorted({c.split("q=")[1] for c in CESTY if "v.m3u8?q=" in c})
        skontroluj(f"stream: „{preset}“ stiahne {q.split('=')[1]}p", polozka(s, u)["stav"] == "hotovo"
                   and kvality == [q.split("=")[1]], (polozka(s, u), kvality))
    # poradie: jedno sťahovanie naraz, ostatné čakajú
    o.data("ulozit_nastavenia", {"parallel": 1})
    uv = BASE + "/velky.bin"
    ostatne = [f"{BASE}/media/b.mp4?poradie={i}" for i in range(1, 5)]
    o.data("pridat", "\n".join([uv, *ostatne]), "video")
    o.cakaj(lambda s: (polozka(s, uv) or {}).get("stav") == "stahuje", 20)
    ids = {u: polozka(o.data("stav"), u)["id"] for u in [uv, *ostatne]}
    meno = {v: k.rsplit("=", 1)[1] for k, v in ids.items() if "poradie" in k}

    def poradie():
        return [meno[x["id"]] for x in o.data("stav")["polozky"] if x["id"] in meno and x["stav"] == "caka"]

    kroky = []
    for vyber, kam in (([4], "hore"), ([4], "nizsie"), ([2, 3], "vyssie"), ([3], "dole"), ([1], "vyssie"), ([4], "vyssie")):
        o.data("presunut", [ids[ostatne[i - 1]] for i in vyber], kam)
        kroky.append("".join(poradie()))
    skontroluj("poradie vo fronte: úplne hore, nižšie, vyššie (aj viac naraz), úplne dole",
               kroky == ["4123", "1423", "1234", "1243", "1243", "1423"], kroky)
    o.data("presunut", [ids[ostatne[2]]], "hore")
    o.data("pozastavit", [ids[uv]])
    prvy, koniec = None, time.time() + 20
    while prvy is None and time.time() < koniec:
        s = o.data("stav")
        prvy = next((meno[x["id"]] for x in s["polozky"] if x["id"] in meno and x["stav"] != "caka"), None)
        time.sleep(0.02)
    skontroluj("presunutá položka sa sťahuje ako prvá", prvy == "3", prvy)
    skontroluj("neplatný smer presunu sa odmietne", not o.volaj("presunut", [ids[uv]], "bokom")["ok"])
    o.data("odstranit", list(ids.values()))
    o.data("ulozit_nastavenia", {"parallel": 2})
    time.sleep(1)
    for f in out.glob("velky.bin*"):
        f.unlink()


def ucty(o: Okno, out: Path):
    print("Webshare a Fastshare")
    zle = o.volaj("prihlasit", "webshare", "ja", "zlé heslo")
    skontroluj("Webshare: zlé heslo – jasná správa", not zle["ok"] and "skontroluj meno a heslo" in zle["chyba"], zle)
    u = o.data("prihlasit", "webshare", "ja", WS_HESLO)
    skontroluj("Webshare: prihlásenie s heslom solenom MD5-crypt + SHA-1", u["stav"] == "ok"
               and u["text"].startswith("VIP do 2027-01-01") and "(30 dní)" in u["text"], u)
    skontroluj("heslo uložené mimo nastavení", "ucty.dat" in os.listdir(o.priecinok)
               and WS_HESLO not in (o.priecinok / "nastavenia.json").read_text(encoding="utf-8"))
    uw = "https://webshare.cz/#/file/abc123/film"
    o.data("pridat", uw, "video")
    s = o.cakaj(lambda s: polozka(s, uw)["stav"] in ("hotovo", "chyba"), 40)
    f = out / "Film & titulky.mkv"
    skontroluj("Webshare: súbor s názvom zo služby", polozka(s, uw)["stav"] == "hotovo" and f.exists()
               and f.read_bytes() == WS_SUBOR, polozka(s, uw))
    fs = o.data("prihlasit", "fastshare", "ja", "fs-heslo")
    skontroluj("Fastshare: prihlásenie a kredit", fs["stav"] == "ok" and fs["text"] == "kredit 12,5 GB", fs)
    f1 = "https://fastshare.cloud/1/nocna.obloha.cz.5.1.es.5.1.2024.1080p.mkv"
    f2 = "https://fastshare.cz/2/druhy.film.2024.mkv"
    o.data("pridat", f"{f1}\n{f2}", "mp3")
    s = o.data("stav")
    skontroluj("úložisko: položka je „súbor“ (nie zvolený formát) a má názov z odkazu",
               polozka(s, f1)["format"] == "subor" and polozka(s, f2)["format"] == "subor"
               and polozka(s, f2)["nazov"] == "druhy.film.2024.mkv", [polozka(s, f1), polozka(s, f2)])
    s = o.cakaj(lambda s: all(polozka(s, x)["stav"] in ("hotovo", "chyba") for x in (f1, f2)), 40)
    skontroluj("Fastshare: názov od servera (Content-Disposition)", polozka(s, f1)["stav"] == "hotovo"
               and (out / "Nocna.Obloha.2024.1080p.mkv").read_bytes() == WS_SUBOR, polozka(s, f1))
    skontroluj("Fastshare: bez názvu od servera – názov z odkazu, prípona ostane", polozka(s, f2)["stav"] == "hotovo"
               and (out / "druhy.film.2024.mkv").read_bytes() == WS_SUBOR, polozka(s, f2))
    r = o.data("rozpoznat", f"{f1} https://youtu.be/skuska00001")
    skontroluj("rozpoznanie: úložisko vs. videostránka", [x["ulozisko"] for x in r] == [True, False], r)

    # Webshare: súbor chránený heslom – zastaví sa hneď na začiatku a čaká na heslo
    uz = "https://webshare.cz/#/file/zamok1/film"
    o.data("prihlasit", "webshare", "ja", WS_HESLO)
    o.data("pridat", uz, "video")
    s = o.cakaj(lambda s: polozka(s, uz)["stav"] in ("hotovo", "chyba"), 30)
    skontroluj("Webshare: zamknutý súbor si vypýta heslo", polozka(s, uz)["treba_heslo"] == "subor"
               and "heslom" in polozka(s, uz)["chyba"], polozka(s, uz))
    o.data("zadat_heslo", polozka(s, uz)["id"], "zlé")
    s = o.cakaj(lambda s: polozka(s, uz)["stav"] in ("hotovo", "chyba"), 30)
    skontroluj("Webshare: zlé heslo – znova si ho vypýta", polozka(s, uz)["stav"] == "chyba"
               and polozka(s, uz)["treba_heslo"] == "subor" and "nesedí" in polozka(s, uz)["chyba"], polozka(s, uz))
    o.data("zadat_heslo", polozka(s, uz)["id"], "tajné heslo")
    s = o.cakaj(lambda s: polozka(s, uz)["stav"] in ("hotovo", "chyba"), 30)
    skontroluj("Webshare: so správnym heslom stiahnutý", polozka(s, uz)["stav"] == "hotovo"
               and (out / "Zamknutý film.mkv").read_bytes() == WS_SUBOR, polozka(s, uz))

    # Datoid
    zle = o.volaj("prihlasit", "datoid", "ja@example.sk", "zlé")
    skontroluj("Datoid: zlé heslo – jasná správa", not zle["ok"] and "e-mail a heslo" in zle["chyba"], zle)
    d = o.data("prihlasit", "datoid", "ja@example.sk", "dt-heslo")
    skontroluj("Datoid: prihlásenie a kredit", d["stav"] == "ok" and d["text"] == "kredit 2048", d)
    d1, d2 = "https://datoid.cz/abc123/datoid-subor-mkv", "https://datoid.sk/xyz789/zamknuty-mkv"
    o.data("pridat", d1, "video")
    o.data("pridat", d2, "video", "dt-subor")
    s = o.cakaj(lambda s: all(polozka(s, x)["stav"] in ("hotovo", "chyba") for x in (d1, d2)), 30)
    skontroluj("Datoid: súbor s názvom zo služby", polozka(s, d1)["stav"] == "hotovo" and polozka(s, d1)["format"] == "subor"
               and (out / "Datoid súbor.mkv").read_bytes() == WS_SUBOR, polozka(s, d1))
    skontroluj("Datoid: heslo zadané vopred pri odkaze", polozka(s, d2)["stav"] == "hotovo"
               and (out / "Datoid zamknutý.mkv").exists(), polozka(s, d2))
    d3, d4 = "https://datoid.cz/def456/film-bezmena-1080p-mkv", "https://datoid.cz/ghi789/bezmena-bez-pripony"
    o.data("pridat", d3 + "\n" + d4, "video")
    s = o.cakaj(lambda s: all(polozka(s, x)["stav"] in ("hotovo", "chyba") for x in (d3, d4)), 30)
    skontroluj("Datoid bez názvu: prípona z odkazu („…-1080p-mkv“ → „….mkv“), nie .bin",
               polozka(s, d3)["subor"] == "film-bezmena-1080p.mkv" and (out / "film-bezmena-1080p.mkv").read_bytes() == DT_MKV,
               polozka(s, d3))
    skontroluj("Datoid bez názvu aj prípony: prípona podľa obsahu súboru (MKV)",
               polozka(s, d4)["subor"] == "bezmena-bez-pripony.mkv" and polozka(s, d4)["nazov"] == "bezmena-bez-pripony.mkv"
               and not (out / "bezmena-bez-pripony.bin").exists(), polozka(s, d4))


def archivy(o: Okno, out: Path):
    print("Rozbaľovanie archívov")
    ua = BASE + "/archivy/Balik.zip"
    o.data("pridat", ua, "video")
    s = o.cakaj(lambda s: (polozka(s, ua) or {}).get("rozbalenie") and polozka(s, ua)["rozbalenie"]["stav"]
                not in ("bezi", "caka"), 30)
    r = polozka(s, ua)["rozbalenie"]
    skontroluj("ZIP sa po stiahnutí sám rozbalí (jediný priečinok rovno vedľa archívu)", r["stav"] == "hotovo"
               and r["ciel"] == "Kurz" and (out / "Kurz" / "02 Druhá.txt").read_text() == "druhá" * 1000
               and (out / "Balik.zip").exists(), r)
    skontroluj("archív nezapíše nič mimo priečinka", not (out.parent / "mimo.txt").exists()
               and not (out / "mimo.txt").exists())
    u1, u2 = BASE + "/archivy/Velky.zip.001", BASE + "/archivy/Velky.zip.002"
    o.data("pridat", u1, "video")
    s = o.cakaj(lambda s: polozka(s, u1)["stav"] == "hotovo" and (polozka(s, u1).get("rozbalenie") or {}).get("stav"), 30)
    skontroluj("rozdelený archív čaká na ďalšie časti", polozka(s, u1)["rozbalenie"]["stav"] == "caka",
               polozka(s, u1)["rozbalenie"])
    o.data("pridat", u2, "video")
    s = o.cakaj(lambda s: (polozka(s, u1).get("rozbalenie") or {}).get("stav") in ("hotovo", "chyba", "heslo"), 30)
    skontroluj("po poslednej časti sa rozbalí celý do priečinka s menom balíka", polozka(s, u1)["rozbalenie"]["stav"] == "hotovo"
               and polozka(s, u1)["rozbalenie"]["ciel"] == "Velky"
               and (out / "Velky" / "Film.mkv").read_bytes() == ARCHIVY["film-obsah"],
               (polozka(s, u1)["rozbalenie"], polozka(s, u2).get("rozbalenie")))
    skontroluj("druhá časť je označená ako časť archívu", (polozka(s, u2).get("rozbalenie") or {}).get("stav") == "cast",
               polozka(s, u2).get("rozbalenie"))
    ur = BASE + "/media/Archiv.rar"
    o.data("pridat", ur, "video")
    s = o.cakaj(lambda s: polozka(s, ur)["stav"] == "hotovo"
                and (polozka(s, ur).get("rozbalenie") or {}).get("stav") in ("hotovo", "heslo", "chyba"), 30)
    skontroluj("RAR s heslom: vypýta si heslo (heslá iných súborov vo fronte nesedia)",
               polozka(s, ur)["rozbalenie"]["stav"] == "heslo", polozka(s, ur)["rozbalenie"])
    ur2 = ur + "?druhy"
    o.data("pridat", ur2, "video")
    s = o.cakaj(lambda s: polozka(s, ur2)["stav"] == "hotovo"
                and (polozka(s, ur2).get("rozbalenie") or {}).get("stav") in ("hotovo", "heslo", "chyba"), 30)
    n = o.data("nastavit_heslo", [polozka(s, ur)["id"], polozka(s, ur2)["id"]], "unrar")
    s = o.cakaj(lambda s: all(polozka(s, x)["rozbalenie"]["stav"] in ("hotovo", "chyba") for x in (ur, ur2)), 30)
    r, r2 = polozka(s, ur)["rozbalenie"], polozka(s, ur2)["rozbalenie"]
    skontroluj("jedno heslo pre viac archívov naraz: oba rozbalené bez nového sťahovania", n == 2
               and r["stav"] == r2["stav"] == "hotovo" and r["ciel"] != r2["ciel"]
               and (out / r["ciel"]).read_text() == (out / r2["ciel"]).read_text() == "target\nCargo.lock\n", (n, r, r2))
    ur3 = ur + "?treti"
    o.data("pridat", ur3, "video")
    s = o.cakaj(lambda s: polozka(s, ur3)["stav"] == "hotovo"
                and (polozka(s, ur3).get("rozbalenie") or {}).get("stav") in ("hotovo", "heslo", "chyba"), 30)
    r3 = polozka(s, ur3)["rozbalenie"]
    skontroluj("ďalší archív sa rozbalí sám heslom zadaným pri inom súbore", r3["stav"] == "hotovo"
               and "heslo z iného súboru" in r3["text"] and polozka(s, ur3)["s_heslom"], r3)
    o.data("ulozit_nastavenia", {"rozbalovat": False})
    ub = BASE + "/archivy/Balik.zip?druhy"
    o.data("pridat", ub, "video")
    s = o.cakaj(lambda s: polozka(s, ub)["stav"] == "hotovo" and polozka(s, ub).get("rozbalenie"), 30)
    skontroluj("rozbaľovanie vypnuté: dá sa spustiť ručne", polozka(s, ub)["rozbalenie"]["stav"] == "vypnute",
               polozka(s, ub)["rozbalenie"])
    o.data("ulozit_nastavenia", {"rozbalovat": True})
    o.data("odhlasit", "webshare")
    s = o.data("stav")
    skontroluj("odhlásenie", s["ucty"]["webshare"]["stav"] == "neprihlaseny" and s["ucty"]["fastshare"]["stav"] == "ok", s["ucty"])


def archivy_rar_prerusene():
    print("Rozdelený RAR s heslom a prerušené rozbaľovanie")
    cfg, out = D / "cfg-rar", D / "vystup-rar"
    o = Okno(cfg)
    u = {i: f"{BASE}/archivy/Seria.part{i}.rar" for i in (1, 2, 3)}
    try:
        o.data("ulozit_nastavenia", {"outdir": str(out), "rozbalovat": True})
        # časti v inom poradí a v dvoch vloženiach, heslo pri oboch
        o.data("pridat", f"{u[3]}\n{u[2]}", "video", "kometa")
        # obe časti sa sťahujú súbežne: kým sa druhá dosťahuje, prvá hotová ukazuje „chýba 1“ (nestiahnutá)
        s = o.cakaj(lambda s: all("Chýba časť 1" in (((polozka(s, u[i]) or {}).get("rozbalenie") or {}).get("text") or "")
                                  for i in (2, 3)), 30)
        skontroluj("RAR: bez prvej časti sa čaká („Chýba časť 1“)", all(polozka(s, u[i])["rozbalenie"]["stav"] == "caka"
                   and "Chýba časť 1" in polozka(s, u[i])["rozbalenie"]["text"] for i in (2, 3)),
                   [polozka(s, u[i]) for i in (2, 3)])
        b = [x for x in s["baliky"] if x["meno"] == "Seria"]
        skontroluj("balík vo fronte: jeden, časti 2 a 3, chýba 1", len(b) == 1 and b[0]["cisla"] == [2, 3]
                   and b[0]["chybajuce"] == [1] and b[0]["druh"] == "RAR", s["baliky"])
        # prvá časť bez hesla: heslo sa zdedí od ostatných častí balíka
        o.data("pridat", u[1], "video", "")
        s = o.cakaj(lambda s: ((polozka(s, u[1]) or {}).get("rozbalenie") or {}).get("stav") in ("hotovo", "chyba", "heslo"), 30)
        r = polozka(s, u[1])["rozbalenie"]
        skontroluj("rozdelený RAR s heslom sa rozbalí po poslednej časti", r["stav"] == "hotovo" and r["ciel"] == "Balik"
                   and (out / "Balik" / "video.mkv").stat().st_size == 45_000
                   and all(polozka(s, u[i])["rozbalenie"]["stav"] == "cast" for i in (2, 3))
                   and polozka(s, u[1])["s_heslom"], r)
        b = [x for x in s["baliky"] if x["meno"] == "Seria"]
        skontroluj("balík vo fronte: všetky tri časti v poradí", len(b) == 1 and b[0]["cisla"] == [1, 2, 3]
                   and b[0]["casti"] == [polozka(s, u[i])["id"] for i in (1, 2, 3)] and b[0]["chybajuce"] == [], s["baliky"])
        z = [f"{BASE}/archivy/Zly.part{i}.rar" for i in (1, 2, 3)]
        o.data("pridat", "\n".join(z), "video", "kometa")
        s = o.cakaj(lambda s: ((polozka(s, z[0]) or {}).get("rozbalenie") or {}).get("stav") in ("hotovo", "chyba", "heslo"), 30)
        r = polozka(s, z[0])["rozbalenie"]
        skontroluj("neúplná časť RAR: nie „heslo nesedí“, ale poškodená časť", r["stav"] == "chyba"
                   and "neúplná alebo poškodená" in r["text"], r)
    finally:
        o.zatvor()
    # Kometa sa zavrela uprostred rozbaľovania: front ostal v stave „beží“ a dočasný priečinok na disku
    subor = cfg / "fronta-jadro.json"
    data = json.loads(subor.read_text(encoding="utf-8"))
    docasny = out / "Balik.rozbaluje"
    (docasny / "Balik").mkdir(parents=True)
    (docasny / "Balik" / "video.mkv").write_bytes(b"rozpracovane")
    shutil.rmtree(out / "Balik")
    for p in data["polozky"]:
        if p["url"] == u[1]:
            p["rozbalenie"] = {"stav": "bezi", "text": "Rozbaľujem…", "ciel": "", "docasny": str(docasny)}
    subor.write_text(json.dumps(data), encoding="utf-8")
    o = Okno(cfg)
    try:
        s = o.cakaj(lambda s: ((polozka(s, u[1]) or {}).get("rozbalenie") or {}).get("stav") in ("hotovo", "chyba", "heslo"), 30)
        r = polozka(s, u[1])["rozbalenie"]
        skontroluj("po štarte sa prerušené rozbaľovanie samo dokončí (bez duplikátu, bez dočasného priečinka)",
                   r["stav"] == "hotovo" and r["ciel"] == "Balik" and (out / "Balik" / "video.mkv").stat().st_size == 45_000
                   and not docasny.exists() and not (out / "Balik (2)").exists(), (r, sorted(os.listdir(out))))
        ulozene = json.loads(subor.read_text(encoding="utf-8"))
        skontroluj("výsledok rozbalenia je hneď uložený", any(p["url"] == u[1] and p["rozbalenie"]["stav"] == "hotovo"
                                                         for p in ulozene["polozky"]))
    finally:
        o.zatvor()


def ytdlp_bez_ffmpeg(out: Path):
    print("yt-dlp bez FFmpeg (formáty vyberie a spojí jadro)")
    o = Okno(D / "cfg-yt", KOMETA_VZDY_YTDLP="1", KOMETA_FFMPEG="nie")
    try:
        o.data("ulozit_nastavenia", {"outdir": str(out / "yt1")})
        u = BASE + "/media/a.mp4"
        o.data("pridat", u, "video")
        s = o.cakaj(lambda s: polozka(s, u)["stav"] in ("hotovo", "chyba"), 60)
        p = polozka(s, u)
        f = out / "yt1" / p["subor"] if p["subor"] else None
        skontroluj("yt-dlp len zistí formáty, stiahne jadro", p["stav"] == "hotovo" and p["subor"] == "a [a].mp4"
                   and f.read_bytes() == (D / "web/media/a.mp4").read_bytes(), p)
        mp3 = o.volaj("pridat", BASE + "/media/b.mp4", "mp3")
        s = o.cakaj(lambda s: polozka(s, BASE + "/media/b.mp4")["stav"] in ("hotovo", "chyba"), 30)
        skontroluj("MP3 bez FFmpeg: jasná veta", mp3["ok"] and "FFmpeg" in polozka(s, BASE + "/media/b.mp4")["chyba"],
                   polozka(s, BASE + "/media/b.mp4"))
    finally:
        o.zatvor()


def ytdlp_plny(out: Path):
    print("yt-dlp s FFmpeg (sťahuje a spája samotný yt-dlp)")
    o = Okno(D / "cfg-yt2", KOMETA_VZDY_YTDLP="1")
    try:
        o.data("ulozit_nastavenia", {"outdir": str(out / "yt2")})
        u = BASE + "/media/b.mp4"
        o.data("pridat", u, "video")
        s = o.cakaj(lambda s: polozka(s, u)["stav"] in ("hotovo", "chyba"), 60)
        p = polozka(s, u)
        skontroluj("yt-dlp: priebeh, názov a výsledný súbor", p["stav"] == "hotovo" and p["nazov"] == "b"
                   and p["subor"].startswith("b [b]") and (out / "yt2" / p["subor"]).exists(), p)
    finally:
        o.zatvor()


def rychlost_z_bodov(body: list, od: float, do: float) -> float:
    """Priemerná rýchlosť z bodov (čas, stiahnuté) v čase od – do."""
    v = [(t, h) for t, h in body if od <= t <= do]
    if len(v) < 2 or v[-1][0] - v[0][0] <= 0:
        return 0.0
    return (v[-1][1] - v[0][1]) / (v[-1][0] - v[0][0])


def zaznamenaj(o: Okno, url: str, body: list, do: float, stavy: list | None = None):
    """Do `body` pridáva (čas, stiahnuté) položky, kým nepríde čas `do`."""
    while time.time() < do:
        p = polozka(o.data("stav"), url) or {}
        body.append((time.time(), p.get("hotovo", 0)))
        if stavy is not None:
            stavy.append(p.get("stav"))
        time.sleep(0.15)


def setrenie_linky(out: Path):
    print("Šetrenie linky: strop pre všetky sťahovania, zmena hneď počas sťahovania, meranie linky")
    o = Okno(D / "cfg-linka", KOMETA_LINKA_TEST_URL=BASE + "/linka/test.bin")
    ciel = out / "linka"
    try:
        n = o.data("ulozit_nastavenia", {"outdir": str(ciel)})
        l = o.data("stav")["linka"]
        skontroluj("šetrenie linky: po aktualizácii vypnuté, bez stropu",
                   n["linka_zapnute"] is False and n["linka_rezim"] == "podiel" and l["strop"] is None
                   and l["zapnute"] is False, (n, l))
        o.data("ulozit_nastavenia", {"linka_zapnute": True, "linka_rezim": "pevna", "linka_mbs": 2})
        l = o.data("stav")["linka"]
        skontroluj("pevná rýchlosť 2 MB/s: strop platí hneď po uložení", l["strop"] == 2 * MB, l)

        u = BASE + "/linka/subor.bin"
        o.data("pridat", u, "video")
        o.cakaj(lambda s: (polozka(s, u) or {}).get("stav") == "stahuje", 20)
        # rýchlosť položky (priebeh) aj celej Komety (meria jadro, posledných 5 s)
        body, stavy = [], []
        t0 = time.time()
        # Kometa meria posledných 5 s – začiatočný náraz vedra (pred stropom) do okna nepatrí
        zaznamenaj(o, u, body, t0 + 7.5, stavy)
        r1 = rychlost_z_bodov(body, t0 + 2.5, t0 + 7.5)
        rc1 = o.data("stav")["linka"]["rychlost"]
        o.data("ulozit_nastavenia", {"linka_mbs": 4})
        tz = time.time()
        zaznamenaj(o, u, body, tz + 6.0, stavy)
        r2 = rychlost_z_bodov(body, tz + 1.0, tz + 6.0)
        rc2 = o.data("stav")["linka"]["rychlost"]
        o.data("ulozit_nastavenia", {"linka_zapnute": False})
        s = o.cakaj(lambda s: (polozka(s, u) or {}).get("stav") in ("hotovo", "chyba"), 30)
        p = polozka(s, u)
        skontroluj("strop 2 MB/s pre sťahovanie viacerými spojeniami (±10 %)",
                   abs(r1 - 2 * MB) <= 0.10 * 2 * MB and abs(rc1 - 2 * MB) <= 0.10 * 2 * MB,
                   f"položka {r1 / MB:.2f} MB/s, Kometa {rc1 / MB:.2f} MB/s")
        skontroluj("zmena na 4 MB/s počas sťahovania platí hneď (±12 %)",
                   abs(r2 - 4 * MB) <= 0.12 * 4 * MB and abs(rc2 - 4 * MB) <= 0.12 * 4 * MB,
                   f"položka {r2 / MB:.2f} MB/s, Kometa {rc2 / MB:.2f} MB/s")
        skontroluj("po vypnutí naplno: súbor celý, sťahovanie sa nezastavilo ani nezačalo znova",
                   p["stav"] == "hotovo" and (ciel / p["subor"]).read_bytes() == LINKA_SUBOR
                   and all(x == "stahuje" for x in stavy)
                   and not any("Pokračujem" in z for z in s["zaznam"]), (p, set(stavy)))
        skontroluj("záznam: zmena šetrenia linky", any("Šetrenie linky: najviac 4,0 MB/s" in z for z in s["zaznam"])
                   and any("Šetrenie linky je vypnuté" in z for z in s["zaznam"]), s["zaznam"][-8:])

        o.data("ulozit_nastavenia", {"linka_zapnute": True, "linka_rezim": "podiel", "linka_podiel": 25,
                                     "linka_kapacita": 80})
        l = o.data("stav")["linka"]
        skontroluj("25 % z linky 80 Mbit/s (zadaná ručne) = 2,5 MB/s",
                   l["strop"] == 2_500_000 and l["podiel"] == 25 and l["zdroj"] == "rucne"
                   and l["kapacita"] == 10_000_000, l)
        o.data("ulozit_nastavenia", {"linka_rezim": "rozvrh", "linka_den_od": "6:00", "linka_den_do": "06:00",
                                     "linka_den": 50, "linka_noc": 100})
        l = o.data("stav")["linka"]
        skontroluj("podľa času (rovnaký začiatok a koniec = celý deň): cez deň 50 %",
                   l["strop"] == 5_000_000 and l["pasmo"] == "den", l)

        # meranie linky počas sťahovania: sťahovanie počká a potom pokračuje
        o.data("ulozit_nastavenia", {"linka_kapacita": 0, "linka_rezim": "pevna", "linka_mbs": 1})
        u2 = BASE + "/linka/subor.bin?druhy=1"
        o.data("pridat", u2, "video")
        o.cakaj(lambda s: (polozka(s, u2) or {}).get("hotovo", 0) > 500_000, 20)
        skontroluj("meranie linky sa spustí", o.data("linka_zmerat") is True)
        skontroluj("druhé meranie naraz nie", o.data("linka_zmerat") is False)
        time.sleep(1.5)
        h1 = polozka(o.data("stav"), u2)["hotovo"]
        time.sleep(2.0)
        h2 = polozka(o.data("stav"), u2)["hotovo"]
        s = o.cakaj(lambda s: s["linka"]["meria"] is None, 30)
        l = s["linka"]
        cakane = 6 * LINKA_TEST_RYCHLOST
        skontroluj("meranie: 6 spojení po 1 MB/s ≈ 6 MB/s (±15 %), kapacita zo zmerania",
                   l["kapacita"] and abs(l["kapacita"] - cakane) <= 0.15 * cakane and l["zdroj"] == "meranie"
                   and l["merania"] and l["merania"][0]["zdroj"] == "rucne" and "Mbit/s" in l["sprava"], l)
        skontroluj("počas merania sťahovanie Komety stojí", h2 - h1 < 300_000, (h1, h2))
        time.sleep(2.0)
        p2 = polozka(o.data("stav"), u2)
        skontroluj("po meraní sťahovanie pokračuje (bez reštartu)", p2["stav"] == "stahuje" and p2["hotovo"] > h2 + 500_000,
                   (h2, p2["hotovo"], p2["stav"]))
        skontroluj("rýchlosti po hodinách: meranie je v grafe", max(l["hodiny"]) >= l["kapacita"] * 0.99, l["hodiny"])
        skontroluj("údaje linky uložené v priečinku nastavení",
                   json.loads((o.priecinok / "linka.json").read_text(encoding="utf-8"))["merania"][0]["zdroj"] == "rucne")
        o.data("odstranit", [p2["id"]])
        o.data("linka_zabudnut")
        o.data("ulozit_nastavenia", {"linka_rezim": "podiel"})
        l = o.data("stav")["linka"]
        skontroluj("zabudnúť namerané: kapacita neznáma, percentá čakajú na meranie",
                   l["kapacita"] is None and not l["merania"] and l["chyba_kapacity"] and l["strop"] is None, l)
        o.data("ulozit_nastavenia", {"linka_zapnute": False})
    finally:
        o.zatvor()


def ytdlp_linka(out: Path):
    print("Šetrenie linky pre yt-dlp (miestny proxy Komety, zmena hneď)")
    m = D / "web" / "media" / "linka.mp4"
    subprocess.run([FF, "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i",
                    "testsrc2=size=1280x720:rate=25", "-f", "lavfi", "-i", "sine=frequency=500", "-t", "16",
                    "-c:v", "libx264", "-preset", "ultrafast", "-qp", "0", "-pix_fmt", "yuv420p", "-c:a", "aac",
                    "-movflags", "+faststart", str(m)], check=True)
    # bez systémového proxy (s ním by yt-dlp dostal len pevný strop)
    bez_proxy = {k: "" for k in ("HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy")}
    o = Okno(D / "cfg-yt-linka", KOMETA_VZDY_YTDLP="1", KOMETA_YTDLP_PLNY="1", **bez_proxy)
    try:
        o.data("ulozit_nastavenia", {"outdir": str(out / "yt-linka"), "linka_zapnute": True, "linka_rezim": "pevna",
                                     "linka_mbs": 1})
        u = BASE + "/media/linka.mp4"
        o.data("pridat", u, "video")
        # začiatok sťahovania podľa dát, ktoré prešli cez proxy (priebeh hlási yt-dlp po veľkých blokoch)
        t_start = time.time()
        s0 = o.cakaj(lambda s: s["linka"]["rychlost"] > 300_000
                     or (polozka(s, u) or {}).get("stav") in ("hotovo", "chyba"), 60)
        pri_starte = dict(polozka(s0, u) or {}, rychlost_kometa=s0["linka"]["rychlost"])
        proxy = []
        for pid in procesy_s_argumentom("--proxy"):
            try:
                a = (Path("/proc") / str(pid) / "cmdline").read_bytes().split(b"\0")
                proxy.append(a[a.index(b"--proxy") + 1].decode())
            except (OSError, ValueError, IndexError):
                pass
        skontroluj("yt-dlp sťahuje cez miestny proxy Komety (127.0.0.1, s heslom), nie s pevným --limit-rate",
                   proxy and all(re.match(r"^http://k[0-9a-f]+:[0-9a-f]{32}@127\.0\.0\.1:\d+$", x) for x in proxy)
                   and not procesy_s_argumentom("--limit-rate"), proxy)
        # yt-dlp hlási priebeh po veľkých blokoch – rýchlosť meria Kometa na proxy (posledných 5 s)
        time.sleep(5.5)
        r1 = o.data("stav")["linka"]["rychlost"]
        pred = set(procesy_s_argumentom("--proxy"))
        o.data("ulozit_nastavenia", {"linka_mbs": 3})
        time.sleep(6.0)
        r2 = o.data("stav")["linka"]["rychlost"]
        po = set(procesy_s_argumentom("--proxy"))
        o.data("ulozit_nastavenia", {"linka_zapnute": False})
        s = o.cakaj(lambda s: (polozka(s, u) or {}).get("stav") in ("hotovo", "chyba"), 60)
        p = polozka(s, u)
        info = dict(ytdlp=s["nastroje"].get("ytdlp_verzia"), velkost=m.stat().st_size, hotovo_pri_starte=pri_starte.get("hotovo"),
                    stav_pri_starte=pri_starte.get("stav"), kometa_pri_starte=pri_starte.get("rychlost_kometa"),
                    trvanie=round(time.time() - t_start, 1))
        skontroluj("yt-dlp: strop 1 MB/s (±15 %)", abs(r1 - MB) <= 0.15 * MB, (f"{r1 / MB:.2f} MB/s", info))
        skontroluj("yt-dlp: zmena na 3 MB/s platí hneď, bez reštartu yt-dlp (±15 %)",
                   abs(r2 - 3 * MB) <= 0.15 * 3 * MB and pred and pred == po, (f"{r2 / MB:.2f} MB/s", pred, po))
        skontroluj("yt-dlp cez proxy: video stiahnuté celé", p["stav"] == "hotovo"
                   and (out / "yt-linka" / p["subor"]).stat().st_size > m.stat().st_size * 0.9, p)
    finally:
        o.zatvor()


def mazanie(o: Okno, out: Path):
    print("Vyčistenie frontu a mazanie stiahnutých súborov")
    s = o.data("stav")
    hotove = [x for x in s["polozky"] if x["stav"] == "hotovo" and x["subor"]]
    jeden = next(x for x in hotove if x["subor"] == "druhy.film.2024.mkv")
    i = o.data("subory_na_zmazanie", [jeden["id"]])
    skontroluj("jedna položka: 1 súbor a jeho veľkosť", i == {"pocet": 1, "velkost": len(WS_SUBOR)}, i)
    (out / "cudzi.txt").write_text("nie je z Komety")
    r = o.data("zmazat_subory", [jeden["id"]])
    s = o.data("stav")
    skontroluj("odstrániť aj súbor: súbor v Koši, položka preč, ostatné ostali", r == {"zmazane": 1, "chyby": []}
               and not (out / "druhy.film.2024.mkv").exists() and polozka(s, jeden["url"]) is None
               and (out / "Nocna.Obloha.2024.1080p.mkv").exists(), (r, [x["subor"] for x in s["polozky"]]))
    vsetky = o.data("subory_na_zmazanie", None)
    na_disku = [x for x in s["polozky"] if x["stav"] == "hotovo" and x["subor"] and (out / x["subor"]).exists()]
    skontroluj("všetko: počet súborov z frontu", vsetky["pocet"] == len({x["subor"] for x in na_disku}) > 0,
               (vsetky, [x["subor"] for x in na_disku]))
    r = o.data("zmazat_subory", None)
    s = o.data("stav")
    zostalo = [x for x in na_disku if (out / x["subor"]).exists()]
    skontroluj("vymazať stiahnuté súbory: front prázdny, súbory v Koši, cudzí súbor ostal",
               not s["polozky"] and not zostalo and r["chyby"] == [] and (out / "cudzi.txt").exists(),
               (r, zostalo, s["polozky"]))
    o.data("pridat", BASE + "/velky.bin", "video")
    o.cakaj(lambda s: s["polozky"] and s["polozky"][0]["hotovo"] > (1 << 20), 30)
    o.data("vycistit_front")
    time.sleep(2)
    s = o.data("stav")
    skontroluj("vyčistiť front: všetko preč aj počas sťahovania, rozpracované upratané",
               not s["polozky"] and not [x for x in out.iterdir() if x.name.startswith("velky.bin")]
               and (out / "cudzi.txt").exists(), s["polozky"])


def strazca(out: Path):
    print("Strážca schránky")
    schr = D / "schranka.txt"
    schr.write_text("https://youtu.be/skuska00002 – bolo tu pred zapnutím", encoding="utf-8")
    oznamenia = D / "oznamenia.txt"
    # zachytené video z YouTube ide do frontu – yt-dlp nesmie siahnuť na skutočný YouTube
    ytdlp = D / "nedostupny-yt-dlp"
    ytdlp.write_text(NEDOSTUPNY_YTDLP, encoding="utf-8")
    ytdlp.chmod(0o755)
    o = Okno(D / "cfg-strazca", KOMETA_SKUSKA_SCHRANKA=str(schr), KOMETA_OEMBED_ZAKLAD=BASE + "/oembed",
             KOMETA_SKUSKA_OZNAMENIA=str(oznamenia), KOMETA_YTDLP=str(ytdlp))
    try:
        skontroluj("strážca: aplikácia ho ponúka", o.data("init")["funkcie"]["strazca"] is True)
        o.data("ulozit_nastavenia", {"strazca": True, "outdir": str(out)})
        time.sleep(2.5)
        skontroluj("to, čo bolo v schránke pred zapnutím, sa nezachytí", o.data("stav")["zachytene"] == [])
        schr.write_text("pozri https://youtu.be/skuska00001 a https://www.example.org/clanok a "
                        "https://webshare.cz/#/file/abc123/film", encoding="utf-8")
        s = o.cakaj(lambda s: len(s["zachytene"]) == 2 and all(z["nazov"] for z in s["zachytene"] if z["zdroj"] == "YouTube"), 15)
        z = {x["zdroj"]: x for x in s["zachytene"]}
        skontroluj("zachytí YouTube (s názvom) a Webshare, článok nie", set(z) == {"YouTube", "Webshare"}
                   and z["YouTube"]["nazov"] == "Pieseň o kométe" and z["Webshare"]["ulozisko"], s["zachytene"])
        oz = oznamenia.read_text(encoding="utf-8").splitlines() if oznamenia.exists() else []
        skontroluj("oznámenie o zachytených odkazoch – klik naň ukáže kartu Zo schránky",
                   oz == ["Kometa – zo schránky\tZachytené odkazy: 2\tschranka"], oz)
        schr.write_text("iný text", encoding="utf-8")
        time.sleep(1.5)
        schr.write_text("pozri https://youtu.be/skuska00001 znova", encoding="utf-8")
        time.sleep(2.5)
        skontroluj("ten istý odkaz sa nezachytí dvakrát", len(o.data("stav")["zachytene"]) == 2)
        o.data("schranka_zahodit", [z["Webshare"]["id"]])
        r = o.data("schranka_stiahnut", None, "video")
        s = o.data("stav")
        skontroluj("stiahnuť zachytené: do frontu, zoznam prázdny", r["pridane"] == 1 and s["zachytene"] == []
                   and polozka(s, "https://youtu.be/skuska00001") is not None, (r, s["zachytene"]))
        # heslo v skopírovanom texte: priradí sa odkazom z tej istej kópie, archívy sa rozbalia samé
        ra, rb = BASE + "/media/Archiv.rar?schranka-a", BASE + "/media/Archiv.rar?schranka-b"
        schr.write_text(f"Archív z fóra:\n{ra}\n{rb}\nHeslo: unrar\n", encoding="utf-8")
        s = o.cakaj(lambda s: len([z for z in s["zachytene"] if "schranka-" in z["url"]]) == 2, 15)
        zz = [z for z in s["zachytene"] if "schranka-" in z["url"]]
        skontroluj("heslo zo skopírovaného textu: obom odkazom, jedna skupina",
                   all(z["heslo"] == "unrar" and z["heslo_zo_schranky"] for z in zz) and len({z["skupina"] for z in zz}) == 1,
                   zz)
        o.data("schranka_heslo", [zz[0]["id"]], "zlé")
        n = o.data("schranka_heslo", [z["id"] for z in zz], "unrar")
        zz = [z for z in o.data("stav")["zachytene"] if "schranka-" in z["url"]]
        skontroluj("jedno heslo pre označené odkazy v schránke", n == 2
                   and all(z["heslo"] == "unrar" and not z["heslo_zo_schranky"] for z in zz), zz)
        o.data("schranka_stiahnut", [z["id"] for z in zz], "video")
        s = o.cakaj(lambda s: all((polozka(s, u) or {}).get("rozbalenie", {}) and polozka(s, u)["rozbalenie"]["stav"]
                                  in ("hotovo", "heslo", "chyba") for u in (ra, rb)), 30)
        skontroluj("zo schránky s heslom: stiahnuté a rozbalené bez pýtania",
                   all(polozka(s, u)["rozbalenie"]["stav"] == "hotovo" and polozka(s, u)["s_heslom"] for u in (ra, rb)),
                   [polozka(s, u) for u in (ra, rb)])
        # balík: časti jedného archívu v dvoch kópiách schránky, v inom poradí
        us = {i: f"{BASE}/archivy/Seria.part{i}.rar?schranka" for i in (1, 2, 3)}
        schr.write_text(f"Druhá časť: {us[2]}", encoding="utf-8")
        o.cakaj(lambda s: any(z["url"] == us[2] for z in s["zachytene"]), 15)
        schr.write_text(f"Ostatné: {us[3]}\n{us[1]}", encoding="utf-8")
        s = o.cakaj(lambda s: sum(z["url"] in us.values() for z in s["zachytene"]) == 3, 15)
        b = [x for x in s.get("baliky_schranky", []) if x["meno"] == "Seria"]
        skontroluj("Zo schránky: časti z dvoch kópií sú jeden balík", len(b) == 1 and b[0]["cisla"] == [1, 2, 3],
                   s.get("baliky_schranky"))
        n = o.data("schranka_heslo", b[0]["casti"], "kometa")
        o.data("schranka_stiahnut", b[0]["casti"], "video")
        s = o.cakaj(lambda s: ((polozka(s, us[1]) or {}).get("rozbalenie") or {}).get("stav") in ("hotovo", "heslo", "chyba"), 30)
        skontroluj("balík zo schránky: heslo raz, stiahnutý a rozbalený do jedného priečinka", n == 3
                   and polozka(s, us[1])["rozbalenie"]["stav"] == "hotovo" and polozka(s, us[1])["rozbalenie"]["ciel"] == "Balik"
                   and len([x for x in s["baliky"] if x["meno"] == "Seria"]) == 1, polozka(s, us[1]))
        o.data("ulozit_nastavenia", {"strazca_rezim": "stiahnut"})
        ua = BASE + "/media/a.mp4?zo-schranky"
        schr.write_text(f"{ua}\nhttps://www.youtube.com/playlist?list=PL123", encoding="utf-8")
        s = o.cakaj(lambda s: polozka(s, ua) is not None and s["zachytene"], 15)
        skontroluj("„hneď stiahnuť“: video rovno do frontu, playlist čaká na výber",
                   polozka(s, ua) is not None and [x["kolekcia"] for x in s["zachytene"]] == [True], s["zachytene"])
        oz = oznamenia.read_text(encoding="utf-8").splitlines()
        skontroluj("oznámenie pri „hneď stiahnuť“ – klik naň ukáže kartu Sťahovanie",
                   f"Kometa – zo schránky\tSťahujem: {ua}\tstahovanie" in oz, oz)
    finally:
        o.zatvor()
    o2 = Okno(D / "cfg-strazca", KOMETA_SKUSKA_SCHRANKA=str(schr), KOMETA_YTDLP=str(ytdlp))
    try:
        skontroluj("zachytené odkazy ostanú aj po reštarte", len(o2.data("stav")["zachytene"]) == 1)
    finally:
        o2.zatvor()


def strazca_okno():
    """Okno sa po zachytení prepne na kartu Zo schránky – no nie, keď človek práve píše v Komete."""
    try:
        from playwright.sync_api import sync_playwright
    except ImportError:
        print("Strážca v okne: Playwright nie je nainštalovaný – preskakujem")
        return
    print("Strážca schránky v okne")
    schr = D / "schranka-okno.txt"
    schr.write_text("nič", encoding="utf-8")
    o = Okno(D / "cfg-strazca-okno", KOMETA_SKUSKA_SCHRANKA=str(schr))
    try:
        o.data("ulozit_nastavenia", {"strazca": True})
        with sync_playwright() as p:
            b = p.chromium.launch()
            s = b.new_page(viewport={"width": 1280, "height": 860})
            s.goto(o.url)
            s.get_by_role("heading", name="Sťahovanie").wait_for(timeout=15000)
            time.sleep(1.5)
            # píše do poľa na odkazy → okno ostane, odkaz sa len zachytí
            s.locator("textarea").first.click()
            schr.write_text("https://webshare.cz/#/file/okno1/Diel.1.rar", encoding="utf-8")
            o.cakaj(lambda st: len(st["zachytene"]) == 1, 10)
            time.sleep(1.5)
            skontroluj("pri písaní v Komete sa okno neprepne", s.get_by_role("heading", name="Sťahovanie").count() == 1)
            s.locator("body").click(position={"x": 5, "y": 5})
            s.evaluate("document.activeElement && document.activeElement.blur()")
            schr.write_text("https://webshare.cz/#/file/okno2/Diel.2.rar\nHeslo: x", encoding="utf-8")
            s.get_by_role("heading", name="Zo schránky").wait_for(timeout=10000)
            nova = s.locator("li.nova")
            skontroluj("po zachytení sa okno prepne na Zo schránky a nový odkaz zvýrazní",
                       nova.count() == 1 and "Diel.2.rar" in nova.first.inner_text(), nova.count())
            s.get_by_role("switch", name="Ukázať zachytené odkazy").click()
            o.cakaj(lambda st: o.data("init")["nastavenia"].get("strazca_ukazat") is False, 10)
            s.get_by_role("button", name="Sťahovanie").first.click()
            schr.write_text("https://webshare.cz/#/file/okno3/Diel.3.rar", encoding="utf-8")
            o.cakaj(lambda st: len(st["zachytene"]) == 3, 10)
            time.sleep(1.5)
            skontroluj("vypnuté „Ukázať zachytené odkazy“: okno ostane", s.get_by_role("heading", name="Sťahovanie").count() == 1)
            # časti archívu z Webshare (meno len z odkazu) v dvoch kópiách → jeden balík v karte
            schr.write_text("https://webshare.cz/#/file/okno4/zaloha77-part2-rar", encoding="utf-8")
            o.cakaj(lambda st: len(st["zachytene"]) == 4, 10)
            schr.write_text("https://webshare.cz/#/file/okno5/zaloha77-part1-rar", encoding="utf-8")
            o.cakaj(lambda st: len(st["zachytene"]) == 5, 10)
            s.get_by_role("button", name="Zo schránky").first.click()
            s.get_by_role("heading", name="Zo schránky").wait_for(timeout=10000)
            balik = s.locator("li.balik")
            # okno sa obnovuje dvakrát za sekundu – počkať, kým ukáže obe časti
            s.locator("li.balik", has_text="časti 1, 2").first.wait_for(timeout=10000)
            skontroluj("Zo schránky: časti z Webshare ako jeden balík s heslom pre celý balík",
                       balik.count() == 1 and "zaloha77" in balik.first.inner_text() and "časti 1, 2" in balik.first.inner_text()
                       and balik.first.get_by_role("button", name="Stiahnuť balík").count() == 1,
                       balik.count() and balik.first.inner_text())
            balik.first.get_by_role("button", name="Heslo pre celý balík").click()
            balik.first.get_by_placeholder("Heslo pre celý balík").fill("spolocne")
            balik.first.get_by_role("button", name="Uložiť").click()
            st = o.cakaj(lambda st: sum(z["heslo"] == "spolocne" for z in st["zachytene"]) == 2, 10)
            skontroluj("heslo balíka sa zadá raz pre obe časti", sum(z["heslo"] == "spolocne" for z in st["zachytene"]) == 2,
                       st["zachytene"])
            b.close()
    finally:
        o.zatvor()


def kurzy(out: Path):
    print("Kurzy po prihlásení")
    pr = D / "prehliadac"
    pr.mkdir()
    (pr / "cookies.json").write_text(json.dumps([[BASE + "/kurz/obsah", "sid=tajne; Path=/; HttpOnly"]]))
    (pr / "zber.json").write_text(json.dumps({
        "url": BASE + "/kurz/obsah", "titulok": "Kurz | Portál", "h1": "Testovací kurz",
        "odkazy": [{"href": BASE + "/prihlasenie", "text": "Prihlásiť", "kapitola": ""},
                   {"href": BASE + "/kurz/lekcia-1", "text": "Úvod do kurzu", "kapitola": "Začíname"},
                   {"href": BASE + "/kurz/lekcia-2", "text": "Pokračovanie", "kapitola": "Ďalej"}],
        "ramce": [], "videa": []}))
    o = Okno(D / "cfg-kurz", KOMETA_SKUSKA_PREHLIADAC=str(pr), KOMETA_SKUSKA_OTVOR=str(D / "otvorene.txt"))
    try:
        o.data("ulozit_nastavenia", {"outdir": str(out)})
        skontroluj("kurzy: aplikácia ich ponúka", o.data("init")["funkcie"]["kurzy"] is True)
        o.data("kurz_otvorit", BASE.replace("http://", "") + "/kurz/obsah")
        skontroluj("adresa bez https:// sa doplní a prehliadač je v stave",
                   (o.data("stav")["prehliadac"] or {}).get("adresa") == BASE.replace("http://", "https://") + "/kurz/obsah",
                   o.data("stav")["prehliadac"])
        k = o.data("kurz_nacitat")
        skontroluj("lekcie z otvorenej stránky podľa kapitol", k["nazov"] == "Testovací kurz"
                   and [(x["nazov"], [l["nazov"] for l in x["lekcie"]]) for x in k["kapitoly"]]
                   == [("Začíname", ["Úvod do kurzu"]), ("Ďalej", ["Pokračovanie"])], k)
        k["kapitoly"][1]["lekcie"][0]["nazov"] = "Pokračovanie (premenované)"
        r = o.data("kurz_stiahnut", k, "video")
        skontroluj("kurz do sťahovania", r["pridane"] == 2, r)
        s = o.cakaj(lambda s: all(x["stav"] in ("hotovo", "chyba") for x in s["polozky"]) and s["polozky"], 40)
        d = out / "KURZY" / "Testovací kurz"
        skontroluj("lekcie stiahnuté s prihlásením do priečinkov kapitol (KURZY › kurz › kapitola)",
                   (d / "01 Začíname" / "01 Úvod do kurzu.mp4").read_bytes() == (D / "web/media/a.mp4").read_bytes()
                   and (d / "02 Ďalej" / "01 Pokračovanie (premenované).mp4").exists(),
                   [(x["nazov"], x["stav"], x["chyba"]) for x in s["polozky"]])
        skontroluj("prihlásenie neodišlo na cudziu doménu (vložené video)", not UNIKY, UNIKY)
        kurz_prehlad_a_setrne(o, out)
        kurzy_zalozky_a_osnova(o, pr, out)
    finally:
        o.zatvor()
    o2 = Okno(D / "cfg-kurz2")
    try:
        skontroluj("bez aplikácie (okno v prehliadači) kurzy nie sú", o2.data("init")["funkcie"]["kurzy"] is False
                   and not o2.volaj("kurz_otvorit", "https://example.com")["ok"])
    finally:
        o2.zatvor()


def kurzy_zalozky_a_osnova(o: Okno, pr: Path, out: Path):
    """Záložky stránok s kurzami, prihlásenie v trezore a jeho vyplnenie; osnova v ozajstnom prehliadači."""
    heslo = 'tajné "heslo"'
    z = o.data("kurz_zalozka_ulozit", {"id": "", "nazov": "", "adresa": BASE.replace("http://", "") + "/kurz/obsah",
                                       "meno": "ja@example.sk"}, heslo)
    skontroluj("záložka stránky s kurzami s uloženým prihlásením", len(z) == 1 and z[0]["nazov"] == "127.0.0.1"
               and z[0]["s_heslom"] and z[0]["meno"] == "ja@example.sk" and z[0]["host"] == "127.0.0.1", z)
    subor = (D / "cfg-kurz" / "kurzy.json").read_text(encoding="utf-8")
    skontroluj("heslo nie je v súbore so záložkami", "tajné" not in subor and "heslo" not in json.loads(subor)["zalozky"][0],
               subor)
    z = o.data("kurz_zalozka_ulozit", dict(z[0], nazov="Môj portál"), None)
    skontroluj("úprava záložky bez hesla heslo nechá", z[0]["nazov"] == "Môj portál" and z[0]["s_heslom"], z)
    vybrane_kurzy(o)
    (pr / "prihlasenie.json").write_text(json.dumps({"meno": True, "heslo": True}))
    o.data("kurz_otvorit", BASE + "/portal/prihlasenie")
    r = o.data("kurz_prihlasit")
    js = (pr / "skript.js").read_text(encoding="utf-8")
    skontroluj("vyplnenie prihlásenia pre otvorenú stránku", r["meno"] and r["heslo"] and "kometaPrihlasenie" in js
               and json.dumps("ja@example.sk") in js, r)
    try:
        from playwright.sync_api import sync_playwright
    except ImportError:
        print("Kurzy v prehliadači: Playwright nie je nainštalovaný – preskakujem")
        sync_playwright = None
    if sync_playwright:
        with sync_playwright() as p:
            b = p.chromium.launch()
            s = b.new_page()
            # vložený prehrávač Vimeo na stránke lekcie sa nenačíta zo skutočného Vimea
            s.route("**/player.vimeo.com/**", lambda r: r.fulfill(status=204, body=""))
            s.goto(BASE + "/portal/prihlasenie")
            r = s.evaluate(js)
            hodnoty = s.evaluate("['#email', '#pass', '#hladat'].map((x) => document.querySelector(x).value)")
            skontroluj("prihlasovací formulár: meno aj heslo vyplnené, nič iné a nič neodoslané",
                       r == {"meno": True, "heslo": True} and hodnoty == ["ja@example.sk", heslo, ""]
                       and s.url.endswith("/portal/prihlasenie"), (r, hodnoty))
            s.goto(BASE.replace("127.0.0.1", "localhost") + "/portal/prihlasenie")
            r2 = s.evaluate(js)
            skontroluj("na inej stránke sa prihlásenie nevyplní",
                       r2.get("chyba") == "ina-stranka" and s.evaluate("document.querySelector('#pass').value") == "", r2)
            # zberový skript na stránke lekcie v štýle LMS: osnova s dĺžkami, menu s inými kurzami
            o.data("kurz_nacitat")
            zber_js = (pr / "skript.js").read_text(encoding="utf-8")
            s.goto(BASE + "/portal/lms/ako-funguje")
            (pr / "zber.json").write_text(json.dumps(s.evaluate(zber_js)))
            b.close()
        k = o.data("kurz_nacitat")
        prehlad = [(x["nazov"], x.get("menu", False), [(l["nazov"], l["odporucana"], l.get("material", False))
                                                      for l in x["lekcie"]]) for x in k["kapitoly"]]
        skontroluj("osnova kurzu: lekcie s dĺžkami, materiál, menu a päta zvlášť a neoznačené", prehlad == [
            ("I. Základy fotografie", False, [("Ako funguje fotoaparát?", True, False), ("Svetlo a expozícia", True, False),
                                              ("Kompozícia záberu", True, False)]),
            ("II. Prax", False, [("Ako sa zorientovať", True, False), ("Úprava fotiek", True, False)]),
            ("Materiály", False, [("Klávesové skratky (PDF)", True, True)]),
            ("Kurz fotografie pre začiatočníkov", False,
             [("Prehľad", False, False), ("Materiály", False, False), ("Domáce úlohy", False, False)]),
            ("Odkazy z menu a päty stránky", True,
             [("Moje bonusy", False, False), ("Ďalšie kurzy", False, False),
              ("Archív", False, False), ("O nás", False, False), ("Obchodné podmienky", False, True)]),
        ] and [l["dlzka"] for x in k["kapitoly"][:2] for l in x["lekcie"]]
            == ["23:10", "20 min", "02:14:15", "01:03:14", "35:57"], prehlad)
        material = dict(k, kapitoly=[x for x in k["kapitoly"] if x["nazov"] == "Materiály"])
        o.data("kurz_stiahnut", material, "video")
        s = o.cakaj(lambda s: any("skratky.pdf" in x["url"] and x["stav"] in ("hotovo", "chyba") for x in s["polozky"]), 30)
        q = next(x for x in s["polozky"] if "skratky.pdf" in x["url"])
        f = next(iter((out / "KURZY").rglob(q.get("subor") or "-")), out / "-")
        skontroluj("materiál kurzu stiahnutý s prihlásením a so svojou príponou",
                   q["stav"] == "hotovo" and f.name == "01 Klávesové skratky (PDF).pdf" and f.is_file()
                   and f.read_bytes() == MATERIAL_PDF, q)
        prechod_osnovy(o, pr, out)
    z = o.data("kurz_zalozka_zmazat", z[0]["id"])
    z2 = o.data("kurz_zalozka_ulozit", {"id": "", "nazov": "", "adresa": BASE + "/kurz/obsah", "meno": "ja@example.sk"}, None)
    skontroluj("odstránená záložka zmaže aj heslo z trezoru", z == [] and not z2[0]["s_heslom"], (z, z2))
    o.data("kurz_zalozka_zmazat", z2[0]["id"])


def vybrane_kurzy(o: Okno):
    """Vybrané kurzy: konkrétne stránky kurzov, aby sa nemuselo preklikávať."""
    v = o.data("kurz_vybrany_ulozit", "Testovací kurz | 127", BASE + "/kurz/obsah#kometa-lekcia-2")
    skontroluj("Vybrané kurzy: uložený bez značky lekcie, s čistým názvom a prihlásením zo stránky", len(v) == 1
               and v[0]["adresa"] == BASE + "/kurz/obsah" and v[0]["nazov"] == "Testovací kurz"
               and v[0]["stranka"] == "Môj portál" and v[0]["s_heslom"], v)
    v = o.data("kurz_vybrany_ulozit", "Premenovaný", BASE + "/kurz/obsah/")
    skontroluj("Vybrané kurzy: ten istý kurz sa nezdvojí, len premenuje", len(v) == 1 and v[0]["nazov"] == "Premenovaný", v)
    o.data("kurz_vybrany_ulozit", "Druhý", BASE + "/portal/spa/course-progress")
    v = o.data("kurz_vybrany_ulozit", "Tretí", BASE + "/portal/lms/ako-funguje")
    skontroluj("Vybrané kurzy: najnovší navrchu", [x["nazov"] for x in v] == ["Tretí", "Druhý", "Premenovaný"], v)
    skontroluj("Vybrané kurzy: bez otvorenej stránky kurzu sa neuložia",
               not o.volaj("kurz_vybrany_ulozit", "Nič", "nie adresa")["ok"])
    v = o.data("kurz_vybrane_zmazat", [v[0]["id"], v[2]["id"]])
    skontroluj("Vybrané kurzy: odstránenie označených", [x["nazov"] for x in v] == ["Druhý"], v)
    subor = json.loads((o.priecinok / "kurzy.json").read_text(encoding="utf-8"))
    skontroluj("Vybrané kurzy: záložky stránok s kurzami ostali", len(subor.get("zalozky", [])) == 1
               and [x["nazov"] for x in subor.get("vybrane", [])] == ["Druhý"], subor)
    skontroluj("Vybrané kurzy: odstránenie všetkých", o.data("kurz_vybrane_zmazat", None) == [])


def kurz_prehlad_a_setrne(o: Okno, out: Path):
    """Prehľad kurzu (HTML v priečinku kurzu), šetrné sťahovanie, stiahnuté kurzy."""
    d = out / "KURZY" / "Testovací kurz"
    m = json.loads((d / "kometa-kurz.json").read_text(encoding="utf-8"))
    skontroluj("prehľad kurzu: podklad so stiahnutými lekciami a stránka HTML",
               [l["subor"] for k in m["kapitoly"] for l in k["lekcie"]]
               == ["01 Začíname/01 Úvod do kurzu.mp4", "02 Ďalej/01 Pokračovanie (premenované).mp4"]
               and (d / "Prehľad kurzu.html").is_file(), m)

    o.data("ulozit_nastavenia", {"setrne_rychlost": 1, "setrne_pauza": 3})
    lekcia = lambda u, n, c, **x: dict(url=u, nazov=n, cislo=c, odporucana=True, **x)  # noqa: E731
    kurz = {"nazov": "Šetrný kurz | 127", "adresa": BASE + "/kurz/obsah", "kapitol": 2, "kapitoly": [
        {"nazov": "Prvá", "cislo": 1, "lekcie": [
            lekcia(BASE + "/kurz/subory/cast-1.pdf", "Balík 1", 1, material=True),
            lekcia(BASE + "/kurz/chyba-404", "Chýbajúca", 3, dlzka="4:05")]},
        {"nazov": "Druhá", "cislo": 2, "lekcie": [lekcia(BASE + "/kurz/subory/cast-2.pdf", "Balík 2", 2, material=True)]},
    ]}
    r = o.data("kurz_stiahnut", kurz, "fhd", {"setrne": True})
    # .txt s odkazom na zdieľaný priečinok: len súbor, do MATERIALY (bez šetrnej prestávky – iný kurz)
    odkaz = {"nazov": "Kurz s odkazom", "adresa": BASE + "/kurz/obsah", "kapitol": 1, "kapitoly": [
        {"nazov": "Úvod", "cislo": 1, "lekcie": [
            lekcia(BASE + "/kurz/material/odkaz.txt", "Materiály kurzu (Odkaz vo vnútri súboru)", 2, material=True)]}]}
    r2 = o.data("kurz_stiahnut", odkaz, "video")
    txt = out / "KURZY" / "Kurz s odkazom" / "MATERIALY" / "02 Materiály kurzu (Odkaz vo vnútri súboru).txt"
    s2 = o.cakaj(lambda s: any(x["nazov"] == txt.name and x["stav"] in ("hotovo", "chyba") for x in s["polozky"]), 30)
    q = next((x for x in s2["polozky"] if x["nazov"] == txt.name), {})
    skontroluj("materiál .txt s odkazom: stiahne sa len súbor, do priečinka MATERIALY",
               r2["pridane"] == 1 and q.get("stav") == "hotovo" and q.get("format") == "subor"
               and txt.is_file() and txt.read_bytes() == ODKAZ_TXT, (q, r2))
    om = o.data("kurz_odkazy_materialov", str(txt.parent.parent))
    skontroluj("odkaz z materiálu sa dá otvoriť v prehliadači kurzov",
               [x["odkaz"] for x in om] == ["https://zdielane.example.com/:f:/g/priecinok?e=abc"], om)
    koren = out / "KURZY" / "Šetrný kurz"
    skontroluj("šetrný kurz do sťahovania, prehľad hneď v priečinku kurzu", r["pridane"] == 3
               and r["prehlad"] == str(koren / "Prehľad kurzu.html") and Path(r["prehlad"]).is_file(), r)
    zaznam = []
    koniec = time.time() + 90
    while time.time() < koniec:
        s = o.data("stav")
        moje = [x for x in s["polozky"] if x.get("setrne")]
        zaznam.append((time.time(), {x["nazov"]: x["stav"] for x in moje}, s.get("setrne_prestavka")))
        if len(moje) == 3 and all(x["stav"] in ("hotovo", "chyba") for x in moje):
            break
        time.sleep(0.1)
    zacal = lambda n: next((t for t, st, _ in zaznam if st.get(n, "caka") != "caka"), 0)  # noqa: E731
    skoncil = lambda n: next((t for t, st, _ in zaznam if st.get(n) in ("hotovo", "chyba")), 0)  # noqa: E731
    a, b, c = "01 Balík 1.pdf", "03 Chýbajúca", "02 Balík 2.pdf"
    naraz = max(sum(1 for x in st.values() if x == "stahuje") for _, st, _ in zaznam)
    casy = dict(trvanie=skoncil(a) - zacal(a), pauza1=zacal(b) - skoncil(a), pauza2=zacal(c) - skoncil(b))
    skontroluj("šetrne: jedna lekcia naraz, strop rýchlosti, prestávka po videu aj po chybe", naraz == 1
               and casy["trvanie"] >= 3.3 and casy["pauza1"] >= 1.5 and casy["pauza2"] >= 1.5
               and any(x for _, _, x in zaznam), (naraz, casy, zaznam[-1]))
    skontroluj("šetrne: súbory celé a v priečinkoch kapitol podľa čísel zo stránky",
               (koren / "01 Prvá" / "01 Balík 1.pdf").read_bytes() == SETRNE["cast-1.pdf"]
               and (koren / "02 Druhá" / "02 Balík 2.pdf").read_bytes() == SETRNE["cast-2.pdf"],
               sorted(str(x.relative_to(koren)) for x in koren.rglob("*")))
    html = (koren / "Prehľad kurzu.html").read_text(encoding="utf-8")
    udaje = json.loads(html.split('type="application/json">')[1].split("</script>")[0])
    lekcie = {l["nazov"]: l for k in udaje["kapitoly"] for l in k["lekcie"]}
    skontroluj("prehľad kurzu: stiahnuté materiály, chýbajúca lekcia a dĺžka zo stránky",
               lekcie["Balík 1"]["je"] and lekcie["Balík 2"]["subor"] == "02 Druhá/02 Balík 2.pdf"
               and not lekcie["Chýbajúca"]["je"] and lekcie["Chýbajúca"]["sekund"] == 245
               and udaje["nazov"] == "Šetrný kurz", lekcie)
    st = o.data("kurzy_stiahnute")
    skontroluj("stiahnuté kurzy v Komete", {x["nazov"]: (x["lekcii"], x["stiahnutych"]) for x in st}
               == {"Šetrný kurz": (3, 2), "Testovací kurz": (2, 2), "Kurz s odkazom": (1, 1)}, st)
    o.data("kurz_prehlad_otvorit", r["prehlad"])
    skontroluj("prehľad kurzu sa otvorí v prehliadači systému",
               (D / "otvorene.txt").read_text(encoding="utf-8").strip() == r["prehlad"])
    skontroluj("otvoriť sa dá len prehľad kurzu", not o.volaj("kurz_prehlad_otvorit", str(koren / "01 Prvá" / "01 Balík 1.pdf"))["ok"])
    o.data("ulozit_nastavenia", {"setrne_rychlost": 2, "setrne_pauza": 45})
    prehlad_v_prehliadaci(d)


def prehlad_v_prehliadaci(d: Path):
    """Stránka prehľadu kurzu otvorená zo disku: osnova, lekcia, pozreté (zapamätá si to)."""
    try:
        from playwright.sync_api import sync_playwright
    except ImportError:
        print("Prehľad kurzu: Playwright nie je nainštalovaný – preskakujem")
        return
    with sync_playwright() as p:
        b = p.chromium.launch()
        s = b.new_page(viewport={"width": 1280, "height": 860})
        chyby = []
        s.on("pageerror", lambda e: chyby.append(str(e)))
        s.goto((d / "Prehľad kurzu.html").as_uri())
        s.get_by_role("heading", name="Testovací kurz").first.wait_for(timeout=10000)
        skontroluj("prehľad kurzu: osnova s kapitolami a lekciami",
                   s.locator(".kapitola").count() == 2 and s.locator(".lekcia").count() == 2
                   and "Pozreté 0 z 2" in s.locator("#suhrn").inner_text(), s.locator("#suhrn").inner_text())
        (Path(os.environ.get("KOMETA_SNIMKY", D)) / "prehlad-uvod.png").write_bytes(s.screenshot(full_page=True))
        s.get_by_role("button", name="Začať: Úvod do kurzu").click()
        s.get_by_role("heading", name="01 Úvod do kurzu").wait_for(timeout=5000)
        src = s.locator("video").get_attribute("src") if s.locator("video").count() else ""
        skontroluj("prehľad kurzu: lekcia s videom zo súboru vedľa stránky",
                   src == "01%20Za%C4%8D%C3%ADname/01%20%C3%9Avod%20do%20kurzu.mp4"
                   or s.get_by_text("Prehliadač toto video neprehrá").count() == 1, src)
        s.get_by_label("Pozreté", exact=True).check()
        s.locator("main h2").click()
        s.keyboard.press("n")
        s.get_by_role("heading", name="01 Pokračovanie (premenované)").wait_for(timeout=5000)
        (Path(os.environ.get("KOMETA_SNIMKY", D)) / "prehlad-lekcia.png").write_bytes(s.screenshot())
        s.reload()
        s.get_by_role("heading", name="01 Pokračovanie (premenované)").wait_for(timeout=5000)
        skontroluj("prehľad kurzu: pozreté si pamätá aj po obnovení stránky",
                   "Pozreté 1 z 2" in s.locator("#suhrn").inner_text()
                   and s.locator(".lekcia.pozreta").count() == 1, s.locator("#suhrn").inner_text())
        s.locator("#hladaj").fill("pokracovanie")
        skontroluj("prehľad kurzu: hľadanie bez diakritiky", s.locator(".lekcia:visible").count() == 1)
        skontroluj("prehľad kurzu bez chýb JavaScriptu", not chyby, chyby)
        b.close()


def lista_prehliadaca():
    """Lišta v prehliadači kurzov: Späť, Dopredu, adresa; adresy v .txt ako odkazy; len v hlavnej stránke."""
    try:
        from playwright.sync_api import sync_playwright
    except ImportError:
        print("Lišta prehliadača: Playwright nie je nainštalovaný – preskakujem")
        return
    print("Lišta prehliadača kurzov")
    js = (KOREN / "jadro/src/sluzba/lista_prehliadaca.js").read_text(encoding="utf-8")
    with sync_playwright() as p:
        b = p.chromium.launch()
        s = b.new_page(viewport={"width": 1100, "height": 500})
        s.add_init_script(js)
        chyby = []
        s.on("pageerror", lambda e: chyby.append(str(e)))
        txt = BASE + "/verejne/odkaz.txt"
        s.goto(txt)
        lista = s.get_by_role("toolbar", name="Prehliadač kurzov – Kometa")
        adresa = lista.get_by_label("Adresa stránky")
        skontroluj("lišta: adresa otvorenej stránky (aj pri textovom súbore)", adresa.input_value() == txt, adresa.input_value())
        (Path(os.environ.get("KOMETA_SNIMKY", D)) / "lista-txt.png").write_bytes(s.screenshot())
        s.get_by_role("link", name=BASE + "/portal/prihlasenie").click()
        s.wait_for_url(BASE + "/portal/prihlasenie")
        skontroluj("lišta: adresa v .txt je klikateľný odkaz", s.url == BASE + "/portal/prihlasenie")
        lista.get_by_role("button", name="Späť").click()
        s.wait_for_url(txt)
        lista.get_by_role("button", name="Dopredu").click()
        s.wait_for_url(BASE + "/portal/prihlasenie")
        skontroluj("lišta: Späť a Dopredu", s.url == BASE + "/portal/prihlasenie")
        adresa.fill(BASE + "/verejne/s-ramcom")
        adresa.press("Enter")
        s.get_by_role("heading", name="S rámom").wait_for(timeout=5000)
        skontroluj("lišta: zadaná adresa sa otvorí, lišta len raz – nie v rámci",
                   s.url.endswith("/verejne/s-ramcom") and s.locator("kometa-lista").count() == 1
                   and s.frames[1].locator("kometa-lista").count() == 0, (s.url, len(s.frames)))
        lista.get_by_role("button", name="Skryť lištu").click()
        s.reload()
        skontroluj("lišta: skrytá ostane skrytá, dá sa ukázať",
                   s.get_by_role("button", name="Ukázať lištu Komety").is_visible() and not adresa.is_visible())
        s.get_by_role("button", name="Ukázať lištu Komety").click()
        skontroluj("lišta bez chýb JavaScriptu v stránke", adresa.is_visible() and not chyby, chyby)
        b.close()


def priprav_media_konverzie(d: Path) -> dict:
    """Skúšobné súbory: AV1 (alebo VP9) s Opus 5.1 a titulkami, H.264 s Opus, MP4 H.264+AAC, Opus, poškodený."""
    ff = shutil.which("ffmpeg")
    kodery = subprocess.run([ff, "-hide_banner", "-encoders"], capture_output=True, text=True).stdout
    obraz = next((k for k in ("libsvtav1", "libaom-av1", "libvpx-vp9") if f" {k} " in kodery), "libvpx-vp9")
    s01 = d / "Seriál" / "S01"
    s01.mkdir(parents=True, exist_ok=True)
    (d / "titulky.srt").write_text("1\n00:00:00,500 --> 00:00:02,000\nAhoj\n", encoding="utf-8")

    def ff_run(*a):
        subprocess.run([ff, "-hide_banner", "-loglevel", "error", "-y", *a], check=True)

    zdroj = ["-f", "lavfi", "-i", "testsrc2=s=320x240:r=25:d=3", "-f", "lavfi", "-i", "sine=f=440:d=3:r=48000"]
    ff_run(*zdroj, "-i", str(d / "titulky.srt"), "-map", "0:v", "-map", "1:a", "-map", "2:s",
           "-c:v", obraz, *(["-preset", "12"] if obraz == "libsvtav1" else ["-cpu-used", "8"] if obraz == "libaom-av1" else ["-deadline", "realtime"]),
           "-pix_fmt", "yuv420p10le" if obraz != "libvpx-vp9" else "yuv420p",
           "-c:a", "libopus", "-ac", "6", "-b:a", "192k", "-metadata:s:a:0", "language=slk",
           "-c:s", "srt", str(s01 / "E01.mkv"))
    ff_run(*zdroj, "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "libopus", "-b:a", "96k", str(s01 / "E02.mkv"))
    ff_run(*zdroj, "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", str(d / "Seriál" / "hotovy.mp4"))
    ff_run("-f", "lavfi", "-i", "sine=f=330:d=2", "-c:a", "libopus", str(d / "Seriál" / "pesnicka.opus"))
    (d / "Seriál" / "poskodeny.mkv").write_bytes(os.urandom(4000))
    (d / "Seriál" / "popis.txt").write_text("nie je video", encoding="utf-8")
    shutil.copy(s01 / "E02.mkv", d / "E03.mkv")
    ff_run("-f", "lavfi", "-i", "testsrc2=s=1280x720:r=30:d=40", "-c:v", "libx264", "-preset", "ultrafast",
           str(d / "dlhy.mkv"))
    return {"obraz": obraz}


def ffprobe_stopy(subor: Path) -> list:
    r = subprocess.run(["ffprobe", "-v", "error", "-print_format", "json", "-show_streams", "-show_format", str(subor)],
                       capture_output=True, text=True)
    j = json.loads(r.stdout or "{}")
    return [(x["codec_type"], x["codec_name"]) for x in j.get("streams", [])], float(j.get("format", {}).get("duration", 0))


def konverzia(out: Path):
    print("Konverzia videí a zvuku (FFmpeg)")
    if not shutil.which("ffmpeg") or not shutil.which("ffprobe"):
        print("  FFmpeg nie je nainštalovaný – preskakujem")
        return
    d = D / "konverzia"
    info = priprav_media_konverzie(d)
    vyber = D / "vyber.txt"
    vyber.write_text(str(d / "Seriál") + "\n", encoding="utf-8")
    konverzie = D / "Moje konverzie"
    vyber_priecinka = D / "vyber-priecinka.txt"
    vyber_priecinka.write_text(str(konverzie) + "\n", encoding="utf-8")
    o = Okno(D / "cfg-konverzia", KOMETA_FFMPEG=shutil.which("ffmpeg"), KOMETA_SKUSKA_VYBER=str(vyber),
             KOMETA_SKUSKA_PRIECINOK=str(vyber_priecinka), XDG_DATA_HOME=str(D / "xdg"))
    try:
        o.data("ulozit_nastavenia", {"outdir": str(out)})
        i = o.data("konverzia_info")
        skontroluj("konverzia: FFmpeg nájdený", i["ffmpeg"], i)
        skontroluj("konverzia: predvolený priečinok pre konverzie je oddelený od stiahnutých súborov",
                   i["priecinok"].endswith("Kometa konverzie") and not i["priecinok"].startswith(str(out)), i)
        skontroluj("konverzia: vlastný priečinok pre konverzie sa vyberie a zapamätá",
                   o.data("konverzia_priecinok_vybrat") == str(konverzie)
                   and o.data("konverzia_info")["priecinok"] == str(konverzie)
                   and o.data("init")["nastavenia"]["konverzia_priecinok"] == str(konverzie))
        cesty = o.data("konverzia_vybrat", True)
        skontroluj("konverzia: výber priečinka", cesty == [str(d / "Seriál")], cesty)
        r = o.data("konverzia_nacitaj", cesty, True, {"profil": "tv"})
        po = {x["nazov"]: x for x in r["subory"]}
        skontroluj("konverzia: načítané videá a zvuk aj z podpriečinkov (bez .txt)",
                   sorted(po) == ["E01.mkv", "E02.mkv", "hotovy.mp4", "pesnicka.opus", "poskodeny.mkv"], sorted(po))
        e1 = po["E01.mkv"]
        skontroluj("konverzia: rozbor a plán pre TV (obraz → H.264, Opus 5.1 → AAC, titulky → MP4)",
                   e1["prekodovat_obraz"] and e1["priecinok"] == "Seriál/S01" and e1["ciel"] == "E01.mp4"
                   and any("→ H.264" in x for x in e1["plan"]) and "zvuk Opus 5.1 (slk) → AAC 384 kb/s" in e1["plan"]
                   and "titulky SRT → text MP4" in e1["plan"], e1)
        skontroluj("konverzia: MP4 s H.264 a AAC netreba, poškodený súbor má chybu, H.264 sa len skopíruje",
                   po["hotovy.mp4"]["netreba"] and "chyba" in po["poskodeny.mkv"]
                   and not po["E02.mkv"]["prekodovat_obraz"], (po["hotovy.mp4"], po["poskodeny.mkv"]))
        p = o.data("konverzia_plan", [{"cesta": e1["cesta"], "koren": e1["koren"]}], {"profil": "zvuk"})
        skontroluj("konverzia: profil „len zvuk“ – obraz bez zmeny, MKV ostane",
                   not p["subory"][0]["prekodovat_obraz"] and p["subory"][0]["ciel"] == "E01 (konverzia).mkv", p)

        volby = {"profil": "tv", "kam": "priecinok", "akceleracia": "auto"}
        vybrane = [{"cesta": po[n]["cesta"], "koren": po[n]["koren"]} for n in ("E01.mkv", "E02.mkv", "pesnicka.opus")]
        skontroluj("konverzia: tri súbory v poradí", o.data("konverzia_spustit", vybrane, volby) == 3)
        skontroluj("konverzia: ten istý súbor sa nepridá dvakrát", o.data("konverzia_spustit", vybrane[:1], volby) == 0)
        maxrychlost = {}

        def hotovo(s):
            for u in s["konverzia"]["ulohy"]:
                if u["rychlost"]:
                    maxrychlost[u["nazov"]] = u["rychlost"]
            return all(u["stav"] not in ("caka", "bezi") for u in s["konverzia"]["ulohy"])
        s = o.cakaj(hotovo, 180)
        ulohy = {u["nazov"]: u for u in s["konverzia"]["ulohy"]}
        skontroluj("konverzia: všetky hotové", all(u["stav"] == "hotovo" for u in ulohy.values()),
                   [(u["nazov"], u["stav"], u["text"]) for u in ulohy.values()])
        k = konverzie / "Seriál"
        skontroluj("konverzia: výsledky v priečinku pre konverzie s rovnakou štruktúrou ako zdroj, nie medzi stiahnutými",
                   (k / "S01" / "E01.mp4").is_file() and (k / "pesnicka.m4a").is_file()
                   and not (out / "KONVERZIA").exists(), sorted(str(x) for x in konverzie.rglob("*")))
        st1, dl1 = ffprobe_stopy(k / "S01" / "E01.mp4")
        skontroluj(f"konverzia: {info['obraz']} + Opus 5.1 + SRT → MP4 s H.264, AAC a titulkami, rovnaká dĺžka",
                   st1 == [("video", "h264"), ("audio", "aac"), ("subtitle", "mov_text")] and abs(dl1 - 3) < 0.3, (st1, dl1))
        st2, _ = ffprobe_stopy(k / "S01" / "E02.mp4")
        st3, _ = ffprobe_stopy(k / "pesnicka.m4a")
        skontroluj("konverzia: H.264 skopírovaný, samotný zvuk Opus → M4A (AAC)",
                   st2 == [("video", "h264"), ("audio", "aac")] and st3 == [("audio", "aac")], (st2, st3))
        skontroluj("konverzia: priebeh hlási rýchlosť a výsledok veľkosť",
                   ulohy["E01.mkv"]["velkost_po"] and ulohy["E01.mkv"]["kodovac"] and ulohy["E01.mkv"]["trvalo"] is not None,
                   ulohy["E01.mkv"])
        skontroluj("konverzia: originály ostali", (d / "Seriál" / "S01" / "E01.mkv").is_file())
        akc = o.data("konverzia_info")["akcelerator"]
        skontroluj("konverzia: zistené, čo kóduje obraz (tu procesor)", akc == "procesor", akc)

        # vedľa originálu a originál do Koša: výsledok dostane meno originálu
        e3 = d / "E03.mkv"
        o.data("konverzia_spustit", [{"cesta": str(e3), "koren": str(d)}], {"profil": "zvuk", "do_kosa": True})
        s = o.cakaj(lambda s: all(u["stav"] not in ("caka", "bezi") for u in s["konverzia"]["ulohy"]), 60)
        u = next(u for u in s["konverzia"]["ulohy"] if u["nazov"] == "E03.mkv")
        st, _ = ffprobe_stopy(e3)
        skontroluj("konverzia: originál v Koši, výsledok s jeho menom (obraz bez zmeny, zvuk AAC)",
                   u["stav"] == "hotovo" and "Koši" in u["text"] and st == [("video", "h264"), ("audio", "aac")]
                   and not (d / "E03 (konverzia).mkv").exists(), (u, st))

        # zrušenie počas kódovania: nič rozpracované neostane
        o.data("konverzia_spustit", [{"cesta": str(d / "dlhy.mkv"), "koren": str(d)}], {"profil": "hevc", "akceleracia": "procesor"})
        o.cakaj(lambda s: any(u["nazov"] == "dlhy.mkv" and u["stav"] == "bezi" and u["podiel"] > 0
                              for u in s["konverzia"]["ulohy"]), 60)
        uid = next(u["id"] for u in o.data("stav")["konverzia"]["ulohy"] if u["nazov"] == "dlhy.mkv")
        o.data("konverzia_zrusit", [uid])
        s = o.cakaj(lambda s: all(u["stav"] not in ("caka", "bezi") for u in s["konverzia"]["ulohy"]), 30)
        u = next(u for u in s["konverzia"]["ulohy"] if u["id"] == uid)
        zvysky = [x.name for x in d.iterdir() if "kometa-konverzia" in x.name or "(konverzia)" in x.name]
        skontroluj("konverzia: zrušená počas kódovania, bez rozpracovaných súborov",
                   u["stav"] == "zrusene" and not zvysky, (u, zvysky))
        o.data("konverzia_vycistit")
        skontroluj("konverzia: vyčistenie skončených", o.data("stav")["konverzia"]["ulohy"] == [])
        konverzia_rozhranie(o, d, konverzie)
    finally:
        o.zatvor()
    # zatvorenie Komety (aj pred aktualizáciou) počas kódovania: FFmpeg skončí, nič rozpracované
    o = Okno(D / "cfg-konverzia", KOMETA_FFMPEG=shutil.which("ffmpeg"), XDG_DATA_HOME=str(D / "xdg"))
    try:
        o.data("konverzia_spustit", [{"cesta": str(d / "dlhy.mkv"), "koren": str(d)}], {"profil": "hevc", "akceleracia": "procesor"})
        o.cakaj(lambda s: any(u["nazov"] == "dlhy.mkv" and u["stav"] == "bezi" and u["podiel"] > 0
                              for u in s["konverzia"]["ulohy"]), 60)
    finally:
        kod = o.zatvor()
    time.sleep(0.5)
    ffmpeg_bezi = procesy_s_argumentom(str(d / "dlhy.mkv"))
    zvysky = [str(x) for k in (d, konverzie) if k.is_dir() for x in k.rglob("*")
              if "kometa-konverzia" in x.name or ("dlhy" in x.name and x != d / "dlhy.mkv")]
    skontroluj("konverzia: zatvorenie Komety počas kódovania zastaví FFmpeg a uprace rozpracované súbory",
               not ffmpeg_bezi and not zvysky, (kod, ffmpeg_bezi, zvysky))


def zmeraj_hlasitost(subor: Path, stopa: str = "a:0") -> dict:
    """Hlasitosť stopy podľa EBU R128 (I, LRA, skutočná špička) – nezávisle od Komety."""
    r = subprocess.run([FF, "-hide_banner", "-nostdin", "-nostats", "-vn", "-sn", "-dn", "-i", str(subor),
                        "-filter_complex", f"[0:{stopa}]ebur128=peak=true:framelog=quiet[x]", "-map", "[x]",
                        "-f", "null", "-"], capture_output=True, text=True)
    m = {}
    for riadok in r.stderr.split("Summary:")[-1].splitlines():
        for k, kluc in (("I:", "i"), ("LRA:", "lra"), ("Peak:", "tp")):
            if riadok.strip().startswith(k):
                m[kluc] = float(riadok.split()[1])
    return m


def md5_obrazu(subor: Path) -> str:
    """Odtlačok obrazu bez dekódovania – rovnaký len pri bitovo rovnakom obraze."""
    r = subprocess.run([FF, "-hide_banner", "-loglevel", "error", "-i", str(subor), "-map", "0:v:0", "-c", "copy",
                        "-f", "md5", "-"], capture_output=True, text=True)
    return r.stdout.strip()


def priprav_media_hlasitosti(d: Path) -> None:
    """Skúšobné súbory s nevyváženým zvukom: tichý a hlasný diel (AC-3 5.1 + AAC), film s veľkou
    dynamikou, súbor so správnou hlasitosťou a dva diely na spoločnú úpravu."""
    (d / "Seriál").mkdir(parents=True, exist_ok=True)
    (d / "Album").mkdir(parents=True, exist_ok=True)

    def ff_run(*a):
        subprocess.run([FF, "-hide_banner", "-loglevel", "error", "-y", *a], check=True)

    def diel(cesta: Path, dabing: float, original: float, vybuch: float, sekund: int = 8):
        # dabing: „dialóg“ s krátkymi „výbuchmi“ v 5.1 (najviac v strede); originál stereo
        ff_run("-f", "lavfi", "-i", f"testsrc2=s=320x240:r=25:d={sekund}",
               "-f", "lavfi", "-i", f"anoisesrc=d={sekund}:c=pink:r=48000:a={dabing}:s=5",
               "-f", "lavfi", "-i", f"anoisesrc=d={sekund}:c=pink:r=48000:a={original}:s=9",
               "-filter_complex",
               f"[1]volume='if(lt(mod(t,4),0.08),{vybuch},1)':eval=frame,"
               "pan=5.1(side)|FL=0.5*c0|FR=0.5*c0|FC=c0|LFE=0.3*c0|SL=0.3*c0|SR=0.3*c0[a];"
               "[2]pan=stereo|c0=c0|c1=c0[b]",
               "-map", "0:v", "-map", "[a]", "-map", "[b]", "-c:v", "libx264", "-preset", "ultrafast",
               "-pix_fmt", "yuv420p", "-c:a:0", "ac3", "-b:a:0", "448k", "-c:a:1", "aac", "-b:a:1", "160k",
               "-metadata:s:a:0", "language=slk", "-metadata:s:a:1", "language=eng", str(cesta))

    diel(d / "Seriál" / "E01.mkv", 0.1, 0.5, 5)  # tichý dabing (≈ −31 LUFS) s výbuchmi, originál ≈ −18
    diel(d / "Seriál" / "E02.mkv", 0.25, 0.06, 4)  # hlasnejší dabing (≈ −23), tichý originál (≈ −36)
    # už správna hlasitosť: sínus 1 kHz v oboch kanáloch s amplitúdou na −16 LUFS
    ff_run("-f", "lavfi", "-i", "testsrc2=s=320x240:r=25:d=6",
           "-f", "lavfi", "-i", "aevalsrc=0.1588*sin(2*PI*1000*t)|0.1588*sin(2*PI*1000*t):s=48000:d=6",
           "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "256k",
           str(d / "Seriál" / "hotovy.mp4"))
    # film s veľkou dynamikou na nočné pozeranie (tiché dialógy, hlasná akcia)
    ff_run("-f", "lavfi", "-i", "testsrc2=s=320x240:r=25:d=24",
           "-f", "lavfi", "-i", "anoisesrc=d=24:c=pink:r=48000:a=0.03:s=3",
           "-filter_complex", "[1]volume='if(lt(mod(t,12),4),8,1)*(0.6+0.4*sin(2*PI*3*t))':eval=frame,"
           "aformat=channel_layouts=stereo[a]",
           "-map", "0:v", "-map", "[a]", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
           "-c:a", "aac", "-b:a", "192k", str(d / "noc.mkv"))
    # dva diely na spoločnú úpravu (ako album): tichší a o 8 dB hlasnejší
    for meno, hlas in (("A.mka", 0.1), ("B.mka", 0.25)):
        ff_run("-f", "lavfi", "-i", f"anoisesrc=d=8:c=pink:r=48000:a={hlas}:s=4",
               "-af", "pan=stereo|c0=c0|c1=c0", "-c:a", "flac", str(d / "Album" / meno))
    # dlhý súbor na zrušenie počas merania
    ff_run("-f", "lavfi", "-i", "anoisesrc=d=900:c=pink:r=48000:a=0.05:s=2",
           "-af", "pan=5.1|c0=c0|c1=c0|c2=c0|c3=c0|c4=c0|c5=c0", "-c:a", "flac", "-compression_level", "0",
           str(d / "dlhy.mka"))


def konverzia_hlasitost(out: Path):
    print("Konverzia: hlasitosť zvuku (EBU R128)")
    if not FF or not FP:
        print("  FFmpeg nie je nainštalovaný – preskakujem")
        return
    d = D / "hlasitost"
    priprav_media_hlasitosti(d)
    o = Okno(D / "cfg-hlasitost", KOMETA_FFMPEG=FF, XDG_DATA_HOME=str(D / "xdg-hlasitost"))
    konverzie = D / "konverzie-hlasitost"

    def dokoncene(sekund=180):
        return o.cakaj(lambda s: all(u["stav"] not in ("caka", "bezi") for u in s["konverzia"]["ulohy"]), sekund)

    def uloha(s, nazov):
        return next(u for u in s["konverzia"]["ulohy"] if u["nazov"] == nazov)

    try:
        o.data("ulozit_nastavenia", {"outdir": str(out), "konverzia_priecinok": str(konverzie)})
        seria = d / "Seriál"
        volby = {"profil": "hlasitost", "hlasitost": -16}
        r = o.data("konverzia_nacitaj", [str(seria)], True, volby)
        po = {x["nazov"]: x for x in r["subory"]}
        e1 = po["E01.mkv"]
        skontroluj("hlasitosť: plán – obraz sa neprekóduje, AC-3 ostane AC-3, AAC ostane AAC, MKV ostane MKV",
                   not e1["prekodovat_obraz"] and e1["hlasitost"] and e1["ciel"] == "E01 (konverzia).mkv"
                   and "zvuk AC-3 5.1 (slk) → hlasitosť −16 LUFS, AC-3 448 kb/s" in e1["plan"]
                   and any(x.startswith("zvuk AAC 2.0 (eng) → hlasitosť −16 LUFS, AAC") for x in e1["plan"])
                   and any(x.startswith("obraz H.264") and x.endswith("bez zmeny") for x in e1["plan"]), e1)
        pred = {n: (zmeraj_hlasitost(seria / n, "a:0"), zmeraj_hlasitost(seria / n, "a:1")) for n in ("E01.mkv", "E02.mkv")}
        skontroluj("hlasitosť: skúšobné diely sú nevyvážené (tichý dabing, rozdiel medzi dielmi)",
                   pred["E01.mkv"][0]["i"] < -30 and pred["E01.mkv"][1]["i"] > -20
                   and pred["E02.mkv"][0]["i"] > -26 and pred["E02.mkv"][1]["i"] < -30, pred)
        hotovy = zmeraj_hlasitost(seria / "hotovy.mp4")
        vybrane = [{"cesta": po[n]["cesta"], "koren": po[n]["koren"]} for n in ("E01.mkv", "E02.mkv", "hotovy.mp4")]
        skontroluj("hlasitosť: tri súbory v poradí", o.data("konverzia_spustit", vybrane, volby) == 3)
        faza = set()

        def sleduj(s):
            for u in s["konverzia"]["ulohy"]:
                if u["stav"] == "bezi":
                    faza.add(u["text"])
            return all(u["stav"] not in ("caka", "bezi") for u in s["konverzia"]["ulohy"])
        s = o.cakaj(sleduj, 240)
        u1, u2, u3 = uloha(s, "E01.mkv"), uloha(s, "E02.mkv"), uloha(s, "hotovy.mp4")
        skontroluj("hlasitosť: oba diely hotové, súbor so správnou hlasitosťou netreba meniť",
                   u1["stav"] == "hotovo" and u2["stav"] == "hotovo" and u3["stav"] == "preskocene"
                   and "Hlasitosť už sedí" in u3["text"] and abs(hotovy["i"] + 16) < 0.5,
                   [(u["nazov"], u["stav"], u["text"]) for u in (u1, u2, u3)] + [hotovy])
        # kontrola výsledku býva krátka – keď ju sledovanie stavu nezachytí, dokáže ju nameraná
        # hlasitosť výsledku („po“ sa zapisuje až z kontroly hotového súboru)
        kontrola = "Kontrolujem hlasitosť výsledku…" in faza or all(
            h.get("po") is not None for u in (u1, u2) for h in (u.get("hlasitost") or []) if not h.get("bez_zmeny"))
        skontroluj("hlasitosť: priebeh ukazuje meranie, doladenie aj kontrolu výsledku",
                   {"Meriam hlasitosť…", "Konvertujem…"} <= faza and kontrola
                   and all(u.get("hlasitost") for u in (u1, u2)), (faza, u1.get("hlasitost")))
        for n, u in (("E01", u1), ("E02", u2)):
            vysl = seria / f"{n} (konverzia).mkv"
            st, dl = ffprobe_stopy(vysl)
            sk, en = zmeraj_hlasitost(vysl, "a:0"), zmeraj_hlasitost(vysl, "a:1")
            skontroluj(f"hlasitosť {n}: obe stopy na −16 LUFS (±1 LU), špičky pod −1 dBTP, kodeky a dĺžka ostali",
                       sk and en and abs(sk["i"] + 16) <= 1 and abs(en["i"] + 16) <= 1
                       and sk["tp"] <= -0.9 and en["tp"] <= -0.9
                       and st == [("video", "h264"), ("audio", "ac3"), ("audio", "aac")] and abs(dl - 8) < 0.3,
                       (sk, en, st, dl))
            skontroluj(f"hlasitosť {n}: obraz bitovo rovnaký ako originál (neprekódovaný)",
                       md5_obrazu(vysl) == md5_obrazu(seria / f"{n}.mkv") != "", vysl)
            h = {x["nazov"]: x for x in u["hlasitost"]}
            skontroluj(f"hlasitosť {n}: prehľad pred a po pre každú stopu",
                       set(h) == {"slk", "eng"} and all(x["po"] is not None and abs(x["po"] + 16) <= 1 for x in h.values())
                       and abs(h["slk"]["pred"] - pred[f"{n}.mkv"][0]["i"]) < 0.3 and "LUFS" in u["text"], u)
        skontroluj("hlasitosť: tichý dabing E01 – obmedzovač stiahol špičky",
                   {x["nazov"]: x for x in u1["hlasitost"]}["slk"]["obmedzenie"] > 0, u1["hlasitost"])
        skontroluj("hlasitosť: vedľa originálu (nie do priečinka pre konverzie), originály ostali",
                   not konverzie.exists() and (seria / "E01.mkv").is_file(), list(seria.iterdir()))

        # zjemnenie dynamiky na noc: menší rozsah hlasitosti, stále presne na cieľ
        noc = d / "noc.mkv"
        lra_pred = zmeraj_hlasitost(noc)["lra"]
        o.data("konverzia_spustit", [{"cesta": str(noc), "koren": str(d)}],
               {"profil": "zvuk", "hlasitost": -16, "noc": "silne"})
        s = dokoncene()
        u = uloha(s, "noc.mkv")
        m = zmeraj_hlasitost(d / "noc (konverzia).mkv") if u["stav"] == "hotovo" else {}
        skontroluj("hlasitosť: zjemnenie dynamiky na noc zmenší rozsah hlasitosti, cieľ −16 LUFS sedí",
                   bool(m) and abs(m["i"] + 16) <= 1 and m["lra"] <= lra_pred - 4
                   and md5_obrazu(d / "noc (konverzia).mkv") == md5_obrazu(noc), (u["text"], lra_pred, m))

        # celý výber spolu (ako album): rozdiel medzi dielmi ostane, spolu sedia na cieli
        alb = d / "Album"
        a0, b0 = zmeraj_hlasitost(alb / "A.mka"), zmeraj_hlasitost(alb / "B.mka")
        n = o.data("konverzia_spustit", [{"cesta": str(alb / x), "koren": str(alb)} for x in ("A.mka", "B.mka")],
                   {"profil": "hlasitost", "hlasitost": -18, "seria": "spolu", "kam": "priecinok"})
        s = dokoncene()
        ua, ub = uloha(s, "A.mka"), uloha(s, "B.mka")
        a1, b1 = (zmeraj_hlasitost(konverzie / "Album" / x) for x in ("A.mka", "B.mka"))
        spolu = 10 * math.log10((10 ** (a1["i"] / 10) + 10 ** (b1["i"] / 10)) / 2)
        skontroluj("hlasitosť: celý výber spolu – jeden posun pre všetky diely, rozdiel ostane, spolu −18 LUFS",
                   n == 2 and ua["stav"] == "hotovo" and ub["stav"] == "hotovo"
                   and abs((b1["i"] - a1["i"]) - (b0["i"] - a0["i"])) <= 0.3 and abs(spolu + 18) <= 0.6,
                   (ua["text"], ub["text"], a0, b0, a1, b1, spolu))
        skontroluj("hlasitosť: FLAC ostal FLAC, uložené do priečinka pre konverzie so štruktúrou zdroja",
                   ffprobe_stopy(konverzie / "Album" / "A.mka")[0] == [("audio", "flac")])

        # zrušenie počas merania: nič rozpracované neostane
        o.data("konverzia_vycistit")
        o.data("konverzia_spustit", [{"cesta": str(d / "dlhy.mka"), "koren": str(d)}], {"profil": "hlasitost"})
        o.cakaj(lambda s: any(u["text"] == "Meriam hlasitosť…" and u["podiel"] > 0 for u in s["konverzia"]["ulohy"]), 60)
        uid = o.data("stav")["konverzia"]["ulohy"][0]["id"]
        o.data("konverzia_zrusit", [uid])
        s = dokoncene(30)
        zvysky = [x.name for x in d.iterdir() if "kometa-konverzia" in x.name or ("dlhy" in x.name and "(konverzia)" in x.name)]
        skontroluj("hlasitosť: zrušená počas merania, bez rozpracovaných súborov",
                   s["konverzia"]["ulohy"][0]["stav"] == "zrusene" and not zvysky, (s["konverzia"]["ulohy"], zvysky))
        o.data("konverzia_vycistit")
    finally:
        o.zatvor()


def konverzia_rozhranie(o: Okno, d: Path, konverzie: Path):
    try:
        from playwright.sync_api import sync_playwright
    except ImportError:
        return
    snimky = Path(os.environ.get("KOMETA_SNIMKY", D))
    with sync_playwright() as p:
        b = p.chromium.launch()
        s = b.new_page(viewport={"width": 1280, "height": 1100})
        chyby = []
        s.on("pageerror", lambda e: chyby.append(str(e)))
        s.goto(o.url)
        s.get_by_role("button", name="Konverzia videa").first.click()
        s.get_by_role("heading", name="Konverzia videa", exact=True).wait_for(timeout=10000)
        s.get_by_label("Cesta k súboru alebo priečinku").fill(str(d / "Seriál"))
        s.get_by_role("button", name="Načítať").click()
        s.get_by_text("E01.mkv").first.wait_for(timeout=20000)
        s.get_by_text("Len zvuk na AAC").click()
        s.get_by_text("→ E01.mkv").first.wait_for(timeout=10000)
        skontroluj("rozhranie konverzie: predvolene do priečinka pre konverzie (cesta je vidieť)",
                   s.get_by_text("Konverzie sa ukladajú do").is_visible()
                   and s.get_by_text(str(konverzie), exact=True).is_visible())
        # hlasitosť: TV a mobil (−16 LUFS) – plán ukáže úpravu zvuku, obraz sa len skopíruje
        s.get_by_text("TV a mobil", exact=True).click()
        s.get_by_text("Upraví sa hlasitosť – obraz sa len skopíruje → E01.mkv").first.wait_for(timeout=10000)
        s.get_by_text("Čo ktorá voľba robí").click()
        skontroluj("rozhranie konverzie: vysvetlenie volieb hlasitosti",
                   s.get_by_text("Zjemnenie dynamiky", exact=True).is_visible()
                   and s.get_by_text("Celý výber spolu", exact=True).is_visible())
        (snimky / "konverzia.png").write_bytes(s.screenshot(full_page=True))
        s.get_by_label("Konvertovať E02.mkv").uncheck()
        s.get_by_label("Konvertovať pesnicka.opus").uncheck()
        s.get_by_role("button", name="Konvertovať (1)").click()
        s.get_by_text("Hotovo", exact=True).first.wait_for(timeout=60000)
        s.get_by_label("Hlasitosť stôp E01.mkv").wait_for(timeout=5000)
        (snimky / "konverzia-hotovo.png").write_bytes(s.screenshot(full_page=True))
        prehlad = s.get_by_label("Hlasitosť stôp E01.mkv").inner_text()
        vysl = konverzie / "Seriál" / "S01" / "E01.mkv"
        st, _ = ffprobe_stopy(vysl)
        m = zmeraj_hlasitost(vysl) if vysl.is_file() else {}
        skontroluj("rozhranie konverzie: profil, hlasitosť −16 LUFS a priečinok pre konverzie (obraz skopírovaný, zvuk AAC)",
                   st[:2] == [("video", st[0][1]), ("audio", "aac")] and st[0][1] != "h264"
                   and bool(m) and abs(m["i"] + 16) <= 1, (st, m))
        skontroluj("rozhranie konverzie: prehľad hlasitosti pred a po", "→" in prehlad and "LUFS" in prehlad, prehlad)
        skontroluj("rozhranie konverzie bez chýb JavaScriptu", not chyby, chyby)
        b.close()

def ffprobe_znacky(subor: Path) -> tuple:
    """Značky (kľúče malými písmenami), stopy (druh, kodek, obal) a dĺžka – nezávisle od Komety."""
    r = subprocess.run([FP, "-v", "error", "-print_format", "json", "-show_streams", "-show_format", str(subor)],
                       capture_output=True, text=True)
    j = json.loads(r.stdout or "{}")
    z = {}
    for x in j.get("streams", []):
        if x.get("codec_type") == "audio":
            z.update({k.lower(): v for k, v in x.get("tags", {}).items()})
    z.update({k.lower(): v for k, v in j.get("format", {}).get("tags", {}).items()})
    stopy = [(x["codec_type"], x["codec_name"], x.get("disposition", {}).get("attached_pic", 0))
             for x in j.get("streams", [])]
    return z, stopy, float(j.get("format", {}).get("duration", 0) or 0)


def zmeraj_spolu(subory: list) -> float:
    """Hlasitosť skladieb zahraných za sebou (filter concat + ebur128) – nezávislé meranie albumu."""
    a = [FF, "-hide_banner", "-nostdin", "-nostats"]
    for x in subory:
        a += ["-i", str(x)]
    graf = "".join(f"[{i}:a:0]" for i in range(len(subory))) + f"concat=n={len(subory)}:v=0:a=1,ebur128=framelog=quiet[x]"
    r = subprocess.run(a + ["-filter_complex", graf, "-map", "[x]", "-f", "null", "-"], capture_output=True, text=True)
    for riadok in r.stderr.split("Summary:")[-1].splitlines():
        if riadok.strip().startswith("I:"):
            return float(riadok.split()[1])
    return float("nan")


def md5_zvuku(subor: Path) -> str:
    """Odtlačok dekódovaného zvuku – rovnaký len pri bitovo rovnakom zvuku."""
    r = subprocess.run([FF, "-hide_banner", "-loglevel", "error", "-i", str(subor), "-map", "0:a:0", "-f", "md5", "-"],
                       capture_output=True, text=True)
    return r.stdout.strip()


ALBUM_ZVUKU = [
    # (súbor, názov, amplitúda ružového šumu, sekúnd) – hlasná, veľmi tichá a stredná skladba
    ("01 Usvit.flac", "Úsvit nad Tatrami", 0.8, 7),
    ("02 Polnoc.flac", "Polnoc: čas? snov", 0.12, 6),
    ("03 Kometa.flac", "Kométa*", 0.35, 8),
]


def priprav_album_zvuku(d: Path) -> Path:
    """Vymyslený album „Hviezdny prach“ (Zlatá Kométa): tri skladby FLAC s rôznou hlasitosťou, značkami a obalom;
    skladba iného albumu v ďalšom priečinku; dlhé súbory na súbežný prevod a zrušenie."""
    hudba = d / "Hudba"
    alb = hudba / "Zlatá Kométa - Hviezdny prach"
    ine = hudba / "Iný album"
    for x in (alb, ine, d / "dlhe"):
        x.mkdir(parents=True, exist_ok=True)

    def ff_run(*a):
        subprocess.run([FF, "-hide_banner", "-loglevel", "error", "-y", *a], check=True)

    ff_run("-f", "lavfi", "-i", "testsrc2=s=320x320", "-frames:v", "1", str(d / "obal.jpg"))
    ff_run("-f", "lavfi", "-i", "mandelbrot=s=300x300", "-frames:v", "1", str(d / "iny-obal.png"))
    for i, (subor, nazov, a, sek) in enumerate(ALBUM_ZVUKU, 1):
        ff_run("-f", "lavfi", "-i", f"anoisesrc=d={sek}:c=pink:r=44100:a={a}:s={i}", "-i", str(d / "obal.jpg"),
               "-map", "0:a", "-map", "1:v", "-af", "pan=stereo|c0=c0|c1=c0", "-c:a", "flac", "-sample_fmt", "s16",
               "-c:v", "copy",
               "-disposition:v", "attached_pic", "-metadata", f"title={nazov}", "-metadata", "artist=Zlatá Kométa",
               "-metadata", "album_artist=Zlatá Kométa", "-metadata", "album=Hviezdny prach", "-metadata", "date=2024",
               "-metadata", "genre=Pop", "-metadata", f"track={i}/3", "-metadata", "disc=1", str(alb / subor))
    # iný album (24 bit, 48 kHz) bez obalu v súbore – obal je v priečinku (folder.jpg)
    ff_run("-f", "lavfi", "-i", "anoisesrc=d=5:c=pink:r=48000:a=0.2:s=7", "-af", "pan=stereo|c0=c0|c1=c0",
           "-c:a", "flac", "-metadata", "title=Strieborná", "-metadata", "artist=Strieborný Mesiac",
           "-metadata", "album=Iný album", "-metadata", "track=1", str(ine / "01 Strieborna.flac"))
    shutil.copy(d / "obal.jpg", ine / "folder.jpg")
    for n in (1, 2):
        ff_run("-f", "lavfi", "-i", f"anoisesrc=d=600:c=pink:r=44100:a=0.1:s={n}", "-c:a", "flac",
               "-compression_level", "0", str(d / "dlhe" / f"dlhy{n}.flac"))
    return hudba


def konverzia_zvuku(out: Path):
    print("Konverzia zvuku (formáty, značky, obal, triedenie, ReplayGain, EBU R128)")
    if not FF or not FP:
        print("  FFmpeg nie je nainštalovaný – preskakujem")
        return
    d = D / "zvuk"
    hudba = priprav_album_zvuku(d)
    alb = hudba / "Zlatá Kométa - Hviezdny prach"
    konverzie = D / "konverzie-zvuk"
    (d / "obrazok.txt").write_text(str(d / "iny-obal.png") + "\n", encoding="utf-8")
    (d / "vyber.txt").write_text(str(hudba) + "\n", encoding="utf-8")
    o = Okno(D / "cfg-zvuk", KOMETA_FFMPEG=FF, XDG_DATA_HOME=str(D / "xdg-zvuk"),
             KOMETA_SKUSKA_VYBER=str(d / "vyber.txt"), KOMETA_SKUSKA_OBRAZOK=str(d / "obrazok.txt"))

    def dokoncene(sekund=180):
        return o.cakaj(lambda s: all(u["stav"] not in ("caka", "bezi") for u in s["zvuk"]["ulohy"]), sekund)

    def spusti(subory, volby, sekund=180):
        o.data("zvuk_vycistit")
        n = o.data("zvuk_spustit", subory, volby)
        s = dokoncene(sekund)
        return n, {u["nazov"]: u for u in s["zvuk"]["ulohy"]}

    def rg(text):
        return float(text.split()[0])

    try:
        o.data("ulozit_nastavenia", {"outdir": str(out), "konverzia_priecinok": str(konverzie)})
        i = o.data("zvuk_info")
        skontroluj("zvuk: FFmpeg a kodéry LAME, Opus, Vorbis", i["ffmpeg"] and all(i["kodery"].values())
                   and 1 <= i["jadra"] <= 8 and i["priecinok"] == str(konverzie), i)
        cesty = o.data("zvuk_vybrat", True)
        r = o.data("zvuk_nacitaj", cesty, True)
        po = {x["nazov"]: x for x in r["subory"]}
        skontroluj("zvuk: načítané skladby aj z podpriečinkov (bez obrázkov)",
                   sorted(po) == ["01 Strieborna.flac", "01 Usvit.flac", "02 Polnoc.flac", "03 Kometa.flac"], sorted(po))
        u1 = po["01 Usvit.flac"]
        z1 = u1["znacky"]
        skontroluj("zvuk: formát, dĺžka, značky a obal zo súboru",
                   u1["format"] == "FLAC 44,1 kHz 16 bit" and abs(u1["trvanie"] - 7) < 0.1 and u1["obal"] == "subor"
                   and z1["interpret"] == "Zlatá Kométa" and z1["album"] == "Hviezdny prach" and z1["cislo"] == 1
                   and z1["skladieb"] == 3 and z1["rok"] == "2024" and z1["nazov"] == "Úsvit nad Tatrami", u1)
        skontroluj("zvuk: obal z priečinka (folder.jpg)", po["01 Strieborna.flac"]["obal"] == "priecinok",
                   po["01 Strieborna.flac"])
        n = o.data("zvuk_obal", u1["cesta"])
        skontroluj("zvuk: náhľad obalu", (n["nahlad"] or "").startswith("data:image/jpeg;base64,") and n["zdroj"] == "subor",
                   str(n)[:200])
        z = o.data("zvuk_znacky_z_nazvu", [u1["cesta"], po["02 Polnoc.flac"]["cesta"]], "{cislo} {nazov}")
        skontroluj("zvuk: značky z názvu súboru podľa vzoru",
                   z[0]["cislo"] == 1 and z[0]["nazov"] == "Usvit" and z[1]["cislo"] == 2, z)
        album = [po[x[0]] for x in ALBUM_ZVUKU]
        vsetky = album + [po["01 Strieborna.flac"]]
        zoznam = [{"cesta": x["cesta"], "koren": x["koren"], "znacky": x["znacky"]} for x in vsetky]
        vzor = {"pomenovanie": "vzor", "vzor": "{interpret}/{album} ({rok})/{cislo} - {nazov}"}
        p = {x["cesta"]: x for x in o.data("zvuk_plan", zoznam, {"format": "mp3", **vzor})["subory"]}
        p2 = p[album[1]["cesta"]]
        skontroluj("zvuk: plán – triedenie podľa vzoru, zakázané znaky vo Windows sa nahradia, prekódovanie",
                   p2["ciel"].replace("\\", "/") == "Zlatá Kométa/Hviezdny prach (2024)/02 - Polnoc - čas snov.mp3"
                   and p2["postup"] == "prekodovat" and "MP3 VBR V2" in p2["popis"]
                   and p[vsetky[3]["cesta"]]["ciel"].replace("\\", "/") == "Strieborný Mesiac/Iný album/01 - Strieborná.mp3", p)
        p = o.data("zvuk_plan", zoznam[:1], {"format": "flac"})["subory"][0]
        skontroluj("zvuk: FLAC → FLAC sa neprekóduje (len značky)", p["postup"] == "kopia" and "bez prekódovania" in p["popis"], p)
        p = o.data("zvuk_plan", zoznam[:1], {"format": "mp3", "pomenovanie": "vzor", "vzor": "{autor}/{nazov}"})
        skontroluj("zvuk: chyba vo vzore sa povie", "{autor}" in (p["chyba_vzoru"] or ""), p)

        # nezávislé meranie zdrojov
        zdroje = [alb / x[0] for x in ALBUM_ZVUKU]
        pred = {x.name: zmeraj_hlasitost(x) for x in zdroje}
        pred["01 Strieborna.flac"] = zmeraj_hlasitost(hudba / "Iný album" / "01 Strieborna.flac")
        i_album = zmeraj_spolu(zdroje)
        priemer = sum(pred[x.name]["i"] for x in zdroje) / 3
        skontroluj("zvuk: skúšobný album – skladby majú rôznu hlasitosť, album ≠ priemer skladieb",
                   pred["01 Usvit.flac"]["i"] - pred["02 Polnoc.flac"]["i"] > 12 and abs(i_album - priemer) > 3,
                   (pred, i_album, priemer))

        # MP3 V2 + ReplayGain, triedenie podľa vzoru, viac naraz
        n, ulohy = spusti(zoznam, {"format": "mp3", **vzor, "hlasitost": "replaygain", "naraz": 4})
        skontroluj("zvuk MP3: všetky hotové", n == 4 and all(u["stav"] == "hotovo" for u in ulohy.values()),
                   [(u["nazov"], u["stav"], u["text"]) for u in ulohy.values()])
        k = konverzie / "Zlatá Kométa" / "Hviezdny prach (2024)"
        mp3 = [k / "01 - Úsvit nad Tatrami.mp3", k / "02 - Polnoc - čas snov.mp3", k / "03 - Kométa.mp3"]
        ine = konverzie / "Strieborný Mesiac" / "Iný album" / "01 - Strieborná.mp3"
        skontroluj("zvuk MP3: roztriedené podľa vzoru", all(x.is_file() for x in mp3 + [ine]),
                   sorted(str(x) for x in konverzie.rglob("*")))
        znacky = [ffprobe_znacky(x) for x in mp3]
        z, st, dl = znacky[1]
        skontroluj("zvuk MP3: značky, obal a dĺžka", z.get("title") == "Polnoc: čas? snov" and z.get("artist") == "Zlatá Kométa"
                   and z.get("album") == "Hviezdny prach" and z.get("track") == "2/3" and z.get("date", "").startswith("2024")
                   and ("audio", "mp3", 0) in st and ("video", "mjpeg", 1) in st and abs(dl - 6) < 0.15, (z, st, dl))
        sedi = all(re.fullmatch(r"-?\d+\.\d\d dB", zz.get("replaygain_track_gain", "")) for zz, _, _ in znacky)
        odchylky = [abs(rg(zz["replaygain_track_gain"]) - (-18 - pred[x[0]]["i"])) for (zz, _, _), x in zip(znacky, ALBUM_ZVUKU)]
        skontroluj("zvuk MP3: ReplayGain skladby = −18 LUFS − nezávislé meranie (±0,15 dB), formát „-6.48 dB“",
                   sedi and max(odchylky) <= 0.15, (odchylky, [zz.get("replaygain_track_gain") for zz, _, _ in znacky]))
        albumy = {zz.get("replaygain_album_gain") for zz, _, _ in znacky}
        a_gain = rg(next(iter(albumy)))
        skontroluj("zvuk MP3: rovnaký album gain na všetkých skladbách albumu = −18 − hlasitosť albumu za sebou (±0,3 dB)",
                   len(albumy) == 1 and abs(a_gain - (-18 - i_album)) <= 0.3 and abs(a_gain - (-18 - priemer)) > 2,
                   (albumy, i_album, priemer))
        z4 = ffprobe_znacky(ine)[0]
        spicky = [float(zz["replaygain_track_peak"]) for zz, _, _ in znacky]
        skontroluj("zvuk MP3: iný album má vlastný album gain, špičky ako lineárna skutočná špička",
                   z4.get("replaygain_album_gain") == z4.get("replaygain_track_gain") != next(iter(albumy))
                   and all(abs(sp - 10 ** (pred[x[0]]["tp"] / 20)) < 0.02 for sp, x in zip(spicky, ALBUM_ZVUKU))
                   and float(znacky[0][0]["replaygain_album_peak"]) == max(spicky), (z4, spicky))
        skontroluj("zvuk MP3: obal z priečinka sa vložil do skladby bez obalu", ("video", "mjpeg", 1) in ffprobe_znacky(ine)[1])
        u = ulohy["02 Polnoc.flac"]
        skontroluj("zvuk MP3: prehľad ReplayGain v úlohe", u["hlasitost"] and u["hlasitost"]["zisk_albumu"] is not None
                   and "ReplayGain" in u["text"] and u["postup"] == "prekodovat", u)

        # Opus + ReplayGain → len R128_* (Q7.8 voči −23 LUFS)
        n, ulohy = spusti(zoznam[:3], {"format": "opus", "hlasitost": "replaygain"})
        ko = konverzie / "Hudba" / "Zlatá Kométa - Hviezdny prach"
        opus = [ko / x[0].replace(".flac", ".opus") for x in ALBUM_ZVUKU]
        zo = [ffprobe_znacky(x) for x in opus]
        r128 = [int(zz.get("r128_track_gain", "x")) if zz.get("r128_track_gain", "").lstrip("-").isdigit() else None
                for zz, _, _ in zo]
        skontroluj("zvuk Opus: štruktúra zdroja, R128_TRACK_GAIN = (−23 − I) × 256 (±0,15 dB), bez REPLAYGAIN_*",
                   all(x.is_file() for x in opus) and None not in r128
                   and all(abs(q / 256 - (-23 - pred[x[0]]["i"])) <= 0.15 for q, x in zip(r128, ALBUM_ZVUKU))
                   and not any(k.startswith("replaygain") for zz, _, _ in zo for k in zz), (r128, zo[0][0]))
        skontroluj("zvuk Opus: rovnaký R128_ALBUM_GAIN, obal, kodek Opus",
                   len({zz.get("r128_album_gain") for zz, _, _ in zo}) == 1
                   and abs(int(zo[0][0]["r128_album_gain"]) / 256 - (-23 - i_album)) <= 0.3
                   and all(("audio", "opus", 0) in st and ("video", "mjpeg", 1) in st for _, st, _ in zo), zo)

        # AAC (M4A) + ReplayGain: voľné atómy com.apple.iTunes:replaygain_*
        n, ulohy = spusti(zoznam[:1], {"format": "aac", "aac": 192, "hlasitost": "replaygain"})
        za, sta, _ = ffprobe_znacky(ko / "01 Usvit.m4a")
        skontroluj("zvuk AAC: M4A so značkami, obalom a ReplayGain",
                   ("audio", "aac", 0) in sta and ("video", "mjpeg", 1) in sta and za.get("title") == "Úsvit nad Tatrami"
                   and abs(rg(za.get("replaygain_track_gain", "99 dB")) - (-18 - pred["01 Usvit.flac"]["i"])) <= 0.15
                   and "replaygain_album_gain" in za, (za, sta))
        (ko / "01 Usvit.m4a").unlink()  # ALAC nižšie má tiež príponu M4A

        # WMA (značky zapíše FFmpeg, obal vlastný zápis WM/Picture) a Ogg Vorbis
        n, ulohy = spusti(zoznam[1:2], {"format": "wma", "hlasitost": "replaygain"})
        zw, stw, _ = ffprobe_znacky(ko / "02 Polnoc.wma")
        skontroluj("zvuk WMA: značky, ReplayGain a obal (WM/Picture)",
                   ("audio", "wmav2", 0) in stw and ("video", "mjpeg", 1) in stw and zw.get("title") == "Polnoc: čas? snov"
                   and zw.get("album") == "Hviezdny prach" and zw.get("track", "").startswith("2")
                   and abs(rg(zw.get("replaygain_track_gain", "99 dB")) - (-18 - pred["02 Polnoc.flac"]["i"])) <= 0.15,
                   (zw, stw, [(u["stav"], u["text"]) for u in ulohy.values()]))
        n, ulohy = spusti(zoznam[2:3], {"format": "vorbis", "vorbis": 4})
        zv, stv, _ = ffprobe_znacky(ko / "03 Kometa.ogg")
        skontroluj("zvuk Ogg Vorbis: značky a obal", ("audio", "vorbis", 0) in stv and ("video", "mjpeg", 1) in stv
                   and zv.get("title") == "Kométa*" and zv.get("artist") == "Zlatá Kométa", (zv, stv))

        # ALAC + úprava EBU R128 po skladbách na −16 LUFS
        n, ulohy = spusti(zoznam[:3], {"format": "alac", "hlasitost": "r128", "ciel": -16})
        alac = [ko / x[0].replace(".flac", ".m4a") for x in ALBUM_ZVUKU]
        po_ = [zmeraj_hlasitost(x) if x.is_file() else {} for x in alac]
        skontroluj("zvuk ALAC: úprava EBU R128 – každá skladba na −16 LUFS (±1 LU), bez starých ReplayGain",
                   all(m and abs(m["i"] + 16) <= 1 and m["tp"] <= -0.5 for m in po_)
                   and all(ffprobe_znacky(x)[1][0][:2] == ("audio", "alac") for x in alac)
                   and not any(k.startswith("replaygain") for k in ffprobe_znacky(alac[0])[0]),
                   (po_, [(u["stav"], u["text"]) for u in ulohy.values()]))
        u = ulohy["02 Polnoc.flac"]
        skontroluj("zvuk ALAC: prehľad pred a po v úlohe", u["hlasitost"] and abs(u["hlasitost"]["po"] + 16) <= 1
                   and abs(u["hlasitost"]["pred"] - pred["02 Polnoc.flac"]["i"]) < 0.3 and "LUFS" in u["text"], u)

        # WAV + úprava EBU R128 podľa albumu na −18 LUFS: jeden posun, rozdiely ostanú
        n, ulohy = spusti(zoznam[:3], {"format": "wav", "hlasitost": "r128", "ciel": -18, "album": True})
        wav = [ko / x[0].replace(".flac", ".wav") for x in ALBUM_ZVUKU]
        po_ = [zmeraj_hlasitost(x) if x.is_file() else {} for x in wav]
        posuny = [m["i"] - pred[x[0]]["i"] for m, x in zip(po_, ALBUM_ZVUKU)] if all(po_) else []
        skontroluj("zvuk WAV: album na −18 LUFS jedným posunom (rozdiely skladieb ostali)",
                   len(posuny) == 3 and max(posuny) - min(posuny) <= 0.3 and abs(zmeraj_spolu(wav) + 18) <= 0.5,
                   (posuny, [(u["stav"], u["text"]) for u in ulohy.values()]))
        zw, stw, dlw = ffprobe_znacky(wav[1])
        skontroluj("zvuk WAV: 16 bit, značky a dĺžka", ("audio", "pcm_s16le", 0) in stw and zw.get("title") == "Polnoc: čas? snov"
                   and zw.get("album") == "Hviezdny prach" and abs(dlw - 6) < 0.05, (zw, stw, dlw))

        # FLAC → FLAC bez zmeny zvuku: kópia, len upravené značky a iný obal (vedľa originálu)
        upravene = dict(album[0]["znacky"], album="Hviezdny prach (remaster)")
        obal = o.data("zvuk_obal_vybrat")
        n, ulohy = spusti([{"cesta": album[0]["cesta"], "koren": album[0]["koren"], "znacky": upravene,
                            "obal": {"subor": obal["cesta"]}}], {"format": "flac", "kam": "vedla"})
        kopia = alb / "01 Usvit (konverzia).flac"
        zk, stk, _ = ffprobe_znacky(kopia)
        skontroluj("zvuk FLAC: bez prekódovania (zvuk bitovo rovnaký), nové značky a obal zo súboru, vedľa originálu",
                   ulohy["01 Usvit.flac"]["postup"] == "kopia" and md5_zvuku(kopia) == md5_zvuku(zdroje[0]) != ""
                   and zk.get("album") == "Hviezdny prach (remaster)" and ("video", "png", 1) in stk
                   and obal["nahlad"].startswith("data:image/jpeg"), (ulohy["01 Usvit.flac"], zk, stk))

        # značky do originálov len s potvrdením
        orig = d / "original.flac"
        shutil.copy(zdroje[2], orig)
        nove = dict(album[2]["znacky"], nazov="Kométa (nový názov)")
        r = o.volaj("zvuk_ulozit_znacky", [{"cesta": str(orig), "znacky": nove}], False)
        skontroluj("zvuk: značky do originálov bez potvrdenia odmietne", not r["ok"]
                   and ffprobe_znacky(orig)[0].get("title") == "Kométa*", r)
        r = o.data("zvuk_ulozit_znacky", [{"cesta": str(orig), "znacky": nove}], True)
        zo2, sto2, _ = ffprobe_znacky(orig)
        skontroluj("zvuk: značky do originálu po potvrdení (zvuk aj obal ostali)",
                   r["ulozene"] == 1 and zo2.get("title") == "Kométa (nový názov)" and ("video", "mjpeg", 1) in sto2
                   and md5_zvuku(orig) == md5_zvuku(zdroje[2]), (r, zo2))

        # súbežný prevod a zrušenie: oba dlhé súbory bežia naraz, zrušia sa počas merania
        dlhe = [{"cesta": str(d / "dlhe" / f"dlhy{n}.flac"), "koren": str(d / "dlhe")} for n in (1, 2)]
        o.data("zvuk_vycistit")
        o.data("zvuk_spustit", dlhe, {"format": "mp3", "hlasitost": "replaygain", "naraz": 2})
        s = o.cakaj(lambda s: sum(u["stav"] == "bezi" and u["podiel"] > 0 for u in s["zvuk"]["ulohy"]) == 2, 60)
        naraz = sum(u["stav"] == "bezi" for u in s["zvuk"]["ulohy"])
        o.data("zvuk_zrusit", [u["id"] for u in s["zvuk"]["ulohy"]])
        s = dokoncene(30)
        zvysky = [x.name for x in (konverzie / "dlhe").rglob("*")] if (konverzie / "dlhe").exists() else []
        skontroluj("zvuk: dva súbory naraz, zrušené počas merania bez rozpracovaných súborov",
                   naraz == 2 and all(u["stav"] == "zrusene" for u in s["zvuk"]["ulohy"]) and not zvysky,
                   (naraz, s["zvuk"]["ulohy"], zvysky))
        o.data("zvuk_vycistit")
        konverzia_zvuku_rozhranie(o, hudba, konverzie)
    finally:
        o.zatvor()


def konverzia_zvuku_rozhranie(o: Okno, hudba: Path, konverzie: Path):
    try:
        from playwright.sync_api import sync_playwright
    except ImportError:
        return
    snimky = Path(os.environ.get("KOMETA_SNIMKY", D))
    with sync_playwright() as p:
        b = p.chromium.launch()
        s = b.new_page(viewport={"width": 1280, "height": 1200})
        chyby = []
        s.on("pageerror", lambda e: chyby.append(str(e)))
        s.goto(o.url)
        s.get_by_role("button", name="Konverzia zvuku").first.click()
        s.get_by_role("heading", name="Konverzia zvuku", exact=True).wait_for(timeout=10000)
        s.get_by_label("Cesta k zvukovému súboru alebo priečinku").fill(str(hudba / "Iný album"))
        s.get_by_role("button", name="Načítať").click()
        s.get_by_text("01. Strieborný Mesiac – Strieborná").wait_for(timeout=20000)
        s.get_by_text("Opus", exact=True).click()
        s.get_by_role("radiogroup", name="Hlasitosť").get_by_text("ReplayGain", exact=True).click()
        s.get_by_text("→ Iný album/01 Strieborna.opus").wait_for(timeout=10000)
        s.get_by_role("img", name="Obal 01 Strieborna.flac").wait_for(timeout=10000)
        s.get_by_label("Upraviť značky 01 Strieborna.flac").click()
        s.get_by_role("group", name="Značky 01 Strieborna.flac").get_by_label("Názov").fill("Strieborná noc")
        s.get_by_role("group", name="Značky 01 Strieborna.flac").get_by_label("Názov").press("Tab")
        s.get_by_text("Podľa značiek", exact=True).click()
        s.get_by_text("Ukážka: Strieborný Mesiac/Iný album/01 - Strieborná noc.opus").wait_for(timeout=10000)
        s.get_by_text("Čo zvoliť").click()
        skontroluj("rozhranie zvuku: porovnanie ReplayGain a úpravy EBU R128",
                   s.get_by_role("heading", name="ReplayGain").is_visible()
                   and s.get_by_role("heading", name="Úprava EBU R128").is_visible())
        (snimky / "konverzia-zvuku.png").write_bytes(s.screenshot(full_page=True))
        s.get_by_role("button", name="Konvertovať (1)").click()
        s.get_by_text("Hotovo", exact=True).first.wait_for(timeout=60000)
        s.get_by_label("Hlasitosť 01 Strieborna.flac").wait_for(timeout=5000)
        (snimky / "konverzia-zvuku-hotovo.png").write_bytes(s.screenshot(full_page=True))
        vysl = konverzie / "Strieborný Mesiac" / "Iný album" / "01 - Strieborná noc.opus"
        z, st, _ = ffprobe_znacky(vysl) if vysl.is_file() else ({}, [], 0)
        skontroluj("rozhranie zvuku: výber formátu, úprava značky, triedenie a prevod do Opus s R128",
                   ("audio", "opus", 0) in st and z.get("title") == "Strieborná noc" and "r128_track_gain" in z,
                   (sorted(str(x) for x in konverzie.rglob("*.opus")), z, st))
        skontroluj("rozhranie zvuku bez chýb JavaScriptu", not chyby, chyby)
        b.close()


def prechod_osnovy(o: Okno, pr: Path, out: Path):
    """Lekcie, ktoré sa prepínajú kliknutím na tej istej stránke: Kometa prejde osnovu v prehliadači."""
    import threading
    from playwright.sync_api import sync_playwright

    def na_pozadi(metoda, *args):
        vysledok = {}
        t = threading.Thread(target=lambda: vysledok.update(r=o.data(metoda, *args)), daemon=True)
        t.start()
        return t, vysledok

    def most(s, kym, limit=90):
        koniec = time.time() + limit
        while not kym() and time.time() < koniec:
            for f in sorted(pr.glob("poziadavka-*.js")):
                n = f.stem.split("-")[1]
                js = f.read_text(encoding="utf-8")
                f.unlink()
                try:
                    r = s.evaluate(js)
                except Exception as e:  # noqa: BLE001 – chyba stránky ide späť ako odpoveď
                    r = {"chyba": str(e)}
                (pr / f"odpoved-{n}.tmp").write_text(json.dumps(r), encoding="utf-8")
                (pr / f"odpoved-{n}.tmp").rename(pr / f"odpoved-{n}.json")
            time.sleep(0.03)

    adresa = BASE + "/portal/spa/course-progress"
    (pr / "adresa.txt").write_text(adresa)
    (pr / "most").write_text("1")
    try:
        with sync_playwright() as p:
            b = p.chromium.launch()
            s = b.new_page(viewport={"width": 1280, "height": 900})
            s.route("**/player.vimeo.com/**", lambda r: r.fulfill(status=204, body=""))
            s.goto(adresa)
            t, r = na_pozadi("kurz_nacitat")
            most(s, lambda: not t.is_alive())
            k = r.get("r") or {}
            skontroluj("bežné načítanie spozná osnovu, ktorá nie je z odkazov (4 riadky s dĺžkou)",
                       k.get("riadkov_osnovy") == 4, k.get("riadkov_osnovy"))
            o.data("kurz_prejst", k.get("nazov", ""))
            most(s, lambda: not o.data("kurz_prechod")["stav"]["bezi"])
            st = o.data("kurz_prechod")
            k = st["kurz"] or {}
            prehlad = [(x["nazov"], [(l["nazov"], l["druh"], l["odporucana"]) for l in x["lekcie"]]) for x in k.get("kapitoly", [])]
            skontroluj("prechod osnovy: video, text s materiálom a test v kapitolách", prehlad == [
                ("I. Prehľad kuchyne a jej praktické využitie", [
                    ("Ako používať nože a dosky?", "video", True),
                    ("Ktoré hrnce a panvice patria medzi najpoužívanejšie", "text", True),
                    ("Prehľad nástrojov (PDF)", "material", True)]),
                ("II. Polievky, omáčky a pokročilé techniky", [
                    ("Ako uvariť vývar?", "video", True),
                    ("Priebežný test", "test", True)]),
            ] and st["stav"]["hotovo"] == 4 and not st["stav"]["chyba"], (prehlad, st["stav"]))
            l = [x for kap in k.get("kapitoly", []) for x in kap["lekcie"]]
            skontroluj("video lekcie: adresa prehrávača z otvorenej lekcie, dĺžky z osnovy",
                       [x["zdroj"] for x in l if x["druh"] == "video"]
                       == ["https://player.vimeo.com/video/111?h=aa", "https://player.vimeo.com/video/222?h=bb"]
                       and [x["dlzka"] for x in l if x["druh"] != "material"] == ["26:40", "20 minút", "44:11", "20 minút"], l)
            b.close()
        # texty, test a materiál (videá Vimea sa v skúške nesťahujú)
        bez_videi = dict(k, kapitoly=[dict(x, lekcie=[y for y in x["lekcie"] if y["druh"] != "video"]) for x in k["kapitoly"]])
        r = o.data("kurz_stiahnut", bez_videi, "video")
        koren = out / "KURZY" / "Kurz varenia v praxi"
        text = koren / "01 I. Prehľad kuchyne a jej praktické využitie" / "01 Ktoré hrnce a panvice patria medzi najpoužívanejšie.html"
        test = koren / "02 II. Polievky, omáčky a pokročilé techniky" / "01 Priebežný test.html"
        skontroluj("text a test lekcie uložené ako stránky HTML v priečinkoch kapitol", r["texty"] == 2 and r["pridane"] == 1
                   and "Liatina, nerez a smalt" in text.read_text(encoding="utf-8")
                   and "Otázka 1" in test.read_text(encoding="utf-8") and "<script" not in text.read_text(encoding="utf-8"),
                   (r, sorted(str(x.relative_to(out)) for x in koren.rglob("*"))) if koren.exists() else r)
        meno = "02 Prehľad nástrojov (PDF).pdf"
        s2 = o.cakaj(lambda s: any(x["nazov"] == meno and x["stav"] in ("hotovo", "chyba") for x in s["polozky"]), 30)
        mat = next((x for x in s2["polozky"] if x["nazov"] == meno), {})
        skontroluj("materiál z textovej lekcie stiahnutý s prihlásením", mat["stav"] == "hotovo"
                   and (koren / "01 I. Prehľad kuchyne a jej praktické využitie" / "02 Prehľad nástrojov (PDF).pdf").read_bytes() == MATERIAL_PDF, mat)
    finally:
        (pr / "most").unlink(missing_ok=True)


def priprav_modely_prekladu() -> Path:
    """Katalóg malých modelov pre napodobené vydanie IRIS; vráti cestu ku katalógu JSON."""
    mala = (TESTDATA_PREKLAD / "mala-int8.iris").read_bytes()
    mala_f32 = (TESTDATA_PREKLAD / "mala-f32.iris").read_bytes()
    velky = os.urandom(4 << 20)
    MODELY_IRIS.update({"skuska-ru-cs-int8.iris": mala, "skuska-cs-sk-int8.iris": mala_f32,
                        "skuska-ru-en-int8.iris": velky, "skuska-ru-pl-int8.iris": mala})

    def m(par, subor, data, sha=None, od="Helsinki-NLP", model="OPUS-MT skuska"):
        return {"par": par, "subor": subor, "velkost": len(data), "sha256": sha or hashlib.sha256(data).hexdigest(),
                "od": od, "model": model, "licencia": "CC BY 4.0"}
    katalog = [m("ru-cs", "skuska-ru-cs-int8.iris", mala),
               m("cs-sk", "skuska-cs-sk-int8.iris", mala_f32, od="Allegro", model="MultiSlav skuska"),
               m("ru-en", "skuska-ru-en-int8.iris", velky),
               # zlý súčet v katalógu: stiahnutý súbor sa musí zmazať
               m("ru-pl", "skuska-ru-pl-int8.iris", mala, sha="0" * 64)]
    cesta = D / "preklad-katalog.json"
    cesta.write_text(json.dumps(katalog), encoding="utf-8")
    return cesta


def preklad_modely(out: Path):
    """Nastavenia → Preklad titulkov: katalóg, stiahnutie z napodobeného vydania IRIS s overením SHA-256,
    priebeh, zrušenie a pokračovanie, zlý súčet, model z priečinka aplikácie IRIS, odstránenie, nastavenia."""
    print("Preklad titulkov: modely IRIS")
    katalog = priprav_modely_prekladu()
    mala = MODELY_IRIS["skuska-ru-cs-int8.iris"]
    iris = D / "iris-home"
    (iris / "models").mkdir(parents=True)
    (iris / "models" / "ru-cs.iris").write_bytes(mala)                                # rovnaký súčet → použije sa
    (iris / "models" / "cs-sk.iris").write_bytes(b"x" * len(MODELY_IRIS["skuska-cs-sk-int8.iris"]))  # iný súčet
    pred = {f.name: (f.stat().st_size, f.stat().st_mtime_ns) for f in (iris / "models").iterdir()}
    cfg = D / "cfg-preklad"
    modely = cfg / "preklad" / "modely"
    o = Okno(cfg, KOMETA_PREKLAD_KATALOG=str(katalog), IRIS_HOME=str(iris))
    try:
        i = o.data("init")
        n = i["nastavenia"]
        skontroluj("preklad: nové nastavenia s predvolenými hodnotami",
                   n["preklad_zapnute"] is True and n["preklad_rezim"] == "presny" and n["preklad_priecinok"] == ""
                   and n["preklad_vlakna"] == 0 and i["funkcie"]["preklad"] is True
                   and i["preklad"]["vlakna_predvolene"] >= 1 and len(i["preklad"]["jazyky"]) == 3, (n, i.get("preklad")))
        s = o.cakaj(lambda s: not s["preklad"]["zistuje"], 20)["preklad"]
        mm = {m["par"]: m for m in s["modely"]}
        j = {x["kod"]: x for x in s["jazyky"]}
        skontroluj("preklad: model z priečinka IRIS len so zhodným súčtom (na mieste)",
                   mm["ru-cs"]["nainstalovany"] and mm["ru-cs"]["z_iris"]
                   and mm["ru-cs"]["cesta"] == str(iris / "models" / "ru-cs.iris")
                   and not mm["cs-sk"]["nainstalovany"] and not mm["ru-en"]["nainstalovany"], mm)
        skontroluj("preklad: stav jazykov (CZ pripravená, SK chýba CS → SK, EN chýba)",
                   j["cs"]["pripraveny"] and not j["sk"]["pripraveny"] and j["sk"]["chyba"] == ["cs-sk"]
                   and j["en"]["chyba"] == ["ru-en"], j)
        skontroluj("preklad: priečinok prekladov predvolene v priečinku sťahovania",
                   s["priecinok"] == str(Path(n["outdir"]) / "Preklady") and s["iny_disk"] is False, s["priecinok"])
        # CZ už je – nič sa nesťahuje; SK stiahne len CS → SK
        r = o.data("preklad_stiahnut", ["jazyk:cs"])
        skontroluj("preklad: nainštalovaný model sa nesťahuje znova", r["pridane"] == [], r)
        r = o.data("preklad_stiahnut", ["jazyk:sk"])
        skontroluj("preklad: SK stiahne len chýbajúci CS → SK, s vetou o licencii",
                   r["pridane"] == ["cs-sk"] and "od Allegro (MultiSlav), licencia CC BY 4.0" in r["vety"][0], r)
        s = o.cakaj(lambda s: not s["preklad"]["bezi"], 30)["preklad"]
        mm = {m["par"]: m for m in s["modely"]}
        stiahnuty = modely / "skuska-cs-sk-int8.iris"
        skontroluj("preklad: stiahnutý a overený model v ~/.kometa/preklad/modely",
                   mm["cs-sk"]["nainstalovany"] and not mm["cs-sk"]["z_iris"] and stiahnuty.is_file()
                   and stiahnuty.read_bytes() == MODELY_IRIS["skuska-cs-sk-int8.iris"]
                   and not (modely / "rozpracovane").exists() and "stiahnutý a overený" in s["text"], (mm["cs-sk"], s["text"]))
        # zlý súčet: rozpracovaný súbor sa zmaže, model ostane chýbať
        o.data("preklad_stiahnut", ["ru-pl"])
        s = o.cakaj(lambda s: not s["preklad"]["bezi"], 30)["preklad"]
        pl = next(m for m in s["modely"] if m["par"] == "ru-pl")
        rozpr = modely / "rozpracovane"
        zvysky = [x.name for x in rozpr.glob("skuska-ru-pl*")] if rozpr.exists() else []
        skontroluj("preklad: zlý súčet SHA-256 – chyba a nič neostane",
                   not pl["nainstalovany"] and "SHA-256" in pl["chyba"]
                   and not (modely / "skuska-ru-pl-int8.iris").exists() and not zvysky, (pl, zvysky))
        # priebeh, zrušenie a pokračovanie (pomalý server)
        o.data("preklad_stiahnut", ["jazyk:en"])
        s = o.cakaj(lambda s: any(m["par"] == "ru-en" and m["stahuje"] and m["stiahnute"] > 0
                                  for m in s["preklad"]["modely"]), 20)["preklad"]
        en = next(m for m in s["modely"] if m["par"] == "ru-en")
        skontroluj("preklad: priebeh sťahovania", en["stahuje"] and 0 < en["stiahnute"] < en["velkost"], en)
        o.data("preklad_zrusit")
        s = o.cakaj(lambda s: not s["preklad"]["bezi"], 20)["preklad"]
        en = next(m for m in s["modely"] if m["par"] == "ru-en")
        part = modely / "rozpracovane" / "skuska-ru-en-int8.iris.part"
        skontroluj("preklad: zrušenie – rozpracovaný .part ostane na pokračovanie",
                   not en["stahuje"] and not en["nainstalovany"] and part.is_file() and en["rozpracovane"] > 0
                   and "zrušené" in s["text"], (en, s["text"]))
        cesty_pred = len(CESTY)
        o.data("preklad_stiahnut", ["ru-en"])
        s = o.cakaj(lambda s: not s["preklad"]["bezi"], 30)["preklad"]
        en = next(m for m in s["modely"] if m["par"] == "ru-en")
        skontroluj("preklad: pokračovanie po zrušení a overenie",
                   en["nainstalovany"] and (modely / "skuska-ru-en-int8.iris").read_bytes() == MODELY_IRIS["skuska-ru-en-int8.iris"]
                   and not part.exists(), en)
        skontroluj("preklad: sťahuje sa len z napodobeného vydania",
                   all(c.startswith("/iris-vydanie/") for c in CESTY[cesty_pred:] if "iris" in c), CESTY[cesty_pred:])
        # odstránenie: vlastný model zmizne, model z IRIS ostane (priečinok IRIS sa nemení)
        r = o.data("preklad_odstranit", "cs-sk")
        s = o.cakaj(lambda s: not s["preklad"]["zistuje"], 20)["preklad"]
        mm = {m["par"]: m for m in s["modely"]}
        skontroluj("preklad: odstránenie stiahnutého modelu", r["zmazane"] is True and not stiahnuty.exists()
                   and not mm["cs-sk"]["nainstalovany"], (r, mm["cs-sk"]))
        r = o.data("preklad_odstranit", "ru-cs")
        s = o.cakaj(lambda s: not s["preklad"]["zistuje"], 20)["preklad"]
        mm = {m["par"]: m for m in s["modely"]}
        po = {f.name: (f.stat().st_size, f.stat().st_mtime_ns) for f in (iris / "models").iterdir()}
        skontroluj("preklad: model z aplikácie IRIS sa nemaže, do priečinka IRIS sa nezapisuje",
                   r["zmazane"] is False and mm["ru-cs"]["nainstalovany"] and mm["ru-cs"]["z_iris"] and po == pred,
                   (r, mm["ru-cs"], po))
        # súčty sa pamätajú (ďalšie spustenie ich nepočíta znova)
        pamat = json.loads((cfg / "preklad" / "overene.json").read_text(encoding="utf-8"))
        skontroluj("preklad: zapamätané súčty modelov",
                   str(modely / "skuska-ru-en-int8.iris") in pamat["subory"]
                   and str(iris / "models" / "ru-cs.iris") in pamat["subory"], list(pamat["subory"]))
        # nastavenia: spôsob prekladu, vlákna, priečinok na inom disku
        n = o.data("ulozit_nastavenia", {"preklad_rezim": "rychly", "preklad_vlakna": 2, "preklad_zapnute": False})
        skontroluj("preklad: uloženie nastavení", n["preklad_rezim"] == "rychly" and n["preklad_vlakna"] == 2
                   and n["preklad_zapnute"] is False, n)
        n = o.data("ulozit_nastavenia", {"preklad_priecinok": "/proc/kometa-preklady"})
        s = o.data("stav")["preklad"]
        skontroluj("preklad: upozornenie – priečinok prekladov na inom disku",
                   s["priecinok"] == "/proc/kometa-preklady" and s["iny_disk"] is True, s["priecinok"])
        o.data("ulozit_nastavenia", {"preklad_priecinok": "", "preklad_zapnute": True, "preklad_rezim": "presny"})
        preklad_rozhranie(o, modely)
    finally:
        o.zatvor()


def preklad_rozhranie(o: Okno, modely: Path):
    try:
        from playwright.sync_api import sync_playwright
    except ImportError:
        return
    with sync_playwright() as p:
        b = p.chromium.launch()
        s = b.new_page(viewport={"width": 1280, "height": 900})
        chyby = []
        s.on("pageerror", lambda e: chyby.append(str(e)))
        s.goto(o.url)
        s.get_by_role("button", name="Nastavenia").first.click()
        s.get_by_role("heading", name="Preklad titulkov").wait_for(timeout=10000)
        skontroluj("rozhranie prekladu: sekcia Preklad titulkov s vypínačom a stavom jazykov",
                   s.get_by_role("switch", name="Offline preklad titulkov (IRIS)").get_attribute("aria-checked") == "true"
                   and s.get_by_text("Model RU → CS (z aplikácie IRIS)", exact=True).count() == 1
                   and s.get_by_role("button", name="Stiahnuť modely – Slovenčina").count() == 1)
        s.get_by_role("radio", name="Rýchly preklad").click()
        s.wait_for_timeout(400)
        skontroluj("rozhranie prekladu: Rýchly preklad sa uloží", o.data("ulozit_nastavenia", {})["preklad_rezim"] == "rychly")
        s.get_by_role("radio", name="Presný preklad").click()
        s.get_by_role("button", name="Stiahnuť modely – Slovenčina").click()
        s.locator(".toast", has_text="licencia CC BY 4.0").first.wait_for(timeout=5000)
        s.get_by_text("Modely RU → CS (z aplikácie IRIS) + CS → SK", exact=True).wait_for(timeout=20000)
        skontroluj("rozhranie prekladu: stiahnutie modelu z napodobeného servera",
                   (modely / "skuska-cs-sk-int8.iris").is_file())
        if os.environ.get("KOMETA_SNIMKY"):
            s.locator("section", has=s.get_by_role("heading", name="Preklad titulkov")).screenshot(
                path=str(Path(os.environ["KOMETA_SNIMKY"]) / "nastavenia-preklad.png"))
        s.get_by_text("Modely (", exact=False).click()
        s.get_by_role("button", name="Odstrániť model CS → SK").click()
        s.get_by_role("button", name="Stiahnuť modely – Slovenčina").wait_for(timeout=10000)
        skontroluj("rozhranie prekladu: odstránenie modelu", not (modely / "skuska-cs-sk-int8.iris").exists())
        skontroluj("rozhranie prekladu bez chýb JavaScriptu", not chyby, chyby[:5])
        b.close()


def doinstalovanie():
    print("Doinštalovanie yt-dlp")
    cesta = "/usr/bin:/bin"  # bez /usr/local/bin – yt-dlp „chýba“
    zly = Okno(D / "cfg-inst-zly", PATH=cesta, KOMETA_YTDLP_ZAKLAD=BASE + "/zle-vydania")
    try:
        skontroluj("bez yt-dlp: okno to vie", zly.data("init")["chyba_ytdlp"] is True)
        zly.data("doinstalovat_ytdlp")
        s = zly.cakaj(lambda s: not s["nastroje"]["instaluje"], 20)
        skontroluj("zlý kontrolný súčet: nič sa neuloží", "kontrolným súčtom" in s["nastroje"]["text"]
                   and not (D / "cfg-inst-zly/nastroje/yt-dlp").exists(), s["nastroje"])
    finally:
        zly.zatvor()
    o = Okno(D / "cfg-inst", PATH=cesta, KOMETA_YTDLP_ZAKLAD=BASE + "/vydania", KOMETA_FFMPEG_ZAKLAD=BASE + "/ff-vydanie")
    try:
        o.data("doinstalovat_ytdlp")
        s = o.cakaj(lambda s: not s["nastroje"]["instaluje"], 20)
        f = D / "cfg-inst/nastroje/yt-dlp"
        skontroluj("doinštalovaný a overený yt-dlp", s["nastroje"]["ytdlp"] and f.read_bytes() == FALOSNY_YTDLP
                   and os.access(f, os.X_OK), s["nastroje"])
        i = o.data("init")
        skontroluj("FFmpeg sa dá doinštalovať", i["funkcie"]["doinstalovat_ffmpeg"] is True, i["funkcie"])
        o.data("doinstalovat_ffmpeg")
        s = o.cakaj(lambda s: not s["nastroje"]["instaluje"], 30)
        n = D / "cfg-inst/nastroje"
        skontroluj("doinštalovaný a overený FFmpeg (aj ffprobe), bez zvyškov archívu",
                   s["nastroje"]["ffmpeg"] and s["nastroje"]["co"] == "FFmpeg"
                   and (n / "ffmpeg").read_bytes() == FF_ARCHIV[1] and os.access(n / "ffmpeg", os.X_OK)
                   and (n / "ffprobe").exists()
                   and sorted(x.name for x in n.iterdir()) == ["ffmpeg", "ffprobe", "yt-dlp", "yt-dlp.verzia"],
                   (s["nastroje"], sorted(x.name for x in n.iterdir())))
    finally:
        o.zatvor()


def priecinky():
    print("Systémový priečinok Videá (presmerovaný / preložený)")
    domov = D / "domov"
    (domov / ".config").mkdir(parents=True)
    (domov / "Videos").mkdir()
    (domov / "Videá").mkdir()
    (domov / ".config/user-dirs.dirs").write_text('XDG_VIDEOS_DIR="$HOME/Videá"\n', encoding="utf-8")
    cfg = D / "cfg-priecinky"
    cfg.mkdir()
    stary = domov / "Videos" / "Kometa"
    (cfg / "nastavenia.json").write_text(json.dumps({"outdir": str(stary), "tema": "more"}), encoding="utf-8")
    o = Okno(cfg, HOME=str(domov), XDG_CONFIG_HOME=str(domov / ".config"))
    try:
        i = o.data("init")
        s = o.data("stav")
        skontroluj("starý predvolený priečinok sa opraví na systémový (Videá)",
                   i["nastavenia"]["outdir"] == str(domov / "Videá" / "Kometa") and i["nastavenia"]["tema"] == "more"
                   and any("Skôr stiahnuté súbory ostali" in z for z in s["zaznam"]), (i["nastavenia"], s["zaznam"]))
    finally:
        o.zatvor()
    vlastny = D / "moje-filmy"
    (cfg / "nastavenia.json").write_text(json.dumps({"outdir": str(vlastny)}), encoding="utf-8")
    o = Okno(cfg, HOME=str(domov), XDG_CONFIG_HOME=str(domov / ".config"))
    try:
        skontroluj("vlastný priečinok používateľa ostane", o.data("init")["nastavenia"]["outdir"] == str(vlastny))
    finally:
        o.zatvor()


def sonda(p: Path) -> dict:
    """Celý prehľad zo ffprobe: stopy (aj príznaky), kapitoly a údaje o súbore."""
    r = subprocess.run([FP, "-v", "error", "-show_streams", "-show_chapters", "-show_format", "-of", "json", str(p)],
                       capture_output=True, text=True)
    return json.loads(r.stdout or "{}")


def doplnky(p: Path) -> tuple:
    """(kapitoly, údaje o súbore malými písmenami, obrázok vložený, roly zvukov [(jazyk, dabing, originál)])."""
    j = sonda(p)
    kap = [(round(float(c["start_time"]), 2), c.get("tags", {}).get("title")) for c in j.get("chapters", [])]
    tagy = {k.lower(): v for k, v in j.get("format", {}).get("tags", {}).items()}
    obal = any(x.get("disposition", {}).get("attached_pic") or x.get("tags", {}).get("filename", "").startswith("cover.")
               for x in j.get("streams", []))
    roly = [(x.get("tags", {}).get("language"), x["disposition"].get("dub", 0), x["disposition"].get("original", 0))
            for x in j.get("streams", []) if x["codec_type"] == "audio"]
    return kap, tagy, obal, roly


def prud(p: Path):
    """[(typ, kodek, jazyk, názov, predvolená)] zo ffprobe (bez vloženého obrázka videa)."""
    r = subprocess.run([FP, "-v", "error", "-show_entries",
                        "stream=codec_type,codec_name:stream_tags=language,title,handler_name,filename"
                        ":stream_disposition=default,attached_pic",
                        "-of", "json", str(p)], capture_output=True, text=True)
    out = []
    for x in json.loads(r.stdout or "{}").get("streams", []):
        t = x.get("tags", {})
        if (x.get("disposition", {}).get("attached_pic") or t.get("filename", "").startswith("cover.")
                or x["codec_type"] == "data"):   # obrázok a kapitolová stopa MP4 sa kontrolujú zvlášť
            continue
        out.append((x["codec_type"], x["codec_name"], t.get("language", ""), t.get("title") or t.get("handler_name", ""),
                    x.get("disposition", {}).get("default", 0)))
    return out


def priprav_jazyky() -> tuple[Path, str]:
    """Médiá a simulovaný yt-dlp, ktorý vráti údaje o videe s jazykmi EN (originál), CZ a SK."""
    m = D / "web" / "media" / "yt"
    m.mkdir()
    ff = lambda *a: subprocess.run([FF, "-hide_banner", "-loglevel", "error", "-y", *a], cwd=m, check=True)  # noqa: E731
    obraz = ["-f", "lavfi", "-i", "testsrc2=size=320x240:rate=25", "-t", "3", "-an"]
    ff(*obraz, "-c:v", "libvpx-vp9", "-deadline", "realtime", "-cpu-used", "8", "v.webm")
    ff(*obraz, "-c:v", "libx264", "-pix_fmt", "yuv420p", "-movflags", "+faststart", "v.mp4")
    for jazyk, hz in (("en", 300), ("cs", 400), ("sk", 500)):
        ton = ["-f", "lavfi", "-i", f"sine=frequency={hz}:sample_rate=48000", "-t", "3", "-vn"]
        ff(*ton, "-c:a", "libopus", "-b:a", "64k", f"{jazyk}.webm")
        if jazyk != "sk":  # slovenčina len v Opus – AAC treba dorobiť (alebo ostane Opus)
            ff(*ton, "-c:a", "aac", f"{jazyk}.m4a")
    ff("-f", "lavfi", "-i", "color=c=orange:size=160x90", "-frames:v", "1", "obal.jpg")
    (m / "obal.webp").write_bytes(b"RIFF\x00\x00\x00\x00WEBPVP8 ")
    ff("-f", "lavfi", "-i", "testsrc2=size=320x240:rate=25", "-f", "lavfi", "-i", "sine=frequency=900", "-t", "3",
       "-c:v", "libx264", "-bf", "2", "-pix_fmt", "yuv420p", "-c:a", "aac", "-metadata:s:a:0", "language=eng",
       "-metadata:s:a:0", "title=Pôvodný zvuk", str(D / "moje.mkv"))
    u = lambda n: f"{BASE}/media/yt/{n}"  # noqa: E731
    zvuk = lambda i, jazyk, kodek, n, poznamka, pref: {  # noqa: E731
        "format_id": i, "ext": n.rsplit(".", 1)[1], "vcodec": "none", "acodec": kodek, "abr": 64, "language": jazyk,
        "language_preference": pref, "format_note": poznamka, "protocol": "http", "url": u(n)}
    info = {"id": "skuska00001", "title": "Jazyková skúška", "uploader": "Kanál", "duration": 3,
            "upload_date": "20240517", "webpage_url": "https://www.youtube.com/watch?v=skuska00001",
            "description": "Popis skúšky", "thumbnail": u("obal.webp"),
            "thumbnails": [{"url": u("obal.webp"), "preference": 0}, {"url": u("obal.jpg"), "preference": -1}],
            "chapters": [{"start_time": 0.0, "end_time": 1.5, "title": "Začiatok"},
                         {"start_time": 1.5, "end_time": 3.0, "title": "Koniec"}], "formats": [
        {"format_id": "248", "ext": "webm", "vcodec": "vp9", "acodec": "none", "height": 240, "tbr": 300,
         "protocol": "http", "url": u("v.webm")},
        {"format_id": "137", "ext": "mp4", "vcodec": "avc1.4d400d", "acodec": "none", "height": 240, "tbr": 200,
         "protocol": "http", "url": u("v.mp4")},
        zvuk("140-0", "en", "mp4a.40.2", "en.m4a", "English original (default), medium", 10),
        zvuk("251-0", "en", "opus", "en.webm", "English original (default), medium", 10),
        zvuk("140-1", "cs", "mp4a.40.2", "cs.m4a", "Czech, medium", -1),
        zvuk("251-1", "cs", "opus", "cs.webm", "Czech, medium", -1),
        zvuk("251-2", "sk", "opus", "sk.webm", "Slovak, medium", -1)]}
    # titulky: CZ od autora (json3), SK od autora (len WebVTT), EN len automatické (rozpoznaná reč)
    (m / "cs.json3").write_text(json.dumps({"events": [
        {"tStartMs": 0, "dDurationMs": 3000, "wWinId": 1},
        {"tStartMs": 500, "dDurationMs": 1000, "segs": [{"utf8": "Ahoj, "}, {"utf8": "svet"}]},
        {"tStartMs": 1600, "dDurationMs": 1200, "segs": [{"utf8": "Druhý titulok"}]}]}), encoding="utf-8")
    (m / "sk.vtt").write_text("WEBVTT\n\n00:00:00.500 --> 00:00:01.500\nAhoj, <i>svet</i>\n\n"
                              "00:00:01.600 --> 00:00:02.800\nDruhý titulok\n", encoding="utf-8")
    (m / "en.json3").write_text(json.dumps({"events": [
        {"tStartMs": 400, "dDurationMs": 2000, "segs": [{"utf8": "hello"}, {"utf8": " world"}]}]}), encoding="utf-8")
    info["subtitles"] = {"cs": [{"ext": "json3", "url": u("cs.json3")}, {"ext": "vtt", "url": u("chyba.vtt")}],
                         "sk": [{"ext": "vtt", "url": u("sk.vtt")}], "live_chat": [{"ext": "json", "url": u("x")}]}
    info["automatic_captions"] = {"en-orig": [{"ext": "json3", "url": u("en.json3")}],
                                  "de": [{"ext": "json3", "url": u("en.json3")}]}
    (D / "info.json").write_text(json.dumps(info), encoding="utf-8")
    # video s ruským originálom (AI dabing CZ): titulky len rozpoznaná reč RU, preklady cez tlang
    ru = json.loads(json.dumps(info))
    ru["id"], ru["title"] = "ruvideo0001", "Ruské video"
    ru["formats"] = ru["formats"][:2] + [
        zvuk("140-0", "ru", "mp4a.40.2", "en.m4a", "Russian original (default), medium", 10),
        zvuk("140-1", "cs", "mp4a.40.2", "cs.m4a", "Czech, medium", -1)]
    tt = f"{BASE}/api/timedtext?v=ruvideo0001&lang=ru"
    ru["subtitles"] = {}
    # SK a EN yt-dlp nevypísal – Kometa ich odvodí z originálu (tlang); EN server odmietne (429)
    ru["automatic_captions"] = {"ru-orig": [{"ext": "json3", "url": tt + "&fmt=json3"}],
                                "ru": [{"ext": "json3", "url": tt + "&fmt=json3"}],
                                "cs": [{"ext": "json3", "url": tt + "&fmt=json3&tlang=cs"}],
                                "de": [{"ext": "json3", "url": tt + "&fmt=json3&tlang=de"}]}
    (D / "info-ru.json").write_text(json.dumps(ru), encoding="utf-8")
    # video, pri ktorom yt-dlp varuje, že titulky bez PO tokenu YouTube nedá (a žiadne nevypíše)
    bez = dict(ru, id="bezpot00001", subtitles={}, automatic_captions={})
    (D / "info-bezpot.json").write_text(json.dumps(bez), encoding="utf-8")
    varovanie = ("WARNING: [youtube] bezpot00001: There are missing subtitles languages because a PO token "
                 "was not provided. Subtitles for these languages are missing: ru.")
    nastroj = D / "falosny-yt-dlp"
    nastroj.write_text(f"#!/bin/sh\ncase \"$*\" in *pomaly*) sleep 3; cat '{D / 'info.json'}';; *ruvideo*) cat '{D / 'info-ru.json'}';; "
                       f"*bezpot*) echo '{varovanie}' >&2; cat '{D / 'info-bezpot.json'}';; *) cat '{D / 'info.json'}';; esac\n",
                       encoding="utf-8")
    nastroj.chmod(0o755)
    return nastroj, "https://www.youtube.com/watch?v=skuska00001"


def preklad_titulkov(out: Path):
    """Krok I5: preklad titulkov IRIS pri sťahovaní – video do „2 Prekladá sa“, lístok úlohy, preklad v rade,
    vloženie a presun do „3 Preložené“; ochrana pred hromadným mazaním, Zrušiť preklad, zmenené video, reštart."""
    print("Preklad titulkov IRIS: priečinok prekladov, rad a ochrana")
    nastroj = D / "falosny-yt-dlp"
    cfg = D / "cfg-i5"
    modely = cfg / "preklad" / "modely"
    modely.mkdir(parents=True)
    for meno in ("skuska-ru-cs-int8.iris", "skuska-cs-sk-int8.iris"):
        (modely / meno).write_bytes(MODELY_IRIS[meno])
    caka = D / "i5-caka"
    caka.write_text("1", encoding="utf-8")
    env = dict(KOMETA_YTDLP=str(nastroj), KOMETA_PREKLAD_KATALOG=str(D / "preklad-katalog.json"),
               KOMETA_SKUSKA_PREKLAD_CAKA=str(caka))
    vystup = out / "i5"
    koren = vystup / "Preklady"
    rad = cfg / "preklad" / "rad"
    volby = {"poradie": ["cs"], "original": True, "zvuk": "aac", "kontajner": "mkv", "kvalita": "Najlepšia",
             "rezim": "video", "bez_jazykov": "povodny", "titulky": "vybrane", "titulky_auto": True,
             "titulky_jazyky": ["cs", "sk"], "titulky_original": True}
    iris_stopy = [("subtitle", "subrip", "cze", "Čeština – strojový preklad IRIS (z ruštiny)", 0),
                  ("subtitle", "subrip", "slo", "Slovenčina – strojový preklad IRIS (z ruštiny)", 0),
                  ("subtitle", "subrip", "rus", "Ruština – automaticky rozpoznané (originál)", 0)]
    u1 = "https://www.youtube.com/watch?v=ruvideo0001"
    u2 = "https://www.youtube.com/watch?v=ruvideo0002"
    u3 = "https://www.youtube.com/watch?v=ruvideo0003"
    o = Okno(cfg, **env)
    try:
        o.data("ulozit_nastavenia", {"outdir": str(vystup), "preklad_rezim": "rychly"})
        CESTY.clear()
        o.data("pridat_vybrane", [{"url": u1, "title": "Ruské", "predpona": "01_"}], "video", "Kanál RU", volby)
        s = o.cakaj(lambda s: ((polozka(s, u1) or {}).get("preklad") or {}).get("stav") == "bezi", 120)
        p1 = polozka(s, u1)
        v2 = koren / "2 Prekladá sa" / "Kanál RU"
        videa = sorted(v2.glob("01_*.mkv"))
        listky = sorted(rad.glob("*.json"))
        l = json.loads(listky[0].read_text(encoding="utf-8")) if listky else {}
        skontroluj("preklad: priečinok prekladov s 1 Na preklad, 2 Prekladá sa, 3 Preložené",
                   all((koren / x).is_dir() for x in ("1 Na preklad", "2 Prekladá sa", "3 Preložené")))
        skontroluj("preklad: stiahnuté video čaká v „2 Prekladá sa/<kanál>“ s lístkom a titulkami originálu (.srt)",
                   p1["stav"] == "hotovo" and p1["preklad"]["chraneny"] and len(videa) == 1
                   and l.get("ciele") == ["cs", "sk"] and l.get("z") == "ru" and l.get("velkost") == videa[0].stat().st_size
                   and (v2 / l.get("zdroj", "-")).is_file() and Path(l["video"]) == videa[0]
                   and (v2 / (videa[0].name + ".preklad.json")).is_file()
                   and not any("tlang" in c for c in CESTY), (p1, videa, l, CESTY))
        # ochrana: žiadne hromadné mazanie ani čistenie frontu položku ani súbor nezoberie
        r = o.data("vycistit_hotove")
        skontroluj("ochrana: Vyčistiť hotové nechá položku, ktorá čaká na preklad",
                   polozka(o.data("stav"), u1) is not None and r["chranene"] == 1, r)
        r = o.data("odstranit", [p1["id"]])
        skontroluj("ochrana: Odstrániť / Vymazať frontu (Jazykové stopy) položku nezoberie",
                   polozka(o.data("stav"), u1) is not None and r == {"odstranene": 0, "chranene": 1}, r)
        r = o.data("vycistit_front")
        skontroluj("ochrana: Vyčistiť front nechá položku, ktorá čaká na preklad",
                   polozka(o.data("stav"), u1) is not None and r["chranene"] == 1, r)
        r = o.data("subory_na_zmazanie", None)
        skontroluj("ochrana: Vymazať stiahnuté súbory video na preklad nepočíta", r["pocet"] == 0 and r["chranene"] == 1, r)
        r = o.data("zmazat_subory", None)
        r2 = o.data("zmazat_subory", [p1["id"]])
        skontroluj("ochrana: Vymazať stiahnuté súbory nechá video aj položku",
                   videa[0].is_file() and polozka(o.data("stav"), u1) is not None and r["zmazane"] == 0
                   and r2["zmazane"] == 0, (r, r2))
        skontroluj("ochrana: doplnenie titulkov video na preklad nemení", o.data("titulky_doplnit", [p1["id"]]) == 0)
        caka.unlink()
        s = o.cakaj(lambda s: (polozka(s, u1).get("preklad") or {}).get("stav") in ("hotovo", "chyba", "zastavene"), 120)
        p1 = polozka(s, u1)
        v3 = koren / "3 Preložené" / "Kanál RU"
        hotove = sorted(v3.glob("01_*.mkv"))
        tit = [x for x in (prud(hotove[0]) if hotove else []) if x[0] == "subtitle"]
        skontroluj("preklad: titulky CZ a SK (IRIS, slovenčina z češtiny) vložené, video v „3 Preložené/<kanál>“",
                   p1["preklad"]["stav"] == "hotovo" and len(hotove) == 1 and tit == iris_stopy
                   and p1["subor"] == hotove[0].name and not p1["preklad"]["chraneny"], (p1, hotove, tit))
        skontroluj("preklad: v „2 Prekladá sa“ nič neostalo, pri videe v „3 Preložené“ žiadne pracovné súbory, rad prázdny",
                   not v2.exists() and sorted(x.name for x in v3.iterdir()) == [hotove[0].name]
                   and not list(rad.glob("*.json")), (list(v3.iterdir()), list(rad.glob("*"))))
        kap, tagy, obal, _ = doplnky(hotove[0])
        skontroluj("preklad: údaje o videu, kapitoly a obrázok ostali po vložení titulkov",
                   kap == [(0.0, "Začiatok"), (1.5, "Koniec")] and tagy.get("artist") == "Kanál" and obal, (kap, tagy))
        skontroluj("preklad: v zázname priebeh a súhrn",
                   any("Preklad titulkov IRIS: Preložené titulky pri 1 videách" in z for z in s["zaznam"]), s["zaznam"][-6:])
        # výmena prekladu na mieste: položka je dovtedy chránená, video sa nepresúva
        caka.write_text("1", encoding="utf-8")
        r = o.data("preklady_vymenit", [{"cesta": str(hotove[0]), "jazyky": ["cs", "sk"]}])
        o.cakaj(lambda s: (polozka(s, u1).get("preklad") or {}).get("stav") == "bezi", 60)
        px = polozka(o.data("stav"), u1)["preklad"]
        v1, r2, r3 = o.data("vycistit_hotove"), o.data("subory_na_zmazanie", None), o.data("zmazat_subory", [p1["id"]])
        skontroluj("výmena: položku ani video, ktoré čaká na výmenu, nič nezmaže",
                   r["pridane"] == 1 and px["chraneny"] and px["vymena"] and v1["chranene"] == 1 and r2["pocet"] == 0
                   and r3["zmazane"] == 0 and polozka(o.data("stav"), u1) is not None and hotove[0].is_file(), (r, px, v1, r2, r3))
        caka.unlink()
        s = o.cakaj(lambda s: (polozka(s, u1).get("preklad") or {}).get("stav") in ("hotovo", "chyba", "zastavene"), 120)
        skontroluj("výmena: rýchly preklad z YouTube videa nahradený presným, stav pri položke",
                   polozka(s, u1)["preklad"]["stav"] == "hotovo" and "vymenený" in polozka(s, u1)["preklad"]["dovod"]
                   and [x for x in prud(hotove[0]) if x[0] == "subtitle"] == iris_stopy, polozka(s, u1))
        r = o.data("vycistit_hotove")
        skontroluj("po preklade: Vyčistiť hotové položku odstráni (súbor ostane)",
                   polozka(o.data("stav"), u1) is None and hotove[0].is_file(), r)
        # Zrušiť preklad: jednotlivé video (priečinok s názvom videa), súbory ostanú
        caka.write_text("1", encoding="utf-8")
        o.data("pridat_vybrane", [{"url": u2, "title": "Ruské 2"}], "video", "", volby)
        s = o.cakaj(lambda s: ((polozka(s, u2) or {}).get("preklad") or {}).get("stav") == "bezi", 120)
        p2 = polozka(s, u2)
        jednotlive = [d for d in (koren / "2 Prekladá sa").iterdir() if d.is_dir()]
        skontroluj("preklad: jednotlivé video v priečinku s názvom videa",
                   len(jednotlive) == 1 and any(f.suffix == ".mkv" and f.stem.startswith(jednotlive[0].name)
                                                for f in jednotlive[0].iterdir()), jednotlive)
        if not preklad_v_okne(o, p2):
            skontroluj("Zrušiť preklad", o.data("preklad_uloha_zrusit", p2["id"]) is True)
        s = o.cakaj(lambda s: (polozka(s, u2).get("preklad") or {}).get("stav") == "zrusene", 20)
        skontroluj("Zrušiť preklad: súbory ostali, lístok zmizol, položku už možno odstrániť",
                   any(f.suffix == ".mkv" for f in jednotlive[0].iterdir()) and not list(rad.glob("*.json"))
                   and not any(f.name.endswith(".preklad.json") for f in jednotlive[0].iterdir())
                   and o.data("odstranit", [p2["id"]])["odstranene"] == 1, list(jednotlive[0].iterdir()))
        # zmenené video: preklad sa uloží ako .srt do „3 Preložené“, video sa neprepíše
        o.data("pridat_vybrane", [{"url": u3, "title": "Ruské 3", "predpona": "02_"}], "video", "Kanál RU", volby)
        s = o.cakaj(lambda s: ((polozka(s, u3) or {}).get("preklad") or {}).get("stav") == "bezi", 120)
        zmenene = sorted(v2.glob("02_*.mkv"))[0]
        with open(zmenene, "ab") as f:
            f.write(b"\0" * 16)
        obsah = zmenene.read_bytes()
        caka.unlink()
        s = o.cakaj(lambda s: (polozka(s, u3).get("preklad") or {}).get("stav") in ("hotovo", "chyba", "zastavene"), 120)
        p3 = polozka(s, u3)
        srt3 = sorted(x.name for x in v3.glob("02_*.srt"))
        skontroluj("zmenené video: úloha zastavená s dôvodom, preklad ako .srt v „3 Preložené“, video bez zmeny",
                   p3["preklad"]["stav"] == "zastavene" and "zmenilo" in p3["preklad"]["dovod"]
                   and srt3 == [f"{zmenene.stem}.cs.srt", f"{zmenene.stem}.sk.srt"] and zmenene.read_bytes() == obsah
                   and not p3["preklad"]["chraneny"], (p3, srt3))
        # reštart: rad sa obnoví z lístka a preklad dokončí
        caka.write_text("1", encoding="utf-8")
        u4 = "https://www.youtube.com/watch?v=ruvideo0004"
        o.data("pridat_vybrane", [{"url": u4, "title": "Ruské 4", "predpona": "03_"}], "video", "Kanál RU", volby)
        o.cakaj(lambda s: ((polozka(s, u4) or {}).get("preklad") or {}).get("stav") == "bezi", 120)
    finally:
        o.zatvor()
    listok4 = json.loads(next(iter(rad.glob("*.json"))).read_text(encoding="utf-8"))
    skontroluj("reštart: lístok úlohy ostal v rade aj pri videe", len(list(rad.glob("*.json"))) == 1
               and len(list(v2.glob("03_*.mkv.preklad.json"))) == 1, list(rad.glob("*")))
    caka.unlink()
    o = Okno(cfg, **env)
    try:
        s = o.cakaj(lambda s: ((polozka(s, u4) or {}).get("preklad") or {}).get("stav") in ("hotovo", "chyba"), 120)
        p4 = polozka(s, u4)
        hotove = sorted(v3.glob("03_*.mkv"))
        tit = [x for x in (prud(hotove[0]) if hotove else []) if x[0] == "subtitle"]
        skontroluj("reštart: preklad sa po spustení dokončil (video v „3 Preložené“)",
                   p4["preklad"]["stav"] == "hotovo" and len(hotove) == 1 and tit == iris_stopy
                   and not list(rad.glob("*.json")), (p4, hotove, tit))
    finally:
        o.zatvor()
    # Kometa sa zatvorila presne medzi nahradením videa a zápisom lístka: titulky už vo videu sú
    znacky = znacky_prekladu(hotove[0])
    v2.mkdir(parents=True, exist_ok=True)
    shutil.move(hotove[0], listok4["video"])
    listok4.update(stav="prelozene", polozka="", velkost=1, titulky=[
        {"kod": k, "subor": f"nie.{k}.srt", "povod": "iris", "z": "ru", "znacka": z} for k, z in zip(("cs", "sk"), znacky)])
    (rad / f"{listok4['id']}.json").write_text(json.dumps(listok4), encoding="utf-8")
    o = Okno(cfg, **env)
    try:
        s = o.cakaj(lambda s: s["preklady"]["ulohy"] and s["preklady"]["ulohy"][0]["stav"] not in ("caka", "bezi"), 60)
        skontroluj("vypnutie po nahradení videa: titulky sa spoznajú podľa štítku a úloha sa dokončí",
                   len(znacky) == 2 and s["preklady"]["ulohy"][0]["stav"] == "hotovo" and hotove[0].is_file()
                   and [x for x in prud(hotove[0]) if x[0] == "subtitle"] == iris_stopy and not list(rad.glob("*.json")),
                   (znacky, s["preklady"], list(v3.iterdir())))
        # karta Jazykové stopy: preloží hneď, výsledok rovno v „3 Preložené/<názov videa>“
        o.data("jazyky_nacitat", u1)
        o.data("jazyky_stiahnut", dict(volby, poradie=[]))
        j = o.cakaj(lambda s: not s["jazyky"]["busy"], 120)["jazyky"]
        f = Path(j["file"]) if j["file"] else None
        tit = [x for x in (prud(f) if f else []) if x[0] == "subtitle"]
        skontroluj("karta Jazykové stopy: preklad IRIS hneď, súbor v „3 Preložené/<názov videa>“ (zvuk RU → CZ zapnuté)",
                   j["text"] == "Hotovo" and f is not None and f.parent.parent == koren / "3 Preložené"
                   and [x[3] for x in tit] == [x[3] for x in iris_stopy] and tit[0][4] == 1
                   and any("preklad IRIS z RU" in x for x in j["log"]), (j, tit))
    finally:
        o.zatvor()


def preklad_v_okne(o: Okno, p: dict) -> bool:
    """Sťahovanie v Chromiu: položka, ktorá čaká na preklad – stav, Vyčistiť hotové ju nechá, bez koša, Zrušiť preklad
    s potvrdením; karta Titulky a preklad. Vráti False, keď Playwright nie je."""
    try:
        from playwright.sync_api import sync_playwright
    except ImportError:
        return False
    with sync_playwright() as pw:
        b = pw.chromium.launch()
        try:
            s = b.new_page(viewport={"width": 1280, "height": 1000})
            chyby = []
            s.on("pageerror", lambda e: chyby.append(str(e)))
            s.route("**/i.ytimg.com/**", lambda r: r.fulfill(status=204, body=""))
            s.goto(o.url)
            s.get_by_role("heading", name="Sťahovanie").wait_for(timeout=15000)
            pol = s.locator("article.polozka", has_text="Zrušiť preklad").first
            pol.wait_for(timeout=15000)
            skontroluj("okno: položka čaká na preklad – stav „Prekladá sa“, bez koša, tlačidlo Zrušiť preklad",
                       pol.get_by_text("Prekladá sa", exact=True).count() == 1
                       and pol.get_by_role("button", name="Odstrániť").count() == 0
                       and pol.get_by_role("button", name="Zrušiť a odstrániť").count() == 0)
            s.get_by_role("button", name="Vyčistiť hotové").click()
            s.locator(".toast", has_text="na preklad alebo vytvorenie titulkov – ostali").first.wait_for(timeout=5000)
            skontroluj("okno: Vyčistiť hotové nechá položku, ktorá čaká na preklad (a povie to)",
                       polozka(o.data("stav"), p["url"]) is not None)
            pol.get_by_role("button", name="Zrušiť preklad").click()
            pol.get_by_role("alertdialog", name="Zrušiť preklad").wait_for(timeout=5000)
            pol.get_by_role("button", name="Áno, zrušiť preklad").click()
            s.locator(".toast", has_text="Preklad je zrušený").first.wait_for(timeout=10000)
            s.get_by_role("button", name="Titulky a preklad").first.click()
            s.get_by_role("heading", name="Titulky a preklad", exact=True).wait_for(timeout=10000)
            s.get_by_role("heading", name="Rad prekladov").wait_for(timeout=10000)
            s.get_by_text("Zrušené", exact=True).first.wait_for(timeout=10000)
            skontroluj("okno: karta Titulky a preklad – rad prekladov so zrušenou úlohou, priečinky 1/2/3",
                       s.get_by_text("Zrušené", exact=True).count() >= 1
                       and s.get_by_role("button", name="2 Prekladá sa").count() == 1)
            if os.environ.get("KOMETA_SNIMKY"):
                s.screenshot(path=str(Path(os.environ["KOMETA_SNIMKY"]) / "titulky-a-preklad.png"))
            skontroluj("okno prekladov bez chýb JavaScriptu", not chyby, chyby[:5])
        finally:
            b.close()
    return True


def preklad_karta(out: Path):
    """Karta Titulky a preklad: priečinok z „1 Na preklad“ sa presunie celý a do „3 Preložené“ ide až po preložení
    všetkých videí; samotné .srt; súbor s kapitolami; príkaz kometa preloz."""
    print("Preklad titulkov IRIS: karta Titulky a preklad a príkaz kometa preloz")
    cfg = D / "cfg-i5k"
    modely = cfg / "preklad" / "modely"
    modely.mkdir(parents=True)
    for meno in ("skuska-ru-cs-int8.iris", "skuska-cs-sk-int8.iris"):
        (modely / meno).write_bytes(MODELY_IRIS[meno])
    caka = D / "i5k-caka"
    caka.write_text("1", encoding="utf-8")
    vystup = out / "i5k"
    koren = vystup / "Preklady"
    seria = koren / "1 Na preklad" / "Seriál"
    seria.mkdir(parents=True)
    srt = D / "ru.srt"
    srt.write_text("1\n00:00:00,300 --> 00:00:01,400\nпривет\n\n2\n00:00:01,600 --> 00:00:02,800\nкак дела\n",
                   encoding="utf-8")
    kap = D / "kapitoly.txt"
    kap.write_text(";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1500\ntitle=Prvá\n", encoding="utf-8")
    zaklad = [FF, "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=160x120:rate=25",
              "-f", "lavfi", "-i", "sine=frequency=500", "-i", str(srt)]
    kodeky = ["-t", "3", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-c:s", "srt",
              "-metadata:s:a:0", "language=rus", "-metadata:s:s:0", "language=rus"]
    subprocess.run([*zaklad, "-map", "0:v", "-map", "1:a", "-map", "2:s", *kodeky, str(seria / "Diel 1.mkv")], check=True)
    subprocess.run([*zaklad, "-i", str(kap), "-map", "0:v", "-map", "1:a", "-map", "2:s", "-map_chapters", "3", *kodeky,
                    str(seria / "Diel 2.mkv")], check=True)
    (seria / "obal.jpg").write_bytes(b"\xff\xd8\xff obrazok")
    (seria / "Popis" / "info.txt").parent.mkdir()
    (seria / "Popis" / "info.txt").write_text("popis", encoding="utf-8")
    shutil.copy(srt, koren / "1 Na preklad" / "Film.ru.srt")
    o = Okno(cfg, KOMETA_PREKLAD_KATALOG=str(D / "preklad-katalog.json"), KOMETA_SKUSKA_PREKLAD_CAKA=str(caka))
    try:
        o.data("ulozit_nastavenia", {"outdir": str(vystup), "preklad_rezim": "rychly"})
        n = o.data("preklady_nacitaj", [str(koren / "1 Na preklad")])["subory"]
        m = {x["meno"]: x for x in n}
        skontroluj("karta: titulky nájdené podľa značky stopy aj mena .srt, priečinok sa presúva celý",
                   sorted(m) == ["Film.ru.srt", str(Path("Seriál") / "Diel 1.mkv"), str(Path("Seriál") / "Diel 2.mkv")]
                   and all(x["jazyk"] == "ru" and x["na_preklad"] for x in n)
                   and m[str(Path("Seriál") / "Diel 1.mkv")]["priecinok"] == str(seria)
                   and m["Film.ru.srt"]["priecinok"] == "" and m["Film.ru.srt"]["druh"] == "titulky", n)
        r = o.data("preklady_pridat", [{k: x[k] for k in ("cesta", "jazyk", "stopa", "srt_vedla", "priecinok")} for x in n],
                   ["cs", "sk"])
        v2 = koren / "2 Prekladá sa" / "Seriál"
        skontroluj("karta: priečinok so všetkým obsahom v „2 Prekladá sa“, 3 úlohy v rade",
                   r["pridane"] == 3 and not r["chyby"] and not seria.exists() and (v2 / "obal.jpg").is_file()
                   and (v2 / "Popis" / "info.txt").is_file() and (koren / "2 Prekladá sa" / "Film.ru" / "Film.ru.srt").is_file(), r)
        s = o.data("stav")["preklady"]
        skontroluj("karta: rad prekladov v okne", len(s["ulohy"]) == 3 and all(u["stav"] in ("caka", "bezi") for u in s["ulohy"]), s)
        caka.unlink()
        s = o.cakaj(lambda s: all(u["stav"] not in ("caka", "bezi") for u in s["preklady"]["ulohy"]), 120)["preklady"]
        v3 = koren / "3 Preložené" / "Seriál"
        tit = [x for x in prud(v3 / "Diel 1.mkv") if x[0] == "subtitle"] if (v3 / "Diel 1.mkv").is_file() else []
        skontroluj("karta: priečinok v „3 Preložené“ až po všetkých videách – titulky CZ, SK vložené, obsah ostal",
                   all(u["stav"] == "hotovo" for u in s["ulohy"]) and not v2.exists()
                   and [(x[2], x[3]) for x in tit] == [("rus", ""), ("cze", "Čeština – strojový preklad IRIS (z ruštiny)"),
                                                     ("slo", "Slovenčina – strojový preklad IRIS (z ruštiny)")]
                   and (v3 / "obal.jpg").is_file() and (v3 / "Popis" / "info.txt").is_file(), (s, tit, list(v3.iterdir()) if v3.exists() else []))
        tit2 = [x for x in prud(v3 / "Diel 2.mkv") if x[0] == "subtitle"] if (v3 / "Diel 2.mkv").is_file() else []
        skontroluj("karta: súbor s kapitolami dostane titulky do seba, kapitoly ostanú, .srt vedľa nie je",
                   [x[2] for x in tit2] == ["rus", "cze", "slo"] and [k[1] for k in doplnky(v3 / "Diel 2.mkv")[0]] == ["Prvá"]
                   and not list(v3.glob("*.srt")) and not list(koren.rglob("*.preklad.json")), (tit2, sorted(x.name for x in v3.iterdir())))
        f3 = koren / "3 Preložené" / "Film.ru"
        skontroluj("karta: samotné titulky – preklad .srt vedľa originálu",
                   sorted(x.name for x in f3.iterdir()) == ["Film.cs.srt", "Film.ru.srt", "Film.sk.srt"]
                   if f3.exists() else False, list(koren.rglob("Film*")))
    finally:
        o.zatvor()
    # príkaz: kometa preloz titulky.srt / video.mkv --do cs,sk (modely z priečinka)
    d = D / "cli-preklad"
    (d / "modely").mkdir(parents=True)
    (d / "modely" / "ru-cs.iris").write_bytes(MODELY_IRIS["skuska-ru-cs-int8.iris"])
    (d / "modely" / "cs-sk.iris").write_bytes(MODELY_IRIS["skuska-cs-sk-int8.iris"])
    shutil.copy(srt, d / "film.ru.srt")
    r = subprocess.run([str(EXE), "preloz", str(d / "film.ru.srt"), "--do", "cs,sk", "--models", str(d / "modely"),
                        "--greedy"], capture_output=True, text=True, timeout=120)
    skontroluj("kometa preloz titulky.srt --do cs,sk: .srt vedľa", r.returncode == 0 and (d / "film.cs.srt").is_file()
               and (d / "film.sk.srt").is_file() and "Prekladám titulky IRIS: SK" in r.stderr, (r.stdout, r.stderr))
    subprocess.run([*zaklad, "-map", "0:v", "-map", "1:a", "-map", "2:s", *kodeky, str(d / "video.mkv")], check=True)
    r = subprocess.run([str(EXE), "preloz", str(d / "video.mkv"), "--do", "cs", "--models", str(d / "modely")],
                       capture_output=True, text=True, timeout=120)
    tit = [x[2] for x in prud(d / "video.mkv") if x[0] == "subtitle"]
    skontroluj("kometa preloz video.mkv --do cs: titulky vložené do videa", r.returncode == 0 and tit == ["rus", "cze"]
               and not any(x.name.startswith(".") for x in d.iterdir()), (r.stdout, r.stderr, tit))


def titulky_textom(p: Path, i: int) -> str:
    """Text i-tej stopy titulkov súboru (všetky titulky na jednom riadku) – cez FFmpeg."""
    r = subprocess.run([FF, "-hide_banner", "-loglevel", "error", "-i", str(p), "-map", f"0:s:{i}", "-f", "srt", "-"],
                       capture_output=True, text=True, encoding="utf-8")
    return " | ".join(" ".join(b.split("\n")[2:]).strip() for b in r.stdout.replace("\r", "").strip().split("\n\n"))


def znacky_prekladu(p: Path) -> list:
    """Štítky prekladov (JSON) pri stopách titulkov MKV v poradí stôp."""
    return [x["tags"]["KOMETA_PREKLAD"] for x in sonda(p).get("streams", []) if "KOMETA_PREKLAD" in x.get("tags", {})]


def starsie_preklady(out: Path):
    """2.8.1: staršie preklady – čím sú videá preložené, čo sa dá zlepšiť, ukážka, výmena na mieste po súhlase
    (titulky autora, originál, kapitoly a obrázok ostanú; pri zjavnej chybe ostane starý text), vrátenie,
    reštart uprostred, zmenené video, zrušenie, .srt vedľa a tabuľka lepší / rovnaký / horší."""
    print("Staršie preklady: výmena za lepšie na mieste")
    cfg = D / "cfg-i6"
    modely = cfg / "preklad" / "modely"
    modely.mkdir(parents=True)
    for meno in ("skuska-ru-cs-int8.iris", "skuska-cs-sk-int8.iris"):
        (modely / meno).write_bytes(MODELY_IRIS[meno])
    vystup = out / "i6"
    koren = vystup / "Preklady"
    kanal = koren / "3 Preložené" / "Kanál"
    kanal.mkdir(parents=True)
    d = D / "i6-zdroje"
    d.mkdir()

    def srt(meno: str, texty: list) -> Path:
        c = d / meno
        c.write_text("\n".join(f"{i + 1}\n00:00:{i:02},100 --> 00:00:{i:02},900\n{t}\n" for i, t in enumerate(texty)),
                     encoding="utf-8")
        return c

    # skúšobný model dá na prvú vetu nejaký text, na ostatné text bez čísla, bez písmen a bez záporu
    ru = srt("ru.srt", ["Привет, друзья.", "Нас 15 человек.", "Как дела.", "Я не хочу спать."])
    stare = ["Ahoj, přátelé.", "Je nás 15 lidí.", "Jak se máš.", "Nechci spát."]
    cs = srt("cs.srt", stare)
    sk = srt("sk.srt", ["Titulky od autora.", "Tie sa nemenia.", "Nikdy.", "Koniec."])
    kap = d / "kapitoly.txt"
    kap.write_text(";FFMETADATA1\ntitle=Skúška\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=2000\ntitle=Prvá\n"
                   "[CHAPTER]\nTIMEBASE=1/1000\nSTART=2000\nEND=4000\ntitle=Druhá\n", encoding="utf-8")
    subprocess.run([FF, "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=red:s=64x64", "-frames:v", "1",
                    str(d / "obal.jpg")], check=True)
    iris, yt = "Čeština – strojový preklad IRIS (z ruštiny)", "Čeština – automatický preklad YouTube"

    def video(ciel: Path, titulky: list):
        """titulky = [(súbor, jazyk, názov)]"""
        a = [FF, "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=160x120:rate=25",
             "-f", "lavfi", "-i", "sine=frequency=500", "-i", str(kap)]
        for t, _, _ in titulky:
            a += ["-i", str(t)]
        a += ["-map", "0:v", "-map", "1:a", "-map_metadata", "2", "-map_chapters", "2"]
        for i in range(len(titulky)):
            a += ["-map", f"{i + 3}:s"]
        mkv = ciel.suffix == ".mkv"
        a += ["-t", "4", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-c:s", "srt" if mkv else "mov_text",
              "-metadata:s:a:0", "language=rus"]
        for i, (_, j, n) in enumerate(titulky):
            a += [f"-metadata:s:s:{i}", f"language={j}"]
            if n:
                a += [f"-metadata:s:s:{i}", f"{'title' if mkv else 'handler_name'}={n}"]
        if mkv:
            a += ["-attach", str(d / "obal.jpg"), "-metadata:s:t:0", "mimetype=image/jpeg",
                  "-metadata:s:t:0", "filename=cover.jpg"]
        subprocess.run([*a, str(ciel)], check=True)

    stare_mkv = kanal / "01_Staré.mkv"
    video(stare_mkv, [(cs, "cze", iris), (sk, "slo", "Slovenčina"), (ru, "rus", "Ruština – originál")])
    video(kanal / "02_YouTube.mkv", [(cs, "cze", yt), (ru, "rus", "Ruština – originál")])
    video(kanal / "03_Autor.mkv", [(cs, "cze", "Čeština"), (ru, "rus", "Ruština – originál")])
    video(kanal / "04_Bez originálu.mkv", [(cs, "cze", iris), (sk, "cze", "Čeština – automaticky rozpoznané")])
    rychle = kanal / "05_Rýchle.mkv"
    video(rychle, [(ru, "rus", "Ruština – originál")])
    rychle_srt = kanal / "05_Rýchle.cs.srt"
    rychle4 = kanal / "06_Rýchle.mp4"
    video(rychle4, [(ru, "rus", "")])
    pary = d / "modely"
    pary.mkdir()
    (pary / "ru-cs.iris").write_bytes(MODELY_IRIS["skuska-ru-cs-int8.iris"])
    (pary / "cs-sk.iris").write_bytes(MODELY_IRIS["skuska-cs-sk-int8.iris"])
    katalog = str(D / "preklad-katalog.json")
    prostredie = dict(os.environ, KOMETA_PRIECINOK=str(cfg), KOMETA_PREKLAD_KATALOG=katalog)
    shutil.copy(ru, kanal / "Film.ru.srt")
    for f in (rychle, rychle4, kanal / "Film.ru.srt"):
        r = subprocess.run([str(EXE), "preloz", str(f), "--do", "cs,sk", "--models", str(pary), "--greedy"],
                           capture_output=True, text=True, timeout=120, env=prostredie)
        if r.returncode:
            skontroluj(f"staršie preklady: príprava {f.name}", False, (r.stdout, r.stderr))
    # „Titulky aj ako .srt“: rovnaký text ako stopa vo videu
    subprocess.run([FF, "-hide_banner", "-loglevel", "error", "-copyts", "-i", str(rychle), "-map", "0:s:1", str(rychle_srt)], check=True)
    caka = D / "i6-caka"
    env = dict(KOMETA_PREKLAD_KATALOG=katalog, KOMETA_SKUSKA_PREKLAD_CAKA=str(caka))
    predosle = cfg / "preklad" / "predosle"
    rad = cfg / "preklad" / "rad"

    def skoncene(o: Okno) -> list:
        return o.cakaj(lambda s: all(u["stav"] not in ("caka", "bezi") for u in s["preklady"]["ulohy"]),
                       120)["preklady"]["ulohy"]

    def zoznam(o: Okno) -> dict:
        return {x["meno"]: x for x in o.data("preklady_starsie", [str(koren / "3 Preložené")])["subory"]}

    o = Okno(cfg, **env)
    try:
        # aj „Rýchly“ v nastaveniach: výmena prekladá vždy presne
        o.data("ulozit_nastavenia", {"outdir": str(vystup), "preklad_rezim": "rychly"})
        n = zoznam(o)
        p = {m: {x["jazyk"]: x for x in s["preklady"]} for m, s in n.items()}
        skontroluj("staršie preklady: čím je čo preložené a čo sa dá zlepšiť",
                   {m: s["stav"] for m, s in n.items()} == {
                       "01_Staré.mkv": "znova", "02_YouTube.mkv": "znova", "03_Autor.mkv": "preskocit",
                       "04_Bez originálu.mkv": "preskocit", "05_Rýchle.mkv": "zlepsit", "06_Rýchle.mp4": "zlepsit",
                       "Film.ru.srt": "zlepsit"}
                   and p["01_Staré.mkv"]["cs"]["cim"] == "IRIS 0.6.2" and list(p["01_Staré.mkv"]) == ["cs"]
                   and p["02_YouTube.mkv"]["cs"]["cim"] == "automatický preklad YouTube"
                   and p["05_Rýchle.mkv"]["cs"]["cim"].startswith("IRIS 0.6.2 · rýchly · ")
                   and sorted(p["06_Rýchle.mp4"]) == ["cs", "sk"] and p["Film.ru.srt"]["sk"]["vedla"]
                   and "originálu" in n["04_Bez originálu.mkv"]["dovod"]
                   and "strojový preklad" in n["03_Autor.mkv"]["dovod"], n)
        # ukážka nič nemení
        pred = stare_mkv.read_bytes()
        o.data("preklady_ukazka", {"cesta": str(stare_mkv), "jazyky": ["cs"]})
        u = o.cakaj(lambda s: s["preklady"]["ukazka"]["stav"] != "bezi", 60)["preklady"]["ukazka"]
        m = {x["original"]: x["preklady"][0] for x in u["miesta"]}
        skontroluj("ukážka: originál, starý a nový preklad; zjavné chyby nového, nič sa nezmenilo",
                   u["stav"] == "hotovo" and [x["original"] for x in u["miesta"]] == [
                       "Привет, друзья.", "Нас 15 человек.", "Я не хочу спать."][:len(u["miesta"])]
                   and m["Нас 15 человек."]["stary"] == stare[1] and m["Нас 15 человек."]["ostane_stary"]
                   and "15" in m["Нас 15 человек."]["chyby"][0] and "neupravoval" in u["poznamka"] and not m["Привет, друзья."]["ostane_stary"]
                   and stare_mkv.read_bytes() == pred and not list(rad.glob("*.json")) and not predosle.exists(), u)
        o.data("preklady_ukazka_zavriet")
        skontroluj("ukážka: zatvorenie", o.data("stav")["preklady"]["ukazka"] is None)
        # výmena: len strojová čeština, ostatné ostane; chybné vety majú starý text
        obraz = md5_obrazu(stare_mkv)
        r = o.data("preklady_vymenit", [{"cesta": str(stare_mkv), "jazyky": ["cs"]},
                                        {"cesta": str(kanal / "03_Autor.mkv"), "jazyky": ["cs"]}])
        skontroluj("výmena: titulky autora sa vymeniť nedajú", r["pridane"] == 1 and len(r["chyby"]) == 1
                   and "03_Autor.mkv" in r["chyby"][0], r)
        ul = skoncene(o)
        nove = titulky_textom(stare_mkv, 0).split(" | ")
        tit = [x for x in prud(stare_mkv) if x[0] == "subtitle"]
        kapit, _, obal, _ = doplnky(stare_mkv)
        skontroluj("výmena: nový text len na bezchybných miestach, číslo a zápor sa nestratili",
                   ul[-1]["stav"] == "hotovo" and ul[-1]["druh"] == "vymena" and nove[0] != stare[0] and nove[1:] == stare[1:]
                   and "na 3 ostal starší text" in ul[-1]["dovod"], (ul, nove))
        skontroluj("výmena: titulky autora, originál, kapitoly, obrázok, obraz a miesto súboru ostali",
                   [(x[2], x[3]) for x in tit] == [("cze", iris), ("slo", "Slovenčina"), ("rus", "Ruština – originál")]
                   and titulky_textom(stare_mkv, 1).startswith("Titulky od autora. | Tie sa")
                   and titulky_textom(stare_mkv, 2).startswith("Привет, друзья. | Нас 15")
                   and [k[1] for k in kapit] == ["Prvá", "Druhá"] and obal and md5_obrazu(stare_mkv) == obraz
                   and sorted(x.name for x in kanal.iterdir()) == sorted([*n, "Film.cs.srt", "Film.sk.srt", rychle_srt.name]),
                   (tit, kapit, obal, list(kanal.iterdir())))
        n = zoznam(o)
        skontroluj("výmena: video je preložené presne a dá sa vrátiť predošlý preklad",
                   n["01_Staré.mkv"]["preklady"][0]["cim"].startswith("IRIS 0.6.2 · presný · ")
                   and n["01_Staré.mkv"]["predosle"] == [{"id": ul[-1]["predosly"], "jazyky": ["cs"]}], n["01_Staré.mkv"])
        o.data("preklady_vratit", n["01_Staré.mkv"]["predosle"][0]["id"], str(stare_mkv))
        ul = skoncene(o)
        skontroluj("Vrátiť predošlý preklad: starý text je späť v tej istej stope",
                   ul[-1]["stav"] == "hotovo" and ul[-1]["druh"] == "vratenie"
                   and titulky_textom(stare_mkv, 0).split(" | ") == stare and md5_obrazu(stare_mkv) == obraz
                   and [(x[2], x[3]) for x in prud(stare_mkv) if x[0] == "subtitle"] == [(x[2], x[3]) for x in tit]
                   and zoznam(o)["01_Staré.mkv"]["preklady"][0]["cim"] == "IRIS 0.6.2", (ul, titulky_textom(stare_mkv, 0)))
        # MP4 a samotné .srt
        cs4, film = titulky_textom(rychle4, 1), (kanal / "Film.cs.srt").read_text(encoding="utf-8")
        r = o.data("preklady_vymenit", [{"cesta": str(rychle4), "jazyky": ["cs", "sk"]},
                                        {"cesta": str(kanal / "Film.ru.srt"), "jazyky": ["cs", "sk"]}])
        ul = skoncene(o)[-2:]
        skontroluj("výmena v MP4: obe stopy nové, originál a kapitoly ostali",
                   r["pridane"] == 2 and ul[0]["stav"] == "hotovo" and titulky_textom(rychle4, 1) != cs4
                   and titulky_textom(rychle4, 0).startswith("Привет, друзья.")
                   and [x[2] for x in prud(rychle4) if x[0] == "subtitle"] == ["rus", "ces", "slk"]
                   and [k[1] for k in doplnky(rychle4)[0]] == ["Prvá", "Druhá"], (r, ul, prud(rychle4)))
        novy_film = (kanal / "Film.cs.srt").read_text(encoding="utf-8")
        skontroluj("výmena .srt vedľa originálu: súbor na mieste, bez kópií",
                   ul[1]["stav"] == "hotovo" and novy_film != film
                   and sorted(x.name for x in kanal.glob("Film*")) == ["Film.cs.srt", "Film.ru.srt", "Film.sk.srt"], ul)
        o.data("preklady_vratit", ul[1]["predosly"])
        skoncene(o)
        skontroluj("Vrátiť predošlý preklad pri .srt", (kanal / "Film.cs.srt").read_text(encoding="utf-8") == film)
        # .srt, ktorý človek upravil, už nie je strojový preklad
        (kanal / "Film.cs.srt").write_text(film.replace("audience", "obecenstvo"), encoding="utf-8")
        x = zoznam(o)["Film.ru.srt"]
        skontroluj("upravený .srt sa nemení", [p["jazyk"] for p in x["preklady"]] == ["sk"], x)
        # zmenené video a zrušenie, kým úloha čaká
        caka.write_text("1", encoding="utf-8")
        youtube = kanal / "02_YouTube.mkv"
        o.data("preklady_vymenit", [{"cesta": str(youtube), "jazyky": ["cs"]}, {"cesta": str(rychle), "jazyky": ["cs"]}])
        s = o.cakaj(lambda s: s["preklady"]["ulohy"][-2]["stav"] == "bezi", 20)["preklady"]["ulohy"]
        x = zoznam(o)
        skontroluj("výmena: súbor v rade sa druhýkrát neponúka",
                   x["02_YouTube.mkv"]["dovod"] == "už je v rade prekladov" == x["05_Rýchle.mkv"]["dovod"]
                   and o.data("preklady_vymenit", [{"cesta": str(youtube), "jazyky": ["cs"]}])["pridane"] == 0, x)
        o.data("preklad_uloha_zrusit", s[-1]["id"])
        with open(youtube, "ab") as f:
            f.write(b"\0" * 16)
        zmenene, nezmenene = youtube.read_bytes(), rychle.read_bytes()
        caka.unlink()
        ul = skoncene(o)[-2:]
        skontroluj("zmenené video sa nevymení, zrušená výmena nič nezmení, nič po nich neostane",
                   [u["stav"] for u in ul] == ["zastavene", "zrusene"] and "zmenilo" in ul[0]["dovod"]
                   and youtube.read_bytes() == zmenene and rychle.read_bytes() == nezmenene
                   and not list(rad.glob("*.json")) and all((x / "zaznam.json").is_file() for x in predosle.iterdir()), ul)
        # okno: karta Staršie preklady – ukážka, potvrdenie; výmena čaká a Kometa sa zatvorí
        caka.write_text("1", encoding="utf-8")
        if not starsie_v_okne(o):
            o.data("preklady_vymenit", [{"cesta": str(rychle), "jazyky": ["cs", "sk"]}])
        s = o.cakaj(lambda s: any(u["stav"] == "bezi" for u in s["preklady"]["ulohy"]), 20)
    finally:
        o.zatvor()
    skontroluj("reštart: výmena ostala v rade, k videu sa nič nepridalo", len(list(rad.glob("*.json"))) == 1
               and rychle.read_bytes() == nezmenene and not list(kanal.glob("*.json")), list(rad.glob("*")))
    pred_cs = titulky_textom(rychle, 1)
    listok = json.loads(next(iter(rad.glob("*.json"))).read_text(encoding="utf-8"))
    caka.unlink()
    o = Okno(cfg, **env)
    try:
        ul = skoncene(o)
        skontroluj("reštart: výmena sa dokončila po spustení", len(ul) == 1 and ul[0]["stav"] == "hotovo"
                   and titulky_textom(rychle, 1) != pred_cs and not list(rad.glob("*.json"))
                   and zoznam(o)["05_Rýchle.mkv"]["stav"] == "znova", (ul, zoznam(o)["05_Rýchle.mkv"]))
        skontroluj("výmena: .srt vedľa videa s tým istým textom sa vymenil tiež", titulky_textom(rychle_srt, 0) == titulky_textom(rychle, 1)
                   and not list(kanal.glob(".*")), rychle_srt.read_text(encoding="utf-8"))
        # preložiť znova rovnakým prekladačom: rovnaký text → súbor sa nemení
        pred = rychle.read_bytes()
        o.data("preklady_vymenit", [{"cesta": str(rychle), "jazyky": ["cs", "sk"]}])
        ul = skoncene(o)
        skontroluj("rovnaký nový preklad: súbor sa neprepíše", ul[-1]["stav"] == "hotovo" and "rovnaký" in ul[-1]["dovod"]
                   and rychle.read_bytes() == pred and not ul[-1]["predosly"], ul[-1])
    finally:
        o.zatvor()
    # Kometa sa zatvorila presne medzi nahradením videa a zápisom: štítok stopy má id úlohy
    znacky = znacky_prekladu(rychle)
    # (na disku ostal starší lístok bez pripraveného prekladu a nedokončený záznam)
    assert not listok["vymena"]["pripravene"]
    zaznam = json.loads((predosle / listok["id"] / "zaznam.json").read_text(encoding="utf-8"))
    zaznam["velkost"] = 0
    (predosle / listok["id"] / "zaznam.json").write_text(json.dumps(zaznam), encoding="utf-8")
    (rad / f"{listok['id']}.json").write_text(json.dumps(listok), encoding="utf-8")
    o = Okno(cfg, **env)
    try:
        ul = skoncene(o)
        skontroluj("vypnutie po nahradení videa pri výmene: úloha sa po spustení označí ako hotová",
                   len(znacky) == 2 and [u["stav"] for u in ul] == ["hotovo"] and rychle.read_bytes() == pred
                   and ul[0]["predosly"] == listok["id"] and (predosle / listok["id"] / "cs.srt").is_file()
                   and zoznam(o)["05_Rýchle.mkv"]["predosle"][0]["id"] == listok["id"], (ul, listok))
        o.data("preklady_vratit", listok["id"])
        ul = skoncene(o)
        skontroluj("vypnutie po nahradení videa: starý preklad sa nestratil a dá sa vrátiť",
                   ul[-1]["stav"] == "hotovo" and titulky_textom(rychle, 1) == pred_cs == titulky_textom(rychle_srt, 0), ul[-1])
        o.data("preklady_vratit", ul[-1]["predosly"])
        ul = skoncene(o)
        skontroluj("vrátenie sa dá vrátiť tiež", ul[-1]["stav"] == "hotovo" and titulky_textom(rychle, 1) != pred_cs
                   and titulky_textom(rychle, 1) == titulky_textom(rychle_srt, 0), ul[-1])
    finally:
        o.zatvor()
    # .srt vedľa videa: presná kópia (CRLF), kópia prečasovaná človekom a kópia, ktorá sa nedá prepísať
    kanal2 = koren / "3 Preložené" / "Kanál 2"
    kanal2.mkdir()
    film2 = kanal2 / "A.mkv"
    video(film2, [(ru, "rus", "Ruština – originál")])
    subprocess.run([str(EXE), "preloz", str(film2), "--do", "cs,sk", "--models", str(pary), "--greedy"],
                   capture_output=True, timeout=120, env=prostredie, check=True)
    moje, kopia = kanal2 / "A.cs.srt", kanal2 / "A.cs (2).srt"
    subprocess.run([FF, "-hide_banner", "-loglevel", "error", "-copyts", "-i", str(film2), "-map", "0:s:1", str(moje)], check=True)
    kopia.write_bytes(moje.read_bytes().replace(b"\r\n", b"\n").replace(b"\n", b"\r\n"))
    moje.write_text(moje.read_text(encoding="utf-8").replace(",100 -->", ",140 -->"), encoding="utf-8")
    moje0, kopia0, cs0 = moje.read_bytes(), kopia.read_bytes(), titulky_textom(film2, 1)
    cas = 1_500_000_000
    os.utime(film2, (cas, cas))
    os.chmod(film2, 0o640)
    kopia.chmod(0o444)
    o = Okno(cfg, **env)
    try:
        def zaznam_a(f: Path) -> dict:
            return o.data("preklady_starsie", [str(f)])["subory"][0]
        x = zaznam_a(film2)
        skontroluj("zoznam: presná kópia .srt sa vymení tiež, prečasovaná ostane",
                   [p["kopie"] for p in x["preklady"]] == [["A.cs (2).srt"], []] and any("A.cs.srt" in i or i.startswith("CS") for i in x["ine"]), x)
        o.data("preklady_vymenit", [{"cesta": str(film2), "jazyky": ["cs"]}])
        u = skoncene(o)[-1]
        st = film2.stat()
        skontroluj("výmena: .srt sa nedá prepísať – hláška hovorí, že video už je vymenené; čas a práva videa ostali",
                   u["stav"] == "chyba" and "vo videu už je vymenený" in u["dovod"] and titulky_textom(film2, 1) != cs0
                   and int(st.st_mtime) == cas and st.st_mode & 0o777 == 0o640 and kopia.read_bytes() == kopia0, (u, st))
        o.data("preklad_uloha_zrusit", u["id"])
        u = skoncene(o)[-1]
        skontroluj("zrušenie po výmene videa: pravdivá hláška, odložený preklad ostal",
                   u["stav"] == "zrusene" and "už je vymenený" in u["dovod"] and u["predosly"] == u["id"]
                   and (predosle / u["id"] / "cs.srt").is_file(), u)
        o.data("preklady_vratit", u["predosly"])
        u = skoncene(o)[-1]
        skontroluj("vrátenie po zrušenej výmene", u["stav"] == "hotovo" and titulky_textom(film2, 1) == cs0
                   and kopia.read_bytes() == kopia0, u)
        kopia.chmod(0o644)
        o.data("preklady_vymenit", [{"cesta": str(film2), "jazyky": ["cs"]}])
        u = skoncene(o)[-1]
        skontroluj("výmena: presná kópia .srt je nová, prečasovaná človekom ostala bez zmeny",
                   u["stav"] == "hotovo" and titulky_textom(kopia, 0) == titulky_textom(film2, 1) != cs0
                   and moje.read_bytes() == moje0, u)
        # iný čas súboru, výmena druhého jazyka, presun do iného priečinka a iné video s rovnakým menom
        os.utime(film2)
        o.data("preklady_vymenit", [{"cesta": str(film2), "jazyky": ["sk"]}])
        u2 = skoncene(o)[-1]
        inde = kanal2 / "Inde"
        inde.mkdir()
        for f in (film2, moje, kopia):
            shutil.move(f, inde / f.name)
        shutil.copy(kanal / "01_Staré.mkv", film2)
        x, ine = zaznam_a(inde / "A.mkv"), zaznam_a(film2)
        skontroluj("vrátenie sa ponúka aj po zmene času, výmene druhého jazyka a presune – nie pri inom videu s rovnakým menom",
                   [p for p in x["predosle"] if p["id"] in (u["id"], u2["id"])]
                   == [{"id": u2["id"], "jazyky": ["sk"]}, {"id": u["id"], "jazyky": ["cs"]}]
                   and not any(p["id"] in (u["id"], u2["id"]) for p in ine["predosle"]), (x, ine))
        r = o.volaj("preklady_vratit", u["id"], str(film2))
        skontroluj("vrátenie do iného videa sa odmietne", not r["ok"], r)
        o.data("preklady_vratit", u["id"], str(inde / "A.mkv"))
        v = skoncene(o)[-1]
        skontroluj("vrátenie po presune: stopa aj .srt vedľa videa presne ako predtým",
                   v["stav"] == "hotovo" and titulky_textom(inde / "A.mkv", 1) == cs0
                   and (inde / kopia.name).read_bytes() == kopia0 and (inde / moje.name).read_bytes() == moje0, v)
        skontroluj("po výmenách neostali rozpracované súbory", not [f for f in kanal2.rglob(".*")]
                   and not list((cfg / "preklad" / "rozpracovane").glob("*.json")), list(kanal2.rglob("*")))
    finally:
        o.zatvor()
    # nové vydanie prekladača: ponúkne sa len lepší smer (SK ide cez RU → CS aj CS → SK)
    tab = d / "vydania.json"
    for smery, cakane in (({"ru-cs": "rovnaky", "cs-sk": "lepsi"}, {"cs": "znova", "sk": "zlepsit"}),
                          ({"ru-cs": "lepsi"}, {"cs": "zlepsit", "sk": "zlepsit"}),
                          ({"ru-cs": "rovnaky", "cs-sk": "rovnaky"}, {"cs": "znova", "sk": "znova"})):
        tab.write_text(json.dumps([{"verzia": "0.6.2", "spravanie": 1},
                                   {"verzia": "0.6.3", "spravanie": 2, "smery": smery}]), encoding="utf-8")
        o = Okno(cfg, KOMETA_PREKLAD_VYDANIA=str(tab), **env)
        try:
            x = zoznam(o)["05_Rýchle.mkv"]
            skontroluj(f"nový prekladač {smery}: ponuka len pri „lepší“",
                       {p["jazyk"]: p["ponuka"] for p in x["preklady"]} == cakane, x)
        finally:
            o.zatvor()


def starsie_v_okne(o: Okno) -> bool:
    """Karta Titulky a preklad → Staršie preklady v Chromiu: skupiny, ukážka, Zrušiť, Vymeniť. False bez Playwrightu."""
    try:
        from playwright.sync_api import sync_playwright
    except ImportError:
        return False
    with sync_playwright() as pw:
        b = pw.chromium.launch()
        try:
            s = b.new_page(viewport={"width": 1280, "height": 1000})
            chyby = []
            s.on("pageerror", lambda e: chyby.append(str(e)))
            s.goto(o.url)
            s.get_by_role("button", name="Titulky a preklad").first.click()
            s.get_by_role("radio", name="Staršie preklady").click()
            s.get_by_role("button", name="Celé „3 Preložené“").click()
            s.get_by_role("heading", name="Dá sa zlepšiť (2)").wait_for(timeout=15000)
            skontroluj("okno: staršie preklady – skupiny, označené len to, čo sa dá zlepšiť",
                       s.get_by_role("checkbox", name="Vymeniť preklad 05_Rýchle.mkv").is_checked()
                       and s.get_by_role("heading", name="Preložiť znova na želanie").count() == 1
                       and s.get_by_role("heading", name="Preskočí sa").count() == 1
                       and s.get_by_text("rýchly preklad sa nahradí presným").first.is_visible())
            s.get_by_role("checkbox", name="Vymeniť preklad Film.ru.srt").uncheck()
            s.get_by_role("button", name="Ukázať, čo sa zmení").click()
            okno = s.get_by_role("dialog")
            okno.get_by_text("Привет, друзья.").first.wait_for(timeout=60000)
            if os.environ.get("KOMETA_SNIMKY"):
                s.screenshot(path=str(Path(os.environ["KOMETA_SNIMKY"]) / "starsie-ukazka.png"))
            okno.get_by_role("button", name="Zrušiť").click()
            skontroluj("okno: ukážka a Zrušiť – nič sa nezaradilo",
                       all(u["stav"] not in ("caka", "bezi") for u in o.data("stav")["preklady"]["ulohy"]))
            if os.environ.get("KOMETA_SNIMKY"):
                s.screenshot(path=str(Path(os.environ["KOMETA_SNIMKY"]) / "starsie-zoznam.png"), full_page=True)
            s.get_by_role("button", name="Ukázať, čo sa zmení").click()
            tl = okno.get_by_role("button", name="Vymeniť preklad pri 1 súbore")
            tl.wait_for(timeout=10000)
            tl.click(timeout=60000)
            s.locator(".toast", has_text="Videá ostanú na mieste").first.wait_for(timeout=15000)
            s.get_by_text("výmena prekladu").first.wait_for(timeout=10000)
            skontroluj("okno: po potvrdení je výmena v rade", s.get_by_role("button", name="Vrátiť predošlý preklad").count() >= 1
                       and not chyby, chyby[:5])
        finally:
            b.close()
    return True


def jazyky_rozhranie(o: Okno, yt):
    """Karta Jazykové stopy: viac odkazov naraz a kanál; okno playlistu s prepínačom jazykov."""
    from playwright.sync_api import sync_playwright
    pl = {"_type": "playlist", "title": "Kanál o histórii", "uploader": "Kanál", "entries": [
        {"id": c * 11, "url": yt(c), "title": f"Diel {i + 1}", "duration": 600, "ie_key": "Youtube"}
        for i, c in enumerate("fghijklmnopq")]}
    (D / "pl.json").write_text(json.dumps(pl), encoding="utf-8")
    nastroj = Path(o.env["KOMETA_YTDLP"])
    povodny = nastroj.read_text(encoding="utf-8")
    nastroj.write_text(f"#!/bin/sh\ncase \"$*\" in *--flat-playlist*) cat '{D / 'pl.json'}';; *) cat '{D / 'info.json'}';; esac\n",
                       encoding="utf-8")
    pred = {x["url"] for x in o.data("stav")["polozky"]}
    try:
        with sync_playwright() as p:
            b = p.chromium.launch()
            s = b.new_page(viewport={"width": 1280, "height": 1000})
            s.route("**/i.ytimg.com/**", lambda r: r.fulfill(status=204, body=""))
            s.goto(o.url)
            s.get_by_role("button", name="Jazykové stopy").first.click()
            s.locator("#yt-url").fill(f"{yt('r')}\n{yt('s')}\n{yt('t')}")
            s.get_by_role("button", name="Načítať jazyky").click()
            s.get_by_text("Jazykové stopy pre 3 videá").wait_for(timeout=20000)
            s.get_by_text("Jazyky vo videách").wait_for(timeout=30000)
            skontroluj("viac odkazov: každé video ukáže svoje jazyky", s.locator(".zoznam .video").count() == 3
                       and s.locator(".zoznam .jazyk").count() == 9)
            s.get_by_role("checkbox", name="Stiahnuť Jazyková skúška").nth(2).uncheck()
            s.get_by_role("button", name="Stiahnuť 2 videá").click()
            s.get_by_role("heading", name="Sťahovanie", exact=True).wait_for(timeout=10000)
            s.wait_for_timeout(500)
            st = o.data("stav")
            nove = [x for x in st["polozky"] if x["url"] not in pred]
            skontroluj("viac odkazov: 2 vybrané videá s jazykmi do frontu",
                       sorted(x["url"] for x in nove) == [yt("r"), yt("s")] and all(x["format"] == "jazyky" for x in nove),
                       [(x["url"], x["format"]) for x in nove])
            # kanál v karte Jazykové stopy → výber videí s jazykmi
            s.get_by_role("button", name="Jazykové stopy").first.click()
            s.locator("#yt-url").fill("https://www.youtube.com/@historia")
            s.get_by_role("button", name="Načítať jazyky").click()
            s.get_by_text("Kanál o histórii").first.wait_for(timeout=20000)
            prep = s.get_by_role("switch", name="S jazykovými stopami")
            skontroluj("kanál z karty Jazykové stopy: okno s výberom videí a zapnutými jazykmi",
                       prep.get_attribute("aria-checked") == "true")
            s.get_by_text("podľa 10 z 12 videí", exact=False).wait_for(timeout=30000)
            skontroluj("kanál: jazyky zistené zo vzorky videí", s.locator(".vyskyt").first.inner_text() == "10/10")
            s.get_by_role("button", name="Žiadne").click()
            s.get_by_role("button", name="Najnovších").click()
            s.get_by_role("button", name="Stiahnuť 10 videí").click()
            s.wait_for_timeout(1500)
            st = o.data("stav")
            z_kanala = [x for x in st["polozky"] if x["url"] in {e["url"] for e in pl["entries"]}]
            skontroluj("kanál: 10 najnovších videí s jazykmi do frontu", len(z_kanala) == 10
                       and all(x["format"] == "jazyky" for x in z_kanala), len(z_kanala))
            b.close()
    finally:
        nastroj.write_text(povodny, encoding="utf-8")
    o.cakaj(lambda s: all(x["stav"] in ("hotovo", "chyba") for x in s["polozky"]), 240)


def jazyky_titulky(o: Okno, out: Path):
    """Titulky CZ, SK, EN a originál: od autora, preklad YouTube (falošný), jazyk a názov stopy, odmietnutie."""
    def uloha_url(u: str, volby: dict):
        o.data("jazyky_nacitat", u)
        o.data("jazyky_stiahnut", volby)
        s = o.cakaj(lambda s: not s["jazyky"]["busy"], 90)["jazyky"]
        return s, Path(s["file"]) if s["file"] else None

    def bcp(f: Path, kod: str) -> bool:   # MKV LanguageBCP47 (0x22B59D) s dĺžkou kódu
        return bytes([0x22, 0xB5, 0x9D, 0x80 | len(kod)]) + kod.encode() in f.read_bytes()

    zaklad = {"rezim": "video", "zvuk": "aac", "titulky": "vybrane", "titulky_auto": True,
              "titulky_jazyky": ["cs", "sk", "en"], "titulky_original": True}
    en = "https://www.youtube.com/watch?v=skuska00001"
    s, f = uloha_url(en, dict(zaklad, poradie=["cs"], original=True, kontajner="mkv"))
    tit = [x for x in (prud(f) if f else []) if x[0] == "subtitle"]
    skontroluj("titulky CZ, SK, EN: od autora, originál EN len raz (bez prekladu do EN), jazyky stôp",
               s["text"] == "Hotovo" and tit == [
                   ("subtitle", "subrip", "cze", "Čeština", 0), ("subtitle", "subrip", "slo", "Slovenčina", 0),
                   ("subtitle", "subrip", "eng", "Angličtina – automaticky rozpoznané (originál)", 0)]
               and bcp(f, "cs") and bcp(f, "sk") and bcp(f, "en")
               and not any("tlang" in c for c in CESTY), (s, tit))
    ru = "https://www.youtube.com/watch?v=ruvideo0001"
    n = o.data("jazyky_nacitat", ru)
    skontroluj("načítanie: jazyk originálu pre titulky", n.get("jazyk_originalu") == "ru" and n["titulky"] == [], n)
    s, f = uloha_url(ru, dict(zaklad, poradie=["cs"], original=True, kontajner="mp4", titulky_jazyky=["cs"]))
    tit = [x for x in (prud(f) if f else []) if x[0] == "subtitle"]
    r = subprocess.run([FF, "-v", "error", "-i", str(f), "-map", "0:s:0", "-f", "srt", "-"], capture_output=True,
                       text=True) if f else None
    skontroluj("MP4: preklad YouTube CZ a rozpoznaná reč RU ako stopy tx3g s jazykom (zvuk CZ → titulky vypnuté)",
               s["text"] == "Hotovo" and tit == [
                   ("subtitle", "mov_text", "ces", "Čeština – automatický preklad YouTube", 0),
                   ("subtitle", "mov_text", "rus", "Ruština – automaticky rozpoznané (originál)", 0)]
               and r is not None and "[cs] prvý titulok" in r.stdout, (s, tit))
    # 2.8.0: pri dabingu (zvuk CZ, originál RU) sa titulky originálu nezapínajú – predtým áno
    s, f = uloha_url(ru, dict(zaklad, poradie=["cs"], original=True, kontajner="mkv", titulky_jazyky=[]))
    tit = [x for x in (prud(f) if f else []) if x[0] == "subtitle"]
    skontroluj("MKV: český dabing → ruské titulky originálu nie sú predvolené",
               s["text"] == "Hotovo" and tit == [
                   ("subtitle", "subrip", "rus", "Ruština – automaticky rozpoznané (originál)", 0)], (s, tit))
    CESTY.clear()
    s, f = uloha_url(ru, dict(zaklad, poradie=[], original=True, kontajner="mkv", titulky_srt=True))
    tit = [x for x in (prud(f) if f else []) if x[0] == "subtitle"]
    srt = sorted(x.name for x in f.parent.iterdir() if x.name.startswith(f.stem + ".") and x.suffix == ".srt") if f else []
    skontroluj("MKV: zvuk len RU → CZ titulky zapnuté; SK odvodené z originálu; EN odmietnuté (429), video uložené",
               s["text"] == "Hotovo" and tit == [
                   ("subtitle", "subrip", "cze", "Čeština – automatický preklad YouTube", 1),
                   ("subtitle", "subrip", "slo", "Slovenčina – automatický preklad YouTube", 0),
                   ("subtitle", "subrip", "rus", "Ruština – automaticky rozpoznané (originál)", 0)]
               and bcp(f, "cs") and bcp(f, "sk") and bcp(f, "ru")
               and any("tlang=sk" in c for c in CESTY) and any("tlang=en" in c for c in CESTY)
               and any("Bez titulkov EN – YouTube automatický preklad odmietol (HTTP 429)" in x
                       for x in s["log"])
               and srt == [f"{f.stem}.cs.srt", f"{f.stem}.ru.srt", f"{f.stem}.sk.srt"], (s, tit, srt))
    CESTY.clear()
    s, f = uloha_url(ru, dict(zaklad, poradie=[], original=True, kontajner="mkv", titulky_jazyky=["en"]))
    skontroluj("po odmietnutí sa preklad chvíľu nepýta (šetrnosť), originál áno – v zázname dôvod",
               s["text"] == "Hotovo" and not any("tlang" in c for c in CESTY)
               and [x[2] for x in prud(f) if x[0] == "subtitle"] == ["rus"]
               and any("Bez titulkov EN – YouTube automatický preklad nedávno odmietol" in x for x in s["log"]),
               (s, CESTY))
    s, f = uloha_url("https://www.youtube.com/watch?v=bezpot00001", dict(zaklad, poradie=[], original=True))
    skontroluj("titulky bez PO tokenu: yt-dlp ich nevypísal – dôvod v zázname, video uložené",
               s["text"] == "Hotovo" and f is not None and not [x for x in prud(f) if x[0] == "subtitle"]
               and any("Bez titulkov CS, SK, EN, RU – YouTube titulky bez PO tokenu nevypísal" in x for x in s["log"]),
               s["log"][-4:])


def jazyky(out: Path):
    print("Jazykové stopy z YouTube (simulovaný yt-dlp, sťahuje a spája jadro)")
    nastroj, url = priprav_jazyky()

    def uloha(o: Okno, volby: dict):
        o.data("jazyky_nacitat", url)
        o.data("jazyky_stiahnut", volby)
        s = o.cakaj(lambda s: not s["jazyky"]["busy"], 90)["jazyky"]
        return s, Path(s["file"]) if s["file"] else None

    o = Okno(D / "cfg-jz", KOMETA_YTDLP=str(nastroj))
    try:
        o.data("ulozit_nastavenia", {"outdir": str(out / "jz")})
        n = o.data("jazyky_nacitat", url)
        skontroluj("načítanie jazykov: originál prvý, výber CZ → SK → EN podľa poradia",
                   [(x["kod"], x["nazov"], x["original"], x["aac"]) for x in n["stopy"]]
                   == [("en", "Angličtina", True, True), ("cs", "Čeština", False, True), ("sk", "Slovenčina", False, False)]
                   and n["vybrane"] == ["cs", "sk"] and n["original"] == "Angličtina" and n["nazov"] == "Jazyková skúška", n)
        # pozn.: angličtina je originál, preto nie je vo „vybrane“ – pridá sa prepínačom „Pôvodná stopa na koniec“
        s, f = uloha(o, {"poradie": ["cs", "sk"], "rezim": "video", "original": True, "kvalita": "Najlepšia",
                         "zvuk": "oboje", "kontajner": "mkv"})
        p = prud(f) if f else []
        cakane = [("video", "vp9", "", "", 1),
                  ("audio", "aac", "cze", "Čeština – AAC", 1), ("audio", "opus", "cze", "Čeština – Opus", 0),
                  ("audio", "aac", "slo", "Slovenčina – AAC", 0), ("audio", "opus", "slo", "Slovenčina – Opus", 0),
                  ("audio", "aac", "eng", "Angličtina – originál – AAC", 0),
                  ("audio", "opus", "eng", "Angličtina – originál – Opus", 0)]
        skontroluj("MKV: obraz VP9, stopy CZ (AAC), CZ (Opus), SK (AAC), SK (Opus), originál (AAC, Opus)",
                   s["text"] == "Hotovo" and f.name == "Jazyková skúška [cs+sk+en].mkv" and p == cakane, (s, p))
        kap, tagy, obal, roly = doplnky(f)
        skontroluj("MKV: kapitoly, údaje o videu, obrázok (JPEG, nie WebP) a roly (dabing, originál)",
                   kap == [(0.0, "Začiatok"), (1.5, "Koniec")] and tagy.get("artist") == "Kanál"
                   and tagy.get("date_released") == "2024-05-17" and tagy.get("url", "").endswith("skuska00001")
                   and obal and roly == [("cze", 1, 0), ("cze", 1, 0), ("slo", 1, 0), ("slo", 1, 0),
                                         ("eng", 0, 1), ("eng", 0, 1)]
                   and any("Do súboru: údaje o videu, kapitoly (2), obrázok" in r for r in s["log"]),
                   (kap, tagy, obal, roly))
        skontroluj("načítanie: titulky od autora a automatické", n["titulky"] == ["cs", "sk"] and n["auto_titulky"] is True, n)
        s, f = uloha(o, {"poradie": ["cs", "sk"], "rezim": "video", "original": True, "zvuk": "aac",
                         "kontajner": "mkv", "titulky": "jazyky"})
        p = prud(f) if f else []
        tit = [x for x in p if x[0] == "subtitle"]
        skontroluj("titulky ku každému jazyku zvuku, vložené do MKV (bez automatických len od autora)",
                   s["text"] == "Hotovo" and tit == [("subtitle", "subrip", "cze", "Čeština", 0),
                                                     ("subtitle", "subrip", "slo", "Slovenčina", 0)]
                   and any("Bez titulkov EN – autor dal titulky len v iných jazykoch (automatické sú vypnuté)" in r
                           for r in s["log"]), (s, p))
        r = subprocess.run([FF, "-v", "error", "-i", str(f), "-map", "0:s:1", "-f", "srt", "-"], capture_output=True, text=True)
        # časy sa posunú spolu s obrazom (spoločný začiatok všetkých stôp – Opus začína o pár ms skôr)
        skontroluj("obsah titulkov (WebVTT → SRT, bez značiek a s časmi)",
                   re.search(r"00:00:00,5[0-4]\d --> 00:00:01,5[0-4]\d\nAhoj, svet\n", r.stdout) is not None
                   and "Druhý titulok" in r.stdout, r.stdout + r.stderr)
        s, f = uloha(o, {"poradie": ["cs"], "rezim": "video", "original": True, "zvuk": "aac", "kontajner": "mkv",
                         "titulky": "jazyky", "titulky_auto": True})
        tit = [x for x in (prud(f) if f else []) if x[0] == "subtitle"]
        skontroluj("automatické titulky k originálu (rozpoznaná reč)", tit == [
            ("subtitle", "subrip", "cze", "Čeština", 0),
            ("subtitle", "subrip", "eng", "Angličtina – automaticky rozpoznané (originál)", 0)], tit)
        s, f = uloha(o, {"poradie": ["cs", "sk"], "rezim": "video", "original": False, "zvuk": "aac",
                         "kontajner": "mp4", "titulky": "jazyky"})
        srt = sorted(x.name for x in f.parent.iterdir() if x.name.startswith(f.stem + ".") and x.suffix == ".srt") if f else []
        tit = [x for x in (prud(f) if f else []) if x[0] == "subtitle"]
        r = subprocess.run([FF, "-v", "error", "-i", str(f), "-map", "0:s:0", "-f", "srt", "-"], capture_output=True,
                           text=True) if f else None
        skontroluj("MP4: titulky vložené do súboru (tx3g), nie vedľa videa",
                   s["text"] == "Hotovo" and srt == [] and tit == [("subtitle", "mov_text", "ces", "Čeština", 0),
                                                                   ("subtitle", "mov_text", "slk", "Slovenčina", 0)]
                   and r is not None and "Ahoj, svet" in r.stdout and "Druhý titulok" in r.stdout, (s, srt, tit))
        kap, tagy, obal, roly = doplnky(f)
        skontroluj("MP4: kapitoly, údaje o videu, obrázok a roly (dabing)",
                   kap == [(0.0, "Začiatok"), (1.5, "Koniec")] and tagy.get("artist") == "Kanál"
                   and tagy.get("date") == "2024-05-17" and tagy.get("comment", "").endswith("skuska00001")
                   and tagy.get("title") == "Jazyková skúška" and obal and roly == [("ces", 1, 0), ("slk", 1, 0)],
                   (kap, tagy, obal, roly))
        jazyky_titulky(o, out)
        o.data("ulozit_nastavenia", {"vlozit_udaje": False, "vlozit_kapitoly": False, "vlozit_obal": False})
        s, f = uloha(o, {"poradie": ["cs"], "rezim": "audio", "zvuk": "aac", "kontajner": "mp4"})
        kap, tagy, obal, _ = doplnky(f) if f else ([1], {}, True, [])
        skontroluj("nastavenia: bez údajov, kapitol a obrázka", s["text"] == "Hotovo" and kap == [] and not obal
                   and "artist" not in tagy and tagy.get("title") == "Jazyková skúška", (kap, tagy, obal))
        o.data("ulozit_nastavenia", {"vlozit_udaje": True, "vlozit_kapitoly": True, "vlozit_obal": True})
        s, f = uloha(o, {"poradie": ["cs", "sk", "en"], "rezim": "audio", "zvuk": "oboje", "kontajner": "mkv",
                         "zvuky": {"cs": "aac", "sk": "aac", "en": "opus"}})
        p = prud(f) if f else []
        skontroluj("voľba pri jazyku: CZ len AAC, SK len AAC (prevodom, bez Opus), EN len Opus",
                   s["text"] == "Hotovo" and p == [("audio", "aac", "cze", "Čeština", 1), ("audio", "aac", "slo", "Slovenčina", 0),
                                                   ("audio", "opus", "eng", "Angličtina – originál", 0)]
                   and any("prevedené do AAC" in r for r in s["log"]), (s, p))
        s, f = uloha(o, {"poradie": ["cs", "sk"], "rezim": "video", "original": False, "zvuk": "oboje", "kontajner": "mp4"})
        p = prud(f) if f else []
        skontroluj("MP4: obraz H.264 a len AAC", s["text"] == "Hotovo" and [x[:3] for x in p]
                   == [("video", "h264", "und"), ("audio", "aac", "ces"), ("audio", "aac", "slk")], (s, p))
        s, f = uloha(o, {"poradie": ["cs"], "rezim": "existing", "subor": str(D / "moje.mkv"), "zvuk": "aac",
                         "kontajner": "mkv"})
        p = prud(f) if f else []
        skontroluj("doplnenie do vlastného videa: nový jazyk prvý, pôvodný zvuk ostane s názvom",
                   s["text"] == "Hotovo" and f.name == "moje [cs].mkv"
                   and [x[:4] for x in p] == [("video", "h264", "", ""), ("audio", "aac", "cze", "Čeština"),
                                               ("audio", "aac", "eng", "Pôvodný zvuk")], (s, p))
        s, f = uloha(o, {"poradie": ["sk"], "rezim": "audio", "zvuk": "opus", "kontajner": "mkv"})
        p = prud(f) if f else []
        skontroluj("len zvuk: Slovenčina v Opus do MKA", s["text"] == "Hotovo" and f.suffix == ".mka"
                   and p == [("audio", "opus", "slo", "Slovenčina", 1)], (s, p))

        # playlist alebo kanál: jazyky pre viac videí naraz – každé video samostatne vo fronte
        yt = lambda i: f"https://www.youtube.com/watch?v={i * 11}"  # noqa: E731
        volby = {"poradie": ["sk", "cs"], "original": False, "zvuk": "oboje", "zvuky": {"sk": "aac"},
                 "kontajner": "mkv", "kvalita": "Najlepšia", "rezim": "video", "bez_jazykov": "povodny"}
        r = o.data("pridat_vybrane", [{"url": yt("a"), "title": "Prvé"}, {"url": yt("b"), "title": "Druhé"}],
                   "video", "Kanál", volby)
        hotove = lambda s, u: (polozka(s, u) or {}).get("stav") in ("hotovo", "chyba")  # noqa: E731
        s = o.cakaj(lambda s: hotove(s, yt("a")) and hotove(s, yt("b")), 120)
        a, b = polozka(s, yt("a")), polozka(s, yt("b"))
        cakane = [("video", "vp9", "", "", 1), ("audio", "aac", "slo", "Slovenčina", 1),
                  ("audio", "aac", "cze", "Čeština – AAC", 0), ("audio", "opus", "cze", "Čeština – Opus", 0)]
        pa = prud(out / "jz" / "Kanál" / a["subor"]) if a["subor"] else []
        pb = prud(out / "jz" / "Kanál" / b["subor"]) if b["subor"] else []
        skontroluj("playlist s jazykmi: každé video SK (len AAC) → CZ (AAC, Opus), do priečinka kanála",
                   r["pridane"] == 2 and a["stav"] == b["stav"] == "hotovo" and pa == cakane and pb == cakane
                   and a["format"] == "jazyky" and a["subor"] != b["subor"], (r, a, b, pa))
        s = o.cakaj(lambda s: any("Kanál: všetko stiahnuté a spojené – 2 videá" in z for z in s["zaznam"]), 15)
        skontroluj("koniec dávky: jedno oznámenie za celý kanál", sum("🏁 Kanál:" in z for z in s["zaznam"]) == 1,
                   s["zaznam"][-6:])
        skontroluj("položka ukáže voľby jazykov", (a.get("jazyky") or "").startswith("SK, CS · AAC + Opus · MKV"), a)
        o.data("pridat_vybrane", [{"url": yt("c"), "title": "Tretie"}], "video", "", dict(volby, poradie=["de"],
                                                                                         bez_jazykov="preskocit"))
        s = o.cakaj(lambda s: hotove(s, yt("c")), 60)
        skontroluj("video bez vybraných jazykov sa dá preskočiť", polozka(s, yt("c"))["stav"] == "chyba"
                   and "preskočené" in polozka(s, yt("c"))["chyba"], polozka(s, yt("c")))
        o.data("pridat_vybrane", [{"url": yt("d"), "title": "Štvrté"}], "video", "", dict(volby, poradie=["de"]))
        s = o.cakaj(lambda s: hotove(s, yt("d")), 60)
        d = polozka(s, yt("d"))
        pd = prud(out / "jz" / d["subor"]) if d["subor"] else []
        skontroluj("video bez vybraných jazykov: s pôvodným zvukom", d["stav"] == "hotovo"
                   and [x[2:4] for x in pd[1:]] == [("eng", "Angličtina – originál – AAC"),
                                                    ("eng", "Angličtina – originál – Opus")], (d, pd))
        z = o.data("jazyky_zistit", [yt("a"), yt("b"), yt("c"), "https://vimeo.com/123"])
        skontroluj("zistenie jazykov vo viacerých videách (iné ako YouTube sa vynechá)",
                   z["preskumanych"] == 3 and [(j["kod"], j["pocet"], j["original"]) for j in z["jazyky"]]
                   == [("cs", 3, 0), ("sk", 3, 0), ("en", 3, 3)]
                   and [v["jazyky"] for v in z["videa"]] == [["en", "cs", "sk"]] * 3
                   and z["videa"][0]["nazov"] == "Jazyková skúška", z)
        jazyky_rozhranie(o, yt)
        youtube_fronta(o)
        o.data("pridat", yt("e"), "jazyky")
        s = o.cakaj(lambda s: hotove(s, yt("e")), 60)
        e = polozka(s, yt("e"))
        skontroluj("bežné sťahovanie „Video s jazykmi“ podľa nastavení", e["stav"] == "hotovo" and e["format"] == "jazyky"
                   and len(prud(out / "jz" / e["subor"])) >= 2, e)
    finally:
        o.zatvor()
    doplnenie_titulkov(nastroj, out)
    o = Okno(D / "cfg-jz2", KOMETA_YTDLP=str(nastroj), KOMETA_FFMPEG="nie")
    try:
        o.data("ulozit_nastavenia", {"outdir": str(out / "jz2")})
        s, f = uloha(o, {"poradie": ["sk"], "rezim": "audio", "zvuk": "aac", "kontajner": "mkv"})
        p = prud(f) if f else []
        skontroluj("bez FFmpeg: jazyk bez AAC ostane v Opus a okno to povie", s["text"] == "Hotovo"
                   and p == [("audio", "opus", "slo", "Slovenčina", 1)]
                   and any("bez FFmpeg ostane Opus" in r for r in s["log"]), (s, p))
        # bežné sťahovanie bez FFmpeg: najlepší obraz (VP9) + AAC aj Opus → MKV; „MP4“ → H.264 + AAC
        hotova = lambda s, u: (polozka(s, u) or {}).get("stav") in ("hotovo", "chyba")  # noqa: E731
        o.data("ulozit_nastavenia", {"audio_mode": "oboje"})
        uv, um = "https://www.youtube.com/watch?v=bezffmpeg01", "https://www.youtube.com/watch?v=bezffmpeg02"
        o.data("pridat", uv, "video")
        o.data("pridat", um, "mp4")
        s = o.cakaj(lambda s: hotova(s, uv) and hotova(s, um), 120)
        a, b = polozka(s, uv), polozka(s, um)
        pa = prud(out / "jz2" / a["subor"]) if a.get("subor") else []
        pb = prud(out / "jz2" / b["subor"]) if b.get("subor") else []
        skontroluj("bez FFmpeg: najlepšia kvalita = VP9 + AAC + Opus v MKV",
                   a["stav"] == "hotovo" and a["subor"].endswith(".mkv")
                   and [(x[0], x[1], x[3]) for x in pa] == [("video", "vp9", ""), ("audio", "aac", "AAC"),
                                                             ("audio", "opus", "Opus")], (a, pa))
        skontroluj("bez FFmpeg: MP4 pre TV = H.264 + AAC", b["stav"] == "hotovo" and b["subor"].endswith(".mp4")
                   and [(x[0], x[1]) for x in pb] == [("video", "h264"), ("audio", "aac")], (b, pb))
    finally:
        o.zatvor()


def youtube_fronta(o: Okno):
    """YouTube má vlastnú frontu: pomalé YouTube videá neblokujú bežné sťahovanie (aj pri „súčasne 1“)."""
    o.data("ulozit_nastavenia", {"parallel": 1, "parallel_yt": 1})
    pomale = [f"https://www.youtube.com/watch?v=pomaly0000{i}" for i in (1, 2)]
    volby = {"poradie": ["cs"], "original": False, "zvuk": "aac", "kontajner": "mkv", "kvalita": "Najlepšia",
             "rezim": "video", "bez_jazykov": "povodny"}
    o.data("pridat_vybrane", [{"url": u, "title": "Pomalé"} for u in pomale], "video", "Pomalé", volby)
    http = BASE + "/media/a.mp4?popri-youtube"
    o.data("pridat", http, "video")
    s = o.cakaj(lambda s: (polozka(s, http) or {}).get("stav") == "hotovo", 30)
    yt = [polozka(s, u) for u in pomale]
    skontroluj("fronta YouTube: bežné HTTP sa dokončí, kým YouTube (súčasne 1) ešte sťahuje a čaká",
               polozka(s, http)["stav"] == "hotovo" and not polozka(s, http)["youtube"]
               and [x["stav"] for x in yt] == ["stahuje", "caka"] and all(x["youtube"] for x in yt), (yt, polozka(s, http)))
    o.cakaj(lambda s: all((polozka(s, u) or {}).get("stav") == "hotovo" for u in pomale), 60)
    o.data("ulozit_nastavenia", {"parallel": 2, "parallel_yt": 2})


def doplnenie_titulkov(nastroj: Path, out: Path):
    """Doplnenie chýbajúcich titulkov do hotových MKV aj MP4 bez nového sťahovania videa; dôvod chýbania."""
    # chyba z 2.7.0: YouTube (bez PO tokenu) pošle na preklad HTTP 200 bez obsahu – titulky „chýbali“ bez dôvodu
    TIMEDTEXT["en"] = "prazdne"
    o = Okno(D / "cfg-jz3", KOMETA_YTDLP=str(nastroj))
    try:
        o.data("ulozit_nastavenia", {"outdir": str(out / "jz3")})
        urls = {"mkv": "https://www.youtube.com/watch?v=ruvideo0001", "mp4": "https://www.youtube.com/watch?v=ruvideo0002"}
        for k, u in urls.items():
            o.data("pridat_vybrane", [{"url": u, "title": "Ruské"}], "video", "RU " + k, {
                "poradie": ["cs"], "original": True, "zvuk": "aac", "kontajner": k, "kvalita": "Najlepšia",
                "rezim": "video", "bez_jazykov": "povodny", "titulky": "vybrane", "titulky_auto": True,
                "titulky_jazyky": ["cs", "sk", "en"], "titulky_original": True})
        s = o.cakaj(lambda s: all((polozka(s, u) or {}).get("stav") in ("hotovo", "chyba") for u in urls.values()), 120)
        p = {k: polozka(s, u) for k, u in urls.items()}
        f = {k: out / "jz3" / f"RU {k}" / p[k]["subor"] for k in urls}
        prazdna = "EN – YouTube poslal prázdnu odpoveď (HTTP 200 bez titulkov)"
        skontroluj("položky s chýbajúcimi titulkami: priebeh titulkov dávky vie, čo chýba",
                   all(p[k]["stav"] == "hotovo" and p[k]["titulky"] and p[k]["titulky_chybaju"] == "EN"
                       and p[k]["davka"].endswith(f"RU {k}") for k in urls), p)
        skontroluj("prázdna odpoveď YouTube na preklad: dôvod pri položke aj v zázname (nie tiché „chýba“)",
                   all(p[k]["titulky_dovod"] == prazdna for k in urls)
                   and sum(f"Bez titulkov {prazdna}" in z for z in s["zaznam"]) == 2,
                   ([p[k].get("titulky_dovod") for k in urls], s["zaznam"][-6:]))
        dovod_v_okne(o, "YouTube poslal prázdnu odpoveď (HTTP 200 bez titulkov)")
        # doplnenie, keď YouTube stále posiela prázdne titulky: nič sa nepridá, dôvod ostane a je v zázname
        o.data("titulky_doplnit", [p["mkv"]["id"]])
        s = o.cakaj(lambda s: any("titulky sa nepodarilo doplniť" in z for z in s["zaznam"])
                    and not polozka(s, urls["mkv"])["krok"], 60)
        skontroluj("doplnenie bez úspechu: položka ostane s dôvodom, záznam povie prečo",
                   polozka(s, urls["mkv"])["titulky_chybaju"] == "EN" and polozka(s, urls["mkv"])["titulky_dovod"] == prazdna
                   and any(f"titulky sa nepodarilo doplniť: {prazdna}" in z for z in s["zaznam"]), s["zaznam"][-4:])
        pred = {k: prud(f[k]) for k in urls}
        kap = doplnky(f["mkv"])[0]
        CESTY.clear()
        TIMEDTEXT["en"] = 200
        n = o.data("titulky_doplnit", [p["mkv"]["id"], p["mp4"]["id"], "neexistuje"])
        s = o.cakaj(lambda s: all(not polozka(s, u)["titulky_chybaju"] and not polozka(s, u)["krok"]
                                  for u in urls.values()), 60)
        po = {k: prud(f[k]) for k in urls}
        en = {"mkv": ("subtitle", "subrip", "eng", "Angličtina – automatický preklad YouTube", 0),
              "mp4": ("subtitle", "mov_text", "eng", "Angličtina – automatický preklad YouTube", 0)}
        skontroluj("doplnenie titulkov: MKV aj MP4 – EN pridané za ostatné, ostatné stopy bez zmeny, dôvod zmizne",
                   n == 2 and all(po[k] == pred[k] + [en[k]] for k in urls)
                   and [x[2] for x in po["mkv"] if x[0] == "subtitle"] == ["cze", "slo", "rus", "eng"]
                   and [x[2] for x in po["mp4"] if x[0] == "subtitle"] == ["ces", "slk", "rus", "eng"]
                   and not any(polozka(s, u).get("titulky_dovod") for u in urls.values())
                   and bytes([0x22, 0xB5, 0x9D, 0x82]) + b"en" in f["mkv"].read_bytes(), (pred, po))
        skontroluj("doplnenie titulkov: video ani zvuk sa nesťahujú znova (len obrázok súboru), kapitoly ostanú, meno súboru rovnaké",
                   not any("/media/yt/" in c and "obal" not in c for c in CESTY) and any("tlang=en" in c for c in CESTY)
                   and doplnky(f["mkv"])[0] == kap and f["mkv"].is_file() and f["mp4"].is_file()
                   and not any(x.name.startswith(".") for x in f["mkv"].parent.iterdir()), CESTY)
        skontroluj("doplnenie titulkov: súhrn v zázname",
                   any("Doplnenie titulkov: Titulky sú doplnené pri všetkých videách (2)" in z for z in s["zaznam"]),
                   s["zaznam"][-6:])
    finally:
        o.zatvor()
        TIMEDTEXT["en"] = 429


def dovod_v_okne(o: Okno, dovod: str):
    """Sťahovanie v Chromiu: pri hotovej položke „Chýbajú titulky: EN“, Doplniť titulky a dôvod."""
    try:
        from playwright.sync_api import sync_playwright
    except ImportError:
        print("  (Playwright nie je – dôvod v okne preskakujem)")
        return
    with sync_playwright() as pw:
        b = pw.chromium.launch()
        try:
            s = b.new_page(viewport={"width": 1280, "height": 1000})
            s.route("**/i.ytimg.com/**", lambda r: r.fulfill(status=204, body=""))
            s.goto(o.url)
            s.get_by_role("heading", name="Sťahovanie").wait_for(timeout=15000)
            s.get_by_text(f"Prečo: {dovod}").first.wait_for(timeout=15000)
            skontroluj("okno: pri položke „Chýbajú titulky: EN“, tlačidlo Doplniť titulky a dôvod (bez opakovania EN)",
                       s.get_by_text("Chýbajú titulky: EN").count() >= 2
                       and s.get_by_role("button", name="Doplniť titulky").count() >= 2
                       and s.get_by_text(f"Prečo: {dovod}", exact=True).count() >= 2)
        finally:
            b.close()


RU_N = "Самая Смертоносная Метель В Истории Человечества | ИРАН 1972"
SK_N = "Najsmrteľnejšia snehová víchrica v dejinách ľudstva | IRÁN 1972"
CS_N = "Nejsmrtelnější sněhová bouře v dějinách lidstva | ÍRÁN 1972"
EN_N = "The Deadliest Blizzard in Human History | IRAN 1972"


def nazvy_videi(out: Path):
    """Názvy videí z YouTube v jazyku CZ → SK → EN → originál (falošný YouTube a yt-dlp)."""
    print("Názvy videí z YouTube v jazyku podľa poradia")
    from playwright.sync_api import sync_playwright
    info = json.loads((D / "info.json").read_text(encoding="utf-8"))
    d = D / "nazvy"
    d.mkdir()
    yt = lambda i: f"https://www.youtube.com/watch?v={i}"  # noqa: E731
    bez = lambda t: t.replace("|", "-").replace(":", " -")  # meno súboru  # noqa: E731
    NAZVY_YT.update({
        # CZ preklad chýba (YouTube vráti pôvodný), SK a EN sú
        "nazvyRu0001": {"orig": RU_N, "hl": {"cs": RU_N, "sk": SK_N, "en": EN_N}},
        "nazvyMp4001": {"orig": RU_N, "hl": {"cs": RU_N, "sk": SK_N, "en": EN_N}},
        # strojový preklad do každého jazyka
        "nazvyStr001": {"orig": RU_N, "hl": {"cs": CS_N, "sk": SK_N, "en": EN_N}},
        # pri chýbajúcej češtine YouTube vráti angličtinu
        "nazvyCsE001": {"orig": RU_N, "hl": {"cs": EN_N, "sk": SK_N, "en": EN_N}},
        # žiadny preklad
        "nazvyNic001": {"orig": RU_N, "hl": {}},
        "kanalVid001": {"orig": RU_N + " 1", "hl": {}},
        "kanalVid002": {"orig": RU_N + " 2", "hl": {}},
        "nazvyPomal1": {"orig": RU_N, "hl": {"cs": CS_N}},
        "nazvyPomal2": {"orig": RU_N, "hl": {"cs": CS_N}},
        "nazvyBot001": {"orig": RU_N, "hl": {"cs": CS_N}, "bot": True},
    })
    vetvy = []
    for vid, v in NAZVY_YT.items():
        (d / f"i_{vid}.json").write_text(json.dumps(dict(info, id=vid, title=v["orig"])), encoding="utf-8")
        pomaly = "sleep 30; " if "Pomal" in vid else ""
        vetvy.append(f"*{vid}*) {pomaly}cat '{d / f'i_{vid}.json'}';;")
    kanal = lambda tit, n1, n2: {"_type": "playlist", "title": tit, "channel": tit.rsplit(" - ", 1)[0], "entries": [  # noqa: E731
        {"id": "kanalVid001", "url": yt("kanalVid001"), "title": n1, "duration": 3, "ie_key": "Youtube"},
        {"id": "kanalVid002", "url": yt("kanalVid002"), "title": n2, "duration": 3, "ie_key": "Youtube"}]}
    (d / "pl_en.json").write_text(json.dumps(kanal("UKAZKA: One day in history - Videos", EN_N + " 1", EN_N + " 2")))
    (d / "pl_cs.json").write_text(json.dumps(kanal("UKAZKA: Один день в истории - Videa", RU_N + " 1", CS_N + " 2")))
    (d / "pl_sk.json").write_text(json.dumps(kanal("UKAZKA: Один день в истории - Videá", SK_N + " 1", SK_N + " 2")))
    nastroj = d / "yt-dlp"
    nastroj.write_text("#!/bin/sh\ncase \"$*\" in\n"
                       f"*--flat-playlist*lang=cs*) cat '{d / 'pl_cs.json'}';;\n"
                       f"*--flat-playlist*lang=sk*) cat '{d / 'pl_sk.json'}';;\n"
                       f"*--flat-playlist*) cat '{d / 'pl_en.json'}';;\n" + "\n".join(vetvy)
                       + f"\n*) cat '{D / 'info.json'}';;\nesac\n", encoding="utf-8")
    nastroj.chmod(0o755)
    o = Okno(D / "cfg-nazvy", KOMETA_YTDLP=str(nastroj))
    try:
        o.data("ulozit_nastavenia", {"outdir": str(out / "nazvy")})
        skontroluj("nastavenia: predvolené poradie názvov CZ → SK → EN",
                   o.data("init")["nastavenia"].get("nazvy_jazyky") == ["cs", "sk", "en"])
        for vid, cakany, jazyk in (("nazvyRu0001", SK_N, "sk"), ("nazvyStr001", CS_N, "cs"),
                                   ("nazvyCsE001", SK_N, "sk"), ("nazvyNic001", RU_N, "")):
            n = o.data("jazyky_nacitat", yt(vid))
            skontroluj(f"jedno video ({vid}): názov {jazyk or 'pôvodný'}",
                       n["nazov"] == cakany and n["jazyk_nazvu"] == jazyk and n["povodny_nazov"] == RU_N, n)
        o.data("jazyky_nacitat", yt("nazvyRu0001"))
        o.data("jazyky_stiahnut", {"poradie": ["cs"], "rezim": "video", "zvuk": "aac", "kontajner": "mkv"})
        st = o.cakaj(lambda s: not s["jazyky"]["busy"], 90)["jazyky"]
        f = Path(st["file"]) if st["file"] else None
        _, tagy, _, _ = doplnky(f) if f else (0, {}, 0, 0)
        skontroluj("súbor a značky: preložený názov, pôvodný ako ORIGINAL/TITLE",
                   f is not None and f.name == f"{bez(SK_N)} [cs].mkv" and tagy.get("title") == SK_N
                   and RU_N in tagy.values() and any("Názov (slovenčina)" in r for r in st["log"]), (st, tagy))
        # bežné sťahovanie z YouTube (nie jazykové): rovnaké poradie
        o.data("pridat", yt("nazvyMp4001"), "mp4")
        s = o.cakaj(lambda s: (polozka(s, yt("nazvyMp4001")) or {}).get("stav") in ("hotovo", "chyba"), 90)
        m = polozka(s, yt("nazvyMp4001"))
        _, tagy, _, _ = doplnky(out / "nazvy" / m["subor"]) if m.get("subor") else (0, {}, 0, 0)
        skontroluj("bežné sťahovanie: názov položky aj súboru preložený, pôvodný v MP4",
                   m["stav"] == "hotovo" and m["nazov"] == SK_N and m["subor"] == f"{bez(SK_N)} [nazvyMp4001].mp4"
                   and tagy.get("title") == SK_N and RU_N in tagy.values(), (m, tagy))
        # poradie v nastaveniach
        o.data("ulozit_nastavenia", {"nazvy_jazyky": ["en", "xx", "en"]})
        skontroluj("nastavenia: len známe jazyky bez opakovania", o.data("init")["nastavenia"]["nazvy_jazyky"] == ["en"])
        skontroluj("poradie EN", o.data("jazyky_nacitat", yt("nazvyStr001"))["nazov"] == EN_N)
        o.data("ulozit_nastavenia", {"nazvy_jazyky": []})
        skontroluj("prázdne poradie = vždy pôvodný názov", o.data("jazyky_nacitat", yt("nazvyStr001"))["nazov"] == RU_N)
        o.data("ulozit_nastavenia", {"nazvy_jazyky": ["cs", "sk", "en"]})
        # viac odkazov naraz
        z = o.data("jazyky_zistit", [yt("nazvyRu0001"), yt("nazvyStr001")])
        skontroluj("viac odkazov: názvy podľa poradia", [v["nazov"] for v in z["videa"]] == [SK_N, CS_N], z["videa"])
        # kanál: názvy v jazykoch zo zoznamu, pôvodný z oEmbed; v okne = vo fronte = v súbore
        k = o.data("kolekcia", "https://www.youtube.com/@ukazka", "videos")
        nv = o.data("nazvy_videi", [{"id": e["id"], "kandidati": e["kandidati"]} for e in k["entries"]], "ru")
        skontroluj("kanál: názov kanála a videí podľa poradia (CZ chýba → SK, CZ je → CZ)",
                   k["title"] == "UKAZKA: One day in history" and [x["nazov"] for x in nv] == [SK_N + " 1", CS_N + " 2"]
                   and [x["povodny"] for x in nv] == [RU_N + " 1", RU_N + " 2"], (k, nv))
        volby = {"poradie": ["cs"], "original": False, "zvuk": "aac", "kontajner": "mkv", "kvalita": "Najlepšia",
                 "rezim": "video", "bez_jazykov": "povodny"}
        o.data("pridat_vybrane", [{"url": yt(x["id"]), "title": x["nazov"], "nazvy": x["nazvy"]} for x in nv],
               "video", k["title"], volby)
        s = o.cakaj(lambda s: all((polozka(s, yt(i)) or {}).get("stav") in ("hotovo", "chyba")
                                  for i in ("kanalVid001", "kanalVid002")), 120)
        a, b = polozka(s, yt("kanalVid001")), polozka(s, yt("kanalVid002"))
        subor_a = out / "nazvy" / "UKAZKA - One day in history" / (a["subor"] or "-")
        skontroluj("kanál: názov vo fronte aj súbor = názov v okne, priečinok podľa názvu kanála",
                   a["nazov"] == SK_N + " 1" and b["nazov"] == CS_N + " 2" and a["subor"] == f"{bez(SK_N)} 1 [cs].mkv"
                   and b["subor"] == f"{bez(CS_N)} 2 [cs].mkv" and subor_a.exists(), (a, b))
        # rozhranie: dialóg kanála ukáže preložené názvy; Vymazať frontu v karte Jazykové stopy
        o.data("ulozit_nastavenia", {"parallel": 2})
        o.data("pridat_vybrane", [{"url": yt("nazvyPomal1"), "title": "a"}, {"url": yt("nazvyPomal2"), "title": "b"}],
               "video", "", volby)
        o.data("pridat", BASE + "/velky.bin", "video")
        with sync_playwright() as p:
            br = p.chromium.launch()
            s = br.new_page(viewport={"width": 1280, "height": 1000})
            s.route("**/i.ytimg.com/**", lambda r: r.fulfill(status=204, body=""))
            s.goto(o.url)
            s.get_by_role("button", name="Nastavenia").first.click()
            s.get_by_text("Jazyk názvov videí z YouTube").wait_for(timeout=10000)
            skontroluj("nastavenia: poradie jazykov názvov v okne",
                       s.locator(".poradie-nazvov .kod").all_inner_texts() == ["CZ", "SK", "EN", "pôvodný názov"])
            s.get_by_role("button", name="Jazykové stopy").first.click()
            s.get_by_text("Vo fronte s jazykovými stopami").wait_for(timeout=10000)
            s.get_by_role("button", name="Vymazať frontu").click()
            s.get_by_role("alertdialog").wait_for(timeout=5000)
            if os.environ.get("KOMETA_SNIMKY"):
                s.screenshot(path=str(Path(os.environ["KOMETA_SNIMKY"]) / "jazyky-vymazat-front.png"))
            s.get_by_role("alertdialog").get_by_role("button", name="Vymazať frontu").click()
            s.wait_for_timeout(1500)
            st = o.data("stav")
            skontroluj("Vymazať frontu: preč všetky jazykové položky (aj bežiace), iné sťahovanie ostane",
                       not [x for x in st["polozky"] if x.get("jazyky")]
                       and any(x["url"] == BASE + "/velky.bin" for x in st["polozky"]) and subor_a.exists(),
                       [(x["url"], x["stav"]) for x in st["polozky"]])
            o.data("odstranit", [x["id"] for x in st["polozky"] if x["url"] == BASE + "/velky.bin"])
            s.locator("#yt-url").fill("https://www.youtube.com/@ukazka")
            s.get_by_role("button", name="Načítať jazyky").click()
            s.get_by_text(SK_N + " 1").wait_for(timeout=20000)
            s.get_by_text(CS_N + " 2").wait_for(timeout=20000)
            skontroluj("dialóg kanála: názvy podľa poradia a názov kanála",
                       s.get_by_text("UKAZKA: One day in history").count() > 0)
            if os.environ.get("KOMETA_SNIMKY"):
                s.screenshot(path=str(Path(os.environ["KOMETA_SNIMKY"]) / "playlist-nazvy.png"))
            br.close()
    finally:
        o.zatvor()
    # YouTube žiada overenie: Kometa prestane a použije pôvodný názov
    o = Okno(D / "cfg-nazvy-bot", KOMETA_YTDLP=str(nastroj))
    try:
        n1 = o.data("jazyky_nacitat", yt("nazvyBot001"))
        n2 = o.data("jazyky_nacitat", yt("nazvyStr001"))
        skontroluj("ochrana proti botom: pôvodný názov a ďalej sa YouTube nepýta",
                   n1["nazov"] == RU_N and n2["nazov"] == RU_N and n1["jazyk_nazvu"] == "", (n1, n2))
    finally:
        o.zatvor()


def cislovanie_kanala(out: Path):
    """Názov kanála podľa poradia jazykov a číslovanie súborov podľa poradia zverejnenia."""
    print("Kanál: názov priečinka v jazyku a číslovanie podľa poradia zverejnenia")
    from playwright.sync_api import sync_playwright
    d = D / "cislovanie"
    d.mkdir()
    yt = lambda i: f"https://www.youtube.com/watch?v={i}"  # noqa: E731
    datum = lambda i: time.strftime("%Y%m%d", time.gmtime(1577836800 + i * 86400))  # noqa: E731
    # kanál so 105 videami, od najnovšieho (tak ich dáva YouTube)
    videa = [{"id": f"cisla{i:06d}", "url": yt(f"cisla{i:06d}"), "title": f"Diel {i}", "duration": 3,
              "upload_date": datum(i), "ie_key": "Youtube"} for i in range(105, 0, -1)]
    pl = lambda tit, e: {"_type": "playlist", "title": tit + " - Videos", "channel": tit, "entries": e}  # noqa: E731
    (d / "cisla.json").write_text(json.dumps(pl("Kronika", videa)), encoding="utf-8")
    zle = [dict(x) for x in videa[:5]]
    zle[1]["upload_date"] = "20990101"  # nie je zoradené podľa dátumu
    (d / "zle.json").write_text(json.dumps(pl("Zlý", zle)), encoding="utf-8")
    (d / "playlist.json").write_text(json.dumps({"_type": "playlist", "title": "Môj výber", "entries": videa[:12]}),
                                     encoding="utf-8")
    nastroj = d / "yt-dlp"
    nastroj.write_text("#!/bin/sh\ncase \"$*\" in\n"
                       f"*--flat-playlist*@kronika*) cat '{d / 'cisla.json'}';;\n"
                       f"*--flat-playlist*@neuplny*) cat '{d / 'cisla.json'}'; "
                       "echo 'WARNING: [youtube:tab] Incomplete data received. Giving up after 3 retries' >&2;;\n"
                       f"*--flat-playlist*@zly*) cat '{d / 'zle.json'}';;\n"
                       f"*--flat-playlist*list=*) cat '{d / 'playlist.json'}';;\n"
                       f"*) cat '{D / 'info.json'}';;\nesac\n", encoding="utf-8")
    nastroj.chmod(0o755)
    # stránka kanála: český názov je, slovenský nie (YouTube vráti pôvodný), anglický je
    KANALY_YT["/@kronika"] = {"orig": "Хроника: Один день в истории",
                              "hl": {"cs": "Kronika: Jeden den v dějinách", "en": "Chronicle: One day in history"}}
    KANALY_YT["/@neuplny"] = {"orig": "Хроника", "hl": {}}
    o = Okno(D / "cfg-cislovanie", KOMETA_YTDLP=str(nastroj))
    try:
        o.data("ulozit_nastavenia", {"outdir": str(out / "cisla")})
        k = o.data("kolekcia", "https://www.youtube.com/@kronika", "videos")
        c = [e.get("cislo") for e in k["entries"]]
        skontroluj("kanál: názov priečinka podľa poradia (CZ je → CZ), pôvodný známy",
                   k["title"] == "Kronika: Jeden den v dějinách" and k["title_jazyk"] == "cs"
                   and k["title_povodny"] == "Хроника: Один день в истории", (k["title"], k.get("title_jazyk")))
        skontroluj("kanál: čísla podľa zverejnenia – najstaršie 1, najnovšie 105, šírka 3",
                   c[0] == 105 and c[-1] == 1 and c == list(range(105, 0, -1))
                   and k["cislovanie"] == {"druh": "zverejnenie", "sirka": 3}, (c[:3], k["cislovanie"]))
        o.data("ulozit_nastavenia", {"nazvy_jazyky": ["sk"]})
        k2 = o.data("kolekcia", "https://www.youtube.com/@kronika", "videos")
        skontroluj("kanál bez slovenského názvu: ostane pôvodný (a okno to vie)",
                   k2["title"] == "Хроника: Один день в истории" and k2["title_jazyk"] == "", k2["title"])
        o.data("ulozit_nastavenia", {"nazvy_jazyky": ["cs", "sk", "en"]})
        n = o.data("kolekcia", "https://www.youtube.com/@neuplny", "videos")
        z = o.data("kolekcia", "https://www.youtube.com/@zly", "videos")
        skontroluj("neúplný zoznam alebo zlé poradie: bez čísel a zápis do záznamu",
                   "dovod" in n["cislovanie"] and "cislo" not in n["entries"][0]
                   and "dovod" in z["cislovanie"] and "cislo" not in z["entries"][0]
                   and any("číslovanie podľa poradia sa nedá" in r for r in o.data("stav")["zaznam"]),
                   (n["cislovanie"], z["cislovanie"]))
        p = o.data("kolekcia", "https://www.youtube.com/playlist?list=PLvyber", "videos")
        skontroluj("playlist: čísla podľa poradia v playliste",
                   [e["cislo"] for e in p["entries"]] == list(range(1, 13))
                   and p["cislovanie"] == {"druh": "playlist", "sirka": 2}, p["cislovanie"])
        # stiahnuté len najnovšie a jedno staré: čísla ostanú podľa celého kanála
        e105, e7 = k["entries"][0], k["entries"][98]
        volby = {"poradie": ["cs"], "original": False, "zvuk": "aac", "kontajner": "mkv", "kvalita": "Najlepšia",
                 "rezim": "video", "bez_jazykov": "povodny"}
        nz = lambda e: {"povodny": "", "jazyk_originalu": "", "kandidati": e["kandidati"]}  # noqa: E731
        o.data("pridat_vybrane", [{"url": e105["url"], "title": e105["title"], "predpona": "105_", "nazvy": nz(e105)},
                                  {"url": e7["url"], "title": e7["title"], "predpona": "007_", "nazvy": nz(e7)},
                                  {"url": yt("cisla000050"), "title": "x", "predpona": "../"}],
               "video", k["title"], volby)
        o.data("pridat_vybrane", [{"url": k["entries"][1]["url"], "title": "Diel 104", "predpona": "104_",
                                   "nazvy": nz(k["entries"][1])}], "mp4", "", None)
        hotove = lambda s, u: (polozka(s, u) or {}).get("stav") in ("hotovo", "chyba")  # noqa: E731
        s = o.cakaj(lambda s: all(hotove(s, u) for u in (e105["url"], e7["url"], yt("cisla000050"),
                                                         k["entries"][1]["url"])), 180)
        a, b, x, m = (polozka(s, u) for u in (e105["url"], e7["url"], yt("cisla000050"), k["entries"][1]["url"]))
        skontroluj("súbory s číslom podľa zverejnenia (jazykové aj bežné), zlé číslo sa zahodí",
                   a["subor"].startswith("105_Diel 105 [") and b["subor"].startswith("007_Diel 7 [")
                   and not x["subor"].startswith(".") and "_" not in x["subor"][:4]
                   and m["subor"].startswith("104_Diel 104 [") and m["subor"].endswith(".mp4")
                   and (out / "cisla" / "Kronika - Jeden den v dějinách" / a["subor"]).exists(),
                   (a["subor"], b["subor"], x["subor"], m["subor"]))
        with sync_playwright() as pw:
            br = pw.chromium.launch()
            st = br.new_page(viewport={"width": 1280, "height": 1000})
            st.route("**/i.ytimg.com/**", lambda r: r.fulfill(status=204, body=""))
            st.goto(o.url)
            st.get_by_role("button", name="Playlist alebo kanál").first.click()
            st.locator("#pl-url").fill("https://www.youtube.com/@kronika")
            st.get_by_role("button", name="Načítať", exact=True).click()
            st.get_by_text("Diel 105").first.wait_for(timeout=20000)
            prep = st.get_by_role("switch", name="Číslovať podľa poradia zverejnenia")
            skontroluj("dialóg: číslovanie zapnuté s priečinkom, číslo pri videu",
                       prep.get_attribute("aria-checked") == "true" and st.locator(".mriezka .cislo").first.inner_text() == "105")
            if os.environ.get("KOMETA_SNIMKY"):
                st.screenshot(path=str(Path(os.environ["KOMETA_SNIMKY"]) / "playlist-cislovanie.png"))
            st.get_by_role("switch", name="Do vlastného priečinka").click()
            skontroluj("dialóg: bez vlastného priečinka predvolene bez čísel", prep.get_attribute("aria-checked") == "false")
            prep.click()
            skontroluj("dialóg: číslovanie sa dá zapnúť aj samostatne", prep.get_attribute("aria-checked") == "true")
            br.close()
    finally:
        o.zatvor()


def restart(out: Path):
    print("Zatvorenie počas sťahovania a pokračovanie po spustení")
    cfg = D / "cfg-restart"
    o = Okno(cfg)
    uv = BASE + "/velky.bin"
    try:
        o.data("ulozit_nastavenia", {"outdir": str(out / "re")})
        o.data("pridat", uv, "video")
        o.cakaj(lambda s: (polozka(s, uv) or {}).get("hotovo", 0) > (2 << 20), 30)
    finally:
        kod = o.zatvor()
    ulozeny = json.loads((cfg / "fronta-jadro.json").read_text(encoding="utf-8"))["polozky"][0]
    skontroluj("po zatvorení: položka čaká na pokračovanie", kod == 0 and ulozeny["stav"] == "caka", (kod, ulozeny))
    o = Okno(cfg)
    try:
        s = o.cakaj(lambda s: polozka(s, uv)["stav"] in ("hotovo", "chyba"), 60)
        f = out / "re" / "velky.bin"
        skontroluj("po novom spustení sa dokončí správne", polozka(s, uv)["stav"] == "hotovo"
                   and hashlib.sha256(f.read_bytes()).digest() == hashlib.sha256(VELKY).digest(), polozka(s, uv))
    finally:
        o.zatvor()


def rozhranie(o: Okno, out: Path):
    try:
        from playwright.sync_api import sync_playwright
    except ImportError:
        print("Rozhranie: Playwright nie je nainštalovaný – preskakujem")
        return
    print("Rozhranie v Chromiu nad jadrom v Ruste")
    with sync_playwright() as p:
        b = p.chromium.launch()
        s = b.new_page(viewport={"width": 1280, "height": 860})
        chyby_js = []
        s.on("pageerror", lambda e: chyby_js.append(str(e)))
        s.goto(o.url)
        s.get_by_role("heading", name="Sťahovanie").wait_for(timeout=15000)
        pole = s.locator("textarea, input[type=url], input[type=text]").first
        pole.fill(BASE + "/media/b.mp4")
        s.get_by_role("button", name="Stiahnuť").click()
        s.get_by_text("b.mp4").first.wait_for(timeout=20000)
        o.cakaj(lambda st: (polozka(st, BASE + "/media/b.mp4") or {}).get("stav") == "hotovo", 20)
        # označiť a presunúť: tlačidlá poradia v lište označených
        s.locator(".polozka input.volba").first.check()
        s.get_by_role("button", name="Presunúť úplne hore").click()
        s.get_by_role("button", name="Presunúť úplne dole").click()
        skontroluj("rozhranie: označené položky sa dajú presúvať (hore, vyššie, nižšie, dole)",
                   all(s.get_by_role("button", name=n).count() == 1 for n in
                       ("Presunúť úplne hore", "Presunúť vyššie", "Presunúť nižšie", "Presunúť úplne dole")))
        s.get_by_role("button", name="Zrušiť výber").click()
        s.get_by_role("button", name="Nastavenia").first.click()
        s.get_by_role("heading", name="Pomocníci").wait_for(timeout=10000)
        skontroluj("rozhranie: Nastavenia ukazujú pomocníkov yt-dlp a FFmpeg", s.get_by_text("yt-dlp", exact=True).count() >= 1)
        # šetrenie linky: sekcia v Nastaveniach a rýchly prepínač v bočnom paneli
        skontroluj("rozhranie: Nastavenia → Šetrenie linky",
                   s.get_by_role("heading", name="Šetrenie linky").count() == 1
                   and s.get_by_role("button", name="Zmerať teraz").count() == 1)
        s.locator(".linka .hlava").click()
        s.get_by_role("radio", name="50 %").click()
        s.wait_for_timeout(500)
        n = o.data("ulozit_nastavenia", {})
        st = o.data("stav")["linka"]
        hodnota = s.locator(".linka .hodnota").inner_text()
        skontroluj("rozhranie: bočný panel – 50 % linky platí hneď",
                   n["linka_zapnute"] is True and n["linka_rezim"] == "podiel" and n["linka_podiel"] == 50
                   and st["zapnute"] and ("50 %" in hodnota or "nezmeraná" in hodnota), (n.get("linka_podiel"), st, hodnota))
        s.get_by_role("radio", name="Vyp").click()
        s.wait_for_timeout(500)
        skontroluj("rozhranie: bočný panel – vypnutie", o.data("ulozit_nastavenia", {})["linka_zapnute"] is False
                   and s.locator(".linka .hodnota").inner_text() == "vypnuté")
        s.get_by_role("button", name="Jazykové stopy").first.click()
        s.get_by_role("heading", name="Jazykové stopy").first.wait_for(timeout=10000)
        skontroluj("rozhranie: Jazykové stopy sú dostupné aj v aplikácii",
                   s.get_by_text("Pribudne v ďalšej verzii aplikácie").count() == 0)
        skontroluj("rozhranie bez chýb JavaScriptu", not chyby_js, chyby_js)
        b.close()


def pomocnici():
    """Kometa si sama doinštaluje vlastný yt-dlp a Deno, aktualizuje ich a Deno dá yt-dlp-u."""
    print("Pomocníci: vlastný yt-dlp a Deno, aktualizácie")
    cfg = D / "cfg-pom"
    n = cfg / "nastroje"
    env = dict(PATH="/usr/bin:/bin", KOMETA_POMOCNICI="hned", KOMETA_YTDLP_ZAKLAD=BASE + "/vydania")
    GH.update(ytdlp="2099.01.01", deno="v2.5.6")
    o = Okno(cfg, **env)
    try:
        s = o.cakaj(lambda s: s["nastroje"]["ytdlp"] and s["nastroje"]["deno"] and not s["nastroje"]["instaluje"], 40)
        skontroluj("po štarte sám doinštaluje yt-dlp a Deno (overené, s verziou)",
                   (n / "yt-dlp").read_bytes() == FALOSNY_YTDLP and (n / "deno").read_bytes() == FALOSNE_DENO
                   and os.access(n / "deno", os.X_OK) and (n / "yt-dlp.verzia").read_text() == "2099.01.01"
                   and (n / "deno.verzia").read_text() == "2.5.6" and s["nastroje"]["deno_vlastne"]
                   and not [x for x in n.iterdir() if "rozbal" in x.name or "stahuje" in x.name], s["nastroje"])
        skontroluj("pri prvom stiahnutí povie, odkiaľ pomocníkov berie a pod akou licenciou",
                   any("yt-dlp (GPLv3+) a Deno (MIT) z ich oficiálnych vydaní" in x for x in s["zaznam"]), s["zaznam"][-5:])
    finally:
        o.zatvor()
    cas_deno =(n / "deno").stat().st_mtime_ns
    GH.update(ytdlp="2099.02.02", deno="v2.6.0")
    o = Okno(cfg, **env)
    try:
        o.cakaj(lambda s: (n / "yt-dlp.verzia").read_text() == "2099.02.02" and not s["nastroje"]["instaluje"], 40)
        time.sleep(1)
        skontroluj("nový yt-dlp sa stiahne sám; Deno len pri novej hlavnej verzii",
                   (n / "yt-dlp.verzia").read_text() == "2099.02.02" and (n / "deno").stat().st_mtime_ns == cas_deno)
    finally:
        o.zatvor()
    # yt-dlp dostane cestu k Deno
    zaznam = D / "ytdlp-args.txt"
    nastroj = D / "ytdlp-zaznam"
    nastroj.write_text(f"#!/bin/sh\necho \"$@\" >> {zaznam}\nexit 1\n")
    nastroj.chmod(0o755)
    o = Okno(D / "cfg-pom2", KOMETA_YTDLP=str(nastroj), KOMETA_DENO=str(n / "deno"))
    try:
        u = "https://www.youtube.com/watch?v=jsruntime01"
        o.data("pridat", u, "video")
        o.cakaj(lambda s: (polozka(s, u) or {}).get("stav") in ("hotovo", "chyba"), 30)
        t = zaznam.read_text() if zaznam.exists() else ""
        skontroluj("yt-dlp dostane Deno: --js-runtimes deno:…", f"--js-runtimes deno:{n / 'deno'}" in t, t[:300])
    finally:
        o.zatvor()


def vydanie(verzia: str, obsah: bytes, zly_sucet: bool = False):
    """Falošné vydanie na GitHube: latest.json, inštalátor a SHA256SUMS.txt."""
    a = D / "akt"
    a.mkdir(exist_ok=True)
    meno = f"Kometa-{verzia}-windows-x64-setup.exe"
    program = f"kometa-{verzia}-linux-x86_64-noGUI"
    (a / meno).write_bytes(obsah)
    (a / program).write_bytes(obsah)
    sucet = "0" * 64 if zly_sucet else hashlib.sha256(obsah).hexdigest()
    (a / "SHA256SUMS.txt").write_text(f"# Kometa {verzia}\n{sucet}  {meno}\n{sucet}  {program}\n", encoding="utf-8")
    url = lambda n: f"{BASE}/aktualizacia/{n}"  # noqa: E731
    (a / "latest.json").write_text(json.dumps({
        "tag_name": f"v{verzia}", "html_url": "https://github.com/tarzanislav/kometa/releases/tag/v" + verzia,
        "assets": [{"name": meno, "size": len(obsah), "browser_download_url": url(meno),
                    "digest": "sha256:" + hashlib.sha256(obsah).hexdigest()},
                   {"name": program, "size": len(obsah), "browser_download_url": url(program)},
                   {"name": "SHA256SUMS.txt", "browser_download_url": url("SHA256SUMS.txt")}]}), encoding="utf-8")


def aktualizacie():
    """Nová verzia: stiahnutie a overenie súčtom, inštalácia výhradne po kliknutí (hneď alebo pri ďalšom
    spustení, raz), ochrana."""
    print("Aktualizácia len po kliknutí")
    cfg = D / "cfg-akt"
    env = dict(KOMETA_AKTUALIZACIE_ZAKLAD=BASE + "/aktualizacia/latest", KOMETA_AKTUALIZACIE_SKUSKA="1",
               KOMETA_AKTUALIZACIE_BALIK="instalator")
    spustene = cfg / "aktualizacia" / "spustene.txt"
    vydanie("99.0.0", b"MZ falosny instalator")
    o = Okno(cfg, **env)
    try:
        s = o.cakaj(lambda s: (s.get("aktualizacia") or {}).get("pripravena"), 30)["aktualizacia"]
        skontroluj("nová verzia stiahnutá a overená (SHA256SUMS aj odtlačok GitHubu), čaká na kliknutie",
                   s["najnovsia"] == "99.0.0" and not s["pri_starte"] and s["balik"] == "instalator"
                   and (cfg / "aktualizacia" / "Kometa-99.0.0-windows-x64-setup.exe").read_bytes() == b"MZ falosny instalator"
                   and s["stranka"].endswith("v99.0.0"), s)
        o.data("ulozit_nastavenia", {"aktualizacie": True})
        o.zatvor()
        skontroluj("bez kliknutia sa nič nenainštaluje pri zatvorení", not spustene.exists())
        o = Okno(cfg, **env)
        o.cakaj(lambda s: (s.get("aktualizacia") or {}).get("pripravena"), 30)
        time.sleep(3)
        skontroluj("bez kliknutia sa nič nenainštaluje ani pri spustení", not spustene.exists())
        o.zatvor()
        # príprava od staršej Komety: príznak automatickej inštalácie nikto neodklikol
        caka = cfg / "aktualizacia" / "caka.json"
        stara = json.loads(caka.read_text(encoding="utf-8"))
        stara.pop("zvolene_pri_starte")
        caka.write_text(json.dumps(stara | {"pri_starte": True, "pokusy": 0}), encoding="utf-8")
        o = Okno(cfg, **env)
        s = o.cakaj(lambda s: (s.get("aktualizacia") or {}).get("pripravena"), 30)["aktualizacia"]
        time.sleep(3)
        skontroluj("príprava od staršej Komety sa len ponúkne na kliknutie", s["pripravena"] and not s["pri_starte"]
                   and not spustene.exists(), s)
        # voľba „pri ďalšom spustení“ sa dá zrušiť
        o.data("aktualizacia_pri_starte", True)
        s = o.data("aktualizacia_pri_starte", False)
        o.zatvor()
        o = Okno(cfg, **env)
        time.sleep(3)
        skontroluj("zrušená voľba „pri ďalšom spustení“ nič nenainštaluje", not s["pri_starte"] and not spustene.exists(), s)
        r = o.volaj("aktualizacia_instaluj")
        skontroluj("Nainštalovať teraz: spustí overený inštalátor", r["ok"] and spustene.is_file()
                   and spustene.read_text().startswith("Instalator") and "99.0.0" in spustene.read_text(), r)
    finally:
        o.zatvor()
    spustene.unlink()
    o = Okno(cfg, **env)
    try:
        s = o.cakaj(lambda s: (s.get("aktualizacia") or {}).get("chyba"), 15)["aktualizacia"]
        time.sleep(2)
        skontroluj("nedokončená inštalácia sa pri štarte neopakuje dookola, okno to povie",
                   not spustene.exists() and "minule nedokončila" in s["chyba"] and s["pripravena"], s)
        s = o.data("aktualizacia_pri_starte")
        skontroluj("Pri ďalšom spustení: zvolené kliknutím, teraz sa nič nespustí", s["pri_starte"] and not spustene.exists(), s)
    finally:
        o.zatvor()
    o = Okno(cfg, **env)
    try:
        time.sleep(3)
        skontroluj("Pri ďalšom spustení: po kliknutí sa nainštaluje", spustene.is_file(), list((cfg / "aktualizacia").iterdir()))
    finally:
        o.zatvor()
    spustene.unlink()
    o = Okno(cfg, **env)
    try:
        time.sleep(3)
        skontroluj("súhlas platí len raz", not spustene.exists())
    finally:
        o.zatvor()
    # samostatný program: bez kliknutia sa nevymení
    o = Okno(D / "cfg-akt-prog", **dict(env, KOMETA_AKTUALIZACIE_BALIK="program"))
    try:
        s = o.cakaj(lambda s: (s.get("aktualizacia") or {}).get("pripravena"), 30)["aktualizacia"]
        time.sleep(3)
        s = o.data("stav")["aktualizacia"] | {"bola_pripravena": s["pripravena"]}
        skontroluj("samostatný program sa bez kliknutia nevymení", s["bola_pripravena"] and s["najnovsia"] == "99.0.0" and not s["nainstalovana"]
                   and not s["instaluje"] and not (D / "cfg-akt-prog" / "aktualizacia" / "spustene.txt").exists(), s)
    finally:
        o.zatvor()
    # poškodený stiahnutý súbor sa nepoužije – stiahne sa znova a overí
    (cfg / "aktualizacia" / "Kometa-99.0.0-windows-x64-setup.exe").write_bytes(b"podvrh")
    o = Okno(cfg, **env)
    try:
        s = o.cakaj(lambda s: (s.get("aktualizacia") or {}).get("pripravena"), 30)["aktualizacia"]
        time.sleep(2)
        skontroluj("zmenený súbor aktualizácie sa nespustí, stiahne sa znova",
                   not spustene.exists() and (cfg / "aktualizacia" / "Kometa-99.0.0-windows-x64-setup.exe").read_bytes()
                   == b"MZ falosny instalator", s)
    finally:
        o.zatvor()
    # zlý súčet vo vydaní: nič sa nepripraví
    vydanie("99.0.1", b"MZ iny", zly_sucet=True)
    cfg2 = D / "cfg-akt2"
    o = Okno(cfg2, **env)
    try:
        s = o.cakaj(lambda s: (s.get("aktualizacia") or {}).get("chyba"), 30)["aktualizacia"]
        skontroluj("súbor, ktorý nesedí so súčtom, sa odmietne", not s["pripravena"]
                   and ("nesedí" in s["chyba"] or "líšia" in s["chyba"])
                   and not (cfg2 / "aktualizacia" / "Kometa-99.0.1-windows-x64-setup.exe").exists(), s)
    finally:
        o.zatvor()
    # rovnaká alebo staršia verzia: nič
    vydanie("0.0.1", b"MZ stara")
    o = Okno(D / "cfg-akt3", **env)
    try:
        s = o.cakaj(lambda s: (s.get("aktualizacia") or {}).get("kontrola"), 30)["aktualizacia"]
        skontroluj("staršia verzia na GitHube: bez oznamu", not s["najnovsia"] and not s["pripravena"], s)
    finally:
        o.zatvor()


MB_ODPOVED = {"releases": [{
    "id": "rel-1", "title": "Nočná obloha", "date": "2004-05-17", "country": "SK",
    "artist-credit": [{"name": "Zlatá Kométa", "joinphrase": ""}],
    "release-group": {"genres": [{"name": "pop", "count": 2}]},
    "cover-art-archive": {"front": True},
    "media": [{"position": 1, "format": "CD", "discs": [{"id": "iné"}], "tracks": [
        {"position": i, "title": t, "length": 6000, "artist-credit": [{"name": a, "joinphrase": ""}]}
        for i, (t, a) in enumerate([("Úsvit", "Zlatá Kométa"), ("Polnoc: čas?", "Zlatá Kométa"),
                                    ("Hviezdy", "Strieborný Mesiac")], 1)]}],
}]}


def hudobne_cd(out: Path):
    print("Hudobné CD (falošné mechaniky, falošný MusicBrainz)")
    if not FF or not FP:
        print("  FFmpeg nie je nainštalovaný – preskakujem")
        return
    subprocess.run([FF, "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=c=orange:s=200x200",
                    "-frames:v", "1", str(D / "cd-obal.png")], check=True)
    konf = D / "cd.json"
    konf.write_text(json.dumps({"mechaniky": [
        # sektor 1000 (3. skladba) sa prvýkrát prečíta zle – presné čítanie ho opraví
        {"stav": "hudobne", "skladby": [6, 5, 7], "zle": {"1000": 1}, "data_na_konci": True},
        {"stav": "prazdna"}, {"stav": "data"}, {"stav": "chranene"}, {"stav": "pristup"},
        {"stav": "hudobne", "skladby": [4, 4], "pomaly_ms": 250},
    ]}), encoding="utf-8")
    konverzie = D / "konverzie-cd"
    o = Okno(D / "cfg-cd", KOMETA_FFMPEG=FF, KOMETA_SKUSKA_CD=str(konf), KOMETA_MUSICBRAINZ_ZAKLAD=BASE + "/mb",
             KOMETA_COVERART_ZAKLAD=BASE + "/caa", XDG_DATA_HOME=str(D / "xdg-cd"))

    def skoncene(sekund=180):
        return o.cakaj(lambda s: (s.get("cd") or {}).get("citanie") and s["cd"]["citanie"]["stav"]
                       not in ("cita", "konvertuje"), sekund)["cd"]["citanie"]

    try:
        o.data("ulozit_nastavenia", {"outdir": str(out), "konverzia_priecinok": str(konverzie)})
        m = o.data("cd_mechaniky")["mechaniky"]
        stavy = [x["stav"] for x in m]
        skontroluj("CD: mechaniky – hudobné, prázdna, dátový disk, chránený, bez prístupu",
                   stavy == ["hudobne", "prazdna", "data", "chranene", "chyba", "hudobne"]
                   and m[0]["skladieb"] == 3 and m[0]["disc_id"], m)
        skontroluj("CD: dátový a chránený disk sa slušne odmietne",
                   "nie je hudobné CD" in m[2]["text"] and "neobchádza" in m[3]["text"]
                   and m[1]["text"] == "V mechanike nie je disk.", [x["text"] for x in m])
        if sys.platform.startswith("linux"):
            skontroluj("CD: bez prístupu k mechanike poradí skupinu cdrom", "skupiny cdrom" in m[4]["text"], m[4])
        r = o.volaj("cd_nacitaj", "skuska:2")
        skontroluj("CD: načítať dátový disk sa nedá", not r["ok"] and "nie je hudobné CD" in r["chyba"], r)
        d = o.data("cd_nacitaj", "skuska:0")
        v = d["vydania"]
        skontroluj("CD: MusicBrainz nájde album, názvy a obal (CD-Extra bez dátovej časti)",
                   len(d["disk"]["skladby"]) == 3 and d["disk"]["datova"] and len(v) == 1
                   and v[0]["album"] == "Nočná obloha" and v[0]["skladby"][2]["interpret"] == "Strieborný Mesiac"
                   and v[0]["zaner"] == "Pop" and any("/mb/ws/2/discid/" + d["disc_id"] in c for c in CESTY), d)
        n = o.data("cd_obal", "rel-1")
        skontroluj("CD: náhľad obalu z Cover Art Archive", (n.get("nahlad") or "").startswith("data:image"), n)
        hudobne_cd_rozhranie(o)
        volby_bez_bielej_obrazovky(o)

        skladby = [{"cislo": s["cislo"], "znacky": {
            "nazov": t["nazov"], "interpret": t["interpret"], "interpret_albumu": "Zlatá Kométa",
            "album": "Nočná obloha", "rok": "2004-05-17", "zaner": "Pop", "cislo": t["cislo"], "skladieb": 3}}
            for s, t in zip(d["disk"]["skladby"], v[0]["skladby"])]
        volby = {"format": "flac", "hlasitost": "replaygain", "obal_k_vysledku": True,
                 "vzor": "{interpret_albumu}/{album} ({rok})/{cislo} - {nazov}"}
        o.data("cd_spustit", "skuska:0", skladby, {"mb": "rel-1"}, volby, True, True)
        c = skoncene()
        alb = konverzie / "Zlatá Kométa" / "Nočná obloha (2004)"
        subory = sorted(alb.glob("*.flac"))
        skontroluj("CD: prečítané presne (chybný úsek sa opravil) a uložené do FLAC",
                   c["stav"] == "hotovo" and [s["opravene"] for s in c["skladby"]] == [0, 0, 1]
                   and "dvojitým čítaním" in c["text"] and len(subory) == 3,
                   (c, sorted(str(x) for x in konverzie.rglob("*"))))
        if len(subory) == 3:
            z, st, dl = ffprobe_znacky(subory[2])
            skontroluj("CD: značky, obal a ReplayGain v skladbe",
                       subory[2].name == "03 - Hviezdy.flac" and z.get("title") == "Hviezdy"
                       and z.get("artist") == "Strieborný Mesiac" and z.get("album") == "Nočná obloha"
                       and "replaygain_album_gain" in z and any(x[2] for x in st) and abs(dl - 7) < 0.1,
                       (subory[2].name, z, st, dl))
            skontroluj("CD: obal aj ako súbor cover, dočasné súbory zmazané",
                       ((alb / "cover.jpg").is_file() or (alb / "cover.png").is_file())
                       and not list(konverzie.glob(".kometa-cd-*")),
                       sorted(str(x) for x in konverzie.rglob("*")))
        m = o.data("cd_mechaniky")["mechaniky"]
        skontroluj("CD: po prečítaní sa disk vysunul", m[0]["stav"] == "prazdna", m[0])

        # disk, ktorý MusicBrainz nepozná, a zrušenie uprostred čítania
        d = o.data("cd_nacitaj", "skuska:5")
        skontroluj("CD: neznámy disk – odkaz na pridanie do MusicBrainz",
                   d["vydania"] == [] and d["chyba_mb"] is None
                   and d["odkaz_pridat"].startswith("https://musicbrainz.org/cdtoc/attach?id=" + d["disc_id"]), d)
        r = o.volaj("cd_spustit", "skuska:5", [], "ziadny", volby, True, False)
        skontroluj("CD: bez vybraných skladieb sa nezačne", not r["ok"] and "aspoň jednu" in r["chyba"], r)
        o.data("cd_spustit", "skuska:5", [{"cislo": 1, "znacky": {"nazov": "Prvá"}}, {"cislo": 2, "znacky": {}}],
               "ziadny", volby, False, False)
        o.cakaj(lambda s: s["cd"]["citanie"]["podiel"] > 0, 30)
        o.data("cd_zrusit")
        c = skoncene(60)
        skontroluj("CD: zrušenie uprostred čítania – nič sa neuloží, dočasné súbory zmazané",
                   c["stav"] == "zrusene" and not (konverzie / "Neznámy interpret").exists()
                   and not list(konverzie.glob(".kometa-cd-*")), (c, sorted(str(x) for x in konverzie.rglob("*"))))
        skontroluj("CD: po zrušení sú nedočítané skladby „zrušené“, nie chybné",
                   c["text"] == "Zrušené" and [s["stav"] for s in c["skladby"]] == ["zrusene", "zrusene"], c)
        o.data("cd_vycistit")
        o.data("cd_spustit", "skuska:1", [{"cislo": 1}], "ziadny", volby, True, False)
        c = skoncene(30)
        skontroluj("CD: prázdna mechanika – zrozumiteľná chyba", c["stav"] == "chyba" and "nie je disk" in c["text"], c)
        hudobne_cd_priebeh(o)
    finally:
        o.zatvor()


def hudobne_cd_rozhranie(o: Okno):
    try:
        from playwright.sync_api import sync_playwright
    except ImportError:
        return
    snimky = Path(os.environ.get("KOMETA_SNIMKY", D))
    with sync_playwright() as p:
        b = p.chromium.launch()
        s = b.new_page(viewport={"width": 1280, "height": 1200})
        chyby = []
        s.on("pageerror", lambda e: chyby.append(str(e)))
        s.goto(o.url)
        s.get_by_role("button", name="Hudobné CD").first.click()
        s.get_by_role("heading", name="Hudobné CD", exact=True).wait_for(timeout=10000)
        s.get_by_text("Nájdené v MusicBrainz").wait_for(timeout=20000)
        s.get_by_role("img", name="Obal albumu").wait_for(timeout=10000)
        skontroluj("rozhranie CD: album a názvy skladieb z MusicBrainz",
                   s.get_by_label("Názov skladby 1").input_value() == "Úsvit"
                   and s.get_by_role("group", name="Album").get_by_label("Album", exact=True).input_value()
                   == "Nočná obloha"
                   and s.get_by_label("Interpret skladby 3").input_value() == "Strieborný Mesiac")
        skontroluj("rozhranie CD: predvolene FLAC a presné čítanie",
                   s.get_by_role("radio", name="FLAC").is_checked()
                   and s.locator("input[name=citanie-cd]").first.is_checked())
        s.get_by_label("Uložiť skladbu 2").uncheck()
        s.get_by_role("button", name="Uložiť z CD (2)").wait_for(timeout=5000)
        (snimky / "hudobne-cd-album.png").write_bytes(s.screenshot())
        s.get_by_label("Mechanika").select_option(label="Skúšobná mechanika 2")
        s.get_by_text("nie je hudobné CD").wait_for(timeout=10000)
        (snimky / "hudobne-cd.png").write_bytes(s.screenshot(full_page=True))
        skontroluj("rozhranie CD bez chýb JavaScriptu", not chyby, chyby)
        b.close()


def hudobne_cd_priebeh(o: Okno):
    """Priebeh v karte: malý blok (skladba v poradí, jej priebeh a celkový priebeh), zrušenie píše
    „Zrušené“ (nie chybu čítania), na konci priebeh len zozelenie – bez vyskakovania."""
    try:
        from playwright.sync_api import sync_playwright
    except ImportError:
        return
    snimky = Path(os.environ.get("KOMETA_SNIMKY", D))
    with sync_playwright() as p:
        b = p.chromium.launch()
        s = b.new_page(viewport={"width": 1240, "height": 820})
        chyby = []
        s.on("pageerror", lambda e: chyby.append(str(e)))
        s.goto(o.url)
        s.get_by_role("button", name="Hudobné CD").first.click()
        s.get_by_role("heading", name="Hudobné CD", exact=True).wait_for(timeout=10000)
        s.get_by_role("button", name="Vyčistiť").click()
        s.get_by_label("Mechanika").select_option(label="Skúšobná mechanika 5")
        s.get_by_text("Album sa v MusicBrainz nenašiel").wait_for(timeout=20000)
        s.get_by_role("button", name="Uložiť z CD (2)").click()
        s.get_by_text("Skladba 1 / 2").wait_for(timeout=20000)
        blok = s.locator("section", has=s.locator("#cd-priebeh"))
        vyska = (blok.bounding_box() or {}).get("height", 999)
        skontroluj("rozhranie CD: priebeh v malom bloku – skladba v poradí, jej priebeh a celkový priebeh",
                   s.get_by_role("progressbar", name="Priebeh skladby 1").is_visible()
                   and s.get_by_role("progressbar", name="Celkový priebeh").is_visible() and vyska < 240, vyska)
        (snimky / "hudobne-cd-priebeh.png").write_bytes(s.screenshot())
        s.get_by_role("button", name="Zrušiť").click()
        s.get_by_role("heading", name="Zrušené").wait_for(timeout=20000)
        text = blok.inner_text()
        skontroluj("rozhranie CD: zrušenie píše „Zrušené“, nie chybu čítania",
                   "nedokončené skladby sa neuložili" in text and "nedá" not in text.lower()
                   and "Nepodarilo" not in text, text)
        s.get_by_role("button", name="Vyčistiť").click()
        s.get_by_text("Rýchle čítanie", exact=True).click()
        s.get_by_role("button", name="Uložiť z CD (2)").click()
        s.get_by_role("heading", name=re.compile("^Hotovo")).wait_for(timeout=60000)
        time.sleep(0.6)
        zelene = s.evaluate("""() => {
          const c = document.querySelector('.celkovo .chvost'), p = document.createElement('i')
          p.style.color = 'var(--ok)'; document.body.append(p); const ok = getComputedStyle(p).color; p.remove()
          return !!c && getComputedStyle(c).backgroundColor === ok }""")
        skontroluj("rozhranie CD: na konci priebeh len zozelenie, nič nevyskočí",
                   zelene and "Hotovo – uložené 2 skladby" in blok.inner_text()
                   and not s.locator(".toast", has_text="Hotovo").count(), blok.inner_text())
        (snimky / "hudobne-cd-hotovo.png").write_bytes(s.screenshot())
        skontroluj("rozhranie CD: priebeh bez chýb JavaScriptu", not chyby, chyby)
        b.close()


def napalovanie(out: Path):
    """Napaľovanie cez falošnú napaľovačku: dátový disk (ISO 9660 + Joliet), uloženie obrazu, hotový
    obraz, zvukové CD s vyrovnanou hlasitosťou a medzerami, mazanie, zrušenie a chyby."""
    print("Napaľovanie (falošné napaľovačky)")
    if not FF or not FP:
        print("  FFmpeg nie je nainštalovaný – preskakujem")
        return
    d = D / "nap"
    zdroj = d / "zdroj"
    (zdroj / "Fotky z leta" / "Žilina").mkdir(parents=True)
    (zdroj / "Fotky z leta" / "čítaj ma.txt").write_text("Ahoj, disk!", encoding="utf-8")
    (zdroj / "Fotky z leta" / "Žilina" / "ťava.bin").write_bytes(bytes(range(256)) * 40)
    (zdroj / "dlhé meno súboru, ktoré má oveľa viac ako šesťdesiatštyri znakov – disk ho skráti.txt").write_text("x")
    vystup = d / "napalene"
    konf = d / "nap.json"
    konf.write_text(json.dumps({"vystup": str(vystup), "mechaniky": [
        {"druh": "CD-R", "stav": "prazdny", "sektorov": 360000, "pomaly_ms": 10},
        {"druh": "DVD+RW", "stav": "data", "sektorov": 2295104},
        {"stav": "ziadny"},
        {"druh": "CD-R", "stav": "data", "sektorov": 360000},
        {"druh": "DVD-R", "stav": "prazdny", "sektorov": 2298496, "chyba_pri": 0.5, "pomaly_ms": 10},
        {"druh": "CD-RW", "stav": "data", "sektorov": 360000, "pomaly_ms": 150},
        {"nazov": "Napaľovačka do okna", "druh": "CD-R", "stav": "prazdny", "sektorov": 360000, "pomaly_ms": 80},
    ]}), encoding="utf-8")
    vyber = d / "vyber.txt"
    vyber.write_text("", encoding="utf-8")
    # skladby rôznej hlasitosti a formátu: tichá MP3, hlasný FLAC 48 kHz mono, WAV
    skladby = []
    for i, (fmt, hl, args) in enumerate([("mp3", 0.5, []), ("flac", 6.0, ["-ar", "48000", "-ac", "1"]),
                                         ("wav", 2.0, [])]):
        f = d / f"skladba{i + 1}.{fmt}"
        subprocess.run([FF, "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i",
                        f"sine=frequency={330 + 110 * i}:duration={6 + i}", "-af", f"volume={hl}",
                        "-metadata", f"title=Skladba č. {i + 1}", "-metadata", "artist=Zlatá Kométa",
                        "-metadata", "album=Skúška", *args, str(f)], check=True)
        skladby.append(f)
    konverzie = d / "konverzie"
    # aktualizácia len na skúšku (nič sa nespustí) – počas napaľovania sa nesmie nainštalovať
    akt = D / "cfg-nap" / "aktualizacia"
    o = Okno(D / "cfg-nap", KOMETA_FFMPEG=FF, KOMETA_SKUSKA_NAPALOVANIE=str(konf), KOMETA_SKUSKA_VYBER=str(vyber),
             XDG_DATA_HOME=str(D / "xdg-nap"), KOMETA_AKTUALIZACIE_ZAKLAD=BASE + "/aktualizacia/ziadna",
             KOMETA_AKTUALIZACIE_SKUSKA="1", KOMETA_AKTUALIZACIE_BALIK="instalator")

    def koniec(sekund=120):
        return o.cakaj(lambda s: (s.get("napalovanie") or {}).get("uloha") and s["napalovanie"]["uloha"]["stav"]
                       != "bezi", sekund)["napalovanie"]["uloha"]

    try:
        o.data("ulozit_nastavenia", {"outdir": str(out), "konverzia_priecinok": str(konverzie)})
        i = o.data("nap_info")
        skontroluj("napaľovanie: informácie (systém, skúšobné mimo Windows, nič nechýba)",
                   i["system"] in ("windows", "macos", "linux") and i["nastroj"] is None and i["ffmpeg"]
                   and i["skusobne"] == (os.name != "nt"), i)
        m = o.data("nap_mechaniky")["mechaniky"]
        skontroluj("napaľovanie: napaľovačky a disky v nich",
                   [x["medium"]["stav"] for x in m] == ["prazdny", "data", "ziadny", "data", "prazdny", "data", "prazdny"]
                   and m[0]["medium"]["text"] == "Prázdne CD-R · 80 min · 737 MB"
                   and "prepíše" in m[1]["medium"]["text"] and "vymaže" in m[5]["medium"]["text"]
                   and "vlož prázdny" in m[3]["medium"]["text"] and m[6]["nazov"] == "Napaľovačka do okna",
                   [x["medium"]["text"] for x in m])
        # dátový disk
        cesty = [str(zdroj / "Fotky z leta"), str(zdroj / next(x.name for x in zdroj.iterdir() if x.is_file()))]
        p = o.data("nap_data_plan", cesty, "Leto 2026")
        skontroluj("dátový disk: plán – súbory, priečinky, skrátené dlhé meno",
                   p["suborov"] == 3 and p["priecinkov"] == 2 and not p["chyby"]
                   and any("dlhšie ako 64" in u for u in p["upozornenia"]) and p["bajtov"] % 2048 == 0, p)
        r = o.volaj("nap_spustit", "data", "skuska-nap:1", {"cesty": cesty, "nazov": "Leto 2026"}, {"vysunut": False})
        skontroluj("dátový disk: DVD+RW s dátami sa bez potvrdenia neprepíše",
                   r["ok"] and "potvrď" in koniec()["text"], r)
        o.data("nap_vycistit")
        o.data("nap_spustit", "data", "skuska-nap:1", {"cesty": cesty, "nazov": "Leto 2026"},
               {"vysunut": False, "vymazat": True})
        u = koniec()
        obraz = vystup / "disk-1.iso"
        skontroluj("dátový disk: napálený a overený", u["stav"] == "hotovo" and "overený" in u["text"]
                   and obraz.is_file() and obraz.stat().st_size >= p["bajtov"], u)
        tar = next((t for t in ("bsdtar", "tar") if shutil.which(t) and "bsdtar" in subprocess.run(
            [t, "--version"], capture_output=True, text=True).stdout), None)
        if tar and obraz.is_file():
            von = d / "von"
            von.mkdir()
            env = dict(os.environ, LC_ALL="C.UTF-8" if sys.platform.startswith("linux") else "en_US.UTF-8")
            subprocess.run([tar, "-xf", str(obraz), "-C", str(von)], check=False, env=env)
            dlhe = [x.name for x in von.iterdir() if x.is_file()]
            skontroluj("dátový disk: obsah prečítaný nezávisle (bsdtar) – mená s diakritikou a obsah sedia",
                       (von / "Fotky z leta" / "čítaj ma.txt").read_text(encoding="utf-8") == "Ahoj, disk!"
                       and (von / "Fotky z leta" / "Žilina" / "ťava.bin").read_bytes() == bytes(range(256)) * 40
                       and len(dlhe) == 1 and len(dlhe[0]) <= 64 and dlhe[0].endswith(".txt"),
                       sorted(str(x.relative_to(von)) for x in von.rglob("*")))
        # len uložiť obraz
        o.data("nap_vycistit")
        o.data("nap_spustit", "iso", "", {"cesty": cesty, "nazov": "Leto 2026"}, {})
        u = koniec()
        skontroluj("obraz ISO: uložený do priečinka konverzií", u["stav"] == "hotovo" and u["vysledok"]
                   and Path(u["vysledok"]).parent == konverzie and Path(u["vysledok"]).stat().st_size == p["bajtov"], u)
        # hotový obraz: mechanika zlyhá v polovici zápisu
        oi = o.data("nap_obraz_info", u["vysledok"])
        skontroluj("obraz ISO: rozpoznaný a zmeraný", oi["bajtov"] == p["bajtov"], oi)
        r = o.volaj("nap_obraz_info", str(skladby[2]))
        skontroluj("obraz ISO: iný súbor sa odmietne", not r["ok"] and "nie je obraz" in r["chyba"], r)
        o.data("nap_vycistit")
        o.data("nap_spustit", "obraz", "skuska-nap:4", {"cesta": u["vysledok"]}, {"vysunut": False})
        u = koniec()
        skontroluj("obraz ISO: chyba mechaniky pri zápise sa povie zrozumiteľne",
                   u["stav"] == "chyba" and "chybu zápisu" in u["text"], u)
        # chyby pred začiatkom
        for mech, druh, data, ocak, co in [
            ("skuska-nap:2", "obraz", {"cesta": str(obraz)}, "nie je disk", "prázdna mechanika"),
            ("skuska-nap:3", "data", {"cesty": cesty}, "už je napálené", "uzavretý CD-R"),
            ("skuska-nap:1", "zvuk", {"skladby": [{"cesta": str(skladby[0])}]}, "len na CD-R", "zvuk na DVD"),
        ]:
            o.data("nap_vycistit")
            r = o.volaj("nap_spustit", druh, mech, data, {"vysunut": False})
            u = koniec(60) if r["ok"] else {"text": r["chyba"], "stav": "chyba"}
            skontroluj(f"napaľovanie: {co} – zrozumiteľná chyba", u["stav"] == "chyba" and ocak in u["text"], u)
        # zvukové CD
        o.data("nap_vycistit")
        o.data("nap_spustit", "zvuk", "skuska-nap:0", {
            "skladby": [{"cesta": str(f), "nazov": f"Skladba {i + 1}", "interpret": "Zlatá Kométa"}
                        for i, f in enumerate(skladby)],
            "album": {"album": "Skúška", "interpret": "Zlatá Kométa"}},
            {"hlasitost": "rovnako", "ciel": -14, "medzery": True, "cdtext": True})
        s = o.cakaj(lambda s: (s["napalovanie"]["uloha"] or {}).get("faza") == "pripravuje", 30)
        skontroluj("zvukové CD: skladby sa pripravujú cez konverziu zvuku, v jej karte sa neukážu",
                   not s["zvuk"]["ulohy"], s["zvuk"]["ulohy"])
        u = koniec(240)
        cue = vystup / "cd-0" / "cd.cue"
        skontroluj("zvukové CD: napálené (Disc-At-Once) a overené", u["stav"] == "hotovo" and "3 skladby" in u["text"]
                   and "overené" in u["text"] and cue.is_file(), u)
        if cue.is_file():
            t = cue.read_text(encoding="utf-8")
            zac = [int(m) * 4500 + int(s_) * 75 + int(f) for m, s_, f in re.findall(r"INDEX 01 (\d\d):(\d\d):(\d\d)", t)]
            binar = (vystup / "cd-0" / "cd.bin").read_bytes()
            dlzky = [b - a for a, b in zip(zac, zac[1:] + [len(binar) // 2352])]
            skontroluj("zvukové CD: 2 s medzery, skladby celé (6, 7, 8 s + medzera), BIN po sektoroch",
                       zac[0] == 0 and t.count("INDEX 00") == 2 and len(binar) % 2352 == 0
                       and [round(x / 75) for x in dlzky] == [8, 9, 8], (zac, dlzky, t))
            skontroluj("zvukové CD: CD-Text v CUE bez diakritiky", 'TITLE "Skuska"' in t
                       and 'PERFORMER "Zlata Kometa"' in t and 'TITLE "Skladba 2"' in t, t)
            hlas = []
            for a, b in zip(zac, zac[1:] + [len(binar) // 2352]):
                kus = d / "kus.raw"
                kus.write_bytes(binar[a * 2352:(b - (150 if b != len(binar) // 2352 else 0)) * 2352])
                r = subprocess.run([FF, "-hide_banner", "-nostats", "-f", "s16le", "-ar", "44100", "-ac", "2", "-i",
                                    str(kus), "-af", "ebur128", "-f", "null", "-"], capture_output=True, text=True)
                v = re.findall(r"I:\s+(-?[\d.]+) LUFS", r.stderr)
                hlas.append(float(v[-1]) if v else None)
            skontroluj("zvukové CD: všetky skladby rovnako hlasné (−14 LUFS)",
                       all(x is not None and abs(x + 14) < 1.0 for x in hlas), hlas)
        m = o.data("nap_mechaniky")["mechaniky"]
        skontroluj("zvukové CD: po napálení sa disk vysunul, dočasné súbory zmazané",
                   m[0]["medium"]["stav"] == "ziadny" and not list(Path(tempfile.gettempdir()).glob("kometa-napalovanie-*")),
                   m[0])
        # zrušenie a mazanie
        o.data("nap_vycistit")
        o.data("nap_spustit", "data", "skuska-nap:5", {"cesty": cesty}, {"vysunut": False, "vymazat": True})
        o.cakaj(lambda s: (s["napalovanie"]["uloha"] or {}).get("faza") == "napaluje", 30)
        akt.mkdir(parents=True, exist_ok=True)
        instalator = b"MZ falosny instalator"
        (akt / "Kometa-99.0.0-windows-x64-setup.exe").write_bytes(instalator)
        (akt / "caka.json").write_text(json.dumps({
            "verzia": "99.0.0", "subor": "Kometa-99.0.0-windows-x64-setup.exe",
            "sha256": hashlib.sha256(instalator).hexdigest(), "pri_starte": False, "pokusy": 0}), encoding="utf-8")
        r = o.volaj("aktualizacia_instaluj")
        skontroluj("aktualizácia sa počas napaľovania nespustí (zatvorenie Komety by disk pokazilo)",
                   not r["ok"] and "napaľuje disk" in r["chyba"] and not (akt / "spustene.txt").exists(), r)
        o.data("nap_zrusit")
        u = koniec(30)
        skontroluj("napaľovanie: zrušenie uprostred zápisu", u["stav"] == "zrusene" and u["text"] == "Zrušené", u)
        r = o.volaj("aktualizacia_instaluj")
        skontroluj("aktualizácia po skončení napaľovania sa spustí", r["ok"] and (akt / "spustene.txt").is_file(), r)
        o.data("nap_vycistit")
        o.data("nap_spustit", "mazanie", "skuska-nap:5", {"uplne": False}, {"vysunut": False})
        u = koniec(30)
        m = o.data("nap_mechaniky")["mechaniky"]
        skontroluj("napaľovanie: vymazanie CD-RW", u["stav"] == "hotovo" and m[5]["medium"]["stav"] == "prazdny", u)
        o.data("nap_vycistit")
        napalovanie_rozhranie(o, vyber, skladby, zdroj)
    finally:
        o.zatvor()


def napalovanie_rozhranie(o: Okno, vyber: Path, skladby: list, zdroj: Path):
    """Karta Napaľovanie: napaľovačka a disk, skladby, kapacita, voľby (okno ostane na mieste)
    a napálenie s priebehom, ktorý na konci len zozelenie."""
    try:
        from playwright.sync_api import sync_playwright
    except ImportError:
        return
    snimky = Path(os.environ.get("KOMETA_SNIMKY", D))
    with sync_playwright() as p:
        b = p.chromium.launch()
        s = b.new_page(viewport={"width": 1240, "height": 820})
        chyby = []
        s.on("pageerror", lambda e: chyby.append(str(e)))
        s.on("console", lambda m: chyby.append(m.text) if m.type == "error" else None)
        s.goto(o.url)
        s.get_by_role("button", name="Napaľovanie").first.click()
        s.get_by_role("heading", name="Napaľovanie", exact=True).wait_for(timeout=10000)
        s.get_by_label("Napaľovačka", exact=True).select_option(label="Napaľovačka do okna")
        s.get_by_text("Prázdne CD-R · 80 min").wait_for(timeout=10000)
        s.get_by_role("radio", name="Zvukové CD").click()
        vyber.write_text("\n".join(str(x) for x in skladby), encoding="utf-8")
        s.get_by_role("button", name="Pridať skladby…").click()
        s.get_by_label("Názov skladby 3").wait_for(timeout=20000)
        skontroluj("rozhranie napaľovania: skladby so značkami, dĺžka CD, odporúčané voľby",
                   s.get_by_label("Názov skladby 1").input_value() == "Skladba č. 1"
                   and "z 80:00" in s.locator(".miesto").inner_text()
                   and s.locator("section", has=s.locator("#nap-zvuk")).locator("select").first.input_value() == "album"
                   and s.locator("input[name=medzery]").first.is_checked()
                   and s.get_by_role("button", name="Napáliť CD").is_enabled(),
                   s.locator(".miesto").inner_text())
        s.get_by_label("Skladba 3 vyššie").click()
        skontroluj("rozhranie napaľovania: poradie skladieb sa dá zmeniť",
                   s.get_by_label("Názov skladby 2").input_value() == "Skladba č. 3")
        (snimky / "napalovanie-zvuk.png").write_bytes(s.screenshot(full_page=True))
        problemy = prepni_vsetky_volby(s, "Napaľovanie – zvukové CD")
        s.get_by_role("radio", name="Dátový disk").click()
        vyber.write_text(str(zdroj / "Fotky z leta"), encoding="utf-8")
        s.get_by_role("button", name="Pridať priečinok…").click()
        s.get_by_text(re.compile(r"2\ssúbory · 2\spriečinky")).wait_for(timeout=20000)
        (snimky / "napalovanie-data.png").write_bytes(s.screenshot(full_page=True))
        problemy += prepni_vsetky_volby(s, "Napaľovanie – dátový disk")
        s.get_by_role("radio", name="Obraz ISO").click()
        problemy += prepni_vsetky_volby(s, "Napaľovanie – obraz")
        skontroluj("rozhranie napaľovania: všetky voľby – okno ostane na mieste", not problemy, problemy[:5])
        s.get_by_role("radio", name="Zvukové CD").click()
        s.get_by_label("Napaľovačka", exact=True).select_option(label="Napaľovačka do okna")
        s.get_by_role("button", name="Napáliť CD").click()
        s.get_by_role("heading", name="Napaľujem zvukové CD").wait_for(timeout=10000)
        s.get_by_role("progressbar", name="Priebeh napaľovania").wait_for(timeout=5000)
        time.sleep(0.8)
        skontroluj("rozhranie napaľovania: po kliknutí na Napáliť sa ukáže priebeh hore v karte",
                   s.get_by_role("progressbar", name="Priebeh napaľovania").is_visible()
                   and s.locator("#nap-priebeh").evaluate(
                       "e => { const r = e.getBoundingClientRect(); return r.top >= 0 && r.bottom <= innerHeight }"))
        (snimky / "napalovanie-priebeh.png").write_bytes(s.screenshot())
        s.get_by_role("heading", name="Hotovo").wait_for(timeout=240000)
        time.sleep(0.6)
        blok = s.locator("section", has=s.locator("#nap-priebeh"))
        skontroluj("rozhranie napaľovania: hotovo – napálené a overené, bez vyskakovania",
                   "napálené zvukové CD" in blok.inner_text() and not s.locator(".toast", has_text="Hotovo").count(),
                   blok.inner_text())
        (snimky / "napalovanie-hotovo.png").write_bytes(s.screenshot())
        skontroluj("rozhranie napaľovania bez chýb JavaScriptu", not chyby, chyby[:5])
        b.close()


# Celé okno sa nikdy neposúva – posúva sa len obsah karty (main). V 2.2.0 skrytý prepínač formátu
# pretiekol celé okno a po kliknutí naň prehliadač posunul okno mimo obrazovky (biela plocha).
OKNO_NA_MIESTE = """() => {
  const d = document.scrollingElement, m = document.querySelector('main')
  const bod = document.elementFromPoint(innerWidth / 2, innerHeight / 2)
  return {posun: d.scrollTop + d.scrollLeft, pretieka: d.scrollHeight - innerHeight,
          main: m ? m.getBoundingClientRect().top : null, zivy: !!(m && bod && m.contains(bod))}
}"""


def prepni_vsetky_volby(s, karta: str) -> list:
    """Klikne na každú voľbu v karte (formát, režim, zoznamy, zaškrtávacie polia) ako človek a po
    každej overí, že okno ostalo na mieste. Vráti zoznam problémov."""
    problemy = []

    def over(co):
        x = s.evaluate(OKNO_NA_MIESTE)
        if x["posun"] or x["pretieka"] > 0 or x["main"] != 0 or not x["zivy"]:
            problemy.append(f"{karta} – {co}: {x}")

    m = s.locator("main")
    m.locator("details").evaluate_all("ds => ds.forEach(d => (d.open = true))")
    over("rozšírené voľby")
    radia = m.locator("label:has(input[type=radio])")
    i = 0
    while i < radia.count():
        r = radia.nth(i)
        i += 1
        if r.locator("input").is_disabled():  # voľba, ktorá sa pri inej voľbe nedá (napr. bez kodéra)
            continue
        nazov = " ".join(r.inner_text().split()[:2])
        r.click()
        over(nazov)
        # zoznamy v tej istej časti (kvalita, hlasitosť…), aj tie, ktoré sa práve ukázali
        zoznamy = r.locator("xpath=ancestor::section[1]").locator("select:visible:not([disabled])")
        j = 0
        while j < zoznamy.count():
            z = zoznamy.nth(j)
            for h in z.locator("option").evaluate_all("o => o.map(x => x.value)"):
                z.select_option(h)
                over(f"{nazov} / {h}")
            j += 1
    pole = m.locator("input[type=checkbox]:visible:not([disabled])")
    for i in range(pole.count()):
        for _ in range(2):
            pole.nth(i).click()
            over(f"zaškrtávacie pole {i + 1}")
    return problemy


def volby_bez_bielej_obrazovky(o: Okno):
    """Všetky voľby v kartách Hudobné CD, Konverzia zvuku a Konverzia videa v okne veľkom ako okno
    aplikácie: okno ostane na mieste a živé, v konzole nie sú chyby."""
    try:
        from playwright.sync_api import sync_playwright
    except ImportError:
        return
    with sync_playwright() as p:
        b = p.chromium.launch()
        s = b.new_page(viewport={"width": 1240, "height": 820})
        chyby = []
        s.on("pageerror", lambda e: chyby.append(str(e)))
        s.on("console", lambda m: chyby.append(m.text) if m.type == "error" else None)
        s.goto(o.url)
        problemy = []
        for karta, caka in (("Hudobné CD", "Nájdené v MusicBrainz"), ("Konverzia zvuku", None),
                            ("Konverzia videa", None), ("Titulky a preklad", None)):
            s.get_by_role("button", name=karta).first.click()
            s.get_by_role("heading", name=karta, exact=True).wait_for(timeout=10000)
            if caka:
                s.get_by_text(caka).wait_for(timeout=20000)
            problemy += prepni_vsetky_volby(s, karta)
        skontroluj("rozhranie: všetky voľby v Hudobnom CD a v konverzii zvuku a videa – okno ostane na mieste",
                   not problemy, problemy[:5])
        s.get_by_role("button", name="Hudobné CD").first.click()
        s.get_by_text("MP3", exact=True).first.click()
        skontroluj("rozhranie: po prepnutí volieb okno žije (karta sa prepne, voľba platí)",
                   s.get_by_role("heading", name="Hudobné CD", exact=True).is_visible()
                   and s.get_by_text("Kvalita MP3 (LAME)").is_visible())
        skontroluj("rozhranie: prepínanie volieb bez chýb v konzole", not chyby, chyby[:5])
        b.close()


def main() -> int:
    global BASE
    try:
        sys.stdout.reconfigure(encoding="utf-8")  # type: ignore[attr-defined]
    except Exception:  # noqa: BLE001
        pass
    if not (FF and FP and YT and EXE.is_file()):
        print("Chýba FFmpeg, ffprobe, yt-dlp alebo preložené jadro (cargo build --release).")
        return 1
    priprav()
    srv = Tichy(("127.0.0.1", 0), Server)
    BASE = f"http://127.0.0.1:{srv.server_address[1]}"
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    out = D / "vystup"
    cfg = D / "cfg"
    cfg.mkdir()
    (cfg / "nastavenia.json").write_text(json.dumps({"tema": "les", "vlastny": "z Pythonu"}), encoding="utf-8")
    o = Okno(cfg)
    try:
        zakladne(o, out)
        front(o, out)
        kvalita_a_poradie(o, out)
        ucty(o, out)
        archivy(o, out)
        rozhranie(o, out)
        mazanie(o, out)
    finally:
        o.zatvor()
    try:
        archivy_rar_prerusene()
        ytdlp_bez_ffmpeg(out)
        ytdlp_plny(out)
        setrenie_linky(out)
        ytdlp_linka(out)
        strazca(out)
        strazca_okno()
        kurzy(out)
        lista_prehliadaca()
        konverzia(out)
        konverzia_hlasitost(out)
        konverzia_zvuku(out)
        hudobne_cd(out)
        napalovanie(out)
        if sys.platform.startswith("linux"):
            preklad_modely(out)
            doinstalovanie()
            priecinky()
            jazyky(out)
            preklad_titulkov(out)
            preklad_karta(out)
            starsie_preklady(out)
            nazvy_videi(out)
            cislovanie_kanala(out)
        aktualizacie()
        pomocnici()
        restart(out)
    finally:
        srv.shutdown()
        shutil.rmtree(D, ignore_errors=True)
    if CHYBY:
        print(f"\nZLYHALO {len(CHYBY)}")
        return 1
    print("\nVŠETKO OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
