#!/usr/bin/env python3
"""Vypíše pôvod a licencie modelov z Hugging Face pri pripnutej revízii (len verejné texty, nič nesťahuje ani
nezverejňuje). Použitie: povod.py [datasets/]REPO[@REVÍZIA] …"""

import json
import sys
import urllib.error
import urllib.request

HF = "https://huggingface.co/"


def text(url):
    try:
        with urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "kometa-rec-meranie"}), timeout=60) as o:
            return o.read(400_000).decode("utf-8", "replace")
    except urllib.error.HTTPError as e:
        return f"(HTTP {e.code})"


for co in sys.argv[1:]:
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
    for s in subory[:60]:
        print(f"  {s['rfilename']}  {s.get('size')}  {(s.get('lfs') or {}).get('sha256', '')}")
    print(f"  spolu súborov: {len(subory)}")
    for s in subory:
        m = s["rfilename"]
        if "/" not in m and (m.upper().startswith(("LICEN", "NOTICE", "COPYING")) or m == "README.md"):
            print(f"\n--- {co} / {m}\n{text(f'{HF}{repo}/resolve/{d['sha']}/{m}')}")
