"""Dočasný prieskum: revízie, licencie a veľkosti verejných modelov."""
import json
import subprocess
import urllib.parse
import urllib.request


def j(u):
    r = urllib.request.Request(u, headers={"User-Agent": "kometa-meranie"})
    return json.load(urllib.request.urlopen(r, timeout=60))


REPA = """nvidia/canary-1b-v2 nvidia/parakeet-tdt-0.6b-v3 moondream/parakeet-ultra openai/whisper-large-v3
openai/whisper-large-v3-turbo openai/whisper-small kinit/whisper-large-v3-sk kinit/whisper-large-v3-turbo-sk kinit/whisper-small-sk
kinit/parakeet-tdt-0.6b-v3-sk ggerganov/whisper.cpp ggml-org/whisper-vad tonydamage/parakeet-tdt-0.6b-v3-sk-gguf""".split()
try:
    REPA += [m["id"] for m in j("https://huggingface.co/api/models?author=handy-computer&limit=300")
             if any(k in m["id"].lower() for k in ("canary-1b-v2", "parakeet-tdt-0.6b-v3", "ultra", "large-v3", "silero", "whisper-small"))]
except Exception as e:
    print("handy", e)
for r in REPA:
    try:
        m = j(f"https://huggingface.co/api/models/{r}?blobs=true")
        c = m.get("cardData") or {}
        print("##", r, m["sha"], m["lastModified"], c.get("license"), c.get("base_model"), "gated", m.get("gated"))
        for s in m["siblings"]:
            if s.get("size", 0) > 100000:
                print("   ", s["rfilename"], s["size"], (s.get("lfs") or {}).get("sha256"))
    except Exception as e:
        print("##", r, e)
m = j("https://huggingface.co/api/datasets/google/fleurs?blobs=true")
print("## fleurs", m["sha"], m["lastModified"], (m.get("cardData") or {}).get("license"))
for s in m["siblings"]:
    if any(k in s["rfilename"] for k in ("cs_cz", "sk_sk")) and "test" in s["rfilename"]:
        print("   ", s["rfilename"], s["size"], (s.get("lfs") or {}).get("sha256"), s.get("blobId"))
subprocess.run("git clone -q --depth 1 https://github.com/handy-computer/transcribe.cpp /tmp/t && cd /tmp/t && git log -1 --format='%H %ad' && git ls-remote --tags origin | tail -5 && ls scripts && wc -l scripts/convert* && find . -iname '*convert*parakeet*' -exec cat {} + ", shell=True)
for q in ("piano solo filetype:audio incategory:CC-Zero", "orchestra music filetype:audio incategory:CC-Zero", "guitar filetype:audio incategory:CC-Zero"):
    u = "https://commons.wikimedia.org/w/api.php?" + urllib.parse.urlencode({"action": "query", "format": "json", "generator": "search", "gsrsearch": q, "gsrnamespace": 6, "gsrlimit": 8, "prop": "imageinfo", "iiprop": "url|size|sha1|extmetadata"})
    try:
        for p in j(u)["query"]["pages"].values():
            i = p["imageinfo"][0]
            e = i["extmetadata"]
            print("CC0", p["title"], i.get("duration"), i["size"], i["sha1"], i["url"], e.get("LicenseShortName", {}).get("value"), (e.get("Artist", {}).get("value") or "")[:80])
    except Exception as e:
        print(q, e)
