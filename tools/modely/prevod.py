#!/usr/bin/env python3
"""Zopakovateľný prevod slovenských modelov KInIT (Whisper) do GGUF Q8_0 s úplnými údajmi o pôvode.

  prevod.py MODEL --nastroje DIR --ciel DIR

Vstup sú len váhy safetensors s pripnutou revíziou a SHA-256 (tests/rec_meranie.py), nástroje z pripnutej
revízie transcribe.cpp. Potom sa doplnia údaje `general.*`: model KInIT, autori oboch vrstiev, licencia, zdroj a zmena.
Kľúče, ktoré číta knižnica (architektúra, jazyky, `stt.*`, slovník), a tenzory ostanú bajt po bajte rovnaké –
skript to na konci overí. Nič sa nikam nenahráva."""

import argparse
import hashlib
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tests"))
import rec_meranie  # noqa: E402

KINIT = "Kempelen Institute of Intelligent Technologies (KInIT)"
MODELY = {
    "kinit-whisper-large-v3-sk": {
        "subor": "whisper-large-v3-sk-Q8_0.gguf", "nazov": "KInIT Whisper Large v3 SK", "zaklad": "openai/whisper-large-v3",
        "zaklad_nazov": "Whisper Large v3", "licencia": ("apache-2.0", "Apache License 2.0", "https://www.apache.org/licenses/LICENSE-2.0"),
    },
    "kinit-whisper-large-v3-turbo-sk": {
        "subor": "whisper-large-v3-turbo-sk-Q8_0.gguf", "nazov": "KInIT Whisper Large v3 Turbo SK",
        "zaklad": "openai/whisper-large-v3-turbo", "zaklad_nazov": "Whisper Large v3 Turbo",
        "licencia": ("mit", "MIT License", "https://opensource.org/license/MIT"),
    },
}
# tieto údaje číta knižnica – nesmú sa zmeniť
NECHAT = {"general.architecture", "general.languages", "general.file_type", "general.quantization_version", "general.alignment"}


def udaje(meno):
    m, z = MODELY[meno], rec_meranie.MODELY[meno]
    url = f"https://huggingface.co/{z['repo']}"
    return {
        "general.name": m["nazov"], "general.organization": KINIT, "general.author": f"OpenAI (Whisper); {KINIT} (Slovak fine-tuning)",
        "general.license": m["licencia"][0], "general.license.name": m["licencia"][1], "general.license.link": m["licencia"][2],
        "general.url": url, "general.source.url": f"{url}/tree/{z['rev']}", "general.source.repo_url": url,
        "general.source.huggingface.repository": f"{z['repo']}@{z['rev']}", "general.finetune": "sk",
        "general.base_model.count": 1, "general.base_model.0.name": m["zaklad_nazov"],
        "general.base_model.0.organization": "OpenAI", "general.base_model.0.repo_url": f"https://huggingface.co/{m['zaklad']}",
        "general.description": f"Unofficial conversion of {z['repo']}@{z['rev']}: safetensors to GGUF, quantized to Q8_0 with "
                               f"transcribe.cpp {rec_meranie.TRANSCRIBE[:12]}. Weights changed only by quantization.",
    }


def tenzory(citac):
    return {t.name: (list(t.shape), int(t.tensor_type), hashlib.sha256(t.data.tobytes()).hexdigest()) for t in citac.tensors}


def dopln(vstup, vystup, nove):
    import gguf
    c = gguf.GGUFReader(vstup)
    w = gguf.GGUFWriter(vystup, c.fields["general.architecture"].contents(), endianess=c.endianess)
    for k, f in c.fields.items():
        if k.startswith("GGUF.") or k == "general.architecture":
            continue
        if k.startswith("general.") and k not in NECHAT:
            print(f"  pôvodný údaj {k} = {str(f.contents())[:150]}")
            continue
        w.add_key_value(k, f.contents(), f.types[0], f.types[-1] if f.types[0] == gguf.GGUFValueType.ARRAY else None)
    for k, h in nove.items():
        (w.add_uint32 if isinstance(h, int) else w.add_string)(k, h)
    for t in c.tensors:
        w.add_tensor_info(t.name, t.data.shape, t.data.dtype, t.data.nbytes, t.tensor_type)
    w.write_header_to_file()
    w.write_kv_data_to_file()
    w.write_ti_data_to_file()
    for t in c.tensors:
        w.write_tensor_data(t.data, tensor_endianess=c.endianess)
    w.close()

    d = gguf.GGUFReader(vystup)
    nase = {k: f.contents() for k, f in d.fields.items() if not k.startswith("GGUF.") and (not k.startswith("general.") or k in NECHAT)}
    ich = {k: f.contents() for k, f in c.fields.items() if not k.startswith("GGUF.") and (not k.startswith("general.") or k in NECHAT)}
    if nase != ich or tenzory(c) != tenzory(d) or any(d.fields[k].contents() != h for k, h in nove.items()):
        sys.exit("Doplnenie údajov zmenilo niečo iné než general.* – súbor sa nepoužije.")
    print(f"  overené: {len(nase)} ostatných údajov a {len(d.tensors)} tenzorov je bez zmeny")


def main():
    p = argparse.ArgumentParser()
    p.add_argument("model", choices=MODELY)
    p.add_argument("--nastroje", required=True)
    p.add_argument("--ciel", required=True)
    a = p.parse_args()
    rec_meranie.model(a.model, a.ciel, a.nastroje)
    surovy, hotovy = Path(a.ciel) / f"{a.model}-Q8_0.gguf", Path(a.ciel) / MODELY[a.model]["subor"]
    dopln(surovy, hotovy, udaje(a.model))
    for s in (surovy, hotovy):
        with open(s, "rb") as f:
            print(f"{s.name}: začiatok {f.read(4)!r}, {s.stat().st_size} B, SHA-256 {rec_meranie.sha256(s)}")


if __name__ == "__main__":
    main()
