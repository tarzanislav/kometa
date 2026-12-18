#!/usr/bin/env python3
"""Vyrobí skúšobný archív RAR 5 `odkaz.rar` (bez programu rar – formát podľa rarlab.com/technote.htm).

Obsah (všetko uložené bez kompresie):
  ok.txt          – bežný súbor „ok“
  odkaz           – symbolický odkaz (Unix) na „..“ – smeruje mimo cieľového priečinka
  odkaz/zlo.txt   – súbor, ktorý by sa bez ochrany zapísal cez odkaz mimo cieľa
  ../von.txt      – cesta s „..“
  a:b.txt         – vo Windows by to bol dátový prúd NTFS (ADS) súboru „a“

Kometa musí rozbaliť ok.txt, odkaz/zlo.txt ako obyčajný súbor vnútri cieľa (odkaz sa
nevytvorí) a a:b.txt (vo Windows ako a_b.txt – `:` mení už UnRAR); ../von.txt nie.
Spustenie: python3 vyrob_odkaz_rar.py <výstup.rar>
"""
import sys
import zlib


def vint(n):
    out = bytearray()
    while True:
        b = n & 0x7F
        n >>= 7
        if n:
            out.append(b | 0x80)
        else:
            out.append(b)
            return bytes(out)


def hlavicka(telo, data=b""):
    """telo = typ + príznaky + … (bez CRC a veľkosti)."""
    velkost = vint(len(telo))
    crc = zlib.crc32(velkost + telo) & 0xFFFFFFFF
    return crc.to_bytes(4, "little") + velkost + telo + data


def subor(meno, data=b"", odkaz=None, unix=True):
    meno_b = meno.encode("utf-8")
    extra = b""
    if odkaz is not None:
        # záznam 0x05 – presmerovanie: typ 1 = symlink Unix, príznaky 0, meno cieľa
        ciel = odkaz.encode("utf-8")
        zaznam = vint(0x05) + vint(1) + vint(0) + vint(len(ciel)) + ciel
        extra = vint(len(zaznam)) + zaznam
    hl_priznaky = 0x0002  # dátová oblasť (aj prázdna)
    if extra:
        hl_priznaky |= 0x0001
    subor_priznaky = 0x0004  # CRC32 dát
    atributy = 0o120777 if odkaz is not None else 0o100644
    telo = vint(2) + vint(hl_priznaky)
    if extra:
        telo += vint(len(extra))
    telo += vint(len(data))
    telo += vint(subor_priznaky) + vint(len(data)) + vint(atributy)
    telo += (zlib.crc32(data) & 0xFFFFFFFF).to_bytes(4, "little")
    telo += vint(0)  # kompresia: verzia 0, uložené
    telo += vint(1 if unix else 0)  # hostiteľský systém
    telo += vint(len(meno_b)) + meno_b + extra
    return hlavicka(telo, data)


def main():
    out = bytearray(b"Rar!\x1a\x07\x01\x00")
    out += hlavicka(vint(1) + vint(0) + vint(0))  # hlavná hlavička archívu
    out += subor("ok.txt", b"ok")
    out += subor("odkaz", odkaz="..")
    out += subor("odkaz/zlo.txt", b"zlo")
    out += subor("../von.txt", b"von")
    out += subor("a:b.txt", b"prud")
    out += hlavicka(vint(5) + vint(0) + vint(0))  # koniec archívu
    with open(sys.argv[1], "wb") as f:
        f.write(out)


if __name__ == "__main__":
    main()
