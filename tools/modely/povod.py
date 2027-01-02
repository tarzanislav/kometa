#!/usr/bin/env python3
"""Vypíše pôvod a licencie modelov z Hugging Face pri pripnutej revízii (len verejné texty, nič nesťahuje ani
nezverejňuje). Použitie: povod.py [datasets/]REPO[@REVÍZIA] | https://STRÁNKA …
Pri dátach a stránkach vypíše len riadky o licencii, podmienkach a osobných údajoch."""

import html
import json
import re
import sys
import urllib.error
import urllib.request

HF = "https://huggingface.co/"


def text(url):
    try:
        with urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "kometa-rec-meranie"}), timeout=60) as o:
            return o.read(30_000_000).decode("utf-8", "replace")
    except urllib.error.HTTPError as e:
        return f"(HTTP {e.code})"
    except OSError as e:
        return f"(HTTP – {e})"


def podstatne(t):
    """Riadky o licencii, podmienkach a osobných údajoch (s číslom riadka)."""
    v = re.compile(r"licen[cs]|creative ?commons|cc[- ]?(by|0)|copyright|terms|permission|podmienk|osobn|personal|privacy|consent|gdpr"
                   r"|anonym|redistribut|non-?commercial|nekomer|research|výskum|©|pii\b", re.I)
    for i, r in enumerate(t.splitlines(), 1):
        if v.search(r) and r.strip():
            print(f"  {i}: {r.strip()[:600]}")


for co in sys.argv[1:]:
    if co.startswith("https://"):
        t = text(co)
        t = re.sub(r"(?is)<(script|style).*?</\1>", "", t)
        t = html.unescape(re.sub(r"<[^>]+>", " ", re.sub(r"(?i)<(br|/p|/li|/tr|/h\d|/div)[^>]*>", "\n", t)))
        print(f"\n{'=' * 100}\n=== {co} ({len(t)} znakov)")
        podstatne(t)
        continue
    repo, _, rev = co.partition("@")
    druh = "" if repo.startswith("datasets/") else "models/"
    a = text(f"{HF}api/{druh}{repo}/revision/{rev or 'main'}?blobs=true")
    print(f"\n{'=' * 100}\n=== {co}")
    if a.startswith("(HTTP"):
        print(a)
        continue
    d = json.loads(a)
    print("sha:", d.get("sha"), "| zmenené:", d.get("lastModified"), "| gated:", d.get("gated"), "| značky:", d.get("tags"))
    subory = [s for s in d.get("siblings", [])]
    for s in subory[:12 if repo.startswith('datasets/') else 60]:
        print(f"  {s['rfilename']}  {s.get('size')}  {(s.get('lfs') or {}).get('sha256', '')}")
    print(f"  spolu súborov: {len(subory)}")
    data = repo.startswith("datasets/")
    for s in subory:
        m = s["rfilename"]
        if "/" not in m and (m.upper().startswith(("LICEN", "NOTICE", "COPYING")) or m == "README.md"):
            t = text(f"{HF}{repo}/resolve/{d['sha']}/{m}")
            print(f"\n--- {co} / {m}")
            if data and m == "README.md":
                podstatne(t)
            else:
                print(t)
