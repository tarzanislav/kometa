#!/usr/bin/env python3
"""Spojenie prepisov viacerých modelov po slovách – porovnanie pravidiel na verejnej sade (rec-meranie.yml).

Hlavný model rozhoduje; iné slovo sa vezme len vtedy, keď sa naň zhodnú ostatné dva modely.
Pravidlá sa vyberajú na prvých nahrávkach a overujú na druhých (iný hlas).
"""

import json
import random
import sys
from difflib import SequenceMatcher
from pathlib import Path

from rec_meranie import DRUHE, chyby, podiel, rozsah, uprav


def zarovnaj(a, b):
    """Ku každému slovu z `a` slovo z `b` (alebo None) a slová z `b` navyše pred každým miestom."""
    n, m = len(a), len(b)
    d = [[0.0] * (m + 1) for _ in range(n + 1)]
    for i in range(1, n + 1):
        d[i][0] = i
    for j in range(1, m + 1):
        d[0][j] = j
    cena = [[0 if x == y else 2 - 1.2 * SequenceMatcher(None, x, y, False).ratio() for y in b] for x in a]
    for i in range(1, n + 1):
        for j in range(1, m + 1):
            d[i][j] = min(d[i - 1][j - 1] + cena[i - 1][j - 1], d[i - 1][j] + 1, d[i][j - 1] + 1)
    par, navyse = [None] * n, [[] for _ in range(n + 1)]
    i, j = n, m
    while i or j:
        if i and j and d[i][j] == d[i - 1][j - 1] + cena[i - 1][j - 1]:
            i, j = i - 1, j - 1
            par[i] = b[j]
        elif i and d[i][j] == d[i - 1][j] + 1:
            i -= 1
        else:
            j -= 1
            navyse[i].insert(0, b[j])
    return par, navyse


def spoj(hlavny, ine, zamena=True, vloz=False, vynechaj=False):
    zar = [zarovnaj(hlavny, x) for x in ine]
    out = []
    for i in range(len(hlavny) + 1):
        if vloz:
            n = [z[1][i] for z in zar]
            if n[0] and all(x == n[0] for x in n):
                out += n[0]
        if i == len(hlavny):
            break
        s = [z[0][i] for z in zar]
        if s[0] is None and all(x is None for x in s):
            if not vynechaj:
                out.append(hlavny[i])
        elif zamena and s[0] is not None and all(x == s[0] for x in s):
            out.append(s[0])
        else:
            out.append(hlavny[i])
    return out


def spoj_istota(hlavny, druhy, istoty, prah):
    """Dva modely: zámena, len keď si je druhý istý a slová sú si podobné."""
    par, _ = zarovnaj(hlavny, druhy)
    p = dict(zip(druhy, istoty))
    return [y if y and y != x and p.get(y, 0) >= prah and SequenceMatcher(None, x, y, False).ratio() > .6 else x
            for x, y in zip(hlavny, par)]


def main(dir_):
    h = {}
    for f in Path(dir_).rglob("prepis-*.json"):
        c = json.loads(f.read_text(encoding="utf-8"))
        h.setdefault((c["jazyk"], c["model"]), {}).update({c["od"] + i: v for i, v in enumerate(c["vety"])})
    print({k: len(v) for k, v in h.items()})
    for jazyk, hlavny, ine in (
        ("cs", "canary-1b-v2", [["parakeet-ultra", "parakeet-v3"], ["parakeet-ultra", "whisper-large-v3"],
                                ["parakeet-v3", "whisper-large-v3"]]),
        ("sk", "kinit-whisper-large-v3-sk", [["kinit-parakeet-v3-sk", "canary-1b-v2"]]),
    ):
        H = h.get((jazyk, hlavny), {})
        riadky = [(f"{hlavny} sám", lambda i: uprav(H[i][1]), [hlavny])]
        for m in (f"{hlavny}-f16", f"{hlavny}-luc5"):
            riadky.append((m, lambda i, m=m: uprav(h[jazyk, m][i][1]), [m]))
        for d in ine:
            for meno, volby in (("zámeny", {}), ("zámeny + vloženia", {"vloz": True}),
                                ("všetko", {"vloz": True, "vynechaj": True})):
                riadky.append((f"{' + '.join(d)}: {meno}",
                               lambda i, d=d, v=volby: spoj(uprav(H[i][1]), [uprav(h[jazyk, x][i][1]) for x in d], **v), d))
        for prah in (.9, .99):
            d = ine[0][0]

            def dva(i, d=d, prah=prah):
                s = [(w, p or 0) for t, p in h[jazyk, d][i][2] for w in uprav(t)]
                return spoj_istota(uprav(H[i][1]), [w for w, _ in s], [p for _, p in s], prah)
            riadky.append((f"{d}, istota {prah}", dva, [d]))
        for sada, kde in (("prvé nahrávky", lambda i: i < DRUHE), ("druhé nahrávky (overenie)", lambda i: i >= DRUHE)):
            print(f"\n### {jazyk.upper()} – {sada}\n\n| postup | viet | WER % | zmena oproti hlavnému (95 %) |\n|---|---|---|---|")
            for meno, f, treba in riadky:
                ix = [i for i in sorted(H) if kde(i) and all(i in h.get((jazyk, x), {}) for x in treba)]
                if not ix:
                    continue

                def riadok(t, i):
                    v = uprav(H[i][0])
                    return [len(v), *chyby(v, t)]
                a, z = [riadok(f(i), i) for i in ix], [riadok(uprav(H[i][1]), i) for i in ix]
                x, y = rozsah(a, z)
                print(f"| {meno} | {len(ix)} | {podiel(a):.2f} | {podiel(a) - podiel(z):+.2f} ({x:+.2f} až {y:+.2f}) |")


if __name__ == "__main__":
    random.seed(29)
    main(sys.argv[1])
