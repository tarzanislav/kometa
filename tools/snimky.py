#!/usr/bin/env python3
"""Snímky obrazovky do docs/ – len s vymyslenými údajmi (pravidlá v docs/pravidla.md).

Spustí `kometa okno --bez-okna` s vlastným priečinkom nastavení, pripraví front s vymyslenými
položkami a dve pomalé sťahovania z lokálneho servera a odfotí rozhranie v Chromiu (Playwright).

    cd jadro && cargo build --release && cd .. && python3 tools/snimky.py

Vyrobí docs/stahovanie.png a docs/aplikacia.png.
"""
import http.server
import json
import os
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request
from pathlib import Path

from playwright.sync_api import sync_playwright

KOREN = Path(__file__).resolve().parent.parent
EXE = KOREN / "target" / "release" / ("kometa.exe" if os.name == "nt" else "kometa")
MB = 1 << 20


class PomalyServer(http.server.BaseHTTPRequestHandler):
    """Súbory, ktoré sa sťahujú pomaly (aby bolo vidieť priebeh)."""

    def do_GET(self):  # noqa: N802
        velkost = 60 * MB
        self.send_response(200)
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("Content-Length", str(velkost))
        self.end_headers()
        kusok = b"\0" * (64 * 1024)
        rychlost = 3.2 * MB if "hor" in self.path else 1.4 * MB
        try:
            for _ in range(velkost // len(kusok)):
                self.wfile.write(kusok)
                time.sleep(len(kusok) / rychlost)
        except OSError:
            pass

    def log_message(self, *a):
        pass


def polozka(i, nazov, zdroj, stav, velkost, **ine):
    return dict({
        "id": f"ukazka{i}", "url": f"https://example.org/ukazka/{i}", "zdroj": zdroj, "format": "video",
        "priecinok": "/tmp/kometa-ukazka", "nazov": nazov, "stav": stav, "hotovo": velkost if stav == "hotovo" else 0,
        "celkom": velkost, "subor": nazov if stav == "hotovo" else "", "pridane": time.time() - 600 + i,
    }, **ine)


def main():
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), PomalyServer)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    zaklad = f"http://127.0.0.1:{srv.server_address[1]}"
    with tempfile.TemporaryDirectory() as d:
        cfg = Path(d) / "cfg"
        cfg.mkdir()
        (cfg / "nastavenia.json").write_text(json.dumps({"outdir": str(Path(d) / "out"), "tema": "kometa",
                                                         "rezim": "den", "aktualizacie": False}))
        polozky = [
            polozka(1, "Výhľad z hrebeňa.mkv", "Vimeo", "hotovo", 46 * MB),
            polozka(2, "Kurz fotografie – lekcia 3.mp4", "Web", "hotovo", 128 * MB),
            polozka(3, "Rodinná oslava 2025.mkv", "Web", "chyba", None,
                    chyba="Server odmietol spojenie (HTTP 404) – odkaz už neplatí."),
            polozka(4, "Záloha fotiek.zip", "Web", "pauza", 4 * MB, hotovo=int(1.25 * MB)),
        ]
        (cfg / "fronta-jadro.json").write_text(json.dumps({"polozky": polozky}, ensure_ascii=False))
        env = dict(os.environ, KOMETA_PRIECINOK=str(cfg), KOMETA_BEZ_TREZORU="1", KOMETA_POMOCNICI="nie",
                   NO_PROXY="127.0.0.1,localhost")
        p = subprocess.Popen([str(EXE), "okno", "--bez-okna"], stdout=subprocess.PIPE, text=True, env=env)
        try:
            url = ""
            for _ in range(20):
                r = p.stdout.readline()
                if r.startswith("KOMETA_ADRESA "):
                    url = r.split()[1]
                    break
            base, kluc = url.split("/#t=")
            ziadost = urllib.request.Request(
                f"{base}/api/pridat",
                data=json.dumps([f"{zaklad}/Prech%C3%A1dzka%20po%20hor%C3%A1ch.mp4\n{zaklad}/Predn%C3%A1%C5%A1ka%20o%20hviezdach.mkv",
                                 "video"]).encode(),
                headers={"X-Kometa": kluc, "Content-Type": "application/json"})
            urllib.request.build_opener(urllib.request.ProxyHandler({})).open(ziadost, timeout=30).read()
            time.sleep(8)
            with sync_playwright() as pw:
                b = pw.chromium.launch()
                s = b.new_page(viewport={"width": 1280, "height": 840})
                s.goto(url)
                s.wait_for_timeout(2500)
                s.screenshot(path=str(KOREN / "docs" / "stahovanie.png"))
                s.set_viewport_size({"width": 1240, "height": 820})
                s.evaluate("document.querySelector('main')?.scrollTo(0, 10000)")
                s.wait_for_timeout(1000)
                s.screenshot(path=str(KOREN / "docs" / "aplikacia.png"))
                b.close()
        finally:
            p.terminate()
            p.wait(timeout=20)
            srv.shutdown()
    print("Hotovo: docs/stahovanie.png, docs/aplikacia.png")


if __name__ == "__main__":
    sys.exit(main())
